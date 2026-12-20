use super::{error, lock_db, AppState};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{Datelike, Months, NaiveDate};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};

const PAGE_SIZE: i64 = 93;

pub(super) fn next_payment(
    db: &Connection,
    id: i64,
) -> rusqlite::Result<Option<serde_json::Value>> {
    db.query_row(
        "SELECT pay_date,COALESCE(SUM(amount),0),COALESCE(SUM(fee),0)
         FROM card_charges WHERE card_id=? AND paid=0 AND pay_date IS NOT NULL
         GROUP BY pay_date ORDER BY pay_date LIMIT 1",
        [id],
        |row| {
            let amount: i64 = row.get(1)?;
            let fee: i64 = row.get(2)?;
            Ok(json!({"pay_date": row.get::<_, String>(0)?, "amount": amount.saturating_add(fee).to_string()}))
        },
    ).optional()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct PaymentRow {
    id: String,
    used_date: Option<String>,
    pay_date: String,
    title: Option<String>,
    amount: String,
    fee: String,
    category_code: Option<String>,
    category: Option<String>,
    memo: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct PaymentPreview {
    company: Option<String>,
    name: Option<String>,
    account_id: Option<String>,
    account_bank: Option<String>,
    account_number: Option<String>,
    account_owner: Option<String>,
    account_exists: bool,
    rows: Vec<PaymentRow>,
}

fn validate_payment_categories(preview: &PaymentPreview) -> Result<(), Response> {
    if preview.rows.iter().any(|row| {
        row.category_code
            .as_deref()
            .is_none_or(|code| code.trim().is_empty())
            || row.category.is_none()
    }) {
        return Err(error(
            "계정과목이 없는 카드 내역이 있습니다. 계정과목을 지정한 후 결제해야 합니다.",
            StatusCode::BAD_REQUEST,
        ));
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
pub(super) struct PaymentInput {
    month: String,
    preview: PaymentPreview,
    #[serde(default)]
    selected_ids: Option<Vec<String>>,
    add_to_ledger: bool,
    add_to_account: bool,
}

#[derive(Debug, Deserialize)]
pub(super) struct SelectedPaymentInput {
    ids: Vec<String>,
}

fn validate_selected_ids(ids: &[String]) -> Result<Vec<i64>, Response> {
    let mut unique = HashSet::new();
    let parsed = ids
        .iter()
        .map(|id| id.parse::<i64>().ok().filter(|id| *id > 0))
        .collect::<Option<Vec<_>>>();
    let Some(parsed) =
        parsed.filter(|parsed| !parsed.is_empty() && parsed.iter().all(|id| unique.insert(*id)))
    else {
        return Err(error(
            "선택한 거래 번호가 올바르지 않습니다.",
            StatusCode::BAD_REQUEST,
        ));
    };
    Ok(parsed)
}

fn month_with_offset(year: i32, month: u32, offset: i32) -> Option<(i32, u32)> {
    let index = year * 12 + month as i32 - 1 + offset;
    let year = index.div_euclid(12);
    if !(1..=9999).contains(&year) {
        return None;
    }
    Some((year, index.rem_euclid(12) as u32 + 1))
}

fn date_in_month(year: i32, month: u32, day: u32) -> Option<NaiveDate> {
    let last_day = match month {
        2 if NaiveDate::from_ymd_opt(year, month, 29).is_some() => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => return None,
    };
    NaiveDate::from_ymd_opt(year, month, day.min(last_day))
}

fn first_payment_date(
    used_date: NaiveDate,
    pay_day: &str,
    billing: [Option<i64>; 4],
) -> Result<NaiveDate, String> {
    let pay_day = pay_day
        .trim()
        .strip_suffix('일')
        .unwrap_or(pay_day.trim())
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|day| (1..=31).contains(day))
        .ok_or("결제일 설정을 확인해야 합니다.")?;
    if billing.iter().all(Option::is_none) {
        let current = date_in_month(used_date.year(), used_date.month(), pay_day)
            .ok_or("결제일을 계산할 수 없습니다.")?;
        if current >= used_date {
            return Ok(current);
        }
        let (year, month) = month_with_offset(used_date.year(), used_date.month(), 1)
            .ok_or("결제일이 지원 범위를 벗어났습니다.")?;
        return date_in_month(year, month, pay_day)
            .ok_or_else(|| "결제일을 계산할 수 없습니다.".into());
    }
    let [Some(start_month), Some(start_day), Some(end_month), Some(end_day)] = billing else {
        return Err("청구기간 설정을 확인해야 합니다.".to_string());
    };
    if !(-2..=0).contains(&start_month)
        || !(-2..=0).contains(&end_month)
        || !(1..=31).contains(&start_day)
        || !(1..=31).contains(&end_day)
        || (start_month, start_day) > (end_month, end_day)
    {
        return Err("청구기간 설정을 확인해야 합니다.".to_string());
    }
    for offset in 0..=2 {
        let (payment_year, payment_month) =
            month_with_offset(used_date.year(), used_date.month(), offset)
                .ok_or("결제일이 지원 범위를 벗어났습니다.")?;
        let (start_year, start_month) =
            month_with_offset(payment_year, payment_month, start_month as i32)
                .ok_or("청구기간이 지원 범위를 벗어났습니다.")?;
        let (end_year, end_month) =
            month_with_offset(payment_year, payment_month, end_month as i32)
                .ok_or("청구기간이 지원 범위를 벗어났습니다.")?;
        let start = date_in_month(start_year, start_month, start_day as u32)
            .ok_or("청구기간을 계산할 수 없습니다.")?;
        let end = date_in_month(end_year, end_month, end_day as u32)
            .ok_or("청구기간을 계산할 수 없습니다.")?;
        let payment = date_in_month(payment_year, payment_month, pay_day)
            .ok_or("결제일을 계산할 수 없습니다.")?;
        if start <= used_date && used_date <= end && payment >= used_date {
            return Ok(payment);
        }
    }
    Err("거래일이 설정된 청구기간에 포함되지 않습니다.".to_string())
}

pub(super) async fn recalculate_pay_dates(
    State(state): State<AppState>,
    Path(card_id): Path<i64>,
    Json(input): Json<SelectedPaymentInput>,
) -> Response {
    let ids = match validate_selected_ids(&input.ids) {
        Ok(ids) => ids,
        Err(response) => return response,
    };
    let mut db = match lock_db(&state) {
        Ok(db) => db,
        Err(response) => return response,
    };
    let transaction = match db.transaction() {
        Ok(transaction) => transaction,
        Err(err) => return error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let card = match transaction.query_row(
        "SELECT COALESCE(pay_day,''),billing_start_month,billing_start_day,billing_end_month,billing_end_day
         FROM cards WHERE id=?",
        [card_id],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                [
                    row.get::<_, Option<i64>>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                    row.get::<_, Option<i64>>(3)?,
                    row.get::<_, Option<i64>>(4)?,
                ],
            ))
        },
    ) {
        Ok(card) => card,
        Err(rusqlite::Error::QueryReturnedNoRows) => {
            return error("카드를 찾을 수 없습니다.", StatusCode::NOT_FOUND)
        }
        Err(err) => return error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let ids_json = serde_json::to_string(&ids).expect("integer IDs serialize");
    let rows = match transaction
        .prepare(
            "SELECT id,used_date,paid,installments,installment_number FROM card_charges
             WHERE card_id=?1 AND id IN (SELECT value FROM json_each(?2))",
        )
        .and_then(|mut statement| {
            statement
                .query_map(params![card_id, ids_json], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, i64>(2)? != 0,
                        row.get::<_, i64>(3)?,
                        row.get::<_, Option<i64>>(4)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()
        }) {
        Ok(rows) => rows,
        Err(err) => return error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    if rows.len() != ids.len() {
        return error(
            "선택한 거래가 이 카드에 없거나 이미 삭제됐습니다.",
            StatusCode::CONFLICT,
        );
    }
    let mut updates = Vec::with_capacity(rows.len());
    for (id, used_date, paid, installments, installment_number) in rows {
        if paid {
            return error(
                "결제가 끝난 거래는 결제일을 보정할 수 없습니다.",
                StatusCode::CONFLICT,
            );
        }
        let Some(used_date) = used_date.filter(|date| valid_date(date)) else {
            return error("거래일이 없거나 올바르지 않습니다.", StatusCode::CONFLICT);
        };
        let used_date_text = used_date.clone();
        let used_date =
            NaiveDate::parse_from_str(&used_date, "%Y-%m-%d").expect("validated ISO date parses");
        let first = match first_payment_date(used_date, &card.0, card.1) {
            Ok(date) => date,
            Err(message) => return error(message, StatusCode::BAD_REQUEST),
        };
        let payment = if installments > 0 {
            let Some(number) = installment_number
                .filter(|number| (1..=installments).contains(number) && installments <= 120)
            else {
                return error(
                    "회차 번호가 없는 할부 거래는 보정할 수 없습니다.",
                    StatusCode::CONFLICT,
                );
            };
            let Ok(offset) = u32::try_from(number - 1) else {
                return error(
                    "할부 결제일이 지원 범위를 벗어났습니다.",
                    StatusCode::BAD_REQUEST,
                );
            };
            match first.checked_add_months(Months::new(offset)) {
                Some(date) => date,
                None => {
                    return error(
                        "할부 결제일이 지원 범위를 벗어났습니다.",
                        StatusCode::BAD_REQUEST,
                    );
                }
            }
        } else {
            first
        };
        updates.push((id, used_date_text, payment.format("%Y-%m-%d").to_string()));
    }
    for (id, used_date, payment) in &updates {
        match transaction.execute(
            "UPDATE card_charges SET pay_date=? WHERE id=? AND card_id=? AND paid=0 AND used_date=?",
            params![payment, id, card_id, used_date],
        ) {
            Ok(1) => {}
            Ok(_) => {
                return error(
                    "선택한 거래가 변경됐습니다. 목록을 새로고침해야 합니다.",
                    StatusCode::CONFLICT,
                );
            }
            Err(err) => return error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
        }
    }
    match transaction.commit() {
        Ok(()) => Json(json!({
            "ok": true,
            "count": updates.len(),
            "updated": updates.iter().map(|(id, _, pay_date)| json!({
                "id": id.to_string(),
                "pay_date": pay_date,
            })).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(err) => error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

fn payment_preview(
    db: &Connection,
    card_id: i64,
    month: &str,
) -> rusqlite::Result<Option<PaymentPreview>> {
    payment_preview_for(db, card_id, month, None)
}

fn payment_preview_for(
    db: &Connection,
    card_id: i64,
    month: &str,
    selected_ids: Option<&[i64]>,
) -> rusqlite::Result<Option<PaymentPreview>> {
    let card = db
        .query_row(
            "SELECT c.company,c.name,c.account_id,a.bank,a.account_number,a.owner,a.id IS NOT NULL
         FROM cards c LEFT JOIN accounts a ON a.id=c.account_id WHERE c.id=?",
            [card_id],
            |row| {
                Ok(PaymentPreview {
                    company: row.get(0)?,
                    name: row.get(1)?,
                    account_id: row.get::<_, Option<i64>>(2)?.map(|id| id.to_string()),
                    account_bank: row.get(3)?,
                    account_number: row.get(4)?,
                    account_owner: row.get(5)?,
                    account_exists: row.get(6)?,
                    rows: Vec::new(),
                })
            },
        )
        .optional()?;
    let Some(mut preview) = card else {
        return Ok(None);
    };
    let mut statement = db.prepare(
        "SELECT ch.id,ch.used_date,ch.pay_date,ch.title,ch.amount,ch.fee,
                ch.category_code,c.name,ch.memo
         FROM card_charges ch LEFT JOIN categories c ON c.code=ch.category_code
         WHERE ch.card_id=?1 AND ch.paid=0 AND ch.pay_date IS NOT NULL
           AND ((?3 IS NULL AND substr(ch.pay_date,1,7)=?2)
                OR (?3 IS NOT NULL AND ch.id IN (SELECT value FROM json_each(?3))))
         ORDER BY ch.pay_date,ch.used_date,ch.id",
    )?;
    let selected_json =
        selected_ids.map(|ids| serde_json::to_string(ids).expect("integer IDs serialize"));
    preview.rows = statement
        .query_map(params![card_id, month, selected_json], |row| {
            Ok(PaymentRow {
                id: row.get::<_, i64>(0)?.to_string(),
                used_date: row.get(1)?,
                pay_date: row.get(2)?,
                title: row.get(3)?,
                amount: row.get::<_, i64>(4)?.to_string(),
                fee: row.get::<_, i64>(5)?.to_string(),
                category_code: row.get(6)?,
                category: row.get(7)?,
                memo: row.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Some(preview))
}

pub(super) async fn preview_selected_payment(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<SelectedPaymentInput>,
) -> Response {
    let ids = match validate_selected_ids(&input.ids) {
        Ok(ids) => ids,
        Err(response) => return response,
    };
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(response) => return response,
    };
    match payment_preview_for(&db, id, "", Some(&ids)) {
        Ok(Some(preview)) if preview.rows.len() != ids.len() => error(
            "선택한 거래가 변경됐거나 미결제가 아닙니다. 목록을 새로고침해야 합니다.",
            StatusCode::CONFLICT,
        ),
        Ok(Some(preview)) => match validate_payment_categories(&preview) {
            Ok(()) => Json(preview).into_response(),
            Err(response) => response,
        },
        Ok(None) => error("카드를 찾을 수 없습니다.", StatusCode::NOT_FOUND),
        Err(e) => error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub(super) async fn preview_payment(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let Some(month) = query
        .get("month")
        .filter(|month| valid_date(&format!("{month}-01")))
    else {
        return error("month=YYYY-MM이 필요합니다.", StatusCode::BAD_REQUEST);
    };
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    match payment_preview(&db, id, month) {
        Ok(Some(preview)) => match validate_payment_categories(&preview) {
            Ok(()) => Json(preview).into_response(),
            Err(response) => response,
        },
        Ok(None) => error("카드를 찾을 수 없습니다.", StatusCode::NOT_FOUND),
        Err(e) => error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub(super) async fn pay(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<PaymentInput>,
) -> Response {
    if !valid_date(&format!("{}-01", input.month)) {
        return error("month=YYYY-MM이 필요합니다.", StatusCode::BAD_REQUEST);
    }
    let selected_ids = match input
        .selected_ids
        .as_deref()
        .map(validate_selected_ids)
        .transpose()
    {
        Ok(ids) => ids,
        Err(response) => return response,
    };
    let mut db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let tx = match db.transaction() {
        Ok(tx) => tx,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let preview = match payment_preview_for(&tx, id, &input.month, selected_ids.as_deref()) {
        Ok(Some(preview)) => preview,
        Ok(None) => return error("카드를 찾을 수 없습니다.", StatusCode::NOT_FOUND),
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    if selected_ids
        .as_ref()
        .is_some_and(|ids| ids.len() != preview.rows.len())
        || preview != input.preview
    {
        return error(
            "결제 내역이나 카드 설정이 변경됐습니다. 새로고침 후 다시 확인해야 합니다.",
            StatusCode::CONFLICT,
        );
    }
    if preview.rows.is_empty() {
        return error("결제할 미결제 내역이 없습니다.", StatusCode::BAD_REQUEST);
    }
    if let Err(response) = validate_payment_categories(&preview) {
        return response;
    }
    if input.add_to_account && !preview.account_exists {
        return error(
            "연결 통장이 없습니다. 카드 관리에서 연결 통장을 설정해야 합니다.",
            StatusCode::BAD_REQUEST,
        );
    }
    for row in &preview.rows {
        let total = row.amount.parse::<i64>().ok().and_then(|amount| {
            row.fee
                .parse::<i64>()
                .ok()
                .and_then(|fee| amount.checked_add(fee))
        });
        let Some(total) = total.filter(|total| *total >= 0) else {
            return error(
                "결제 금액이 음수이거나 너무 커. 해당 거래를 확인해야 합니다.",
                StatusCode::BAD_REQUEST,
            );
        };
        if !valid_date(&row.pay_date) {
            return error(
                "결제일이 올바르지 않은 거래가 있습니다.",
                StatusCode::BAD_REQUEST,
            );
        }
        if input.add_to_ledger
            && row
                .category_code
                .as_deref()
                .is_some_and(|code| code.starts_with('0'))
        {
            return error(
                "수입 계정코드가 지정된 카드 거래가 있습니다. 계정코드를 확인해야 합니다.",
                StatusCode::BAD_REQUEST,
            );
        }
        if input.add_to_ledger
            && row
                .title
                .as_deref()
                .is_none_or(|title| title.trim().is_empty())
        {
            return error(
                "품목이 없는 카드 거래가 있습니다. 해당 거래를 확인해야 합니다.",
                StatusCode::BAD_REQUEST,
            );
        }
        let transaction_date = row
            .used_date
            .as_deref()
            .filter(|date| !date.trim().is_empty());
        let payment_memo = preview
            .name
            .as_deref()
            .filter(|name| !name.trim().is_empty())
            .map(|name| {
                let card_memo = format!("카드: {}", name.trim());
                match row.memo.as_deref().filter(|memo| !memo.trim().is_empty()) {
                    Some(memo) => format!("{memo} · {card_memo}"),
                    None => card_memo,
                }
            })
            .or_else(|| row.memo.clone());
        if input.add_to_ledger {
            if let Err(e) = tx.execute(
                "INSERT INTO ledger(date,transaction_date,title,income,expense,category_code,memo) VALUES(?,?,?,0,?,?,?)",
                params![row.pay_date, transaction_date, row.title.as_deref().unwrap_or(""), total, row.category_code, payment_memo],
            ) {
                return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR);
            }
        }
        if input.add_to_account {
            if let Err(e) = tx.execute(
                "INSERT INTO account_entries(account_id,date,transaction_date,title,deposit,withdrawal,category_code,memo) VALUES(?,?,?,?,0,?,?,?)",
                params![preview.account_id, row.pay_date, transaction_date, row.title, total, row.category_code, payment_memo],
            ) {
                return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR);
            }
        }
        match tx.execute(
            "UPDATE card_charges SET paid=1 WHERE id=? AND card_id=? AND paid=0",
            params![row.id, id],
        ) {
            Ok(1) => {}
            Ok(_) => return error("결제 상태를 변경하지 못했습니다.", StatusCode::CONFLICT),
            Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
        }
    }
    let count = preview.rows.len();
    match tx.commit() {
        Ok(()) => Json(json!({"ok": true, "count": count})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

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
        return Err(format!("{label}은 0 이상의 정수로 입력해야 합니다."));
    }
    value
        .parse::<i64>()
        .map_err(|_| format!("{label}은 0 이상의 정수로 입력해야 합니다."))
}

fn validate(input: &CardChargeInput, creating: bool) -> Result<(i64, i64, u32), String> {
    if input.save_to_ledger && !creating {
        return Err("가계부 저장은 새 카드 거래에서만 가능합니다.".to_string());
    }
    if !valid_date(&input.used_date) || !valid_date(&input.pay_date) {
        return Err("올바른 거래일자와 결제일을 입력해야 합니다.".to_string());
    }
    if input.title.trim().is_empty() || input.title.chars().count() > 100 {
        return Err("품목은 1~100자로 입력해야 합니다.".to_string());
    }
    if let Some(code) = &input.category_code {
        if !code.is_empty()
            && (code.chars().count() != 2
                || !code
                    .chars()
                    .all(|character| character.is_ascii_lowercase() || character.is_ascii_digit()))
        {
            return Err("계정코드를 확인해야 합니다.".to_string());
        }
        if input.save_to_ledger && code.starts_with('0') {
            return Err("가계부에 저장할 지출 계정코드를 선택해야 합니다.".to_string());
        }
    }
    let principal = amount(&input.amount, "사용금액")?;
    let fee = amount(&input.fee, "수수료")?;
    principal
        .checked_add(fee)
        .ok_or_else(|| "사용금액과 수수료의 합계가 너무 커.".to_string())?;
    let installments = if creating {
        let value = if input.installments.is_empty() {
            "0"
        } else {
            &input.installments
        };
        let count = value
            .parse::<u32>()
            .map_err(|_| "할부개월을 확인해야 합니다.".to_string())?;
        if count == 1 || count > 120 {
            return Err("할부개월은 일시불(0) 또는 2~120개월로 입력해야 합니다.".to_string());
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
        .map_err(|_| "결제일을 확인해야 합니다.".to_string())?;
    let mut rows = Vec::new();
    for index in 0..count {
        let date = start
            .checked_add_months(Months::new(index))
            .ok_or_else(|| "할부 결제일이 지원 범위를 벗어나.".to_string())?;
        let day = start.day().min(
            date.with_day(1)
                .and_then(|first| first.checked_add_months(Months::new(1)))
                .and_then(|next| next.pred_opt())
                .map(|last| last.day())
                .unwrap_or(start.day()),
        );
        let date = date
            .with_day(day)
            .ok_or_else(|| "결제일을 확인해야 합니다.".to_string())?;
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

fn remaining_amounts(db: &Connection, card_id: i64) -> rusqlite::Result<HashMap<i64, String>> {
    let mut statement = db.prepare(
        "SELECT id,installment_group_id,installment_number,amount FROM card_charges
         WHERE card_id=? AND installment_group_id IS NOT NULL AND installment_number IS NOT NULL
         ORDER BY installment_group_id,installment_number DESC",
    )?;
    let rows = statement.query_map([card_id], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, i64>(3)?,
        ))
    })?;
    let mut result = HashMap::new();
    let mut previous = None;
    let mut remaining = 0_i128;
    let mut current = 0_i128;
    for row in rows {
        let (id, group, number, amount) = row?;
        if previous != Some((group, number)) {
            if previous.is_some_and(|(previous_group, _)| previous_group == group) {
                remaining += current;
            } else {
                remaining = 0;
            }
            current = 0;
            previous = Some((group, number));
        }
        result.insert(id, remaining.to_string());
        current += i128::from(amount);
    }
    Ok(result)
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
    let paid = match query.get("paid").map(String::as_str) {
        None => None,
        Some("0") => Some(0),
        Some("1") => Some(1),
        Some(_) => return error("paid는 0 또는 1이어야 합니다.", StatusCode::BAD_REQUEST),
    };
    let pay_through = query.get("pay_through");
    if pay_through.is_some_and(|value| !valid_date(&format!("{value}-01"))) {
        return error("pay_through=YYYY-MM이 필요합니다.", StatusCode::BAD_REQUEST);
    }
    let page = match query.get("page") {
        None => None,
        Some(value) => match value.parse::<i64>() {
            Ok(page) if (1..=9999999).contains(&page) => Some(page),
            _ => return error("페이지 번호가 올바르지 않습니다.", StatusCode::BAD_REQUEST),
        },
    };
    let limit = if page.is_some() { PAGE_SIZE + 1 } else { -1 };
    let offset = page.map_or(0, |page| (page - 1) * PAGE_SIZE);
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let remaining = match remaining_amounts(&db, id) {
        Ok(remaining) => remaining,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let mut statement = match db.prepare(
        "SELECT ch.id,ch.used_date,ch.title,ch.amount,ch.fee,ch.installments,ch.paid,ch.pay_date,
                COALESCE(ch.memo,''),ch.installment_number,ch.category_code,COALESCE(c.name,'')
         FROM card_charges ch LEFT JOIN categories c ON c.code=ch.category_code
         WHERE ch.card_id=?1 AND (?2 IS NULL OR ch.used_date >= ?2)
           AND (?3 IS NULL OR ch.paid = ?3)
           AND (?4 IS NULL OR substr(ch.pay_date,1,7) <= ?4)
         ORDER BY ch.used_date DESC,ch.id DESC
         LIMIT ?5 OFFSET ?6",
    ) {
        Ok(statement) => statement,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let rows = match statement.query_map(params![id, from, paid, pay_through, limit, offset], |row| {
        let row_id = row.get::<_, i64>(0)?;
        let installments = row.get::<_, i64>(5)?;
        Ok(json!({
            "id": row_id.to_string(),
            "used_date": row.get::<_, Option<String>>(1)?.unwrap_or_default(),
            "title": row.get::<_, String>(2)?,
            "amount": row.get::<_, i64>(3)?.to_string(),
            "fee": row.get::<_, i64>(4)?.to_string(),
            "installments": installments,
            "paid": row.get::<_, i64>(6)? != 0,
            "pay_date": row.get::<_, Option<String>>(7)?,
            "memo": row.get::<_, String>(8)?,
            "installment_number": row.get::<_, Option<i64>>(9)?,
            "remaining_amount": if installments == 0 { Some("0") } else { remaining.get(&row_id).map(String::as_str) },
            "category_code": row.get::<_, Option<String>>(10)?,
            "category": row.get::<_, String>(11)?,
        }))
    }) {
        Ok(rows) => match rows.collect::<rusqlite::Result<Vec<_>>>() {
            Ok(rows) => rows,
            Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
        },
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let mut rows = rows;
    let has_more = page.is_some() && rows.len() > PAGE_SIZE as usize;
    if has_more {
        rows.pop();
    }
    let payment = match next_payment(&db, id) {
        Ok(payment) => payment,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let undated = db
        .query_row(
            "SELECT COUNT(*) FROM card_charges WHERE card_id=? AND paid=0 AND pay_date IS NULL",
            [id],
            |row| row.get::<_, i64>(0),
        )
        .unwrap_or_default();
    Json(json!({"rows": rows, "payment": payment, "undatedCount": undated, "hasMore": has_more}))
        .into_response()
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
            params![id, input.used_date, input.title.trim(), amount, fee, installments, paid as i64, pay_date, input.memo.as_deref().map(str::trim), installment_group_id, (installments > 0).then_some(installment_number), input.category_code.as_deref().filter(|code| !code.is_empty())],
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
                input.memo.as_deref().map(str::trim),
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

    fn payment_state() -> AppState {
        let state = test_state();
        {
            let db = state.db.lock().unwrap();
            db.execute_batch(
                "INSERT INTO accounts(id,bank,account_number,owner) VALUES(7,'Bank','123','Owner');
                 UPDATE cards SET account_id=7 WHERE id=1;
                 INSERT INTO cards(id,name,account_id) VALUES(2,'Other',7);
                 INSERT INTO card_charges(id,card_id,used_date,pay_date,title,amount,fee,paid,category_code,memo)
                 VALUES (1,1,'2026-02-01','2026-03-10','First',101,5,0,'11','Memo'),
                        (2,1,'2026-02-02','2026-03-20','Second',20,2,0,'11',NULL),
                        (3,1,'2026-01-01','2026-02-10','Earlier',10,0,0,NULL,NULL),
                        (4,1,'2026-01-01','2026-03-10','Already paid',10,0,1,NULL,NULL),
                        (5,2,'2026-01-01','2026-03-10','Other card',10,0,0,NULL,NULL);",
            )
            .unwrap();
        }
        state
    }

    fn payment_input(state: &AppState, add_to_ledger: bool, add_to_account: bool) -> PaymentInput {
        let db = state.db.lock().unwrap();
        PaymentInput {
            month: "2026-03".into(),
            preview: payment_preview(&db, 1, "2026-03").unwrap().unwrap(),
            selected_ids: None,
            add_to_ledger,
            add_to_account,
        }
    }

    #[tokio::test]
    async fn selected_pay_dates_follow_billing_period_and_installment_number() {
        let state = test_state();
        {
            let db = state.db.lock().unwrap();
            db.execute(
                "UPDATE cards SET pay_day='13',billing_start_month=-1,billing_start_day=1,
                 billing_end_month=-1,billing_end_day=31 WHERE id=1",
                [],
            )
            .unwrap();
            db.execute_batch(
                "INSERT INTO card_charges(id,card_id,used_date,pay_date,installments,installment_number,paid)
                 VALUES (10,1,'2026-12-03','2026-12-12',0,NULL,0),
                        (11,1,'2026-11-30','2026-12-12',2,1,0),
                        (12,1,'2026-11-30','2027-01-12',2,2,0),
                        (13,1,'2026-12-01','2026-12-12',0,NULL,0);",
            )
            .unwrap();
        }
        let response = recalculate_pay_dates(
            State(state.clone()),
            Path(1),
            Json(SelectedPaymentInput {
                ids: vec!["10".into(), "11".into(), "12".into(), "13".into()],
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let db = state.db.lock().unwrap();
        let rows = db
            .prepare("SELECT id,pay_date FROM card_charges WHERE id BETWEEN 10 AND 13 ORDER BY id")
            .unwrap()
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![
                (10, "2027-01-13".into()),
                (11, "2026-12-13".into()),
                (12, "2027-01-13".into()),
                (13, "2027-01-13".into()),
            ]
        );
    }

    #[tokio::test]
    async fn selected_pay_dates_reject_paid_rows_without_partial_updates() {
        let state = test_state();
        {
            let db = state.db.lock().unwrap();
            db.execute(
                "UPDATE cards SET pay_day='13',billing_start_month=-1,billing_start_day=1,
                 billing_end_month=-1,billing_end_day=31 WHERE id=1",
                [],
            )
            .unwrap();
            db.execute_batch(
                "INSERT INTO card_charges(id,card_id,used_date,pay_date,paid)
                 VALUES (10,1,'2026-12-03','2026-12-12',0),
                        (11,1,'2026-12-03','2026-12-12',1);",
            )
            .unwrap();
        }
        let response = recalculate_pay_dates(
            State(state.clone()),
            Path(1),
            Json(SelectedPaymentInput {
                ids: vec!["10".into(), "11".into()],
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let pay_date: String = state
            .db
            .lock()
            .unwrap()
            .query_row("SELECT pay_date FROM card_charges WHERE id=10", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(pay_date, "2026-12-12");
    }

    #[tokio::test]
    async fn selected_payment_only_pays_selected_rows_across_months() {
        let state = payment_state();
        {
            let db = state.db.lock().unwrap();
            db.execute("UPDATE card_charges SET category_code='11' WHERE id=3", [])
                .unwrap();
            db.execute("UPDATE card_charges SET id=9007199254740993 WHERE id=1", [])
                .unwrap();
        }
        let ids = vec!["3".to_string(), "9007199254740993".to_string()];
        let response = charges(State(state.clone()), Path(1), Query(HashMap::new())).await;
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let list: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(list["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == ids[1]));
        let response = preview_selected_payment(
            State(state.clone()),
            Path(1),
            Json(SelectedPaymentInput { ids: ids.clone() }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let preview: PaymentPreview = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            preview
                .rows
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            vec!["3", "9007199254740993"]
        );
        let input = || PaymentInput {
            month: "2026-03".into(),
            preview: preview.clone(),
            selected_ids: Some(ids.clone()),
            add_to_ledger: true,
            add_to_account: true,
        };
        assert_eq!(
            pay(State(state.clone()), Path(1), Json(input()))
                .await
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            pay(State(state.clone()), Path(1), Json(input()))
                .await
                .status(),
            StatusCode::CONFLICT
        );
        let db = state.db.lock().unwrap();
        let paid: i64 = db
            .query_row("SELECT paid FROM card_charges WHERE id=2", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(paid, 0);
        for table in ["ledger", "account_entries"] {
            let count: i64 = db
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(count, 2);
        }
    }

    #[tokio::test]
    async fn selected_payment_rejects_invalid_changed_or_unpayable_rows() {
        let state = payment_state();
        for (ids, expected) in [
            (vec![], StatusCode::BAD_REQUEST),
            (vec!["1", "1"], StatusCode::BAD_REQUEST),
            (vec!["invalid"], StatusCode::BAD_REQUEST),
            (vec!["1", "4"], StatusCode::CONFLICT),
            (vec!["1", "5"], StatusCode::CONFLICT),
            (vec!["1", "999"], StatusCode::CONFLICT),
            (vec!["1", "3"], StatusCode::BAD_REQUEST),
        ] {
            let response = preview_selected_payment(
                State(state.clone()),
                Path(1),
                Json(SelectedPaymentInput {
                    ids: ids.into_iter().map(String::from).collect(),
                }),
            )
            .await;
            assert_eq!(response.status(), expected);
        }
        let response = preview_selected_payment(
            State(state.clone()),
            Path(1),
            Json(SelectedPaymentInput {
                ids: vec!["1".into(), "2".into()],
            }),
        )
        .await;
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let preview: PaymentPreview = serde_json::from_slice(&body).unwrap();
        state
            .db
            .lock()
            .unwrap()
            .execute("UPDATE card_charges SET amount=999 WHERE id=2", [])
            .unwrap();
        let input = PaymentInput {
            month: "2026-03".into(),
            preview,
            selected_ids: Some(vec!["1".into(), "2".into()]),
            add_to_ledger: true,
            add_to_account: true,
        };
        assert_eq!(
            pay(State(state.clone()), Path(1), Json(input))
                .await
                .status(),
            StatusCode::CONFLICT
        );
        let db = state.db.lock().unwrap();
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM ledger", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM card_charges WHERE id IN (1,2) AND paid=0",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
            2
        );
    }

    #[tokio::test]
    async fn payment_blocks_missing_or_unregistered_categories_without_changes() {
        for missing in [None, Some(""), Some("  "), Some("99")] {
            let state = payment_state();
            state
                .db
                .lock()
                .unwrap()
                .execute(
                    "UPDATE card_charges SET category_code=? WHERE id=2",
                    [missing],
                )
                .unwrap();
            let response = preview_payment(
                State(state.clone()),
                Path(1),
                Query(HashMap::from([("month".into(), "2026-03".into())])),
            )
            .await;
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(
                body["error"],
                "계정과목이 없는 카드 내역이 있습니다. 계정과목을 지정한 후 결제해야 합니다."
            );
            for (ledger, account) in [(true, true), (true, false), (false, true), (false, false)] {
                let input = payment_input(&state, ledger, account);
                assert_eq!(
                    pay(State(state.clone()), Path(1), Json(input))
                        .await
                        .status(),
                    StatusCode::BAD_REQUEST
                );
            }
            {
                let db = state.db.lock().unwrap();
                for table in ["ledger", "account_entries"] {
                    assert_eq!(
                        db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row
                            .get::<_, i64>(0))
                            .unwrap(),
                        0
                    );
                }
                assert_eq!(
                    db.query_row(
                        "SELECT COUNT(*) FROM card_charges WHERE id IN (1,2) AND paid=0",
                        [],
                        |row| row.get::<_, i64>(0)
                    )
                    .unwrap(),
                    2
                );
                db.execute("UPDATE card_charges SET category_code='11' WHERE id=2", [])
                    .unwrap();
            }
            let input = payment_input(&state, true, true);
            assert_eq!(
                pay(State(state), Path(1), Json(input)).await.status(),
                StatusCode::OK
            );
        }
    }

    #[tokio::test]
    async fn payment_copies_only_selected_month_and_options() {
        for (ledger, account) in [(true, true), (true, false), (false, true), (false, false)] {
            let state = payment_state();
            let response = preview_payment(
                State(state.clone()),
                Path(1),
                Query(HashMap::from([("month".into(), "2026-03".into())])),
            )
            .await;
            assert_eq!(response.status(), StatusCode::OK);
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            let preview: PaymentPreview = serde_json::from_slice(&body).unwrap();
            assert_eq!(preview.rows.len(), 2);
            assert_eq!(preview.rows[0].id, "1");
            let input = PaymentInput {
                month: "2026-03".into(),
                preview: preview.clone(),
                selected_ids: None,
                add_to_ledger: ledger,
                add_to_account: account,
            };
            assert_eq!(
                pay(State(state.clone()), Path(1), Json(input))
                    .await
                    .status(),
                StatusCode::OK
            );
            let db = state.db.lock().unwrap();
            let paid: Vec<(i64, i64)> = db
                .prepare("SELECT id,paid FROM card_charges ORDER BY id")
                .unwrap()
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            assert_eq!(paid, vec![(1, 1), (2, 1), (3, 0), (4, 1), (5, 0)]);
            let ledger_rows: Vec<(String, String, i64, Option<String>, Option<String>)> = db
                .prepare("SELECT date,title,expense,category_code,memo FROM ledger ORDER BY date")
                .unwrap()
                .query_map([], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                })
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            assert_eq!(ledger_rows.len(), if ledger { 2 } else { 0 });
            if ledger {
                assert_eq!(
                    ledger_rows[0],
                    (
                        "2026-03-10".into(),
                        "First".into(),
                        106,
                        Some("11".into()),
                        Some("Memo · 카드: Card".into())
                    )
                );
                assert_eq!(ledger_rows[1].2, 22);
                let dates: Vec<(String, Option<String>)> = db
                    .prepare("SELECT date,transaction_date FROM ledger ORDER BY date")
                    .unwrap()
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                    .unwrap()
                    .collect::<rusqlite::Result<_>>()
                    .unwrap();
                assert_eq!(
                    dates,
                    vec![
                        ("2026-03-10".into(), Some("2026-02-01".into())),
                        ("2026-03-20".into(), Some("2026-02-02".into())),
                    ]
                );
            }
            let account_rows: Vec<(i64, String, String, i64)> = db
                .prepare(
                    "SELECT account_id,date,title,withdrawal FROM account_entries ORDER BY date",
                )
                .unwrap()
                .query_map([], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            assert_eq!(account_rows.len(), if account { 2 } else { 0 });
            if account {
                assert_eq!(
                    account_rows[0],
                    (7, "2026-03-10".into(), "First".into(), 106)
                );
                assert_eq!(account_rows[1].3, 22);
                let dates: Vec<(String, Option<String>)> = db
                    .prepare("SELECT date,transaction_date FROM account_entries ORDER BY date")
                    .unwrap()
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                    .unwrap()
                    .collect::<rusqlite::Result<_>>()
                    .unwrap();
                assert_eq!(
                    dates,
                    vec![
                        ("2026-03-10".into(), Some("2026-02-01".into())),
                        ("2026-03-20".into(), Some("2026-02-02".into())),
                    ]
                );
            }
            drop(db);
            let repeat = PaymentInput {
                month: "2026-03".into(),
                preview,
                selected_ids: None,
                add_to_ledger: ledger,
                add_to_account: account,
            };
            assert_eq!(
                pay(State(state), Path(1), Json(repeat)).await.status(),
                StatusCode::CONFLICT
            );
        }
    }

    #[tokio::test]
    async fn payment_preserves_unknown_and_known_use_dates_when_entries_are_edited() {
        let state = payment_state();
        state
            .db
            .lock()
            .unwrap()
            .execute("UPDATE card_charges SET used_date=NULL WHERE id=2", [])
            .unwrap();
        let input = payment_input(&state, true, true);
        assert_eq!(
            pay(State(state.clone()), Path(1), Json(input))
                .await
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            super::super::ledger::update_ledger(
                State(state.clone()),
                Path(1),
                Json(serde_json::from_value(json!({"date":"2026-03-11","title":"Edited","expense":106,"category_code":"11"})).unwrap()),
            ).await.status(),
            StatusCode::OK
        );
        assert_eq!(
            super::super::accounts::update_account_entry(
                State(state.clone()),
                Path((7, 1)),
                Json(serde_json::from_value(json!({"date":"2026-03-11","title":"Edited","withdrawal":106,"category_code":"11"})).unwrap()),
            ).await.status(),
            StatusCode::OK
        );
        let db = state.db.lock().unwrap();
        for table in ["ledger", "account_entries"] {
            let dates: Vec<(String, Option<String>)> = db
                .prepare(&format!(
                    "SELECT date,transaction_date FROM {table} ORDER BY date"
                ))
                .unwrap()
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            assert_eq!(
                dates,
                vec![
                    ("2026-03-11".into(), Some("2026-02-01".into())),
                    ("2026-03-20".into(), None),
                ]
            );
        }
    }

    #[tokio::test]
    async fn payment_stores_blank_legacy_use_date_as_unknown() {
        let state = payment_state();
        state
            .db
            .lock()
            .unwrap()
            .execute("UPDATE card_charges SET used_date='' WHERE id=2", [])
            .unwrap();
        let input = payment_input(&state, true, true);
        assert_eq!(
            pay(State(state.clone()), Path(1), Json(input))
                .await
                .status(),
            StatusCode::OK
        );
        let db = state.db.lock().unwrap();
        for table in ["ledger", "account_entries"] {
            let actual: Option<String> = db
                .query_row(
                    &format!("SELECT transaction_date FROM {table} WHERE title='Second'"),
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(actual, None);
        }
    }

    #[tokio::test]
    async fn payment_rejects_stale_preview_and_missing_account() {
        let state = payment_state();
        let input = payment_input(&state, true, true);
        state
            .db
            .lock()
            .unwrap()
            .execute("UPDATE card_charges SET amount=999 WHERE id=2", [])
            .unwrap();
        assert_eq!(
            pay(State(state.clone()), Path(1), Json(input))
                .await
                .status(),
            StatusCode::CONFLICT
        );
        {
            let db = state.db.lock().unwrap();
            db.execute("UPDATE cards SET account_id=NULL WHERE id=1", [])
                .unwrap();
        }
        let input = payment_input(&state, true, true);
        assert_eq!(
            pay(State(state.clone()), Path(1), Json(input))
                .await
                .status(),
            StatusCode::BAD_REQUEST
        );
        let db = state.db.lock().unwrap();
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM card_charges WHERE id IN (1,2) AND paid=0",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
            2
        );
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM ledger", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }

    #[tokio::test]
    async fn payment_rejects_invalid_amounts_and_empty_month() {
        let state = payment_state();
        {
            let db = state.db.lock().unwrap();
            db.execute(
                "UPDATE card_charges SET amount=9223372036854775807 WHERE id=2",
                [],
            )
            .unwrap();
        }
        let input = payment_input(&state, true, true);
        assert_eq!(
            pay(State(state.clone()), Path(1), Json(input))
                .await
                .status(),
            StatusCode::BAD_REQUEST
        );
        let db = state.db.lock().unwrap();
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM ledger", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM card_charges WHERE id IN (1,2) AND paid=0",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
            2
        );
        drop(db);
        let empty = PaymentInput {
            month: "2027-01".into(),
            preview: payment_preview(&state.db.lock().unwrap(), 1, "2027-01")
                .unwrap()
                .unwrap(),
            selected_ids: None,
            add_to_ledger: true,
            add_to_account: true,
        };
        assert_eq!(
            pay(State(state.clone()), Path(1), Json(empty))
                .await
                .status(),
            StatusCode::BAD_REQUEST
        );
        let response = preview_payment(
            State(state),
            Path(1),
            Query(HashMap::from([("month".into(), "2026-13".into())])),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn payment_rolls_back_everything_when_an_insert_fails() {
        let state = payment_state();
        {
            let db = state.db.lock().unwrap();
            db.execute_batch("CREATE TRIGGER reject_second BEFORE INSERT ON account_entries WHEN NEW.title='Second' BEGIN SELECT RAISE(FAIL,'failed'); END;").unwrap();
        }
        let input = payment_input(&state, true, true);
        assert_eq!(
            pay(State(state.clone()), Path(1), Json(input))
                .await
                .status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
        let db = state.db.lock().unwrap();
        for table in ["ledger", "account_entries"] {
            assert_eq!(
                db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row
                    .get::<_, i64>(0))
                    .unwrap(),
                0
            );
        }
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM card_charges WHERE id IN (1,2) AND paid=0",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
            2
        );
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
        assert_eq!(rows[1]["id"], "101");
        assert_eq!(rows[101]["id"], "1");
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

    #[tokio::test]
    async fn charges_filter_by_payment_status_and_month_inclusively() {
        let state = test_state();
        {
            let db = state.db.lock().unwrap();
            db.execute_batch(
                "INSERT INTO card_charges(card_id,used_date,title,pay_date,amount,paid)
                 VALUES (1,'2026-04-01','Earlier','2026-02-28',1,0),
                        (1,'2026-01-01','Month end','2026-03-31',1,0),
                        (1,'2026-01-01','Paid','2026-03-01',1,1),
                        (1,'2026-01-01','Later','2026-04-01',1,0),
                        (1,'2026-01-01','Undated',NULL,1,0),
                        (2,'2026-01-01','Other card','2026-03-01',1,0);",
            )
            .unwrap();
        }
        for (paid, expected) in [
            (Some("0"), vec!["Earlier", "Month end"]),
            (Some("1"), vec!["Paid"]),
            (None, vec!["Earlier", "Paid", "Month end"]),
        ] {
            let mut query = HashMap::from([("pay_through".into(), "2026-03".into())]);
            if let Some(paid) = paid {
                query.insert("paid".into(), paid.into());
            }
            let response = charges(State(state.clone()), Path(1), Query(query)).await;
            assert_eq!(response.status(), StatusCode::OK);
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            let result: serde_json::Value = serde_json::from_slice(&body).unwrap();
            let titles: Vec<&str> = result["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["title"].as_str().unwrap())
                .collect();
            assert_eq!(titles, expected);
        }
        for (key, value) in [
            ("paid", "2"),
            ("pay_through", "2026-13"),
            ("pay_through", "2026-3"),
        ] {
            let response = charges(
                State(state.clone()),
                Path(1),
                Query(HashMap::from([(key.into(), value.into())])),
            )
            .await;
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        }
    }

    #[tokio::test]
    async fn charges_paginate_filtered_results_without_changing_unpaged_queries() {
        let state = test_state();
        {
            let db = state.db.lock().unwrap();
            db.execute_batch(
                "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<187)
                 INSERT INTO card_charges(card_id,used_date,title,pay_date,amount,paid)
                 SELECT 1,'2026-03-01','Paid','2026-03-15',1,1 FROM n;
                 INSERT INTO card_charges(card_id,used_date,title,pay_date,amount,paid)
                 VALUES (1,'2026-03-01','Unpaid','2026-03-15',1,0),
                        (1,'2026-03-01','Later','2026-04-01',1,1),
                        (2,'2026-03-01','Other','2026-03-15',1,1);",
            )
            .unwrap();
        }
        for (page, count, first, last, has_more) in [
            ("1", 93, 187, 95, true),
            ("2", 93, 94, 2, true),
            ("3", 1, 1, 1, false),
            ("4", 0, 0, 0, false),
        ] {
            let response = charges(
                State(state.clone()),
                Path(1),
                Query(HashMap::from([
                    ("page".into(), page.into()),
                    ("paid".into(), "1".into()),
                    ("pay_through".into(), "2026-03".into()),
                ])),
            )
            .await;
            assert_eq!(response.status(), StatusCode::OK);
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            let result: serde_json::Value = serde_json::from_slice(&body).unwrap();
            let rows = result["rows"].as_array().unwrap();
            assert_eq!(rows.len(), count);
            assert_eq!(result["hasMore"], has_more);
            if count > 0 {
                assert_eq!(rows[0]["id"], first.to_string());
                assert_eq!(rows[count - 1]["id"], last.to_string());
            }
        }
        {
            let db = state.db.lock().unwrap();
            db.execute("DELETE FROM card_charges WHERE id=1", [])
                .unwrap();
        }
        let response = charges(
            State(state.clone()),
            Path(1),
            Query(HashMap::from([
                ("page".into(), "2".into()),
                ("paid".into(), "1".into()),
                ("pay_through".into(), "2026-03".into()),
            ])),
        )
        .await;
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let result: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(result["rows"].as_array().unwrap().len(), 93);
        assert_eq!(result["hasMore"], false);
        let response = charges(
            State(state.clone()),
            Path(1),
            Query(HashMap::from([("pay_through".into(), "2026-03".into())])),
        )
        .await;
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let result: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(result["rows"].as_array().unwrap().len(), 187);
        assert_eq!(result["hasMore"], false);
        for page in ["0", "-1", "abc", "10000000"] {
            let response = charges(
                State(state.clone()),
                Path(1),
                Query(HashMap::from([("page".into(), page.into())])),
            )
            .await;
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        }
    }

    #[tokio::test]
    async fn charges_report_remaining_principal_after_each_installment() {
        let state = test_state();
        {
            let db = state.db.lock().unwrap();
            db.execute_batch(
                "INSERT INTO card_charges(id,card_id,used_date,title,amount,fee,installments,paid,installment_group_id,installment_number)
                 VALUES (1,1,'2026-03-15','First',101,5,3,1,1,1),
                        (2,1,'2026-03-14','Second',9223372036854775807,7,3,1,1,2),
                        (3,1,'2026-03-14','Third',9223372036854775807,9,3,1,1,3),
                        (4,1,'2026-03-15','Other group',50,1,2,1,4,1),
                        (5,1,'2026-03-15','Single',20,1,0,1,NULL,NULL),
                        (6,1,'2026-03-15','Legacy',30,1,3,1,NULL,NULL);",
            )
            .unwrap();
        }
        let query = HashMap::from([("from".into(), "2026-03-15".into())]);
        let response = charges(State(state.clone()), Path(1), Query(query.clone())).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let result: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let rows = result["rows"].as_array().unwrap();
        let row = |id: i64| rows.iter().find(|row| row["id"] == id.to_string()).unwrap();
        assert_eq!(row(1)["remaining_amount"], "18446744073709551614");
        assert_eq!(row(4)["remaining_amount"], "0");
        assert_eq!(row(5)["remaining_amount"], "0");
        assert!(row(6)["remaining_amount"].is_null());
        assert!(row(6)["installment_number"].is_null());

        let response = charges(State(state.clone()), Path(1), Query(HashMap::new())).await;
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let result: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let rows = result["rows"].as_array().unwrap();
        let row = |id: i64| rows.iter().find(|row| row["id"] == id.to_string()).unwrap();
        assert_eq!(row(2)["remaining_amount"], "9223372036854775807");
        assert_eq!(row(3)["remaining_amount"], "0");

        {
            let db = state.db.lock().unwrap();
            db.execute("DELETE FROM card_charges WHERE id=2", [])
                .unwrap();
            db.execute("UPDATE card_charges SET amount=42 WHERE id=3", [])
                .unwrap();
        }
        let response = charges(State(state), Path(1), Query(query)).await;
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let result: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let first = result["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == "1")
            .unwrap();
        assert_eq!(first["remaining_amount"], "42");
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
