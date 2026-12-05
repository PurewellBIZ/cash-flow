use crate::api::backups::{validate_file, RestorePlan};
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::windows::ffi::OsStrExt,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    os::windows::io::AsRawHandle,
    path::Path,
};
use windows::Win32::Storage::FileSystem::{
    LockFile, ReplaceFileW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, REPLACE_FILE_FLAGS,
};
use windows::{core::PCWSTR, Win32::Foundation::HANDLE};

pub(crate) fn restore(plan: &RestorePlan) -> Result<(), String> {
    let result = (|| -> Result<(), String> {
        let mut live = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_DELETE.0 | FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(&plan.database)
            .map_err(|err| format!("데이터베이스를 독점할 수 없습니다: {err}"))?;
        let metadata = live.metadata().map_err(|err| err.to_string())?;
        if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return Err("데이터베이스가 일반 파일이 아닙니다.".into());
        }
        // SQLite uses these bytes for rollback-journal reader and writer locks.
        unsafe {
            LockFile(HANDLE(live.as_raw_handle()), 0x4000_0000, 0, 512, 0)
                .map_err(|err| format!("데이터베이스가 사용 중입니다: {err}"))?;
        }
        for suffix in ["-wal", "-shm", "-journal"] {
            let mut name = plan.database.as_os_str().to_os_string();
            name.push(suffix);
            match fs::symlink_metadata(&name) {
                Ok(_) => {
                    return Err(format!(
                        "데이터베이스 보조 파일이 남아 있습니다: {}",
                        Path::new(&name).display()
                    ))
                }
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(err.to_string()),
            }
        }
        let snapshot = plan.directory.join("before.sqlite");
        copy_new(&mut live, &snapshot)?;
        let mut source = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ.0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(&plan.staged)
            .map_err(|err| err.to_string())?;
        let metadata = source.metadata().map_err(|err| err.to_string())?;
        if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return Err("복원 파일이 일반 파일이 아닙니다.".into());
        }
        validate_file(&plan.staged, None)?;
        let parent = plan
            .database
            .parent()
            .ok_or("데이터 폴더를 확인할 수 없습니다.")?;
        let temporary = (1u32..)
            .find_map(|index| {
                let path = parent.join(format!(
                    ".cashflow-restore-{}-{index}.tmp",
                    std::process::id()
                ));
                match OpenOptions::new().write(true).create_new(true).open(&path) {
                    Ok(file) => Some(Ok((path, file))),
                    Err(err) if err.kind() == io::ErrorKind::AlreadyExists => None,
                    Err(err) => Some(Err(err.to_string())),
                }
            })
            .ok_or("임시 파일명을 생성할 수 없습니다.")??;
        let (temporary_path, mut temporary_file) = temporary;
        let copy =
            io::copy(&mut source, &mut temporary_file).and_then(|_| temporary_file.sync_all());
        drop(temporary_file);
        if let Err(err) = copy {
            return Err(cleanup_error(
                &temporary_path,
                format!("복원 파일 복사 실패: {err}"),
            ));
        }
        let target: Vec<u16> = plan
            .database
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect();
        let replacement: Vec<u16> = temporary_path
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect();
        let result = unsafe {
            ReplaceFileW(
                PCWSTR(target.as_ptr()),
                PCWSTR(replacement.as_ptr()),
                PCWSTR::null(),
                REPLACE_FILE_FLAGS(0),
                None,
                None,
            )
        };
        if let Err(err) = result {
            return Err(cleanup_error(
                &temporary_path,
                format!("데이터베이스 교체 실패: {err}"),
            ));
        }
        Ok(())
    })();
    result.map_err(|err| format!("{err}\n복원 폴더: {}", plan.directory.display()))
}

fn copy_new(input: &mut File, destination: &Path) -> Result<(), String> {
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
        .map_err(|err| err.to_string())?;
    if let Err(err) = io::copy(input, &mut output).and_then(|_| output.sync_all()) {
        drop(output);
        return Err(cleanup_error(
            destination,
            format!("복원 전 백업 실패: {err}"),
        ));
    }
    Ok(())
}

fn cleanup_error(path: &Path, error: String) -> String {
    match fs::remove_file(path) {
        Ok(()) => error,
        Err(err) => format!("{error}; 임시 파일 삭제 실패 ({}): {err}", path.display()),
    }
}
