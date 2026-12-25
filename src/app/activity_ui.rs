//! Tools -> Activity...: who is connected, what they run, who blocks whom; cancel a query or end a session.
use crate::activity::{self, Sess};
use crate::guard_ui::{Change, Payload};
use crate::jobs::{self, Job, Msg};
use crate::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

pub(crate) enum ActMsg {
    Data(Vec<Sess>, String, Option<&'static str>),
    Error(String),
}

pub(crate) struct State {
    pub open: bool,
    pub job: Option<Job<ActMsg>>,
    pub paused: Arc<AtomicBool>,
    pub interval: Arc<AtomicU64>,
    pub sessions: Vec<Sess>,
    pub own: String,
    pub hint: Option<&'static str>,
    pub error: String,
    pub selected: Option<String>,
    pub eng: u8,
}

impl Default for State {
    fn default() -> Self {
        State { open: false, job: None, paused: Arc::new(AtomicBool::new(false)), interval: Arc::new(AtomicU64::new(5)), sessions: vec![], own: String::new(), hint: None, error: String::new(), selected: None, eng: 0 }
    }
}

impl App {
    pub(crate) fn open_activity(&mut self, ctx: &egui::Context) {
        let Some(main) = self.session.as_mut() else { self.status = "Connect to a database first.".into(); return };
        let eng = main.engine();
        if activity::sessions_sql(eng).is_none() { self.status = "The activity monitor works with SQL Server, PostgreSQL and MySQL / MariaDB.".into(); return; }
        let side = match jobs::side_session(main) { Ok(s) => s, Err(e) => { self.status = format!("Could not open a connection for the monitor: {e}"); return } };
        self.act.stop();
        self.act.open = true;
        self.act.eng = eng;
        self.act.error.clear();
        self.act.sessions.clear();
        let (paused, interval) = (self.act.paused.clone(), self.act.interval.clone());
        let job = jobs::spawn(side, ctx.clone(), move |s: &mut Session, cancel, _p, out: &mut dyn FnMut(ActMsg)| {
            while !cancel.load(Ordering::Relaxed) {
                if !paused.load(Ordering::Relaxed) {
                    match activity::read(s) { Ok((v, own, hint)) => out(ActMsg::Data(v, own, hint)), Err(e) => out(ActMsg::Error(e)) }
                }
                let mut waited = 0u64;
                while waited < interval.load(Ordering::Relaxed).max(1) * 10 && !cancel.load(Ordering::Relaxed) {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    waited += 1;
                }
            }
            Ok(())
        });
        self.act.job = Some(job);
    }

    pub(crate) fn poll_activity(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.act.job else { return };
        let mut fin = false;
        for m in job.poll() {
            match m {
                Msg::Part(ActMsg::Data(v, own, hint)) => { self.act.sessions = v; self.act.own = own; self.act.hint = hint; self.act.error.clear(); }
                Msg::Part(ActMsg::Error(e)) => self.act.error = e,
                Msg::Done(r) => { fin = true; if let Err(e) = r { self.act.error = e; } }
            }
        }
        if fin { self.act.job = None; } else { ctx.request_repaint_after(std::time::Duration::from_millis(500)); }
    }

    /// Ask for confirmation (the session id must be typed on Production), then run the KILL statement.
    pub(crate) fn request_kill(&mut self, id: String, end: bool) {
        let eng = self.act.eng;
        if id == self.act.own { self.status = "That is the monitor's own session.".into(); return; }
        let sql = match if end { activity::end_sql(eng, &id) } else { activity::cancel_sql(eng, &id) } { Ok(s) => s, Err(e) => { self.status = e; return } };
        let Some(ai) = self.active_conn else { return };
        let g = self.guard_of(ai);
        if g.locked() {
            self.status = "Blocked: this Production connection is read-only. Unlock it for this session to end sessions.".into();
            self.sui.show_unlock = true;
            self.sui.unlock_typed.clear();
            return;
        }
        let mut what = if end { format!("End session {id} (its open transaction is rolled back)") } else { format!("Cancel the query of session {id}") };
        if !end { if let Some(w) = activity::cancel_warning(eng) { what.push_str(&format!(". {w}")); } }
        self.sui.change = Some(Change { what, object: id.clone(), need_typed: g.is_prod(), payload: Payload::run(move |app| app.run_kill(sql)), typed: String::new() });
    }

    fn run_kill(&mut self, sql: String) {
        let Some(main) = self.session.as_mut() else { return };
        let res = jobs::side_session(main).and_then(|mut s| s.run(&sql).map(|_| ()));
        self.status = match res { Ok(()) => "Done. The list refreshes in a moment.".into(), Err(e) => format!("Could not do that: {e}") };
    }

    pub(crate) fn activity_window(&mut self, ctx: &egui::Context) {
        if !self.act.open { return; }
        let mut open = true;
        let mut kill: Option<(String, bool)> = None;
        egui::Window::new("Activity").open(&mut open).default_width(900.0).default_height(520.0).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("Refresh every");
                let mut iv = self.act.interval.load(Ordering::Relaxed);
                for n in [2u64, 5, 10] { if ui.selectable_label(iv == n, format!("{n} s")).clicked() { iv = n; } }
                self.act.interval.store(iv, Ordering::Relaxed);
                let mut p = self.act.paused.load(Ordering::Relaxed);
                if ui.checkbox(&mut p, "Pause").changed() { self.act.paused.store(p, Ordering::Relaxed); }
                ui.weak(format!("{} sessions", self.act.sessions.len()));
            });
            if !self.act.error.is_empty() { ui.colored_label(egui::Color32::from_rgb(200, 60, 40), &self.act.error); }
            if let Some(h) = self.act.hint { ui.colored_label(egui::Color32::from_rgb(200, 110, 20), h); }
            let tree = activity::blocking_tree(&self.act.sessions);
            egui::ScrollArea::both().max_height(300.0).id_salt("act_rows").show(ui, |ui| {
                egui::Grid::new("act_grid").striped(true).show(ui, |ui| {
                    for h in ["Session", "User", "Host / program", "Database", "State", "Seconds", "Wait", "SQL"] { ui.strong(h); }
                    ui.end_row();
                    for (depth, i, head) in &tree {
                        let s = &self.act.sessions[*i];
                        let own = s.id == self.act.own;
                        let sel = self.act.selected.as_deref() == Some(s.id.as_str());
                        let mark = format!("{}{}{}", if *depth > 0 { format!("{}+- ", "   ".repeat(*depth - 1)) } else { String::new() }, s.id, if own { " (this monitor)" } else { "" });
                        let mut t = egui::RichText::new(mark);
                        if *head { t = t.strong().color(egui::Color32::from_rgb(200, 40, 40)); }
                        if ui.selectable_label(sel, t).on_hover_text(if *head { "This session blocks others and waits for nobody" } else { "" }).clicked() { self.act.selected = Some(s.id.clone()); }
                        ui.label(&s.user);
                        ui.label(if s.program.is_empty() { s.host.clone() } else { format!("{} / {}", s.host, s.program) });
                        ui.label(&s.db);
                        ui.label(&s.state);
                        ui.label(s.secs.to_string());
                        ui.label(&s.wait);
                        ui.label(s.sql.chars().take(200).collect::<String>().replace('\n', " "));
                        ui.end_row();
                    }
                });
            });
            ui.separator();
            let sel = self.act.selected.clone().and_then(|id| self.act.sessions.iter().find(|s| s.id == id).cloned());
            match sel {
                Some(s) => {
                    let own = s.id == self.act.own;
                    ui.horizontal(|ui| {
                        ui.strong(format!("Session {}", s.id));
                        if let Some(b) = &s.blocked_by { ui.colored_label(egui::Color32::from_rgb(200, 110, 20), format!("waits for session {b}")); }
                        if ui.add_enabled(!own, egui::Button::new("Cancel query")).on_hover_text(activity::cancel_warning(self.act.eng).unwrap_or("Stops the running statement")).clicked() { kill = Some((s.id.clone(), false)); }
                        if ui.add_enabled(!own, egui::Button::new("End session")).on_hover_text("Closes the connection; its open transaction is rolled back").clicked() { kill = Some((s.id.clone(), true)); }
                        if ui.small_button("Copy SQL").clicked() { ctx.copy_text(s.sql.clone()); }
                    });
                    egui::ScrollArea::vertical().max_height(120.0).id_salt("act_sql").show(ui, |ui| { ui.add(egui::Label::new(egui::RichText::new(&s.sql).monospace()).wrap()); });
                }
                None => { ui.weak("Click a session to see its full SQL and to cancel or end it."); }
            }
        });
        if !open { self.act.open = false; self.act.stop(); }
        if let Some((id, end)) = kill { self.request_kill(id, end); }
    }
}

impl State {
    /// Closing the window stops the refreshing.
    pub fn stop(&mut self) {
        if let Some(j) = &self.job { j.cancel.store(true, Ordering::Relaxed); }
        self.job = None;
    }
}
