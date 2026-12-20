use super::{error, lock_db, AppState};
use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

pub(super) async fn tables(State(state): State<AppState>) -> Response {
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(response) => return response,
    };
    match crate::database_export::table_names(&db) {
        Ok(tables) => {
            let tables = tables
                .into_iter()
                .map(|name| {
                    json!({
                        "name": name,
                        "purpose": crate::database_export::table_purpose(&name),
                    })
                })
                .collect::<Vec<_>>();
            Json(json!({ "tables": tables })).into_response()
        }
        Err(err) => error(
            format!("내보낼 테이블을 읽지 못했습니다: {err}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}
