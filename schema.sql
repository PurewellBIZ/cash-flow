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
    IF NOT EXISTS settings (
        setting_key TEXT PRIMARY KEY NOT NULL,
        setting_value TEXT NOT NULL,
        updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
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

PRAGMA user_version = 1;