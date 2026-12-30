# Agent Guide

## Project Overview

Cash Flow is a Korean-language household accounting desktop
application for Windows, macOS, and Linux. The main executable contains an
Axum localhost API, SQLite storage, and a Wry webview interface.
The application itself has no external network functionality; its only network
communication is loopback traffic between the UI and local API. User-opened
external links may connect to external sites.
The application is licensed under MIT; retain `LICENSE` in all distributions.
Third-party components have their own licenses and notices.

## Technology and Commands

- Run native builds and tests only on the current development platform;
  cross-compilation and JavaScript tests do not prove native runtime behavior.
- Runtime: Rust stable; use the host target on macOS and Linux and
  `x86_64-pc-windows-msvc` on Windows
- Native window: Tao
- Web UI: Wry with WebView2 on Windows, WKWebView on macOS, and WebKitGTK on Linux
- Local API: Axum and Tokio, bound to an ephemeral `127.0.0.1` port
- Database: SQLite through `rusqlite` with the bundled SQLite library
- Windows resources: `winresource` embeds `assets\icon.ico` in the executable
- Required app build tools: Visual Studio Build Tools Desktop C++ workload,
  Windows SDK, and WebView2 Runtime. MSIX packaging additionally requires
  Windows SDK MakeAppx and SignTool.
- Build wrappers and direct VS Code Cargo tasks first run the platform
  `sync-cargo-version` script. It uses `scripts\sync-cargo-version.rs` to set
  the `Cargo.toml` package version from the nearest reachable Git tag matching
  `vX.Y.Z`, with the leading `v` removed. Cargo updates the root package entry
  in `Cargo.lock` during the build. Application and Windows executable
  versions use the same tag; each component must fit a Windows version word
  (0–65535). Builds require Git and at least one reachable matching tag; do
  not silently fall back to Cargo's package version. Tag and Git reference
  changes must invalidate Cargo's cached build script output.

From PowerShell in this directory:

```powershell
.\build-windows.ps1
```

The release executables are written to `target\x86_64-pc-windows-msvc\release`
as `cash-flow.exe` and `cash-flow-import.exe`. The script copies both,
`README.md`, `LICENSE`, and `THIRD_PARTY_NOTICES_WINDOWS.md` to `dist` without touching
existing data or backups. The macOS and Linux wrappers copy their matching
notice file alongside the executable in `dist\macos` or `dist\linux`. The
Windows script does not create an MSIX package. Keep the portable
executables in the same folder; absent `cash-flow.ini`, the folder containing
the executable must be writable and holds its data and backups. Running from
`dist` and `target` therefore uses different data.

Equivalent direct commands are:

```powershell
cargo fmt -- --check
.\sync-cargo-version.ps1
cargo build --release --features legacy-import --target x86_64-pc-windows-msvc
node --check .\web\app.js
```

To verify legacy import against the example MDB files:

```powershell
.\sync-cargo-version.ps1
cargo test --features legacy-import --target x86_64-pc-windows-msvc imports_example_databases -- --ignored
```

The MSVC environment must be available when running Cargo. If it is not
available in the current shell, run Cargo from a Visual Studio Developer
PowerShell or call `VC\Auxiliary\Build\vcvars64.bat` in the same process.
The `legacy-import` feature enables the Windows-only importer; without it,
Cargo builds only the main application. Do not enable it for other targets.

On macOS run `sh ./build-macos.sh`; on Linux run `sh ./build-linux.sh`.
Each defaults to the host-target main application without the importer and copies it,
`LICENSE` and the matching notice to `dist/macos` or `dist/linux`. On macOS,
set `MACOS_ARCH` to `x86_64` (or `x86`), `arm64` (or `aarch64`), or `all` to
build the selected Rust targets. These produce `dist/macos/Cash Flow-x86_64.app`
and/or `dist/macos/Cash Flow-arm64.app`; install the corresponding Rust targets
first. `MACOS_ARCH=host` or an unset variable produces `dist/macos/Cash Flow.app`.
macOS also has `build-dmg.sh` and `build-pkg.sh`, which always build for the
host, regardless of `MACOS_ARCH`, and package the same app bundle.
Each app bundle is ad-hoc signed and uses `assets/icon.icns`, generated from
`assets/icon.svg`. An ad-hoc signature is not a trusted
distribution signature or notarization; the app bundle includes `LICENSE` and
the macOS third-party notices in `Contents/Resources`. Linux needs GTK 3 and WebKitGTK
development and runtime libraries. Verify platform-native behavior before
distribution; see the known Unix limitations below.

GitHub Actions builds Windows x64 and macOS Apple Silicon on pushes and pull
requests targeting `stage`, and can also be started manually. Download the
Windows portable files and macOS DMG from the workflow run's artifacts.
The macOS build is ad-hoc signed, not notarized.

For VS Code, install the Microsoft C/C++ and rust-analyzer extensions.
`Ctrl+Shift+B` runs the debug build (the release task is also available),
`F5` starts debugging, and `Ctrl+F5` runs without debugging. Select either
`Cash Flow (Windows)` or `Cash Flow Import (Windows)` in the run configuration.
The debug executables share their executable-directory database and lock.

## MSIX Packaging

`build-msix.ps1` alone builds `dist\cash-flow-<version>-x64.msix` and exports
the public certificate as `dist\cash-flow-msix.cer`. It packages the
`cash-flow.exe`, `README.md`, `LICENSE`, and `THIRD_PARTY_NOTICES_WINDOWS.md` inputs in `dist`
and generates `target\msix\AppxManifest.xml` from `AppxManifest.in.xml`. Run
`.\build-msix.ps1` to package the prepared files; if any are absent, it runs
`build-windows.ps1` to build and copy them first. Run `build-windows.ps1` to
incorporate source changes even when existing release files are present.

The package is signed with a self-signed certificate in the current user's
certificate store. On the installation machine, trust the public certificate
only if appropriate by running this in an administrator PowerShell:

```powershell
Import-Certificate -FilePath .\dist\cash-flow-msix.cer -CertStoreLocation Cert:\LocalMachine\TrustedPeople
```

Self-signing does not replace a publicly trusted release signature. The old
`CashFlowRust` MSIX has a different identity and certificate and installs as a
separate app; back up its data before removal and move it to the new app
manually, and trust the new public certificate. The MSIX does not include
`cash-flow-import.exe`.

## Repository Layout

- `src\main.rs`: application entry point and initialization.
- `src\import.rs`: standalone legacy import entry point and dialogs.
- `src\storage.rs`: SQLite initialization, migration, and backups.
- `src\legacy.rs`: MDB conversion and transactional import.
- `src\desktop.rs`: shared desktop helpers and platform dispatch.
- `src\desktop_windows.rs`: Windows CSV and script dialogs, exit confirmation,
  backup-failure dialog, and event loop.
- `src\desktop_unix.rs`: macOS/Linux window, webview, and event loop.
- `src\menu.rs`: native application menu and command handling.
- `src\api\`: Axum router, embedded assets, and feature-specific handlers.
- `src\database_export.rs`: selected SQLite table export to separate CSV/TSV files
  and a timestamped README manifest.
- `src\api\calendar.rs`: month calendar data for holidays and dated transactions.
- `src\api\recurring.rs`: recurring rule management, month eligibility, and
  transactional application or skipping.
- `web\index.html`: the minimal HTML shell loaded by Wry.
- `web\app.js`: screen dispatcher and native-menu navigation bridge.
- `web\pages\dashboard.js`: startup dashboard for today's active-account
  balances, current settlement totals, unpaid card payments, and pending
  recurring transactions.
- `web\pages\calendar.js` and `calendar.html`: monthly Sunday-first calendar
  with holiday coloring and selected-day transaction details.
- `web\pages\recurring.js` and `recurring.html`: recurring rule management
  and month-by-month transaction application on separate screens. Navigate
  between them with the management and return buttons, preserving the selected
  month; show page shortcuts only on the application screen.
- Recurring rules can leave a scheduled date unchanged or move it to the previous
  or next business day. Treat Saturday, Sunday, and dates marked as holidays in
  the calendar as non-business days. Keep the original occurrence date as the
  unique run key and preserve recorded history. Show and summarize occurrences
  in the adjusted transaction month, including dates moved across month
  boundaries and extended holiday periods. This policy does not alter card
  payment dates.
- `web\lib.js`: shared client API, state, rendering, formatting, and escaping
  helpers.
- `web\pages\ledger.js`: ledger listing, editing, and deletion.
- `web\pages\accounts.js`: bank selection, account-entry editing, and deletion.
- `web\pages\cards.js`: card selection, charge scheduling, editing, and deletion.
- `web\pages\search.js`: ledger search filters, results, and pagination.
- `web\pages\export.js` and `export.html`: selected-table CSV/TSV export screen.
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
- `web\pages\categories.js`: `계정과목 관리` page for category group and category management.
- `web\pages\categories.html` and `categories.js` use the
  `category-management-layout`/`category-group-*` identifiers from
  `globals.css`; preserve the single-root template and render group/category
  controls inside the existing responsive layout. The group list is on the
  left; the shared group form on the right adds a group when none is selected
  and edits the selected group otherwise. `새 대분류` returns to add mode.
  Categories with transaction, recurring-rule, or budget references cannot be
  deleted; groups can be deleted only when empty, and income group `0` is fixed.
- `web\pages\items.js`: item, financial-institution, and card-company template management.
- The template management page keeps template sections equally tall with
  independently scrollable lists, including empty states; its count summary
  stays below all sections and refreshes after changes.
- Bank and card-company templates are suggested in the corresponding management forms.
- `web\pages\*.html`: embedded native HTML templates used by the page modules.
- `web\pages\third-party-notices.html`: standalone page shell for rendering
  the embedded platform-specific third-party notices.
- `web\components\category-picker.js` and
  `web\components\category-picker.html`: reusable account-code picker.
  An empty category list immediately opens the category form. Backspace
  returns from category selection to groups only when the add form is closed;
  it must not interrupt typing or IME composition.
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
- `web\components\about.html` and `about-notice.md`: About dialog template
  and embedded notice. Render Markdown safely on the server and display it in
  the shared `markdown-view` component. The About view scrolls after five
  seconds at half a line per second until manually operated or closed; the
  open-source view does not scroll automatically. The open-source link opens
  the embedded MIT license and target-specific Markdown notice, rendered as
  HTML, in a native WebView window without title text or a browser address bar.
- `web\globals.css`: shared UI styling, kept aligned with the original
  application's global CSS identifiers.
- `schema.sql`: canonical SQLite schema and default settings.
- `Schema.md`: Korean documentation of the SQLite tables, columns, and their purposes.
- `build.rs`: Windows resource compilation, including the application icon.
- `scripts\sync-cargo-version.rs`: synchronizes the Cargo package version with
  the nearest reachable Git version tag before Cargo builds.
- `sync-cargo-version.ps1`, `sync-cargo-version.sh`: platform entry points for
  the pre-build Cargo version synchronization.
- `assets\icon.ico`: application icon used for the Windows executable.
- `assets\icon.icns`: macOS app icon generated from `assets\icon.svg`.
- `build-windows.ps1`: Windows x64 release build wrapper.
- `build-macos.sh`, `build-linux.sh`: release build wrappers; macOS supports target selection.
- `build-dmg.sh`, `build-pkg.sh`: macOS app bundle and package wrappers.
- `build-msix.ps1` and `AppxManifest.in.xml`: MSIX packaging and manifest template.
- `README.md`: keep content concise and limited to information useful to
  general users, such as the app overview, core features, and essential usage
  guidance. Use the same formal Korean declarative style as user-facing UI
  text (for example, `앱을 실행하면 요약 화면이 열립니다.`). Keep developer
  build instructions, implementation details, and exhaustive behavior notes in
  `AGENTS.md` or the relevant technical docs.
- `THIRD_PARTY_NOTICES_WINDOWS.md`, `THIRD_PARTY_NOTICES_MACOS.md`, and
  `THIRD_PARTY_NOTICES_LINUX.md`: platform-specific dependency license
  inventories; the matching file is embedded in the application and copied
  alongside release executables.

## Third-Party License Inventory

When dependencies, features, or `Cargo.lock` change, update the matching
platform notice using each resolved dependency tree:

```powershell
cargo tree --features legacy-import --target x86_64-pc-windows-msvc --edges normal --prefix none --format '{p} | {l}' --offline
cargo tree --no-default-features --target aarch64-apple-darwin --edges normal --prefix none --format '{p} | {l}' --offline
cargo tree --no-default-features --target x86_64-unknown-linux-gnu --edges normal --prefix none --format '{p} | {l}' --offline
```

List each distinct package and version with its license expression and source
URL. Include proc-macro packages conservatively, and check package
`license-file` contents when the license expression is absent; `ovba` 0.7.1,
for example, identifies MIT in its `LICENSE` file. Separately verify bundled
native libraries such as SQLite against their bundled source and version.
The inventory is not a substitute for checking each license's attribution,
license-text, or source-distribution requirements before release. Verify
other shipped assets and separately installed runtimes independently.

The application menu is native, not HTML. The `파일`, `자산관리`, `결산`,
and `설정` menus and their dispatch are defined in `src\menu.rs`. Keep
navigation in the native menu and on the event-loop thread; do not introduce
a web navigation bar unless explicitly requested. Use the existing page
shortcut bar on first-level pages, including `요약`; leave it off on second-level
and settings pages. Call `shell(..., true)` to show it.
`파일 > 내보내기` lists user tables with all selected by default, exports
selected tables as separate CSV or TSV files, and uses a native folder picker.

At startup, `app_password` controls a process-local unlock gate. The WebView
must not show application screens until unlocked, protected API routes reject
requests, and native menu commands other than exit are blocked. The existing
password and database are not encrypted; this is a simple screen lock, not
data encryption.

## Database Schema and Storage

The canonical schema is in `schema.sql`. `open_db()` creates the parent
directory, enables foreign keys and a busy timeout, then applies the schema
to a new database. Keep database version migration logic in a separate source
file. Migrations update existing databases one version at a time in order,
for example `migrate_to_2` for 1 -> 2 and `migrate_to_3` for 2 -> 3.
Obtain user approval before increasing the schema version, including
`PRAGMA user_version` in `schema.sql`. Increase it by exactly one per release,
not automatically for every schema change; group changes for the same release
in the corresponding migration. Creating or dropping indexes alone does not
change the version.
When a version increase is approved, move same-version conditional column
additions into the appropriate versioned migration. Handle existing databases
both with and without those columns without losing values, and update schema,
backup compatibility checks, documentation, and migration tests together.
Version 2 currently conditionally adds `recurring_rules.business_day_adjustment`
in `src\migrations.rs`; account for both version 2 variants during the upgrade.
Keep `Schema.md` in sync whenever `schema.sql` or the effective SQLite schema
initialization in `src\storage.rs` changes. Update its table/column details,
constraints, indexes, defaults, and Korean purpose descriptions in the same
change.
SQLite databases inside the project directory may be reset and reimported
as needed. Example MDB import data is in the project's `example` directory.
Do not reset databases outside the project directory without explicit approval.

### Holiday data updates

- Keep all default-data files under `defaults/`.
- Keep yearly South Korean holiday data in `defaults/holidays/2026.json`,
  `2027.json`, and so on. The build embeds all `YYYY.json` files. During
  initialization, compare the `last_app_version` setting with the
  current app-version and UTC build-date string. If it differs, insert missing
  `(holiday_date, name)` records from the bundled files and update the setting
  in the same schema transaction. Never overwrite or delete existing holiday
  rows; the marker must not advance if validation or insertion fails. This
  applies automatically without a user prompt. An unchanged marker does not
  reapply the files; a changed marker can restore a bundled row that was
  previously deleted.
- The `설정 > 환경설정` page's `달력 업데이트` button opens a file picker for a local
  holiday JSON file. Use the bundled record format and insert only missing
  date/name pairs; never overwrite existing DB rows or remove the source file.
  Validate and import atomically, show progress and the final result, and
  report errors. Before the first actual insertion, create the normal session
  backup; if backup fails, skip writes and report the failure. Do not import
  local files automatically at startup.
- The developer-only `scripts/update-holiday-data.mjs` calls the special-day
  information API; exclude it from app bundles and distributions. It requires
  Node.js 20+ and `DATA_GO_KR_SERVICE_KEY` (encoded or decoded), with no
  external packages. It fetches the current and next years by default;
  `--years=2026,2027` or `--from=2026 --to=2027` selects other years.
  Use `--dry-run` to review additions, changes, and removals without writing.
- `--anniversary` also fetches non-holiday anniversaries. Omitting it removes
  previously fetched API anniversaries from updated files. Empty holiday
  responses leave existing files untouched. Manual records are retained unless
  an API record has the same date and name, in which case the API record wins.
  Output is sorted and deterministic; review changes before committing and
  deliver them by pull or release.
- Substitute and temporary holidays are classified by name; lunar status is
  also name-based. Review the first `--dry-run` against actual API responses,
  especially for substitute holidays, and adjust classification if needed.
- An optional future enhancement is a monthly GitHub Actions run that opens a
  reviewable PR, including for private repositories.
- When implementing the import and calendar, address existing database
  compatibility under the schema-version policy above. Integrate with recurring
  business-day adjustment without changing its occurrence keys or recorded
  history, and account for holidays spanning month boundaries.

On Windows, without `cash-flow.ini`, the default database path is:

```text
<executable directory>\data\cashflow.sqlite
```

The MSIX includes `cash-flow.ini` next to the executable:

```ini
[main]
install_method=[misx]
data_path=%LOCALDATA%\cash-flow\data
backup_path=%LOCALDATA%\cash-flow\backup
```

`%LOCALDATA%` resolves to the current user's local app data folder. INI paths
must be absolute or start with `%LOCALDATA%`. `CASHFLOW_DB_PATH` overrides
only the database file path, not the backup directory. The importer and main
application use the same INI and override policy.

If the target database does not exist, the application copies previous local
installed data when available, or `%APPDATA%\CashFlowRust\cashflow.sqlite`.
Existing document-folder backups are left unchanged. Previous MSIX package
data may not be migrated automatically across package identities. Removing an
MSIX can delete both its data and backups, so keep separate backups.

Automatic backups are created once per app session immediately before the first
business-data write; read-only and settings-only sessions create none. Manual
backups are created on request. Both use `backup/YYYYMMDD_HHMM/cashflow.sqlite`.
Pre-import snapshots use
`backup/YYYYMMDD_HHMM-import/cashflow.sqlite`; a repeated backup of the same
kind within a minute replaces that file. Automatic, manual, and import backups are retained for the
configured `backup_retention_days` (default 15, counting today). Remove expired
backups after a successful backup; there is no file-count limit. Do not apply
retention to restore safety snapshots, the live database, migration temporary
files, or unrelated files. Set `CASHFLOW_DB_PATH` to use another SQLite file.

On macOS and Linux, storage uses the platform's per-user
data directory, not the executable directory or `cash-flow.ini`:

- macOS: `~/Library/Application Support/cash-flow/data/cashflow.sqlite`,
  with backups in `~/Library/Application Support/cash-flow/backup`.
- Linux: `${XDG_DATA_HOME}/cash-flow/data/cashflow.sqlite`, with backups in
  `${XDG_DATA_HOME}/cash-flow/backup`. If `XDG_DATA_HOME` is absent or not
  absolute, use `~/.local/share`.

`CASHFLOW_DB_PATH` overrides only the database file on these platforms too.
Do not automatically migrate existing data into these locations. Backups use
same-directory atomic rename; no-overwrite migration publication uses a hard
link and reports an error if the filesystem does not support it.

The schema preserves the original application's main tables:

- `category_groups` and `categories`
- `item_templates`, `bank_templates`, and `card_company_templates`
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
- Category listing and management, plus item, bank, and card-company template CRUD
- Account and card summaries
- SQLite user table listing for selected CSV/TSV export (`/api/export/tables`)
- Monthly income/expense report and chart (`/api/report`, `/api/report/chart`)
- Month calendar data (`/api/calendar`)
- Account and card management (`/api/accounts/manage`, `/api/cards/manage`)
- Card charge scheduling and CRUD (`/api/cards/:id/charges`)

Default bank and card-company templates from `defaults/templates.json` are
added when their tables are first created and during legacy import. Import
preserves existing item, bank, and card-company templates, trims their names
using Rust `trim()`, and keeps one entry per trimmed name before adding
defaults. Ordinary restarts do not restore deleted defaults.
Only when creating a new database, seed the category groups and categories
from `defaults/templates.json`; concatenate each group and subcategory code.
Existing databases and imported categories must not be changed by this seed.

The optional Windows-only `cash-flow-import.exe` imports the legacy MDB files
using `jetdb`. It shares the main application's instance lock, makes a
pre-import backup, and replaces data transactionally; unreadable rows or
unresolved references abort the import. Preserve these safeguards when
changing the importer in `src\import.rs` or `src\legacy.rs`.

Settings selects save immediately; number and password inputs save on change
(blur or Enter). Keep password clearing available without exposing the stored
password, and surface failed saves without replacing unrelated edits. The
backup management screen opens the actual data and backup directories using
native IPC commands, including `CASHFLOW_DB_PATH` overrides.

When adding a route, keep SQL parameterized with rusqlite parameters. Do not
interpolate request values into SQL.

## Account and Card Workflows

Shortcut names in this section follow Windows and Linux; macOS uses the
cross-platform rules below.

- Account and card selectors support wheel navigation and must ignore stale
  responses after a newer selection. Their management screens persist ordering
  for the selectors. Account management requires bank, name, owner, and
  account number; legacy unknown usage is shown as `미지정`.
- Account transfer opens with F8 and saves with F12. The two distinct accounts
  receive a withdrawal of amount plus fee and a deposit of amount in one
  transaction. The two entries are linked in
  `transfer_links`: date, item, and amounts mirror with the fee preserved,
  category and memo stay independent, and deleting one deletes both. Transfers
  created before this link existed stay independent.
- The card list filters by card, payment status, and payment month through
  the end of the selected month; undated charges are excluded. The initial
  filter is unpaid and the next payment month, or the current month if the
  card has no payment day. Paid and all results paginate at 93 rows; unpaid
  results do not paginate. The payment summary uses the earliest dated
  unpaid charges and includes fees, independently of the list filter.
- The card list hides the installment detail columns by default; the detail
  toggle survives list refreshes within the page. Installment titles show the
  current and total installments, or `-` for an unknown legacy installment number.
- New card charges are unpaid; editing preserves their payment state.
  Remaining installment amounts exclude fees; legacy installments without
  installment numbers show `-` for the number and remaining amount.
- Monthly or selected-charge payment requires valid categories and a linked
  account. It always creates ledger and linked-account entries using each
  charge's payment date and amount plus fee; the card usage date is stored as
  the actual transaction date. These records may duplicate existing entries
  and are not updated by later changes to the card charge.
- `transaction_links` connects generated account/ledger rows (`src/api/links.rs`).
  Edits mirror to the partner row and deletes remove both rows; a card charge
  returns to unpaid when its last payment is deleted. Deleting a charge, card,
  or account keeps the remaining financial records and only drops or downgrades
  the link. Every write path must go through these helpers.
- Ledger, account, and card rows support Ctrl/Shift (Command/Shift on macOS)
  or drag selection and context-menu bulk changes to category, item, and memo;
  an empty memo clears it. Ledger, account, and search rows show the actual
  transaction date when present.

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

## Cross-Platform Desktop

- Reuse the API, schema, embedded web UI, and shared `muda` menu across
  platforms. Keep native integration in the target-specific desktop and
  single-instance modules. Do not introduce an external browser or a web
  navigation bar. Create and operate macOS menus on the main thread.
- Use `biz.purewell.cashflow` when a bundle identifier, class name, or package
  name is required. Gate Windows APIs, resources, and importer dependencies by
  target; build-script host configuration is not the Cargo target.
- Linux shortcuts follow Windows. On macOS replace Ctrl with Command, keeping
  other keys and modifiers unchanged, including function keys. Update menu
  labels, hints, handlers, and tests together. Preserve IME, modal, and input
  behavior; verify OS shortcut conflicts rather than silently remapping them.
- The HTML shell identifies the target platform. Calculator mode defaults to
  `system`, with `component` as the built-in option; unknown values including
  `windows` use `system` without rewriting stored settings. On macOS/Linux,
  saved Windows font values remain unchanged but use the `system-ui` fallback.
  Linux system calculator candidates are GNOME, KDE, MATE, Galculator, and
  XCalc, in that order.
- Preserve the unlock gate, IPC origin validation, error reporting, backup
  safeguards, and single-instance protection. Unix uses a private lock and
  socket under `<local-data>/cash-flow/instance` for second-launch activation;
  compositors, especially Wayland, may refuse focus.
- Preserve Windows storage and migration behavior and the macOS/Linux paths
  above. Keep atomic backup replacement and no-overwrite migration publication,
  including error handling and retention exclusions.
- Exercise startup, unlock, menus, shortcuts, save, backup, exit, settings,
  directory opening, and second-launch activation on the current platform.
  Report platforms and native behaviors not tested.

### Known macOS/Linux limitations

- `src\desktop_unix.rs` does not yet show the configured exit confirmation.
  Restore is available only on Windows.
- Unix CSV export currently chooses a destination automatically rather than
  displaying a save dialog. Verify download behavior and protect the live
  database, including hard links, when changing it.
- Native script dialogs and their focus behavior need platform verification;
  Wry's macOS delegate does not implement JavaScript `alert` or `confirm`.
  Preserve existing file-selection behavior if extending that delegate.

## Windows and Native UI Rules

- Preserve `#![cfg_attr(windows, windows_subsystem = "windows")]` so the
  packaged application does not open a console window.
- Use the native Win32 menu for application-level navigation on Windows.
- Keep shared menu commands on the Tao event-loop thread and preserve Windows
  menu behavior when extending them.
- Keep WebView2 as the Windows rendering engine; do not replace it with a
  browser process or a separate development server.
- Keep the executable self-contained. SQLite is bundled; Web UI assets are
  compiled into the executable with `include_str!`.
- Preserve the application icon pipeline: update `assets\icon.ico` and let
  `build.rs` embed it with `winresource`.
- Cancel WebView2's F5 browser accelerator through
  `ICoreWebView2Controller::AcceleratorKeyPressed` without disabling other
  browser accelerator keys.
- WebView2 data is stored in `%LOCALAPPDATA%\CashFlowRust\WebView2`. Only one
  instance runs per Windows login session; another launch activates it, or
  flashes its taskbar button when Windows prevents activation.
- F9 opens the configured system or built-in calculator. The built-in
  calculator supports arithmetic, 12 displayed fractional digits, and
  copying/pasting decimal numbers up to 30 digits.

## Transaction Entry Forms

Shortcut names in this section follow Windows and Linux; macOS uses the
platform-specific mapping above.

- Keep the ledger, account, and card pages' look and feel consistent where
  possible. Keep their entry logic and field order consistent where possible,
  while preserving workflow-specific requirements below.
- Keep the ledger, account, and card forms consistent: date, item, category,
  amount, and optional memo. Dates default to today; date, item, category, and
  amount are required.
- Use the shared item autocomplete, category picker, amount input, and
  `attachEnterNavigation`. Autocomplete matches substrings, prioritizes
  prefixes, and accepts an open suggestion with Enter or Tab before moving
  focus. Tab to the category button opens its picker.
- Enter moves from an input to the next visible, enabled control and opens the
  category picker when it is next. Enter in the memo inserts a newline; IME
  composition and autocomplete selection must not trigger navigation.
- Focused inputs, selects, textareas, and the category button have a blue
  outline. Opening a transaction screen or saving with F12 focuses the item
  input only if the user has not moved focus while the screen was loading.
- Amount inputs accept nonnegative integers up to the signed 64-bit maximum
  and display thousands separators. Category codes starting with `0` mean
  income in the ledger and deposit in accounts; other codes mean expense or
  withdrawal.
- Clicking a transaction row opens it for editing. `새 거래 입력` returns
  to new-entry mode; F12 or the save button submits the current form.
- Ledger entry order is date, item, category, income/expense amount, memo;
  account entry order is date, item, category, deposit/withdrawal amount,
  memo. Preserve existing mismatched income/expense or deposit/withdrawal
  amounts when editing without changing the amount or category.
- Card entry order is transaction date, item, category, total amount, fee,
  installments, payment date, memo. Only expense categories are selectable;
  fee defaults to 0, and installments must be 0 or 2–120 months.

## UI and User-Facing Text

- Reuse existing UI components where possible.
- Put explanatory text for form inputs in tooltips instead of persistent inline
  descriptions; keep validation and error messages visible.
- Preserve the Korean user-facing text and the existing compact desktop
  layout unless the task explicitly asks for a UX change.
- 알림과 확인에는 시스템 `alert` 또는 `confirm`을 사용하지 않고,
  각각 `showAlert`와 `showConfirm`만 사용합니다.
- Use formal Korean declarative sentences for user-facing messages (for
  example, `저장했습니다.` and `삭제할 수 없습니다.`); keep confirmation prompts
  as polite questions (for example, `삭제할까요?`). Do not change
  `web\components\about-notice.md` for this convention.
- Populate template elements using `textContent` and form `value` properties
  for user-provided content instead of interpolating HTML strings.
- Keep form validation and error messages visible; do not silently ignore
  failed API calls.
- Keep the UI usable at narrow window sizes by following the existing CSS
  responsive rules.

## Change Guidance

- Make focused changes and preserve existing behavior.
- Write Git commit messages concisely in Korean.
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
