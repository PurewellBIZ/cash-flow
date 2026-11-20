use crate::{
    legacy::import_legacy,
    menu::{
        install_application_menu, install_menu_handler, menu_script, menu_text, MENU_EXIT,
        MENU_IMPORT,
    },
    storage::{backup_before_import, backup_db, Db},
};
use rfd::FileDialog;
use std::{
    net::SocketAddr,
    path::{Path as FsPath, PathBuf},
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
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{
            MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONQUESTION, MB_ICONWARNING,
            MB_OK, MB_YESNO,
        },
    },
};
use wry::WebViewBuilder;

fn confirm_exit(hwnd: HWND) -> bool {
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

fn import_legacy_from_dialog(db: &Db, backup_directory: &FsPath, hwnd: HWND) {
    let Some(folder) = FileDialog::new()
        .set_title("예전 가계부 폴더 선택")
        .pick_folder()
    else {
        return;
    };
    let has_mdb = std::fs::read_dir(&folder)
        .map(|entries| {
            entries.flatten().any(|entry| {
                entry
                    .path()
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("mdb"))
            })
        })
        .unwrap_or(false);
    if !has_mdb || !folder.join("mdb.sh").is_file() {
        let text = menu_text("선택한 폴더에 MDB 파일과 mdb.sh가 있어야 합니다.");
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
    let url = format!("http://{addr}/");
    let webview = WebViewBuilder::new(&window).with_url(&url).build()?;
    event_loop.run(move |event, _, control_flow| match event {
        Event::WindowEvent {
            event: WindowEvent::CloseRequested,
            ..
        } => {
            *control_flow = if confirm_exit(hwnd) && backup_on_exit(&db, &backup_directory, hwnd) {
                ControlFlow::Exit
            } else {
                ControlFlow::Wait
            };
        }
        Event::UserEvent(command) => {
            if command == MENU_EXIT {
                *control_flow =
                    if confirm_exit(hwnd) && backup_on_exit(&db, &backup_directory, hwnd) {
                        ControlFlow::Exit
                    } else {
                        ControlFlow::Wait
                    };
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
            } else if let Some(script) = menu_script(command) {
                if let Err(err) = webview.evaluate_script(script) {
                    eprintln!("메뉴 페이지 이동 실패: {err}");
                }
                *control_flow = ControlFlow::Wait;
            }
        }
        _ => *control_flow = ControlFlow::Wait,
    });
}
