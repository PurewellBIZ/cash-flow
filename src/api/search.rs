use super::{error, lock_db, AppState};
use axum::{
    extract::{Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use chrono::NaiveDate;
use rusqlite::{params_from_iter, types::Value as SqlValue};
use serde_json::json;
use std::collections::HashMap;

const PAGE_SIZE: i64 = 100;

struct SearchQuery {
    where_clause: String,
    values: Vec<SqlValue>,
    sort: &'static str,
    direction: &'static str,
    page: i64,
}

fn parse_query(query: &HashMap<String, String>) -> Result<SearchQuery, Response> {
    let mut conditions = Vec::new();
    let mut values = Vec::<SqlValue>::new();
    let from = query.get("from").map(String::as_str).unwrap_or("");
    let to = query.get("to").map(String::as_str).unwrap_or("");
    if query.contains_key("from") || query.contains_key("to") {
        if NaiveDate::parse_from_str(from, "%Y-%m-%d").is_err()
            || NaiveDate::parse_from_str(to, "%Y-%m-%d").is_err()
            || from > to
        {
            return Err(error(
                "올바른 시작일자와 종료일자를 입력해 주세요.",
                StatusCode::BAD_REQUEST,
            ));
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
            return Err(error(
                "계정코드는 00, 01, 0* 형식으로 쉼표로 구분해 주세요.",
                StatusCode::BAD_REQUEST,
            ));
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
                return Err(error(
                    "수입/지출 검색 조건과 금액을 확인해 주세요.",
                    StatusCode::BAD_REQUEST,
                ))
            }
        };
        let amount = match amount.parse::<i64>() {
            Ok(value) if value >= 0 => value,
            _ => {
                return Err(error(
                    "수입/지출 검색 조건과 금액을 확인해 주세요.",
                    StatusCode::BAD_REQUEST,
                ))
            }
        };
        let columns = match kind {
            "income" => vec!["l.income"],
            "expense" => vec!["l.expense"],
            "either" => vec!["l.income", "l.expense"],
            _ => {
                return Err(error(
                    "수입/지출 검색 조건과 금액을 확인해 주세요.",
                    StatusCode::BAD_REQUEST,
                ))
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
            return Err(error(
                "정렬 또는 페이지 설정이 올바르지 않습니다.",
                StatusCode::BAD_REQUEST,
            ))
        }
    };
    let direction = match query.get("direction").map(String::as_str).unwrap_or("desc") {
        "asc" => "ASC",
        "desc" => "DESC",
        _ => {
            return Err(error(
                "정렬 또는 페이지 설정이 올바르지 않습니다.",
                StatusCode::BAD_REQUEST,
            ))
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
            return Err(error(
                "정렬 또는 페이지 설정이 올바르지 않습니다.",
                StatusCode::BAD_REQUEST,
            ))
        }
    };
    let where_clause = if conditions.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conditions.join(" AND "))
    };
    Ok(SearchQuery {
        where_clause,
        values,
        sort,
        direction,
        page,
    })
}

pub(super) async fn search(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let SearchQuery {
        where_clause,
        mut values,
        sort,
        direction,
        page,
    } = match parse_query(&query) {
        Ok(query) => query,
        Err(response) => return response,
    };
    let offset = (page - 1) * PAGE_SIZE;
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

fn csv_text(value: &str) -> String {
    let leading = &value[..value.len() - value.trim_start().len()];
    let dangerous = leading.contains(['\t', '\r', '\n'])
        || value.trim_start().starts_with(['=', '+', '-', '@']);
    let value = value.replace('"', "\"\"");
    format!("\"{}{value}\"", if dangerous { "'" } else { "" })
}

pub(super) async fn export(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let SearchQuery {
        where_clause,
        values,
        sort,
        direction,
        ..
    } = match parse_query(&query) {
        Ok(query) => query,
        Err(response) => return response,
    };
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(response) => return response,
    };
    let sql = format!(
        "SELECT l.date,l.title,l.income,l.expense,l.category_code,
                COALESCE(c.name,''),l.transaction_date,COALESCE(l.memo,'')
         FROM ledger l LEFT JOIN categories c ON c.code=l.category_code
         {where_clause} ORDER BY {sort} {direction}, l.id {direction}"
    );
    let create = || -> rusqlite::Result<String> {
        let mut statement = db.prepare(&sql)?;
        let mut rows = statement.query(params_from_iter(values))?;
        let mut csv =
            String::from("\u{feff}날짜,품목,수입,지출,계정코드,계정과목,실제 거래일,메모\r\n");
        while let Some(row) = rows.next()? {
            let date: String = row.get(0)?;
            let title: String = row.get(1)?;
            let income: i64 = row.get(2)?;
            let expense: i64 = row.get(3)?;
            let code: Option<String> = row.get(4)?;
            let category: String = row.get(5)?;
            let actual_date: Option<String> = row.get(6)?;
            let memo: String = row.get(7)?;
            csv.push_str(&format!(
                "{},{},{income},{expense},{},{},{},{}\r\n",
                csv_text(&date),
                csv_text(&title),
                csv_text(code.as_deref().unwrap_or("")),
                csv_text(&category),
                csv_text(actual_date.as_deref().unwrap_or("")),
                csv_text(&memo)
            ));
        }

        Ok(csv)
    };
    match create() {
        Ok(csv) => (
            [
                (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            csv,
        )
            .into_response(),
        Err(err) => error(
            format!("CSV를 생성할 수 없습니다: {err}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{atomic::AtomicBool, Arc, Mutex};

    #[tokio::test]
    async fn csv_exports_all_filtered_rows_exactly_and_escapes_text() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute("INSERT INTO categories(code,name) VALUES ('01','수입')", [])
            .unwrap();
        for _ in 0..101 {
            db.execute("INSERT INTO ledger(date,title,income,expense,category_code,memo,transaction_date) VALUES ('2026-01-01','match',9007199254740993,0,'01','memo','2025-12-31')", []).unwrap();
        }
        db.execute(
                    "INSERT INTO ledger(date,title,income,expense,category_code,memo) VALUES ('2026-01-02',?1,?2,0,'01',?3)",
                    rusqlite::params!["match, \"한글\"", i64::MAX, "  =1+1\r\n다음"],
                ).unwrap();
        db.execute(
            "INSERT INTO ledger(date,title) VALUES ('2026-01-03','other')",
            [],
        )
        .unwrap();
        let state = AppState {
            db: Arc::new(Mutex::new(db)),
            unlocked: Arc::new(AtomicBool::new(true)),
        };
        let query = HashMap::from([
            ("title".to_string(), "match".to_string()),
            ("sort".to_string(), "date".to_string()),
            ("direction".to_string(), "desc".to_string()),
            ("page".to_string(), "2".to_string()),
        ]);
        let response = export(State(state.clone()), Query(query)).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "text/csv; charset=utf-8"
        );
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let text = std::str::from_utf8(&bytes).unwrap();
        assert!(
            text.starts_with("\u{feff}날짜,품목,수입,지출,계정코드,계정과목,실제 거래일,메모\r\n")
        );
        assert!(text.contains("\"2026-01-02\",\"match, \"\"한글\"\"\",9223372036854775807,0,\"01\",\"수입\",\"\",\"'  =1+1\r\n다음\"\r\n"));
        assert!(text.find("\"2026-01-02\"") < text.find("\"2026-01-01\""));
        assert_eq!(text.matches("9007199254740993").count(), 101);
        assert!(!text.contains("other"));
        let empty = export(
            State(state.clone()),
            Query(HashMap::from([("title".into(), "missing".into())])),
        )
        .await;
        let empty = axum::body::to_bytes(empty.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(std::str::from_utf8(&empty).unwrap().lines().count(), 1);
        let invalid = export(
            State(state),
            Query(HashMap::from([("sort".into(), "invalid".into())])),
        )
        .await;
        assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);
        assert_eq!(csv_text("\ttext"), "\"'\ttext\"");
        assert_eq!(csv_text(" \ttext"), "\"' \ttext\"");
        assert_eq!(csv_text(" +cmd"), "\"' +cmd\"");
        assert_eq!(csv_text("일반"), "\"일반\"");
    }
}
