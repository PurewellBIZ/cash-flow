use crate::storage::{seed_default_templates, Db};
use chrono::{Duration, NaiveDate, NaiveDateTime};
use jetdb::{read_catalog, read_table_def, read_table_rows, PageReader, Value as JetValue};
use rusqlite::{params, Transaction};
use std::{
    collections::{HashMap, HashSet},
    path::Path as FsPath,
};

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

fn legacy_account_active(value: &str) -> Result<Option<i64>, Box<dyn std::error::Error>> {
    match value.trim() {
        "0" => Ok(Some(1)),
        "1" => Ok(Some(0)),
        "" => Ok(None),
        value => Err(format!("통장정보: 잘못된 사용여부: {value}").into()),
    }
}

fn legacy_card_expiry(year: &str, month: &str) -> Result<(Option<i64>, Option<i64>), String> {
    let convert = |value: &str, field: &str, max: i64, offset: i64| {
        let value = value.trim();
        if value.is_empty() {
            return Ok(None);
        }
        match value.parse::<i64>() {
            Ok(value) if (0..=max).contains(&value) => Ok(Some(value + offset)),
            _ => Err(format!("카드정보: 잘못된 {field}: {value}")),
        }
    };
    Ok((
        convert(year, "유효년", 7998, 2001)?,
        convert(month, "유효월", 11, 1)?,
    ))
}

fn legacy_billing_period(values: &[String]) -> Option<[i64; 4]> {
    let start_month = values[0].trim().parse::<i64>().ok()?;
    let start_day = values[1].trim().parse::<i64>().ok()?;
    let end_month = values[2].trim().parse::<i64>().ok()?;
    let end_day = values[3].trim().parse::<i64>().ok()?;
    if start_month != 1
        || end_month != 1
        || !(0..=30).contains(&start_day)
        || !(0..=30).contains(&end_day)
        || start_day > end_day
    {
        return None;
    }
    Some([-1, start_day + 1, -1, end_day + 1])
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

fn reset_card_tables_for_import(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    tx.execute_batch("DROP TABLE IF EXISTS card_charges; DROP TABLE IF EXISTS cards;")?;
    tx.execute_batch(include_str!("../schema.sql"))
}

fn normalize_templates(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    for table in ["item_templates", "bank_templates", "card_company_templates"] {
        let mut rows = {
            let mut statement = tx.prepare(&format!("SELECT id,title FROM {table} ORDER BY id"))?;
            let rows = statement
                .query_map([], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows
        };
        rows.sort_by_key(|(id, title)| (title != title.trim(), *id));
        let mut seen = HashSet::new();
        let mut retained = Vec::new();
        for (id, title) in rows {
            let trimmed = title.trim().to_owned();
            if seen.insert(trimmed.clone()) {
                if trimmed != title {
                    retained.push((id, trimmed));
                }
            } else {
                tx.execute(&format!("DELETE FROM {table} WHERE id=?"), [id])?;
            }
        }
        for (id, title) in retained {
            tx.execute(
                &format!("UPDATE {table} SET title=? WHERE id=?"),
                params![title, id],
            )?;
        }
    }
    Ok(())
}

fn legacy_card_account(value: &str, account_ids: &HashSet<i64>) -> Result<Option<i64>, String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let id = value
        .parse::<i64>()
        .map_err(|_| "연결 통장 일련번호가 올바르지 않습니다.".to_string())?;
    if !account_ids.contains(&id) {
        return Err("연결 통장의 일련번호를 찾을 수 없습니다.".to_string());
    }
    Ok(Some(id))
}

pub(crate) fn import_legacy(
    folder: &FsPath,
    db: &Db,
    progress: &mut impl FnMut(u8, &'static str),
) -> Result<(), Box<dyn std::error::Error>> {
    progress(2, "계정분류 읽는 중");
    let groups = mdb_rows(folder, "homemaster.mdb", "계정분류")?
        .into_iter()
        .map(|r| {
            Ok((
                legacy_value(&r, "계정분류", "계정분류")?,
                legacy_value(&r, "계정분류", "설명")?,
            ))
        })
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
    progress(3, "계정과목 읽는 중");
    let categories = mdb_rows(folder, "homemaster.mdb", "계정과목")?
        .into_iter()
        .map(|r| {
            Ok((
                legacy_value(&r, "계정과목", "계정코드")?,
                legacy_value(&r, "계정과목", "계정과목")?,
            ))
        })
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;

    progress(4, "가계부 거래 읽는 중");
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

    progress(5, "통장 정보 읽는 중");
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

    progress(6, "통장 거래 읽는 중");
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

    progress(7, "카드 정보 읽는 중");
    let mut cards = mdb_rows(folder, "asset.mdb", "카드정보")?
        .into_iter()
        .map(|r| {
            let limit = |field| -> Result<String, Box<dyn std::error::Error>> {
                let value = legacy_value(&r, "카드정보", field)?;
                if value.trim().is_empty() {
                    Ok(String::new())
                } else {
                    Ok(legacy_amount(&value, "카드정보", field)?.to_string())
                }
            };
            let (expiry_year, expiry_month) = legacy_card_expiry(
                &legacy_value(&r, "카드정보", "유효년")?,
                &legacy_value(&r, "카드정보", "유효월")?,
            )?;
            Ok(vec![
                legacy_value(&r, "카드정보", "일련번호")?,
                legacy_value(&r, "카드정보", "카드사명")?,
                legacy_value(&r, "카드정보", "카드명")?,
                legacy_value(&r, "카드정보", "결제일")?,
                legacy_value(&r, "카드정보", "카드번호")?,
                expiry_year
                    .map(|value| value.to_string())
                    .unwrap_or_default(),
                expiry_month
                    .map(|value| value.to_string())
                    .unwrap_or_default(),
                legacy_value(&r, "카드정보", "cyc번호")?,
                legacy_value(&r, "카드정보", "계좌번호")?,
                limit("카드사용한도")?,
                limit("현금서비스")?,
                limit("대출한도")?,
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

    progress(8, "카드 거래 읽는 중");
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

    progress(9, "거래와 계정 연결 중");
    let account_ids = accounts
        .iter()
        .map(|account| account[0].trim().parse::<i64>())
        .collect::<Result<HashSet<_>, _>>()?;
    for card in &mut cards {
        let account_id = legacy_card_account(&card[8], &account_ids)
            .map_err(|message| format!("카드정보 일련번호 {}: {message}", card[0]))?;
        card.push(account_id.map(|id| id.to_string()).unwrap_or_default());
        let period = legacy_billing_period(&card[15..19]);
        card.extend((0..4).map(|index| {
            period
                .map(|values| values[index].to_string())
                .unwrap_or_default()
        }));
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

    progress(10, "데이터 교체 준비 중");
    let mut db = db.lock().map_err(|_| "데이터베이스 잠금에 실패했습니다.")?;
    let tx = db.transaction()?;
    // 카드 테이블을 다시 만들기 전에 참조부터 지운다.
    tx.execute("DELETE FROM transaction_links", [])?;
    tx.execute("DELETE FROM transfer_links", [])?;
    reset_card_tables_for_import(&tx)?;
    normalize_templates(&tx)?;
    seed_default_templates(&tx, true, true)?;
    for table in [
        "card_charges",
        "cards",
        "account_entries",
        "accounts",
        "ledger",
        "categories",
        "category_groups",
    ] {
        tx.execute(&format!("DELETE FROM {table}"), [])?;
    }
    tx.execute(
        "DELETE FROM sqlite_sequence WHERE name IN ('ledger','account_entries','card_charges')",
        [],
    )?;
    progress(11, "계정분류와 계정과목 저장 중");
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
    progress(12, "가계부 거래 저장 중");
    for row in ledger {
        tx.execute("INSERT INTO ledger(id,date,title,income,expense,category_code,memo) VALUES (?,?,?,?,?,?,?)", params![row[0].parse::<i64>()?, row[1], row[2], row[3].parse::<i64>()?, row[4].parse::<i64>()?, if row[5].is_empty() { None } else { Some(row[5].clone()) }, if row[6].is_empty() { None } else { Some(row[6].clone()) }])?;
    }
    progress(13, "통장 정보 저장 중");
    for row in accounts {
        tx.execute("INSERT INTO accounts(id,bank,name,owner,init_balance,account_number,issued_date,maturity_date,memo,legacy_number,s1,s2,is_active) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)", params![row[0].parse::<i64>()?, row[1], row[2], row[3], row[4].parse::<i64>()?, row[5], row[6], row[7], row[8], row[9].parse::<i64>().ok(), row[10], row[11], legacy_account_active(&row[12])?])?;
    }
    progress(14, "통장 거래 저장 중");
    for row in entries {
        tx.execute("INSERT INTO account_entries(id,account_id,date,title,deposit,withdrawal,memo) VALUES (?,?,?,?,?,?,?)", params![row[0].parse::<i64>()?, row[1].parse::<i64>()?, row[2], row[3], row[4].parse::<i64>()?, row[5].parse::<i64>()?, if row[6].is_empty() { None } else { Some(row[6].clone()) }])?;
    }
    progress(15, "카드 정보 저장 중");
    for row in cards {
        tx.execute("INSERT INTO cards(id,company,name,pay_day,card_number,expiry_year,expiry_month,cycle_number,account_number,credit_limit,cash_service_limit,loan_limit,issued_at,memo,legacy_number,payment_period_1,payment_period_2,payment_period_3,payment_period_4,cash_period_1,cash_period_2,cash_period_3,cash_period_4,s1,s2,account_id,billing_start_month,billing_start_day,billing_end_month,billing_end_day) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)", rusqlite::params_from_iter(row.iter().map(|v| if v.is_empty() { None } else { Some(v.as_str()) })))?;
    }
    progress(16, "카드 거래 저장 중");
    for row in charges {
        tx.execute("INSERT INTO card_charges(id,card_id,used_date,title,amount,fee,installments,paid,pay_date,memo,category_code) VALUES (?,?,?,?,?,?,?,?,?,?,?)", params![row[0].parse::<i64>()?, row[1].parse::<i64>()?, row[2], row[3], row[4].parse::<i64>()?, row[5].parse::<i64>()?, row[6].parse::<i64>().unwrap_or(0), row[7].parse::<i64>()?, row[8], if row[9].is_empty() { None } else { Some(row[9].clone()) }, if row[10].is_empty() { None } else { Some(row[10].clone()) }])?;
    }
    progress(17, "변경 사항 확정 중");
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use std::sync::{Arc, Mutex};

    fn use_old_card_tables(db: &Connection) -> rusqlite::Result<()> {
        db.execute_batch(
            "DROP TABLE card_charges;
             DROP TABLE cards;
             CREATE TABLE cards(id INTEGER PRIMARY KEY, name TEXT);
             CREATE TABLE card_charges(id INTEGER PRIMARY KEY, card_id INTEGER);
             INSERT INTO cards VALUES(1, 'existing card');
             INSERT INTO card_charges VALUES(1, 1);",
        )
    }

    #[test]
    fn resetting_card_tables_rolls_back_on_failure() -> rusqlite::Result<()> {
        let mut db = Connection::open_in_memory()?;
        db.execute_batch(include_str!("../schema.sql"))?;
        use_old_card_tables(&db)?;
        {
            let tx = db.transaction()?;
            reset_card_tables_for_import(&tx)?;
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('cards') WHERE name='billing_start_month')",
                [],
                |row| row.get(0),
            )?;
            assert!(exists);
            assert!(tx
                .execute("INSERT INTO nonexistent_table VALUES(1)", [])
                .is_err());
        }
        let exists: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('cards') WHERE name='billing_start_month')",
            [],
            |row| row.get(0),
        )?;
        assert!(!exists);
        assert_eq!(
            db.query_row("SELECT name FROM cards WHERE id=1", [], |row| row
                .get::<_, String>(0))?,
            "existing card"
        );
        assert_eq!(
            db.query_row("SELECT card_id FROM card_charges WHERE id=1", [], |row| row
                .get::<_, i64>(0))?,
            1
        );
        Ok(())
    }

    #[test]
    fn account_usage_uses_legacy_convention() {
        assert_eq!(legacy_account_active("0").unwrap(), Some(1));
        assert_eq!(legacy_account_active("1").unwrap(), Some(0));
        assert_eq!(legacy_account_active("  ").unwrap(), None);
        assert!(legacy_account_active("2").is_err());
    }

    #[test]
    fn card_expiry_converts_legacy_indices_and_preserves_missing_fields() {
        assert_eq!(
            legacy_card_expiry("0008", "00").unwrap(),
            (Some(2009), Some(1))
        );
        assert_eq!(
            legacy_card_expiry("0", "11").unwrap(),
            (Some(2001), Some(12))
        );
        assert_eq!(legacy_card_expiry("7998", "").unwrap(), (Some(9999), None));
        assert_eq!(legacy_card_expiry("", "0").unwrap(), (None, Some(1)));
        assert_eq!(legacy_card_expiry("", "").unwrap(), (None, None));
        for (year, month) in [
            ("-1", "0"),
            ("7999", "0"),
            ("x", "0"),
            ("8", "12"),
            ("8", "-1"),
            ("8", "x"),
        ] {
            assert!(legacy_card_expiry(year, month).is_err());
        }
    }

    #[test]
    fn card_account_reference_uses_account_id() {
        let account_ids = HashSet::from([3, 42]);
        assert_eq!(legacy_card_account(" 003 ", &account_ids).unwrap(), Some(3));
        assert_eq!(legacy_card_account("", &account_ids).unwrap(), None);
        assert!(legacy_card_account("999", &account_ids).is_err());
        assert!(legacy_card_account("bank-account", &account_ids).is_err());
    }

    #[test]
    fn billing_period_converts_only_verified_legacy_codes() {
        let values = |items: [&str; 4]| items.map(str::to_string);
        assert_eq!(
            legacy_billing_period(&values(["1", "0", "1", "30"])),
            Some([-1, 1, -1, 31])
        );
        assert_eq!(legacy_billing_period(&values(["0", "0", "1", "30"])), None);
        assert_eq!(legacy_billing_period(&values(["1", "30", "1", "0"])), None);
    }

    #[test]
    fn dates_accept_mdb_datetime_values() {
        assert_eq!(
            legacy_date("2009-08-06 00:00:00", "test", "date").unwrap(),
            Some("2009-08-06".to_owned())
        );
        assert!(legacy_date("2009-08-06 invalid", "test", "date").is_err());
    }

    #[test]
    fn import_template_normalization_preserves_names_and_skips_duplicates(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut db = Connection::open_in_memory()?;
        db.execute_batch(include_str!("../schema.sql"))?;
        db.execute_batch(
            "INSERT INTO item_templates(id,title) VALUES(1,' item '),(2,'item'),(3,' other ');
             INSERT INTO bank_templates(id,title) VALUES(1,' KB국민은행 ');
             INSERT INTO card_company_templates(id,title) VALUES(1,' 신한카드 '),(2,'신한카드');",
        )?;
        db.execute(
            "INSERT INTO item_templates(id,title) VALUES(4,?)",
            ["\u{3000}한글\t"],
        )?;
        for _ in 0..2 {
            let tx = db.transaction()?;
            normalize_templates(&tx)?;
            seed_default_templates(&tx, true, true)?;
            tx.commit()?;
        }
        let items = db
            .prepare("SELECT id,title FROM item_templates ORDER BY id")?
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        assert_eq!(
            items,
            vec![(2, "item".into()), (3, "other".into()), (4, "한글".into())]
        );
        for (table, name, id) in [
            ("bank_templates", "KB국민은행", 1),
            ("card_company_templates", "신한카드", 2),
        ] {
            let (count, actual_id): (i64, i64) = db.query_row(
                &format!("SELECT COUNT(*),MIN(id) FROM {table} WHERE title=?"),
                [name],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            assert_eq!((count, actual_id), (1, id));
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires the example MDB files"]
    fn imports_example_databases() -> Result<(), Box<dyn std::error::Error>> {
        let folder = FsPath::new(env!("CARGO_MANIFEST_DIR")).join("example");
        let connection = Connection::open_in_memory()?;
        connection.execute_batch(include_str!("../schema.sql"))?;
        use_old_card_tables(&connection)?;
        connection.execute_batch(
            "INSERT INTO item_templates(title) VALUES(' preserved item '),('preserved item');
             INSERT INTO bank_templates(title) VALUES('preserved template'),(' KB국민은행 ');
             INSERT INTO card_company_templates(title) VALUES('preserved card template'),(' 신한카드 ');
             UPDATE settings SET setting_value='10' WHERE setting_key='settle_day';
             UPDATE settings SET setting_value='18' WHERE setting_key='font_size';
             INSERT INTO settings(setting_key,setting_value) VALUES('custom_setting','preserved');
             INSERT INTO ledger(date,title) VALUES('2000-01-01','existing ledger');
             CREATE TRIGGER reject_import BEFORE INSERT ON ledger
             BEGIN SELECT RAISE(FAIL,'test import failure'); END;",
        )?;
        let db = Arc::new(Mutex::new(connection));
        assert!(import_legacy(&folder, &db, &mut |_, _| {}).is_err());
        {
            let connection = db.lock().map_err(|_| "database lock failed")?;
            assert_eq!(
                connection.query_row("SELECT name FROM cards WHERE id=1", [], |row| row
                    .get::<_, String>(0))?,
                "existing card"
            );
            assert_eq!(
                connection.query_row("SELECT title FROM ledger", [], |row| row
                    .get::<_, String>(0))?,
                "existing ledger"
            );
            assert_eq!(
                connection.query_row("SELECT COUNT(*) FROM item_templates WHERE title IN (' preserved item ','preserved item')", [], |row| row.get::<_, i64>(0))?,
                2
            );
            assert_eq!(
                connection.query_row(
                    "SELECT COUNT(*) FROM bank_templates WHERE title=' KB국민은행 '",
                    [],
                    |row| row.get::<_, i64>(0)
                )?,
                1
            );
            assert_eq!(
                connection.query_row("SELECT COUNT(*) FROM bank_templates", [], |row| row
                    .get::<_, i64>(0))?,
                2
            );
            assert_eq!(
                connection
                    .query_row("SELECT COUNT(*) FROM card_company_templates", [], |row| row
                        .get::<_, i64>(0))?,
                2
            );
            let exists: bool = connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('cards') WHERE name='billing_start_month')",
                [],
                |row| row.get(0),
            )?;
            assert!(!exists);
            connection.execute_batch("DROP TRIGGER reject_import")?;
        }
        import_legacy(&folder, &db, &mut |_, _| {})?;

        let connection = db.lock().map_err(|_| "database lock failed")?;
        assert_eq!(
            connection.query_row(
                "SELECT COUNT(*) FROM item_templates WHERE title='preserved item'",
                [],
                |row| row.get::<_, i64>(0)
            )?,
            1
        );
        assert_eq!(
            connection.query_row("SELECT COUNT(*) FROM item_templates", [], |row| row
                .get::<_, i64>(0))?,
            1
        );
        assert_eq!(
            connection.query_row(
                "SELECT title FROM bank_templates WHERE title='preserved template'",
                [],
                |row| row.get::<_, String>(0)
            )?,
            "preserved template"
        );
        assert_eq!(
            connection.query_row(
                "SELECT COUNT(*) FROM bank_templates WHERE title='KB국민은행'",
                [],
                |row| row.get::<_, i64>(0)
            )?,
            1
        );
        assert_eq!(connection.query_row("SELECT COUNT(*) FROM card_company_templates WHERE title IN ('preserved card template', '신한카드')", [], |row| row.get::<_, i64>(0))?, 2);
        assert_eq!(
            connection.query_row(
                "SELECT setting_value FROM settings WHERE setting_key='settle_day'",
                [],
                |row| row.get::<_, String>(0)
            )?,
            "10"
        );
        assert_eq!(
            connection.query_row(
                "SELECT setting_value FROM settings WHERE setting_key='font_size'",
                [],
                |row| row.get::<_, String>(0)
            )?,
            "18"
        );
        assert_eq!(
            connection.query_row(
                "SELECT setting_value FROM settings WHERE setting_key='custom_setting'",
                [],
                |row| row.get::<_, String>(0)
            )?,
            "preserved"
        );
        assert_eq!(
            connection.query_row("SELECT COUNT(*) FROM bank_templates", [], |row| row
                .get::<_, i64>(0))?,
            24
        );
        assert_eq!(
            connection.query_row("SELECT COUNT(*) FROM card_company_templates", [], |row| row
                .get::<_, i64>(0))?,
            12
        );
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
            let target_count: i64 =
                connection.query_row(&format!("SELECT COUNT(*) FROM {target}"), [], |row| {
                    row.get(0)
                })?;
            assert_eq!(
                i64::try_from(source_count)?,
                target_count,
                "row count for {source}"
            );
        }
        let verified_periods: i64 = connection.query_row(
            "SELECT COUNT(*) FROM cards WHERE payment_period_1=1 AND payment_period_2=0 AND payment_period_3=1 AND payment_period_4=30",
            [],
            |row| row.get(0),
        )?;
        let imported_periods: i64 = connection.query_row(
            "SELECT COUNT(*) FROM cards WHERE payment_period_1=1 AND payment_period_2=0 AND payment_period_3=1 AND payment_period_4=30 AND billing_start_month=-1 AND billing_start_day=1 AND billing_end_month=-1 AND billing_end_day=31",
            [],
            |row| row.get(0),
        )?;
        assert!(verified_periods > 0);
        assert_eq!(verified_periods, imported_periods);
        for field in [
            "expiry_year",
            "expiry_month",
            "payment_period_1",
            "payment_period_2",
            "payment_period_3",
            "payment_period_4",
            "credit_limit",
            "cash_service_limit",
            "loan_limit",
        ] {
            let invalid: i64 = connection.query_row(
                &format!(
                    "SELECT COUNT(*) FROM cards WHERE typeof({field}) NOT IN ('integer','null')"
                ),
                [],
                |row| row.get(0),
            )?;
            assert_eq!(invalid, 0, "invalid type for {field}");
        }

        let account_rows = mdb_rows(&folder, "asset.mdb", "통장정보")?;
        assert!(
            !account_rows.is_empty(),
            "example accounts should not be empty"
        );
        for row in account_rows {
            let id: i64 = legacy_value(&row, "통장정보", "일련번호")?.parse()?;
            let expected = match legacy_value(&row, "통장정보", "사용여부")?.trim() {
                "0" => Some(1),
                "1" => Some(0),
                "" => None,
                value => return Err(format!("unexpected example account usage: {value}").into()),
            };
            let actual: Option<i64> =
                connection.query_row("SELECT is_active FROM accounts WHERE id=?", [id], |row| {
                    row.get(0)
                })?;
            assert_eq!(actual, expected, "account usage for id {id}");
        }

        let card_rows = mdb_rows(&folder, "asset.mdb", "카드정보")?;
        assert!(!card_rows.is_empty(), "example cards should not be empty");
        let mut linked_cards = 0;
        let mut verified_expiry_example = false;
        for row in card_rows {
            let id: i64 = legacy_value(&row, "카드정보", "일련번호")?.parse()?;
            let source_year = legacy_value(&row, "카드정보", "유효년")?;
            let source_month = legacy_value(&row, "카드정보", "유효월")?;
            let expected_year = if source_year.trim().is_empty() {
                None
            } else {
                Some(source_year.trim().parse::<i64>()? + 2001)
            };
            let expected_month = if source_month.trim().is_empty() {
                None
            } else {
                Some(source_month.trim().parse::<i64>()? + 1)
            };
            let actual_expiry: (Option<i64>, Option<i64>) = connection.query_row(
                "SELECT expiry_year,expiry_month FROM cards WHERE id=?",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            assert_eq!(
                actual_expiry,
                (expected_year, expected_month),
                "card expiry for id {id}"
            );
            if source_year.trim().parse::<i64>().ok() == Some(8)
                && source_month.trim().parse::<i64>().ok() == Some(0)
            {
                assert_eq!(actual_expiry, (Some(2009), Some(1)));
                verified_expiry_example = true;
            }
            let reference = legacy_value(&row, "카드정보", "계좌번호")?;
            let expected = if reference.trim().is_empty() {
                None
            } else {
                linked_cards += 1;
                Some(reference.trim().parse::<i64>()?)
            };
            let actual: Option<i64> =
                connection.query_row("SELECT account_id FROM cards WHERE id=?", [id], |row| {
                    row.get(0)
                })?;
            assert_eq!(actual, expected, "card account for id {id}");
            if let Some(account_id) = actual {
                let exists: bool = connection.query_row(
                    "SELECT EXISTS(SELECT 1 FROM accounts WHERE id=?)",
                    [account_id],
                    |row| row.get(0),
                )?;
                assert!(exists, "linked account for card {id}");
            }
        }
        assert!(
            linked_cards > 0,
            "example cards should have linked accounts"
        );
        assert!(
            verified_expiry_example,
            "example 0008-00 expiry should exist"
        );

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
