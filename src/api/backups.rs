use super::{error, lock_db, AppState};
use crate::storage::{backup_before_restore, backup_date, same_file, StoragePaths};
use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    Extension, Json,
};
use chrono::{DateTime, Local};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::{Component, Path},
};

#[derive(Serialize)]
struct BackupEntry {
    name: String,
    modified: String,
    size: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BackupSelection {
    name: String,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileSelection {
    name: String,
    modified: String,
    size: u64,
}

#[cfg(windows)]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RestoreRequest {
    pub(crate) file: FileSelection,
    pub(crate) database: String,
}

#[cfg(windows)]
pub(crate) struct RestorePlan {
    pub(crate) directory: std::path::PathBuf,
    pub(crate) staged: std::path::PathBuf,
    pub(crate) database: std::path::PathBuf,
}

#[cfg(windows)]
pub(crate) fn stage_restore(
    selection: &FileSelection,
    paths: &StoragePaths,
    db: &Connection,
) -> Result<RestorePlan, String> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};
    if backup_date(&selection.name).is_none() {
        return Err("백업 파일명이 올바르지 않습니다.".into());
    }
    let live = db
        .path()
        .filter(|path| !path.is_empty())
        .ok_or("현재 데이터베이스 경로를 확인할 수 없습니다.")?;
    let source = backup_file_path(&paths.backup, &selection.name)?;
    if !regular_file(&source)? || protected_file(&source, Some(live))? {
        return Err("복원할 수 없는 파일입니다.".into());
    }
    let mut input = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(&source)
        .map_err(|err| err.to_string())?;
    let metadata = input.metadata().map_err(|err| err.to_string())?;
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
        || metadata.len() != selection.size
        || DateTime::<Local>::from(metadata.modified().map_err(|err| err.to_string())?).to_rfc3339()
            != selection.modified
    {
        return Err("백업 파일이 변경됐습니다. 목록을 다시 불러와야 합니다.".into());
    }
    validate_file(&source, Some(live))?;
    let prefix = format!("restore-{}", Local::now().format("%Y%m%d-%H%M%S"));
    let directory = (1u32..)
        .find_map(|index| {
            let name = if index == 1 {
                prefix.clone()
            } else {
                format!("{prefix}-{index}")
            };
            let path = paths.backup.join(name);
            match fs::create_dir(&path) {
                Ok(()) => Some(Ok(path)),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => None,
                Err(err) => Some(Err(err.to_string())),
            }
        })
        .ok_or("복원 폴더명을 생성할 수 없습니다.")??;
    let staged = directory.join("restore.sqlite");
    let result = (|| -> Result<(), String> {
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staged)
            .map_err(|err| err.to_string())?;
        std::io::copy(&mut input, &mut output).map_err(|err| err.to_string())?;
        output.sync_all().map_err(|err| err.to_string())?;
        drop(output);
        validate_file(&staged, Some(live))
    })();
    if let Err(err) = result {
        let cleanup = if staged.exists() {
            fs::remove_file(&staged).and_then(|_| fs::remove_dir(&directory))
        } else {
            fs::remove_dir(&directory)
        };
        return match cleanup {
            Ok(()) => Err(err),
            Err(cleanup) => Err(format!(
                "{err}; 임시 복원 폴더 정리 실패 ({}): {cleanup}",
                directory.display()
            )),
        };
    }
    Ok(RestorePlan {
        directory,
        staged,
        database: live.into(),
    })
}

#[derive(Serialize)]
struct ManagedFile {
    name: String,
    modified: String,
    size: u64,
    version: Option<u32>,
    compatible: Option<bool>,
    reason: Option<String>,
}

pub(super) async fn database_info(State(state): State<AppState>) -> Response {
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(response) => return response,
    };
    let read = || -> Result<serde_json::Value, String> {
        let path = db
            .path()
            .filter(|path| !path.is_empty())
            .ok_or("현재 데이터베이스 경로를 확인할 수 없습니다.")?;
        let version: i64 = db
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|err| err.to_string())?;
        let mut modified = fs::metadata(path)
            .and_then(|metadata| metadata.modified())
            .map_err(|err| err.to_string())?;
        let mut wal = std::ffi::OsString::from(path);
        wal.push("-wal");
        match fs::metadata(wal).and_then(|metadata| metadata.modified()) {
            Ok(wal_modified) => modified = modified.max(wal_modified),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.to_string()),
        }
        Ok(serde_json::json!({
            "version": version,
            "modified": DateTime::<Local>::from(modified).to_rfc3339(),
        }))
    };
    match read() {
        Ok(info) => Json(info).into_response(),
        Err(err) => error(
            format!("현재 데이터베이스 정보를 읽을 수 없습니다: {err}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

fn protected_file(path: &Path, live: Option<&str>) -> Result<bool, String> {
    let Some(live) = live else { return Ok(false) };
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let candidate = format!("{live}{suffix}");
        match fs::metadata(&candidate) {
            Ok(_) if same_file(path, Path::new(&candidate))? => return Ok(true),
            Ok(_) => {}
            Err(err) if suffix != "" && err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.to_string()),
        }
    }
    Ok(false)
}

fn regular_file(path: &Path) -> Result<bool, String> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err.to_string()),
    };
    if !metadata.file_type().is_file() {
        return Ok(false);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return Ok(false);
        }
    }
    Ok(true)
}

fn backup_file_path(directory: &Path, name: &str) -> Result<std::path::PathBuf, String> {
    if backup_date(name).is_none() {
        return Err("백업 폴더명이 올바르지 않습니다.".into());
    }
    let folder = directory.join(name);
    let metadata = match fs::symlink_metadata(&folder) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err("백업 폴더가 존재하지 않습니다.".into())
        }
        Err(err) => return Err(err.to_string()),
    };
    if !metadata.file_type().is_dir() {
        return Err("백업 폴더가 올바르지 않습니다.".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return Err("링크된 백업 폴더는 사용할 수 없습니다.".into());
        }
    }
    Ok(folder.join("cashflow.sqlite"))
}

fn schema_version(path: &Path) -> Result<u32, String> {
    let mut header = [0u8; 100];
    fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .map_err(|err| err.to_string())?;
    if &header[..16] != b"SQLite format 3\0" {
        return Err("SQLite 데이터베이스 파일이 아닙니다.".into());
    }
    Ok(u32::from_be_bytes(header[60..64].try_into().unwrap()))
}

pub(super) async fn files(
    State(state): State<AppState>,
    Extension(paths): Extension<StoragePaths>,
) -> Response {
    let live = match live_path(&state) {
        Ok(path) => path,
        Err(response) => return response,
    };
    let read = || -> Result<Vec<ManagedFile>, String> {
        let mut files = Vec::new();
        for entry in fs::read_dir(&paths.backup).map_err(|err| err.to_string())? {
            let entry = entry.map_err(|err| err.to_string())?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| "파일명을 표시할 수 없습니다.")?;
            let path = if backup_date(&name).is_some()
                && entry.file_type().map_err(|err| err.to_string())?.is_dir()
            {
                let path = match backup_file_path(&paths.backup, &name) {
                    Ok(path) => path,
                    Err(_) => continue,
                };
                if !regular_file(&path)? {
                    continue;
                }
                path
            } else if regular_file(&entry.path())? {
                entry.path()
            } else {
                continue;
            };
            if !regular_file(&path)? || protected_file(&path, live.as_deref())? {
                continue;
            }
            let metadata = fs::metadata(&path).map_err(|err| err.to_string())?;
            let modified = metadata.modified().map_err(|err| err.to_string())?;
            files.push((
                modified,
                ManagedFile {
                    name,
                    modified: DateTime::<Local>::from(modified).to_rfc3339(),
                    size: metadata.len(),
                    version: None,
                    compatible: None,
                    reason: None,
                },
            ));
        }
        files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        Ok(files.into_iter().map(|(_, file)| file).collect())
    };
    match read() {
        Ok(files) => Json(files).into_response(),
        Err(err) => error(
            format!("백업 목록을 읽을 수 없습니다: {err}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

#[derive(Serialize)]
struct ManagedFileValidation {
    version: Option<u32>,
    compatible: bool,
    reason: Option<String>,
}

pub(super) async fn validate_managed_file(
    State(state): State<AppState>,
    Extension(paths): Extension<StoragePaths>,
    Json(selection): Json<FileSelection>,
) -> Response {
    let backup_folder = backup_date(&selection.name).is_some();
    let mut components = Path::new(&selection.name).components();
    if !backup_folder
        && (!matches!(components.next(), Some(Component::Normal(name)) if name == selection.name.as_str())
            || components.next().is_some())
    {
        return error("파일명이 올바르지 않습니다.", StatusCode::BAD_REQUEST);
    }
    let live = match live_path(&state) {
        Ok(path) => path,
        Err(response) => return response,
    };
    let path = if backup_folder {
        match backup_file_path(&paths.backup, &selection.name) {
            Ok(path) => path,
            Err(err) => return error(err, StatusCode::BAD_REQUEST),
        }
    } else {
        paths.backup.join(&selection.name)
    };
    let validate = || -> Result<ManagedFileValidation, String> {
        if !regular_file(&path)? || protected_file(&path, live.as_deref())? {
            return Err("백업 파일을 확인할 수 없습니다.".into());
        }
        let metadata = fs::metadata(&path).map_err(|err| err.to_string())?;
        let modified = DateTime::<Local>::from(metadata.modified().map_err(|err| err.to_string())?)
            .to_rfc3339();
        if metadata.len() != selection.size || modified != selection.modified {
            return Err("파일이 변경됐습니다. 목록을 다시 불러와야 합니다.".into());
        }
        let (version, result) = match schema_version(&path) {
            Ok(version) => (Some(version), validate_file(&path, live.as_deref())),
            Err(err) => (None, Err(err)),
        };
        Ok(ManagedFileValidation {
            version,
            compatible: result.is_ok(),
            reason: result.err(),
        })
    };
    match validate() {
        Ok(result) => Json(result).into_response(),
        Err(err) => error(
            format!("백업 파일 확인 실패: {err}"),
            StatusCode::BAD_REQUEST,
        ),
    }
}

pub(super) async fn delete_file(
    State(state): State<AppState>,
    Extension(paths): Extension<StoragePaths>,
    Json(selection): Json<FileSelection>,
) -> Response {
    let backup_folder = backup_date(&selection.name).is_some();
    let mut components = Path::new(&selection.name).components();
    if !backup_folder
        && (!matches!(components.next(), Some(Component::Normal(name)) if name == selection.name.as_str())
            || components.next().is_some())
    {
        return error("파일명이 올바르지 않습니다.", StatusCode::BAD_REQUEST);
    }
    let live = match live_path(&state) {
        Ok(path) => path,
        Err(response) => return response,
    };
    let path = if backup_folder {
        match backup_file_path(&paths.backup, &selection.name) {
            Ok(path) => path,
            Err(err) => return error(err, StatusCode::BAD_REQUEST),
        }
    } else {
        paths.backup.join(&selection.name)
    };
    let delete = || -> Result<(), String> {
        if !regular_file(&path)? {
            return Ok(());
        }
        if protected_file(&path, live.as_deref())? {
            return Err("삭제할 수 없는 파일입니다.".into());
        }
        #[cfg(windows)]
        let guard = {
            use std::os::windows::fs::OpenOptionsExt;
            use windows::Win32::Storage::FileSystem::{
                DELETE, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ, FILE_SHARE_READ,
            };
            match fs::OpenOptions::new()
                .read(true)
                .access_mode(FILE_GENERIC_READ.0 | DELETE.0)
                .share_mode(FILE_SHARE_READ.0)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
                .open(&path)
            {
                Ok(guard) => guard,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(err) => return Err(err.to_string()),
            }
        };
        #[cfg(windows)]
        let metadata = guard.metadata().map_err(|err| err.to_string())?;
        #[cfg(not(windows))]
        let metadata = fs::symlink_metadata(&path).map_err(|err| err.to_string())?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
            if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
                return Err("링크된 파일은 삭제할 수 없습니다.".into());
            }
        }
        let modified = metadata.modified().map_err(|err| err.to_string())?;
        if metadata.len() != selection.size
            || DateTime::<Local>::from(modified).to_rfc3339() != selection.modified
        {
            return Err("파일이 변경됐습니다. 목록을 다시 불러와야 합니다.".into());
        }
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows::Win32::{
                Foundation::HANDLE,
                Storage::FileSystem::{
                    FileDispositionInfo, SetFileInformationByHandle, FILE_DISPOSITION_INFO,
                },
            };
            let disposition = FILE_DISPOSITION_INFO { DeleteFile: 1 };
            unsafe {
                SetFileInformationByHandle(
                    HANDLE(guard.as_raw_handle()),
                    FileDispositionInfo,
                    &disposition as *const _ as *const _,
                    std::mem::size_of_val(&disposition) as u32,
                )
                .map_err(|err| err.to_string())?;
            }
            Ok(())
        }
        #[cfg(not(windows))]
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err.to_string()),
        }
    };
    match delete() {
        Ok(()) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(err) => error(format!("파일 삭제 실패: {err}"), StatusCode::BAD_REQUEST),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RestorePreparation {
    name: String,
    database: String,
}

fn live_path(state: &AppState) -> Result<Option<String>, Response> {
    let db = lock_db(state)?;
    Ok(db.path().filter(|path| !path.is_empty()).map(str::to_owned))
}

pub(super) async fn restore_target(State(state): State<AppState>) -> Response {
    match live_path(&state) {
        Ok(Some(path)) => Json(serde_json::json!({ "database": path })).into_response(),
        Ok(None) => error(
            "현재 데이터베이스 경로를 확인할 수 없습니다.",
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
        Err(response) => response,
    }
}

pub(super) async fn prepare_restore(
    State(state): State<AppState>,
    Extension(paths): Extension<StoragePaths>,
    Json(input): Json<RestorePreparation>,
) -> Response {
    if backup_date(&input.name).is_none() {
        return error("백업 파일명이 올바르지 않습니다.", StatusCode::BAD_REQUEST);
    }
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(response) => return response,
    };
    let Some(live) = db.path().filter(|path| !path.is_empty()) else {
        return error(
            "현재 데이터베이스 경로를 확인할 수 없습니다.",
            StatusCode::INTERNAL_SERVER_ERROR,
        );
    };
    if input.database != live {
        return error(
            "대상 데이터베이스 경로가 변경됐습니다. 다시 확인해야 합니다.",
            StatusCode::CONFLICT,
        );
    }
    let path = match backup_file_path(&paths.backup, &input.name) {
        Ok(path) => path,
        Err(err) => return error(err, StatusCode::BAD_REQUEST),
    };
    if let Err(err) = validate_file(&path, Some(live)) {
        return error(format!("백업 검증 실패: {err}"), StatusCode::BAD_REQUEST);
    }
    match backup_before_restore(&db, &paths.backup) {
        Ok(path) => match path.to_str() {
            Some(path) => Json(serde_json::json!({ "snapshot": path })).into_response(),
            None => error(
                "안전 스냅샷은 생성됐지만 경로를 표시할 수 없습니다.",
                StatusCode::INTERNAL_SERVER_ERROR,
            ),
        },
        Err(err) => error(
            format!("안전 스냅샷 생성 실패: {err}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

pub(super) async fn list(
    State(state): State<AppState>,
    Extension(paths): Extension<StoragePaths>,
) -> Response {
    let live = match live_path(&state) {
        Ok(path) => path,
        Err(response) => return response,
    };
    let read = || -> Result<Vec<BackupEntry>, String> {
        let mut entries = Vec::new();
        for entry in fs::read_dir(&paths.backup).map_err(|err| err.to_string())? {
            let entry = entry.map_err(|err| err.to_string())?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if backup_date(&name).is_none()
                || !entry.file_type().map_err(|err| err.to_string())?.is_dir()
            {
                continue;
            }
            let path = match backup_file_path(&paths.backup, &name) {
                Ok(path) => path,
                Err(_) => continue,
            };
            if !regular_file(&path)? {
                continue;
            }
            if let Some(live) = &live {
                if same_file(&path, Path::new(live))? {
                    continue;
                }
            }
            let metadata = fs::metadata(&path).map_err(|err| err.to_string())?;
            let modified = metadata.modified().map_err(|err| err.to_string())?;
            entries.push((
                modified,
                BackupEntry {
                    name: name.clone(),
                    modified: DateTime::<Local>::from(modified).to_rfc3339(),
                    size: metadata.len(),
                },
            ));
        }
        entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        Ok(entries.into_iter().map(|(_, entry)| entry).collect())
    };
    match read() {
        Ok(entries) => Json(entries).into_response(),
        Err(err) => error(
            format!("백업 목록을 읽을 수 없습니다: {err}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

pub(super) async fn validate(
    State(state): State<AppState>,
    Extension(paths): Extension<StoragePaths>,
    Json(selection): Json<BackupSelection>,
) -> Response {
    if backup_date(&selection.name).is_none() {
        return error("백업 파일명이 올바르지 않습니다.", StatusCode::BAD_REQUEST);
    }
    let live = match live_path(&state) {
        Ok(path) => path,
        Err(response) => return response,
    };
    let path = match backup_file_path(&paths.backup, &selection.name) {
        Ok(path) => path,
        Err(err) => return error(err, StatusCode::BAD_REQUEST),
    };
    match validate_file(&path, live.as_deref()) {
        Ok(()) => Json(serde_json::json!({ "ok": true, "name": selection.name })).into_response(),
        Err(err) => error(format!("백업 검증 실패: {err}"), StatusCode::BAD_REQUEST),
    }
}

pub(crate) fn validate_file(path: &Path, live: Option<&str>) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path).map_err(|err| err.to_string())?;
    if !metadata.file_type().is_file() {
        return Err("일반 백업 파일이 아닙니다.".into());
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};
        options
            .share_mode(FILE_SHARE_READ.0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0);
    }
    let _guard = options.open(path).map_err(|err| err.to_string())?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if _guard
            .metadata()
            .map_err(|err| err.to_string())?
            .file_attributes()
            & FILE_ATTRIBUTE_REPARSE_POINT.0
            != 0
        {
            return Err("링크된 백업 파일은 선택할 수 없습니다.".into());
        }
    }
    if let Some(live) = live {
        if same_file(path, Path::new(live))? {
            return Err("사용 중인 데이터베이스는 선택할 수 없습니다.".into());
        }
    }
    let mut wal = path.as_os_str().to_os_string();
    wal.push("-wal");
    match fs::symlink_metadata(wal) {
        Ok(_) => return Err("WAL 파일이 있는 백업은 검증할 수 없습니다.".into()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err.to_string()),
    }
    let path = path.to_str().ok_or("백업 경로를 표시할 수 없습니다.")?;
    let encoded = path
        .as_bytes()
        .iter()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(byte) {
                (*byte as char).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect::<String>();
    let uri = format!("file:{encoded}?immutable=1");
    let db = Connection::open_with_flags(
        uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(|err| err.to_string())?;
    db.execute_batch("PRAGMA trusted_schema=OFF;")
        .map_err(|err| err.to_string())?;
    let mut check = db
        .prepare("PRAGMA integrity_check")
        .map_err(|err| err.to_string())?;
    let mut rows = check.query([]).map_err(|err| err.to_string())?;
    let mut checked = false;
    while let Some(row) = rows.next().map_err(|err| err.to_string())? {
        let result: String = row.get(0).map_err(|err| err.to_string())?;
        if result != "ok" {
            return Err(format!("무결성 검사 오류: {result}"));
        }
        checked = true;
    }
    if !checked {
        return Err("무결성 검사 결과가 없습니다.".into());
    }
    let expected = Connection::open_in_memory().map_err(|err| err.to_string())?;
    expected
        .execute_batch(include_str!("../../schema.sql"))
        .map_err(|err| err.to_string())?;
    let version = |connection: &Connection| -> Result<i64, String> {
        connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|err| err.to_string())
    };
    // 버전 2 백업은 복원한 뒤 앱을 시작할 때 버전 3으로 마이그레이션한다.
    let current = version(&db)?;
    if current != version(&expected)? && current != 2 {
        return Err("데이터베이스 버전이 현재 앱과 달라.".into());
    }
    let mut tables = expected.prepare(
        "SELECT name FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name"
    ).map_err(|err| err.to_string())?;
    let names = tables
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|err| err.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|err| err.to_string())?;
    for name in names {
        let exists: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?)",
                [&name],
                |row| row.get(0),
            )
            .map_err(|err| err.to_string())?;
        if !exists {
            // transfer_links는 버전 3 배포 전에 추가해 앱 시작 때 생성한다.
            if name == "transfer_links"
                || current == 2 && (name == "holidays" || name == "transaction_links")
            {
                continue;
            }
            return Err(format!("필수 테이블이 없습니다: {name}"));
        }
        let required = columns(&expected, &name)?;
        let actual = columns(&db, &name)?;
        for (column, definition) in &required {
            if current == 2
                && name == "recurring_rules"
                && column == "business_day_adjustment"
                && !actual.contains_key(column)
            {
                continue;
            }
            if actual.get(column) != Some(definition) {
                return Err(format!(
                    "필수 열이 없거나 호환되지 않습니다: {name}.{column}"
                ));
            }
        }
        for (column, (_, not_null, default, primary_key, hidden)) in &actual {
            if !required.contains_key(column)
                && *not_null
                && default.is_none()
                && *primary_key == 0
                && *hidden == 0
            {
                return Err(format!(
                    "추가 필수 열이 있어 호환되지 않습니다: {name}.{column}"
                ));
            }
        }
        if !unique_indexes(&expected, &name)?.is_subset(&unique_indexes(&db, &name)?) {
            return Err(format!("필수 고유 제약이 없습니다: {name}"));
        }
    }
    Ok(())
}

type Column = (String, bool, Option<String>, i64, i64);
type IndexColumn = (Option<String>, String, bool);

fn unique_indexes(db: &Connection, table: &str) -> Result<BTreeSet<Vec<IndexColumn>>, String> {
    let mut statement = db
        .prepare("SELECT name FROM pragma_index_list(?) WHERE \"unique\"=1 AND partial=0")
        .map_err(|err| err.to_string())?;
    let names = statement
        .query_map([table], |row| row.get::<_, String>(0))
        .map_err(|err| err.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|err| err.to_string())?;
    let mut indexes = BTreeSet::new();
    for name in names {
        let mut statement = db.prepare(
            "SELECT name,coll,\"desc\" FROM pragma_index_xinfo(?) WHERE \"key\"=1 ORDER BY seqno"
        ).map_err(|err| err.to_string())?;
        let columns = statement
            .query_map([name], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .map_err(|err| err.to_string())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|err| err.to_string())?;
        indexes.insert(columns);
    }
    Ok(indexes)
}

fn columns(db: &Connection, table: &str) -> Result<BTreeMap<String, Column>, String> {
    let mut statement = db
        .prepare("SELECT name,type,\"notnull\",dflt_value,pk,hidden FROM pragma_table_xinfo(?)")
        .map_err(|err| err.to_string())?;
    let rows = statement
        .query_map([table], |row| {
            Ok((
                row.get(0)?,
                (
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ),
            ))
        })
        .map_err(|err| err.to_string())?;
    rows.collect::<rusqlite::Result<_>>()
        .map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{atomic::AtomicBool, Arc, Mutex},
        time::{SystemTime, UNIX_EPOCH},
    };

    #[tokio::test]
    async fn database_info_uses_live_version_and_newest_database_or_wal_time() {
        let root = std::env::temp_dir().join(format!(
            "cash-flow-database-info-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let path = root.join("live.sqlite");
        let db = crate::storage::open_db(&path).unwrap();
        let state = AppState {
            db: Arc::new(Mutex::new(db)),
            unlocked: Arc::new(AtomicBool::new(true)),
        };
        let read = |response: Response| async move {
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            serde_json::from_slice::<serde_json::Value>(&body).unwrap()
        };
        let info = read(database_info(State(state.clone())).await).await;
        assert_eq!(info["version"], 3);
        let db_time = fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(
            info["modified"],
            DateTime::<Local>::from(db_time).to_rfc3339()
        );

        {
            let db = state.db.lock().unwrap();
            db.pragma_update(None, "journal_mode", "WAL").unwrap();
            db.execute_batch("PRAGMA user_version=9;").unwrap();
        }
        let wal = root.join("live.sqlite-wal");
        let old = UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        let newer = UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_100);
        for (file, time) in [(&path, old), (&wal, newer)] {
            fs::OpenOptions::new()
                .write(true)
                .open(file)
                .unwrap()
                .set_times(fs::FileTimes::new().set_modified(time))
                .unwrap();
        }
        let info = read(database_info(State(state.clone())).await).await;
        assert_eq!(info["version"], 9);
        assert_eq!(
            info["modified"],
            DateTime::<Local>::from(newer).to_rfc3339()
        );
        fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(newer + std::time::Duration::from_secs(1)))
            .unwrap();
        let info = read(database_info(State(state.clone())).await).await;
        assert_eq!(
            info["modified"],
            DateTime::<Local>::from(newer + std::time::Duration::from_secs(1)).to_rfc3339()
        );
        drop(state);
        fs::remove_file(path).unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn restore_stages_verified_selection_and_preserves_latest_live_data() {
        let root = std::env::temp_dir().join(format!(
            "cash-flow-restore-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let backup = root.join("backup");
        fs::create_dir_all(&backup).unwrap();
        let live = root.join("live.sqlite");
        let db = crate::storage::open_db(&live).unwrap();
        db.pragma_update(None, "journal_mode", "WAL").unwrap();
        let source_directory = backup.join("20261204_1200");
        fs::create_dir(&source_directory).unwrap();
        let source = source_directory.join("cashflow.sqlite");
        db.backup(rusqlite::MAIN_DB, &source, rusqlite::backup::NO_PROGRESS)
            .unwrap();
        let metadata = fs::metadata(&source).unwrap();
        let selection = FileSelection {
            name: "20261204_1200".into(),
            modified: DateTime::<Local>::from(metadata.modified().unwrap()).to_rfc3339(),
            size: metadata.len(),
        };
        let paths = StoragePaths {
            data: root.clone(),
            backup: backup.clone(),
            session_backup_created: Arc::new(AtomicBool::new(false)),
        };
        let mut stale = selection.clone();
        stale.size += 1;
        assert!(stage_restore(&stale, &paths, &db).is_err());
        stale.name = "..\\live.sqlite".into();
        assert!(stage_restore(&stale, &paths, &db).is_err());
        let plan = stage_restore(&selection, &paths, &db).unwrap();
        db.execute(
            "UPDATE settings SET setting_value='18' WHERE setting_key='font_size'",
            [],
        )
        .unwrap();
        db.close().unwrap();
        let wal = root.join("live.sqlite-wal");
        fs::write(&wal, b"unexpected").unwrap();
        assert!(crate::restore_windows::restore(&plan)
            .unwrap_err()
            .contains("보조 파일"));
        assert!(!plan.directory.join("before.sqlite").exists());
        fs::remove_file(wal).unwrap();
        let reader = Connection::open(&live).unwrap();
        reader
            .execute_batch("BEGIN; SELECT * FROM settings;")
            .unwrap();
        assert!(crate::restore_windows::restore(&plan).is_err());
        assert!(!plan.directory.join("before.sqlite").exists());
        drop(reader);
        let original = fs::read(&live).unwrap();
        let expected = fs::read(&source).unwrap();
        crate::restore_windows::restore(&plan).unwrap();
        assert_eq!(
            fs::read(plan.directory.join("before.sqlite")).unwrap(),
            original
        );
        assert_eq!(fs::read(&live).unwrap(), expected);
        let restored = Connection::open(&live).unwrap();
        let value: String = restored
            .query_row(
                "SELECT setting_value FROM settings WHERE setting_key='font_size'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_ne!(value, "18");
        drop(restored);
        let saved = Connection::open(plan.directory.join("before.sqlite")).unwrap();
        let value: String = saved
            .query_row(
                "SELECT setting_value FROM settings WHERE setting_key='font_size'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(value, "18");
        drop(saved);
        for path in [
            &source,
            &live,
            &plan.staged,
            &plan.directory.join("before.sqlite"),
        ] {
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(&plan.directory).unwrap();
        fs::remove_dir_all(&backup).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }

    #[tokio::test]
    async fn management_lists_files_and_deletes_only_unchanged_unprotected_files() {
        let root = std::env::temp_dir().join(format!(
            "cash-flow-backup-management-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let live = root.join("live.sqlite");
        let db = Connection::open(&live).unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        let valid = root.join("custom.sqlite");
        db.backup(rusqlite::MAIN_DB, &valid, rusqlite::backup::NO_PROGRESS)
            .unwrap();
        let incompatible = root.join("other.sqlite");
        db.backup(
            rusqlite::MAIN_DB,
            &incompatible,
            rusqlite::backup::NO_PROGRESS,
        )
        .unwrap();
        Connection::open(&incompatible)
            .unwrap()
            .execute_batch("PRAGMA user_version=4")
            .unwrap();
        let invalid = root.join("notes.txt");
        fs::write(&invalid, b"not a database").unwrap();
        let backup_folder = "20261204_1200";
        let backup_path = root.join(backup_folder).join("cashflow.sqlite");
        fs::create_dir(backup_path.parent().unwrap()).unwrap();
        fs::copy(&valid, &backup_path).unwrap();
        fs::create_dir(root.join("20261104_1200")).unwrap();
        fs::write(root.join("gone.sqlite"), b"will be removed").unwrap();
        fs::remove_file(root.join("gone.sqlite")).unwrap();
        let alias = root.join("live-alias.sqlite");
        fs::hard_link(&live, &alias).unwrap();
        let journal = root.join("live.sqlite-journal");
        fs::write(&journal, b"protected").unwrap();
        let old_time = fs::FileTimes::new()
            .set_modified(UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000));
        fs::OpenOptions::new()
            .write(true)
            .open(&valid)
            .unwrap()
            .set_times(old_time)
            .unwrap();
        let state = AppState {
            db: Arc::new(Mutex::new(db)),
            unlocked: Arc::new(AtomicBool::new(true)),
        };
        let paths = StoragePaths {
            data: root.clone(),
            backup: root.clone(),
            session_backup_created: Arc::new(AtomicBool::new(false)),
        };
        let response = files(State(state.clone()), Extension(paths.clone())).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let listed: Vec<serde_json::Value> = serde_json::from_slice(&body).unwrap();
        assert_eq!(listed.len(), 4);
        let custom = listed
            .iter()
            .find(|f| f["name"] == "custom.sqlite")
            .unwrap();
        assert!(custom["version"].is_null());
        assert!(custom["compatible"].is_null());
        let managed_backup = listed.iter().find(|f| f["name"] == backup_folder).unwrap();
        assert!(managed_backup["version"].is_null());
        assert!(managed_backup["compatible"].is_null());
        let other = listed.iter().find(|f| f["name"] == "other.sqlite").unwrap();
        assert!(other["version"].is_null());
        assert!(other["compatible"].is_null());
        let notes = listed.iter().find(|f| f["name"] == "notes.txt").unwrap();
        assert!(notes["version"].is_null());
        assert!(notes["compatible"].is_null());
        assert!(notes["reason"].is_null());

        let selection = |name: &str, modified: &str, size| FileSelection {
            name: name.into(),
            modified: modified.into(),
            size,
        };
        for (name, size) in [("gone.sqlite", 0), ("20261104_1200", 0)] {
            let response = delete_file(
                State(state.clone()),
                Extension(paths.clone()),
                Json(selection(name, "", size)),
            )
            .await;
            assert_eq!(response.status(), StatusCode::OK);
        }
        let validate = |selection| {
            validate_managed_file(
                State(state.clone()),
                Extension(paths.clone()),
                Json(selection),
            )
        };
        for pair in listed.windows(2) {
            assert!(
                DateTime::parse_from_rfc3339(pair[0]["modified"].as_str().unwrap()).unwrap()
                    >= DateTime::parse_from_rfc3339(pair[1]["modified"].as_str().unwrap()).unwrap()
            );
        }
        let custom_metadata = fs::metadata(&valid).unwrap();
        let custom_modified =
            DateTime::<Local>::from(custom_metadata.modified().unwrap()).to_rfc3339();
        let response = validate(selection(
            "custom.sqlite",
            &custom_modified,
            custom_metadata.len(),
        ))
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let checked: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(checked["version"], 3);
        assert_eq!(checked["compatible"], true);

        let backup_metadata = fs::metadata(&backup_path).unwrap();
        let backup_modified =
            DateTime::<Local>::from(backup_metadata.modified().unwrap()).to_rfc3339();
        let response = validate(selection(
            backup_folder,
            &backup_modified,
            backup_metadata.len(),
        ))
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let checked: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(checked["version"], 3);
        assert_eq!(checked["compatible"], true);

        let incompatible_metadata = fs::metadata(&incompatible).unwrap();
        let incompatible_modified =
            DateTime::<Local>::from(incompatible_metadata.modified().unwrap()).to_rfc3339();
        let response = validate(selection(
            "other.sqlite",
            &incompatible_modified,
            incompatible_metadata.len(),
        ))
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let checked: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(checked["version"], 4);
        assert_eq!(checked["compatible"], false);
        assert!(checked["reason"].as_str().unwrap().contains("버전"));

        let notes_metadata = fs::metadata(&invalid).unwrap();
        let notes_modified =
            DateTime::<Local>::from(notes_metadata.modified().unwrap()).to_rfc3339();
        let response = validate(selection(
            "notes.txt",
            &notes_modified,
            notes_metadata.len(),
        ))
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let checked: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(checked["version"].is_null());
        assert_eq!(checked["compatible"], false);
        assert!(checked["reason"].is_string());

        let modified = notes["modified"].as_str().unwrap();
        let size = notes["size"].as_u64().unwrap();
        for name in ["live.sqlite", "live-alias.sqlite", "live.sqlite-journal"] {
            let metadata = fs::metadata(root.join(name)).unwrap();
            let modified = DateTime::<Local>::from(metadata.modified().unwrap()).to_rfc3339();
            let response = delete_file(
                State(state.clone()),
                Extension(paths.clone()),
                Json(selection(name, &modified, metadata.len())),
            )
            .await;
            assert_ne!(response.status(), StatusCode::OK);
        }
        let response = delete_file(
            State(state.clone()),
            Extension(paths.clone()),
            Json(selection("..\\notes.txt", modified, size)),
        )
        .await;
        assert_ne!(response.status(), StatusCode::OK);
        let response = delete_file(
            State(state.clone()),
            Extension(paths.clone()),
            Json(selection("notes.txt", modified, size + 1)),
        )
        .await;
        assert_ne!(response.status(), StatusCode::OK);
        assert!(invalid.exists());
        let response = delete_file(
            State(state.clone()),
            Extension(paths.clone()),
            Json(selection("notes.txt", modified, size)),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(!invalid.exists());
        let metadata = fs::metadata(&backup_path).unwrap();
        let modified = DateTime::<Local>::from(metadata.modified().unwrap()).to_rfc3339();
        let response = delete_file(
            State(state.clone()),
            Extension(paths.clone()),
            Json(selection(backup_folder, &modified, metadata.len())),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(!backup_path.exists());
        drop(state);
        for path in [valid, incompatible, alias, journal, live] {
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn restore_preparation_revalidates_and_snapshots_current_data() {
        let root = std::env::temp_dir().join(format!(
            "cash-flow-restore-prepare-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let live = root.join("custom.sqlite");
        let db = crate::storage::open_db(&live).unwrap();
        db.pragma_update(None, "journal_mode", "WAL").unwrap();
        db.execute(
            "INSERT INTO ledger(date,title) VALUES('2026-01-01','백업 대상')",
            [],
        )
        .unwrap();
        let source = crate::storage::backup_manual(&db, &root).unwrap();
        let before = fs::read(&source).unwrap();
        db.execute(
            "INSERT INTO ledger(date,title) VALUES('2026-01-02','현재 데이터')",
            [],
        )
        .unwrap();
        db.execute(
            "UPDATE settings SET setting_value='test-lock' WHERE setting_key='app_password'",
            [],
        )
        .unwrap();
        let database = db.path().unwrap().to_owned();
        let state = AppState {
            db: Arc::new(Mutex::new(db)),
            unlocked: Arc::new(AtomicBool::new(true)),
        };
        let paths = StoragePaths {
            data: root.clone(),
            backup: root.clone(),
            session_backup_created: Arc::new(AtomicBool::new(false)),
        };
        let name = source
            .parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let response = restore_target(State(state.clone())).await;
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap()["database"],
            database
        );
        let response = prepare_restore(
            State(state.clone()),
            Extension(paths.clone()),
            Json(RestorePreparation {
                name: name.clone(),
                database: "wrong".into(),
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let response = prepare_restore(
            State(state.clone()),
            Extension(paths.clone()),
            Json(RestorePreparation {
                name: "..\\cashflow-20261204.sqlite".into(),
                database: database.clone(),
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let response = prepare_restore(
            State(state.clone()),
            Extension(paths.clone()),
            Json(RestorePreparation {
                name: "cashflow-20200101.sqlite".into(),
                database: database.clone(),
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            fs::read_dir(&root)
                .unwrap()
                .filter_map(Result::ok)
                .filter(|entry| entry.file_name().to_string_lossy().ends_with("-restore"))
                .count(),
            0
        );
        let response = prepare_restore(
            State(state.clone()),
            Extension(paths),
            Json(RestorePreparation { name, database }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let snapshot = std::path::PathBuf::from(body["snapshot"].as_str().unwrap());
        assert_ne!(snapshot, source);
        assert!(backup_date(
            snapshot
                .parent()
                .unwrap()
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
        )
        .is_none());
        assert_eq!(fs::read(&source).unwrap(), before);
        let copied =
            Connection::open_with_flags(&snapshot, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        assert_eq!(
            copied
                .query_row("SELECT COUNT(*) FROM ledger", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            2
        );
        assert_eq!(
            copied
                .query_row(
                    "SELECT setting_value FROM settings WHERE setting_key='app_password'",
                    [],
                    |row| row.get::<_, String>(0),
                )
                .unwrap(),
            "test-lock"
        );
        drop(copied);
        {
            let db = state.db.lock().unwrap();
            assert_eq!(
                db.query_row("SELECT COUNT(*) FROM ledger", [], |row| row
                    .get::<_, i64>(0))
                    .unwrap(),
                2
            );
            crate::storage::backup_db(&db, &root).unwrap();
        }
        assert!(snapshot.exists());
        drop(state);
        for path in [&source, &snapshot, &live] {
            for suffix in ["-wal", "-shm"] {
                let sidecar = std::path::PathBuf::from(format!("{}{suffix}", path.display()));
                if sidecar.exists() {
                    fs::remove_file(sidecar).unwrap();
                }
            }
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn validates_a_wal_source_snapshot_without_creating_sidecars() {
        let root = std::env::temp_dir().join(format!(
            "cash-flow-wal-validate-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let live = root.join("live.sqlite");
        let db = crate::storage::open_db(&live).unwrap();
        db.pragma_update(None, "journal_mode", "WAL").unwrap();
        db.execute(
            "INSERT INTO ledger(date,title,memo) VALUES('2026-01-01','wal','기록')",
            [],
        )
        .unwrap();
        let backup = crate::storage::backup_manual(&db, &root).unwrap();
        let before = fs::read(&backup).unwrap();
        validate_file(&backup, live.to_str()).unwrap();
        assert_eq!(fs::read(&backup).unwrap(), before);
        assert!(!Path::new(&format!("{}-wal", backup.display())).exists());
        assert!(!Path::new(&format!("{}-shm", backup.display())).exists());
        drop(db);
        fs::remove_file(backup).unwrap();
        fs::remove_file(live).unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn backup_validation_checks_schema_and_never_changes_original() {
        let root = std::env::temp_dir().join(format!(
            "cash-flow-검증 #%-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let valid = root.join("cashflow-20261204.sqlite");
        let db = Connection::open(&valid).unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        drop(db);
        let before = fs::read(&valid).unwrap();
        validate_file(&valid, None).unwrap();
        assert_eq!(before, fs::read(&valid).unwrap());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        assert!(validate_file(&valid, valid.to_str())
            .unwrap_err()
            .contains("사용 중"));

        let alias = root.join("cashflow-manual-20261204-120000.sqlite");
        fs::hard_link(&valid, &alias).unwrap();
        assert!(validate_file(&alias, valid.to_str())
            .unwrap_err()
            .contains("사용 중"));
        let wal = root.join("cashflow-20261204.sqlite-wal");
        fs::write(&wal, b"keep").unwrap();
        assert!(validate_file(&valid, None).unwrap_err().contains("WAL"));
        assert_eq!(fs::read(&wal).unwrap(), b"keep");
        fs::remove_file(wal).unwrap();
        fs::remove_file(alias).unwrap();

        let bad = root.join("cashflow-20261203.sqlite");
        fs::copy(&valid, &bad).unwrap();
        let db = Connection::open(&bad).unwrap();
        db.execute_batch(
            "PRAGMA user_version=2; DROP TABLE transaction_links;
             ALTER TABLE recurring_rules DROP COLUMN business_day_adjustment",
        )
        .unwrap();
        drop(db);
        validate_file(&bad, None).unwrap();
        let db = Connection::open(&bad).unwrap();
        db.execute_batch("DROP TABLE holidays").unwrap();
        drop(db);
        let old_backup = fs::read(&bad).unwrap();
        validate_file(&bad, None).unwrap();
        assert_eq!(fs::read(&bad).unwrap(), old_backup);
        let migrated = crate::storage::open_db(&bad).unwrap();
        assert!(
            migrated
                .query_row("SELECT COUNT(*) FROM holidays", [], |row| row
                    .get::<_, i64>(0))
                .unwrap()
                > 0
        );
        drop(migrated);
        fs::copy(&valid, &bad).unwrap();
        let db = Connection::open(&bad).unwrap();
        db.execute_batch("PRAGMA user_version=4").unwrap();
        drop(db);
        assert!(validate_file(&bad, None).unwrap_err().contains("버전"));
        let db = Connection::open(&bad).unwrap();
        db.execute_batch("PRAGMA user_version=2; DROP TABLE ledger")
            .unwrap();
        drop(db);
        assert!(validate_file(&bad, None)
            .unwrap_err()
            .contains("필수 테이블"));
        fs::copy(&valid, &bad).unwrap();
        let db = Connection::open(&bad).unwrap();
        db.execute_batch(
            "DROP TABLE item_templates; CREATE TABLE item_templates(id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL);",
        ).unwrap();
        drop(db);
        assert!(validate_file(&bad, None).unwrap_err().contains("고유 제약"));
        fs::copy(&valid, &bad).unwrap();
        let db = Connection::open(&bad).unwrap();
        db.execute_batch("ALTER TABLE ledger ADD COLUMN required_extra TEXT NOT NULL")
            .unwrap();
        drop(db);
        assert!(validate_file(&bad, None)
            .unwrap_err()
            .contains("추가 필수 열"));
        fs::write(&bad, b"not sqlite").unwrap();
        assert!(validate_file(&bad, None).is_err());
        assert_eq!(before, fs::read(&valid).unwrap());

        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        let state = AppState {
            db: Arc::new(Mutex::new(db)),
            unlocked: Arc::new(AtomicBool::new(true)),
        };
        let paths = StoragePaths {
            data: root.clone(),
            backup: root.clone(),
            session_backup_created: Arc::new(AtomicBool::new(false)),
        };
        let unrelated = root.join("unrelated.sqlite");
        fs::write(&unrelated, b"keep").unwrap();
        let listed_backup = root.join("20261204_1200");
        fs::create_dir(&listed_backup).unwrap();
        let listed_valid = listed_backup.join("cashflow.sqlite");
        fs::copy(&valid, &listed_valid).unwrap();
        let earlier_backup = root.join("20261203_1200");
        fs::create_dir(&earlier_backup).unwrap();
        fs::copy(&valid, earlier_backup.join("cashflow.sqlite")).unwrap();
        let old_time = std::fs::FileTimes::new()
            .set_modified(UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000));
        fs::OpenOptions::new()
            .write(true)
            .open(&listed_valid)
            .unwrap()
            .set_times(old_time)
            .unwrap();
        let response = validate(
            State(state.clone()),
            Extension(paths.clone()),
            Json(BackupSelection {
                name: "..\\cashflow-20261204.sqlite".into(),
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let response = list(State(state), Extension(paths)).await;
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let listed: Vec<serde_json::Value> = serde_json::from_slice(&body).unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0]["name"], "20261203_1200");
        assert_eq!(listed[1]["name"], "20261204_1200");
        assert_eq!(listed[1]["size"].as_u64().unwrap(), before.len() as u64);

        let live_state = AppState {
            db: Arc::new(Mutex::new(Connection::open(&listed_valid).unwrap())),
            unlocked: Arc::new(AtomicBool::new(true)),
        };
        let paths = StoragePaths {
            data: root.clone(),
            backup: root.clone(),
            session_backup_created: Arc::new(AtomicBool::new(false)),
        };
        let response = list(State(live_state), Extension(paths)).await;
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let listed: Vec<serde_json::Value> = serde_json::from_slice(&body).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["name"], "20261203_1200");

        fs::remove_file(valid).unwrap();
        fs::remove_file(bad).unwrap();
        fs::remove_file(unrelated).unwrap();
        fs::remove_dir_all(root).unwrap();
    }
}
