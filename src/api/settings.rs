use super::{error, lock_db, AppState};
use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

#[derive(Debug, Deserialize)]
pub(super) struct SettingInput {
    key: String,
    value: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct UnlockInput {
    password: String,
}

pub(super) async fn lock_status(State(state): State<AppState>) -> Response {
    Json(json!({ "locked": !state.unlocked.load(Ordering::Acquire) })).into_response()
}

pub(super) async fn unlock(
    State(state): State<AppState>,
    Json(input): Json<UnlockInput>,
) -> Response {
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let password: String = match db.query_row(
        "SELECT setting_value FROM settings WHERE setting_key='app_password'",
        [],
        |row| row.get(0),
    ) {
        Ok(password) => password,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    if input.password != password {
        return error("비밀번호가 일치하지 않습니다.", StatusCode::UNAUTHORIZED);
    }
    state.unlocked.store(true, Ordering::Release);
    Json(json!({ "ok": true })).into_response()
}

pub(super) async fn settings(State(state): State<AppState>) -> Response {
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let mut stmt =
        match db.prepare("SELECT setting_key, setting_value FROM settings ORDER BY setting_key") {
            Ok(s) => s,
            Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
        };
    let mut result = serde_json::Map::new();
    for row in stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .into_iter()
        .flatten()
        .flatten()
    {
        let (key, value) = row;
        result.insert(
            key.clone(),
            if key == "app_password" && !value.is_empty() {
                json!("(설정됨)")
            } else {
                json!(value)
            },
        );
    }
    Json(Value::Object(result)).into_response()
}

pub(super) async fn update_setting(
    State(state): State<AppState>,
    Json(input): Json<SettingInput>,
) -> Response {
    if !input
        .key
        .chars()
        .all(|c| c.is_ascii_lowercase() || c == '_')
        || input.key.is_empty()
    {
        return error("설정 키 형식이 올바르지 않습니다.", StatusCode::BAD_REQUEST);
    }
    if input.key == "settle_day"
        && input
            .value
            .parse::<u32>()
            .ok()
            .filter(|v| (1..=28).contains(v))
            .is_none()
    {
        return error("결산일은 1~28 사이여야 합니다.", StatusCode::BAD_REQUEST);
    }
    if input.key == "calculator_mode" && !matches!(input.value.as_str(), "windows" | "component") {
        return error("계산기 설정이 올바르지 않습니다.", StatusCode::BAD_REQUEST);
    }
    if input.key == "font_family"
        && !matches!(
            input.value.as_str(),
            "Malgun Gothic" | "Gulim" | "Dotum" | "Batang" | "Gungsuh"
        )
    {
        return error("글꼴 설정이 올바르지 않습니다.", StatusCode::BAD_REQUEST);
    }
    if input.key == "font_size" && !matches!(input.value.as_str(), "12" | "14" | "16" | "18") {
        return error(
            "글꼴 크기 설정이 올바르지 않습니다.",
            StatusCode::BAD_REQUEST,
        );
    }
    if input.key == "confirm_exit" && !matches!(input.value.as_str(), "yes" | "no") {
        return error(
            "종료 확인 설정이 올바르지 않습니다.",
            StatusCode::BAD_REQUEST,
        );
    }
    if input.key == "window_mode" && !matches!(input.value.as_str(), "normal" | "fullscreen") {
        return error("창 모드 설정이 올바르지 않습니다.", StatusCode::BAD_REQUEST);
    }
    if input.key == "window_width"
        && input
            .value
            .parse::<u32>()
            .ok()
            .filter(|value| *value >= crate::MIN_WINDOW_WIDTH)
            .is_none()
    {
        return error(
            "창 너비는 1280px 이상이어야 합니다.",
            StatusCode::BAD_REQUEST,
        );
    }
    if input.key == "window_height"
        && input
            .value
            .parse::<u32>()
            .ok()
            .filter(|value| *value >= crate::MIN_WINDOW_HEIGHT)
            .is_none()
    {
        return error(
            "창 높이는 800px 이상이어야 합니다.",
            StatusCode::BAD_REQUEST,
        );
    }
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    match db.execute(
        "INSERT INTO settings(setting_key,setting_value,updated_at) VALUES(?,?,CURRENT_TIMESTAMP)
         ON CONFLICT(setting_key) DO UPDATE SET setting_value=excluded.setting_value,updated_at=CURRENT_TIMESTAMP",
        params![input.key, input.value],
    ) {
        Ok(_) => Json(json!({"ok": true})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::BAD_REQUEST),
    }
}
