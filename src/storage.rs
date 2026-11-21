use chrono::{Local, NaiveDate, TimeZone};
use rusqlite::{Connection, DatabaseName, OpenFlags};
use std::{
    fs,
    os::windows::ffi::OsStrExt,
    path::{Path as FsPath, PathBuf},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use windows::{
    core::PCWSTR,
    Win32::Storage::FileSystem::{MoveFileExW, MoveFileW, MOVEFILE_REPLACE_EXISTING},
};

pub(crate) type Db = Arc<Mutex<Connection>>;
const BACKUP_LIMIT: usize = 15;

pub(crate) fn executable_directory() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let exe = std::env::current_exe()?;
    Ok(exe
        .parent()
        .ok_or("실행 파일의 상위 폴더를 찾을 수 없습니다.")?
        .to_path_buf())
}

pub(crate) fn backup_db(
    db: &Connection,
    directory: &FsPath,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    backup_daily(db, directory, Local::now().date_naive())
}

pub(crate) fn backup_before_import(
    db: &Connection,
    directory: &FsPath,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    backup_import(db, directory, Local::now().date_naive())
}

fn backup_import(
    db: &Connection,
    directory: &FsPath,
    date: NaiveDate,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    publish_backup(
        db,
        directory,
        &format!("cashflow-import-{}.sqlite", date.format("%Y%m%d")),
    )
}

fn backup_daily(
    db: &Connection,
    directory: &FsPath,
    date: NaiveDate,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    publish_backup(
        db,
        directory,
        &format!("cashflow-{}.sqlite", date.format("%Y%m%d")),
    )
}

fn temporary_snapshot(
    db: &Connection,
    directory: &FsPath,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    fs::create_dir_all(directory)?;
    let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let path = directory.join(format!(
        ".cashflow-tmp-{timestamp}-{}.sqlite",
        std::process::id()
    ));
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    if let Err(err) = db.backup(DatabaseName::Main, &path, None) {
        fs::remove_file(&path).map_err(|cleanup| {
            format!("백업 실패: {err}; 불완전한 백업 파일 삭제 실패: {cleanup}")
        })?;
        return Err(err.into());
    }
    Ok(path)
}

fn publish_backup(
    db: &Connection,
    directory: &FsPath,
    name: &str,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let temporary = temporary_snapshot(db, directory)?;
    let path = directory.join(name);
    let from: Vec<u16> = temporary.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let result = unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVEFILE_REPLACE_EXISTING,
        )
    };
    if let Err(err) = result {
        fs::remove_file(&temporary).map_err(|cleanup| {
            format!("백업 파일 교체 실패: {err}; 임시 백업 삭제 실패: {cleanup}")
        })?;
        return Err(err.into());
    }
    prune_backups(directory, &path)?;
    Ok(path)
}

fn backup_date(name: &str) -> Option<NaiveDate> {
    let stem = name.strip_prefix("cashflow-")?.strip_suffix(".sqlite")?;
    if let Ok(date) = NaiveDate::parse_from_str(stem, "%Y-%m-%d") {
        return (date.format("%Y-%m-%d").to_string() == stem).then_some(date);
    }
    let timestamped = stem.strip_prefix("import-").unwrap_or(stem);
    if let Ok(date) = NaiveDate::parse_from_str(timestamped, "%Y%m%d") {
        return (date.format("%Y%m%d").to_string() == timestamped).then_some(date);
    }
    let (nanos, pid) = timestamped.split_once('-')?;
    if nanos.is_empty()
        || pid.is_empty()
        || !nanos.bytes().all(|c| c.is_ascii_digit())
        || !pid.bytes().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let nanos = nanos.parse::<u128>().ok()?;
    let seconds = i64::try_from(nanos / 1_000_000_000).ok()?;
    Local
        .timestamp_opt(seconds, (nanos % 1_000_000_000) as u32)
        .single()
        .map(|date| date.date_naive())
}

fn prune_backups(directory: &FsPath, current: &FsPath) -> Result<(), Box<dyn std::error::Error>> {
    let mut backups = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(date) = name.to_str().and_then(backup_date) else {
            continue;
        };
        if !entry.file_type()?.is_file() {
            continue;
        }
        backups.push((date, entry.metadata()?.modified()?, entry.path()));
    }
    backups.sort();
    let excess = backups.len().saturating_sub(BACKUP_LIMIT);
    for (_, _, path) in backups
        .into_iter()
        .filter(|(_, _, path)| path != current)
        .take(excess)
    {
        fs::remove_file(&path)
            .map_err(|err| format!("오래된 백업 삭제 실패 ({}): {err}", path.display()))?;
    }
    Ok(())
}

pub(crate) fn migrate_legacy_db(
    path: &FsPath,
    legacy: &FsPath,
) -> Result<(), Box<dyn std::error::Error>> {
    if path.try_exists()? || !legacy.try_exists()? {
        return Ok(());
    }
    let parent = path.parent().ok_or("데이터 폴더를 찾을 수 없습니다.")?;
    let source = Connection::open_with_flags(legacy, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    source.busy_timeout(std::time::Duration::from_secs(5))?;
    let temporary = temporary_snapshot(&source, parent)?;
    let from: Vec<u16> = temporary.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let result = unsafe { MoveFileW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr())) };
    if let Err(err) = result {
        std::fs::remove_file(&temporary)?;
        if !path.try_exists()? {
            return Err(err.into());
        }
    }
    Ok(())
}

pub(crate) fn open_db(path: &FsPath) -> Result<Connection, Box<dyn std::error::Error>> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let mut db = Connection::open(path)?;
    db.pragma_update(None, "foreign_keys", "ON")?;
    db.pragma_update(None, "busy_timeout", 5000)?;
    initialize_schema(&mut db)?;
    Ok(db)
}

fn initialize_schema(db: &mut Connection) -> rusqlite::Result<()> {
    let tx = db.transaction()?;
    tx.execute_batch(include_str!("../schema.sql"))?;
    for (table, sql) in [
        (
            "accounts",
            "ALTER TABLE accounts ADD COLUMN sort_order INTEGER NOT NULL DEFAULT 0",
        ),
        (
            "cards",
            "ALTER TABLE cards ADD COLUMN sort_order INTEGER NOT NULL DEFAULT 0",
        ),
    ] {
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name = 'sort_order')",
            [table],
            |row| row.get(0),
        )?;
        if !exists {
            tx.execute(sql, [])?;
        }
    }
    tx.commit()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_order_migration_preserves_data_and_existing_order() -> rusqlite::Result<()> {
        let mut db = Connection::open_in_memory()?;
        db.execute_batch(
            "CREATE TABLE accounts(id INTEGER PRIMARY KEY, name TEXT);
             CREATE TABLE cards(id INTEGER PRIMARY KEY, name TEXT, account_id INTEGER);
             INSERT INTO accounts VALUES(1, 'account');
             INSERT INTO cards VALUES(2, 'card', 1);",
        )?;
        initialize_schema(&mut db)?;
        for (table, expected_name) in [("accounts", "account"), ("cards", "card")] {
            let (name, order): (String, i64) = db.query_row(
                &format!("SELECT name, sort_order FROM {table}"),
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            assert_eq!(name, expected_name);
            assert_eq!(order, 0);
            db.execute(&format!("UPDATE {table} SET sort_order = 7"), [])?;
        }
        initialize_schema(&mut db)?;
        for table in ["accounts", "cards"] {
            let order: i64 =
                db.query_row(&format!("SELECT sort_order FROM {table}"), [], |row| {
                    row.get(0)
                })?;
            assert_eq!(order, 7);
        }

        let mut fresh = Connection::open_in_memory()?;
        initialize_schema(&mut fresh)?;
        fresh.execute("INSERT INTO accounts(id) VALUES(1)", [])?;
        fresh.execute("INSERT INTO cards(id) VALUES(1)", [])?;
        for table in ["accounts", "cards"] {
            let order: i64 =
                fresh.query_row(&format!("SELECT sort_order FROM {table}"), [], |row| {
                    row.get(0)
                })?;
            assert_eq!(order, 0);
        }
        Ok(())
    }

    #[test]
    fn migration_and_backups_preserve_live_data() -> Result<(), Box<dyn std::error::Error>> {
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let root = std::env::temp_dir().join(format!(
            "cash-flow-storage-test-{}-{timestamp}",
            std::process::id()
        ));
        std::fs::create_dir(&root)?;
        let legacy_path = root.join("legacy.sqlite");
        let data_path = root.join("data").join("cashflow.sqlite");
        let legacy = open_db(&legacy_path)?;
        legacy.pragma_update(None, "journal_mode", "WAL")?;
        legacy.execute(
            "INSERT INTO ledger(date, title, income) VALUES('2026-01-01', 'legacy', 42)",
            [],
        )?;

        migrate_legacy_db(&data_path, &legacy_path)?;
        let db = open_db(&data_path)?;
        assert_eq!(
            db.query_row("SELECT income FROM ledger WHERE title='legacy'", [], |r| {
                r.get::<_, i64>(0)
            })?,
            42
        );
        legacy.execute("UPDATE ledger SET income=99 WHERE title='legacy'", [])?;
        migrate_legacy_db(&data_path, &legacy_path)?;
        assert_eq!(
            db.query_row("SELECT income FROM ledger WHERE title='legacy'", [], |r| {
                r.get::<_, i64>(0)
            })?,
            42
        );

        db.pragma_update(None, "journal_mode", "WAL")?;
        db.execute("UPDATE ledger SET income=77 WHERE title='legacy'", [])?;
        let first = backup_db(&db, &root.join("backup"))?;
        let before_import = backup_before_import(&db, &root.join("backup"))?;
        assert!(first.file_name().unwrap().to_string_lossy().len() == 24);
        assert!(before_import
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("cashflow-import-"));
        db.execute("UPDATE ledger SET income=88 WHERE title='legacy'", [])?;
        let second = backup_db(&db, &root.join("backup"))?;
        assert_eq!(first, second);
        for (path, expected) in [(second, 88), (before_import, 77)] {
            let snapshot = Connection::open(path)?;
            assert_eq!(
                snapshot.query_row("SELECT income FROM ledger WHERE title='legacy'", [], |r| {
                    r.get::<_, i64>(0)
                })?,
                expected
            );
        }
        let invalid_directory = root.join("not-a-directory");
        std::fs::write(&invalid_directory, b"")?;
        assert!(backup_db(&db, &invalid_directory).is_err());
        drop(db);
        drop(legacy);
        std::fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn daily_and_import_filenames_update_independently() -> Result<(), Box<dyn std::error::Error>> {
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let root = std::env::temp_dir().join(format!(
            "cash-flow-names-test-{}-{timestamp}",
            std::process::id()
        ));
        fs::create_dir(&root)?;
        let db = Connection::open_in_memory()?;
        db.execute_batch("CREATE TABLE sample(value INTEGER); INSERT INTO sample VALUES(1);")?;
        let date = NaiveDate::from_ymd_opt(2026, 11, 20).unwrap();
        let daily = backup_daily(&db, &root, date)?;
        let import = backup_import(&db, &root, date)?;
        assert_eq!(daily, root.join("cashflow-20261120.sqlite"));
        assert_eq!(import, root.join("cashflow-import-20261120.sqlite"));
        db.execute("UPDATE sample SET value=2", [])?;
        assert_eq!(backup_import(&db, &root, date)?, import);
        db.execute("UPDATE sample SET value=3", [])?;
        assert_eq!(backup_daily(&db, &root, date)?, daily);
        for (path, expected) in [(daily, 3), (import, 2)] {
            let snapshot = Connection::open(path)?;
            assert_eq!(
                snapshot.query_row("SELECT value FROM sample", [], |r| r.get::<_, i64>(0))?,
                expected
            );
        }
        assert_eq!(fs::read_dir(&root)?.count(), 2);
        drop(db);
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn daily_backups_prune_only_recognized_oldest_files() -> Result<(), Box<dyn std::error::Error>>
    {
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let root = std::env::temp_dir().join(format!(
            "cash-flow-retention-test-{}-{timestamp}",
            std::process::id()
        ));
        fs::create_dir(&root)?;
        let db = Connection::open_in_memory()?;
        db.execute_batch("CREATE TABLE sample(value INTEGER); INSERT INTO sample VALUES(42);")?;
        let legacy = root.join("cashflow-1600000000000000000-1.sqlite");
        let import_time = Local
            .with_ymd_and_hms(2026, 10, 10, 12, 0, 0)
            .single()
            .unwrap()
            .timestamp_nanos_opt()
            .unwrap();
        let import = root.join(format!("cashflow-import-{import_time}-1.sqlite"));
        let daily_import = root.join("cashflow-import-20261010.sqlite");
        let old_daily = root.join("cashflow-2026-09-30.sqlite");
        let unrelated = root.join("cashflow-not-a-backup.sqlite");
        fs::write(&legacy, b"old backup")?;
        fs::write(&import, b"pre-import backup")?;
        fs::write(&daily_import, b"new pre-import backup")?;
        fs::write(&old_daily, b"old daily backup")?;
        fs::write(&unrelated, b"keep")?;
        let first = NaiveDate::from_ymd_opt(2026, 10, 1).unwrap();
        for day in 0..16 {
            backup_daily(&db, &root, first + chrono::Duration::days(day))?;
        }
        assert!(!legacy.exists());
        assert!(!old_daily.exists());
        assert!(!root.join("cashflow-20261001.sqlite").exists());
        assert!(!root.join("cashflow-20261002.sqlite").exists());
        assert!(!root.join("cashflow-20261003.sqlite").exists());
        assert!(root.join("cashflow-20261004.sqlite").is_file());
        assert!(root.join("cashflow-20261016.sqlite").is_file());
        assert!(import.is_file());
        assert!(daily_import.is_file());
        assert!(unrelated.is_file());
        let backups = fs::read_dir(&root)?
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_str().and_then(backup_date).is_some())
            .count();
        assert_eq!(backups, BACKUP_LIMIT);
        let snapshot = Connection::open(root.join("cashflow-20261016.sqlite"))?;
        assert_eq!(
            snapshot.query_row("SELECT value FROM sample", [], |r| r.get::<_, i64>(0))?,
            42
        );
        drop(snapshot);
        let current = backup_daily(&db, &root, first - chrono::Duration::days(1))?;
        assert!(current.is_file());
        assert!(!root.join("cashflow-20261004.sqlite").exists());
        drop(db);
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
