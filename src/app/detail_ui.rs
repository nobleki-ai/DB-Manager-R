//! The Row detail pane: which fields it shows and in what order (the "Fields" list), saved per table.
use crate::detail::{self, Layout};
use crate::*;

impl App {
    /// First result column that belongs to the data (a SQLite row id comes first and is never shown).
    pub(crate) fn detail_first(&self) -> usize {
        if self.session.as_ref().map(|s| s.is_sqlite()).unwrap_or(false) { 1 } else { 0 }
    }

    fn detail_names(&self) -> Vec<String> {
        self.result.cols.iter().skip(self.detail_first()).cloned().collect()
    }

    /// Load (when the table or column list changed) and tidy the layout for the current result.
    pub(crate) fn detail_sync_layout(&mut self) {
        let names = self.detail_names();
        let conn = self.active_conn.and_then(|i| self.conns.get(i)).map(|c| c.key.clone()).unwrap_or_default();
        let key = detail::layout_key(&conn, self.browse_table.as_deref(), &names);
        if key != self.detail_layout_key {
            self.detail_layout = self.detail_layouts.get(&key).map(|s| Layout::decode(s)).unwrap_or_default();
            self.detail_layout_key = key;
            self.detail_fields_open = false;
            self.detail_sel = None;
        }
        self.detail_layout.reconcile(&names);
    }

    /// Remember the layout of this table (settings file, by column names).
    pub(crate) fn detail_save(&mut self) {
        self.detail_layouts.insert(self.detail_layout_key.clone(), self.detail_layout.encode());
        if self.screenshot.is_some() { return; }
        let mut lines: Vec<String> = self.detail_layouts.iter().map(|(k, v)| format!("{}{}{}", esc(k), char::from(9u8), esc(v))).collect();
        lines.sort();
        save_list(&hist_file("detail_layouts.txt"), &lines);
    }

    /// Result column indexes of the fields shown in the pane, in pane order.
    pub(crate) fn detail_visible(&self) -> Vec<usize> {
        let first = self.detail_first();
        self.detail_layout.visible(&self.detail_names(), &self.hidden_cols).into_iter().map(|i| i + first).collect()
    }

    fn detail_type(&self, name: &str) -> String {
        let d = self.browse_table.as_ref().and_then(|t| self.col_cache.get(t)).and_then(|cc| cc.iter().find(|(n, _)| n.eq_ignore_ascii_case(name))).map(|(_, d)| d.clone()).unwrap_or_default();
        type_label(&d)
    }

    fn detail_key_columns(&self) -> Vec<String> {
        let keys: Vec<String> = self.browse_table.as_ref().and_then(|t| self.col_cache.get(t)).map(|cc| cc.iter().filter(|(_, d)| d.contains("PRIMARY KEY")).map(|(n, _)| n.clone()).collect()).unwrap_or_default();
        if keys.is_empty() { self.detail_names().into_iter().take(1).collect() } else { keys }
    }

    /// The compact "Fields" list that replaces the field view until Done.
    pub(crate) fn detail_fields_list(&mut self, ui: &mut egui::Ui) {
        let names = self.detail_names();
        let mut changed = false;
        let mut done = false;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Fields").strong());
            ui.add(egui::TextEdit::singleline(&mut self.detail_filter).hint_text("search").desired_width(f32::INFINITY));
        });
        let mut same = self.detail_layout.same_as_grid;
        if ui.checkbox(&mut same, "Same as grid").on_hover_text("Follow the columns hidden in the grid; only the order below is kept here").changed() {
            self.detail_layout.same_as_grid = same;
            changed = true;
        }
        ui.separator();
        // keyboard: Alt+Up / Alt+Down move the selected line, Space shows / hides it
        let typing = ui.memory(|m| m.focused().is_some());
        if let (Some(sel), false) = (self.detail_sel.clone(), typing) {
            let (up, down, space) = ui.input_mut(|i| (
                i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowUp),
                i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Space),
            ));
            if up { changed |= self.detail_layout.move_up(&sel); }
            if down { changed |= self.detail_layout.move_down(&sel); }
            if space && !self.detail_layout.same_as_grid { self.detail_layout.toggle(&sel); changed = true; }
        }
        let filter = self.detail_filter.to_lowercase();
        let order = self.detail_layout.order.clone();
        let height = (ui.available_height() - 70.0).max(80.0);
        egui::ScrollArea::vertical().max_height(height).auto_shrink([false, false]).show(ui, |ui| {
            for (pos, name) in order.iter().enumerate() {
                if !filter.is_empty() && !name.to_lowercase().contains(&filter) { continue; }
                ui.horizontal(|ui| {
                    let mut shown = !self.detail_layout.is_hidden(name, &self.hidden_cols);
                    if ui.add_enabled(!self.detail_layout.same_as_grid, egui::Checkbox::without_text(&mut shown)).on_hover_text("Show or hide this field").changed() {
                        self.detail_layout.toggle(name);
                        changed = true;
                    }
                    let selected = self.detail_sel.as_deref() == Some(name.as_str());
                    if ui.selectable_label(selected, name).clicked() { self.detail_sel = Some(name.clone()); }
                    ui.weak(self.detail_type(name));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add_enabled(pos + 1 < order.len(), egui::Button::new("v").small()).on_hover_text("Move down").clicked() { self.detail_layout.move_down(name); changed = true; }
                        if ui.add_enabled(pos > 0, egui::Button::new("^").small()).on_hover_text("Move up").clicked() { self.detail_layout.move_up(name); changed = true; }
                    });
                });
            }
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Show all").clicked() { self.detail_layout.show_all(); changed = true; }
            if ui.small_button("Hide all except key").clicked() { let k = self.detail_key_columns(); self.detail_layout.hide_all_except(&k); changed = true; }
            if ui.small_button("Reset order").clicked() { self.detail_layout.reset_order(&names); changed = true; }
            if ui.button("Done").clicked() { done = true; }
        });
        if changed { self.detail_save(); }
        if done { self.detail_fields_open = false; self.detail_filter.clear(); }
    }

    /// Header and values of one row for Copy row / Export row.
    pub(crate) fn detail_row_fields(&self, row: &[String], include_hidden: bool) -> (Vec<String>, Vec<String>) {
        detail::row_fields(&self.result.cols, row, &self.detail_layout_full(), &self.hidden_cols, include_hidden, self.detail_first())
    }

    /// The layout over the full column list (the stored one has no row id column).
    fn detail_layout_full(&self) -> Layout {
        let mut l = self.detail_layout.clone();
        for c in self.result.cols.iter().take(self.detail_first()) {
            l.order.insert(0, c.clone());
        }
        l
    }

    /// "Export row": choose whether hidden fields come along, then pick the file.
    pub(crate) fn export_row_window(&mut self, ctx: &egui::Context) {
        let Some(r) = self.export_row_dlg else { return };
        let mut go = false;
        let mut cancel = false;
        egui::Modal::new(egui::Id::new("export-row")).show(ctx, |ui| {
            ui.heading("Export row");
            ui.label("The fields shown in the Row detail pane are exported in the pane's order.");
            ui.checkbox(&mut self.export_include_hidden, "Include hidden fields");
            ui.horizontal(|ui| {
                if ui.button("Choose file and export...").clicked() { go = true; }
                if ui.button("Cancel").clicked() { cancel = true; }
            });
        });
        if go {
            self.export_row_dlg = None;
            if let Some(row) = self.result.rows.get(r).cloned() {
                let (cols, vals) = self.detail_row_fields(&row, self.export_include_hidden);
                let name = self.browse_table.clone().unwrap_or_else(|| "row".into());
                self.write_export(cols, vec![vals], name);
            }
        } else if cancel {
            self.export_row_dlg = None;
        }
    }
}
