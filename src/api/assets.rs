use super::error;
use axum::{
    extract::Path,
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

pub(super) async fn about() -> Json<serde_json::Value> {
    Json(json!({
        "name": "Cash Flow",
        "version": env!("CASHFLOW_VERSION"),
        "build_timestamp": env!("CASHFLOW_BUILD_TIMESTAMP"),
        "license": if env!("CARGO_PKG_LICENSE").is_empty() { "미정" } else { env!("CARGO_PKG_LICENSE") },
        "author": env!("CARGO_PKG_AUTHORS"),
        "copyright": env!("CARGO_PKG_AUTHORS"),
    }))
}

pub(super) async fn index() -> Response {
    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        include_str!("../../web/index.html").replace("__CASHFLOW_PLATFORM__", std::env::consts::OS),
    )
        .into_response()
}

pub(super) async fn assets(Path(name): Path<String>) -> Response {
    if name == "icon.ico" {
        return (
            [(header::CONTENT_TYPE, "image/x-icon")],
            include_bytes!("../../assets/icon.ico").as_slice(),
        )
            .into_response();
    }
    let (content_type, body) = match name.as_str() {
        "app.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/app.js"),
        ),
        "lib.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/lib.js"),
        ),
        "lib/card-charges.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/lib/card-charges.js"),
        ),
        "pages/ledger.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/pages/ledger.js"),
        ),
        "pages/dashboard.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/pages/dashboard.js"),
        ),
        "pages/recurring.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/pages/recurring.js"),
        ),
        "pages/simple.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/pages/simple.js"),
        ),
        "pages/accounts.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/pages/accounts.js"),
        ),
        "pages/cards.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/pages/cards.js"),
        ),
        "pages/reports.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/pages/reports.js"),
        ),
        "pages/budgets.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/pages/budgets.js"),
        ),
        "pages/settings.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/pages/settings.js"),
        ),
        "pages/backups.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/pages/backups.js"),
        ),
        "pages/categories.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/pages/categories.js"),
        ),
        "pages/items.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/pages/items.js"),
        ),
        "pages/search.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/pages/search.js"),
        ),
        "components/category-picker.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/components/category-picker.js"),
        ),
        "components/row-selection.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/components/row-selection.js"),
        ),
        "components/modal.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/components/modal.js"),
        ),
        "components/calculator.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/components/calculator.js"),
        ),
        "components/calculator-math.mjs" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/components/calculator-math.mjs"),
        ),
        "components/date-picker.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/components/date-picker.js"),
        ),
        "components/amount-input.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/components/amount-input.js"),
        ),
        "components/item-autocomplete.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/components/item-autocomplete.js"),
        ),
        "components/payment-method-manager.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/components/payment-method-manager.js"),
        ),
        "components/report-chart.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/components/report-chart.js"),
        ),
        "pages/ledger.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/pages/ledger.html"),
        ),
        "pages/dashboard.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/pages/dashboard.html"),
        ),
        "pages/recurring.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/pages/recurring.html"),
        ),
        "pages/simple.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/pages/simple.html"),
        ),
        "pages/accounts.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/pages/accounts.html"),
        ),
        "pages/cards.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/pages/cards.html"),
        ),
        "pages/monthly.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/pages/monthly.html"),
        ),
        "pages/annual.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/pages/annual.html"),
        ),
        "pages/budgets.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/pages/budgets.html"),
        ),
        "pages/search.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/pages/search.html"),
        ),
        "pages/settings.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/pages/settings.html"),
        ),
        "pages/backups.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/pages/backups.html"),
        ),
        "pages/categories.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/pages/categories.html"),
        ),
        "pages/items.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/pages/items.html"),
        ),
        "components/category-picker.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/components/category-picker.html"),
        ),
        "components/modal.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/components/modal.html"),
        ),
        "components/about.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/components/about.html"),
        ),
        "components/calculator.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/components/calculator.html"),
        ),
        "components/date-picker.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/components/date-picker.html"),
        ),
        "components/amount-input.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/components/amount-input.html"),
        ),
        "components/item-autocomplete.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/components/item-autocomplete.html"),
        ),
        "components/payment-method-manager.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/components/payment-method-manager.html"),
        ),
        "components/report-chart.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/components/report-chart.html"),
        ),
        "globals.css" => (
            "text/css; charset=utf-8",
            include_str!("../../web/globals.css"),
        ),
        _ => return error("리소스를 찾을 수 없습니다.", StatusCode::NOT_FOUND),
    };
    ([(header::CONTENT_TYPE, content_type)], body).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn recurring_page_assets_are_embedded() {
        for (path, expected) in [
            (
                "pages/recurring.html",
                include_str!("../../web/pages/recurring.html"),
            ),
            (
                "pages/recurring.js",
                include_str!("../../web/pages/recurring.js"),
            ),
            (
                "pages/budgets.html",
                include_str!("../../web/pages/budgets.html"),
            ),
            (
                "pages/budgets.js",
                include_str!("../../web/pages/budgets.js"),
            ),
        ] {
            let response = assets(Path(path.into())).await;
            assert_eq!(response.status(), StatusCode::OK);
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            assert_eq!(std::str::from_utf8(&body).unwrap(), expected);
        }
    }

    #[tokio::test]
    async fn index_identifies_the_compiled_platform() {
        let body = axum::body::to_bytes(index().await.into_body(), usize::MAX)
            .await
            .unwrap();
        let html = std::str::from_utf8(&body).unwrap();
        assert!(html.contains(&format!("data-platform=\"{}\"", std::env::consts::OS)));
        assert!(!html.contains("__CASHFLOW_PLATFORM__"));
    }

    #[tokio::test]
    async fn about_exposes_build_metadata_and_embedded_icon() {
        let Json(info) = about().await;
        assert_eq!(info["version"], env!("CASHFLOW_VERSION"));
        assert_eq!(info["author"], "NeoGenius");
        assert_eq!(info["copyright"], "NeoGenius");
        assert_eq!(info["license"], "미정");
        assert!(
            info["build_timestamp"]
                .as_str()
                .unwrap()
                .parse::<u64>()
                .unwrap()
                > 0
        );
        let response = assets(Path("icon.ico".into())).await;
        assert_eq!(response.headers()[header::CONTENT_TYPE], "image/x-icon");
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(&body[..], include_bytes!("../../assets/icon.ico"));
        let response = assets(Path("components/about.html".into())).await;
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "text/html; charset=utf-8"
        );
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(&body[..], include_bytes!("../../web/components/about.html"));
    }
}
