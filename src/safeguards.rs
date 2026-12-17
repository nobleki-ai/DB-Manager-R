impl App {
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
    }
}
