//! Remember passwords (optional, off by default): the tick in the connection dialogs, reconnecting with a
//! remembered password, and Window -> Saved passwords...
use crate::*;

impl App {
    pub(crate) fn net_secret_id(n: &db::NetInfo) -> String {
        format!("{}:{}@{}:{}/{}", if n.kind == 3 { "mysql" } else { "postgres" }, n.user, n.host, n.port, n.db)
    }

    pub(crate) fn sqlite_secret_id(path: &std::path::Path) -> String { format!("sqlite:{}", path.display()) }

    /// "Remember password on this computer" - disabled, with the reason, when it cannot work.
    pub(crate) fn remember_checkbox(&mut self, ui: &mut egui::Ui) {
        let avail = self.vault.available();
        let on = avail.is_ok();
        if !on { self.remember_pw = false; }
        let r = ui.add_enabled(on, egui::Checkbox::new(&mut self.remember_pw, "Remember password on this computer"));
        match &avail {
            Ok(()) => { r.on_hover_text("Saved only in the system's secure store (Credential Manager, Keychain or the Linux keyring), never in a file. Window > Saved passwords lists and forgets them."); }
            Err(e) => { r.on_disabled_hover_text(format!("Not available: {e}.")); }
        }
    }

    /// After a successful connect: keep the password when the box was ticked.
    pub(crate) fn remember_after_connect(&mut self, id: &str, pw: &str) {
        if !self.remember_pw || pw.is_empty() { return; }
        self.remember_pw = false;
        match self.vault.remember(id, pw) {
            Ok(()) => self.status = "Connected. The password is saved in the secure store.".into(),
            Err(e) => self.status = format!("Connected, but the password could not be saved: {e}"),
        }
    }

    /// A remembered password for this connection, if the person allows using it (Production asks once per session).
    pub(crate) fn recall_for(&mut self, id: &str, conn: Option<usize>) -> Option<String> {
        let pw = self.vault.recall(id)?;
        let prod = conn.map(|i| self.conns[i].env == 2).unwrap_or(false);
        if prod && !self.vault.production_approved(id) && crate::settings_get("prod_recall_ask").map(|v| v != "off").unwrap_or(true) {
            self.recall_prompt = Some((conn, id.to_string()));
            return None;
        }
        Some(pw)
    }

    pub(crate) fn security_windows(&mut self, ctx: &egui::Context) {
        // Production: ask once before using a remembered password
        if let Some((conn, id)) = self.recall_prompt.clone() {
            let name = conn.map(|i| self.conns[i].name.clone()).unwrap_or_else(|| id.clone());
            let (mut use_it, mut cancel) = (false, false);
            egui::Modal::new(egui::Id::new("recall-prompt")).show(ctx, |ui| {
                ui.heading("Production connection");
                ui.label(format!("Use the remembered password to connect to {name}?"));
                ui.horizontal(|ui| {
                    if ui.button("Use it").clicked() { use_it = true; }
                    if ui.button("Cancel").clicked() { cancel = true; }
                });
            });
            if use_it {
                self.recall_prompt = None;
                self.vault.approve_production(&id);
                if let Some(i) = conn { self.reconnect(i); }
            } else if cancel { self.recall_prompt = None; }
        }
        if !self.sec_open { return; }
        let mut open = true;
        let mut forget: Option<String> = None;
        let mut forget_all = false;
        egui::Window::new("Saved passwords").open(&mut open).default_width(460.0).show(ctx, |ui| {
            let mut on = self.vault.enabled();
            if ui.checkbox(&mut on, "Allow remembering passwords on this computer").on_hover_text("Turn this off on a shared computer: nothing is saved or used, and the tick disappears from the connection windows.").changed() { self.vault.set_enabled(on); }
            let mut ask = crate::settings_get("prod_recall_ask").map(|v| v != "off").unwrap_or(true);
            if ui.checkbox(&mut ask, "Ask once per session before using a remembered password on a Production connection").changed() { crate::settings_set("prod_recall_ask", if ask { "on" } else { "off" }); }
            match self.vault.available() { Ok(()) => { ui.weak("The system's secure store is available."); } Err(e) => { ui.colored_label(egui::Color32::from_rgb(200, 110, 20), format!("Not available: {e}.")); } }
            ui.separator();
            if self.vault.ids().is_empty() { ui.weak("No passwords are saved."); }
            for id in self.vault.ids().to_vec() {
                ui.horizontal(|ui| {
                    ui.label(&id);
                    if ui.small_button("Forget").clicked() { forget = Some(id.clone()); }
                });
            }
            if !self.vault.ids().is_empty() && ui.button("Forget all").clicked() { forget_all = true; }
            ui.weak("Passwords are kept only in the system's secure store, never in a settings file.");
        });
        if !open { self.sec_open = false; }
        if let Some(id) = forget { if let Err(e) = self.vault.forget(&id) { self.status = format!("Could not forget it: {e}"); } }
        if forget_all { if let Err(e) = self.vault.forget_all() { self.status = format!("Could not forget everything: {e}"); } }
    }
}
