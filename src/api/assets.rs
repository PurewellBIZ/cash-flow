use super::error;
use axum::{
    extract::Path,
    http::{header, StatusCode},
    response::{IntoResponse, Response},
};

pub(super) async fn index() -> Response {
    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        include_str!("../../web/index.html"),
    )
        .into_response()
}

pub(super) async fn assets(Path(name): Path<String>) -> Response {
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
        "pages/settings.js" => (
            "text/javascript; charset=utf-8",
            include_str!("../../web/pages/settings.js"),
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
        "pages/search.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/pages/search.html"),
        ),
        "pages/settings.html" => (
            "text/html; charset=utf-8",
            include_str!("../../web/pages/settings.html"),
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
