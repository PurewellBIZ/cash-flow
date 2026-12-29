use chrono::Local;
use rusqlite::{types::ValueRef, Connection};
use serde::Deserialize;
use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

#[derive(Debug, Deserialize)]
pub(crate) struct ExportRequest {
    pub(crate) tables: Vec<String>,
    pub(crate) format: String,
}

pub(crate) fn table_names(db: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut statement = db.prepare(
        "SELECT name FROM sqlite_master
         WHERE type='table' AND name NOT LIKE 'sqlite_%'
         ORDER BY name",
    )?;
    let names = statement
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(names)
}

pub(crate) fn write_tables(
    db: &Connection,
    parent: &Path,
    request: &ExportRequest,
    mut on_progress: impl FnMut(usize, usize),
) -> Result<PathBuf, String> {
    let delimiter = match request.format.as_str() {
        "csv" => ',',
        "tsv" => '\t',
        _ => return Err("내보내기 형식이 올바르지 않습니다.".into()),
    };
    if request.tables.is_empty() {
        return Err("하나 이상의 테이블을 선택해야 합니다.".into());
    }
    let available = table_names(db).map_err(|err| err.to_string())?;
    let mut selected = HashSet::with_capacity(request.tables.len());
    for table in &request.tables {
        if !selected.insert(table) {
            return Err("테이블이 중복 선택됐습니다.".into());
        }
        if !available.contains(table)
            || !table
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        {
            return Err("내보낼 테이블이 올바르지 않습니다.".into());
        }
    }

    let timestamp = Local::now().format("%Y-%m-%d-%H-%M").to_string();
    let mut written: Vec<PathBuf> = Vec::with_capacity(request.tables.len());
    let total = request.tables.len() + 1;
    for table in &request.tables {
        let path = parent.join(format!("{table}_{timestamp}.{}", request.format));
        if let Err(err) = write_table(db, table, &path, delimiter) {
            return Err(cleanup_written_files(&written, err));
        }
        written.push(path);
        on_progress(written.len(), total);
    }

    let readme_path = parent.join(format!("README-{timestamp}.md"));
    let readme = build_readme(&request.tables, &request.format, &timestamp);
    if let Err(err) = write_new_text(&readme_path, &readme) {
        return Err(cleanup_written_files(&written, err));
    }
    on_progress(total, total);
    Ok(parent.to_path_buf())
}

fn cleanup_written_files(written: &[PathBuf], error: String) -> String {
    let cleanup_errors = written
        .iter()
        .filter_map(|path| {
            fs::remove_file(path)
                .err()
                .filter(|cleanup| cleanup.kind() != std::io::ErrorKind::NotFound)
                .map(|cleanup| format!("{}: {cleanup}", path.display()))
        })
        .collect::<Vec<_>>();
    if cleanup_errors.is_empty() {
        error
    } else {
        format!(
            "{error}; 일부 파일을 정리하지 못했습니다: {}",
            cleanup_errors.join(", ")
        )
    }
}

fn build_readme(tables: &[String], format: &str, timestamp: &str) -> String {
    let mut readme = format!(
        "# 데이터 내보내기 안내\n\n내보낸 시각: `{timestamp}`\n\n각 파일은 SQLite 테이블 하나를 {format_upper} 형식으로 저장합니다. 첫 행에는 컬럼명이 기록됩니다.\n\n| 파일 | 용도 |\n|---|---|\n",
        format_upper = format.to_ascii_uppercase()
    );
    for table in tables {
        readme.push_str(&format!(
            "| `{table}_{timestamp}.{format}` | {} |\n",
            table_purpose(table)
        ));
    }
    readme.push_str(
        "\n`settings` 테이블에는 앱 잠금 비밀번호를 포함한 설정값이 들어 있을 수 있습니다. 내보낸 파일을 안전하게 보관하세요.\n",
    );
    readme
}

pub(crate) fn table_purpose(table: &str) -> &'static str {
    match table {
        "category_groups" => "수입·지출 대분류",
        "categories" => "가계부 계정과목",
        "item_templates" => "품목 입력 자동완성 템플릿",
        "bank_templates" => "금융기관 이름 템플릿",
        "card_company_templates" => "카드사 이름 템플릿",
        "ledger" => "가계부 수입·지출 거래",
        "accounts" => "통장 정보와 초기 잔액",
        "account_entries" => "통장 입금·출금 거래",
        "cards" => "카드 정보와 결제 설정",
        "card_charges" => "카드 사용·할부·결제 내역",
        "recurring_rules" => "고정 거래 반복 규칙",
        "recurring_runs" => "고정 거래 실행·건너뛰기 이력",
        "category_budgets" => "계정과목별 월 예산",
        "settings" => "앱 설정(잠금 비밀번호 포함)",
        "holidays" => "휴일 및 기념일",
        "transaction_links" => "거래 간 연결 정보",
        "transfer_links" => "이체 거래 간 연결 정보",
        _ => "추가 사용자 데이터",
    }
}

fn write_new_text(path: &Path, text: &str) -> Result<(), String> {
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|err| format!("{} 파일을 만들지 못했습니다: {err}", path.display()))?;
    let result = {
        let mut writer = BufWriter::new(file);
        writer
            .write_all(text.as_bytes())
            .and_then(|()| writer.flush())
            .map_err(|err| format!("{} 파일에 쓸 수 없습니다: {err}", path.display()))
    };
    match result {
        Ok(()) => Ok(()),
        Err(err) => match fs::remove_file(path) {
            Ok(()) => Err(err),
            Err(cleanup) if cleanup.kind() == std::io::ErrorKind::NotFound => Err(err),
            Err(cleanup) => Err(format!(
                "{err}; 일부 파일을 정리하지 못했습니다: {}: {cleanup}",
                path.display()
            )),
        },
    }
}

fn write_table(db: &Connection, table: &str, path: &Path, delimiter: char) -> Result<(), String> {
    let quoted_table = format!("\"{}\"", table.replace('"', "\"\""));
    let mut statement = db
        .prepare(&format!("SELECT * FROM {quoted_table}"))
        .map_err(|err| format!("{table} 테이블을 읽지 못했습니다: {err}"))?;
    let columns = statement
        .column_names()
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let mut rows = statement
        .query([])
        .map_err(|err| format!("{table} 테이블을 읽지 못했습니다: {err}"))?;
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|err| format!("{} 파일을 만들지 못했습니다: {err}", path.display()))?;
    let mut writer = BufWriter::new(file);
    let result = (|| {
        writer
            .write_all(b"\xEF\xBB\xBF")
            .map_err(|err| format!("{} 파일에 쓸 수 없습니다: {err}", path.display()))?;
        write_record(
            &mut writer,
            columns.iter().cloned().map(|column| (column, true)),
            delimiter,
        )
        .map_err(|err| format!("{} 파일에 쓸 수 없습니다: {err}", path.display()))?;
        while let Some(row) = rows
            .next()
            .map_err(|err| format!("{table} 테이블을 읽지 못했습니다: {err}"))?
        {
            let values = (0..columns.len())
                .map(|index| {
                    row.get_ref(index)
                        .map_err(|err| format!("{table} 테이블을 읽지 못했습니다: {err}"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            write_record(&mut writer, values.into_iter().map(value_text), delimiter)
                .map_err(|err| format!("{} 파일에 쓸 수 없습니다: {err}", path.display()))?;
        }
        writer
            .flush()
            .map_err(|err| format!("{} 파일을 완료하지 못했습니다: {err}", path.display()))
    })();
    match result {
        Ok(()) => Ok(()),
        Err(err) => match fs::remove_file(path) {
            Ok(()) => Err(err),
            Err(cleanup) if cleanup.kind() == std::io::ErrorKind::NotFound => Err(err),
            Err(cleanup) => Err(format!(
                "{err}; 일부 파일을 정리하지 못했습니다: {}: {cleanup}",
                path.display()
            )),
        },
    }
}

fn value_text(value: ValueRef<'_>) -> (String, bool) {
    match value {
        ValueRef::Null => (String::new(), false),
        ValueRef::Integer(value) => (value.to_string(), false),
        ValueRef::Real(value) => (value.to_string(), false),
        ValueRef::Text(value) => (String::from_utf8_lossy(value).into_owned(), true),
        ValueRef::Blob(value) => {
            let mut text = String::from("0x");
            for byte in value {
                use std::fmt::Write as _;
                let _ = write!(text, "{byte:02X}");
            }
            (text, false)
        }
    }
}

fn write_record(
    writer: &mut impl Write,
    values: impl Iterator<Item = (String, bool)>,
    delimiter: char,
) -> std::io::Result<()> {
    let separator = delimiter.to_string();
    let mut first = true;
    for (value, is_text) in values {
        if !first {
            writer.write_all(separator.as_bytes())?;
        }
        first = false;
        writer.write_all(escape_field(&value, is_text, delimiter).as_bytes())?;
    }
    writer.write_all(b"\r\n")
}

fn escape_field(value: &str, is_text: bool, delimiter: char) -> String {
    let value = if is_text
        && value
            .trim_start_matches(|character: char| matches!(character, ' ' | '\t' | '\r' | '\n'))
            .starts_with(['=', '+', '-', '@'])
    {
        format!("'{value}")
    } else {
        value.to_owned()
    };
    let escaped = value.replace('"', "\"\"");
    if escaped.contains(delimiter) || escaped.contains(['"', '\r', '\n']) {
        format!("\"{escaped}\"")
    } else {
        escaped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_selected_tables_as_separate_csv_and_tsv_files() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE ledger (id INTEGER, title TEXT, memo TEXT);
             CREATE TABLE accounts (id INTEGER, name TEXT);
             INSERT INTO ledger VALUES (1,'점심, 저녁','=1+1');",
        )
        .unwrap();
        let root = std::env::temp_dir().join(format!(
            "cash-flow-export-test-{}-{}",
            std::process::id(),
            Local::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        fs::create_dir(&root).unwrap();
        let request = ExportRequest {
            tables: vec!["ledger".into(), "accounts".into()],
            format: "csv".into(),
        };
        let mut progress = Vec::new();
        let directory = write_tables(&db, &root, &request, |completed, total| {
            progress.push((completed, total))
        })
        .unwrap();
        assert_eq!(directory, root);
        assert_eq!(progress, vec![(1, 3), (2, 3), (3, 3)]);
        let ledger_csv = exported_file(&directory, "ledger", "csv");
        let accounts_csv = exported_file(&directory, "accounts", "csv");
        let timestamp = ledger_csv
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .strip_prefix("ledger_")
            .unwrap()
            .to_owned();
        assert!(chrono::NaiveDateTime::parse_from_str(&timestamp, "%Y-%m-%d-%H-%M").is_ok());
        assert_eq!(
            fs::read_to_string(ledger_csv).unwrap(),
            "\u{feff}id,title,memo\r\n1,\"점심, 저녁\",'=1+1\r\n"
        );
        assert!(accounts_csv.exists());
        let readme_path = directory.join(format!("README-{timestamp}.md"));
        let readme = fs::read_to_string(readme_path).unwrap();
        assert!(readme.contains(&format!("`ledger_{timestamp}.csv`")));
        assert!(readme.contains("가계부 수입·지출 거래"));
        assert!(readme.contains("잠금 비밀번호를 포함한"));
        let tsv_root = root.join("tsv");
        fs::create_dir(&tsv_root).unwrap();
        let tsv_directory = write_tables(
            &db,
            &tsv_root,
            &ExportRequest {
                format: "tsv".into(),
                ..request
            },
            |_, _| {},
        )
        .unwrap();
        assert_eq!(tsv_directory, tsv_root);
        assert_eq!(
            fs::read_to_string(exported_file(&tsv_directory, "ledger", "tsv")).unwrap(),
            "\u{feff}id\ttitle\tmemo\r\n1\t점심, 저녁\t'=1+1\r\n"
        );
        fs::remove_dir_all(root).unwrap();
    }

    fn exported_file(directory: &Path, table: &str, format: &str) -> PathBuf {
        let prefix = format!("{table}_");
        let extension = format!(".{format}");
        fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| {
                let name = path.file_name().unwrap().to_string_lossy();
                name.starts_with(&prefix) && name.ends_with(&extension)
            })
            .unwrap()
    }

    #[test]
    fn does_not_overwrite_existing_exports_or_leave_partial_files() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE accounts (id INTEGER);
             CREATE TABLE ledger (id INTEGER);",
        )
        .unwrap();
        let root = std::env::temp_dir().join(format!(
            "cash-flow-export-conflict-{}-{}",
            std::process::id(),
            Local::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        fs::create_dir(&root).unwrap();
        let now = Local::now();
        let conflicts = (0..=1)
            .map(|minute| {
                let timestamp = (now + chrono::Duration::minutes(minute)).format("%Y-%m-%d-%H-%M");
                let path = root.join(format!("ledger_{timestamp}.csv"));
                fs::write(&path, "keep").unwrap();
                path
            })
            .collect::<Vec<_>>();
        let error = write_tables(
            &db,
            &root,
            &ExportRequest {
                tables: vec!["accounts".into(), "ledger".into()],
                format: "csv".into(),
            },
            |_, _| {},
        )
        .unwrap_err();
        assert!(error.contains("파일을 만들지 못했습니다"));
        assert!(conflicts
            .iter()
            .all(|path| fs::read_to_string(path).unwrap() == "keep"));
        assert_eq!(
            fs::read_dir(&root).unwrap().count(),
            conflicts.len(),
            "새로 생성된 부분 파일은 정리되어야 합니다"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_empty_duplicate_or_unknown_table_selections() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE ledger (id INTEGER);")
            .unwrap();
        let parent = std::env::temp_dir();
        for tables in [
            vec![],
            vec!["ledger".into(), "ledger".into()],
            vec!["missing".into()],
        ] {
            assert!(write_tables(
                &db,
                &parent,
                &ExportRequest {
                    tables,
                    format: "csv".into(),
                },
                |_, _| {},
            )
            .is_err());
        }
    }
}
