use crate::storage::Db;
use rusqlite::params;
use tao::{
    dpi::LogicalSize,
    event_loop::EventLoopWindowTarget,
    window::{Window, WindowBuilder},
};
use wry::{WebContext, WebView, WebViewBuilder};

const RECENT_PAGES: &[&str] = &["dashboard", "ledger", "accounts", "cards"];
const OPEN_THIRD_PARTY_NOTICES: usize = 2011;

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
    let webview = WebViewBuilder::new(&window)
        .with_web_context(web_context)
        .with_url(url)
        .build()?;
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
        save_last_page(&db, "cards").unwrap();
        assert_eq!(load_last_page(&db).unwrap(), "cards");
        assert_eq!(
            db.lock()
                .unwrap()
                .query_row(
                    "SELECT setting_value FROM settings WHERE setting_key='last_page'",
                    [],
                    |row| row.get::<_, String>(0)
                )
                .unwrap(),
            "cards"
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
