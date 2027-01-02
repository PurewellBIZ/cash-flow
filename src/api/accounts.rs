use super::links;
use super::{error, lock_db, AppState};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::NaiveDate;
use rusqlite::{params, Connection, Transaction};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Deserialize)]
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
    card_password: Option<String>,
    cvc: Option<String>,
    expiry: Option<String>,
    billing_start_month: Option<String>,
    billing_start_day: Option<String>,
    billing_end_month: Option<String>,
    billing_end_day: Option<String>,
    credit_limit: Option<String>,
    cash_service_limit: Option<String>,
    loan_limit: Option<String>,
    issued_at: Option<String>,
    account_id: Option<String>,
    sort_position: Option<String>,
    is_active: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct AccountEntryInput {
    date: String,
    title: String,
    #[serde(default, deserialize_with = "super::ledger::deserialize_i64_or_string")]
    deposit: i64,
    #[serde(default, deserialize_with = "super::ledger::deserialize_i64_or_string")]
    withdrawal: i64,
    #[serde(default)]
    category_code: Option<String>,
    #[serde(default)]
    memo: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct AccountEntriesQuery {
    from: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct AccountOrderInput {
    id: i64,
    direction: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct AccountTransferInput {
    date: String,
    title: String,
    from_account: i64,
    to_account: i64,
    #[serde(deserialize_with = "super::ledger::deserialize_i64_or_string")]
    amount: i64,
    #[serde(deserialize_with = "super::ledger::deserialize_i64_or_string")]
    fee: i64,
}

fn text(value: Option<String>, label: &str, required: bool) -> Result<Option<String>, String> {
    let value = value.unwrap_or_default().trim().to_string();
    if required && value.is_empty() {
        return Err(format!("{label}을 입력해야 합니다."));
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
        .map_err(|_| format!("{label}은 범위 내의 정수로 입력해야 합니다."))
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

fn method_ids(db: &Connection, kind: &str) -> rusqlite::Result<Vec<i64>> {
    let sql = if kind == "accounts" {
        "SELECT id FROM accounts ORDER BY sort_order,id"
    } else {
        "SELECT id FROM cards ORDER BY sort_order,id"
    };
    let mut stmt = db.prepare(sql)?;
    let rows = stmt.query_map([], |row| row.get(0))?.collect();
    rows
}

fn write_method_order(tx: &Transaction<'_>, kind: &str, ids: &[i64]) -> rusqlite::Result<()> {
    let sql = if kind == "accounts" {
        "UPDATE accounts SET sort_order=? WHERE id=?"
    } else {
        "UPDATE cards SET sort_order=? WHERE id=?"
    };
    for (index, id) in ids.iter().enumerate() {
        tx.execute(sql, params![(index + 1) as i64, id])?;
    }
    Ok(())
}

fn sort_position(value: Option<String>) -> Result<Option<usize>, String> {
    value
        .filter(|value| !value.is_empty())
        .map(|value| {
            value
                .parse::<usize>()
                .ok()
                .filter(|position| *position > 0)
                .ok_or_else(|| "순번은 1 이상의 정수로 입력해야 합니다.".to_string())
        })
        .transpose()
}

fn account_date(
    value: Option<String>,
    label: &str,
    old: Option<&str>,
) -> Result<Option<String>, String> {
    let value = text(value, label, false)?;
    if let Some(date) = value.as_deref() {
        if Some(date) != old.map(str::trim)
            && !NaiveDate::parse_from_str(date, "%Y-%m-%d")
                .is_ok_and(|parsed| parsed.format("%Y-%m-%d").to_string() == date)
        {
            return Err(format!("{label}을 올바른 날짜로 입력해야 합니다."));
        }
    }
    Ok(value)
}

fn save_account(
    db: &mut Connection,
    input: PaymentMethodInput,
    id: Option<i64>,
    next: i64,
) -> Response {
    let old_dates: (Option<String>, Option<String>) = if let Some(id) = id {
        match db.query_row(
            "SELECT issued_date,maturity_date FROM accounts WHERE id=?",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ) {
            Ok(dates) => dates,
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                return error("통장을 찾을 수 없습니다.", StatusCode::NOT_FOUND)
            }
            Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
        }
    } else {
        (None, None)
    };
    let validated = (|| -> Result<_, String> {
        let position = sort_position(input.sort_position)?;
        let active = match input.is_active.as_deref() {
            None | Some("") => Some(1),
            Some("1") => Some(1),
            Some("0") => Some(0),
            _ => return Err("사용여부를 확인해야 합니다.".to_string()),
        };
        Ok((
            text(input.bank, "금융기관", true)?,
            text(input.name, "통장이름", true)?,
            text(input.owner, "예금주", true)?,
            text(input.account_number, "계좌번호", true)?,
            integer(input.init_balance, "초기 잔액", 0)?,
            account_date(input.issued_date, "발행일", old_dates.0.as_deref())?,
            account_date(input.maturity_date, "만기일", old_dates.1.as_deref())?,
            text(input.memo, "메모", false)?,
            position,
            active,
        ))
    })();
    let (bank, name, owner, number, balance, issued, maturity, memo, position, active) =
        match validated {
            Ok(values) => values,
            Err(e) => return error(e, StatusCode::BAD_REQUEST),
        };
    let tx = match db.transaction() {
        Ok(tx) => tx,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let mut ids = match method_ids(&tx, "accounts") {
        Ok(ids) => ids,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let limit = ids.len() + usize::from(id.is_none());
    if position.is_some_and(|position| position > limit) {
        return error(
            format!("순번은 1부터 {limit}까지 입력해야 합니다."),
            StatusCode::BAD_REQUEST,
        );
    }
    let result = if let Some(id) = id {
        tx.execute("UPDATE accounts SET bank=?,name=?,owner=?,account_number=?,init_balance=?,issued_date=?,maturity_date=?,memo=?,is_active=? WHERE id=?",
            params![bank, name, owner, number, balance, issued, maturity, memo, active, id])
    } else {
        tx.execute("INSERT INTO accounts(id,bank,name,owner,account_number,init_balance,issued_date,maturity_date,memo,is_active,sort_order) VALUES(?,?,?,?,?,?,?,?,?,?,COALESCE((SELECT MAX(sort_order) FROM accounts),0))",
            params![next, bank, name, owner, number, balance, issued, maturity, memo, active])
    };
    if let Err(e) = result {
        return error(e.to_string(), StatusCode::CONFLICT);
    }
    if let Some(position) = position {
        ids.retain(|account_id| *account_id != next);
        ids.insert(position - 1, next);
        if let Err(e) = write_method_order(&tx, "accounts", &ids) {
            return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR);
        }
    }
    match tx.commit() {
        Ok(()) if id.is_some() => Json(json!({"ok": true})).into_response(),
        Ok(()) => Json(json!({"id": next})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

fn optional_limit(value: Option<String>, label: &str) -> Result<Option<i64>, String> {
    let value = value.unwrap_or_default();
    if value.is_empty() {
        return Ok(None);
    }
    if !value.chars().all(|character| character.is_ascii_digit()) {
        return Err(format!("{label}은 0 이상의 정수로 입력해야 합니다."));
    }
    value
        .parse::<i64>()
        .map(Some)
        .map_err(|_| format!("{label}이 저장 가능한 범위를 벗어났습니다."))
}

fn expiry_text(year: Option<i64>, month: Option<i64>) -> String {
    if year.is_none() && month.is_none() {
        return String::new();
    }
    format!(
        "{}-{}",
        year.map(|value| format!("{value:04}")).unwrap_or_default(),
        month.map(|value| format!("{value:02}")).unwrap_or_default()
    )
}

fn save_card(
    db: &mut Connection,
    input: PaymentMethodInput,
    id: Option<i64>,
    next: i64,
) -> Response {
    let old_expiry: (Option<i64>, Option<i64>) = if let Some(id) = id {
        match db.query_row(
            "SELECT expiry_year,expiry_month FROM cards WHERE id=?",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ) {
            Ok(value) => value,
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                return error("결제수단을 찾을 수 없습니다.", StatusCode::NOT_FOUND)
            }
            Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
        }
    } else {
        (None, None)
    };
    let validated = (|| -> Result<_, String> {
        let company = text(input.company, "카드사", true)?;
        let name = text(input.name, "카드이름", true)?;
        let number = text(input.card_number, "카드번호", true)?;
        let active = match input.is_active.as_deref() {
            None | Some("") => Some(1),
            Some("1") => Some(1),
            Some("0") => Some(0),
            _ => return Err("사용여부를 확인해야 합니다.".to_string()),
        };
        let account_id = input
            .account_id
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|value| *value > 0)
            .ok_or("연결 통장을 선택해야 합니다.")?;
        let password = text(input.card_password, "카드비밀번호", false)?;
        let cvc = text(input.cvc, "CVC", false)?;
        if cvc.as_ref().is_some_and(|value| {
            !(3..=4).contains(&value.len()) || !value.chars().all(|c| c.is_ascii_digit())
        }) {
            return Err("CVC는 3~4자리 숫자로 입력해야 합니다.".to_string());
        }
        let expiry = text(input.expiry, "유효기간", false)?;
        let (expiry_year, expiry_month) = match expiry {
            Some(value) if value == expiry_text(old_expiry.0, old_expiry.1) => old_expiry,
            Some(value) => {
                let date = NaiveDate::parse_from_str(&format!("{value}-01"), "%Y-%m-%d")
                    .map_err(|_| "유효기간을 확인해야 합니다.".to_string())?;
                if date.format("%Y-%m").to_string() != value {
                    return Err("유효기간을 확인해야 합니다.".to_string());
                }
                use chrono::Datelike;
                (Some(i64::from(date.year())), Some(i64::from(date.month())))
            }
            None => (None, None),
        };
        let pay_day = text(input.pay_day, "결제일", false)?
            .map(|value| {
                let day = value.trim_end_matches('일').trim();
                if day.is_empty() || !day.chars().all(|c| c.is_ascii_digit()) {
                    return Err("결제일은 1~31일로 입력해야 합니다.".to_string());
                }
                day.parse::<u8>()
                    .ok()
                    .filter(|day| (1..=31).contains(day))
                    .map(|day| day.to_string())
                    .ok_or_else(|| "결제일은 1~31일로 입력해야 합니다.".to_string())
            })
            .transpose()?;
        let parts = [
            input.billing_start_month,
            input.billing_start_day,
            input.billing_end_month,
            input.billing_end_day,
        ];
        let period = if parts
            .iter()
            .all(|part| part.as_deref().unwrap_or("").is_empty())
        {
            None
        } else {
            let parse = |index: usize| {
                parts[index]
                    .as_deref()
                    .and_then(|value| value.parse::<i64>().ok())
                    .ok_or_else(|| "청구기간을 모두 입력해야 합니다.".to_string())
            };
            let (start_month, start_day, end_month, end_day) =
                (parse(0)?, parse(1)?, parse(2)?, parse(3)?);
            if !(-2..=0).contains(&start_month)
                || !(-2..=0).contains(&end_month)
                || !(1..=31).contains(&start_day)
                || !(1..=31).contains(&end_day)
                || (start_month, start_day) > (end_month, end_day)
            {
                return Err("올바른 청구기간을 입력해야 합니다.".to_string());
            }
            Some((start_month, start_day, end_month, end_day))
        };
        Ok((
            company,
            name,
            number,
            account_id,
            password,
            cvc,
            expiry_year,
            expiry_month,
            pay_day,
            period,
            optional_limit(input.credit_limit, "카드사용한도")?,
            optional_limit(input.cash_service_limit, "현금서비스")?,
            optional_limit(input.loan_limit, "대출한도")?,
            account_date(input.issued_at, "발행일", None)?,
            text(input.memo, "메모", false)?,
            sort_position(input.sort_position)?,
            active,
        ))
    })();
    let (
        company,
        name,
        number,
        account_id,
        password,
        cvc,
        expiry_year,
        expiry_month,
        pay_day,
        period,
        credit_limit,
        cash_limit,
        loan_limit,
        issued,
        memo,
        position,
        active,
    ) = match validated {
        Ok(values) => values,
        Err(message) => return error(message, StatusCode::BAD_REQUEST),
    };
    match db.query_row(
        "SELECT EXISTS(SELECT 1 FROM accounts WHERE id=?)",
        [account_id],
        |row| row.get::<_, bool>(0),
    ) {
        Ok(true) => {}
        Ok(false) => return error("연결할 통장을 찾을 수 없습니다.", StatusCode::CONFLICT),
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
    let (start_month, start_day, end_month, end_day) = period
        .map(|(a, b, c, d)| (Some(a), Some(b), Some(c), Some(d)))
        .unwrap_or((None, None, None, None));
    let tx = match db.transaction() {
        Ok(tx) => tx,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let mut ids = match method_ids(&tx, "cards") {
        Ok(ids) => ids,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let limit = ids.len() + usize::from(id.is_none());
    if position.is_some_and(|position| position > limit) {
        return error(
            format!("순번은 1부터 {limit}까지 입력해야 합니다."),
            StatusCode::BAD_REQUEST,
        );
    }
    let result = if let Some(id) = id {
        tx.execute(
            "UPDATE cards SET company=?,name=?,card_number=?,account_id=?,card_password=?,cvc=?,expiry_year=?,expiry_month=?,pay_day=?,billing_start_month=?,billing_start_day=?,billing_end_month=?,billing_end_day=?,credit_limit=?,cash_service_limit=?,loan_limit=?,issued_at=?,memo=?,is_active=? WHERE id=?",
            params![company, name, number, account_id, password, cvc, expiry_year, expiry_month, pay_day, start_month, start_day, end_month, end_day, credit_limit, cash_limit, loan_limit, issued, memo, active, id],
        )
    } else {
        tx.execute(
            "INSERT INTO cards(id,company,name,card_number,account_id,card_password,cvc,expiry_year,expiry_month,pay_day,billing_start_month,billing_start_day,billing_end_month,billing_end_day,credit_limit,cash_service_limit,loan_limit,issued_at,memo,is_active,sort_order) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,COALESCE((SELECT MAX(sort_order) FROM cards),0))",
            params![next, company, name, number, account_id, password, cvc, expiry_year, expiry_month, pay_day, start_month, start_day, end_month, end_day, credit_limit, cash_limit, loan_limit, issued, memo, active],
        )
    };
    match result {
        Ok(0) => return error("결제수단을 찾을 수 없습니다.", StatusCode::NOT_FOUND),
        Ok(_) => {}
        Err(e) => return error(e.to_string(), StatusCode::CONFLICT),
    }
    if let Some(position) = position {
        ids.retain(|card_id| *card_id != next);
        ids.insert(position - 1, next);
        if let Err(e) = write_method_order(&tx, "cards", &ids) {
            return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR);
        }
    }
    match tx.commit() {
        Ok(()) if id.is_some() => Json(json!({"ok": true})).into_response(),
        Ok(()) => Json(json!({"id": next})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub(super) async fn accounts(State(state): State<AppState>) -> Response {
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let mut stmt = match db.prepare("SELECT a.id,COALESCE(a.bank,''),COALESCE(a.name,''),a.init_balance+COALESCE(SUM(e.deposit-e.withdrawal),0),a.owner,a.account_number,a.is_active,a.memo,a.maturity_date FROM accounts a LEFT JOIN account_entries e ON e.account_id=a.id GROUP BY a.id ORDER BY a.sort_order,a.id") { Ok(s) => s, Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR) };
    let rows = stmt
        .query_map([], |r| {
            let balance: i64 = r.get(3)?;
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "bank": r.get::<_, String>(1)?,
                "name": r.get::<_, String>(2)?,
                "balance": balance,
                "balance_exact": balance.to_string(),
                "owner": r.get::<_, Option<String>>(4)?,
                "account_number": r.get::<_, Option<String>>(5)?,
                "is_active": r.get::<_, i64>(6).unwrap_or(1),
                "memo": r.get::<_, Option<String>>(7)?,
                "maturity_date": r.get::<_, Option<String>>(8)?,
            }))
        })
        .and_then(|rows| rows.collect::<rusqlite::Result<Vec<Value>>>());
    match rows {
        Ok(rows) => Json(rows).into_response(),
        Err(e) => error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub(super) async fn move_account(
    State(state): State<AppState>,
    Json(input): Json<AccountOrderInput>,
) -> Response {
    move_method(state, input, "accounts")
}

pub(super) async fn move_card(
    State(state): State<AppState>,
    Json(input): Json<AccountOrderInput>,
) -> Response {
    move_method(state, input, "cards")
}

fn move_method(state: AppState, input: AccountOrderInput, kind: &str) -> Response {
    let label = if kind == "accounts" {
        "통장"
    } else {
        "카드"
    };
    if input.id <= 0 || !matches!(input.direction.as_str(), "up" | "down") {
        return error(
            format!("{label}과 이동 방향을 확인해야 합니다."),
            StatusCode::BAD_REQUEST,
        );
    }
    let mut db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let tx = match db.transaction() {
        Ok(tx) => tx,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let ids = method_ids(&tx, kind);
    let mut ids = match ids {
        Ok(ids) => ids,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let Some(index) = ids.iter().position(|id| *id == input.id) else {
        return error(
            format!("{label}을 찾을 수 없습니다."),
            StatusCode::NOT_FOUND,
        );
    };
    let neighbor = if input.direction == "up" {
        index.checked_sub(1)
    } else {
        index.checked_add(1).filter(|next| *next < ids.len())
    };
    let Some(neighbor) = neighbor else {
        return error("더 이상 이동할 수 없습니다.", StatusCode::CONFLICT);
    };
    ids.swap(index, neighbor);
    if let Err(e) = write_method_order(&tx, kind, &ids) {
        return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR);
    }
    match tx.commit() {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub(super) async fn cards(State(state): State<AppState>) -> Response {
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let mut stmt = match db.prepare("SELECT id,COALESCE(company,''),COALESCE(name,''),COALESCE(pay_day,''),card_number,account_id,memo,billing_start_month,billing_start_day,billing_end_month,billing_end_day,is_active FROM cards ORDER BY sort_order,id") { Ok(s) => s, Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR) };
    let rows = stmt
        .query_map([], |r| {
            let id = r.get::<_, i64>(0)?;
            let payment = super::cards::next_payment(&db, id)?;
            Ok(json!({
                "id": id,
                "company": r.get::<_, String>(1)?,
                "name": r.get::<_, String>(2)?,
                "pay_day": r.get::<_, String>(3)?,
                "card_number": r.get::<_, Option<String>>(4)?,
                "account_id": r.get::<_, Option<i64>>(5)?,
                "memo": r.get::<_, Option<String>>(6)?,
                "billing_start_month": r.get::<_, Option<i64>>(7)?,
                "billing_start_day": r.get::<_, Option<i64>>(8)?,
                "billing_end_month": r.get::<_, Option<i64>>(9)?,
                "billing_end_day": r.get::<_, Option<i64>>(10)?,
                "is_active": r.get::<_, i64>(11).unwrap_or(1),
                "payment": payment,
            }))
        })
        .and_then(|rows| rows.collect::<rusqlite::Result<Vec<Value>>>());
    match rows {
        Ok(rows) => Json(rows).into_response(),
        Err(e) => error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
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
                    category_code,transaction_date,
                    (SELECT init_balance FROM accounts WHERE id=?1) +
                    SUM(deposit-withdrawal) OVER (ORDER BY date,id) AS balance
             FROM account_entries WHERE account_id=?1
         )
         SELECT b.id,b.date,b.title,b.deposit,b.withdrawal,b.memo,b.category_code,COALESCE(c.name,''),b.balance,b.transaction_date
         FROM balances b LEFT JOIN categories c ON c.code=b.category_code
         WHERE b.date >= COALESCE(?2,'')
         ORDER BY b.date DESC,b.id DESC",
    ) {
        Ok(statement) => statement,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let mut rows = match statement.query_map(params![id, from.as_deref()], |row| {
        Ok(json!({
            "id": row.get::<_, i64>(0)?.to_string(),
            "date": row.get::<_, String>(1)?,
            "title": row.get::<_, String>(2)?,
            "deposit": row.get::<_, i64>(3)?.to_string(),
            "withdrawal": row.get::<_, i64>(4)?.to_string(),
            "memo": row.get::<_, String>(5)?,
            "category_code": row.get::<_, Option<String>>(6)?,
            "category": row.get::<_, String>(7)?,
            "balance": row.get::<_, i64>(8)?,
            "transaction_date": row.get::<_, Option<String>>(9)?,
        }))
    }) {
        Ok(rows) => rows.filter_map(Result::ok).collect::<Vec<_>>(),
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    if let Err(e) = links::attach(&db, "account_entry", &mut rows) {
        return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR);
    }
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

fn validate_entry_category(db: &Connection, code: Option<&str>) -> Result<(), Response> {
    if let Some(code) = code.filter(|code| !code.is_empty()) {
        let exists = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM categories WHERE code=?)",
                [code],
                |row| row.get::<_, i64>(0),
            )
            .unwrap_or(0);
        if exists == 0 {
            return Err(error(
                "선택한 계정코드를 찾을 수 없습니다.",
                StatusCode::BAD_REQUEST,
            ));
        }
    }
    Ok(())
}

pub(super) async fn transfer_accounts(
    State(state): State<AppState>,
    Json(input): Json<AccountTransferInput>,
) -> Response {
    if input.date.len() != 10
        || NaiveDate::parse_from_str(&input.date, "%Y-%m-%d").is_err()
        || input.title.trim().is_empty()
        || input.title.chars().count() > 65535
        || input.from_account == input.to_account
        || input.amount <= 0
        || input.fee < 0
    {
        return error("이체 정보를 확인해야 합니다.", StatusCode::BAD_REQUEST);
    }
    let withdrawal = match input.amount.checked_add(input.fee) {
        Some(value) => value,
        None => return error("이체금액과 수수료의 합이 너무 커.", StatusCode::BAD_REQUEST),
    };
    let mut db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let tx = match db.transaction() {
        Ok(tx) => tx,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let count = tx.query_row(
        "SELECT COUNT(*) FROM accounts WHERE id IN (?1, ?2)",
        params![input.from_account, input.to_account],
        |row| row.get::<_, i64>(0),
    );
    match count {
        Ok(2) => {}
        Ok(_) => return error("통장을 찾을 수 없습니다.", StatusCode::BAD_REQUEST),
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
    let account_labels = tx.query_row(
        "SELECT COALESCE(source.bank,'') || ' - ' || COALESCE(source.name,''),
                COALESCE(destination.bank,'') || ' - ' || COALESCE(destination.name,'')
         FROM accounts source JOIN accounts destination
         WHERE source.id=?1 AND destination.id=?2",
        params![input.from_account, input.to_account],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
    );
    let (from_label, to_label) = match account_labels {
        Ok(labels) => labels,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let from_memo = format!("입금통장: {to_label}");
    let to_memo = format!("출금통장: {from_label}");
    let mut entry_ids = Vec::with_capacity(2);
    for (account, deposit, withdrawal, memo) in [
        (input.from_account, 0, withdrawal, &from_memo),
        (input.to_account, input.amount, 0, &to_memo),
    ] {
        if let Err(e) = tx.execute(
            "INSERT INTO account_entries(account_id,date,title,deposit,withdrawal,memo) VALUES(?,?,?,?,?,?)",
            params![account, input.date, input.title.trim(), deposit, withdrawal, memo],
        ) {
            return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR);
        }
        entry_ids.push(tx.last_insert_rowid());
    }
    if let Err(e) = links::link_transfer(&tx, entry_ids[0], entry_ids[1], withdrawal - input.amount)
    {
        return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR);
    }
    match tx.commit() {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub(super) async fn create_account_entry(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<AccountEntryInput>,
) -> Response {
    if let Err(message) = validate_entry(&input) {
        return error(message, StatusCode::BAD_REQUEST);
    }
    let mut db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    if let Err(response) = validate_entry_category(&db, input.category_code.as_deref()) {
        return response;
    }
    let transaction = match db.transaction() {
        Ok(transaction) => transaction,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    if let Err(e) = transaction.execute(
        "INSERT INTO account_entries(account_id,date,title,deposit,withdrawal,category_code,memo) VALUES(?,?,?,?,?,?,?)",
        params![id, input.date, input.title.trim(), input.deposit, input.withdrawal, input.category_code.as_deref().filter(|code| !code.is_empty()), input.memo.as_deref().map(str::trim)],
    ) {
        return error(e.to_string(), StatusCode::BAD_REQUEST);
    }
    let entry_id = transaction.last_insert_rowid();
    if let Err(e) = transaction.execute(
        "INSERT INTO ledger(date,title,income,expense,category_code,memo) VALUES(?,?,?,?,?,?)",
        params![
            input.date,
            input.title.trim(),
            input.deposit,
            input.withdrawal,
            input
                .category_code
                .as_deref()
                .filter(|code| !code.is_empty()),
            input.memo.as_deref().map(str::trim)
        ],
    ) {
        return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR);
    }
    let ledger_id = transaction.last_insert_rowid();
    if let Err(e) = links::link_account_ledger(&transaction, ledger_id, entry_id) {
        return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR);
    }
    match transaction.commit() {
        Ok(()) => Json(json!({"id": entry_id})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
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
    let mut db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    if let Err(response) = validate_entry_category(&db, input.category_code.as_deref()) {
        return response;
    }
    match links::transfer_amount_error(&db, entry, input.deposit, input.withdrawal) {
        Ok(None) => {}
        Ok(Some(message)) => return error(message, StatusCode::BAD_REQUEST),
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
    let result = db.transaction().and_then(|tx| {
        let changed = tx.execute(
        "UPDATE account_entries SET date=?,title=?,deposit=?,withdrawal=?,category_code=?,memo=? WHERE id=? AND account_id=?",
        params![input.date, input.title.trim(), input.deposit, input.withdrawal, input.category_code.as_deref().filter(|code| !code.is_empty()), input.memo, entry, id],
        )?;
        if changed > 0 {
            links::sync_from(&tx, links::Side::AccountEntry, entry)?;
        }
        tx.commit()?;
        Ok(changed)
    });
    match result {
        Ok(0) => error("통장 거래를 찾을 수 없습니다.", StatusCode::NOT_FOUND),
        Ok(_) => Json(json!({"ok": true})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::BAD_REQUEST),
    }
}

pub(super) async fn delete_account_entry(
    State(state): State<AppState>,
    Path((id, entry)): Path<(i64, i64)>,
) -> Response {
    let mut db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let result = db.transaction().and_then(|tx| {
        let owned: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM account_entries WHERE id=? AND account_id=?)",
            params![entry, id],
            |row| row.get(0),
        )?;
        if !owned {
            return Ok(0);
        }
        let deleted = links::delete_row(&tx, links::Side::AccountEntry, entry)?;
        tx.commit()?;
        Ok(deleted)
    });
    match result {
        Ok(0) => error("통장 거래를 찾을 수 없습니다.", StatusCode::NOT_FOUND),
        Ok(_) => Json(json!({"ok": true})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::BAD_REQUEST),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn account_entry_accepts_string_amounts() {
        let input: AccountEntryInput = serde_json::from_value(json!({
            "date": "2026-11-23",
            "title": "삼성화재",
            "deposit": "40180",
            "withdrawal": "0"
        }))
        .unwrap();

        assert_eq!(input.deposit, 40180);
        assert_eq!(input.withdrawal, 0);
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
        "SELECT a.id,a.bank,a.name,a.owner,a.account_number,a.init_balance,a.issued_date,a.maturity_date,a.memo,a.is_active,1+(SELECT COUNT(*) FROM accounts b WHERE b.sort_order<a.sort_order OR (b.sort_order=a.sort_order AND b.id<a.id)) FROM accounts a WHERE a.id=?"
    } else {
        "SELECT a.id,a.company,a.name,a.pay_day,a.card_number,a.account_id,a.memo,a.account_number,a.card_password,a.cvc,a.expiry_year,a.expiry_month,a.billing_start_month,a.billing_start_day,a.billing_end_month,a.billing_end_day,a.credit_limit,a.cash_service_limit,a.loan_limit,a.issued_at,a.payment_period_1,a.payment_period_2,a.payment_period_3,a.payment_period_4,1+(SELECT COUNT(*) FROM cards b WHERE b.sort_order<a.sort_order OR (b.sort_order=a.sort_order AND b.id<a.id)),a.is_active FROM cards a WHERE a.id=?"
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
                "is_active": row.get::<_, i64>(9).map(|value| if value == 0 { "0" } else { "1" }).unwrap_or("1"),
                "sort_position": row.get::<_, i64>(10)?.to_string(),
            }))
        } else {
            let expiry_year: Option<i64> = row.get(10)?;
            let expiry_month: Option<i64> = row.get(11)?;
            let start_month: Option<i64> = row.get(12)?;
            let legacy_period = (20..24).map(|index| row.get::<_, Option<i64>>(index)).collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "company": row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                "name": row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                "pay_day": row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                "card_number": row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                "account_id": row.get::<_, Option<i64>>(5)?.map(|value| value.to_string()).unwrap_or_default(),
                "memo": row.get::<_, Option<String>>(6)?.unwrap_or_default(),
                "legacy_account_number": row.get::<_, Option<String>>(7)?.unwrap_or_default(),
                "card_password": row.get::<_, Option<String>>(8)?.unwrap_or_default(),
                "cvc": row.get::<_, Option<String>>(9)?.unwrap_or_default(),
                "expiry": expiry_text(expiry_year, expiry_month),
                "billing_start_month": start_month.map(|value| value.to_string()).unwrap_or_default(),
                "billing_start_day": row.get::<_, Option<i64>>(13)?.map(|value| value.to_string()).unwrap_or_default(),
                "billing_end_month": row.get::<_, Option<i64>>(14)?.map(|value| value.to_string()).unwrap_or_default(),
                "billing_end_day": row.get::<_, Option<i64>>(15)?.map(|value| value.to_string()).unwrap_or_default(),
                "credit_limit": row.get::<_, Option<i64>>(16)?.map(|value| value.to_string()).unwrap_or_default(),
                "cash_service_limit": row.get::<_, Option<i64>>(17)?.map(|value| value.to_string()).unwrap_or_default(),
                "loan_limit": row.get::<_, Option<i64>>(18)?.map(|value| value.to_string()).unwrap_or_default(),
                "issued_at": row.get::<_, Option<String>>(19)?.map(|value| value.chars().take(10).collect::<String>()).unwrap_or_default(),
                "billing_legacy_unconverted": start_month.is_none() && legacy_period.iter().any(Option::is_some),
                "sort_position": row.get::<_, i64>(24)?.to_string(),
                "is_active": row.get::<_, i64>(25).map(|value| if value == 0 { "0" } else { "1" }).unwrap_or("1"),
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
    let mut db = match lock_db(&state) {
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
    if kind == "accounts" {
        return save_account(&mut db, input, None, next);
    }
    save_card(&mut db, input, None, next)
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
    let mut db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    if kind == "accounts" {
        return save_account(&mut db, input, Some(id), id);
    }
    save_card(&mut db, input, Some(id), id)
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
        let linked = match transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM cards WHERE account_id=?)",
            [id],
            |row| row.get::<_, i64>(0),
        ) {
            Ok(linked) => linked,
            Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
        };
        if linked != 0 {
            return error(
                "연결된 카드가 있어 통장을 삭제할 수 없습니다.",
                StatusCode::CONFLICT,
            );
        }
    }
    let result = (|| {
        if kind == "accounts" {
            links::detach_account(&transaction, id)?;
        } else {
            links::detach_card(&transaction, id)?;
        }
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
