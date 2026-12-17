use crate::{cipher, db::{self, Kind, Session}};
use rusqlite::Connection;
use sha2::{Digest, Sha256};

pub struct SavedState {
    pub plain_hash: [u8; 32],
    pub file_hash: [u8; 32],
}

impl SavedState {
    pub fn new(plain: &[u8], file: &[u8]) -> Self {
        Self { plain_hash: Sha256::digest(plain).into(), file_hash: Sha256::digest(file).into() }
    }

    pub fn check_file(&self, path: &Path) -> Result<(), String> {
        let bytes = std::fs::read(path).map_err(|e| format!("Cannot verify the original database: {e}"))?;
        if self.file_hash != <[u8; 32]>::from(Sha256::digest(&bytes)) {
            return Err("The encrypted file was changed outside this connection. The external file was not overwritten. Save a recovery copy and reopen the database to reconcile changes.".into());
        }
        Ok(())
    }
}
use std::{io::Write, path::Path};

pub fn exact_change(conn: &Connection, sql: &str, params: impl rusqlite::Params) -> Result<(), String> {
    conn.execute_batch("SAVEPOINT db4_exact_row").map_err(|e| e.to_string())?;
    match conn.execute(sql, params).map_err(|e| e.to_string()) {
        Ok(1) => conn.execute_batch("RELEASE db4_exact_row").map_err(|e| e.to_string()),
        other => {
            conn.execute_batch("ROLLBACK TO db4_exact_row; RELEASE db4_exact_row").map_err(|e| e.to_string())?;
            Err(match other { Err(e) => e, Ok(n) => format!("Change stopped: expected one row, matched {n}. Refresh the table.") })
        }
    }
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    temp.write_all(bytes).map_err(|e| e.to_string())?;
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    temp.persist(path).map_err(|e| format!("Could not replace the database; original preserved: {}", e.error))?;
    Ok(())
}

fn normalize_snapshot(bytes: &mut [u8]) -> Result<(), String> {
    if bytes.len() < 100 || !cipher::is_plain_sqlite(bytes) { return Err("The database snapshot has an invalid SQLite header.".into()); }
    // Serialized snapshots include WAL pages but must not depend on a separate WAL file.
    bytes[18] = 1;
    bytes[19] = 1;
    Ok(())
}

pub fn memory_database(bytes: &[u8]) -> Result<Connection, String> {
    let mut normalized = zeroize::Zeroizing::new(bytes.to_vec());
    normalize_snapshot(&mut normalized)?;
    let mut conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
    conn.deserialize_read_exact(rusqlite::MAIN_DB, &normalized[..], normalized.len(), false).map_err(|e| e.to_string())?;
    // Serialized WAL headers cannot be reopened without their WAL. Our snapshots contain all pages.
    conn.pragma_update(None, "journal_mode", "MEMORY").map_err(|e| e.to_string())?;
    protect_memory(&mut conn)?;
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string())?;
    Ok(conn)
}

pub fn protect_memory(conn: &mut Connection) -> Result<(), String> {
    conn.execute_batch("PRAGMA temp_store=MEMORY; PRAGMA trusted_schema=OFF; PRAGMA secure_delete=ON;").map_err(|e| e.to_string())?;
    conn.authorizer(Some(|ctx: rusqlite::hooks::AuthContext<'_>| {
        use rusqlite::hooks::{AuthAction, Authorization};
        match ctx.action {
            AuthAction::Attach { .. } => Authorization::Deny,
            AuthAction::Pragma { pragma_name, pragma_value: Some(_) }
                if ["temp_store", "temp_store_directory", "data_store_directory", "journal_mode", "writable_schema", "page_size"].iter().any(|p| pragma_name.eq_ignore_ascii_case(p)) => Authorization::Deny,
            _ => Authorization::Allow,
        }
    })).map_err(|e| e.to_string())
}

pub fn primary_predicate(engine: u8, keys: &[String], cols: &[String], kinds: &[u8], row: &[String]) -> Result<String, String> {
    if keys.is_empty() { return Err("Safe editing needs a primary key. Add one or use an explicit SQL statement.".into()); }
    let mut parts = Vec::new();
    for key in keys {
        let i = cols.iter().position(|c| c.eq_ignore_ascii_case(key)).ok_or_else(|| format!("Primary key column {key} is missing; refresh the table."))?;
        let value = row.get(i).ok_or("The row is incomplete; refresh the table.")?;
        let kind = kinds.get(i).copied().unwrap_or(2);
        if value == "NULL" || kind == 2 { return Err(format!("Primary key {key} cannot be safely represented in this grid. Use SQL instead.")); }
        parts.push(format!("{} = {}", db::qi(engine, key), db::lit(value, kind, engine)?));
    }
    Ok(parts.join(" AND "))
}

impl Session {
    pub fn rowid_after_edit(&self, table: &str, column: &str, current: &str, value: &str) -> Result<String, String> {
        let Kind::Sqlite { conn, .. } = &self.kind else { return Ok(current.into()); };
        let mut st = conn.prepare(&format!("PRAGMA table_info({})", db::qi(0, table))).map_err(|e| e.to_string())?;
        let keys = st.query_map([], |r| Ok((r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(5)?)))
            .map_err(|e| e.to_string())?.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        let keys = keys.into_iter().filter(|(_, _, pk)| *pk > 0).collect::<Vec<_>>();
        let mut aliases_rowid = column.eq_ignore_ascii_case("rowid");
        if keys.len() == 1 && keys[0].0.eq_ignore_ascii_case(column) && keys[0].1.eq_ignore_ascii_case("INTEGER") {
            let mut st = conn.prepare(&format!("PRAGMA index_list({})", db::qi(0, table))).map_err(|e| e.to_string())?;
            let origins = st.query_map([], |r| r.get::<_, String>(3)).map_err(|e| e.to_string())?
                .collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
            aliases_rowid |= !origins.iter().any(|origin| origin == "pk");
        }
        if aliases_rowid {
            value.parse::<i64>().map(|v| v.to_string()).map_err(|_| "A row identity must be a whole number in the SQLite integer range. Use SQL for other conversions.".into())
        } else { Ok(current.into()) }
    }

    pub fn has_transaction(&self) -> bool {
        match &self.kind { Kind::Sqlite { conn, .. } => !conn.is_autocommit(), _ => false }
    }

    pub fn ensure_backup(&mut self) -> Result<(), String> {
        if let Some(error) = &self.save_error { return Err(format!("The last save failed. Retry saving before making more changes: {error}")); }
        if !self.backup_before_write || self.backup_created { return Ok(()); }
        let path = match &self.kind {
            Kind::Sqlite { path, .. } if path.as_os_str() != ":memory:" => path.clone(),
            Kind::Odbc { cs, sqlserver: false } => {
                let value = cs.split(';').find_map(|p| p.trim().strip_prefix("Dbq=")).ok_or("Access backup path is missing.")?;
                value.into()
            }
            _ => return Ok(()),
        };
        if self.has_transaction() { return Err("Create a safety backup before starting a transaction.".into()); }
        let bytes = self.snapshot_bytes()?;
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let prefix = format!("{}.before-edit-", path.file_name().unwrap_or_default().to_string_lossy());
        let mut backup = tempfile::Builder::new().prefix(&prefix).suffix(".bak").tempfile_in(parent).map_err(|e| format!("Safety backup failed; operation stopped: {e}"))?;
        backup.write_all(&bytes).map_err(|e| e.to_string())?;
        backup.as_file().sync_all().map_err(|e| e.to_string())?;
        backup.keep().map_err(|e| e.to_string())?;
        self.backup_created = true;
        Ok(())
    }

    pub fn snapshot_bytes(&mut self) -> Result<Vec<u8>, String> {
        match &mut self.kind {
            Kind::Sqlite { conn, enc, .. } => {
                if !conn.is_autocommit() { return Err("Commit or roll back before making a backup.".into()); }
                let plain = conn.serialize(rusqlite::MAIN_DB).map_err(|e| e.to_string())?;
                match enc {
                    Some(keys) => cipher::encrypt(&plain, keys),
                    None => { let mut bytes = plain.to_vec(); normalize_snapshot(&mut bytes)?; Ok(bytes) }
                }
            }
            Kind::Odbc { cs, sqlserver: false } => {
                let path = cs.split(';').find_map(|p| p.trim().strip_prefix("Dbq=")).ok_or("Access backup path is missing.")?;
                std::fs::read(path).map_err(|e| e.to_string())
            }
            _ => Err("Use the server's backup tools for this connection.".into()),
        }
    }

    pub fn primary_keys(&mut self, table: &str) -> Result<Vec<String>, String> {
        let engine = self.engine();
        let keys = if engine == 2 {
            match &self.kind {
                #[cfg(windows)]
                Kind::Odbc { cs, .. } => {
                    let env = odbc_api::Environment::new().map_err(|e| e.to_string())?;
                    let conn = env.connect_with_connection_string(cs, odbc_api::ConnectionOptions::default()).map_err(|e| e.to_string())?;
                    let cursor = conn.primary_keys(None, None, table).map_err(|e| e.to_string())?;
                    let mut keys = Vec::new();
                    for row in cursor {
                        let row = row.map_err(|e| e.to_string())?;
                        let name = row.column.as_str().map_err(|e| e.to_string())?.ok_or("The Access driver returned an empty primary key name.")?;
                        keys.push(name.to_string());
                    }
                    keys
                }
                _ => return Err("Access editing requires Windows and its Access driver.".into()),
            }
        } else if engine == 1 {
            let name = table.replace('\'', "''");
            self.run(&format!("SELECT c.name FROM sys.indexes i JOIN sys.index_columns ic ON i.object_id=ic.object_id AND i.index_id=ic.index_id JOIN sys.columns c ON c.object_id=ic.object_id AND c.column_id=ic.column_id WHERE i.is_primary_key=1 AND i.object_id=OBJECT_ID(N'{name}') ORDER BY ic.key_ordinal"))?.rows.into_iter().filter_map(|r| r.first().cloned()).collect()
        } else {
            self.schema(table)?.0.into_iter().filter(|(_, description)| description.contains("PRIMARY KEY")).map(|(name, _)| name).collect()
        };
        Ok(keys)
    }

    pub fn row_predicate(&mut self, table: &str, cols: &[String], kinds: &[u8], row: &[String]) -> Result<String, String> {
        let keys = self.primary_keys(table)?;
        primary_predicate(self.engine(), &keys, cols, kinds, row)
    }
}

pub fn redact_connection_string(input: &str) -> String {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut braced = false;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '{' && !braced { braced = true; }
        else if c == '}' && braced {
            if chars.peek() == Some(&'}') { field.push(c); field.push(chars.next().unwrap()); continue; }
            braced = false;
        }
        if c == ';' && !braced { fields.push(std::mem::take(&mut field)); }
        else { field.push(c); }
    }
    if !braced { fields.push(field); }
    fields.into_iter().filter(|f| f.split_once('=').is_some_and(|(key, _)| {
        ["driver", "dbq", "server", "database", "user id", "uid", "integratedsecurity", "trustservercertificate", "encrypt"].contains(&key.trim().to_ascii_lowercase().as_str())
    })).collect::<Vec<_>>().join(";")
}

pub fn access_diagnostic() -> Result<String, String> {
    #[cfg(windows)]
    {
        let env = odbc_api::Environment::new().map_err(|e| e.to_string())?;
        let names = env.drivers().map_err(|e| e.to_string())?.into_iter().map(|d| d.description).filter(|n| n.to_ascii_lowercase().contains("access")).collect::<Vec<_>>();
        Ok(format!("This app is {}-bit. Access drivers visible to this app: {}. The app and Office/Access driver must use the same bitness. Install Microsoft Access Database Engine if no driver is listed.", usize::BITS, if names.is_empty() { "none".into() } else { names.join(", ") }))
    }
    #[cfg(not(windows))]
    { Ok("Microsoft Access requires Windows and the Microsoft Access ODBC driver.".into()) }
}
