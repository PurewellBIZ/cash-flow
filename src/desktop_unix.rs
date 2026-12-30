use super::{
    build_notice_window, build_webview, is_recent_page, load_last_page, save_last_page, CalendarUpdate,
    DatabaseExport, NoticeWindow, CALENDAR_UPDATE_FINISHED, CALENDAR_UPDATE_PROGRESS,
    DATABASE_EXPORT, DATABASE_EXPORT_FINISHED, DATABASE_EXPORT_PROGRESS, OPEN_CALENDAR_UPDATE,
    OPEN_THIRD_PARTY_NOTICES,
};
use crate::{
    menu::{install_application_menu, menu_script, MENU_EXIT},
    single_instance,
    storage::{explorer_directory, same_file, Db, StoragePaths},
    MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH,
};
use rusqlite::{params, OptionalExtension};
use std::{
    cell::RefCell,
    collections::VecDeque,
    net::SocketAddr,
    path::{Path as FsPath, PathBuf},
    process::Command,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
#[cfg(target_os = "macos")]
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
use tao::{
    dpi::PhysicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::{Fullscreen, Window, WindowBuilder},
};
use wry::{WebContext, WebViewBuilder};

const ACTIVATE_WINDOW: usize = 2007;
const OPEN_CALCULATOR: usize = 2000;
const SET_WINDOW_NORMAL: usize = 2002;
const SET_WINDOW_FULLSCREEN: usize = 2003;
const TOGGLE_WINDOW_MODE: usize = 2004;
const OPEN_DATA_DIRECTORY: usize = 2005;
const OPEN_BACKUP_DIRECTORY: usize = 2006;
const SAVE_SEARCH_CSV: usize = 2008;
const SEARCH_CSV_FINISHED: usize = 2009;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowMode {
    Normal,
    Fullscreen,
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

fn open_directory(path: &FsPath) -> Result<(), String> {
    let path = explorer_directory(path).map_err(|err| err.to_string())?;
    #[cfg(target_os = "macos")]
    let command = "open";
    #[cfg(target_os = "linux")]
    let command = "xdg-open";

    Command::new(command)
        .arg(path)
        .status()
        .map_err(|err| err.to_string())?
        .success()
        .then_some(())
        .ok_or_else(|| "폴더 열기 명령이 실패했습니다.".to_owned())
}

fn csv_destination(directory: &FsPath) -> PathBuf {
    let now = chrono::Local::now();
    directory.join(format!("cashflow-{}.csv", now.format("%Y%m%d-%H")))
}

pub(crate) fn run(
    addr: SocketAddr,
    db: Db,
    paths: StoragePaths,
    unlocked: Arc<AtomicBool>,
    instance: &mut single_instance::Instance,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut event_loop = EventLoopBuilder::<usize>::with_user_event().build();
    #[cfg(target_os = "macos")]
    {
        event_loop.set_activation_policy(ActivationPolicy::Regular);
        event_loop.set_activate_ignoring_other_apps(true);
    }
    let window_settings = load_window_settings(&db)?;
    let mut window_builder = WindowBuilder::new()
        .with_title("Cash Flow")
        .with_inner_size(tao::dpi::LogicalSize::new(
            f64::from(window_settings.width),
            f64::from(window_settings.height),
        ))
        .with_min_inner_size(tao::dpi::LogicalSize::new(
            f64::from(MIN_WINDOW_WIDTH),
            f64::from(MIN_WINDOW_HEIGHT),
        ));
    if window_settings.mode == WindowMode::Fullscreen {
        window_builder = window_builder.with_fullscreen(Some(Fullscreen::Borderless(None)));
    }
    let window = window_builder.build(&event_loop)?;

    let proxy = event_loop.create_proxy();
    let calendar_proxy = event_loop.create_proxy();
    let export_proxy = event_loop.create_proxy();
    instance.start_activation(move || {
        proxy
            .send_event(ACTIVATE_WINDOW)
            .map_err(|err| err.to_string())
    })?;
    let menu = install_application_menu(&window, event_loop.create_proxy())?;

    let url = format!("http://{addr}/");
    let notices_url = format!("http://{addr}/api/third-party-notices");
    let data_directory = dirs::data_local_dir()
        .ok_or("로컬 앱 데이터 폴더를 찾을 수 없습니다.")?
        .join("cash-flow")
        .join("WebView");
    let mut web_context = WebContext::new(Some(data_directory));
    let proxy = event_loop.create_proxy();
    let ipc_authority = addr.to_string();
    let download_origin = format!("blob:http://{addr}/");
    let csv_destination_slot = Rc::new(RefCell::new(None::<PathBuf>));
    let download_destination = Rc::clone(&csv_destination_slot);
    let csv_results = Rc::new(RefCell::new(Vec::<bool>::new()));
    let download_results = Rc::clone(&csv_results);
    let download_proxy = event_loop.create_proxy();
    let export_requests = Rc::new(RefCell::new(VecDeque::<
        crate::database_export::ExportRequest,
    >::new()));
    let ipc_export_requests = Rc::clone(&export_requests);
    let current_page = Rc::new(RefCell::new(load_last_page(&db)?));
    let ipc_current_page = Rc::clone(&current_page);

    let builder = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_initialization_script(crate::session_token::init_script())
        .with_url(&url)
        .with_clipboard(true)
        .with_ipc_handler(move |request| {
            let authorized = request.uri().scheme_str() == Some("http")
                && request.uri().authority().map(|value| value.as_str())
                    == Some(ipc_authority.as_str());
            let command = if authorized && request.body().starts_with("current-page:") {
                let page = &request.body()["current-page:".len()..];
                if is_recent_page(page) {
                    *ipc_current_page.borrow_mut() = page.to_owned();
                }
                None
            } else if authorized && request.body().starts_with("database-export:") {
                match serde_json::from_str::<crate::database_export::ExportRequest>(
                    &request.body()["database-export:".len()..],
                ) {
                    Ok(selection) => {
                        ipc_export_requests.borrow_mut().push_back(selection);
                        Some(DATABASE_EXPORT)
                    }
                    Err(err) => {
                        eprintln!("내보내기 요청이 올바르지 않습니다: {err}");
                        None
                    }
                }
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
                    eprintln!("네이티브 IPC 명령 전달 실패: {err}");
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
            download_results.borrow_mut().push(success);
            if let Err(err) = download_proxy.send_event(SEARCH_CSV_FINISHED) {
                eprintln!("CSV 저장 결과 전달 실패: {err}");
            }
        });
    let webview = build_webview(builder, &window)?;

    let main_window_id = window.id();
    let mut notice_windows: Vec<NoticeWindow> = Vec::new();
    let mut calendar_update = CalendarUpdate::default();
    let mut database_export = DatabaseExport::default();
    event_loop.run(move |event, event_loop_target, control_flow| {
        let _ = &web_context;
        let _ = &menu;
        match event {
            Event::LoopDestroyed => {
                eprintln!("데스크톱 이벤트 루프가 종료됐습니다.");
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
                match should_confirm_exit(&db) {
                    Ok(false) => {}
                    Ok(true) => {}
                    Err(err) => eprintln!("종료 확인 설정을 읽지 못했습니다: {err}"),
                }
                *control_flow = match save_last_page(&db, &current_page.borrow()) {
                    Ok(()) => ControlFlow::Exit,
                    Err(err) => {
                        eprintln!("최근 사용한 페이지를 저장하지 못했습니다: {err}");
                        ControlFlow::Wait
                    }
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
                        eprintln!("달력 업데이트 결과 표시 실패: {err}");
                    }
                    *control_flow = ControlFlow::Wait;
                    return;
                }
                if command == DATABASE_EXPORT_FINISHED {
                    if let Err(err) = database_export.finish(&webview) {
                        eprintln!("내보내기 결과 표시 실패: {err}");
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
                        eprintln!("창 모드를 저장하지 못했습니다: {err}");
                    } else if command == TOGGLE_WINDOW_MODE {
                        let script = match mode {
                            WindowMode::Normal => "(function(){const select=document.querySelector('#window-mode');if(select)select.value='normal';})()",
                            WindowMode::Fullscreen => "(function(){const select=document.querySelector('#window-mode');if(select)select.value='fullscreen';})()",
                        };
                        if let Err(err) = webview.evaluate_script(script) {
                            eprintln!("창 모드 설정 화면 갱신 실패: {err}");
                        }
                    }
                } else if command == MENU_EXIT {
                    if let Err(err) = save_window_size_if_normal(&db, &window) {
                        eprintln!("창 크기 저장 실패: {err}");
                    }
                    *control_flow = match save_last_page(&db, &current_page.borrow()) {
                        Ok(()) => ControlFlow::Exit,
                        Err(err) => {
                            eprintln!("최근 사용한 페이지를 저장하지 못했습니다: {err}");
                            ControlFlow::Wait
                        }
                    };
                } else if !unlocked.load(Ordering::Acquire) {
                    eprintln!("비밀번호를 먼저 입력해야 합니다.");
                } else if command == OPEN_CALENDAR_UPDATE {
                    if let Err(err) = calendar_update.start(&window, &webview, &db, &paths, calendar_proxy.clone()) {
                        eprintln!("달력 업데이트 실패: {err}");
                    }
                } else if command == DATABASE_EXPORT {
                    match export_requests.borrow_mut().pop_front() {
                        Some(request) => {
                            if let Err(err) = database_export.start(&window, &webview, &db, request, export_proxy.clone()) {
                                eprintln!("내보내기 실패: {err}");
                            }
                        }
                        None => eprintln!("내보내기 요청을 찾을 수 없습니다."),
                    }
                } else if command == OPEN_THIRD_PARTY_NOTICES {
                    match build_notice_window(event_loop_target, &mut web_context, &notices_url) {
                        Ok(notice) => notice_windows.push(notice),
                        Err(err) => eprintln!("오픈소스 알림 창을 열지 못했습니다: {err}"),
                    }
                } else if command == SAVE_SEARCH_CSV {
                    let directory = dirs::download_dir()
                        .or_else(|| dirs::data_local_dir())
                        .unwrap_or_else(std::env::temp_dir);
                    let destination = csv_destination(&directory);
                    let result = if let Some(live) = db
                        .lock()
                        .ok()
                        .and_then(|connection| connection.path().map(ToOwned::to_owned))
                    {
                        if destination.exists() && same_file(&destination, FsPath::new(&live)).unwrap_or(false) {
                            Err("사용 중인 데이터베이스에는 저장할 수 없습니다.".to_owned())
                        } else {
                            Ok(destination)
                        }
                    } else {
                        Ok(destination)
                    };
                    match result {
                        Ok(path) => {
                            *csv_destination_slot.borrow_mut() = Some(path);
                            if let Err(err) = webview.evaluate_script(
                                "window.dispatchEvent(new CustomEvent('cashflow-csv-ready'))",
                            ) {
                                *csv_destination_slot.borrow_mut() = None;
                                eprintln!("CSV 저장 화면 알림 실패: {err}");
                            }
                        }
                        Err(err) => {
                            eprintln!("CSV 저장을 시작할 수 없습니다: {err}");
                            let script = "window.dispatchEvent(new CustomEvent('cashflow-csv-done',{detail:'cancelled'}))";
                            let _ = webview.evaluate_script(script);
                        }
                    }
                } else if command == SEARCH_CSV_FINISHED {
                    if let Some(success) = csv_results.borrow_mut().pop() {
                        let detail = if success { "saved" } else { "failed" };
                        let script = format!(
                            "window.dispatchEvent(new CustomEvent('cashflow-csv-done',{{detail:'{detail}'}}))"
                        );
                        if let Err(err) = webview.evaluate_script(&script) {
                            eprintln!("CSV 저장 결과를 표시할 수 없습니다: {err}");
                        }
                    }
                } else if command == OPEN_CALCULATOR {
                    if let Err(err) = crate::system_calculator::open() {
                        eprintln!("계산기를 실행하지 못했습니다: {err}");
                    }
                } else if command == OPEN_DATA_DIRECTORY || command == OPEN_BACKUP_DIRECTORY {
                    let path = if command == OPEN_DATA_DIRECTORY {
                        &paths.data
                    } else {
                        &paths.backup
                    };
                    if let Err(err) = open_directory(path) {
                        eprintln!("폴더를 열지 못했습니다: {err}");
                    }
                } else if let Some(script) = menu_script(command) {
                    if let Err(err) = webview.evaluate_script(script) {
                        eprintln!("메뉴 페이지 이동 실패: {err}");
                    }
                }
                *control_flow = ControlFlow::Wait;
            }
            _ => *control_flow = ControlFlow::Wait,
        }
    });
}
