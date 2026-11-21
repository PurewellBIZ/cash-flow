# Agent Guide

## Project Overview

Cash Flow Rust is a Korean-language Windows-only household accounting desktop
application. It is a single Rust executable containing an Axum localhost API,
SQLite storage, and a WebView2 user interface.

The project is intentionally separate from `gagyebu`. Do not modify files in
the sibling `gagyebu` project while working here unless the user explicitly
requests a source comparison or migration change.

## Technology and Commands

- Platform: Windows x64 only
- Runtime: Rust stable with the `x86_64-pc-windows-msvc` target
- Native window: Tao
- Web UI: WebView2 through Wry
- Local API: Axum and Tokio, bound to an ephemeral `127.0.0.1` port
- Database: SQLite through `rusqlite` with the bundled SQLite library
- Windows resources: `winresource` embeds `assets\icon.ico` in the executable
- Required build tools: Visual Studio Build Tools Desktop C++ workload and
  WebView2 Runtime

From PowerShell in this directory:

```powershell
.\build-windows.ps1
```

The release executable is written to
`target\x86_64-pc-windows-msvc\release\cash-flow-rust.exe`.

Equivalent direct commands are:

```powershell
cargo fmt -- --check
cargo build --release --target x86_64-pc-windows-msvc
node --check .\web\app.js
```

The MSVC environment must be available when running Cargo. If it is not
available in the current shell, run Cargo from a Visual Studio Developer
PowerShell or call `VC\Auxiliary\Build\vcvars64.bat` in the same process.

## Repository Layout

- `src\main.rs`: application entry point and initialization.
- `src\storage.rs`: SQLite initialization, migration, and backups.
- `src\legacy.rs`: MDB conversion and transactional import.
- `src\desktop.rs`: native window, import dialogs, and event loop.
- `src\menu.rs`: native application menu and command handling.
- `src\api\`: Axum router, embedded assets, and feature-specific handlers.
- `web\index.html`: the minimal HTML shell loaded by WebView2.
- `web\app.js`: screen dispatcher and native-menu navigation bridge.
- `web\lib.js`: shared client API, state, rendering, formatting, and escaping
  helpers.
- `web\pages\ledger.js`: ledger listing, editing, and deletion.
- `web\pages\accounts.js`: bank selection, account-entry editing, and deletion.
- `web\pages\cards.js`: card selection, charge scheduling, editing, and deletion.
- `web\pages\search.js`: ledger search filters, results, and pagination.
- Ledger, account, card, and search tables use `transaction-table`: hide IDs,
  display dates as `YY-MM-DD` while retaining the full date in the title,
  size action columns to their buttons, and let monetary columns grow past
  their minimum width. Their desktop grids fill the available window height.
  Ledger, account, and card tables keep the action column sticky on the right;
  use separate borders and opaque row-state backgrounds for that column.
- `web\pages\simple.js`: account and card summary tables.
- `web\pages\reports.js`: monthly and annual report screens.
- `web\pages\monthly.html`: settlement-period comparison table used by the
  monthly report.
- Monthly and annual report grids fill the remaining window height while
  retaining their scrollable tables and fixed headers/annual columns.
- `web\pages\settings.js`: environment settings screen.
- `web\pages\categories.js`: account-code group and category management.
- `web\pages\categories.html` and `categories.js` use the
  `category-management-layout`/`category-group-*` identifiers from
  `globals.css`; preserve the single-root template and render group/category
  controls inside the existing responsive layout. The group list is on the
  left; the shared group form on the right adds a group when none is selected
  and edits the selected group otherwise. `새 대분류` returns to add mode.
- `web\pages\items.js`: item and financial-institution template management.
- The template-management page manages item and bank-name templates together;
  bank templates are suggested when editing an account's financial institution.
- `web\pages\*.html`: embedded native HTML templates used by the page modules.
- `web\components\category-picker.js` and
  `web\components\category-picker.html`: reusable account-code picker.
- `web\components\amount-input.js` and
  `web\components\amount-input.html`: reusable integer amount input.
- `web\components\item-autocomplete.js` and
  `web\components\item-autocomplete.html`: reusable item-name autocomplete.
- `web\components\payment-method-manager.js` and
  `web\components\payment-method-manager.html`: reusable account/card
  management page. Account management displays all accounts in a left-hand
  table, with a sticky action column; its reorder controls persist the order
  used by the account selector. The edit form remains on the right.
- `web\components\report-chart.js` and
  `web\components\report-chart.html`: shared monthly and annual settlement
  graph modal.
- `web\components\modal.js` and `web\components\modal.html`: shared modal
  shell used by the category picker and report chart. Its
  `beforeClose(reason)` callback can block closing, including on Escape;
  reasons are `button`, `escape`, and `action`.
- `src\legacy.rs`의 MDB importer: `mdb.sh` 규칙에 맞춘 `jetdb` 기반 MDB 테이블 변환과
  transaction 기반 데이터 교체.
- `web\globals.css`: shared UI styling, kept aligned with the original
  application's global CSS identifiers.
- `schema.sql`: canonical SQLite schema and default settings.
- `Schema.md`: Korean documentation of the SQLite tables, columns, and their purposes.
- `build.rs`: Windows resource compilation, including the application icon.
- `assets\icon.ico`: copied application icon used for the Windows executable.
- `build-windows.ps1`: Windows x64 release build wrapper.
- `README.md`: user-facing build and runtime information.

The application menu is native Win32, not HTML. The `파일`, page, and `설정`
menus are created in `src\menu.rs`; their commands call the JavaScript
`go(...)` function through the WebView2 script evaluation API. Keep navigation
entries in the native menu and do not reintroduce a web navigation bar unless
explicitly requested.

At startup, `app_password` controls a process-local unlock gate. The WebView
must not load a page until unlocked, protected API routes reject requests, and
native menu commands other than exit are blocked. The existing password and
database are not encrypted; this is a simple screen lock, not data encryption.

## Database Schema and Storage

The canonical schema is in `schema.sql`. `open_db()` creates the parent
directory, enables foreign keys and a busy timeout, then applies the schema
to a new database. The application is not officially released: change the
SQLite schema freely without adding migrations for existing databases.
Keep `Schema.md` in sync whenever `schema.sql` or the effective SQLite schema
initialization in `src\storage.rs` changes. Update its table/column details,
constraints, indexes, defaults, and Korean purpose descriptions in the same
change.
SQLite databases inside the project directory may be reset and reimported
as needed. Example MDB import data is in the project's `example` directory.
Do not reset databases outside the project directory without explicit approval.

The default database path is:

```text
<executable directory>\data\cashflow.sqlite
```

On first use, the previous `%APPDATA%\CashFlowRust\cashflow.sqlite` is copied
if present. Startup and confirmed normal exit update `cashflow-YYYYMMDD.sqlite`
in the executable directory's `backup` folder. Pre-import snapshots use
`cashflow-import-YYYYMMDD.sqlite` and are updated on repeated imports that day;
together with older automatic backups, only the newest 15 are
retained. Do not apply retention to migration temporary files or unrelated
files. Set `CASHFLOW_DB_PATH` to use another SQLite file, including an existing
`gagyebu\data\cashflow.sqlite` file. The schema preserves the original
application's main tables:

- `category_groups` and `categories`
- `item_templates` and `bank_templates`
- `ledger`
- `accounts` and `account_entries`
- `cards` and `card_charges`
- `settings`

Amounts are signed 64-bit integer values. Category codes beginning with `0`
represent income; other category codes represent expenses in the current UI.
Keep date values in ISO `YYYY-MM-DD` form and month values in `YYYY-MM` form.
When calculating assets, take each account's usage status into account.
Legacy MDB account usage uses 0 for active and 1 for inactive; SQLite
`accounts.is_active` uses 1 for active, 0 for inactive, and NULL for unknown.

The current executable exposes API routes for:

- Ledger listing, insert, update, and delete
- Category listing and management, plus item and bank-template CRUD
- Account and card summaries
- Monthly income/expense report and chart (`/api/report`, `/api/report/chart`)
- Account and card management (`/api/accounts/manage`, `/api/cards/manage`)
- Card charge scheduling and CRUD (`/api/cards/:id/charges`)

The card list shares the ledger/account reference-date picker. It shows all
charges whose transaction date is on or after that date, without pagination;
the upcoming payment summary remains independent of the list filter.

The native `파일 > 예전 가계부 가져오기` command opens a folder picker,
requires MDB files, creates a backup, then imports the legacy
`homemaster.mdb` and `asset.mdb` tables in one transaction. The importer uses
the pure-Rust `jetdb` reader embedded in the executable; no mdbtools command or
other external MDB process is required. Import errors are shown in a native
message box and leave the existing database unchanged when the transaction
rolls back.

When adding a route, keep SQL parameterized with rusqlite parameters. Do not
interpolate request values into SQL.

## Monthly Settlement

- `src\api\reports.rs` serves the table and graph from `month=YYYY-MM`.
  The selected period begins on that month's configured `settle_day` and
  ends immediately before the next month's settlement day; the previous
  period is calculated the same way for the preceding month. The API returns
  amounts as decimal strings.
- The table compares previous and current periods by category, includes the
  income group's carry-forward balance, and shows each group's subtotal and
  change. Group and category names are left-aligned; every amount is
  right-aligned, including subtotal rows and rows affected by `rowSpan`.
  Mark amount cells with `n` rather than inferring their role from text or
  DOM column position.
- Month selection, previous/next buttons, and the query button reload the
  table, and stale responses must not replace a newer selection.
  `shell()` moves the template fragment's children, so retain
  element references before rendering rather than querying the fragment
  from later event handlers.
- `src\api\reports.rs` also serves `/api/report/year?year=YYYY`. The annual
  report uses the configured settlement day to produce twelve periods,
  aggregates expense amounts by category, preserves decimal-string amounts,
  and includes registered plus unclassified account codes.
- `web\pages\annual.html` and the annual branch of
  `web\pages\reports.js` provide year navigation, stale-request protection,
  group subtotals, annual totals, and monthly columns. Keep category labels
  as text and left-aligned, and mark amount cells with `n` for right
  alignment. The first three columns and header remain visible while
  scrolling; use separate cell borders to keep sticky column boundaries
  intact, and expose full cell text when truncated.
- The graph opens in the shared modal and reloads for the selected month.
  It offers bar, line, and pie views. `대분류 전체` sums expense
  subcategories per group; selecting a group displays its subcategories.
  Bar and line views can additionally show total income. Pie view selects
  either period and does not display income; zero totals and negative values
  produce an explanatory message instead of a pie.
- The annual graph uses the selected year's expense report, including
  unclassified codes. The line view compares twelve months; pie view switches
  between the annual total and an individual month. It does not
  display income because the annual report contains expenses only.
- Each graph modal has a month or year picker with previous/next and query
  controls. Changing it also updates the underlying report; retain the
  selected group and pie period when available and ignore stale responses.
- Graphs use a pastel palette with a right-side legend. Hovering a plotted
  value shows its category, period, and amount. Legend buttons exclude or
  restore datasets in both the graph and its data table; group changes or
  reopening the graph reset these exclusions. Use `BigInt` for exact
  aggregation and formatted amounts; SVG coordinates use `Number`.

## Windows and Native UI Rules

- Keep the crate Windows-only. The source deliberately emits a compile error
  for non-Windows builds.
- Preserve `#![cfg_attr(windows, windows_subsystem = "windows")]` so the
  packaged application does not open a console window.
- Use the native Win32 menu for application-level navigation.
- Use the existing menu command IDs and message hook pattern when extending
  menu behavior. Menu commands must be handled on the Tao event-loop thread.
- Keep WebView2 as the rendering engine; do not replace it with a browser
  process or a separate development server.
- Keep the executable self-contained. SQLite is bundled; Web UI assets are
  compiled into the executable with `include_str!`.
- Preserve the application icon pipeline: update `assets\icon.ico` and let
  `build.rs` embed it with `winresource`.
- Cancel WebView2's F5 browser accelerator through
  `ICoreWebView2Controller::AcceleratorKeyPressed` without disabling other
  browser accelerator keys.

## UI and User-Facing Text

- Preserve the Korean user-facing text and the existing compact desktop
  layout unless the task explicitly asks for a UX change.
- Populate template elements using `textContent` and form `value` properties
  for user-provided content instead of interpolating HTML strings.
- Keep form validation and error messages visible; do not silently ignore
  failed API calls.
- Keep the UI usable at narrow window sizes by following the existing CSS
  responsive rules.

## Change Guidance

- Make focused changes and preserve existing behavior.
- Read the relevant route, UI function, and schema before changing behavior.
- Keep database reads and writes parameterized.
- Return the established JSON error shape: `{ "error": "..." }`.
- Surface database, WebView2, menu, and file errors rather than swallowing
  them. Existing event-loop server shutdown behavior should remain unchanged
  unless the task requires lifecycle changes.
- Add dependencies only when required. If `Cargo.toml` changes, update
  `Cargo.lock` with Cargo.
- Do not commit generated `target\` output, SQLite files, backups, credentials,
  or local environment files.
- Do not change the sibling `gagyebu` project as part of a `cash-flow-rust`
  task.
