use super::{error, lock_db, AppState};
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Debug, Deserialize)]
pub(super) struct BankTemplateInput {
    title: String,
}

pub(super) async fn list(State(state): State<AppState>) -> Response {
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let mut stmt = match db.prepare("SELECT id,title FROM bank_templates ORDER BY title") {
        Ok(stmt) => stmt,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let rows = match stmt
        .query_map([], |row| {
            Ok(json!({"id": row.get::<_, i64>(0)?, "title": row.get::<_, String>(1)?}))
        })
        .and_then(|rows| rows.collect::<rusqlite::Result<Vec<Value>>>())
    {
        Ok(rows) => rows,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    Json(json!({"templates": rows})).into_response()
}

pub(super) async fn create(
    State(state): State<AppState>,
    Json(input): Json<BankTemplateInput>,
) -> Response {
    let title = input.title.trim();
    if title.is_empty() || title.chars().count() > 100 {
        return error(
            "금융기관 템플릿은 1~100자여야 합니다.",
            StatusCode::BAD_REQUEST,
        );
    }
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    match db.execute("INSERT INTO bank_templates(title) VALUES(?)", [title]) {
        Ok(_) => Json(json!({"id": db.last_insert_rowid()})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::CONFLICT),
    }
}

pub(super) async fn update(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
    Json(input): Json<BankTemplateInput>,
) -> Response {
    let id = query
        .get("id")
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|id| *id > 0);
    let Some(id) = id else {
        return error("유효한 번호가 필요합니다.", StatusCode::BAD_REQUEST);
    };
    let title = input.title.trim();
    if title.is_empty() || title.chars().count() > 100 {
        return error(
            "금융기관 템플릿은 1~100자여야 합니다.",
            StatusCode::BAD_REQUEST,
        );
    }
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    match db.execute(
        "UPDATE bank_templates SET title=? WHERE id=?",
        params![title, id],
    ) {
        Ok(0) => error("금융기관 템플릿을 찾을 수 없습니다.", StatusCode::NOT_FOUND),
        Ok(_) => Json(json!({"ok": true})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::CONFLICT),
    }
}

pub(super) async fn delete(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let id = query
        .get("id")
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|id| *id > 0);
    let Some(id) = id else {
        return error("유효한 번호가 필요합니다.", StatusCode::BAD_REQUEST);
    };
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    match db.execute("DELETE FROM bank_templates WHERE id=?", [id]) {
        Ok(0) => error("금융기관 템플릿을 찾을 수 없습니다.", StatusCode::NOT_FOUND),
        Ok(_) => Json(json!({"ok": true})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::BAD_REQUEST),
    }
}
