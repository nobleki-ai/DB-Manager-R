//! The production guard for every place that can change a database besides the SQL editor:
//! table designer, copy table, health / restore tools and table actions.
use crate::danger;
use crate::guard::{Action, Env, Gate, Guard};
use crate::{egui, App};
use std::path::PathBuf;

/// What to do once the person confirms.
#[derive(Clone)]
pub(crate) enum Payload {
    Design(String),
    Copy,
    Health(String),
    Restore(PathBuf),
    /// anything else: run once when confirmed
    Run(std::rc::Rc<std::cell::RefCell<Option<Box<dyn FnOnce(&mut App)>>>>),
}

impl Payload {
    pub(crate) fn run(f: impl FnOnce(&mut App) + 'static) -> Payload { Payload::Run(std::rc::Rc::new(std::cell::RefCell::new(Some(Box::new(f))))) }
}

#[derive(Clone)]
pub(crate) struct Change {
    pub what: String,
    /// the name to type (TypeName) or shown in red
    pub object: String,
    pub need_typed: bool,
    pub payload: Payload,
    pub typed: String,
}

impl App {
    /// The guard of any connection (unlock state is kept per connection for this session).
    pub fn guard_of(&self, i: usize) -> Guard {
        match self.conns.get(i) {
            Some(c) => Guard { env: Env::from_u8(c.env), always_read_only: c.ro, unlocked: self.sui.unlocked.contains(&i) },
            None => Guard::default(),
        }
    }

    pub fn db_name_of(&self, i: usize) -> String {
        match self.conns.get(i) {
            Some(c) => match &c.src {
                crate::Src::Net(n) => n.db.clone(),
                crate::Src::Odbc(cs, true, _) => cs.split(';').find_map(|p| { let p = p.trim(); p.strip_prefix("Database=").or_else(|| p.strip_prefix("Initial Catalog=")).map(|v| v.to_string()) }).unwrap_or_else(|| c.name.clone()),
                _ => c.name.clone(),
            },
            None => String::new(),
        }
    }

    /// Check a change against `guard`. Returns true when it may run right now. Otherwise the reason is shown
    /// (blocked, or a confirmation dialog that runs `payload` when answered).
    pub fn gate_change(&mut self, guard: &Guard, db_name: &str, action: Action, what: String, object: &str, payload: Payload, can_unlock_here: bool) -> bool {
        match guard.gate(action, object, db_name) {
            Gate::Allow => true,
            Gate::Blocked => {
                self.status = "Blocked: this Production connection is read-only. Unlock it for this session (type the database name) to make changes.".into();
                if can_unlock_here { self.sui.show_unlock = true; self.sui.unlock_typed.clear(); }
                false
            }
            Gate::YesNo => { self.sui.change = Some(Change { what, object: String::new(), need_typed: false, payload, typed: String::new() }); false }
            Gate::TypeName(n) => { self.sui.change = Some(Change { what, object: n, need_typed: true, payload, typed: String::new() }); false }
        }
    }

    pub(crate) fn perform(&mut self, p: Payload) {
        match p {
            Payload::Design(sql) => self.design_exec(sql),
            Payload::Copy => self.cp_msg = self.run_copy(),
            Payload::Health(a) => self.run_health(&a),
            Payload::Restore(f) => self.restore_now(f),
            Payload::Run(f) => { let job = f.borrow_mut().take(); if let Some(job) = job { job(self); } }
        }
    }

    /// Table designer: every change goes through here.
    pub fn design_request(&mut self, sql: String, action: Action, object: String) {
        let g = self.active_conn.map(|i| self.guard_of(i)).unwrap_or_default();
        let db = self.active_conn.map(|i| self.db_name_of(i)).unwrap_or_default();
        let what = format!("{}: {}", action_label(action), sql);
        if self.gate_change(&g, &db, action, what, &object, Payload::Design(sql.clone()), true) { self.design_exec(sql); }
    }

    /// Copy table: the guard of the TARGET connection decides.
    pub fn copy_request(&mut self) {
        let target = if self.cp_path.trim().is_empty() { self.cp_other } else { None };
        let Some(t) = target else { self.cp_msg = self.run_copy(); return };
        let g = self.guard_of(t);
        let action = if self.cp_mode == 2 { Action::CopyReplace } else { Action::CopyAppend };
        let name = self.cp_name.trim().to_string();
        let db = self.db_name_of(t);
        let what = format!("{} table {} in {}", if self.cp_mode == 2 { "Replace (DROP TABLE and copy)" } else { "Copy into" }, name, self.conns[t].name);
        if g.locked() {
            self.cp_msg = "Blocked: the target is an always-read-only Production connection. Connect to it and unlock it for this session first.".into();
            return;
        }
        if self.gate_change(&g, &db, action, what, &name, Payload::Copy, false) { self.cp_msg = self.run_copy(); }
    }

    /// Health tools: only the ones that change the database are guarded.
    pub fn health_request(&mut self, action: &str) {
        let a = match action { "compact" => Action::Compact, "analyze" => Action::Statistics, "reindex" => Action::Reindex, _ => return self.run_health(action) };
        let g = self.active_conn.map(|i| self.guard_of(i)).unwrap_or_default();
        let db = self.active_conn.map(|i| self.db_name_of(i)).unwrap_or_default();
        let what = format!("{} on {}", action_label(a), db);
        if self.gate_change(&g, &db, a, what, "", Payload::Health(action.to_string()), true) { self.run_health(action); }
    }

    /// Restore: blocked when locked, the database name typed on Production, the old confirm elsewhere.
    pub fn restore_request(&mut self, f: PathBuf) {
        let g = self.active_conn.map(|i| self.guard_of(i)).unwrap_or_default();
        let db = self.active_conn.map(|i| self.db_name_of(i)).unwrap_or_default();
        if !g.is_prod() { self.confirm_restore = Some(f); return; }
        let what = format!("Restore {} over the open database {}", f.display(), db);
        let _ = self.gate_change(&g, &db, Action::Restore, what, "", Payload::Restore(f), true);
    }

    pub fn change_window(&mut self, ctx: &egui::Context) {
        let Some(mut c) = self.sui.change.take() else { return };
        let mut run = false;
        let mut cancel = false;
        egui::Modal::new(egui::Id::new("change-dialog")).show(ctx, |ui| {
            ui.heading("Production: confirm this change");
            ui.colored_label(egui::Color32::from_rgb(200, 50, 40), &c.what);
            if c.need_typed {
                ui.horizontal(|ui| {
                    ui.label(format!("Type the name \"{}\" to confirm:", c.object));
                    ui.add(egui::TextEdit::singleline(&mut c.typed).desired_width(200.0));
                });
            }
            let ok = !c.need_typed || danger::name_matches(&c.typed, &c.object);
            ui.horizontal(|ui| {
                if ui.add_enabled(ok, egui::Button::new(if c.need_typed { "Make the change" } else { "Yes, do it" })).clicked() { run = true; }
                if ui.button("Cancel").clicked() { cancel = true; }
            });
            ui.weak("Production checks cannot be turned off.");
        });
        if run { self.perform(c.payload.clone()); } else if !cancel { self.sui.change = Some(c); }
    }
}

pub fn action_label(a: Action) -> &'static str {
    match a {
        Action::AddColumn => "Add column",
        Action::RenameColumn => "Rename column",
        Action::DropColumn => "Drop column",
        Action::CreateIndex => "Create index",
        Action::DropIndex => "Drop index",
        Action::CopyAppend => "Copy table",
        Action::CopyReplace => "Replace table",
        Action::Restore => "Restore",
        Action::Compact => "Compact (VACUUM)",
        Action::Statistics => "Update statistics",
        Action::Reindex => "Rebuild indexes",
        Action::TableDrop => "Drop table",
        Action::TableRename => "Rename table",
        Action::TableEmpty => "Empty table",
        Action::ApplySync => "Apply sync script",
        Action::RunScriptFile => "Run script file",
        Action::CopyDatabase => "Copy database",
        Action::ImportReplace => "Import (replace)",
        Action::ImportUpsert => "Import (update by key)",
    }
}

impl App {
    /// Run `f` now, or after the production guard's confirmation, when `guard` (the TARGET connection's) asks for it.
    pub fn guarded(&mut self, guard: &Guard, db_name: &str, action: Action, what: String, object: &str, can_unlock_here: bool, f: impl FnOnce(&mut App) + 'static) {
        let payload = Payload::run(f);
        if self.gate_change(guard, db_name, action, what, object, payload.clone(), can_unlock_here) {
            self.perform(payload);
        }
    }
}
