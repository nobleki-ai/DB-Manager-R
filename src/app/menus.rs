//! Menu bar, toolbar, tabs, command palette and the main window layout.

use crate::*;

impl App {
    pub(crate) fn ui_all(&mut self, ctx: &egui::Context) {
        if self.fonts_state == 1 {
            self.fonts_state = 2;
        }
        if !self.theme_applied {
            highlight::setup_fonts(ctx);
            self.fonts_state = 1;
            ctx.set_theme(self.theme);
            ctx.set_zoom_factor(self.zoom);
            ctx.all_styles_mut(|s| {
                s.spacing.button_padding = egui::vec2(8.0, 3.0);
                s.spacing.item_spacing = egui::vec2(8.0, 5.0);
                s.spacing.interact_size.y = 24.0;
                use egui::{FontFamily::*, FontId, TextStyle::*};
                s.text_styles.insert(Body, FontId::new(13.0, Proportional));
                s.text_styles.insert(Button, FontId::new(13.0, Proportional));
                s.text_styles.insert(Small, FontId::new(10.5, Proportional));
                s.text_styles.insert(Heading, FontId::new(18.0, Proportional));
                s.text_styles.insert(egui::TextStyle::Monospace, FontId::new(12.5, egui::FontFamily::Monospace));
                let v = &mut s.visuals;
                let c = egui::Color32::from_rgb;
                let r6 = egui::CornerRadius::same(4);
                v.widgets.inactive.corner_radius = r6;
                v.widgets.hovered.corner_radius = r6;
                v.widgets.active.corner_radius = r6;
                v.widgets.noninteractive.corner_radius = r6;
                v.widgets.open.corner_radius = r6;
                if v.dark_mode {
                    v.selection.bg_fill = c(96, 58, 26);
                    v.selection.stroke.color = c(255, 176, 100);
                    v.faint_bg_color = c(33, 40, 50);
                    v.panel_fill = c(27, 31, 38);
                    v.widgets.inactive.weak_bg_fill = c(44, 52, 64);
                    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, c(70, 80, 96));
                    v.widgets.hovered.weak_bg_fill = c(70, 56, 44);
                    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, c(230, 140, 60));
                } else {
                    v.selection.bg_fill = c(255, 228, 205);
                    v.selection.stroke.color = c(190, 85, 10);
                    v.faint_bg_color = c(247, 249, 252);
                    v.panel_fill = c(249, 250, 252);
                    v.extreme_bg_color = c(255, 255, 255);
                    v.widgets.inactive.weak_bg_fill = c(255, 255, 255);
                    v.widgets.inactive.bg_fill = c(255, 255, 255);
                    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, c(208, 214, 224));
                    v.widgets.hovered.weak_bg_fill = c(255, 243, 232);
                    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, c(232, 150, 80));
                    v.widgets.active.weak_bg_fill = c(255, 226, 200);
                    v.widgets.noninteractive.bg_stroke.color = c(222, 227, 235);
                }                v.hyperlink_color = c(40, 110, 190);
            });
            self.theme_applied = true;
        }
        {
            let navy = egui::Color32::from_rgb(14, 22, 38);
            let accent = self.active_conn.and_then(|i| self.conns.get(i)).and_then(|c| c.color).map(tag_color).unwrap_or(egui::Color32::from_rgb(232, 112, 30));
            let sub = match (self.active_conn.and_then(|i| self.conns.get(i)), &self.session) {
                (Some(cn), Some(_)) => format!("{} \u{00B7} {}", GROUP_NAMES[cn.group.min(5)], cn.name),
                _ => String::new(),
            };
            egui::TopBottomPanel::top("brand").exact_height(36.0).frame(egui::Frame::new().fill(navy).inner_margin(egui::Margin::symmetric(12, 0))).show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 6.0, egui::Color32::from_rgb(232, 112, 30));
                    for k in 0..3 {
                        let y = rect.top() + 7.0 + k as f32 * 5.0;
                        ui.painter().line_segment([egui::pos2(rect.left() + 6.0, y), egui::pos2(rect.right() - 6.0, y)], egui::Stroke::new(1.6_f32, egui::Color32::WHITE));
                    }
                    ui.label(egui::RichText::new("DB Manager -R").strong().size(15.0).color(egui::Color32::WHITE));
                    if !sub.is_empty() {
                        ui.label(egui::RichText::new(sub).color(egui::Color32::from_rgb(170, 180, 196)));
                    }
                });
                let r = ui.max_rect();
                ui.painter().line_segment([egui::pos2(r.left() - 12.0, r.bottom()), egui::pos2(r.right() + 12.0, r.bottom())], egui::Stroke::new(3.0_f32, accent));
            });
        }        egui::TopBottomPanel::top("menu").show(ctx, |ui| {
            egui::menu::bar(ui, |ui| {
                ui.menu_button("File", |ui| {
                    if ui.button("Open SQLite...").clicked() { self.dialog = Dialog::OpenSqlite; ui.close_menu(); }
                    if ui.button("New SQLite...").clicked() { self.dialog = Dialog::NewSqlite; ui.close_menu(); }
                    if cfg!(windows) && ui.button("Open Access...").clicked() { self.dialog = Dialog::Access; ui.close_menu(); }
                    if ui.button("Connect SQL Server...").clicked() { self.dialog = Dialog::SqlServer; ui.close_menu(); }
                    if ui.button("Connect MySQL / MariaDB...").clicked() { self.open_net_dialog(3); ui.close_menu(); }
                    if ui.button("Connect PostgreSQL...").clicked() { self.open_net_dialog(4); ui.close_menu(); }
                    if ui.button("Open CSV / Excel files...").clicked() { self.open_files_dialog(); ui.close_menu(); }
                    ui.menu_button("Recent databases", |ui| {
                        if self.conns.is_empty() { ui.weak("None yet"); }
                        let mut go: Option<usize> = None;
                        for (i, c) in self.conns.iter().enumerate().rev() {
                            if ui.button(&c.name).on_hover_text(&c.key).clicked() { go = Some(i); ui.close_menu(); }
                        }
                        if let Some(i) = go { self.reconnect(i); }
                    });
                    ui.separator();
                    if ui.button("Exit").clicked() { ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
                });
                ui.menu_button("Edit", |ui| {
                    if ui.add_enabled(!self.undo.is_empty(), egui::Button::new("Undo cell edit (Ctrl+Z)")).clicked() { self.undo_edit(); ui.close_menu(); }
                    if ui.button("Copy rows").clicked() { self.copy_data(ctx, false); ui.close_menu(); }
                    if ui.button("Copy selected").clicked() { self.copy_data(ctx, true); ui.close_menu(); }
                    if ui.button("Paste from Excel").clicked() { self.paste_rows(); ui.close_menu(); }
                    if ui.button("Find and replace... (Ctrl+F)").clicked() { self.show_find = true; ui.close_menu(); }
                });
                ui.menu_button("View", |ui| {
                    if ui.button(if self.show_detail { "Hide row detail" } else { "Show row detail" }).clicked() { self.show_detail = !self.show_detail; ui.close_menu(); }
                    if ui.button(if self.editor_open { "Hide SQL editor" } else { "Show SQL editor" }).clicked() { self.editor_open = !self.editor_open; ui.close_menu(); }
                    if ui.button(if self.row_h < 24.0 { "Row height: comfortable" } else { "Row height: compact" }).clicked() { self.row_h = if self.row_h < 24.0 { 26.0 } else { 20.0 }; ui.close_menu(); }
                    ui.separator();
                    if ui.button("Larger text (Ctrl +)").clicked() { self.zoom = (self.zoom + 0.1).min(2.2); }
                    if ui.button("Smaller text (Ctrl -)").clicked() { self.zoom = (self.zoom - 0.1).max(0.7); }
                    if ui.button("Reset text size (Ctrl 0)").clicked() { self.zoom = 1.15; ui.close_menu(); }
                    ui.separator();
                    if ui.button("Saved passwords...").clicked() { self.sec_open = true; ui.close_menu(); }
                    if ui.button("Customize toolbar...").clicked() { self.show_toolbar_cfg = true; ui.close_menu(); }
                    if ui.button("Command palette (Ctrl+K)").clicked() { self.palette_open = true; self.palette_q.clear(); ui.close_menu(); }
                });
                ui.menu_button("Data", |ui| {
                    if ui.button("Import CSV / Excel...").clicked() { self.import_file(); ui.close_menu(); }
                    if ui.button("Export rows (Excel, CSV, JSON)...").clicked() { self.open_export(); ui.close_menu(); }
                    ui.separator();
                    if ui.button("Duplicate ticked rows").clicked() { self.duplicate_rows(); ui.close_menu(); }
                    if ui.button("Set one column for many rows...").clicked() { self.show_bulk = true; ui.close_menu(); }
                    if ui.button(if self.pending_mode { "Review before saving: turn off" } else { "Review before saving: turn on" }).clicked() { self.pending_mode = !self.pending_mode; ui.close_menu(); }
                    ui.separator();
                    if ui.button("Design table...").clicked() { self.open_design(); ui.close_menu(); }
                    if ui.button("Column profile").clicked() { if self.prof_col >= self.result.cols.len() { self.prof_col = 0; } self.show_profile = true; ui.close_menu(); }
                    if ui.button("Explain query plan").clicked() { self.explain_plan(); ui.close_menu(); }
                });
                ui.menu_button("Tools", |ui| {
                    if ui.checkbox(&mut self.safety.backup, "Safety backup before first operation (SQLite / Access)").changed() {
                        if let Some(s) = &mut self.session { s.backup_before_write = self.safety.backup; }
                    }
                    if ui.button("Check Access driver...").clicked() {
                        self.safety.driver_report = Some(match db_safety::access_diagnostic() { Ok(report) => report, Err(e) => format!("Driver check failed: {e}") });
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("Export rows (Excel, CSV, JSON)...").clicked() { self.open_export(); ui.close_menu(); }
                    if ui.button("Import CSV / Excel...").clicked() { self.import_file(); ui.close_menu(); }
                    if ui.button("Design table (columns, indexes)...").clicked() { self.open_design(); ui.close_menu(); }
                    ui.separator();
                    if ui.button("Backup database...").clicked() { self.backup_db(); ui.close_menu(); }
                    if ui.button("Restore from backup...").clicked() { self.restore_pick(); ui.close_menu(); }
                    if ui.button("Compare with another database...").clicked() { self.show_cmp = true; ui.close_menu(); }
                    if ui.button("Compare data...").clicked() { self.dcmp.open = true; ui.close_menu(); }
                    if ui.button("Activity...").on_hover_text("Sessions, blocking and kill (SQL Server, PostgreSQL, MySQL / MariaDB)").clicked() { self.open_activity(ctx); ui.close_menu(); }
                    if ui.button("Script database...").clicked() { self.open_script_out(None); ui.close_menu(); }
                    if ui.button("Run script file...").clicked() { self.run_script_file(); ui.close_menu(); }
                    if ui.button("Schema diagram").clicked() { self.open_diagram(); ui.close_menu(); }
                    if ui.button("Copy table to another database...").clicked() {
                        if let Some(t) = &self.browse_table { self.cp_table = t.clone(); self.cp_name = t.clone(); }
                        self.show_copy = true;
                        ui.close_menu();
                    }
                    if ui.button("Database health...").clicked() { self.show_health = true; ui.close_menu(); }
                    if ui.button("Encryption / password...").clicked() { self.password.clear(); self.dialog = Dialog::SetPassword; ui.close_menu(); }
                });
                ui.menu_button("Window", |ui| {
                    if ui.button("Light theme").clicked() { self.theme = egui::ThemePreference::Light; ctx.set_theme(self.theme); save_theme(self.theme); ui.close_menu(); }
                    if ui.button(if self.row_h < 24.0 { "Row height: switch to comfortable" } else { "Row height: switch to compact" }).clicked() { self.row_h = if self.row_h < 24.0 { 28.0 } else { 21.0 }; ui.close_menu(); }
                    if ui.button("Command palette (Ctrl+K)").clicked() { self.palette_open = true; self.palette_q.clear(); ui.close_menu(); }
                    ui.separator();
                    if ui.button("Customize toolbar...").clicked() { self.show_toolbar_cfg = true; ui.close_menu(); }
                    if ui.button("Dark theme").clicked() { self.theme = egui::ThemePreference::Dark; ctx.set_theme(self.theme); save_theme(self.theme); ui.close_menu(); }
                    ui.separator();
                    if ui.button("Larger text (Ctrl +)").clicked() { self.zoom = (self.zoom + 0.1).min(2.2); }
                    if ui.button("Smaller text (Ctrl -)").clicked() { self.zoom = (self.zoom - 0.1).max(0.7); }
                    if ui.button("Reset text size (Ctrl 0)").clicked() { self.zoom = 1.15; ui.close_menu(); }
                    if ui.button(if self.editor_open { "Hide SQL editor" } else { "Show SQL editor" }).clicked() { self.editor_open = !self.editor_open; ui.close_menu(); }
                });
                ui.menu_button("Help", |ui| {
                    if ui.button("Help documentation (F1)").clicked() { self.show_help = true; ui.close_menu(); }
                    if ui.button("About DB Manager -R").clicked() { self.show_about = true; ui.close_menu(); }
                });
            });
        });
        egui::TopBottomPanel::top("tb").show(ctx, |ui| {
            ui.add_space(2.0);
            let base = ui.visuals().clone();
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let before = self.theme;
                    egui::ComboBox::from_id_salt("theme")
                        .selected_text(match self.theme { egui::ThemePreference::Light => "Light", egui::ThemePreference::Dark => "Dark", _ => "System" })
                        .width(78.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.theme, egui::ThemePreference::System, "System");
                            ui.selectable_value(&mut self.theme, egui::ThemePreference::Light, "Light");
                            ui.selectable_value(&mut self.theme, egui::ThemePreference::Dark, "Dark");
                        });
                    ui.label("Theme");
                    if self.theme != before {
                        ctx.set_theme(self.theme);
                        save_theme(self.theme);
                    }
                    if ui.add_enabled(self.session.is_some(), egui::Button::new(egui::RichText::new("Disconnect").strong())).clicked() {
                        self.disconnect();
                    }
                    let sq = self.session.as_ref().map(|s| s.is_sqlite()).unwrap_or(false);
                    if sq && ui.button("\u{1F512} Encryption").on_hover_text("Set, change or remove the password of this SQLite file").clicked() {
                        self.password.clear();
                        self.dialog = Dialog::SetPassword;
                    }
                    // the connection banner fills the space between Connect and the buttons on the right
                    let w = (ui.available_width() - 130.0).max(120.0);
                    let tag = self.active_conn.and_then(|i| self.conns.get(i)).and_then(|c| c.color);
                    let (fill, stroke, textc) = match tag {
                        Some(ci) => { let t = tag_color(ci); (egui::Color32::from_rgba_unmultiplied(t.r(), t.g(), t.b(), 28), t, base.text_color()) }
                        None => (egui::Color32::from_rgb(255, 244, 234), egui::Color32::from_rgb(240, 192, 144), egui::Color32::from_rgb(120, 58, 20)),
                    };
                    ui.allocate_ui_with_layout(egui::vec2(w, 30.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        egui::Frame::new().fill(fill).stroke(egui::Stroke::new(1.0_f32, stroke)).corner_radius(6.0).inner_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| {
                            ui.set_width(w - 22.0);
                            ui.horizontal(|ui| {
                                if let (Some(s), Some(ai)) = (&self.session, self.active_conn) {
                                    let g = self.conns.get(ai).map(|c| c.group).unwrap_or(0);
                                    egui::Frame::new().fill(GROUP_COLORS[g.min(5)]).corner_radius(4.0).inner_margin(egui::Margin::symmetric(6, 1)).show(ui, |ui| {
                                        ui.label(egui::RichText::new(GROUP_NAMES[g.min(5)].to_uppercase()).small().strong().color(egui::Color32::WHITE));
                                    });
                                    if let Some((t, col)) = script_ui::env_label(self.conns.get(ai).map(|c| c.env).unwrap_or(0)) { ui.label(egui::RichText::new(t).strong().color(col)); }
                                    let shown = match self.conns.get(ai).map(|c| &c.src) {
                                        Some(Src::Sqlite(p)) => p.display().to_string(),
                                        Some(Src::Files(f)) => f.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", "),
                                        _ => s.label.splitn(2, " - ").nth(1).unwrap_or(&s.label).to_string(),
                                    };
                                    ui.allocate_ui(egui::vec2((ui.available_width() - 150.0).max(60.0), 20.0), |ui| { ui.add(egui::Label::new(egui::RichText::new(shown).color(textc)).truncate()); });
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.label(egui::RichText::new("Connected").color(egui::Color32::from_rgb(30, 150, 80)).strong());
                                        let (dr, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                                        ui.painter().circle_filled(dr.center(), 4.0, egui::Color32::from_rgb(30, 170, 90));
                                        if s.is_encrypted() { ui.label("\u{1F512}"); }
                                    });
                                } else {
                                    ui.label(egui::RichText::new("No database open. Click Connect to open one.").color(egui::Color32::GRAY));
                                }
                            });
                        });
                    });
                    // Connect (orange) on the far left
                    ui.scope(|ui| {
                        ui.visuals_mut().widgets.inactive.weak_bg_fill = egui::Color32::from_rgb(232, 112, 30);
                        ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::NONE;
                        ui.visuals_mut().widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(210, 92, 16);
                        ui.visuals_mut().widgets.hovered.bg_stroke = egui::Stroke::NONE;
                        ui.visuals_mut().widgets.inactive.fg_stroke.color = egui::Color32::WHITE;
                        ui.visuals_mut().widgets.hovered.fg_stroke.color = egui::Color32::WHITE;
                        ui.visuals_mut().widgets.active.fg_stroke.color = egui::Color32::WHITE;
                        ui.visuals_mut().widgets.open.fg_stroke.color = egui::Color32::WHITE;
                        ui.visuals_mut().widgets.open.weak_bg_fill = egui::Color32::from_rgb(210, 92, 16);
                        ui.spacing_mut().button_padding = egui::vec2(14.0, 6.0);
                        ui.menu_button(egui::RichText::new("\u{2795}  Connect").strong(), |ui| {
                            *ui.visuals_mut() = base.clone();
                            ui.set_min_width(190.0);
                            if ui.button("SQLite file...").clicked() { self.dialog = Dialog::OpenSqlite; ui.close_menu(); }
                            if ui.button("New SQLite file...").clicked() { self.dialog = Dialog::NewSqlite; ui.close_menu(); }
                            ui.separator();
                            if cfg!(windows) && ui.button("Microsoft Access...").clicked() { self.dialog = Dialog::Access; self.status.clear(); ui.close_menu(); }
                            if ui.button("SQL Server...").clicked() { self.dialog = Dialog::SqlServer; self.status.clear(); ui.close_menu(); }
                            if ui.button("MySQL / MariaDB...").clicked() { self.open_net_dialog(3); ui.close_menu(); }
                            if ui.button("PostgreSQL...").clicked() { self.open_net_dialog(4); ui.close_menu(); }
                            ui.separator();
                            if ui.button("CSV / Excel files...").clicked() { self.open_files_dialog(); ui.close_menu(); }
                        });
                    });
                });
            });
            ui.add_space(2.0);
        });        if !self.result.cols.is_empty() {
            egui::TopBottomPanel::top("tb2").show(ctx, |ui| {
                ui.interact(ui.max_rect(), egui::Id::new("tb2_bg"), egui::Sense::click()).context_menu(|ui| {
                    if ui.button("Customize toolbar...").clicked() { self.show_toolbar_cfg = true; ui.close_menu(); }
                });
                ui.horizontal(|ui| {
                    let table_open = self.browse_table.is_some();
                    if table_open {
                        // Read-only / Edit switch
                        egui::Frame::new().fill(egui::Color32::from_rgba_unmultiplied(120, 130, 150, 36)).corner_radius(8.0).inner_margin(egui::Margin::same(3)).show(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let seg = |ui: &mut egui::Ui, label: &str, on: bool| -> bool {
                                let b = egui::Button::new(egui::RichText::new(label).strong()).fill(if on { ui.visuals().extreme_bg_color } else { egui::Color32::TRANSPARENT }).stroke(if on { egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(200, 206, 218)) } else { egui::Stroke::NONE }).corner_radius(6.0);
                                ui.add(b).clicked()
                            };
                            if seg(ui, "Read-only", !self.edit_mode) { self.edit_mode = false; self.edit = None; }
                            if seg(ui, "Edit", self.edit_mode) { self.edit_mode = self.edit_allowed(); if !self.edit_mode { return; } self.status = "Editing: double-click a cell, use Add row or the x button.".into(); }
                        });
                        ui.add_space(6.0);
                    }
                    for (id, on) in self.toolbar.clone() {
                        if !on {
                            continue;
                        }
                        match id {
                            0 => {
                                if self.edit_mode && table_open && ui.button("\u{2795} Add row").clicked() {
                                    if !self.pending.is_empty() {
                                        self.status = "Apply or discard the pending changes first.".into();
                                    } else if self.session.as_ref().map(|s| !s.is_sqlite() && s.engine() <= 2).unwrap_or(false) {
                                        self.new_row = vec![String::new(); self.result.cols.len()];
                                        self.dialog = Dialog::AddRow;
                                    } else if let (Some(t), Some(first)) = (self.browse_table.clone(), self.result.cols.iter().find(|c| *c != "_rowid_").cloned()) {
                                        if let Some(s) = self.session.as_mut() {
                                            if let Err(e) = s.add_row(&t, &first) {
                                                self.status = format!("Error: {e}");
                                            } else {
                                                self.browse(&t);
                                                self.status = "Row added.".into();
                                            }
                                        }
                                    }
                                }
                            }
                            1 => {
                                if self.edit_mode && table_open {
                                    ui.menu_button("Rows", |ui| {
                                        if ui.button("Duplicate ticked rows").on_hover_text("Copy the ticked rows (or the clicked row) as new rows").clicked() {
                                            self.duplicate_rows();
                                            ui.close_menu();
                                        }
                                        if ui.button("Set one column for many rows...").clicked() {
                                            self.show_bulk = true;
                                            ui.close_menu();
                                        }
                                        ui.separator();
                                        let mut pm = self.pending_mode;
                                        if ui.checkbox(&mut pm, "Review before saving").on_hover_text("Collect edits first, then Apply or Discard them all at once").changed() {
                                            self.pending_mode = pm;
                                        }
                                    });
                                }
                            }
                            3 => {
                                if !self.undo.is_empty() && ui.button("\u{21A9} Undo").on_hover_text("Ctrl+Z: take back the last cell edit").clicked() {
                                    self.undo_edit();
                                }
                            }
                            4 => {
                                if ui.button("Find / replace").on_hover_text("Ctrl+F").clicked() {
                                    self.show_find = true;
                                }
                            }
                            5 => {
                                if table_open && ui.button("Design").on_hover_text("Add, rename or drop columns and indexes").clicked() {
                                    self.open_design();
                                }
                            }
                            6 => {
                                ui.menu_button("Export", |ui| {
                                    if ui.button("Copy rows (to paste in Excel)").clicked() { self.copy_data(ctx, false); ui.close_menu(); }
                                    if ui.button("Copy selected rows").clicked() { self.copy_data(ctx, true); ui.close_menu(); }
                                    ui.separator();
                                    if ui.button("Save rows as Excel / CSV / JSON...").clicked() { self.open_export(); ui.close_menu(); }
                                    if ui.button("Save selected rows...").clicked() { self.export_data(true); ui.close_menu(); }
                                });
                            }
                            7 => {
                                if self.edit_mode && table_open {
                                    ui.menu_button("Import", |ui| {
                                        if ui.button("From a CSV / Excel file...").clicked() { self.import_file(); ui.close_menu(); }
                                        if ui.button("Paste from Excel").clicked() { self.paste_rows(); ui.close_menu(); }
                                    });
                                }
                            }
                            8 => {
                if ui.button("Explain").on_hover_text("Show how the database will run the SQL in the editor").clicked() {
                                    self.explain_plan();
                                }
                            }
                            9 => {
                                if ui.button("Format SQL").on_hover_text("Ctrl+Shift+F").clicked() {
                                    self.sql = sqlfmt::format_sql(&self.sql);
                                }
                            }
                            _ => {}
                        }
                    }
                    if self.pending_mode || !self.pending.is_empty() {
                        ui.separator();
                        ui.label(egui::RichText::new(format!("{} pending", self.pending.len())).strong().color(egui::Color32::from_rgb(200, 110, 20)));
                        if ui.button("Review").clicked() { self.show_pending = true; }
                        if ui.button("Apply all").clicked() { self.apply_pending(); }
                        if ui.button("Discard all").clicked() { self.discard_pending(); }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let d = self.show_detail;
                        if ui.add(egui::Button::new(egui::RichText::new("Row detail").strong().color(if d { egui::Color32::from_rgb(190, 85, 10) } else { ui.visuals().text_color() })).fill(if d { egui::Color32::from_rgb(255, 238, 222) } else { ui.visuals().widgets.inactive.weak_bg_fill }).stroke(egui::Stroke::new(1.0_f32, if d { egui::Color32::from_rgb(232, 150, 80) } else { ui.visuals().widgets.inactive.bg_stroke.color }))).on_hover_text("Show the selected row as a form (double-click a row)").clicked() {
                            self.show_detail = !d;
                        }
                        if ui.button("Chart").on_hover_text("Draw the rows as a chart").clicked() { self.open_chart(); }
                        ui.add_space(6.0);
                        { let sr = ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("\u{1F50D}  Search rows").desired_width(230.0).margin(egui::Margin::symmetric(8, 5))).on_hover_text("Searches every text column of the whole table. Press Enter."); if sr.lost_focus() { self.extra.apply_req = true; } }
                    });
                });
            });
        }        // text size: Ctrl + mouse wheel, Ctrl +/-, or the slider in the status bar
        let zd = ctx.input(|i| i.zoom_delta());
        if (zd - 1.0).abs() > 0.001 {
            self.zoom = (ctx.zoom_factor() * zd).clamp(0.7, 2.2);
        }
        if ctx.input(|i| i.modifiers.command && (i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals))) {
            self.zoom = (self.zoom + 0.1).min(2.2);
        }
        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Minus)) {
            self.zoom = (self.zoom - 0.1).max(0.7);
        }
        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Num0)) {
            self.zoom = 1.15;
        }
        if (ctx.zoom_factor() - self.zoom).abs() > 0.001 {
            ctx.set_zoom_factor(self.zoom);
            if self.screenshot.is_none() {
                if let Some(p) = hist_file("zoom.txt") { let _ = std::fs::write(p, format!("{:.2}", self.zoom)); }
            }
        }
        egui::TopBottomPanel::bottom("st").frame(egui::Frame::new().fill(ctx.style().visuals.panel_fill).inner_margin(egui::Margin::symmetric(12, 5)).stroke(egui::Stroke::new(1.0_f32, ctx.style().visuals.widgets.noninteractive.bg_stroke.color))).show(ctx, |ui| {
            ui.horizontal(|ui| {
                if let Some(t) = self.browse_table.clone() {
                    let (txt, col) = if self.edit_mode { ("EDITING", egui::Color32::from_rgb(200, 110, 20)) } else { ("READ-ONLY", egui::Color32::from_rgb(30, 140, 80)) };
                    ui.label(egui::RichText::new(txt).strong().color(col));
                    ui.separator();
                    ui.label(&t);
                    ui.separator();
                }
                if !self.result.cols.is_empty() {
                    ui.label(self.rows_label());
                    if let Some(table) = self.browse_table.clone() {
                        let idle = self.pending.is_empty() && self.safety.job.is_none();
                        let table_view = self.table_mode();
                        let can_prev = if table_view { self.bv.has_before } else { self.safety.offset > 0 };
                        if ui.add_enabled(can_prev && idle, egui::Button::new("Previous")).clicked() {
                            if table_view { self.page_prev(); } else {
                                let offset = self.safety.offset.saturating_sub(db::PAGE_ROWS);
                                self.start_query(String::new(), Some(table.clone()), offset);
                            }
                        }
                        let page_no = if table_view { self.bv.page_no.max(1) } else { self.safety.offset / db::PAGE_ROWS + 1 };
                        ui.label(format!("Page {page_no}"));
                        if table_view {
                            let r = ui.add(egui::TextEdit::singleline(&mut self.bv.jump_text).desired_width(38.0).hint_text("N"));
                            let go = ui.small_button("Go").on_hover_text("Jump to page N (one OFFSET query; paging continues by keys)").clicked();
                            if (go || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))) && idle {
                                if let Ok(n) = self.bv.jump_text.trim().parse::<usize>() { self.page_jump(n); }
                            }
                        }
                        if ui.add_enabled(self.safety.next_page && idle, egui::Button::new("Next")).clicked() {
                            if table_view { self.page_next(); } else {
                                let offset = self.safety.offset + db::PAGE_ROWS;
                                self.start_query(String::new(), Some(table.clone()), offset);
                            }
                        }
                        if table_view && self.bv.jumped { ui.weak("jumped \u{2013} rows may shift if others are editing"); }
                        if self.bv.counting {
                            if ui.small_button("Cancel count").clicked() {
                                if let Some((j, _)) = &self.extra.count_job { j.cancel.store(true, std::sync::atomic::Ordering::Relaxed); }
                            }
                        }
                        if table_view && self.bv.base.as_ref().map(|b| !b.keyset_possible()).unwrap_or(false) {
                            ui.weak("no primary key: offset paging").on_hover_text("Rows can shift between pages if others change the table.");
                        }
                    }
                    ui.separator();
                    ui.label(format!("{} selected", self.selected.len()));
                    ui.separator();
                }
                if let Some(ms) = self.last_ms {
                    ui.label(format!("{ms} ms"));
                    ui.separator();
                }
                let w = (ui.available_width() - 260.0).max(80.0);
                ui.allocate_ui_with_layout(egui::vec2(w, 18.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.set_max_width(w);
                    ui.add(egui::Label::new(egui::RichText::new(&self.status).weak()).truncate());
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(format!("{:.0}%", self.zoom_drag.unwrap_or(self.zoom) / 1.15 * 100.0));
                    ui.scope(|ui| {
                        ui.visuals_mut().selection.bg_fill = egui::Color32::from_rgb(232, 112, 30);
                        ui.visuals_mut().widgets.inactive.bg_fill = egui::Color32::from_rgb(232, 112, 30);
                        // Changing the size while the slider is being dragged rescales the slider under the mouse,
                        // which made it jump. The value is applied when the mouse is let go (or on a click / key).
                        let mut z = self.zoom_drag.unwrap_or(self.zoom);
                        let r = ui.add(egui::Slider::new(&mut z, 0.7..=2.2).show_value(false).step_by(0.05)).on_hover_text("Text size (Ctrl + mouse wheel)");
                        if r.dragged() {
                            self.zoom_drag = Some(z);
                        } else if r.changed() || self.zoom_drag.is_some() {
                            self.zoom = z;
                            self.zoom_drag = None;
                        }
                    });
                    ui.label("Zoom");
                });
            });
        });        egui::SidePanel::left("tables").resizable(true).default_width(260.0).width_range(150.0..=720.0).show(ctx, |ui| {
            ui.add(egui::TextEdit::singleline(&mut self.explorer_filter).hint_text("\u{1F50D} Search explorer").desired_width(f32::INFINITY));
            ui.add_space(2.0);
            if self.conns.is_empty() {
                ui.weak("No databases yet. Use Connect (top left) to open one.");
            }
            let mut clicked: Option<(String, bool)> = None;
            let mut reconnect: Option<usize> = None;
            let mut toggle: Option<String> = None;
            let mut tag_set: Option<(usize, Option<usize>)> = None;
            let mut env_set: Option<(usize, u8)> = None;
            let mut ro_set: Option<(usize, bool)> = None;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for g in 0..6usize {
                    let n = self.conns.iter().filter(|c| c.group == g).count();
                    if n == 0 {
                        continue;
                    }
                    let closed = self.grp_closed.contains(&g);
                    // group header: arrow, coloured square, NAME, count
                    let hw = ui.available_width();
                    let (hr, hresp) = ui.allocate_exact_size(egui::vec2(hw, 26.0), egui::Sense::click());
                    {
                        let p = ui.painter();
                        let col = ui.visuals().text_color();
                        let cx = hr.left() + 8.0;
                        let cy = hr.center().y;
                        let tri = if closed {
                            vec![egui::pos2(cx - 2.0, cy - 4.0), egui::pos2(cx - 2.0, cy + 4.0), egui::pos2(cx + 3.0, cy)]
                        } else {
                            vec![egui::pos2(cx - 4.0, cy - 2.0), egui::pos2(cx + 4.0, cy - 2.0), egui::pos2(cx, cy + 3.0)]
                        };
                        p.add(egui::Shape::convex_polygon(tri, egui::Color32::from_gray(130), egui::Stroke::NONE));
                        p.rect_filled(egui::Rect::from_center_size(egui::pos2(hr.left() + 26.0, cy), egui::vec2(10.0, 10.0)), 2.0, GROUP_COLORS[g]);
                        p.text(egui::pos2(hr.left() + 38.0, cy), egui::Align2::LEFT_CENTER, GROUP_NAMES[g].to_uppercase(), egui::FontId::proportional(12.5), col);
                        p.text(egui::pos2(hr.right() - 12.0, cy), egui::Align2::RIGHT_CENTER, n.to_string(), egui::FontId::proportional(12.5), egui::Color32::GRAY);
                    }
                    if hresp.clicked() {
                        if closed { self.grp_closed.remove(&g); } else { self.grp_closed.insert(g); }
                    }
                    if closed {
                        continue;
                    }
                    for (i, c) in self.conns.iter().enumerate().filter(|(_, c)| c.group == g) {
                        let is_active = self.active_conn == Some(i);
                        let r = list_row(ui, 6.0, &c.name, is_active, 1, c.color.map(tag_color), true).on_hover_text(&c.key);
                        if r.clicked() && !is_active {
                            reconnect = Some(i);
                        }
                        r.context_menu(|ui| {
                            ui.label("Colour tag");
                            for (k, (name, _)) in TAGS.iter().enumerate() {
                                if ui.button(egui::RichText::new(*name).color(tag_color(k))).clicked() { tag_set = Some((i, Some(k))); ui.close_menu(); }
                            }
                            if ui.button("No colour").clicked() { tag_set = Some((i, None)); ui.close_menu(); }
                            ui.separator();
                            ui.label("Environment");
                            for (n, name) in [(0u8, "Development"), (1, "Test"), (2, "Production")] {
                                if ui.selectable_label(c.env == n, name).clicked() { env_set = Some((i, n)); ui.close_menu(); }
                            }
                            if c.env == 2 { let mut ro = c.ro; if ui.checkbox(&mut ro, "Always read-only (unlock by typing the database name)").clicked() { ro_set = Some((i, ro)); ui.close_menu(); } }
                        });
                        if is_active {
                            ui.add_space(2.0);
                            ui.horizontal(|ui| {
                                ui.add_space(14.0);
                                ui.label(egui::RichText::new(format!("TABLES \u{00B7} {}", self.tables.len())).small().strong().color(egui::Color32::GRAY));
                            });
                            let ef = self.explorer_filter.to_lowercase();
                            for t in self.tables.iter().filter(|t| ef.is_empty() || t.to_lowercase().contains(&ef)) {
                                let sel = self.browse_table.as_deref() == Some(t.as_str());
                                let open = self.expanded.contains(t);
                                let resp = list_row(ui, 24.0, t, sel, 0, None, false);
                                // + / - box: show or hide the table's columns
                                let br = egui::Rect::from_center_size(egui::pos2(resp.rect.left() + 12.0, resp.rect.top() + 14.0), egui::vec2(14.0, 14.0));
                                let tog = ui.interact(br, ui.id().with(("coltoggle", t.as_str())), egui::Sense::click()).on_hover_text(if open { "Hide columns" } else { "Show columns" });
                                {
                                    let col = if sel { egui::Color32::WHITE } else { ui.visuals().text_color() };
                                    let st = egui::Stroke::new(1.2_f32, col);
                                    let p = ui.painter();
                                    p.rect_stroke(br, 3.0, st, egui::StrokeKind::Inside);
                                    p.line_segment([br.center() - egui::vec2(3.5, 0.0), br.center() + egui::vec2(3.5, 0.0)], st);
                                    if !open { p.line_segment([br.center() - egui::vec2(0.0, 3.5), br.center() + egui::vec2(0.0, 3.5)], st); }
                                }
                                if tog.clicked() { toggle = Some(t.clone()); }
                                if open {
                                    ui.horizontal(|ui| {
                                        ui.add_space(30.0);
                                        ui.vertical(|ui| {
                                            match self.col_cache.get(t) {
                                                Some(cols) if !cols.is_empty() => {
                                                    for (n, d) in cols {
                                                        ui.horizontal_wrapped(|ui| {
                                                            ui.label(egui::RichText::new(n).small());
                                                            if !d.is_empty() { ui.label(egui::RichText::new(d).small().weak()); }
                                                        });
                                                    }
                                                }
                                                _ => { ui.weak("(no columns)"); }
                                            }
                                        });
                                    });
                                }
                                if resp.clicked() && !tog.clicked() {
                                    clicked = Some((t.clone(), false));
                                }
                                resp.context_menu(|ui| {
                                    if ui.button("View (read-only)").clicked() {
                                        clicked = Some((t.clone(), false));
                                        ui.close_menu();
                                    }
                                    if ui.button("Script...").clicked() {
                                        self.sout.pending_table = Some(t.clone());
                                        ui.close_menu();
                                    }
                                    if ui.button("Edit (cells, add / delete rows)").clicked() {
                                        clicked = Some((t.clone(), true));
                                        ui.close_menu();
                                    }
                                    if ui.button(if open { "Hide columns" } else { "Show columns" }).clicked() {
                                        toggle = Some(t.clone());
                                        ui.close_menu();
                                    }
                                });
                            }
                        }
                    }
                    ui.add_space(4.0);
                }
            });
            if let Some((i, n)) = env_set {
                self.conns[i].env = n;
                if n == 2 && self.conns[i].color.is_none() { self.conns[i].color = Some(0); }
                if n != 2 { self.conns[i].ro = false; }
                if self.active_conn == Some(i) { self.sui.unlocked.remove(&i); }
            }
            if let Some((i, v)) = ro_set { self.conns[i].ro = v; if self.active_conn == Some(i) { self.sui.unlocked.remove(&i); } }
            if let Some((i, col)) = tag_set {
                self.conns[i].color = col;
            }
            if let Some(t) = toggle {
                if !self.expanded.remove(&t) {
                    if let Some(Ok((c, _))) = self.session.as_mut().map(|s| s.schema(&t)) {
                        self.col_cache.insert(t.clone(), c);
                    }
                    self.expanded.insert(t);
                }
            }
            if let Some(i) = reconnect {
                self.reconnect(i);
            }
            if let Some((t, edit)) = clicked {
                self.open_table(&t, edit);
                if edit {
                    self.status = format!("Editing {t}: double-click a cell, use Add row or the x button.");
                }
            }
        });
        if self.show_detail {
            let mut apply: Vec<(usize, usize, String)> = vec![];
            let mut close_detail = false;
            let mut copy_row: Option<bool> = None;
            let mut export_row: Option<usize> = None;
            egui::SidePanel::right("detail").resizable(true).default_width(300.0).width_range(240.0..=520.0).show(ctx, |ui| {
                let ncols = self.result.cols.len();
                match self.focus_row.filter(|r| *r < self.result.rows.len()) {
                    None => {
                        ui.label(egui::RichText::new("ROW DETAIL").small().strong().color(egui::Color32::GRAY));
                        ui.add_space(6.0);
                        ui.weak("Click a row in the grid to see all its fields here.");
                        if ui.small_button("Close").clicked() { close_detail = true; }
                    }
                    Some(r) => {
                        if self.detail_src != self.result.rows[r] || self.detail_buf.len() != ncols {
                            self.detail_src = self.result.rows[r].clone();
                            self.detail_buf = self.detail_src.iter().map(|v| if v == "NULL" { String::new() } else { v.clone() }).collect();
                            self.detail_warned = false;
                        }
                        self.detail_sync_layout();
                        let first = self.detail_first();
                        let vis = self.detail_visible();
                        let editable = self.edit_mode && self.browse_table.is_some();
                        // the title is the first field that is shown
                        let title = vis.first().and_then(|c| self.detail_src.get(*c)).cloned().unwrap_or_default();
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new("ROW DETAIL").small().strong().color(egui::Color32::GRAY));
                                ui.label(egui::RichText::new(if title == "NULL" || title.is_empty() { format!("Row {}", r + 1) } else { title }).strong().size(16.0));
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                                if ui.button("\u{00D7}").on_hover_text("Close").clicked() { close_detail = true; }
                                if ui.button("Fields").on_hover_text("Choose which fields are shown here and in what order").clicked() { self.detail_fields_open = !self.detail_fields_open; }
                            });
                        });
                        ui.separator();
                        if self.detail_fields_open {
                            self.detail_fields_list(ui);
                        } else {
                        let types: Vec<String> = (0..ncols).map(|c| {
                            let name = &self.result.cols[c];
                            let d = self.browse_table.as_ref().and_then(|t| self.col_cache.get(t)).and_then(|cc| cc.iter().find(|(n, _)| n.eq_ignore_ascii_case(name))).map(|(_, d)| d.clone()).unwrap_or_default();
                            type_label(&d)
                        }).collect();
                        let cols = self.result.cols.clone();
                        let hidden_n = self.detail_layout.hidden_count(&self.hidden_cols);
                        let typing_hidden = editable && detail::typing_in_hidden(&self.detail_src, &self.detail_buf, &vis, first);
                        if typing_hidden && !self.detail_warned {
                            self.detail_warned = true;
                            self.status = "Hidden fields are not edited: typing in a hidden field is kept but not saved.".into();
                        }
                        let avail = (ui.available_height() - 64.0).max(80.0);
                        egui::ScrollArea::vertical().max_height(avail).auto_shrink([false, false]).show(ui, |ui| {
                            let short = |v: &String| v.chars().count() <= 12 && !v.contains('\n');
                            let mut k = 0;
                            while k < vis.len() {
                                let c = vis[k];
                                let pair = k + 1 < vis.len() && short(&self.detail_buf[c]) && short(&self.detail_buf[vis[k + 1]]);
                                if pair {
                                    let d = vis[k + 1];
                                    let (mut v1, mut v2) = (std::mem::take(&mut self.detail_buf[c]), std::mem::take(&mut self.detail_buf[d]));
                                    ui.columns(2, |cs| {
                                        detail_field(&mut cs[0], &cols[c], &types[c], &mut v1, editable);
                                        detail_field(&mut cs[1], &cols[d], &types[d], &mut v2, editable);
                                    });
                                    self.detail_buf[c] = v1;
                                    self.detail_buf[d] = v2;
                                    k += 2;
                                } else {
                                    let mut v = std::mem::take(&mut self.detail_buf[c]);
                                    detail_field(ui, &cols[c], &types[c], &mut v, editable);
                                    self.detail_buf[c] = v;
                                    k += 1;
                                }
                            }
                            if typing_hidden { ui.colored_label(egui::Color32::from_rgb(200, 110, 20), "Hidden fields are not edited."); }
                            if hidden_n > 0 {
                                let t = format!("{hidden_n} field{} hidden \u{2013} Fields...", if hidden_n == 1 { "" } else { "s" });
                                if ui.add(egui::Label::new(egui::RichText::new(t).small().weak()).sense(egui::Sense::click())).on_hover_text("Open the Fields list").clicked() { self.detail_fields_open = true; }
                            }
                        });
                        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                            ui.horizontal(|ui| {
                                let w = (ui.available_width() - 8.0) / 2.0;
                                let cr = ui.add_sized([w, 28.0], egui::Button::new("Copy row"));
                                if cr.clicked() { copy_row = Some(false); }
                                cr.context_menu(|ui| {
                                    if ui.button("Copy with hidden fields").clicked() { copy_row = Some(true); ui.close_menu(); }
                                });
                                if ui.add_sized([w, 28.0], egui::Button::new("Export row")).clicked() { export_row = Some(r); }
                            });
                            if editable {
                                ui.horizontal(|ui| {
                                    if ui.button("Save changes").clicked() {
                                        // only the fields that are shown are saved
                                        for (c, v) in detail::changed_visible(&self.detail_src, &self.detail_buf, &vis, first) {
                                            apply.push((r, c, v));
                                        }
                                    }
                                    if ui.button("Undo typing").clicked() {
                                        self.detail_buf = self.detail_src.iter().map(|v| if v == "NULL" { String::new() } else { v.clone() }).collect();
                                    }
                                });
                            }
                        });
                        if let Some(all) = copy_row {
                            let (h, v) = self.detail_row_fields(&self.detail_src.clone(), all);
                            let mut t = h.join("\t");
                            t += "\r\n";
                            t += &v.iter().map(|x| tsv_escape(x)).collect::<Vec<_>>().join("\t");
                            ctx.copy_text(t);
                            self.status = "Row copied (paste into Excel with Ctrl+V).".into();
                        }
                        }
                    }
                }
            });
            if close_detail { self.show_detail = false; }
            if let Some(r) = export_row { self.export_row_dlg = Some(r); }
            if !apply.is_empty() {
                let n = apply.len();
                let mut err = None;
                for (r, c, v) in apply {
                    if let Err(e) = self.set_cell(r, c, v) { err = Some(e); break; }
                }
                self.status = match err { Some(e) => format!("Error: {e}"), None => format!("Saved {n} field(s).") };
            }
        }        egui::CentralPanel::default().show(ctx, |ui| {
            let mut switch: Option<usize> = None;
            let mut close: Option<usize> = None;
            let mut tab_action: Option<(u8, usize, String)> = None;
            let mut add = false;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for i in 0..self.tabs.len() {
                    let title = if i == self.active {
                        self.browse_table.clone()
                    } else {
                        self.tabs[i].table.clone()
                    }
                    .unwrap_or_else(|| "Query".to_string());
                    let pinned = self.pinned.contains(&title);
                    let shown = if pinned { format!("* {title}") } else { title.clone() };
                    let prod_conn = self.active_conn.and_then(|c| self.conns.get(c)).map(|c| c.env == 2).unwrap_or(false);
                    let tx_open = if i == self.active { self.ss.ts.tx.open } else { self.tabs[i].ss.ts.tx.open };
                    let shown = if tx_open { format!("{shown} (tx)") } else { shown };
                    let shown = if prod_conn { format!("{shown}  PRODUCTION") } else { shown };
                    let sel = i == self.active;
                    let can_close = !pinned && self.tabs.len() > 1;
                    let tcol = if sel { ui.visuals().strong_text_color() } else { egui::Color32::from_gray(110) };
                    let tcol = if prod_conn { egui::Color32::from_rgb(200, 40, 40) } else { tcol };
                    let galley = ui.painter().layout_no_wrap(shown, egui::FontId::proportional(13.5), tcol);
                    let extra = if sel && can_close { 22.0 } else { 0.0 };
                    let (rect, r) = ui.allocate_exact_size(egui::vec2(galley.size().x + 28.0 + extra, 30.0), egui::Sense::click());
                    if ui.is_rect_visible(rect) {
                        if sel {
                            ui.painter().rect_filled(rect, egui::CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 }, ui.visuals().extreme_bg_color);
                            ui.painter().line_segment([rect.left_top() + egui::vec2(1.0, 1.0), rect.right_top() + egui::vec2(-1.0, 1.0)], egui::Stroke::new(2.5_f32, egui::Color32::from_rgb(232, 112, 30)));
                        } else if r.hovered() {
                            ui.painter().rect_filled(rect, egui::CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 }, egui::Color32::from_rgba_unmultiplied(120, 130, 150, 24));
                        }
                        ui.painter().galley(egui::pos2(rect.left() + 14.0, rect.center().y - galley.size().y / 2.0), galley, tcol);
                    }
                    if sel && can_close {
                        let cr = egui::Rect::from_center_size(egui::pos2(rect.right() - 16.0, rect.center().y), egui::vec2(16.0, 16.0));
                        let cresp = ui.interact(cr, ui.id().with(("tabx", i)), egui::Sense::click());
                        let cc = if cresp.hovered() { egui::Color32::from_rgb(200, 60, 40) } else { egui::Color32::from_gray(130) };
                        ui.painter().line_segment([cr.center() + egui::vec2(-3.5, -3.5), cr.center() + egui::vec2(3.5, 3.5)], egui::Stroke::new(1.4_f32, cc));
                        ui.painter().line_segment([cr.center() + egui::vec2(-3.5, 3.5), cr.center() + egui::vec2(3.5, -3.5)], egui::Stroke::new(1.4_f32, cc));
                        if cresp.clicked() {
                            close = Some(i);
                        } else if r.clicked() {
                            switch = Some(i);
                        }
                    } else if r.clicked() {
                        switch = Some(i);
                    }
                    r.context_menu(|ui| {
                        if pinned {
                            if ui.button("Unpin tab").clicked() { tab_action = Some((0, i, title.clone())); ui.close_menu(); }
                        } else if title != "Query" && ui.button("Pin tab (keep it open)").clicked() {
                            tab_action = Some((0, i, title.clone())); ui.close_menu();
                        }
                        if ui.button("Duplicate").clicked() { tab_action = Some((1, i, title.clone())); ui.close_menu(); }
                        if i > 0 && ui.button("Move left").clicked() { tab_action = Some((2, i, title.clone())); ui.close_menu(); }
                        if i + 1 < self.tabs.len() && ui.button("Move right").clicked() { tab_action = Some((3, i, title.clone())); ui.close_menu(); }
                        if self.tabs.len() > 1 && ui.button("Close other tabs").clicked() { tab_action = Some((4, i, title.clone())); ui.close_menu(); }
                    });
                }
                if ui.add(egui::Button::new(egui::RichText::new("+").size(16.0)).frame(false)).on_hover_text("New query tab").clicked() {
                    add = true;
                }
            });            if let Some((a, i, title)) = tab_action {
                self.tab_op(a, i, title);
            } else if let Some(i) = close {
                self.close_tab(i);
            } else if let Some(i) = switch {
                self.switch_tab(i);
            } else if add {
                self.new_tab();
            }
            self.messages_panel(ui);
            ui.separator();
            if !self.editor_open {
                if ui.button("Show SQL editor").clicked() { self.editor_open = true; }
            } else {
            egui::TopBottomPanel::top("editor_panel").resizable(true).min_height(70.0).default_height(110.0).show_inside(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("SQL").small().strong().color(egui::Color32::GRAY));
                ui.scope(|ui| {
                    ui.visuals_mut().widgets.inactive.weak_bg_fill = egui::Color32::from_rgb(34, 140, 80);
                    ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::NONE;
                    ui.visuals_mut().widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(26, 118, 66);
                    ui.visuals_mut().widgets.hovered.bg_stroke = egui::Stroke::NONE;
                    ui.visuals_mut().widgets.inactive.fg_stroke.color = egui::Color32::WHITE;
                    ui.visuals_mut().widgets.hovered.fg_stroke.color = egui::Color32::WHITE;
                    ui.spacing_mut().button_padding = egui::vec2(12.0, 5.0);
                    if ui.button(egui::RichText::new("\u{25B6}  Run F5").strong()).on_hover_text("Runs the selected text, or everything. Ctrl+Enter runs the statement under the cursor.").clicked() { self.run_sql(); }
                });
                self.script_toolbar(ui);
                if ui.button("Explain").on_hover_text("Show how the database will run this SQL (plan view)").clicked() { self.explain_plan(); }
                if ui.button("Format").on_hover_text("Tidy the SQL: capital keywords, one clause per line (Ctrl+Shift+F)").clicked() { self.sql = sqlfmt::format_sql(&self.sql); }
                if ui.button("History / Snippets").clicked() { self.show_hist = !self.show_hist; }
                if ui.button("Save snippet").on_hover_text("Save the SQL under a name").clicked() { self.show_hist = true; }
                if ui.add(egui::Button::new("Hide editor").frame(false)).on_hover_text("Give all the room to the results").clicked() { self.editor_open = false; }
            });
            let id = ui.make_persistent_id("sql_editor");
            self.sui.editor_id = Some(id);
            let run_cur = ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
            if let Some(line) = self.sui.goto_line.take() {
                let idx: usize = self.sql.split('\n').take(line.saturating_sub(1)).map(|l| l.chars().count() + 1).sum();
                let mut st = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(idx))));
                st.store(ui.ctx(), id);
            }
            if let Some((a, b)) = self.sui.select_chars.take() {
                let mut st = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(a), egui::text::CCursor::new(b))));
                st.store(ui.ctx(), id);
            }
            // keys for the suggestion list (taken before the editor sees them)
            let mut accept: Option<usize> = None;
            if let Some((_, _, _, cands)) = self.ac.clone() {
                let n = cands.len().min(10);
                if n > 0 {
                    ui.input_mut(|i| {
                        if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) { self.ac_sel = (self.ac_sel + 1) % n; }
                        if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) { self.ac_sel = (self.ac_sel + n - 1) % n; }
                        if i.consume_key(egui::Modifiers::NONE, egui::Key::Tab) || i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) { accept = Some(self.ac_sel.min(n - 1)); }
                        if i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) { self.ac_hidden_for = Some(self.sql.clone()); }
                    });
                }
            }
            if self.ac_hidden_for.is_some() && self.ac_hidden_for.as_deref() == Some(self.sql.as_str()) {
                self.ac = None;
            }
            if let (Some(idx), Some((_, start, cur, cands))) = (accept, self.ac.clone()) {
                if let Some((c, _)) = cands.get(idx) {
                    let chars: Vec<char> = self.sql.chars().collect();
                    let cur = cur.min(chars.len());
                    let before: String = chars[..start.min(cur)].iter().collect();
                    let after: String = chars[cur..].iter().collect();
                    self.sql = format!("{before}{c}{after}");
                    let pos = start + c.chars().count();
                    let mut st = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                    st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(pos))));
                    st.store(ui.ctx(), id);
                    self.ac = None;
                }
            }
            let line_h = ui.text_style_height(&egui::TextStyle::Monospace);
            let rows = (((ui.available_height() - 52.0) / line_h).floor() as usize).max(2);
            let dark = ui.visuals().dark_mode;
            let fsize = ui.style().text_styles.get(&egui::TextStyle::Monospace).map(|f| f.size).unwrap_or(13.0);
            let bold_ready = self.fonts_state >= 2;
            let known: std::collections::HashSet<String> = self.tables.iter().map(|t| t.to_lowercase()).collect();
            let mut layouter = |ui: &egui::Ui, text: &str, wrap: f32| {
                let mut job = highlight::job(text, dark, fsize, &known, bold_ready);
                job.wrap.max_width = wrap;
                ui.fonts(|f| f.layout_job(job))
            };
            let out = egui::TextEdit::multiline(&mut self.sql).id(id).desired_rows(rows).desired_width(f32::INFINITY).font(egui::TextStyle::Monospace).margin(egui::Margin { left: 38, right: 6, top: 5, bottom: 5 }).layouter(&mut layouter).show(ui);
            {
                // line numbers in the left margin
                let p = ui.painter();
                let mut n = 1;
                let mut new_line = true;
                for pr in &out.galley.rows {
                    if new_line {
                        let y = out.galley_pos.y + pr.rect.center().y;
                        p.text(egui::pos2(out.galley_pos.x - 10.0, y), egui::Align2::RIGHT_CENTER, n.to_string(), egui::FontId::monospace(11.5), egui::Color32::from_gray(150));
                        n += 1;
                    }
                    new_line = pr.ends_with_newline;
                }
            }
            // auto-complete list while typing: fields of the open / mentioned tables, table names, SQL words
            if let Some(r) = out.state.cursor.char_range() { self.sui.ed_cursor = (r.secondary.index, r.primary.index); }
            if run_cur { self.run_editor(true); }
            let focused = out.response.has_focus();
            if focused {
                let cursor = out.state.cursor.char_range().map(|r| r.primary.index).unwrap_or(0);
                let chars: Vec<char> = self.sql.chars().collect();
                let cur = cursor.min(chars.len());
                let mut start = cur;
                while start > 0 && (chars[start - 1].is_alphanumeric() || chars[start - 1] == '_') {
                    start -= 1;
                }
                let prefix: String = chars[start..cur].iter().collect();
                let after_dot = start > 0 && chars[start - 1] == '.';
                let old_first = self.ac.as_ref().and_then(|a| a.3.first().cloned());
                self.ac = if (prefix.is_empty() && !after_dot) || self.ac_hidden_for.as_deref() == Some(self.sql.as_str()) {
                    None
                } else {
                    let mut cands = self.ac_candidates(&chars, start, &prefix);
                    cands.truncate(10);
                    if cands.is_empty() { None } else { Some((self.sql.clone(), start, cur, cands)) }
                };
                if self.ac.as_ref().and_then(|a| a.3.first().cloned()) != old_first {
                    self.ac_sel = 0;
                }
            } else if matches!(&self.ac, Some((s, ..)) if *s != self.sql) {
                self.ac = None;
            }
            if let Some((_, start, cur, cands)) = self.ac.clone() {
                let caret = out.galley.pos_from_ccursor(egui::text::CCursor::new(start)).left_bottom();
                let pos = out.galley_pos + caret.to_vec2() + egui::vec2(0.0, 3.0);
                let mut pick: Option<usize> = None;
                egui::Area::new(egui::Id::new("ac_popup")).order(egui::Order::Foreground).fixed_pos(pos).show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_width(240.0);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        for (i, (c, kind)) in cands.iter().enumerate() {
                            let col = match kind { 1 => egui::Color32::from_rgb(40, 100, 180), 2 => egui::Color32::from_rgb(30, 130, 80), _ => egui::Color32::from_rgb(120, 120, 120) };
                            let tag = match kind { 1 => "table", 2 => "field", _ => "word" };
                            let r = ui.horizontal(|ui| {
                                let r = ui.selectable_label(i == self.ac_sel, egui::RichText::new(c).color(col).strong());
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { ui.weak(tag); });
                                r
                            }).inner;
                            if r.clicked() { pick = Some(i); }
                        }
                        ui.weak("Up / Down to choose, Tab or Enter to insert, Esc to close");
                    });
                });
                if let Some(i) = pick {
                    if let Some((c, _)) = cands.get(i) {
                        let chars: Vec<char> = self.sql.chars().collect();
                        let cur = cur.min(chars.len());
                        let before: String = chars[..start.min(cur)].iter().collect();
                        let after: String = chars[cur..].iter().collect();
                        self.sql = format!("{before}{c}{after}");
                        let p = start + c.chars().count();
                        let mut st = out.state.clone();
                        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(p))));
                        st.store(ui.ctx(), id);
                        ui.memory_mut(|m| m.request_focus(id));
                        self.ac = None;
                    }
                } else if !focused && ui.input(|i| i.pointer.any_released()) {
                    self.ac = None;
                }
            }
            });
            }
            self.grid(ui);
        });
    }
    /// Tab menu actions: 0 pin/unpin, 1 duplicate, 2 move left, 3 move right, 4 close others.
    pub(crate) fn tab_op(&mut self, action: u8, i: usize, title: String) {
        if !self.changes_guard() { return; }
        match action {
            0 => {
                if !self.pinned.remove(&title) {
                    self.pinned.insert(title);
                }
            }
            1 => {
                self.save_current();
                let copy = self.tabs[i].clone();
                self.tabs.insert(i + 1, copy);
                self.load_tab(i + 1);
            }
            2 | 3 => {
                self.save_current();
                let j = if action == 2 { i - 1 } else { i + 1 };
                self.tabs.swap(i, j);
                if self.active == i { self.active = j } else if self.active == j { self.active = i }
                let a = self.active;
                self.load_tab(a);
            }
            _ => {
                self.save_current();
                let keep: Vec<bool> = self.tabs.iter().enumerate().map(|(k, t)| k == i || t.table.as_ref().map(|n| self.pinned.contains(n)).unwrap_or(false)).collect();
                let new_active = keep.iter().take(i).filter(|k| **k).count();
                let mut k = 0;
                self.tabs.retain(|_| { k += 1; keep[k - 1] });
                self.load_tab(new_active);
            }
        }
    }

    pub(crate) fn palette_items(&self) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = vec![];
        for t in &self.tables {
            v.push((format!("Open table: {t}"), format!("table:{t}")));
        }
        for (label, id) in [
            ("Connect: SQLite file", "c_sqlite"), ("Connect: SQL Server", "c_sqlserver"), ("Connect: Access", "c_access"),
            ("Connect: MySQL / MariaDB", "c_mysql"), ("Connect: PostgreSQL", "c_pg"), ("Open CSV / Excel files", "c_files"),
            ("Design table", "design"), ("Find and replace", "find"), ("Undo cell edit", "undo"),
            ("Export rows", "export"), ("Schema diagram", "diagram"), ("Compare databases", "compare"),
            ("Copy table to another database", "copy"), ("Database health", "health"), ("Backup database", "backup"),
            ("Restore from backup", "restore"), ("Toggle row detail", "detail"), ("Duplicate selected rows", "dup"), ("Column profile (empty, distinct, min, max, most common)", "profile"), ("Explain query plan", "explain"), ("Customize toolbar", "toolbar"), ("Format SQL", "format"), ("Review before saving: on / off", "pending"), ("Apply pending changes", "apply"), ("Discard pending changes", "discard"), ("Set a column for selected rows", "bulk"), ("Show / hide SQL editor", "editor"),
            ("Row height: compact", "h_compact"), ("Row height: comfortable", "h_comfy"),
            ("Theme: light", "t_light"), ("Theme: dark", "t_dark"), ("Help", "help"),
        ] {
            if id == "c_access" && !cfg!(windows) { continue; }
            v.push((label.to_string(), id.to_string()));
        }
        v
    }

    pub(crate) fn run_command(&mut self, ctx: &egui::Context, id: &str) {
        if let Some(t) = id.strip_prefix("table:") {
            self.open_table(t, false);
            return;
        }
        match id {
            "c_sqlite" => self.dialog = Dialog::OpenSqlite,
            "c_sqlserver" => self.dialog = Dialog::SqlServer,
            "c_access" => self.dialog = Dialog::Access,
            "c_mysql" => self.open_net_dialog(3),
            "c_pg" => self.open_net_dialog(4),
            "c_files" => self.open_files_dialog(),
            "design" => self.open_design(),
            "find" => self.show_find = true,
            "undo" => self.undo_edit(),
            "export" => self.open_export(),
            "diagram" => self.open_diagram(),
            "compare" => self.show_cmp = true,
            "copy" => {
                if let Some(t) = &self.browse_table { self.cp_table = t.clone(); self.cp_name = t.clone(); }
                self.show_copy = true;
            }
            "health" => self.show_health = true,
            "backup" => self.backup_db(),
            "restore" => self.restore_pick(),
            "detail" => self.show_detail = !self.show_detail,
            "dup" => self.duplicate_rows(),
            "profile" => { if self.prof_col >= self.result.cols.len() { self.prof_col = 0; } self.show_profile = true; }
            "explain" => self.explain_plan(),
            "toolbar" => self.show_toolbar_cfg = true,
            "format" => self.sql = sqlfmt::format_sql(&self.sql),
            "pending" => self.pending_mode = !self.pending_mode,
            "apply" => self.apply_pending(),
            "discard" => self.discard_pending(),
            "bulk" => self.show_bulk = true,
            "editor" => self.editor_open = !self.editor_open,
            "h_compact" => self.row_h = 21.0,
            "h_comfy" => self.row_h = 28.0,
            "t_light" => { self.theme = egui::ThemePreference::Light; ctx.set_theme(self.theme); save_theme(self.theme); }
            "t_dark" => { self.theme = egui::ThemePreference::Dark; ctx.set_theme(self.theme); save_theme(self.theme); }
            "help" => self.show_help = true,
            _ => {}
        }
    }

    pub(crate) fn palette_window(&mut self, ctx: &egui::Context) {
        let q = self.palette_q.to_lowercase();
        let items: Vec<(String, String)> = self.palette_items().into_iter().filter(|(l, _)| q.is_empty() || l.to_lowercase().contains(&q)).take(12).collect();
        let mut run: Option<String> = None;
        let mut close = false;
        egui::Window::new("Command palette")
            .title_bar(false)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 80.0))
            .fixed_size([460.0, 0.0])
            .show(ctx, |ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut self.palette_q).hint_text("Type a table or a command...").desired_width(f32::INFINITY));
                r.request_focus();
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) { close = true; }
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    if let Some((_, id)) = items.first() { run = Some(id.clone()); }
                }
                ui.add_space(4.0);
                for (label, id) in &items {
                    if ui.selectable_label(false, label).clicked() { run = Some(id.clone()); }
                }
                if items.is_empty() { ui.weak("Nothing matches."); }
            });
        if let Some(id) = run {
            self.palette_open = false;
            self.run_command(ctx, &id);
        } else if close {
            self.palette_open = false;
        }
    }
    pub(crate) fn load_toolbar() -> Vec<(u8, bool)> {
        let default: Vec<(u8, bool)> = vec![(0, true), (1, true), (3, true), (4, true), (5, true), (7, true), (6, true), (8, false), (9, false)];
        let Some(t) = hist_file("toolbar.txt").and_then(|p| std::fs::read_to_string(p).ok()) else { return default };
        let mut v: Vec<(u8, bool)> = t.split(',').filter_map(|x| { let (a, b) = x.trim().split_once(':')?; Some((a.parse().ok()?, b == "1")) }).filter(|(a, _)| TOOL_ITEMS.iter().any(|t| t.0 == *a)).collect();
        for d in &default {
            if !v.iter().any(|x| x.0 == d.0) { v.push(*d); }
        }
        v
    }

    pub(crate) fn save_toolbar(&self) {
        if self.screenshot.is_some() { return; }
        if let Some(p) = hist_file("toolbar.txt") {
            let _ = std::fs::write(p, self.toolbar.iter().map(|(a, b)| format!("{a}:{}", if *b { 1 } else { 0 })).collect::<Vec<_>>().join(","));
        }
    }

    pub(crate) fn toolbar_window(&mut self, ctx: &egui::Context) {
        if !self.show_toolbar_cfg {
            return;
        }
        let mut open = true;
        let mut changed = false;
        let mut reset = false;
        egui::Window::new("Customize toolbar").open(&mut open).default_width(380.0).show(ctx, |ui| {
            ui.weak("Tick what you want in the table bar and use the arrows to change the order.");
            let n = self.toolbar.len();
            let mut swap: Option<(usize, usize)> = None;
            for i in 0..n {
                let id = self.toolbar[i].0;
                let name = TOOL_ITEMS.iter().find(|t| t.0 == id).map(|t| t.1).unwrap_or("");
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut self.toolbar[i].1, name).changed() { changed = true; }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if i + 1 < n && ui.small_button("Down").clicked() { swap = Some((i, i + 1)); }
                        if i > 0 && ui.small_button("Up").clicked() { swap = Some((i - 1, i)); }
                    });
                });
            }
            if let Some((a, b)) = swap { self.toolbar.swap(a, b); changed = true; }
            ui.separator();
            if ui.button("Reset to default").clicked() { reset = true; }
        });
        if reset {
            if let Some(p) = hist_file("toolbar.txt") { let _ = std::fs::remove_file(p); }
            self.toolbar = vec![(0, true), (1, true), (3, true), (4, true), (5, true), (7, true), (6, true), (8, false), (9, false)];
        }
        if changed { self.save_toolbar(); }
        self.show_toolbar_cfg = open;
    }

}
