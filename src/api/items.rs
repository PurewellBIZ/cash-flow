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
pub(super) struct ItemInput {
    title: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct ItemUpdate {
    id: i64,
    title: String,
}

pub(super) async fn items(State(state): State<AppState>) -> Response {
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let mut stmt = match db.prepare("SELECT id,title FROM item_templates ORDER BY title") {
        Ok(s) => s,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let rows: Vec<Value> = stmt
        .query_map([], |r| {
            Ok(json!({"id":r.get::<_,i64>(0)?,"title":r.get::<_,String>(1)?}))
        })
        .map(|it| it.filter_map(Result::ok).collect())
        .unwrap_or_default();
    Json(json!({"items": rows})).into_response()
}

pub(super) async fn create_item(
    State(state): State<AppState>,
    Json(input): Json<ItemInput>,
) -> Response {
    let title = input.title.trim();
    if title.is_empty() || title.chars().count() > 100 {
        return error("품목은 1~100자여야 합니다.", StatusCode::BAD_REQUEST);
    }
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    match db.execute("INSERT INTO item_templates(title) VALUES(?)", [title]) {
        Ok(_) => Json(json!({"id":db.last_insert_rowid()})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::CONFLICT),
    }
}

pub(super) async fn update_item(
    State(state): State<AppState>,
    Json(input): Json<ItemUpdate>,
) -> Response {
    let title = input.title.trim();
    if input.id < 1 || title.is_empty() || title.chars().count() > 100 {
        return error("품목은 1~100자여야 합니다.", StatusCode::BAD_REQUEST);
    }
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    match db.execute(
        "UPDATE item_templates SET title=? WHERE id=?",
        params![title, input.id],
    ) {
        Ok(0) => error("품목 템플릿을 찾을 수 없습니다.", StatusCode::NOT_FOUND),
        Ok(_) => Json(json!({"ok": true})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::CONFLICT),
    }
}

pub(super) async fn delete_item(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let id = query
        .get("id")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    match db.execute("DELETE FROM item_templates WHERE id=?", [id]) {
        Ok(0) => error("품목 템플릿을 찾을 수 없습니다.", StatusCode::NOT_FOUND),
        Ok(_) => Json(json!({"ok": true})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::BAD_REQUEST),
    }
}
