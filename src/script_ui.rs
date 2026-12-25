//! The SQL editor side of DB-2: run selection / current statement, transactions per tab,
//! the production guard dialogs, and the Messages area with several result sets.
use crate::danger::{self, Finding, Level};
use crate::db::{self, QueryResult};
use crate::guard::{Env, Guard};
use crate::session::{self, ScriptOut, StmtMsg, TabSession};
use crate::split::{self, Stmt};
use crate::{egui, App};

#[derive(Default)]
pub struct ScriptState {
    pub ts: TabSession,
    pub results: Vec<QueryResult>,
    pub result_idx: usize,
    pub msgs: Vec<StmtMsg>,
}

impl Clone for ScriptState {
    /// a copied tab starts with a fresh connection of its own
    fn clone(&self) -> Self {
        ScriptState { ts: TabSession { tx: session::Tx { autocommit: self.ts.tx.autocommit, ..Default::default() }, conn: None }, results: self.results.clone(), result_idx: self.result_idx, msgs: self.msgs.clone() }
    }
}

pub struct ScriptReq {
    pub stmts: Vec<Stmt>,
    pub line_base: usize,
    pub stop: bool,
    pub eng: u8,
}

pub struct GuardDlg {
    pub findings: Vec<Finding>,
    /// Production: "This will change N rows" text per finding
    pub counts: Vec<String>,
    pub stmts: Vec<Stmt>,
    pub line_base: usize,
    pub typed: Vec<String>,
}

pub struct Ui {
    pub stop_first: bool,
    pub dev_warn: bool,
    pub guard_dlg: Option<GuardDlg>,
    pub show_unlock: bool,
    pub unlock_typed: String,
    /// connections (by index) unlocked for this session
    pub unlocked: std::collections::HashSet<usize>,
    pub tx_prompt: bool,
    pub(crate) change: Option<crate::guard_ui::Change>,
    /// editor selection / cursor as char indexes (anchor, cursor)
    pub ed_cursor: (usize, usize),
    pub editor_id: Option<egui::Id>,
    pub goto_line: Option<usize>,
    pub select_chars: Option<(usize, usize)>,
}

impl Default for Ui {
    fn default() -> Self {
        let dev_warn = crate::settings_get("dev_warnings").map(|v| v != "off").unwrap_or(true);
        Ui { stop_first: true, dev_warn, guard_dlg: None, show_unlock: false, unlock_typed: String::new(), unlocked: Default::default(), tx_prompt: false, change: None, ed_cursor: (0, 0), editor_id: None, goto_line: None, select_chars: None }
    }
}

fn char_to_byte(s: &str, c: usize) -> usize { s.char_indices().nth(c).map(|(b, _)| b).unwrap_or(s.len()) }
fn byte_to_char(s: &str, b: usize) -> usize { s[..b.min(s.len())].chars().count() }

impl App {
    pub fn guard(&self) -> Guard {
        match self.active_conn.and_then(|i| self.conns.get(i)) {
            Some(c) => Guard { env: Env::from_u8(c.env), always_read_only: c.ro, unlocked: self.active_conn.map(|i| self.sui.unlocked.contains(&i)).unwrap_or(false) },
            None => Guard::default(),
        }
    }

    pub fn engine_now(&self) -> u8 { self.session.as_ref().map(|s| s.engine()).unwrap_or(0) }

    /// Edit mode is blocked on an always-read-only Production connection until it is unlocked.
    pub fn edit_allowed(&mut self) -> bool {
        if self.guard().locked() {
            self.status = "This Production connection is read-only. Use Unlock for this session (type the database name) to edit.".into();
            self.sui.show_unlock = true;
            self.sui.unlock_typed.clear();
            return false;
        }
        true
    }

    pub fn db_name_for_unlock(&self) -> String {
        match self.active_conn.and_then(|i| self.conns.get(i)) {
            Some(c) => match &c.src {
                crate::Src::Net(n) => n.db.clone(),
                crate::Src::Odbc(cs, true, _) => cs.split(';').find_map(|p| { let p = p.trim(); p.strip_prefix("Database=").or_else(|| p.strip_prefix("Initial Catalog=")).map(|v| v.to_string()) }).unwrap_or_else(|| c.name.clone()),
                _ => c.name.clone(),
            },
            None => String::new(),
        }
    }

    pub fn any_server_tx_open(&self) -> bool {
        let here = self.engine_now() != 0 && self.ss.ts.tx.open;
        here || self.tabs.iter().enumerate().any(|(i, t)| i != self.active && t.ss.ts.tx.open)
    }

    /// F5 / Run (selection or everything) and Ctrl+Enter (statement under the cursor).
    pub fn run_editor(&mut self, current: bool) {
        let eng = self.engine_now();
        let (a, b) = self.sui.ed_cursor;
        let (lo, hi) = (a.min(b), a.max(b));
        if !current && lo != hi {
            let (bl, bh) = (char_to_byte(&self.sql, lo), char_to_byte(&self.sql, hi));
            let text = self.sql[bl..bh].to_string();
            let line_base = 1 + self.sql[..bl].matches('\n').count();
            return self.begin_run(text, line_base);
        }
        if !current {
            return self.begin_run(self.sql.clone(), 1);
        }
        let stmts = split::split(&self.sql, eng);
        let pos = char_to_byte(&self.sql, b);
        match split::statement_at(&stmts, pos) {
            Some(i) => {
                let s = stmts[i].clone();
                self.sui.select_chars = Some((byte_to_char(&self.sql, s.start), byte_to_char(&self.sql, s.end)));
                self.begin_run(s.text.clone(), s.line);
            }
            None => self.status = "There is no statement here.".into(),
        }
    }

    pub fn begin_run(&mut self, text: String, line_base: usize) {
        if text.trim().is_empty() { self.status = "Type some SQL first.".into(); return; }
        if self.session.is_none() { self.status = "Connect to a database first.".into(); return; }
        let eng = self.engine_now();
        let stmts = split::split(&text, eng);
        if stmts.is_empty() { self.status = "There is no statement to run.".into(); return; }
        // history of what was run
        let t = text.trim().to_string();
        self.history.retain(|h| *h != t);
        self.history.insert(0, t);
        self.history.truncate(100);
        if self.screenshot.is_none() {
            crate::save_list(&crate::hist_file("history.txt"), &self.history.iter().map(|h| crate::esc(h)).collect::<Vec<_>>());
        }
        let g = self.guard();
        let blocked = g.blocked_statements(&stmts, eng);
        if !blocked.is_empty() {
            self.status = format!("Blocked: this Production connection is read-only (line {}: {}). Unlock it for this session to run changes.", blocked[0].0 + line_base - 1, blocked[0].1);
            self.sui.show_unlock = true;
            self.sui.unlock_typed.clear();
            return;
        }
        let findings = danger::analyze(&stmts, eng, g.is_prod(), self.sui.dev_warn);
        if findings.is_empty() {
            return self.exec_script(stmts, line_base);
        }
        // Production: count the rows an UPDATE / DELETE with WHERE will touch
        let counts: Vec<String> = findings.iter().map(|f| match (&f.count_sql, &f.count_note) {
            (Some(sql), _) => match self.session.as_mut().map(|s| s.fetch(sql, &[], 1)) {
                Some(Ok(r)) => format!("This will change {} row(s).", r.rows.first().and_then(|x| x.first()).cloned().unwrap_or_else(|| "?".into())),
                Some(Err(e)) => format!("The row count failed: {e}"),
                None => String::new(),
            },
            (None, Some(n)) => n.clone(),
            _ => String::new(),
        }).collect();
        let typed = vec![String::new(); findings.len()];
        self.sui.guard_dlg = Some(GuardDlg { findings, counts, stmts, line_base, typed });
    }

    pub fn exec_script(&mut self, stmts: Vec<Stmt>, line_base: usize) {
        let eng = self.engine_now();
        self.extra.ran_sql = stmts.last().map(|s| s.text.clone()).unwrap_or_default();
        self.safety.script_req = Some(ScriptReq { stmts, line_base, stop: self.sui.stop_first, eng });
        self.start_query(String::new(), None, 0);
        if self.safety.job.is_none() { self.safety.script_req = None; }
    }

    pub fn tx_command(&mut self, sql: &str) {
        let s = Stmt { text: sql.to_string(), line: 1, start: 0, end: sql.len() };
        self.exec_script(vec![s], 1);
    }

    /// Show what a finished script produced.
    pub fn apply_script(&mut self, out: ScriptOut) {
        let failed = out.msgs.iter().filter(|m| !m.ok).count();
        let ok = out.msgs.len() - failed;
        self.ss.msgs = out.msgs;
        self.ss.results = out.results;
        self.ss.result_idx = 0;
        if let Some(r) = self.ss.results.first() {
            self.result = r.clone();
        } else {
            self.result = QueryResult::default();
        }
        self.selected.clear();
        self.focus_row = None;
        self.browse_table = None;
        if let Some(l) = out.error_line { self.sui.goto_line = Some(l); }
        // a query saved with chart settings draws its chart again
        if let Some(sp) = self.sql.lines().next().and_then(|l| crate::chart::decode(l, &self.result.cols)) { if !self.result.cols.is_empty() { self.ch.spec = sp; self.ch.all = None; self.ch.all_spec = None; self.ch.open = true; } }
        let tx = &self.ss.ts.tx;
        self.status = if out.cancelled { tx.notice.clone().unwrap_or_else(|| "Cancelled.".into()) }
            else if let (true, Some(n)) = (failed > 0, tx.notice.clone()) { n }
            else if failed > 0 { format!("{failed} statement(s) failed; {ok} succeeded. See Messages.") }
            else { format!("{ok} statement(s) executed.") };
    }

    pub fn script_toolbar(&mut self, ui: &mut egui::Ui) {
        let eng = self.engine_now();
        let mut auto = self.ss.ts.tx.autocommit;
        if ui.checkbox(&mut auto, "Auto-commit").on_hover_text("ON: every statement commits by itself. OFF: a transaction starts before the first changing statement; use Commit or Rollback.").changed() {
            if !auto || !self.ss.ts.tx.open {
                self.ss.ts.tx.autocommit = auto;
            } else {
                self.status = "Commit or roll back the open transaction before switching Auto-commit on.".into();
            }
        }
        let open = self.ss.ts.tx.open;
        let busy = self.safety.job.is_some();
        if open || !self.ss.ts.tx.autocommit {
            if ui.add_enabled(open && !busy, egui::Button::new("Commit")).clicked() { self.tx_command("COMMIT"); }
            if ui.add_enabled((open || self.ss.ts.tx.needs_rollback) && !busy, egui::Button::new("Rollback")).clicked() { self.tx_command("ROLLBACK"); }
        }
        let _ = eng;
        if let Some(b) = self.ss.ts.tx.badge() {
            let amber = egui::Color32::from_rgb(214, 130, 10);
            ui.label(egui::RichText::new(b).strong().color(amber));
            if self.ss.ts.tx.needs_rollback { ui.colored_label(egui::Color32::from_rgb(200, 50, 40), "Transaction aborted by an error: press Rollback."); }
            if self.ss.ts.tx.reminder_due() { ui.colored_label(amber, "Open transactions hold locks for other users.").on_hover_text("Commit or roll back soon."); }
        } else if self.ss.ts.tx.unknown {
            ui.colored_label(egui::Color32::from_rgb(200, 90, 20), "Transaction state unknown until the next successful Run");
        }
    }

    pub fn messages_panel(&mut self, ui: &mut egui::Ui) {
        if self.ss.msgs.is_empty() && self.ss.results.len() < 2 { return; }
        egui::TopBottomPanel::bottom("messages_panel").resizable(true).min_height(60.0).default_height(110.0).show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong("Messages");
                ui.checkbox(&mut self.sui.stop_first, "Stop at first error");
                if ui.checkbox(&mut self.sui.dev_warn, "Warn on risky statements (Development / Test)").changed() && self.screenshot.is_none() {
                    crate::settings_set("dev_warnings", if self.sui.dev_warn { "on" } else { "off" });
                }
                if self.ss.results.len() > 1 {
                    ui.separator();
                    for i in 0..self.ss.results.len() {
                        if ui.selectable_label(self.ss.result_idx == i, format!("Result {}", i + 1)).clicked() {
                            self.ss.result_idx = i;
                            self.result = self.ss.results[i].clone();
                            self.selected.clear();
                            self.focus_row = None;
                        }
                    }
                }
            });
            if let Some(n) = &self.ss.ts.tx.notice { ui.colored_label(egui::Color32::from_rgb(200, 90, 20), n); }
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for m in &self.ss.msgs {
                    let (icon, col) = if m.ok { ("\u{2714}", egui::Color32::from_rgb(30, 140, 80)) } else { ("\u{2716}", egui::Color32::from_rgb(200, 50, 40)) };
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(col, icon);
                        ui.weak(format!("line {}", m.line));
                        ui.weak(format!("{} ms", m.ms));
                        ui.monospace(&m.text);
                        if m.ok { ui.label(&m.detail); } else { ui.colored_label(col, &m.detail); }
                    });
                }
            });
        });
    }

    pub fn script_windows(&mut self, ctx: &egui::Context) {
        // the dangerous-statement dialog
        if let Some(mut dlg) = self.sui.guard_dlg.take() {
            let mut run = false;
            let mut cancel = false;
            egui::Modal::new(egui::Id::new("guard-dialog")).show(ctx, |ui| {
                ui.heading("Check before running");
                ui.label("These statements need your confirmation:");
                let mut all_ok = true;
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    for (i, f) in dlg.findings.iter().enumerate() {
                        ui.separator();
                        ui.horizontal_wrapped(|ui| {
                            ui.weak(format!("line {}", f.line + dlg.line_base - 1));
                            ui.colored_label(egui::Color32::from_rgb(200, 60, 40), &f.what);
                        });
                        ui.monospace(&f.preview);
                        if matches!(f.kind, danger::Kind::Drop | danger::Kind::Truncate | danger::Kind::AlterDrop) { ui.weak("Dropped objects and their data are gone once this is committed."); }
                        if !dlg.counts[i].is_empty() { ui.label(egui::RichText::new(&dlg.counts[i]).strong()); }
                        if f.level == Level::TypeName {
                            ui.horizontal(|ui| {
                                ui.label(format!("Type the name \"{}\" to confirm:", f.object));
                                ui.add(egui::TextEdit::singleline(&mut dlg.typed[i]).desired_width(180.0));
                            });
                            if !danger::name_matches(&dlg.typed[i], &f.object) { all_ok = false; }
                        }
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(all_ok, egui::Button::new("Run anyway")).clicked() { run = true; }
                    if ui.button("Cancel").clicked() { cancel = true; }
                });
                if self.guard().is_prod() { ui.weak("Production checks cannot be turned off."); }
            });
            if run { let (s, l) = (dlg.stmts.clone(), dlg.line_base); self.exec_script(s, l); }
            else if !cancel { self.sui.guard_dlg = Some(dlg); }
        }
        // unlock a read-only Production connection
        if self.sui.show_unlock {
            let name = self.db_name_for_unlock();
            let mut close = false;
            egui::Modal::new(egui::Id::new("unlock-dialog")).show(ctx, |ui| {
                ui.heading("Production connection is read-only");
                ui.label("Editing and changing statements are blocked. To unlock it for this session, type the database name:");
                ui.strong(&name);
                let r = ui.add(egui::TextEdit::singleline(&mut self.sui.unlock_typed).desired_width(260.0));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    if ui.button("Unlock for this session").clicked() || enter {
                        let mut g = self.guard();
                        if g.try_unlock(&self.sui.unlock_typed, &name) { if let Some(i) = self.active_conn { self.sui.unlocked.insert(i); } self.status = "Unlocked for this session.".into(); close = true; }
                        else { self.status = "The name does not match.".into(); }
                    }
                    if ui.button("Cancel").clicked() { close = true; }
                });
            });
            if close { self.sui.show_unlock = false; }
        }
        // an open transaction when leaving
        if self.sui.tx_prompt {
            let mut close = false;
            egui::Modal::new(egui::Id::new("tx-prompt")).show(ctx, |ui| {
                ui.heading("A transaction is open");
                ui.label("Commit or roll it back before leaving. Open transactions hold locks for other users.");
                if let Some(b) = self.ss.ts.tx.badge() { ui.weak(b); }
                ui.horizontal(|ui| {
                    if ui.button("Commit").clicked() { self.go_to_tx_tab(); self.tx_command("COMMIT"); close = true; }
                    if ui.button("Roll back").clicked() { self.go_to_tx_tab(); self.tx_command("ROLLBACK"); close = true; }
                    if ui.button("Cancel").clicked() { close = true; }
                });
                ui.weak("After it finishes, repeat what you were doing.");
            });
            if close { self.sui.tx_prompt = false; }
        }
        self.change_window(ctx);
        self.large_file_window(ctx);
        self.export_row_window(ctx);
        // keep Review before saving on for Production
        if self.guard().review_forced() { self.pending_mode = true; }
    }

    pub fn go_to_tx_tab_pub(&mut self) { self.go_to_tx_tab(); }

    fn go_to_tx_tab(&mut self) {
        if self.engine_now() != 0 && self.ss.ts.tx.open { return; }
        if let Some(i) = self.tabs.iter().enumerate().position(|(i, t)| i != self.active && t.ss.ts.tx.open) {
            self.save_current();
            self.load_tab(i);
        }
    }
}

/// text for the connection-bar and tab labels
pub fn env_label(env: u8) -> Option<(&'static str, egui::Color32)> {
    match Env::from_u8(env) {
        Env::Production => Some(("PRODUCTION", egui::Color32::from_rgb(200, 40, 40))),
        Env::Test => Some(("TEST", egui::Color32::from_rgb(190, 130, 20))),
        Env::Development => None,
    }
}

#[allow(dead_code)]
fn _keep(_: &db::QueryResult) {}
