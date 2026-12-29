use super::links;
use super::{error, lock_db, AppState};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{Datelike, Months, NaiveDate};
use rusqlite::params;
use serde::{Deserialize, Deserializer};
use serde_json::json;

#[derive(Debug, Deserialize)]
pub(super) struct LedgerQuery {
    from: String,
}

pub(super) fn deserialize_i64_or_string<'de, D>(deserializer: D) -> Result<i64, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum I64OrString {
        I64(i64),
        String(String),
    }

    match I64OrString::deserialize(deserializer)? {
        I64OrString::I64(value) => Ok(value),
        I64OrString::String(value) => value.parse().map_err(serde::de::Error::custom),
    }
}

#[derive(Debug, Deserialize)]
pub(super) struct LedgerInput {
    date: String,
    title: String,
    #[serde(default, deserialize_with = "deserialize_i64_or_string")]
    income: i64,
    #[serde(default, deserialize_with = "deserialize_i64_or_string")]
    expense: i64,
    #[serde(default)]
    category_code: Option<String>,
    #[serde(default)]
    memo: Option<String>,
}

pub(super) async fn ledger(
    State(state): State<AppState>,
    Query(query): Query<LedgerQuery>,
) -> Response {
    if NaiveDate::parse_from_str(&query.from, "%Y-%m-%d").is_err() {
        return error("from=YYYY-MM-DD가 필요합니다.", StatusCode::BAD_REQUEST);
    }
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let mut stmt = match db.prepare(
        "SELECT l.id,l.date,l.title,l.income,l.expense,l.category_code,
         COALESCE(c.name,''),COALESCE(l.memo,''),
         (SELECT COALESCE(SUM(income-expense),0) FROM ledger WHERE date < ?1)
           + SUM(l.income-l.expense) OVER (ORDER BY l.date,l.id),
         l.transaction_date
         FROM ledger l LEFT JOIN categories c ON c.code=l.category_code
         WHERE l.date >= ?1 ORDER BY l.date DESC,l.id DESC LIMIT 1000",
    ) {
        Ok(s) => s,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let mut rows = match stmt.query_map([&query.from], |r| Ok(json!({
        "id": r.get::<_, i64>(0)?.to_string(), "date": r.get::<_, String>(1)?, "title": r.get::<_, String>(2)?,
        "income": r.get::<_, i64>(3)?.to_string(), "expense": r.get::<_, i64>(4)?.to_string(),
        "category_code": r.get::<_, Option<String>>(5)?, "category": r.get::<_, String>(6)?,
        "memo": r.get::<_, String>(7)?, "balance": r.get::<_, i64>(8)?,
        "transaction_date": r.get::<_, Option<String>>(9)?
    }))) { Ok(rows) => rows.filter_map(Result::ok).collect::<Vec<_>>(), Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR) };
    if let Err(e) = links::attach(&db, "ledger", &mut rows) {
        return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR);
    }
    let settle_day = db
        .query_row(
            "SELECT setting_value FROM settings WHERE setting_key='settle_day'",
            [],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|value| value.parse::<u32>().ok())
        .filter(|day| (1..=28).contains(day))
        .unwrap_or(25);
    let month_start = NaiveDate::parse_from_str(&format!("{}-01", &query.from[..7]), "%Y-%m-%d")
        .map_err(|_| ())
        .ok();
    let Some(month_start) = month_start else {
        return error("from=YYYY-MM-DD가 필요합니다.", StatusCode::BAD_REQUEST);
    };
    let Some(period_start) = month_start.with_day(settle_day) else {
        return error(
            "결산기간을 계산할 수 없습니다.",
            StatusCode::INTERNAL_SERVER_ERROR,
        );
    };
    let Some(period_end) = period_start.checked_add_months(Months::new(1)) else {
        return error(
            "결산기간을 계산할 수 없습니다.",
            StatusCode::INTERNAL_SERVER_ERROR,
        );
    };
    let period_last = period_end.pred_opt().unwrap_or(period_end);
    let period_start = period_start.format("%Y-%m-%d").to_string();
    let period_end = period_end.format("%Y-%m-%d").to_string();
    let period_last = period_last.format("%Y-%m-%d").to_string();
    let (income, expense): (i64, i64) = db
        .query_row(
            "SELECT COALESCE(SUM(income),0),COALESCE(SUM(expense),0)
             FROM ledger WHERE date >= ?1 AND date < ?2",
            [&period_start, &period_end],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap_or_default();
    let balance: i64 = match db.query_row(
        "SELECT COALESCE(SUM(income-expense),0) FROM ledger",
        [],
        |r| r.get(0),
    ) {
        Ok(balance) => balance,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let deposit_balance: i64 = match db.query_row(
        "SELECT COALESCE((SELECT SUM(init_balance) FROM accounts WHERE is_active=1),0)
         + COALESCE((SELECT SUM(e.deposit-e.withdrawal)
                     FROM account_entries e JOIN accounts a ON a.id=e.account_id
                     WHERE a.is_active=1),0)",
        [],
        |r| r.get(0),
    ) {
        Ok(balance) => balance,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let Some(balance_difference) = balance.checked_sub(deposit_balance) else {
        return error(
            "현재잔액과 예금잔액의 차이가 범위를 벗어났습니다.",
            StatusCode::INTERNAL_SERVER_ERROR,
        );
    };
    Json(json!({
        "rows": rows,
        "period": { "start": period_start, "end": period_end, "last": period_last },
        "income": income,
        "expense": expense,
        "balance": balance,
        "balance_difference": balance_difference.to_string(),
        "from": query.from
    }))
    .into_response()
}

pub(super) async fn create_ledger(
    State(state): State<AppState>,
    Json(input): Json<LedgerInput>,
) -> Response {
    if input.date.len() != 10 || input.title.trim().is_empty() {
        return error("날짜와 품목이 필요합니다.", StatusCode::BAD_REQUEST);
    }
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    match db.execute(
        "INSERT INTO ledger(date,title,income,expense,category_code,memo) VALUES(?,?,?,?,?,?)",
        params![
            input.date,
            input.title.trim(),
            input.income,
            input.expense,
            input.category_code,
            input.memo.as_deref().map(str::trim)
        ],
    ) {
        Ok(_) => Json(json!({"id": db.last_insert_rowid()})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::BAD_REQUEST),
    }
}

pub(super) async fn update_ledger(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<LedgerInput>,
) -> Response {
    let mut db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let result = db.transaction().and_then(|tx| {
        let changed = tx.execute(
            "UPDATE ledger SET date=?,title=?,income=?,expense=?,category_code=?,memo=? WHERE id=?",
            params![
                input.date,
                input.title.trim(),
                input.income,
                input.expense,
                input.category_code,
                input.memo,
                id
            ],
        )?;
        links::sync_from(&tx, links::Side::Ledger, id)?;
        tx.commit()?;
        Ok(changed)
    });
    match result {
        Ok(0) => error("거래를 찾을 수 없습니다.", StatusCode::NOT_FOUND),
        Ok(_) => Json(json!({"ok": true})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::BAD_REQUEST),
    }
}

pub(super) async fn delete_ledger(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    let mut db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let result = db.transaction().and_then(|tx| {
        let deleted = links::delete_row(&tx, links::Side::Ledger, id)?;
        tx.commit()?;
        Ok(deleted)
    });
    match result {
        Ok(0) => error("거래를 찾을 수 없습니다.", StatusCode::NOT_FOUND),
        Ok(_) => Json(json!({"ok": true})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::BAD_REQUEST),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ledger_input_accepts_numeric_and_string_amounts() {
        let input: LedgerInput = serde_json::from_value(json!({
            "date": "2026-11-21",
            "title": "테스트",
            "income": "123",
            "expense": 456
        }))
        .unwrap();
        assert_eq!(input.income, 123);
        assert_eq!(input.expense, 456);
    }
}
