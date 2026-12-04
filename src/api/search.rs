use super::{error, lock_db, AppState};
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::NaiveDate;
use rusqlite::{params_from_iter, types::Value as SqlValue};
use serde_json::json;
use std::collections::HashMap;

const PAGE_SIZE: i64 = 100;

pub(super) async fn search(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let mut conditions = Vec::new();
    let mut values = Vec::<SqlValue>::new();
    let from = query.get("from").map(String::as_str).unwrap_or("");
    let to = query.get("to").map(String::as_str).unwrap_or("");
    if query.contains_key("from") || query.contains_key("to") {
        if NaiveDate::parse_from_str(from, "%Y-%m-%d").is_err()
            || NaiveDate::parse_from_str(to, "%Y-%m-%d").is_err()
            || from > to
        {
            return error(
                "올바른 시작일자와 종료일자를 입력해 주세요.",
                StatusCode::BAD_REQUEST,
            );
        }
        conditions.push("l.date >= ?".to_owned());
        conditions.push("l.date <= ?".to_owned());
        values.push(SqlValue::Text(from.to_owned()));
        values.push(SqlValue::Text(to.to_owned()));
    }

    for (key, column) in [("title", "l.title"), ("memo", "l.memo")] {
        let text = query.get(key).map(|value| value.trim()).unwrap_or("");
        if !text.is_empty() {
            conditions.push(format!("instr(COALESCE({column},''), ?) > 0"));
            values.push(SqlValue::Text(text.to_owned()));
        }
    }

    let codes = query.get("codes").map(|value| value.trim()).unwrap_or("");
    if !codes.is_empty() {
        let parts = codes
            .split(',')
            .map(|code| code.trim().to_ascii_lowercase())
            .collect::<Vec<_>>();
        if parts.len() > 100
            || parts.iter().any(|code| {
                let bytes = code.as_bytes();
                bytes.len() != 2
                    || !bytes[0].is_ascii_alphanumeric()
                    || (bytes[1] != b'*' && !bytes[1].is_ascii_alphanumeric())
            })
        {
            return error(
                "계정코드는 00, 01, 0* 형식으로 쉼표로 구분해 주세요.",
                StatusCode::BAD_REQUEST,
            );
        }
        let code_conditions = parts
            .iter()
            .map(|code| {
                if code.ends_with('*') {
                    values.push(SqlValue::Text(code[..1].to_owned()));
                    "substr(l.category_code,1,1) = ?"
                } else {
                    values.push(SqlValue::Text(code.clone()));
                    "l.category_code = ?"
                }
            })
            .collect::<Vec<_>>();
        conditions.push(format!("({})", code_conditions.join(" OR ")));
    }

    let amount = query.get("amount").map(String::as_str).unwrap_or("");
    if !amount.is_empty() {
        let kind = query.get("type").map(String::as_str).unwrap_or("");
        let comparison = match query.get("comparison").map(String::as_str).unwrap_or("") {
            "equal" => "=",
            "greater" => ">",
            "less" => "<",
            _ => {
                return error(
                    "수입/지출 검색 조건과 금액을 확인해 주세요.",
                    StatusCode::BAD_REQUEST,
                )
            }
        };
        let amount = match amount.parse::<i64>() {
            Ok(value) if value >= 0 => value,
            _ => {
                return error(
                    "수입/지출 검색 조건과 금액을 확인해 주세요.",
                    StatusCode::BAD_REQUEST,
                )
            }
        };
        let columns = match kind {
            "income" => vec!["l.income"],
            "expense" => vec!["l.expense"],
            "either" => vec!["l.income", "l.expense"],
            _ => {
                return error(
                    "수입/지출 검색 조건과 금액을 확인해 주세요.",
                    StatusCode::BAD_REQUEST,
                )
            }
        };
        let amount_conditions = columns
            .iter()
            .map(|column| {
                values.push(SqlValue::Integer(amount));
                format!("({column} > 0 AND {column} {comparison} ?)")
            })
            .collect::<Vec<_>>();
        conditions.push(format!("({})", amount_conditions.join(" OR ")));
    }

    let sort = match query.get("sort").map(String::as_str).unwrap_or("date") {
        "date" => "l.date",
        "title" => "l.title",
        "income" => "l.income",
        "expense" => "l.expense",
        "category" => "c.name",
        "memo" => "l.memo",
        _ => {
            return error(
                "정렬 또는 페이지 설정이 올바르지 않습니다.",
                StatusCode::BAD_REQUEST,
            )
        }
    };
    let direction = match query.get("direction").map(String::as_str).unwrap_or("desc") {
        "asc" => "ASC",
        "desc" => "DESC",
        _ => {
            return error(
                "정렬 또는 페이지 설정이 올바르지 않습니다.",
                StatusCode::BAD_REQUEST,
            )
        }
    };
    let page = match query
        .get("page")
        .map(String::as_str)
        .unwrap_or("1")
        .parse::<i64>()
    {
        Ok(page) if (1..=9999999).contains(&page) => page,
        _ => {
            return error(
                "정렬 또는 페이지 설정이 올바르지 않습니다.",
                StatusCode::BAD_REQUEST,
            )
        }
    };
    let offset = (page - 1) * PAGE_SIZE;
    let where_clause = if conditions.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conditions.join(" AND "))
    };
    let summary_sql = format!(
        "SELECT COUNT(*),COALESCE(SUM(l.income),0),COALESCE(SUM(l.expense),0)
         FROM ledger l {where_clause}"
    );
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(response) => return response,
    };
    let (total_count, total_income, total_expense): (i64, i64, i64) =
        match db.query_row(&summary_sql, params_from_iter(values.clone()), |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        }) {
            Ok(summary) => summary,
            Err(err) => {
                return error(
                    format!("검색 결과 합계를 계산할 수 없습니다: {err}"),
                    StatusCode::INTERNAL_SERVER_ERROR,
                )
            }
        };
    let net_amount = match total_income.checked_sub(total_expense) {
        Some(amount) => amount,
        None => {
            return error(
                "검색 결과 순수지 계산 중 정수 오버플로가 발생했습니다.",
                StatusCode::INTERNAL_SERVER_ERROR,
            )
        }
    };
    let sql = format!(
        "SELECT l.id,l.date,l.title,l.income,l.expense,l.category_code,
                COALESCE(c.name,''),COALESCE(l.memo,''),l.transaction_date
         FROM ledger l LEFT JOIN categories c ON c.code=l.category_code
         {where_clause}
         ORDER BY {sort} {direction}, l.id {direction}
         LIMIT ? OFFSET ?"
    );
    values.push(SqlValue::Integer(PAGE_SIZE + 1));
    values.push(SqlValue::Integer(offset));

    let mut statement = match db.prepare(&sql) {
        Ok(statement) => statement,
        Err(err) => return error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let mut rows = match statement.query(params_from_iter(values)) {
        Ok(rows) => rows,
        Err(err) => return error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let mut result = Vec::new();
    loop {
        let row = match rows.next() {
            Ok(Some(row)) => row,
            Ok(None) => break,
            Err(err) => return error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
        };
        let transaction_date: Option<String> = match row.get(8) {
            Ok(value) => value,
            Err(err) => return error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
        };
        result.push(json!({
            "id": row.get::<_, i64>(0).unwrap_or_default(),
            "date": row.get::<_, String>(1).unwrap_or_default(),
            "title": row.get::<_, String>(2).unwrap_or_default(),
            "income": row.get::<_, i64>(3).unwrap_or_default(),
            "expense": row.get::<_, i64>(4).unwrap_or_default(),
            "category_code": row.get::<_, Option<String>>(5).unwrap_or(None),
            "category": row.get::<_, String>(6).unwrap_or_default(),
            "memo": row.get::<_, String>(7).unwrap_or_default(),
            "transaction_date": transaction_date,
        }));
    }
    let has_more = result.len() > PAGE_SIZE as usize;
    result.truncate(PAGE_SIZE as usize);
    Json(json!({
        "rows": result,
        "has_more": has_more,
        "page": page,
        "total_count": total_count,
        "total_income": total_income.to_string(),
        "total_expense": total_expense.to_string(),
        "net_amount": net_amount.to_string(),
    }))
    .into_response()
}
