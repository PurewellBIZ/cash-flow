#![cfg_attr(windows, windows_subsystem = "windows")]
#![cfg_attr(not(windows), allow(dead_code))]

mod api;
mod desktop;
mod legacy;
mod menu;
mod single_instance;
mod storage;
#[cfg(test)]
mod version;

use crate::{
    menu::menu_text,
    storage::{backup_db, executable_directory, migrate_legacy_db, open_db},
};
use std::{
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio::net::TcpListener;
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
        Ok(Some(_instance)) => run(),
        Ok(None) => return,
        Err(err) => Err(err),
    };
    if let Err(err) = result {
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
        std::process::exit(1);
    }
}

#[tokio::main]
async fn run() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(not(windows))]
    compile_error!("cash-flow-rust supports Windows only.");

    let directory = executable_directory()?;
    let backup_directory = directory.join("backup");
    let path = if let Some(path) = std::env::var_os("CASHFLOW_DB_PATH") {
        if path.is_empty() {
            return Err("CASHFLOW_DB_PATH가 비어 있습니다.".into());
        }
        PathBuf::from(path)
    } else {
        let path = directory.join("data").join("cashflow.sqlite");
        if let Some(legacy) = dirs::data_dir() {
            migrate_legacy_db(&path, &legacy.join("CashFlowRust").join("cashflow.sqlite"))
                .map_err(|err| format!("기존 데이터 복사 실패: {err}"))?;
        }
        path
    };
    let connection =
        open_db(&path).map_err(|err| format!("데이터 열기 실패 ({}): {err}", path.display()))?;
    let unlocked = api::unlocked_on_start(&connection)
        .map_err(|err| format!("비밀번호 설정 확인 실패: {err}"))?;
    backup_db(&connection, &backup_directory)
        .map_err(|err| format!("백업 실패 ({}): {err}", backup_directory.display()))?;
    let db = Arc::new(Mutex::new(connection));
    let db_for_api = Arc::clone(&db);
    let app = api::router(db_for_api, Arc::clone(&unlocked));
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr: SocketAddr = listener.local_addr()?;
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    desktop::run(addr, db, backup_directory, unlocked)
}
