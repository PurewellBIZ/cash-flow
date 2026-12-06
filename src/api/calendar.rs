use super::{error, lock_db, AppState};
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{Datelike, Months, NaiveDate};
use rusqlite::{params, Connection};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Debug, Deserialize)]
pub(super) struct CalendarQuery {
    month: String,
}

fn month_range(month: &str) -> Result<(NaiveDate, NaiveDate), String> {
    let start = NaiveDate::parse_from_str(&format!("{month}-01"), "%Y-%m-%d")
        .map_err(|_| "month=YYYY-MM 형식으로 입력해야 합니다.".to_string())?;
    if start.format("%Y-%m").to_string() != month || !(1..=9999).contains(&start.year()) {
        return Err("month=YYYY-MM 형식으로 입력해야 합니다.".into());
    }
    let end = start
        .checked_add_months(Months::new(1))
        .ok_or_else(|| "조회할 월이 지원 범위를 벗어났습니다.".to_string())?;
    Ok((start, end))
}

fn rows<T>(
    db: &Connection,
    sql: &str,
    start: &str,
    end: &str,
    map: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> rusqlite::Result<Vec<T>> {
    let mut statement = db.prepare(sql)?;
    let rows = statement.query_map(params![start, end], map)?.collect();
    rows
}

fn calendar_data(db: &Connection, start: NaiveDate, end: NaiveDate) -> rusqlite::Result<Value> {
    let start = start.format("%Y-%m-%d").to_string();
    let end = end.format("%Y-%m-%d").to_string();
    let holidays = rows(
        db,
        "SELECT holiday_date,name,is_holiday FROM holidays
         WHERE holiday_date>=?1 AND holiday_date<?2 ORDER BY holiday_date,name",
        &start,
        &end,
        |row| {
            Ok(json!({
                "date": row.get::<_, String>(0)?,
                "name": row.get::<_, String>(1)?,
                "is_holiday": row.get::<_, i64>(2)? != 0
            }))
        },
    )?;
    let ledger = rows(
        db,
        "SELECT COALESCE(l.transaction_date,l.date),l.date,l.title,
                CAST(l.income AS TEXT),CAST(l.expense AS TEXT),
                COALESCE(c.name,''),COALESCE(l.memo,'')
         FROM ledger l LEFT JOIN categories c ON c.code=l.category_code
         WHERE COALESCE(l.transaction_date,l.date)>=?1
           AND COALESCE(l.transaction_date,l.date)<?2
         ORDER BY COALESCE(l.transaction_date,l.date),l.id",
        &start,
        &end,
        |row| {
            Ok(json!({
                "date": row.get::<_, String>(0)?,
                "recorded_date": row.get::<_, String>(1)?,
                "title": row.get::<_, String>(2)?,
                "income": row.get::<_, String>(3)?,
                "expense": row.get::<_, String>(4)?,
                "category": row.get::<_, String>(5)?,
                "memo": row.get::<_, String>(6)?
            }))
        },
    )?;
    let accounts = rows(
        db,
        "SELECT COALESCE(e.transaction_date,e.date),e.date,
                COALESCE(a.bank,'')||' '||COALESCE(a.name,''),
                COALESCE(e.title,''),CAST(e.deposit AS TEXT),CAST(e.withdrawal AS TEXT),
                COALESCE(c.name,''),COALESCE(e.memo,'')
         FROM account_entries e LEFT JOIN accounts a ON a.id=e.account_id
         LEFT JOIN categories c ON c.code=e.category_code
         WHERE COALESCE(e.transaction_date,e.date)>=?1
           AND COALESCE(e.transaction_date,e.date)<?2
         ORDER BY COALESCE(e.transaction_date,e.date),e.id",
        &start,
        &end,
        |row| {
            Ok(json!({
                "date": row.get::<_, String>(0)?,
                "recorded_date": row.get::<_, String>(1)?,
                "account": row.get::<_, String>(2)?.trim(),
                "title": row.get::<_, String>(3)?,
                "deposit": row.get::<_, String>(4)?,
                "withdrawal": row.get::<_, String>(5)?,
                "category": row.get::<_, String>(6)?,
                "memo": row.get::<_, String>(7)?
            }))
        },
    )?;
    let card_charges = rows(
        db,
        "SELECT ch.used_date,COALESCE(c.company,'')||' '||COALESCE(c.name,''),
                COALESCE(ch.title,''),CAST(ch.amount AS TEXT),CAST(ch.fee AS TEXT),
                ch.paid,COALESCE(cat.name,''),COALESCE(ch.memo,'')
         FROM card_charges ch LEFT JOIN cards c ON c.id=ch.card_id
         LEFT JOIN categories cat ON cat.code=ch.category_code
         WHERE ch.used_date>=?1 AND ch.used_date<?2
         ORDER BY ch.used_date,ch.id",
        &start,
        &end,
        |row| {
            Ok(json!({
                "date": row.get::<_, String>(0)?,
                "card": row.get::<_, String>(1)?.trim(),
                "title": row.get::<_, String>(2)?,
                "amount": row.get::<_, String>(3)?,
                "fee": row.get::<_, String>(4)?,
                "paid": row.get::<_, i64>(5)? != 0,
                "category": row.get::<_, String>(6)?,
                "memo": row.get::<_, String>(7)?
            }))
        },
    )?;
    let card_payments = rows(
        db,
        "SELECT ch.pay_date,COALESCE(c.company,'')||' '||COALESCE(c.name,''),
                COALESCE(ch.title,''),CAST(ch.amount AS TEXT),CAST(ch.fee AS TEXT),
                ch.paid,COALESCE(cat.name,''),COALESCE(ch.memo,'')
         FROM card_charges ch LEFT JOIN cards c ON c.id=ch.card_id
         LEFT JOIN categories cat ON cat.code=ch.category_code
         WHERE ch.pay_date>=?1 AND ch.pay_date<?2
         ORDER BY ch.pay_date,ch.id",
        &start,
        &end,
        |row| {
            Ok(json!({
                "date": row.get::<_, String>(0)?,
                "card": row.get::<_, String>(1)?.trim(),
                "title": row.get::<_, String>(2)?,
                "amount": row.get::<_, String>(3)?,
                "fee": row.get::<_, String>(4)?,
                "paid": row.get::<_, i64>(5)? != 0,
                "category": row.get::<_, String>(6)?,
                "memo": row.get::<_, String>(7)?
            }))
        },
    )?;
    Ok(json!({
        "month": start[..7].to_string(),
        "holidays": holidays,
        "ledger": ledger,
        "accounts": accounts,
        "card_charges": card_charges,
        "card_payments": card_payments
    }))
}

pub(super) async fn calendar(
    State(state): State<AppState>,
    Query(query): Query<CalendarQuery>,
) -> Response {
    let (start, end) = match month_range(&query.month) {
        Ok(range) => range,
        Err(message) => return error(message, StatusCode::BAD_REQUEST),
    };
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(response) => return response,
    };
    match calendar_data(&db, start, end) {
        Ok(data) => Json(data).into_response(),
        Err(err) => error(
            format!("달력 정보를 불러오지 못했습니다: {err}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_data_includes_holidays_and_month_events() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch(
            "INSERT INTO holidays(holiday_date,name,is_holiday) VALUES('2024-02-10','설날',1);
             INSERT INTO categories(code,name) VALUES('11','식비');
             INSERT INTO ledger(date,transaction_date,title,expense,category_code)
                 VALUES('2024-02-12','2024-02-10','점심',1000,'11');
             INSERT INTO accounts(id,bank,name) VALUES(1,'은행','생활비');
             INSERT INTO account_entries(account_id,date,title,deposit)
                 VALUES(1,'2024-02-10','급여',2000);
             INSERT INTO cards(id,company,name) VALUES(1,'카드사','카드');
             INSERT INTO card_charges(card_id,used_date,title,amount,fee,pay_date)
                 VALUES(1,'2024-02-10','물건',3000,100,'2024-02-20');",
        )
        .unwrap();
        let (start, end) = month_range("2024-02").unwrap();
        let data = calendar_data(&db, start, end).unwrap();
        assert_eq!(data["holidays"][0]["name"], "설날");
        assert_eq!(data["ledger"][0]["date"], "2024-02-10");
        assert_eq!(data["accounts"][0]["title"], "급여");
        assert_eq!(data["card_charges"][0]["title"], "물건");
        assert_eq!(data["card_payments"][0]["date"], "2024-02-20");
        assert!(month_range("2024-13").is_err());
    }
}
