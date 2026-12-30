use crate::storage::{replace_holidays, Db, HolidayRecord, StoragePaths};
use chrono::Datelike;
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
pub(crate) const CALENDAR_UPDATE_PROGRESS: usize = 2017;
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
    result: Option<Receiver<CalendarUpdateMessage>>,
}

enum CalendarUpdateMessage {
    Progress { completed: usize, total: usize },
    Finished(Result<(usize, usize), String>),
}

const HOLIDAY_API_BASE: &str = "https://apis.data.go.kr/B090041/openapi/service/SpcdeInfoService";

fn api_items(
    client: &reqwest::blocking::Client,
    key: &str,
    operation: &str,
    year: i32,
    page: u32,
) -> Result<(Vec<serde_json::Value>, u64), String> {
    let response = client
        .get(format!("{HOLIDAY_API_BASE}/{operation}"))
        .query(&[
            ("serviceKey", key),
            ("solYear", &year.to_string()),
            ("numOfRows", &"100".to_string()),
            ("pageNo", &page.to_string()),
            ("_type", &"json".to_string()),
        ])
        .send()
        .map_err(|err| format!("공공데이터포털 호출 실패: {}", err.without_url()))?;
    if !response.status().is_success() {
        return Err(format!(
            "공공데이터포털 호출 실패: HTTP {}",
            response.status()
        ));
    }
    let json: serde_json::Value = response.json().map_err(|err| {
        format!(
            "공공데이터포털 응답을 읽지 못했습니다: {}",
            err.without_url()
        )
    })?;
    let header = json
        .pointer("/response/header")
        .ok_or_else(|| "공공데이터포털 응답 형식이 올바르지 않습니다.".to_owned())?;
    if header["resultCode"].as_str() != Some("00") {
        return Err(format!(
            "공공데이터포털 API 오류: {} {}",
            header["resultCode"].as_str().unwrap_or("?"),
            header["resultMsg"].as_str().unwrap_or("")
        ));
    }
    let body = &json["response"]["body"];
    let raw = &body["items"]["item"];
    let items = if raw.is_null() || raw.as_str() == Some("") {
        Vec::new()
    } else if let Some(array) = raw.as_array() {
        array.clone()
    } else {
        vec![raw.clone()]
    };
    let total = body["totalCount"]
        .as_u64()
        .or_else(|| body["totalCount"].as_str().and_then(|v| v.parse().ok()))
        .unwrap_or(items.len() as u64);
    Ok((items, total))
}

fn fetch_holiday_api(
    key: &str,
    years: &[i32],
    mut progress: impl FnMut(usize, usize),
) -> Result<Vec<HolidayRecord>, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|err| format!("API 클라이언트를 만들지 못했습니다: {}", err.without_url()))?;
    let mut records = Vec::new();
    for (stage, (year, operation, is_anniversary)) in years
        .iter()
        .flat_map(|year| {
            [
                (*year, "getHoliDeInfo", false),
                (*year, "getAnniversaryInfo", true),
            ]
        })
        .enumerate()
    {
        let mut all = Vec::new();
        for page in 1.. {
            let (items, total) = api_items(&client, key, operation, year, page)?;
            all.extend(items);
            if all.len() >= total as usize || all.len() == 0 {
                break;
            }
        }
        for item in all {
            let locdate = item["locdate"].as_i64().map(|v| v.to_string());
            let locdate = locdate
                .or_else(|| item["locdate"].as_str().map(str::to_owned))
                .ok_or_else(|| "휴일 날짜를 읽지 못했습니다.".to_owned())?;
            if locdate.len() != 8 {
                return Err(format!("휴일 날짜 형식이 올바르지 않습니다: {locdate}"));
            }
            let name = item["dateName"].as_str().unwrap_or("").trim().to_owned();
            if name.is_empty() {
                return Err("휴일 이름을 읽지 못했습니다.".to_owned());
            }
            let holiday_date = format!("{}-{}-{}", &locdate[..4], &locdate[4..6], &locdate[6..8]);
            chrono::NaiveDate::parse_from_str(&holiday_date, "%Y-%m-%d")
                .map_err(|err| format!("휴일 날짜가 올바르지 않습니다: {err}"))?;
            let kind = if is_anniversary {
                "anniversary"
            } else if name.contains("대체") {
                "substitute"
            } else if name.contains("임시") {
                "temporary"
            } else {
                "public"
            };
            records.push(HolidayRecord {
                holiday_date,
                name,
                kind: kind.to_owned(),
                is_holiday: if is_anniversary {
                    0
                } else if item["isHoliday"].as_str() == Some("Y") {
                    1
                } else {
                    0
                },
                lunar: if !is_anniversary
                    && (["설날", "추석", "부처님", "석가탄신일"]
                        .iter()
                        .any(|needle| item["dateName"].as_str().unwrap_or("").contains(needle)))
                {
                    1
                } else {
                    0
                },
                source: "api".to_owned(),
            });
        }
        let completed = match stage {
            0 => 20,
            1 => 40,
            2 => 70,
            _ => 85,
        };
        progress(completed, 100);
    }
    records.sort_by(|a, b| {
        a.holiday_date
            .cmp(&b.holiday_date)
            .then_with(|| a.name.cmp(&b.name))
    });
    records.dedup_by(|a, b| a.holiday_date == b.holiday_date && a.name == b.name);
    Ok(records)
}

impl CalendarUpdate {
    fn start(
        &mut self,
        _window: &Window,
        webview: &WebView,
        db: &Db,
        paths: &StoragePaths,
        proxy: EventLoopProxy<usize>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        if self.result.is_some() {
            return Ok(());
        }
        webview.evaluate_script("window.calendarUpdateStarted()")?;
        let (sender, receiver) = mpsc::channel();
        let db = db.clone();
        let paths = paths.clone();
        let worker = std::thread::Builder::new()
            .name("calendar-update".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let key: String = db
                        .lock()
                        .map_err(|_| "데이터베이스 잠금에 실패했습니다.".to_owned())?
                        .query_row(
                            "SELECT setting_value FROM settings WHERE setting_key='holiday_api_key'",
                            [],
                            |row| row.get(0),
                        )
                        .map_err(|err| format!("API Key를 읽지 못했습니다: {err}"))?;
                    if key.trim().is_empty() {
                        return Err("공공데이터포털 API Key를 입력해 주세요.".to_owned());
                    }
                    let year = chrono::Local::now().year();
                    let years = [year, year + 1];
                    let records = fetch_holiday_api(key.trim(), &years, |completed, total| {
                        if sender
                            .send(CalendarUpdateMessage::Progress { completed, total })
                            .is_err()
                        {
                            eprintln!("달력 업데이트 진행 상태를 전달하지 못했습니다.");
                        }
                        if let Err(err) = proxy.send_event(CALENDAR_UPDATE_PROGRESS) {
                            eprintln!("달력 업데이트 진행 알림을 전달하지 못했습니다: {err}");
                        }
                    })?;
                    let mut db = db
                        .lock()
                        .map_err(|_| "데이터베이스 잠금에 실패했습니다.".to_owned())?;
                    let (inserted, deleted) =
                        replace_holidays(&mut db, &paths, &years, &records)
                            .map_err(|err| err.to_string())?;
                    if sender
                        .send(CalendarUpdateMessage::Progress {
                            completed: 100,
                            total: 100,
                        })
                        .is_err()
                    {
                        eprintln!("달력 업데이트 진행 상태를 전달하지 못했습니다.");
                    }
                    if let Err(err) = proxy.send_event(CALENDAR_UPDATE_PROGRESS) {
                        eprintln!("달력 업데이트 진행 알림을 전달하지 못했습니다: {err}");
                    }
                    Ok((inserted, deleted))
                }))
                .unwrap_or_else(|_| {
                    Err("달력 업데이트 중 예상치 못한 오류가 발생했습니다.".into())
                });
                if sender.send(CalendarUpdateMessage::Finished(result)).is_err() {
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
        let message = loop {
            match result.try_recv() {
                Ok(CalendarUpdateMessage::Progress { .. }) => continue,
                Ok(CalendarUpdateMessage::Finished(Ok((inserted, deleted)))) => {
                    break serde_json::json!({
                        "inserted": inserted,
                        "deleted": deleted
                    });
                }
                Ok(CalendarUpdateMessage::Finished(Err(err))) => {
                    break serde_json::json!({ "error": err });
                }
                Err(err) => {
                    break serde_json::json!({
                        "error": format!("달력 업데이트 결과 확인 실패: {err}")
                    });
                }
            }
        };
        webview.evaluate_script(&format!("window.calendarUpdateFinished({message})"))?;
        Ok(())
    }

    fn progress(&self, webview: &WebView) -> Result<(), Box<dyn std::error::Error>> {
        let receiver = self
            .result
            .as_ref()
            .ok_or("진행 중인 달력 업데이트가 없습니다.")?;
        match receiver.try_recv()? {
            CalendarUpdateMessage::Progress { completed, total } => {
                webview.evaluate_script(&format!(
                    "window.calendarUpdateProgress({completed},{total})"
                ))?;
            }
            CalendarUpdateMessage::Finished(_) => {
                return Err("업데이트 완료 전에 진행 상태가 끝났습니다.".into());
            }
        }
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

fn build_webview(
    builder: WebViewBuilder<'_>,
    window: &Window,
) -> Result<WebView, Box<dyn std::error::Error>> {
    #[cfg(target_os = "linux")]
    {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window
            .default_vbox()
            .ok_or("GTK 컨테이너를 찾을 수 없습니다.")?;
        Ok(builder.build_gtk(vbox)?)
    }
    #[cfg(not(target_os = "linux"))]
    {
        Ok(builder.build(window)?)
    }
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
    let builder = WebViewBuilder::new_with_web_context(web_context).with_url(url);
    let webview = build_webview(builder, &window)?;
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
