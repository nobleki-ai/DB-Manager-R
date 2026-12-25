//! One dedicated connection per query tab, and transactions for every engine.
//! `Tx` tracks the transaction of a tab; `Conn` is what an engine must offer; `run_script` runs
//! the statements of an editor text one by one and collects results and messages.
use crate::danger::{self, Kind};
use crate::db::{Kind as DbKind, QueryResult, Session};
use crate::split::Stmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// Open-transaction reminder after this many minutes (the "setting").
pub const REMINDER_MINUTES: u64 = 10;

#[derive(Clone, Debug)]
pub struct Tx {
    /// true = every statement commits by itself (default)
    pub autocommit: bool,
    pub open: bool,
    pub stmts: u32,
    pub since: Option<Instant>,
    /// the state is not known (connection lost / cancelled) until the next successful Run
    pub unknown: bool,
    /// PostgreSQL after an error: only ROLLBACK works
    pub needs_rollback: bool,
    pub notice: Option<String>,
}

impl Default for Tx {
    fn default() -> Self { Tx { autocommit: true, open: false, stmts: 0, since: None, unknown: false, needs_rollback: false, notice: None } }
}

pub trait Conn: Send {
    fn run(&mut self, sql: &str, cancel: &AtomicBool) -> Result<QueryResult, String>;
    fn begin(&mut self) -> Result<(), String>;
    fn commit(&mut self) -> Result<(), String>;
    fn rollback(&mut self) -> Result<(), String>;
    /// BEGIN / COMMIT / ROLLBACK typed by the person can be sent as they are
    fn native_tx_text(&self) -> bool { true }
    fn alive(&mut self) -> bool { true }
    fn reopen(&mut self) -> Result<(), String> { Ok(()) }
    /// what the server itself says about an open transaction, when it can say
    fn confirm_tx(&mut self) -> Option<bool> { None }
    fn lost(&self, err: &str) -> bool {
        let e = err.to_lowercase();
        ["connection was lost", "connection reset", "connection closed", "broken pipe", "gone away", "server closed the connection", "communication link failure", "08s01", "terminating connection", "cannot reach the server", "connection is closed", "connection refused"].iter().any(|k| e.contains(k))
    }
    /// SQL Server: a cancel closes the session (and the server rolls back)
    fn cancel_closes_session(&self) -> bool { false }
    /// PostgreSQL: after an error inside a transaction only ROLLBACK works
    fn error_aborts_tx(&self) -> bool { false }
    fn close(&mut self) {}
    /// how to ask the server to stop the running statement (PostgreSQL / MySQL)
    fn cancel_handle(&self) -> Option<TabCancel> { None }
}

#[derive(Clone)]
pub enum TabCancel {
    Pg(postgres::CancelToken),
    Mysql(crate::db::NetInfo, u32),
}

const LOST: &str = "The connection was lost \u{2013} the server rolled back the open transaction.";

fn msg(text: &str) -> QueryResult { QueryResult { message: text.into(), ..Default::default() } }

impl Tx {
    pub fn minutes_open(&self) -> u64 { self.since.map(|t| t.elapsed().as_secs() / 60).unwrap_or(0) }

    pub fn badge(&self) -> Option<String> {
        if self.open {
            let m = self.minutes_open();
            Some(format!("Transaction open \u{00B7} {} statement{} \u{00B7} {} min", self.stmts, if self.stmts == 1 { "" } else { "s" }, m))
        } else { None }
    }

    pub fn reminder_due(&self) -> bool { self.open && self.minutes_open() >= REMINDER_MINUTES }

    fn opened(&mut self) { self.open = true; self.stmts = 0; self.since = Some(Instant::now()); self.unknown = false; }
    fn closed(&mut self) { self.open = false; self.stmts = 0; self.since = None; self.needs_rollback = false; }

    /// Run one statement, keeping the transaction state in step with what the engine did.
    pub fn run_statement(&mut self, conn: &mut dyn Conn, eng: u8, sql: &str, cancel: &AtomicBool) -> Result<QueryResult, String> {
        // reconnect only when no transaction is open
        if !conn.alive() {
            if self.open {
                self.closed();
                self.unknown = true;
                self.notice = Some(LOST.into());
                return Err(LOST.into());
            }
            conn.reopen()?;
        }
        let info = danger::classify(sql, eng);
        match info.kind {
            Kind::Begin => {
                if self.open { return Err("A transaction is already open. Commit or roll it back first.".into()); }
                if conn.native_tx_text() { conn.run(sql, cancel)?; } else { conn.begin()?; }
                self.opened();
                return Ok(msg("Transaction started."));
            }
            Kind::Commit | Kind::Rollback => {
                let commit = info.kind == Kind::Commit;
                let r = if conn.native_tx_text() { conn.run(sql, cancel).map(|_| ()) } else if commit { conn.commit() } else { conn.rollback() };
                if let Err(e) = r {
                    if conn.lost(&e) && self.open { self.closed(); self.unknown = true; self.notice = Some(LOST.into()); return Err(LOST.into()); }
                    return Err(e);
                }
                self.closed();
                self.unknown = false;
                return Ok(msg(if commit { "Committed." } else { "Rolled back." }));
            }
            _ => {}
        }
        if info.changes && !self.autocommit && !self.open {
            conn.begin()?;
            self.opened();
        }
        match conn.run(sql, cancel) {
            Ok(r) => {
                self.unknown = false;
                if self.open { self.stmts += 1; }
                if let Some(t) = conn.confirm_tx() {
                    if t && !self.open { self.opened(); self.stmts = 1; }
                    if !t && self.open { self.closed(); }
                }
                Ok(r)
            }
            Err(e) => {
                if conn.lost(&e) {
                    if self.open {
                        self.closed();
                        self.unknown = true;
                        self.notice = Some(LOST.into());
                        return Err(LOST.into());
                    }
                    return Err(e);
                }
                if self.open && conn.error_aborts_tx() { self.needs_rollback = true; }
                Err(e)
            }
        }
    }

    /// The person pressed Cancel (or the timeout hit) while a statement ran.
    pub fn on_cancel(&mut self, conn: &mut dyn Conn) {
        if conn.cancel_closes_session() {
            conn.close();
            if self.open {
                self.closed();
                self.unknown = true;
                self.notice = Some("The query was cancelled and the session was closed, so the server rolled back the open transaction.".into());
            }
        } else if self.open && conn.error_aborts_tx() {
            self.needs_rollback = true;
            self.notice = Some("The query was cancelled. The transaction needs a ROLLBACK.".into());
        } else if self.open {
            self.notice = Some("The query was cancelled. The transaction is still open.".into());
        }
    }
}

#[derive(Clone, Debug)]
pub struct StmtMsg {
    pub line: usize,
    pub ms: u128,
    pub text: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Default)]
pub struct ScriptOut {
    pub results: Vec<QueryResult>,
    pub msgs: Vec<StmtMsg>,
    pub error_line: Option<usize>,
    pub cancelled: bool,
}

fn one_line(s: &str) -> String {
    let t: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() > 70 { format!("{}...", t.chars().take(70).collect::<String>()) } else { t }
}

/// Run statements one by one. `line_base` = the line of the editor where `stmts` start (1 = top).
pub fn run_script(tx: &mut Tx, conn: &mut dyn Conn, eng: u8, stmts: &[Stmt], line_base: usize, stop_on_error: bool, cancel: &AtomicBool) -> ScriptOut {
    let mut out = ScriptOut::default();
    for s in stmts {
        let line = s.line + line_base - 1;
        if cancel.load(Ordering::Relaxed) { out.cancelled = true; break; }
        let t0 = Instant::now();
        let r = tx.run_statement(conn, eng, &s.text, cancel);
        let ms = t0.elapsed().as_millis();
        match r {
            Ok(res) => {
                if cancel.load(Ordering::Relaxed) {
                    out.cancelled = true;
                    tx.on_cancel(conn);
                }
                let detail = if res.cols.is_empty() { res.message.clone() } else { format!("{} row(s) returned", res.rows.len()) };
                out.msgs.push(StmtMsg { line, ms, text: one_line(&s.text), ok: true, detail });
                if !res.cols.is_empty() { out.results.push(res); }
            }
            Err(e) => {
                let was_cancel = cancel.load(Ordering::Relaxed);
                if was_cancel { out.cancelled = true; tx.on_cancel(conn); }
                out.msgs.push(StmtMsg { line, ms, text: one_line(&s.text), ok: false, detail: e });
                out.error_line.get_or_insert(line);
                if stop_on_error || was_cancel { break; }
            }
        }
    }
    out
}

// ---------------------------------------------------------------- real engines

/// SQLite (and CSV / Excel): the tab uses the open database connection itself.
pub struct MainSqlite<'a>(pub &'a mut Session);

impl Conn for MainSqlite<'_> {
    fn run(&mut self, sql: &str, _cancel: &AtomicBool) -> Result<QueryResult, String> { self.0.run(sql) }
    fn begin(&mut self) -> Result<(), String> { self.0.run("BEGIN").map(|_| ()) }
    fn commit(&mut self) -> Result<(), String> { self.0.run("COMMIT").map(|_| ()) }
    fn rollback(&mut self) -> Result<(), String> { self.0.run("ROLLBACK").map(|_| ()) }
    fn confirm_tx(&mut self) -> Option<bool> { Some(self.0.has_transaction()) }
}

/// MySQL / MariaDB and PostgreSQL: a second connection of its own.
pub struct SessConn {
    pub s: Session,
    pub pg: bool,
}

impl Conn for SessConn {
    fn run(&mut self, sql: &str, _cancel: &AtomicBool) -> Result<QueryResult, String> {
        match &self.s.kind {
            DbKind::Pg { client } => crate::net::pg_run_opts(client, sql, false),
            _ => self.s.run(sql),
        }
    }
    fn begin(&mut self) -> Result<(), String> { let sql = if self.pg { "BEGIN" } else { "START TRANSACTION" }; self.run(sql, &AtomicBool::new(false)).map(|_| ()) }
    fn commit(&mut self) -> Result<(), String> { self.run("COMMIT", &AtomicBool::new(false)).map(|_| ()) }
    fn rollback(&mut self) -> Result<(), String> { self.run("ROLLBACK", &AtomicBool::new(false)).map(|_| ()) }
    fn alive(&mut self) -> bool { self.run("SELECT 1", &AtomicBool::new(false)).is_ok() || self.pg_alive_fallback() }
    fn reopen(&mut self) -> Result<(), String> {
        let n = self.s.net.clone().ok_or("No connection details to reconnect.")?;
        self.s = if self.pg { crate::net::open_pg(&n)? } else { crate::net::open_mysql(&n)? };
        Ok(())
    }
    fn confirm_tx(&mut self) -> Option<bool> {
        if self.pg { return None; }
        // MariaDB: @@in_transaction; MySQL has no such variable and answers with an error
        self.run("SELECT @@in_transaction", &AtomicBool::new(false)).ok().and_then(|r| r.rows.first().and_then(|r| r.first()).map(|v| v == "1"))
    }
    fn error_aborts_tx(&self) -> bool { self.pg }
    fn cancel_handle(&self) -> Option<TabCancel> {
        match (&self.s.kind, &self.s.net) {
            (DbKind::Pg { client }, _) => Some(TabCancel::Pg(client.borrow().cancel_token())),
            (DbKind::Mysql { conn }, Some(n)) => Some(TabCancel::Mysql(n.clone(), conn.borrow().connection_id())),
            _ => None,
        }
    }
}

impl SessConn {
    fn pg_alive_fallback(&self) -> bool { false }
}

/// SQL Server on the tokio runtime of its own; the client lives as long as the tab.
pub struct TdsConn {
    cs: String,
    rt: tokio::runtime::Runtime,
    client: Option<crate::tds::TdsClient>,
}

impl TdsConn {
    pub fn open(cs: &str) -> Result<TdsConn, String> {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
        let client = rt.block_on(crate::tds::connect(cs))?;
        Ok(TdsConn { cs: cs.to_string(), rt, client: Some(client) })
    }
}

impl Conn for TdsConn {
    fn run(&mut self, sql: &str, cancel: &AtomicBool) -> Result<QueryResult, String> {
        let client = self.client.as_mut().ok_or("The connection was lost")?;
        let r = self.rt.block_on(async {
            tokio::select! {
                r = tokio::time::timeout(std::time::Duration::from_secs(60), crate::tds::exec_on(client, sql)) => r.map_err(|_| "SQL Server query timed out after 60 seconds.".to_string())?,
                _ = async { while !cancel.load(Ordering::Relaxed) { tokio::time::sleep(std::time::Duration::from_millis(50)).await; } } => Err("Cancelled.".to_string()),
            }
        });
        if let Err(e) = &r { if e == "Cancelled." || e.contains("timed out") { self.client = None; } }
        r
    }
    fn begin(&mut self) -> Result<(), String> { self.run("BEGIN TRANSACTION", &AtomicBool::new(false)).map(|_| ()) }
    fn commit(&mut self) -> Result<(), String> { self.run("COMMIT", &AtomicBool::new(false)).map(|_| ()) }
    fn rollback(&mut self) -> Result<(), String> { self.run("ROLLBACK", &AtomicBool::new(false)).map(|_| ()) }
    fn alive(&mut self) -> bool { self.client.is_some() }
    fn reopen(&mut self) -> Result<(), String> { self.client = Some(self.rt.block_on(crate::tds::connect(&self.cs))?); Ok(()) }
    fn confirm_tx(&mut self) -> Option<bool> {
        self.run("SELECT @@TRANCOUNT", &AtomicBool::new(false)).ok().and_then(|r| r.rows.first().and_then(|r| r.first()).and_then(|v| v.parse::<i64>().ok())).map(|n| n > 0)
    }
    fn cancel_closes_session(&self) -> bool { true }
    fn close(&mut self) { self.client = None; }
}

/// Access: one ODBC connection with auto-commit switched off while a transaction is open.
#[cfg(windows)]
pub struct AccessConn {
    cs: String,
    conn: Option<odbc_api::Connection<'static>>,
}

#[cfg(windows)]
fn odbc_env() -> Result<&'static odbc_api::Environment, String> {
    static ENV: std::sync::OnceLock<odbc_api::Environment> = std::sync::OnceLock::new();
    if let Some(e) = ENV.get() { return Ok(e); }
    let e = odbc_api::Environment::new().map_err(|e| e.to_string())?;
    let _ = ENV.set(e);
    ENV.get().ok_or_else(|| "ODBC environment unavailable".to_string())
}

#[cfg(windows)]
impl AccessConn {
    pub fn open(cs: &str) -> Result<AccessConn, String> {
        let conn = odbc_env()?.connect_with_connection_string(cs, odbc_api::ConnectionOptions::default()).map_err(|e| e.to_string())?;
        Ok(AccessConn { cs: cs.to_string(), conn: Some(conn) })
    }
}

#[cfg(windows)]
impl Conn for AccessConn {
    fn run(&mut self, sql: &str, _cancel: &AtomicBool) -> Result<QueryResult, String> {
        let conn = self.conn.as_ref().ok_or("The connection was lost")?;
        match conn.execute(sql, (), None).map_err(|e| e.to_string())? {
            Some(cur) => crate::db::read_cursor(cur),
            None => Ok(msg("Statement executed.")),
        }
    }
    fn begin(&mut self) -> Result<(), String> { self.conn.as_ref().ok_or("The connection was lost")?.set_autocommit(false).map_err(|e| e.to_string()) }
    fn commit(&mut self) -> Result<(), String> {
        let c = self.conn.as_ref().ok_or("The connection was lost")?;
        c.commit().map_err(|e| e.to_string())?;
        c.set_autocommit(true).map_err(|e| e.to_string())
    }
    fn rollback(&mut self) -> Result<(), String> {
        let c = self.conn.as_ref().ok_or("The connection was lost")?;
        c.rollback().map_err(|e| e.to_string())?;
        c.set_autocommit(true).map_err(|e| e.to_string())
    }
    // Access SQL has no BEGIN / COMMIT: the typed words switch ODBC auto-commit instead
    fn native_tx_text(&self) -> bool { false }
    fn alive(&mut self) -> bool { self.conn.as_ref().map(|c| !c.is_dead().unwrap_or(true)).unwrap_or(false) }
    fn reopen(&mut self) -> Result<(), String> {
        self.conn = Some(odbc_env()?.connect_with_connection_string(&self.cs, odbc_api::ConnectionOptions::default()).map_err(|e| e.to_string())?);
        Ok(())
    }
    fn close(&mut self) { self.conn = None; }
}

/// The dedicated connection of a query tab, created on first use (None for SQLite: it uses the open database).
pub fn make_conn(s: &mut Session) -> Result<Box<dyn Conn>, String> {
    match &s.kind {
        DbKind::Odbc { cs, sqlserver: true } => Ok(Box::new(TdsConn::open(cs)?)),
        #[cfg(windows)]
        DbKind::Odbc { cs, sqlserver: false } => Ok(Box::new(AccessConn::open(cs)?)),
        #[cfg(not(windows))]
        DbKind::Odbc { .. } => Err("Microsoft Access files can only be opened on Windows.".into()),
        DbKind::Mysql { .. } | DbKind::Pg { .. } => {
            let pg = matches!(s.kind, DbKind::Pg { .. });
            let n = s.net.clone().ok_or("No connection details for a second connection.")?;
            Ok(Box::new(SessConn { s: if pg { crate::net::open_pg(&n)? } else { crate::net::open_mysql(&n)? }, pg }))
        }
        DbKind::Sqlite { .. } => Err("SQLite uses the open database connection.".into()),
    }
}

/// Per tab: the transaction state and, for server databases, its own connection.
#[derive(Default)]
pub struct TabSession {
    pub tx: Tx,
    pub conn: Option<Box<dyn Conn>>,
}

impl TabSession {
    pub fn close(&mut self) {
        if let Some(c) = self.conn.as_mut() { c.close(); }
        self.conn = None;
        self.tx = Tx { autocommit: self.tx.autocommit, ..Tx::default() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Default)]
    struct Log { sent: Vec<String>, reopened: u32, closed: u32 }

    struct Fake {
        log: Rc<RefCell<Log>>,
        alive: bool,
        fail_with: Option<String>,
        closes_on_cancel: bool,
        pg: bool,
    }
    // the fake lives on one thread in these tests
    unsafe impl Send for Fake {}

    impl Fake {
        fn new() -> (Fake, Rc<RefCell<Log>>) {
            let log = Rc::new(RefCell::new(Log::default()));
            (Fake { log: log.clone(), alive: true, fail_with: None, closes_on_cancel: false, pg: false }, log)
        }
    }
    impl Conn for Fake {
        fn run(&mut self, sql: &str, _c: &AtomicBool) -> Result<QueryResult, String> {
            self.log.borrow_mut().sent.push(sql.to_string());
            if let Some(e) = self.fail_with.clone() { return Err(e); }
            Ok(QueryResult { cols: vec!["x".into()], rows: vec![vec!["1".into()]], message: "ok".into(), kinds: vec![] })
        }
        fn begin(&mut self) -> Result<(), String> { self.log.borrow_mut().sent.push("<begin>".into()); Ok(()) }
        fn commit(&mut self) -> Result<(), String> { self.log.borrow_mut().sent.push("<commit>".into()); Ok(()) }
        fn rollback(&mut self) -> Result<(), String> { self.log.borrow_mut().sent.push("<rollback>".into()); Ok(()) }
        fn alive(&mut self) -> bool { self.alive }
        fn reopen(&mut self) -> Result<(), String> { self.log.borrow_mut().reopened += 1; self.alive = true; Ok(()) }
        fn cancel_closes_session(&self) -> bool { self.closes_on_cancel }
        fn error_aborts_tx(&self) -> bool { self.pg }
        fn close(&mut self) { self.alive = false; self.log.borrow_mut().closed += 1; }
    }

    fn no() -> AtomicBool { AtomicBool::new(false) }

    #[test]
    fn auto_commit_off_begins_before_the_first_change_only() {
        let (mut c, log) = Fake::new();
        let mut tx = Tx { autocommit: false, ..Tx::default() };
        tx.run_statement(&mut c, 1, "SELECT 1", &no()).unwrap();
        assert!(!tx.open);
        tx.run_statement(&mut c, 1, "UPDATE t SET a = 1 WHERE b = 2", &no()).unwrap();
        tx.run_statement(&mut c, 1, "DELETE FROM t WHERE b = 3", &no()).unwrap();
        assert!(tx.open && tx.stmts == 2);
        assert_eq!(log.borrow().sent.iter().filter(|s| *s == "<begin>").count(), 1);
        assert!(tx.badge().unwrap().starts_with("Transaction open \u{00B7} 2 statements"));
        tx.run_statement(&mut c, 1, "COMMIT", &no()).unwrap();
        assert!(!tx.open && tx.badge().is_none());
    }

    #[test]
    fn typed_begin_commit_rollback_are_tracked_and_access_maps_them() {
        let (mut c, log) = Fake::new();
        let mut tx = Tx::default();
        tx.run_statement(&mut c, 3, "BEGIN", &no()).unwrap();
        assert!(tx.open);
        assert!(tx.run_statement(&mut c, 3, "BEGIN", &no()).is_err());
        tx.run_statement(&mut c, 3, "UPDATE t SET a = 1 WHERE id = 1", &no()).unwrap();
        tx.run_statement(&mut c, 3, "rollback", &no()).unwrap();
        assert!(!tx.open);
        assert_eq!(log.borrow().sent, vec!["BEGIN", "UPDATE t SET a = 1 WHERE id = 1", "rollback"]);
        // an engine without BEGIN text (Access) gets the calls instead
        struct NoText(Fake);
        unsafe impl Send for NoText {}
        impl Conn for NoText {
            fn run(&mut self, s: &str, c: &AtomicBool) -> Result<QueryResult, String> { self.0.run(s, c) }
            fn begin(&mut self) -> Result<(), String> { self.0.begin() }
            fn commit(&mut self) -> Result<(), String> { self.0.commit() }
            fn rollback(&mut self) -> Result<(), String> { self.0.rollback() }
            fn native_tx_text(&self) -> bool { false }
        }
        let (f, log) = Fake::new();
        let mut a = NoText(f);
        let mut tx = Tx::default();
        tx.run_statement(&mut a, 2, "BEGIN TRANSACTION", &no()).unwrap();
        tx.run_statement(&mut a, 2, "COMMIT", &no()).unwrap();
        assert_eq!(log.borrow().sent, vec!["<begin>", "<commit>"]);
    }

    #[test]
    fn reconnects_only_when_no_transaction_is_open() {
        let (mut c, log) = Fake::new();
        let mut tx = Tx::default();
        c.alive = false;
        tx.run_statement(&mut c, 1, "SELECT 1", &no()).unwrap();
        assert_eq!(log.borrow().reopened, 1);
        // dropped while a transaction is open: no reconnect, clear message, state unknown
        tx.run_statement(&mut c, 1, "BEGIN TRAN", &no()).unwrap();
        c.alive = false;
        let e = tx.run_statement(&mut c, 1, "SELECT 2", &no()).unwrap_err();
        assert!(e.contains("connection was lost") && e.contains("rolled back the open transaction"));
        assert_eq!(log.borrow().reopened, 1);
        assert!(tx.unknown && !tx.open && tx.notice.is_some());
        // the next successful Run clears the unknown state
        tx.run_statement(&mut c, 1, "SELECT 3", &no()).unwrap();
        assert!(!tx.unknown && log.borrow().reopened == 2);
    }

    #[test]
    fn connection_lost_during_a_statement_in_a_transaction() {
        let (mut c, _log) = Fake::new();
        let mut tx = Tx::default();
        tx.run_statement(&mut c, 4, "BEGIN", &no()).unwrap();
        c.fail_with = Some("server closed the connection unexpectedly".into());
        let e = tx.run_statement(&mut c, 4, "UPDATE t SET a = 1 WHERE b = 1", &no()).unwrap_err();
        assert!(e.contains("rolled back the open transaction"));
        assert!(tx.unknown && !tx.open);
        // an ordinary error keeps the transaction open (PostgreSQL then needs ROLLBACK)
        let (mut c, _l) = Fake::new();
        c.pg = true;
        let mut tx = Tx::default();
        tx.run_statement(&mut c, 4, "BEGIN", &no()).unwrap();
        c.fail_with = Some("syntax error".into());
        assert!(tx.run_statement(&mut c, 4, "SELEC", &no()).is_err());
        assert!(tx.open && tx.needs_rollback && !tx.unknown);
    }

    #[test]
    fn sql_server_cancel_reports_the_rollback_and_others_keep_the_session() {
        let (mut c, log) = Fake::new();
        c.closes_on_cancel = true;
        let mut tx = Tx::default();
        tx.run_statement(&mut c, 1, "BEGIN TRANSACTION", &no()).unwrap();
        tx.on_cancel(&mut c);
        assert!(!tx.open && tx.unknown);
        assert!(tx.notice.as_deref().unwrap().contains("server rolled back the open transaction"));
        assert_eq!(log.borrow().closed, 1);
        let (mut c, _l) = Fake::new();
        c.pg = true;
        let mut tx = Tx::default();
        tx.run_statement(&mut c, 4, "BEGIN", &no()).unwrap();
        tx.on_cancel(&mut c);
        assert!(tx.open && tx.needs_rollback);
        let (mut c, _l) = Fake::new();
        let mut tx = Tx::default();
        tx.run_statement(&mut c, 3, "START TRANSACTION", &no()).unwrap();
        tx.on_cancel(&mut c);
        assert!(tx.open && !tx.needs_rollback);
    }

    #[test]
    fn scripts_stop_at_the_first_error_and_report_lines() {
        let (mut c, _l) = Fake::new();
        let mut tx = Tx::default();
        let stmts = crate::split::split("SELECT 1;\nSELECT 2;\nSELECT 3", 0);
        let out = run_script(&mut tx, &mut c, 0, &stmts, 1, true, &no());
        assert_eq!(out.results.len(), 3);
        assert_eq!(out.msgs.iter().map(|m| m.line).collect::<Vec<_>>(), vec![1, 2, 3]);
        c.fail_with = Some("boom".into());
        let out = run_script(&mut tx, &mut c, 0, &stmts, 10, true, &no());
        assert_eq!(out.msgs.len(), 1);
        assert_eq!(out.error_line, Some(10));
        let out = run_script(&mut tx, &mut c, 0, &stmts, 10, false, &no());
        assert_eq!(out.msgs.len(), 3);
        assert_eq!(out.msgs.iter().filter(|m| !m.ok).count(), 3);
    }

    // ---- real SQLite

    fn sqlite_checks(encrypted: bool) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tx.db");
        let mut s = Session::new_sqlite(&path, if encrypted { Some("pw") } else { None }).unwrap();
        s.run("CREATE TABLE t(id INTEGER PRIMARY KEY, v TEXT); INSERT INTO t(v) VALUES ('a')").unwrap();
        let count = |s: &mut Session| s.run("SELECT COUNT(*) FROM t").unwrap().rows[0][0].clone();
        let mut tx = Tx { autocommit: false, ..Tx::default() };
        {
            let mut c = MainSqlite(&mut s);
            tx.run_statement(&mut c, 0, "INSERT INTO t(v) VALUES ('b')", &no()).unwrap();
            tx.run_statement(&mut c, 0, "INSERT INTO t(v) VALUES ('c')", &no()).unwrap();
        }
        assert!(tx.open && tx.stmts == 2);
        assert!(s.has_transaction());
        assert_eq!(count(&mut s), "3");
        if !encrypted {
            // a second connection sees nothing until Commit
            let other = rusqlite::Connection::open(&path).unwrap();
            let n: i64 = other.query_row("SELECT COUNT(*) FROM t", [], |r| r.get(0)).unwrap();
            assert_eq!(n, 1);
            {
                let mut c = MainSqlite(&mut s);
                tx.run_statement(&mut c, 0, "COMMIT", &no()).unwrap();
            }
            let n: i64 = other.query_row("SELECT COUNT(*) FROM t", [], |r| r.get(0)).unwrap();
            assert_eq!(n, 3);
        } else {
            let mut c = MainSqlite(&mut s);
            tx.run_statement(&mut c, 0, "COMMIT", &no()).unwrap();
        }
        assert!(!tx.open && !s.has_transaction());
        // Rollback undoes
        {
            let mut c = MainSqlite(&mut s);
            tx.run_statement(&mut c, 0, "DELETE FROM t WHERE id > 0", &no()).unwrap();
            assert!(tx.open);
            tx.run_statement(&mut c, 0, "ROLLBACK", &no()).unwrap();
        }
        assert_eq!(count(&mut s), "3");
        // typed BEGIN / COMMIT are tracked, and an open transaction is seen by the navigation check
        {
            let mut c = MainSqlite(&mut s);
            let mut tx2 = Tx::default();
            tx2.run_statement(&mut c, 0, "BEGIN", &no()).unwrap();
            tx2.run_statement(&mut c, 0, "UPDATE t SET v = 'z' WHERE id = 1", &no()).unwrap();
            assert!(tx2.open);
            assert!(tx2.open && tx2.stmts == 1);
            tx2.run_statement(&mut c, 0, "COMMIT", &no()).unwrap();
            assert!(!tx2.open);
        }
        assert_eq!(s.run("SELECT v FROM t WHERE id = 1").unwrap().rows[0][0], "z");
    }

    #[test]
    fn sqlite_transactions_plain() { sqlite_checks(false); }

    #[test]
    fn sqlite_transactions_encrypted() { sqlite_checks(true); }
}
