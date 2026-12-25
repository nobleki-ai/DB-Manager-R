use crate::cipher::{self, Keys};
#[cfg(windows)]
use odbc_api::{ConnectionOptions, Environment};
use rusqlite::Connection;
use std::path::{Path, PathBuf};

pub const MAX_ROWS: usize = 200_000;
pub const PAGE_ROWS: usize = 500;

#[derive(Default, Clone, Debug)]
pub struct QueryResult {
    pub cols: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub message: String,
    /// per column (ODBC only): 0 text, 1 exact number, 2 other (float, date, long text...)
    pub kinds: Vec<u8>,
}

fn q(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

pub(crate) fn lit(v: &str, kind: u8, eng: u8) -> Result<String, String> {
    if v == "NULL" || (kind == 1 && v.trim().is_empty()) {
        return Ok("NULL".into());
    }
    if kind == 1 {
        v.trim().parse::<f64>().map_err(|_| format!("'{v}' is not a number"))?;
        return Ok(v.trim().to_string());
    }
    if eng == 3 {
        return Ok(format!("'{}'", v.replace('\\', "\\\\").replace('\'', "''")));
    }
    Ok(q(v))
}

/// Quote a table or column name for the kind of database (0 SQLite, 1 SQL Server, 2 Access, 3 MySQL, 4 PostgreSQL).
pub fn qi(eng: u8, n: &str) -> String {
    match eng {
        0 | 4 => format!("\"{}\"", n.replace('"', "\"\"")),
        3 => format!("`{}`", n.replace('`', "``")),
        _ => format!("[{}]", n.replace(']', "]]")),
    }
}

#[derive(Clone)]
pub struct NetInfo {
    pub kind: u8, // 3 MySQL / MariaDB, 4 PostgreSQL
    pub host: String,
    pub port: u16,
    pub db: String,
    pub user: String,
    pub pw: String,
    pub tls: bool,
}

pub enum Kind {
    Sqlite {
        conn: Connection,
        path: PathBuf,
        enc: Option<Keys>,
    },
    Odbc {
        cs: String,
        sqlserver: bool,
    },
    Mysql {
        conn: std::cell::RefCell<mysql::Conn>,
    },
    Pg {
        client: std::cell::RefCell<postgres::Client>,
    },
}

pub struct Session {
    pub kind: Kind,
    pub label: String,
    /// network connection details (MySQL / PostgreSQL), kept to reconnect
    pub net: Option<NetInfo>,
    /// CSV / Excel files this session was built from (it lives in memory)
    pub files: Vec<PathBuf>,
    pub backup_before_write: bool,
    pub backup_created: bool,
    pub save_error: Option<String>,
    pub saved_state: Option<crate::db_safety::SavedState>,
}

pub fn access_connection_string(path: &str, password: &str) -> String {
    let mut cs = format!("Driver={{Microsoft Access Driver (*.mdb, *.accdb)}};Dbq={};ReadOnly=0;", path);
    if !password.is_empty() {
        cs += &format!("PWD={};", password);
    }
    cs
}


fn prepare_for_cipher(conn: &Connection) -> Result<(), String> {
    // Set page size first: that pragma resets SQLite's requested reserve size.
    conn.execute_batch("PRAGMA page_size=4096;").map_err(|e| e.to_string())?;
    unsafe {
        let mut n: i32 = 80;
        let rc = rusqlite::ffi::sqlite3_file_control(
            conn.handle(),
            c"main".as_ptr(),
            38, // SQLITE_FCNTL_RESERVE_BYTES
            &mut n as *mut i32 as *mut std::ffi::c_void,
        );
        if rc != rusqlite::ffi::SQLITE_OK {
            return Err(format!("Could not reserve encryption page space (SQLite {rc})."));
        }
    }
    conn.execute_batch("VACUUM;").map_err(|e| e.to_string())
}

impl Session {
    pub fn open_sqlite(path: &Path, password: Option<&str>) -> Result<Session, String> {
        Self::open_sqlite_opts(path, password, false)
    }

    /// `confirmed`: the person already agreed to open a large encrypted file into memory.
    pub fn open_sqlite_opts(path: &Path, password: Option<&str>, confirmed: bool) -> Result<Session, String> {
        use std::io::Read;
        let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let mut head = [0u8; 16];
        let got = std::fs::File::open(path).map_err(|e| e.to_string())?.read(&mut head).map_err(|e| e.to_string())?;
        let file_len = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
        if got == 0 || cipher::is_plain_sqlite(&head[..got]) {
            let conn = Connection::open(path).map_err(|e| e.to_string())?;
            return Ok(Session {
                kind: Kind::Sqlite { conn, path: path.into(), enc: None },
                label: format!("SQLite - {name}"), net: None, files: vec![], backup_before_write: false, backup_created: false, save_error: None, saved_state: None,
            });
        }
        let pw = password.ok_or_else(|| "ENCRYPTED".to_string())?;
        cipher::check_size(file_len, crate::settings_get("encrypted_warn_mb").and_then(|v| v.parse().ok()).unwrap_or(500), confirmed)?;
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        let (plain, keys) = cipher::decrypt(&data, pw)?;
        let mut conn = crate::db_safety::memory_database(&plain)?;
        let saved_state = Some(crate::db_safety::SavedState::new(&conn.serialize(rusqlite::MAIN_DB).map_err(|e| e.to_string())?, &data));
        Ok(Session {
            kind: Kind::Sqlite { conn, path: path.into(), enc: Some(keys) },
            label: format!("SQLite (encrypted) - {name}"), net: None, files: vec![], backup_before_write: false, backup_created: false, save_error: None, saved_state,
        })
    }

    pub fn new_sqlite(path: &Path, password: Option<&str>) -> Result<Session, String> {
        let created = std::fs::OpenOptions::new().write(true).create_new(true).open(path)
            .map_err(|e| format!("Cannot create database (existing files are never overwritten): {e}"))?;
        drop(created);
        let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        match password {
            None => {
                let conn = Connection::open(path).map_err(|e| e.to_string())?;
                conn.execute_batch("PRAGMA user_version=0;").map_err(|e| e.to_string())?;
                Ok(Session {
                    kind: Kind::Sqlite { conn, path: path.into(), enc: None },
                    label: format!("SQLite - {name}"), net: None, files: vec![], backup_before_write: false, backup_created: false, save_error: None, saved_state: None,
                })
            }
            Some(pw) => {
                let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
                prepare_for_cipher(&conn)?;
                let mut conn = conn;
                crate::db_safety::protect_memory(&mut conn)?;
                let mut s = Session {
                    kind: Kind::Sqlite { conn, path: path.into(), enc: Some(cipher::new_keys(pw)?) },
                    label: format!("SQLite (encrypted) - {name}"), net: None, files: vec![], backup_before_write: false, backup_created: false, save_error: None, saved_state: None,
                };
                s.persist()?;
                Ok(s)
            }
        }
    }

    pub fn open_odbc(cs: String, sqlserver: bool, label: String) -> Result<Session, String> {
        let s = Session { kind: Kind::Odbc { cs, sqlserver }, label, net: None, files: vec![], backup_before_write: false, backup_created: false, save_error: None, saved_state: None };
        s.list_tables()?;
        Ok(s)
    }

    /// 0 = SQLite, 1 = SQL Server, 2 = Access, 3 = MySQL / MariaDB, 4 = PostgreSQL
    pub fn engine(&self) -> u8 {
        match &self.kind {
            Kind::Sqlite { .. } => 0,
            Kind::Odbc { sqlserver: true, .. } => 1,
            Kind::Odbc { .. } => 2,
            Kind::Mysql { .. } => 3,
            Kind::Pg { .. } => 4,
        }
    }

    /// Columns (name, description) and indexes (name, unique, can be dropped, columns) of a table.
    pub fn schema(&mut self, t: &str) -> Result<(Vec<(String, String)>, Vec<(String, bool, bool, String)>), String> {
        let tq = t.replace('\'', "''");
        let mut cols = vec![];
        let mut idx = vec![];
        let flag = |v: &str| v == "1" || v.eq_ignore_ascii_case("true");
        match self.engine() {
            0 => {
                let r = self.run(&format!("PRAGMA table_info(\"{}\")", t.replace('"', "\"\"")))?;
                for row in &r.rows {
                    let mut d = row[2].clone();
                    if row[5] != "0" { d += " PRIMARY KEY"; }
                    if row[3] == "1" { d += " NOT NULL"; }
                    cols.push((row[1].clone(), d));
                }
                let r = self.run(&format!("PRAGMA index_list(\"{}\")", t.replace('"', "\"\"")))?;
                for row in &r.rows {
                    let name = row[1].clone();
                    let info = self.run(&format!("PRAGMA index_info(\"{}\")", name.replace('"', "\"\"")))?;
                    let cs = info.rows.iter().map(|x| x[2].clone()).collect::<Vec<_>>().join(", ");
                    idx.push((name, row[2] == "1", row.get(3).map(|o| o == "c").unwrap_or(true), cs));
                }
            }
            1 => {
                let r = self.run(&format!("SELECT COLUMN_NAME, DATA_TYPE, IS_NULLABLE FROM INFORMATION_SCHEMA.COLUMNS WHERE TABLE_NAME='{tq}' ORDER BY ORDINAL_POSITION"))?;
                for row in &r.rows {
                    cols.push((row[0].clone(), format!("{}{}", row[1], if row[2] == "NO" { " NOT NULL" } else { "" })));
                }
                let r = self.run(&format!("SELECT i.name, i.is_unique, i.is_primary_key, i.object_id, i.index_id FROM sys.indexes i WHERE i.object_id = OBJECT_ID('[{tq}]') AND i.name IS NOT NULL"))?;
                for row in &r.rows {
                    let c = self.run(&format!("SELECT c.name FROM sys.index_columns ic JOIN sys.columns c ON c.object_id = ic.object_id AND c.column_id = ic.column_id WHERE ic.object_id = {} AND ic.index_id = {} ORDER BY ic.key_ordinal", row[3], row[4]))?;
                    let cs = c.rows.iter().map(|x| x[0].clone()).collect::<Vec<_>>().join(", ");
                    idx.push((row[0].clone(), flag(&row[1]), !flag(&row[2]), cs));
                }
            }
            3 => {
                let r = self.run(&format!("SELECT COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_KEY FROM INFORMATION_SCHEMA.COLUMNS WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = '{tq}' ORDER BY ORDINAL_POSITION"))?;
                for row in &r.rows {
                    let mut d = row[1].clone();
                    if row[3] == "PRI" { d += " PRIMARY KEY"; }
                    if row[2] == "NO" { d += " NOT NULL"; }
                    cols.push((row[0].clone(), d));
                }
                let r = self.run(&format!("SELECT INDEX_NAME, MIN(NON_UNIQUE), GROUP_CONCAT(COLUMN_NAME ORDER BY SEQ_IN_INDEX SEPARATOR ', ') FROM INFORMATION_SCHEMA.STATISTICS WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = '{tq}' GROUP BY INDEX_NAME"))?;
                for row in &r.rows {
                    idx.push((row[0].clone(), row[1] == "0", row[0] != "PRIMARY", row[2].clone()));
                }
            }
            4 => {
                let r = self.run(&format!("SELECT c.column_name, c.data_type, c.is_nullable, (SELECT COUNT(*) FROM information_schema.key_column_usage k JOIN information_schema.table_constraints tc ON tc.constraint_name = k.constraint_name AND tc.table_schema = k.table_schema WHERE k.table_name = c.table_name AND k.column_name = c.column_name AND k.table_schema = c.table_schema AND tc.constraint_type = 'PRIMARY KEY') FROM information_schema.columns c WHERE c.table_schema = 'public' AND c.table_name = '{tq}' ORDER BY c.ordinal_position"))?;
                for row in &r.rows {
                    let mut d = row[1].clone();
                    if row[3] != "0" { d += " PRIMARY KEY"; }
                    if row[2] == "NO" { d += " NOT NULL"; }
                    cols.push((row[0].clone(), d));
                }
                let r = self.run(&format!("SELECT indexname, indexdef FROM pg_indexes WHERE schemaname = 'public' AND tablename = '{tq}'"))?;
                for row in &r.rows {
                    let def = &row[1];
                    let cs = def.rsplit_once('(').map(|x| x.1.trim_end_matches(')').to_string()).unwrap_or_default();
                    idx.push((row[0].clone(), def.contains("UNIQUE"), !row[0].ends_with("_pkey"), cs));
                }
            }
            _ => {
                if let Kind::Odbc { cs, .. } = &self.kind {
                    cols = access_describe(cs, t)?;
                }
            }
        }
        Ok((cols, idx))
    }

    pub fn is_sqlite(&self) -> bool {
        matches!(self.kind, Kind::Sqlite { .. })
    }

    pub fn is_encrypted(&self) -> bool {
        matches!(&self.kind, Kind::Sqlite { enc: Some(_), .. })
    }

    /// Persist only committed state; uncommitted transactions remain in memory.
    pub fn persist(&mut self) -> Result<(), String> {
        let result = (|| {
            if let Kind::Sqlite { conn, path, enc: Some(keys) } = &mut self.kind {
                if conn.is_autocommit() {
                    let plain = conn.serialize(rusqlite::MAIN_DB).map_err(|e| e.to_string())?;
                    if let Some(state) = &self.saved_state {
                        use sha2::Digest;
                        if self.save_error.is_none() && state.plain_hash == <[u8; 32]>::from(sha2::Sha256::digest(&*plain)) { return Ok(()); }
                        state.check_file(path)?;
                    }
                    let bytes = cipher::encrypt(&plain, keys)?;
                    crate::db_safety::atomic_write(path, &bytes)?;
                    self.saved_state = Some(crate::db_safety::SavedState::new(&plain, &bytes));
                }
            }
            Ok(())
        })();
        self.save_error = result.as_ref().err().cloned();
        result
    }

    pub fn set_password(&mut self, pw: Option<&str>) -> Result<(), String> {
        self.ensure_backup()?;
        let Kind::Sqlite { conn, path, enc } = &mut self.kind else {
            return Err("Encryption applies to SQLite files only.".into());
        };
        if !conn.is_autocommit() {
            return Err("Commit or roll back the open transaction before changing encryption.".into());
        }
        if let Some(state) = &self.saved_state { state.check_file(path)?; }
        if let Some(password) = pw {
            let keys = cipher::new_keys(password)?;
            let mut candidate = if enc.is_some() {
                let plain = conn.serialize(rusqlite::MAIN_DB).map_err(|e| e.to_string())?;
                crate::db_safety::memory_database(&plain)?
            } else {
                let mut candidate = Connection::open_in_memory().map_err(|e| e.to_string())?;
                rusqlite::backup::Backup::new(conn, &mut candidate).map_err(|e| e.to_string())?
                    .run_to_completion(100, std::time::Duration::from_millis(5), None).map_err(|e| e.to_string())?;
                prepare_for_cipher(&candidate)?;
                candidate
            };
            let plain = candidate.serialize(rusqlite::MAIN_DB).map_err(|e| e.to_string())?;
            let bytes = cipher::encrypt(&plain, &keys)?;
            let saved_state = crate::db_safety::SavedState::new(&plain, &bytes);
            drop(plain);
            if enc.is_none() { crate::db_safety::protect_memory(&mut candidate)?; }
            if enc.is_none() {
                let busy: i32 = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0)).map_err(|e| e.to_string())?;
                if busy != 0 { return Err("The database is busy in another connection. Close it before changing encryption.".into()); }
            }
            // Windows cannot replace an open SQLite file: close its handle only after the in-memory copy is ready.
            *conn = candidate;
            *enc = Some(keys);
            self.label = self.label.replace("SQLite -", "SQLite (encrypted) -");
            if let Err(error) = crate::db_safety::atomic_write(path, &bytes) {
                self.save_error = Some(error.clone());
                return Err(error);
            }
            self.saved_state = Some(saved_state);
        } else if enc.is_some() {
            let plain = conn.serialize(rusqlite::MAIN_DB).map_err(|e| e.to_string())?;
            crate::db_safety::atomic_write(path, &plain)?;
            drop(plain);
            let candidate = Connection::open(&*path).map_err(|e| e.to_string())?;
            *conn = candidate;
            *enc = None;
            self.saved_state = None;
            self.label = self.label.replace("(encrypted) ", "");
        }
        Ok(())
    }

    pub fn list_tables(&self) -> Result<Vec<String>, String> {
        match &self.kind {
            Kind::Sqlite { conn, .. } => {
                let mut st = conn
                    .prepare("SELECT name FROM sqlite_master WHERE type IN ('table','view') AND name NOT LIKE 'sqlite_%' ORDER BY name")
                    .map_err(|e| e.to_string())?;
                let r = st.query_map([], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
                Ok(r.filter_map(|x| x.ok()).collect())
            }
            Kind::Mysql { conn } => {
                let r = crate::net::mysql_run(conn, "SELECT TABLE_NAME FROM INFORMATION_SCHEMA.TABLES WHERE TABLE_SCHEMA = DATABASE() ORDER BY TABLE_NAME")?;
                Ok(r.rows.into_iter().filter_map(|mut x| if x.is_empty() { None } else { Some(x.remove(0)) }).collect())
            }
            Kind::Pg { client } => {
                let r = crate::net::pg_run(client, "SELECT table_name FROM information_schema.tables WHERE table_schema = 'public' ORDER BY table_name")?;
                Ok(r.rows.into_iter().filter_map(|mut x| if x.is_empty() { None } else { Some(x.remove(0)) }).collect())
            }
            Kind::Odbc { cs, sqlserver: true } => crate::tds::list_tables(cs),
            Kind::Odbc { cs, .. } => access_list_tables(cs),
        }
    }

    pub fn browse_page_sql(&mut self, table: &str, offset: usize) -> Result<String, String> {
        let eng = self.engine();
        // Key lookup only gives a stable order; if the driver cannot report keys (common with Access), browse unordered.
        let keys = if eng == 0 { vec!["rowid".into()] } else { self.primary_keys(table).unwrap_or_default() };
        if keys.is_empty() && offset > 0 { return Err("Paging requires a primary key for stable row ordering. Add a key or use an explicit SQL query.".into()); }
        if eng == 2 && offset + PAGE_ROWS + 1 > MAX_ROWS { return Err("Access browsing is limited to 200,000 rows. Use a filtered SQL query for later rows.".into()); }
        let order = if keys.is_empty() { String::new() } else { format!(" ORDER BY {}", keys.iter().map(|k| qi(eng, k)).collect::<Vec<_>>().join(", ")) };
        let table = qi(eng, table);
        let limit = PAGE_ROWS + 1;
        Ok(match eng {
            0 => format!("SELECT rowid AS _rowid_, * FROM {table}{order} LIMIT {limit} OFFSET {offset}"),
            1 if !keys.is_empty() => format!("SELECT * FROM {table}{order} OFFSET {offset} ROWS FETCH NEXT {limit} ROWS ONLY"),
            1 | 2 => format!("SELECT TOP {} * FROM {table}{order}", offset + limit),
            _ => format!("SELECT * FROM {table}{order} LIMIT {limit} OFFSET {offset}"),
        })
    }

    pub fn browse_sql(&self, table: &str) -> String {
        match &self.kind {
            Kind::Sqlite { .. } => format!("SELECT rowid AS _rowid_, * FROM \"{}\" LIMIT {}", table.replace('"', "\"\""), MAX_ROWS),
            Kind::Odbc { sqlserver: true, .. } => format!("SELECT TOP {} * FROM [{}]", MAX_ROWS, table),
            Kind::Odbc { .. } => format!("SELECT TOP {} * FROM [{}]", MAX_ROWS, table),
            Kind::Mysql { .. } => format!("SELECT * FROM {} LIMIT {}", qi(3, table), MAX_ROWS),
            Kind::Pg { .. } => format!("SELECT * FROM {} LIMIT {}", qi(4, table), MAX_ROWS),
        }
    }

    pub fn run(&mut self, sql: &str) -> Result<QueryResult, String> {
        self.ensure_backup()?;
        let res = match &self.kind {
            Kind::Sqlite { conn, .. } => run_sqlite(conn, sql),
            Kind::Mysql { conn } => crate::net::mysql_run(conn, sql),
            Kind::Pg { client } => crate::net::pg_run(client, sql),
            Kind::Odbc { cs, sqlserver: true } => crate::tds::run(cs, sql),
            Kind::Odbc { cs, .. } => access_run(cs, sql),
        };
        self.persist()?;
        res
    }

    /// Access / SQL Server: change one cell, finding the row by its current values.
    pub fn odbc_update(&mut self, t: &str, cols: &[String], kinds: &[u8], row: &[String], c: usize, val: &str) -> Result<(), String> {
        let eng = self.engine();
        let w = self.row_predicate(t, cols, kinds, row)?;
        let sql = format!("UPDATE {} SET {} = {} WHERE {w}", qi(eng, t), qi(eng, &cols[c]), lit(val, kinds.get(c).copied().unwrap_or(0), eng)?);
        self.run(&sql).map(|_| ())
    }

    pub fn odbc_delete(&mut self, t: &str, cols: &[String], kinds: &[u8], row: &[String]) -> Result<(), String> {
        let eng = self.engine();
        let w = self.row_predicate(t, cols, kinds, row)?;
        self.run(&format!("DELETE FROM {} WHERE {w}", qi(eng, t))).map(|_| ())
    }

    /// Access / SQL Server: insert a row from typed values (blank = leave out).
    pub fn odbc_insert(&mut self, t: &str, cols: &[String], kinds: &[u8], vals: &[String]) -> Result<(), String> {
        let mut names = vec![];
        let mut values = vec![];
        for (i, v) in vals.iter().enumerate() {
            if v.is_empty() {
                continue;
            }
            names.push(qi(self.engine(), &cols[i]));
            values.push(lit(v, kinds.get(i).copied().unwrap_or(0), self.engine())?);
        }
        if names.is_empty() {
            return Err("Type a value in at least one column.".into());
        }
        self.run(&format!("INSERT INTO {} ({}) VALUES ({})", qi(self.engine(), t), names.join(", "), values.join(", "))).map(|_| ())
    }

    /// Insert a row into either kind of database from typed values (blank = leave out).
    pub fn insert_values(&mut self, t: &str, cols: &[String], kinds: &[u8], vals: &[String]) -> Result<(), String> {
        if !self.is_sqlite() {
            return self.odbc_insert(t, cols, kinds, vals);
        }
        let mut names = vec![];
        let mut values = vec![];
        for (i, v) in vals.iter().enumerate() {
            if v.is_empty() {
                continue;
            }
            names.push(format!("\"{}\"", cols[i].replace('"', "\"\"")));
            values.push(q(v));
        }
        if names.is_empty() {
            return Err("Nothing to insert.".into());
        }
        let sql = format!("INSERT INTO \"{}\" ({}) VALUES ({})", t.replace('"', "\"\""), names.join(", "), values.join(", "));
        self.run(&sql).map(|_| ())
    }

    pub fn add_row(&mut self, t: &str, first_col: &str) -> Result<(), String> {
        let sql = match &self.kind {
            Kind::Sqlite { .. } => format!("INSERT INTO \"{}\" DEFAULT VALUES", t.replace('"', "\"\"")),
            Kind::Odbc { .. } => format!("INSERT INTO [{t}] ([{first_col}]) VALUES (NULL)"),
            Kind::Mysql { .. } => format!("INSERT INTO {} () VALUES ()", qi(3, t)),
            Kind::Pg { .. } => format!("INSERT INTO {} DEFAULT VALUES", qi(4, t)),
        };
        self.run(&sql).map(|_| ())
    }

    pub fn delete_sqlite_row(&mut self, table: &str, rowid: &str) -> Result<(), String> {
        self.ensure_backup()?;
        let id = rowid.parse::<i64>().map_err(|_| "Invalid row identity; refresh the table.".to_string())?;
        let Kind::Sqlite { conn, .. } = &self.kind else { return Err("This operation requires SQLite.".into()); };
        crate::db_safety::exact_change(conn, &format!("DELETE FROM {} WHERE rowid=?1", qi(0, table)), [id])?;
        self.persist()
    }

    /// Update one cell of an SQLite table by rowid.
    pub fn update_cell(&mut self, table: &str, col: &str, rowid: &str, val: &str) -> Result<(), String> {
        self.ensure_backup()?;
        let rowid = rowid.parse::<i64>().map_err(|_| "Invalid row identity; refresh the table.".to_string())?;
        if let Kind::Sqlite { conn, .. } = &self.kind {
            let sql = format!("UPDATE \"{}\" SET \"{}\" = ?1 WHERE rowid = ?2", table.replace('"', "\"\""), col.replace('"', "\"\""));
            let v: rusqlite::types::Value = if val == "NULL" {
                rusqlite::types::Value::Null
            } else if let Ok(i) = val.parse::<i64>() {
                rusqlite::types::Value::Integer(i)
            } else if let Ok(f) = val.parse::<f64>() {
                rusqlite::types::Value::Real(f)
            } else {
                rusqlite::types::Value::Text(val.to_string())
            };
            crate::db_safety::exact_change(conn, &sql, rusqlite::params![v, rowid])?;
            self.persist()
        } else {
            Err("Cell editing is available for SQLite; use SQL statements for this connection.".into())
        }
    }
}

fn run_sqlite(conn: &Connection, sql: &str) -> Result<QueryResult, String> {
    use rusqlite::fallible_iterator::FallibleIterator;
    let mut batch = rusqlite::Batch::new(conn, sql);
    let mut result = QueryResult::default();
    let mut statements = 0;
    while let Some(mut st) = batch.next().map_err(|e| e.to_string())? {
        statements += 1;
        let n = st.column_count();
        if n == 0 {
            st.execute([]).map_err(|e| e.to_string())?;
            continue;
        }
        let readonly = st.readonly();
        let cols = st.column_names().into_iter().map(str::to_string).collect();
        let mut rows = Vec::new();
        let mut truncated = false;
        let mut q = st.query([]).map_err(|e| e.to_string())?;
        while let Some(r) = q.next().map_err(|e| e.to_string())? {
            if rows.len() >= MAX_ROWS {
                truncated = true;
                // RETURNING must finish stepping so the whole write completes.
                if readonly { break; }
                continue;
            }
            let mut row = Vec::with_capacity(n);
            for i in 0..n {
                use rusqlite::types::ValueRef::*;
                row.push(match r.get_ref(i).map_err(|e| e.to_string())? {
                    Null => "NULL".to_string(),
                    Integer(v) => v.to_string(),
                    Real(v) => v.to_string(),
                    Text(t) => String::from_utf8_lossy(t).to_string(),
                    Blob(b) => format!("<blob {} bytes>", b.len()),
                });
            }
            rows.push(row);
        }
        let message = format!("{} row(s).{}", rows.len(), if truncated { " Display limit reached; use a filtered query for remaining rows." } else { "" });
        result = QueryResult { cols, rows, message, kinds: vec![] };
    }
    if result.cols.is_empty() { result.message = format!("{statements} statement(s) executed. {} row(s) changed by the last write.", conn.changes()); }
    else if statements > 1 { result.message.push_str(&format!(" {statements} statements executed; last result set shown.")); }
    Ok(result)
}

#[cfg(windows)]
fn access_list_tables(cs: &str) -> Result<Vec<String>, String> {
    let env = Environment::new().map_err(|e| e.to_string())?;
    let conn = env.connect_with_connection_string(cs, ConnectionOptions::default()).map_err(|e| e.to_string())?;
    let it = conn.tables("", "", "", "TABLE,VIEW").map_err(|e| e.to_string())?;
    let mut v: Vec<String> = Vec::new();
    for row in it {
        let row = row.map_err(|e| e.to_string())?;
        if let Some(n) = row.table.as_str().ok().flatten() {
            v.push(n.to_string());
        }
    }
    v.sort();
    Ok(v)
}

#[cfg(windows)]
fn access_run(cs: &str, sql: &str) -> Result<QueryResult, String> {
    let env = Environment::new().map_err(|e| e.to_string())?;
    let conn = env.connect_with_connection_string(cs, ConnectionOptions::default()).map_err(|e| e.to_string())?;
    match conn.execute(sql, (), None).map_err(|e| e.to_string())? {
        Some(cur) => read_cursor(cur),
        None => Ok(QueryResult { message: "Statement executed.".into(), ..Default::default() }),
    }
}

#[cfg(not(windows))]
fn access_list_tables(_cs: &str) -> Result<Vec<String>, String> {
    Err("Microsoft Access files can only be opened on Windows.".into())
}

#[cfg(not(windows))]
fn access_run(_cs: &str, _sql: &str) -> Result<QueryResult, String> {
    Err("Microsoft Access files can only be opened on Windows.".into())
}

#[cfg(windows)]
pub(crate) fn read_cursor(mut cur: impl odbc_api::Cursor) -> Result<QueryResult, String> {
    use odbc_api::buffers::TextRowSet;
    let cols: Vec<String> = cur.column_names().map_err(|e| e.to_string())?.collect::<Result<_, _>>().map_err(|e| e.to_string())?;
    let kinds: Vec<u8> = (0..cols.len()).map(|i| match cur.col_data_type(i as u16 + 1) { Ok(d) => { let s = format!("{d:?}"); if s.starts_with("Integer")||s.starts_with("SmallInt")||s.starts_with("TinyInt")||s.starts_with("BigInt")||s.starts_with("Bit")||s.starts_with("Numeric")||s.starts_with("Decimal") {1} else if s.starts_with("Char")||s.starts_with("Varchar")||s.starts_with("WChar")||s.starts_with("WVarchar") {0} else {2} } Err(_) => 2 }).collect();
    let buf = TextRowSet::for_cursor(500, &mut cur, Some(4096)).map_err(|e| e.to_string())?;
    let mut rs = cur.bind_buffer(buf).map_err(|e| e.to_string())?;
    let mut rows = Vec::new();
    while let Some(batch) = rs.fetch().map_err(|e| e.to_string())? {
        for r in 0..batch.num_rows() {
            if rows.len() >= MAX_ROWS {
                break;
            }
            rows.push(
                (0..cols.len())
                    .map(|c| batch.at(c, r).map(|b| String::from_utf8_lossy(b).to_string()).unwrap_or_else(|| "NULL".into()))
                    .collect(),
            );
        }
    }
    let message = format!("{} row(s).", rows.len());
    Ok(QueryResult { cols, rows, message, kinds })
}


/// Access: column names with the type names the driver reports (used to pick numeric / date / text handling).
#[cfg(windows)]
fn access_describe(cs: &str, table: &str) -> Result<Vec<(String, String)>, String> {
    use odbc_api::ResultSetMetadata;
    let env = Environment::new().map_err(|e| e.to_string())?;
    let conn = env.connect_with_connection_string(cs, ConnectionOptions::default()).map_err(|e| e.to_string())?;
    let Some(mut cur) = conn.execute(&format!("SELECT TOP 1 * FROM {}", qi(2, table)), (), None).map_err(|e| e.to_string())? else { return Ok(vec![]) };
    let names: Vec<String> = cur.column_names().map_err(|e| e.to_string())?.collect::<Result<_, _>>().map_err(|e| e.to_string())?;
    Ok(names.into_iter().enumerate().map(|(i, n)| { let d = cur.col_data_type(i as u16 + 1).map(|d| format!("{d:?}")).unwrap_or_default(); (n, d) }).collect())
}

#[cfg(not(windows))]
fn access_describe(_cs: &str, _table: &str) -> Result<Vec<(String, String)>, String> {
    Err("Microsoft Access files can only be opened on Windows.".into())
}

/// 12345 -> "12,345"
pub fn group_number(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 { out.push(','); }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}
