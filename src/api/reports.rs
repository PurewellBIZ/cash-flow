use super::{error, lock_db, AppState};
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{Months, NaiveDate};
use rusqlite::params;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;

#[derive(Debug, Deserialize)]
pub(super) struct MonthQuery {
    month: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct YearQuery {
    year: String,
}

pub(super) async fn annual(
    State(state): State<AppState>,
    Query(query): Query<YearQuery>,
) -> Response {
    if !matches!(query.year.as_str(), year if year.len() == 4 && year.parse::<i32>().ok().filter(|year| (1000..=9999).contains(year)).is_some())
    {
        return error(
            "연도는 1000~9999 사이로 입력해야 합니다.",
            StatusCode::BAD_REQUEST,
        );
    }
    let year = query.year.parse::<i32>().unwrap();
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let settle_day = db
        .query_row(
            "SELECT setting_value FROM settings WHERE setting_key='settle_day'",
            [],
            |row| row.get::<_, String>(0),
        )
        .ok()
        .and_then(|value| value.parse::<u32>().ok())
        .filter(|day| (1..=28).contains(day))
        .unwrap_or(25);
    let periods = (1..=12)
        .map(|month| period(year, month, settle_day))
        .collect::<Result<Vec<_>, _>>();
    let periods = match periods {
        Ok(periods) => periods,
        Err(response) => return response,
    };
    let start = periods[0].start.clone();
    let end = periods[11].last.clone();
    let mut statement = match db.prepare(
        "SELECT COALESCE(category_code,''), \
                CAST(strftime('%m', date(date, printf('-%d days', ?))) AS INTEGER), \
                COALESCE(SUM(expense),0) \
         FROM ledger \
         WHERE date>=? AND date<=? \
         GROUP BY category_code, strftime('%m', date(date, printf('-%d days', ?)))",
    ) {
        Ok(statement) => statement,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let totals =
        match statement.query_map(params![settle_day - 1, start, end, settle_day - 1], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, u32>(1)?,
                row.get::<_, i64>(2)?,
            ))
        }) {
            Ok(rows) => rows
                .filter_map(Result::ok)
                .map(|(code, month, amount)| ((code, month), amount))
                .collect::<HashMap<_, _>>(),
            Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
        };
    let groups = match db
        .prepare("SELECT code,name FROM category_groups ORDER BY code")
        .and_then(|mut statement| {
            statement
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })
                .map(|rows| rows.filter_map(Result::ok).collect::<Vec<_>>())
        }) {
        Ok(groups) => groups,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let categories = match db
        .prepare("SELECT code,name FROM categories ORDER BY code")
        .and_then(|mut statement| {
            statement
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })
                .map(|rows| rows.filter_map(Result::ok).collect::<Vec<_>>())
        }) {
        Ok(categories) => categories,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let values = |code: &str| {
        (1..=12)
            .map(|month| {
                totals
                    .get(&(code.to_string(), month))
                    .copied()
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>()
    };
    let mut groups_json = Vec::new();
    let mut used = HashMap::new();
    for (group_code, group_name) in groups {
        let rows = categories
            .iter()
            .filter(|(code, _)| code.starts_with(&group_code))
            .map(|(code, name)| {
                used.insert(code.clone(), true);
                let months = values(code);
                json!({
                    "code": code,
                    "name": name,
                    "months": months.iter().map(ToString::to_string).collect::<Vec<_>>(),
                    "total": months.iter().sum::<i64>().to_string()
                })
            })
            .collect::<Vec<_>>();
        if !rows.is_empty() {
            let months = (0..12)
                .map(|index| {
                    rows.iter()
                        .filter_map(|row| row["months"][index].as_str()?.parse::<i64>().ok())
                        .sum::<i64>()
                        .to_string()
                })
                .collect::<Vec<_>>();
            groups_json.push(json!({
                "code": group_code,
                "name": group_name,
                "rows": rows,
                "months": months,
                "total": rows.iter().filter_map(|row| row["total"].as_str()?.parse::<i64>().ok()).sum::<i64>().to_string()
            }));
        }
    }
    let mut unclassified = Vec::new();
    for ((code, month), amount) in totals {
        if !used.contains_key(&code) {
            let entry = unclassified
                .iter_mut()
                .find(|(row_code, _): &&mut (String, Vec<i64>)| row_code == &code);
            if let Some((_, months)) = entry {
                months[month as usize - 1] = amount;
            } else {
                let mut months = vec![0; 12];
                months[month as usize - 1] = amount;
                unclassified.push((code, months));
            }
        }
    }
    if !unclassified.is_empty() {
        let rows = unclassified
            .into_iter()
            .map(|(code, months)| {
                json!({
                    "code": code,
                    "name": format!("미등록 계정코드 ({code})"),
                    "months": months.iter().map(ToString::to_string).collect::<Vec<_>>(),
                    "total": months.iter().sum::<i64>().to_string()
                })
            })
            .collect::<Vec<_>>();
        let months = (0..12)
            .map(|index| {
                rows.iter()
                    .filter_map(|row| row["months"][index].as_str()?.parse::<i64>().ok())
                    .sum::<i64>()
                    .to_string()
            })
            .collect::<Vec<_>>();
        groups_json.push(json!({
            "code": null,
            "name": "미분류",
            "rows": rows,
            "months": months,
            "total": rows.iter().filter_map(|row| row["total"].as_str()?.parse::<i64>().ok()).sum::<i64>().to_string()
        }));
    }
    let months = (0..12)
        .map(|index| {
            groups_json
                .iter()
                .filter_map(|group| group["months"][index].as_str()?.parse::<i64>().ok())
                .sum::<i64>()
                .to_string()
        })
        .collect::<Vec<_>>();
    Json(json!({
        "year": query.year,
        "start": periods[0].start,
        "end": periods[11].last,
        "periods": periods.iter().map(|period| json!({"start": period.start, "end": period.last})).collect::<Vec<_>>(),
        "groups": groups_json,
        "months": months,
        "total": groups_json.iter().filter_map(|group| group["total"].as_str()?.parse::<i64>().ok()).sum::<i64>().to_string()
    }))
    .into_response()
}

pub(super) async fn report(
    State(state): State<AppState>,
    Query(query): Query<MonthQuery>,
) -> Response {
    let (year, month) = match parse_month(&query.month) {
        Ok(parts) => parts,
        Err(response) => return response,
    };
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let settle_day = read_settle_day(&db);
    let current = match period(year, month, settle_day) {
        Ok(period) => period,
        Err(response) => return response,
    };
    let previous_month = if month == 1 {
        (year - 1, 12)
    } else {
        (year, month - 1)
    };
    let previous = match period(previous_month.0, previous_month.1, settle_day) {
        Ok(period) => period,
        Err(response) => return response,
    };

    let mut groups = Vec::new();
    let mut group_statement =
        match db.prepare("SELECT code,name FROM category_groups ORDER BY code") {
            Ok(statement) => statement,
            Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
        };
    let group_rows = match group_statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    }) {
        Ok(rows) => rows.filter_map(Result::ok).collect::<Vec<_>>(),
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let mut category_statement = match db.prepare("SELECT code,name FROM categories ORDER BY code")
    {
        Ok(statement) => statement,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let categories = match category_statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    }) {
        Ok(rows) => rows.filter_map(Result::ok).collect::<Vec<_>>(),
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let sums = |start: &str, end: &str| -> Result<HashMap<String, (i64, i64)>, rusqlite::Error> {
        let mut statement = db.prepare("SELECT COALESCE(category_code,''),SUM(income),SUM(expense) FROM ledger WHERE date>=? AND date<? GROUP BY category_code")?;
        let rows = statement.query_map(params![start, end], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?;
        Ok(rows
            .filter_map(Result::ok)
            .map(|(code, income, expense)| (code, (income, expense)))
            .collect())
    };
    let previous_sums = match sums(&previous.start, &previous.end) {
        Ok(value) => value,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let current_sums = match sums(&current.start, &current.end) {
        Ok(value) => value,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let budgets = match super::budgets::load_effective_budgets(&db, &query.month) {
        Ok(value) => value,
        Err(e) => return error(e, StatusCode::INTERNAL_SERVER_ERROR),
    };
    let balance_before = |date: &str| {
        db.query_row(
            "SELECT COALESCE(SUM(income-expense),0) FROM ledger WHERE date<?",
            [date],
            |row| row.get::<_, i64>(0),
        )
    };
    let previous_balance = balance_before(&previous.start).unwrap_or_default();
    let current_balance = balance_before(&current.start).unwrap_or_default();
    let mut total_budget: Option<i64> = None;
    let mut budgeted_expense: i64 = 0;
    let mut total_expense: i64 = 0;
    for (group_code, group_name) in group_rows {
        let mut rows = Vec::new();
        for (code, name) in categories
            .iter()
            .filter(|(code, _)| code.starts_with(&group_code))
        {
            let is_income = code.starts_with('0');
            let previous_value = previous_sums
                .get(code)
                .map(|values| if is_income { values.0 } else { values.1 })
                .unwrap_or_default();
            let current_value = current_sums
                .get(code)
                .map(|values| if is_income { values.0 } else { values.1 })
                .unwrap_or_default();
            let budget_value = if is_income {
                None
            } else {
                budgets.get(code).map(|b| b.amount)
            };
            if !is_income {
                total_expense = match total_expense.checked_add(current_value) {
                    Some(v) => v,
                    None => {
                        return error(
                            "지출 합계가 정수 범위를 벗어났습니다.",
                            StatusCode::INTERNAL_SERVER_ERROR,
                        )
                    }
                };
                if let Some(budget_amount) = budget_value {
                    total_budget =
                        match super::budgets::checked_add_opt(total_budget, Some(budget_amount)) {
                            Ok(v) => v,
                            Err(e) => return error(e, StatusCode::INTERNAL_SERVER_ERROR),
                        };
                    budgeted_expense = match budgeted_expense.checked_add(current_value) {
                        Some(v) => v,
                        None => {
                            return error(
                                "예산 항목 지출 합계가 정수 범위를 벗어났습니다.",
                                StatusCode::INTERNAL_SERVER_ERROR,
                            )
                        }
                    };
                }
            }
            rows.push(json!({
                "code": code,
                "name": name,
                "prev": previous_value.to_string(),
                "cur": current_value.to_string(),
                "budget": budget_value.map(|v| v.to_string()),
            }));
        }
        if group_code == "0" {
            rows.insert(
                0,
                json!({
                    "code": null,
                    "name": "전월 이월금",
                    "prev": previous_balance.to_string(),
                    "cur": current_balance.to_string(),
                    "budget": null,
                }),
            );
        }
        if !rows.is_empty() {
            groups.push(json!({"code": group_code, "name": group_name, "rows": rows}));
        }
    }
    let remaining = match total_budget {
        Some(budget) => match budget.checked_sub(budgeted_expense) {
            Some(v) => Some(v),
            None => {
                return error(
                    "잔여 예산이 정수 범위를 벗어났습니다.",
                    StatusCode::INTERNAL_SERVER_ERROR,
                )
            }
        },
        None => None,
    };
    let overall_remaining = match total_budget {
        Some(budget) => match budget.checked_sub(total_expense) {
            Some(v) => Some(v),
            None => {
                return error(
                    "잔여 예산이 정수 범위를 벗어났습니다.",
                    StatusCode::INTERNAL_SERVER_ERROR,
                )
            }
        },
        None => None,
    };
    Json(json!({
        "month": query.month,
        "prev": {"start": previous.start, "last": previous.last, "end": previous.end},
        "cur": {"start": current.start, "last": current.last, "end": current.end},
        "groups": groups,
        "budget_summary": {
            "total_budget": total_budget.map(|v| v.to_string()),
            "budgeted_expense": budgeted_expense.to_string(),
            "total_expense": total_expense.to_string(),
            "remaining": remaining.map(|v| v.to_string()),
            "overall_remaining": overall_remaining.map(|v| v.to_string()),
        },
    }))
    .into_response()
}

pub(super) async fn chart(
    State(state): State<AppState>,
    Query(query): Query<MonthQuery>,
) -> Response {
    let (year, month) = match parse_month(&query.month) {
        Ok(parts) => parts,
        Err(response) => return response,
    };
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let settle_day = read_settle_day(&db);
    let current = match period(year, month, settle_day) {
        Ok(period) => period,
        Err(response) => return response,
    };
    let previous_month = if month == 1 {
        (year - 1, 12)
    } else {
        (year, month - 1)
    };
    let previous = match period(previous_month.0, previous_month.1, settle_day) {
        Ok(period) => period,
        Err(response) => return response,
    };
    let mut group_statement =
        match db.prepare("SELECT code,name FROM category_groups ORDER BY code") {
            Ok(statement) => statement,
            Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
        };
    let groups = match group_statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    }) {
        Ok(rows) => rows.filter_map(Result::ok).collect::<Vec<_>>(),
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let mut category_statement = match db.prepare("SELECT code,name FROM categories ORDER BY code")
    {
        Ok(statement) => statement,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let categories = match category_statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    }) {
        Ok(rows) => rows.filter_map(Result::ok).collect::<Vec<_>>(),
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let sums = |start: &str, end: &str| -> Result<HashMap<String, (i64, i64)>, rusqlite::Error> {
        let mut statement = db.prepare("SELECT COALESCE(category_code,''),SUM(income),SUM(expense) FROM ledger WHERE date>=? AND date<? GROUP BY category_code")?;
        let rows = statement.query_map(params![start, end], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?;
        Ok(rows
            .filter_map(Result::ok)
            .map(|(code, income, expense)| (code, (income, expense)))
            .collect())
    };
    let previous_sums = match sums(&previous.start, &previous.end) {
        Ok(value) => value,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let current_sums = match sums(&current.start, &current.end) {
        Ok(value) => value,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let budgets = match super::budgets::load_effective_budgets(&db, &query.month) {
        Ok(value) => value,
        Err(e) => return error(e, StatusCode::INTERNAL_SERVER_ERROR),
    };
    let build = |income: bool| {
        groups.iter().filter_map(|(group_code, group_name)| {
            let rows = categories.iter().filter(|(code, _)| code.starts_with(group_code) && code.starts_with('0') == income)
                .map(|(code, name)| {
                    let previous_value = previous_sums.get(code).map(|values| if income { values.0 } else { values.1 }).unwrap_or_default();
                    let current_value = current_sums.get(code).map(|values| if income { values.0 } else { values.1 }).unwrap_or_default();
                    if income {
                        json!({"name": name, "values": [previous_value.to_string(), current_value.to_string()]})
                    } else {
                        json!({
                            "name": name,
                            "values": [previous_value.to_string(), current_value.to_string()],
                            "budget": budgets.get(code).map(|b| b.amount.to_string()),
                        })
                    }
                }).collect::<Vec<_>>();
            (!rows.is_empty()).then(|| json!({"code": group_code, "name": group_name, "rows": rows}))
        }).collect::<Vec<_>>()
    };
    Json(json!({
        "labels": ["지난달", "이달"],
        "description": format!("지난달 {}~{} / 이달 {}~{}", previous.start, previous.last, current.start, current.last),
        "expense": {"groups": build(false)},
        "income": {"groups": build(true)},
    })).into_response()
}

pub(super) fn read_settle_day(db: &rusqlite::Connection) -> u32 {
    db.query_row(
        "SELECT setting_value FROM settings WHERE setting_key='settle_day'",
        [],
        |row| row.get::<_, String>(0),
    )
    .ok()
    .and_then(|value| value.parse::<u32>().ok())
    .filter(|day| (1..=28).contains(day))
    .unwrap_or(25)
}

pub(super) fn parse_month(value: &str) -> Result<(i32, u32), Response> {
    if !matches!(value.get(0..4), Some(year) if year.parse::<i32>().ok().filter(|year| *year >= 1000).is_some())
        || value.get(4..5) != Some("-")
        || !matches!(value.get(5..7), Some(month) if month.parse::<u32>().ok().filter(|month| (1..=12).contains(month)).is_some())
        || value.len() != 7
    {
        return Err(error(
            "month=YYYY-MM이 필요합니다.",
            StatusCode::BAD_REQUEST,
        ));
    }
    let (year, month) = value.split_once('-').unwrap();
    Ok((year.parse::<i32>().unwrap(), month.parse::<u32>().unwrap()))
}

pub(super) struct ReportPeriod {
    pub(super) start: String,
    pub(super) end: String,
    pub(super) last: String,
}

pub(super) fn period(year: i32, month: u32, day: u32) -> Result<ReportPeriod, Response> {
    let date = NaiveDate::from_ymd_opt(year, month, day)
        .ok_or_else(|| error("결산기간을 계산할 수 없습니다.", StatusCode::BAD_REQUEST))?;
    let end = date
        .checked_add_months(Months::new(1))
        .ok_or_else(|| error("결산기간을 계산할 수 없습니다.", StatusCode::BAD_REQUEST))?;
    let last = end.pred_opt().unwrap_or(end);
    Ok(ReportPeriod {
        start: date.format("%Y-%m-%d").to_string(),
        end: end.format("%Y-%m-%d").to_string(),
        last: last.format("%Y-%m-%d").to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use rusqlite::Connection;

    #[tokio::test]
    async fn monthly_report_and_chart_include_effective_budgets() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch(
            "INSERT INTO category_groups(code,name) VALUES('0','수입'),('1','식비');
             INSERT INTO categories(code,name) VALUES('01','급여'),('11','외식'),('12','간식');
             INSERT INTO ledger(date,title,income,expense,category_code) VALUES
                ('2026-01-25','월급',1000000,0,'01'),
                ('2026-01-26','저녁',0,180000,'11'),
                ('2026-01-27','커피',0,20000,'12');
             INSERT INTO category_budgets(category_code,month,amount) VALUES
                ('11','',150000),
                ('11','2026-01',200000);",
        )
        .unwrap();
        let state = AppState {
            db: std::sync::Arc::new(std::sync::Mutex::new(db)),
            unlocked: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
        };

        let rep = report(
            State(state.clone()),
            Query(MonthQuery {
                month: "2026-01".into(),
            }),
        )
        .await;
        assert_eq!(rep.status(), StatusCode::OK);
        let rep_json: serde_json::Value =
            serde_json::from_slice(&to_bytes(rep.into_body(), usize::MAX).await.unwrap()).unwrap();
        assert_eq!(rep_json["groups"][0]["rows"][0]["budget"], json!(null));
        assert_eq!(rep_json["groups"][1]["rows"][0]["budget"], "200000");
        assert_eq!(rep_json["groups"][1]["rows"][1]["budget"], json!(null));
        assert_eq!(rep_json["budget_summary"]["total_budget"], "200000");
        assert_eq!(rep_json["budget_summary"]["budgeted_expense"], "180000");
        assert_eq!(rep_json["budget_summary"]["total_expense"], "200000");
        assert_eq!(rep_json["budget_summary"]["remaining"], "20000");
        assert_eq!(rep_json["budget_summary"]["overall_remaining"], "0");

        let ch = chart(
            State(state),
            Query(MonthQuery {
                month: "2026-01".into(),
            }),
        )
        .await;
        assert_eq!(ch.status(), StatusCode::OK);
        let ch_json: serde_json::Value =
            serde_json::from_slice(&to_bytes(ch.into_body(), usize::MAX).await.unwrap()).unwrap();
        assert_eq!(
            ch_json["expense"]["groups"][0]["rows"][0]["budget"],
            "200000"
        );
        assert_eq!(
            ch_json["expense"]["groups"][0]["rows"][1]["budget"],
            json!(null)
        );
    }
}
