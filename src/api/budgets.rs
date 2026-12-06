use super::{
    error, lock_db,
    reports::{parse_month, period, read_settle_day},
    AppState,
};
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{Datelike, Local, Months, NaiveDate};
use rusqlite::{params, Connection};
use serde::{Deserialize, Deserializer};
use serde_json::json;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Deserialize)]
pub(super) struct BudgetQuery {
    month: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct BudgetSaveInput {
    mode: String,
    #[serde(default)]
    month: Option<String>,
    items: Vec<BudgetItemInput>,
}

#[derive(Debug, Deserialize)]
pub(super) struct BudgetItemInput {
    category_code: String,
    #[serde(default, deserialize_with = "deserialize_optional_i64_or_string")]
    amount: Option<i64>,
    #[serde(default)]
    memo: Option<String>,
}

#[derive(Debug, Clone)]
pub(super) struct EffectiveBudget {
    pub(super) amount: i64,
    pub(super) is_override: bool,
}

#[derive(Debug, Default)]
struct StoredBudget {
    default_amount: Option<i64>,
    default_memo: String,
    month_amount: Option<i64>,
    month_memo: Option<String>,
}

fn deserialize_optional_i64_or_string<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OptI64OrString {
        Null,
        I64(i64),
        String(String),
    }

    match Option::<OptI64OrString>::deserialize(deserializer)? {
        None | Some(OptI64OrString::Null) => Ok(None),
        Some(OptI64OrString::I64(value)) => Ok(Some(value)),
        Some(OptI64OrString::String(value)) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                trimmed
                    .parse::<i64>()
                    .map(Some)
                    .map_err(serde::de::Error::custom)
            }
        }
    }
}

pub(super) fn checked_add_opt(acc: Option<i64>, value: Option<i64>) -> Result<Option<i64>, String> {
    match (acc, value) {
        (None, None) => Ok(None),
        (Some(sum), None) | (None, Some(sum)) => Ok(Some(sum)),
        (Some(left), Some(right)) => left
            .checked_add(right)
            .map(Some)
            .ok_or_else(|| "예산 합계가 저장 가능한 정수 범위를 벗어났습니다.".to_string()),
    }
}

pub(super) fn load_effective_budgets(
    db: &Connection,
    month: &str,
) -> Result<HashMap<String, EffectiveBudget>, String> {
    let mut statement = db
        .prepare(
            "SELECT category_code, month, amount
             FROM category_budgets
             WHERE month='' OR month=?1",
        )
        .map_err(|err| err.to_string())?;
    let rows = statement
        .query_map([month], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .map_err(|err| err.to_string())?;
    let mut map: HashMap<String, EffectiveBudget> = HashMap::new();
    for row in rows {
        let (code, row_month, amount) = row.map_err(|err| err.to_string())?;
        let is_override = row_month == month;
        match map.get(&code) {
            Some(existing) if existing.is_override && !is_override => {}
            _ => {
                map.insert(
                    code,
                    EffectiveBudget {
                        amount,
                        is_override,
                    },
                );
            }
        }
    }
    Ok(map)
}

fn shift_ym(year: i32, month: u32, subtract_months: u32) -> Option<(i32, u32)> {
    let base = NaiveDate::from_ymd_opt(year, month, 1)?;
    let shifted = base.checked_sub_months(Months::new(subtract_months))?;
    (1000..=9999)
        .contains(&shifted.year())
        .then_some((shifted.year(), shifted.month()))
}

fn sum_expenses_by_category(
    db: &Connection,
    start: &str,
    end: &str,
) -> Result<HashMap<String, i128>, String> {
    let mut statement = db
        .prepare(
            "SELECT COALESCE(category_code, ''), expense
             FROM ledger
             WHERE date>=?1 AND date<?2",
        )
        .map_err(|err| err.to_string())?;
    let rows = statement
        .query_map(params![start, end], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })
        .map_err(|err| err.to_string())?;
    let mut sums = HashMap::new();
    for row in rows {
        let (code, expense) = row.map_err(|err| err.to_string())?;
        *sums.entry(code).or_insert(0i128) += i128::from(expense);
    }
    Ok(sums)
}

fn round_div_3(total: i128) -> Result<i64, String> {
    let rounded = if total >= 0 {
        (total + 1) / 3
    } else {
        (total - 1) / 3
    };
    i64::try_from(rounded)
        .map_err(|_| "최근 3개월 평균 금액이 저장 가능한 정수 범위를 벗어났습니다.".to_string())
}

pub(super) async fn list(
    State(state): State<AppState>,
    Query(query): Query<BudgetQuery>,
) -> Response {
    let month = query
        .month
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| Local::now().format("%Y-%m").to_string());
    let (year, month_num) = match parse_month(&month) {
        Ok(parts) => parts,
        Err(response) => return response,
    };
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(response) => return response,
    };
    let settle_day = read_settle_day(&db);
    let prev_ym = shift_ym(year, month_num, 1);
    let prev_period = match prev_ym {
        Some((y, m)) => match period(y, m, settle_day) {
            Ok(p) => Some(p),
            Err(response) => return response,
        },
        None => None,
    };
    let avg3_start_ym = shift_ym(year, month_num, 3);
    let avg3_period = match (avg3_start_ym, prev_period.as_ref()) {
        (Some((y, m)), Some(last_p)) => match period(y, m, settle_day) {
            Ok(first_p) => Some((first_p.start, last_p.end.clone(), last_p.last.clone())),
            Err(response) => return response,
        },
        (None, Some(last_p)) => {
            let fallback_start = shift_ym(year, month_num, 2).or(prev_ym);
            match fallback_start {
                Some((y, m)) => match period(y, m, settle_day) {
                    Ok(first_p) => Some((first_p.start, last_p.end.clone(), last_p.last.clone())),
                    Err(response) => return response,
                },
                None => None,
            }
        }
        _ => None,
    };

    let prev_sums = match prev_period.as_ref() {
        Some(p) => match sum_expenses_by_category(&db, &p.start, &p.end) {
            Ok(map) => map,
            Err(err) => return error(err, StatusCode::INTERNAL_SERVER_ERROR),
        },
        None => HashMap::new(),
    };
    let avg3_sums = match avg3_period.as_ref() {
        Some((start, end, _)) => match sum_expenses_by_category(&db, start, end) {
            Ok(map) => map,
            Err(err) => return error(err, StatusCode::INTERNAL_SERVER_ERROR),
        },
        None => HashMap::new(),
    };

    let mut stored: HashMap<String, StoredBudget> = HashMap::new();
    let mut budget_stmt = match db.prepare(
        "SELECT category_code, month, amount, COALESCE(memo, '')
         FROM category_budgets
         WHERE month='' OR month=?1",
    ) {
        Ok(stmt) => stmt,
        Err(err) => return error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let budget_rows = match budget_stmt.query_map([&month], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, String>(3)?,
        ))
    }) {
        Ok(rows) => rows,
        Err(err) => return error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    for row in budget_rows {
        let (code, row_month, amount, memo) = match row {
            Ok(r) => r,
            Err(err) => return error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
        };
        let entry = stored.entry(code).or_default();
        if row_month.is_empty() {
            entry.default_amount = Some(amount);
            entry.default_memo = memo;
        } else if row_month == month {
            entry.month_amount = Some(amount);
            entry.month_memo = Some(memo);
        }
    }

    let groups = match db
        .prepare("SELECT code, name FROM category_groups WHERE code!='0' ORDER BY code")
        .and_then(|mut stmt| {
            stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()
        }) {
        Ok(rows) => rows,
        Err(err) => return error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let categories = match db
        .prepare("SELECT code, name FROM categories WHERE substr(code,1,1)!='0' ORDER BY code")
        .and_then(|mut stmt| {
            stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()
        }) {
        Ok(rows) => rows,
        Err(err) => return error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };

    let mut groups_json = Vec::new();
    let mut total_default: Option<i64> = None;
    let mut total_effective: Option<i64> = None;
    let mut total_prev: i64 = 0;
    let mut total_avg3: i64 = 0;

    for (group_code, group_name) in groups {
        let mut rows_json = Vec::new();
        let mut group_default: Option<i64> = None;
        let mut group_effective: Option<i64> = None;
        let mut group_prev: i64 = 0;
        let mut group_avg3: i64 = 0;

        for (code, name) in categories
            .iter()
            .filter(|(code, _)| code.starts_with(&group_code))
        {
            let budget = stored.get(code);
            let default_amount = budget.and_then(|b| b.default_amount);
            let default_memo = budget.map_or("", |b| b.default_memo.as_str());
            let month_amount = budget.and_then(|b| b.month_amount);
            let month_memo = budget.and_then(|b| b.month_memo.as_deref());
            let effective_amount = month_amount.or(default_amount);
            let is_override = month_amount.is_some();

            let prev_raw = prev_sums.get(code).copied().unwrap_or(0);
            let prev_expense = match i64::try_from(prev_raw) {
                Ok(v) => v,
                Err(_) => {
                    return error(
                        "지난달 실지출 합계가 정수 범위를 벗어났습니다.",
                        StatusCode::INTERNAL_SERVER_ERROR,
                    )
                }
            };
            let avg3_expense = match round_div_3(avg3_sums.get(code).copied().unwrap_or(0)) {
                Ok(v) => v,
                Err(err) => return error(err, StatusCode::INTERNAL_SERVER_ERROR),
            };

            group_default = match checked_add_opt(group_default, default_amount) {
                Ok(v) => v,
                Err(err) => return error(err, StatusCode::INTERNAL_SERVER_ERROR),
            };
            group_effective = match checked_add_opt(group_effective, effective_amount) {
                Ok(v) => v,
                Err(err) => return error(err, StatusCode::INTERNAL_SERVER_ERROR),
            };
            group_prev = match group_prev.checked_add(prev_expense) {
                Some(v) => v,
                None => {
                    return error(
                        "지난달 실지출 합계가 정수 범위를 벗어났습니다.",
                        StatusCode::INTERNAL_SERVER_ERROR,
                    )
                }
            };
            group_avg3 = match group_avg3.checked_add(avg3_expense) {
                Some(v) => v,
                None => {
                    return error(
                        "최근 3개월 평균 합계가 정수 범위를 벗어났습니다.",
                        StatusCode::INTERNAL_SERVER_ERROR,
                    )
                }
            };

            rows_json.push(json!({
                "code": code,
                "name": name,
                "default_amount": default_amount.map(|v| v.to_string()),
                "default_memo": default_memo,
                "month_amount": month_amount.map(|v| v.to_string()),
                "month_memo": month_memo,
                "effective_amount": effective_amount.map(|v| v.to_string()),
                "effective_memo": if is_override { month_memo.unwrap_or("") } else { default_memo },
                "is_override": is_override,
                "prev_expense": prev_expense.to_string(),
                "avg3_expense": avg3_expense.to_string(),
            }));
        }

        if rows_json.is_empty() {
            continue;
        }

        total_default = match checked_add_opt(total_default, group_default) {
            Ok(v) => v,
            Err(err) => return error(err, StatusCode::INTERNAL_SERVER_ERROR),
        };
        total_effective = match checked_add_opt(total_effective, group_effective) {
            Ok(v) => v,
            Err(err) => return error(err, StatusCode::INTERNAL_SERVER_ERROR),
        };
        total_prev = match total_prev.checked_add(group_prev) {
            Some(v) => v,
            None => {
                return error(
                    "지난달 실지출 합계가 정수 범위를 벗어났습니다.",
                    StatusCode::INTERNAL_SERVER_ERROR,
                )
            }
        };
        total_avg3 = match total_avg3.checked_add(group_avg3) {
            Some(v) => v,
            None => {
                return error(
                    "최근 3개월 평균 합계가 정수 범위를 벗어났습니다.",
                    StatusCode::INTERNAL_SERVER_ERROR,
                )
            }
        };

        groups_json.push(json!({
            "code": group_code,
            "name": group_name,
            "rows": rows_json,
            "default_total": group_default.map(|v| v.to_string()),
            "effective_total": group_effective.map(|v| v.to_string()),
            "prev_expense": group_prev.to_string(),
            "avg3_expense": group_avg3.to_string(),
        }));
    }

    Json(json!({
        "month": month,
        "prev_period": prev_period.map(|p| json!({ "start": p.start, "last": p.last })),
        "avg3_period": avg3_period.map(|(start, _, last)| json!({ "start": start, "last": last })),
        "groups": groups_json,
        "totals": {
            "default_total": total_default.map(|v| v.to_string()),
            "effective_total": total_effective.map(|v| v.to_string()),
            "prev_expense": total_prev.to_string(),
            "avg3_expense": total_avg3.to_string(),
        }
    }))
    .into_response()
}

pub(super) async fn save(
    State(state): State<AppState>,
    Json(input): Json<BudgetSaveInput>,
) -> Response {
    let target_month = match input.mode.as_str() {
        "default" => String::new(),
        "month" => {
            let month = input.month.as_deref().unwrap_or("").trim();
            if let Err(response) = parse_month(month) {
                return response;
            }
            month.to_owned()
        }
        _ => {
            return error(
                "예산 저장 모드가 올바르지 않습니다.",
                StatusCode::BAD_REQUEST,
            )
        }
    };

    let mut seen = HashSet::with_capacity(input.items.len());
    let mut normalized = Vec::with_capacity(input.items.len());
    for item in input.items {
        let code = item.category_code.trim().to_owned();
        if code.is_empty() {
            return error("계정과목 코드가 비어 있습니다.", StatusCode::BAD_REQUEST);
        }
        if code.starts_with('0') {
            return error(
                "수입 계정과목에는 지출 예산을 설정할 수 없습니다.",
                StatusCode::BAD_REQUEST,
            );
        }
        if !seen.insert(code.clone()) {
            return error("중복된 계정과목 코드가 있습니다.", StatusCode::BAD_REQUEST);
        }
        if let Some(amount) = item.amount {
            if amount < 0 {
                return error(
                    "예산 금액은 0 이상의 정수로 입력해야 합니다.",
                    StatusCode::BAD_REQUEST,
                );
            }
        }
        let memo = item
            .memo
            .map(|m| m.trim().to_owned())
            .filter(|m| !m.is_empty());
        if memo.as_ref().is_some_and(|m| m.chars().count() > 500) {
            return error(
                "예산 비고는 500자 이하로 입력해야 합니다.",
                StatusCode::BAD_REQUEST,
            );
        }
        normalized.push((code, item.amount, memo));
    }

    let mut db = match lock_db(&state) {
        Ok(db) => db,
        Err(response) => return response,
    };
    let valid_codes: HashSet<String> = match db
        .prepare("SELECT code FROM categories WHERE substr(code,1,1)!='0'")
        .and_then(|mut stmt| {
            stmt.query_map([], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<HashSet<_>>>()
        }) {
        Ok(codes) => codes,
        Err(err) => return error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    for (code, _, _) in &normalized {
        if !valid_codes.contains(code) {
            return error(
                format!("존재하지 않는 지출 계정과목입니다: {code}"),
                StatusCode::BAD_REQUEST,
            );
        }
    }

    let tx = match db.transaction() {
        Ok(tx) => tx,
        Err(err) => return error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    for (code, amount, memo) in normalized {
        let result = match amount {
            None => tx.execute(
                "DELETE FROM category_budgets WHERE category_code=?1 AND month=?2",
                params![code, target_month],
            ),
            Some(amount) => tx.execute(
                "INSERT INTO category_budgets(category_code, month, amount, memo, updated_at)
                 VALUES(?1, ?2, ?3, ?4, CURRENT_TIMESTAMP)
                 ON CONFLICT(category_code, month) DO UPDATE SET
                     amount=excluded.amount,
                     memo=excluded.memo,
                     updated_at=CURRENT_TIMESTAMP",
                params![code, target_month, amount, memo],
            ),
        };
        if let Err(err) = result {
            return error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR);
        }
    }
    match tx.commit() {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(err) => error(err.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;

    fn database() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch(
            "INSERT INTO category_groups(code,name) VALUES('0','수입'),('1','식비'),('2','교통');
             INSERT INTO categories(code,name) VALUES('01','급여'),('11','외식'),('12','식자재'),('21','대중교통');
             INSERT INTO ledger(date,title,income,expense,category_code) VALUES
                ('2025-10-26','11월분 외식',0,100000,'11'),
                ('2025-11-26','12월분 외식',0,200000,'11'),
                ('2025-12-26','1월분 외식',0,300000,'11'),
                ('2026-01-24','1월분 식자재',0,120000,'12'),
                ('2026-01-25','2월분 외식(제외)',0,999999,'11');",
        )
        .unwrap();
        db
    }

    #[tokio::test]
    async fn default_and_monthly_overrides_and_reference_averages_work() {
        let state = AppState {
            db: std::sync::Arc::new(std::sync::Mutex::new(database())),
            unlocked: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
        };
        let save_default = save(
            State(state.clone()),
            Json(
                serde_json::from_value(json!({
                    "mode": "default",
                    "items": [
                        { "category_code": "11", "amount": "250000", "memo": "기본 외식" },
                        { "category_code": "12", "amount": "150000", "memo": null }
                    ]
                }))
                .unwrap(),
            ),
        )
        .await;
        assert_eq!(save_default.status(), StatusCode::OK);

        // Month override with explicit 0 and clearing behavior
        let save_month = save(
            State(state.clone()),
            Json(
                serde_json::from_value(json!({
                    "mode": "month",
                    "month": "2026-02",
                    "items": [
                        { "category_code": "11", "amount": "0", "memo": "외식 금지" },
                        { "category_code": "21", "amount": "50000", "memo": "교통" }
                    ]
                }))
                .unwrap(),
            ),
        )
        .await;
        assert_eq!(save_month.status(), StatusCode::OK);

        let response = list(
            State(state.clone()),
            Query(BudgetQuery {
                month: Some("2026-02".into()),
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();

        assert_eq!(body["prev_period"]["start"], "2026-01-25"); // wait: 2026-02 prev is 2026-01!
        assert_eq!(body["groups"].as_array().unwrap().len(), 2);
        let food = &body["groups"][0];
        assert_eq!(food["rows"][0]["code"], "11");
        assert_eq!(food["rows"][0]["default_amount"], "250000");
        assert_eq!(food["rows"][0]["month_amount"], "0");
        assert_eq!(food["rows"][0]["effective_amount"], "0");
        assert_eq!(food["rows"][0]["is_override"], true);
        assert_eq!(food["rows"][1]["code"], "12");
        assert_eq!(food["rows"][1]["effective_amount"], "150000");
        assert_eq!(food["rows"][1]["is_override"], false);
        assert_eq!(food["effective_total"], "150000");
        assert_eq!(body["totals"]["default_total"], "400000");
        assert_eq!(body["totals"]["effective_total"], "200000");

        // Check 2026-02 reference period: prev=2026-01 (2026-01-25~2026-02-24), avg3=2025-11~2026-01 (2025-11-25~2026-02-24)
        // Let's also check 2026-01 where prev=2025-12 (2025-12-25~2026-01-24) and avg3=2025-10..2025-12 (2025-10-25~2026-01-24)
        let jan_res = list(
            State(state.clone()),
            Query(BudgetQuery {
                month: Some("2026-01".into()),
            }),
        )
        .await;
        let jan_body: serde_json::Value =
            serde_json::from_slice(&to_bytes(jan_res.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(jan_body["groups"][0]["rows"][0]["prev_expense"], "300000");
        assert_eq!(jan_body["groups"][0]["rows"][0]["avg3_expense"], "200000");
        assert_eq!(jan_body["groups"][0]["rows"][1]["prev_expense"], "120000");
        assert_eq!(jan_body["groups"][0]["rows"][1]["avg3_expense"], "40000");

        // Clearing month override falls back to default
        let clear_month = save(
            State(state.clone()),
            Json(
                serde_json::from_value(json!({
                    "mode": "month",
                    "month": "2026-02",
                    "items": [{ "category_code": "11", "amount": null, "memo": null }]
                }))
                .unwrap(),
            ),
        )
        .await;
        assert_eq!(clear_month.status(), StatusCode::OK);
        let after_clear = list(
            State(state),
            Query(BudgetQuery {
                month: Some("2026-02".into()),
            }),
        )
        .await;
        let after_body: serde_json::Value =
            serde_json::from_slice(&to_bytes(after_clear.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(
            after_body["groups"][0]["rows"][0]["month_amount"],
            json!(null)
        );
        assert_eq!(
            after_body["groups"][0]["rows"][0]["effective_amount"],
            "250000"
        );
        assert_eq!(after_body["groups"][0]["rows"][0]["is_override"], false);
    }

    #[tokio::test]
    async fn rejects_income_negative_and_duplicate_codes() {
        let state = AppState {
            db: std::sync::Arc::new(std::sync::Mutex::new(database())),
            unlocked: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
        };
        for payload in [
            json!({ "mode": "default", "items": [{ "category_code": "01", "amount": "100" }] }),
            json!({ "mode": "default", "items": [{ "category_code": "11", "amount": "-1" }] }),
            json!({ "mode": "default", "items": [{ "category_code": "11", "amount": "10" }, { "category_code": "11", "amount": "20" }] }),
            json!({ "mode": "default", "items": [{ "category_code": "99", "amount": "10" }] }),
            json!({ "mode": "month", "month": "bad", "items": [{ "category_code": "11", "amount": "10" }] }),
        ] {
            let response = save(
                State(state.clone()),
                Json(serde_json::from_value(payload).unwrap()),
            )
            .await;
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        }
    }
}
