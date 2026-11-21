use crate::{
    legacy::import_legacy,
    menu::{
        install_application_menu, install_menu_handler, menu_script, menu_text, MENU_EXIT,
        MENU_IMPORT,
    },
    single_instance,
    storage::{backup_before_import, backup_db, Db},
};
use rfd::FileDialog;
use rusqlite::OptionalExtension;
use std::{
    cell::RefCell,
    collections::VecDeque,
    net::SocketAddr,
    path::{Path as FsPath, PathBuf},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use tao::{
    dpi::PhysicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::windows::{IconExtWindows, WindowBuilderExtWindows, WindowExtWindows},
    window::{Icon, WindowBuilder},
};
use webview2_com::{
    AcceleratorKeyPressedEventHandler, CoTaskMemPWSTR,
    Microsoft::Web::WebView2::Win32::{
        ICoreWebView2ScriptDialogOpeningEventArgs, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
        COREWEBVIEW2_KEY_EVENT_KIND_KEY_UP, COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC,
        COREWEBVIEW2_SCRIPT_DIALOG_KIND_ALERT, COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD,
        COREWEBVIEW2_SCRIPT_DIALOG_KIND_CONFIRM,
    },
    ScriptDialogOpeningEventHandler,
};
use windows::{
    core::{PCWSTR, PWSTR},
    Win32::{
        Foundation::HWND,
        UI::Input::KeyboardAndMouse::VK_F5,
        UI::WindowsAndMessaging::{
            MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONQUESTION, MB_ICONWARNING,
            MB_OK, MB_YESNO,
        },
    },
};
use wry::{WebContext, WebViewBuilder, WebViewExtWindows};

const OPEN_CALCULATOR: usize = 2000;
const OPEN_SCRIPT_DIALOG: usize = 2001;

fn show_script_dialog(
    args: &ICoreWebView2ScriptDialogOpeningEventArgs,
    hwnd: HWND,
) -> windows::core::Result<()> {
    let mut kind = COREWEBVIEW2_SCRIPT_DIALOG_KIND_ALERT;
    let mut message = PWSTR::null();
    unsafe {
        args.Kind(&mut kind)?;
        args.Message(&mut message)?;
        let message = CoTaskMemPWSTR::from(message);
        let text = if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD {
            menu_text("이 페이지를 떠나시겠습니까?")
        } else {
            menu_text(&message.to_string())
        };
        let (title, flags) = if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_ALERT {
            ("알림", MB_OK)
        } else if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_CONFIRM
            || kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD
        {
            ("확인", MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2)
        } else {
            let title = menu_text("대화상자 오류");
            let text = menu_text("입력 대화상자는 지원하지 않습니다.");
            MessageBoxW(
                hwnd,
                PCWSTR(text.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_OK | MB_ICONERROR,
            );
            return Ok(());
        };
        let title = menu_text(title);
        let result = MessageBoxW(hwnd, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), flags);
        if result.0 == 0 {
            return Err(windows::core::Error::from_win32());
        }
        if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_ALERT || result == IDYES {
            args.Accept()?;
        }
    }
    Ok(())
}

fn should_confirm_exit(db: &Db) -> Result<bool, String> {
    let db = db
        .lock()
        .map_err(|_| "데이터베이스 잠금에 실패했습니다.".to_owned())?;
    let value: Option<String> = db
        .query_row(
            "SELECT setting_value FROM settings WHERE setting_key='confirm_exit'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| err.to_string())?;
    match value.as_deref() {
        None | Some("yes") => Ok(true),
        Some("no") => Ok(false),
        Some(_) => Err("종료 확인 설정이 올바르지 않습니다.".to_owned()),
    }
}

fn confirm_exit(db: &Db, hwnd: HWND) -> bool {
    match should_confirm_exit(db) {
        Ok(false) => return true,
        Ok(true) => {}
        Err(err) => {
            let text = menu_text(&format!("종료 확인 설정을 읽지 못했습니다: {err}"));
            let title = menu_text("종료 오류");
            unsafe {
                MessageBoxW(
                    hwnd,
                    PCWSTR(text.as_ptr()),
                    PCWSTR(title.as_ptr()),
                    MB_ICONERROR | MB_OK,
                );
            }
            return false;
        }
    }
    let text = menu_text("종료할까요?");
    let title = menu_text("종료 확인");
    unsafe {
        MessageBoxW(
            hwnd,
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
        ) == IDYES
    }
}

fn backup_on_exit(db: &Db, directory: &FsPath, hwnd: HWND) -> bool {
    let result = db
        .lock()
        .map_err(|_| "데이터베이스 잠금에 실패했습니다.".to_owned())
        .and_then(|db| backup_db(&db, directory).map_err(|err| err.to_string()));
    if let Err(err) = result {
        let text = menu_text(&format!(
            "백업에 실패했습니다: {}\n{err}\n원본 데이터는 그대로 저장되어 있습니다.\n백업 없이 종료하시겠습니까?",
            directory.display()
        ));
        let title = menu_text("백업 오류");
        return unsafe {
            MessageBoxW(
                hwnd,
                PCWSTR(text.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_YESNO | MB_ICONERROR,
            ) == IDYES
        };
    }
    true
}

fn has_mdb(folder: &FsPath) -> bool {
    std::fs::read_dir(folder)
        .map(|entries| {
            entries.flatten().any(|entry| {
                entry
                    .path()
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("mdb"))
            })
        })
        .unwrap_or(false)
}

fn import_legacy_from_dialog(db: &Db, backup_directory: &FsPath, hwnd: HWND) {
    let Some(folder) = FileDialog::new()
        .set_title("예전 가계부 폴더 선택")
        .pick_folder()
    else {
        return;
    };
    if has_mdb(&folder) == false {
        let text = menu_text("선택한 폴더에 MDB 파일이 있어야 합니다.");
        let title = menu_text("가져오기 오류");
        unsafe {
            MessageBoxW(
                hwnd,
                PCWSTR(text.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_ICONERROR | MB_OK,
            );
        }
        return;
    }
    let warning = menu_text("예전 가계부를 가져오면 현재 데이터가 모두 삭제되고 선택한 자료로 대체됩니다.\n먼저 현재 데이터 백업을 만들고 계속하시겠습니까?");
    let title = menu_text("예전 가계부 가져오기");
    let approved = unsafe {
        MessageBoxW(
            hwnd,
            PCWSTR(warning.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_ICONWARNING | MB_YESNO,
        ) == IDYES
    };
    if !approved {
        return;
    }
    let result = db
        .lock()
        .map_err(|_| "데이터베이스 잠금에 실패했습니다.".to_owned())
        .and_then(|connection| {
            backup_before_import(&connection, backup_directory)
                .map(|_| ())
                .map_err(|err| err.to_string())
        })
        .and_then(|_| import_legacy(&folder, db).map_err(|err| err.to_string()));
    let (text, flags, title) = match result {
        Ok(()) => (
            "예전 가계부를 가져왔습니다.".to_owned(),
            MB_OK,
            "가져오기 완료",
        ),
        Err(err) => (
            format!("예전 가계부 가져오기에 실패했습니다:\n{err}"),
            MB_ICONERROR | MB_OK,
            "가져오기 오류",
        ),
    };
    let text = menu_text(&text);
    let title = menu_text(title);
    unsafe {
        MessageBoxW(hwnd, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), flags);
    }
}

pub(crate) fn run(
    addr: SocketAddr,
    db: Db,
    backup_directory: PathBuf,
    unlocked: Arc<AtomicBool>,
) -> Result<(), Box<dyn std::error::Error>> {
    let event_loop = EventLoopBuilder::<usize>::with_user_event().build();
    // winresource::set_icon embeds the application icon as resource 1.
    let window_icon = Icon::from_resource(1, None)?;
    let taskbar_icon = Icon::from_resource(1, Some(PhysicalSize::new(256, 256)))?;
    let window = WindowBuilder::new()
        .with_title("Cash Flow")
        .with_inner_size(tao::dpi::LogicalSize::new(1280.0, 820.0))
        .with_window_icon(Some(window_icon))
        .with_taskbar_icon(Some(taskbar_icon))
        .build(&event_loop)?;
    install_application_menu(&window)?;
    install_menu_handler(&window, event_loop.create_proxy())?;
    let hwnd = HWND(window.hwnd() as *mut _);
    single_instance::mark_window(hwnd)?;
    let url = format!("http://{addr}/");
    let data_directory = dirs::data_local_dir()
        .ok_or("로컬 앱 데이터 폴더를 찾을 수 없습니다.")?
        .join("CashFlowRust")
        .join("WebView2");
    let mut web_context = WebContext::new(Some(data_directory));
    let proxy = event_loop.create_proxy();
    let ipc_authority = addr.to_string();
    let webview = WebViewBuilder::new(&window)
        .with_web_context(&mut web_context)
        .with_url(&url)
        .with_clipboard(true)
        .with_ipc_handler(move |request| {
            if request.uri().scheme_str() == Some("http")
                && request.uri().authority().map(|value| value.as_str())
                    == Some(ipc_authority.as_str())
                && request.body() == "open-calculator"
            {
                if let Err(err) = proxy.send_event(OPEN_CALCULATOR) {
                    let text = menu_text(&format!("계산기 실행 요청에 실패했습니다: {err}"));
                    let title = menu_text("계산기 오류");
                    unsafe {
                        MessageBoxW(
                            hwnd,
                            PCWSTR(text.as_ptr()),
                            PCWSTR(title.as_ptr()),
                            MB_ICONERROR | MB_OK,
                        );
                    }
                }
            }
        })
        .build()?;
    let f5_handler = AcceleratorKeyPressedEventHandler::create(Box::new(|_, args| {
        if let Some(args) = args {
            let mut virtual_key = 0;
            let mut key_event_kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_UP;
            unsafe {
                args.VirtualKey(&mut virtual_key)?;
                args.KeyEventKind(&mut key_event_kind)?;
                if virtual_key == u32::from(VK_F5.0)
                    && key_event_kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                {
                    args.SetHandled(true)?;
                }
            }
        }
        Ok(())
    }));
    let mut _f5_handler_token = Default::default();
    unsafe {
        webview
            .controller()
            .add_AcceleratorKeyPressed(&f5_handler, &mut _f5_handler_token)?;
    }
    let script_dialogs = Rc::new(RefCell::new(VecDeque::new()));
    let queued_dialogs = Rc::clone(&script_dialogs);
    let dialog_proxy = event_loop.create_proxy();
    let dialog_handler = ScriptDialogOpeningEventHandler::create(Box::new(move |_, args| {
        if let Some(args) = args {
            let deferral = unsafe { args.GetDeferral()? };
            queued_dialogs.borrow_mut().push_back((args, deferral));
            if let Err(err) = dialog_proxy.send_event(OPEN_SCRIPT_DIALOG) {
                eprintln!("대화상자 실행 요청 실패: {err}");
                if let Some((_, deferral)) = queued_dialogs.borrow_mut().pop_back() {
                    unsafe { deferral.Complete()? };
                }
            }
        }
        Ok(())
    }));
    let mut _dialog_handler_token = Default::default();
    unsafe {
        let core = webview.controller().CoreWebView2()?;
        core.add_ScriptDialogOpening(&dialog_handler, &mut _dialog_handler_token)?;
        core.Settings()?.SetAreDefaultScriptDialogsEnabled(false)?;
    }
    event_loop.run(move |event, _, control_flow| {
        let _ = &web_context;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow =
                    if confirm_exit(&db, hwnd) && backup_on_exit(&db, &backup_directory, hwnd) {
                        ControlFlow::Exit
                    } else {
                        ControlFlow::Wait
                    };
            }
            Event::UserEvent(command) => {
                if command == MENU_EXIT {
                    *control_flow = if confirm_exit(&db, hwnd)
                        && backup_on_exit(&db, &backup_directory, hwnd)
                    {
                        ControlFlow::Exit
                    } else {
                        ControlFlow::Wait
                    };
                } else if command == OPEN_SCRIPT_DIALOG {
                    let dialog = script_dialogs.borrow_mut().pop_front();
                    if let Some((args, deferral)) = dialog {
                        if let Err(err) = show_script_dialog(&args, hwnd) {
                            eprintln!("대화상자 표시 실패: {err}");
                        }
                        if let Err(err) = unsafe { deferral.Complete() } {
                            eprintln!("대화상자 완료 실패: {err}");
                        }
                        // Restore keyboard focus after the native dialog closes.
                        if let Err(err) = unsafe {
                            webview
                                .controller()
                                .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)
                        } {
                            eprintln!("대화상자 후 포커스 복구 실패: {err}");
                        }
                    }
                    *control_flow = ControlFlow::Wait;
                } else if !unlocked.load(Ordering::Acquire) {
                    let text = menu_text("비밀번호를 먼저 입력해 주세요.");
                    let title = menu_text("잠금");
                    unsafe {
                        MessageBoxW(hwnd, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK);
                    }
                    *control_flow = ControlFlow::Wait;
                } else if command == MENU_IMPORT {
                    import_legacy_from_dialog(&db, &backup_directory, hwnd);
                    if let Err(err) = webview.evaluate_script("go('ledger')") {
                        eprintln!("가져오기 후 화면 갱신 실패: {err}");
                    }
                    *control_flow = ControlFlow::Wait;
                } else if command == OPEN_CALCULATOR {
                    let result = std::env::var_os("SystemRoot")
                        .ok_or_else(|| {
                            std::io::Error::other("Windows 시스템 경로를 찾을 수 없습니다.")
                        })
                        .and_then(|root| {
                            std::process::Command::new(
                                PathBuf::from(root).join("System32").join("calc.exe"),
                            )
                            .spawn()
                        });
                    if let Err(err) = result {
                        let text = menu_text(&format!("계산기를 실행하지 못했습니다: {err}"));
                        let title = menu_text("계산기 오류");
                        unsafe {
                            MessageBoxW(
                                hwnd,
                                PCWSTR(text.as_ptr()),
                                PCWSTR(title.as_ptr()),
                                MB_ICONERROR | MB_OK,
                            );
                        }
                    }
                    *control_flow = ControlFlow::Wait;
                } else if let Some(script) = menu_script(command) {
                    if let Err(err) = webview.evaluate_script(script) {
                        eprintln!("메뉴 페이지 이동 실패: {err}");
                    }
                    *control_flow = ControlFlow::Wait;
                }
            }
            _ => *control_flow = ControlFlow::Wait,
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn exit_confirmation_respects_setting_and_missing_default() {
        let connection = rusqlite::Connection::open_in_memory().unwrap();
        connection
            .execute_batch(include_str!("../schema.sql"))
            .unwrap();
        let db = Arc::new(Mutex::new(connection));
        assert!(should_confirm_exit(&db).unwrap());
        db.lock()
            .unwrap()
            .execute(
                "UPDATE settings SET setting_value='no' WHERE setting_key='confirm_exit'",
                [],
            )
            .unwrap();
        assert!(!should_confirm_exit(&db).unwrap());
        db.lock()
            .unwrap()
            .execute_batch(include_str!("../schema.sql"))
            .unwrap();
        assert!(!should_confirm_exit(&db).unwrap());
        db.lock()
            .unwrap()
            .execute("DELETE FROM settings WHERE setting_key='confirm_exit'", [])
            .unwrap();
        assert!(should_confirm_exit(&db).unwrap());
        db.lock().unwrap().execute(
            "INSERT INTO settings(setting_key, setting_value) VALUES('confirm_exit', 'invalid')",
            [],
        ).unwrap();
        assert!(should_confirm_exit(&db).is_err());
    }

    #[test]
    fn import_folder_needs_mdb_but_not_script() -> Result<(), Box<dyn std::error::Error>> {
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let folder = std::env::temp_dir().join(format!(
            "cash-flow-import-folder-test-{}-{timestamp}",
            std::process::id()
        ));
        std::fs::create_dir(&folder)?;
        std::fs::write(folder.join("mdb.sh"), "")?;
        assert!(!has_mdb(&folder));
        std::fs::remove_file(folder.join("mdb.sh"))?;
        std::fs::write(folder.join("homemaster.MDB"), "")?;
        assert!(has_mdb(&folder));
        std::fs::remove_dir_all(folder)?;
        Ok(())
    }
}
