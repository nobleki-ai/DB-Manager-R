//! MySQL / MariaDB and PostgreSQL access (built-in network drivers) and CSV / Excel import.
use crate::db::{Kind, NetInfo, QueryResult, Session, MAX_ROWS};
use std::cell::RefCell;
use std::path::PathBuf;

pub(crate) fn text_of(v: &mysql::Value) -> String {
    use mysql::Value::*;
    match v {
        NULL => "NULL".into(),
        Bytes(b) => match std::str::from_utf8(b) {
            Ok(s) => s.to_string(),
            Err(_) => format!("<binary {} bytes>", b.len()),
        },
        Int(i) => i.to_string(),
        UInt(u) => u.to_string(),
        Float(f) => f.to_string(),
        Double(d) => d.to_string(),
        Date(y, m, d, h, mi, s, _) => {
            if *h == 0 && *mi == 0 && *s == 0 {
                format!("{y:04}-{m:02}-{d:02}")
            } else {
                format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}:{s:02}")
            }
        }
        Time(neg, d, h, m, s, _) => format!("{}{:02}:{m:02}:{s:02}", if *neg { "-" } else { "" }, *d * 24 + u32::from(*h)),
    }
}

pub fn open_mysql(n: &NetInfo) -> Result<Session, String> {
    let mut b = mysql::OptsBuilder::new()
        .ip_or_hostname(Some(n.host.clone()))
        .tcp_port(n.port)
        .user(Some(n.user.clone()))
        .pass(Some(n.pw.clone()))
        .tcp_connect_timeout(Some(std::time::Duration::from_secs(10)));
    if !n.db.is_empty() {
        b = b.db_name(Some(n.db.clone()));
    }
    if n.tls {
        b = b.ssl_opts(Some(mysql::SslOpts::default()));
    }
    let conn = mysql::Conn::new(b).map_err(|e| e.to_string())?;
    let label = format!("MySQL - {}{}", n.host, if n.db.is_empty() { String::new() } else { format!("/{}", n.db) });
    Ok(Session { kind: Kind::Mysql { conn: RefCell::new(conn) }, label, net: Some(n.clone()), files: vec![], backup_before_write: false, backup_created: false, save_error: None, saved_state: None })
}

pub fn open_pg(n: &NetInfo) -> Result<Session, String> {
    let mut cfg = postgres::Config::new();
    cfg.host(&n.host).port(n.port).user(&n.user).password(&n.pw).connect_timeout(std::time::Duration::from_secs(10));
    cfg.dbname(if n.db.is_empty() { "postgres" } else { &n.db });
    let client = if n.tls {
        cfg.ssl_mode(postgres::config::SslMode::Require);
        let tls = native_tls::TlsConnector::builder().build().map_err(|e| e.to_string())?;
        cfg.connect(postgres_native_tls::MakeTlsConnector::new(tls)).map_err(|e| e.to_string())?
    } else {
        cfg.connect(postgres::NoTls).map_err(|e| e.to_string())?
    };
    let label = format!("PostgreSQL - {}/{}", n.host, if n.db.is_empty() { "postgres" } else { &n.db });
    Ok(Session { kind: Kind::Pg { client: RefCell::new(client) }, label, net: Some(n.clone()), files: vec![], backup_before_write: false, backup_created: false, save_error: None, saved_state: None })
}

pub fn mysql_run(conn: &RefCell<mysql::Conn>, sql: &str) -> Result<QueryResult, String> {
    use mysql::prelude::Queryable;
    use mysql::consts::ColumnType as T;
    let mut conn = conn.borrow_mut();
    let mut res = conn.query_iter(sql).map_err(|e| e.to_string())?;
    let mut cols: Vec<String> = vec![];
    let mut kinds: Vec<u8> = vec![];
    let mut rows: Vec<Vec<String>> = vec![];
    let mut sets = 0;
    let mut affected = 0;
    while let Some(set) = res.iter() {
        sets += 1;
        if sets > 1 {
            for _ in set {}
            continue;
        }
        affected = set.affected_rows();
        let c = set.columns();
        let c = c.as_ref();
        cols = c.iter().map(|x| x.name_str().to_string()).collect();
        kinds = c
            .iter()
            .map(|x| match x.column_type() {
                T::MYSQL_TYPE_TINY | T::MYSQL_TYPE_SHORT | T::MYSQL_TYPE_LONG | T::MYSQL_TYPE_LONGLONG | T::MYSQL_TYPE_INT24 | T::MYSQL_TYPE_YEAR | T::MYSQL_TYPE_DECIMAL | T::MYSQL_TYPE_NEWDECIMAL => 1,
                T::MYSQL_TYPE_VAR_STRING | T::MYSQL_TYPE_STRING | T::MYSQL_TYPE_VARCHAR => 0,
                _ => 2,
            })
            .collect();
        for row in set {
            let row = row.map_err(|e| e.to_string())?;
            if rows.len() < MAX_ROWS {
                rows.push(row.unwrap().iter().map(text_of).collect());
            }
        }
    }
    if cols.is_empty() {
        return Ok(QueryResult { message: format!("OK. {affected} row(s) changed."), ..Default::default() });
    }
    let message = format!("{} row(s).", rows.len());
    Ok(QueryResult { cols, rows, message, kinds })
}

pub fn pg_run(client: &RefCell<postgres::Client>, sql: &str) -> Result<QueryResult, String> {
    pg_run_opts(client, sql, true)
}

/// `allow_cursor` is false inside a transaction the person opened (the cursor path starts its own).
pub fn pg_run_opts(client: &RefCell<postgres::Client>, sql: &str, allow_cursor: bool) -> Result<QueryResult, String> {
    use postgres::types::Type;
    use postgres::SimpleQueryMessage as M;
    let mut client = client.borrow_mut();
    let mut cols: Vec<String> = vec![];
    let mut kinds: Vec<u8> = vec![];
    if let Ok(st) = client.prepare(sql) {
        cols = st.columns().iter().map(|c| c.name().to_string()).collect();
        kinds = st
            .columns()
            .iter()
            .map(|c| {
                let t = c.type_();
                if *t == Type::INT2 || *t == Type::INT4 || *t == Type::INT8 || *t == Type::NUMERIC || *t == Type::OID {
                    1
                } else if *t == Type::TEXT || *t == Type::VARCHAR || *t == Type::BPCHAR || *t == Type::NAME {
                    0
                } else {
                    2
                }
            })
            .collect();
    }
    if allow_cursor { if let Some(r) = pg_cursor_run(&mut client, sql, &cols, &kinds) { return r; } }
    let msgs = client.simple_query(sql).map_err(|e| e.to_string())?;
    let mut rows: Vec<Vec<String>> = vec![];
    let mut affected = 0;
    for m in msgs {
        match m {
            M::Row(r) => {
                if cols.is_empty() {
                    cols = r.columns().iter().map(|c| c.name().to_string()).collect();
                }
                if rows.len() < MAX_ROWS {
                    rows.push((0..r.len()).map(|i| r.get(i).map(|s| s.to_string()).unwrap_or_else(|| "NULL".into())).collect());
                }
            }
            M::CommandComplete(n) => affected = n,
            _ => {}
        }
    }
    if cols.is_empty() {
        return Ok(QueryResult { message: format!("OK. {affected} row(s) changed."), ..Default::default() });
    }
    let message = format!("{} row(s).", rows.len());
    Ok(QueryResult { cols, rows, message, kinds })
}

// ---------- CSV / Excel files opened as tables (kept in memory, queried with SQL) ----------

fn clean_name(s: &str, i: usize) -> String {
    let t: String = s.trim().chars().map(|c| if c.is_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if t.is_empty() { format!("col_{}", i + 1) } else { t }
}

fn unique(name: String, used: &mut Vec<String>) -> String {
    let mut n = name.clone();
    let mut k = 2;
    while used.iter().any(|u| u.eq_ignore_ascii_case(&n)) {
        n = format!("{name}_{k}");
        k += 1;
    }
    used.push(n.clone());
    n
}

fn load_grid(path: &std::path::Path) -> Result<Vec<(String, Vec<Vec<String>>)>, String> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or("data".into());
    if matches!(ext.as_str(), "xlsx" | "xls" | "xlsm" | "xlsb" | "ods") {
        use calamine::{open_workbook_auto, Reader};
        let mut wb = open_workbook_auto(path).map_err(|e| e.to_string())?;
        let names = wb.sheet_names().to_vec();
        let many = names.len() > 1;
        let mut out = vec![];
        for n in names {
            let range = wb.worksheet_range(&n).map_err(|e| e.to_string())?;
            let rows: Vec<Vec<String>> = range.rows().map(|r| r.iter().map(|c| c.to_string()).collect()).collect();
            out.push((if many { format!("{stem}_{n}") } else { stem.clone() }, rows));
        }
        Ok(out)
    } else {
        let text = std::fs::read(path).map_err(|e| e.to_string())?;
        Ok(vec![(stem, crate::parse_csv(&String::from_utf8_lossy(&text)))])
    }
}

pub fn open_files(paths: &[PathBuf]) -> Result<Session, String> {
    let conn = rusqlite::Connection::open_in_memory().map_err(|e| e.to_string())?;
    let mut used: Vec<String> = vec![];
    let mut count = 0;
    for p in paths {
        for (tname, rows) in load_grid(p)? {
            if rows.is_empty() {
                continue;
            }
            let tname = unique(clean_name(&tname, 0), &mut used);
            let width = rows.iter().map(|r| r.len()).max().unwrap_or(0).max(1);
            let mut names: Vec<String> = vec![];
            for i in 0..width {
                let raw = rows[0].get(i).map(|s| s.as_str()).unwrap_or("");
                names.push(unique_in(clean_name(raw, i), &names));
            }
            let data = &rows[1..];
            // guess the type of each column
            let types: Vec<&str> = (0..width)
                .map(|c| {
                    let vals: Vec<&str> = data.iter().filter_map(|r| r.get(c)).map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
                    if vals.is_empty() { "TEXT" }
                    else if vals.iter().all(|v| v.parse::<i64>().is_ok() && !(v.len() > 1 && v.starts_with('0'))) { "INTEGER" }
                    else if vals.iter().all(|v| v.parse::<f64>().is_ok()) { "REAL" }
                    else { "TEXT" }
                })
                .collect();
            let defs: Vec<String> = names.iter().zip(&types).map(|(n, t)| format!("\"{n}\" {t}")).collect();
            conn.execute_batch(&format!("CREATE TABLE \"{tname}\" ({})", defs.join(", "))).map_err(|e| e.to_string())?;
            let ph = vec!["?"; width].join(", ");
            let mut st = conn.prepare(&format!("INSERT INTO \"{tname}\" VALUES ({ph})")).map_err(|e| e.to_string())?;
            conn.execute_batch("BEGIN").map_err(|e| e.to_string())?;
            for r in data {
                let vals: Vec<rusqlite::types::Value> = (0..width)
                    .map(|c| {
                        let v = r.get(c).map(|s| s.as_str()).unwrap_or("");
                        if v.trim().is_empty() { return rusqlite::types::Value::Null; }
                        match types[c] {
                            "INTEGER" => v.trim().parse::<i64>().map(rusqlite::types::Value::Integer).unwrap_or(rusqlite::types::Value::Null),
                            "REAL" => v.trim().parse::<f64>().map(rusqlite::types::Value::Real).unwrap_or(rusqlite::types::Value::Null),
                            _ => rusqlite::types::Value::Text(v.to_string()),
                        }
                    })
                    .collect();
                st.execute(rusqlite::params_from_iter(vals)).map_err(|e| e.to_string())?;
            }
            drop(st);
            conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
            count += 1;
        }
    }
    if count == 0 {
        return Err("No data found in the file(s).".into());
    }
    let first = paths.first().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let label = if paths.len() > 1 { format!("Files - {first} (+{})", paths.len() - 1) } else { format!("File - {first}") };
    Ok(Session {
        kind: Kind::Sqlite { conn, path: PathBuf::from(":memory:"), enc: None },
        label,
        net: None,
        files: paths.to_vec(), backup_before_write: false, backup_created: false, save_error: None, saved_state: None,
    })
}

fn unique_in(name: String, used: &[String]) -> String {
    let mut n = name.clone();
    let mut k = 2;
    while used.iter().any(|u| u.eq_ignore_ascii_case(&n)) {
        n = format!("{name}_{k}");
        k += 1;
    }
    n
}

pub fn mysql_stream(conn: &RefCell<mysql::Conn>, sql: &str, params: &[String], cancel: &std::sync::atomic::AtomicBool, head: crate::fetch::Head<'_>, row: crate::fetch::RowFn<'_>) -> Result<(), String> {
    use mysql::prelude::Queryable;
    let mut conn = conn.borrow_mut();
    let p = if params.is_empty() { mysql::Params::Empty } else { mysql::Params::Positional(params.iter().map(|s| mysql::Value::from(s.as_str())).collect()) };
    let mut res = conn.exec_iter(sql, p).map_err(|e| e.to_string())?;
    if let Some(set) = res.iter() {
        let cols: Vec<String> = set.columns().as_ref().iter().map(|x| x.name_str().to_string()).collect();
        head(&cols);
        for r in set {
            let r = r.map_err(|e| e.to_string())?;
            if cancel.load(std::sync::atomic::Ordering::Relaxed) { return Err(crate::fetch::CANCELLED.into()); }
            let v: Vec<String> = r.unwrap().iter().map(text_of).collect();
            if !row(&v) { break; }
        }
    }
    Ok(())
}

/// Parameterised read through a read-only transaction and a portal: rows arrive 2,000 at a time,
/// so stopping early really stops the transfer. Every selected column must already be text.
pub fn pg_stream(client: &RefCell<postgres::Client>, sql: &str, params: &[String], cancel: &std::sync::atomic::AtomicBool, head: crate::fetch::Head<'_>, row: crate::fetch::RowFn<'_>) -> Result<(), String> {
    let mut client = client.borrow_mut();
    if params.is_empty() { return pg_cursor_stream(&mut client, sql, cancel, head, row); }
    let mut tx = client.transaction().map_err(|e| e.to_string())?;
    tx.batch_execute("SET TRANSACTION READ ONLY").map_err(|e| e.to_string())?;
    let st = tx.prepare(sql).map_err(|e| e.to_string())?;
    let names: Vec<String> = st.columns().iter().map(|c| c.name().to_string()).collect();
    head(&names);
    let ps: Vec<&(dyn postgres::types::ToSql + Sync)> = params.iter().map(|p| p as &(dyn postgres::types::ToSql + Sync)).collect();
    let portal = tx.bind(&st, &ps).map_err(|e| e.to_string())?;
    loop {
        let rows = tx.query_portal(&portal, 2000).map_err(|e| e.to_string())?;
        for r in &rows {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) { let _ = tx.rollback(); return Err(crate::fetch::CANCELLED.into()); }
            let v: Vec<String> = (0..names.len()).map(|i| match r.try_get::<_, Option<String>>(i) { Ok(Some(s)) => s, Ok(None) => "NULL".into(), Err(_) => "<unsupported type>".into() }).collect();
            if !row(&v) { let _ = tx.rollback(); return Ok(()); }
        }
        if rows.len() < 2000 { break; }
    }
    tx.rollback().map_err(|e| e.to_string())
}

/// Custom SELECT on PostgreSQL through a server-side cursor: stops reading at the display cap
/// instead of buffering the whole answer. None = not a plain read, use the normal path.
fn pg_cursor_run(client: &mut postgres::Client, sql: &str, cols: &[String], kinds: &[u8]) -> Option<Result<QueryResult, String>> {
    use postgres::SimpleQueryMessage as M;
    let first = sql.trim_start().split(|c: char| !c.is_alphanumeric()).next().unwrap_or("").to_lowercase();
    if !["select", "with", "values", "table"].contains(&first.as_str()) { return None; }
    if client.simple_query("BEGIN READ ONLY").is_err() { return None; }
    let body = sql.trim().trim_end_matches(';');
    if client.simple_query(&format!("DECLARE dbm_cur NO SCROLL CURSOR FOR {body}")).is_err() {
        let _ = client.simple_query("ROLLBACK");
        return None;
    }
    let mut out_cols: Vec<String> = cols.to_vec();
    let mut rows: Vec<Vec<String>> = vec![];
    let mut truncated = false;
    let result = (|| -> Result<(), String> {
        loop {
            let msgs = client.simple_query("FETCH 2000 FROM dbm_cur").map_err(|e| e.to_string())?;
            let mut got = 0;
            for m in msgs {
                if let M::Row(r) = m {
                    got += 1;
                    if out_cols.is_empty() { out_cols = r.columns().iter().map(|c| c.name().to_string()).collect(); }
                    if rows.len() < MAX_ROWS { rows.push((0..r.len()).map(|i| r.get(i).map(|s| s.to_string()).unwrap_or_else(|| "NULL".into())).collect()); }
                }
            }
            if rows.len() >= MAX_ROWS { truncated = true; return Ok(()); }
            if got < 2000 { return Ok(()); }
        }
    })();
    let _ = client.simple_query("CLOSE dbm_cur");
    let _ = client.simple_query("ROLLBACK");
    if let Err(e) = result { return Some(Err(e)); }
    if out_cols.is_empty() {
        // a cursor on an empty answer still describes its columns through prepare
        out_cols = cols.to_vec();
    }
    let message = format!("{} row(s).{}", rows.len(), if truncated { " Display limit reached; the rest was not read. Use a filtered query for remaining rows." } else { "" });
    Some(Ok(QueryResult { cols: out_cols, rows, message, kinds: kinds.to_vec() }))
}

/// A plain SELECT without parameters, read through a server-side cursor 2,000 rows at a time (all values arrive as text).
fn pg_cursor_stream(client: &mut postgres::Client, sql: &str, cancel: &std::sync::atomic::AtomicBool, head: crate::fetch::Head<'_>, row: crate::fetch::RowFn<'_>) -> Result<(), String> {
    use postgres::SimpleQueryMessage as M;
    client.simple_query("BEGIN READ ONLY").map_err(|e| e.to_string())?;
    let body = sql.trim().trim_end_matches(';');
    let result = (|| -> Result<(), String> {
        client.simple_query(&format!("DECLARE dbm_stream NO SCROLL CURSOR FOR {body}")).map_err(|e| e.to_string())?;
        let mut announced = false;
        loop {
            let msgs = client.simple_query("FETCH 2000 FROM dbm_stream").map_err(|e| e.to_string())?;
            let mut got = 0;
            for m in msgs {
                if let M::Row(r) = m {
                    if !announced { head(&r.columns().iter().map(|c| c.name().to_string()).collect::<Vec<_>>()); announced = true; }
                    got += 1;
                    if cancel.load(std::sync::atomic::Ordering::Relaxed) { return Err(crate::fetch::CANCELLED.into()); }
                    let v: Vec<String> = (0..r.len()).map(|i| r.get(i).map(|s| s.to_string()).unwrap_or_else(|| "NULL".into())).collect();
                    if !row(&v) { return Ok(()); }
                }
            }
            if got < 2000 { return Ok(()); }
        }
    })();
    let _ = client.simple_query("CLOSE dbm_stream");
    let _ = client.simple_query("ROLLBACK");
    result
}
