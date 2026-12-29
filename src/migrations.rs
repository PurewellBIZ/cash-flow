use rusqlite::Transaction;

pub(super) fn migrate(tx: &Transaction<'_>) -> Result<(), Box<dyn std::error::Error>> {
    let mut version: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if !(0..=3).contains(&version) {
        return Err(format!("지원하지 않는 데이터베이스 버전입니다: {version}").into());
    }
    if version == 0 {
        version = 1;
    }
    while version < 3 {
        match version {
            1 => migrate_to_2(tx)?,
            2 => migrate_to_3(tx)?,
            _ => return Err(format!("지원하지 않는 데이터베이스 버전입니다: {version}").into()),
        }
        version += 1;
    }
    Ok(())
}

fn migrate_to_3(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    for (table, column, definition) in [
        (
            "recurring_rules",
            "business_day_adjustment",
            "TEXT NOT NULL DEFAULT 'none' CHECK (business_day_adjustment IN ('none', 'previous', 'next'))",
        ),
        ("account_entries", "category_code", "TEXT"),
        ("accounts", "sort_order", "INTEGER NOT NULL DEFAULT 0"),
        ("cards", "sort_order", "INTEGER NOT NULL DEFAULT 0"),
    ] {
        let missing: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)
                AND NOT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name=?2)",
            [table, column],
            |row| row.get(0),
        )?;
        if missing {
            tx.execute(
                &format!("ALTER TABLE {table} ADD COLUMN {column} {definition}"),
                [],
            )?;
        }
    }
    tx.execute_batch(
        "CREATE TABLE
    IF NOT EXISTS transaction_links (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        kind TEXT NOT NULL CHECK (kind IN ('account_ledger', 'card_payment')),
        ledger_id INTEGER NOT NULL UNIQUE REFERENCES ledger (id) ON DELETE RESTRICT,
        account_entry_id INTEGER NOT NULL UNIQUE REFERENCES account_entries (id) ON DELETE RESTRICT,
        card_charge_id INTEGER REFERENCES card_charges (id) ON DELETE RESTRICT,
        CHECK ((kind = 'card_payment') = (card_charge_id IS NOT NULL))
    );

CREATE INDEX IF NOT EXISTS transaction_links_charge ON transaction_links (card_charge_id);
        PRAGMA user_version = 3;",
    )
}

fn migrate_to_2(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    for (table, sql) in [
        (
            "ledger",
            "ALTER TABLE ledger ADD COLUMN transaction_date TEXT",
        ),
        (
            "account_entries",
            "ALTER TABLE account_entries ADD COLUMN transaction_date TEXT",
        ),
    ] {
        let table_exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
            [table],
            |row| row.get(0),
        )?;
        let column_exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name='transaction_date')",
            [table],
            |row| row.get(0),
        )?;
        if table_exists && !column_exists {
            tx.execute(sql, [])?;
        }
    }
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS recurring_rules (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            frequency TEXT NOT NULL CHECK (frequency IN ('weekly', 'biweekly', 'monthly', 'bimonthly', 'quarterly', 'yearly')),
            anchor_month TEXT NOT NULL,
            execution_type TEXT NOT NULL CHECK (execution_type IN ('day', 'weekday')),
            execution_day INTEGER CHECK (execution_day BETWEEN 1 AND 31),
            execution_week INTEGER CHECK (execution_week BETWEEN 1 AND 5),
            execution_weekday INTEGER CHECK (execution_weekday BETWEEN 1 AND 7),
            anchor_date TEXT,
            target_type TEXT NOT NULL CHECK (target_type IN ('ledger', 'account', 'card')),
            target_id INTEGER,
            sync_ledger INTEGER NOT NULL DEFAULT 0 CHECK (sync_ledger IN (0, 1)),
            title TEXT NOT NULL,
            amount INTEGER NOT NULL CHECK (amount >= 0),
            category_code TEXT NOT NULL,
            end_month TEXT,
            memo TEXT,
            active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
            sort_order INTEGER NOT NULL DEFAULT 0,
            business_day_adjustment TEXT NOT NULL DEFAULT 'none' CHECK (business_day_adjustment IN ('none', 'previous', 'next')),
            CHECK (
                (target_type = 'ledger' AND target_id IS NULL AND sync_ledger = 0)
                OR (target_type = 'account' AND target_id IS NOT NULL)
                OR (target_type = 'card' AND target_id IS NOT NULL AND sync_ledger = 0)
            ),
            CHECK (
                (frequency IN ('weekly', 'biweekly') AND execution_type = 'weekday'
                    AND execution_day IS NULL AND execution_week IS NULL
                    AND execution_weekday IS NOT NULL)
                OR (frequency NOT IN ('weekly', 'biweekly') AND execution_type = 'day'
                    AND execution_day IS NOT NULL AND execution_week IS NULL
                    AND execution_weekday IS NULL AND anchor_date IS NULL)
                OR (frequency NOT IN ('weekly', 'biweekly') AND execution_type = 'weekday'
                    AND execution_day IS NULL AND execution_week IS NOT NULL
                    AND execution_weekday IS NOT NULL AND anchor_date IS NULL)
            ),
            CHECK (
                (frequency = 'biweekly' AND anchor_date IS NOT NULL)
                OR (frequency != 'biweekly' AND anchor_date IS NULL)
            )
        );
        CREATE INDEX IF NOT EXISTS recurring_rules_order ON recurring_rules (sort_order, id);
        CREATE TABLE IF NOT EXISTS recurring_runs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            rule_id INTEGER NOT NULL REFERENCES recurring_rules(id) ON DELETE RESTRICT,
            occurrence_date TEXT NOT NULL,
            status TEXT NOT NULL CHECK (status IN ('applied', 'skipped')),
            recorded_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            applied_at TEXT,
            applied_date TEXT,
            applied_amount INTEGER,
            applied_memo TEXT,
            ledger_id INTEGER,
            account_entry_id INTEGER,
            card_charge_id INTEGER,
            UNIQUE (rule_id, occurrence_date)
        );
        CREATE INDEX IF NOT EXISTS recurring_runs_period ON recurring_runs (occurrence_date, status);
        CREATE TABLE IF NOT EXISTS category_budgets (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            category_code TEXT NOT NULL,
            month TEXT NOT NULL DEFAULT '',
            amount INTEGER NOT NULL CHECK (amount >= 0),
            memo TEXT,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            UNIQUE (category_code, month)
        );
        CREATE INDEX IF NOT EXISTS category_budgets_month ON category_budgets (month, category_code);
        PRAGMA user_version = 2;",
    )?;
    Ok(())
}
