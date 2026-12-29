//! 자동 생성한 가계부·통장·카드 결제 내역의 연결(TID)을 관리한다.
//! 호출자는 여러 문장이 함께 반영되도록 DB 트랜잭션 안에서 사용해야 한다.
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

#[derive(Clone, Copy)]
pub(super) enum Side {
    Ledger,
    AccountEntry,
}

impl Side {
    fn column(self) -> &'static str {
        match self {
            Side::Ledger => "ledger_id",
            Side::AccountEntry => "account_entry_id",
        }
    }
}

pub(super) fn link_account_ledger(
    db: &Connection,
    ledger_id: i64,
    account_entry_id: i64,
) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO transaction_links(kind,ledger_id,account_entry_id) VALUES('account_ledger',?,?)",
        [ledger_id, account_entry_id],
    )?;
    Ok(())
}

pub(super) fn link_card_payment(
    db: &Connection,
    ledger_id: i64,
    account_entry_id: i64,
    card_charge_id: &str,
) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO transaction_links(kind,ledger_id,account_entry_id,card_charge_id)
         VALUES('card_payment',?,?,?)",
        params![ledger_id, account_entry_id, card_charge_id],
    )?;
    Ok(())
}

pub(super) fn link_transfer(
    db: &Connection,
    withdrawal_entry_id: i64,
    deposit_entry_id: i64,
    fee: i64,
) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO transfer_links(withdrawal_entry_id,deposit_entry_id,fee) VALUES(?,?,?)",
        [withdrawal_entry_id, deposit_entry_id, fee],
    )?;
    Ok(())
}

struct Transfer {
    withdrawal: i64,
    deposit: i64,
    fee: i64,
}

fn transfer(db: &Connection, entry_id: i64) -> rusqlite::Result<Option<Transfer>> {
    db.query_row(
        "SELECT withdrawal_entry_id,deposit_entry_id,fee FROM transfer_links
         WHERE withdrawal_entry_id=?1 OR deposit_entry_id=?1",
        [entry_id],
        |row| {
            Ok(Transfer {
                withdrawal: row.get(0)?,
                deposit: row.get(1)?,
                fee: row.get(2)?,
            })
        },
    )
    .optional()
}

/// 이체 행에 저장할 수 없는 금액이면 사용자에게 보일 이유를 돌려준다.
pub(super) fn transfer_amount_error(
    db: &Connection,
    entry_id: i64,
    deposit: i64,
    withdrawal: i64,
) -> rusqlite::Result<Option<&'static str>> {
    let Some(link) = transfer(db, entry_id)? else {
        return Ok(None);
    };
    Ok(if link.withdrawal == entry_id {
        (deposit != 0 || withdrawal <= link.fee)
            .then_some("이체 출금액은 수수료보다 커야 하며 입금으로 바꿀 수 없습니다.")
    } else {
        (withdrawal != 0 || deposit <= 0 || deposit.checked_add(link.fee).is_none())
            .then_some("이체 입금액이 올바르지 않으며 출금으로 바꿀 수 없습니다.")
    })
}

/// 분류와 메모는 통장마다 다를 수 있어 날짜·품목·금액만 반영한다.
fn sync_transfer(db: &Connection, id: i64) -> rusqlite::Result<()> {
    let Some(link) = transfer(db, id)? else {
        return Ok(());
    };
    let (partner, amounts) = if link.withdrawal == id {
        (link.deposit, "deposit=source.withdrawal-?3")
    } else {
        (link.withdrawal, "withdrawal=source.deposit+?3")
    };
    db.execute(
        &format!(
            "UPDATE account_entries SET date=source.date,transaction_date=source.transaction_date,
                 title=source.title,{amounts}
             FROM (SELECT * FROM account_entries WHERE id=?1) AS source
             WHERE account_entries.id=?2"
        ),
        [id, partner, link.fee],
    )?;
    Ok(())
}

/// 수정한 쪽의 값을 연결된 짝 행에 반영한다. 연결이 없으면 아무것도 바꾸지 않는다.
pub(super) fn sync_from(db: &Connection, side: Side, id: i64) -> rusqlite::Result<()> {
    let sql = match side {
        Side::Ledger => {
            "UPDATE account_entries
             SET (date,transaction_date,title,deposit,withdrawal,category_code,memo) =
                 (SELECT date,transaction_date,title,income,expense,category_code,memo
                  FROM ledger WHERE id=?1)
             WHERE id=(SELECT account_entry_id FROM transaction_links WHERE ledger_id=?1)"
        }
        Side::AccountEntry => {
            "UPDATE ledger
             SET (date,transaction_date,title,income,expense,category_code,memo) =
                 (SELECT date,transaction_date,COALESCE(title,''),deposit,withdrawal,category_code,memo
                  FROM account_entries WHERE id=?1)
             WHERE id=(SELECT ledger_id FROM transaction_links WHERE account_entry_id=?1)"
        }
    };
    db.execute(sql, [id])?;
    if matches!(side, Side::AccountEntry) {
        sync_transfer(db, id)?;
    }
    Ok(())
}

pub(super) fn linked_ledger_id(
    db: &Connection,
    account_entry_id: i64,
) -> rusqlite::Result<Option<i64>> {
    db.query_row(
        "SELECT ledger_id FROM transaction_links WHERE account_entry_id=?",
        [account_entry_id],
        |row| row.get(0),
    )
    .optional()
}

/// 목록 행에서 이동할 수 있는 연결 대상을 돌려준다. `kind`는 화면의 행 종류이다.
pub(super) fn targets(db: &Connection, kind: &str, id: i64) -> rusqlite::Result<Option<Value>> {
    if let ("account_entry", Some(link)) = (kind, transfer(db, id)?) {
        let partner = if link.withdrawal == id {
            link.deposit
        } else {
            link.withdrawal
        };
        return db
            .query_row(
                "SELECT date,account_id FROM account_entries WHERE id=?",
                [partner],
                |row| {
                    Ok(json!({"transfer": true, "account": {"id": partner.to_string(),
                        "date": row.get::<_, String>(0)?, "owner": row.get::<_, i64>(1)?.to_string()}}))
                },
            )
            .optional();
    }
    let column = match kind {
        "ledger" => "ledger_id",
        "account_entry" => "account_entry_id",
        _ => "card_charge_id",
    };
    db.query_row(
        &format!(
            "SELECT l.id,l.date,a.id,a.date,a.account_id,ch.id,ch.pay_date,ch.card_id
             FROM transaction_links t
             JOIN ledger l ON l.id=t.ledger_id
             JOIN account_entries a ON a.id=t.account_entry_id
             LEFT JOIN card_charges ch ON ch.id=t.card_charge_id
             WHERE t.{column}=? ORDER BY t.id DESC LIMIT 1"
        ),
        [id],
        |row| {
            let mut targets = json!({
                "ledger": {"id": row.get::<_, i64>(0)?.to_string(), "date": row.get::<_, String>(1)?},
                "account": {"id": row.get::<_, i64>(2)?.to_string(), "date": row.get::<_, String>(3)?,
                    "owner": row.get::<_, i64>(4)?.to_string()},
            });
            if let Some(charge) = row.get::<_, Option<i64>>(5)? {
                targets["card"] = json!({"id": charge.to_string(), "date": row.get::<_, Option<String>>(6)?,
                    "owner": row.get::<_, i64>(7)?.to_string()});
            }
            if let Some(object) = targets.as_object_mut() {
                object.remove(match kind {
                    "ledger" => "ledger",
                    "account_entry" => "account",
                    _ => "card",
                });
            }
            Ok(targets)
        },
    )
    .optional()
}

/// 연결이 있는 행에만 `links`를 덧붙인다.
pub(super) fn attach(db: &Connection, kind: &str, rows: &mut [Value]) -> rusqlite::Result<()> {
    for row in rows {
        let Some(id) = row["id"].as_str().and_then(|id| id.parse().ok()) else {
            continue;
        };
        if let Some(targets) = targets(db, kind, id)? {
            row["links"] = targets;
        }
    }
    Ok(())
}

/// 행을 삭제한다. 연결된 행이면 짝 행도 삭제하고, 남은 결제 기록이 없는 카드 건은 미결제로 돌린다.
pub(super) fn delete_row(db: &Connection, side: Side, id: i64) -> rusqlite::Result<usize> {
    if let (Side::AccountEntry, Some(link)) = (side, transfer(db, id)?) {
        db.execute(
            "DELETE FROM transfer_links WHERE withdrawal_entry_id=?",
            [link.withdrawal],
        )?;
        db.execute(
            "DELETE FROM account_entries WHERE id IN (?,?)",
            [link.withdrawal, link.deposit],
        )?;
        return Ok(1);
    }
    let link = db
        .query_row(
            &format!(
                "SELECT ledger_id,account_entry_id,card_charge_id FROM transaction_links WHERE {}=?",
                side.column()
            ),
            [id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                ))
            },
        )
        .optional()?;
    let Some((ledger_id, account_entry_id, card_charge_id)) = link else {
        let table = match side {
            Side::Ledger => "ledger",
            Side::AccountEntry => "account_entries",
        };
        return db.execute(&format!("DELETE FROM {table} WHERE id=?"), [id]);
    };
    db.execute(
        "DELETE FROM transaction_links WHERE ledger_id=?",
        [ledger_id],
    )?;
    db.execute("DELETE FROM ledger WHERE id=?", [ledger_id])?;
    db.execute("DELETE FROM account_entries WHERE id=?", [account_entry_id])?;
    if let Some(charge) = card_charge_id {
        db.execute(
            "UPDATE card_charges SET paid=0 WHERE id=?1
             AND NOT EXISTS(SELECT 1 FROM transaction_links WHERE card_charge_id=?1)",
            [charge],
        )?;
    }
    Ok(1)
}

/// 카드 건을 지우기 전에 결제 기록은 남기고 통장·가계부 연결로 바꾼다.
pub(super) fn detach_card_charge(db: &Connection, card_charge_id: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE transaction_links SET kind='account_ledger',card_charge_id=NULL WHERE card_charge_id=?",
        [card_charge_id],
    )?;
    Ok(())
}

pub(super) fn detach_card(db: &Connection, card_id: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE transaction_links SET kind='account_ledger',card_charge_id=NULL
         WHERE card_charge_id IN (SELECT id FROM card_charges WHERE card_id=?)",
        params![card_id],
    )?;
    Ok(())
}

pub(super) fn detach_account(db: &Connection, account_id: i64) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM transfer_links
         WHERE withdrawal_entry_id IN (SELECT id FROM account_entries WHERE account_id=?1)
            OR deposit_entry_id IN (SELECT id FROM account_entries WHERE account_id=?1)",
        [account_id],
    )?;
    db.execute(
        "DELETE FROM transaction_links
         WHERE account_entry_id IN (SELECT id FROM account_entries WHERE account_id=?)",
        [account_id],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        db.execute_batch(include_str!("../../schema.sql")).unwrap();
        db.execute_batch(
            "INSERT INTO ledger(id,date,title,expense) VALUES(1,'2026-01-10','a',100),(2,'2026-01-10','b',100);
             INSERT INTO account_entries(id,account_id,date,title,withdrawal) VALUES(1,7,'2026-01-10','a',100),(2,7,'2026-01-10','b',100);
             INSERT INTO card_charges(id,card_id,title,amount,paid) VALUES(5,3,'a',100,1);",
        )
        .unwrap();
        db
    }

    fn number(db: &Connection, sql: &str) -> i64 {
        db.query_row(sql, [], |row| row.get(0)).unwrap()
    }

    #[test]
    fn edits_are_mirrored_in_both_directions_only_for_linked_rows() {
        let db = database();
        link_account_ledger(&db, 1, 1).unwrap();
        db.execute("UPDATE ledger SET income=30,expense=0 WHERE id=1", [])
            .unwrap();
        sync_from(&db, Side::Ledger, 1).unwrap();
        assert_eq!(
            number(&db, "SELECT deposit FROM account_entries WHERE id=1"),
            30
        );
        db.execute(
            "UPDATE account_entries SET deposit=0,withdrawal=40 WHERE id=1",
            [],
        )
        .unwrap();
        sync_from(&db, Side::AccountEntry, 1).unwrap();
        assert_eq!(number(&db, "SELECT expense FROM ledger WHERE id=1"), 40);
        assert_eq!(number(&db, "SELECT expense FROM ledger WHERE id=2"), 100);
    }

    #[test]
    fn charge_returns_to_unpaid_only_after_its_last_payment_is_deleted() {
        let db = database();
        link_card_payment(&db, 1, 1, "5").unwrap();
        link_card_payment(&db, 2, 2, "5").unwrap();
        assert_eq!(delete_row(&db, Side::Ledger, 1).unwrap(), 1);
        assert_eq!(number(&db, "SELECT paid FROM card_charges"), 1);
        assert_eq!(delete_row(&db, Side::AccountEntry, 2).unwrap(), 1);
        assert_eq!(number(&db, "SELECT paid FROM card_charges"), 0);
        assert_eq!(number(&db, "SELECT COUNT(*) FROM ledger"), 0);
        assert_eq!(number(&db, "SELECT COUNT(*) FROM account_entries"), 0);
    }

    #[test]
    fn detaching_keeps_payment_rows_and_allows_charge_deletion() {
        let db = database();
        link_card_payment(&db, 1, 1, "5").unwrap();
        assert!(db.execute("DELETE FROM card_charges", []).is_err());
        detach_card(&db, 3).unwrap();
        db.execute("DELETE FROM card_charges", []).unwrap();
        assert_eq!(
            number(
                &db,
                "SELECT COUNT(*) FROM transaction_links WHERE kind='account_ledger'"
            ),
            1
        );
        detach_account(&db, 7).unwrap();
        db.execute("DELETE FROM account_entries", []).unwrap();
        assert_eq!(number(&db, "SELECT COUNT(*) FROM ledger"), 2);
    }

    #[test]
    fn list_rows_expose_only_their_other_linked_targets() {
        let db = database();
        link_card_payment(&db, 1, 1, "5").unwrap();
        let ledger = targets(&db, "ledger", 1).unwrap().unwrap();
        assert!(ledger.get("ledger").is_none());
        assert_eq!(ledger["account"]["owner"], "7");
        assert_eq!(ledger["card"]["id"], "5");
        assert!(targets(&db, "card_charge", 5)
            .unwrap()
            .unwrap()
            .get("card")
            .is_none());
        assert!(targets(&db, "ledger", 2).unwrap().is_none());
    }

    #[test]
    fn transfer_rows_keep_fee_direction_and_separate_memos() {
        let db = database();
        db.execute_batch(
            "UPDATE account_entries SET account_id=8,withdrawal=0,deposit=90,memo='in' WHERE id=2;",
        )
        .unwrap();
        link_transfer(&db, 1, 2, 10).unwrap();
        db.execute("UPDATE account_entries SET deposit=200 WHERE id=2", [])
            .unwrap();
        sync_from(&db, Side::AccountEntry, 2).unwrap();
        assert_eq!(
            number(&db, "SELECT withdrawal FROM account_entries WHERE id=1"),
            210
        );
        db.execute(
            "UPDATE account_entries SET withdrawal=60,title='t' WHERE id=1",
            [],
        )
        .unwrap();
        sync_from(&db, Side::AccountEntry, 1).unwrap();
        assert_eq!(
            number(
                &db,
                "SELECT deposit FROM account_entries WHERE id=2 AND title='t' AND memo='in'"
            ),
            50
        );
        assert!(transfer_amount_error(&db, 1, 0, 10).unwrap().is_some());
        assert!(transfer_amount_error(&db, 2, 0, 5).unwrap().is_some());
        assert_eq!(
            targets(&db, "account_entry", 1).unwrap().unwrap()["account"]["owner"],
            "8"
        );
        assert_eq!(delete_row(&db, Side::AccountEntry, 2).unwrap(), 1);
        assert_eq!(number(&db, "SELECT COUNT(*) FROM account_entries"), 0);
    }
}
