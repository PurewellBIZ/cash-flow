#![cfg_attr(windows, windows_subsystem = "windows")]
#![cfg_attr(not(windows), allow(dead_code))]

mod api;
mod database_export;
mod desktop;
mod menu;
mod session_token;
#[cfg(windows)]
mod restore_windows;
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
    application_db_path, application_directories, executable_directory, open_db, StoragePaths,
};
use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
};
use tokio::net::TcpListener;
#[cfg(windows)]
use windows::{
    core::PCWSTR,
    Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK},
};

pub(crate) const MIN_WINDOW_WIDTH: u32 = 1280;
pub(crate) const MIN_WINDOW_HEIGHT: u32 = 800;

fn main() {
    let result = match single_instance::acquire() {
        Ok(Some(mut instance)) => {
            let result = run(&mut instance);
            drop(instance);
            result.and_then(|restart| {
                if restart {
                    std::process::Command::new(std::env::current_exe()?)
                        .spawn()
                        .map_err(|err| {
                            format!("복원은 완료됐지만 재시작에 실패했습니다. 직접 실행해야 합니다: {err}")
                        })?;
                }
                Ok(())
            })
        }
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
            None,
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
async fn run(instance: &mut single_instance::Instance) -> Result<bool, Box<dyn std::error::Error>> {
    let directories = application_directories(&executable_directory()?)?;
    let path = application_db_path(&directories)?;
    let backup_directory = directories.backup;
    std::fs::create_dir_all(&backup_directory).map_err(|err| {
        format!(
            "백업 폴더 준비 실패 ({}): {err}",
            backup_directory.display()
        )
    })?;
    let connection =
        open_db(&path).map_err(|err| format!("데이터 열기 실패 ({}): {err}", path.display()))?;
    let unlocked = api::unlocked_on_start(&connection)
        .map_err(|err| format!("비밀번호 설정 확인 실패: {err}"))?;
    let paths = StoragePaths::new(&path, &backup_directory)?;
    let db = Arc::new(Mutex::new(connection));
    let db_for_api = Arc::clone(&db);
    session_token::init()?;
    let app = api::router(db_for_api, Arc::clone(&unlocked))
        .layer(axum::Extension(paths.clone()))
        .layer(axum::middleware::from_fn(session_token::require));
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr: SocketAddr = listener.local_addr()?;
    #[cfg(windows)]
    {
        let (shutdown, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = shutdown_rx.await;
                })
                .await
        });
        let result = desktop::run(addr, Arc::clone(&db), paths, unlocked, instance);
        let _ = shutdown.send(());
        server.await??;
        let plan = result?;
        if let Some(plan) = plan {
            let db = Arc::try_unwrap(db)
                .map_err(|_| "데이터베이스가 아직 사용 중입니다.")?
                .into_inner()
                .map_err(|_| "데이터베이스 잠금에 실패했습니다.")?;
            db.close()
                .map_err(|(_, err)| format!("데이터베이스를 닫지 못했습니다: {err}"))?;
            restore_windows::restore(&plan)
                .map_err(|err| format!("복원 실패. 앱을 다시 실행해야 합니다: {err}"))?;
            return Ok(true);
        }
        Ok(false)
    }
    #[cfg(not(windows))]
    {
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        desktop::run(addr, db, paths, unlocked, instance).map(|_| false)
    }
}
