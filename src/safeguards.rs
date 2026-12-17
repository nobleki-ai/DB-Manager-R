use crate::{App, QueryResult, Session, db, egui};
use std::{sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}, mpsc}, time::{Duration, Instant}};

struct QueryReply {
    session: Session,
    result: Result<QueryResult, String>,
    elapsed_ms: u128,
    tables: Option<Result<Vec<String>, String>>,
    columns: Option<Result<Vec<(String, String)>, String>>,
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
}

impl Default for State {
    fn default() -> Self {
        Self { job: None, offset: 0, next_page: false, show_exit: false, allow_exit: false, backup: false, driver_report: None, demo_dir: None }
    }
}

impl App {
    pub fn changes_guard(&mut self) -> bool {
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
        if self.session.as_ref().is_some_and(Session::has_transaction) {
            self.status = "An SQL transaction is open. Run COMMIT or ROLLBACK before leaving this connection.".into();
            return false;
        }
        true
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
        if let Some(report) = self.safety.driver_report.clone() {
            let mut open = true;
            egui::Window::new("Access driver diagnostic").open(&mut open).show(ctx, |ui| { ui.label(report); });
            if !open { self.safety.driver_report = None; }
        }
        if self.screenshot.is_none() && ctx.input(|i| i.viewport().close_requested()) && !self.safety.allow_exit {
            if self.safety.job.is_some() || self.cancel_reply.is_some() || !self.pending.is_empty() || self.edit.is_some() || self.session.as_ref().is_some_and(|s| s.has_transaction() || s.save_error.is_some()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.safety.show_exit = true;
            }
        }
        if self.safety.show_exit {
            egui::Modal::new(egui::Id::new("unsaved-exit")).show(ctx, |ui| {
                ui.heading("Unsaved work");
                ui.label("Apply or discard pending cell edits and COMMIT or ROLLBACK any SQL transaction before closing.");
                if self.safety.job.is_some() { ui.label("Wait for the running query to finish or cancel it first."); }
                if ui.button("Keep working").clicked() { self.safety.show_exit = false; self.show_pending = !self.pending.is_empty(); }
                if self.safety.job.is_none() && self.cancel_reply.is_none() && ui.button("Discard unsaved work and exit").clicked() {
                    self.safety.allow_exit = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        }
    }
}
