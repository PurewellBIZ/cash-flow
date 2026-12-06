use super::{error, lock_db, AppState};
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{Datelike, Local, Months, NaiveDate};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::HashMap;

pub(super) fn payment_date(value: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .ok()
        .filter(|date| date.year() >= 1 && date.format("%Y-%m-%d").to_string() == value)
}

struct Amounts {
    before: i64,
    months: Vec<i64>,
    after: i64,
    undated: i64,
    invalid_date: i64,
    total: i64,
}

impl Amounts {
    fn new(months: usize) -> Self {
        Self {
            before: 0,
            months: vec![0; months],
            after: 0,
            undated: 0,
            invalid_date: 0,
            total: 0,
        }
    }

    fn json(&self) -> Value {
        json!({
            "before": self.before.to_string(),
            "months": self.months.iter().map(i64::to_string).collect::<Vec<_>>(),
            "after": self.after.to_string(),
            "undated": self.undated.to_string(),
            "invalid_date": self.invalid_date.to_string(),
            "total": self.total.to_string(),
        })
    }
}

fn calculate(
    db: &Connection,
    start: NaiveDate,
    count: u32,
    installments_only: bool,
) -> Result<Value, String> {
    let months = (0..count)
        .map(|offset| {
            start
                .checked_add_months(Months::new(offset))
                .filter(|date| date.year() <= 9999)
                .map(|date| date.format("%Y-%m").to_string())
                .ok_or_else(|| "청구 예정 기간이 지원 범위를 벗어났습니다.".to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let end = start
        .checked_add_months(Months::new(count))
        .filter(|date| date.year() <= 9999)
        .ok_or_else(|| "청구 예정 기간이 지원 범위를 벗어났습니다.".to_string())?;
    let mut cards = Vec::<(i64, String, Amounts)>::new();
    let mut indices = HashMap::new();
    let mut statement = db
        .prepare(
            "SELECT id,COALESCE(company,''),COALESCE(name,'') FROM cards ORDER BY sort_order,id",
        )
        .map_err(|err| err.to_string())?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(|err| err.to_string())?;
    for row in rows {
        let (id, company, name) = row.map_err(|err| err.to_string())?;
        indices.insert(id, cards.len());
        cards.push((
            id,
            format!("{company} {name}").trim().to_owned(),
            Amounts::new(count as usize),
        ));
    }
    let mut totals = Amounts::new(count as usize);
    let mut statement = db.prepare(
        "SELECT card_id,pay_date,amount,fee FROM card_charges WHERE paid=0 AND (?1=0 OR installments>0) ORDER BY card_id,id"
    ).map_err(|err| err.to_string())?;
    let rows = statement
        .query_map(params![installments_only], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })
        .map_err(|err| err.to_string())?;
    for row in rows {
        let (id, date, amount, fee) = row.map_err(|err| err.to_string())?;
        let amount = amount
            .checked_add(fee)
            .ok_or("카드 청구 금액이 정수 범위를 벗어났습니다.")?;
        let index = *indices.entry(id).or_insert_with(|| {
            let index = cards.len();
            cards.push((
                id,
                format!("미등록 카드 ({id})"),
                Amounts::new(count as usize),
            ));
            index
        });
        let parsed = date.as_deref().and_then(payment_date);
        for sums in [&mut cards[index].2, &mut totals] {
            let bucket = match (date.as_deref(), parsed) {
                (None, _) => &mut sums.undated,
                (Some(_), None) => &mut sums.invalid_date,
                (_, Some(date)) if date < start => &mut sums.before,
                (_, Some(date)) if date >= end => &mut sums.after,
                (_, Some(date)) => {
                    let offset = (date.year() - start.year()) * 12 + date.month() as i32
                        - start.month() as i32;
                    &mut sums.months[offset as usize]
                }
            };
            *bucket = bucket
                .checked_add(amount)
                .ok_or("카드 청구 합계가 정수 범위를 벗어났습니다.")?;
            sums.total = sums
                .total
                .checked_add(amount)
                .ok_or("카드 청구 합계가 정수 범위를 벗어났습니다.")?;
        }
    }
    Ok(json!({
        "months": months,
        "cards": cards.into_iter().map(|(id, name, amounts)| json!({
            "id": id.to_string(), "name": name, "amounts": amounts.json()
        })).collect::<Vec<_>>(),
        "total": totals.json()
    }))
}

pub(super) async fn schedule(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let count = match query.get("months").map(String::as_str).unwrap_or("6") {
        "3" => 3,
        "6" => 6,
        "12" => 12,
        _ => {
            return error(
                "조회 기간은 3, 6, 12개월이어야 합니다.",
                StatusCode::BAD_REQUEST,
            )
        }
    };
    let installments_only = match query
        .get("installments_only")
        .map(String::as_str)
        .unwrap_or("false")
    {
        "true" => true,
        "false" => false,
        _ => {
            return error(
                "할부 조회 조건이 올바르지 않습니다.",
                StatusCode::BAD_REQUEST,
            )
        }
    };
    let today = Local::now().date_naive();
    let start = today.with_day(1).expect("current month has a first day");
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(response) => return response,
    };
    match calculate(&db, start, count, installments_only) {
        Ok(result) => Json(result).into_response(),
        Err(err) => error(
            format!("카드 청구 예정표를 계산할 수 없습니다: {err}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db
    }

    #[test]
    fn buckets_reconcile_across_cards_and_installment_filter() {
        let db = database();
        db.execute_batch(
            "INSERT INTO cards(id,company,name,sort_order) VALUES (1,'A','One',1),(2,'B','Two',2);
             INSERT INTO card_charges(card_id,pay_date,amount,fee,installments,paid) VALUES
                 (1,'2025-12-31',10,1,0,0),
                 (1,'2026-01-01',20,2,2,0),
                 (1,'2026-03-31',30,3,2,0),
                 (1,'2026-04-01',40,4,0,0),
                 (1,NULL,50,5,2,0),
                 (1,'2026-02-30',60,6,2,0),
                 (1,'2026-01-02',999,0,2,1),
                 (2,'2026-02-01',9007199254740993,0,0,0),
                 (9,'',7,0,0,0);",
        )
        .unwrap();
        let start = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let result = calculate(&db, start, 3, false).unwrap();
        assert_eq!(result["months"], json!(["2026-01", "2026-02", "2026-03"]));
        assert_eq!(
            result["cards"][0]["amounts"],
            json!({
                "before": "11", "months": ["22", "0", "33"], "after": "44",
                "undated": "55", "invalid_date": "66", "total": "231"
            })
        );
        assert_eq!(result["cards"][2]["name"], "미등록 카드 (9)");
        assert_eq!(result["cards"][2]["amounts"]["invalid_date"], "7");
        assert_eq!(result["total"]["months"][1], "9007199254740993");
        assert_eq!(result["total"]["total"], "9007199254741231");
        let filtered = calculate(&db, start, 3, true).unwrap();
        assert_eq!(filtered["cards"][0]["amounts"]["total"], "176");
        assert_eq!(filtered["total"]["total"], "176");
        assert_eq!(filtered["cards"].as_array().unwrap().len(), 2);
        let next_year = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
        let annual = calculate(&db, next_year, 12, false).unwrap();
        assert_eq!(annual["months"][0], "2026-11");
        assert_eq!(annual["months"][11], "2027-10");
    }

    #[test]
    fn reports_row_and_total_overflow() {
        let db = database();
        db.execute_batch(
            "INSERT INTO cards(id) VALUES (1);
             INSERT INTO card_charges(card_id,pay_date,amount,fee) VALUES
                 (1,'2026-01-01',9223372036854775807,1);",
        )
        .unwrap();
        let start = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        assert!(calculate(&db, start, 6, false)
            .unwrap_err()
            .contains("정수 범위"));
        db.execute_batch(
            "UPDATE card_charges SET fee=0;
             INSERT INTO card_charges(card_id,pay_date,amount,fee) VALUES (1,'2027-01-01',1,0);",
        )
        .unwrap();
        assert!(calculate(&db, start, 6, false)
            .unwrap_err()
            .contains("정수 범위"));
    }
}
