# Changelog

## 1.6.2

Server integration reliability: PostgreSQL nullable numeric sorting and keyset paging now work correctly, script cancellation is reported even when the server returns normally, and SQL Server connections no longer use Tiberius's 30-second I/O bound. SQL Server transaction tests now inspect uncommitted data on the transaction connection instead of blocking on a separate connection.

Fixed the Zoom slider in the status bar: dragging it with the mouse no longer jumps. The size is applied when the mouse button is let go (the percentage shows the value while dragging); clicking the bar, the keyboard and Ctrl + mouse wheel work as before.

## 1.6.1

Explorer: a + / - box in front of every table shows or hides its columns (the right-click menu still has Show / Hide columns).

## 1.6.0

Named instances, remembered passwords, activity monitor and charts. (The 1.5.0 items copy whole database, import wizard and SSH tunnel were not built, so there is no 1.5.0; the AI assistant is not part of this release either.)

- SQL Server: the server box accepts `host\INSTANCE`; the SQL Server Browser (UDP 1434, SSRP) tells the TCP port, with a clear message when it does not answer. Windows authentication was already offered on Windows only, with the user and password boxes hidden.
- Remember password on this computer (off by default, never in a settings file): the system's secure store through the keyring crate (Windows Credential Manager, macOS Keychain, Linux kernel keyring) for MySQL, PostgreSQL and encrypted SQLite. Window > Saved passwords lists, forgets and can switch the feature off; a Production connection asks once per session before using a remembered password.
- Tools > Activity...: sessions and the blocking chain for SQL Server, PostgreSQL and MySQL / MariaDB on its own connection, refreshing every 2, 5 or 10 seconds; Cancel query and End session behind a confirmation (the session id typed on Production, blocked when read-only, never for its own session).
- Chart button above the grid (egui_plot): bar, stacked bar, line, area, pie, scatter; Y columns, group by, sum / count / average / min / max, dates by day / week / month / year, sort, top N with Other; Chart all rows groups in the database; PNG and clipboard picture; Save with query keeps the settings in the history.
- Tests: SSRP packets, connection strings, session queries and blocking tree, kill statements, guard on kill, secret vault with a fake store (nothing in the settings files), chart aggregation, date buckets, top N, GROUP BY per engine. The servers job gains a blocking-chain test.

## 1.4.0

Data compare and sync, script out and run script file. (Copy whole database, import wizard and SSH tunnel are not part of this release.)

- Tools > Compare data...: two tables or queries, on the same connection, another connection or a SQLite file; key columns, compared columns, ignore case / trim / empty = NULL / number tolerance / dates to the second; merge-join over key-sorted streams (memory stays small); counts, grids with highlighted cells, column filter, export of the differences; sync script in the target's dialect (INSERT / UPDATE changed columns / DELETE, ticked per group, SQL Server identity insert), Save .sql, or Apply now in one transaction (batches of 500, rolled back on any error), then a new compare. Apply goes through the production guard (target table name typed).
- Script out (right-click a table > Script..., Tools > Script database...): schema, data or both, dependency order with cycle notes, DROP ... IF EXISTS, GO for SQL Server, DELIMITER for MySQL routines, multi-row INSERTs with engine-correct literals and hex binary, streamed with progress and Cancel.
- Tools > Run script file...: through the splitter, Messages area, Stop at first error and the production guard.
- New production-guard actions: Apply sync, Run script file, Copy database, Import (replace / update by key); the last two are ready for the next release.
- Tests: merge-join, compare options, sync scripts per engine, dependency order, literals, SQLite compare + apply, SQLite script out and back; the servers job also compares a server table with itself and scripts a table out and back on each server.

## 1.3.2

Row detail pane: choose the fields and their order.

- New Fields button in the pane header opens a list with a show / hide box and move up / down buttons for every column (Alt+Up / Alt+Down and Space on the selected line), a search box, Show all, Hide all except key, Reset order, Done, and "Same as grid". A grey line at the bottom says how many fields are hidden. The pane title is the first shown field and side-by-side pairing follows the new order.
- The choice is saved per connection and table by column names (new columns at the end, removed ones dropped); custom SQL results share one layout per column list. Hiding in the pane is independent of the grid unless "Same as grid" is ticked.
- Save changes ignores hidden fields (typing in a field that is then hidden is kept, with a warning). Copy row and Export row use the shown fields in pane order; "Copy with hidden fields" (right-click) and "Include hidden fields" (Export row) add the rest.
- Up / Down / PgUp / PgDn move through the grid rows when no text box has the keyboard, and the pane follows.
- Tests for the order and visibility logic, saving by column name, schema changes, "same as grid", saving and the copy / export field lists.

## 1.3.1

Encrypted SQLite files: safer opening and compatibility tests (the in-memory encryption stays).

- Opening an encrypted file larger than 500 MB (setting `encrypted_warn_mb`) asks first: "Encrypted files are loaded into memory - this file needs about N MB of free memory", Open / Cancel. Where the system reports free memory (Windows, Linux) a file that clearly does not fit is refused with the numbers. Plain SQLite files are no longer read completely just to check their header.
- A file shorter than its decrypted header says (page count at offset 28) is reported as "The file looks incomplete or damaged"; a damaged page is named instead of being reported as a wrong password.
- Tests: a golden SQLCipher-4 file in tests/data (written by this program; a file made by DB Browser for SQLite can be added next to it and is then tested too), open - read - save back - read with the independent reader and its HMAC checks, wrong password, one damaged page, cut-off file, and the size checks.

## 1.3.0

Internal restructuring and tests against real servers. The program looks and behaves as before.

- `src/main.rs` (4,678 lines) is split into modules under `src/app/` (state, connections, dialogs, designer, SQL editor, grid, menus, tools, compare, diagram, demo); the program is now a library (`database4_core`) with a small launcher, so integration tests can use it.
- New CI job "servers": MySQL 8.4, MariaDB 11, PostgreSQL 16 and SQL Server 2022 as service containers, running `tests/servers.rs` (connect and wrong-password errors, 5,000-row table, whole-table filter / search / 3-column sort, keyset paging both ways, count and profile, export to CSV / JSON / XLSX and cancel, edit by primary key, transactions and cancel, production guard, GO / `$$` / DELIMITER scripts). Tests are behind the `server-tests` feature and skip when the connection variables are missing. A Windows job runs the Access / ODBC checks that a runner can do.
- Not in this release: the SQLCipher engine for encrypted SQLite (page-level saving, large encrypted files). Encrypted files are still opened into memory as in 1.2.x; see Developer notes for what the build needs.

## 1.2.1

Small fix release: the production guard now covers every place that can change a database.

- Table designer (add / rename / drop column, create / drop index): blocked with the unlock hint on an always-read-only Production connection; on any Production connection the column or table name must be typed instead of the yes / no. Development and Test keep the yes / no.
- Copy table: the guard of the TARGET connection decides: blocked when it is always-read-only and not unlocked; Replace (DROP TABLE) needs the target table name typed; Add rows shows the target in red.
- Tools on Production: Restore, Compact, Update statistics and Rebuild indexes are blocked when locked; otherwise the database name is typed for Restore and a confirm is asked for the others. Unlock state is now kept per connection for the session.
- The same rules are ready for table actions in the explorer (drop, rename, empty); the table list has no such actions yet.
- Removed the unused code the compiler reported (no warnings), a clippy false positive is silenced in the SQL formatter, and the guard help picture is smaller (about 100 KB).

## 1.2.0

Sessions and transactions for every engine, production guard, run selection, messages and multiple results.

- Each query tab keeps its own connection (Access, SQL Server, MySQL / MariaDB, PostgreSQL); table browsing and grid edits use separate connections, so browsing never runs inside a tab's transaction. SQLite tabs use the open database as before. Closing the tab, Disconnect or closing the app closes the session.
- Per-tab Auto-commit switch with Commit and Rollback buttons, an amber "Transaction open - N statements - M min" badge, and a reminder after 10 minutes. BEGIN / START TRANSACTION / COMMIT / ROLLBACK typed by hand are tracked on every engine (Access maps them to ODBC auto-commit).
- Leaving with a transaction open (changing connection, closing the tab, Disconnect, closing the app) asks Commit / Roll back / Cancel on every engine.
- Reconnects only when no transaction is open; a lost connection during a transaction says the server rolled it back. SQL Server closes the session on Cancel and says so; PostgreSQL / MySQL keep it (PostgreSQL offers Rollback).
- Production guard: connection Environment (Development / Test / Production), red PRODUCTION label, optional Always read-only (unlock by typing the database name), Review before saving always on. Dangerous-statement check on every engine (UPDATE / DELETE without WHERE, DROP, TRUNCATE, ALTER ... DROP) with typed confirmation on Production and a "This will change N rows" count for UPDATE / DELETE with WHERE.
- Run runs the selection (or everything); Ctrl+Enter runs the statement under the cursor. New statement splitter (strings, quoted names, comments, $$ bodies, GO, DELIMITER, procedure bodies).
- Messages area with line, time, rows and errors per statement; several result sets as Result 1, Result 2 ...; Stop at first error (default) moves the cursor to the failing line.

## 1.1.0

Whole-table filter, sort, search, profile and export; stable keyset paging; streaming.

- Filters, the Search rows box and header sorting now run in the database over the whole table (not just the loaded page). Filter syntax: text, `=value`, `>value`, `<value`, `>=`, `<=`, `<>value`, `is empty`, `not empty`, `a*b`; numbers and dates compare as numbers and dates. Shift+click on a header sorts by up to 3 columns; NULLs sort last on every engine.
- All typed values are sent as bound parameters (new query builder, one dialect table for SQLite, SQL Server, Access, MySQL and PostgreSQL).
- Keyset paging for tables with a primary key or SQLite rowid: stable and fast on deep pages. Page box to jump; OFFSET paging with a notice for tables without a key.
- Row count in the status bar (estimate first on big server tables, exact count in the background with Cancel).
- Column profile over the whole filtered table (counts, distinct, min, max, top 5 values, average).
- Export every matching row (or re-run a SQL query) to Excel, CSV or JSON, streamed in batches to a temporary file with progress and Cancel; Excel starts a new sheet every 1,048,575 rows; CSV has an optional byte-order mark and a chosen separator.
- PostgreSQL custom SELECTs read through a server-side cursor and stop at the display cap; SQL Server stops reading at the cap.
- Access tables open again: the 30-second driver timeout the Access driver rejects was removed, and a missing primary-key report no longer blocks browsing.
- Faster builds: lighter build settings and fewer build-time features.
- Bulk edit, delete selected, duplicate and Find & replace stay page-only and now say so.

## 1.0.0

First public release.

**Databases**
- SQLite, including password-protected (SQLCipher 4 format) files: open, create, set / change / remove the password.
- Microsoft Access (.mdb / .accdb) through the installed Access ODBC driver, read and write.
- SQL Server with a built-in driver (no ODBC driver needed): Windows login or user / password.
- MySQL / MariaDB and PostgreSQL with built-in drivers, optional TLS.
- CSV and Excel files opened as tables (queried with SQL).

**Working with data**
- Tabs, connection list grouped by type, recent databases, last session restored, colour tag per connection.
- Sort and filter from column headers, search, find and replace, column profile (empty, distinct, min, max, most common).
- Edit cells, add / delete / duplicate rows, set one column for many rows, review-before-saving (apply or discard all), undo.
- Row detail form, import from CSV / Excel, export to Excel, CSV and JSON.
- Table designer (columns, indexes), schema diagram, compare two databases, copy a table between databases.
- Backup and restore, database health tools (integrity, links, compact, statistics, size report).

**SQL editor**
- Colour-coded SQL, format query, auto-complete list (tables, fields, SQL words), history and snippets, explain plan view.

**Platforms**
- Windows 32-bit and 64-bit, Linux (x86-64) and macOS (Apple silicon and Intel), built automatically by GitHub Actions. Access files and the Windows login for SQL Server are Windows-only.

**Application**
- Customisable toolbar, command palette (Ctrl+K), built-in help with screenshots, light and dark themes, adjustable text size.
- Small single-file program (about 11 MB), nothing to install.
