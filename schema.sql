CREATE TABLE
    IF NOT EXISTS category_groups (
        code TEXT PRIMARY KEY NOT NULL,
        name TEXT NOT NULL
    );

CREATE TABLE
    IF NOT EXISTS categories (
        code TEXT PRIMARY KEY NOT NULL,
        name TEXT NOT NULL
    );

CREATE TABLE
    IF NOT EXISTS item_templates (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        title TEXT NOT NULL UNIQUE
    );

CREATE TABLE
    IF NOT EXISTS bank_templates (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        title TEXT NOT NULL UNIQUE
    );

CREATE TABLE
    IF NOT EXISTS card_company_templates (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        title TEXT NOT NULL UNIQUE
    );

CREATE TABLE
    IF NOT EXISTS ledger (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        date TEXT NOT NULL,
        transaction_date TEXT,
        title TEXT NOT NULL,
        income INTEGER NOT NULL DEFAULT 0,
        expense INTEGER NOT NULL DEFAULT 0,
        category_code TEXT,
        memo TEXT
    );

CREATE INDEX IF NOT EXISTS ledger_date ON ledger (date);

CREATE INDEX IF NOT EXISTS ledger_category ON ledger (category_code);

CREATE TABLE
    IF NOT EXISTS accounts (
        id INTEGER PRIMARY KEY,
        bank TEXT,
        name TEXT,
        owner TEXT,
        init_balance INTEGER NOT NULL DEFAULT 0,
        account_number TEXT,
        issued_date TEXT,
        maturity_date TEXT,
        memo TEXT,
        legacy_number INTEGER,
        s1 TEXT,
        s2 TEXT,
        is_active INTEGER,
        sort_order INTEGER NOT NULL DEFAULT 0
    );

CREATE TABLE
    IF NOT EXISTS account_entries (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        account_id INTEGER NOT NULL,
        date TEXT NOT NULL,
        transaction_date TEXT,
        title TEXT,
        deposit INTEGER NOT NULL DEFAULT 0,
        withdrawal INTEGER NOT NULL DEFAULT 0,
        category_code TEXT,
        memo TEXT
    );

CREATE INDEX IF NOT EXISTS account_entries_account_date ON account_entries (account_id, date);

CREATE INDEX IF NOT EXISTS account_entries_category ON account_entries (category_code);

CREATE TABLE
    IF NOT EXISTS cards (
        id INTEGER PRIMARY KEY,
        company TEXT,
        name TEXT,
        pay_day TEXT,
        card_number TEXT,
        card_password TEXT,
        cvc TEXT,
        expiry_year INTEGER,
        expiry_month INTEGER,
        cycle_number TEXT,
        account_number TEXT,
        account_id INTEGER,
        credit_limit INTEGER,
        cash_service_limit INTEGER,
        loan_limit INTEGER,
        issued_at TEXT,
        memo TEXT,
        billing_start_month INTEGER,
        billing_start_day INTEGER,
        billing_end_month INTEGER,
        billing_end_day INTEGER,
        legacy_number INTEGER,
        payment_period_1 INTEGER,
        payment_period_2 INTEGER,
        payment_period_3 INTEGER,
        payment_period_4 INTEGER,
        cash_period_1 INTEGER,
        cash_period_2 INTEGER,
        cash_period_3 INTEGER,
        cash_period_4 INTEGER,
        s1 TEXT,
        s2 TEXT,
        sort_order INTEGER NOT NULL DEFAULT 0
    );

CREATE INDEX IF NOT EXISTS cards_account ON cards (account_id);

CREATE TABLE
    IF NOT EXISTS card_charges (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        card_id INTEGER NOT NULL,
        used_date TEXT,
        title TEXT,
        amount INTEGER NOT NULL DEFAULT 0,
        fee INTEGER NOT NULL DEFAULT 0,
        installments INTEGER NOT NULL DEFAULT 0,
        paid INTEGER NOT NULL DEFAULT 0,
        pay_date TEXT,
        memo TEXT,
        installment_group_id INTEGER,
        installment_number INTEGER,
        category_code TEXT,
        sync_ledger INTEGER NOT NULL DEFAULT 0,
        ledger_managed INTEGER NOT NULL DEFAULT 0
    );

CREATE INDEX IF NOT EXISTS card_charges_card_date ON card_charges (card_id, used_date);

CREATE TABLE
    IF NOT EXISTS recurring_rules (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        frequency TEXT NOT NULL CHECK (
            frequency IN (
                'weekly',
                'biweekly',
                'monthly',
                'bimonthly',
                'quarterly',
                'yearly'
            )
        ),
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
        business_day_adjustment TEXT NOT NULL DEFAULT 'none' CHECK (
            business_day_adjustment IN ('none', 'previous', 'next')
        ),
        CHECK (
            (
                target_type = 'ledger'
                AND target_id IS NULL
                AND sync_ledger = 0
            )
            OR (
                target_type = 'account'
                AND target_id IS NOT NULL
            )
            OR (
                target_type = 'card'
                AND target_id IS NOT NULL
                AND sync_ledger = 0
            )
        ),
        CHECK (
            (
                frequency IN ('weekly', 'biweekly')
                AND execution_type = 'weekday'
                AND execution_day IS NULL
                AND execution_week IS NULL
                AND execution_weekday IS NOT NULL
            )
            OR (
                frequency NOT IN ('weekly', 'biweekly')
                AND execution_type = 'day'
                AND execution_day IS NOT NULL
                AND execution_week IS NULL
                AND execution_weekday IS NULL
                AND anchor_date IS NULL
            )
            OR (
                frequency NOT IN ('weekly', 'biweekly')
                AND execution_type = 'weekday'
                AND execution_day IS NULL
                AND execution_week IS NOT NULL
                AND execution_weekday IS NOT NULL
                AND anchor_date IS NULL
            )
        ),
        CHECK (
            (
                frequency = 'biweekly'
                AND anchor_date IS NOT NULL
            )
            OR (
                frequency != 'biweekly'
                AND anchor_date IS NULL
            )
        )
    );

CREATE INDEX IF NOT EXISTS recurring_rules_order ON recurring_rules (sort_order, id);

CREATE TABLE
    IF NOT EXISTS recurring_runs (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        rule_id INTEGER NOT NULL REFERENCES recurring_rules (id) ON DELETE RESTRICT,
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

CREATE TABLE
    IF NOT EXISTS category_budgets (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        category_code TEXT NOT NULL,
        month TEXT NOT NULL DEFAULT '',
        amount INTEGER NOT NULL CHECK (amount >= 0),
        memo TEXT,
        updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
        UNIQUE (category_code, month)
    );

CREATE INDEX IF NOT EXISTS category_budgets_month ON category_budgets (month, category_code);

CREATE TABLE
    IF NOT EXISTS settings (
        setting_key TEXT PRIMARY KEY NOT NULL,
        setting_value TEXT NOT NULL,
        updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
    );

CREATE TABLE
    IF NOT EXISTS holidays (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        holiday_date TEXT NOT NULL,
        name TEXT NOT NULL,
        type TEXT NOT NULL DEFAULT 'public' CHECK (type IN ('public', 'substitute', 'temporary', 'anniversary')),
        is_holiday INTEGER NOT NULL DEFAULT 1 CHECK (is_holiday IN (0, 1)),
        lunar INTEGER NOT NULL DEFAULT 0 CHECK (lunar IN (0, 1)),
        source TEXT NOT NULL DEFAULT 'manual',
        created_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime')),
        updated_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime')),
        UNIQUE (holiday_date, name)
    );

INSERT
OR IGNORE INTO settings (setting_key, setting_value)
VALUES
    ('settle_day', '25'),
    ('start_page', 'dashboard'),
    ('last_page', 'dashboard'),
    ('app_password', ''),
    ('calculator_mode', 'system'),
    ('font_family', 'Malgun Gothic'),
    ('font_size', '14'),
    ('confirm_exit', 'yes'),
    ('backup_retention_days', '15'),
    ('window_width', '1280'),
    ('window_height', '800'),
    ('window_mode', 'normal');

CREATE TABLE
    IF NOT EXISTS transaction_links (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        kind TEXT NOT NULL CHECK (kind IN ('account_ledger', 'card_payment')),
        ledger_id INTEGER NOT NULL UNIQUE REFERENCES ledger (id) ON DELETE RESTRICT,
        account_entry_id INTEGER NOT NULL UNIQUE REFERENCES account_entries (id) ON DELETE RESTRICT,
        card_charge_id INTEGER REFERENCES card_charges (id) ON DELETE RESTRICT,
        CHECK ((kind = 'card_payment') = (card_charge_id IS NOT NULL))
    );

CREATE INDEX IF NOT EXISTS transaction_links_charge ON transaction_links (card_charge_id);

CREATE TABLE
    IF NOT EXISTS transfer_links (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        withdrawal_entry_id INTEGER NOT NULL UNIQUE REFERENCES account_entries (id) ON DELETE RESTRICT,
        deposit_entry_id INTEGER NOT NULL UNIQUE REFERENCES account_entries (id) ON DELETE RESTRICT,
        fee INTEGER NOT NULL CHECK (fee >= 0),
        CHECK (withdrawal_entry_id != deposit_entry_id)
    );

PRAGMA user_version = 3;