#![cfg_attr(windows, windows_subsystem = "windows")]

mod legacy;
#[allow(dead_code)]
mod single_instance;
#[allow(dead_code)]
mod storage;

use rfd::FileDialog;
use std::{
    error::Error,
    path::Path,
    sync::{Arc, Mutex},
};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{
            MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONWARNING, MB_OK, MB_YESNO,
            MESSAGEBOX_RESULT, MESSAGEBOX_STYLE,
        },
    },
};

fn message(
    text: &str,
    title: &str,
    style: MESSAGEBOX_STYLE,
) -> Result<MESSAGEBOX_RESULT, Box<dyn Error>> {
    let text: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    let result = unsafe {
        MessageBoxW(
            HWND::default(),
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            style,
        )
    };
    if result.0 == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(result)
}

fn import(folder: &Path, path: &Path, backup_directory: &Path) -> Result<(), Box<dyn Error>> {
    let connection = storage::open_db(path)
        .map_err(|err| format!("데이터 열기 실패 ({}): {err}", path.display()))?;
    storage::backup_before_import(&connection, backup_directory)
        .map_err(|err| format!("가져오기 전 백업 실패: {err}"))?;
    let db = Arc::new(Mutex::new(connection));
    legacy::import_legacy(folder, &db)
}

fn has_mdb(folder: &Path) -> Result<bool, Box<dyn Error>> {
    for entry in std::fs::read_dir(folder)? {
        if entry?
            .path()
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mdb"))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn run() -> Result<(), Box<dyn Error>> {
    let _instance = single_instance::try_acquire()?
        .ok_or("가계부 또는 가져오기 프로그램이 실행 중입니다. 종료한 뒤 다시 시도해 주세요.")?;
    let Some(folder) = FileDialog::new()
        .set_title("예전 가계부 폴더 선택")
        .pick_folder()
    else {
        return Ok(());
    };
    if !has_mdb(&folder)? {
        return Err("선택한 폴더에 MDB 파일이 있어야 합니다.".into());
    }
    let confirmed = message(
        "예전 가계부를 가져오면 현재 데이터가 모두 삭제되고 선택한 자료로 대체됩니다.\n먼저 현재 데이터 백업을 만들고 계속하시겠습니까?",
        "예전 가계부 가져오기",
        MB_ICONWARNING | MB_YESNO | MB_DEFBUTTON2,
    )? == IDYES;
    if !confirmed {
        return Ok(());
    }
    let directory = storage::executable_directory()?;
    let path = storage::application_db_path(&directory)?;
    import(&folder, &path, &directory.join("backup"))?;
    message("예전 가계부를 가져왔습니다.", "가져오기 완료", MB_OK)
        .map_err(|err| format!("가져오기는 완료되었지만 완료 메시지 표시 실패: {err}"))?;
    Ok(())
}

fn main() {
    if let Err(err) = run() {
        let text = format!("가져오기 프로그램 오류:\n{err}");
        if let Err(dialog_error) = message(&text, "가져오기 오류", MB_ICONERROR | MB_OK) {
            eprintln!("{text}\n오류 대화상자 표시 실패: {dialog_error}");
        }
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn import_folder_needs_mdb_but_not_script() -> Result<(), Box<dyn Error>> {
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let folder = std::env::temp_dir().join(format!(
            "cash-flow-import-folder-test-{}-{timestamp}",
            std::process::id()
        ));
        std::fs::create_dir(&folder)?;
        std::fs::write(folder.join("mdb.sh"), "")?;
        assert!(!has_mdb(&folder)?);
        std::fs::remove_file(folder.join("mdb.sh"))?;
        std::fs::write(folder.join("homemaster.MDB"), "")?;
        assert!(has_mdb(&folder)?);
        std::fs::remove_dir_all(&folder)?;
        assert!(has_mdb(&folder).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "requires the example MDB files"]
    fn import_executable_backs_up_before_replacing_data() -> Result<(), Box<dyn Error>> {
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let root = std::env::temp_dir().join(format!(
            "cash-flow-import-test-{}-{timestamp}",
            std::process::id()
        ));
        let path = root.join("data").join("cashflow.sqlite");
        let backup_directory = root.join("backup");
        let db = storage::open_db(&path)?;
        db.execute(
            "INSERT INTO ledger(date, title, income) VALUES('2026-01-01', 'before import', 42)",
            [],
        )?;
        db.execute_batch(
            "CREATE TRIGGER reject_import BEFORE INSERT ON ledger
             BEGIN SELECT RAISE(FAIL,'test import failure'); END;",
        )?;
        drop(db);
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("example");
        assert!(import(&folder, &path, &backup_directory).is_err());
        let db = Connection::open(&path)?;
        let income: i64 = db.query_row(
            "SELECT income FROM ledger WHERE title='before import'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(income, 42);
        db.execute_batch("DROP TRIGGER reject_import")?;
        drop(db);
        import(&folder, &path, &backup_directory)?;
        let db = Connection::open(&path)?;
        let remaining: i64 = db.query_row(
            "SELECT COUNT(*) FROM ledger WHERE title='before import'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(remaining, 0);
        let backup = std::fs::read_dir(&backup_directory)?
            .next()
            .unwrap()?
            .path();
        let backup_db = Connection::open(backup)?;
        let income: i64 = backup_db.query_row(
            "SELECT income FROM ledger WHERE title='before import'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(income, 42);
        drop(backup_db);
        drop(db);
        std::fs::remove_dir_all(root)?;
        Ok(())
    }
}
