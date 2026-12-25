//! Script out (Tools -> Script database..., right-click a table -> Script...) and Run script file.
use crate::jobs::{self, Job, Msg};
use crate::scriptout::{self, Opts};
use crate::guard::Action;
use crate::*;
use std::sync::atomic::Ordering;

pub(crate) struct State {
    pub open: bool,
    pub tables: Vec<(String, bool)>,
    pub filter: String,
    /// 0 schema, 1 data, 2 both
    pub what: u8,
    pub drop_if: bool,
    pub go: bool,
    pub objects: bool,
    pub job: Option<Job<(u64, Vec<String>)>>,
    pub target: String,
    pub msg: String,
    pub pending_table: Option<String>,
}

impl Default for State {
    fn default() -> Self {
        State { open: false, tables: vec![], filter: String::new(), what: 2, drop_if: false, go: false, objects: true, job: None, target: String::new(), msg: String::new(), pending_table: None }
    }
}

impl App {
    /// Open the window; `only` = the one table to pre-select (None: every table).
    pub(crate) fn open_script_out(&mut self, only: Option<String>) {
        let eng = self.engine_now();
        let all = only.is_none();
        self.sout.tables = self.tables.iter().map(|t| (t.clone(), all || only.as_deref() == Some(t.as_str()))).collect();
        self.sout.objects = all;
        self.sout.go = eng == 1;
        self.sout.msg.clear();
        self.sout.open = true;
    }

    fn start_script_out(&mut self, ctx: &egui::Context) {
        let Some(path) = rfd::FileDialog::new().set_file_name("script.sql").add_filter("SQL script", &["sql"]).save_file() else { return };
        let Some(main) = self.session.as_mut() else { self.sout.msg = "Connect first.".into(); return };
        let eng = main.engine();
        let side = match jobs::side_session(main) { Ok(s) => s, Err(e) => { self.sout.msg = format!("Could not open a second connection: {e}"); return } };
        let picked: Vec<String> = self.sout.tables.iter().filter(|(_, on)| *on).map(|(t, _)| t.clone()).collect();
        let all = picked.len() == self.sout.tables.len() && self.sout.objects;
        let o = Opts { schema: self.sout.what != 1, data: self.sout.what != 0, drop_if_exists: self.sout.drop_if && eng != 2, go: self.sout.go && eng == 1, views_routines: self.sout.objects, rows_per_insert: if eng == 2 { 1 } else { 500 } };
        self.sout.target = path.display().to_string();
        self.sout.msg = "Writing the script...".into();
        let job = jobs::spawn(side, ctx.clone(), move |s: &mut Session, cancel, progress, out: &mut dyn FnMut((u64, Vec<String>))| {
            let r = scriptout::script_to_file(s, if all { None } else { Some(&picked) }, &o, &path, cancel, progress)?;
            out(r);
            Ok(())
        });
        self.sout.job = Some(job);
    }

    pub(crate) fn poll_script_out(&mut self, ctx: &egui::Context) {
        if let Some(job) = &self.sout.job {
            let mut fin = false;
            for m in job.poll() {
                match m {
                    Msg::Part((rows, notes)) => self.sout.msg = format!("Script saved to {} ({} data rows).{}", self.sout.target, db::group_number(rows as i64), if notes.is_empty() { String::new() } else { format!(" Notes: {}", notes.join(" ")) }),
                    Msg::Done(Err(e)) => { fin = true; self.sout.msg = if e == crate::fetch::CANCELLED { "Cancelled. No file was written.".into() } else { format!("Script failed: {e}") }; }
                    Msg::Done(Ok(())) => fin = true,
                }
            }
            if fin { self.sout.job = None; } else { ctx.request_repaint_after(std::time::Duration::from_millis(200)); }
        }
    }

    pub(crate) fn script_out_window(&mut self, ctx: &egui::Context) {
        if let Some(t) = self.sout.pending_table.take() { self.open_script_out(Some(t)); }
        if !self.sout.open { return; }
        let mut open = true;
        let mut go = false;
        let mut cancel = false;
        let eng = self.engine_now();
        let progress = self.sout.job.as_ref().map(|j| j.progress.load(Ordering::Relaxed));
        let busy = self.sout.job.is_some();
        egui::Window::new("Script database").open(&mut open).default_width(480.0).show(ctx, |ui| {
            let d = &mut self.sout;
            ui.horizontal(|ui| {
                ui.radio_value(&mut d.what, 0, "Schema");
                ui.radio_value(&mut d.what, 1, "Data");
                ui.radio_value(&mut d.what, 2, "Both");
            });
            ui.horizontal_wrapped(|ui| {
                if eng != 2 { ui.checkbox(&mut d.drop_if, "Add DROP ... IF EXISTS"); }
                if eng == 1 { ui.checkbox(&mut d.go, "GO between batches"); }
                ui.checkbox(&mut d.objects, "Views, routines and triggers");
            });
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut d.filter).hint_text("filter tables").desired_width(180.0));
                if ui.small_button("All").clicked() { for t in d.tables.iter_mut() { t.1 = true; } }
                if ui.small_button("None").clicked() { for t in d.tables.iter_mut() { t.1 = false; } }
            });
            let f = d.filter.to_lowercase();
            egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                for (t, on) in d.tables.iter_mut().filter(|(t, _)| f.is_empty() || t.to_lowercase().contains(&f)) { ui.checkbox(on, t.as_str()); }
            });
            ui.weak("Tables are written in dependency order (a table after the tables its foreign keys point to). Binary values are written as hex literals.");
            ui.horizontal(|ui| {
                if ui.add_enabled(!busy, egui::Button::new("Script to file...")).clicked() { go = true; }
                if busy {
                    if ui.button("Cancel").clicked() { cancel = true; }
                    ui.spinner();
                    if let Some(p) = progress { ui.label(format!("{} rows", db::group_number(p as i64))); }
                }
            });
            if !d.msg.is_empty() { ui.label(&d.msg); }
        });
        if !open { self.sout.open = false; }
        if go { self.start_script_out(ctx); }
        if cancel { if let Some(j) = &self.sout.job { j.cancel.store(true, Ordering::Relaxed); } }
    }

    /// File -> Run script file...: the file's text goes through the normal run path (splitter, checks, Messages).
    pub(crate) fn run_script_file(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("SQL script", &["sql", "txt"]).pick_file() else { return };
        let text = match std::fs::read(&path) {
            Ok(b) => String::from_utf8_lossy(b.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&b)).to_string(),
            Err(e) => { self.status = format!("Could not read the file: {e}"); return }
        };
        self.run_script_text(text, path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
    }

    pub(crate) fn run_script_text(&mut self, text: String, name: String) {
        let Some(i) = self.active_conn else { self.status = "Connect to a database first.".into(); return };
        let (g, db) = (self.guard_of(i), self.db_name_of(i));
        let what = format!("Run the script file {name} on {db}");
        self.guarded(&g, &db, Action::RunScriptFile, what, &name, true, move |app| {
            // show the script in the editor so the Messages lines match it, then run it
            app.sql = text.clone();
            app.begin_run(text, 1);
        });
    }
}
