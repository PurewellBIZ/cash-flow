use super::{error, lock_db, AppState};
use axum::{
    extract::{Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use chrono::NaiveDate;
use rusqlite::{functions::FunctionFlags, params_from_iter, types::Value as SqlValue, Connection};
use serde_json::json;
use std::collections::{BTreeMap, HashMap, HashSet};

const PAGE_SIZE: i64 = 100;

fn tags(memo: &str) -> impl Iterator<Item = &str> {
    memo.split_whitespace().filter_map(|word| {
        let word = word.strip_prefix('#')?;
        let end = word
            .find(|character: char| !character.is_alphanumeric() && character != '_')
            .unwrap_or(word.len());
        (end > 0).then_some(&word[..end])
    })
}

fn register_tag_search(db: &Connection) -> rusqlite::Result<()> {
    db.create_scalar_function(
        "cashflow_has_tag",
        2,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |context| {
            let memo: Option<String> = context.get(0)?;
            let tag: String = context.get(1)?;
            Ok(memo
                .as_deref()
                .is_some_and(|memo| tags(memo).any(|found| found == tag)))
        },
    )
}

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
                "올바른 시작일자와 종료일자를 입력해야 합니다.",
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

    let tag = query.get("tag").map(|value| value.trim()).unwrap_or("");
    if !tag.is_empty() {
        let name = tag.strip_prefix('#').unwrap_or(tag);
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            return Err(error(
                "태그는 문자, 숫자와 밑줄만 입력해야 합니다.",
                StatusCode::BAD_REQUEST,
            ));
        }
        conditions.push("cashflow_has_tag(l.memo, ?)".to_owned());
        values.push(SqlValue::Text(name.to_owned()));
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
                "계정코드는 00, 01, 0* 형식으로 쉼표로 구분해야 합니다.",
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
                    "수입/지출 검색 조건과 금액을 확인해야 합니다.",
                    StatusCode::BAD_REQUEST,
                ))
            }
        };
        let amount = match amount.parse::<i64>() {
            Ok(value) if value >= 0 => value,
            _ => {
                return Err(error(
                    "수입/지출 검색 조건과 금액을 확인해야 합니다.",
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
                    "수입/지출 검색 조건과 금액을 확인해야 합니다.",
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
    if let Err(err) = register_tag_search(&db) {
        return error(
            format!("태그 검색을 준비할 수 없습니다: {err}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        );
    }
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
                "검색 결과 수지차액 계산 중 정수 오버플로가 발생했습니다.",
                StatusCode::INTERNAL_SERVER_ERROR,
            )
        }
    };
    let tag_summary = match summarize_tags(&db, &where_clause, &values) {
        Ok(summary) => summary,
        Err(err) => {
            return error(
                format!("태그 집계를 계산할 수 없습니다: {err}"),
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
        "tags": tag_summary,
    }))
    .into_response()
}

fn summarize_tags(
    db: &Connection,
    where_clause: &str,
    values: &[SqlValue],
) -> Result<Vec<serde_json::Value>, String> {
    let sql = format!("SELECT l.memo,l.income,l.expense FROM ledger l {where_clause}");
    let mut statement = db.prepare(&sql).map_err(|err| err.to_string())?;
    let mut rows = statement
        .query(params_from_iter(values))
        .map_err(|err| err.to_string())?;
    let mut totals: BTreeMap<String, (i64, i64, i64)> = BTreeMap::new();
    while let Some(row) = rows.next().map_err(|err| err.to_string())? {
        let memo: Option<String> = row.get(0).map_err(|err| err.to_string())?;
        let income: i64 = row.get(1).map_err(|err| err.to_string())?;
        let expense: i64 = row.get(2).map_err(|err| err.to_string())?;
        for tag in tags(memo.as_deref().unwrap_or("")).collect::<HashSet<_>>() {
            let total = totals.entry(tag.to_owned()).or_default();
            total.0 = total.0.checked_add(1).ok_or("정수 오버플로")?;
            total.1 = total.1.checked_add(income).ok_or("정수 오버플로")?;
            total.2 = total.2.checked_add(expense).ok_or("정수 오버플로")?;
        }
    }
    totals
        .into_iter()
        .map(|(tag, (count, income, expense))| {
            let net = income.checked_sub(expense).ok_or("정수 오버플로")?;
            Ok(json!({
                "tag": tag, "count": count, "income": income.to_string(),
                "expense": expense.to_string(), "net": net.to_string(),
            }))
        })
        .collect()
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
    if let Err(err) = register_tag_search(&db) {
        return error(
            format!("태그 검색을 준비할 수 없습니다: {err}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        );
    }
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

    #[test]
    fn tags_respect_boundaries_and_exact_characters() {
        assert_eq!(
            tags("#여행 #여행2 #여행 #A_1, #a_1 x#무시 ##무시 # #한글-뒤\n#끝").collect::<Vec<_>>(),
            vec!["여행", "여행2", "여행", "A_1", "a_1", "한글", "끝"]
        );
    }

    #[tokio::test]
    async fn tags_aggregate_filtered_rows_and_export_exact_matches() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        for _ in 0..101 {
            db.execute(
                "INSERT INTO ledger(date,title,income,expense,memo) VALUES('2026-01-02','일치',2,3,'#여행 #여행 #행사')",
                [],
            ).unwrap();
        }
        db.execute(
            "INSERT INTO ledger(date,title,income,expense,memo) VALUES('2026-01-03','큰 금액',?1,-5,'#여행2')",
            [9_007_199_254_740_993_i64],
        ).unwrap();
        db.execute(
            "INSERT INTO ledger(date,title,income,expense,memo) VALUES('2026-01-01','기간 밖',10,0,'#여행')",
            [],
        ).unwrap();
        db.execute(
            "INSERT INTO ledger(date,title,income,expense,memo) VALUES('2026-01-03','경계',10,0,'x#여행')",
            [],
        ).unwrap();
        db.execute_batch(
            "INSERT INTO accounts(id) VALUES(1);
             INSERT INTO account_entries(account_id,date,withdrawal,memo) VALUES(1,'2026-01-02',3,'#여행');
             INSERT INTO cards(id) VALUES(1);
             INSERT INTO card_charges(card_id,used_date,amount,memo) VALUES(1,'2026-01-02',3,'#여행');",
        ).unwrap();
        let state = AppState {
            db: Arc::new(Mutex::new(db)),
            unlocked: Arc::new(AtomicBool::new(true)),
        };
        let query = HashMap::from([
            ("from".into(), "2026-01-02".into()),
            ("to".into(), "2026-01-03".into()),
            ("page".into(), "2".into()),
        ]);
        let response = search(State(state.clone()), Query(query.clone())).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["total_count"], 103);
        let summaries = body["tags"].as_array().unwrap();
        let travel = summaries.iter().find(|row| row["tag"] == "여행").unwrap();
        assert_eq!(travel["count"], 101);
        assert_eq!(travel["income"], "202");
        assert_eq!(travel["expense"], "303");
        assert_eq!(travel["net"], "-101");
        let other = summaries.iter().find(|row| row["tag"] == "여행2").unwrap();
        assert_eq!(other["income"], "9007199254740993");
        assert_eq!(other["expense"], "-5");
        assert_eq!(other["net"], "9007199254740998");
        assert_eq!(
            summaries.iter().find(|row| row["tag"] == "행사").unwrap()["count"],
            101
        );

        let mut tagged = query;
        tagged.insert("tag".into(), "#여행".into());
        let response = search(State(state.clone()), Query(tagged.clone())).await;
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["total_count"], 101);
        assert_eq!(body["rows"].as_array().unwrap().len(), 1);
        let csv = export(State(state.clone()), Query(tagged)).await;
        let csv = axum::body::to_bytes(csv.into_body(), usize::MAX)
            .await
            .unwrap();
        let csv = std::str::from_utf8(&csv).unwrap();
        assert_eq!(csv.lines().count(), 102);
        assert!(!csv.contains("큰 금액"));
        let invalid = search(
            State(state),
            Query(HashMap::from([("tag".into(), "#여행-2".into())])),
        )
        .await;
        assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn tag_aggregate_reports_overflow_even_when_global_sum_fits() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch(
            "INSERT INTO ledger(date,title,income,memo) VALUES
             ('2026-01-01','one',9223372036854775807,'#a'),
             ('2026-01-01','two',-9223372036854775807,'#b'),
             ('2026-01-01','three',1,'#a');",
        )
        .unwrap();
        assert!(summarize_tags(&db, "", &[])
            .unwrap_err()
            .contains("오버플로"));
        db.execute_batch(
            "DELETE FROM ledger;
             INSERT INTO ledger(date,title,income,expense,memo) VALUES
             ('2026-01-01','one',9223372036854775807,-1,'#a'),
             ('2026-01-01','two',0,1,'#b');",
        )
        .unwrap();
        assert!(summarize_tags(&db, "", &[])
            .unwrap_err()
            .contains("오버플로"));
    }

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
