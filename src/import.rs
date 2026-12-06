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
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::windows::{IconExtWindows, WindowExtWindows},
    window::{Icon, WindowBuilder},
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
use wry::{WebContext, WebViewBuilder};

enum ImportEvent {
    Ready,
    Progress(u8, &'static str),
    Finished(Result<(), String>),
}

fn message(
    owner: HWND,
    text: &str,
    title: &str,
    style: MESSAGEBOX_STYLE,
) -> Result<MESSAGEBOX_RESULT, Box<dyn Error>> {
    let text: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    let result = unsafe {
        MessageBoxW(
            Some(owner),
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

fn import(
    folder: &Path,
    path: &Path,
    backup_directory: &Path,
    progress: &mut impl FnMut(u8, &'static str),
) -> Result<(), Box<dyn Error>> {
    progress(0, "데이터베이스 여는 중");
    let connection = storage::open_db(path)
        .map_err(|err| format!("데이터 열기 실패 ({}): {err}", path.display()))?;
    progress(1, "가져오기 전 백업 중");
    storage::backup_before_import(&connection, backup_directory)
        .map_err(|err| format!("가져오기 전 백업 실패: {err}"))?;
    let db = Arc::new(Mutex::new(connection));
    legacy::import_legacy(folder, &db, progress)?;
    progress(18, "가져오기 완료");
    Ok(())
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
    let instance = single_instance::try_acquire()?
        .ok_or("가계부 또는 가져오기 프로그램이 실행 중입니다. 종료한 뒤 다시 시도해야 합니다.")?;
    let event_loop = EventLoopBuilder::<ImportEvent>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title("예전 가계부 가져오기")
        .with_inner_size(LogicalSize::new(520.0, 210.0))
        .with_resizable(false)
        .with_window_icon(Some(Icon::from_resource(1, None)?))
        .build(&event_loop)?;
    let hwnd = HWND(window.hwnd() as *mut _);
    single_instance::mark_window(hwnd)?;
    let data_directory = dirs::data_local_dir()
        .ok_or("로컬 앱 데이터 폴더를 찾을 수 없습니다.")?
        .join("CashFlowRust")
        .join("WebView2");
    let mut web_context = WebContext::new(Some(data_directory));
    let proxy = event_loop.create_proxy();
    let ready_proxy = proxy.clone();
    let webview = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_ipc_handler(move |request| {
            if request.body() == "ready" {
                if let Err(err) = ready_proxy.send_event(ImportEvent::Ready) {
                    eprintln!("가져오기 창 준비 알림 실패: {err}");
                }
            }
        })
        .with_html(include_str!("../web/import.html"))
        .build(&window)?;
    let mut importing = false;
    let mut started = false;
    let mut progress_error_shown = false;
    event_loop.run(move |event, _, control_flow| {
        let _ = (&instance, &web_context);
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(ImportEvent::Ready) if !started => {
                started = true;
                let result = (|| -> Result<bool, Box<dyn Error>> {
                    let Some(folder) = FileDialog::new()
                        .set_title("예전 가계부 폴더 선택")
                        .set_parent(&window)
                        .pick_folder()
                    else {
                        return Ok(false);
                    };
                    if !has_mdb(&folder)? {
                        return Err("선택한 폴더에 MDB 파일이 있어야 합니다.".into());
                    }
                    if message(
                        hwnd,
                        "예전 가계부를 가져오면 현재 데이터가 모두 삭제되고\n선택한 자료로 대체됩니다.\n예전 가계부 데이터는 안전해\n먼저 현재 데이터 백업을 만들고 계속할까요?",
                        "예전 가계부 가져오기",
                        MB_ICONWARNING | MB_YESNO | MB_DEFBUTTON2,
                    )? != IDYES {
                        return Ok(false);
                    }
                    let worker_proxy = proxy.clone();
                    std::thread::Builder::new().name("cash-flow-import".into()).spawn(move || {
                        let mut progress = |value, status| {
                            if let Err(err) = worker_proxy.send_event(ImportEvent::Progress(value, status)) {
                                eprintln!("가져오기 진행 상황 표시 실패: {err}");
                            }
                        };
                        progress(0, "데이터 경로 확인 중");
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            (|| -> Result<(), Box<dyn Error>> {
                                let directories = storage::application_directories(&storage::executable_directory()?)?;
                                let path = storage::application_db_path(&directories)?;
                                import(&folder, &path, &directories.backup, &mut progress)
                            })()
                        }));
                        let result = match result {
                            Ok(result) => result.map_err(|err| err.to_string()),
                            Err(panic) => {
                                let detail = panic.downcast_ref::<String>().map(String::as_str)
                                    .or_else(|| panic.downcast_ref::<&str>().copied())
                                    .unwrap_or("알 수 없는 오류");
                                Err(format!("가져오기 중 예상치 못한 오류가 발생했습니다: {detail}"))
                            }
                        };
                        if let Err(err) = worker_proxy.send_event(ImportEvent::Finished(result)) {
                            eprintln!("가져오기 완료 알림 실패: {err}");
                        }
                    })?;
                    Ok(true)
                })();
                match result {
                    Ok(true) => importing = true,
                    Ok(false) => *control_flow = ControlFlow::Exit,
                    Err(err) => {
                        if let Err(dialog_error) = message(hwnd, &format!("가져오기 프로그램 오류:\n{err}"), "가져오기 오류", MB_ICONERROR | MB_OK) {
                            eprintln!("오류 대화상자 표시 실패: {dialog_error}");
                        }
                        *control_flow = ControlFlow::ExitWithCode(1);
                    }
                }
            }
            Event::UserEvent(ImportEvent::Progress(value, status)) => {
                let status = serde_json::to_string(status).expect("status is valid JSON");
                if let Err(err) = webview.evaluate_script(&format!("setProgress({value}, {status})")) {
                    if !progress_error_shown {
                        progress_error_shown = true;
                        let text = format!("진행 상황을 표시하지 못했습니다. 가져오기는 계속 진행됩니다.\n{err}");
                        if let Err(dialog_error) = message(hwnd, &text, "가져오기 오류", MB_ICONERROR | MB_OK) {
                            eprintln!("{text}\n오류 대화상자 표시 실패: {dialog_error}");
                        }
                    }
                }
            }
            Event::UserEvent(ImportEvent::Finished(result)) => {
                importing = false;
                let (text, title, style, exit_code) = match result {
                    Ok(()) => ("예전 가계부를 가져왔습니다.".to_owned(), "가져오기 완료", MB_OK, 0),
                    Err(err) => (format!("가져오기 프로그램 오류:\n{err}"), "가져오기 오류", MB_ICONERROR | MB_OK, 1),
                };
                if let Err(err) = message(hwnd, &text, title, style) {
                    eprintln!("가져오기 결과 대화상자 표시 실패: {err}");
                }
                *control_flow = ControlFlow::ExitWithCode(exit_code);
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                if importing {
                    if let Err(err) = message(hwnd, "가져오는 중에는 종료할 수 없습니다.", "예전 가계부 가져오기", MB_OK) {
                        eprintln!("가져오기 상태 알림 실패: {err}");
                    }
                } else {
                    *control_flow = ControlFlow::Exit;
                }
            }
            Event::LoopDestroyed => single_instance::unmark_window(hwnd),
            _ => {}
        }
    })
}

fn main() {
    if let Err(err) = run() {
        let text = format!("가져오기 프로그램 오류:\n{err}");
        if let Err(dialog_error) = message(
            HWND::default(),
            &text,
            "가져오기 오류",
            MB_ICONERROR | MB_OK,
        ) {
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
        let mut failed_progress = Vec::new();
        assert!(import(&folder, &path, &backup_directory, &mut |value, _| {
            failed_progress.push(value);
        })
        .is_err());
        assert_eq!(failed_progress, (0..=12).collect::<Vec<_>>());
        let db = Connection::open(&path)?;
        let income: i64 = db.query_row(
            "SELECT income FROM ledger WHERE title='before import'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(income, 42);
        db.execute_batch(
            "DROP TRIGGER reject_import;
             CREATE TABLE test_parent (id INTEGER PRIMARY KEY);
             CREATE TABLE test_child (id INTEGER REFERENCES test_parent(id) DEFERRABLE INITIALLY DEFERRED);
             CREATE TRIGGER reject_import_at_commit AFTER INSERT ON ledger
             BEGIN INSERT INTO test_child VALUES(1); END;",
        )?;
        drop(db);
        let mut commit_progress = Vec::new();
        assert!(import(&folder, &path, &backup_directory, &mut |value, _| {
            commit_progress.push(value);
        })
        .is_err());
        assert_eq!(commit_progress, (0..=17).collect::<Vec<_>>());
        let db = Connection::open(&path)?;
        let income: i64 = db.query_row(
            "SELECT income FROM ledger WHERE title='before import'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(income, 42);
        db.execute_batch(
            "DROP TRIGGER reject_import_at_commit; DROP TABLE test_child; DROP TABLE test_parent;",
        )?;
        drop(db);
        let mut completed_progress = Vec::new();
        import(&folder, &path, &backup_directory, &mut |value, _| {
            completed_progress.push(value);
        })?;
        assert_eq!(completed_progress, (0..=18).collect::<Vec<_>>());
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
        let backup_db = Connection::open(backup.join("cashflow.sqlite"))?;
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
