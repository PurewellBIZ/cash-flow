mod accounts;
mod assets;
pub(crate) mod backups;
mod budgets;
mod calendar;
mod card_schedule;
mod cards;
mod categories;
mod dashboard;
mod export;
mod items;
mod ledger;
mod name_templates;
mod recurring;
mod reports;
mod search;
mod settings;

use crate::storage::{backup_db, Db, StoragePaths};
use axum::{
    extract::{Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Extension, Json, Router,
};
use rusqlite::Connection;
use serde::Serialize;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

#[derive(Clone)]
struct AppState {
    db: Db,
    unlocked: Arc<AtomicBool>,
}

#[derive(Debug, Serialize)]
struct ApiError {
    error: String,
}

fn error(message: impl Into<String>, status: StatusCode) -> Response {
    (
        status,
        Json(ApiError {
            error: message.into(),
        }),
    )
        .into_response()
}

fn template_write_error(err: rusqlite::Error, label: &str) -> Response {
    if err
        .sqlite_error()
        .is_some_and(|code| code.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE)
    {
        return error(
            format!("이미 등록된 {label} 템플릿입니다."),
            StatusCode::CONFLICT,
        );
    }
    eprintln!("{label} 템플릿 저장 실패: {err}");
    error(
        "템플릿 저장에 실패했습니다.",
        StatusCode::INTERNAL_SERVER_ERROR,
    )
}

fn lock_db(state: &AppState) -> Result<std::sync::MutexGuard<'_, Connection>, Response> {
    state.db.lock().map_err(|_| {
        error(
            "데이터베이스 잠금에 실패했습니다.",
            StatusCode::INTERNAL_SERVER_ERROR,
        )
    })
}

fn ensure_prewrite_backup(state: &AppState, paths: &StoragePaths) -> Result<(), Response> {
    let db = lock_db(state)?;
    if !paths.session_backup_created.load(Ordering::Acquire) {
        if let Err(err) = backup_db(&db, &paths.backup) {
            eprintln!(
                "업무 데이터 변경 전 백업 실패 ({}): {err}",
                paths.backup.display()
            );
            return Err(error(
                format!("업무 데이터 변경 전 백업에 실패했습니다: {err}"),
                StatusCode::INTERNAL_SERVER_ERROR,
            ));
        }
        paths.session_backup_created.store(true, Ordering::Release);
    }
    Ok(())
}

async fn backup_before_business_write(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    let is_business_write = matches!(
        *request.method(),
        axum::http::Method::POST | axum::http::Method::PUT | axum::http::Method::DELETE
    ) && path != "/api/settings"
        && path != "/api/unlock"
        && !path.starts_with("/api/backups/")
        && !path.ends_with("/payment/preview");
    if !is_business_write {
        return next.run(request).await;
    }

    let paths = request.extensions().get::<StoragePaths>().cloned();
    let Some(paths) = paths else {
        #[cfg(test)]
        return next.run(request).await;

        #[cfg(not(test))]
        return error(
            "저장 경로를 확인할 수 없습니다 업무 데이터를 변경할 수 없습니다.",
            StatusCode::INTERNAL_SERVER_ERROR,
        );
    };
    if let Err(response) = ensure_prewrite_backup(&state, &paths) {
        return response;
    }
    next.run(request).await
}

pub(crate) fn unlocked_on_start(db: &Connection) -> rusqlite::Result<Arc<AtomicBool>> {
    let password: String = db.query_row(
        "SELECT setting_value FROM settings WHERE setting_key='app_password'",
        [],
        |row| row.get(0),
    )?;
    Ok(Arc::new(AtomicBool::new(password.is_empty())))
}

async fn require_unlock(State(state): State<AppState>, request: Request, next: Next) -> Response {
    if !state.unlocked.load(Ordering::Acquire) {
        return error("비밀번호를 먼저 입력해야 합니다.", StatusCode::UNAUTHORIZED);
    }
    next.run(request).await
}

pub(crate) fn router(db: Db, unlocked: Arc<AtomicBool>) -> Router {
    let state = AppState { db, unlocked };
    Router::new()
        .route(
            "/api/ledger",
            get(ledger::ledger).post(ledger::create_ledger),
        )
        .route(
            "/api/ledger/{id}",
            put(ledger::update_ledger).delete(ledger::delete_ledger),
        )
        .route("/api/ledger/search", get(search::search))
        .route("/api/ledger/search.csv", get(search::export))
        .route("/api/cards/schedule", get(card_schedule::schedule))
        .route("/api/dashboard", get(dashboard::dashboard))
        .route("/api/export/tables", get(export::tables))
        .route("/api/calendar", get(calendar::calendar))
        .route(
            "/api/recurring",
            get(recurring::list).post(recurring::create),
        )
        .route(
            "/api/recurring/{id}",
            put(recurring::update).delete(recurring::delete),
        )
        .route("/api/recurring/apply", post(recurring::apply))
        .route("/api/recurring/skip", post(recurring::skip))
        .route("/api/budgets", get(budgets::list).put(budgets::save))
        .route("/api/categories", get(categories::categories))
        .route(
            "/api/categories/manage",
            get(categories::category_management)
                .post(categories::create_category)
                .put(categories::update_category)
                .delete(categories::delete_category),
        )
        .route("/api/categories/assign", put(categories::assign_category))
        .route(
            "/api/transactions/assign-text",
            put(categories::assign_text),
        )
        .route(
            "/api/transactions/add-card-memo",
            put(categories::add_card_memo),
        )
        .route(
            "/api/items",
            get(items::items)
                .post(items::create_item)
                .put(items::update_item)
                .delete(items::delete_item),
        )
        .route(
            "/api/bank-templates",
            get(name_templates::list)
                .post(name_templates::create)
                .put(name_templates::update)
                .delete(name_templates::delete)
                .layer(Extension(name_templates::TemplateKind {
                    table: "bank_templates",
                    label: "금융기관",
                })),
        )
        .route(
            "/api/card-company-templates",
            get(name_templates::list)
                .post(name_templates::create)
                .put(name_templates::update)
                .delete(name_templates::delete)
                .layer(Extension(name_templates::TemplateKind {
                    table: "card_company_templates",
                    label: "카드사",
                })),
        )
        .route(
            "/api/settings",
            get(settings::settings).put(settings::update_setting),
        )
        .route("/api/storage-paths", get(settings::storage_paths))
        .route("/api/backups/manual", post(settings::manual_backup))
        .route("/api/backups", get(backups::list))
        .route("/api/backups/database", get(backups::database_info))
        .route(
            "/api/backups/files",
            get(backups::files).delete(backups::delete_file),
        )
        .route(
            "/api/backups/files/validate",
            post(backups::validate_managed_file),
        )
        .route("/api/backups/validate", post(backups::validate))
        .route("/api/backups/restore-target", get(backups::restore_target))
        .route(
            "/api/backups/prepare-restore",
            post(backups::prepare_restore),
        )
        .route("/api/about", get(assets::about))
        .route("/api/third-party-notices", get(assets::third_party_notices))
        .route("/api/accounts", get(accounts::accounts))
        .route("/api/accounts/order", put(accounts::move_account))
        .route("/api/accounts/transfer", post(accounts::transfer_accounts))
        .route(
            "/api/accounts/manage",
            get(accounts::account_management_get)
                .post(accounts::account_management_create)
                .put(accounts::account_management_update)
                .delete(accounts::account_management_delete),
        )
        .route(
            "/api/accounts/{id}",
            get(accounts::account_entries).post(accounts::create_account_entry),
        )
        .route(
            "/api/accounts/{id}/entries/{entry}",
            put(accounts::update_account_entry).delete(accounts::delete_account_entry),
        )
        .route("/api/cards", get(accounts::cards))
        .route("/api/cards/order", put(accounts::move_card))
        .route(
            "/api/cards/{id}/charges/pay-date",
            put(cards::recalculate_pay_dates),
        )
        .route(
            "/api/cards/{id}/payment",
            get(cards::preview_payment).post(cards::pay),
        )
        .route(
            "/api/cards/{id}/payment/preview",
            post(cards::preview_selected_payment),
        )
        .route(
            "/api/cards/{id}/charges",
            get(cards::charges)
                .post(cards::create)
                .put(cards::update)
                .delete(cards::delete),
        )
        .route(
            "/api/{kind}/manage",
            get(accounts::payment_method_get)
                .post(accounts::payment_method_create)
                .put(accounts::payment_method_update)
                .delete(accounts::payment_method_delete),
        )
        .route("/api/report", get(reports::report))
        .route("/api/report/year", get(reports::annual))
        .route("/api/report/chart", get(reports::chart))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            backup_before_business_write,
        ))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            require_unlock,
        ))
        .route("/", get(assets::index))
        .route("/assets/{*name}", get(assets::assets))
        .route(
            "/api/unlock",
            get(settings::lock_status).post(settings::unlock),
        )
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{
        io::{Read, Write},
        net::{SocketAddr, TcpStream},
        sync::{Arc, Mutex},
        time::Duration,
    };

    fn request_with_status(
        address: SocketAddr,
        method: &str,
        path: &str,
        body: &str,
    ) -> (u16, serde_json::Value) {
        let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(5)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let (headers, body) = response.split_once("\r\n\r\n").unwrap();
        let status = headers.split_whitespace().nth(1).unwrap().parse().unwrap();
        (status, serde_json::from_str(body).unwrap())
    }

    fn request(address: SocketAddr, method: &str, path: &str, body: &str) -> serde_json::Value {
        let (status, body) = request_with_status(address, method, path, body);
        assert_eq!(status, 200, "{body}");
        body
    }

    #[tokio::test]
    async fn nested_assets_are_available_while_locked() {
        let db = Connection::open_in_memory().unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                router(Arc::new(Mutex::new(db)), Arc::new(AtomicBool::new(false))),
            )
            .await
            .unwrap();
        });
        tokio::task::spawn_blocking(move || {
            let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(5)).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            write!(
                stream,
                "GET /assets/pages/dashboard.js HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).unwrap();
            assert!(response.starts_with("HTTP/1.1 200 "));
            assert!(response.contains("export async function dashboard"));
        })
        .await
        .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn database_export_lists_user_tables_only_when_unlocked() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        let unlocked = Arc::new(AtomicBool::new(false));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(Arc::new(Mutex::new(db)), unlocked.clone()))
                .await
                .unwrap();
        });
        tokio::task::spawn_blocking(move || {
            assert_eq!(
                request_with_status(address, "GET", "/api/export/tables", "").0,
                401
            );
            assert_eq!(
                request(address, "POST", "/api/unlock", r#"{"password":""}"#)["ok"],
                true
            );
            let tables = request(address, "GET", "/api/export/tables", "")["tables"]
                .as_array()
                .unwrap()
                .clone();
            assert!(tables.iter().any(|table| table["name"] == "ledger"));
            assert!(tables.iter().any(|table| table["name"] == "accounts"));
            assert!(tables.iter().all(|table| {
                !table["name"].as_str().unwrap().starts_with("sqlite_")
                    && table["purpose"].as_str().is_some()
            }));
        })
        .await
        .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn storage_paths_require_unlock_and_report_actual_directories() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        let data = std::env::current_dir().unwrap();
        let backup = std::env::temp_dir();
        let expected_data = crate::storage::explorer_directory(&data).unwrap();
        let expected_backup = crate::storage::explorer_directory(&backup).unwrap();
        let paths = crate::storage::StoragePaths {
            data,
            backup,
            session_backup_created: Arc::new(AtomicBool::new(false)),
        };
        let unlocked = Arc::new(AtomicBool::new(false));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                router(Arc::new(Mutex::new(db)), unlocked).layer(Extension(paths)),
            )
            .await
            .unwrap();
        });
        tokio::task::spawn_blocking(move || {
            assert_eq!(
                request_with_status(address, "GET", "/api/storage-paths", "").0,
                401
            );
            assert_eq!(
                request(address, "POST", "/api/unlock", r#"{"password":""}"#)["ok"],
                true
            );
            let result = request(address, "GET", "/api/storage-paths", "");
            assert_eq!(result["data"], expected_data);
            assert_eq!(result["backup"], expected_backup);
        })
        .await
        .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn manual_backup_requires_unlock_and_uses_configured_directory() {
        let root = std::env::temp_dir().join(format!(
            "cash-flow-api-backup-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let db = Connection::open(root.join("live.sqlite")).unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch("CREATE TABLE sample(value INTEGER); INSERT INTO sample VALUES(42);")
            .unwrap();
        let paths = crate::storage::StoragePaths {
            data: root.clone(),
            backup: root.clone(),
            session_backup_created: Arc::new(AtomicBool::new(false)),
        };
        let session_backup_created = Arc::clone(&paths.session_backup_created);
        let db = Arc::new(Mutex::new(db));
        let server_db = Arc::clone(&db);
        let unlocked = Arc::new(AtomicBool::new(false));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                router(server_db, unlocked).layer(Extension(paths)),
            )
            .await
            .unwrap();
        });
        let expected = root.clone();
        let _ = tokio::task::spawn_blocking(move || {
            assert_eq!(
                request_with_status(address, "POST", "/api/backups/manual", "").0,
                401
            );
            assert_eq!(
                request_with_status(address, "GET", "/api/backups", "").0,
                401
            );
            assert_eq!(
                request_with_status(address, "GET", "/api/backups/files", "").0,
                401
            );
            assert_eq!(
                request_with_status(address, "GET", "/api/backups/database", "").0,
                401
            );
            assert_eq!(
                request_with_status(address, "DELETE", "/api/backups/files", "{}").0,
                401
            );
            assert_eq!(
                request_with_status(address, "POST", "/api/backups/validate", "{}").0,
                401
            );
            assert_eq!(
                request_with_status(address, "GET", "/api/backups/restore-target", "").0,
                401
            );
            assert_eq!(
                request_with_status(address, "POST", "/api/backups/prepare-restore", "{}").0,
                401
            );
            assert_eq!(
                request(address, "POST", "/api/unlock", r#"{"password":""}"#)["ok"],
                true
            );
            let result = request(address, "POST", "/api/backups/manual", "");
            assert!(session_backup_created.load(Ordering::Acquire));
            let path = std::path::PathBuf::from(result["path"].as_str().unwrap());
            let name = path
                .parent()
                .unwrap()
                .file_name()
                .unwrap()
                .to_str()
                .unwrap();
            assert_eq!(path.file_name().unwrap(), "cashflow.sqlite");
            assert_eq!(path.parent().unwrap().parent(), Some(expected.as_path()));
            let snapshot =
                Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                    .unwrap();
            assert_eq!(
                snapshot
                    .query_row("SELECT value FROM sample", [], |row| row.get::<_, i64>(0))
                    .unwrap(),
                42
            );
            drop(snapshot);
            let entries = request(address, "GET", "/api/backups", "");
            assert_eq!(entries[0]["name"], name);
            let selection = serde_json::json!({ "name": name }).to_string();
            assert_eq!(
                request(address, "POST", "/api/backups/validate", &selection)["ok"],
                true
            );
            let target = request(address, "GET", "/api/backups/restore-target", "");
            let prepare =
                serde_json::json!({ "name": name, "database": target["database"] }).to_string();
            let result = request(address, "POST", "/api/backups/prepare-restore", &prepare);
            let safety = std::path::PathBuf::from(result["snapshot"].as_str().unwrap());
            assert_ne!(safety, path);
            assert!(safety.is_file());
            db.lock().unwrap().execute(
                "UPDATE settings SET setting_value='0' WHERE setting_key='backup_retention_days'",
                [],
            ).unwrap();
            let (status, error) = request_with_status(address, "POST", "/api/backups/manual", "");
            assert_eq!(status, 500);
            assert!(error["error"].as_str().unwrap().contains("백업 보관 일수"));
            (path, safety)
        })
        .await
        .unwrap();
        server.abort();
        let _ = server.await;
        std::fs::remove_file(root.join("live.sqlite")).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn business_data_backup_is_lazy_and_created_once_before_the_first_write() {
        let root = std::env::temp_dir().join(format!(
            "cash-flow-lazy-backup-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let live = root.join("live.sqlite");
        let backup = root.join("backup");
        let db = Connection::open(&live).unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute(
            "INSERT INTO ledger(date,title,income,expense) VALUES('2026-01-01','Before',0,10)",
            [],
        )
        .unwrap();
        let db = Arc::new(Mutex::new(db));
        let server_db = Arc::clone(&db);
        let paths = StoragePaths::new(&live, &backup).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                router(server_db, Arc::new(AtomicBool::new(true))).layer(Extension(paths)),
            )
            .await
            .unwrap();
        });

        tokio::task::spawn_blocking(move || {
            request(address, "GET", "/api/ledger?from=2026-01-01", "");
            request(
                address,
                "PUT",
                "/api/settings",
                r#"{"key":"settle_day","value":"24"}"#,
            );
            assert!(!backup.exists());

            let entry = r#"{"date":"2026-01-02","title":"After","income":"0","expense":"20"}"#;
            request(address, "POST", "/api/ledger", entry);
            let backup_dirs: Vec<_> = std::fs::read_dir(&backup).unwrap().collect();
            assert_eq!(backup_dirs.len(), 1);
            let snapshot_path = backup_dirs[0]
                .as_ref()
                .unwrap()
                .path()
                .join("cashflow.sqlite");
            let snapshot = Connection::open(snapshot_path).unwrap();
            assert_eq!(
                snapshot
                    .query_row("SELECT COUNT(*) FROM ledger", [], |row| row
                        .get::<_, i64>(0))
                    .unwrap(),
                1
            );

            request(
                address,
                "POST",
                "/api/ledger",
                r#"{"date":"2026-01-03","title":"Later","income":"0","expense":"30"}"#,
            );
            assert_eq!(std::fs::read_dir(&backup).unwrap().count(), 1);
        })
        .await
        .unwrap();
        server.abort();
        let _ = server.await;
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn business_write_is_rejected_when_prewrite_backup_fails() {
        let root = std::env::temp_dir().join(format!(
            "cash-flow-lazy-backup-failure-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let live = root.join("live.sqlite");
        let backup = root.join("backup-file");
        std::fs::write(&backup, b"not a directory").unwrap();
        let db = Connection::open(&live).unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        let db = Arc::new(Mutex::new(db));
        let server_db = Arc::clone(&db);
        let paths = StoragePaths::new(&live, &backup).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                router(server_db, Arc::new(AtomicBool::new(true))).layer(Extension(paths)),
            )
            .await
            .unwrap();
        });

        tokio::task::spawn_blocking(move || {
            let (status, response) = request_with_status(
                address,
                "POST",
                "/api/ledger",
                r#"{"date":"2026-01-02","title":"Blocked","income":"0","expense":"20"}"#,
            );
            assert_eq!(status, 500);
            assert!(response["error"].as_str().unwrap().contains("백업"));
        })
        .await
        .unwrap();
        server.abort();
        let _ = server.await;
        assert_eq!(
            db.lock()
                .unwrap()
                .query_row("SELECT COUNT(*) FROM ledger", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn startup_lock_blocks_api_until_correct_password() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        assert!(unlocked_on_start(&db).unwrap().load(Ordering::Acquire));
        db.execute(
            "UPDATE settings SET setting_value=? WHERE setting_key='app_password'",
            [" test password "],
        )
        .unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        assert!(!unlocked.load(Ordering::Acquire));
        let db = Arc::new(Mutex::new(db));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server_db = Arc::clone(&db);
        let server = tokio::spawn(async move {
            axum::serve(listener, router(server_db, unlocked))
                .await
                .unwrap();
        });

        tokio::task::spawn_blocking(move || {
            assert_eq!(request(address, "GET", "/api/unlock", "")["locked"], true);
            for path in [
                "/api/ledger?from=2026-01-01",
                "/api/ledger/search.csv",
                "/api/settings",
                "/api/cards",
                "/api/about",
                "/api/third-party-notices",
                "/api/dashboard",
            ] {
                assert_eq!(request_with_status(address, "GET", path, "").0, 401);
            }
            assert_eq!(
                request_with_status(
                    address,
                    "PUT",
                    "/api/settings",
                    r#"{"key":"app_password","value":""}"#,
                )
                .0,
                401
            );
            for password in [r#"{"password":"wrong"}"#, r#"{"password":"test password"}"#] {
                let (status, response) =
                    request_with_status(address, "POST", "/api/unlock", password);
                assert_eq!(status, 401);
                assert_eq!(response["error"], "비밀번호가 일치하지 않습니다.");
            }
            assert_eq!(request(address, "GET", "/api/unlock", "")["locked"], true);
            assert_eq!(
                request(
                    address,
                    "POST",
                    "/api/unlock",
                    r#"{"password":" test password "}"#
                )["ok"],
                true
            );
            assert_eq!(request(address, "GET", "/api/unlock", "")["locked"], false);
            assert_eq!(
                request(address, "GET", "/api/settings", "")["app_password"],
                "(설정됨)"
            );
            assert!(request(address, "GET", "/api/cards", "").is_array());
            assert_eq!(
                request(address, "GET", "/api/dashboard", "")["balance"],
                "0"
            );
        })
        .await
        .unwrap();
        server.abort();
        let db = db.lock().unwrap();
        assert!(!unlocked_on_start(&db).unwrap().load(Ordering::Acquire));
        db.execute(
            "UPDATE settings SET setting_value='' WHERE setting_key='app_password'",
            [],
        )
        .unwrap();
        assert!(unlocked_on_start(&db).unwrap().load(Ordering::Acquire));
    }

    #[tokio::test]
    async fn calculator_mode_can_be_saved_and_validated() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(Arc::new(Mutex::new(db)), unlocked))
                .await
                .unwrap();
        });
        tokio::task::spawn_blocking(move || {
            assert_eq!(
                request(address, "GET", "/api/settings", "")["calculator_mode"],
                "system"
            );
            request(
                address,
                "PUT",
                "/api/settings",
                r#"{"key":"calculator_mode","value":"component"}"#,
            );
            assert_eq!(
                request(address, "GET", "/api/settings", "")["calculator_mode"],
                "component"
            );
            for value in ["windows", "invalid", ""] {
                assert_eq!(
                    request_with_status(
                        address,
                        "PUT",
                        "/api/settings",
                        &format!(r#"{{"key":"calculator_mode","value":"{value}"}}"#)
                    )
                    .0,
                    400
                );
            }
            assert_eq!(
                request(address, "GET", "/api/settings", "")["calculator_mode"],
                "component"
            );
            request(
                address,
                "PUT",
                "/api/settings",
                r#"{"key":"calculator_mode","value":"system"}"#,
            );
            assert_eq!(
                request(address, "GET", "/api/settings", "")["calculator_mode"],
                "system"
            );
        })
        .await
        .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn backup_retention_can_be_saved_and_rejects_invalid_values() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(Arc::new(Mutex::new(db)), unlocked))
                .await
                .unwrap();
        });
        tokio::task::spawn_blocking(move || {
            assert_eq!(
                request(address, "GET", "/api/settings", "")["backup_retention_days"],
                "15"
            );
            let body = r#"{"key":"backup_retention_days","value":"30"}"#;
            assert_eq!(
                request_with_status(address, "PUT", "/api/settings", body).0,
                200
            );
            for value in ["", "0", "-1", "1.5", "+1", "4294967296"] {
                let body = json!({"key":"backup_retention_days","value":value}).to_string();
                assert_eq!(
                    request_with_status(address, "PUT", "/api/settings", &body).0,
                    400
                );
            }
            assert_eq!(
                request(address, "GET", "/api/settings", "")["backup_retention_days"],
                "30"
            );
        })
        .await
        .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn start_page_and_last_page_are_saved_and_validated() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(Arc::new(Mutex::new(db)), unlocked))
                .await
                .unwrap();
        });
        tokio::task::spawn_blocking(move || {
            assert_eq!(
                request(address, "GET", "/api/settings", "")["start_page"],
                "dashboard"
            );
            for value in [
                "dashboard",
                "ledger",
                "accounts",
                "cards",
                "calendar",
                "recent",
            ] {
                let body = json!({"key": "start_page", "value": value}).to_string();
                assert_eq!(
                    request_with_status(address, "PUT", "/api/settings", &body).0,
                    200
                );
            }
            assert_eq!(
                request_with_status(
                    address,
                    "PUT",
                    "/api/settings",
                    r#"{"key":"start_page","value":"search"}"#
                )
                .0,
                400
            );
            assert_eq!(
                request_with_status(
                    address,
                    "PUT",
                    "/api/settings",
                    r#"{"key":"last_page","value":"report"}"#
                )
                .0,
                400
            );
            request(
                address,
                "PUT",
                "/api/settings",
                r#"{"key":"last_page","value":"calendar"}"#,
            );
            let settings = request(address, "GET", "/api/settings", "");
            assert_eq!(settings["start_page"], "recent");
            assert_eq!(settings["last_page"], "calendar");
        })
        .await
        .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn window_settings_are_saved_and_enforce_minimum_size() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(Arc::new(Mutex::new(db)), unlocked))
                .await
                .unwrap();
        });
        tokio::task::spawn_blocking(move || {
            let settings = request(address, "GET", "/api/settings", "");
            assert_eq!(settings["window_width"], "1280");
            assert_eq!(settings["window_height"], "800");
            assert_eq!(settings["window_mode"], "normal");

            request(
                address,
                "PUT",
                "/api/settings",
                r#"{"key":"window_mode","value":"fullscreen"}"#,
            );
            assert_eq!(
                request(address, "GET", "/api/settings", "")["window_mode"],
                "fullscreen"
            );

            for body in [
                r#"{"key":"window_mode","value":"maximized"}"#,
                r#"{"key":"window_width","value":"1279"}"#,
                r#"{"key":"window_height","value":"799"}"#,
            ] {
                assert_eq!(
                    request_with_status(address, "PUT", "/api/settings", body).0,
                    400
                );
            }
            let settings = request(address, "GET", "/api/settings", "");
            assert_eq!(settings["window_width"], "1280");
            assert_eq!(settings["window_height"], "800");
        })
        .await
        .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn font_family_can_be_saved_and_validated() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(Arc::new(Mutex::new(db)), unlocked))
                .await
                .unwrap();
        });
        tokio::task::spawn_blocking(move || {
            assert_eq!(
                request(address, "GET", "/api/settings", "")["font_family"],
                "Malgun Gothic"
            );
            request(
                address,
                "PUT",
                "/api/settings",
                r#"{"key":"font_family","value":"Gulim"}"#,
            );
            assert_eq!(
                request(address, "GET", "/api/settings", "")["font_family"],
                "Gulim"
            );
            request(
                address,
                "PUT",
                "/api/settings",
                r#"{"key":"font_family","value":"system-ui"}"#,
            );
            assert_eq!(
                request(address, "GET", "/api/settings", "")["font_family"],
                "system-ui"
            );
            assert_eq!(
                request_with_status(
                    address,
                    "PUT",
                    "/api/settings",
                    r#"{"key":"font_family","value":"invalid"}"#
                )
                .0,
                400
            );
            assert_eq!(
                request(address, "GET", "/api/settings", "")["font_family"],
                "system-ui"
            );
        })
        .await
        .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn font_size_can_be_saved_and_validated() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let db = Arc::new(Mutex::new(db));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server_db = Arc::clone(&db);
        let server = tokio::spawn(async move {
            axum::serve(listener, router(server_db, unlocked))
                .await
                .unwrap();
        });
        tokio::task::spawn_blocking(move || {
            assert_eq!(
                request(address, "GET", "/api/settings", "")["font_size"],
                "14"
            );
            for value in ["12", "14", "16", "18"] {
                let body = format!(r#"{{"key":"font_size","value":"{value}"}}"#);
                assert_eq!(
                    request_with_status(address, "PUT", "/api/settings", &body).0,
                    200
                );
                assert_eq!(
                    request(address, "GET", "/api/settings", "")["font_size"],
                    value
                );
            }
            for value in ["", "10", "15", "18px"] {
                let body = format!(r#"{{"key":"font_size","value":"{value}"}}"#);
                assert_eq!(
                    request_with_status(address, "PUT", "/api/settings", &body).0,
                    400
                );
            }
            assert_eq!(
                request(address, "GET", "/api/settings", "")["font_size"],
                "18"
            );
        })
        .await
        .unwrap();
        server.abort();
        let db = db.lock().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        assert_eq!(
            db.query_row(
                "SELECT setting_value FROM settings WHERE setting_key='font_size'",
                [],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
            "18"
        );
    }

    #[tokio::test]
    async fn transaction_amounts_keep_full_integer_precision() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch(
            "INSERT INTO accounts(id,init_balance,is_active) VALUES(7,1,1),(8,100,0);
             INSERT INTO ledger(date,title,income,expense) VALUES('2026-01-01','ledger',9007199254740993,2);
             INSERT INTO account_entries(account_id,date,title,deposit,withdrawal) VALUES(7,'2026-01-01','account',9007199254740993,2);",
        )
        .unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let db = Arc::new(Mutex::new(db));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(db, unlocked)).await.unwrap();
        });
        tokio::task::spawn_blocking(move || {
            let ledger = request(address, "GET", "/api/ledger?from=2026-01-01", "");
            assert_eq!(ledger["rows"][0]["income"], "9007199254740993");
            assert_eq!(ledger["rows"][0]["expense"], "2");
            assert_eq!(ledger["balance_difference"], "-1");
            let account = request(address, "GET", "/api/accounts/7?from=2026-01-01", "");
            assert_eq!(account["rows"][0]["deposit"], "9007199254740993");
            assert_eq!(account["rows"][0]["withdrawal"], "2");
        })
        .await
        .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn card_schedule_route_and_account_maturity_are_available() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch(
            "INSERT INTO cards(id,company,name) VALUES(1,'Company','Card');
             INSERT INTO card_charges(card_id,amount,fee,paid,pay_date) VALUES(1,100,5,0,NULL);
             INSERT INTO accounts(id,maturity_date,is_active) VALUES(1,'2026-03-01',1);",
        )
        .unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let db = Arc::new(Mutex::new(db));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(db, unlocked)).await.unwrap();
        });
        tokio::task::spawn_blocking(move || {
            let result = request(address, "GET", "/api/cards/schedule?months=3", "");
            assert_eq!(result["months"].as_array().unwrap().len(), 3);
            assert_eq!(result["total"]["undated"], "105");
            assert_eq!(result["total"]["total"], "105");
            for count in [6, 12] {
                let path = format!("/api/cards/schedule?months={count}");
                assert_eq!(
                    request(address, "GET", &path, "")["months"]
                        .as_array()
                        .unwrap()
                        .len(),
                    count
                );
            }
            assert_eq!(
                request(address, "GET", "/api/accounts", "")[0]["maturity_date"],
                "2026-03-01"
            );
            for path in [
                "/api/cards/schedule?months=4",
                "/api/cards/schedule?months=invalid",
                "/api/cards/schedule?installments_only=invalid",
            ] {
                let (status, body) = request_with_status(address, "GET", path, "");
                assert_eq!(status, 400);
                assert!(body["error"].is_string());
            }
        })
        .await
        .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn ledger_search_summarizes_all_filtered_pages() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        for _ in 0..101 {
            db.execute(
                "INSERT INTO ledger(date,title,income,expense) VALUES('2026-01-01','match',2,3)",
                [],
            )
            .unwrap();
        }
        db.execute(
            "INSERT INTO ledger(date,title,income,expense) VALUES('2026-01-01','other',900,900)",
            [],
        )
        .unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let db = Arc::new(Mutex::new(db));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(db, unlocked)).await.unwrap();
        });
        tokio::task::spawn_blocking(move || {
            let first_page = request(address, "GET", "/api/ledger/search?title=match&page=1", "");
            assert_eq!(first_page["rows"].as_array().unwrap().len(), 100);
            assert_eq!(first_page["has_more"], true);
            assert_eq!(first_page["total_count"], 101);
            assert_eq!(first_page["total_income"], "202");
            assert_eq!(first_page["total_expense"], "303");
            assert_eq!(first_page["net_amount"], "-101");

            let second_page = request(address, "GET", "/api/ledger/search?title=match&page=2", "");
            assert_eq!(second_page["rows"].as_array().unwrap().len(), 1);
            assert_eq!(second_page["has_more"], false);
            assert_eq!(second_page["total_count"], first_page["total_count"]);
            assert_eq!(second_page["total_income"], first_page["total_income"]);
            assert_eq!(second_page["total_expense"], first_page["total_expense"]);
            assert_eq!(second_page["net_amount"], first_page["net_amount"]);

            let empty = request(address, "GET", "/api/ledger/search?title=missing", "");
            assert_eq!(empty["total_count"], 0);
            assert_eq!(empty["total_income"], "0");
            assert_eq!(empty["total_expense"], "0");
            assert_eq!(empty["net_amount"], "0");
        })
        .await
        .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn ledger_search_reports_summary_overflow() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch(
            "INSERT INTO ledger(date,title,income) VALUES
                 ('2026-01-01','large',9223372036854775807),
                 ('2026-01-01','overflow',1);",
        )
        .unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let db = Arc::new(Mutex::new(db));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(db, unlocked)).await.unwrap();
        });
        tokio::task::spawn_blocking(move || {
            let (status, body) = request_with_status(address, "GET", "/api/ledger/search", "");
            assert_eq!(status, 500);
            assert!(body["error"]
                .as_str()
                .unwrap()
                .contains("검색 결과 합계를 계산할 수 없습니다"));
        })
        .await
        .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn ledger_search_reports_net_amount_overflow() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch(
            "INSERT INTO ledger(date,title,income,expense)
             VALUES('2026-01-01','overflow',9223372036854775807,-1);",
        )
        .unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let db = Arc::new(Mutex::new(db));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(db, unlocked)).await.unwrap();
        });
        tokio::task::spawn_blocking(move || {
            let (status, body) = request_with_status(address, "GET", "/api/ledger/search", "");
            assert_eq!(status, 500);
            assert!(body["error"]
                .as_str()
                .unwrap()
                .contains("순수지 계산 중 정수 오버플로"));
        })
        .await
        .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn category_assignment_updates_scoped_rows_atomically() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch(
            "INSERT INTO categories(code,name) VALUES('01','수입'),('11','기존'),('12','변경');
             INSERT INTO accounts(id) VALUES(7);
             INSERT INTO cards(id) VALUES(8);
             INSERT INTO ledger(id,date,title,expense,category_code) VALUES(1,'2026-01-01','ledger',10,'11');
             INSERT INTO ledger(id,date,title,income,category_code) VALUES(4,'2026-01-01','income',40,'01');
             INSERT INTO account_entries(id,account_id,date,title,withdrawal,category_code) VALUES(2,7,'2026-01-01','account',20,'11');
             INSERT INTO card_charges(id,card_id,used_date,title,amount,category_code) VALUES
                 (3,8,'2026-01-01','card',30,'11'),
                 (9007199254740993,8,'2026-01-01','large id',30,'11');",
        )
        .unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let db = Arc::new(Mutex::new(db));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server_db = Arc::clone(&db);
        let server = tokio::spawn(async move {
            axum::serve(listener, router(server_db, unlocked))
                .await
                .unwrap();
        });
        tokio::task::spawn_blocking(move || {
            for body in [
                r#"{"kind":"ledger","ids":["1"],"category_code":"12"}"#,
                r#"{"kind":"account_entry","owner_id":7,"ids":["2"],"category_code":"12"}"#,
                r#"{"kind":"card_charge","owner_id":8,"ids":["3"],"category_code":"12"}"#,
                r#"{"kind":"card_charge","owner_id":8,"ids":["9007199254740993"],"category_code":"12"}"#,
                r#"{"kind":"ledger","ids":["4"],"category_code":"12"}"#,
            ] {
                assert_eq!(
                    request(address, "PUT", "/api/categories/assign", body)["count"],
                    1
                );
            }
            assert_eq!(
                request_with_status(
                    address,
                    "PUT",
                    "/api/categories/assign",
                    r#"{"kind":"account_entry","owner_id":7,"ids":["2","99"],"category_code":"11"}"#,
                )
                .0,
                404
            );
            assert_eq!(
                request_with_status(
                    address,
                    "PUT",
                    "/api/categories/assign",
                    r#"{"kind":"ledger","ids":["1"],"category_code":"missing"}"#,
                )
                .0,
                400
            );
        })
        .await
        .unwrap();
        server.abort();
        let db = db.lock().unwrap();
        for (table, id) in [("ledger", 1), ("account_entries", 2), ("card_charges", 3)] {
            assert_eq!(
                db.query_row(
                    &format!("SELECT category_code FROM {table} WHERE id=?"),
                    [id],
                    |row| row.get::<_, String>(0)
                )
                .unwrap(),
                "12"
            );
        }
        assert_eq!(
            db.query_row(
                "SELECT category_code FROM card_charges WHERE id=9007199254740993",
                [],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
            "12"
        );
        assert_eq!(
            db.query_row("SELECT income FROM ledger WHERE id=4", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(
            db.query_row("SELECT expense FROM ledger WHERE id=4", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            40
        );
    }

    #[tokio::test]
    async fn category_deletion_preserves_referenced_categories_and_nonempty_groups() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch(
            "INSERT INTO category_groups(code,name) VALUES('0','수입'),('1','지출'),('2','빈 대분류');
             INSERT INTO categories(code,name) VALUES('01','급여'),('11','식비'),('12','교통'),('13','기타');
             INSERT INTO ledger(date,title,expense,category_code) VALUES('2026-01-01','식사',100,'11');
             INSERT INTO category_budgets(category_code,amount) VALUES('11',0);
             INSERT INTO recurring_rules(frequency,anchor_month,execution_type,execution_day,target_type,title,amount,category_code)
                 VALUES('monthly','2026-01','day',1,'ledger','정기 거래',100,'12');",
        )
        .unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let db = Arc::new(Mutex::new(db));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server_db = Arc::clone(&db);
        let server = tokio::spawn(async move {
            axum::serve(listener, router(server_db, unlocked))
                .await
                .unwrap();
        });
        tokio::task::spawn_blocking(move || {
            let groups = request(address, "GET", "/api/categories/manage", "");
            let expense_group = groups["groups"]
                .as_array()
                .unwrap()
                .iter()
                .find(|group| group["code"] == "1")
                .unwrap();
            assert_eq!(expense_group["categories"][0]["usage_count"], 2);
            assert_eq!(expense_group["categories"][1]["usage_count"], 1);

            for (body, expected_status) in [
                (r#"{"kind":"category","code":"11"}"#, 409),
                (r#"{"kind":"category","code":"12"}"#, 409),
                (r#"{"kind":"group","code":"1"}"#, 409),
                (r#"{"kind":"group","code":"0"}"#, 400),
            ] {
                let (status, _) =
                    request_with_status(address, "DELETE", "/api/categories/manage", body);
                assert_eq!(status, expected_status);
            }
            assert_eq!(
                request(
                    address,
                    "DELETE",
                    "/api/categories/manage",
                    r#"{"kind":"category","code":"13"}"#,
                )["ok"],
                true
            );
            assert_eq!(
                request(
                    address,
                    "DELETE",
                    "/api/categories/manage",
                    r#"{"kind":"group","code":"2"}"#,
                )["ok"],
                true
            );
        })
        .await
        .unwrap();
        server.abort();
        let db = db.lock().unwrap();
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM categories WHERE code IN ('11','12')",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
            2
        );
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM categories WHERE code='13'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
            0
        );
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM category_groups WHERE code='2'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
            0
        );
    }

    #[tokio::test]
    async fn text_assignment_is_scoped_validated_and_atomic() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch(
            "INSERT INTO accounts(id) VALUES(7),(9);
             INSERT INTO cards(id,name) VALUES(8,'Card A');
             INSERT INTO ledger(id,date,title,memo,transaction_date) VALUES
                 (1,'2026-01-01','old','old','2026-01-02'),(2,'2026-01-01','old','old',NULL);
             INSERT INTO account_entries(id,account_id,date,title,memo,transaction_date) VALUES
                 (3,7,'2026-01-01','old','old','2026-01-02'),(4,9,'2026-01-01','other','other',NULL);
             INSERT INTO card_charges(id,card_id,used_date,title,amount,memo) VALUES
                 (9007199254740993,8,'2026-01-01','old',10,'old');",
        ).unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let db = Arc::new(Mutex::new(db));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server_db = Arc::clone(&db);
        let server = tokio::spawn(async move {
            axum::serve(listener, router(server_db, unlocked))
                .await
                .unwrap();
        });
        tokio::task::spawn_blocking(move || {
            let path = "/api/transactions/assign-text";
            for body in [
                r#"{"kind":"ledger","ids":["1","2"],"field":"title","value":"  변경  "}"#,
                r#"{"kind":"ledger","ids":["1"],"field":"memo","value":" ledger "}"#,
                r#"{"kind":"account_entry","owner_id":7,"ids":["3"],"field":"title","value":"통장"}"#,
                r#"{"kind":"account_entry","owner_id":7,"ids":["3"],"field":"memo","value":""}"#,
                r#"{"kind":"card_charge","owner_id":8,"ids":["9007199254740993"],"field":"title","value":"카드"}"#,
                r#"{"kind":"card_charge","owner_id":8,"ids":["9007199254740993"],"field":"memo","value":"카드 메모"}"#,
            ] {
                assert_eq!(request_with_status(address, "PUT", path, body).0, 200);
            }
            for (body, status) in [
                (r#"{"kind":"ledger","ids":["1","99"],"field":"memo","value":"rollback"}"#, 404),
                (r#"{"kind":"account_entry","owner_id":7,"ids":["3","4"],"field":"title","value":"rollback"}"#, 404),
                (r#"{"kind":"ledger","ids":["1","1"],"field":"memo","value":"duplicate"}"#, 400),
                (r#"{"kind":"ledger","ids":["1"],"field":"title","value":"   "}"#, 400),
                (r#"{"kind":"ledger","ids":["1"],"field":"category_code","value":"11"}"#, 400),
                (r#"{"kind":"ledger","owner_id":7,"ids":["1"],"field":"memo","value":"invalid"}"#, 400),
            ] {
                assert_eq!(request_with_status(address, "PUT", path, body).0, status);
            }
            let long_title = serde_json::json!({"kind":"card_charge","owner_id":8,"ids":["9007199254740993"],"field":"title","value":"가".repeat(101)}).to_string();
            assert_eq!(request_with_status(address, "PUT", path, &long_title).0, 400);
            let card_memo_path = "/api/transactions/add-card-memo";
            for body in [
                r#"{"kind":"ledger","ids":["1"],"card_id":8}"#,
                r#"{"kind":"account_entry","owner_id":7,"ids":["3"],"card_id":8}"#,
            ] {
                assert_eq!(
                    request_with_status(address, "PUT", card_memo_path, body).0,
                    200
                );
            }
            assert_eq!(
                request_with_status(
                    address,
                    "PUT",
                    card_memo_path,
                    r#"{"kind":"ledger","ids":["1"],"card_id":8}"#,
                )
                .0,
                200
            );
            assert_eq!(
                request_with_status(
                    address,
                    "PUT",
                    card_memo_path,
                    r#"{"kind":"account_entry","owner_id":7,"ids":["3","99"],"card_id":8}"#,
                )
                .0,
                404
            );
            assert_eq!(
                request_with_status(
                    address,
                    "PUT",
                    card_memo_path,
                    r#"{"kind":"ledger","ids":["1","2"],"card_id":8}"#,
                )
                .0,
                404
            );
            assert_eq!(
                request_with_status(
                    address,
                    "PUT",
                    card_memo_path,
                    r#"{"kind":"account_entry","owner_id":9,"ids":["4"],"card_id":8}"#,
                )
                .0,
                404
            );
            assert_eq!(
                request_with_status(
                    address,
                    "PUT",
                    card_memo_path,
                    r#"{"kind":"card_charge","owner_id":8,"ids":["9007199254740993"],"card_id":8}"#,
                )
                .0,
                400
            );
            assert_eq!(
                request_with_status(
                    address,
                    "PUT",
                    card_memo_path,
                    r#"{"kind":"ledger","ids":["1"],"card_id":99}"#,
                )
                .0,
                404
            );
        }).await.unwrap();
        server.abort();
        let db = db.lock().unwrap();
        assert_eq!(
            db.query_row(
                "SELECT group_concat(title, ',') FROM ledger ORDER BY id",
                [],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
            "변경,변경"
        );
        assert_eq!(
            db.query_row("SELECT memo FROM ledger WHERE id=1", [], |row| row
                .get::<_, String>(0))
                .unwrap(),
            "ledger · 카드: Card A"
        );
        assert_eq!(
            db.query_row("SELECT memo FROM account_entries WHERE id=3", [], |row| row
                .get::<_, String>(0))
                .unwrap(),
            "카드: Card A"
        );
        assert_eq!(
            db.query_row("SELECT title FROM account_entries WHERE id=3", [], |row| {
                row.get::<_, String>(0)
            })
            .unwrap(),
            "통장"
        );
        assert_eq!(
            db.query_row("SELECT title FROM account_entries WHERE id=4", [], |row| {
                row.get::<_, String>(0)
            })
            .unwrap(),
            "other"
        );
        assert_eq!(
            db.query_row(
                "SELECT title FROM card_charges WHERE id=9007199254740993",
                [],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
            "카드"
        );
        assert_eq!(
            db.query_row(
                "SELECT memo FROM card_charges WHERE id=9007199254740993",
                [],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
            "카드 메모"
        );
    }

    #[tokio::test]
    async fn account_transfer_validates_and_saves_atomically() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch(
            "INSERT INTO accounts(id,bank,name) VALUES(7,'A은행','생활비'),(9,'B은행','저축');",
        )
        .unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let db = Arc::new(Mutex::new(db));
        let server_db = db.clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(server_db, unlocked))
                .await
                .unwrap();
        });
        let test_db = db.clone();
        tokio::task::spawn_blocking(move || {
            let valid = r#"{"date":"2026-11-25","title":" 이체 ","from_account":7,"to_account":9,"amount":"100","fee":"3"}"#;
            for body in [
                r#"{"date":"2026-11-25","title":"이체","from_account":7,"to_account":7,"amount":"100","fee":"0"}"#,
                r#"{"date":"2026-11-25","title":"이체","from_account":7,"to_account":10,"amount":"100","fee":"0"}"#,
                r#"{"date":"2026-02-30","title":"이체","from_account":7,"to_account":9,"amount":"100","fee":"0"}"#,
                r#"{"date":"2026-11-25","title":" ","from_account":7,"to_account":9,"amount":"100","fee":"0"}"#,
                r#"{"date":"2026-11-25","title":"이체","from_account":7,"to_account":9,"amount":"0","fee":"0"}"#,
                r#"{"date":"2026-11-25","title":"이체","from_account":7,"to_account":9,"amount":"1","fee":"-1"}"#,
                r#"{"date":"2026-11-25","title":"이체","from_account":7,"to_account":9,"amount":"9223372036854775807","fee":"1"}"#,
            ] {
                assert_eq!(request_with_status(address, "POST", "/api/accounts/transfer", body).0, 400);
            }
            assert_eq!(request(address, "POST", "/api/accounts/transfer", valid)["ok"], true);
            let db = test_db.lock().unwrap();
            let entries = db.prepare("SELECT account_id,date,title,deposit,withdrawal,memo FROM account_entries ORDER BY account_id")
                .unwrap().query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?, row.get::<_, i64>(3)?, row.get::<_, i64>(4)?, row.get::<_, Option<String>>(5)?)))
                .unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
            assert_eq!(entries, vec![
                (7, "2026-11-25".into(), "이체".into(), 0, 103, Some("입금통장: B은행 - 저축".to_string())),
                (9, "2026-11-25".into(), "이체".into(), 100, 0, Some("출금통장: A은행 - 생활비".to_string())),
            ]);
            db.execute_batch("CREATE TRIGGER reject_transfer BEFORE INSERT ON account_entries WHEN NEW.account_id=9 BEGIN SELECT RAISE(ABORT, 'rejected'); END;").unwrap();
            drop(db);
            assert_eq!(request_with_status(address, "POST", "/api/accounts/transfer", valid).0, 500);
        }).await.unwrap();
        let db = db.lock().unwrap();
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM account_entries", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            2
        );
        drop(db);
        server.abort();
    }

    #[tokio::test]
    async fn account_entry_categories_can_be_saved_and_returned() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch(
            "INSERT INTO accounts(id) VALUES(7);
             INSERT INTO categories(code,name) VALUES('11','식비'),('12','교통');",
        )
        .unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let db = Arc::new(Mutex::new(db));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(db, unlocked)).await.unwrap();
        });
        tokio::task::spawn_blocking(move || {
            let created = request(
                address,
                "POST",
                "/api/accounts/7",
                r#"{"date":"2026-01-01","title":"지출","withdrawal":100,"category_code":"11","memo":"  식사  "}"#,
            );
            let id = created["id"].as_i64().unwrap();
            let ledger = request(address, "GET", "/api/ledger?from=2026-01-01", "");
            assert_eq!(ledger["rows"].as_array().unwrap().len(), 1);
            assert_eq!(ledger["rows"][0]["title"], "지출");
            assert_eq!(ledger["rows"][0]["expense"], "100");
            assert_eq!(ledger["rows"][0]["category_code"], "11");
            assert_eq!(ledger["rows"][0]["memo"], "식사");
            let listed = request(
                address,
                "GET",
                "/api/accounts/7?from=2026-01-01",
                "",
            );
            assert_eq!(listed["rows"][0]["category_code"], "11");
            assert_eq!(listed["rows"][0]["id"], id.to_string());
            assert_eq!(listed["rows"][0]["category"], "식비");
            assert_eq!(
                request_with_status(
                    address,
                    "PUT",
                    &format!("/api/accounts/7/entries/{id}"),
                    r#"{"date":"2026-01-01","title":"지출","withdrawal":100,"category_code":"missing"}"#,
                )
                .0,
                400
            );
            request(
                address,
                "PUT",
                &format!("/api/accounts/7/entries/{id}"),
                r#"{"date":"2026-01-01","title":"지출","withdrawal":100,"category_code":"12"}"#,
            );
            assert_eq!(
                request(
                    address,
                    "GET",
                    "/api/accounts/7?from=2026-01-01",
                    "",
                )["rows"][0]["category_code"],
                "12"
            );
            assert_eq!(
                request(address, "GET", "/api/ledger?from=2026-01-01", "")["rows"]
                    .as_array()
                    .unwrap()
                    .len(),
                1
            );
        })
        .await
        .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn new_transactions_trim_title_and_memo() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch("INSERT INTO accounts(id) VALUES(7); INSERT INTO cards(id) VALUES(8);")
            .unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let db = Arc::new(Mutex::new(db));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server_db = Arc::clone(&db);
        let server = tokio::spawn(async move {
            axum::serve(listener, router(server_db, unlocked))
                .await
                .unwrap();
        });

        tokio::task::spawn_blocking(move || {
            request(address, "POST", "/api/ledger",
                r#"{"date":"2026-01-01","title":"  품목 이름  ","expense":"10","memo":"  첫 줄\n둘째 줄  "}"#);
            request(address, "POST", "/api/accounts/7",
                r#"{"date":"2026-01-01","title":"  품목 이름  ","withdrawal":"10","memo":"  첫 줄\n둘째 줄  "}"#);
            request(address, "POST", "/api/cards/8/charges",
                r#"{"used_date":"2026-01-01","pay_date":"2026-02-01","title":"  품목 이름  ","amount":"10","fee":"0","installments":"0","paid":false,"memo":"  첫 줄\n둘째 줄  ","save_to_ledger":true}"#);
        })
        .await
        .unwrap();
        let db = db.lock().unwrap();
        for (table, count) in [("ledger", 3), ("account_entries", 1), ("card_charges", 1)] {
            let mut statement = db
                .prepare(&format!("SELECT title,memo FROM {table}"))
                .unwrap();
            let rows = statement
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
            assert_eq!(rows.len(), count);
            for row in rows {
                assert_eq!(row, ("품목 이름".to_string(), "첫 줄\n둘째 줄".to_string()));
            }
        }
        server.abort();
    }

    #[tokio::test]
    async fn exit_confirmation_can_be_saved_and_validated() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(Arc::new(Mutex::new(db)), unlocked))
                .await
                .unwrap();
        });
        tokio::task::spawn_blocking(move || {
            assert_eq!(
                request(address, "GET", "/api/settings", "")["confirm_exit"],
                "yes"
            );
            request(
                address,
                "PUT",
                "/api/settings",
                r#"{"key":"confirm_exit","value":"no"}"#,
            );
            assert_eq!(
                request(address, "GET", "/api/settings", "")["confirm_exit"],
                "no"
            );
            assert_eq!(
                request_with_status(
                    address,
                    "PUT",
                    "/api/settings",
                    r#"{"key":"confirm_exit","value":"invalid"}"#
                )
                .0,
                400
            );
            assert_eq!(
                request(address, "GET", "/api/settings", "")["confirm_exit"],
                "no"
            );
            request(
                address,
                "PUT",
                "/api/settings",
                r#"{"key":"confirm_exit","value":"yes"}"#,
            );
            assert_eq!(
                request(address, "GET", "/api/settings", "")["confirm_exit"],
                "yes"
            );
        })
        .await
        .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn card_payment_routes_round_trip_preview_and_prevent_replay() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch(
            "INSERT INTO categories(code,name) VALUES('11','테스트');
             INSERT INTO accounts(id,bank,account_number,owner) VALUES(7,'Bank','123','Owner');
             INSERT INTO cards(id,name,account_id) VALUES(1,'Card',7);
            INSERT INTO card_charges(id,card_id,used_date,pay_date,title,amount,fee,paid,category_code,memo)
            VALUES(9007199254740993,1,'2026-02-01','2026-03-10','First',101,5,0,'11','식사');",
        )
        .unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let db = Arc::new(Mutex::new(db));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server_db = Arc::clone(&db);
        let server = tokio::spawn(async move {
            axum::serve(listener, router(server_db, unlocked))
                .await
                .unwrap();
        });
        tokio::task::spawn_blocking(move || {
            let preview = request(address, "GET", "/api/cards/1/payment?month=2026-03", "");
            assert_eq!(preview["rows"][0]["id"], "9007199254740993");
            let selected = request(
                address,
                "POST",
                "/api/cards/1/payment/preview",
                r#"{"ids":["9007199254740993"]}"#,
            );
            assert_eq!(selected, preview);
            let body = json!({
                "month": "2026-03", "preview": preview,
            })
            .to_string();
            assert_eq!(
                request(address, "POST", "/api/cards/1/payment", &body)["count"],
                1
            );
            assert_eq!(
                request_with_status(address, "POST", "/api/cards/1/payment", &body).0,
                409
            );
            assert_eq!(
                request_with_status(
                    address,
                    "POST",
                    "/api/cards/1/payment/preview",
                    r#"{"ids":["9007199254740993"]}"#
                )
                .0,
                409
            );
            let db_guard = db.lock().unwrap();
            assert_eq!(
                db_guard.query_row("SELECT expense FROM ledger", [], |row| row.get::<_, i64>(0))
                    .unwrap(),
                106
            );
            assert_eq!(
                db_guard.query_row("SELECT memo FROM ledger", [], |row| row.get::<_, String>(0))
                    .unwrap(),
                "식사 · 카드: Card"
            );
            assert_eq!(
                db_guard.query_row("SELECT memo FROM account_entries", [], |row| row.get::<_, String>(0))
                    .unwrap(),
                "식사 · 카드: Card"
            );
            assert_eq!(
                db_guard.query_row("SELECT withdrawal FROM account_entries", [], |row| row
                    .get::<_, i64>(0))
                    .unwrap(),
                106
            );
            assert_eq!(
                db_guard.query_row("SELECT category_code FROM account_entries", [], |row| {
                    row.get::<_, String>(0)
                })
                .unwrap(),
                "11"
            );
            db_guard.execute_batch(
                "INSERT INTO ledger(date,title,expense) VALUES('2026-03-11','Manual',1);
                 INSERT INTO account_entries(account_id,date,title,withdrawal) VALUES(7,'2026-03-11','Manual',1);",
            )
            .unwrap();
            drop(db_guard);
            for path in [
                "/api/ledger?from=2026-01-01",
                "/api/accounts/7?from=2026-01-01",
                "/api/ledger/search",
            ] {
                let result = request(address, "GET", path, "");
                let rows = result["rows"].as_array().unwrap();
                let paid = rows.iter().find(|row| row["title"] == "First").unwrap();
                let manual = rows.iter().find(|row| row["title"] == "Manual").unwrap();
                assert_eq!(paid["date"], "2026-03-10");
                assert_eq!(paid["transaction_date"], "2026-02-01");
                assert!(manual.get("transaction_date").unwrap().is_null());
            }
            db.lock().unwrap().execute(
                "INSERT INTO card_charges(id,card_id,used_date,pay_date,title,amount,fee,paid,category_code) VALUES(9007199254740994,1,'2026-01-01','2026-02-10','Selected',8,0,0,'11')",
                [],
            ).unwrap();
            let selected = request(
                address,
                "POST",
                "/api/cards/1/payment/preview",
                r#"{"ids":["9007199254740994"]}"#,
            );
            let selected_body = json!({
                "month": "2026-03", "preview": selected,
                "selected_ids": ["9007199254740994"],
                "add_to_ledger": false, "add_to_account": false,
            }).to_string();
            assert_eq!(request(address, "POST", "/api/cards/1/payment", &selected_body)["count"], 1);
            assert_eq!(request_with_status(address, "POST", "/api/cards/1/payment", &selected_body).0, 409);
            let db = db.lock().unwrap();
            for table in ["ledger", "account_entries"] {
                assert_eq!(
                    db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                        row.get::<_, i64>(0)
                    })
                    .unwrap(),
                    3
                );
            }
        })
        .await
        .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn card_pay_date_bulk_route_updates_selected_rows() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch(
            "INSERT INTO cards(id,name,pay_day,billing_start_month,billing_start_day,billing_end_month,billing_end_day)
             VALUES(1,'Card','13',-1,1,-1,31);
             INSERT INTO card_charges(id,card_id,used_date,pay_date,title,paid)
             VALUES(1,1,'2026-12-03','2026-12-12','Selected',0),
                   (2,1,'2026-12-03','2026-12-12','Unselected',0);",
        )
        .unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let db = Arc::new(Mutex::new(db));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server_db = Arc::clone(&db);
        let server = tokio::spawn(async move {
            axum::serve(listener, router(server_db, unlocked))
                .await
                .unwrap();
        });
        tokio::task::spawn_blocking(move || {
            let result = request(
                address,
                "PUT",
                "/api/cards/1/charges/pay-date",
                r#"{"ids":["1"]}"#,
            );
            assert_eq!(result["count"], 1);
            assert_eq!(result["updated"][0]["id"], "1");
            assert_eq!(result["updated"][0]["pay_date"], "2027-01-13");
            let listing = request(
                address,
                "GET",
                "/api/cards/1/charges?paid=0&pay_through=2027-01",
                "",
            );
            let rows = listing["rows"].as_array().unwrap();
            assert_eq!(rows.len(), 2);
            assert_eq!(
                rows.iter().find(|row| row["id"] == "1").unwrap()["pay_date"],
                "2027-01-13"
            );
            assert_eq!(
                rows.iter().find(|row| row["id"] == "2").unwrap()["pay_date"],
                "2026-12-12"
            );
        })
        .await
        .unwrap();
        let pay_date: String = db
            .lock()
            .unwrap()
            .query_row("SELECT pay_date FROM card_charges WHERE id=1", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(pay_date, "2027-01-13");
        server.abort();
    }

    #[tokio::test]
    async fn cards_list_includes_management_fields() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch(
            "INSERT INTO cards(id,company,name,pay_day,card_number,account_id,memo,billing_start_month,billing_start_day,billing_end_month,billing_end_day)
             VALUES (1,'Company','Card','20','1234',7,'Memo',-1,1,-1,31),
                    (2,'Other','Unlinked',NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL);
             INSERT INTO card_charges(card_id,amount,fee,paid,pay_date) VALUES
                 (1,9007199254740993,10,0,'2026-03-20'),
                 (1,20,3,0,'2026-03-20'),
                 (1,500,0,1,'2026-03-01'),
                 (1,600,0,0,'2026-04-20'),
                 (1,700,0,0,NULL);",
        )
        .unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let response = accounts::cards(State(AppState {
            db: Arc::new(Mutex::new(db)),
            unlocked,
        }))
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let rows: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(rows[0]["id"], 1);
        assert_eq!(rows[0]["pay_day"], "20");
        assert_eq!(rows[0]["card_number"], "1234");
        assert_eq!(rows[0]["account_id"], 7);
        assert_eq!(rows[0]["memo"], "Memo");
        assert_eq!(rows[0]["billing_start_month"], -1);
        assert_eq!(rows[0]["billing_start_day"], 1);
        assert_eq!(rows[0]["billing_end_month"], -1);
        assert_eq!(rows[0]["billing_end_day"], 31);
        assert_eq!(rows[0]["payment"]["pay_date"], "2026-03-20");
        assert_eq!(rows[0]["payment"]["amount"], "9007199254741026");
        assert!(rows[1]["payment"].is_null());
        assert_eq!(rows[1]["pay_day"], "");
        assert!(rows[1]["card_number"].is_null());
        assert!(rows[1]["account_id"].is_null());
        assert!(rows[1]["memo"].is_null());
    }

    #[tokio::test]
    async fn card_order_controls_and_form_position_persist() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch(
            "INSERT INTO accounts(id) VALUES(1);
             INSERT INTO cards(id,company,name,card_number,account_id) VALUES
                 (1,'Company','First','1',1),(2,'Company','Second','2',1),(3,'Company','Third','3',1);",
        ).unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let db = Arc::new(Mutex::new(db));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server_db = Arc::clone(&db);
        let test_db = Arc::clone(&db);
        let server = tokio::spawn(async move {
            axum::serve(listener, router(server_db, unlocked))
                .await
                .unwrap();
        });
        tokio::task::spawn_blocking(move || {
            request(address, "PUT", "/api/cards/order", r#"{"id":3,"direction":"up"}"#);
            assert_eq!(request(address, "GET", "/api/cards", "")[1]["id"], 3);
            assert_eq!(request(address, "GET", "/api/cards/manage?id=3", "")["sort_position"], "2");
            assert_eq!(request_with_status(address, "PUT", "/api/cards/order", r#"{"id":1,"direction":"up"}"#).0, 409);
            assert_eq!(request_with_status(address, "PUT", "/api/cards/order", r#"{"id":9,"direction":"up"}"#).0, 404);
            assert_eq!(request_with_status(address, "PUT", "/api/cards/order", r#"{"id":1,"direction":"bad"}"#).0, 400);
            let body = r#"{"company":"Company","name":"Changed","card_number":"3","account_id":"1","sort_position":"1"}"#;
            request(address, "PUT", "/api/cards/manage?id=3", body);
            assert_eq!(request(address, "GET", "/api/cards", "")[0]["id"], 3);
            assert_eq!(request_with_status(address, "PUT", "/api/cards/manage?id=3",
                r#"{"company":"Company","name":"Invalid","card_number":"3","account_id":"1","sort_position":"4"}"#).0, 400);
            assert_eq!(request(address, "GET", "/api/cards/manage?id=3", "")["name"], "Changed");
            let created = request(address, "POST", "/api/cards/manage",
                r#"{"company":"Company","name":"New","card_number":"4","account_id":"1","sort_position":"2"}"#);
            assert_eq!(request(address, "GET", "/api/cards", "")[1]["id"], created["id"]);
            test_db.lock().unwrap().execute_batch(
                "CREATE TRIGGER reject_card_order BEFORE UPDATE OF sort_order ON cards
                 WHEN NEW.sort_order=2 BEGIN SELECT RAISE(FAIL, 'order failed'); END;"
            ).unwrap();
            assert_eq!(request_with_status(address, "PUT", "/api/cards/manage?id=3",
                r#"{"company":"Company","name":"Should roll back","card_number":"3","account_id":"1","sort_position":"3"}"#).0, 500);
            let unchanged = request(address, "GET", "/api/cards/manage?id=3", "");
            assert_eq!(unchanged["name"], "Changed");
            assert_eq!(unchanged["sort_position"], "1");
        }).await.unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn card_management_validates_and_round_trips_fields() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute(
            "INSERT INTO accounts(id,bank,name) VALUES(1,'Bank','Account')",
            [],
        )
        .unwrap();
        let state = AppState {
            unlocked: unlocked_on_start(&db).unwrap(),
            db: Arc::new(Mutex::new(db)),
        };
        let mut input = json!({
            "company": "Company", "name": "Card", "card_number": "test-card",
            "account_id": "1", "card_password": "test-password", "cvc": "123",
            "expiry": "2030-02", "pay_day": "20",
            "billing_start_month": "-2", "billing_start_day": "31",
            "billing_end_month": "-1", "billing_end_day": "1",
            "credit_limit": "9223372036854775807", "cash_service_limit": "",
            "loan_limit": "0", "issued_at": "2026-02-28", "memo": "Note"
        });
        for (field, invalid, expected) in [
            ("company", "", StatusCode::BAD_REQUEST),
            ("name", "", StatusCode::BAD_REQUEST),
            ("card_number", "", StatusCode::BAD_REQUEST),
            ("account_id", "", StatusCode::BAD_REQUEST),
            ("account_id", "999", StatusCode::CONFLICT),
            ("cvc", "12", StatusCode::BAD_REQUEST),
            ("expiry", "2030-13", StatusCode::BAD_REQUEST),
            ("pay_day", "32", StatusCode::BAD_REQUEST),
            ("billing_start_day", "", StatusCode::BAD_REQUEST),
            ("billing_end_day", "32", StatusCode::BAD_REQUEST),
            ("billing_start_month", "1", StatusCode::BAD_REQUEST),
            ("billing_start_month", "0", StatusCode::BAD_REQUEST),
            ("credit_limit", "-1", StatusCode::BAD_REQUEST),
            (
                "credit_limit",
                "9223372036854775808",
                StatusCode::BAD_REQUEST,
            ),
            ("issued_at", "2026-02-30", StatusCode::BAD_REQUEST),
        ] {
            let old = input[field].clone();
            input[field] = json!(invalid);
            let response = accounts::payment_method_create(
                State(state.clone()),
                axum::extract::Path("cards".to_string()),
                Json(serde_json::from_value(input.clone()).unwrap()),
            )
            .await;
            assert_eq!(response.status(), expected, "field {field}");
            input[field] = old;
        }
        let response = accounts::payment_method_create(
            State(state.clone()),
            axum::extract::Path("cards".to_string()),
            Json(serde_json::from_value(input.clone()).unwrap()),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let response = accounts::payment_method_get(
            State(state.clone()),
            axum::extract::Path("cards".to_string()),
            axum::extract::Query(std::collections::HashMap::from([("id".into(), "1".into())])),
        )
        .await;
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&body).unwrap();
        for field in [
            "company",
            "name",
            "card_number",
            "account_id",
            "card_password",
            "cvc",
            "expiry",
            "pay_day",
            "billing_start_month",
            "billing_start_day",
            "billing_end_month",
            "billing_end_day",
            "credit_limit",
            "cash_service_limit",
            "loan_limit",
            "issued_at",
            "memo",
        ] {
            assert_eq!(saved[field], input[field], "field {field}");
        }
        let response = accounts::cards(State(state.clone())).await;
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let list: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(list[0].get("card_password").is_none());
        assert!(list[0].get("cvc").is_none());
        {
            let db = state.db.lock().unwrap();
            let limits: (Option<i64>, Option<i64>, Option<i64>) = db
                .query_row(
                    "SELECT credit_limit,cash_service_limit,loan_limit FROM cards WHERE id=1",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .unwrap();
            assert_eq!(limits, (Some(i64::MAX), None, Some(0)));
            db.execute(
                "UPDATE cards SET expiry_year=2030,expiry_month=13 WHERE id=1",
                [],
            )
            .unwrap();
        }
        input["expiry"] = json!("2030-13");
        let response = accounts::payment_method_update(
            State(state.clone()),
            axum::extract::Path("cards".to_string()),
            axum::extract::Query(std::collections::HashMap::from([("id".into(), "1".into())])),
            Json(serde_json::from_value(input.clone()).unwrap()),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        {
            let db = state.db.lock().unwrap();
            let month: i64 = db
                .query_row("SELECT expiry_month FROM cards WHERE id=1", [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(month, 13);
        }
        input["expiry"] = json!("");
        input["credit_limit"] = json!("");
        for field in [
            "billing_start_month",
            "billing_start_day",
            "billing_end_month",
            "billing_end_day",
        ] {
            input[field] = json!("");
        }
        let response = accounts::payment_method_update(
            State(state.clone()),
            axum::extract::Path("cards".to_string()),
            axum::extract::Query(std::collections::HashMap::from([("id".into(), "1".into())])),
            Json(serde_json::from_value(input).unwrap()),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let db = state.db.lock().unwrap();
        let cleared: (Option<i64>, Option<i64>) = db
            .query_row(
                "SELECT credit_limit,billing_start_month FROM cards WHERE id=1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(cleared, (None, None));
    }

    #[tokio::test]
    async fn account_management_routes_do_not_collide_with_entries() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute(
            "INSERT INTO cards(id,company,name) VALUES(1,'Company','Card')",
            [],
        )
        .unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(Arc::new(Mutex::new(db)), unlocked))
                .await
                .unwrap();
        });

        tokio::task::spawn_blocking(move || {
            let created = request(
                address,
                "POST",
                "/api/accounts/manage",
                r#"{"bank":"Bank","name":"Account","owner":"Owner","account_number":"123","init_balance":"10"}"#,
            );
            let id = created["id"].as_i64().unwrap();
            let manage = format!("/api/accounts/manage?id={id}");
            let entry = format!("/api/accounts/{id}?from=2024-01-01");
            let account = request(address, "GET", &manage, "");
            assert_eq!(account["name"], "Account");
            assert_eq!(account["init_balance"], "10");
            assert_eq!(request(address, "GET", &entry, "")["balance"], 10);
            request(
                address,
                "PUT",
                &manage,
                r#"{"bank":"Bank","name":"Updated","owner":"Owner","account_number":"123","init_balance":"20"}"#,
            );
            assert_eq!(request(address, "GET", &manage, "")["name"], "Updated");
            assert_eq!(
                request(address, "GET", "/api/cards/manage?id=1", "")["name"],
                "Card"
            );
            request(address, "DELETE", &manage, "");
        })
        .await
        .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn bank_templates_can_be_managed_and_are_validated() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(Arc::new(Mutex::new(db)), unlocked))
                .await
                .unwrap();
        });

        tokio::task::spawn_blocking(move || {
            assert!(
                request(address, "GET", "/api/bank-templates", "")["templates"]
                    .as_array()
                    .unwrap()
                    .is_empty()
            );
            for title in ["".to_string(), "  ".to_string(), "가".repeat(101)] {
                let body = format!(r#"{{"title":{}}}"#, serde_json::json!(title));
                assert_eq!(
                    request_with_status(address, "POST", "/api/bank-templates", &body).0,
                    400
                );
            }
            let created = request(
                address,
                "POST",
                "/api/bank-templates",
                r#"{"title":"  우리은행  "}"#,
            );
            let id = created["id"].as_i64().unwrap();
            assert_eq!(
                request(address, "GET", "/api/bank-templates", "")["templates"][0]["title"],
                "우리은행"
            );
            assert_eq!(
                request_with_status(
                    address,
                    "POST",
                    "/api/bank-templates",
                    r#"{"title":"우리은행"}"#
                )
                .0,
                409
            );
            let path = format!("/api/bank-templates?id={id}");
            request(address, "PUT", &path, r#"{"title":"국민은행"}"#);
            assert_eq!(
                request(address, "GET", "/api/bank-templates", "")["templates"][0]["title"],
                "국민은행"
            );
            request(address, "DELETE", &path, "");
            assert!(
                request(address, "GET", "/api/bank-templates", "")["templates"]
                    .as_array()
                    .unwrap()
                    .is_empty()
            );
            assert_eq!(request_with_status(address, "DELETE", &path, "").0, 404);
        })
        .await
        .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn card_company_templates_can_be_managed_independently() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(Arc::new(Mutex::new(db)), unlocked))
                .await
                .unwrap();
        });
        tokio::task::spawn_blocking(move || {
            let endpoint = "/api/card-company-templates";
            for title in ["".to_string(), "  ".to_string(), "가".repeat(101)] {
                let body = json!({"title": title}).to_string();
                assert_eq!(request_with_status(address, "POST", endpoint, &body).0, 400);
            }
            request(
                address,
                "POST",
                "/api/bank-templates",
                r#"{"title":"같은 이름"}"#,
            );
            let created = request(address, "POST", endpoint, r#"{"title":"  같은 이름  "}"#);
            let path = format!("{endpoint}?id={}", created["id"].as_i64().unwrap());
            assert_eq!(
                request(address, "GET", endpoint, "")["templates"][0]["title"],
                "같은 이름"
            );
            request(address, "PUT", &path, r#"{"title":"변경"}"#);
            assert_eq!(
                request(address, "GET", endpoint, "")["templates"][0]["title"],
                "변경"
            );
            request(address, "DELETE", &path, "");
            assert!(request(address, "GET", endpoint, "")["templates"]
                .as_array()
                .unwrap()
                .is_empty());
            assert_eq!(request_with_status(address, "DELETE", &path, "").0, 404);
            assert_eq!(
                request(address, "GET", "/api/bank-templates", "")["templates"][0]["title"],
                "같은 이름"
            );
        })
        .await
        .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn account_list_and_order_are_persistent() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch(
            "INSERT INTO accounts(id,bank,name,owner,account_number,init_balance,is_active,memo)
             VALUES(1,'Bank','First','Owner','123',9007199254740993,-1,'Memo'),
                   (2,'Bank','Second',NULL,NULL,0,0,NULL),
                   (3,'Bank','Third',NULL,NULL,0,NULL,NULL);
             INSERT INTO account_entries(account_id,date,deposit,withdrawal)
             VALUES(1,'2026-01-01',10,3);",
        )
        .unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(Arc::new(Mutex::new(db)), unlocked))
                .await
                .unwrap();
        });
        tokio::task::spawn_blocking(move || {
            let list = request(address, "GET", "/api/accounts", "");
            assert_eq!(list[0]["owner"], "Owner");
            assert_eq!(list[0]["account_number"], "123");
            assert_eq!(list[0]["balance_exact"], "9007199254741000");
            assert_eq!(list[0]["is_active"], -1);
            assert_eq!(list[0]["memo"], "Memo");
            assert_eq!(list[1]["is_active"], 0);
            assert!(list[2]["is_active"].is_null());

            request(
                address,
                "PUT",
                "/api/accounts/order",
                r#"{"id":3,"direction":"up"}"#,
            );
            request(
                address,
                "PUT",
                "/api/accounts/order",
                r#"{"id":3,"direction":"up"}"#,
            );
            assert_eq!(
                request(address, "GET", "/api/accounts", "")
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|row| row["id"].as_i64().unwrap())
                    .collect::<Vec<_>>(),
                vec![3, 1, 2]
            );
            assert_eq!(
                request_with_status(
                    address,
                    "PUT",
                    "/api/accounts/order",
                    r#"{"id":3,"direction":"up"}"#
                )
                .0,
                409
            );
            assert_eq!(
                request_with_status(
                    address,
                    "PUT",
                    "/api/accounts/order",
                    r#"{"id":9,"direction":"down"}"#
                )
                .0,
                404
            );
            assert_eq!(
                request_with_status(
                    address,
                    "PUT",
                    "/api/accounts/order",
                    r#"{"id":1,"direction":"invalid"}"#
                )
                .0,
                400
            );
            request(
                address,
                "PUT",
                "/api/accounts/order",
                r#"{"id":3,"direction":"down"}"#,
            );
            let created = request(
                address,
                "POST",
                "/api/accounts/manage",
                r#"{"bank":"Bank","name":"New","owner":"Owner","account_number":"123"}"#,
            );
            assert_eq!(
                request(address, "GET", "/api/accounts", "")
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|row| row["id"].as_i64().unwrap())
                    .collect::<Vec<_>>(),
                vec![1, 3, 2, created["id"].as_i64().unwrap()]
            );
        })
        .await
        .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn account_form_validates_fields_and_saves_position_and_usage() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch(
            "INSERT INTO accounts(id,bank,name,owner,account_number,issued_date,is_active)
             VALUES(1,'Bank','First','Owner','123','legacy date',NULL),
                   (2,'Bank','Second','Owner','456',NULL,-1);",
        )
        .unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let db = Arc::new(Mutex::new(db));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server_db = Arc::clone(&db);
        let test_db = Arc::clone(&db);
        let server = tokio::spawn(async move {
            axum::serve(listener, router(server_db, unlocked))
                .await
                .unwrap();
        });
        tokio::task::spawn_blocking(move || {
            for body in [
                r#"{"bank":"","name":"New","owner":"Owner","account_number":"123"}"#,
                r#"{"bank":"Bank","name":"","owner":"Owner","account_number":"123"}"#,
                r#"{"bank":"Bank","name":"New","owner":"","account_number":"123"}"#,
                r#"{"bank":"Bank","name":"New","owner":"Owner","account_number":""}"#,
                r#"{"bank":"Bank","name":"New","owner":"Owner","account_number":"123","sort_position":"0"}"#,
                r#"{"bank":"Bank","name":"New","owner":"Owner","account_number":"123","sort_position":"4"}"#,
                r#"{"bank":"Bank","name":"New","owner":"Owner","account_number":"123","is_active":"2"}"#,
                r#"{"bank":"Bank","name":"New","owner":"Owner","account_number":"123","issued_date":"2026-02-30"}"#,
            ] {
                assert_eq!(request_with_status(address, "POST", "/api/accounts/manage", body).0, 400, "{body}");
            }
            assert_eq!(request(address, "GET", "/api/accounts", "").as_array().unwrap().len(), 2);
            let created = request(address, "POST", "/api/accounts/manage",
                r#"{"bank":"Bank","name":"New","owner":"Owner","account_number":"789","sort_position":"1","is_active":"0","issued_date":"2026-02-28","maturity_date":""}"#);
            let id = created["id"].as_i64().unwrap();
            let path = format!("/api/accounts/manage?id={id}");
            let account = request(address, "GET", &path, "");
            assert_eq!(account["sort_position"], "1");
            assert_eq!(account["is_active"], "0");
            assert_eq!(account["issued_date"], "2026-02-28");
            assert_eq!(account["maturity_date"], "");
            assert_eq!(request(address, "GET", "/api/accounts", "")[0]["id"], id);
            assert_eq!(
                request_with_status(address, "PUT", &path,
                    r#"{"bank":"Changed","name":"New","owner":"Owner","account_number":"789","sort_position":"4"}"#).0,
                400
            );
            assert_eq!(request(address, "GET", &path, "")["bank"], "Bank");
            request(address, "PUT", &path,
                r#"{"bank":"Bank","name":"New","owner":"Owner","account_number":"789","sort_position":"3","is_active":"1","issued_date":"","maturity_date":"2027-01-01"}"#);
            let account = request(address, "GET", &path, "");
            assert_eq!(account["sort_position"], "3");
            assert_eq!(account["is_active"], "1");
            assert_eq!(account["issued_date"], "");
            assert_eq!(account["maturity_date"], "2027-01-01");
            request(address, "PUT", "/api/accounts/manage?id=1",
                r#"{"bank":"Bank","name":"First","owner":"Owner","account_number":"123","issued_date":"legacy date","is_active":""}"#);
            let legacy = request(address, "GET", "/api/accounts/manage?id=1", "");
            assert_eq!(legacy["issued_date"], "legacy date");
            assert_eq!(legacy["is_active"], "");
            assert_eq!(request(address, "GET", "/api/accounts/manage?id=2", "")["is_active"], "1");
            test_db.lock().unwrap().execute_batch(
                "CREATE TRIGGER reject_order BEFORE UPDATE OF sort_order ON accounts
                 WHEN NEW.sort_order=2 BEGIN SELECT RAISE(FAIL, 'order failed'); END;"
            ).unwrap();
            assert_eq!(
                request_with_status(address, "PUT", &path,
                    r#"{"bank":"Changed","name":"New","owner":"Owner","account_number":"789","sort_position":"1","is_active":"0"}"#).0,
                500
            );
            let unchanged = request(address, "GET", &path, "");
            assert_eq!(unchanged["sort_position"], "3");
            assert_eq!(unchanged["bank"], "Bank");
            assert_eq!(unchanged["is_active"], "1");
        }).await.unwrap();
        let db = db.lock().unwrap();
        let orders: Vec<i64> = db
            .prepare("SELECT sort_order FROM accounts ORDER BY sort_order,id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(orders, vec![1, 2, 3]);
        server.abort();
    }

    #[tokio::test]
    async fn duplicate_templates_report_korean_errors_on_create_and_update() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        let unlocked = unlocked_on_start(&db).unwrap();
        let db = Arc::new(Mutex::new(db));
        let server_db = Arc::clone(&db);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(server_db, unlocked))
                .await
                .unwrap();
        });

        tokio::task::spawn_blocking(move || {
            for (endpoint, label, bank) in [
                ("/api/items", "품목", false),
                ("/api/bank-templates", "금융기관", true),
                ("/api/card-company-templates", "카드사", true),
            ] {
                let first = request(address, "POST", endpoint, r#"{"title":"기존"}"#);
                let second = request(address, "POST", endpoint, r#"{"title":"다른 항목"}"#);
                let message = format!("이미 등록된 {label} 템플릿입니다.");
                let (status, body) =
                    request_with_status(address, "POST", endpoint, r#"{"title":" 기존 "}"#);
                assert_eq!(status, 409);
                assert_eq!(body["error"], message);

                let id = second["id"].as_i64().unwrap();
                let path = if bank {
                    format!("{endpoint}?id={id}")
                } else {
                    endpoint.to_owned()
                };
                let body = json!({"id": id, "title": "기존"}).to_string();
                let (status, body) = request_with_status(address, "PUT", &path, &body);
                assert_eq!(status, 409);
                assert_eq!(body["error"], message);

                let id = first["id"].as_i64().unwrap();
                let path = if bank {
                    format!("{endpoint}?id={id}")
                } else {
                    endpoint.to_owned()
                };
                request(
                    address,
                    "PUT",
                    &path,
                    &json!({"id": id, "title": "기존"}).to_string(),
                );
            }
            db.lock()
                .unwrap()
                .execute("DROP TABLE item_templates", [])
                .unwrap();
            let (status, body) =
                request_with_status(address, "POST", "/api/items", r#"{"title":"새 항목"}"#);
            assert_eq!(status, 500);
            assert_eq!(body["error"], "템플릿 저장에 실패했습니다.");
        })
        .await
        .unwrap();
        server.abort();
    }
}
