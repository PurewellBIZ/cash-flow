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
                "SELECT c.code,c.name,COUNT(l.id) FROM categories c
             LEFT JOIN ledger l ON l.category_code=c.code
             WHERE substr(c.code,1,1)=? GROUP BY c.code,c.name ORDER BY c.code",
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
    };
    match result.and_then(|_| tx.commit()) {
        Ok(_) => Json(json!({"ok": true})).into_response(),
        Err(e) => error(e.to_string(), StatusCode::CONFLICT),
    }
}
