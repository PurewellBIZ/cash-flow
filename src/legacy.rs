use crate::storage::Db;
use chrono::{Duration, NaiveDate, NaiveDateTime};
use jetdb::{read_catalog, read_table_def, read_table_rows, PageReader, Value as JetValue};
use rusqlite::params;
use std::{collections::HashMap, path::Path as FsPath};

type LegacyRow = HashMap<String, String>;

fn legacy_value(
    row: &LegacyRow,
    table: &str,
    field: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    row.get(field)
        .cloned()
        .ok_or_else(|| format!("{table}: 필수 컬럼이 없습니다: {field}").into())
}

fn legacy_date(
    value: &str,
    table: &str,
    field: &str,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    if value.len() == 10 && value.as_bytes()[4] == b'-' && value.as_bytes()[7] == b'-' {
        return Ok(Some(value.to_owned()));
    }
    if let Ok(datetime) = NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S") {
        return Ok(Some(datetime.date().format("%Y-%m-%d").to_string()));
    }
    let parts: Vec<&str> = value.split(|c| c == '/' || c == '-').collect();
    if parts.len() >= 3 && parts[0].len() <= 2 && parts[1].len() <= 2 && parts[2].len() >= 2 {
        let year = if parts[2].len() == 2 {
            format!("20{}", parts[2])
        } else {
            parts[2].to_owned()
        };
        return Ok(Some(format!("{year}-{:0>2}-{:0>2}", parts[0], parts[1])));
    }
    Err(format!("{table}: 잘못된 날짜 {field}: {value}").into())
}

fn legacy_datetime(
    value: &str,
    table: &str,
    field: &str,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let (date, time) = value.split_once(' ').unwrap_or((value, "00:00:00"));
    let date = legacy_date(date, table, field)?.ok_or("날짜가 비어 있습니다.")?;
    Ok(Some(format!(
        "{date} {}",
        time.get(..8).unwrap_or("00:00:00")
    )))
}

fn legacy_amount(value: &str, table: &str, field: &str) -> Result<i64, Box<dyn std::error::Error>> {
    let text = value.trim();
    if text.is_empty() {
        return Ok(0);
    }
    let negative = text.starts_with('-');
    let text = text.trim_start_matches('-');
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    if whole.is_empty()
        || !whole.chars().all(|c| c.is_ascii_digit())
        || !fraction.chars().all(|c| c.is_ascii_digit())
    {
        return Err(format!("{table}: 잘못된 거래 금액 {field}: {value}").into());
    }
    let mut result = whole.parse::<i128>()?;
    let round_up = fraction.chars().next().is_some_and(|c| {
        c >= '5' && (c > '5' || !negative || fraction.chars().skip(1).any(|x| x != '0'))
    });
    if round_up {
        result += 1;
    }
    if negative {
        result = -result;
    }
    i64::try_from(result).map_err(|_| format!("{table}: SQLite 정수 범위를 벗어난 금액").into())
}

fn legacy_value_text(value: &JetValue) -> String {
    match value {
        JetValue::Null => String::new(),
        JetValue::Bool(value) => if *value { "1" } else { "0" }.to_owned(),
        JetValue::Byte(value) => value.to_string(),
        JetValue::Int(value) => value.to_string(),
        JetValue::Long(value) => value.to_string(),
        JetValue::BigInt(value) => value.to_string(),
        JetValue::Float(value) => value.to_string(),
        JetValue::Double(value) => value.to_string(),
        JetValue::Text(value) | JetValue::Money(value) | JetValue::Numeric(value) => value.clone(),
        JetValue::DateTimeExtended(value) => value.clone(),
        JetValue::Timestamp(value) => {
            let epoch = NaiveDate::from_ymd_opt(1899, 12, 30)
                .and_then(|date| date.and_hms_opt(0, 0, 0))
                .expect("valid OLE date epoch");
            (epoch + Duration::milliseconds((*value * 86_400_000.0).round() as i64))
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        }
        JetValue::Guid(value) => value.clone(),
        JetValue::Binary(value) => String::from_utf8_lossy(value).into_owned(),
        _ => format!("{value:?}"),
    }
}

fn mdb_rows(
    folder: &FsPath,
    database: &str,
    table: &str,
) -> Result<Vec<LegacyRow>, Box<dyn std::error::Error>> {
    let path = folder.join(database);
    if !path.is_file() {
        return Err(format!("필수 MDB 파일이 없습니다: {}", path.display()).into());
    }
    let mut reader = PageReader::open(&path)?;
    let catalog = read_catalog(&mut reader)?;
    let entry = catalog
        .iter()
        .find(|entry| entry.name == table)
        .ok_or_else(|| format!("{database}에 테이블이 없습니다: {table}"))?;
    let definition = read_table_def(&mut reader, &entry.name, entry.table_page)?;
    let result = read_table_rows(&mut reader, &definition)?;
    if result.skipped_rows != 0 {
        return Err(format!(
            "{database}의 {table} 테이블에서 {}개 행을 읽지 못했습니다.",
            result.skipped_rows
        )
        .into());
    }
    let mut rows = Vec::new();
    for record in result.rows {
        let mut row = LegacyRow::new();
        for (index, column) in definition.columns.iter().enumerate() {
            if let Some(value) = record.get(index) {
                row.insert(column.name.clone(), legacy_value_text(value));
            }
        }
        rows.push(row);
    }
    Ok(rows)
}

fn remap_legacy_ids(
    rows: &mut [Vec<String>],
    table: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut used = HashMap::<i64, usize>::new();
    let mut next = 1i64;
    for row in rows.iter_mut() {
        let original = row
            .first()
            .ok_or("기본 키가 없는 행입니다.")?
            .parse::<i64>()
            .map_err(|_| format!("{table}: 잘못된 기본 키"))?;
        if used.contains_key(&original) {
            while used.contains_key(&next) {
                next += 1;
            }
            row[0] = next.to_string();
            used.insert(next, 1);
            next += 1;
        } else {
            used.insert(original, 1);
            next = next.max(original + 1);
        }
    }
    Ok(())
}

pub(crate) fn import_legacy(folder: &FsPath, db: &Db) -> Result<(), Box<dyn std::error::Error>> {
    let groups = mdb_rows(folder, "homemaster.mdb", "계정분류")?
        .into_iter()
        .map(|r| {
            Ok((
                legacy_value(&r, "계정분류", "계정분류")?,
                legacy_value(&r, "계정분류", "설명")?,
            ))
        })
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
    let categories = mdb_rows(folder, "homemaster.mdb", "계정과목")?
        .into_iter()
        .map(|r| {
            Ok((
                legacy_value(&r, "계정과목", "계정코드")?,
                legacy_value(&r, "계정과목", "계정과목")?,
            ))
        })
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;

    let mut ledger = mdb_rows(folder, "homemaster.mdb", "내역")?
        .into_iter()
        .map(|r| {
            Ok(vec![
                legacy_value(&r, "내역", "번호")?,
                legacy_date(&legacy_value(&r, "내역", "날짜")?, "내역", "날짜")?
                    .ok_or("내역 날짜가 비어 있습니다.")?,
                legacy_value(&r, "내역", "품목")?,
                legacy_amount(&legacy_value(&r, "내역", "수입")?, "내역", "수입")?.to_string(),
                legacy_amount(&legacy_value(&r, "내역", "지출")?, "내역", "지출")?.to_string(),
                {
                    let value = legacy_value(&r, "내역", "계정코드")?;
                    if value.is_empty() {
                        String::new()
                    } else {
                        value
                    }
                },
                legacy_value(&r, "내역", "메모")?,
            ])
        })
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
    remap_legacy_ids(&mut ledger, "ledger")?;

    let accounts = mdb_rows(folder, "asset.mdb", "통장정보")?
        .into_iter()
        .map(|r| {
            Ok(vec![
                legacy_value(&r, "통장정보", "일련번호")?,
                legacy_value(&r, "통장정보", "은행명")?,
                legacy_value(&r, "통장정보", "통장명")?,
                legacy_value(&r, "통장정보", "예금주")?,
                legacy_amount(
                    &legacy_value(&r, "통장정보", "초기잔액")?,
                    "통장정보",
                    "초기잔액",
                )?
                .to_string(),
                legacy_value(&r, "통장정보", "계좌번호")?,
                legacy_value(&r, "통장정보", "발행일")?,
                legacy_value(&r, "통장정보", "만기일")?,
                legacy_value(&r, "통장정보", "메모")?,
                legacy_value(&r, "통장정보", "번호")?,
                legacy_value(&r, "통장정보", "s1")?,
                legacy_value(&r, "통장정보", "s2")?,
                legacy_value(&r, "통장정보", "사용여부")?,
            ])
        })
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;

    let mut entries = mdb_rows(folder, "asset.mdb", "통장거래")?
        .into_iter()
        .map(|r| {
            Ok(vec![
                legacy_value(&r, "통장거래", "일련번호")?,
                legacy_value(&r, "통장거래", "통장번호")?,
                legacy_date(
                    &legacy_value(&r, "통장거래", "거래일자")?,
                    "통장거래",
                    "거래일자",
                )?
                .ok_or("통장거래 날짜가 비어 있습니다.")?,
                legacy_value(&r, "통장거래", "적요")?,
                legacy_amount(
                    &legacy_value(&r, "통장거래", "입금액")?,
                    "통장거래",
                    "입금액",
                )?
                .to_string(),
                legacy_amount(
                    &legacy_value(&r, "통장거래", "출금액")?,
                    "통장거래",
                    "출금액",
                )?
                .to_string(),
                legacy_value(&r, "통장거래", "메모")?,
            ])
        })
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
    remap_legacy_ids(&mut entries, "account_entries")?;

    let mut cards = mdb_rows(folder, "asset.mdb", "카드정보")?
        .into_iter()
        .map(|r| {
            Ok(vec![
                legacy_value(&r, "카드정보", "일련번호")?,
                legacy_value(&r, "카드정보", "카드사명")?,
                legacy_value(&r, "카드정보", "카드명")?,
                legacy_value(&r, "카드정보", "결제일")?,
                legacy_value(&r, "카드정보", "카드번호")?,
                legacy_value(&r, "카드정보", "유효년")?,
                legacy_value(&r, "카드정보", "유효월")?,
                legacy_value(&r, "카드정보", "cyc번호")?,
                legacy_value(&r, "카드정보", "계좌번호")?,
                legacy_value(&r, "카드정보", "카드사용한도")?,
                legacy_value(&r, "카드정보", "현금서비스")?,
                legacy_value(&r, "카드정보", "대출한도")?,
                legacy_datetime(
                    &legacy_value(&r, "카드정보", "발행일")?,
                    "카드정보",
                    "발행일",
                )?
                .unwrap_or_default(),
                legacy_value(&r, "카드정보", "비고")?,
                legacy_value(&r, "카드정보", "번호")?,
                legacy_value(&r, "카드정보", "결제기간1")?,
                legacy_value(&r, "카드정보", "결제기간2")?,
                legacy_value(&r, "카드정보", "결제기간3")?,
                legacy_value(&r, "카드정보", "결제기간4")?,
                legacy_value(&r, "카드정보", "현금기간1")?,
                legacy_value(&r, "카드정보", "현금기간2")?,
                legacy_value(&r, "카드정보", "현금기간3")?,
                legacy_value(&r, "카드정보", "현금기간4")?,
                legacy_value(&r, "카드정보", "s1")?,
                legacy_value(&r, "카드정보", "s2")?,
            ])
        })
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;

    let mut charges = mdb_rows(folder, "asset.mdb", "카드거래")?
        .into_iter()
        .map(|r| {
            Ok(vec![
                legacy_value(&r, "카드거래", "일련번호")?,
                legacy_value(&r, "카드거래", "카드번호")?,
                legacy_date(
                    &legacy_value(&r, "카드거래", "거래일자")?,
                    "카드거래",
                    "거래일자",
                )?
                .unwrap_or_default(),
                legacy_value(&r, "카드거래", "적요")?,
                legacy_amount(
                    &legacy_value(&r, "카드거래", "사용금액")?,
                    "카드거래",
                    "사용금액",
                )?
                .to_string(),
                legacy_amount(
                    &legacy_value(&r, "카드거래", "수수료")?,
                    "카드거래",
                    "수수료",
                )?
                .to_string(),
                legacy_value(&r, "카드거래", "할부개월")?,
                if legacy_value(&r, "카드거래", "결제여부")? == "1" {
                    "1".into()
                } else {
                    "0".into()
                },
                legacy_date(
                    &legacy_value(&r, "카드거래", "결제일")?,
                    "카드거래",
                    "결제일",
                )?
                .unwrap_or_default(),
                legacy_value(&r, "카드거래", "메모")?,
                String::new(),
            ])
        })
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
    remap_legacy_ids(&mut charges, "card_charges")?;

    let mut account_by_number = HashMap::new();
    for account in &accounts {
        if !account[5].trim().is_empty() {
            account_by_number
                .entry(account[5].clone())
                .or_insert(account[0].clone());
        }
    }
    for card in &mut cards {
        card.push(account_by_number.get(&card[8]).cloned().unwrap_or_default());
    }
    let mut category_matches = HashMap::<(String, String, String), Vec<String>>::new();
    for row in &ledger {
        category_matches
            .entry((row[1].clone(), row[2].clone(), row[4].clone()))
            .or_default()
            .push(row[5].clone());
    }
    for charge in &mut charges {
        let key = (charge[2].clone(), charge[3].clone(), charge[4].clone());
        charge.push(
            category_matches
                .get_mut(&key)
                .and_then(|values| values.first().cloned())
                .unwrap_or_default(),
        );
        if let Some(values) = category_matches.get_mut(&key) {
            if !values.is_empty() {
                values.remove(0);
            }
        }
    }

    let mut db = db.lock().map_err(|_| "데이터베이스 잠금에 실패했습니다.")?;
    let tx = db.transaction()?;
    for table in [
        "card_charges",
        "cards",
        "account_entries",
        "accounts",
        "ledger",
        "categories",
        "category_groups",
        "item_templates",
        "settings",
    ] {
        tx.execute(&format!("DELETE FROM {table}"), [])?;
    }
    tx.execute("DELETE FROM sqlite_sequence WHERE name IN ('ledger','account_entries','card_charges','item_templates')", [])?;
    tx.execute("INSERT INTO settings(setting_key,setting_value) VALUES ('settle_day','25'),('app_password','')", [])?;
    for (code, name) in groups {
        tx.execute(
            "INSERT INTO category_groups(code,name) VALUES (?,?)",
            params![code, name],
        )?;
    }
    for (code, name) in categories {
        tx.execute(
            "INSERT INTO categories(code,name) VALUES (?,?)",
            params![code, name],
        )?;
    }
    for row in ledger {
        tx.execute("INSERT INTO ledger(id,date,title,income,expense,category_code,memo) VALUES (?,?,?,?,?,?,?)", params![row[0].parse::<i64>()?, row[1], row[2], row[3].parse::<i64>()?, row[4].parse::<i64>()?, if row[5].is_empty() { None } else { Some(row[5].clone()) }, if row[6].is_empty() { None } else { Some(row[6].clone()) }])?;
    }
    for row in accounts {
        tx.execute("INSERT INTO accounts(id,bank,name,owner,init_balance,account_number,issued_date,maturity_date,memo,legacy_number,s1,s2,is_active) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)", params![row[0].parse::<i64>()?, row[1], row[2], row[3], row[4].parse::<i64>()?, row[5], row[6], row[7], row[8], row[9].parse::<i64>().ok(), row[10], row[11], row[12].parse::<i64>().ok()])?;
    }
    for row in entries {
        tx.execute("INSERT INTO account_entries(id,account_id,date,title,deposit,withdrawal,memo) VALUES (?,?,?,?,?,?,?)", params![row[0].parse::<i64>()?, row[1].parse::<i64>()?, row[2], row[3], row[4].parse::<i64>()?, row[5].parse::<i64>()?, if row[6].is_empty() { None } else { Some(row[6].clone()) }])?;
    }
    for row in cards {
        tx.execute("INSERT INTO cards(id,company,name,pay_day,card_number,expiry_year,expiry_month,cycle_number,account_number,credit_limit,cash_service_limit,loan_limit,issued_at,memo,legacy_number,payment_period_1,payment_period_2,payment_period_3,payment_period_4,cash_period_1,cash_period_2,cash_period_3,cash_period_4,s1,s2,account_id) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)", rusqlite::params_from_iter(row.iter().map(|v| if v.is_empty() { None } else { Some(v.as_str()) })))?;
    }
    for row in charges {
        tx.execute("INSERT INTO card_charges(id,card_id,used_date,title,amount,fee,installments,paid,pay_date,memo,category_code) VALUES (?,?,?,?,?,?,?,?,?,?,?)", params![row[0].parse::<i64>()?, row[1].parse::<i64>()?, row[2], row[3], row[4].parse::<i64>()?, row[5].parse::<i64>()?, row[6].parse::<i64>().unwrap_or(0), row[7].parse::<i64>()?, row[8], if row[9].is_empty() { None } else { Some(row[9].clone()) }, if row[10].is_empty() { None } else { Some(row[10].clone()) }])?;
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use std::sync::{Arc, Mutex};

    #[test]
    fn dates_accept_mdb_datetime_values() {
        assert_eq!(
            legacy_date("2009-08-06 00:00:00", "test", "date").unwrap(),
            Some("2009-08-06".to_owned())
        );
        assert!(legacy_date("2009-08-06 invalid", "test", "date").is_err());
    }

    #[test]
    #[ignore = "requires the example MDB files"]
    fn imports_example_databases() -> Result<(), Box<dyn std::error::Error>> {
        let folder = FsPath::new(env!("CARGO_MANIFEST_DIR")).join("example");
        let connection = Connection::open_in_memory()?;
        connection.execute_batch(include_str!("../schema.sql"))?;
        let db = Arc::new(Mutex::new(connection));
        import_legacy(&folder, &db)?;

        let connection = db.lock().map_err(|_| "database lock failed")?;
        for (database, source, target) in [
            ("homemaster.mdb", "계정분류", "category_groups"),
            ("homemaster.mdb", "계정과목", "categories"),
            ("homemaster.mdb", "내역", "ledger"),
            ("asset.mdb", "통장정보", "accounts"),
            ("asset.mdb", "통장거래", "account_entries"),
            ("asset.mdb", "카드정보", "cards"),
            ("asset.mdb", "카드거래", "card_charges"),
        ] {
            let source_count = mdb_rows(&folder, database, source)?.len();
            let target_count: usize =
                connection.query_row(&format!("SELECT COUNT(*) FROM {target}"), [], |row| {
                    row.get(0)
                })?;
            assert_eq!(source_count, target_count, "row count for {source}");
        }

        let mut expected = mdb_rows(&folder, "homemaster.mdb", "내역")?
            .into_iter()
            .map(|row| {
                Ok((
                    legacy_date(&legacy_value(&row, "내역", "날짜")?, "내역", "날짜")?
                        .ok_or("date missing")?,
                    legacy_value(&row, "내역", "품목")?,
                    legacy_amount(&legacy_value(&row, "내역", "수입")?, "내역", "수입")?,
                    legacy_amount(&legacy_value(&row, "내역", "지출")?, "내역", "지출")?,
                ))
            })
            .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
        assert!(!expected.is_empty(), "example ledger should not be empty");
        let mut stmt = connection.prepare("SELECT date, title, income, expense FROM ledger")?;
        let mut actual = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        expected.sort_unstable();
        actual.sort_unstable();
        assert!(actual == expected, "imported ledger values differ from MDB");
        Ok(())
    }
}
