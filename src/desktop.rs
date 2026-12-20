use crate::storage::{import_holiday_file, Db, StoragePaths};
use rusqlite::params;
use std::{
    panic::{self, AssertUnwindSafe},
    path::PathBuf,
    sync::mpsc::{self, Receiver},
};
use tao::{
    dpi::LogicalSize,
    event_loop::{EventLoopProxy, EventLoopWindowTarget},
    window::{Window, WindowBuilder},
};
use wry::{WebContext, WebView, WebViewBuilder};

const RECENT_PAGES: &[&str] = &["dashboard", "calendar", "ledger", "accounts", "cards"];
const OPEN_THIRD_PARTY_NOTICES: usize = 2011;
const OPEN_CALENDAR_UPDATE: usize = 2012;
const CALENDAR_UPDATE_FINISHED: usize = 2013;
pub(crate) const DATABASE_EXPORT: usize = 2014;
pub(crate) const DATABASE_EXPORT_FINISHED: usize = 2015;
pub(crate) const DATABASE_EXPORT_PROGRESS: usize = 2016;

enum DatabaseExportMessage {
    Progress { completed: usize, total: usize },
    Finished(Result<PathBuf, String>),
}

#[derive(Default)]
pub(crate) struct DatabaseExport {
    result: Option<Receiver<DatabaseExportMessage>>,
    table_count: usize,
}

impl DatabaseExport {
    pub(crate) fn start(
        &mut self,
        window: &Window,
        webview: &WebView,
        db: &Db,
        request: crate::database_export::ExportRequest,
        proxy: EventLoopProxy<usize>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        if self.result.is_some() {
            return Err("내보내기가 이미 진행 중입니다.".into());
        }
        let Some(parent) = rfd::FileDialog::new()
            .set_title("내보내기 폴더 선택")
            .set_parent(window)
            .pick_folder()
        else {
            webview.evaluate_script("window.databaseExportFinished({cancelled:true})")?;
            return Ok(());
        };
        webview.evaluate_script("window.databaseExportStarted()")?;
        let table_count = request.tables.len();
        let db = db.clone();
        let (sender, receiver) = mpsc::channel();
        match std::thread::Builder::new()
            .name("database-export".into())
            .spawn(move || {
                let result = panic::catch_unwind(AssertUnwindSafe(|| {
                    let db = db
                        .lock()
                        .map_err(|_| "데이터베이스 잠금에 실패했습니다.".to_owned())?;
                    crate::database_export::write_tables(
                        &db,
                        &parent,
                        &request,
                        |completed, total| {
                            if sender
                                .send(DatabaseExportMessage::Progress { completed, total })
                                .is_err()
                            {
                                eprintln!("내보내기 진행 상태를 전달하지 못했습니다.");
                            }
                            if let Err(err) = proxy.send_event(DATABASE_EXPORT_PROGRESS) {
                                eprintln!("내보내기 진행 알림을 전달하지 못했습니다: {err}");
                            }
                        },
                    )
                }))
                .unwrap_or_else(|_| {
                    Err("데이터 내보내기 중 예상치 못한 오류가 발생했습니다.".into())
                });
                if sender
                    .send(DatabaseExportMessage::Finished(result))
                    .is_err()
                {
                    eprintln!("내보내기 결과를 전달하지 못했습니다.");
                }
                if let Err(err) = proxy.send_event(DATABASE_EXPORT_FINISHED) {
                    eprintln!("내보내기 완료 알림을 전달하지 못했습니다: {err}");
                }
            }) {
            Ok(_) => {
                self.table_count = table_count;
                self.result = Some(receiver);
            }
            Err(err) => {
                let result = serde_json::json!({ "error": format!("내보내기를 시작하지 못했습니다: {err}") });
                webview.evaluate_script(&format!("window.databaseExportFinished({result})"))?;
            }
        }
        Ok(())
    }

    pub(crate) fn progress(&self, webview: &WebView) -> Result<(), Box<dyn std::error::Error>> {
        let receiver = self
            .result
            .as_ref()
            .ok_or("진행 중인 내보내기가 없습니다.")?;
        match receiver.try_recv()? {
            DatabaseExportMessage::Progress { completed, total } => {
                webview.evaluate_script(&format!(
                    "window.databaseExportProgress({completed},{total})"
                ))?;
            }
            DatabaseExportMessage::Finished(_) => {
                return Err("내보내기 완료 전에 진행 상태가 끝났습니다.".into());
            }
        }
        Ok(())
    }

    pub(crate) fn finish(&mut self, webview: &WebView) -> Result<(), Box<dyn std::error::Error>> {
        let receiver = self.result.take().ok_or("진행 중인 내보내기가 없습니다.")?;
        let result = loop {
            match receiver.try_recv() {
                Ok(DatabaseExportMessage::Progress { .. }) => continue,
                Ok(DatabaseExportMessage::Finished(Ok(directory))) => {
                    break serde_json::json!({
                        "tables": self.table_count,
                        "directory": directory.to_string_lossy(),
                    });
                }
                Ok(DatabaseExportMessage::Finished(Err(err))) => {
                    break serde_json::json!({ "error": err });
                }
                Err(err) => {
                    break serde_json::json!({
                        "error": format!("내보내기 결과를 확인하지 못했습니다: {err}")
                    });
                }
            }
        };
        self.table_count = 0;
        webview.evaluate_script(&format!("window.databaseExportFinished({result})"))?;
        Ok(())
    }

    pub(crate) fn is_running(&self) -> bool {
        self.result.is_some()
    }
}

#[derive(Default)]
struct CalendarUpdate {
    result: Option<Receiver<Result<(usize, usize), String>>>,
}

impl CalendarUpdate {
    fn start(
        &mut self,
        window: &Window,
        webview: &WebView,
        db: &Db,
        paths: &StoragePaths,
        proxy: EventLoopProxy<usize>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        if self.result.is_some() {
            return Ok(());
        }
        let Some(file) = rfd::FileDialog::new()
            .set_title("휴일 JSON 파일 선택")
            .add_filter("JSON", &["json"])
            .set_parent(window)
            .pick_file()
        else {
            return Ok(());
        };
        webview.evaluate_script("window.calendarUpdateStarted()")?;
        let (sender, receiver) = mpsc::channel();
        let db = db.clone();
        let paths = paths.clone();
        let worker = std::thread::Builder::new()
            .name("calendar-update".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    db.lock()
                        .map_err(|_| "데이터베이스 잠금에 실패했습니다.".to_owned())
                        .and_then(|mut db| {
                            import_holiday_file(&mut db, &paths, &file)
                                .map_err(|err| err.to_string())
                        })
                }))
                .unwrap_or_else(|_| {
                    Err("달력 업데이트 중 예상치 못한 오류가 발생했습니다.".into())
                });
                if sender.send(result).is_err() {
                    eprintln!("달력 업데이트 결과를 전달하지 못했습니다.");
                }
                if let Err(err) = proxy.send_event(CALENDAR_UPDATE_FINISHED) {
                    eprintln!("달력 업데이트 완료 알림 실패: {err}");
                }
            });
        if let Err(err) = worker {
            let result = serde_json::json!({ "error": format!("달력 업데이트를 시작하지 못했습니다: {err}") });
            webview.evaluate_script(&format!("window.calendarUpdateFinished({result})"))?;
            return Err(err.into());
        }
        self.result = Some(receiver);
        Ok(())
    }

    fn finish(&mut self, webview: &WebView) -> Result<(), Box<dyn std::error::Error>> {
        let result = self
            .result
            .take()
            .ok_or("진행 중인 달력 업데이트가 없습니다.")?;
        let message = match result.try_recv() {
            Ok(Ok((inserted, skipped))) => {
                serde_json::json!({ "inserted": inserted, "skipped": skipped })
            }
            Ok(Err(err)) => serde_json::json!({ "error": err }),
            Err(err) => {
                serde_json::json!({ "error": format!("달력 업데이트 결과 확인 실패: {err}") })
            }
        };
        webview.evaluate_script(&format!("window.calendarUpdateFinished({message})"))?;
        Ok(())
    }

    fn is_running(&self) -> bool {
        self.result.is_some()
    }
}

pub(crate) struct NoticeWindow {
    _webview: WebView,
    pub window: Window,
}

pub(crate) fn build_notice_window(
    target: &EventLoopWindowTarget<usize>,
    web_context: &mut WebContext,
    url: &str,
) -> Result<NoticeWindow, Box<dyn std::error::Error>> {
    let window = WindowBuilder::new()
        .with_title("")
        .with_inner_size(LogicalSize::new(900.0, 700.0))
        .build(target)?;
    let webview = WebViewBuilder::new_with_web_context(web_context)
        .with_url(url)
        .build(&window)?;
    Ok(NoticeWindow {
        _webview: webview,
        window,
    })
}

fn is_recent_page(page: &str) -> bool {
    RECENT_PAGES.contains(&page)
}

fn load_last_page(db: &Db) -> Result<String, Box<dyn std::error::Error>> {
    let db = db
        .lock()
        .map_err(|_| std::io::Error::other("데이터베이스 잠금에 실패했습니다."))?;
    let page: String = db.query_row(
        "SELECT setting_value FROM settings WHERE setting_key='last_page'",
        [],
        |row| row.get(0),
    )?;
    Ok(if is_recent_page(&page) {
        page
    } else {
        "dashboard".to_owned()
    })
}

fn save_last_page(db: &Db, page: &str) -> Result<(), Box<dyn std::error::Error>> {
    if !is_recent_page(page) {
        return Err(std::io::Error::other("최근 사용한 페이지 설정이 올바르지 않습니다.").into());
    }
    let db = db
        .lock()
        .map_err(|_| std::io::Error::other("데이터베이스 잠금에 실패했습니다."))?;
    db.execute(
        "INSERT INTO settings(setting_key,setting_value) VALUES('last_page',?)
         ON CONFLICT(setting_key) DO UPDATE SET
            setting_value=excluded.setting_value,updated_at=CURRENT_TIMESTAMP",
        params![page],
    )?;
    Ok(())
}

#[cfg(windows)]
#[path = "desktop_windows.rs"]
mod desktop_windows;

#[cfg(windows)]
pub(crate) use desktop_windows::run;

#[cfg(not(windows))]
#[path = "desktop_unix.rs"]
mod desktop_unix;

#[cfg(not(windows))]
pub(crate) use desktop_unix::run;

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use std::sync::{Arc, Mutex};

    #[test]
    fn last_page_persists_only_restorable_pages() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(include_str!("../schema.sql"))
            .unwrap();
        let db = Arc::new(Mutex::new(connection));

        assert_eq!(load_last_page(&db).unwrap(), "dashboard");
        save_last_page(&db, "calendar").unwrap();
        assert_eq!(load_last_page(&db).unwrap(), "calendar");
        assert_eq!(
            db.lock()
                .unwrap()
                .query_row(
                    "SELECT setting_value FROM settings WHERE setting_key='last_page'",
                    [],
                    |row| row.get::<_, String>(0)
                )
                .unwrap(),
            "calendar"
        );
        assert!(save_last_page(&db, "report").is_err());
        db.lock()
            .unwrap()
            .execute(
                "UPDATE settings SET setting_value='invalid' WHERE setting_key='last_page'",
                [],
            )
            .unwrap();
        assert_eq!(load_last_page(&db).unwrap(), "dashboard");
    }
}
