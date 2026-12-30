//! 실행할 때마다 새로 만드는 토큰으로 로컬 API를 웹뷰에만 허용합니다.

use axum::{
    extract::Request,
    http::{header, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use std::sync::OnceLock;

const COOKIE: &str = "cashflow_token";
static TOKEN: OnceLock<String> = OnceLock::new();

pub(crate) fn init() -> Result<(), String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|err| format!("세션 토큰 생성 실패: {err}"))?;
    let token = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    TOKEN
        .set(token)
        .map_err(|_| "세션 토큰이 이미 있습니다.".to_owned())
}

fn pair() -> Option<String> {
    TOKEN.get().map(|token| format!("{COOKIE}={token}"))
}

/// 페이지 스크립트보다 먼저 실행해 세션 쿠키를 저장합니다.
pub(crate) fn init_script() -> String {
    let pair = pair().expect("세션 토큰을 먼저 만들어야 합니다.");
    format!("document.cookie = '{pair}; Path=/; SameSite=Strict';")
}

/// 정적 파일은 그대로 두고 `/api/` 요청만 검사합니다.
pub(crate) async fn require(request: Request, next: Next) -> Response {
    let allowed = !request.uri().path().starts_with("/api/")
        || pair().is_some_and(|expected| {
            request
                .headers()
                .get_all(header::COOKIE)
                .iter()
                .filter_map(|value| value.to_str().ok())
                .flat_map(|value| value.split(';'))
                .any(|item| item.trim() == expected)
        });
    if allowed {
        next.run(request).await
    } else {
        (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "허용되지 않은 요청입니다." })),
        )
            .into_response()
    }
}
