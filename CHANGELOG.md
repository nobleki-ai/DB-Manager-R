# Changelog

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
