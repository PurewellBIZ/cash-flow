# Agent Guide

## Project Overview

Cash Flow is a Korean-language Windows-only household accounting desktop
application. The main executable contains an Axum localhost API, SQLite storage,
and a WebView2 user interface. Legacy MDB import is a separate executable.

The project is intentionally separate from `gagyebu`. Do not modify files in
the sibling `gagyebu` project while working here unless the user explicitly
requests a source comparison or migration change.

## Technology and Commands

- Develop on Windows first. Run tests only on the current development platform;
  do not run tests for other operating systems from it.
- Platform: Windows x64 only
- Runtime: Rust stable with the `x86_64-pc-windows-msvc` target
- Native window: Tao
- Web UI: WebView2 through Wry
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
`README.md`, and `THIRD_PARTY_NOTICES_WINDOWS.md` to `dist` without touching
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

For the in-progress macOS/Linux port, run `sh ./build-macos.sh` on macOS or
`sh ./build-linux.sh` on Linux. Each builds only the host-target main executable
without default features and copies it to `dist/macos` or `dist/linux`; neither
creates an installer. The native desktop port is incomplete, so these scripts
cannot currently produce a working app. Keep each platform's third-party
inventory current before distribution.

For VS Code, install the Microsoft C/C++ and rust-analyzer extensions.
`Ctrl+Shift+B` runs the debug build (the release task is also available),
`F5` starts debugging, and `Ctrl+F5` runs without debugging. Select either
`Cash Flow (Windows)` or `Cash Flow Import (Windows)` in the run configuration.
The debug executables share their executable-directory database and lock.

## MSIX Packaging

`build-msix.ps1` alone builds `dist\cash-flow-<version>-x64.msix` and exports
the public certificate as `dist\cash-flow-msix.cer`. It packages the
`cash-flow.exe`, `README.md`, and `THIRD_PARTY_NOTICES_WINDOWS.md` inputs in `dist`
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
- `src\desktop.rs`: native window and event loop.
- `src\desktop_windows.rs`: Windows CSV and script dialogs, exit confirmation,
  and backup-failure dialog.
- `src\menu.rs`: native application menu and command handling.
- `src\api\`: Axum router, embedded assets, and feature-specific handlers.
- `src\api\recurring.rs`: recurring rule management, month eligibility, and
  transactional application or skipping.
- `web\index.html`: the minimal HTML shell loaded by WebView2.
- `web\app.js`: screen dispatcher and native-menu navigation bridge.
- `web\pages\dashboard.js`: startup dashboard for today's active-account
  balances, current settlement totals, unpaid card payments, and pending
  recurring transactions.
- `web\pages\recurring.js` and `recurring.html`: recurring rule management
  and month-by-month transaction application.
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
- `web\components\about.html` and `about-notice.txt`: About dialog template
  and notice text. Embed the notice in `/api/about` with `include_str!` and
  assign it to the textarea through its `value`. The open-source link opens
  the target-specific Markdown notice, rendered as HTML, in a native WebView
  window without title text or a browser address bar.
- `src\legacy.rs`의 MDB importer: `mdb.sh` 규칙에 맞춘 `jetdb` 기반 MDB 테이블 변환과
  transaction 기반 데이터 교체.
- `web\globals.css`: shared UI styling, kept aligned with the original
  application's global CSS identifiers.
- `schema.sql`: canonical SQLite schema and default settings.
- `Schema.md`: Korean documentation of the SQLite tables, columns, and their purposes.
- `build.rs`: Windows resource compilation, including the application icon.
- `scripts\sync-cargo-version.rs`: synchronizes the Cargo package version with
  the nearest reachable Git version tag before Cargo builds.
- `sync-cargo-version.ps1`, `sync-cargo-version.sh`: platform entry points for
  the pre-build Cargo version synchronization.
- `assets\icon.ico`: copied application icon used for the Windows executable.
- `build-windows.ps1`: Windows x64 release build wrapper.
- `build-macos.sh`, `build-linux.sh`: native release build wrappers for the
  in-progress macOS/Linux port.
- `build-msix.ps1` and `AppxManifest.in.xml`: MSIX packaging and manifest template.
- `README.md`: keep content concise and limited to information useful to
  general users, such as the app overview, core features, and essential usage
  guidance. Keep developer build instructions, implementation details, and
  exhaustive behavior notes in `AGENTS.md` or the relevant technical docs.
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

On Windows the application menu is native, not HTML. The `파일`, `자산관리`,
`결산`, and `설정` menus are defined in `src\menu.rs`; their commands call the JavaScript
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
to a new database. Keep database version migration logic in a separate source
file. Migrations update existing databases one version at a time in order,
for example `migrate_to_2` for 1 -> 2 and `migrate_to_3` for 2 -> 3.
Obtain user approval before increasing the schema version, including
`PRAGMA user_version` in `schema.sql`. Increase it by exactly one per release,
not automatically for every schema change; group changes for the same release
in the corresponding migration. Creating or dropping indexes alone does not
change the version.
Keep `Schema.md` in sync whenever `schema.sql` or the effective SQLite schema
initialization in `src\storage.rs` changes. Update its table/column details,
constraints, indexes, defaults, and Korean purpose descriptions in the same
change.
SQLite databases inside the project directory may be reset and reimported
as needed. Example MDB import data is in the project's `example` directory.
Do not reset databases outside the project directory without explicit approval.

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
files, or unrelated files. Set `CASHFLOW_DB_PATH` to use another SQLite file, including an existing
`gagyebu\data\cashflow.sqlite` file.

For the planned macOS/Linux application, storage uses the platform's per-user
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
- Monthly income/expense report and chart (`/api/report`, `/api/report/chart`)
- Account and card management (`/api/accounts/manage`, `/api/cards/manage`)
- Card charge scheduling and CRUD (`/api/cards/:id/charges`)

Default bank and card-company templates from `default_templates.json` are
added when their tables are first created and during legacy import. Import
preserves existing item, bank, and card-company templates, trims their names
using Rust `trim()`, and keeps one entry per trimmed name before adding
defaults. Ordinary restarts do not restore deleted defaults.

The standalone `cash-flow-import.exe` opens a folder picker, requires MDB
files, creates a backup, then imports the legacy
`homemaster.mdb` and `asset.mdb` tables in one transaction. The importer uses
the pure-Rust `jetdb` reader embedded in the importer; no mdbtools command or
other external MDB process is required. A progress window reports completed
stages and the current operation; it cannot be closed during import, and only
reaches completion after the transaction commits. The window uses the same
single-instance marker and lock as the main application. Import errors are shown in a native
message box and leave the existing database unchanged when the transaction
rolls back. Unreadable MDB rows also abort the import, and card tables are
recreated within the same transaction. Card account references use the
legacy account serial number and must resolve; expiry indices add 2001 to
the year and 1 to the month. Only verified previous-month billing period
codes are converted. The importer and main application cannot run simultaneously.

The settings screen displays the actual database parent and backup directories
as read-only paths below the editable settings with a blank gap. Select changes
save immediately; number and password inputs save on change (blur or Enter).
Keep password clearing available without exposing the stored password, and
surface failed saves without replacing unrelated edits. Its open buttons use fixed native IPC commands to open
those directories in File Explorer, including `CASHFLOW_DB_PATH` overrides.

When adding a route, keep SQL parameterized with rusqlite parameters. Do not
interpolate request values into SQL.

## Account and Card Workflows

Shortcut names in this section describe current Windows behavior and the
planned Linux behavior; macOS uses the cross-platform rules below.

- Account and card selectors support wheel navigation and must ignore stale
  responses after a newer selection. Their management screens persist ordering
  for the selectors. Account management requires bank, name, owner, and
  account number; legacy unknown usage is shown as `미지정`.
- Account transfer opens with F8 and saves with F12. The two distinct accounts
  receive a withdrawal of amount plus fee and a deposit of amount in one
  transaction. Subsequent edits and deletes affect each entry independently.
- The card list filters by card, payment status, and payment month through
  the end of the selected month; undated charges are excluded. The initial
  filter is unpaid and the next payment month, or the current month if the
  card has no payment day. Paid and all results paginate at 93 rows; unpaid
  results do not paginate. The payment summary uses the earliest dated
  unpaid charges and includes fees, independently of the list filter.
- New card charges are unpaid; editing preserves their payment state.
  Remaining installment amounts exclude fees; legacy installments without
  installment numbers show `-` for the number and remaining amount.
- Monthly or selected-charge payment requires valid categories. Ledger and
  linked-account entries are selected by default and use each charge's
  payment date and amount plus fee; the card usage date is stored as the
  actual transaction date. These records may duplicate existing entries and
  are not updated by later changes to the card charge.
- Ledger, account, and card rows support Ctrl/Shift or drag selection and
  context-menu bulk changes to category, item, and memo; an empty memo clears
  it. Ledger, account, and search rows show the actual transaction date when
  present.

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

## Cross-Platform Target Rules

These are requirements for the planned macOS and Linux port; the native
desktop integration remains incomplete until that port is implemented.

- Support the main application on Windows, macOS, and Linux with the smallest
  practical changes. Reuse the Rust API, SQLite schema, and embedded web UI;
  isolate only platform-specific integration. Preserve existing Windows builds,
  portable and MSIX behavior, and the Windows-only MDB importer. macOS and
  Linux must not build or require the importer or its MDB dependencies.
- Keep Tao and Wry, using each platform's native webview and native application
  menu. Define application menu items and dispatch once for all three platforms;
  limit platform-specific code to native menu attachment and unavoidable
  platform behavior. Do not introduce an external browser, separate server, or
  web navigation bar. Keep navigation and UI commands on the event-loop thread.
- Linux shortcuts follow Windows. On macOS replace Ctrl with Command in the
  Windows shortcuts; keep other keys and modifiers unchanged, including function
  keys. Update menu labels, on-screen hints, handlers, and tests together.
  Preserve IME, modal, and input behavior; verify and report OS shortcut conflicts
  rather than silently remapping them.
- The HTML shell identifies the compiled target platform. Date-navigation hints
  and row-selection modifiers follow it. Calculator mode defaults to `system`,
  with `component` as the built-in option; unknown values including `windows`
  use `system` without rewriting stored settings. On macOS/Linux, saved Windows
  font values remain unchanged but use the `system-ui` font fallback.
- Preserve the unlock gate, local IPC origin validation, error reporting, exit
  confirmation, backups, and single-instance protection on every platform.
  Never replace single-instance locking with a no-op; account for second-launch
  activation and report platform limitations explicitly.
- The in-progress Unix single-instance implementation locks
  `<local-data>/cash-flow/instance/instance.lock` and uses a private Unix
  socket there to request activation on the event-loop thread. The instance
  directory must not be accessible to other users. A desktop compositor may
  refuse focus requests, particularly on Wayland; native behavior remains to
  be verified as part of the unfinished desktop port.
- Preserve Windows paths and migration behavior. Use the per-user macOS and
  Linux data and backup locations described above, respecting
  `CASHFLOW_DB_PATH` and avoiding implicit overwrite or migration of existing
  databases. Preserve atomic backup replacement and no-overwrite migration
  semantics, including error handling and retention exclusions.
- Adapt native dialogs, directory opening, window mode, calculator selection,
  font fallbacks, and webview storage to each platform without exposing
  nonfunctional Windows-only options. Preserve built-in calculator availability.
- Gate Windows dependencies, APIs, resources, and importer at the appropriate
  target boundary. Build-script host configuration is not the same as the
  Cargo target; check the target when compiling platform resources. Keep Git
  tag versioning and embedded assets on all platforms.
- Document platform prerequisites and build commands in `AGENTS.md`. Include
  only concise, user-relevant shortcut, storage, and limitation guidance in
  `README.md`. Update dependency notices for every shipped platform when the
  resolved dependencies change.
- Verify native builds and tests only on the current development platform;
  cross-compilation or JavaScript tests alone do not prove native runtime
  behavior. Exercise startup, unlock, menus and shortcuts, save, backup and
  exit, single instance, settings, and directory opening where applicable.
  Report platforms not tested.

## Platform-Specific Components

This is an inventory for the port, not a claim that macOS or Linux support is
already implemented. Alternatives below are candidates; verify API availability
and native behavior before choosing dependencies or implementations.

| Component | Windows (existing) | macOS (planned) | Linux (planned) |
| --- | --- | --- | --- |
| Window and webview | Tao + Wry/WebView2; Windows controller hooks | Tao + Wry/WKWebView | Tao + Wry/WebKitGTK and GTK |
| Application menu | Shared `muda` menu with native Windows backend | Shared menu with native macOS backend, integration pending port | Shared menu with native GTK backend, integration pending port |
| Shortcuts | Existing Ctrl and function keys | Command replaces Ctrl; other keys unchanged | Same as Windows |
| Browser keys | WebView2 handler blocks F5 and handles F11 | Implement equivalent app behavior with platform APIs; verify OS conflicts | Implement equivalent app behavior with platform APIs |
| Dialogs | Win32 message boxes and WebView2 script-dialog hook | Native dialogs or webview support, verified for alert/confirm and focus | Native dialogs or webview support, verified for alert/confirm and focus |
| Single instance | Named mutex and Win32 window activation in `src\single_instance.rs`; shared with importer | OS-supported exclusive lock and second-launch activation | OS-supported exclusive lock and second-launch activation; verify X11/Wayland behavior |
| Data and backups | Executable directory or INI paths; Windows-specific migration | `~/Library/Application Support/cash-flow` | `$XDG_DATA_HOME/cash-flow` or `~/.local/share/cash-flow` |
| Backup publication | `MoveFileExW` replaces backups; `MoveFileW` publishes migrations without overwrite | Atomic replacement and no-overwrite publication with equivalent failure handling | Atomic replacement and no-overwrite publication with equivalent failure handling |
| Open directories | `ShellExecuteW` and Windows path normalization | Native Finder integration, e.g. `open` | Desktop integration, e.g. `xdg-open` |
| Calculator | Windows calculator or shared built-in calculator | System or built-in; native IPC integration pending | System or built-in; native IPC integration pending; try GNOME, KDE, MATE, Galculator, XCalc in order and report failure |
| Fonts | Windows font options and `Malgun Gothic` default | Available Korean-capable system font fallback | Available Korean-capable system font fallback |
| Icons and packaging | `winresource`, ICO, portable executables and MSIX | Platform icon and packaging approach to be decided | Platform icon and packaging approach to be decided |
| MDB import | Separate `cash-flow-import.exe`, `jetdb` and import UI | Not built or shipped | Not built or shipped |
| Prerequisites | MSVC, Windows SDK, WebView2 Runtime | Rust, Git and native macOS build tools | Rust, Git and GTK/WebKitGTK development and runtime dependencies |

`src\desktop.rs`, `src\menu.rs`, `src\single_instance.rs`, `src\storage.rs`,
`src\main.rs`, `build.rs`, and `Cargo.toml` contain the principal native
boundaries. Calculator and font choices also affect `schema.sql`,
`src\api\settings.rs`, `web\pages\settings.*`, and
`web\components\calculator.js`: handle existing stored values without silently
rewriting user settings. Connect `src\system_calculator.rs` to the native IPC
handler when completing the macOS/Linux desktop port.
Keep the Axum API, SQLite data model, embedded pages, and shared calculator
independent of these platform integrations where possible.

## macOS Desktop Port Plan

- Use `biz.purewell.cashflow` whenever a bundle identifier or class name or package name is
  required.
- Keep window setup, the event loop, menu dispatch, IPC origin validation,
  unlock checks, exit confirmation policy, and backup flow shared in
  `src\desktop.rs`. Isolate platform-specific operations behind small
  target-gated modules instead of copying the event loop or scattering
  platform checks throughout it.
- Move Windows-only HWND, WebView2 controller hooks, native dialogs, CSV save
  selection, directory opening, and resource icons behind the Windows boundary.
  Implement corresponding macOS operations using AppKit and WKWebView;
  preserve Windows behavior. Also isolate the Windows startup error dialog in
  `src\main.rs`, which otherwise prevents a macOS build.
- Reuse the macOS menu attachment in `src\menu.rs`, the Unix lock and
  event-loop activation callback in `src\single_instance_unix.rs`, and the
  existing macOS calculator implementation. Keep the menu and native UI on
  the main event-loop thread.
- Wry 0.45's macOS UI delegate implements file selection but not JavaScript
  `alert` or `confirm`. Provide working native script dialogs without losing
  existing delegate behavior; verify confirmation results, focus restoration,
  and delegate lifetime. Do not treat compilation alone as dialog validation.
- Preserve the CSV export handshake and report cancellation and failures.
  Verify blob downloads, save-dialog overwrite behavior, and protection
  against overwriting the live database, including hard links.
- On macOS, run `sh ./build-macos.sh` and host-native tests, then exercise
  startup, unlock, menus and shortcuts, dialogs, CSV export, saving, backup,
  exit, directory opening, and second-launch activation. Verify Windows
  behavior separately on Windows; report any untested platform.

## Shared Native Menu Plan

- `src\menu.rs` uses `muda` 0.15.3 for one shared definition of labels,
  commands, and dispatch; its GTK 3 dependency matches Tao/Wry's GTK 0.18.
  Keep the shared menu and avoid a second menu framework.
- Attach the menu using each backend's native window or application integration.
  Create and operate macOS menus on the main thread. Forward menu events through
  Tao's event-loop proxy and retain the existing command behavior, unlock gate,
  exit confirmation, backup, and error reporting.
- Use `파일`, `자산관리`, `결산`, and `설정` as submenus on all platforms.
  `자산관리` contains `요약`, a separator, `가계부`, `통장`, `카드`,
  another separator, and `검색`;
  `결산` contains `월결산` and `연결산`. macOS also has an application
  submenu for about and exit.
- Avoid duplicate shortcuts between menu accelerators and the webview. Verify
  F1/F2/F3/F12, modal and IME behavior, and macOS Command substitutions;
  `muda` documents an additional Windows message-loop requirement for native
  accelerators, so verify integration before using them.
- `src\desktop.rs` removes the Windows single-instance window marker when the
  event loop is destroyed; do not alter the importer's existing lock behavior.
- Validate menu clicks, keyboard navigation, locked-state blocking, save, and
  exit on the current development platform. Report other platforms as untested.
  If dependencies change, update `Cargo.lock`,
  platform prerequisites, and the third-party license inventory.

## Windows and Native UI Rules

- The current desktop entry point still uses Windows-only APIs unconditionally;
  isolate them as part of the planned cross-platform port.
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

Shortcut names in this section describe current Windows behavior and the
planned Linux behavior; macOS uses the platform-specific mapping above.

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
