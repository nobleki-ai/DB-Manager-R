# DB Manager -R

A light, free desktop database manager for **Windows (32-bit and 64-bit), Linux and macOS**.

**Pre-release safeguard build:** this update is for basic build and application checks, not publication. Live Access/server integration, cross-platform packaging and an independent security review are still required before release. The download and packaging information below describes the planned release.

![Main window](assets/help/main.png)

## What it opens

| Database | How |
|---|---|
| **SQLite** (including password-protected files) | built in; SQLCipher 4 format |
| **Microsoft Access** (.mdb / .accdb) | **Windows only**, through the Microsoft Access ODBC driver installed on the PC; read and write |
| **SQL Server** | built-in driver (no ODBC driver needed) |
| **MySQL / MariaDB** | built-in driver |
| **PostgreSQL** | built-in driver |
| **CSV / Excel files** | opened as tables you can browse and query with SQL |

## Features

- Tabs, a connection list grouped by database type, recent databases, last session restored, colour tag per connection (for example red for production)
- Sort and filter from the column headers, search, find and replace, column profile
- Edit cells, add / delete / **duplicate** rows, set one column for many rows, **review before saving** (apply or discard all), undo
- Row detail form, import from CSV / Excel, export to Excel / CSV / JSON
- **Charts** (Chart button above the grid), **Activity monitor** (Tools, SQL Server / PostgreSQL / MySQL), SQL Server **named instances**, optional **remembered passwords** in the system secure store
- **Compare data** (Tools): two tables or queries on any connections, merge-join over key-sorted streams, highlighted differences, export, and a sync script in the target's dialect that can be saved or applied in one transaction
- **Script out** (right-click a table, Tools): schema, data or both, in dependency order, for every engine; **Run script file**
- Table designer (columns and indexes), schema diagram, compare two databases, copy a table between databases
- Backup and restore, database health tools
- SQL editor with colours, **Format**, an auto-complete list (tables, fields, SQL words), history, snippets and an **Explain plan** view
- Customisable toolbar, command palette (**Ctrl+K**), light and dark themes, adjustable text size, built-in help (**F1**)

## Download and run

Get the file for your system from the **Releases** page and check it against `SHA256SUMS.txt`.

| System | File | How to start |
|---|---|---|
| Windows 64-bit | `DB-Manager-R-<version>-windows-x64.exe` (or the `.zip`) | double-click |
| Windows 32-bit | `DB-Manager-R-<version>-windows-x86.exe` (or the `.zip`) | double-click |
| Linux (x86-64) | `DB-Manager-R-<version>-linux-x64.tar.gz` | unpack, run `./db-manager-r` |
| macOS, Apple silicon (M1 and newer) | `DB-Manager-R-<version>-macos-arm64.zip` | unzip, open **DB Manager -R.app** |
| macOS, Intel | `DB-Manager-R-<version>-macos-x64.zip` | unzip, open **DB Manager -R.app** |

Settings are kept in `%APPDATA%\Database4` (Windows), `~/Library/Application Support/Database4` (macOS) or `~/.config/Database4` (Linux).

**Which Windows file?** Use the **32-bit** file if you want to open Microsoft Access files and your Microsoft Office is the common 32-bit version; the Access driver must have the same bitness as the program. Use the **64-bit** file otherwise (Access works there only with a 64-bit Access driver). Everything else is identical.

**macOS:** the app is not signed with an Apple developer certificate, so the first time macOS says it cannot verify the developer. Right-click the app, choose **Open**, then **Open** again (or allow it in System Settings > Privacy & Security).

**Linux:** needs a desktop with GTK 3 (for the file dialogs) and OpenGL, which standard Ubuntu, Fedora and Debian desktops have. TLS (for MySQL, PostgreSQL and SQL Server) is built in.

**Not on every system:** Microsoft Access files and the Windows login for SQL Server (Integrated Security) work on Windows only; on Linux and macOS use a SQL Server user name and password.

For Access files on Windows you need the "Microsoft Access Driver (*.mdb, *.accdb)", which comes with Microsoft Office or the free *Microsoft Access Database Engine* download.
## Privacy and safety

- Passwords are never written to a settings file. Only if you tick "Remember password on this computer" is one kept, and then only in the system's secure store (Credential Manager, Keychain or the Linux keyring); Window > Saved passwords forgets them or turns the feature off.
- Passwords for SQL Server and Access are **never saved**; those for MySQL, PostgreSQL and encrypted SQLite are saved only if you choose to remember them (see above). The list of recent databases stores only names, paths, servers and user names.
- Tables open **read-only**; switch to **Edit** to change data. Changes can be undone with Ctrl+Z, or collected and reviewed first with *Review before saving*.
- Encrypted SQLite databases stay **in memory**, with memory-only temporary storage; this build does not create decrypted working files. Keys are cleared on drop. Committed changes are authenticated, encrypted and saved through an atomic replacement. Unchanged reads do not rewrite the file.
- If an encrypted save fails, further changes are blocked: **Retry saving** or **Save encrypted recovery copy** before closing. A changed-on-disk fingerprint blocks detected external overwrites; this is not a cross-process locking protocol, so use only one writer per encrypted file.
- MySQL and PostgreSQL use verified TLS by default. SQL Server requests encryption and verifies certificates by default. SQL Server's explicitly unsafe certificate bypass and disabling MySQL/PostgreSQL TLS are opt-in compatibility choices, not recommended settings.

## Safeguards in this build

- **Safe row changes:** server and Access grid edits/deletes require a primary key; tables without one remain queryable. SQLite cell updates and single-row deletes roll back unless exactly one row matches. Failed undo entries are retained.
- **Review before saving:** Apply stops at the first failed edit and keeps that edit and all unattempted edits. Earlier successful edits are not rolled back. If an edit reached the encrypted in-memory database but disk saving failed, it is not replayed; retry the save before continuing.
- **Unsaved work:** finish the active cell and apply/discard pending edits before changing tabs or connections. Open SQLite transactions require COMMIT/ROLLBACK before navigating away. Closing warns about pending work, running queries, transactions and failed saves.
- **Background queries:** Run and table browsing keep the window responsive. SQLite supports interruption; PostgreSQL/MySQL send cancellation requests; SQL Server closes its query connection on cancellation or after a 60-second timeout. Cancellation is not rollback: check the server before retrying writes. Access has no driver timeout or immediate cancellation (the Access driver does not support one); a stuck Access query can only be abandoned.
- **Whole-table browsing:** filters (text, `=value`, `>value`, `<value`, `>=`, `<=`, `<>value`, `is empty`, `not empty`, `a*b`), the Search rows box and header sorting (Shift+click adds up to 3 columns, NULLs last) are run by the database over the whole table. Every value you type is sent as a bound parameter, never pasted into the SQL text. The status bar shows "Rows 1-500 of N (filtered on the server)", with an estimate first (`of ~2.1 million`) on large server tables while the exact count finishes in the background (Cancel count).
- **Stable paging:** tables with a primary key (or a SQLite rowid) page by keys: the next page starts after the last row shown and Previous before the first, so inserts or deletes by other users do not skip or repeat rows. The Page box jumps with one OFFSET query (shown as "jumped - rows may shift if others are editing") and then continues by keys. Tables without a key use OFFSET paging and say so. Page position is kept per tab. Access browsing by position is capped at 200,000 rows.
- **Whole-table profile and export:** Column profile runs aggregate SQL with the current filters (counts, distinct, smallest, largest, 5 most common values, average for numbers). Export can write every row matching the filters and sort, or re-run a SQL query and write every row, as Excel (a new sheet every 1,048,575 rows), CSV or JSON, streamed in batches to a temporary file that replaces the target only when finished. Cancel removes the temporary file. The 200,000-row display limit does not apply to export.
- **Production guard:** each connection has an Environment (Development, Test, Production) set from its right-click menu. Production shows a red PRODUCTION label in the connection bar and tab, keeps Review before saving on, and can be Always read-only: Edit mode and changing statements are blocked until you type the database name to unlock it for the session. Before running, every statement of a script is checked (comments and strings ignored): UPDATE or DELETE without WHERE (type the table name on Production), DROP, TRUNCATE and ALTER ... DROP (type the object name on Production, a confirm dialog elsewhere), and on Production UPDATE / DELETE with WHERE first shows "This will change N rows" from a SELECT COUNT(*) with the same WHERE (skipped, with a note, when the statement is too complex to rewrite safely). Development / Test warnings can be switched off; Production checks cannot. The same guard covers the other ways to change a database: in the table designer (add, rename, drop column; create, drop index) a Production connection asks for the column or table name instead of yes / no and an always-read-only one is blocked; Copy table follows the target connection (blocked when it is read-only and locked, the target table name typed for Replace, the name shown in red for Add rows); Restore, Compact, Update statistics and Rebuild indexes are blocked when locked, with the database name typed for Restore and a confirm for the others. Development and Test behave as before.
- **Run selection and transactions:** Run (F5) runs the selected text or everything; Ctrl+Enter runs the statement under the cursor. Statements are split outside strings, quoted names and comments, around $$ bodies, SQL Server GO lines, MySQL DELIMITER lines and procedure bodies. The Messages area lists every statement (line, time, rows or error); several result sets appear as Result 1, Result 2 ...
- **Tested against real servers:** the same browse, paging, export, edit, transaction, production-guard and script-splitting tests run in CI against MySQL 8.4, MariaDB 11, PostgreSQL 16 and SQL Server 2022 (see Developer notes). They have not been run on a developer PC in this build; the first CI run is the first real check.
- **Still page-only:** Set column for many rows, delete selected, duplicate, and Find & replace in the grid work on the rows of the loaded page and say so in their dialogs.
- **Optional safety copies:** Tools can save a uniquely named SQLite/Access backup before the first operation in a connection. SQLite snapshots include committed WAL changes; encrypted snapshots stay encrypted. Restore stops if it cannot first save the previous database. Close other Access users before file backups/restores. Existing backups retain their old encryption/password; a backup made before encrypting is still plaintext.
- **Access driver diagnostic:** Tools lists the visible Access drivers and app bitness, with installation guidance when no compatible driver is visible.

## Build from source

Install [Rust](https://rustup.rs) (stable). Then:

```
cargo build --release
```

- **Windows (MSVC):** also install the "Desktop development with C++" tools. For 32-bit: `rustup target add i686-pc-windows-msvc` and `cargo build --release --target i686-pc-windows-msvc`.
- **Windows (MinGW / GNU):** see `.cargo/config.toml.example`.
- **Linux:** `sudo apt install pkg-config libgtk-3-dev libxkbcommon-dev libwayland-dev libx11-dev perl make` (or the equivalents), then `cargo build --release`.
- **macOS:** Xcode command line tools, then `cargo build --release`.

The program is `target/release/database4_rs` (`.exe` on Windows). The release profile uses whole-program optimisation and strips symbols.

**Releases** are built by GitHub Actions (`.github/workflows/release.yml`): push a tag such as `v1.0.0` and the workflow builds all five downloads and attaches them with checksums to a GitHub release. You can also start it by hand from the Actions tab.

`cargo build --release --features test-hooks` adds scripted screens that were used to take the documentation screenshots; it is not needed normally.

Command line: `database4_rs --screenshot out.png` starts the program, saves a picture of the window and exits (used for automatic checks).
## Known limits

- Activity monitor: SQL Server, PostgreSQL and MySQL / MariaDB only; the lists depend on the account's permissions (VIEW SERVER STATE, pg_read_all_stats, PROCESS). On SQL Server "Cancel query" ends the session. The queries are checked by the CI servers job only.
- Remembered passwords: MySQL, PostgreSQL and encrypted SQLite only (not SQL Server / Access). On Linux the kernel keyring is used; it may not survive a reboot, and it was not tested on Linux and macOS in this build.
- Charts: PNG export crops a screenshot of the program window, so the chart window must be fully visible; "Chart all rows" groups at most 20,000 groups; it is not offered for Access sources with date grouping other than the Format() forms.

- SQL Server: named instances written as `host\instance` are not supported; use `host,port`.
- Access: Windows only; renaming columns, listing indexes and the explain plan are not available (the Access SQL dialect has no equivalent).
- Encrypted SQLite follows the SQLCipher 4 format (AES-256-CBC, HMAC-SHA512, PBKDF2 256000 rounds). Compatibility with every tool has not been exhaustively tested; keep a backup before encrypting an important file.
- CSV / Excel tables live in memory: use Export or Copy table to keep changes.
- Encrypted SQLite files are loaded into memory (decrypted copy plus working copy), so a file needs about three times its size in free memory. Before opening an encrypted file larger than 500 MB (change it with the line `encrypted_warn_mb=500` in `settings.txt` in the settings folder) the program asks Open / Cancel and shows the memory needed; if the system reports clearly too little free memory (Windows and Linux) the file is refused with the numbers. A file that is shorter than its header says is reported as incomplete or damaged instead of being opened, and a damaged page is named.
- Custom SQL results displayed in the grid are capped at 200,000 rows (export is not capped); table browsing uses 500-row pages. PostgreSQL custom SELECTs are read through a server-side cursor and stop at the cap; SQL Server stops reading at the cap. MySQL drains the rest of an oversized answer after the cap without keeping it. Access text fields are read up to 32,768 characters per cell.
- Keyset paging needs a primary key (or SQLite rowid). The Access driver cannot report primary keys, so Access tables use position paging, and Access row edits need a key it cannot give. Exact counts on very large server tables can be slow; Cancel count keeps the estimate. Counting, profile and export open their own second connection (PostgreSQL, MySQL, SQL Server, Access) or a copy of an in-memory database. The PostgreSQL, MySQL and SQL Server query text is covered by unit tests only; they have not been run against live servers in this build.
- Transactions: every query tab on Access, SQL Server, MySQL / MariaDB and PostgreSQL keeps one connection, so BEGIN ... COMMIT works across runs, and leaving with a transaction open asks Commit / Roll back / Cancel. SQLite query tabs share the one open database connection (a transaction there is shared by all tabs of that database; encrypted and CSV / Excel databases live in memory, so they cannot have a second connection). Grid edits and table browsing use their own short transactions on separate connections. The connection-lost, cancel and rollback behaviour against real SQL Server, MySQL, PostgreSQL and Access servers is covered by tests with a fake engine only, not by live servers in this build. The Access driver cannot cancel a running statement.
- Encryption is limited to 4096-byte pages with 80 reserved bytes; incompatible conversions fail without overwriting the original. Historical plaintext temporary files/backups from older builds are not automatically searched for or removed.
- In-memory plaintext and passwords can still be exposed through OS swap, crash dumps, clipboard/export or a compromised account; comprehensive memory handling and live server/driver security tests remain release gates. Some connection, schema, bulk-edit and maintenance operations still run synchronously.

## Developer notes

**Code layout.** The program is a library (`src/lib.rs`, crate `database4_core`) plus a tiny launcher (`src/main.rs`). The window code lives in `src/app/`: `state.rs` (App struct, tabs, settings, session restore), `conn_ui.rs` (opening and reconnecting), `dialogs.rs` (connection, find, designer and history windows), `designer.rs`, `sql_ui.rs` (browse, run, auto-complete, explain plan), `grid.rs` (result grid, editing, undo, find and replace, bulk and pending edits, profile, CSV / Excel helpers), `menus.rs` (menu bar, toolbar, tabs, command palette, main layout), `tools_ui.rs` (health, backup / restore, copy table), `compare_ui.rs`, `diagram.rs` and `demo.rs` (demo database for screenshots). The engine side is in `db.rs`, `browse.rs` (query builder), `paging.rs`, `export.rs`, `fetch.rs`, `jobs.rs`, `session.rs` (per-tab connections and transactions), `split.rs`, `danger.rs`, `guard.rs` and `guard_ui.rs` (production guard), `net.rs` (MySQL / PostgreSQL), `tds.rs` (SQL Server) and `cipher.rs` (encrypted SQLite).

**Tests.** `cargo test` runs the unit tests and needs no server. The server tests are in `tests/servers.rs` behind the `server-tests` feature and skip themselves when the variables of a server are missing. Start the servers with Docker and run them:

```
docker run -d --name db4-mysql   -p 3307:3306 -e MYSQL_ROOT_PASSWORD=db4test -e MYSQL_DATABASE=db4test mysql:8.4
docker run -d --name db4-mariadb -p 3308:3306 -e MARIADB_ROOT_PASSWORD=db4test -e MARIADB_DATABASE=db4test mariadb:11
docker run -d --name db4-pg      -p 5433:5432 -e POSTGRES_PASSWORD=db4test -e POSTGRES_DB=db4test postgres:16
docker run -d --name db4-mssql   -p 1434:1433 -e ACCEPT_EULA=Y -e "MSSQL_SA_PASSWORD=Db4-Test-Passw0rd!" mcr.microsoft.com/mssql/server:2022-latest
```

Then set, for each server you started (PREFIX = `MYSQL`, `MARIADB`, `POSTGRES`, `MSSQL`): `DB4_<PREFIX>_HOST=127.0.0.1`, `DB4_<PREFIX>_PORT` (3307, 3308, 5433, 1434), `DB4_<PREFIX>_USER` (`root`, `root`, `postgres`, `sa`), `DB4_<PREFIX>_PASSWORD` (`db4test`; for SQL Server the password above) and `DB4_<PREFIX>_DB` (`db4test`; `master` for SQL Server), and run `cargo test --features server-tests --test servers -- --test-threads=1`. GitHub Actions runs the same tests against all four servers (job "servers" in `.github/workflows/ci.yml`); the Windows job runs the Access / ODBC checks that a runner can do (`tests/access.rs`, skipped when no Access driver or sample file is available).

**Planned:** SQLCipher engine using a prebuilt OpenSSL (MSYS2 mingw-w64 openssl + `OPENSSL_DIR`, link `crypt32`, `user32`, `advapi32`, `ws2_32`; CI builds OpenSSL itself with Strawberry Perl).

- Compare data matches rows by key and reads both sides sorted by it: numeric keys work across engines; a text key must sort identically on both sides (the compare stops and says so otherwise). At most 100,000 rows per difference group are kept for display and for the sync script (the counts stay exact). Apply now cannot change an encrypted SQLite database through a second connection (save the script and run it there). Values are compared as text with the options listed (numbers, dates and true/false are normalised), so different engines' formats of the same value usually match.
- Script out: SQLite and MySQL use the engine's own CREATE statements, PostgreSQL and SQL Server are built from catalog queries and Access scripts tables and column types only; the PostgreSQL, SQL Server and MySQL readers are exercised by the CI servers job only. Binary columns are scripted as hex literals.
- Not in 1.4.0: copy whole database between engines, the import wizard and the SSH tunnel.

## Size

About 11 MB. Rough breakdown (release build): window and drawing library 3 MB, text encodings used by Excel / SQL Server 1.5 MB, built-in help screenshots 1.2 MB, SQLite engine 0.5 MB, Excel reading and writing 1 MB, database drivers 0.5 MB, program code 0.7 MB, the rest is Rust runtime and fonts. See `THIRD_PARTY_LICENSES.md` for the libraries used.

## License

MIT, see `LICENSE`. Third-party components are listed in `THIRD_PARTY_LICENSES.md`.
