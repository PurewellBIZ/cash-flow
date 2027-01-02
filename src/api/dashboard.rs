use super::{card_schedule::payment_date, error, lock_db, AppState};
use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{Datelike, Local, Months, NaiveDate};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Default)]
struct Bucket {
    count: u64,
    amount: i64,
}

impl Bucket {
    fn add(&mut self, amount: i64) -> Result<(), String> {
        self.count += 1;
        self.amount = add(self.amount, amount)?;
        Ok(())
    }

    fn json(&self) -> Value {
        json!({ "count": self.count, "amount": self.amount.to_string() })
    }
}

struct Card {
    id: i64,
    name: String,
    overdue: Bucket,
    undated: Bucket,
    invalid: Bucket,
    next_date: Option<NaiveDate>,
    next: Bucket,
}

impl Card {
    fn new(id: i64, name: String) -> Self {
        Self {
            id,
            name,
            overdue: Bucket::default(),
            undated: Bucket::default(),
            invalid: Bucket::default(),
            next_date: None,
            next: Bucket::default(),
        }
    }

    fn json(&self) -> Value {
        json!({
            "id": self.id.to_string(),
            "name": self.name,
            "overdue": self.overdue.json(),
            "undated": self.undated.json(),
            "invalid_date": self.invalid.json(),
            "next": self.next_date.map(|date| json!({
                "date": date.format("%Y-%m-%d").to_string(),
                "count": self.next.count,
                "amount": self.next.amount.to_string()
            }))
        })
    }
}

fn add(left: i64, right: i64) -> Result<i64, String> {
    left.checked_add(right)
        .ok_or_else(|| "합계가 저장 가능한 정수 범위를 벗어났습니다.".to_string())
}

fn calculate(db: &Connection, today: NaiveDate) -> Result<Value, String> {
    let settle_day = db
        .query_row(
            "SELECT setting_value FROM settings WHERE setting_key='settle_day'",
            [],
            |row| row.get::<_, String>(0),
        )
        .map_err(|e| e.to_string())?
        .parse::<u32>()
        .ok()
        .filter(|day| (1..=28).contains(day))
        .ok_or("결산일 설정이 올바르지 않습니다.")?;
    let this_start = today
        .with_day(settle_day)
        .ok_or("결산 기간이 올바르지 않습니다.")?;
    let start = if today < this_start {
        this_start.checked_sub_months(Months::new(1))
    } else {
        Some(this_start)
    }
    .ok_or("결산 기간이 지원 범위를 벗어났습니다.")?;
    let end = start
        .checked_add_months(Months::new(1))
        .and_then(|date| date.pred_opt())
        .ok_or("결산 기간이 지원 범위를 벗어났습니다.")?;
    let today_text = today.format("%Y-%m-%d").to_string();
    let start_text = start.format("%Y-%m-%d").to_string();

    let mut balance = 0;
    let mut statement = db
        .prepare("SELECT init_balance FROM accounts WHERE is_active=1")
        .map_err(|e| e.to_string())?;
    for row in statement
        .query_map([], |row| row.get::<_, i64>(0))
        .map_err(|e| e.to_string())?
    {
        balance = add(balance, row.map_err(|e| e.to_string())?)?;
    }
    let mut statement = db.prepare(
        "SELECT e.deposit,e.withdrawal FROM account_entries e JOIN accounts a ON a.id=e.account_id WHERE a.is_active=1 AND e.date<=?1"
    ).map_err(|e| e.to_string())?;
    for row in statement
        .query_map([&today_text], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
        })
        .map_err(|e| e.to_string())?
    {
        let (deposit, withdrawal) = row.map_err(|e| e.to_string())?;
        balance = add(balance, deposit)?;
        balance = balance
            .checked_sub(withdrawal)
            .ok_or("통장 잔액이 정수 범위를 벗어났습니다.")?;
    }
    let mut income = 0;
    let mut expense = 0;
    let mut statement = db
        .prepare("SELECT income,expense FROM ledger WHERE date>=?1 AND date<=?2")
        .map_err(|e| e.to_string())?;
    for row in statement
        .query_map(params![start_text, today_text], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
        })
        .map_err(|e| e.to_string())?
    {
        let (row_income, row_expense) = row.map_err(|e| e.to_string())?;
        income = add(income, row_income)?;
        expense = add(expense, row_expense)?;
    }
    let net = income
        .checked_sub(expense)
        .ok_or("결산 수지차액이 정수 범위를 벗어났습니다.")?;

    let mut cards = Vec::<Card>::new();
    let mut indices = HashMap::new();
    let mut statement = db
        .prepare(
            "SELECT id,COALESCE(company,''),COALESCE(name,'') FROM cards ORDER BY sort_order,id",
        )
        .map_err(|e| e.to_string())?;
    for row in statement
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?
    {
        let (id, company, name) = row.map_err(|e| e.to_string())?;
        indices.insert(id, cards.len());
        cards.push(Card::new(id, format!("{company} {name}").trim().to_owned()));
    }
    let mut unpaid = 0;
    let mut statement = db.prepare("SELECT card_id,pay_date,amount,fee FROM card_charges WHERE paid=0 ORDER BY card_id,pay_date,id").map_err(|e| e.to_string())?;
    for row in statement
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })
        .map_err(|e| e.to_string())?
    {
        let (id, date, amount, fee) = row.map_err(|e| e.to_string())?;
        let amount = add(amount, fee)?;
        unpaid = add(unpaid, amount)?;
        let index = *indices.entry(id).or_insert_with(|| {
            cards.push(Card::new(id, format!("미등록 카드 ({id})")));
            cards.len() - 1
        });
        let card = &mut cards[index];
        match (date.as_deref(), date.as_deref().and_then(payment_date)) {
            (None, _) => card.undated.add(amount)?,
            (Some(_), None) => card.invalid.add(amount)?,
            (_, Some(date)) if date < today => card.overdue.add(amount)?,
            (_, Some(date)) if card.next_date.is_none_or(|next| date < next) => {
                card.next_date = Some(date);
                card.next = Bucket::default();
                card.next.add(amount)?;
            }
            (_, Some(date)) if card.next_date == Some(date) => card.next.add(amount)?,
            _ => {}
        }
    }
    let remainder = balance
        .checked_sub(unpaid)
        .ok_or("차감 결과가 정수 범위를 벗어났습니다.")?;
    let budget_month = &start_text[..7];
    let budgets = super::budgets::load_effective_budgets(db, budget_month)?;
    let mut expense_codes_stmt = db
        .prepare("SELECT code FROM categories WHERE substr(code,1,1)!='0'")
        .map_err(|e| e.to_string())?;
    let expense_codes = expense_codes_stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    let mut budget_total: Option<i64> = None;
    for code in expense_codes {
        if let Some(entry) = budgets.get(&code) {
            budget_total = super::budgets::checked_add_opt(budget_total, Some(entry.amount))?;
        }
    }
    let settlement_budget = match budget_total {
        Some(total) => {
            let remaining = total
                .checked_sub(expense)
                .ok_or("잔여 예산이 저장 가능한 정수 범위를 벗어났습니다.")?;
            Some(json!({
                "month": budget_month,
                "total": total.to_string(),
                "remaining": remaining.to_string(),
            }))
        }
        None => None,
    };
    let recurring = super::recurring::summary(db, &today_text[..7])?;
    Ok(json!({
        "today": today_text,
        "balance": balance.to_string(),
        "unpaid": unpaid.to_string(),
        "remainder": remainder.to_string(),
        "settlement": {
            "start": start_text,
            "end": end.format("%Y-%m-%d").to_string(),
            "income": income.to_string(),
            "expense": expense.to_string(),
            "net": net.to_string()
        },
        "settlement_budget": settlement_budget,
        "recurring": recurring,
        "cards": cards.iter().map(Card::json).collect::<Vec<_>>()
    }))
}

pub(super) async fn dashboard(State(state): State<AppState>) -> Response {
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(response) => return response,
    };
    match calculate(&db, Local::now().date_naive()) {
        Ok(result) => Json(result).into_response(),
        Err(err) => error(
            format!("요약을 계산할 수 없습니다: {err}"),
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
    fn today_summary_excludes_future_and_classifies_card_dates() {
        let db = database();
        db.execute_batch(
            "INSERT INTO accounts(id,init_balance,is_active) VALUES
                    (1,9007199254740993,1),(2,500,NULL),(3,1000,0);
                 INSERT INTO account_entries(account_id,date,deposit,withdrawal) VALUES
                    (1,'2026-01-24',100,20),(1,'2026-01-25',999,0),(2,'2026-01-01',50,0);
                 INSERT INTO ledger(date,title,income,expense) VALUES
                    ('2025-12-24','before',999,0),('2025-12-25','start',100,5),
                    ('2026-01-24','today',20,7),('2026-01-25','future',999,0);
                 INSERT INTO cards(id,company,name) VALUES (1,'A','One'),(2,'B','Two');
                 INSERT INTO card_charges(card_id,pay_date,amount,fee,paid) VALUES
                    (1,'2026-01-23',10,1,0),(1,'2026-01-24',20,2,0),
                    (1,'2026-01-24',30,3,0),(1,'2026-02-01',40,4,0),
                    (1,NULL,50,5,0),(1,'2026-02-30',60,6,0),
                    (1,'2026-01-24',999,0,1),(9,'',7,0,0);",
        )
        .unwrap();
        let result = calculate(&db, NaiveDate::from_ymd_opt(2026, 1, 24).unwrap()).unwrap();
        assert_eq!(result["balance"], "9007199254741073");
        assert_eq!(result["unpaid"], "238");
        assert_eq!(result["remainder"], "9007199254740835");
        assert_eq!(
            result["settlement"],
            json!({
                "start": "2025-12-25", "end": "2026-01-24", "income": "120", "expense": "12", "net": "108"
            })
        );
        assert_eq!(
            result["cards"][0]["next"],
            json!({"date":"2026-01-24","count":2,"amount":"55"})
        );
        assert_eq!(
            result["cards"][0]["overdue"],
            json!({"count":1,"amount":"11"})
        );
        assert_eq!(
            result["cards"][0]["undated"],
            json!({"count":1,"amount":"55"})
        );
        assert_eq!(
            result["cards"][0]["invalid_date"],
            json!({"count":1,"amount":"66"})
        );
        assert_eq!(result["cards"][1]["next"], Value::Null);
        assert_eq!(result["cards"][2]["name"], "미등록 카드 (9)");
        assert_eq!(result["cards"][2]["invalid_date"]["amount"], "7");
        let next_period = calculate(&db, NaiveDate::from_ymd_opt(2026, 1, 25).unwrap()).unwrap();
        assert_eq!(next_period["settlement"]["start"], "2026-01-25");
        assert_eq!(next_period["settlement"]["end"], "2026-02-24");
        assert_eq!(next_period["settlement"]["income"], "999");
        assert_eq!(next_period["balance"], "9007199254742072");

        db.execute_batch(
            "INSERT INTO categories(code,name) VALUES('11','식비');
             INSERT INTO category_budgets(category_code,month,amount) VALUES('11','',100),('11','2025-12',50);",
        )
        .unwrap();
        let with_budget = calculate(&db, NaiveDate::from_ymd_opt(2026, 1, 24).unwrap()).unwrap();
        assert_eq!(
            with_budget["settlement_budget"],
            json!({ "month": "2025-12", "total": "50", "remaining": "38" })
        );
    }

    #[test]
    fn empty_data_and_overflow_are_explicit() {
        let db = database();
        let today = NaiveDate::from_ymd_opt(2026, 2, 1).unwrap();
        let result = calculate(&db, today).unwrap();
        assert_eq!(result["balance"], "0");
        assert_eq!(result["unpaid"], "0");
        assert_eq!(result["settlement"]["net"], "0");
        assert_eq!(result["cards"], json!([]));
        db.execute_batch(
            "INSERT INTO accounts(id,init_balance,is_active) VALUES (1,9223372036854775807,1);
                 INSERT INTO account_entries(account_id,date,deposit) VALUES (1,'2026-02-01',1);",
        )
        .unwrap();
        assert!(calculate(&db, today).unwrap_err().contains("정수 범위"));
        db.execute_batch(
            "DELETE FROM account_entries;
                 UPDATE accounts SET init_balance=0;
                 INSERT INTO card_charges(card_id,amount,fee) VALUES (1,9223372036854775807,1);",
        )
        .unwrap();
        assert!(calculate(&db, today).unwrap_err().contains("정수 범위"));
    }
}
