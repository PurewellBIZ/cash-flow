use super::{
    build_notice_window, is_recent_page, load_last_page, save_last_page, CalendarUpdate,
    DatabaseExport, NoticeWindow, CALENDAR_UPDATE_FINISHED, CALENDAR_UPDATE_PROGRESS,
    DATABASE_EXPORT, DATABASE_EXPORT_FINISHED, DATABASE_EXPORT_PROGRESS, OPEN_CALENDAR_UPDATE,
    OPEN_THIRD_PARTY_NOTICES,
};
use crate::{
    api::backups::{stage_restore, RestorePlan, RestoreRequest},
    menu::{install_application_menu, menu_script, menu_text, MENU_EXIT},
    single_instance,
    storage::{explorer_directory, same_file, Db, StoragePaths},
    MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH,
};
use rusqlite::{params, OptionalExtension};
use std::{
    cell::RefCell,
    collections::VecDeque,
    net::SocketAddr,
    os::windows::ffi::OsStringExt,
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
    platform::{
        run_return::EventLoopExtRunReturn,
        windows::{IconExtWindows, WindowBuilderExtWindows, WindowExtWindows},
    },
    window::{Fullscreen, Icon, Window, WindowBuilder},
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
        UI::Controls::Dialogs::{
            CommDlgExtendedError, GetSaveFileNameW, OFN_EXPLORER, OFN_NOCHANGEDIR,
            OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
        },
        UI::Input::KeyboardAndMouse::{VK_F11, VK_F5},
        UI::Shell::ShellExecuteW,
        UI::WindowsAndMessaging::{
            MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONQUESTION, MB_OK, MB_YESNO,
            SW_SHOWNORMAL,
        },
    },
};
use wry::{WebContext, WebViewBuilder, WebViewExtWindows};

const OPEN_CALCULATOR: usize = 2000;
const OPEN_SCRIPT_DIALOG: usize = 2001;
const SET_WINDOW_NORMAL: usize = 2002;
const SET_WINDOW_FULLSCREEN: usize = 2003;
const TOGGLE_WINDOW_MODE: usize = 2004;
const OPEN_DATA_DIRECTORY: usize = 2005;
const OPEN_BACKUP_DIRECTORY: usize = 2006;
const SAVE_SEARCH_CSV: usize = 2008;
const SEARCH_CSV_FINISHED: usize = 2009;
const RESTORE_BACKUP: usize = 2010;
#[cfg(not(windows))]
const ACTIVATE_WINDOW: usize = 2007;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowMode {
    Normal,
    Fullscreen,
}

fn csv_default_filename(now: chrono::NaiveDateTime) -> String {
    format!("cashflow-{}.csv", now.format("%Y%m%d-%H"))
}

struct WindowSettings {
    width: u32,
    height: u32,
    mode: WindowMode,
}

fn load_window_settings(db: &Db) -> Result<WindowSettings, Box<dyn std::error::Error>> {
    let db = db
        .lock()
        .map_err(|_| std::io::Error::other("데이터베이스 잠금에 실패했습니다."))?;
    let (width, height, mode): (String, String, String) = db.query_row(
        "SELECT
            (SELECT setting_value FROM settings WHERE setting_key='window_width'),
            (SELECT setting_value FROM settings WHERE setting_key='window_height'),
            (SELECT setting_value FROM settings WHERE setting_key='window_mode')",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let width = width
        .parse::<u32>()
        .map_err(|_| std::io::Error::other("저장된 창 너비 설정이 올바르지 않습니다."))?
        .max(MIN_WINDOW_WIDTH);
    let height = height
        .parse::<u32>()
        .map_err(|_| std::io::Error::other("저장된 창 높이 설정이 올바르지 않습니다."))?
        .max(MIN_WINDOW_HEIGHT);
    let mode = match mode.as_str() {
        "normal" => WindowMode::Normal,
        "fullscreen" => WindowMode::Fullscreen,
        _ => return Err(std::io::Error::other("저장된 창 모드 설정이 올바르지 않습니다.").into()),
    };
    Ok(WindowSettings {
        width,
        height,
        mode,
    })
}

fn save_window_size(
    db: &Db,
    size: PhysicalSize<u32>,
    scale_factor: f64,
) -> Result<(), Box<dyn std::error::Error>> {
    let size = size.to_logical::<f64>(scale_factor);
    let width = (size.width.round() as u32).max(MIN_WINDOW_WIDTH);
    let height = (size.height.round() as u32).max(MIN_WINDOW_HEIGHT);
    let db = db
        .lock()
        .map_err(|_| std::io::Error::other("데이터베이스 잠금에 실패했습니다."))?;
    db.execute(
        "INSERT INTO settings(setting_key,setting_value) VALUES
            ('window_width',?),('window_height',?)
         ON CONFLICT(setting_key) DO UPDATE SET
            setting_value=excluded.setting_value,updated_at=CURRENT_TIMESTAMP",
        params![width.to_string(), height.to_string()],
    )?;
    Ok(())
}

fn save_window_size_if_normal(db: &Db, window: &Window) -> Result<(), Box<dyn std::error::Error>> {
    if window.fullscreen().is_none() && !window.is_maximized() && !window.is_minimized() {
        save_window_size(db, window.inner_size(), window.scale_factor())?;
    }
    Ok(())
}

fn set_window_mode(
    db: &Db,
    window: &Window,
    mode: WindowMode,
) -> Result<(), Box<dyn std::error::Error>> {
    if mode == WindowMode::Fullscreen {
        save_window_size_if_normal(db, window)?;
    }
    let value = match mode {
        WindowMode::Normal => "normal",
        WindowMode::Fullscreen => "fullscreen",
    };
    let db = db
        .lock()
        .map_err(|_| std::io::Error::other("데이터베이스 잠금에 실패했습니다."))?;
    db.execute(
        "INSERT INTO settings(setting_key,setting_value) VALUES('window_mode',?)
         ON CONFLICT(setting_key) DO UPDATE SET
            setting_value=excluded.setting_value,updated_at=CURRENT_TIMESTAMP",
        [value],
    )?;
    drop(db);
    window.set_fullscreen(match mode {
        WindowMode::Normal => None,
        WindowMode::Fullscreen => Some(Fullscreen::Borderless(None)),
    });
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

pub(crate) fn run(
    addr: SocketAddr,
    db: Db,
    paths: StoragePaths,
    unlocked: Arc<AtomicBool>,
    _instance: &mut single_instance::Instance,
) -> Result<Option<RestorePlan>, Box<dyn std::error::Error>> {
    let mut event_loop = EventLoopBuilder::<usize>::with_user_event().build();
    let window_settings = load_window_settings(&db)?;
    // winresource::set_icon embeds the application icon as resource 1.
    let window_icon = Icon::from_resource(1, None)?;
    let taskbar_icon = Icon::from_resource(1, Some(PhysicalSize::new(256, 256)))?;
    let mut window_builder = WindowBuilder::new()
        .with_title("Cash Flow")
        .with_inner_size(tao::dpi::LogicalSize::new(
            f64::from(window_settings.width),
            f64::from(window_settings.height),
        ))
        .with_min_inner_size(tao::dpi::LogicalSize::new(
            f64::from(MIN_WINDOW_WIDTH),
            f64::from(MIN_WINDOW_HEIGHT),
        ))
        .with_window_icon(Some(window_icon))
        .with_taskbar_icon(Some(taskbar_icon));
    if window_settings.mode == WindowMode::Fullscreen {
        window_builder = window_builder.with_fullscreen(Some(Fullscreen::Borderless(None)));
    }
    let window = window_builder.build(&event_loop)?;
    #[cfg(not(windows))]
    {
        let proxy = event_loop.create_proxy();
        _instance.start_activation(move || {
            proxy
                .send_event(ACTIVATE_WINDOW)
                .map_err(|err| err.to_string())
        })?;
    }
    let menu = install_application_menu(&window, event_loop.create_proxy())?;
    let hwnd = HWND(window.hwnd() as *mut _);
    single_instance::mark_window(hwnd)?;
    let url = format!("http://{addr}/");
    let notices_url = format!("http://{addr}/api/third-party-notices");
    let data_directory = dirs::data_local_dir()
        .ok_or("로컬 앱 데이터 폴더를 찾을 수 없습니다.")?
        .join("cash-flow")
        .join("WebView2");
    let mut web_context = WebContext::new(Some(data_directory));
    let proxy = event_loop.create_proxy();
    let calendar_proxy = event_loop.create_proxy();
    let export_proxy = event_loop.create_proxy();
    let window_mode_proxy = event_loop.create_proxy();
    let ipc_authority = addr.to_string();
    let download_origin = format!("blob:http://{addr}/");
    let csv_destination = Rc::new(RefCell::new(None::<PathBuf>));
    let download_destination = Rc::clone(&csv_destination);
    let csv_results = Rc::new(RefCell::new(VecDeque::<bool>::new()));
    let download_results = Rc::clone(&csv_results);
    let download_proxy = event_loop.create_proxy();
    let restore_requests = Rc::new(RefCell::new(VecDeque::<RestoreRequest>::new()));
    let ipc_restore_requests = Rc::clone(&restore_requests);
    let export_requests = Rc::new(RefCell::new(VecDeque::<
        crate::database_export::ExportRequest,
    >::new()));
    let ipc_export_requests = Rc::clone(&export_requests);
    let restore_plan = Rc::new(RefCell::new(None));
    let event_restore_plan = Rc::clone(&restore_plan);
    let current_page = Rc::new(RefCell::new(load_last_page(&db)?));
    let ipc_current_page = Rc::clone(&current_page);
    let webview = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_initialization_script(crate::session_token::init_script())
        .with_url(&url)
        .with_clipboard(true)
        .with_ipc_handler(move |request| {
            let authorized = request.uri().scheme_str() == Some("http")
                && request.uri().authority().map(|value| value.as_str())
                    == Some(ipc_authority.as_str());
            let command = if authorized && request.body().starts_with("restore-backup:") {
                match serde_json::from_str::<RestoreRequest>(
                    &request.body()["restore-backup:".len()..],
                ) {
                    Ok(selection) => {
                        ipc_restore_requests.borrow_mut().push_back(selection);
                        Some(RESTORE_BACKUP)
                    }
                    Err(err) => {
                        let text = menu_text(&format!("복원 요청이 올바르지 않습니다: {err}"));
                        let title = menu_text("복원 오류");
                        unsafe {
                            MessageBoxW(
                                Some(hwnd),
                                PCWSTR(text.as_ptr()),
                                PCWSTR(title.as_ptr()),
                                MB_OK | MB_ICONERROR,
                            );
                        }
                        None
                    }
                }
            } else if authorized && request.body().starts_with("database-export:") {
                match serde_json::from_str::<crate::database_export::ExportRequest>(
                    &request.body()["database-export:".len()..],
                ) {
                    Ok(selection) => {
                        ipc_export_requests.borrow_mut().push_back(selection);
                        Some(DATABASE_EXPORT)
                    }
                    Err(err) => {
                        let text = menu_text(&format!("내보내기 요청이 올바르지 않습니다: {err}"));
                        let title = menu_text("내보내기 오류");
                        unsafe {
                            MessageBoxW(
                                Some(hwnd),
                                PCWSTR(text.as_ptr()),
                                PCWSTR(title.as_ptr()),
                                MB_OK | MB_ICONERROR,
                            );
                        }
                        None
                    }
                }
            } else if authorized && request.body().starts_with("current-page:") {
                let page = &request.body()["current-page:".len()..];
                if is_recent_page(page) {
                    *ipc_current_page.borrow_mut() = page.to_owned();
                }
                None
            } else if authorized {
                match request.body().as_str() {
                    "open-calculator" => Some(OPEN_CALCULATOR),
                    "window-mode:normal" => Some(SET_WINDOW_NORMAL),
                    "window-mode:fullscreen" => Some(SET_WINDOW_FULLSCREEN),
                    "window-mode:toggle" => Some(TOGGLE_WINDOW_MODE),
                    "open-data-directory" => Some(OPEN_DATA_DIRECTORY),
                    "open-backup-directory" => Some(OPEN_BACKUP_DIRECTORY),
                    "save-search-csv" => Some(SAVE_SEARCH_CSV),
                    "open-third-party-notices" => Some(OPEN_THIRD_PARTY_NOTICES),
                    "calendar-update" => Some(OPEN_CALENDAR_UPDATE),
                    _ => None,
                }
            } else {
                None
            };
            if let Some(command) = command {
                if let Err(err) = proxy.send_event(command) {
                    let (message, title) = if command == OPEN_CALCULATOR {
                        ("계산기 실행 요청에 실패했습니다", "계산기 오류")
                    } else if command == SET_WINDOW_NORMAL || command == SET_WINDOW_FULLSCREEN {
                        ("창 모드 변경 요청에 실패했습니다", "창 모드 오류")
                    } else if command == SAVE_SEARCH_CSV {
                        ("CSV 저장 요청에 실패했습니다", "CSV 저장 오류")
                    } else if command == RESTORE_BACKUP {
                        ipc_restore_requests.borrow_mut().pop_back();
                        ("복원 요청에 실패했습니다", "복원 오류")
                    } else if command == OPEN_THIRD_PARTY_NOTICES {
                        ("오픈소스 알림 창 요청에 실패했습니다", "오픈소스 알림 오류")
                    } else if command == DATABASE_EXPORT {
                        ipc_export_requests.borrow_mut().pop_back();
                        ("내보내기 요청에 실패했습니다", "내보내기 오류")
                    } else {
                        ("폴더 열기 요청에 실패했습니다", "폴더 열기 오류")
                    };
                    let text = menu_text(&format!("{message}: {err}"));
                    let title = menu_text(title);
                    unsafe {
                        MessageBoxW(
                            Some(hwnd),
                            PCWSTR(text.as_ptr()),
                            PCWSTR(title.as_ptr()),
                            MB_ICONERROR | MB_OK,
                        );
                    }
                }
            }
        })
        .with_download_started_handler(move |uri, path| {
            if !uri.starts_with(&download_origin) {
                return false;
            }
            if let Some(destination) = download_destination.borrow_mut().take() {
                *path = destination;
                true
            } else {
                false
            }
        })
        .with_download_completed_handler(move |_, _, success| {
            download_results.borrow_mut().push_back(success);
            if let Err(err) = download_proxy.send_event(SEARCH_CSV_FINISHED) {
                eprintln!("CSV 저장 결과 전달 실패: {err}");
            }
        })
        .build(&window)?;
    let accelerator_handler =
        AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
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
                    } else if virtual_key == u32::from(VK_F11.0)
                        && key_event_kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                    {
                        args.SetHandled(true)?;
                        if let Err(err) = window_mode_proxy.send_event(TOGGLE_WINDOW_MODE) {
                            eprintln!("창 모드 전환 요청 실패: {err}");
                        }
                    }
                }
            }
            Ok(())
        }));
    let mut _accelerator_handler_token = Default::default();
    unsafe {
        webview
            .controller()
            .add_AcceleratorKeyPressed(&accelerator_handler, &mut _accelerator_handler_token)?;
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
    let main_window_id = window.id();
    let mut notice_windows: Vec<NoticeWindow> = Vec::new();
    let mut calendar_update = CalendarUpdate::default();
    let mut database_export = DatabaseExport::default();
    let exit_code = event_loop.run_return(move |event, event_loop_target, control_flow| {
        let _ = &web_context;
        let _ = &menu;
        match event {
            Event::LoopDestroyed => {
                single_instance::unmark_window(hwnd);
            }
            Event::WindowEvent {
                window_id,
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if window_id != main_window_id {
                    if let Some(index) = notice_windows
                        .iter()
                        .position(|notice| notice.window.id() == window_id)
                    {
                        drop(notice_windows.swap_remove(index));
                    }
                    *control_flow = ControlFlow::Wait;
                    return;
                }
                if calendar_update.is_running() || database_export.is_running() {
                    *control_flow = ControlFlow::Wait;
                    return;
                }
                if let Err(err) = save_window_size_if_normal(&db, &window) {
                    eprintln!("창 크기 저장 실패: {err}");
                }
                *control_flow =
                    if confirm_exit(&db, hwnd) {
                        match save_last_page(&db, &current_page.borrow()) {
                            Ok(()) => ControlFlow::Exit,
                            Err(err) => {
                                let text = menu_text(&format!("최근 사용한 페이지를 저장하지 못했습니다: {err}"));
                                let title = menu_text("설정 저장 오류");
                                unsafe {
                                    MessageBoxW(
                                        Some(hwnd),
                                        PCWSTR(text.as_ptr()),
                                        PCWSTR(title.as_ptr()),
                                        MB_ICONERROR | MB_OK,
                                    );
                                }
                                ControlFlow::Wait
                            }
                        }
                    } else {
                        ControlFlow::Wait
                    };
            }
            Event::UserEvent(command) => {
                if command == CALENDAR_UPDATE_PROGRESS {
                    if let Err(err) = calendar_update.progress(&webview) {
                        eprintln!("달력 업데이트 진행률 표시 실패: {err}");
                    }
                    *control_flow = ControlFlow::Wait;
                    return;
                }
                if command == CALENDAR_UPDATE_FINISHED {
                    if let Err(err) = calendar_update.finish(&webview) {
                        let text = menu_text(&format!("달력 업데이트 결과 표시 실패: {err}"));
                        let title = menu_text("달력 업데이트 오류");
                        unsafe { MessageBoxW(Some(hwnd), PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK | MB_ICONERROR); }
                    }
                    *control_flow = ControlFlow::Wait;
                    return;
                }
                if command == DATABASE_EXPORT_FINISHED {
                    if let Err(err) = database_export.finish(&webview) {
                        let text = menu_text(&format!("내보내기 결과 표시 실패: {err}"));
                        let title = menu_text("내보내기 오류");
                        unsafe { MessageBoxW(Some(hwnd), PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK | MB_ICONERROR); }
                    }
                    *control_flow = ControlFlow::Wait;
                    return;
                }
                if command == DATABASE_EXPORT_PROGRESS {
                    if let Err(err) = database_export.progress(&webview) {
                        eprintln!("내보내기 진행률 표시 실패: {err}");
                    }
                    *control_flow = ControlFlow::Wait;
                    return;
                }
                if command == MENU_EXIT && (calendar_update.is_running() || database_export.is_running()) {
                    *control_flow = ControlFlow::Wait;
                    return;
                }
                #[cfg(not(windows))]
                if command == ACTIVATE_WINDOW {
                    window.set_minimized(false);
                    window.set_focus();
                    window.request_user_attention(Some(tao::window::UserAttentionType::Informational));
                    *control_flow = ControlFlow::Wait;
                    return;
                }
                let mode = match command {
                    SET_WINDOW_NORMAL => Some(WindowMode::Normal),
                    SET_WINDOW_FULLSCREEN => Some(WindowMode::Fullscreen),
                    TOGGLE_WINDOW_MODE => Some(if window.fullscreen().is_some() {
                        WindowMode::Normal
                    } else {
                        WindowMode::Fullscreen
                    }),
                    _ => None,
                };
                if let Some(mode) = mode {
                    if let Err(err) = set_window_mode(&db, &window, mode) {
                        let text = menu_text(&format!("창 모드를 저장하지 못했습니다: {err}"));
                        let title = menu_text("창 모드 오류");
                        unsafe {
                            MessageBoxW(
                                Some(hwnd),
                                PCWSTR(text.as_ptr()),
                                PCWSTR(title.as_ptr()),
                                MB_ICONERROR | MB_OK,
                            );
                        }
                    } else if command == TOGGLE_WINDOW_MODE {
                        let script = match mode {
                            WindowMode::Normal => "(function(){const select=document.querySelector('#window-mode');if(select)select.value='normal';})()",
                            WindowMode::Fullscreen => "(function(){const select=document.querySelector('#window-mode');if(select)select.value='fullscreen';})()",
                        };
                        if let Err(err) = webview.evaluate_script(script) {
                            eprintln!("창 모드 설정 화면 갱신 실패: {err}");
                        }
                    }
                    *control_flow = ControlFlow::Wait;
                } else if command == MENU_EXIT {
                    if let Err(err) = save_window_size_if_normal(&db, &window) {
                        eprintln!("창 크기 저장 실패: {err}");
                    }
                    *control_flow = if confirm_exit(&db, hwnd) {
                        match save_last_page(&db, &current_page.borrow()) {
                            Ok(()) => ControlFlow::Exit,
                            Err(err) => {
                                let text = menu_text(&format!("최근 사용한 페이지를 저장하지 못했습니다: {err}"));
                                let title = menu_text("설정 저장 오류");
                                unsafe {
                                    MessageBoxW(
                                        Some(hwnd),
                                        PCWSTR(text.as_ptr()),
                                        PCWSTR(title.as_ptr()),
                                        MB_ICONERROR | MB_OK,
                                    );
                                }
                                ControlFlow::Wait
                            }
                        }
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
                    let text = menu_text("비밀번호를 먼저 입력해야 합니다.");
                    let title = menu_text("잠금");
                    unsafe {
                        MessageBoxW(Some(hwnd), PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK);
                    }
                    *control_flow = ControlFlow::Wait;
                } else if command == OPEN_CALENDAR_UPDATE {
                    if let Err(err) = calendar_update.start(&window, &webview, &db, &paths, calendar_proxy.clone()) {
                        let text = menu_text(&format!("달력 업데이트 실패: {err}"));
                        let title = menu_text("달력 업데이트 오류");
                        unsafe { MessageBoxW(Some(hwnd), PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK | MB_ICONERROR); }
                    }
                } else if command == DATABASE_EXPORT {
                    match export_requests.borrow_mut().pop_front() {
                        Some(request) => {
                            if let Err(err) = database_export.start(&window, &webview, &db, request, export_proxy.clone()) {
                                let text = menu_text(&format!("내보내기 실패: {err}"));
                                let title = menu_text("내보내기 오류");
                                unsafe { MessageBoxW(Some(hwnd), PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK | MB_ICONERROR); }
                            }
                        }
                        None => eprintln!("내보내기 요청을 찾을 수 없습니다."),
                    }
                } else if command == OPEN_THIRD_PARTY_NOTICES {
                    match build_notice_window(event_loop_target, &mut web_context, &notices_url) {
                        Ok(notice) => notice_windows.push(notice),
                        Err(err) => {
                            let text = menu_text(&format!("오픈소스 알림 창을 열지 못했습니다: {err}"));
                            let title = menu_text("오픈소스 알림 오류");
                            unsafe {
                                MessageBoxW(
                                    Some(hwnd),
                                    PCWSTR(text.as_ptr()),
                                    PCWSTR(title.as_ptr()),
                                    MB_ICONERROR | MB_OK,
                                );
                            }
                        }
                    }
                    *control_flow = ControlFlow::Wait;
                } else if command == RESTORE_BACKUP {
                    let result = restore_requests.borrow_mut().pop_front()
                        .ok_or_else(|| "복원 요청을 찾을 수 없습니다.".to_owned())
                        .and_then(|request| {
                            let connection = db.lock().map_err(|_| "데이터베이스 잠금에 실패했습니다.".to_owned())?;
                            if connection.path() != Some(request.database.as_str()) {
                                return Err("대상 데이터베이스 경로가 변경됐습니다. 다시 확인해야 합니다.".into());
                            }
                            stage_restore(&request.file, &paths, &connection)
                        });
                    match result {
                        Ok(plan) => {
                            *event_restore_plan.borrow_mut() = Some(plan);
                            *control_flow = ControlFlow::Exit;
                        }
                        Err(err) => {
                            let detail = serde_json::to_string(&err).unwrap_or_else(|_| "\"복원 오류\"".into());
                            let script = format!("window.dispatchEvent(new CustomEvent('cashflow-restore-error', {{detail: {detail}}}))");
                            if let Err(script_error) = webview.evaluate_script(&script) {
                                let text = menu_text(&format!("복원 실패: {err}\n오류 표시 실패: {script_error}"));
                                let title = menu_text("복원 오류");
                                unsafe { MessageBoxW(Some(hwnd), PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK | MB_ICONERROR); }
                            }
                            *control_flow = ControlFlow::Wait;
                        }
                    }
                } else if command == SAVE_SEARCH_CSV {
                    let result = choose_csv_path(hwnd).and_then(|path| {
                        if let Some(path) = &path {
                            let connection = db.lock().map_err(|_| "데이터베이스 잠금에 실패했습니다.".to_string())?;
                            if let Some(live) = connection.path() {
                                if path.try_exists().map_err(|err| err.to_string())?
                                    && same_file(path, FsPath::new(live))? {
                                    return Err("사용 중인 데이터베이스에는 저장할 수 없습니다.".to_string());
                                }
                            }
                        }
                        Ok(path)
                    });
                    let (event, detail) = match result {
                        Ok(Some(path)) => {
                            *csv_destination.borrow_mut() = Some(path);
                            ("cashflow-csv-ready", "")
                        }
                        Ok(None) => ("cashflow-csv-done", "cancelled"),
                        Err(err) => {
                            let text = menu_text(&format!("CSV 저장을 시작할 수 없습니다: {err}"));
                            let title = menu_text("CSV 저장 오류");
                            unsafe { MessageBoxW(Some(hwnd), PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_ICONERROR | MB_OK); }
                            ("cashflow-csv-done", "cancelled")
                        }
                    };
                    let script = format!("window.dispatchEvent(new CustomEvent('{event}', {{detail:'{detail}'}}))");
                    if let Err(err) = webview.evaluate_script(&script) {
                        *csv_destination.borrow_mut() = None;
                        eprintln!("CSV 저장 화면 알림 실패: {err}");
                    }
                    *control_flow = ControlFlow::Wait;
                } else if command == SEARCH_CSV_FINISHED {
                    if let Some(success) = csv_results.borrow_mut().pop_front() {
                        let detail = if success { "saved" } else { "failed" };
                        let script = format!("window.dispatchEvent(new CustomEvent('cashflow-csv-done', {{detail:'{detail}'}}))");
                        if let Err(err) = webview.evaluate_script(&script) {
                            let text = menu_text(&format!("CSV 저장 결과를 표시할 수 없습니다: {err}"));
                            let title = menu_text("CSV 저장 오류");
                            unsafe { MessageBoxW(Some(hwnd), PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_ICONERROR | MB_OK); }
                        }
                    }
                    *control_flow = ControlFlow::Wait;
                } else if command == OPEN_CALCULATOR {
                    if let Err(err) = crate::system_calculator::open() {
                        let text = menu_text(&format!("계산기를 실행하지 못했습니다: {err}"));
                        let title = menu_text("계산기 오류");
                        unsafe {
                            MessageBoxW(
                                Some(hwnd),
                                PCWSTR(text.as_ptr()),
                                PCWSTR(title.as_ptr()),
                                MB_ICONERROR | MB_OK,
                            );
                        }
                    }
                    *control_flow = ControlFlow::Wait;
                } else if command == OPEN_DATA_DIRECTORY || command == OPEN_BACKUP_DIRECTORY {
                    let path = if command == OPEN_DATA_DIRECTORY {
                        &paths.data
                    } else {
                        &paths.backup
                    };
                    let result = explorer_directory(path).and_then(|path| {
                        let path = menu_text(&path);
                        let operation = menu_text("open");
                        let result = unsafe {
                            ShellExecuteW(Some(hwnd), PCWSTR(operation.as_ptr()), PCWSTR(path.as_ptr()), None, None, SW_SHOWNORMAL)
                        };
                        let code = result.0 as isize;
                        if code <= 32 {
                            return Err(format!("Windows 오류 코드: {code}").into());
                        }
                        Ok(())
                    });
                    if let Err(err) = result {
                        let text = menu_text(&format!("폴더를 열지 못했습니다: {err}"));
                        let title = menu_text("폴더 열기 오류");
                        unsafe {
                            MessageBoxW(Some(hwnd), PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_ICONERROR | MB_OK);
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
    if exit_code != 0 {
        return Err(format!("이벤트 루프 종료 오류: {exit_code}").into());
    }
    let result = restore_plan.borrow_mut().take();
    Ok(result)
}

fn choose_csv_path(hwnd: HWND) -> Result<Option<PathBuf>, String> {
    let mut filename = vec![0u16; 32768];
    let default = menu_text(&csv_default_filename(chrono::Local::now().naive_local()));
    filename[..default.len()].copy_from_slice(&default);
    let filter = menu_text("CSV 파일\0*.csv\0");
    let extension = menu_text("csv");
    let title = menu_text("검색 결과 CSV 저장");
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        nFilterIndex: 1,
        lpstrFile: PWSTR(filename.as_mut_ptr()),
        nMaxFile: filename.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        lpstrDefExt: PCWSTR(extension.as_ptr()),
        Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    if !unsafe { GetSaveFileNameW(&mut dialog) }.as_bool() {
        let error = unsafe { CommDlgExtendedError() }.0;
        return if error == 0 {
            Ok(None)
        } else {
            Err(format!("저장 대화상자 오류: {error}"))
        };
    }
    let length = filename
        .iter()
        .position(|&value| value == 0)
        .ok_or("저장 경로가 올바르지 않습니다.")?;
    Ok(Some(PathBuf::from(std::ffi::OsString::from_wide(
        &filename[..length],
    ))))
}

fn show_script_dialog(
    args: &ICoreWebView2ScriptDialogOpeningEventArgs,
    hwnd: HWND,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut kind = COREWEBVIEW2_SCRIPT_DIALOG_KIND_ALERT;
    let mut message = Default::default();
    unsafe {
        args.Kind(&mut kind)?;
        args.Message(&mut message)?;
        let message = CoTaskMemPWSTR::from(message);
        let text = if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD {
            menu_text("이 페이지를 떠날까?")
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
                Some(hwnd),
                PCWSTR(text.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_OK | MB_ICONERROR,
            );
            return Ok(());
        };
        let title = menu_text(title);
        let result = MessageBoxW(
            Some(hwnd),
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            flags,
        );
        if result.0 == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_ALERT || result == IDYES {
            args.Accept()?;
        }
    }
    Ok(())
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
                    Some(hwnd),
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
            Some(hwnd),
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
        ) == IDYES
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn csv_default_filename_uses_local_date_and_hour() {
        let now = chrono::NaiveDate::from_ymd_opt(2026, 1, 2)
            .unwrap()
            .and_hms_opt(3, 45, 59)
            .unwrap();
        assert_eq!(csv_default_filename(now), "cashflow-20260102-03.csv");
    }

    #[test]
    fn csv_destination_detects_hard_link_to_live_database() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = std::env::temp_dir().join(format!(
            "cash-flow-csv-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        std::fs::create_dir(&directory)?;
        let live = directory.join("live.sqlite");
        let alias = directory.join("alias.csv");
        let other = directory.join("other.csv");
        std::fs::write(&live, b"database")?;
        std::fs::hard_link(&live, &alias)?;
        std::fs::write(&other, b"other")?;
        assert!(same_file(&live, &alias)?);
        assert!(!same_file(&live, &other)?);
        std::fs::remove_file(alias)?;
        std::fs::remove_file(other)?;
        std::fs::remove_file(live)?;
        std::fs::remove_dir(directory)?;
        Ok(())
    }

    #[test]
    fn window_settings_enforce_minimum_dimensions() -> Result<(), Box<dyn std::error::Error>> {
        let connection = rusqlite::Connection::open_in_memory()?;
        connection.execute_batch(include_str!("../schema.sql"))?;
        connection.execute_batch(
            "UPDATE settings SET setting_value='1000' WHERE setting_key='window_width';
             UPDATE settings SET setting_value='700' WHERE setting_key='window_height';
             UPDATE settings SET setting_value='fullscreen' WHERE setting_key='window_mode';",
        )?;
        let db = Arc::new(Mutex::new(connection));

        let settings = load_window_settings(&db)?;

        assert_eq!(settings.width, MIN_WINDOW_WIDTH);
        assert_eq!(settings.height, MIN_WINDOW_HEIGHT);
        assert_eq!(settings.mode, WindowMode::Fullscreen);
        Ok(())
    }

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
}
