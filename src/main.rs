#![cfg_attr(windows, windows_subsystem = "windows")]
#![cfg_attr(not(windows), allow(dead_code))]

mod api;
mod desktop;
mod menu;
#[cfg(windows)]
mod single_instance;
#[cfg(not(windows))]
#[path = "single_instance_unix.rs"]
mod single_instance;
mod storage;
mod system_calculator;
#[cfg(test)]
mod version;

#[cfg(windows)]
use crate::menu::menu_text;
use crate::storage::{
    application_db_path, application_directories, backup_db, executable_directory, open_db,
    StoragePaths,
};
use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
};
use tokio::net::TcpListener;
#[cfg(windows)]
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK},
    },
};

pub(crate) const MIN_WINDOW_WIDTH: u32 = 1280;
pub(crate) const MIN_WINDOW_HEIGHT: u32 = 800;

fn main() {
    let result = match single_instance::acquire() {
        Ok(Some(mut instance)) => run(&mut instance),
        Ok(None) => return,
        Err(err) => Err(err),
    };
    if let Err(err) = result {
        show_startup_error(err.as_ref());
        std::process::exit(1);
    }
}

#[cfg(windows)]
fn show_startup_error(err: &dyn std::error::Error) {
    let text = menu_text(&format!("프로그램을 시작할 수 없습니다: {err}"));
    let title = menu_text("Cash Flow 오류");
    unsafe {
        MessageBoxW(
            HWND::default(),
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(not(windows))]
fn show_startup_error(err: &dyn std::error::Error) {
    eprintln!("프로그램을 시작할 수 없습니다: {err}");
}

#[tokio::main]
async fn run(instance: &mut single_instance::Instance) -> Result<(), Box<dyn std::error::Error>> {
    let directories = application_directories(&executable_directory()?)?;
    let path = application_db_path(&directories)?;
    let backup_directory = directories.backup;
    let connection =
        open_db(&path).map_err(|err| format!("데이터 열기 실패 ({}): {err}", path.display()))?;
    let unlocked = api::unlocked_on_start(&connection)
        .map_err(|err| format!("비밀번호 설정 확인 실패: {err}"))?;
    backup_db(&connection, &backup_directory)
        .map_err(|err| format!("백업 실패 ({}): {err}", backup_directory.display()))?;
    let paths = StoragePaths::new(&path, &backup_directory)?;
    let db = Arc::new(Mutex::new(connection));
    let db_for_api = Arc::clone(&db);
    let app = api::router(db_for_api, Arc::clone(&unlocked)).layer(axum::Extension(paths.clone()));
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr: SocketAddr = listener.local_addr()?;
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    desktop::run(addr, db, paths, unlocked, instance)
}
