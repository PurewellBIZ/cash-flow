use super::links;
use super::{error, ledger::deserialize_i64_or_string, lock_db, AppState};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{Datelike, Days, Local, Months, NaiveDate, Weekday};
use rusqlite::{params, Connection, Transaction};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Arc,
};

#[derive(Debug, Deserialize)]
pub(super) struct RuleInput {
    frequency: String,
    anchor_month: String,
    execution_type: String,
    execution_day: Option<u8>,
    execution_week: Option<u8>,
    execution_weekday: Option<u8>,
    #[serde(default = "default_adjustment")]
    business_day_adjustment: String,
    #[serde(default)]
    anchor_date: Option<String>,
    target_type: String,
    target_id: Option<i64>,
    #[serde(default)]
    sync_ledger: bool,
    title: String,
    #[serde(deserialize_with = "deserialize_i64_or_string")]
    amount: i64,
    category_code: String,
    #[serde(default)]
    end_month: Option<String>,
    #[serde(default)]
    memo: Option<String>,
    #[serde(default = "default_active")]
    active: bool,
}

#[derive(Debug, Deserialize)]
struct ApplyItem {
    rule_id: i64,
    occurrence_date: String,
    date: String,
    #[serde(deserialize_with = "deserialize_i64_or_string")]
    amount: i64,
    #[serde(default)]
    memo: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct ApplyInput {
    month: String,
    items: Vec<ApplyItem>,
}

#[derive(Debug, Deserialize)]
pub(super) struct SkipInput {
    month: String,
    items: Vec<OccurrenceInput>,
}

#[derive(Debug, Deserialize)]
struct OccurrenceInput {
    rule_id: i64,
    occurrence_date: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct MonthQuery {
    month: Option<String>,
}

#[derive(Debug)]
struct RuleView {
    id: i64,
    frequency: String,
    anchor_month: String,
    execution_type: String,
    execution_day: Option<u8>,
    execution_week: Option<u8>,
    execution_weekday: Option<u8>,
    business_day_adjustment: String,
    anchor_date: Option<String>,
    target_type: String,
    target_id: Option<i64>,
    sync_ledger: bool,
    title: String,
    amount: i64,
    category_code: String,
    category_name: Option<String>,
    end_month: Option<String>,
    memo: String,
    active: bool,
    sort_order: i64,
    account_bank: Option<String>,
    account_name: Option<String>,
    account_active: Option<i64>,
    card_company: Option<String>,
    card_name: Option<String>,
    card_pay_day: Option<String>,
    runs: HashMap<String, RunView>,
    holidays: Arc<HashSet<NaiveDate>>,
    latest_applied_month: Option<String>,
    run_count: i64,
}

#[derive(Debug)]
struct RunView {
    status: String,
    recorded_at: String,
    applied_at: Option<String>,
    applied_date: Option<String>,
    applied_amount: Option<i64>,
    applied_memo: Option<String>,
    ledger_id: Option<i64>,
    account_entry_id: Option<i64>,
    card_charge_id: Option<i64>,
}

impl RuleView {
    fn warning(&self) -> Option<String> {
        if self.category_name.is_none() {
            return Some("계정과목이 삭제됐습니다.".into());
        }
        match self.target_type.as_str() {
            "account" if self.account_name.is_none() => Some("통장이 삭제됐습니다.".into()),
            "account" if self.account_active == Some(0) => Some("사용하지 않는 통장입니다.".into()),
            "card" if self.card_name.is_none() => Some("카드가 삭제됐습니다.".into()),
            "card" if self.category_code.starts_with('0') => {
                Some("카드 거래에는 지출 계정과목을 선택해야 합니다.".into())
            }
            "card" if parse_pay_day(self.card_pay_day.as_deref().unwrap_or("")).is_none() => {
                Some("카드 결제일을 1~31일로 설정해야 합니다.".into())
            }
            _ => None,
        }
    }

    fn json(&self, month: &str) -> Result<Value, String> {
        let warning = self.warning();
        let occurrences = visible_occurrences(self, month, &self.holidays)?
            .into_iter()
            .map(|(date, scheduled_date)| {
                let occurrence_date = date.format("%Y-%m-%d").to_string();
                let run = self.runs.get(&occurrence_date);
                let status = run.map_or_else(
                    || if self.active { "pending" } else { "inactive" },
                    |run| run.status.as_str(),
                );
                json!({
                    "occurrence_date": occurrence_date,
                    "scheduled_date": scheduled_date.format("%Y-%m-%d").to_string(),
                    "status": status,
                    "warning": warning,
                    "recorded_at": run.map(|run| run.recorded_at.as_str()),
                    "applied_at": run.and_then(|run| run.applied_at.as_deref()),
                    "applied_date": run.and_then(|run| run.applied_date.as_deref()),
                    "applied_amount": run.and_then(|run| run.applied_amount).map(|amount| amount.to_string()),
                    "applied_memo": run.and_then(|run| run.applied_memo.as_deref()),
                    "ledger_id": run.and_then(|run| run.ledger_id),
                    "account_entry_id": run.and_then(|run| run.account_entry_id),
                    "card_charge_id": run.and_then(|run| run.card_charge_id),
                })
            })
            .collect::<Vec<_>>();
        let target_name = match self.target_type.as_str() {
            "ledger" => "가계부".to_string(),
            "account" => format!(
                "{} {}",
                self.account_bank.as_deref().unwrap_or(""),
                self.account_name.as_deref().unwrap_or("통장")
            )
            .trim()
            .to_string(),
            "card" => format!(
                "{} {}",
                self.card_company.as_deref().unwrap_or(""),
                self.card_name.as_deref().unwrap_or("카드")
            )
            .trim()
            .to_string(),
            _ => String::new(),
        };
        Ok(json!({
            "id": self.id,
            "frequency": self.frequency,
            "anchor_month": self.anchor_month,
            "execution_type": self.execution_type,
            "execution_day": self.execution_day,
            "execution_week": self.execution_week,
            "execution_weekday": self.execution_weekday,
            "business_day_adjustment": self.business_day_adjustment,
            "anchor_date": self.anchor_date,
            "target_type": self.target_type,
            "target_id": self.target_id,
            "target_name": target_name,
            "sync_ledger": self.sync_ledger,
            "title": self.title,
            "amount": self.amount.to_string(),
            "category_code": self.category_code,
            "category_name": self.category_name,
            "end_month": self.end_month,
            "memo": self.memo,
            "active": self.active,
            "sort_order": self.sort_order,
            "warning": warning,
            "occurrences": occurrences,
            "latest_applied_month": self.latest_applied_month,
            "has_history": self.run_count > 0,
        }))
    }
}

fn default_active() -> bool {
    true
}

fn default_adjustment() -> String {
    "none".into()
}

fn bad_request(message: impl Into<String>) -> (StatusCode, String) {
    (StatusCode::BAD_REQUEST, message.into())
}

fn parse_month(value: &str) -> Result<NaiveDate, String> {
    let date = NaiveDate::parse_from_str(&format!("{value}-01"), "%Y-%m-%d")
        .map_err(|_| "월을 YYYY-MM 형식으로 입력해야 합니다.".to_string())?;
    if date.year() < 1 || date.year() > 9999 || date.format("%Y-%m").to_string() != value {
        return Err("월을 YYYY-MM 형식으로 입력해야 합니다.".into());
    }
    Ok(date)
}

fn interval(frequency: &str) -> Option<u32> {
    match frequency {
        "weekly" | "biweekly" => None,
        "monthly" => Some(1),
        "bimonthly" => Some(2),
        "quarterly" => Some(3),
        "yearly" => Some(12),
        _ => None,
    }
}

fn month_index(date: NaiveDate) -> i32 {
    date.year() * 12 + date.month0() as i32
}

fn is_scheduled(rule: &RuleView, month: &str) -> bool {
    let Ok(target) = parse_month(month) else {
        return false;
    };
    let Ok(anchor) = parse_month(&rule.anchor_month) else {
        return false;
    };
    if target < anchor
        || rule
            .end_month
            .as_deref()
            .is_some_and(|end| parse_month(end).is_ok_and(|end| target > end))
    {
        return false;
    }
    if matches!(rule.frequency.as_str(), "weekly" | "biweekly") {
        target >= anchor
            && !rule
                .end_month
                .as_deref()
                .is_some_and(|end| parse_month(end).is_ok_and(|end| target > end))
    } else {
        interval(&rule.frequency)
            .is_some_and(|months| (month_index(target) - month_index(anchor)) % months as i32 == 0)
    }
}

fn recurring_date(month: &str, day: u8) -> Option<NaiveDate> {
    let start = parse_month(month).ok()?;
    (1..=31)
        .rev()
        .find_map(|day| NaiveDate::from_ymd_opt(start.year(), start.month(), day))
        .and_then(|last| start.with_day(u32::from(day).min(last.day())))
}

fn weekday_date(month: &str, ordinal: u8, weekday: u8) -> Option<NaiveDate> {
    let start = parse_month(month).ok()?;
    let last = recurring_date(month, 31)?;
    if ordinal == 5 {
        (1..=last.day())
            .rev()
            .filter_map(|day| start.with_day(day))
            .find(|date| date.weekday().number_from_monday() == u32::from(weekday))
    } else {
        let first = (1..=7)
            .filter_map(|day| start.with_day(day))
            .find(|date| date.weekday().number_from_monday() == u32::from(weekday))?;
        first
            .checked_add_days(Days::new(u64::from(ordinal - 1) * 7))
            .filter(|date| date <= &last)
    }
}

fn occurrence_dates(rule: &RuleView, month: &str) -> Vec<NaiveDate> {
    if !is_scheduled(rule, month) {
        return Vec::new();
    }
    if rule.frequency == "weekly" || rule.frequency == "biweekly" {
        let Some(start) = parse_month(month).ok() else {
            return Vec::new();
        };
        let last = recurring_date(month, 31).unwrap_or(start);
        let Some(weekday) = rule.execution_weekday else {
            return Vec::new();
        };
        let anchor_date = rule
            .anchor_date
            .as_deref()
            .and_then(|value| NaiveDate::parse_from_str(value, "%Y-%m-%d").ok());
        return (1..=last.day())
            .filter_map(|day| start.with_day(day))
            .filter(|date| date.weekday().number_from_monday() == u32::from(weekday))
            .filter(|date| {
                rule.frequency == "weekly"
                    || anchor_date.is_some_and(|anchor| {
                        let days = date.signed_duration_since(anchor).num_days();
                        days >= 0 && days % 14 == 0
                    })
            })
            .collect();
    }
    let date = if rule.execution_type == "day" {
        rule.execution_day
            .and_then(|day| recurring_date(month, day))
    } else {
        rule.execution_week
            .zip(rule.execution_weekday)
            .and_then(|(week, weekday)| weekday_date(month, week, weekday))
    };
    date.into_iter().collect()
}

fn is_non_business_day(date: NaiveDate, holidays: &HashSet<NaiveDate>) -> bool {
    matches!(date.weekday(), Weekday::Sat | Weekday::Sun) || holidays.contains(&date)
}

fn adjusted_date(
    mut date: NaiveDate,
    adjustment: &str,
    holidays: &HashSet<NaiveDate>,
) -> Result<NaiveDate, String> {
    if adjustment == "none" {
        return Ok(date);
    }
    while is_non_business_day(date, holidays) {
        date = match adjustment {
            "previous" => date.pred_opt(),
            "next" => date.succ_opt(),
            _ => return Err("영업일 조정 방식이 올바르지 않습니다.".into()),
        }
        .filter(|date| (1..=9999).contains(&date.year()))
        .ok_or("영업일 조정 날짜가 지원 범위를 벗어났습니다.")?;
    }
    Ok(date)
}

fn source_bounds(
    start: NaiveDate,
    end: NaiveDate,
    adjustment: &str,
    holidays: &HashSet<NaiveDate>,
) -> Result<(NaiveDate, NaiveDate), String> {
    let mut source_start = start;
    let mut source_end = end;
    match adjustment {
        "previous" => {
            let mut date = end.succ_opt();
            while let Some(next) = date.filter(|date| {
                (1..=9999).contains(&date.year()) && is_non_business_day(*date, holidays)
            }) {
                source_end = next;
                date = source_end.succ_opt();
            }
        }
        "next" => {
            let mut date = start.pred_opt();
            while let Some(previous) = date.filter(|date| {
                (1..=9999).contains(&date.year()) && is_non_business_day(*date, holidays)
            }) {
                source_start = previous;
                date = source_start.pred_opt();
            }
        }
        "none" => {}
        _ => return Err("영업일 조정 방식이 올바르지 않습니다.".into()),
    }
    Ok((source_start, source_end))
}

fn visible_occurrences(
    rule: &RuleView,
    month: &str,
    holidays: &HashSet<NaiveDate>,
) -> Result<Vec<(NaiveDate, NaiveDate)>, String> {
    let start = parse_month(month)?;
    let month_end =
        recurring_date(month, 31).ok_or("고정 거래 조회 날짜가 지원 범위를 벗어났습니다.")?;
    let (source_start, source_end) =
        source_bounds(start, month_end, &rule.business_day_adjustment, holidays)?;
    let mut dates = BTreeSet::new();
    let mut candidate = source_start.with_day(1).unwrap_or(start);
    let last_candidate = source_end.with_day(1).unwrap_or(month_end);
    while candidate <= last_candidate {
        dates.extend(occurrence_dates(
            rule,
            &candidate.format("%Y-%m").to_string(),
        ));
        let Some(next) = candidate.checked_add_months(Months::new(1)) else {
            break;
        };
        candidate = next;
    }
    for value in rule.runs.keys() {
        let date = NaiveDate::parse_from_str(value, "%Y-%m-%d")
            .map_err(|_| format!("고정 거래 이력의 날짜가 올바르지 않습니다: {value}"))?;
        dates.insert(date);
    }
    let mut result = Vec::new();
    for date in dates {
        let key = date.format("%Y-%m-%d").to_string();
        let displayed = match rule
            .runs
            .get(&key)
            .and_then(|run| run.applied_date.as_deref())
        {
            Some(value) => NaiveDate::parse_from_str(value, "%Y-%m-%d")
                .map_err(|_| format!("고정 거래 반영 날짜가 올바르지 않습니다: {value}"))?,
            None => adjusted_date(date, &rule.business_day_adjustment, holidays)?,
        };
        if displayed.year() == start.year() && displayed.month() == start.month() {
            result.push((date, displayed));
        }
    }
    Ok(result)
}

fn parse_pay_day(value: &str) -> Option<u32> {
    let day = value
        .trim()
        .trim_end_matches('일')
        .trim()
        .parse::<u32>()
        .ok()?;
    (1..=31).contains(&day).then_some(day)
}

fn next_pay_date(used_date: NaiveDate, pay_day: u32) -> Option<NaiveDate> {
    let current_start = used_date.with_day(1)?;
    let current_next = current_start.checked_add_months(Months::new(1))?;
    let current_last = current_next.pred_opt()?;
    let current = current_start.with_day(pay_day.min(current_last.day()))?;
    if current >= used_date {
        return Some(current);
    }
    let next_start = current_next;
    let next_next = next_start.checked_add_months(Months::new(1))?;
    let next_last = next_next.pred_opt()?;
    let result = next_start.with_day(pay_day.min(next_last.day()))?;
    (result.year() <= 9999).then_some(result)
}

fn load_rules(db: &Connection, month: &str) -> Result<Vec<RuleView>, String> {
    let mut holiday_statement = db
        .prepare("SELECT DISTINCT holiday_date FROM holidays WHERE is_holiday=1")
        .map_err(|err| format!("달력 휴일을 읽지 못했습니다: {err}"))?;
    let holiday_rows = holiday_statement
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|err| format!("달력 휴일을 읽지 못했습니다: {err}"))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|err| format!("달력 휴일을 읽지 못했습니다: {err}"))?;
    let holidays = holiday_rows
        .into_iter()
        .map(|value| {
            NaiveDate::parse_from_str(&value, "%Y-%m-%d")
                .map_err(|err| format!("달력 휴일 날짜가 올바르지 않습니다: {value} ({err})"))
        })
        .collect::<Result<HashSet<_>, _>>()?;
    let holidays = Arc::new(holidays);
    let mut statement = db
        .prepare(
            "SELECT r.id,r.frequency,r.anchor_month,r.execution_type,r.execution_day,
                r.execution_week,r.execution_weekday,r.anchor_date,r.target_type,r.target_id,
                r.sync_ledger,r.title,r.amount,r.category_code,c.name,r.end_month,r.memo,
                r.active,r.sort_order,a.bank,a.name,a.is_active,card.company,card.name,card.pay_day,
                (SELECT MAX(substr(COALESCE(applied_date,occurrence_date),1,7)) FROM recurring_runs history
                 WHERE history.rule_id=r.id AND history.status='applied'),
                (SELECT COUNT(*) FROM recurring_runs history WHERE history.rule_id=r.id),
                r.business_day_adjustment
         FROM recurring_rules r
         LEFT JOIN categories c ON c.code=r.category_code
         LEFT JOIN accounts a ON r.target_type='account' AND a.id=r.target_id
         LEFT JOIN cards card ON r.target_type='card' AND card.id=r.target_id
         ORDER BY r.sort_order,r.id",
        )
        .map_err(|err| err.to_string())?;
    let rows = statement
        .query_map([], |row| {
            Ok(RuleView {
                id: row.get(0)?,
                frequency: row.get(1)?,
                anchor_month: row.get(2)?,
                execution_type: row.get(3)?,
                execution_day: row.get(4)?,
                execution_week: row.get(5)?,
                execution_weekday: row.get(6)?,
                business_day_adjustment: row.get(27)?,
                anchor_date: row.get(7)?,
                target_type: row.get(8)?,
                target_id: row.get(9)?,
                sync_ledger: row.get::<_, i64>(10)? != 0,
                title: row.get(11)?,
                amount: row.get(12)?,
                category_code: row.get(13)?,
                category_name: row.get(14)?,
                end_month: row.get(15)?,
                memo: row.get::<_, Option<String>>(16)?.unwrap_or_default(),
                active: row.get::<_, i64>(17)? != 0,
                sort_order: row.get(18)?,
                account_bank: row.get(19)?,
                account_name: row.get(20)?,
                account_active: row.get(21)?,
                card_company: row.get(22)?,
                card_name: row.get(23)?,
                card_pay_day: row.get(24)?,
                runs: HashMap::new(),
                holidays: Arc::clone(&holidays),
                latest_applied_month: row.get(25)?,
                run_count: row.get(26)?,
            })
        })
        .map_err(|err| err.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|err| err.to_string())?;
    let mut rules = rows;
    let mut run_statement = db
        .prepare(
            "SELECT rule_id,occurrence_date,status,recorded_at,applied_at,applied_date,
                    applied_amount,applied_memo,ledger_id,account_entry_id,card_charge_id
             FROM recurring_runs
             WHERE substr(occurrence_date,1,7) BETWEEN ?1 AND ?2
                OR substr(COALESCE(applied_date,occurrence_date),1,7)=?3",
        )
        .map_err(|err| err.to_string())?;
    let start = parse_month(month)?;
    let month_end =
        recurring_date(month, 31).ok_or("고정 거래 조회 날짜가 지원 범위를 벗어났습니다.")?;
    let (previous_start, previous_end) = source_bounds(start, month_end, "previous", &holidays)?;
    let (next_start, next_end) = source_bounds(start, month_end, "next", &holidays)?;
    let before = previous_start.min(next_start).format("%Y-%m").to_string();
    let after = previous_end.max(next_end).format("%Y-%m").to_string();
    let runs = run_statement
        .query_map(params![before, after, month], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                RunView {
                    status: row.get(2)?,
                    recorded_at: row.get(3)?,
                    applied_at: row.get(4)?,
                    applied_date: row.get(5)?,
                    applied_amount: row.get(6)?,
                    applied_memo: row.get(7)?,
                    ledger_id: row.get(8)?,
                    account_entry_id: row.get(9)?,
                    card_charge_id: row.get(10)?,
                },
            ))
        })
        .map_err(|err| err.to_string())?;
    let by_id = rules
        .iter_mut()
        .enumerate()
        .map(|(index, rule)| (rule.id, index))
        .collect::<HashMap<_, _>>();
    for run in runs {
        let (rule_id, date, run) = run.map_err(|err| err.to_string())?;
        if let Some(index) = by_id.get(&rule_id) {
            rules[*index].runs.insert(date, run);
        }
    }
    Ok(rules)
}

fn choices(db: &Connection) -> Result<Value, String> {
    let read = |sql: &str, map: fn(&rusqlite::Row<'_>) -> rusqlite::Result<Value>| {
        let mut statement = db.prepare(sql)?;
        let rows = statement
            .query_map([], map)?
            .collect::<rusqlite::Result<Vec<_>>>();
        rows
    };
    let accounts = read(
        "SELECT id,COALESCE(bank,''),COALESCE(name,''),is_active FROM accounts ORDER BY sort_order,id",
        |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "bank": row.get::<_, String>(1)?,
                "name": row.get::<_, String>(2)?,
                "is_active": row.get::<_, Option<i64>>(3)?
            }))
        },
    )
    .map_err(|err| err.to_string())?;
    let cards = read(
        "SELECT id,COALESCE(company,''),COALESCE(name,''),COALESCE(pay_day,'')
         FROM cards ORDER BY sort_order,id",
        |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "company": row.get::<_, String>(1)?,
                "name": row.get::<_, String>(2)?,
                "pay_day": row.get::<_, String>(3)?
            }))
        },
    )
    .map_err(|err| err.to_string())?;
    let categories = read(
        "SELECT c.code,c.name,COALESCE(g.name,'')
         FROM categories c LEFT JOIN category_groups g ON g.code=substr(c.code,1,1)
         ORDER BY c.code",
        |row| {
            Ok(json!({
                "code": row.get::<_, String>(0)?,
                "name": row.get::<_, String>(1)?,
                "group": row.get::<_, String>(2)?
            }))
        },
    )
    .map_err(|err| err.to_string())?;
    let items = read("SELECT title FROM item_templates ORDER BY title", |row| {
        Ok(json!({ "title": row.get::<_, String>(0)? }))
    })
    .map_err(|err| err.to_string())?;
    Ok(json!({ "accounts": accounts, "cards": cards, "categories": categories, "items": items }))
}

fn validate_input(
    db: &Connection,
    mut input: RuleInput,
    existing_id: Option<i64>,
) -> Result<RuleInput, String> {
    if !matches!(
        input.business_day_adjustment.as_str(),
        "none" | "previous" | "next"
    ) {
        return Err("영업일 조정 방식을 선택해야 합니다.".into());
    }
    if interval(&input.frequency).is_none()
        && !matches!(input.frequency.as_str(), "weekly" | "biweekly")
    {
        return Err("반복 주기를 선택해야 합니다.".into());
    }
    let anchor = parse_month(&input.anchor_month)?;
    if matches!(input.frequency.as_str(), "weekly" | "biweekly") {
        if input.execution_type != "weekday"
            || input
                .execution_weekday
                .is_none_or(|day| !(1..=7).contains(&day))
            || input.execution_day.is_some()
            || input.execution_week.is_some()
        {
            return Err("주간 반복의 요일을 확인해야 합니다.".into());
        }
        if input.frequency == "biweekly" {
            let value = input.anchor_date.as_deref().unwrap_or("");
            let date = NaiveDate::parse_from_str(value, "%Y-%m-%d")
                .ok()
                .filter(|date| date.format("%Y-%m-%d").to_string() == value)
                .ok_or_else(|| "격주 기준일을 YYYY-MM-DD 형식으로 입력해야 합니다.".to_string())?;
            if date.weekday().number_from_monday() != u32::from(input.execution_weekday.unwrap()) {
                return Err("격주 기준일과 요일이 일치해야 합니다.".into());
            }
        } else if input.anchor_date.is_some() {
            return Err("매주 반복에는 격주 기준일을 입력할 수 없습니다.".into());
        }
    } else if input.execution_type == "day" {
        if input
            .execution_day
            .is_none_or(|day| !(1..=31).contains(&day))
            || input.execution_week.is_some()
            || input.execution_weekday.is_some()
            || input.anchor_date.is_some()
        {
            return Err("실행일은 1~31일로 입력해야 합니다.".into());
        }
    } else if input.execution_type == "weekday" {
        if input.execution_day.is_some()
            || input
                .execution_week
                .is_none_or(|week| !(1..=5).contains(&week))
            || input
                .execution_weekday
                .is_none_or(|day| !(1..=7).contains(&day))
            || input.anchor_date.is_some()
        {
            return Err("주차와 요일을 확인해야 합니다.".into());
        }
    } else {
        return Err("실행 기준을 선택해야 합니다.".into());
    }
    if input.title.trim().is_empty() || input.title.chars().count() > 100 {
        return Err("품목은 1~100자로 입력해야 합니다.".into());
    }
    if input.amount < 0 {
        return Err("금액은 0 이상의 정수로 입력해야 합니다.".into());
    }
    let end_month = input.end_month.as_deref().unwrap_or("").trim();
    if !end_month.is_empty() {
        let end = parse_month(end_month)?;
        if end < anchor {
            return Err("종료월은 시작월 이후로 입력해야 합니다.".into());
        }
        input.end_month = Some(end_month.to_owned());
    } else {
        input.end_month = None;
    }
    input.title = input.title.trim().to_owned();
    input.category_code = input.category_code.trim().to_owned();
    if input.category_code.is_empty() {
        return Err("계정과목을 선택해야 합니다.".into());
    }
    input.memo = input
        .memo
        .map(|memo| memo.trim().to_owned())
        .filter(|memo| !memo.is_empty());
    if input
        .memo
        .as_ref()
        .is_some_and(|memo| memo.chars().count() > 5000)
    {
        return Err("메모는 5000자 이하로 입력해야 합니다.".into());
    }
    input.anchor_date = input
        .anchor_date
        .map(|date| date.trim().to_owned())
        .filter(|date| !date.is_empty());
    match input.target_type.as_str() {
        "ledger" if input.target_id.is_none() && !input.sync_ledger => {}
        "account" if input.target_id.is_some_and(|id| id > 0) => {}
        "card" if input.target_id.is_some_and(|id| id > 0) && !input.sync_ledger => {}
        "ledger" | "account" | "card" => return Err("반복 거래 대상을 확인해야 합니다.".into()),
        _ => return Err("반복 거래 대상을 선택해야 합니다.".into()),
    }
    let category_exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM categories WHERE code=?1)",
            [&input.category_code],
            |row| row.get(0),
        )
        .map_err(|err| err.to_string())?;
    let retained_broken_rule = if let Some(id) = existing_id.filter(|_| !input.active) {
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM recurring_rules
             WHERE id=?1 AND target_type=?2 AND target_id IS ?3 AND category_code=?4)",
            params![id, input.target_type, input.target_id, input.category_code],
            |row| row.get::<_, bool>(0),
        )
        .map_err(|err| err.to_string())?
    } else {
        false
    };
    if !category_exists && !retained_broken_rule {
        return Err("선택한 계정과목을 찾을 수 없습니다.".into());
    }
    if input.target_type == "card" && input.category_code.starts_with('0') {
        return Err("카드 거래에는 지출 계정과목을 선택해야 합니다.".into());
    }
    if let Some(target_id) = input.target_id {
        let table = if input.target_type == "account" {
            "accounts"
        } else {
            "cards"
        };
        let exists: bool = db
            .query_row(
                &format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id=?1)"),
                [target_id],
                |row| row.get(0),
            )
            .map_err(|err| err.to_string())?;
        if !exists && !retained_broken_rule {
            return Err(if input.target_type == "account" {
                "선택한 통장을 찾을 수 없습니다.".into()
            } else {
                "선택한 카드를 찾을 수 없습니다.".into()
            });
        }
    }
    Ok(input)
}

pub(super) async fn list(
    State(state): State<AppState>,
    Query(query): Query<MonthQuery>,
) -> Response {
    let month = query
        .month
        .unwrap_or_else(|| Local::now().format("%Y-%m").to_string());
    if let Err(message) = parse_month(&month) {
        return error(message, StatusCode::BAD_REQUEST);
    }
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(response) => return response,
    };
    let rules = match load_rules(&db, &month) {
        Ok(rules) => rules,
        Err(err) => return error(err, StatusCode::INTERNAL_SERVER_ERROR),
    };
    let choices = match choices(&db) {
        Ok(choices) => choices,
        Err(err) => return error(err, StatusCode::INTERNAL_SERVER_ERROR),
    };
    let rules = match rules
        .iter()
        .map(|rule| rule.json(&month))
        .collect::<Result<Vec<_>, _>>()
    {
        Ok(rules) => rules,
        Err(message) => return error(message, StatusCode::INTERNAL_SERVER_ERROR),
    };
    Json(json!({
        "month": month,
        "rules": rules,
        "choices": choices
    }))
    .into_response()
}

pub(super) fn summary(db: &Connection, month: &str) -> Result<Value, String> {
    let rules = load_rules(db, month)?;
    let mut count = 0u64;
    let mut income = 0i64;
    let mut expense = 0i64;
    for rule in rules {
        if rule.warning().is_some() || !rule.active {
            continue;
        }
        for (date, _) in visible_occurrences(&rule, month, &rule.holidays)? {
            if rule.runs.contains_key(&date.format("%Y-%m-%d").to_string()) {
                continue;
            }
            count += 1;
            let total = if rule.category_code.starts_with('0') {
                &mut income
            } else {
                &mut expense
            };
            *total = total
                .checked_add(rule.amount)
                .ok_or_else(|| "고정 거래 합계가 정수 범위를 벗어났습니다.".to_string())?;
        }
    }
    Ok(json!({
        "count": count,
        "income": income.to_string(),
        "expense": expense.to_string()
    }))
}

pub(super) async fn create(
    State(state): State<AppState>,
    Json(input): Json<RuleInput>,
) -> Response {
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(response) => return response,
    };
    let input = match validate_input(&db, input, None) {
        Ok(input) => input,
        Err(message) => return error(message, StatusCode::BAD_REQUEST),
    };
    match db.execute(
        "INSERT INTO recurring_rules(frequency,anchor_month,execution_type,execution_day,
             execution_week,execution_weekday,anchor_date,target_type,target_id,
             sync_ledger,title,amount,category_code,end_month,memo,active,business_day_adjustment,sort_order)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,
             COALESCE((SELECT MAX(sort_order)+1 FROM recurring_rules),0))",
        params![
            input.frequency,
            input.anchor_month,
            input.execution_type,
            input.execution_day,
            input.execution_week,
            input.execution_weekday,
            input.anchor_date,
            input.target_type,
            input.target_id,
            input.sync_ledger as i64,
            input.title,
            input.amount,
            input.category_code,
            input.end_month,
            input.memo,
            input.active as i64,
            input.business_day_adjustment
        ],
    ) {
        Ok(_) => Json(json!({ "id": db.last_insert_rowid() })).into_response(),
        Err(err) => error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub(super) async fn update(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<RuleInput>,
) -> Response {
    if id <= 0 {
        return error(
            "고정 거래 번호가 올바르지 않습니다.",
            StatusCode::BAD_REQUEST,
        );
    }
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(response) => return response,
    };
    let input = match validate_input(&db, input, Some(id)) {
        Ok(input) => input,
        Err(message) => return error(message, StatusCode::BAD_REQUEST),
    };
    match db.execute(
        "UPDATE recurring_rules SET frequency=?1,anchor_month=?2,execution_type=?3,
             execution_day=?4,execution_week=?5,execution_weekday=?6,anchor_date=?7,
             target_type=?8,target_id=?9,sync_ledger=?10,title=?11,amount=?12,category_code=?13,
             end_month=?14,memo=?15,active=?16,business_day_adjustment=?17 WHERE id=?18",
        params![
            input.frequency,
            input.anchor_month,
            input.execution_type,
            input.execution_day,
            input.execution_week,
            input.execution_weekday,
            input.anchor_date,
            input.target_type,
            input.target_id,
            input.sync_ledger as i64,
            input.title,
            input.amount,
            input.category_code,
            input.end_month,
            input.memo,
            input.active as i64,
            input.business_day_adjustment,
            id
        ],
    ) {
        Ok(1) => Json(json!({ "ok": true })).into_response(),
        Ok(_) => error("고정 거래 규칙을 찾을 수 없습니다.", StatusCode::NOT_FOUND),
        Err(err) => error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub(super) async fn delete(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    if id <= 0 {
        return error(
            "고정 거래 번호가 올바르지 않습니다.",
            StatusCode::BAD_REQUEST,
        );
    }
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(response) => return response,
    };
    let has_history: bool = match db.query_row(
        "SELECT EXISTS(SELECT 1 FROM recurring_runs WHERE rule_id=?1)",
        [id],
        |row| row.get(0),
    ) {
        Ok(value) => value,
        Err(err) => return error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    if has_history {
        return error(
            "반영 이력이 있는 규칙은 삭제할 수 없습니다. 활성 여부를 꺼야 합니다.",
            StatusCode::CONFLICT,
        );
    }
    match db.execute("DELETE FROM recurring_rules WHERE id=?1", [id]) {
        Ok(1) => Json(json!({ "ok": true })).into_response(),
        Ok(_) => error("고정 거래 규칙을 찾을 수 없습니다.", StatusCode::NOT_FOUND),
        Err(err) => error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

fn checked_occurrences(items: &[OccurrenceInput]) -> Result<(), String> {
    let mut unique = HashSet::with_capacity(items.len());
    if items.is_empty()
        || items.iter().any(|item| {
            item.rule_id <= 0 || !unique.insert((item.rule_id, item.occurrence_date.as_str()))
        })
    {
        return Err("하나 이상의 고유한 고정 거래 회차를 선택해야 합니다.".into());
    }
    Ok(())
}

fn pending_occurrence<'a>(
    rules: &'a [RuleView],
    id: i64,
    occurrence_date: &str,
    month: &str,
) -> Result<&'a RuleView, (StatusCode, String)> {
    let rule = rules
        .iter()
        .find(|rule| rule.id == id)
        .ok_or_else(|| bad_request("고정 거래 규칙을 찾을 수 없습니다."))?;
    let occurrences = visible_occurrences(rule, month, &rule.holidays)
        .map_err(|message| (StatusCode::INTERNAL_SERVER_ERROR, message))?;
    let valid_occurrence = occurrence_date.len() == 10
        && NaiveDate::parse_from_str(occurrence_date, "%Y-%m-%d")
            .ok()
            .filter(|date| date.format("%Y-%m-%d").to_string() == occurrence_date)
            .is_some_and(|date| {
                occurrences
                    .iter()
                    .any(|(occurrence, _)| *occurrence == date)
            });
    if !valid_occurrence
        || !rule.active
        || rule.runs.contains_key(occurrence_date)
        || rule.warning().is_some()
    {
        return Err((
            StatusCode::CONFLICT,
            format!("{} 항목의 해당 회차를 반영할 수 없습니다.", rule.title),
        ));
    }
    Ok(rule)
}

fn apply_selected(
    tx: &Transaction<'_>,
    month: &str,
    items: &[ApplyItem],
) -> Result<Vec<Value>, (StatusCode, String)> {
    let rules = load_rules(tx, month).map_err(|err| (StatusCode::INTERNAL_SERVER_ERROR, err))?;
    let occurrences = items
        .iter()
        .map(|item| OccurrenceInput {
            rule_id: item.rule_id,
            occurrence_date: item.occurrence_date.clone(),
        })
        .collect::<Vec<_>>();
    checked_occurrences(&occurrences).map_err(bad_request)?;
    for item in items {
        let rule = pending_occurrence(&rules, item.rule_id, &item.occurrence_date, month)?;
        if item.amount < 0
            || item.occurrence_date.len() != 10
            || NaiveDate::parse_from_str(&item.occurrence_date, "%Y-%m-%d")
                .ok()
                .filter(|date| date.format("%Y-%m-%d").to_string() == item.occurrence_date)
                .is_none()
            || item.date.len() != 10
            || NaiveDate::parse_from_str(&item.date, "%Y-%m-%d")
                .ok()
                .filter(|date| date.format("%Y-%m-%d").to_string() == item.date)
                .is_none_or(|date| date.format("%Y-%m").to_string() != month)
            || item
                .memo
                .as_ref()
                .is_some_and(|memo| memo.chars().count() > 5000)
        {
            return Err(bad_request(format!(
                "{} 항목의 날짜·금액·메모를 확인해야 합니다.",
                rule.title
            )));
        }
    }

    let mut applied = Vec::with_capacity(items.len());
    for item in items {
        let rule = pending_occurrence(&rules, item.rule_id, &item.occurrence_date, month)?;
        let is_income = rule.category_code.starts_with('0');
        let memo = item
            .memo
            .as_deref()
            .map(str::trim)
            .filter(|memo| !memo.is_empty());
        let mut ledger_id = None;
        let mut account_entry_id = None;
        let mut card_charge_id = None;
        match rule.target_type.as_str() {
            "ledger" => {
                tx.execute(
                    "INSERT INTO ledger(date,title,income,expense,category_code,memo)
                     VALUES(?1,?2,?3,?4,?5,?6)",
                    params![
                        item.date,
                        rule.title,
                        if is_income { item.amount } else { 0 },
                        if is_income { 0 } else { item.amount },
                        rule.category_code,
                        memo
                    ],
                )
                .map_err(|err| (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?;
                ledger_id = Some(tx.last_insert_rowid());
            }
            "account" => {
                tx.execute(
                    "INSERT INTO account_entries(account_id,date,title,deposit,withdrawal,category_code,memo)
                     VALUES(?1,?2,?3,?4,?5,?6,?7)",
                    params![
                        rule.target_id,
                        item.date,
                        rule.title,
                        if is_income { item.amount } else { 0 },
                        if is_income { 0 } else { item.amount },
                        rule.category_code,
                        memo
                    ],
                )
                .map_err(|err| (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?;
                account_entry_id = Some(tx.last_insert_rowid());
                if rule.sync_ledger {
                    tx.execute(
                        "INSERT INTO ledger(date,title,income,expense,category_code,memo)
                         VALUES(?1,?2,?3,?4,?5,?6)",
                        params![
                            item.date,
                            rule.title,
                            if is_income { item.amount } else { 0 },
                            if is_income { 0 } else { item.amount },
                            rule.category_code,
                            memo
                        ],
                    )
                    .map_err(|err| (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?;
                    ledger_id = Some(tx.last_insert_rowid());
                    links::link_account_ledger(
                        &tx,
                        tx.last_insert_rowid(),
                        account_entry_id.expect("account entry was just inserted"),
                    )
                    .map_err(|err| (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?;
                }
            }
            "card" => {
                let pay_day = parse_pay_day(rule.card_pay_day.as_deref().unwrap_or(""))
                    .ok_or_else(|| bad_request("카드 결제일을 1~31일로 설정해야 합니다."))?;
                let used_date = NaiveDate::parse_from_str(&item.date, "%Y-%m-%d")
                    .map_err(|_| bad_request("예정일을 확인해야 합니다."))?;
                let pay_date = next_pay_date(used_date, pay_day)
                    .ok_or_else(|| bad_request("카드 결제일을 계산할 수 없습니다."))?;
                tx.execute(
                    "INSERT INTO card_charges(card_id,used_date,title,amount,fee,installments,paid,
                         pay_date,memo,category_code,sync_ledger,ledger_managed)
                     VALUES(?1,?2,?3,?4,0,0,0,?5,?6,?7,0,0)",
                    params![
                        rule.target_id,
                        item.date,
                        rule.title,
                        item.amount,
                        pay_date.format("%Y-%m-%d").to_string(),
                        memo,
                        rule.category_code
                    ],
                )
                .map_err(|err| (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?;
                card_charge_id = Some(tx.last_insert_rowid());
            }
            _ => return Err(bad_request("반복 거래 대상을 확인해야 합니다.")),
        }
        tx.execute(
            "INSERT INTO recurring_runs(rule_id,occurrence_date,status,recorded_at,applied_at,
                 applied_date,applied_amount,applied_memo,ledger_id,account_entry_id,card_charge_id)
             VALUES(?1,?2,'applied',CURRENT_TIMESTAMP,CURRENT_TIMESTAMP,?3,?4,?5,?6,?7,?8)",
            params![
                rule.id,
                item.occurrence_date,
                item.date,
                item.amount,
                memo,
                ledger_id,
                account_entry_id,
                card_charge_id
            ],
        )
        .map_err(|err| {
            let status = if err
                .sqlite_error()
                .is_some_and(|code| code.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE)
            {
                StatusCode::CONFLICT
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            };
            (status, err.to_string())
        })?;
        applied.push(json!({
            "rule_id": rule.id,
            "ledger_id": ledger_id,
            "account_entry_id": account_entry_id,
            "card_charge_id": card_charge_id
        }));
    }
    Ok(applied)
}

pub(super) async fn apply(
    State(state): State<AppState>,
    Json(input): Json<ApplyInput>,
) -> Response {
    if let Err(message) = parse_month(&input.month) {
        return error(message, StatusCode::BAD_REQUEST);
    }
    let mut db = match lock_db(&state) {
        Ok(db) => db,
        Err(response) => return response,
    };
    let tx = match db.transaction() {
        Ok(tx) => tx,
        Err(err) => return error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let result = match apply_selected(&tx, &input.month, &input.items) {
        Ok(result) => result,
        Err((status, message)) => return error(message, status),
    };
    match tx.commit() {
        Ok(()) => Json(json!({ "applied": result.len(), "items": result })).into_response(),
        Err(err) => error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub(super) async fn skip(State(state): State<AppState>, Json(input): Json<SkipInput>) -> Response {
    if let Err(message) = parse_month(&input.month) {
        return error(message, StatusCode::BAD_REQUEST);
    }
    if let Err(message) = checked_occurrences(&input.items) {
        return error(message, StatusCode::BAD_REQUEST);
    }
    let mut db = match lock_db(&state) {
        Ok(db) => db,
        Err(response) => return response,
    };
    let tx = match db.transaction() {
        Ok(tx) => tx,
        Err(err) => return error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let rules = match load_rules(&tx, &input.month) {
        Ok(rules) => rules,
        Err(err) => return error(err, StatusCode::INTERNAL_SERVER_ERROR),
    };
    for item in &input.items {
        if let Err((status, message)) =
            pending_occurrence(&rules, item.rule_id, &item.occurrence_date, &input.month)
        {
            return error(message, status);
        }
    }
    for item in &input.items {
        if let Err(err) = tx.execute(
            "INSERT INTO recurring_runs(rule_id,occurrence_date,status,recorded_at)
             VALUES(?1,?2,'skipped',CURRENT_TIMESTAMP)",
            params![item.rule_id, item.occurrence_date],
        ) {
            let status = if err
                .sqlite_error()
                .is_some_and(|code| code.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE)
            {
                StatusCode::CONFLICT
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            };
            return error(err.to_string(), status);
        }
    }
    match tx.commit() {
        Ok(()) => Json(json!({ "skipped": input.items.len() })).into_response(),
        Err(err) => error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch(
            "INSERT INTO categories(code,name) VALUES('01','급여'),('11','생활비');
             INSERT INTO accounts(id,bank,name,is_active) VALUES(1,'은행','주거래',1);
             INSERT INTO cards(id,company,name,pay_day) VALUES(1,'카드사','신용카드','20');
             INSERT INTO recurring_rules(frequency,anchor_month,execution_type,execution_day,
                 execution_week,execution_weekday,anchor_date,target_type,target_id,sync_ledger,
                 title,amount,category_code,end_month,memo,active,sort_order)
             VALUES('monthly','2025-01','day',31,NULL,NULL,NULL,'ledger',NULL,0,
                    '급여',5000000,'01',NULL,NULL,1,0),
                   ('quarterly','2025-01','day',15,NULL,NULL,NULL,'account',1,1,
                    '생활비',100000,'11',NULL,'정기비',1,1),
                   ('monthly','2025-01','day',15,NULL,NULL,NULL,'card',1,0,
                    '구독료',12000,'11',NULL,NULL,1,2)",
        )
        .unwrap();
        db
    }

    #[test]
    fn monthly_schedule_clamps_month_end_and_obeys_anchor_interval() {
        let db = database();
        let rules = load_rules(&db, "2025-02").unwrap();
        assert_eq!(
            rules[0].json("2025-02").unwrap()["occurrences"][0]["occurrence_date"],
            "2025-02-28"
        );
        assert!(rules[1].json("2025-02").unwrap()["occurrences"]
            .as_array()
            .unwrap()
            .is_empty());
        assert_eq!(
            rules[1].json("2025-04").unwrap()["occurrences"][0]["occurrence_date"],
            "2025-04-15"
        );
        assert_eq!(
            rules[1].json("2025-07").unwrap()["occurrences"][0]["status"],
            "pending"
        );
    }

    #[test]
    fn business_day_adjustments_move_occurrences_between_months_without_duplicates() {
        let mut db = database();
        db.execute_batch(
            "DELETE FROM recurring_rules;
             INSERT INTO recurring_rules(frequency,anchor_month,execution_type,execution_day,
                 target_type,title,amount,category_code,business_day_adjustment)
             VALUES('monthly','2026-01','day',1,'ledger','급여',100,'01','previous'),
                   ('monthly','2026-01','day',31,'ledger','지출',200,'11','next');",
        )
        .unwrap();
        let rules = load_rules(&db, "2026-10").unwrap();
        let previous = rules[0].json("2026-10").unwrap();
        assert_eq!(previous["occurrences"][1]["occurrence_date"], "2026-11-01");
        assert_eq!(previous["occurrences"][1]["scheduled_date"], "2026-10-30");
        assert!(rules[1].json("2026-10").unwrap()["occurrences"]
            .as_array()
            .unwrap()
            .is_empty());
        let rules = load_rules(&db, "2026-11").unwrap();
        assert_eq!(
            rules[1].json("2026-11").unwrap()["occurrences"][0]["occurrence_date"],
            "2026-10-31"
        );
        assert_eq!(
            rules[1].json("2026-11").unwrap()["occurrences"][0]["scheduled_date"],
            "2026-11-02"
        );
        assert_eq!(summary(&db, "2026-11").unwrap()["expense"], "400");

        let item = ApplyItem {
            rule_id: rules[1].id,
            occurrence_date: "2026-10-31".into(),
            date: "2026-11-03".into(),
            amount: 200,
            memo: None,
        };
        let tx = db.transaction().unwrap();
        apply_selected(&tx, "2026-11", &[item]).unwrap();
        tx.commit().unwrap();
        db.execute("UPDATE recurring_rules SET business_day_adjustment='none', execution_day=20 WHERE title='지출'", []).unwrap();
        let rules = load_rules(&db, "2026-11").unwrap();
        let history = rules[1].json("2026-11").unwrap();
        let saved = history["occurrences"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["occurrence_date"] == "2026-10-31")
            .unwrap();
        assert_eq!(saved["scheduled_date"], "2026-11-03");
        assert_eq!(saved["status"], "applied");
        assert_eq!(
            pending_occurrence(&rules, rules[1].id, "2026-10-31", "2026-11")
                .unwrap_err()
                .0,
            StatusCode::CONFLICT
        );
    }

    #[test]
    fn weekend_adjustment_handles_both_directions_and_weekdays() {
        let date = |value| NaiveDate::parse_from_str(value, "%Y-%m-%d").unwrap();
        let holidays = HashSet::new();
        assert_eq!(
            adjusted_date(date("2026-10-25"), "previous", &holidays).unwrap(),
            date("2026-10-23")
        );
        assert_eq!(
            adjusted_date(date("2026-10-25"), "next", &holidays).unwrap(),
            date("2026-10-26")
        );
        assert_eq!(
            adjusted_date(date("2026-10-24"), "none", &holidays).unwrap(),
            date("2026-10-24")
        );
        assert_eq!(
            adjusted_date(date("2026-10-23"), "next", &holidays).unwrap(),
            date("2026-10-23")
        );
        assert_eq!(
            adjusted_date(date("2022-01-01"), "previous", &holidays).unwrap(),
            date("2021-12-31")
        );
        assert_eq!(
            adjusted_date(date("2022-12-31"), "next", &holidays).unwrap(),
            date("2023-01-02")
        );
    }

    #[test]
    fn calendar_holidays_adjust_dates_and_long_runs_remain_visible() {
        let db = database();
        db.execute_batch(
            "DELETE FROM recurring_rules;
             INSERT INTO recurring_rules(frequency,anchor_month,execution_type,execution_day,
                 target_type,title,amount,category_code,business_day_adjustment)
             VALUES('monthly','2026-10','day',5,'ledger','이전',100,'11','previous'),
                   ('monthly','2026-10','day',5,'ledger','다음',100,'11','next'),
                   ('monthly','2026-10','day',7,'ledger','기념일',100,'11','next');
             INSERT INTO holidays(holiday_date,name,is_holiday)
             VALUES('2026-10-05','공휴일',1),('2026-10-07','기념일',0);",
        )
        .unwrap();
        let rules = load_rules(&db, "2026-10").unwrap();
        let scheduled = |index: usize| {
            rules[index].json("2026-10").unwrap()["occurrences"][0]["scheduled_date"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        assert_eq!(scheduled(0), "2026-10-02");
        assert_eq!(scheduled(1), "2026-10-06");
        assert_eq!(scheduled(2), "2026-10-07");

        db.execute("DELETE FROM recurring_rules", []).unwrap();
        db.execute(
            "INSERT INTO recurring_rules(frequency,anchor_month,execution_type,execution_day,
                 target_type,title,amount,category_code,business_day_adjustment)
             VALUES('monthly','2026-07','day',31,'ledger','연속 휴일',100,'11','next')",
            [],
        )
        .unwrap();
        let long_rule_id = db.last_insert_rowid();
        let mut date = NaiveDate::parse_from_str("2026-07-31", "%Y-%m-%d").unwrap();
        let last = NaiveDate::parse_from_str("2026-10-01", "%Y-%m-%d").unwrap();
        while date <= last {
            db.execute(
                "INSERT INTO holidays(holiday_date,name,is_holiday) VALUES(?1,'연속 휴일',1)",
                [date.format("%Y-%m-%d").to_string()],
            )
            .unwrap();
            date = date.succ_opt().unwrap();
        }
        db.execute(
            "INSERT INTO recurring_runs(rule_id,occurrence_date,status,applied_date)
             VALUES(?1,'2026-07-31','applied','2026-10-02')",
            [long_rule_id],
        )
        .unwrap();
        let rule = load_rules(&db, "2026-10").unwrap().remove(0);
        let occurrence_data = rule.json("2026-10").unwrap();
        let moved = occurrence_data["occurrences"]
            .as_array()
            .unwrap()
            .iter()
            .find(|occurrence| occurrence["occurrence_date"] == "2026-07-31")
            .unwrap();
        assert_eq!(moved["scheduled_date"], "2026-10-02");
        assert_eq!(moved["status"], "applied");
        assert_eq!(moved["applied_date"], "2026-10-02");
    }

    #[test]
    fn weekly_adjustments_keep_distinct_skipped_occurrences() {
        let db = database();
        db.execute_batch(
            "DELETE FROM recurring_rules;
             INSERT INTO recurring_rules(frequency,anchor_month,execution_type,execution_weekday,
                 target_type,title,amount,category_code,business_day_adjustment)
             VALUES('weekly','2026-01','weekday',7,'ledger','주간',100,'11','next');",
        )
        .unwrap();
        let id = db.last_insert_rowid();
        db.execute(
            "INSERT INTO recurring_runs(rule_id,occurrence_date,status) VALUES(?1,'2026-11-01','skipped')",
            [id],
        ).unwrap();
        let rules = load_rules(&db, "2026-11").unwrap();
        let occurrences = rules[0].json("2026-11").unwrap();
        let rows = occurrences["occurrences"].as_array().unwrap();
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0]["scheduled_date"], "2026-11-02");
        assert_eq!(rows[0]["status"], "skipped");
        assert_eq!(summary(&db, "2026-11").unwrap()["count"], 4);
        assert_eq!(
            pending_occurrence(&rules, id, "2026-11-01", "2026-11")
                .unwrap_err()
                .0,
            StatusCode::CONFLICT
        );
    }

    #[tokio::test]
    async fn adjustment_is_validated_and_persisted_by_rule_endpoints() {
        use std::sync::{atomic::AtomicBool, Arc, Mutex};
        let db = database();
        let state = AppState {
            db: Arc::new(Mutex::new(db)),
            unlocked: Arc::new(AtomicBool::new(true)),
        };
        let mut input = json!({
            "frequency": "monthly", "anchor_month": "2026-01",
            "execution_type": "day", "execution_day": 1,
            "target_type": "ledger", "title": "급여", "amount": "100",
            "category_code": "01", "business_day_adjustment": "previous"
        });
        let parse = |value: &Value| serde_json::from_value::<RuleInput>(value.clone()).unwrap();
        assert_eq!(
            create(State(state.clone()), Json(parse(&input)))
                .await
                .status(),
            StatusCode::OK
        );
        let id = state.db.lock().unwrap().last_insert_rowid();
        assert_eq!(
            load_rules(&state.db.lock().unwrap(), "2026-10")
                .unwrap()
                .last()
                .unwrap()
                .business_day_adjustment,
            "previous"
        );
        input["business_day_adjustment"] = json!("next");
        assert_eq!(
            update(State(state.clone()), Path(id), Json(parse(&input)))
                .await
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            load_rules(&state.db.lock().unwrap(), "2026-10")
                .unwrap()
                .last()
                .unwrap()
                .business_day_adjustment,
            "next"
        );
        input["business_day_adjustment"] = json!("invalid");
        assert_eq!(
            update(State(state.clone()), Path(id), Json(parse(&input)))
                .await
                .status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            load_rules(&state.db.lock().unwrap(), "2026-10")
                .unwrap()
                .last()
                .unwrap()
                .business_day_adjustment,
            "next"
        );
        input
            .as_object_mut()
            .unwrap()
            .remove("business_day_adjustment");
        assert_eq!(parse(&input).business_day_adjustment, "none");
    }

    #[tokio::test]
    async fn skip_across_year_boundary_tracks_the_original_occurrence() {
        use std::sync::{atomic::AtomicBool, Arc, Mutex};
        let db = database();
        db.execute(
            "UPDATE recurring_rules SET anchor_month='2022-01',business_day_adjustment='next' WHERE id=1",
            [],
        ).unwrap();
        let state = AppState {
            db: Arc::new(Mutex::new(db)),
            unlocked: Arc::new(AtomicBool::new(true)),
        };
        let input = || SkipInput {
            month: "2023-01".into(),
            items: vec![OccurrenceInput {
                rule_id: 1,
                occurrence_date: "2022-12-31".into(),
            }],
        };
        assert_eq!(
            skip(State(state.clone()), Json(input())).await.status(),
            StatusCode::OK
        );
        assert_eq!(
            skip(State(state.clone()), Json(input())).await.status(),
            StatusCode::CONFLICT
        );
        let db = state.db.lock().unwrap();
        let rule = load_rules(&db, "2023-01").unwrap().remove(0);
        let rows = rule.json("2023-01").unwrap();
        assert_eq!(rows["occurrences"][0]["occurrence_date"], "2022-12-31");
        assert_eq!(rows["occurrences"][0]["scheduled_date"], "2023-01-02");
        assert_eq!(rows["occurrences"][0]["status"], "skipped");
    }

    #[test]
    fn weekly_biweekly_and_ordinal_weekday_schedules_generate_each_date() {
        let db = database();
        db.execute_batch(
            "INSERT INTO recurring_rules(frequency,anchor_month,execution_type,execution_day,
                 execution_week,execution_weekday,anchor_date,target_type,target_id,sync_ledger,
                 title,amount,category_code,active,sort_order)
             VALUES('weekly','2025-01','weekday',NULL,NULL,5,NULL,'ledger',NULL,0,
                    '매주 금요일',100,'11',1,3),
                   ('biweekly','2025-01','weekday',NULL,NULL,5,'2025-02-07','ledger',NULL,0,
                    '격주 금요일',200,'11',1,4),
                   ('monthly','2025-01','weekday',NULL,5,1,NULL,'ledger',NULL,0,
                    '마지막 월요일',300,'11',1,5),
                   ('monthly','2025-01','weekday',NULL,2,5,NULL,'ledger',NULL,0,
                    '두 번째 금요일',400,'11',1,6)",
        )
        .unwrap();
        let rules = load_rules(&db, "2025-02").unwrap();
        let dates = |index: usize| {
            rules[index].json("2025-02").unwrap()["occurrences"]
                .as_array()
                .unwrap()
                .iter()
                .map(|occurrence| occurrence["occurrence_date"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            dates(3),
            ["2025-02-07", "2025-02-14", "2025-02-21", "2025-02-28"]
        );
        assert_eq!(dates(4), ["2025-02-07", "2025-02-21"]);
        assert_eq!(dates(5), ["2025-02-24"]);
        assert_eq!(dates(6), ["2025-02-14"]);
    }

    #[test]
    fn weekly_runs_are_tracked_by_scheduled_date_not_edited_transaction_date() {
        let mut db = database();
        db.execute_batch(
            "INSERT INTO recurring_rules(frequency,anchor_month,execution_type,execution_weekday,
                 target_type,title,amount,category_code,active)
             VALUES('weekly','2025-01','weekday',5,'ledger','매주 금요일',100,'11',1)",
        )
        .unwrap();
        let rule_id = db.last_insert_rowid();
        let items = [
            ApplyItem {
                rule_id,
                occurrence_date: "2025-02-07".into(),
                date: "2025-02-08".into(),
                amount: 110,
                memo: None,
            },
            ApplyItem {
                rule_id,
                occurrence_date: "2025-02-14".into(),
                date: "2025-02-14".into(),
                amount: 120,
                memo: None,
            },
        ];
        let tx = db.transaction().unwrap();
        apply_selected(&tx, "2025-02", &items).unwrap();
        tx.commit().unwrap();
        let runs: Vec<(String, String, String)> = db
            .prepare(
                "SELECT occurrence_date,applied_date,status FROM recurring_runs
                 ORDER BY occurrence_date",
            )
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            runs,
            [
                ("2025-02-07".into(), "2025-02-08".into(), "applied".into()),
                ("2025-02-14".into(), "2025-02-14".into(), "applied".into())
            ]
        );
    }

    #[test]
    fn applies_account_and_linked_ledger_in_one_month_and_prevents_duplicates() {
        let mut db = database();
        let items = [ApplyItem {
            rule_id: 2,
            occurrence_date: "2025-04-15".into(),
            date: "2025-04-15".into(),
            amount: 125000,
            memo: Some("4월 정기비".into()),
        }];
        let tx = db.transaction().unwrap();
        let created = apply_selected(&tx, "2025-04", &items).unwrap();
        assert!(created[0]["ledger_id"].as_i64().is_some());
        assert!(created[0]["account_entry_id"].as_i64().is_some());
        tx.commit().unwrap();
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM ledger", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert_eq!(
            db.query_row(
                "SELECT deposit,withdrawal FROM account_entries",
                [],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            )
            .unwrap(),
            (0, 125000)
        );
        let tx = db.transaction().unwrap();
        assert_eq!(
            apply_selected(&tx, "2025-04", &items).unwrap_err().0,
            StatusCode::CONFLICT
        );
        drop(tx);
    }

    #[test]
    fn failed_batch_rolls_back_every_generated_row_and_run() {
        let mut db = database();
        db.execute_batch(
            "CREATE TRIGGER reject_account_entry BEFORE INSERT ON account_entries
             BEGIN SELECT RAISE(FAIL, 'test failure'); END;",
        )
        .unwrap();
        let items = [
            ApplyItem {
                rule_id: 1,
                occurrence_date: "2025-01-31".into(),
                date: "2025-01-31".into(),
                amount: 5000000,
                memo: None,
            },
            ApplyItem {
                rule_id: 2,
                occurrence_date: "2025-01-15".into(),
                date: "2025-01-15".into(),
                amount: 100000,
                memo: None,
            },
        ];
        let tx = db.transaction().unwrap();
        assert!(apply_selected(&tx, "2025-01", &items).is_err());
        drop(tx);
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM ledger", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM recurring_runs", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }

    #[test]
    fn card_apply_is_unpaid_single_charge_with_calculated_pay_date() {
        let mut db = database();
        let items = [ApplyItem {
            rule_id: 3,
            occurrence_date: "2025-02-15".into(),
            date: "2025-02-25".into(),
            amount: 12000,
            memo: None,
        }];
        let tx = db.transaction().unwrap();
        apply_selected(&tx, "2025-02", &items).unwrap();
        tx.commit().unwrap();
        let charge: (i64, i64, i64, String) = db
            .query_row(
                "SELECT amount,installments,paid,pay_date FROM card_charges",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(charge, (12000, 0, 0, "2025-03-20".into()));
    }
}
