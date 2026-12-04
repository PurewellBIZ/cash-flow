use super::{error, lock_db, AppState};
use crate::storage::{backup_before_restore, backup_date, same_file, StoragePaths};
use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    Extension, Json,
};
use chrono::{DateTime, Local};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

#[derive(Serialize)]
struct BackupEntry {
    name: String,
    modified: String,
    size: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BackupSelection {
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RestorePreparation {
    name: String,
    database: String,
}

fn live_path(state: &AppState) -> Result<Option<String>, Response> {
    let db = lock_db(state)?;
    Ok(db.path().filter(|path| !path.is_empty()).map(str::to_owned))
}

pub(super) async fn restore_target(State(state): State<AppState>) -> Response {
    match live_path(&state) {
        Ok(Some(path)) => Json(serde_json::json!({ "database": path })).into_response(),
        Ok(None) => error(
            "현재 데이터베이스 경로를 확인할 수 없습니다.",
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
        Err(response) => response,
    }
}

pub(super) async fn prepare_restore(
    State(state): State<AppState>,
    Extension(paths): Extension<StoragePaths>,
    Json(input): Json<RestorePreparation>,
) -> Response {
    if backup_date(&input.name).is_none() {
        return error("백업 파일명이 올바르지 않습니다.", StatusCode::BAD_REQUEST);
    }
    let db = match lock_db(&state) {
        Ok(db) => db,
        Err(response) => return response,
    };
    let Some(live) = db.path().filter(|path| !path.is_empty()) else {
        return error(
            "현재 데이터베이스 경로를 확인할 수 없습니다.",
            StatusCode::INTERNAL_SERVER_ERROR,
        );
    };
    if input.database != live {
        return error(
            "대상 데이터베이스 경로가 변경되었습니다. 다시 확인해 주세요.",
            StatusCode::CONFLICT,
        );
    }
    if let Err(err) = validate_file(&paths.backup.join(&input.name), Some(live)) {
        return error(format!("백업 검증 실패: {err}"), StatusCode::BAD_REQUEST);
    }
    match backup_before_restore(&db, &paths.backup) {
        Ok(path) => match path.to_str() {
            Some(path) => Json(serde_json::json!({ "snapshot": path })).into_response(),
            None => error(
                "안전 스냅샷은 생성됐지만 경로를 표시할 수 없습니다.",
                StatusCode::INTERNAL_SERVER_ERROR,
            ),
        },
        Err(err) => error(
            format!("안전 스냅샷 생성 실패: {err}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

pub(super) async fn list(
    State(state): State<AppState>,
    Extension(paths): Extension<StoragePaths>,
) -> Response {
    let live = match live_path(&state) {
        Ok(path) => path,
        Err(response) => return response,
    };
    let read = || -> Result<Vec<BackupEntry>, String> {
        let mut entries = Vec::new();
        for entry in fs::read_dir(&paths.backup).map_err(|err| err.to_string())? {
            let entry = entry.map_err(|err| err.to_string())?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if backup_date(&name).is_none()
                || !entry.file_type().map_err(|err| err.to_string())?.is_file()
            {
                continue;
            }
            if let Some(live) = &live {
                if same_file(&entry.path(), Path::new(live))? {
                    continue;
                }
            }
            let metadata = entry.metadata().map_err(|err| err.to_string())?;
            let modified = metadata.modified().map_err(|err| err.to_string())?;
            entries.push((
                modified,
                BackupEntry {
                    name,
                    modified: DateTime::<Local>::from(modified).to_rfc3339(),
                    size: metadata.len(),
                },
            ));
        }
        entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        Ok(entries.into_iter().map(|(_, entry)| entry).collect())
    };
    match read() {
        Ok(entries) => Json(entries).into_response(),
        Err(err) => error(
            format!("백업 목록을 읽을 수 없습니다: {err}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

pub(super) async fn validate(
    State(state): State<AppState>,
    Extension(paths): Extension<StoragePaths>,
    Json(selection): Json<BackupSelection>,
) -> Response {
    if backup_date(&selection.name).is_none() {
        return error("백업 파일명이 올바르지 않습니다.", StatusCode::BAD_REQUEST);
    }
    let live = match live_path(&state) {
        Ok(path) => path,
        Err(response) => return response,
    };
    match validate_file(&paths.backup.join(&selection.name), live.as_deref()) {
        Ok(()) => Json(serde_json::json!({ "ok": true, "name": selection.name })).into_response(),
        Err(err) => error(format!("백업 검증 실패: {err}"), StatusCode::BAD_REQUEST),
    }
}

fn validate_file(path: &Path, live: Option<&str>) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path).map_err(|err| err.to_string())?;
    if !metadata.file_type().is_file() {
        return Err("일반 백업 파일이 아닙니다.".into());
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};
        options
            .share_mode(FILE_SHARE_READ.0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0);
    }
    let _guard = options.open(path).map_err(|err| err.to_string())?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if _guard
            .metadata()
            .map_err(|err| err.to_string())?
            .file_attributes()
            & FILE_ATTRIBUTE_REPARSE_POINT.0
            != 0
        {
            return Err("링크된 백업 파일은 선택할 수 없습니다.".into());
        }
    }
    if let Some(live) = live {
        if same_file(path, Path::new(live))? {
            return Err("사용 중인 데이터베이스는 선택할 수 없습니다.".into());
        }
    }
    let mut wal = path.as_os_str().to_os_string();
    wal.push("-wal");
    match fs::symlink_metadata(wal) {
        Ok(_) => return Err("WAL 파일이 있는 백업은 검증할 수 없습니다.".into()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err.to_string()),
    }
    let path = path.to_str().ok_or("백업 경로를 표시할 수 없습니다.")?;
    let encoded = path
        .as_bytes()
        .iter()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(byte) {
                (*byte as char).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect::<String>();
    let uri = format!("file:{encoded}?immutable=1");
    let db = Connection::open_with_flags(
        uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(|err| err.to_string())?;
    db.execute_batch("PRAGMA trusted_schema=OFF;")
        .map_err(|err| err.to_string())?;
    let mut check = db
        .prepare("PRAGMA integrity_check")
        .map_err(|err| err.to_string())?;
    let mut rows = check.query([]).map_err(|err| err.to_string())?;
    let mut checked = false;
    while let Some(row) = rows.next().map_err(|err| err.to_string())? {
        let result: String = row.get(0).map_err(|err| err.to_string())?;
        if result != "ok" {
            return Err(format!("무결성 검사 오류: {result}"));
        }
        checked = true;
    }
    if !checked {
        return Err("무결성 검사 결과가 없습니다.".into());
    }
    let expected = Connection::open_in_memory().map_err(|err| err.to_string())?;
    expected
        .execute_batch(include_str!("../../schema.sql"))
        .map_err(|err| err.to_string())?;
    let version = |connection: &Connection| -> Result<i64, String> {
        connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|err| err.to_string())
    };
    if version(&db)? != version(&expected)? {
        return Err("데이터베이스 버전이 현재 앱과 다릅니다.".into());
    }
    let mut tables = expected.prepare(
        "SELECT name FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name"
    ).map_err(|err| err.to_string())?;
    let names = tables
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|err| err.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|err| err.to_string())?;
    for name in names {
        let exists: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?)",
                [&name],
                |row| row.get(0),
            )
            .map_err(|err| err.to_string())?;
        if !exists {
            return Err(format!("필수 테이블이 없습니다: {name}"));
        }
        let required = columns(&expected, &name)?;
        let actual = columns(&db, &name)?;
        for (column, definition) in &required {
            if actual.get(column) != Some(definition) {
                return Err(format!(
                    "필수 열이 없거나 호환되지 않습니다: {name}.{column}"
                ));
            }
        }
        for (column, (_, not_null, default, primary_key, hidden)) in &actual {
            if !required.contains_key(column)
                && *not_null
                && default.is_none()
                && *primary_key == 0
                && *hidden == 0
            {
                return Err(format!(
                    "추가 필수 열이 있어 호환되지 않습니다: {name}.{column}"
                ));
            }
        }
        if !unique_indexes(&expected, &name)?.is_subset(&unique_indexes(&db, &name)?) {
            return Err(format!("필수 고유 제약이 없습니다: {name}"));
        }
    }
    Ok(())
}

type Column = (String, bool, Option<String>, i64, i64);
type IndexColumn = (Option<String>, String, bool);

fn unique_indexes(db: &Connection, table: &str) -> Result<BTreeSet<Vec<IndexColumn>>, String> {
    let mut statement = db
        .prepare("SELECT name FROM pragma_index_list(?) WHERE \"unique\"=1 AND partial=0")
        .map_err(|err| err.to_string())?;
    let names = statement
        .query_map([table], |row| row.get::<_, String>(0))
        .map_err(|err| err.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|err| err.to_string())?;
    let mut indexes = BTreeSet::new();
    for name in names {
        let mut statement = db.prepare(
            "SELECT name,coll,\"desc\" FROM pragma_index_xinfo(?) WHERE \"key\"=1 ORDER BY seqno"
        ).map_err(|err| err.to_string())?;
        let columns = statement
            .query_map([name], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .map_err(|err| err.to_string())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|err| err.to_string())?;
        indexes.insert(columns);
    }
    Ok(indexes)
}

fn columns(db: &Connection, table: &str) -> Result<BTreeMap<String, Column>, String> {
    let mut statement = db
        .prepare("SELECT name,type,\"notnull\",dflt_value,pk,hidden FROM pragma_table_xinfo(?)")
        .map_err(|err| err.to_string())?;
    let rows = statement
        .query_map([table], |row| {
            Ok((
                row.get(0)?,
                (
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ),
            ))
        })
        .map_err(|err| err.to_string())?;
    rows.collect::<rusqlite::Result<_>>()
        .map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{atomic::AtomicBool, Arc, Mutex},
        time::{SystemTime, UNIX_EPOCH},
    };

    #[tokio::test]
    async fn restore_preparation_revalidates_and_snapshots_current_data() {
        let root = std::env::temp_dir().join(format!(
            "cash-flow-restore-prepare-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let live = root.join("custom.sqlite");
        let db = crate::storage::open_db(&live).unwrap();
        db.pragma_update(None, "journal_mode", "WAL").unwrap();
        db.execute(
            "INSERT INTO ledger(date,title) VALUES('2026-01-01','백업 대상')",
            [],
        )
        .unwrap();
        let source = crate::storage::backup_manual(&db, &root).unwrap();
        let before = fs::read(&source).unwrap();
        db.execute(
            "INSERT INTO ledger(date,title) VALUES('2026-01-02','현재 데이터')",
            [],
        )
        .unwrap();
        db.execute(
            "UPDATE settings SET setting_value='test-lock' WHERE setting_key='app_password'",
            [],
        )
        .unwrap();
        let database = db.path().unwrap().to_owned();
        let state = AppState {
            db: Arc::new(Mutex::new(db)),
            unlocked: Arc::new(AtomicBool::new(true)),
        };
        let paths = StoragePaths {
            data: root.clone(),
            backup: root.clone(),
        };
        let name = source.file_name().unwrap().to_str().unwrap().to_owned();
        let response = restore_target(State(state.clone())).await;
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap()["database"],
            database
        );
        let response = prepare_restore(
            State(state.clone()),
            Extension(paths.clone()),
            Json(RestorePreparation {
                name: name.clone(),
                database: "wrong".into(),
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let response = prepare_restore(
            State(state.clone()),
            Extension(paths.clone()),
            Json(RestorePreparation {
                name: "..\\cashflow-20261204.sqlite".into(),
                database: database.clone(),
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let response = prepare_restore(
            State(state.clone()),
            Extension(paths.clone()),
            Json(RestorePreparation {
                name: "cashflow-20200101.sqlite".into(),
                database: database.clone(),
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            fs::read_dir(&root)
                .unwrap()
                .filter_map(Result::ok)
                .filter(|entry| entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("cashflow-pre-restore-"))
                .count(),
            0
        );
        let response = prepare_restore(
            State(state.clone()),
            Extension(paths),
            Json(RestorePreparation { name, database }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let snapshot = std::path::PathBuf::from(body["snapshot"].as_str().unwrap());
        assert_ne!(snapshot, source);
        assert!(backup_date(snapshot.file_name().unwrap().to_str().unwrap()).is_none());
        assert_eq!(fs::read(&source).unwrap(), before);
        let copied =
            Connection::open_with_flags(&snapshot, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        assert_eq!(
            copied
                .query_row("SELECT COUNT(*) FROM ledger", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            2
        );
        assert_eq!(
            copied
                .query_row(
                    "SELECT setting_value FROM settings WHERE setting_key='app_password'",
                    [],
                    |row| row.get::<_, String>(0),
                )
                .unwrap(),
            "test-lock"
        );
        drop(copied);
        {
            let db = state.db.lock().unwrap();
            assert_eq!(
                db.query_row("SELECT COUNT(*) FROM ledger", [], |row| row
                    .get::<_, i64>(0))
                    .unwrap(),
                2
            );
            crate::storage::backup_db(&db, &root).unwrap();
        }
        assert!(snapshot.exists());
        drop(state);
        for path in [&source, &snapshot, &live] {
            for suffix in ["-wal", "-shm"] {
                let sidecar = std::path::PathBuf::from(format!("{}{suffix}", path.display()));
                if sidecar.exists() {
                    fs::remove_file(sidecar).unwrap();
                }
            }
        }
        let daily = root.join(format!("cashflow-{}.sqlite", Local::now().format("%Y%m%d")));
        fs::remove_file(daily).unwrap();
        fs::remove_file(source).unwrap();
        fs::remove_file(snapshot).unwrap();
        fs::remove_file(live).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn validates_a_wal_source_snapshot_without_creating_sidecars() {
        let root = std::env::temp_dir().join(format!(
            "cash-flow-wal-validate-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let live = root.join("live.sqlite");
        let db = crate::storage::open_db(&live).unwrap();
        db.pragma_update(None, "journal_mode", "WAL").unwrap();
        db.execute(
            "INSERT INTO ledger(date,title,memo) VALUES('2026-01-01','wal','기록')",
            [],
        )
        .unwrap();
        let backup = crate::storage::backup_manual(&db, &root).unwrap();
        let before = fs::read(&backup).unwrap();
        validate_file(&backup, live.to_str()).unwrap();
        assert_eq!(fs::read(&backup).unwrap(), before);
        assert!(!Path::new(&format!("{}-wal", backup.display())).exists());
        assert!(!Path::new(&format!("{}-shm", backup.display())).exists());
        drop(db);
        fs::remove_file(backup).unwrap();
        fs::remove_file(live).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[tokio::test]
    async fn backup_validation_checks_schema_and_never_changes_original() {
        let root = std::env::temp_dir().join(format!(
            "cash-flow-검증 #%-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let valid = root.join("cashflow-20261204.sqlite");
        let db = Connection::open(&valid).unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        drop(db);
        let before = fs::read(&valid).unwrap();
        validate_file(&valid, None).unwrap();
        assert_eq!(before, fs::read(&valid).unwrap());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        assert!(validate_file(&valid, valid.to_str())
            .unwrap_err()
            .contains("사용 중"));

        let alias = root.join("cashflow-manual-20261204-120000.sqlite");
        fs::hard_link(&valid, &alias).unwrap();
        assert!(validate_file(&alias, valid.to_str())
            .unwrap_err()
            .contains("사용 중"));
        let wal = root.join("cashflow-20261204.sqlite-wal");
        fs::write(&wal, b"keep").unwrap();
        assert!(validate_file(&valid, None).unwrap_err().contains("WAL"));
        assert_eq!(fs::read(&wal).unwrap(), b"keep");
        fs::remove_file(wal).unwrap();
        fs::remove_file(alias).unwrap();

        let bad = root.join("cashflow-20261203.sqlite");
        fs::copy(&valid, &bad).unwrap();
        let db = Connection::open(&bad).unwrap();
        db.execute_batch("PRAGMA user_version=2").unwrap();
        drop(db);
        assert!(validate_file(&bad, None).unwrap_err().contains("버전"));
        let db = Connection::open(&bad).unwrap();
        db.execute_batch("PRAGMA user_version=1; DROP TABLE ledger")
            .unwrap();
        drop(db);
        assert!(validate_file(&bad, None)
            .unwrap_err()
            .contains("필수 테이블"));
        fs::copy(&valid, &bad).unwrap();
        let db = Connection::open(&bad).unwrap();
        db.execute_batch(
            "DROP TABLE item_templates; CREATE TABLE item_templates(id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL);",
        ).unwrap();
        drop(db);
        assert!(validate_file(&bad, None).unwrap_err().contains("고유 제약"));
        fs::copy(&valid, &bad).unwrap();
        let db = Connection::open(&bad).unwrap();
        db.execute_batch("ALTER TABLE ledger ADD COLUMN required_extra TEXT NOT NULL")
            .unwrap();
        drop(db);
        assert!(validate_file(&bad, None)
            .unwrap_err()
            .contains("추가 필수 열"));
        fs::write(&bad, b"not sqlite").unwrap();
        assert!(validate_file(&bad, None).is_err());
        assert_eq!(before, fs::read(&valid).unwrap());

        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        let state = AppState {
            db: Arc::new(Mutex::new(db)),
            unlocked: Arc::new(AtomicBool::new(true)),
        };
        let paths = StoragePaths {
            data: root.clone(),
            backup: root.clone(),
        };
        let unrelated = root.join("unrelated.sqlite");
        fs::write(&unrelated, b"keep").unwrap();
        let old_time = std::fs::FileTimes::new()
            .set_modified(UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000));
        fs::OpenOptions::new()
            .write(true)
            .open(&valid)
            .unwrap()
            .set_times(old_time)
            .unwrap();
        let response = validate(
            State(state.clone()),
            Extension(paths.clone()),
            Json(BackupSelection {
                name: "..\\cashflow-20261204.sqlite".into(),
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let response = list(State(state), Extension(paths)).await;
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let listed: Vec<serde_json::Value> = serde_json::from_slice(&body).unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0]["name"], "cashflow-20261203.sqlite");
        assert_eq!(listed[1]["name"], "cashflow-20261204.sqlite");
        assert_eq!(listed[1]["size"].as_u64().unwrap(), before.len() as u64);

        let live_state = AppState {
            db: Arc::new(Mutex::new(Connection::open(&valid).unwrap())),
            unlocked: Arc::new(AtomicBool::new(true)),
        };
        let paths = StoragePaths {
            data: root.clone(),
            backup: root.clone(),
        };
        let response = list(State(live_state), Extension(paths)).await;
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let listed: Vec<serde_json::Value> = serde_json::from_slice(&body).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["name"], "cashflow-20261203.sqlite");

        fs::remove_file(valid).unwrap();
        fs::remove_file(bad).unwrap();
        fs::remove_file(unrelated).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
