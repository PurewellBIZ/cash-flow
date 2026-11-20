use super::{error, lock_db, AppState};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::NaiveDate;
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Debug, Deserialize)]
pub(super) struct PaymentMethodInput {
    bank: Option<String>,
    name: Option<String>,
    owner: Option<String>,
    account_number: Option<String>,
    init_balance: Option<String>,
    issued_date: Option<String>,
    maturity_date: Option<String>,
    memo: Option<String>,
    company: Option<String>,
    pay_day: Option<String>,
    card_number: Option<String>,
    account_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct AccountEntryInput {
    date: String,
    title: String,
    #[serde(default)]
    deposit: i64,
    #[serde(default)]
    withdrawal: i64,
    #[serde(default)]
    memo: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct AccountEntriesQuery {
    from: Option<String>,
}

fn text(value: Option<String>, label: &str, required: bool) -> Result<Option<String>, String> {
    let value = value.unwrap_or_default().trim().to_string();
    if required && value.is_empty() {
        return Err(format!("{label}을 입력해 주세요."));
    }
    if value.chars().count() > 65535 {
        return Err(format!("{label}이 너무 깁니다."));
    }
    Ok((!value.is_empty()).then_some(value))
}

fn integer(value: Option<String>, label: &str, default: i64) -> Result<i64, String> {
    let value = value.unwrap_or_default();
    if value.is_empty() {
        return Ok(default);
    }
    value
        .parse::<i64>()
        .map_err(|_| format!("{label}은 범위 내의 정수로 입력해 주세요."))
}

fn method_id(query: &HashMap<String, String>) -> Result<i64, Response> {
    query
        .get("id")
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|id| *id > 0 && *id <= i32::MAX as i64)
        .ok_or_else(|| error("유효한 번호가 필요합니다.", StatusCode::BAD_REQUEST))
}

fn kind_config(kind: &str) -> Option<(&'static str, &'static str, &'static str)> {
    match kind {
        "accounts" => Some(("accounts", "account_entries", "account_id")),
        "cards" => Some(("cards", "card_charges", "card_id")),
        _ => None,
    }
}

pub(super) async fn accounts(State(state): State<AppState>) -> Response {
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let mut stmt = match db.prepare("SELECT a.id,COALESCE(a.bank,''),COALESCE(a.name,''),a.init_balance+COALESCE(SUM(e.deposit-e.withdrawal),0) FROM accounts a LEFT JOIN account_entries e ON e.account_id=a.id GROUP BY a.id ORDER BY a.id") { Ok(s) => s, Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR) };
    let rows: Vec<Value> = stmt.query_map([], |r| Ok(json!({"id":r.get::<_,i64>(0)?,"bank":r.get::<_,String>(1)?,"name":r.get::<_,String>(2)?,"balance":r.get::<_,i64>(3)?}))).map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default();
    Json(rows).into_response()
}

pub(super) async fn cards(State(state): State<AppState>) -> Response {
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let mut stmt = match db.prepare("SELECT id,COALESCE(company,''),COALESCE(name,''),COALESCE(pay_day,'') FROM cards ORDER BY id") { Ok(s) => s, Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR) };
    let rows: Vec<Value> = stmt.query_map([], |r| Ok(json!({"id":r.get::<_,i64>(0)?,"company":r.get::<_,String>(1)?,"name":r.get::<_,String>(2)?,"pay_day":r.get::<_,String>(3)?}))).map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default();
    Json(rows).into_response()
}

pub(super) async fn account_entries(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<AccountEntriesQuery>,
) -> Response {
    let from = match query.from {
        Some(from) if NaiveDate::parse_from_str(&from, "%Y-%m-%d").is_err() => {
            return error("from=YYYY-MM-DD가 필요합니다.", StatusCode::BAD_REQUEST);
        }
        from => from,
    };
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let exists = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM accounts WHERE id=?)",
            [id],
            |row| row.get::<_, i64>(0),
        )
        .unwrap_or(0);
    if exists == 0 {
        return error("통장을 찾을 수 없습니다.", StatusCode::NOT_FOUND);
    }
    let mut statement = match db.prepare(
        "WITH balances AS (
             SELECT id,date,COALESCE(title,'') AS title,deposit,withdrawal,COALESCE(memo,'') AS memo,
                    (SELECT init_balance FROM accounts WHERE id=?1) +
                    SUM(deposit-withdrawal) OVER (ORDER BY date,id) AS balance
             FROM account_entries WHERE account_id=?1
         )
         SELECT id,date,title,deposit,withdrawal,memo,balance
         FROM balances WHERE date >= COALESCE(?2,'')
         ORDER BY date DESC,id DESC",
    ) {
        Ok(statement) => statement,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let rows = match statement.query_map(params![id, from.as_deref()], |row| {
        Ok(json!({
            "id": row.get::<_, i64>(0)?,
            "date": row.get::<_, String>(1)?,
            "title": row.get::<_, String>(2)?,
            "deposit": row.get::<_, i64>(3)?,
            "withdrawal": row.get::<_, i64>(4)?,
            "memo": row.get::<_, String>(5)?,
            "balance": row.get::<_, i64>(6)?,
        }))
    }) {
        Ok(rows) => rows.filter_map(Result::ok).collect::<Vec<_>>(),
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let balance = db
        .query_row(
            "SELECT init_balance + COALESCE((SELECT SUM(deposit-withdrawal) FROM account_entries WHERE account_id=?),0) FROM accounts WHERE id=?",
            [id, id],
            |row| row.get::<_, i64>(0),
        )
        .unwrap_or_default();
    Json(json!({ "rows": rows, "balance": balance })).into_response()
}

fn validate_entry(input: &AccountEntryInput) -> Result<(), String> {
    if input.date.len() != 10 || input.title.trim().is_empty() {
        return Err("거래일자와 적요가 필요합니다.".to_string());
    }
    if input.deposit < 0 || input.withdrawal < 0 {
        return Err("입금액과 출금액은 0 이상이어야 합니다.".to_string());
    }
    Ok(())
}

pub(super) async fn create_account_entry(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<AccountEntryInput>,
) -> Response {
    if let Err(message) = validate_entry(&input) {
        return error(message, StatusCode::BAD_REQUEST);
    }
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    match db.execute(
        "INSERT INTO account_entries(account_id,date,title,deposit,withdrawal,memo) VALUES(?,?,?,?,?,?)",
        params![id, input.date, input.title.trim(), input.deposit, input.withdrawal, input.memo],
    ) {
        Ok(_) => Json(json!({"id": db.last_insert_rowid()})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::BAD_REQUEST),
    }
}

pub(super) async fn update_account_entry(
    State(state): State<AppState>,
    Path((id, entry)): Path<(i64, i64)>,
    Json(input): Json<AccountEntryInput>,
) -> Response {
    if let Err(message) = validate_entry(&input) {
        return error(message, StatusCode::BAD_REQUEST);
    }
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    match db.execute(
        "UPDATE account_entries SET date=?,title=?,deposit=?,withdrawal=?,memo=? WHERE id=? AND account_id=?",
        params![input.date, input.title.trim(), input.deposit, input.withdrawal, input.memo, entry, id],
    ) {
        Ok(0) => error("통장 거래를 찾을 수 없습니다.", StatusCode::NOT_FOUND),
        Ok(_) => Json(json!({"ok": true})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::BAD_REQUEST),
    }
}

pub(super) async fn delete_account_entry(
    State(state): State<AppState>,
    Path((id, entry)): Path<(i64, i64)>,
) -> Response {
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    match db.execute(
        "DELETE FROM account_entries WHERE id=? AND account_id=?",
        params![entry, id],
    ) {
        Ok(0) => error("통장 거래를 찾을 수 없습니다.", StatusCode::NOT_FOUND),
        Ok(_) => Json(json!({"ok": true})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::BAD_REQUEST),
    }
}

pub(super) async fn account_management_get(
    state: State<AppState>,
    query: Query<HashMap<String, String>>,
) -> Response {
    payment_method_get(state, Path("accounts".to_string()), query).await
}

pub(super) async fn account_management_create(
    state: State<AppState>,
    input: Json<PaymentMethodInput>,
) -> Response {
    payment_method_create(state, Path("accounts".to_string()), input).await
}

pub(super) async fn account_management_update(
    state: State<AppState>,
    query: Query<HashMap<String, String>>,
    input: Json<PaymentMethodInput>,
) -> Response {
    payment_method_update(state, Path("accounts".to_string()), query, input).await
}

pub(super) async fn account_management_delete(
    state: State<AppState>,
    query: Query<HashMap<String, String>>,
) -> Response {
    payment_method_delete(state, Path("accounts".to_string()), query).await
}

pub(super) async fn payment_method_get(
    State(state): State<AppState>,
    Path(kind): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let Some((_, _, _)) = kind_config(&kind) else {
        return error("지원하지 않는 결제수단입니다.", StatusCode::NOT_FOUND);
    };
    let id = match method_id(&query) {
        Ok(id) => id,
        Err(response) => return response,
    };
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let sql = if kind == "accounts" {
        "SELECT id,bank,name,owner,account_number,init_balance,issued_date,maturity_date,memo FROM accounts WHERE id=?"
    } else {
        "SELECT id,company AS company,name,pay_day,card_number,account_id,memo,account_number AS legacy_account_number FROM cards WHERE id=?"
    };
    let mut statement = match db.prepare(sql) {
        Ok(statement) => statement,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let row = statement.query_row([id], |row| {
        if kind == "accounts" {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "bank": row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                "name": row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                "owner": row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                "account_number": row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                "init_balance": row.get::<_, i64>(5)?.to_string(),
                "issued_date": row.get::<_, Option<String>>(6)?.unwrap_or_default(),
                "maturity_date": row.get::<_, Option<String>>(7)?.unwrap_or_default(),
                "memo": row.get::<_, Option<String>>(8)?.unwrap_or_default(),
            }))
        } else {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "company": row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                "name": row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                "pay_day": row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                "card_number": row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                "account_id": row.get::<_, Option<i64>>(5)?.map(|value| value.to_string()).unwrap_or_default(),
                "memo": row.get::<_, Option<String>>(6)?.unwrap_or_default(),
                "legacy_account_number": row.get::<_, Option<String>>(7)?.unwrap_or_default(),
            }))
        }
    });
    match row {
        Ok(value) => Json(value).into_response(),
        Err(rusqlite::Error::QueryReturnedNoRows) => {
            error("결제수단을 찾을 수 없습니다.", StatusCode::NOT_FOUND)
        }
        Err(e) => error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub(super) async fn payment_method_create(
    State(state): State<AppState>,
    Path(kind): Path<String>,
    Json(input): Json<PaymentMethodInput>,
) -> Response {
    let Some((table, entries, entry_key)) = kind_config(&kind) else {
        return error("지원하지 않는 결제수단입니다.", StatusCode::NOT_FOUND);
    };
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let next = match db.query_row(
        &format!("SELECT MAX(COALESCE((SELECT MAX(id) FROM {table}),0), COALESCE((SELECT MAX({entry_key}) FROM {entries}),0))+1"),
        [],
        |row| row.get::<_, i64>(0),
    ) {
        Ok(value) if value <= i32::MAX as i64 => value,
        Ok(_) => return error("번호를 더 이상 생성할 수 없습니다.", StatusCode::CONFLICT),
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let result = if kind == "accounts" {
        let bank = match text(input.bank, "금융기관", true) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let name = match text(input.name, "통장이름", true) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let owner = match text(input.owner, "예금주", false) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let number = match text(input.account_number, "계좌번호", false) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let issued = match text(input.issued_date, "발행일", false) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let maturity = match text(input.maturity_date, "만기일", false) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let memo = match text(input.memo, "메모", false) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let balance = match integer(input.init_balance, "초기 잔액", 0) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        db.execute("INSERT INTO accounts(id,bank,name,owner,account_number,init_balance,issued_date,maturity_date,memo) VALUES(?,?,?,?,?,?,?,?,?)",
            params![next, bank, name, owner, number, balance, issued, maturity, memo])
    } else {
        let company = match text(input.company, "카드사", true) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let name = match text(input.name, "카드명", true) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let pay_day = match text(input.pay_day, "결제일", false) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let number = match text(input.card_number, "카드번호", false) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let memo = match text(input.memo, "메모", false) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let account_id = match input
            .account_id
            .as_deref()
            .filter(|v| !v.is_empty())
            .map(|v| v.parse::<i64>())
        {
            Some(Ok(value)) => Some(value),
            Some(Err(_)) => return error("연결 통장을 확인해 주세요.", StatusCode::BAD_REQUEST),
            None => None,
        };
        if let Some(account_id) = account_id {
            let exists = db
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM accounts WHERE id=?)",
                    [account_id],
                    |row| row.get::<_, i64>(0),
                )
                .unwrap_or(0);
            if exists == 0 {
                return error("연결할 통장을 찾을 수 없습니다.", StatusCode::CONFLICT);
            }
        }
        db.execute("INSERT INTO cards(id,company,name,pay_day,card_number,account_id,memo) VALUES(?,?,?,?,?,?,?)",
            params![next, company, name, pay_day, number, account_id, memo])
    };
    match result {
        Ok(_) => Json(json!({"id": next})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::CONFLICT),
    }
}

pub(super) async fn payment_method_update(
    State(state): State<AppState>,
    Path(kind): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    Json(input): Json<PaymentMethodInput>,
) -> Response {
    let Some((_, _, _)) = kind_config(&kind) else {
        return error("지원하지 않는 결제수단입니다.", StatusCode::NOT_FOUND);
    };
    let id = match method_id(&query) {
        Ok(id) => id,
        Err(response) => return response,
    };
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let result = if kind == "accounts" {
        let bank = match text(input.bank, "금융기관", true) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let name = match text(input.name, "통장이름", true) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let owner = match text(input.owner, "예금주", false) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let number = match text(input.account_number, "계좌번호", false) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let issued = match text(input.issued_date, "발행일", false) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let maturity = match text(input.maturity_date, "만기일", false) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let memo = match text(input.memo, "메모", false) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let balance = match integer(input.init_balance, "초기 잔액", 0) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        db.execute("UPDATE accounts SET bank=?,name=?,owner=?,account_number=?,init_balance=?,issued_date=?,maturity_date=?,memo=? WHERE id=?",
            params![bank, name, owner, number, balance, issued, maturity, memo, id])
    } else {
        let company = match text(input.company, "카드사", true) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let name = match text(input.name, "카드명", true) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let pay_day = match text(input.pay_day, "결제일", false) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let number = match text(input.card_number, "카드번호", false) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let memo = match text(input.memo, "메모", false) {
            Ok(v) => v,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
        let account_id = match input
            .account_id
            .as_deref()
            .filter(|v| !v.is_empty())
            .map(|v| v.parse::<i64>())
        {
            Some(Ok(value)) => Some(value),
            Some(Err(_)) => return error("연결 통장을 확인해 주세요.", StatusCode::BAD_REQUEST),
            None => None,
        };
        if let Some(account_id) = account_id {
            let exists = db
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM accounts WHERE id=?)",
                    [account_id],
                    |row| row.get::<_, i64>(0),
                )
                .unwrap_or(0);
            if exists == 0 {
                return error("연결할 통장을 찾을 수 없습니다.", StatusCode::CONFLICT);
            }
        }
        db.execute("UPDATE cards SET company=?,name=?,pay_day=?,card_number=?,account_id=?,memo=? WHERE id=?",
            params![company, name, pay_day, number, account_id, memo, id])
    };
    match result {
        Ok(0) => error("결제수단을 찾을 수 없습니다.", StatusCode::NOT_FOUND),
        Ok(_) => Json(json!({"ok": true})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::CONFLICT),
    }
}

pub(super) async fn payment_method_delete(
    State(state): State<AppState>,
    Path(kind): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let Some((table, entries, entry_key)) = kind_config(&kind) else {
        return error("지원하지 않는 결제수단입니다.", StatusCode::NOT_FOUND);
    };
    let id = match method_id(&query) {
        Ok(id) => id,
        Err(response) => return response,
    };
    let mut db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let transaction = match db.transaction() {
        Ok(transaction) => transaction,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    if kind == "accounts" {
        let linked = transaction
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM cards WHERE account_id=?)",
                [id],
                |row| row.get::<_, i64>(0),
            )
            .unwrap_or(0);
        if linked != 0 {
            return error(
                "연결된 카드가 있어 통장을 삭제할 수 없습니다.",
                StatusCode::CONFLICT,
            );
        }
    }
    let result = (|| {
        transaction.execute(&format!("DELETE FROM {entries} WHERE {entry_key}=?"), [id])?;
        transaction.execute(&format!("DELETE FROM {table} WHERE id=?"), [id])
    })();
    match result {
        Ok(0) => error("결제수단을 찾을 수 없습니다.", StatusCode::NOT_FOUND),
        Ok(_) => match transaction.commit() {
            Ok(_) => Json(json!({"ok": true})).into_response(),
            Err(e) => error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
        },
        Err(e) => error(e.to_string(), StatusCode::CONFLICT),
    }
}
