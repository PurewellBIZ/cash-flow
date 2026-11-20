use super::{error, lock_db, AppState};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{Datelike, Months, NaiveDate};
use rusqlite::params;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;

#[derive(Debug, Deserialize)]
pub(super) struct CardChargeInput {
    used_date: String,
    pay_date: String,
    title: String,
    amount: String,
    #[serde(default = "zero")]
    fee: String,
    #[serde(default)]
    installments: String,
    paid: bool,
    #[serde(default)]
    category_code: Option<String>,
    #[serde(default)]
    memo: Option<String>,
    #[serde(default)]
    save_to_ledger: bool,
}

fn zero() -> String {
    "0".to_string()
}

fn valid_date(value: &str) -> bool {
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .map(|date| date.format("%Y-%m-%d").to_string() == value)
        .unwrap_or(false)
}

fn amount(value: &str, label: &str) -> Result<i64, String> {
    if !value.chars().all(|character| character.is_ascii_digit()) || value.is_empty() {
        return Err(format!("{label}은 0 이상의 정수로 입력해 주세요."));
    }
    value
        .parse::<i64>()
        .map_err(|_| format!("{label}은 0 이상의 정수로 입력해 주세요."))
}

fn validate(input: &CardChargeInput, creating: bool) -> Result<(i64, i64, u32), String> {
    if input.save_to_ledger && !creating {
        return Err("가계부 저장은 새 카드 거래에서만 가능합니다.".to_string());
    }
    if !valid_date(&input.used_date) || !valid_date(&input.pay_date) {
        return Err("올바른 거래일자와 결제일을 입력해 주세요.".to_string());
    }
    if input.title.trim().is_empty() || input.title.chars().count() > 100 {
        return Err("품목은 1~100자로 입력해 주세요.".to_string());
    }
    if let Some(code) = &input.category_code {
        if !code.is_empty()
            && (code.chars().count() != 2
                || !code
                    .chars()
                    .all(|character| character.is_ascii_lowercase() || character.is_ascii_digit()))
        {
            return Err("계정코드를 확인해 주세요.".to_string());
        }
        if input.save_to_ledger && code.starts_with('0') {
            return Err("가계부에 저장할 지출 계정코드를 선택해 주세요.".to_string());
        }
    }
    let principal = amount(&input.amount, "사용금액")?;
    let fee = amount(&input.fee, "수수료")?;
    principal
        .checked_add(fee)
        .ok_or_else(|| "사용금액과 수수료의 합계가 너무 큽니다.".to_string())?;
    let installments = if creating {
        let value = if input.installments.is_empty() {
            "0"
        } else {
            &input.installments
        };
        let count = value
            .parse::<u32>()
            .map_err(|_| "할부개월을 확인해 주세요.".to_string())?;
        if count == 1 || count > 120 {
            return Err("할부개월은 일시불(0) 또는 2~120개월로 입력해 주세요.".to_string());
        }
        count
    } else {
        0
    };
    Ok((principal, fee, installments))
}

fn schedule(
    input: &CardChargeInput,
    principal: i64,
    fee: i64,
    installments: u32,
) -> Result<Vec<(String, i64, i64, bool, i64)>, String> {
    let count = installments.max(1);
    let start = NaiveDate::parse_from_str(&input.pay_date, "%Y-%m-%d")
        .map_err(|_| "결제일을 확인해 주세요.".to_string())?;
    let mut rows = Vec::new();
    for index in 0..count {
        let date = start
            .checked_add_months(Months::new(index))
            .ok_or_else(|| "할부 결제일이 지원 범위를 벗어납니다.".to_string())?;
        let day = start.day().min(
            date.with_day(1)
                .and_then(|first| first.checked_add_months(Months::new(1)))
                .and_then(|next| next.pred_opt())
                .map(|last| last.day())
                .unwrap_or(start.day()),
        );
        let date = date
            .with_day(day)
            .ok_or_else(|| "결제일을 확인해 주세요.".to_string())?;
        let count_i64 = i64::from(count);
        let part_amount =
            principal / count_i64 + if index == 0 { principal % count_i64 } else { 0 };
        let part_fee = fee / count_i64 + if index == 0 { fee % count_i64 } else { 0 };
        rows.push((
            date.format("%Y-%m-%d").to_string(),
            part_amount,
            part_fee,
            index == 0 && input.paid,
            i64::from(index + 1),
        ));
    }
    Ok(rows)
}

async fn card_exists(state: &AppState, id: i64) -> Result<(), Response> {
    let db = lock_db(state)?;
    let exists = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM cards WHERE id=?)",
            [id],
            |row| row.get::<_, i64>(0),
        )
        .unwrap_or(0);
    if exists == 0 {
        return Err(error("카드를 찾을 수 없습니다.", StatusCode::NOT_FOUND));
    }
    Ok(())
}

pub(super) async fn charges(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if id <= 0 {
        return error("카드를 찾을 수 없습니다.", StatusCode::NOT_FOUND);
    }
    if let Err(response) = card_exists(&state, id).await {
        return response;
    }
    let from = query.get("from");
    if from.is_some_and(|value| !valid_date(value)) {
        return error("from=YYYY-MM-DD가 필요합니다.", StatusCode::BAD_REQUEST);
    }
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let mut statement = match db.prepare(
        "SELECT ch.id,ch.used_date,ch.title,ch.amount,ch.fee,ch.installments,ch.paid,ch.pay_date,
                COALESCE(ch.memo,''),ch.installment_number,ch.category_code,COALESCE(c.name,'')
         FROM card_charges ch LEFT JOIN categories c ON c.code=ch.category_code
         WHERE ch.card_id=?1 AND (?2 IS NULL OR ch.used_date >= ?2)
         ORDER BY ch.used_date DESC,ch.id DESC",
    ) {
        Ok(statement) => statement,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let rows = match statement.query_map(params![id, from], |row| {
        Ok(json!({
            "id": row.get::<_, i64>(0)?,
            "used_date": row.get::<_, Option<String>>(1)?.unwrap_or_default(),
            "title": row.get::<_, String>(2)?,
            "amount": row.get::<_, i64>(3)?.to_string(),
            "fee": row.get::<_, i64>(4)?.to_string(),
            "installments": row.get::<_, i64>(5)?,
            "paid": row.get::<_, i64>(6)? != 0,
            "pay_date": row.get::<_, Option<String>>(7)?,
            "memo": row.get::<_, String>(8)?,
            "installment_number": row.get::<_, Option<i64>>(9)?,
            "category_code": row.get::<_, Option<String>>(10)?,
            "category": row.get::<_, String>(11)?,
        }))
    }) {
        Ok(rows) => rows.filter_map(Result::ok).collect::<Vec<_>>(),
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let payment = db.query_row(
        "SELECT pay_date,COALESCE(SUM(amount),0),COALESCE(SUM(fee),0)
         FROM card_charges WHERE card_id=? AND paid=0 AND pay_date IS NOT NULL
         GROUP BY pay_date ORDER BY pay_date LIMIT 1",
        [id],
        |row| {
            let amount: i64 = row.get(1)?;
            let fee: i64 = row.get(2)?;
            Ok(json!({"pay_date": row.get::<_, String>(0)?, "amount": amount.saturating_add(fee).to_string()}))
        },
    ).ok();
    let undated = db
        .query_row(
            "SELECT COUNT(*) FROM card_charges WHERE card_id=? AND paid=0 AND pay_date IS NULL",
            [id],
            |row| row.get::<_, i64>(0),
        )
        .unwrap_or_default();
    Json(json!({"rows": rows, "payment": payment, "undatedCount": undated})).into_response()
}

pub(super) async fn create(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<CardChargeInput>,
) -> Response {
    if let Err(response) = card_exists(&state, id).await {
        return response;
    }
    let (principal, fee, installments) = match validate(&input, true) {
        Ok(value) => value,
        Err(message) => return error(message, StatusCode::BAD_REQUEST),
    };
    let rows = match schedule(&input, principal, fee, installments) {
        Ok(rows) => rows,
        Err(message) => return error(message, StatusCode::BAD_REQUEST),
    };
    let mut db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    if let Some(code) = input
        .category_code
        .as_deref()
        .filter(|code| !code.is_empty())
    {
        let exists = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM categories WHERE code=?)",
                [code],
                |row| row.get::<_, i64>(0),
            )
            .unwrap_or(0);
        if exists == 0 {
            return error(
                "선택한 계정코드를 찾을 수 없습니다.",
                StatusCode::BAD_REQUEST,
            );
        }
    }
    let transaction = match db.transaction() {
        Ok(transaction) => transaction,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let mut group_id = None;
    for (pay_date, amount, fee, paid, installment_number) in rows {
        let installment_group_id = group_id;
        if let Err(e) = transaction.execute(
            "INSERT INTO card_charges(card_id,used_date,title,amount,fee,installments,paid,pay_date,memo,installment_group_id,installment_number,category_code) VALUES(?,?,?,?,?,?,?,?,?,?,?,?)",
            params![id, input.used_date, input.title.trim(), amount, fee, installments, paid as i64, pay_date, input.memo.as_deref(), installment_group_id, (installments > 0).then_some(installment_number), input.category_code.as_deref().filter(|code| !code.is_empty())],
        ) { return error(e.to_string(), StatusCode::BAD_REQUEST); }
        if group_id.is_none() && installments > 0 {
            group_id = Some(transaction.last_insert_rowid());
            if let Err(e) = transaction.execute(
                "UPDATE card_charges SET installment_group_id=? WHERE id=?",
                params![group_id, group_id],
            ) {
                return error(e.to_string(), StatusCode::BAD_REQUEST);
            }
        }
    }
    if input.save_to_ledger {
        if let Err(e) = transaction.execute(
            "INSERT INTO ledger(date,title,income,expense,category_code,memo) VALUES(?,?,0,?,?,?)",
            params![
                input.used_date,
                input.title.trim(),
                principal + fee,
                input
                    .category_code
                    .as_deref()
                    .filter(|code| !code.is_empty()),
                input.memo.as_deref(),
            ],
        ) {
            return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR);
        }
    }
    match transaction.commit() {
        Ok(_) => {
            Json(json!({"ok": true, "count": if installments == 0 { 1 } else { installments }}))
                .into_response()
        }
        Err(e) => error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub(super) async fn update(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
    Json(input): Json<CardChargeInput>,
) -> Response {
    let entry = query
        .get("entry")
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|value| *value > 0);
    let Some(entry) = entry else {
        return error(
            "카드 또는 거래 번호가 올바르지 않습니다.",
            StatusCode::BAD_REQUEST,
        );
    };
    if let Err(response) = card_exists(&state, id).await {
        return response;
    }
    let (amount, fee, _) = match validate(&input, false) {
        Ok(value) => value,
        Err(message) => return error(message, StatusCode::BAD_REQUEST),
    };
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    if let Some(code) = input
        .category_code
        .as_deref()
        .filter(|code| !code.is_empty())
    {
        let exists = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM categories WHERE code=?)",
                [code],
                |row| row.get::<_, i64>(0),
            )
            .unwrap_or(0);
        if exists == 0 {
            return error(
                "선택한 계정코드를 찾을 수 없습니다.",
                StatusCode::BAD_REQUEST,
            );
        }
    }
    match db.execute(
        "UPDATE card_charges SET used_date=?,title=?,amount=?,fee=?,paid=?,pay_date=?,memo=?,category_code=? WHERE id=? AND card_id=?",
        params![input.used_date, input.title.trim(), amount, fee, input.paid as i64, input.pay_date, input.memo.as_deref(), input.category_code.as_deref().filter(|code| !code.is_empty()), entry, id],
    ) {
        Ok(0) => error("카드 거래를 찾을 수 없습니다.", StatusCode::NOT_FOUND),
        Ok(_) => Json(json!({"ok": true})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::BAD_REQUEST),
    }
}

pub(super) async fn delete(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let entry = query
        .get("entry")
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|value| *value > 0);
    let Some(entry) = entry else {
        return error(
            "카드 또는 거래 번호가 올바르지 않습니다.",
            StatusCode::BAD_REQUEST,
        );
    };
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    match db.execute(
        "DELETE FROM card_charges WHERE id=? AND card_id=?",
        params![entry, id],
    ) {
        Ok(0) => error("카드 거래를 찾을 수 없습니다.", StatusCode::NOT_FOUND),
        Ok(_) => Json(json!({"ok": true})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::BAD_REQUEST),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use std::sync::{Arc, Mutex};

    fn test_state() -> AppState {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute("INSERT INTO cards(id,name) VALUES(1,'Card')", [])
            .unwrap();
        db.execute(
            "INSERT INTO categories(code,name) VALUES('11','Expense')",
            [],
        )
        .unwrap();
        AppState {
            db: Arc::new(Mutex::new(db)),
            unlocked: Arc::new(std::sync::atomic::AtomicBool::new(true)),
        }
    }

    fn input(save_to_ledger: bool) -> CardChargeInput {
        serde_json::from_value(json!({
            "used_date": "2026-03-15",
            "pay_date": "2026-04-20",
            "title": "Purchase",
            "amount": "101",
            "fee": "5",
            "installments": "2",
            "paid": false,
            "category_code": "11",
            "memo": "Memo",
            "save_to_ledger": save_to_ledger
        }))
        .unwrap()
    }

    #[tokio::test]
    async fn charges_filter_by_transaction_date_without_pagination() {
        let state = test_state();
        {
            let db = state.db.lock().unwrap();
            db.execute_batch(
                "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<101)
                 INSERT INTO card_charges(card_id,used_date,title,pay_date,amount)
                 SELECT 1,'2026-03-15','Included','2026-05-01',1 FROM n;
                 INSERT INTO card_charges(card_id,used_date,title,pay_date,amount)
                 VALUES (1,'2026-03-14','Before','2026-04-01',10),
                        (1,'2026-03-16','After','2026-05-01',2),
                        (1,NULL,'Undated',NULL,3),
                        (2,'2026-03-15','Other card','2026-04-01',4);",
            )
            .unwrap();
        }
        let response = charges(
            State(state.clone()),
            Path(1),
            Query(HashMap::from([("from".into(), "2026-03-15".into())])),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let result: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let rows = result["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 102);
        assert_eq!(rows[0]["title"], "After");
        assert_eq!(rows[1]["id"], 101);
        assert_eq!(rows[101]["id"], 1);
        assert_eq!(result["payment"]["pay_date"], "2026-04-01");
        assert_eq!(result["payment"]["amount"], "10");
        assert_eq!(result["undatedCount"], 1);

        let response = charges(State(state.clone()), Path(1), Query(HashMap::new())).await;
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let result: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(result["rows"].as_array().unwrap().len(), 104);
        let invalid = charges(
            State(state),
            Path(1),
            Query(HashMap::from([("from".into(), "2026-02-30".into())])),
        )
        .await;
        assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn ledger_copy_accepts_no_category_but_rejects_income_category() {
        let mut charge = input(true);
        charge.category_code = None;
        assert!(validate(&charge, true).is_ok());
        charge.category_code = Some("01".to_string());
        assert!(validate(&charge, true).is_err());
        charge.save_to_ledger = false;
        assert!(validate(&charge, true).is_ok());
    }

    #[tokio::test]
    async fn ledger_copy_is_optional_single_and_independent() {
        let state = test_state();
        assert_eq!(
            create(State(state.clone()), Path(1), Json(input(false)))
                .await
                .status(),
            StatusCode::OK
        );
        {
            let db = state.db.lock().unwrap();
            assert_eq!(
                db.query_row("SELECT COUNT(*) FROM ledger", [], |row| row
                    .get::<_, i64>(0))
                    .unwrap(),
                0
            );
        }
        assert_eq!(
            create(State(state.clone()), Path(1), Json(input(true)))
                .await
                .status(),
            StatusCode::OK
        );
        let entry = {
            let db = state.db.lock().unwrap();
            let ledger = db
                .query_row(
                    "SELECT date,title,income,expense,category_code,memo FROM ledger",
                    [],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, i64>(2)?,
                            row.get::<_, i64>(3)?,
                            row.get::<_, String>(4)?,
                            row.get::<_, String>(5)?,
                        ))
                    },
                )
                .unwrap();
            assert_eq!(
                ledger,
                (
                    "2026-03-15".into(),
                    "Purchase".into(),
                    0,
                    106,
                    "11".into(),
                    "Memo".into()
                )
            );
            assert_eq!(
                db.query_row("SELECT COUNT(*) FROM ledger", [], |row| row
                    .get::<_, i64>(0))
                    .unwrap(),
                1
            );
            db.query_row("SELECT MAX(id) FROM card_charges", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap()
        };
        let query = HashMap::from([("entry".to_string(), entry.to_string())]);
        let mut edited = input(false);
        edited.amount = "200".to_string();
        assert_eq!(
            update(
                State(state.clone()),
                Path(1),
                Query(query.clone()),
                Json(edited)
            )
            .await
            .status(),
            StatusCode::OK
        );
        assert_eq!(
            update(
                State(state.clone()),
                Path(1),
                Query(query.clone()),
                Json(input(true))
            )
            .await
            .status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            delete(State(state.clone()), Path(1), Query(query))
                .await
                .status(),
            StatusCode::OK
        );
        let db = state.db.lock().unwrap();
        assert_eq!(
            db.query_row("SELECT expense FROM ledger", [], |row| row.get::<_, i64>(0))
                .unwrap(),
            106
        );
    }

    #[tokio::test]
    async fn ledger_failure_rolls_back_card_installments() {
        let state = test_state();
        state
            .db
            .lock()
            .unwrap()
            .execute_batch(
                "CREATE TRIGGER reject_ledger BEFORE INSERT ON ledger
                 BEGIN SELECT RAISE(ABORT, 'ledger insert failed'); END;",
            )
            .unwrap();
        assert_eq!(
            create(State(state.clone()), Path(1), Json(input(true)))
                .await
                .status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
        let db = state.db.lock().unwrap();
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM card_charges", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap(),
            0
        );
    }
}
