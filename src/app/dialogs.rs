//! The connection dialogs and the find / designer / history windows.

use crate::*;

impl App {
    pub(crate) fn dialogs(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.modifiers.command && !i.modifiers.shift && i.key_pressed(egui::Key::Z)) && ctx.memory(|m| m.focused().is_none()) {
            self.undo_edit();
        }
        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::K)) {
            self.palette_open = !self.palette_open;
            self.palette_q.clear();
        }
        if self.palette_open {
            self.palette_window(ctx);
        }
        self.bulk_window(ctx);
        self.plan_window(ctx);
        self.toolbar_window(ctx);
        self.pending_window(ctx);
        self.profile_window(ctx);
        if ctx.input(|i| i.modifiers.command && i.modifiers.shift && i.key_pressed(egui::Key::F)) {
            self.sql = sqlfmt::format_sql(&self.sql);
            self.status = "SQL formatted.".into();
        }
        if ctx.input(|i| i.key_pressed(egui::Key::F5)) {
            self.run_sql();
        }
        if ctx.input(|i| i.key_pressed(egui::Key::F1)) {
            self.show_help = true;
        }
        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F)) {
            self.show_find = true;
        }
        if self.show_find {
            let mut open = true;
            let mut rep = false;
            let n = self.count_matches();
            egui::Window::new("Find and replace in grid").open(&mut open).default_width(380.0).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Find:");
                    ui.add(egui::TextEdit::singleline(&mut self.find_text).desired_width(240.0));
                });
                ui.horizontal(|ui| {
                    ui.label("Replace with:");
                    ui.add(egui::TextEdit::singleline(&mut self.repl_text).desired_width(200.0));
                });
                ui.checkbox(&mut self.find_case, "Match case");
                ui.label(format!("{n} matching cell(s) on this page; matches are highlighted in the grid."));
                ui.weak("Find and replace work on the loaded page only. The replace preview count above is the number of cells that will change.");
                ui.horizontal(|ui| {
                    if ui.add_enabled(self.edit_mode && self.browse_table.is_some() && n > 0, egui::Button::new("Replace all")).clicked() {
                        rep = true;
                    }
                    if !self.edit_mode {
                        ui.weak("Replace needs the table opened for editing.");
                    }
                });
            });
            if rep {
                self.replace_all();
            }
            self.show_find = open;
        }
        if self.show_design {
            let mut open = true;
            let eng = self.session.as_ref().map(|s| s.engine()).unwrap_or(0);
            let qi = |n: &str| db::qi(eng, n);
            let t = self.design_table.clone();
            let mut run: Option<String> = None;
            let mut ask: Option<(String, String)> = None;
            let mut meta: Option<(crate::guard::Action, String)> = None;
            let mut ask_meta: Option<(crate::guard::Action, String)> = None;
            egui::Window::new(format!("Table designer: {t}")).open(&mut open).default_width(560.0).show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(520.0).show(ui, |ui| {
                    ui.strong("Columns");
                    for (n, d) in &self.design_cols {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(n).strong());
                            ui.weak(d);
                            if ui.small_button("Rename").clicked() {
                                self.rename_from = n.clone();
                                self.rename_to = n.clone();
                            }
                            if ui.small_button("Drop").clicked() {
                                let sql = format!("ALTER TABLE {} DROP COLUMN {}", qi(&t), qi(n));
                                ask = Some((sql, format!("Drop column {n} and all its data?")));
                                ask_meta = Some((crate::guard::Action::DropColumn, n.clone()));
                            }
                        });
                    }
                    if !self.rename_from.is_empty() {
                        ui.horizontal(|ui| {
                            ui.label(format!("Rename {} to:", self.rename_from));
                            ui.text_edit_singleline(&mut self.rename_to);
                            if ui.button("Apply").clicked() && !self.rename_to.trim().is_empty() {
                                let (a, b) = (self.rename_from.clone(), self.rename_to.trim().to_string());
                                match eng {
                                    0 | 1 | 3 | 4 => meta = Some((crate::guard::Action::RenameColumn, a.clone())),
                                    _ => {}
                                }
                                match eng {
                                    0 | 3 | 4 => run = Some(format!("ALTER TABLE {} RENAME COLUMN {} TO {}", qi(&t), qi(&a), qi(&b))),
                                    1 => run = Some(format!("EXEC sp_rename '{}.{}', '{}', 'COLUMN'", t.replace('\'', "''"), a.replace('\'', "''"), b.replace('\'', "''"))),
                                    _ => self.design_note = "Microsoft Access cannot rename a column with SQL. Add a new column, copy the data and drop the old one.".into(),
                                }
                                self.rename_from.clear();
                            }
                            if ui.button("Cancel").clicked() {
                                self.rename_from.clear();
                            }
                        });
                    }
                    ui.separator();
                    ui.strong("Add a column");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.new_col_name).hint_text("column name").desired_width(160.0));
                        ui.add(egui::TextEdit::singleline(&mut self.new_col_type).hint_text("type").desired_width(120.0));
                        if ui.button("Add column").clicked() && !self.new_col_name.trim().is_empty() {
                            let kw = if eng == 1 { "ADD" } else { "ADD COLUMN" };
                            run = Some(format!("ALTER TABLE {} {} {} {}", qi(&t), kw, qi(self.new_col_name.trim()), self.new_col_type.trim()));
                            meta = Some((crate::guard::Action::AddColumn, t.clone()));
                            self.new_col_name.clear();
                        }
                    });
                    ui.separator();
                    ui.strong("Indexes");
                    if eng == 2 {
                        ui.weak("The list of existing indexes is not available for Access; you can still create and drop them by name.");
                    } else if self.design_idx.is_empty() {
                        ui.weak("No indexes.");
                    }
                    for (n, uniq, droppable, cols) in &self.design_idx {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(n).strong());
                            ui.weak(format!("({cols}){}", if *uniq { " unique" } else { "" }));
                            if *droppable && ui.small_button("Drop").clicked() {
                                let sql = if eng == 0 || eng == 4 { format!("DROP INDEX {}", qi(n)) } else { format!("DROP INDEX {} ON {}", qi(n), qi(&t)) };
                                ask = Some((sql, format!("Drop index {n}?")));
                                ask_meta = Some((crate::guard::Action::DropIndex, t.clone()));
                            }
                        });
                    }
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.idx_name).hint_text("index name").desired_width(140.0));
                        ui.add(egui::TextEdit::singleline(&mut self.idx_cols).hint_text("columns, comma separated").desired_width(190.0));
                        ui.checkbox(&mut self.idx_unique, "Unique");
                        if ui.button("Create index").clicked() && !self.idx_name.trim().is_empty() && !self.idx_cols.trim().is_empty() {
                            let cols = self.idx_cols.split(',').map(|c| qi(c.trim())).collect::<Vec<_>>().join(", ");
                            meta = Some((crate::guard::Action::CreateIndex, t.clone()));
                            run = Some(format!("CREATE {}INDEX {} ON {} ({})", if self.idx_unique { "UNIQUE " } else { "" }, qi(self.idx_name.trim()), qi(&t), cols));
                            self.idx_name.clear();
                            self.idx_cols.clear();
                        }
                    });
                    if let Some((sql, what)) = self.design_confirm.clone() {
                        ui.separator();
                        ui.colored_label(egui::Color32::LIGHT_RED, what);
                        ui.horizontal(|ui| {
                            if ui.button("Yes, do it").clicked() {
                                run = Some(sql);
                                self.design_confirm = None;
                            }
                            if ui.button("No").clicked() {
                                self.design_confirm = None;
                            }
                        });
                    }
                    ui.separator();
                    ui.label(&self.design_note);
                });
            });
            if let Some((sql, what)) = ask {
                let (a, o) = ask_meta.unwrap_or((crate::guard::Action::DropColumn, t.clone()));
                if self.guard().is_prod() { self.design_request(sql, a, o); } else { self.design_confirm = Some((sql, what)); }
            }
            if let Some(sql) = run {
                let (a, o) = meta.unwrap_or((crate::guard::Action::DropColumn, t.clone()));
                self.design_request(sql, a, o);
            }
            self.show_design = open;
        }
        if self.show_hist {
            let mut open = true;
            let mut load: Option<String> = None;
            let mut del_snip: Option<usize> = None;
            let mut save = false;
            egui::Window::new("Query history and snippets").open(&mut open).default_width(480.0).show(ctx, |ui| {
                ui.strong("Saved snippets");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.snippet_name).hint_text("name for the SQL in the editor").desired_width(220.0));
                    if ui.button("Save snippet").clicked() { save = true; }
                });
                egui::ScrollArea::vertical().id_salt("snips").max_height(150.0).show(ui, |ui| {
                    if self.snippets.is_empty() { ui.weak("No snippets yet."); }
                    for (i, (n, s)) in self.snippets.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if ui.button(n).on_hover_text(s).clicked() { load = Some(s.clone()); }
                            if ui.small_button("x").on_hover_text("Delete snippet").clicked() { del_snip = Some(i); }
                        });
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.strong("History (newest first)");
                    if ui.small_button("Clear").clicked() {
                        self.history.clear();
                        save_list(&hist_file("history.txt"), &[]);
                    }
                });
                egui::ScrollArea::vertical().id_salt("hist").max_height(220.0).show(ui, |ui| {
                    if self.history.is_empty() { ui.weak("Run a query and it appears here."); }
                    for h in &self.history {
                        let first = h.lines().next().unwrap_or("");
                        if ui.selectable_label(false, first).on_hover_text(h).clicked() { load = Some(h.clone()); }
                    }
                });
            });
            if save {
                let name = if self.snippet_name.trim().is_empty() { format!("Snippet {}", self.snippets.len() + 1) } else { self.snippet_name.trim().to_string() };
                if !self.sql.trim().is_empty() {
                    self.snippets.push((name, self.sql.clone()));
                    self.snippet_name.clear();
                }
            }
            if let Some(i) = del_snip { self.snippets.remove(i); }
            if save || del_snip.is_some() {
                save_list(&hist_file("snippets.txt"), &self.snippets.iter().map(|(n, s)| format!("{}\t{}", esc(n), esc(s))).collect::<Vec<_>>());
            }
            if let Some(s) = load { self.sql = s; }
            self.show_hist = open;
        }
        if self.show_help {
            self.help_window(ctx);
        }
        // password prompt for an encrypted file
        if let Some(p) = self.pending_encrypted.clone() {
            let mut go = false;
            let mut cancel = false;
            egui::Window::new("Encrypted database").collapsible(false).show(ctx, |ui| {
                ui.label(format!("{}", p.display()));
                ui.horizontal(|ui| {
                    ui.label("Password:");
                    let r = ui.add(egui::TextEdit::singleline(&mut self.password).password(true));
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        go = true;
                    }
                });
                self.remember_checkbox(ui);
                ui.horizontal(|ui| {
                    go |= ui.button("Open").clicked();
                    cancel = ui.button("Cancel").clicked();
                });
                ui.colored_label(egui::Color32::LIGHT_RED, &self.status);
            });
            if go {
                let pw = self.password.clone();
                self.open_sqlite(p, Some(pw));
            }
            if cancel {
                self.pending_encrypted = None;
            }
        }
        match self.dialog {
            Dialog::None => {}
            Dialog::OpenSqlite | Dialog::NewSqlite => {
                let new = self.dialog == Dialog::NewSqlite;
                let mut go = false;
                let mut close = false;
                egui::Window::new(if new { "New SQLite database" } else { "Open SQLite database" })
                    .collapsible(false)
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("File:");
                            ui.text_edit_singleline(&mut self.path);
                            if ui.button("Browse...").clicked() {
                                let d = rfd::FileDialog::new().add_filter("SQLite", &["db", "sqlite", "sqlite3", "db3", "s3db", "sl3"]).add_filter("All files", &["*"]);
                                let f = if new { d.save_file() } else { d.pick_file() };
                                if let Some(f) = f {
                                    self.path = f.display().to_string();
                                }
                            }
                        });
                        if new {
                            ui.horizontal(|ui| {
                                ui.label("Password (optional, encrypts the file):");
                                ui.add(egui::TextEdit::singleline(&mut self.password).password(true));
                            });
                        }
                        ui.horizontal(|ui| {
                            go = ui.button(if new { "Create" } else { "Open" }).clicked();
                            close = ui.button("Cancel").clicked();
                        });
                    });
                if go {
                    let p = PathBuf::from(self.path.trim());
                    if new {
                        if !self.changes_guard() { return; }
                        let pw = if self.password.is_empty() { None } else { Some(self.password.clone()) };
                        match Session::new_sqlite(&p, pw.as_deref()) {
                            Ok(s) => {
                                self.dialog = Dialog::None;
                                self.attach(s);
                            }
                            Err(e) => self.status = format!("Error: {e}"),
                        }
                    } else {
                        self.dialog = Dialog::None;
                        self.open_sqlite(p, None);
                    }
                }
                if close {
                    self.dialog = Dialog::None;
                }
            }
            Dialog::MySql | Dialog::Postgres => {
                let my = self.dialog == Dialog::MySql;
                let mut go = false;
                let mut close = false;
                egui::Window::new(if my { "Connect to MySQL / MariaDB" } else { "Connect to PostgreSQL" })
                    .collapsible(false)
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Server (host or host:port):");
                            ui.text_edit_singleline(&mut self.server);
                        });
                        ui.horizontal(|ui| {
                            ui.label(if my { "Database (optional):" } else { "Database:" });
                            ui.text_edit_singleline(&mut self.database);
                        });
                        ui.horizontal(|ui| {
                            ui.label("User:");
                            ui.text_edit_singleline(&mut self.user);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Password:");
                            ui.add(egui::TextEdit::singleline(&mut self.password).password(true));
                        });
                        self.remember_checkbox(ui);
                        ui.checkbox(&mut self.use_tls, "Use TLS (verify server certificate)");
                        ui.weak("TLS checks the server identity using your system's trusted certificates.");
                        if !self.use_tls { ui.colored_label(ui.visuals().error_fg_color, "TLS is off: credentials and data may cross the network unencrypted."); }
                        ui.horizontal(|ui| {
                            go = ui.button("Connect").clicked();
                            close = ui.button("Cancel").clicked();
                        });
                        ui.label(&self.status);
                    });
                if go {
                    let (host, port) = match self.server.trim().rsplit_once(':') {
                        Some((h, p)) if p.parse::<u16>().is_ok() => (h.to_string(), p.parse::<u16>().unwrap()),
                        _ => (self.server.trim().to_string(), if my { 3306 } else { 5432 }),
                    };
                    let n = db::NetInfo { kind: if my { 3 } else { 4 }, host, port, db: self.database.trim().to_string(), user: self.user.trim().to_string(), pw: self.password.clone(), tls: self.use_tls };
                    self.status = "Connecting...".into();
                    let secret_id = Self::net_secret_id(&n);
                    let secret_pw = n.pw.clone();
                    match Self::open_src(&Src::Net(n), None) {
                        Ok(s) => {
                            self.dialog = Dialog::None;
                            self.attach(s);
                            self.remember_after_connect(&secret_id, &secret_pw);
                        }
                        Err(e) => self.status = format!("Error: {e}"),
                    }
                }
                if close {
                    self.dialog = Dialog::None;
                }
            }
            Dialog::Access | Dialog::SqlServer => {
                let access = self.dialog == Dialog::Access;
                let mut go = false;
                let mut close = false;
                egui::Window::new(if access { "Connect to Microsoft Access" } else { "Connect to SQL Server" })
                    .collapsible(false)
                    .show(ctx, |ui| {
                        if access {
                            ui.horizontal(|ui| {
                                ui.label("File (.mdb / .accdb):");
                                ui.text_edit_singleline(&mut self.path);
                                if ui.button("Browse...").clicked() {
                                    if let Some(f) = rfd::FileDialog::new().add_filter("Access", &["mdb", "accdb"]).pick_file() {
                                        self.path = f.display().to_string();
                                    }
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label("Password (if encrypted):");
                                ui.add(egui::TextEdit::singleline(&mut self.password).password(true));
                            });
                        } else {
                            ui.horizontal(|ui| {
                                ui.label("Server:");
                                ui.add(egui::TextEdit::singleline(&mut self.server).hint_text("host,port  or  host\\INSTANCE").desired_width(260.0));
                            });
                            ui.horizontal(|ui| {
                                ui.label("Database:");
                                ui.text_edit_singleline(&mut self.database);
                            });
                            if cfg!(windows) {
                                ui.checkbox(&mut self.windows_auth, "Windows authentication");
                            } else {
                                self.windows_auth = false;
                            }
                            if !self.windows_auth {
                                ui.horizontal(|ui| {
                                    ui.label("User:");
                                    ui.text_edit_singleline(&mut self.user);
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Password:");
                                    ui.add(egui::TextEdit::singleline(&mut self.password).password(true));
                                });
                            }
                            ui.checkbox(&mut self.trust_cert, "Skip certificate verification (unsafe; local testing only)");
                            if self.trust_cert { ui.colored_label(ui.visuals().error_fg_color, "Warning: the server identity will not be checked."); }
                        }
                        ui.horizontal(|ui| {
                            go = ui.button("Connect").clicked();
                            close = ui.button("Cancel").clicked();
                        });
                        ui.label(&self.status);
                    });
                if go {
                    let built: Result<(String, String), String> = if access {
                        let cs = db::access_connection_string(self.path.trim(), &self.password);
                        Ok((cs, format!("Access - {}", self.path.trim())))
                    } else {
                        tds::connection_string(&self.server, &self.database, self.windows_auth, &self.user, &self.password, self.trust_cert)
                            .map(|cs| (cs, format!("SQL Server - {}", self.server.trim())))
                    };
                    let opened = built.and_then(|(cs, label)| Session::open_odbc(cs, !access, label));
                    match opened {
                        Ok(s) => {
                            self.dialog = Dialog::None;
                            self.attach(s);
                        }
                        Err(e) => {
                            let hint = if access && e.contains("IM002") {
                                if cfg!(target_pointer_width = "64") {
                                    " (This is the 64-bit program; the installed Access driver is 32-bit. Use the 32-bit build.)"
                                } else {
                                    " (Install the Microsoft Access Database Engine.)"
                                }
                            } else {
                                ""
                            };
                            self.status = format!("Could not connect: {e}{hint}")
                        }
                    }
                }
                if close {
                    self.dialog = Dialog::None;
                }
            }
            Dialog::AddRow => {
                let mut go = false;
                let mut close = false;
                egui::Window::new("Add row").collapsible(false).show(ctx, |ui| {
                    ui.label("Fill in the values (leave blank to skip a column).");
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        egui::Grid::new("addrow").num_columns(2).show(ui, |ui| {
                            for (i, c) in self.result.cols.iter().enumerate() {
                                ui.label(c);
                                if let Some(v) = self.new_row.get_mut(i) {
                                    ui.text_edit_singleline(v);
                                }
                                ui.end_row();
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        go = ui.button("Add").clicked();
                        close = ui.button("Cancel").clicked();
                    });
                });
                if go {
                    if let (Some(t), Some(s)) = (self.browse_table.clone(), self.session.as_mut()) {
                        match s.odbc_insert(&t, &self.result.cols, &self.result.kinds, &self.new_row) {
                            Ok(()) => {
                                self.dialog = Dialog::None;
                                self.browse(&t);
                                self.status = "Row added.".into();
                            }
                            Err(e) => self.status = format!("Error: {e}"),
                        }
                    }
                }
                if close {
                    self.dialog = Dialog::None;
                }
            }
            Dialog::SetPassword => {                let mut go = false;
                let mut remove = false;
                let mut close = false;
                egui::Window::new("Database encryption").collapsible(false).show(ctx, |ui| {
                    ui.label("Set a password to encrypt this SQLite file (AES-256, SQLCipher 4 format), or remove encryption.");
                    ui.weak("Existing backups keep their old password, or remain unencrypted if made before encryption. Keep them secure.");
                    ui.add(egui::TextEdit::singleline(&mut self.password).password(true));
                    ui.horizontal(|ui| {
                        go = ui.button("Encrypt / change password").clicked();
                        remove = ui.button("Remove encryption").clicked();
                        close = ui.button("Close").clicked();
                    });
                });
                if go && !self.password.is_empty() {
                    if let Some(s) = &mut self.session {
                        let pw = self.password.clone();
                        self.status = match s.set_password(Some(&pw)) {
                            Ok(()) => "Database is now encrypted.".into(),
                            Err(e) => format!("Error: {e}"),
                        };
                    }
                    self.dialog = Dialog::None;
                }
                if remove {
                    if let Some(s) = &mut self.session {
                        self.status = match s.set_password(None) {
                            Ok(()) => "Encryption removed.".into(),
                            Err(e) => format!("Error: {e}"),
                        };
                    }
                    self.dialog = Dialog::None;
                }
                if close {
                    self.dialog = Dialog::None;
                }
            }
        }
    }

}
