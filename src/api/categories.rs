use super::links;
use super::{error, lock_db, AppState};
use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashSet;

#[derive(Debug, Deserialize)]
pub(super) struct CategoryInput {
    kind: String,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    old_code: Option<String>,
    #[serde(default)]
    group_code: Option<String>,
    name: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct CategoryDeleteInput {
    kind: String,
    code: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct CategoryAssignmentInput {
    kind: String,
    #[serde(default)]
    owner_id: Option<i64>,
    ids: Vec<String>,
    category_code: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct TextAssignmentInput {
    kind: String,
    #[serde(default)]
    owner_id: Option<i64>,
    ids: Vec<String>,
    field: String,
    value: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct CardMemoAssignmentInput {
    kind: String,
    #[serde(default)]
    owner_id: Option<i64>,
    ids: Vec<String>,
    card_id: i64,
}

fn assignment_ids(ids: &[String], kind: &str, owner_id: Option<i64>) -> Result<Vec<i64>, Response> {
    if !matches!(
        (kind, owner_id),
        ("ledger", None) | ("account_entry" | "card_charge", Some(1..))
    ) {
        return Err(error(
            "일괄 변경 대상이 올바르지 않습니다.",
            StatusCode::BAD_REQUEST,
        ));
    }
    let ids = ids
        .iter()
        .map(|id| id.parse::<i64>().ok().filter(|id| *id > 0))
        .collect::<Option<Vec<_>>>()
        .filter(|ids| !ids.is_empty())
        .ok_or_else(|| {
            error(
                "하나 이상의 유효한 거래를 선택해야 합니다.",
                StatusCode::BAD_REQUEST,
            )
        })?;
    let mut unique_ids = HashSet::with_capacity(ids.len());
    if ids.iter().any(|id| !unique_ids.insert(*id)) {
        return Err(error("거래 번호가 중복됐습니다.", StatusCode::BAD_REQUEST));
    }
    Ok(ids)
}

pub(super) async fn add_card_memo(
    State(state): State<AppState>,
    Json(input): Json<CardMemoAssignmentInput>,
) -> Response {
    if !matches!(
        (input.kind.as_str(), input.owner_id),
        ("ledger", None) | ("account_entry", Some(1..))
    ) || input.card_id <= 0
    {
        return error(
            "메모를 추가할 거래와 카드가 올바르지 않습니다.",
            StatusCode::BAD_REQUEST,
        );
    }
    let ids = match assignment_ids(&input.ids, &input.kind, input.owner_id) {
        Ok(ids) => ids,
        Err(response) => return response,
    };
    let mut db = match lock_db(&state) {
        Ok(db) => db,
        Err(response) => return response,
    };
    let tx = match db.transaction() {
        Ok(tx) => tx,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let name = match tx.query_row(
        "SELECT COALESCE(name,'') FROM cards WHERE id=?",
        [input.card_id],
        |row| row.get::<_, String>(0),
    ) {
        Ok(name) if !name.trim().is_empty() => name,
        Ok(_) => return error("카드 이름이 없습니다.", StatusCode::BAD_REQUEST),
        Err(rusqlite::Error::QueryReturnedNoRows) => {
            return error("카드를 찾을 수 없습니다.", StatusCode::NOT_FOUND)
        }
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let card_memo = format!("카드: {}", name.trim());
    let sql = match input.kind.as_str() {
        "ledger" => {
            "UPDATE ledger SET memo=CASE
                WHEN COALESCE(trim(memo),'')='' THEN ?1
                WHEN instr(' · ' || trim(memo) || ' · ', ' · ' || ?1 || ' · ')>0 THEN memo
                ELSE trim(memo) || ' · ' || ?1
             END WHERE id=?2 AND transaction_date IS NOT NULL AND trim(transaction_date)<>''"
        }
        "account_entry" => {
            "UPDATE account_entries SET memo=CASE
                WHEN COALESCE(trim(memo),'')='' THEN ?1
                WHEN instr(' · ' || trim(memo) || ' · ', ' · ' || ?1 || ' · ')>0 THEN memo
                ELSE trim(memo) || ' · ' || ?1
             END WHERE id=?2 AND account_id=?3
                AND transaction_date IS NOT NULL AND trim(transaction_date)<>''"
        }
        _ => unreachable!("kind was validated above"),
    };
    for id in &ids {
        let updated = match input.owner_id {
            Some(owner_id) => tx.execute(sql, params![card_memo, id, owner_id]),
            None => tx.execute(sql, params![card_memo, id]),
        };
        match updated {
            Ok(1) => {}
            Ok(0) => return error("선택한 거래를 찾을 수 없습니다.", StatusCode::NOT_FOUND),
            Ok(_) => return error("거래를 한 건씩만 변경할 수 없습니다.", StatusCode::CONFLICT),
            Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
        }
    }
    for id in &ids {
        if let Err(e) = sync_link(&tx, &input.kind, *id) {
            return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR);
        }
    }
    match tx.commit() {
        Ok(()) => Json(json!({"ok": true, "count": ids.len()})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub(super) async fn categories(State(state): State<AppState>) -> Response {
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let mut stmt = match db.prepare("SELECT c.code,c.name,COALESCE(g.name,'') FROM categories c LEFT JOIN category_groups g ON g.code=substr(c.code,1,1) ORDER BY c.code") {
        Ok(s) => s, Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR)
    };
    let rows: Vec<Value> = stmt.query_map([], |r| Ok(json!({"code":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?,"group":r.get::<_,String>(2)?})))
        .map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default();
    Json(rows).into_response()
}

pub(super) async fn category_management(State(state): State<AppState>) -> Response {
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let mut groups_stmt = match db.prepare("SELECT code,name FROM category_groups ORDER BY code") {
        Ok(s) => s,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let groups = match groups_stmt.query_map([], |r| {
        let code: String = r.get(0)?;
        let name: String = r.get(1)?;
        let mut categories_stmt = db
            .prepare(
                "SELECT c.code,c.name,
                    (SELECT COUNT(*) FROM ledger l WHERE l.category_code=c.code)
                    +(SELECT COUNT(*) FROM account_entries e WHERE e.category_code=c.code)
                    +(SELECT COUNT(*) FROM card_charges ch WHERE ch.category_code=c.code)
                    +(SELECT COUNT(*) FROM recurring_rules r WHERE r.category_code=c.code)
                    +(SELECT COUNT(*) FROM category_budgets b WHERE b.category_code=c.code)
                 FROM categories c WHERE substr(c.code,1,1)=? ORDER BY c.code",
            )
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        let categories = categories_stmt
            .query_map([&code], |c| {
                Ok(json!({
                    "code": c.get::<_, String>(0)?,
                    "name": c.get::<_, String>(1)?,
                    "usage_count": c.get::<_, i64>(2)?
                }))
            })
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?
            .filter_map(Result::ok)
            .collect::<Vec<_>>();
        Ok(json!({"code":code,"name":name,"categories":categories}))
    }) {
        Ok(rows) => rows.filter_map(Result::ok).collect::<Vec<_>>(),
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    Json(json!({"groups": groups})).into_response()
}

pub(super) async fn create_category(
    State(state): State<AppState>,
    Json(input): Json<CategoryInput>,
) -> Response {
    let code = input.code.unwrap_or_default().trim().to_ascii_lowercase();
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 50 {
        return error("분류명은 1~50자여야 합니다.", StatusCode::BAD_REQUEST);
    }
    let valid = |value: &str, len: usize| {
        value.len() == len
            && value
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    };
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let result = if input.kind == "group" && valid(&code, 1) {
        db.execute(
            "INSERT INTO category_groups(code,name) VALUES(?,?)",
            params![code, name],
        )
    } else if input.kind == "category" {
        let group = input
            .group_code
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if !valid(&code, 2) || !valid(&group, 1) || !code.starts_with(&group) {
            return error(
                "소분류 코드는 대분류 코드로 시작하는 영문/숫자 2자여야 합니다.",
                StatusCode::BAD_REQUEST,
            );
        }
        db.execute(
            "INSERT INTO categories(code,name) VALUES(?,?)",
            params![code, name],
        )
    } else {
        return error("지원하지 않는 분류 종류입니다.", StatusCode::BAD_REQUEST);
    };
    match result {
        Ok(_) => Json(json!({"ok": true})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::CONFLICT),
    }
}

pub(super) async fn delete_category(
    State(state): State<AppState>,
    Json(input): Json<CategoryDeleteInput>,
) -> Response {
    let code = input.code.trim().to_ascii_lowercase();
    let valid_code = |value: &str, len: usize| {
        value.len() == len
            && value
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    };
    if (input.kind == "group" && !valid_code(&code, 1))
        || (input.kind == "category" && !valid_code(&code, 2))
        || !matches!(input.kind.as_str(), "group" | "category")
    {
        return error(
            "삭제할 분류 코드가 올바르지 않습니다.",
            StatusCode::BAD_REQUEST,
        );
    }
    if input.kind == "group" && code == "0" {
        return error(
            "0은 수입 대분류라 삭제할 수 없습니다.",
            StatusCode::BAD_REQUEST,
        );
    }

    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let (exists_sql, usage_sql, blocked_message) = if input.kind == "group" {
        (
            "SELECT EXISTS(SELECT 1 FROM category_groups WHERE code=?)",
            "SELECT EXISTS(SELECT 1 FROM categories WHERE substr(code,1,1)=?)",
            "소분류가 남아 있는 대분류는 삭제할 수 없습니다.",
        )
    } else {
        (
            "SELECT EXISTS(SELECT 1 FROM categories WHERE code=?)",
            "SELECT
                (SELECT COUNT(*) FROM ledger WHERE category_code=?)
                +(SELECT COUNT(*) FROM account_entries WHERE category_code=?)
                +(SELECT COUNT(*) FROM card_charges WHERE category_code=?)
                +(SELECT COUNT(*) FROM recurring_rules WHERE category_code=?)
                +(SELECT COUNT(*) FROM category_budgets WHERE category_code=?)",
            "사용 내역이 있는 소분류는 삭제할 수 없습니다.",
        )
    };
    let exists = match db.query_row(exists_sql, [&code], |row| row.get::<_, bool>(0)) {
        Ok(exists) => exists,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    if !exists {
        return error("삭제할 분류를 찾을 수 없습니다.", StatusCode::NOT_FOUND);
    }
    let in_use = if input.kind == "group" {
        db.query_row(usage_sql, [&code], |row| row.get::<_, bool>(0))
    } else {
        db.query_row(
            usage_sql,
            params![&code, &code, &code, &code, &code],
            |row| row.get::<_, i64>(0).map(|count| count > 0),
        )
    };
    match in_use {
        Ok(true) => return error(blocked_message, StatusCode::CONFLICT),
        Ok(false) => {}
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
    let table = if input.kind == "group" {
        "category_groups"
    } else {
        "categories"
    };
    match db.execute(&format!("DELETE FROM {table} WHERE code=?"), [&code]) {
        Ok(1) => Json(json!({"ok": true})).into_response(),
        Ok(_) => error("삭제할 분류를 찾을 수 없습니다.", StatusCode::NOT_FOUND),
        Err(e) => error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub(super) async fn update_category(
    State(state): State<AppState>,
    Json(input): Json<CategoryInput>,
) -> Response {
    let old_code = input
        .old_code
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let code = input.code.unwrap_or_default().trim().to_ascii_lowercase();
    let name = input.name.trim();
    if name.is_empty() || old_code.is_empty() || code.is_empty() {
        return error("분류 코드와 이름이 필요합니다.", StatusCode::BAD_REQUEST);
    }
    let mut db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let tx = match db.transaction() {
        Ok(tx) => tx,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    let result = if input.kind == "group" {
        if old_code == "0" && code != "0" {
            return error(
                "0은 수입 대분류 코드로 변경할 수 없습니다.",
                StatusCode::BAD_REQUEST,
            );
        }
        let categories: Vec<String> = match tx
            .prepare("SELECT code FROM categories WHERE substr(code,1,1)=?")
            .and_then(|mut s| {
                s.query_map([&old_code], |r| r.get(0))
                    .map(|rows| rows.filter_map(Result::ok).collect())
            }) {
            Ok(v) => v,
            Err(e) => return error(e.to_string(), StatusCode::BAD_REQUEST),
        };
        for old in categories {
            let new_code = format!("{}{}", code, &old[1..]);
            if let Err(e) = tx.execute(
                "UPDATE ledger SET category_code=? WHERE category_code=?",
                params![new_code, old],
            ) {
                return error(e.to_string(), StatusCode::BAD_REQUEST);
            }
            if let Err(e) = tx.execute(
                "UPDATE card_charges SET category_code=? WHERE category_code=?",
                params![new_code, old],
            ) {
                return error(e.to_string(), StatusCode::BAD_REQUEST);
            }
            if let Err(e) = tx.execute(
                "UPDATE account_entries SET category_code=? WHERE category_code=?",
                params![new_code, old],
            ) {
                return error(e.to_string(), StatusCode::BAD_REQUEST);
            }
            if let Err(e) = tx.execute(
                "UPDATE category_budgets SET category_code=? WHERE category_code=?",
                params![new_code, old],
            ) {
                return error(e.to_string(), StatusCode::BAD_REQUEST);
            }
            if let Err(e) = tx.execute(
                "UPDATE categories SET code=? WHERE code=?",
                params![new_code, old],
            ) {
                return error(e.to_string(), StatusCode::BAD_REQUEST);
            }
        }

        tx.execute(
            "UPDATE category_groups SET code=?,name=? WHERE code=?",
            params![code, name, old_code],
        )
    } else {
        tx.execute(
            "UPDATE categories SET code=?,name=? WHERE code=?",
            params![code, name, old_code],
        )
        .and_then(|updated| {
            if updated > 0 && old_code != code {
                tx.execute(
                    "UPDATE category_budgets SET category_code=? WHERE category_code=?",
                    params![code, old_code],
                )?;
            }
            Ok(updated)
        })
    };
    match result.and_then(|_| tx.commit()) {
        Ok(_) => Json(json!({"ok": true})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::CONFLICT),
    }
}

pub(super) async fn assign_text(
    State(state): State<AppState>,
    Json(input): Json<TextAssignmentInput>,
) -> Response {
    let ids = match assignment_ids(&input.ids, &input.kind, input.owner_id) {
        Ok(ids) => ids,
        Err(response) => return response,
    };
    let value = match input.field.as_str() {
        "title"
            if input.value.trim().is_empty()
                || (input.kind == "card_charge" && input.value.chars().count() > 100) =>
        {
            return error("품목이 올바르지 않습니다.", StatusCode::BAD_REQUEST);
        }
        "title" => input.value.trim(),
        "memo" => input.value.as_str(),
        _ => {
            return error(
                "일괄 변경 항목이 올바르지 않습니다.",
                StatusCode::BAD_REQUEST,
            )
        }
    };
    let sql = match (input.kind.as_str(), input.field.as_str()) {
        ("ledger", "title") => "UPDATE ledger SET title=? WHERE id=?",
        ("ledger", "memo") => "UPDATE ledger SET memo=? WHERE id=?",
        ("account_entry", "title") => {
            "UPDATE account_entries SET title=? WHERE id=? AND account_id=?"
        }
        ("account_entry", "memo") => {
            "UPDATE account_entries SET memo=? WHERE id=? AND account_id=?"
        }
        ("card_charge", "title") => "UPDATE card_charges SET title=? WHERE id=? AND card_id=?",
        ("card_charge", "memo") => "UPDATE card_charges SET memo=? WHERE id=? AND card_id=?",
        _ => {
            return error(
                "일괄 변경 대상이 올바르지 않습니다.",
                StatusCode::BAD_REQUEST,
            )
        }
    };
    let mut db = match lock_db(&state) {
        Ok(db) => db,
        Err(response) => return response,
    };
    let tx = match db.transaction() {
        Ok(tx) => tx,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    for id in &ids {
        let updated = match input.owner_id {
            Some(owner_id) => tx.execute(sql, params![value, id, owner_id]),
            None => tx.execute(sql, params![value, id]),
        };
        match updated {
            Ok(1) => {}
            Ok(0) => return error("선택한 거래를 찾을 수 없습니다.", StatusCode::NOT_FOUND),
            Ok(_) => return error("거래를 한 건씩만 변경할 수 없습니다.", StatusCode::CONFLICT),
            Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
        }
    }
    for id in &ids {
        if let Err(e) = sync_link(&tx, &input.kind, *id) {
            return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR);
        }
    }
    match tx.commit() {
        Ok(()) => Json(json!({"ok": true, "count": ids.len()})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

fn sync_link(db: &rusqlite::Connection, kind: &str, id: i64) -> rusqlite::Result<()> {
    match kind {
        "ledger" => links::sync_from(db, links::Side::Ledger, id),
        "account_entry" => links::sync_from(db, links::Side::AccountEntry, id),
        _ => Ok(()),
    }
}

pub(super) async fn assign_category(
    State(state): State<AppState>,
    Json(input): Json<CategoryAssignmentInput>,
) -> Response {
    let ids = match assignment_ids(&input.ids, &input.kind, input.owner_id) {
        Ok(ids) => ids,
        Err(response) => return response,
    };
    let code = input.category_code.trim();
    if code.is_empty() {
        return error("계정과목을 선택해야 합니다.", StatusCode::BAD_REQUEST);
    }
    let (sql, owner_id) = match (input.kind.as_str(), input.owner_id) {
        ("ledger", None) => ("UPDATE ledger SET category_code=? WHERE id=?", None),
        ("account_entry", Some(id)) if id > 0 => (
            "UPDATE account_entries SET category_code=? WHERE id=? AND account_id=?",
            Some(id),
        ),
        ("card_charge", Some(id)) if id > 0 => (
            "UPDATE card_charges SET category_code=? WHERE id=? AND card_id=?",
            Some(id),
        ),
        _ => {
            return error(
                "일괄 변경 대상이 올바르지 않습니다.",
                StatusCode::BAD_REQUEST,
            )
        }
    };
    let mut db = match lock_db(&state) {
        Ok(db) => db,
        Err(e) => return e,
    };
    let exists = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM categories WHERE code=?)",
            [code],
            |row| row.get::<_, i64>(0),
        )
        .unwrap_or(0);
    if exists == 0 {
        return error(
            "선택한 계정과목을 찾을 수 없습니다.",
            StatusCode::BAD_REQUEST,
        );
    }
    let tx = match db.transaction() {
        Ok(tx) => tx,
        Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    };
    for mut id in ids.iter().copied() {
        let mut kind = input.kind.as_str();
        let mut sql = sql;
        // 연결된 통장 행은 가계부 규칙(수입·지출 전환)을 적용한 뒤 반영한다.
        if let ("account_entry", Some(owner)) = (kind, owner_id) {
            let linked = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM account_entries WHERE id=? AND account_id=?)",
                    params![id, owner],
                    |row| row.get::<_, bool>(0),
                )
                .and_then(|owned| {
                    if owned {
                        links::linked_ledger_id(&tx, id)
                    } else {
                        Ok(None)
                    }
                });
            match linked {
                Ok(Some(ledger_id)) => {
                    id = ledger_id;
                    kind = "ledger";
                    sql = "UPDATE ledger SET category_code=? WHERE id=?";
                }
                Ok(None) => {}
                Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
            }
        }
        let updated = if kind == "ledger" {
            let existing = tx.query_row(
                "SELECT category_code,income,expense FROM ledger WHERE id=?",
                [id],
                |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                },
            );
            let (old_code, income, expense) = match existing {
                Ok(row) => row,
                Err(rusqlite::Error::QueryReturnedNoRows) => {
                    return error("선택한 거래를 찾을 수 없습니다.", StatusCode::NOT_FOUND)
                }
                Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
            };
            if old_code.as_deref() == Some(code) {
                tx.execute(sql, params![code, id])
            } else {
                let old_is_income = old_code
                    .as_deref()
                    .is_some_and(|value| value.starts_with('0'));
                let amount = if old_is_income {
                    if income == 0 && expense != 0 {
                        expense
                    } else {
                        income
                    }
                } else if expense == 0 && income != 0 {
                    income
                } else {
                    expense
                };
                let (income, expense) = if code.starts_with('0') {
                    (amount, 0)
                } else {
                    (0, amount)
                };
                tx.execute(
                    "UPDATE ledger SET category_code=?,income=?,expense=? WHERE id=?",
                    params![code, income, expense, id],
                )
            }
        } else {
            match owner_id {
                Some(owner_id) => tx.execute(sql, params![code, id, owner_id]),
                None => tx.execute(sql, params![code, id]),
            }
        };
        if matches!(updated, Ok(1)) {
            if let Err(e) = sync_link(&tx, kind, id) {
                return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR);
            }
        }
        match updated {
            Ok(1) => {}
            Ok(0) => return error("선택한 거래를 찾을 수 없습니다.", StatusCode::NOT_FOUND),
            Ok(_) => return error("거래를 한 건씩만 변경할 수 없습니다.", StatusCode::CONFLICT),
            Err(e) => return error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
        }
    }
    match tx.commit() {
        Ok(()) => Json(json!({"ok": true, "count": ids.len()})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}
