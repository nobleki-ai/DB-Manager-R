use crate::{App, QueryResult, Session, db, egui};
use std::{sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}, mpsc}, time::{Duration, Instant}};

struct QueryReply {
    session: Session,
    result: Result<QueryResult, String>,
    elapsed_ms: u128,
    tables: Option<Result<Vec<String>, String>>,
    columns: Option<Result<Vec<(String, String)>, String>>,
    meta: Option<crate::paging::PageMeta>,
    script: Option<crate::session::ScriptOut>,
    tabsess: Option<crate::session::TabSession>,
}

pub struct QueryJob {
    receiver: mpsc::Receiver<QueryReply>,
    cancel: Arc<AtomicBool>,
    sqlite_interrupt: Option<rusqlite::InterruptHandle>,
    pg_cancel: Option<postgres::CancelToken>,
    mysql_cancel: Option<(db::NetInfo, u32)>,
    pub table: Option<String>,
    pub offset: usize,
    pub active_tab: usize,
    pub cancel_supported: bool,
    pub req: Option<crate::paging::PageReq>,
    pub is_script: bool,
    pub tab_cancel: Arc<Mutex<Option<crate::session::TabCancel>>>,
}

impl QueryJob {
    pub fn request_cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(handle) = &self.sqlite_interrupt { handle.interrupt(); }
    }
}

pub struct State {
    pub job: Option<QueryJob>,
    pub offset: usize,
    pub next_page: bool,
    pub show_exit: bool,
    pub allow_exit: bool,
    pub backup: bool,
    pub driver_report: Option<String>,
    pub demo_dir: Option<tempfile::TempDir>,
    pub page_req: Option<crate::paging::PageReq>,
    pub script_req: Option<crate::script_ui::ScriptReq>,
}

impl Default for State {
    fn default() -> Self {
        Self { job: None, offset: 0, next_page: false, show_exit: false, allow_exit: false, backup: false, driver_report: None, demo_dir: None, page_req: None, script_req: None }
    }
}

impl App {
    pub fn restore_next_table(&mut self) {
        while self.safety.job.is_none() && self.cancel_reply.is_none() && !self.restore.is_empty() {
            let table = self.restore.remove(0);
            self.open_table(&table, false);
            if self.session.is_none() { break; }
        }
    }

    pub fn changes_guard(&mut self) -> bool { self.changes_guard_with(true) }

    /// `server_tx`: also refuse while a server transaction is open in any tab (tab switching is allowed).
    pub fn changes_guard_with(&mut self, server_tx: bool) -> bool {
        if self.session.as_ref().is_some_and(|s| s.save_error.is_some()) {
            self.status = "The database has unsaved data after a save failure. Retry saving before leaving this connection.".into();
            return false;
        }
        if self.safety.job.is_some() || self.cancel_reply.is_some() {
            self.status = "Wait for the running query or cancel it first.".into();
            return false;
        }
        if !self.pending.is_empty() || self.edit.is_some() {
            self.show_pending = !self.pending.is_empty();
            self.status = "Unsaved changes: finish the active cell, then apply or discard pending edits first.".into();
            return false;
        }
        if server_tx && self.any_server_tx_open() {
            self.sui.tx_prompt = true;
            self.status = "A transaction is open. Commit or roll it back first.".into();
            return false;
        }
        if self.session.as_ref().is_some_and(Session::has_transaction) {
            self.status = "An SQL transaction is open. Run COMMIT or ROLLBACK before leaving this connection.".into();
            return false;
        }
        true
    }

    pub fn start_query(&mut self, sql: String, table: Option<String>, offset: usize) {
        let page = self.safety.page_req.take();
        let script = self.safety.script_req.take();
        if self.screenshot.is_some() {
            if let Some(req) = &script {
                if let Some(mut session) = self.session.take() {
                    let never = AtomicBool::new(false);
                    let mut ts = std::mem::take(&mut self.ss.ts);
                    let out = if req.eng == 0 {
                        let mut c = crate::session::MainSqlite(&mut session);
                        crate::session::run_script(&mut ts.tx, &mut c, 0, &req.stmts, req.line_base, req.stop, &never)
                    } else { Default::default() };
                    self.ss.ts = ts;
                    self.session = Some(session);
                    self.apply_script(out);
                }
                return;
            }
        }
        if self.screenshot.is_some() {
            if let Some(mut session) = self.session.take() {
                let never = AtomicBool::new(false);
                let res = match &page {
                    Some(req) => crate::paging::load(&mut session, req, &never).map(|(r, m)| (r, Some(m))),
                    None => match &table { Some(t) => session.browse_page_sql(t, offset), None => Ok(sql) }.and_then(|sql| session.run(&sql)).map(|r| (r, None)),
                };
                match res {
                    Ok((mut result, meta)) => {
                        if let Some(m) = meta { self.apply_page_meta(page.as_ref().unwrap(), m, &result); }
                        if page.is_none() {
                            self.safety.offset = offset;
                            self.safety.next_page = table.is_some() && result.rows.len() > db::PAGE_ROWS;
                            if table.is_some() { result.rows.truncate(db::PAGE_ROWS); }
                        }
                        self.result = result;
                        self.browse_table = table;
                        self.status = self.result.message.clone();
                        if let Some(t) = &self.browse_table {
                            match session.schema(t) {
                                Ok((cols, _)) => { self.col_cache.insert(t.clone(), cols); self.expanded.insert(t.clone()); }
                                Err(e) => self.status = format!("Query completed; could not load columns: {e}"),
                            }
                        }
                    }
                    Err(e) => self.status = format!("Error: {e}"),
                }
                self.session = Some(session);
            }
            return;
        }
        if self.safety.job.is_some() || self.cancel_reply.is_some() || !self.pending.is_empty() || self.edit.is_some() {
            self.status = "Apply or discard pending edits and wait for any running query first.".into();
            return;
        }
        let Some(mut session) = self.session.take() else { self.status = "Connect to a database first.".into(); return };
        session.backup_before_write = self.safety.backup;
        let cancel = Arc::new(AtomicBool::new(false));
        let sqlite_interrupt = match &session.kind { db::Kind::Sqlite { conn, .. } => Some(conn.get_interrupt_handle()), _ => None };
        let pg_cancel = match &session.kind { db::Kind::Pg { client } => Some(client.borrow().cancel_token()), _ => None };
        let mysql_cancel = match (&session.kind, &session.net) { (db::Kind::Mysql { conn }, Some(n)) => Some((n.clone(), conn.borrow().connection_id())), _ => None };
        let cancel_supported = session.engine() != 2;
        let (sender, receiver) = mpsc::channel();
        // Keep ownership recoverable if the OS refuses to create the worker.
        let holder = Arc::new(Mutex::new(Some(session)));
        let worker_holder = holder.clone();
        let flag = cancel.clone();
        let worker_table = table.clone();
        let worker_page = page.clone();
        let is_script = script.is_some();
        let worker_script = script;
        let mut tabsess = if is_script { Some(std::mem::take(&mut self.ss.ts)) } else { None };
        let tab_cancel: Arc<Mutex<Option<crate::session::TabCancel>>> = Default::default();
        let slot = tab_cancel.clone();
        let thread = std::thread::Builder::new().name("database-query".into()).spawn(move || {
            let mut session = worker_holder.lock().expect("query ownership").take().expect("query session");
            let started = Instant::now();
            let setup = if let db::Kind::Sqlite { conn, .. } = &mut session.kind {
                let flag = flag.clone();
                conn.progress_handler(1000, Some(move || flag.load(Ordering::Relaxed))).map_err(|e| e.to_string())
            } else { Ok(()) };
            let mut meta = None;
            let mut script_out = None;
            let result = setup.and_then(|_| {
                if flag.load(Ordering::Relaxed) { return Err("Query cancelled before execution.".into()); }
                if let (Some(req), Some(ts)) = (&worker_script, tabsess.as_mut()) {
                    let out = if req.eng == 0 {
                        let mut c = crate::session::MainSqlite(&mut session);
                        crate::session::run_script(&mut ts.tx, &mut c, 0, &req.stmts, req.line_base, req.stop, &flag)
                    } else {
                        if ts.conn.is_none() {
                            let c = crate::session::make_conn(&mut session)?;
                            if let Ok(mut g) = slot.lock() { *g = c.cancel_handle(); }
                            ts.conn = Some(c);
                        }
                        let c = ts.conn.as_mut().unwrap();
                        crate::session::run_script(&mut ts.tx, c.as_mut(), req.eng, &req.stmts, req.line_base, req.stop, &flag)
                    };
                    script_out = Some(out);
                    return Ok(QueryResult::default());
                }
                if let Some(req) = &worker_page {
                    let (r, m) = crate::paging::load(&mut session, req, &flag)?;
                    meta = Some(m);
                    return Ok(r);
                }
                let sql = match &worker_table { Some(table) => session.browse_page_sql(table, offset)?, None => sql };
                if let db::Kind::Odbc { cs, sqlserver: true } = &session.kind {
                    crate::tds::run_cancellable(cs, &sql, flag.clone())
                } else { session.run(&sql) }
            });
            let tables = if result.is_ok() && !flag.load(Ordering::Relaxed) { Some(session.list_tables()) } else { None };
            let columns = if result.is_ok() && !flag.load(Ordering::Relaxed) {
                worker_table.as_ref().map(|t| session.schema(t).map(|s| s.0))
            } else { None };
            let reset = if let db::Kind::Sqlite { conn, .. } = &mut session.kind {
                conn.progress_handler(0, None::<fn() -> bool>).map_err(|e| e.to_string())
            } else { Ok(()) };
            let result = reset.and(result).map(|mut r| {
                if worker_table.is_some() && worker_page.is_none() && session.engine() == 2 {
                    r.rows = r.rows.into_iter().skip(offset).collect();
                }
                r
            });
            let _ = sender.send(QueryReply { session, result, elapsed_ms: started.elapsed().as_millis(), tables, columns, meta, script: script_out, tabsess });
        });
        match thread {
            Ok(_) => {
                self.safety.job = Some(QueryJob { receiver, cancel, sqlite_interrupt, pg_cancel, mysql_cancel, table, offset, active_tab: self.active, cancel_supported, req: page, is_script, tab_cancel });
                self.status = "Running query in the background...".into();
            }
            Err(e) => {
                self.session = holder.lock().expect("query ownership").take();
                self.status = format!("Could not start the query: {e}");
            }
        }
    }

    pub fn poll_query(&mut self, ctx: &egui::Context) {
        if self.cancel_reply.is_some() { ctx.request_repaint_after(Duration::from_millis(50)); return; }
        let Some(job) = &self.safety.job else { return };
        match job.receiver.try_recv() {
            Ok(QueryReply { session, result, elapsed_ms, tables, columns, meta, script, tabsess }) => {
                let job = self.safety.job.take().unwrap();
                self.session = Some(session);
                if let Some(ts) = tabsess { self.ss.ts = ts; }
                self.last_ms = Some(elapsed_ms);
                let succeeded = result.is_ok();
                match result {
                    Ok(mut result) => {
                        if let (Some(m), Some(req)) = (meta, job.req.as_ref()) {
                            self.apply_page_meta(req, m, &result);
                        } else {
                            self.safety.offset = job.offset;
                            self.safety.next_page = job.table.is_some() && result.rows.len() > db::PAGE_ROWS;
                            if job.table.is_some() { result.rows.truncate(db::PAGE_ROWS); result.message = format!("{} rows on this page.", result.rows.len()); }
                        }
                        self.browse_table = job.table;
                        self.result = result;
                        self.selected.clear();
                        self.focus_row = None;
                        self.status = if job.cancel.load(Ordering::Relaxed) { "Cancellation was requested, but the operation completed. Review the result before retrying.".into() } else { self.result.message.clone() };
                        if let Some(out) = script { self.apply_script(out); }
                        if self.active != job.active_tab { self.status = "Query completed; result returned to its original tab.".into(); }
                    }
                    Err(e) => self.status = format!("Query stopped: {e}. A cancellation does not undo earlier committed statements."),
                }
                if let Some(tables) = tables {
                    match tables { Ok(tables) => self.tables = tables, Err(e) => self.status = format!("Query completed; could not refresh tables: {e}") }
                }
                if let Some(columns) = columns {
                    match columns {
                        Ok(cols) => if let Some(table) = &self.browse_table { self.col_cache.insert(table.clone(), cols); self.expanded.insert(table.clone()); },
                        Err(e) => self.status = format!("Query completed; could not refresh columns: {e}"),
                    }
                }
                if succeeded { if let Some(req) = job.req.as_ref() { self.maybe_count(req, ctx); } }
                if !self.restore.is_empty() {
                    if !succeeded || self.session.as_ref().is_some_and(|s| s.save_error.is_some()) { self.restore.clear(); self.status.push_str(" Remaining saved tabs were not reopened."); }
                    else { self.restore_next_table(); }
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.safety.job = None;
                self.status = "The query worker stopped unexpectedly; reopen the connection and verify any writes before retrying.".into();
            }
            Err(mpsc::TryRecvError::Empty) => { ctx.request_repaint_after(Duration::from_millis(50)); }
        }
    }

    pub fn safety_windows(&mut self, ctx: &egui::Context) {
        if let Some(error) = self.session.as_ref().and_then(|s| s.save_error.clone()) {
            egui::Modal::new(egui::Id::new("database-save-failed")).show(ctx, |ui| {
                ui.heading("Database NOT saved");
                ui.colored_label(ui.visuals().error_fg_color, error);
                ui.label("Your working database is still in memory. Do not close this app until it is saved.");
                if ui.button("Retry saving").clicked() {
                    if let Some(s) = &mut self.session {
                        self.status = match s.persist() { Ok(()) => "Database saved. Review pending edits before retrying them.".into(), Err(e) => format!("Save still failed: {e}") };
                    }
                }
                if ui.button("Save encrypted recovery copy...").clicked() {
                    if let Some(path) = rfd::FileDialog::new().set_file_name("database-recovery.db").save_file() {
                        if let Some(s) = &mut self.session {
                            self.status = match s.snapshot_bytes().and_then(|bytes| crate::db_safety::atomic_write(&path, &bytes)) { Ok(()) => "Recovery copy saved. You may close the app and reopen that copy; the original save error remains active.".into(), Err(e) => format!("Recovery copy failed: {e}") };
                        }
                    }
                }
                ui.label(&self.status);
            });
        }
        if let Some(job) = &self.safety.job {
            egui::Modal::new(egui::Id::new("query-progress")).show(ctx, |ui| {
                ui.heading("Running query");
                ui.spinner();
                ui.label("The database is busy. Your window remains responsive.");
                if job.cancel_supported {
                    if ui.add_enabled(!job.cancel.load(Ordering::Relaxed), egui::Button::new("Cancel query")).clicked() {
                        job.request_cancel();
                        let mut pg = job.pg_cancel.clone();
                        let mut mysql = job.mysql_cancel.clone();
                        if job.is_script {
                            pg = None;
                            mysql = None;
                            if let Ok(g) = job.tab_cancel.lock() {
                                match &*g {
                                    Some(crate::session::TabCancel::Pg(t)) => pg = Some(t.clone()),
                                    Some(crate::session::TabCancel::Mysql(i, id)) => mysql = Some((i.clone(), *id)),
                                    None => {}
                                }
                            }
                        }
                        if pg.is_some() || mysql.is_some() {
                            let context = ctx.clone();
                            let (tx, rx) = mpsc::channel();
                            match std::thread::Builder::new().name("cancel-query".into()).spawn(move || {
                                let result = if let Some(token) = pg {
                                    native_tls::TlsConnector::new().map_err(|e| e.to_string()).and_then(|tls| token.cancel_query(postgres_native_tls::MakeTlsConnector::new(tls)).map_err(|e| e.to_string()))
                                } else if let Some((info, id)) = mysql {
                                    crate::net::open_mysql(&info).and_then(|mut s| s.run(&format!("KILL QUERY {id}")).map(|_| ()))
                                } else { Ok(()) };
                                let _ = tx.send(result);
                                context.request_repaint();
                            }) {
                                Ok(_) => self.cancel_reply = Some(rx),
                                Err(e) => self.status = format!("Could not send cancellation: {e}"),
                            }
                        }
                    }
                } else { ui.label("Access uses a 30-second query timeout (driver support required); it has no safe cancellation handle in this version."); }
                ui.label(&self.status);
                ui.weak("Cancellation cannot undo already committed work. Wait for confirmation before retrying a write.");
            });
        }
        if let Some(reply) = &self.cancel_reply {
            match reply.try_recv() {
                Ok(result) => { self.cancel_reply = None; if let Err(e) = result { self.status = format!("Cancellation request failed: {e}"); } }
                Err(mpsc::TryRecvError::Disconnected) => { self.cancel_reply = None; self.status = "The cancellation worker stopped before confirming the request.".into(); }
                Err(mpsc::TryRecvError::Empty) => { ctx.request_repaint_after(Duration::from_millis(50)); }
            }
        }
        if let Some(report) = self.safety.driver_report.clone() {
            let mut open = true;
            egui::Window::new("Access driver diagnostic").open(&mut open).show(ctx, |ui| { ui.label(report); });
            if !open { self.safety.driver_report = None; }
        }
        if self.screenshot.is_none() && ctx.input(|i| i.viewport().close_requested()) && !self.safety.allow_exit {
            if self.safety.job.is_some() || self.cancel_reply.is_some() || !self.pending.is_empty() || self.edit.is_some() || self.any_server_tx_open() || self.session.as_ref().is_some_and(|s| s.has_transaction() || s.save_error.is_some()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.safety.show_exit = true;
            }
        }
        if self.safety.show_exit {
            egui::Modal::new(egui::Id::new("unsaved-exit")).show(ctx, |ui| {
                ui.heading("Unsaved work");
                ui.label("Apply or discard pending cell edits and COMMIT or ROLLBACK any SQL transaction before closing.");
                if self.safety.job.is_some() { ui.label("Wait for the running query to finish or cancel it first."); }
                if self.any_server_tx_open() {
                    ui.label("A transaction is open. The server rolls back an open transaction when the connection closes.");
                    ui.horizontal(|ui| {
                        if self.safety.job.is_none() && ui.button("Commit").clicked() { self.sui.tx_prompt = false; self.go_to_tx_tab_pub(); self.tx_command("COMMIT"); }
                        if self.safety.job.is_none() && ui.button("Roll back").clicked() { self.sui.tx_prompt = false; self.go_to_tx_tab_pub(); self.tx_command("ROLLBACK"); }
                    });
                }
                if ui.button("Keep working").clicked() { self.safety.show_exit = false; self.show_pending = !self.pending.is_empty(); }
                if self.safety.job.is_none() && self.cancel_reply.is_none() && ui.button("Discard unsaved work and exit").clicked() {
                    self.safety.allow_exit = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        }
    }
}

impl App {
    /// Remember where this page starts and ends (for keyset paging) and what the table looks like.
    pub fn apply_page_meta(&mut self, req: &crate::paging::PageReq, m: crate::paging::PageMeta, result: &QueryResult) {
        let names = crate::paging::spec_of(req, &m.base).order_result_names();
        self.bv.first_key = result.rows.first().and_then(|r| crate::browse::key_of(&result.cols, &names, r));
        self.bv.last_key = result.rows.last().and_then(|r| crate::browse::key_of(&result.cols, &names, r));
        self.bv.page_no = req.page_no.max(1);
        self.bv.jumped = req.jumped || (self.bv.jumped && !matches!(req.mode, crate::browse::Mode::First));
        self.bv.has_before = m.more_before;
        self.safety.next_page = m.more_after;
        self.safety.offset = match &req.mode { crate::browse::Mode::Offset(n) => *n, _ => (self.bv.page_no - 1) * db::PAGE_ROWS };
        if let Some(c) = m.count {
            if let Ok(n) = c { self.bv.count = Some(n); self.bv.count_exact = true; self.bv.count_sig = req.view_sig(); }
        }
        self.bv.base = Some(m.base);
    }
}
