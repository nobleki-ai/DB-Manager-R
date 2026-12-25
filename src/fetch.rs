//! Reading rows with bound parameters, as a stream (one row at a time) for every engine.
use crate::db::{Kind, QueryResult, Session};
use std::sync::atomic::{AtomicBool, Ordering};

pub type Head<'a> = &'a mut dyn FnMut(&[String]);
pub type RowFn<'a> = &'a mut dyn FnMut(&[String]) -> bool;

pub const CANCELLED: &str = "Cancelled.";

impl Session {
    /// Run a read query with text parameters and hand every row to `row` (return false to stop).
    /// Never writes and never buffers the whole answer.
    pub fn stream(&mut self, sql: &str, params: &[String], cancel: &AtomicBool, head: Head, row: RowFn) -> Result<(), String> {
        match &self.kind {
            Kind::Sqlite { conn, .. } => {
                use rusqlite::types::ValueRef::*;
                let mut st = conn.prepare(sql).map_err(|e| e.to_string())?;
                let n = st.column_count();
                let names: Vec<String> = st.column_names().into_iter().map(str::to_string).collect();
                head(&names);
                let mut q = st.query(rusqlite::params_from_iter(params.iter())).map_err(|e| e.to_string())?;
                while let Some(r) = q.next().map_err(|e| e.to_string())? {
                    if cancel.load(Ordering::Relaxed) { return Err(CANCELLED.into()); }
                    let mut v = Vec::with_capacity(n);
                    for i in 0..n {
                        v.push(match r.get_ref(i).map_err(|e| e.to_string())? {
                            Null => "NULL".to_string(),
                            Integer(x) => x.to_string(),
                            Real(x) => x.to_string(),
                            Text(t) => String::from_utf8_lossy(t).to_string(),
                            Blob(b) => format!("<blob {} bytes>", b.len()),
                        });
                    }
                    if !row(&v) { break; }
                }
                Ok(())
            }
            Kind::Mysql { conn } => crate::net::mysql_stream(conn, sql, params, cancel, head, row),
            Kind::Pg { client } => crate::net::pg_stream(client, sql, params, cancel, head, row),
            Kind::Odbc { cs, sqlserver: true } => crate::tds::stream(cs, sql, params, cancel, head, row),
            Kind::Odbc { cs, .. } => access_stream(cs, sql, params, cancel, head, row),
        }
    }

    /// Collect up to `cap` rows.
    pub fn fetch(&mut self, sql: &str, params: &[String], cap: usize) -> Result<QueryResult, String> {
        let cancel = AtomicBool::new(false);
        self.fetch_cancellable(sql, params, cap, &cancel)
    }

    pub fn fetch_cancellable(&mut self, sql: &str, params: &[String], cap: usize, cancel: &AtomicBool) -> Result<QueryResult, String> {
        let mut cols: Vec<String> = vec![];
        let mut rows: Vec<Vec<String>> = vec![];
        self.stream(sql, params, cancel, &mut |h| cols = h.to_vec(), &mut |r| { rows.push(r.to_vec()); rows.len() < cap })?;
        let message = format!("{} row(s).", rows.len());
        Ok(QueryResult { cols, rows, message, kinds: vec![] })
    }
}

#[cfg(windows)]
fn access_stream(cs: &str, sql: &str, params: &[String], cancel: &AtomicBool, head: Head, row: RowFn) -> Result<(), String> {
    use odbc_api::{buffers::TextRowSet, parameter::VarCharBox, ConnectionOptions, Cursor, Environment, ResultSetMetadata};
    let env = Environment::new().map_err(|e| e.to_string())?;
    let conn = env.connect_with_connection_string(cs, ConnectionOptions::default()).map_err(|e| e.to_string())?;
    let ps: Vec<VarCharBox> = params.iter().map(|p| VarCharBox::from_string(p.clone())).collect();
    let Some(mut cur) = conn.execute(sql, &ps[..], None).map_err(|e| e.to_string())? else { return Ok(()) };
    let cols: Vec<String> = cur.column_names().map_err(|e| e.to_string())?.collect::<Result<_, _>>().map_err(|e| e.to_string())?;
    head(&cols);
    let buf = TextRowSet::for_cursor(250, &mut cur, Some(32768)).map_err(|e| e.to_string())?;
    let mut rs = cur.bind_buffer(buf).map_err(|e| e.to_string())?;
    while let Some(batch) = rs.fetch().map_err(|e| e.to_string())? {
        for r in 0..batch.num_rows() {
            if cancel.load(Ordering::Relaxed) { return Err(CANCELLED.into()); }
            let v: Vec<String> = (0..cols.len()).map(|c| batch.at(c, r).map(|b| String::from_utf8_lossy(b).to_string()).unwrap_or_else(|| "NULL".into())).collect();
            if !row(&v) { return Ok(()); }
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn access_stream(_cs: &str, _sql: &str, _params: &[String], _cancel: &AtomicBool, _head: Head, _row: RowFn) -> Result<(), String> {
    Err("Microsoft Access files can only be opened on Windows.".into())
}
