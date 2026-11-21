use super::{error, lock_db, template_write_error, AppState};
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Extension, Json,
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Debug, Deserialize)]
pub(super) struct NameTemplateInput {
    title: String,
}

#[derive(Clone, Copy)]
pub(super) struct TemplateKind {
    pub table: &'static str,
    pub label: &'static str,
}

pub(super) async fn list(
    State(state): State<AppState>,
    Extension(kind): Extension<TemplateKind>,
) -> Response {
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let mut stmt = match db.prepare(&format!(
        "SELECT id,title FROM {} ORDER BY title",
        kind.table
    )) {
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
    Extension(kind): Extension<TemplateKind>,
    Json(input): Json<NameTemplateInput>,
) -> Response {
    let title = input.title.trim();
    if title.is_empty() || title.chars().count() > 100 {
        return error(
            format!("{} 템플릿은 1~100자여야 합니다.", kind.label),
            StatusCode::BAD_REQUEST,
        );
    }
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    match db.execute(
        &format!("INSERT INTO {}(title) VALUES(?)", kind.table),
        [title],
    ) {
        Ok(_) => Json(json!({"id": db.last_insert_rowid()})).into_response(),
        Err(e) => template_write_error(e, kind.label),
    }
}

pub(super) async fn update(
    State(state): State<AppState>,
    Extension(kind): Extension<TemplateKind>,
    Query(query): Query<HashMap<String, String>>,
    Json(input): Json<NameTemplateInput>,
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
            format!("{} 템플릿은 1~100자여야 합니다.", kind.label),
            StatusCode::BAD_REQUEST,
        );
    }
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    match db.execute(
        &format!("UPDATE {} SET title=? WHERE id=?", kind.table),
        params![title, id],
    ) {
        Ok(0) => error(
            format!("{} 템플릿을 찾을 수 없습니다.", kind.label),
            StatusCode::NOT_FOUND,
        ),
        Ok(_) => Json(json!({"ok": true})).into_response(),
        Err(e) => template_write_error(e, kind.label),
    }
}

pub(super) async fn delete(
    State(state): State<AppState>,
    Extension(kind): Extension<TemplateKind>,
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
    match db.execute(&format!("DELETE FROM {} WHERE id=?", kind.table), [id]) {
        Ok(0) => error(
            format!("{} 템플릿을 찾을 수 없습니다.", kind.label),
            StatusCode::NOT_FOUND,
        ),
        Ok(_) => Json(json!({"ok": true})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::BAD_REQUEST),
    }
}
