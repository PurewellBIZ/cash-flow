mod accounts;
mod assets;
mod cards;
mod categories;
mod items;
mod ledger;
mod reports;
mod search;
mod settings;

use crate::storage::Db;
use axum::{
    extract::{Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, put},
    Json, Router,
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

fn lock_db(state: &AppState) -> Result<std::sync::MutexGuard<'_, Connection>, Response> {
    state.db.lock().map_err(|_| {
        error(
            "데이터베이스 잠금에 실패했습니다.",
            StatusCode::INTERNAL_SERVER_ERROR,
        )
    })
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
        return error("비밀번호를 먼저 입력해 주세요.", StatusCode::UNAUTHORIZED);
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
            "/api/ledger/:id",
            put(ledger::update_ledger).delete(ledger::delete_ledger),
        )
        .route("/api/ledger/search", get(search::search))
        .route("/api/categories", get(categories::categories))
        .route(
            "/api/categories/manage",
            get(categories::category_management)
                .post(categories::create_category)
                .put(categories::update_category),
        )
        .route(
            "/api/items",
            get(items::items)
                .post(items::create_item)
                .put(items::update_item)
                .delete(items::delete_item),
        )
        .route(
            "/api/settings",
            get(settings::settings).put(settings::update_setting),
        )
        .route("/api/accounts", get(accounts::accounts))
        .route(
            "/api/accounts/manage",
            get(accounts::account_management_get)
                .post(accounts::account_management_create)
                .put(accounts::account_management_update)
                .delete(accounts::account_management_delete),
        )
        .route(
            "/api/accounts/:id",
            get(accounts::account_entries).post(accounts::create_account_entry),
        )
        .route(
            "/api/accounts/:id/entries/:entry",
            put(accounts::update_account_entry).delete(accounts::delete_account_entry),
        )
        .route("/api/cards", get(accounts::cards))
        .route(
            "/api/cards/:id/charges",
            get(cards::charges)
                .post(cards::create)
                .put(cards::update)
                .delete(cards::delete),
        )
        .route(
            "/api/:kind/manage",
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
            require_unlock,
        ))
        .route("/", get(assets::index))
        .route("/assets/*name", get(assets::assets))
        .route(
            "/api/unlock",
            get(settings::lock_status).post(settings::unlock),
        )
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;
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
            for path in ["/api/ledger?from=2026-01-01", "/api/settings", "/api/cards"] {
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
                r#"{"bank":"Bank","name":"Account","init_balance":"10"}"#,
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
                r#"{"bank":"Bank","name":"Updated","init_balance":"20"}"#,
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
}
