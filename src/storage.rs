use chrono::{FixedOffset, Local, NaiveDate, NaiveDateTime, Utc};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Transaction, MAIN_DB};
use serde::Deserialize;
#[cfg(windows)]
use std::os::windows::{ffi::OsStrExt, io::AsRawHandle};
use std::{
    fs,
    path::{Path as FsPath, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{SystemTime, UNIX_EPOCH},
};
#[cfg(windows)]
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, HANDLE},
        Storage::FileSystem::{
            GetFileInformationByHandle, MoveFileExW, MoveFileW, BY_HANDLE_FILE_INFORMATION,
            MOVEFILE_REPLACE_EXISTING,
        },
    },
};

#[path = "migrations.rs"]
mod migrations;

pub(crate) type Db = Arc<Mutex<Connection>>;

#[cfg(windows)]
pub(crate) fn same_file(first: &FsPath, second: &FsPath) -> Result<bool, String> {
    let identity = |path: &FsPath| -> Result<(u32, u32, u32), String> {
        let file = fs::File::open(path).map_err(|err| err.to_string())?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        unsafe {
            GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info)
                .map_err(|err| err.to_string())?;
        }
        Ok((
            info.dwVolumeSerialNumber,
            info.nFileIndexHigh,
            info.nFileIndexLow,
        ))
    };
    Ok(identity(first)? == identity(second)?)
}

#[cfg(not(windows))]
pub(crate) fn same_file(first: &FsPath, second: &FsPath) -> Result<bool, String> {
    use std::os::unix::fs::MetadataExt;
    let first = fs::metadata(first).map_err(|err| err.to_string())?;
    let second = fs::metadata(second).map_err(|err| err.to_string())?;
    Ok((first.dev(), first.ino()) == (second.dev(), second.ino()))
}

pub(crate) fn parse_backup_retention_days(value: &str) -> Option<u32> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse::<u32>().ok().filter(|days| *days > 0)
}

pub(crate) struct ApplicationDirectories {
    pub(crate) data: PathBuf,
    pub(crate) backup: PathBuf,
    previous_installed_data: Option<PathBuf>,
}

#[derive(Clone)]
pub(crate) struct StoragePaths {
    pub(crate) data: PathBuf,
    pub(crate) backup: PathBuf,
    pub(crate) session_backup_created: Arc<AtomicBool>,
}

impl StoragePaths {
    pub(crate) fn new(
        db_path: &FsPath,
        backup: &FsPath,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let db_path = std::path::absolute(db_path)?;
        let data = db_path
            .parent()
            .ok_or("데이터 파일의 상위 폴더를 찾을 수 없습니다.")?
            .to_path_buf();
        Ok(Self {
            data,
            backup: std::path::absolute(backup)?,
            session_backup_created: Arc::new(AtomicBool::new(false)),
        })
    }
}

pub(crate) fn explorer_directory(path: &FsPath) -> Result<String, Box<dyn std::error::Error>> {
    let path = fs::canonicalize(path)?;
    if !path.is_dir() {
        return Err(format!("폴더가 아닙니다: {}", path.display()).into());
    }
    let text = path.to_str().ok_or("폴더 경로를 표시할 수 없습니다.")?;
    if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
        Ok(format!(r"\\{unc}"))
    } else if let Some(disk) = text
        .strip_prefix(r"\\?\")
        .filter(|p| p.as_bytes().get(1) == Some(&b':') && p.as_bytes().get(2) == Some(&b'\\'))
    {
        Ok(disk.to_owned())
    } else {
        Ok(text.to_owned())
    }
}

pub(crate) fn application_directories(
    executable: &FsPath,
) -> Result<ApplicationDirectories, Box<dyn std::error::Error>> {
    #[cfg(not(windows))]
    {
        let _ = executable;
        let local = dirs::data_local_dir().ok_or("로컬 데이터 폴더를 찾을 수 없습니다.")?;
        return Ok(user_directories(&local));
    }

    #[cfg(windows)]
    {
        let path = executable.join("cash-flow.ini");
        let config = match fs::read_to_string(&path) {
            Ok(config) => config,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(ApplicationDirectories {
                    data: executable.join("data"),
                    backup: executable.join("backup"),
                    previous_installed_data: None,
                });
            }
            Err(error) => {
                return Err(format!("설정 파일 읽기 실패 ({}): {error}", path.display()).into())
            }
        };
        let local = dirs::data_local_dir();
        let (data, backup, _installed) = parse_application_directories(&config, local.as_deref())
            .map_err(|error| format!("설정 파일 오류 ({}): {error}", path.display()))?;
        Ok(ApplicationDirectories {
            data,
            backup,
            previous_installed_data: None,
        })
    }
}

#[cfg(not(windows))]
fn user_directories(local: &FsPath) -> ApplicationDirectories {
    let root = local.join("cash-flow");
    ApplicationDirectories {
        data: root.join("data"),
        backup: root.join("backup"),
        previous_installed_data: None,
    }
}

#[cfg(windows)]
fn parse_application_directories(
    config: &str,
    local_data: Option<&FsPath>,
) -> Result<(PathBuf, PathBuf, bool), String> {
    let mut in_main = false;
    let mut main_seen = false;
    let (mut method, mut data, mut backup) = (None, None, None);
    for line in config.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_main = line[1..line.len() - 1].trim().eq_ignore_ascii_case("main");
            if in_main && std::mem::replace(&mut main_seen, true) {
                return Err("[main] 섹션이 중복됐습니다.".into());
            }
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| format!("잘못된 설정: {line}"))?;
        if !in_main {
            continue;
        }
        let target = match key.trim() {
            "install_method" => &mut method,
            "data_path" => &mut data,
            "backup_path" => &mut backup,
            _ => continue,
        };
        let value = value.trim();
        if value.is_empty() || target.replace(value).is_some() {
            return Err(format!("설정이 비어 있거나 중복됐습니다: {}", key.trim()));
        }
    }
    let method = method.ok_or("[main] install_method가 없습니다.")?;
    let path = |value: Option<&str>, name: &str| -> Result<PathBuf, String> {
        let value = value.ok_or_else(|| format!("[main] {name}가 없습니다."))?;
        let path = if let Some(suffix) = value.strip_prefix("%LOCALDATA%") {
            if !suffix.is_empty() && !suffix.starts_with('\\') && !suffix.starts_with('/') {
                return Err(format!(
                    "{name}: %LOCALDATA% 뒤에는 경로 구분자가 필요합니다."
                ));
            }
            let local = local_data.ok_or("로컬 데이터 폴더를 찾을 수 없습니다.")?;
            local.join(suffix.trim_start_matches(['\\', '/']))
        } else {
            PathBuf::from(value)
        };
        if !path.is_absolute() || value.contains('%') && !value.starts_with("%LOCALDATA%") {
            return Err(format!(
                "{name}: 절대 경로 또는 %LOCALDATA% 경로가 필요합니다."
            ));
        }
        if value
            .strip_prefix("%LOCALDATA%")
            .is_some_and(|suffix| suffix.contains('%'))
        {
            return Err(format!("{name}: 알 수 없는 환경 변수가 있습니다."));
        }
        Ok(path)
    };
    Ok((
        path(data, "data_path")?,
        path(backup, "backup_path")?,
        method == "[misx]",
    ))
}

pub(crate) fn executable_directory() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let exe = std::env::current_exe()?;
    Ok(exe
        .parent()
        .ok_or("실행 파일의 상위 폴더를 찾을 수 없습니다.")?
        .to_path_buf())
}

pub(crate) fn application_db_path(
    directories: &ApplicationDirectories,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let override_path = std::env::var_os("CASHFLOW_DB_PATH");
    #[cfg(windows)]
    let legacy: Option<PathBuf> = None;
    #[cfg(not(windows))]
    let legacy: Option<PathBuf> = None;
    resolve_db_path(
        &directories.data,
        override_path,
        directories.previous_installed_data.as_deref(),
        legacy.as_deref(),
    )
}

fn resolve_db_path(
    data_directory: &FsPath,
    override_path: Option<std::ffi::OsString>,
    previous_installed_data: Option<&FsPath>,
    legacy: Option<&FsPath>,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    if let Some(path) = override_path {
        if path.is_empty() {
            return Err("CASHFLOW_DB_PATH가 비어 있습니다.".into());
        }
        return Ok(PathBuf::from(path));
    }
    let path = data_directory.join("cashflow.sqlite");
    if let Some(previous) = previous_installed_data {
        migrate_legacy_db(&path, previous)
            .map_err(|err| format!("기존 설치판 데이터 복사 실패: {err}"))?;
    }
    if let Some(legacy) = legacy {
        migrate_legacy_db(&path, legacy).map_err(|err| format!("기존 데이터 복사 실패: {err}"))?;
    }
    Ok(path)
}

pub(crate) fn backup_db(
    db: &Connection,
    directory: &FsPath,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    backup_daily(db, directory, Local::now().naive_local())
}

pub(crate) fn backup_manual(
    db: &Connection,
    directory: &FsPath,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    backup_manual_at(db, directory, Local::now().naive_local())
}

fn backup_manual_at(
    db: &Connection,
    directory: &FsPath,
    now: NaiveDateTime,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    backup_daily(db, directory, now)
}

pub(crate) fn backup_before_restore(
    db: &Connection,
    directory: &FsPath,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let prefix = format!("{}-restore", Local::now().format("%Y%m%d_%H%M"));
    unique_snapshot(db, directory, &prefix)
}

fn unique_snapshot(
    db: &Connection,
    directory: &FsPath,
    prefix: &str,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    fs::create_dir_all(directory)?;
    let temporary = temporary_snapshot(db, directory)?;
    let mut index = 1u32;
    let published = loop {
        let suffix = if index == 1 {
            String::new()
        } else {
            format!("-{index}")
        };
        let folder = directory.join(format!("{prefix}{suffix}"));
        match fs::create_dir(&folder) {
            Ok(()) => break Ok(folder.join("cashflow.sqlite")),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                match index.checked_add(1) {
                    Some(next) => index = next,
                    None => break Err("백업 파일명을 생성할 수 없습니다.".to_owned()),
                }
            }
            Err(err) => break Err(err.to_string()),
        }
    };
    let path = match published {
        Ok(path) => path,
        Err(err) => {
            fs::remove_file(&temporary).map_err(|cleanup| {
                format!("백업 저장 실패: {err}; 임시 백업 삭제 실패: {cleanup}")
            })?;
            return Err(format!("백업 저장 실패: {err}").into());
        }
    };
    match publish_new_backup(&temporary, &path) {
        Ok(true) => {}
        Ok(false) => {
            fs::remove_file(&temporary)?;
            fs::remove_dir(path.parent().expect("backup path has parent"))?;
            return Err("백업 파일이 이미 존재합니다.".into());
        }
        Err(err) => {
            fs::remove_file(&temporary).map_err(|cleanup| {
                format!("백업 저장 실패: {err}; 임시 백업 삭제 실패: {cleanup}")
            })?;
            let _ = fs::remove_dir(path.parent().expect("backup path has parent"));
            return Err(format!("백업 저장 실패: {err}").into());
        }
    }
    #[cfg(not(windows))]
    fs::remove_file(&temporary).map_err(|err| {
        format!(
            "백업 생성됨 ({}); 임시 백업 삭제 실패: {err}",
            path.display()
        )
    })?;
    Ok(path)
}

#[cfg(windows)]
fn publish_new_backup(from: &FsPath, to: &FsPath) -> Result<bool, Box<dyn std::error::Error>> {
    let from: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    match unsafe { MoveFileW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr())) } {
        Ok(()) => Ok(true),
        Err(err)
            if [
                ERROR_FILE_EXISTS.to_hresult(),
                ERROR_ALREADY_EXISTS.to_hresult(),
            ]
            .contains(&err.code()) =>
        {
            Ok(false)
        }
        Err(err) => Err(err.into()),
    }
}

#[cfg(not(windows))]
fn publish_new_backup(from: &FsPath, to: &FsPath) -> Result<bool, Box<dyn std::error::Error>> {
    match fs::hard_link(from, to) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(err) => Err(err.into()),
    }
}

#[allow(dead_code)]
pub(crate) fn backup_before_import(
    db: &Connection,
    directory: &FsPath,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    backup_import(db, directory, Local::now().naive_local())
}

fn backup_import(
    db: &Connection,
    directory: &FsPath,
    now: NaiveDateTime,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    publish_backup(
        db,
        directory,
        &format!("{}-import", now.format("%Y%m%d_%H%M")),
        now.date(),
    )
}

fn backup_daily(
    db: &Connection,
    directory: &FsPath,
    now: NaiveDateTime,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    publish_backup(
        db,
        directory,
        &now.format("%Y%m%d_%H%M").to_string(),
        now.date(),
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
    if let Err(err) = db.backup(MAIN_DB, &path, rusqlite::backup::NO_PROGRESS) {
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
    folder: &str,
    date: NaiveDate,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let days = backup_retention_days(db)?;
    let live_db = db
        .path()
        .filter(|path| !path.is_empty())
        .map(fs::canonicalize)
        .transpose()?;
    fs::create_dir_all(directory)?;
    let target_directory = directory.join(folder);
    match fs::create_dir(&target_directory) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            let metadata = fs::symlink_metadata(&target_directory)?;
            if !metadata.file_type().is_dir() {
                return Err("백업 폴더 경로가 디렉터리가 아닙니다.".into());
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
                if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
                    return Err("링크된 백업 폴더에는 저장할 수 없습니다.".into());
                }
            }
        }
        Err(err) => return Err(err.into()),
    }
    let path = target_directory.join("cashflow.sqlite");
    if let Some(live_db) = &live_db {
        if path.try_exists()? && fs::canonicalize(&path)? == *live_db {
            return Err("백업 경로가 사용 중인 데이터베이스와 같습니다.".into());
        }
    }
    let temporary = temporary_snapshot(db, directory)?;
    let result = replace_backup(&temporary, &path);
    if let Err(err) = result {
        fs::remove_file(&temporary).map_err(|cleanup| {
            format!("백업 파일 교체 실패: {err}; 임시 백업 삭제 실패: {cleanup}")
        })?;
        return Err(err.into());
    }
    prune_backups(directory, &path, live_db.as_deref(), date, days)?;
    Ok(path)
}

fn backup_retention_days(db: &Connection) -> Result<u32, Box<dyn std::error::Error>> {
    let value: String = db.query_row(
        "SELECT setting_value FROM settings WHERE setting_key='backup_retention_days'",
        [],
        |row| row.get(0),
    )?;
    parse_backup_retention_days(&value)
        .ok_or_else(|| "백업 보관 일수 설정이 올바르지 않습니다.".into())
}

#[cfg(windows)]
fn replace_backup(from: &FsPath, to: &FsPath) -> Result<(), Box<dyn std::error::Error>> {
    let from: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVEFILE_REPLACE_EXISTING,
        )?
    };
    Ok(())
}

#[cfg(not(windows))]
fn replace_backup(from: &FsPath, to: &FsPath) -> Result<(), Box<dyn std::error::Error>> {
    fs::rename(from, to)?;
    Ok(())
}

pub(crate) fn backup_date(name: &str) -> Option<NaiveDate> {
    let timestamp = name.strip_suffix("-import").unwrap_or(name);
    let parsed = NaiveDateTime::parse_from_str(timestamp, "%Y%m%d_%H%M").ok()?;
    (parsed.format("%Y%m%d_%H%M").to_string() == timestamp).then_some(parsed.date())
}

fn prune_backups(
    directory: &FsPath,
    current: &FsPath,
    live_db: Option<&FsPath>,
    today: NaiveDate,
    days: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(date) = name.to_str().and_then(backup_date) else {
            continue;
        };
        if !entry.file_type()?.is_dir()
            || today.signed_duration_since(date).num_days() < i64::from(days)
        {
            continue;
        }
        let path = entry.path().join("cashflow.sqlite");
        if !path.is_file() || path == current {
            continue;
        }
        if let Some(live_db) = live_db {
            if fs::canonicalize(&path)? == live_db {
                continue;
            }
        }
        fs::remove_file(&path)
            .map_err(|err| format!("오래된 백업 삭제 실패 ({}): {err}", path.display()))?;
        if fs::read_dir(entry.path())?.next().transpose()?.is_none() {
            fs::remove_dir(entry.path())?;
        }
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
    publish_migration(&temporary, path)
}

#[cfg(windows)]
fn publish_migration(temporary: &FsPath, path: &FsPath) -> Result<(), Box<dyn std::error::Error>> {
    let from: Vec<u16> = temporary.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    if let Err(err) = unsafe { MoveFileW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr())) } {
        std::fs::remove_file(&temporary).map_err(|cleanup| {
            format!("기존 데이터 복사 실패: {err}; 임시 파일 삭제 실패: {cleanup}")
        })?;
        if !path.try_exists()? {
            return Err(err.into());
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn publish_migration(temporary: &FsPath, path: &FsPath) -> Result<(), Box<dyn std::error::Error>> {
    if let Err(err) = fs::hard_link(temporary, path) {
        fs::remove_file(temporary).map_err(|cleanup| {
            format!("기존 데이터 복사 실패: {err}; 임시 파일 삭제 실패: {cleanup}")
        })?;
        if err.kind() == std::io::ErrorKind::AlreadyExists && path.try_exists()? {
            return Ok(());
        }
        return Err(err.into());
    }
    fs::remove_file(temporary).map_err(|err| {
        format!(
            "기존 데이터 복사 후 임시 파일 삭제 실패 ({}): {err}",
            temporary.display()
        )
    })?;
    Ok(())
}

pub(crate) fn open_db(path: &FsPath) -> Result<Connection, Box<dyn std::error::Error>> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let new_database = if path.try_exists()? {
        false
    } else {
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
        {
            Ok(_) => true,
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(err) => return Err(err.into()),
        }
    };
    let mut db = Connection::open(path)?;
    db.pragma_update(None, "foreign_keys", "ON")?;
    db.pragma_update(None, "busy_timeout", 5000)?;
    initialize_schema(&mut db, new_database)?;
    Ok(db)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DefaultTemplates {
    bank_templates: Vec<String>,
    card_company_templates: Vec<String>,
    categories: Vec<DefaultCategoryGroup>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DefaultCategoryGroup {
    code: String,
    group: String,
    subcategories: Vec<DefaultCategory>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DefaultCategory {
    code: String,
    name: String,
}

const DEFAULT_HOLIDAYS: &[(&str, &str)] =
    include!(concat!(env!("OUT_DIR"), "/default_holidays.rs"));

fn current_app_version() -> Result<String, Box<dyn std::error::Error>> {
    let timestamp = env!("CASHFLOW_BUILD_TIMESTAMP").parse::<i64>()?;
    let date = chrono::DateTime::<chrono::Utc>::from_timestamp(timestamp, 0)
        .ok_or_else(|| std::io::Error::other("빌드 날짜가 올바르지 않습니다."))?;
    Ok(format!(
        "{}-{}",
        env!("CASHFLOW_VERSION"),
        date.format("%Y-%m-%d")
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HolidayRecord {
    pub(crate) holiday_date: String,
    pub(crate) name: String,
    #[serde(rename = "type")]
    pub(crate) kind: String,
    pub(crate) is_holiday: i64,
    pub(crate) lunar: i64,
    pub(crate) source: String,
}

pub(crate) fn replace_holidays(
    db: &mut Connection,
    paths: &StoragePaths,
    years: &[i32],
    holidays: &[HolidayRecord],
) -> Result<(usize, usize), Box<dyn std::error::Error>> {
    if years.is_empty() {
        return Ok((0, 0));
    }
    if !paths.session_backup_created.load(Ordering::Acquire) {
        backup_db(db, &paths.backup).map_err(|err| format!("달력 업데이트 전 백업 실패: {err}"))?;
        paths.session_backup_created.store(true, Ordering::Release);
    }
    let tx = db.transaction()?;
    let mut deleted = 0usize;
    for year in years {
        deleted += tx.execute(
            "DELETE FROM holidays WHERE substr(holiday_date,1,4)=?1",
            rusqlite::params![year.to_string()],
        )?;
    }
    let inserted = insert_holidays(&tx, holidays)?;
    let kst = Utc::now()
        .with_timezone(&FixedOffset::east_opt(9 * 3600).expect("KST offset is valid"))
        .format("%Y-%m-%d %H:%M:%S+09:00")
        .to_string();
    tx.execute(
        "INSERT INTO settings(setting_key,setting_value,updated_at)
         VALUES('holiday_last_updated',?1,CURRENT_TIMESTAMP)
         ON CONFLICT(setting_key) DO UPDATE
         SET setting_value=excluded.setting_value,updated_at=CURRENT_TIMESTAMP",
        params![kst],
    )?;
    tx.commit()?;
    Ok((inserted, deleted))
}

fn parse_holidays(
    filename: &str,
    json: &str,
    require_matching_year: bool,
) -> Result<Vec<HolidayRecord>, Box<dyn std::error::Error>> {
    let holidays: Vec<HolidayRecord> =
        serde_json::from_str(json).map_err(|err| format!("{filename} 읽기 실패: {err}"))?;
    for holiday in &holidays {
        let date = NaiveDate::parse_from_str(&holiday.holiday_date, "%Y-%m-%d")
            .map_err(|err| format!("{filename} 날짜 오류: {err}"))?;
        if date.format("%Y-%m-%d").to_string() != holiday.holiday_date
            || (require_matching_year
                && filename.strip_suffix(".json") != holiday.holiday_date.get(..4))
        {
            return Err(format!("{filename} 날짜 오류: {}", holiday.holiday_date).into());
        }
        if !matches!(
            holiday.kind.as_str(),
            "public" | "substitute" | "temporary" | "anniversary"
        ) || !matches!(holiday.is_holiday, 0 | 1)
            || !matches!(holiday.lunar, 0 | 1)
        {
            return Err(format!(
                "{filename} 휴일 유형 또는 여부가 올바르지 않습니다: {}",
                holiday.name
            )
            .into());
        }
    }
    Ok(holidays)
}

fn insert_holidays(
    tx: &Transaction<'_>,
    holidays: &[HolidayRecord],
) -> Result<usize, Box<dyn std::error::Error>> {
    let mut stmt = tx.prepare(
        "INSERT INTO holidays(holiday_date, name, type, is_holiday, lunar, source)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(holiday_date, name) DO NOTHING",
    )?;
    let mut inserted = 0;
    for holiday in holidays {
        inserted += stmt.execute(rusqlite::params![
            holiday.holiday_date,
            holiday.name,
            holiday.kind,
            holiday.is_holiday,
            holiday.lunar,
            holiday.source
        ])?;
    }
    Ok(inserted)
}

fn seed_default_holidays(
    tx: &Transaction<'_>,
    files: &[(&str, &str)],
) -> Result<(), Box<dyn std::error::Error>> {
    for (filename, json) in files {
        insert_holidays(tx, &parse_holidays(filename, json, true)?)?;
    }
    Ok(())
}

pub(crate) fn seed_default_templates(
    tx: &Transaction<'_>,
    banks: bool,
    card_companies: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let defaults: DefaultTemplates =
        serde_json::from_str(include_str!("../defaults/templates.json"))
            .map_err(|err| format!("기본 템플릿을 읽지 못했습니다: {err}"))?;
    for (enabled, values, sql) in [
        (
            banks,
            defaults.bank_templates,
            "INSERT INTO bank_templates(title) VALUES(?) ON CONFLICT(title) DO NOTHING",
        ),
        (
            card_companies,
            defaults.card_company_templates,
            "INSERT INTO card_company_templates(title) VALUES(?) ON CONFLICT(title) DO NOTHING",
        ),
    ] {
        if !enabled {
            continue;
        }
        let mut stmt = tx.prepare(sql)?;
        for value in values {
            let title = value.trim();
            if title.is_empty() || title.chars().count() > 100 {
                return Err("기본 템플릿 이름은 1~100자여야 합니다.".into());
            }
            stmt.execute([title])?;
        }
    }
    Ok(())
}

fn seed_default_categories(
    tx: &Transaction<'_>,
    groups: &[DefaultCategoryGroup],
) -> Result<(), Box<dyn std::error::Error>> {
    let valid_code = |code: &str| {
        code.len() == 1
            && code
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    };
    let valid_name = |name: &str| !name.trim().is_empty() && name.trim().chars().count() <= 50;
    for group in groups {
        if !valid_code(&group.code) || !valid_name(&group.group) {
            return Err("기본 대분류의 코드 또는 이름이 올바르지 않습니다.".into());
        }
        tx.execute(
            "INSERT INTO category_groups(code,name) VALUES(?1,?2)",
            rusqlite::params![group.code, group.group.trim()],
        )?;
        for category in &group.subcategories {
            if !valid_code(&category.code) || !valid_name(&category.name) {
                return Err("기본 소분류의 코드 또는 이름이 올바르지 않습니다.".into());
            }
            tx.execute(
                "INSERT INTO categories(code,name) VALUES(?1,?2)",
                rusqlite::params![
                    format!("{}{}", group.code, category.code),
                    category.name.trim()
                ],
            )?;
        }
    }
    Ok(())
}

fn initialize_schema(
    db: &mut Connection,
    new_database: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let foreign_keys: bool = db.pragma_query_value(None, "foreign_keys", |row| row.get(0))?;
    db.pragma_update(None, "foreign_keys", false)?;
    let result = apply_schema(db, new_database);
    db.pragma_update(None, "foreign_keys", foreign_keys)?;
    result
}

fn apply_schema(db: &mut Connection, new_database: bool) -> Result<(), Box<dyn std::error::Error>> {
    let app_version = current_app_version()?;
    let tx = db.transaction()?;
    let previous_version: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    migrations::migrate(&tx)?;
    let table_exists = |name| -> rusqlite::Result<bool> {
        tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)",
            [name],
            |row| row.get(0),
        )
    };
    let bank_templates_exist = table_exists("bank_templates")?;
    let card_templates_exist = table_exists("card_company_templates")?;
    let holidays_exist = table_exists("holidays")?;
    tx.execute_batch(include_str!("../schema.sql"))?;
    if new_database {
        let defaults: DefaultTemplates =
            serde_json::from_str(include_str!("../defaults/templates.json"))
                .map_err(|err| format!("기본 템플릿을 읽지 못했습니다: {err}"))?;
        seed_default_categories(&tx, &defaults.categories)?;
    }
    if !bank_templates_exist || !card_templates_exist {
        seed_default_templates(&tx, !bank_templates_exist, !card_templates_exist)?;
    }
    let current_version: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let previous_app_version = tx
        .query_row(
            "SELECT setting_value FROM settings WHERE setting_key='last_app_version'",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    let app_version_changed = previous_app_version.as_deref() != Some(app_version.as_str());
    if !holidays_exist || previous_version < current_version || app_version_changed {
        seed_default_holidays(&tx, DEFAULT_HOLIDAYS)?;
    }
    if app_version_changed {
        tx.execute(
            "INSERT INTO settings(setting_key,setting_value) VALUES('last_app_version',?1)
             ON CONFLICT(setting_key) DO UPDATE SET
                setting_value=excluded.setting_value,updated_at=CURRENT_TIMESTAMP",
            [&app_version],
        )?;
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(date: NaiveDate) -> NaiveDateTime {
        date.and_hms_opt(0, 0, 0).unwrap()
    }

    #[test]
    fn version_one_migration_preserves_data_and_matches_recurring_schema(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut db = Connection::open_in_memory()?;
        db.execute_batch(include_str!("../schema.sql"))?;
        db.execute_batch(
            "DROP TABLE category_budgets;
             DROP TABLE recurring_runs;
             DROP TABLE recurring_rules;
             ALTER TABLE ledger DROP COLUMN transaction_date;
             INSERT INTO ledger(date,title,expense) VALUES('2026-01-02','ledger',20);
             INSERT INTO account_entries(account_id,date,title,transaction_date)
                 VALUES(1,'2026-01-02','entry','2026-01-01');
             PRAGMA user_version=1;",
        )?;
        initialize_schema(&mut db, false)?;
        assert_eq!(
            db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))?,
            3
        );
        assert_eq!(
            db.query_row(
                "SELECT title,expense,transaction_date FROM ledger",
                [],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                }
            )?,
            ("ledger".into(), 20, None)
        );
        assert_eq!(
            db.query_row("SELECT transaction_date FROM account_entries", [], |r| {
                r.get::<_, String>(0)
            })?,
            "2026-01-01"
        );

        let fresh = Connection::open_in_memory()?;
        fresh.execute_batch(include_str!("../schema.sql"))?;
        for name in [
            "recurring_rules",
            "recurring_runs",
            "recurring_rules_order",
            "recurring_runs_period",
            "category_budgets",
            "category_budgets_month",
        ] {
            let sql = |connection: &Connection| -> rusqlite::Result<String> {
                connection.query_row("SELECT sql FROM sqlite_master WHERE name=?1", [name], |r| {
                    r.get(0)
                })
            };
            let normalize = |sql: String| {
                sql.split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .replace(" (", "(")
                    .replace("( ", "(")
                    .replace(" )", ")")
            };
            assert_eq!(normalize(sql(&db)?), normalize(sql(&fresh)?), "{name}");
        }
        db.execute_batch(
            "INSERT INTO recurring_rules(frequency,anchor_month,execution_type,execution_day,target_type,title,amount,category_code)
             VALUES('monthly','2026-01','day',1,'ledger','rent',10,'101');
             INSERT INTO recurring_runs(rule_id,occurrence_date,status) VALUES(1,'2026-01-01','applied');",
        )?;
        initialize_schema(&mut db, false)?;
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM recurring_runs", [], |r| r
                .get::<_, i64>(0))?,
            1
        );
        Ok(())
    }

    #[test]
    fn version_two_adds_business_day_adjustment_once_without_losing_rules(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut db = Connection::open_in_memory()?;
        db.execute_batch(include_str!("../schema.sql"))?;
        db.execute_batch(
            "PRAGMA user_version=2;\n             ALTER TABLE recurring_rules DROP COLUMN business_day_adjustment;
             INSERT INTO recurring_rules(frequency,anchor_month,execution_type,execution_day,target_type,title,amount,category_code)
             VALUES('monthly','2026-01','day',1,'ledger','급여',10,'01');",
        )?;
        initialize_schema(&mut db, false)?;
        assert_eq!(
            db.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))?,
            3
        );
        assert_eq!(
            db.query_row(
                "SELECT business_day_adjustment FROM recurring_rules",
                [],
                |row| row.get::<_, String>(0)
            )?,
            "none"
        );
        db.execute(
            "UPDATE recurring_rules SET business_day_adjustment='previous'",
            [],
        )?;
        initialize_schema(&mut db, false)?;
        assert_eq!(
            db.query_row(
                "SELECT business_day_adjustment FROM recurring_rules",
                [],
                |row| row.get::<_, String>(0)
            )?,
            "previous"
        );
        Ok(())
    }

    #[test]
    fn migration_failure_and_newer_version_leave_database_unchanged(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut db = Connection::open_in_memory()?;
        db.execute_batch(
            "CREATE TABLE ledger(id INTEGER PRIMARY KEY, title TEXT);
             INSERT INTO ledger VALUES(1,'keep');
             CREATE TABLE recurring_runs(id INTEGER PRIMARY KEY);
             PRAGMA user_version=1;",
        )?;
        assert!(initialize_schema(&mut db, false).is_err());
        assert_eq!(
            db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))?,
            1
        );
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM pragma_table_info('ledger') WHERE name='transaction_date'",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            0
        );
        assert_eq!(
            db.query_row("SELECT title FROM ledger", [], |r| r.get::<_, String>(0))?,
            "keep"
        );
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name='recurring_rules'",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            0
        );
        db.pragma_update(None, "user_version", 4)?;
        assert!(initialize_schema(&mut db, false).is_err());
        assert_eq!(
            db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))?,
            4
        );
        assert_eq!(
            db.query_row("SELECT title FROM ledger", [], |r| r.get::<_, String>(0))?,
            "keep"
        );
        Ok(())
    }

    #[test]
    fn schema_migration_preserves_data_and_existing_values(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut db = Connection::open_in_memory()?;
        db.execute_batch(
            "CREATE TABLE accounts(id INTEGER PRIMARY KEY, name TEXT);
             CREATE TABLE cards(id INTEGER PRIMARY KEY, name TEXT, account_id INTEGER);
            CREATE TABLE ledger(id INTEGER PRIMARY KEY, date TEXT NOT NULL, title TEXT NOT NULL, income INTEGER NOT NULL DEFAULT 0, expense INTEGER NOT NULL DEFAULT 0, category_code TEXT, memo TEXT);
            CREATE TABLE account_entries(id INTEGER PRIMARY KEY, account_id INTEGER NOT NULL, date TEXT NOT NULL, title TEXT, deposit INTEGER NOT NULL DEFAULT 0, withdrawal INTEGER NOT NULL DEFAULT 0, memo TEXT);
             INSERT INTO accounts VALUES(1, 'account');
            INSERT INTO cards VALUES(2, 'card', 1);
            INSERT INTO ledger(id,date,title,expense) VALUES(9,'2026-01-02','ledger entry',20);
            INSERT INTO account_entries(id,account_id,date,title,deposit) VALUES(3,1,'2026-01-01','entry',10);",
        )?;
        initialize_schema(&mut db, false)?;
        for (table, id) in [("ledger", 9), ("account_entries", 3)] {
            let (title, actual): (String, Option<String>) = db.query_row(
                &format!("SELECT title, transaction_date FROM {table} WHERE id=?"),
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            assert_eq!(
                title,
                if table == "ledger" {
                    "ledger entry"
                } else {
                    "entry"
                }
            );
            assert_eq!(actual, None);
            db.execute(
                &format!("UPDATE {table} SET transaction_date='2025-12-31' WHERE id=?"),
                [id],
            )?;
        }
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
        let (title, category_code): (String, Option<String>) = db.query_row(
            "SELECT title,category_code FROM account_entries WHERE id=3",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        assert_eq!(title, "entry");
        assert_eq!(category_code, None);
        db.execute(
            "INSERT INTO card_company_templates(title) VALUES('카드사')",
            [],
        )?;
        initialize_schema(&mut db, false)?;
        for (table, id) in [("ledger", 9), ("account_entries", 3)] {
            assert_eq!(
                db.query_row(
                    &format!("SELECT transaction_date FROM {table} WHERE id=?"),
                    [id],
                    |row| row.get::<_, String>(0)
                )?,
                "2025-12-31"
            );
        }
        assert_eq!(
            db.query_row(
                "SELECT title FROM card_company_templates WHERE title='카드사'",
                [],
                |row| row.get::<_, String>(0)
            )?,
            "카드사"
        );
        for table in ["accounts", "cards"] {
            let order: i64 =
                db.query_row(&format!("SELECT sort_order FROM {table}"), [], |row| {
                    row.get(0)
                })?;
            assert_eq!(order, 7);
        }
        let active: Option<i64> = db.query_row(
            "SELECT is_active FROM cards WHERE id=2",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(active, Some(1));
        db.execute("UPDATE cards SET is_active=0 WHERE id=2", [])?;
        initialize_schema(&mut db, false)?;
        let active: Option<i64> = db.query_row(
            "SELECT is_active FROM cards WHERE id=2",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(active, Some(0));
        assert_eq!(
            db.query_row(
                "SELECT category_code FROM account_entries WHERE id=3",
                [],
                |row| row.get::<_, Option<String>>(0)
            )?,
            None
        );

        let mut fresh = Connection::open_in_memory()?;
        initialize_schema(&mut fresh, false)?;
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
    fn default_categories_are_seeded_only_when_creating_database(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let root = std::env::temp_dir().join(format!(
            "cash-flow-default-categories-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        fs::create_dir(&root)?;
        let fresh_path = root.join("fresh.sqlite");
        let db = open_db(&fresh_path)?;
        let defaults: DefaultTemplates =
            serde_json::from_str(include_str!("../defaults/templates.json"))?;
        let mut expected_groups: Vec<_> = defaults
            .categories
            .iter()
            .map(|group| (group.code.clone(), group.group.clone()))
            .collect();
        let mut expected_categories: Vec<_> = defaults
            .categories
            .iter()
            .flat_map(|group| {
                group.subcategories.iter().map(|category| {
                    (
                        format!("{}{}", group.code, category.code),
                        category.name.clone(),
                    )
                })
            })
            .collect();
        expected_groups.sort();
        expected_categories.sort();
        let read = |db: &Connection, sql: &str| -> rusqlite::Result<Vec<(String, String)>> {
            db.prepare(sql)?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect()
        };
        assert!(expected_groups.contains(&("0".into(), "수입".into())));
        assert!(expected_categories.contains(&("00".into(), "급여".into())));
        assert_eq!(
            read(&db, "SELECT code,name FROM category_groups ORDER BY code")?,
            expected_groups
        );
        assert_eq!(
            read(&db, "SELECT code,name FROM categories ORDER BY code")?,
            expected_categories
        );
        db.execute("DELETE FROM categories WHERE code='00'", [])?;
        db.execute(
            "UPDATE category_groups SET name='사용자 수입' WHERE code='0'",
            [],
        )?;
        drop(db);

        let db = open_db(&fresh_path)?;
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM categories WHERE code='00'",
                [],
                |row| row.get::<_, i64>(0)
            )?,
            0
        );
        assert_eq!(
            db.query_row(
                "SELECT name FROM category_groups WHERE code='0'",
                [],
                |row| row.get::<_, String>(0)
            )?,
            "사용자 수입"
        );
        drop(db);

        let existing_path = root.join("existing.sqlite");
        drop(Connection::open(&existing_path)?);
        let existing = open_db(&existing_path)?;
        assert!(read(&existing, "SELECT code,name FROM category_groups")?.is_empty());
        assert!(read(&existing, "SELECT code,name FROM categories")?.is_empty());
        drop(existing);
        fs::remove_file(fresh_path)?;
        fs::remove_file(existing_path)?;
        fs::remove_dir(root)?;
        Ok(())
    }

    #[test]
    fn invalid_default_categories_roll_back() -> Result<(), Box<dyn std::error::Error>> {
        for json in [
            r#"[{"code":"1","group":"지출","subcategories":[{"code":"0","name":"식비"},{"code":"10","name":"잘못된 코드"}]}]"#,
            r#"[{"code":"1","group":"지출","subcategories":[]},{"code":"1","group":"중복","subcategories":[]}]"#,
        ] {
            let groups: Vec<DefaultCategoryGroup> = serde_json::from_str(json)?;
            let mut db = Connection::open_in_memory()?;
            db.execute_batch(include_str!("../schema.sql"))?;
            {
                let tx = db.transaction()?;
                assert!(seed_default_categories(&tx, &groups).is_err());
            }
            assert_eq!(
                db.query_row("SELECT COUNT(*) FROM category_groups", [], |row| row
                    .get::<_, i64>(0))?,
                0
            );
            assert_eq!(
                db.query_row("SELECT COUNT(*) FROM categories", [], |row| row
                    .get::<_, i64>(0))?,
                0
            );
        }
        Ok(())
    }

    #[test]
    fn default_templates_seed_new_tables_without_restoring_user_deletions(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let defaults: DefaultTemplates =
            serde_json::from_str(include_str!("../defaults/templates.json"))?;
        let mut db = Connection::open_in_memory()?;
        initialize_schema(&mut db, false)?;
        for (table, mut expected) in [
            ("bank_templates", defaults.bank_templates),
            ("card_company_templates", defaults.card_company_templates),
        ] {
            let mut stmt = db.prepare(&format!("SELECT title FROM {table} ORDER BY title"))?;
            let actual: Vec<String> = stmt
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            expected.sort();
            assert!(!expected.is_empty());
            assert_eq!(actual, expected);
        }
        db.execute("DELETE FROM bank_templates WHERE title='KB국민은행'", [])?;
        db.execute(
            "INSERT INTO card_company_templates(title) VALUES('사용자 카드사')",
            [],
        )?;
        initialize_schema(&mut db, false)?;
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM bank_templates WHERE title='KB국민은행'",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            0
        );
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM card_company_templates WHERE title='사용자 카드사'",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            1
        );

        let mut upgraded = Connection::open_in_memory()?;
        upgraded.execute_batch("CREATE TABLE bank_templates(id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL UNIQUE); INSERT INTO bank_templates(title) VALUES('기존 은행');")?;
        initialize_schema(&mut upgraded, false)?;
        assert_eq!(
            upgraded.query_row("SELECT COUNT(*) FROM bank_templates", [], |r| r
                .get::<_, i64>(0))?,
            1
        );
        assert_eq!(
            upgraded.query_row("SELECT COUNT(*) FROM card_company_templates", [], |r| r
                .get::<_, i64>(0))?,
            11
        );
        Ok(())
    }

    #[test]
    fn default_holidays_seed_new_and_migrated_databases_without_overwriting_existing_data(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (_, json) = DEFAULT_HOLIDAYS
            .first()
            .ok_or("기본 휴일 파일이 없습니다.")?;
        let defaults: Vec<HolidayRecord> = serde_json::from_str(json)?;
        let first = defaults.first().ok_or("기본 휴일 데이터가 없습니다.")?;
        let count = |db: &Connection| -> rusqlite::Result<i64> {
            db.query_row("SELECT COUNT(*) FROM holidays", [], |row| row.get(0))
        };
        let mut fresh = Connection::open_in_memory()?;
        initialize_schema(&mut fresh, false)?;
        let expected_count = DEFAULT_HOLIDAYS.iter().try_fold(0, |sum, (_, json)| {
            serde_json::from_str::<Vec<HolidayRecord>>(json).map(|items| sum + items.len() as i64)
        })?;
        assert_eq!(count(&fresh)?, expected_count);
        assert_eq!(
            fresh.query_row(
                "SELECT setting_value FROM settings WHERE setting_key='last_app_version'",
                [],
                |row| row.get::<_, String>(0),
            )?,
            current_app_version()?
        );
        assert_eq!(
            fresh.query_row(
                "SELECT type, is_holiday, lunar, source FROM holidays WHERE holiday_date=?1 AND name=?2",
                rusqlite::params![first.holiday_date, first.name],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?, row.get::<_, String>(3)?)),
            )?,
            (first.kind.clone(), first.is_holiday, first.lunar, first.source.clone())
        );
        fresh.execute(
            "DELETE FROM holidays WHERE holiday_date=?1 AND name=?2",
            rusqlite::params![first.holiday_date, first.name],
        )?;
        initialize_schema(&mut fresh, false)?;
        assert_eq!(count(&fresh)?, expected_count - 1);
        fresh.execute(
            "UPDATE settings SET setting_value='older-build' WHERE setting_key='last_app_version'",
            [],
        )?;
        initialize_schema(&mut fresh, false)?;
        assert_eq!(count(&fresh)?, expected_count);

        let mut migrated = Connection::open_in_memory()?;
        migrated.execute_batch(include_str!("../schema.sql"))?;
        migrated.execute(
            "INSERT INTO holidays(holiday_date, name, type, is_holiday, lunar, source)
             VALUES(?1, ?2, 'temporary', 0, 0, 'manual')",
            rusqlite::params![first.holiday_date, first.name],
        )?;
        migrated.pragma_update(None, "user_version", 1)?;
        initialize_schema(&mut migrated, false)?;
        assert_eq!(count(&migrated)?, expected_count);
        assert_eq!(
            migrated.query_row(
                "SELECT type, is_holiday, source FROM holidays WHERE holiday_date=?1 AND name=?2",
                rusqlite::params![first.holiday_date, first.name],
                |row| Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?
                )),
            )?,
            ("temporary".into(), 0, "manual".into())
        );

        migrated.execute_batch("DROP TABLE holidays")?;
        initialize_schema(&mut migrated, false)?;
        assert_eq!(count(&migrated)?, expected_count);
        Ok(())
    }

    #[test]
    fn invalid_default_holidays_fail_without_partial_inserts(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut db = Connection::open_in_memory()?;
        db.execute_batch(include_str!("../schema.sql"))?;
        {
            let tx = db.transaction()?;
            let json = r#"[
                {"holiday_date":"2026-01-01","name":"valid","type":"public","is_holiday":1,"lunar":0,"source":"api"},
                {"holiday_date":"2027-01-01","name":"invalid","type":"public","is_holiday":1,"lunar":0,"source":"api"}
            ]"#;
            assert!(seed_default_holidays(&tx, &[("2026.json", json)]).is_err());
        }
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM holidays", [], |row| row
                .get::<_, i64>(0))?,
            0
        );
        Ok(())
    }

    #[test]
    fn replace_holidays_replaces_only_selected_years() -> Result<(), Box<dyn std::error::Error>> {
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let root = std::env::temp_dir().join(format!(
            "cash-flow-holiday-replace-{}-{timestamp}",
            std::process::id()
        ));
        let data = root.join("data");
        let backup = root.join("backup");
        fs::create_dir_all(&data)?;
        let path = data.join("cashflow.sqlite");
        let mut db = open_db(&path)?;
        db.execute(
            "INSERT INTO holidays(holiday_date,name,type,is_holiday,lunar,source) VALUES
             ('2090-01-01','old','public',1,0,'manual'),
             ('2091-01-01','old','public',1,0,'manual'),
             ('2092-01-01','keep','public',1,0,'manual')",
            [],
        )?;
        let paths = StoragePaths::new(&path, &backup)?;
        let records = vec![HolidayRecord {
            holiday_date: "2090-01-02".into(),
            name: "new".into(),
            kind: "public".into(),
            is_holiday: 1,
            lunar: 0,
            source: "api".into(),
        }];
        assert_eq!(
            replace_holidays(&mut db, &paths, &[2090, 2091], &records)?,
            (1, 2)
        );
        let selected: i64 = db.query_row(
            "SELECT COUNT(*) FROM holidays WHERE substr(holiday_date,1,4) IN ('2090','2091')",
            [],
            |row| row.get(0),
        )?;
        let keep: i64 = db.query_row(
            "SELECT COUNT(*) FROM holidays WHERE holiday_date='2092-01-01'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(selected, 1);
        assert_eq!(keep, 1);
        let last_updated: String = db.query_row(
            "SELECT setting_value FROM settings WHERE setting_key='holiday_last_updated'",
            [],
            |row| row.get(0),
        )?;
        assert!(last_updated.ends_with("+09:00"));
        drop(db);
        fs::remove_dir_all(&root)?;
        Ok(())
    }

    #[test]
    fn holiday_import_preserves_existing_rows_and_rejects_invalid_files(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let root = std::env::temp_dir().join(format!(
            "cash-flow-holidays-{}-{timestamp}",
            std::process::id()
        ));
        let data = root.join("data");
        let backup = root.join("backup");
        fs::create_dir_all(&data)?;
        let path = data.join("custom.sqlite");
        fs::write(
            data.join("2090.json"),
            r#"[
            {"holiday_date":"2090-01-01","name":"기존","type":"public","is_holiday":1,"lunar":0,"source":"api"},
            {"holiday_date":"2090-01-02","name":"추가","type":"public","is_holiday":1,"lunar":0,"source":"api"}
        ]"#,
        )?;
        let mut db = open_db(&path)?;
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM holidays WHERE holiday_date LIKE '2090-%'",
                [],
                |row| row.get::<_, i64>(0)
            )?,
            0
        );
        db.execute(
            "INSERT INTO holidays(holiday_date,name,type,source) VALUES('2090-01-01','기존','temporary','manual')",
            [],
        )?;
        fs::copy(data.join("2090.json"), data.join("download.json"))?;
        fs::write(
            data.join("2091.json"),
            r#"[
            {"holiday_date":"2091-01-01","name":"미반영","type":"public","is_holiday":1,"lunar":0,"source":"api"},
            {"holiday_date":"2091-01-02","name":"오류","type":"invalid","is_holiday":1,"lunar":0,"source":"api"}
        ]"#,
        )?;
        let paths = StoragePaths::new(&path, &backup)?;
        assert!(import_holiday_file(&mut db, &paths, &data.join("2091.json")).is_err());
        assert!(!paths.session_backup_created.load(Ordering::Acquire));
        assert_eq!(
            import_holiday_file(&mut db, &paths, &data.join("download.json"))?,
            (1, 1)
        );
        assert!(paths.session_backup_created.load(Ordering::Acquire));
        assert_eq!(
            db.query_row(
                "SELECT type,source FROM holidays WHERE holiday_date='2090-01-01' AND name='기존'",
                [],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            )?,
            ("temporary".into(), "manual".into())
        );
        let imported = |db: &Connection, date: &str| -> rusqlite::Result<i64> {
            db.query_row(
                "SELECT COUNT(*) FROM holidays WHERE holiday_date=?1",
                [date],
                |row| row.get(0),
            )
        };
        assert_eq!(imported(&db, "2090-01-02")?, 1);
        assert_eq!(imported(&db, "2091-01-01")?, 0);
        let backup_folder = fs::read_dir(&backup)?
            .next()
            .ok_or("백업이 없습니다.")??
            .path();
        let snapshot = Connection::open(backup_folder.join("cashflow.sqlite"))?;
        assert_eq!(imported(&snapshot, "2090-01-01")?, 1);
        assert_eq!(imported(&snapshot, "2090-01-02")?, 0);
        drop(snapshot);

        let next_session = StoragePaths::new(&path, &backup)?;
        assert_eq!(
            import_holiday_file(&mut db, &next_session, &data.join("download.json"))?,
            (0, 2)
        );
        assert!(!next_session.session_backup_created.load(Ordering::Acquire));
        assert!(data.join("download.json").exists());
        drop(db);
        fs::remove_dir_all(&root)?;
        Ok(())
    }

    #[test]
    fn holiday_import_does_not_write_if_backup_fails() -> Result<(), Box<dyn std::error::Error>> {
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let root = std::env::temp_dir().join(format!(
            "cash-flow-holiday-backup-{}-{timestamp}",
            std::process::id()
        ));
        fs::create_dir(&root)?;
        let path = root.join("cashflow.sqlite");
        let mut db = open_db(&path)?;
        fs::write(
            root.join("2090.json"),
            r#"[
            {"holiday_date":"2090-01-01","name":"추가","type":"public","is_holiday":1,"lunar":0,"source":"api"}
        ]"#,
        )?;
        let invalid_backup = root.join("not-a-directory");
        fs::write(&invalid_backup, "file")?;
        let paths = StoragePaths::new(&path, &invalid_backup)?;
        let error = import_holiday_file(&mut db, &paths, &root.join("2090.json")).unwrap_err();
        assert!(error.to_string().contains("백업 실패"));
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM holidays WHERE holiday_date='2090-01-01'",
                [],
                |row| row.get::<_, i64>(0)
            )?,
            0
        );
        assert!(!paths.session_backup_created.load(Ordering::Acquire));
        drop(db);
        fs::remove_dir_all(&root)?;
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

        assert_eq!(
            resolve_db_path(
                &root.join("data"),
                Some(root.join("override.sqlite").into_os_string()),
                Some(&legacy_path),
                None,
            )?,
            root.join("override.sqlite")
        );
        assert!(!data_path.exists());
        assert_eq!(
            resolve_db_path(&root.join("data"), None, Some(&legacy_path), None)?,
            data_path
        );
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
        assert_eq!(first.file_name().unwrap(), "cashflow.sqlite");
        assert!(before_import
            .parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .ends_with("-import"));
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
        let blocked_backup = root.join("blocked-backup");
        let blocked_path = blocked_backup.join("20260101_0000").join("cashflow.sqlite");
        fs::create_dir_all(&blocked_path)?;
        fs::write(blocked_path.join("keep"), b"existing")?;
        assert!(backup_daily(
            &db,
            &blocked_backup,
            at(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap())
        )
        .is_err());
        assert_eq!(fs::read(blocked_path.join("keep"))?, b"existing");
        assert_eq!(
            fs::read_dir(blocked_backup.join("20260101_0000"))?.count(),
            1
        );
        drop(db);
        drop(legacy);
        std::fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn database_path_uses_executable_directory_or_override() {
        let directory = FsPath::new(r"C:\cash-flow\data");
        assert_eq!(
            resolve_db_path(directory, None, None, None).unwrap(),
            directory.join("cashflow.sqlite")
        );
        assert_eq!(
            resolve_db_path(directory, Some(r"D:\custom.sqlite".into()), None, None).unwrap(),
            PathBuf::from(r"D:\custom.sqlite")
        );
        assert!(resolve_db_path(directory, Some("".into()), None, None).is_err());
    }

    #[test]
    fn storage_paths_follow_the_actual_database_parent() -> Result<(), Box<dyn std::error::Error>> {
        let root = std::env::temp_dir().join(format!(
            "cash-flow-paths-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        let data = root.join("custom data");
        let backup = root.join("backup");
        fs::create_dir_all(&data)?;
        fs::create_dir_all(&backup)?;
        let db_path = resolve_db_path(
            &root.join("default-data"),
            Some(data.join("custom.sqlite").into_os_string()),
            None,
            None,
        )?;
        fs::write(&db_path, b"test")?;
        let paths = StoragePaths::new(&db_path, &backup)?;
        assert_eq!(paths.data, data);
        assert_eq!(paths.backup, backup);
        assert!(explorer_directory(&paths.data)?.ends_with("custom data"));
        assert!(explorer_directory(&paths.backup)?.ends_with("backup"));
        assert!(explorer_directory(&db_path).is_err());
        assert!(explorer_directory(&root.join("missing")).is_err());
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn ini_paths_require_valid_configuration() {
        let local = FsPath::new(r"C:\Users\user\AppData\Local");
        let config = "[main]\ninstall_method=[misx]\ndata_path=%LOCALDATA%\\cash-flow\\data\nbackup_path=%LOCALDATA%\\cash-flow\\backup\n";
        assert_eq!(
            parse_application_directories(config, Some(local)).unwrap(),
            (
                local.join("cash-flow").join("data"),
                local.join("cash-flow").join("backup"),
                true
            )
        );
        assert!(parse_application_directories(config, None).is_err());
        assert!(parse_application_directories(
            &config.replace("backup_path=", "other="),
            Some(local)
        )
        .is_err());
        assert!(parse_application_directories(
            &config.replace("%LOCALDATA%", "%UNKNOWN%"),
            Some(local)
        )
        .is_err());
        assert!(parse_application_directories(
            &config.replace("%LOCALDATA%\\cash-flow\\data", "relative"),
            Some(local)
        )
        .is_err());
        assert!(parse_application_directories(
            &format!("{config}data_path=C:\\other\n"),
            Some(local)
        )
        .is_err());
    }

    #[cfg(windows)]
    #[test]
    fn missing_ini_preserves_portable_directories() -> Result<(), Box<dyn std::error::Error>> {
        let root = std::env::temp_dir().join(format!(
            "cash-flow-ini-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        fs::create_dir(&root)?;
        let directories = application_directories(&root)?;
        assert_eq!(directories.data, root.join("data"));
        assert_eq!(directories.backup, root.join("backup"));
        let config = "[main]\ninstall_method=[misx]\ndata_path=%LOCALDATA%\\cash-flow\\data\nbackup_path=%LOCALDATA%\\cash-flow\\backup\n";
        fs::write(root.join("cash-flow.ini"), config)?;
        let directories = application_directories(&root)?;
        let local = dirs::data_local_dir().ok_or("로컬 데이터 폴더를 찾을 수 없습니다.")?;
        assert_eq!(directories.data, local.join("cash-flow").join("data"));
        assert_eq!(directories.backup, local.join("cash-flow").join("backup"));
        fs::write(root.join("cash-flow.ini"), "[main]\n")?;
        assert!(application_directories(&root).is_err());
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[cfg(not(windows))]
    #[test]
    fn user_paths_do_not_use_executable_directory_or_migrate_legacy_data(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let local = dirs::data_local_dir().ok_or("로컬 데이터 폴더를 찾을 수 없습니다.")?;
        let directories = application_directories(FsPath::new("/unused-executable"))?;
        assert_eq!(directories.data, local.join("cash-flow").join("data"));
        assert_eq!(directories.backup, local.join("cash-flow").join("backup"));
        assert!(directories.previous_installed_data.is_none());
        assert_eq!(
            resolve_db_path(
                &directories.data,
                Some("/custom/cashflow.sqlite".into()),
                None,
                None,
            )?,
            FsPath::new("/custom/cashflow.sqlite")
        );
        Ok(())
    }

    #[cfg(not(windows))]
    #[test]
    fn migration_publication_never_replaces_existing_file() -> Result<(), Box<dyn std::error::Error>>
    {
        let root = std::env::temp_dir().join(format!(
            "cash-flow-publish-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        fs::create_dir(&root)?;
        let temporary = root.join("snapshot");
        let destination = root.join("existing");
        fs::write(&temporary, b"new")?;
        fs::write(&destination, b"existing")?;
        publish_migration(&temporary, &destination)?;
        assert_eq!(fs::read(&destination)?, b"existing");
        assert!(!temporary.exists());
        fs::write(&temporary, b"new")?;
        assert!(publish_migration(&temporary, &root.join("missing").join("file")).is_err());
        assert!(!temporary.exists());
        assert_eq!(fs::read(&destination)?, b"existing");
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn timestamped_backups_update_independently() -> Result<(), Box<dyn std::error::Error>> {
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let root = std::env::temp_dir().join(format!(
            "cash-flow-names-test-{}-{timestamp}",
            std::process::id()
        ));
        fs::create_dir(&root)?;
        let db = Connection::open_in_memory()?;
        db.execute_batch(include_str!("../schema.sql"))?;
        db.execute_batch("CREATE TABLE sample(value INTEGER); INSERT INTO sample VALUES(1);")?;
        let now = NaiveDate::from_ymd_opt(2026, 11, 20)
            .unwrap()
            .and_hms_opt(12, 34, 0)
            .unwrap();
        let daily = backup_daily(&db, &root, now)?;
        let import = backup_import(&db, &root, now)?;
        assert_eq!(daily, root.join("20261120_1234").join("cashflow.sqlite"));
        assert_eq!(
            import,
            root.join("20261120_1234-import").join("cashflow.sqlite")
        );
        db.execute("UPDATE sample SET value=2", [])?;
        assert_eq!(backup_import(&db, &root, now)?, import);
        db.execute("UPDATE sample SET value=3", [])?;
        assert_eq!(backup_daily(&db, &root, now)?, daily);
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
    fn manual_backups_use_timestamp_folders_and_respect_retention(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let root = std::env::temp_dir().join(format!(
            "cash-flow-manual-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        fs::create_dir(&root)?;
        let live = root.join("live.sqlite");
        let db = open_db(&live)?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.execute_batch(
            "UPDATE settings SET setting_value='2' WHERE setting_key='backup_retention_days';
             CREATE TABLE sample(value INTEGER); INSERT INTO sample VALUES(1);",
        )?;
        let now = NaiveDate::from_ymd_opt(2026, 11, 20)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap();
        let old = backup_manual_at(&db, &root, now - chrono::Duration::days(2))?;
        let yesterday = backup_manual_at(&db, &root, now - chrono::Duration::days(1))?;
        let first = backup_manual_at(&db, &root, now)?;
        assert_eq!(first, root.join("20261120_1200").join("cashflow.sqlite"));
        assert!(!old.exists());
        assert!(yesterday.exists());
        assert!(live.exists());
        db.execute("UPDATE sample SET value=2", [])?;
        let second = backup_manual_at(&db, &root, now)?;
        assert_eq!(second, first);
        for path in [&first, &second] {
            let snapshot = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            assert_eq!(
                snapshot.query_row("SELECT value FROM sample", [], |row| row.get::<_, i64>(0))?,
                2
            );
        }
        backup_daily(&db, &root, now + chrono::Duration::days(2))?;
        assert!(!first.exists());
        assert!(live.exists());
        drop(db);
        fs::remove_file(live)?;
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn manual_backup_does_not_publish_when_retention_is_invalid(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let db = Connection::open_in_memory()?;
        db.execute_batch(include_str!("../schema.sql"))?;
        db.execute(
            "UPDATE settings SET setting_value='0' WHERE setting_key='backup_retention_days'",
            [],
        )?;
        let root = std::env::temp_dir().join(format!(
            "cash-flow-manual-invalid-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        assert!(backup_manual(&db, &root).is_err());
        assert!(!root.exists());
        Ok(())
    }

    #[test]
    fn retention_recognizes_only_valid_timestamped_folders() {
        let date = NaiveDate::from_ymd_opt(2026, 11, 20).unwrap();
        for name in ["20261120_1200", "20261120_1200-import"] {
            assert_eq!(backup_date(name), Some(date));
        }
        for name in [
            "20261120_120",
            "20261120_2500",
            "20261120_1200-restore",
            "20261120_1200-import-extra",
        ] {
            assert_eq!(backup_date(name), None);
        }
    }

    #[test]
    fn restore_safety_snapshots_do_not_overwrite_or_expire(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let root = std::env::temp_dir().join(format!(
            "cash-flow-safety-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        fs::create_dir(&root)?;
        let db = Connection::open_in_memory()?;
        db.execute_batch(include_str!("../schema.sql"))?;
        db.execute_batch("CREATE TABLE sample(value INTEGER); INSERT INTO sample VALUES(1);")?;
        let prefix = "20200101_0000-restore";
        let first = unique_snapshot(&db, &root, prefix)?;
        db.execute("UPDATE sample SET value=2", [])?;
        let second = unique_snapshot(&db, &root, prefix)?;
        assert_eq!(first, root.join(prefix).join("cashflow.sqlite"));
        assert_eq!(
            second,
            root.join(format!("{prefix}-2")).join("cashflow.sqlite")
        );
        for (path, expected) in [(&first, 1), (&second, 2)] {
            assert!(backup_date(
                path.parent()
                    .unwrap()
                    .file_name()
                    .unwrap()
                    .to_str()
                    .unwrap()
            )
            .is_none());
            let snapshot = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            assert_eq!(
                snapshot.query_row("SELECT value FROM sample", [], |row| row.get::<_, i64>(0))?,
                expected
            );
        }
        let date = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap();
        let daily = backup_daily(&db, &root, at(date))?;
        assert!(first.exists());
        assert!(second.exists());
        fs::remove_file(daily)?;
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn failed_safety_snapshot_cleans_up_without_touching_existing_files(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let root = std::env::temp_dir().join(format!(
            "cash-flow-safety-failure-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        fs::create_dir(&root)?;
        let keep = root.join("keep.sqlite");
        fs::write(&keep, b"existing")?;
        let db = Connection::open_in_memory()?;
        db.execute_batch(include_str!("../schema.sql"))?;
        let invalid = format!("missing{}backup", std::path::MAIN_SEPARATOR);
        assert!(unique_snapshot(&db, &root, &invalid).is_err());
        assert_eq!(fs::read(&keep)?, b"existing");
        assert_eq!(fs::read_dir(&root)?.count(), 1);
        fs::remove_file(keep)?;
        fs::remove_dir(root)?;
        Ok(())
    }

    #[test]
    fn backup_retention_uses_calendar_days_for_both_backup_types(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let root = std::env::temp_dir().join(format!(
            "cash-flow-retention-test-{}-{timestamp}",
            std::process::id()
        ));
        fs::create_dir(&root)?;
        let db = Connection::open_in_memory()?;
        db.execute_batch(include_str!("../schema.sql"))?;
        db.execute_batch("CREATE TABLE sample(value INTEGER); INSERT INTO sample VALUES(42);")?;
        let import = root.join("20261010_1200-import").join("cashflow.sqlite");
        let daily_import = root.join("20261010_1300-import").join("cashflow.sqlite");
        let old_daily = root.join("20260930_1200").join("cashflow.sqlite");
        let future = root.join("20261017_1200").join("cashflow.sqlite");
        let unrelated = root.join("not-a-backup").join("keep");
        for path in [&import, &daily_import, &old_daily, &future, &unrelated] {
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, b"backup")?;
        }
        let first = NaiveDate::from_ymd_opt(2026, 10, 1).unwrap();
        db.execute(
            "UPDATE settings SET setting_value='0' WHERE setting_key='backup_retention_days'",
            [],
        )?;
        assert!(backup_daily(&db, &root, at(first)).is_err());
        db.execute(
            "UPDATE settings SET setting_value='15' WHERE setting_key='backup_retention_days'",
            [],
        )?;
        for day in 0..16 {
            backup_daily(&db, &root, at(first + chrono::Duration::days(day)))?;
        }
        assert!(!old_daily.exists());
        assert!(!root.join("20261001_0000").exists());
        assert!(root.join("20261002_0000/cashflow.sqlite").is_file());
        assert!(root.join("20261003_0000/cashflow.sqlite").is_file());
        assert!(root.join("20261016_0000/cashflow.sqlite").is_file());
        assert!(import.is_file());
        assert!(daily_import.is_file());
        assert!(unrelated.is_file());
        let backups = fs::read_dir(&root)?
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_str().and_then(backup_date).is_some())
            .count();
        assert_eq!(backups, 18);
        let snapshot = Connection::open(root.join("20261016_0000/cashflow.sqlite"))?;
        assert_eq!(
            snapshot.query_row("SELECT value FROM sample", [], |r| r.get::<_, i64>(0))?,
            42
        );
        drop(snapshot);
        db.execute(
            "UPDATE settings SET setting_value='1' WHERE setting_key='backup_retention_days'",
            [],
        )?;
        let current = backup_import(&db, &root, at(first + chrono::Duration::days(15)))?;
        assert!(current.is_file());
        assert!(root.join("20261016_0000/cashflow.sqlite").is_file());
        assert!(future.is_file());
        assert!(!import.exists());
        assert!(!daily_import.exists());
        assert!(!root.join("20261015_0000").exists());
        drop(db);
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn retention_never_deletes_or_overwrites_the_live_database(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let root = std::env::temp_dir().join(format!(
            "cash-flow-live-db-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        fs::create_dir(&root)?;
        let path = root.join("20200101_0000").join("cashflow.sqlite");
        let db = open_db(&path)?;
        let today = at(NaiveDate::from_ymd_opt(2026, 11, 20).unwrap());
        backup_daily(&db, &root, today)?;
        assert!(path.is_file());
        assert!(
            backup_daily(&db, &root, at(NaiveDate::from_ymd_opt(2020, 1, 1).unwrap())).is_err()
        );
        assert!(path.is_file());
        drop(db);
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn version_two_drops_unused_columns_and_keeps_rules_and_history(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut db = Connection::open_in_memory()?;
        db.execute_batch("PRAGMA foreign_keys=ON;")?;
        initialize_schema(&mut db, false)?;
        // 현재 스키마를 버전 2 형태로 되돌린다.
        db.execute_batch(
            "ALTER TABLE card_charges ADD COLUMN sync_ledger INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE card_charges ADD COLUMN ledger_managed INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE recurring_rules ADD COLUMN sync_ledger INTEGER NOT NULL DEFAULT 0
                 CHECK (sync_ledger = 0 OR target_type = 'account');
             INSERT INTO recurring_rules(id,frequency,anchor_month,execution_type,execution_day,
                 target_type,target_id,title,amount,category_code,sync_ledger)
             VALUES(3,'monthly','2025-01','day',1,'account',1,'a',10,'11',1),
                   (9,'monthly','2025-01','day',1,'ledger',NULL,'b',10,'11',0);
             DELETE FROM recurring_rules WHERE id=9;
             INSERT INTO recurring_runs(rule_id,occurrence_date,status) VALUES(3,'2025-01-01','skipped');
             PRAGMA user_version=2;",
        )?;
        initialize_schema(&mut db, false)?;
        let count = |sql: &str| db.query_row(sql, [], |row| row.get::<_, i64>(0));
        assert_eq!(
            count(
                "SELECT COUNT(*) FROM pragma_table_info('card_charges')
                 WHERE name IN ('sync_ledger','ledger_managed')"
            )?,
            0
        );
        assert_eq!(
            count("SELECT COUNT(*) FROM pragma_table_info('recurring_rules') WHERE name='sync_ledger'")?,
            0
        );
        assert_eq!(count("SELECT rule_id FROM recurring_runs")?, 3);
        assert_eq!(count("SELECT id FROM recurring_rules")?, 3);
        assert_eq!(
            count("SELECT seq FROM sqlite_sequence WHERE name='recurring_rules'")?,
            9
        );
        assert_eq!(count("PRAGMA foreign_keys")?, 1);
        assert_eq!(count("SELECT COUNT(*) FROM pragma_foreign_key_check")?, 0);
        assert!(db.execute("DELETE FROM recurring_rules", []).is_err());
        Ok(())
    }
}
