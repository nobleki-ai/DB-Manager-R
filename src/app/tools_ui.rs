//! Health, maintenance, backup / restore and copy table.

use crate::*;

impl App {
    /// The database file on disk (SQLite or Access), when there is one.
    pub(crate) fn db_file(&self) -> Option<PathBuf> {
        match &self.session.as_ref()?.kind {
            db::Kind::Sqlite { path, .. } if path.as_os_str() == ":memory:" => None,
            db::Kind::Sqlite { path, .. } => Some(path.clone()),
            db::Kind::Odbc { cs, sqlserver: false } => cs
                .split(';')
                .find(|p| p.to_lowercase().starts_with("dbq="))
                .map(|p| PathBuf::from(&p[4..])),
            _ => None,
        }
    }

    pub(crate) fn backup_db(&mut self) {
        let Some(s) = self.session.as_mut() else {
            self.status = "Connect to a database first.".into();
            return;
        };
        if s.engine() == 1 {
            let name = if self.database.trim().is_empty() { "YourDatabase" } else { self.database.trim() };
            self.sql = format!("BACKUP DATABASE [{name}] TO DISK = N'C:\\Backups\\{name}.bak' WITH INIT, COMPRESSION;");
            self.status = "SQL Server saves backups on the server: edit the path in the SQL box and press Run.".into();
            return;
        }
        let Some(src) = self.db_file() else {
            self.status = match self.session.as_ref().map(|s| s.engine()) {
                Some(3) => "MySQL / MariaDB: make a backup with mysqldump, or copy tables with Tools > Copy table to another database.".into(),
                Some(4) => "PostgreSQL: make a backup with pg_dump, or copy tables with Tools > Copy table to another database.".into(),
                _ => "CSV / Excel files live in memory. Use Export rows to save them, or copy a table into a SQLite file.".into(),
            };
            return;
        };
        let stem = src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or("database".into());
        let ext = src.extension().map(|s| s.to_string_lossy().to_string()).unwrap_or("db".into());
        let stamp = chrono::Local::now().format("%Y%m%d_%H%M").to_string();
        let Some(dest) = rfd::FileDialog::new().set_file_name(format!("{stem}_backup_{stamp}.{ext}")).save_file() else { return };
        self.status = match self.session.as_mut().ok_or("Not connected.".to_string()).and_then(|s| s.snapshot_bytes()).and_then(|bytes| {
            let n = bytes.len();
            db_safety::atomic_write(&dest, &bytes)?;
            Ok(n)
        }) {
            Ok(n) => format!("Backup saved to {} ({} KB).", dest.display(), n / 1024),
            Err(e) => format!("Backup failed: {e}"),
        };
    }

    pub(crate) fn restore_pick(&mut self) {
        if self.db_file().is_none() {
            self.status = "Restore works for SQLite and Access files. Open one first.".into();
            return;
        }
        if self.guard().locked() {
            self.status = "Blocked: this Production connection is read-only. Unlock it for this session (type the database name) to restore.".into();
            self.sui.show_unlock = true;
            self.sui.unlock_typed.clear();
            return;
        }
        if let Some(f) = rfd::FileDialog::new().pick_file() {
            self.restore_request(f);
        }
    }

    pub(crate) fn restore_now(&mut self, backup: PathBuf) {
        if !self.changes_guard() { return; }
        let (Some(target), Some(ai)) = (self.db_file(), self.active_conn) else { return };
        let mut safety = target.clone().into_os_string();
        safety.push(".before_restore");
        let restored = match std::fs::read(&backup) {
            Ok(bytes) => bytes,
            Err(e) => { self.status = format!("Restore stopped: {e}"); return; }
        };
        let saved = self.session.as_mut().ok_or("Not connected.".to_string()).and_then(|s| s.snapshot_bytes())
            .and_then(|bytes| db_safety::atomic_write(std::path::Path::new(&safety), &bytes));
        if let Err(e) = saved { self.status = format!("Restore stopped: could not save the previous database: {e}"); return; }
        self.session = None;
        match db_safety::atomic_write(&target, &restored) {
            Ok(_) => {
                self.reconnect(ai);
                if self.session.is_some() {
                    self.status = "Restored. The previous file was kept next to it with the ending .before_restore.".into();
                }
            }
            Err(e) => {
                self.status = format!("Restore failed: {e}");
                self.reconnect(ai);
            }
        }
    }

    pub(crate) fn tool_windows(&mut self, ctx: &egui::Context) {
        if let Some(f) = self.confirm_restore.clone() {
            let mut yes = false;
            let mut no = false;
            egui::Window::new("Restore from backup").collapsible(false).show(ctx, |ui| {
                ui.label(format!("Replace the open database with:\n{}", f.display()));
                ui.label("A copy of the current file is kept first.");
                ui.horizontal(|ui| {
                    yes = ui.button("Yes, restore").clicked();
                    no = ui.button("Cancel").clicked();
                });
            });
            if yes {
                self.confirm_restore = None;
                self.restore_now(f);
            } else if no {
                self.confirm_restore = None;
            }
        }
        if self.show_cmp {
            let mut open = true;
            let mut go = false;
            egui::Window::new("Compare two databases").open(&mut open).default_width(560.0).show(ctx, |ui| {
                ui.label(format!("A (open now): {}", self.session.as_ref().map(|s| s.label.clone()).unwrap_or("none".into())));
                ui.horizontal(|ui| {
                    ui.label("B:");
                    let cur = self.active_conn;
                    let sel = match self.cmp_other { Some(i) => self.conns[i].name.clone(), None => "pick a known database".into() };
                    egui::ComboBox::from_id_salt("cmp_b").selected_text(sel).show_ui(ui, |ui| {
                        for (i, c) in self.conns.iter().enumerate() {
                            if Some(i) != cur && ui.selectable_label(self.cmp_other == Some(i), &c.name).clicked() {
                                self.cmp_other = Some(i);
                                self.cmp_path.clear();
                            }
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.label("or file:");
                    if ui.add(egui::TextEdit::singleline(&mut self.cmp_path).desired_width(300.0)).changed() {
                        self.cmp_other = None;
                    }
                    if ui.button("Browse...").clicked() {
                        if let Some(f) = rfd::FileDialog::new().pick_file() {
                            self.cmp_path = f.display().to_string();
                            self.cmp_other = None;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Password of B (if encrypted):");
                    ui.add(egui::TextEdit::singleline(&mut self.cmp_pw).password(true).desired_width(160.0));
                });
                ui.horizontal(|ui| {
                    go = ui.button("Compare").clicked();
                    if ui.button("Copy report").clicked() {
                        ctx.copy_text(self.cmp_report.join("\r\n"));
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    for l in &self.cmp_report {
                        ui.label(egui::RichText::new(l).monospace());
                    }
                });
            });
            if go {
                self.run_compare();
            }
            self.show_cmp = open;
        }
        if self.show_copy {
            let mut open = true;
            let mut go = false;
            let tables = self.tables.clone();
            egui::Window::new("Copy table to another database").open(&mut open).default_width(520.0).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Table to copy:");
                    egui::ComboBox::from_id_salt("cp_t").selected_text(if self.cp_table.is_empty() { "choose".to_string() } else { self.cp_table.clone() }).show_ui(ui, |ui| {
                        for t in &tables {
                            if ui.selectable_label(self.cp_table == *t, t).clicked() {
                                self.cp_table = t.clone();
                                self.cp_name = t.clone();
                            }
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.label("Copy into:");
                    let cur = self.active_conn;
                    let sel = match self.cp_other { Some(i) => self.conns[i].name.clone(), None => "pick a known database".into() };
                    egui::ComboBox::from_id_salt("cp_b").selected_text(sel).show_ui(ui, |ui| {
                        for (i, c) in self.conns.iter().enumerate() {
                            if Some(i) != cur && ui.selectable_label(self.cp_other == Some(i), &c.name).clicked() {
                                self.cp_other = Some(i);
                                self.cp_path.clear();
                            }
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.label("or SQLite file:");
                    if ui.add(egui::TextEdit::singleline(&mut self.cp_path).desired_width(280.0).hint_text("existing file, or a new one to create")).changed() {
                        self.cp_other = None;
                    }
                    if ui.button("Browse...").clicked() {
                        if let Some(f) = rfd::FileDialog::new().save_file() {
                            self.cp_path = f.display().to_string();
                            self.cp_other = None;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Password of that SQLite file (optional):");
                    ui.add(egui::TextEdit::singleline(&mut self.cp_pw).password(true).desired_width(140.0));
                });
                ui.horizontal(|ui| {
                    ui.label("Name in the new database:");
                    ui.add(egui::TextEdit::singleline(&mut self.cp_name).desired_width(180.0));
                });
                ui.horizontal(|ui| {
                    ui.radio_value(&mut self.cp_mode, 0, "Create new table");
                    ui.radio_value(&mut self.cp_mode, 1, "Add rows to existing");
                    ui.radio_value(&mut self.cp_mode, 2, "Replace if it exists");
                });
                if ui.button("Copy table").clicked() { go = true; }
                ui.label(&self.cp_msg);
                ui.weak("Copies column names and data; keys, indexes and defaults are not copied.");
            });
            if go {
                self.copy_request();
            }
            self.show_copy = open;
        }
        if self.show_health {
            let mut open = true;
            let mut action: Option<&'static str> = None;
            let eng = self.session.as_ref().map(|s| s.engine());
            egui::Window::new("Database health").open(&mut open).default_width(520.0).show(ctx, |ui| {
                match eng {
                    None => { ui.label("Connect to a database first."); }
                    Some(e) => {
                        ui.label(self.session.as_ref().map(|s| s.label.clone()).unwrap_or_default());
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Size report").clicked() { action = Some("size"); }
                            if e <= 1 && ui.button("Check integrity").clicked() { action = Some("integrity"); }
                            if e == 0 && ui.button("Check links between tables").clicked() { action = Some("fk"); }
                            if (e == 0 || e == 4) && ui.button(if e == 0 { "Compact (VACUUM)" } else { "Compact (VACUUM)" }).clicked() { action = Some("compact"); }
                            if (e <= 1 || e == 4) && ui.button("Update statistics").clicked() { action = Some("analyze"); }
                            if e <= 1 && ui.button("Rebuild indexes").clicked() { action = Some("reindex"); }
                        });
                        if e == 2 { ui.weak("Access: only the size report is available here; use Access for Compact and Repair."); }
                        if e == 3 { ui.weak("MySQL / MariaDB: the size report is available here."); }
                    }
                }
                ui.separator();
                if ui.small_button("Copy report").clicked() { ctx.copy_text(self.health_report.join("\r\n")); }
                egui::ScrollArea::vertical().max_height(340.0).show(ui, |ui| {
                    for l in &self.health_report { ui.label(egui::RichText::new(l).monospace()); }
                });
            });
            if let Some(a) = action {
                self.health_request(a);
            }
            self.show_health = open;
        }
        if self.show_diagram {
            let mut open = true;
            egui::Window::new("Schema diagram").open(&mut open).default_size([900.0, 560.0]).resizable(true).show(ctx, |ui| {
                ui.weak("Drag a table by its title. Solid arrows are foreign keys; dashed arrows are guessed from column names (e.g. customer_id).");
                egui::ScrollArea::both().show(ui, |ui| {
                    let maxx = self.diagram.iter().map(|t| t.pos.0).fold(0.0, f32::max) + 260.0;
                    let maxy = self.diagram.iter().map(|t| t.pos.1 + 30.0 + 18.0 * t.cols.len() as f32).fold(0.0, f32::max) + 40.0;
                    let (resp, painter) = ui.allocate_painter(egui::vec2(maxx.max(600.0), maxy.max(300.0)), egui::Sense::hover());
                    let o = resp.rect.min.to_vec2();
                    let w = 210.0;
                    for i in 0..self.diagram.len() {
                        let p = self.diagram[i].pos;
                        let head = egui::Rect::from_min_size(egui::pos2(p.0, p.1) + o, egui::vec2(w, 24.0));
                        let r = ui.interact(head, ui.id().with(("dg", i)), egui::Sense::drag());
                        if r.dragged() {
                            let d = r.drag_delta();
                            self.diagram[i].pos = (p.0 + d.x, p.1 + d.y);
                        }
                    }
                    let vis = ui.visuals().clone();
                    let rect_of = |t: &tools::DTable| egui::Rect::from_min_size(egui::pos2(t.pos.0, t.pos.1) + o, egui::vec2(w, 26.0 + 18.0 * t.cols.len() as f32));
                    for &(ft, fc, tt, guess) in &self.links {
                        let a = rect_of(&self.diagram[ft]);
                        let b = rect_of(&self.diagram[tt]);
                        let y1 = a.top() + 26.0 + 18.0 * fc as f32 + 9.0;
                        let y2 = b.top() + 12.0;
                        let (x1, x2) = if a.center().x <= b.center().x { (a.right(), b.left()) } else { (a.left(), b.right()) };
                        let (p1, p2) = (egui::pos2(x1, y1), egui::pos2(x2, y2));
                        let stroke = egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(90, 150, 230));
                        if guess {
                            painter.extend(egui::Shape::dashed_line(&[p1, p2], stroke, 6.0, 4.0));
                        } else {
                            painter.line_segment([p1, p2], stroke);
                        }
                        let dir = (p2 - p1).normalized();
                        let n = egui::vec2(-dir.y, dir.x);
                        painter.add(egui::Shape::convex_polygon(vec![p2, p2 - dir * 10.0 + n * 5.0, p2 - dir * 10.0 - n * 5.0], stroke.color, egui::Stroke::NONE));
                    }
                    for t in &self.diagram {
                        let r = rect_of(t);
                        painter.rect(r, 4.0, vis.extreme_bg_color, egui::Stroke::new(1.0_f32, vis.widgets.noninteractive.fg_stroke.color), egui::StrokeKind::Inside);
                        let head = egui::Rect::from_min_size(r.min, egui::vec2(w, 24.0));
                        painter.rect_filled(head, 4.0, egui::Color32::from_rgb(40, 100, 160));
                        painter.text(head.left_center() + egui::vec2(8.0, 0.0), egui::Align2::LEFT_CENTER, &t.name, egui::FontId::proportional(14.0), egui::Color32::WHITE);
                        for (k, (n, d, pk)) in t.cols.iter().enumerate() {
                            let y = r.top() + 26.0 + 18.0 * k as f32 + 9.0;
                            let label = if *pk { format!("\u{1F511} {n}") } else { n.clone() };
                            painter.text(egui::pos2(r.left() + 8.0, y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(12.0), vis.text_color());
                            let ty = d.replace(" PRIMARY KEY", "").replace(" NOT NULL", "");
                            painter.text(egui::pos2(r.right() - 8.0, y), egui::Align2::RIGHT_CENTER, ty, egui::FontId::proportional(11.0), vis.weak_text_color());
                        }
                    }
                });
            });
            self.show_diagram = open;
        }
    }
    pub(crate) fn run_copy(&mut self) -> String {
        if self.cp_table.is_empty() || self.cp_name.trim().is_empty() {
            return "Choose the table and a name first.".into();
        }
        let pw = if self.cp_pw.is_empty() { None } else { Some(self.cp_pw.clone()) };
        let other = if !self.cp_path.trim().is_empty() {
            let p = PathBuf::from(self.cp_path.trim());
            if p.exists() { Session::open_sqlite(&p, pw.as_deref()) } else { Session::new_sqlite(&p, pw.as_deref()) }
        } else if let Some(i) = self.cp_other {
            Self::open_src(&self.conns[i].src, pw.as_deref())
        } else {
            return "Choose where to copy to.".into();
        };
        let mut dst = match other {
            Ok(d) => d,
            Err(e) if e == "ENCRYPTED" => return "That database is encrypted: enter its password.".into(),
            Err(e) => return format!("Could not open the target: {e}"),
        };
        let table = self.cp_table.clone();
        let name = self.cp_name.trim().to_string();
        let mode = self.cp_mode;
        let Some(src) = self.session.as_mut() else { return "Connect first.".into() };
        match tools::copy_table(src, &table, &mut dst, &name, mode) {
            Ok(m) => m,
            Err(e) => format!("Error: {e}"),
        }
    }

    pub(crate) fn run_health(&mut self, action: &str) {
        let file = self.db_file();
        let before = file.as_ref().and_then(|f| std::fs::metadata(f).ok()).map(|m| m.len());
        let Some(s) = self.session.as_mut() else { return };
        let mut rep = tools::health(s, action);
        if action == "compact" {
            let after = file.as_ref().and_then(|f| std::fs::metadata(f).ok()).map(|m| m.len());
            if let (Some(b), Some(a)) = (before, after) {
                rep.insert(1, format!("File size: {:.1} KB before, {:.1} KB after.", b as f64 / 1024.0, a as f64 / 1024.0));
            }
        }
        if action == "size" {
            if let Some(b) = before {
                rep.insert(0, format!("File on disk: {:.1} KB", b as f64 / 1024.0));
            }
        }
        self.health_report = rep;
        self.refresh_tables();
    }
}
