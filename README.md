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

- Passwords for SQL Server, MySQL, PostgreSQL and Access are **never saved**. The list of recent databases stores only names, paths, servers and user names.
- Tables open **read-only**; switch to **Edit** to change data. Changes can be undone with Ctrl+Z, or collected and reviewed first with *Review before saving*.
- Encrypted SQLite databases stay **in memory**, with memory-only temporary storage; this build does not create decrypted working files. Keys are cleared on drop. Committed changes are authenticated, encrypted and saved through an atomic replacement. Unchanged reads do not rewrite the file.
- If an encrypted save fails, further changes are blocked: **Retry saving** or **Save encrypted recovery copy** before closing. A changed-on-disk fingerprint blocks detected external overwrites; this is not a cross-process locking protocol, so use only one writer per encrypted file.
- MySQL and PostgreSQL use verified TLS by default. SQL Server requests encryption and verifies certificates by default. SQL Server's explicitly unsafe certificate bypass and disabling MySQL/PostgreSQL TLS are opt-in compatibility choices, not recommended settings.

## Safeguards in this build

- **Safe row changes:** server and Access grid edits/deletes require a primary key; tables without one remain queryable. SQLite cell updates and single-row deletes roll back unless exactly one row matches. Failed undo entries are retained.
- **Review before saving:** Apply stops at the first failed edit and keeps that edit and all unattempted edits. Earlier successful edits are not rolled back. If an edit reached the encrypted in-memory database but disk saving failed, it is not replayed; retry the save before continuing.
- **Unsaved work:** finish the active cell and apply/discard pending edits before changing tabs or connections. Open SQLite transactions require COMMIT/ROLLBACK before navigating away. Closing warns about pending work, running queries, transactions and failed saves.
- **Background queries:** Run and table browsing keep the window responsive. SQLite supports interruption; PostgreSQL/MySQL send cancellation requests; SQL Server closes its query connection on cancellation or after a 60-second timeout. Cancellation is not rollback: check the server before retrying writes. Access has a requested 30-second driver timeout, but no immediate cancellation button.
- **Paging:** table browsing loads 500 rows per page. Page position is kept per tab; later server/Access pages require a primary key for stable ordering. Search, sorting, filters, profile, bulk edits and export affect the loaded page only. Concurrent inserts/deletes can still shift offset-based pages; use a filtered SQL query for a consistent workflow. Access browsing is capped at 200,000 rows.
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

- SQL Server: named instances written as `host\instance` are not supported; use `host,port`.
- Access: Windows only; renaming columns, listing indexes and the explain plan are not available (the Access SQL dialect has no equivalent).
- Encrypted SQLite follows the SQLCipher 4 format (AES-256-CBC, HMAC-SHA512, PBKDF2 256000 rounds). Compatibility with every tool has not been exhaustively tested; keep a backup before encrypting an important file.
- CSV / Excel tables live in memory: use Export or Copy table to keep changes.
- Custom SQL results displayed in the grid are capped at 200,000 rows; table browsing uses 500-row pages. PostgreSQL custom queries currently buffer their server response before applying the display cap: use SQL LIMIT for large results.
- Transaction navigation warnings currently track SQLite only. Always COMMIT/ROLLBACK server transactions yourself. Access and SQL Server use a fresh connection per Run, so multi-step transactions must be submitted as one SQL script.
- Encryption is limited to 4096-byte pages with 80 reserved bytes; incompatible conversions fail without overwriting the original. Historical plaintext temporary files/backups from older builds are not automatically searched for or removed.
- In-memory plaintext and passwords can still be exposed through OS swap, crash dumps, clipboard/export or a compromised account; comprehensive memory handling and live server/driver security tests remain release gates. Some connection, schema, bulk-edit and maintenance operations still run synchronously.

## Size

About 11 MB. Rough breakdown (release build): window and drawing library 3 MB, text encodings used by Excel / SQL Server 1.5 MB, built-in help screenshots 1.2 MB, SQLite engine 0.5 MB, Excel reading and writing 1 MB, database drivers 0.5 MB, program code 0.7 MB, the rest is Rust runtime and fonts. See `THIRD_PARTY_LICENSES.md` for the libraries used.

## License

MIT, see `LICENSE`. Third-party components are listed in `THIRD_PARTY_LICENSES.md`.
