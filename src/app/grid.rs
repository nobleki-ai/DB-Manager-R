//! The result grid: editing, undo, find and replace, bulk edits, pending edits, profile and file helpers.

use crate::*;

impl App {
    /// Headers and rows to copy/export: the shown rows, or only the ticked ones. The hidden rowid column is left out.
    pub(crate) fn data_view(&self, only_selected: bool) -> (Vec<String>, Vec<Vec<String>>) {
        let skip = if self.session.as_ref().map(|s| s.is_sqlite()).unwrap_or(false) && self.browse_table.is_some() { 1 } else { 0 };
        let needle = if self.table_mode() { String::new() } else { self.search.to_lowercase() };
        let cols = self.result.cols[skip.min(self.result.cols.len())..].to_vec();
        let rows = self
            .result
            .rows
            .iter()
            .enumerate()
            .filter(|(i, r)| {
                if only_selected {
                    self.selected.contains(i)
                } else {
                    needle.is_empty() || r.iter().any(|v| v.to_lowercase().contains(&needle))
                }
            })
            .map(|(_, r)| r[skip..].iter().map(|v| if v == "NULL" { String::new() } else { v.clone() }).collect())
            .collect();
        (cols, rows)
    }

    pub(crate) fn copy_data(&mut self, ctx: &egui::Context, only_selected: bool) {
        let (cols, rows) = self.data_view(only_selected);
        if only_selected && rows.is_empty() {
            self.status = "Tick the rows you want first (checkbox at the left of each row).".into();
            return;
        }
        let mut out = cols.iter().map(|c| tsv_escape(c)).collect::<Vec<_>>().join("\t");
        for r in &rows {
            out.push_str("\r\n");
            out.push_str(&r.iter().map(|c| tsv_escape(c)).collect::<Vec<_>>().join("\t"));
        }
        ctx.copy_text(out.clone());
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(out);
        }
        self.status = format!("Copied {} row(s) with headers. Paste into Excel with Ctrl+V.", rows.len());
    }

    pub(crate) fn export_data(&mut self, only_selected: bool) {
        let (cols, rows) = self.data_view(only_selected);
        if only_selected && rows.is_empty() {
            self.status = "Tick the rows you want first (checkbox at the left of each row).".into();
            return;
        }
        let name = self.browse_table.clone().unwrap_or_else(|| "query".into());
        self.write_export(cols, rows, name);
    }

    /// Ask for a file and write these columns and rows as Excel, CSV or JSON.
    pub(crate) fn write_export(&mut self, cols: Vec<String>, rows: Vec<Vec<String>>, name: String) {
        let Some(path) = rfd::FileDialog::new()
            .set_file_name(format!("{name}.xlsx"))
            .add_filter("Excel workbook", &["xlsx"])
            .add_filter("CSV", &["csv"])
            .add_filter("JSON", &["json"])
            .save_file()
        else {
            return;
        };
        let is_json = path.extension().map(|e| e.eq_ignore_ascii_case("json")).unwrap_or(false);
        let res = if is_json {
            let mut s = String::from("[\n");
            for (ri, r) in rows.iter().enumerate() {
                s += "  {";
                for (ci, c) in cols.iter().enumerate() {
                    if ci > 0 { s += ", "; }
                    let v = r.get(ci).map(|x| x.as_str()).unwrap_or("");
                    let val = if !v.is_empty() && v.parse::<f64>().map(|f| f.is_finite()).unwrap_or(false) && !v.starts_with('+') && !(v.len() > 1 && v.starts_with('0') && !v.starts_with("0.")) && !v.ends_with('.') && !v.starts_with('.') {
                        v.to_string()
                    } else {
                        json_str(v)
                    };
                    s += &format!("{}: {}", json_str(c), val);
                }
                s += "}";
                if ri + 1 < rows.len() { s += ","; }
                s += "\n";
            }
            s += "]\n";
            std::fs::write(&path, s).map_err(|e| e.to_string())
        } else if path.extension().map(|e| e.eq_ignore_ascii_case("csv")).unwrap_or(false) {
            let mut s = String::from("\u{feff}");
            s += &cols.iter().map(|c| csv_escape(c)).collect::<Vec<_>>().join(",");
            for r in &rows {
                s += "\r\n";
                s += &r.iter().map(|c| csv_escape(c)).collect::<Vec<_>>().join(",");
            }
            std::fs::write(&path, s).map_err(|e| e.to_string())
        } else {
            write_xlsx(&path, &name, &cols, &rows)
        };
        self.status = match res {
            Ok(()) => format!("Exported {} row(s) to {}", rows.len(), path.display()),
            Err(e) => format!("Export failed: {e}"),
        };
    }

    /// Paste rows copied from Excel into the open table (edit mode).
    pub(crate) fn paste_rows(&mut self) {
        if self.browse_table.is_none() { return; }
        let text = match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
            Ok(t) => t,
            Err(_) => {
                self.status = "Nothing to paste: copy cells in Excel first.".into();
                return;
            }
        };
        let grid = parse_tsv(&text);
        self.import_grid(grid);
    }

    /// Import a CSV or Excel file into the open table (edit mode).
    pub(crate) fn import_file(&mut self) {
        if self.browse_table.is_none() || !self.edit_mode {
            self.status = "Open a table for editing first (right-click it in the list > Edit), then import.".into();
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .add_filter("CSV or Excel", &["csv", "txt", "tsv", "xlsx", "xls", "xlsm", "ods"])
            .pick_file()
        else {
            return;
        };
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let grid: Result<Vec<Vec<String>>, String> = if matches!(ext.as_str(), "xlsx" | "xls" | "xlsm" | "ods") {
            read_excel(&path)
        } else {
            std::fs::read(&path).map_err(|e| e.to_string()).map(|b| parse_csv(&String::from_utf8_lossy(&b)))
        };
        match grid {
            Ok(g) => self.import_grid(g),
            Err(e) => self.status = format!("Import failed: {e}"),
        }
    }

    pub(crate) fn import_grid(&mut self, mut grid: Vec<Vec<String>>) {
        let Some(t) = self.browse_table.clone() else { return };
        if grid.is_empty() {
            self.status = "Nothing to import: the data is empty.".into();
            return;
        }
        let skip = if self.session.as_ref().map(|s| s.is_sqlite()).unwrap_or(false) { 1 } else { 0 };
        let tcols: Vec<String> = self.result.cols[skip..].to_vec();
        // first line is a header row when its names match the table's columns
        let lower: Vec<String> = tcols.iter().map(|c| c.to_lowercase()).collect();
        let head: Vec<Option<usize>> = grid[0].iter().map(|h| lower.iter().position(|c| *c == h.trim().to_lowercase())).collect();
        let has_header = head.iter().filter(|h| h.is_some()).count() * 2 >= head.len().max(1);
        let map: Vec<Option<usize>> = if has_header {
            grid.remove(0);
            head
        } else {
            (0..grid.iter().map(|r| r.len()).max().unwrap_or(0)).map(|i| if i < tcols.len() { Some(i) } else { None }).collect()
        };
        let kinds: Vec<u8> = (0..tcols.len()).map(|i| self.result.kinds.get(i + skip).copied().unwrap_or(0)).collect();
        let (mut ok, mut failed) = (0, 0);
        let mut last_err = String::new();
        if let Some(s) = &mut self.session {
            for r in &grid {
                let mut vals = vec![String::new(); tcols.len()];
                for (i, v) in r.iter().enumerate() {
                    if let Some(Some(ci)) = map.get(i) {
                        vals[*ci] = v.trim_end_matches('\r').to_string();
                    }
                }
                if vals.iter().all(|v| v.is_empty()) {
                    continue;
                }
                match s.insert_values(&t, &tcols, &kinds, &vals) {
                    Ok(()) => ok += 1,
                    Err(e) => {
                        failed += 1;
                        last_err = e;
                    }
                }
            }
        }
        self.browse(&t);
        self.status = if failed == 0 {
            format!("Imported {ok} row(s) into {t}.")
        } else {
            format!("Imported {ok} row(s), {failed} failed: {last_err}")
        };
    }

    /// Write one cell of the open table back to the database and into the grid.
    pub(crate) fn set_cell(&mut self, r: usize, c: usize, v: String) -> Result<(), String> {
        let t = self.browse_table.clone().ok_or("No table is open.")?;
        let col = self.result.cols[c].clone();
        let row = self.result.rows[r].clone();
        let cols = self.result.cols.clone();
        let kinds = self.result.kinds.clone();
        let identity = match &self.session {
            Some(s) if s.is_sqlite() => Some(s.rowid_after_edit(&t, &col, &row[0], &v)?),
            _ => None,
        };
        if self.pending_mode {
            self.pending.push(PendingEdit { table: t, r, c, cols, kinds, before_row: row.clone(), old: row[c].clone(), new: v.clone() });
            self.result.rows[r][c] = v;
            if let Some(identity) = identity { self.result.rows[r][0] = identity; }
            return Ok(());
        }
        let s = self.session.as_mut().ok_or("Not connected.")?;
        let previously_failed = s.save_error.is_some();
        let saved = if s.is_sqlite() {
            s.update_cell(&t, &col, &row[0], &v)
        } else {
            s.odbc_update(&t, &cols, &kinds, &row, c, &v)
        };
        if let Err(error) = &saved {
            if previously_failed || s.save_error.is_none() { return Err(error.clone()); }
        }
        let group = match self.cur_group {
            Some(g) => g,
            None => {
                self.undo_seq += 1;
                self.undo_seq
            }
        };
        self.undo.push(UndoEntry { group, table: t, col: c, cols, kinds, before_row: row.clone(), old: row[c].clone(), new: v.clone() });
        if self.undo.len() > 500 {
            self.undo.remove(0);
        }
        self.result.rows[r][c] = v;
        if let Some(identity) = identity { self.result.rows[r][0] = identity; }
        saved.map_err(|e| format!("Edit applied in memory but NOT saved. Retry saving before further edits: {e}"))
    }

    /// Take back the last cell edit (or the last group of edits, e.g. one "Replace all").
    pub(crate) fn undo_edit(&mut self) {
        if let Some(e) = self.pending.pop() {
            if self.browse_table.as_deref() == Some(e.table.as_str()) && e.r < self.result.rows.len() {
                self.result.rows[e.r][e.c] = e.old.clone();
                if self.session.as_ref().is_some_and(Session::is_sqlite) { self.result.rows[e.r][0] = e.before_row[0].clone(); }
            }
            self.status = format!("Removed the last pending change ({} left).", self.pending.len());
            return;
        }
        let Some(last) = self.undo.last() else {
            self.status = "Nothing to undo.".into();
            return;
        };
        let g = last.group;
        let mut n = 0;
        let mut table = String::new();
        while self.undo.last().map(|e| e.group == g).unwrap_or(false) {
            let e = self.undo.last().unwrap().clone();
            let Some(s) = self.session.as_mut() else { break };
            let previously_failed = s.save_error.is_some();
            let res = if s.is_sqlite() {
                s.rowid_after_edit(&e.table, &e.cols[e.col], &e.before_row[0], &e.new)
                    .and_then(|identity| s.update_cell(&e.table, &e.cols[e.col], &identity, &e.old))
            } else {
                let mut after = e.before_row.clone();
                after[e.col] = e.new.clone();
                s.odbc_update(&e.table, &e.cols, &e.kinds, &after, e.col, &e.old)
            };
            match res {
                Ok(()) => { self.undo.pop(); n += 1; }
                Err(err) => {
                    if !previously_failed && s.save_error.is_some() {
                        self.undo.pop();
                        self.status = format!("Undo applied in memory but NOT saved. Retry saving before further edits: {err}");
                    } else { self.status = format!("Undo failed; the undo entry was kept: {err}"); }
                    return;
                }
            }
            table = e.table;
        }
        if self.browse_table.as_deref() == Some(table.as_str()) {
            let edit = self.edit_mode;
            self.browse(&table);
            self.edit_mode = edit;
        }
        self.status = format!("Undid {n} cell edit(s).");
    }

    pub(crate) fn count_matches(&self) -> usize {
        if self.find_text.is_empty() { return 0; }
        let first = if self.session.as_ref().map(|s| s.is_sqlite()).unwrap_or(false) { 1 } else { 0 };
        let f = if self.find_case { self.find_text.clone() } else { self.find_text.to_lowercase() };
        self.result.rows.iter().flat_map(|r| r.iter().skip(first)).filter(|v| *v != "NULL" && (if self.find_case { v.contains(&f) } else { v.to_lowercase().contains(&f) })).count()
    }

    pub(crate) fn replace_all(&mut self) {
        if !(self.edit_mode && self.browse_table.is_some()) {
            self.status = "Open the table for editing first (right-click it > Edit) to replace.".into();
            return;
        }
        if self.find_text.is_empty() { return; }
        let first = if self.session.as_ref().map(|s| s.is_sqlite()).unwrap_or(false) { 1 } else { 0 };
        let (mut done, mut failed) = (0, 0);
        let mut last = String::new();
        self.undo_seq += 1;
        self.cur_group = Some(self.undo_seq);
        for r in 0..self.result.rows.len() {
            for c in first..self.result.cols.len() {
                let cur = self.result.rows[r][c].clone();
                if cur == "NULL" { continue; }
                let new = if self.find_case {
                    if !cur.contains(&self.find_text) { continue; }
                    cur.replace(&self.find_text, &self.repl_text)
                } else {
                    let (lc, lf) = (cur.to_lowercase(), self.find_text.to_lowercase());
                    if lc.len() != cur.len() || !lc.contains(&lf) { continue; }
                    let mut out = String::new();
                    let mut i = 0;
                    while let Some(p) = lc[i..].find(&lf) {
                        out.push_str(&cur[i..i + p]);
                        out.push_str(&self.repl_text);
                        i += p + lf.len();
                    }
                    out.push_str(&cur[i..]);
                    out
                };
                match self.set_cell(r, c, new) {
                    Ok(()) => done += 1,
                    Err(e) => { failed += 1; last = e; }
                }
            }
        }
        self.cur_group = None;
        self.status = if failed == 0 { format!("Replaced in {done} cell(s). Undo with Ctrl+Z.") } else { format!("Replaced in {done} cell(s), {failed} failed: {last}") };
    }

    pub(crate) fn grid(&mut self, ui: &mut egui::Ui) {        use egui_extras::{Column, TableBuilder};
        let editable = self.browse_table.is_some() && self.edit_mode;
        let has_rowid = self.session.as_ref().map(|s| s.is_sqlite()).unwrap_or(true);
        let first_col = if has_rowid { 1 } else { 0 };
        let ncols = self.result.cols.len();
        if ncols == 0 {
            ui.label("Results appear here.");
            return;
        }
        let mut commit: Option<(usize, usize, String)> = None;
        let mut delete_row: Option<usize> = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.spacing_mut().interact_size.y = 19.0;
        ui.spacing_mut().button_padding = egui::vec2(4.0, 0.0);
        if self.view_sig != self.result.cols || self.col_filters.len() != ncols {
            if !self.view_sig.is_empty() { self.focus_row = None; self.hidden_cols.clear(); }
            self.view_sig = self.result.cols.clone();
            self.col_filters = vec![String::new(); ncols];
            self.sort = None;
        }
        let server = self.table_mode();
        let needle = if server { String::new() } else { self.search.to_lowercase() };
        let cf: Vec<String> = if server { vec![String::new(); ncols] } else { self.col_filters.iter().map(|f| f.to_lowercase()).collect() };
        let mut visible: Vec<usize> = (0..self.result.rows.len())
            .filter(|&i| {
                let r = &self.result.rows[i];
                (needle.is_empty() || r.iter().any(|v| v.to_lowercase().contains(&needle)))
                    && cf.iter().enumerate().all(|(c, f)| f.is_empty() || r[c].to_lowercase().contains(f))
            })
            .collect();
        if let Some((sc, asc)) = self.sort.filter(|_| !server) {
            let rows_ref = &self.result.rows;
            visible.sort_by(|&a, &b| {
                let (x, y) = (&rows_ref[a][sc], &rows_ref[b][sc]);
                let ord = match (x == "NULL", y == "NULL") {
                    (true, true) => std::cmp::Ordering::Equal,
                    (true, false) => return std::cmp::Ordering::Greater,
                    (false, true) => return std::cmp::Ordering::Less,
                    _ => match (x.trim().parse::<f64>(), y.trim().parse::<f64>()) {
                        (Ok(p), Ok(q)) => p.partial_cmp(&q).unwrap_or(std::cmp::Ordering::Equal),
                        _ => x.to_lowercase().cmp(&y.to_lowercase()),
                    },
                };
                if asc { ord } else { ord.reverse() }
            });
        }
        let vis_cols: Vec<usize> = (0..ncols).filter(|&c| !self.hidden_cols.contains(&self.result.cols[c])).collect();
        let numeric: Vec<bool> = (0..ncols)
            .map(|c| {
                if self.result.kinds.get(c) == Some(&1) { return true; }
                let name = &self.result.cols[c];
                let ty = self.browse_table.as_ref().and_then(|t| self.col_cache.get(t)).and_then(|cc| cc.iter().find(|(n, _)| n.eq_ignore_ascii_case(name))).map(|(_, d)| d.to_uppercase()).unwrap_or_default();
                ["INT", "REAL", "FLOA", "DOUB", "DEC", "NUM", "MONEY"].iter().any(|k| ty.contains(k))
            })
            .collect();
        let pend: std::collections::HashSet<(usize, usize)> = self.pending.iter().filter(|e| Some(&e.table) == self.browse_table.as_ref()).map(|e| (e.r, e.c)).collect();
        let mut hide_col: Option<String> = None;
        let mut prof_req: Option<usize> = None;
        let mut show_all_cols = false;
        let row_h = self.row_h;
        // active filters as removable chips
        let mut clear_filter: Option<usize> = None;
        let mut clear_search = false;
        if self.col_filters.iter().any(|f| !f.is_empty()) || !self.search.is_empty() || !self.hidden_cols.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.weak("Active:");
                if !self.search.is_empty() && ui.small_button(format!("search: {}  \u{00D7}", self.search)).clicked() { clear_search = true; }
                for (i, f) in self.col_filters.iter().enumerate() {
                    if !f.is_empty() && ui.small_button(format!("{}: {}  \u{00D7}", self.result.cols[i], f)).clicked() { clear_filter = Some(i); }
                }
                if !self.hidden_cols.is_empty() && ui.small_button(format!("{} hidden column(s)  \u{00D7}", self.hidden_cols.len())).on_hover_text("Show all columns").clicked() { show_all_cols = true; }
            });
            ui.add_space(2.0);
        }
        let find_on = self.show_find && !self.find_text.is_empty();
        let find_s = if self.find_case { self.find_text.clone() } else { self.find_text.to_lowercase() };
        let find_case = self.find_case;
        let mut new_sort: Option<Option<(usize, bool)>> = None;
        let mut srv_click: Option<(String, bool)> = None;
        let mut new_focus: Option<usize> = None;
        let mut open_detail = false;
        let cur_sort = self.sort;
        let rows = visible.len();
        self.shown_rows = rows;
        self.visible_rows = visible.clone();
        // Up / Down / PgUp / PgDn move through the rows when no text box has the keyboard
        let mut scroll_pos: Option<usize> = self.scroll_to.take();
        if self.edit.is_none() && !visible.is_empty() && ui.memory(|m| m.focused().is_none()) {
            let page = (((ui.available_height() - 60.0) / self.row_h.max(1.0)) as i32).max(1);
            let step = ui.input_mut(|i| {
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) { 1 } else if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) { -1 }
                else if i.consume_key(egui::Modifiers::NONE, egui::Key::PageDown) { page } else if i.consume_key(egui::Modifiers::NONE, egui::Key::PageUp) { -page } else { 0 }
            });
            if step != 0 {
                let cur = self.focus_row.and_then(|r| visible.iter().position(|v| *v == r));
                let pos = match cur { Some(p) => (p as i32 + step).clamp(0, visible.len() as i32 - 1) as usize, None => 0 };
                self.focus_row = Some(visible[pos]);
                scroll_pos = Some(pos);
            }
        }
        egui::ScrollArea::horizontal().show(ui, |ui| {
            let tb = TableBuilder::new(ui)
                .striped(true)
                .resizable(true)
                .column(Column::exact(24.0))
                .columns(Column::initial(120.0).at_least(40.0), vis_cols.len())
                .column(Column::exact(28.0));
            let tb = match scroll_pos { Some(p) => tb.scroll_to_row(p, None), None => tb };
            tb
                .header(48.0, |mut h| {
                    h.col(|ui| {
                        let all = !visible.is_empty() && visible.iter().all(|i| self.selected.contains(i));
                        let mut a = all;
                        if ui.checkbox(&mut a, "").on_hover_text("Select / clear all shown rows").changed() {
                            for i in &visible {
                                if a { self.selected.insert(*i); } else { self.selected.remove(i); }
                            }
                        }
                    });
                    for &ci in &vis_cols {
                        let c = &self.result.cols[ci];
                        let ty = self.browse_table.as_ref().and_then(|t| self.col_cache.get(t)).and_then(|cc| cc.iter().find(|(n, _)| n.eq_ignore_ascii_case(c))).map(|(_, d)| d.replace(" PRIMARY KEY", " PK").replace(" NOT NULL", "")).unwrap_or_default();
                        h.col(|ui| {
                            let dark = ui.visuals().dark_mode;
                            let hc = if dark { egui::Color32::from_rgb(20, 40, 70) } else { egui::Color32::from_rgb(24, 50, 86) };
                            ui.painter().rect_filled(ui.max_rect().expand2(egui::vec2(3.0, 0.0)), 0.0, hc);
                            ui.vertical(|ui| {
                                let arrow = match cur_sort { Some((sc, true)) if sc == ci => " \u{25B2}", Some((sc, false)) if sc == ci => " \u{25BC}", _ => "" };
                                let r = ui.horizontal(|ui| {
                                    let r = ui.add(egui::Label::new(egui::RichText::new(format!("{c}{arrow}")).strong().color(egui::Color32::WHITE)).truncate().sense(egui::Sense::click()));
                                    let _ = &ty;
                                    r
                                }).inner
                                    .on_hover_text("Click to sort the whole table. Shift+click adds a sort column (up to 3). Right-click for more.");
                                r.context_menu(|ui| {
                                    if ui.button("Sort ascending").clicked() { new_sort = Some(Some((ci, true))); ui.close_menu(); }
                                    if ui.button("Sort descending").clicked() { new_sort = Some(Some((ci, false))); ui.close_menu(); }
                                    if ui.button("Clear sort").clicked() { new_sort = Some(None); ui.close_menu(); }
                                    ui.separator();
                                    if ui.button("Profile this column...").clicked() { prof_req = Some(ci); ui.close_menu(); }
                                    if ui.button("Hide this column").clicked() { hide_col = Some(c.clone()); ui.close_menu(); }
                                    if ui.button("Show all columns").clicked() { show_all_cols = true; ui.close_menu(); }
                                });
                                if r.clicked() && server {
                                    srv_click = Some((c.clone(), ui.input(|i| i.modifiers.shift)));
                                } else if r.clicked() {
                                    new_sort = Some(match cur_sort {
                                        Some((sc, true)) if sc == ci => Some((ci, false)),
                                        Some((sc, false)) if sc == ci => None,
                                        _ => Some((ci, true)),
                                    });
                                }
                                ui.scope(|ui| {
                                    ui.visuals_mut().extreme_bg_color = egui::Color32::from_rgb(40, 68, 108);
                                    ui.visuals_mut().override_text_color = Some(egui::Color32::WHITE);
                                    ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(70, 100, 145));
                                    let fr = ui.add(egui::TextEdit::singleline(&mut self.col_filters[ci]).hint_text(egui::RichText::new("filter").color(egui::Color32::from_rgb(140, 165, 200))).desired_width(f32::INFINITY)).on_hover_text("Text, =value, >value, <value, >=, <=, <>value, is empty, not empty, a*b. Press Enter to filter the whole table.");
                                    if fr.lost_focus() { self.extra.apply_req = true; }
                                });
                            });
                        });
                    }
                    h.col(|_| {});
                })
                .body(|body| {
                    body.rows(row_h, rows, |mut row| {
                        let r = visible[row.index()];
                        row.set_selected(self.selected.contains(&r) || self.focus_row == Some(r));
                        row.col(|ui| {
                            let mut s = self.selected.contains(&r);
                            if ui.checkbox(&mut s, "").changed() {
                                if s { self.selected.insert(r); } else { self.selected.remove(&r); }
                            }
                        });
                        for &c in &vis_cols {
                            row.col(|ui| {
                                let editing = matches!(&self.edit, Some((er, ec, _)) if *er == r && *ec == c);
                                if editing {
                                    let buf = &mut self.edit.as_mut().unwrap().2;
                                    let resp = ui.add(egui::TextEdit::singleline(buf).desired_width(f32::INFINITY));
                                    resp.request_focus();
                                    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                        commit = Some((r, c, buf.clone()));
                                    } else if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                                        self.edit = None;
                                    }
                                } else {
                                    let t = &self.result.rows[r][c];
                                    let hit = find_on && (if find_case { t.contains(&find_s) } else { t.to_lowercase().contains(&find_s) });
                                    let shown: String = if t == "NULL" { "\u{2014}".to_string() } else if numeric[c] { group_digits(t) } else { t.clone() };
                                    let mut txt = if hit {
                                        egui::RichText::new(&shown).background_color(egui::Color32::from_rgb(255, 214, 90)).color(egui::Color32::BLACK)
                                    } else if t == "NULL" {
                                        egui::RichText::new(&shown).weak()
                                    } else {
                                        egui::RichText::new(&shown)
                                    };
                                    if pend.contains(&(r, c)) {
                                        txt = txt.background_color(egui::Color32::from_rgb(255, 224, 160)).color(egui::Color32::BLACK);
                                    }
                                    let is_num = numeric[c] && t != "NULL";
                                    if is_num && !hit {
                                        if let Ok(v) = t.trim().parse::<f64>() {
                                            if v < 0.0 { txt = txt.color(egui::Color32::from_rgb(200, 50, 50)); } else if v == 0.0 { txt = txt.weak(); }
                                        }
                                    }
                                    let resp = if is_num {
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| ui.add(egui::Label::new(txt).truncate().sense(egui::Sense::click()))).inner
                                    } else {
                                        ui.add(egui::Label::new(txt).truncate().sense(egui::Sense::click()))
                                    };
                                    if resp.clicked() { new_focus = Some(r); }
                                    if !editable && resp.double_clicked() { open_detail = true; }
                                    if editable && c >= first_col && resp.double_clicked() {
                                        self.edit = Some((r, c, if t == "NULL" { String::new() } else { t.clone() }));
                                    }
                                }
                            });
                        }
                        row.col(|ui| {
                            if editable && ui.small_button("x").on_hover_text("Delete row").clicked() {
                                delete_row = Some(r);
                            }
                        });
                    });
                });
        });
        if let Some(ns) = new_sort {
            if server {
                match ns {
                    Some((ci, asc)) => { let n = self.result.cols[ci].clone(); self.set_sort(&n, Some(asc)); }
                    None => self.set_sort("", None),
                }
            } else { self.sort = ns; }
        }
        if let Some((n, shift)) = srv_click { self.click_sort(&n, shift); }
        if let Some(h) = hide_col { self.hidden_cols.insert(h); }
        if let Some(pc) = prof_req { self.prof_col = pc; self.show_profile = true; }
        if show_all_cols { self.hidden_cols.clear(); }
        if let Some(i) = clear_filter { self.col_filters[i].clear(); self.extra.apply_req = true; }
        if clear_search { self.search.clear(); self.extra.apply_req = true; }
        if new_focus.is_some() {
            self.focus_row = new_focus;
        }
        if open_detail {
            self.show_detail = true;
        }
        if let Some((r, c, v)) = commit {
            match self.set_cell(r, c, v) {
                Ok(()) => self.status = "Cell updated.".into(),
                Err(e) => self.status = format!("Error: {e}"),
            }
            self.edit = None;
        }
        if delete_row.is_some() && !self.pending.is_empty() {
            self.status = "Apply or discard the pending changes first.".into();
            delete_row = None;
        }
        if let (Some(r), Some(t)) = (delete_row, self.browse_table.clone()) {
            let row = self.result.rows[r].clone();
            let cols = self.result.cols.clone();
            let kinds = self.result.kinds.clone();
            if let Some(s) = &mut self.session {
                let res = if s.is_sqlite() {
                    s.delete_sqlite_row(&t, &row[0])
                } else {
                    s.odbc_delete(&t, &cols, &kinds, &row)
                };
                self.status = match res {
                    Ok(_) => "Row deleted.".into(),
                    Err(e) => format!("Error: {e}"),
                };
            }
            self.browse(&t);
        }
    }
    /// Rows to act on: the ticked rows, otherwise the clicked row.
    pub(crate) fn target_rows(&self) -> Vec<usize> {
        let mut rows: Vec<usize> = self.selected.iter().copied().filter(|r| *r < self.result.rows.len()).collect();
        if rows.is_empty() {
            if let Some(f) = self.focus_row.filter(|r| *r < self.result.rows.len()) {
                rows.push(f);
            }
        }
        rows
    }

    pub(crate) fn duplicate_rows(&mut self) {
        let Some(t) = self.browse_table.clone() else { return };
        if !self.edit_mode {
            self.status = "Open the table for editing first (right-click it > Edit).".into();
            return;
        }
        if !self.pending.is_empty() {
            self.status = "Apply or discard the pending changes first.".into();
            return;
        }
        let rows = self.target_rows();
        if rows.is_empty() {
            self.status = "Tick the rows to copy (or click a row) first.".into();
            return;
        }
        let first = if self.session.as_ref().map(|s| s.is_sqlite()).unwrap_or(false) { 1 } else { 0 };
        let cols: Vec<String> = self.result.cols[first..].to_vec();
        let kinds: Vec<u8> = (first..self.result.cols.len()).map(|i| self.result.kinds.get(i).copied().unwrap_or(0)).collect();
        let pk: Vec<bool> = cols
            .iter()
            .map(|c| self.col_cache.get(&t).and_then(|cc| cc.iter().find(|(n, _)| n.eq_ignore_ascii_case(c))).map(|(_, d)| d.contains("PRIMARY KEY")).unwrap_or(false))
            .collect();
        let (mut ok, mut failed) = (0, 0);
        let mut last = String::new();
        for r in rows {
            let vals: Vec<String> = (0..cols.len())
                .map(|i| {
                    let v = &self.result.rows[r][first + i];
                    if pk[i] || v == "NULL" { String::new() } else { v.clone() }
                })
                .collect();
            let Some(s) = self.session.as_mut() else { return };
            match s.insert_values(&t, &cols, &kinds, &vals) {
                Ok(()) => ok += 1,
                Err(e) => { failed += 1; last = e; }
            }
        }
        self.browse(&t);
        self.status = if failed == 0 { format!("Copied {ok} row(s). Key columns get new values automatically.") } else { format!("Copied {ok} row(s), {failed} failed: {last}") };
    }

    pub(crate) fn bulk_apply(&mut self) {
        let first = if self.session.as_ref().map(|s| s.is_sqlite()).unwrap_or(false) { 1 } else { 0 };
        let c = self.bulk_col.max(first).min(self.result.cols.len().saturating_sub(1));
        let rows: Vec<usize> = if self.bulk_all { self.visible_rows.clone() } else { self.target_rows() };
        if rows.is_empty() {
            self.status = "Tick the rows first (or choose all shown rows).".into();
            return;
        }
        let value = if self.bulk_null { "NULL".to_string() } else { self.bulk_val.clone() };
        self.undo_seq += 1;
        self.cur_group = Some(self.undo_seq);
        let (mut ok, mut failed) = (0, 0);
        let mut last = String::new();
        for r in rows {
            if self.result.rows[r][c] == value { continue; }
            match self.set_cell(r, c, value.clone()) {
                Ok(()) => ok += 1,
                Err(e) => { failed += 1; last = e; }
            }
        }
        self.cur_group = None;
        self.status = if failed == 0 { format!("Set {} in {ok} row(s). Undo with Ctrl+Z.", self.result.cols[c]) } else { format!("Set {ok} row(s), {failed} failed: {last}") };
    }

    pub(crate) fn bulk_window(&mut self, ctx: &egui::Context) {
        if !self.show_bulk {
            return;
        }
        let mut open = true;
        let mut go = false;
        let first = if self.session.as_ref().map(|s| s.is_sqlite()).unwrap_or(false) { 1 } else { 0 };
        let cols = self.result.cols.clone();
        let n_sel = self.target_rows().len();
        let n_all = self.visible_rows.len();
        egui::Window::new("Set a column for many rows").open(&mut open).default_width(420.0).show(ctx, |ui| {
            if !(self.edit_mode && self.browse_table.is_some()) {
                ui.label("Open a table for editing first (right-click it in the list > Edit).");
                return;
            }
            ui.weak("Applies to the selected rows on this page (not the whole table).");
            if self.bulk_col < first || self.bulk_col >= cols.len() {
                self.bulk_col = first;
            }
            ui.horizontal(|ui| {
                ui.label("Column:");
                egui::ComboBox::from_id_salt("bulk_col").selected_text(cols.get(self.bulk_col).cloned().unwrap_or_default()).show_ui(ui, |ui| {
                    for (i, c) in cols.iter().enumerate().skip(first) {
                        ui.selectable_value(&mut self.bulk_col, i, c);
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.label("New value:");
                ui.add_enabled(!self.bulk_null, egui::TextEdit::singleline(&mut self.bulk_val).desired_width(220.0));
                ui.checkbox(&mut self.bulk_null, "empty (NULL)");
            });
            ui.radio_value(&mut self.bulk_all, false, format!("Ticked rows ({n_sel}; or the clicked row)"));
            ui.radio_value(&mut self.bulk_all, true, format!("All rows shown ({n_all})"));
            if ui.button("Apply").clicked() {
                go = true;
            }
            ui.weak("One Ctrl+Z takes the whole change back.");
        });
        if go {
            self.bulk_apply();
        }
        self.show_bulk = open;
    }
    pub(crate) fn apply_pending(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let mut list = std::mem::take(&mut self.pending).into_iter();
        self.undo_seq += 1;
        let group = self.undo_seq;
        let (mut ok, mut failed) = (0, 0);
        let mut last = String::new();
        while let Some(e) = list.next() {
            let Some(s) = self.session.as_mut() else {
                self.pending.push(e);
                self.pending.extend(list);
                last = "Not connected; remaining edits kept.".into();
                failed = self.pending.len();
                break;
            };
            let previously_failed = s.save_error.is_some();
            let res = if s.is_sqlite() {
                s.update_cell(&e.table, &e.cols[e.c], &e.before_row[0], &e.new)
            } else {
                s.odbc_update(&e.table, &e.cols, &e.kinds, &e.before_row, e.c, &e.new)
            };
            match res {
                Ok(()) => {
                    ok += 1;
                    self.undo.push(UndoEntry { group, table: e.table, col: e.c, cols: e.cols, kinds: e.kinds, before_row: e.before_row, old: e.old, new: e.new });
                }
                Err(er) => {
                    if !previously_failed && s.save_error.is_some() {
                        ok += 1;
                        self.undo.push(UndoEntry { group, table: e.table, col: e.c, cols: e.cols, kinds: e.kinds, before_row: e.before_row, old: e.old, new: e.new });
                        last = format!("The last edit is applied in memory but NOT saved: {er}. Retry saving first; this edit will not be replayed");
                    } else {
                        last = er;
                        self.pending.push(e);
                    }
                    self.pending.extend(list);
                    failed = self.pending.len();
                    break;
                }
            }
        }
        if self.pending.is_empty() && self.session.as_ref().is_some_and(|s| s.save_error.is_none()) { if let Some(t) = self.browse_table.clone() {
            let edit = self.edit_mode;
            self.browse(&t);
            self.edit_mode = edit;
        }
        }
        self.status = if last.is_empty() { format!("Saved {ok} change(s). Ctrl+Z takes them back.") } else { format!("Applied {ok} change(s); {failed} unsaved edits kept for retry. Stopped at: {last}") };
    }

    pub(crate) fn discard_pending(&mut self) {
        let n = self.pending.len();
        self.pending.clear();
        if let Some(t) = self.browse_table.clone() {
            let edit = self.edit_mode;
            self.browse(&t);
            self.edit_mode = edit;
        }
        self.status = format!("Discarded {n} pending change(s).");
    }

    pub(crate) fn pending_window(&mut self, ctx: &egui::Context) {
        if !self.show_pending {
            return;
        }
        let mut open = true;
        let mut apply = false;
        let mut discard = false;
        let mut remove: Option<usize> = None;
        egui::Window::new("Pending changes").open(&mut open).default_width(560.0).show(ctx, |ui| {
            if self.pending.is_empty() {
                ui.label("Nothing is waiting. Turn on \"Review before saving\", then edit cells.");
                return;
            }
            ui.weak("These changes are not saved yet. Edited cells are shown in orange in the grid.");
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                egui::Grid::new("pend_grid").striped(true).show(ui, |ui| {
                    ui.strong("Table"); ui.strong("Row"); ui.strong("Column"); ui.strong("Old value"); ui.strong("New value"); ui.label(""); ui.end_row();
                    for (i, e) in self.pending.iter().enumerate() {
                        ui.label(&e.table);
                        ui.label((e.r + 1).to_string());
                        ui.label(&e.cols[e.c]);
                        ui.label(egui::RichText::new(&e.old).weak());
                        ui.label(egui::RichText::new(&e.new).strong());
                        if ui.add_enabled(i + 1 == self.pending.len(), egui::Button::new("Remove").small()).on_hover_text("Remove the last edit first, so later edits keep their correct row identity").clicked() { remove = Some(i); }
                        ui.end_row();
                    }
                });
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button(format!("Apply all ({})", self.pending.len())).clicked() { apply = true; }
                if ui.button("Discard all").clicked() { discard = true; }
            });
        });
        if let Some(i) = remove {
            let e = self.pending.remove(i);
            if self.browse_table.as_deref() == Some(e.table.as_str()) && e.r < self.result.rows.len() {
                self.result.rows[e.r][e.c] = e.old.clone();
                if self.session.as_ref().is_some_and(Session::is_sqlite) { self.result.rows[e.r][0] = e.before_row[0].clone(); }
            }
        }
        if apply { self.apply_pending(); }
        if discard { self.discard_pending(); }
        self.show_pending = open;
    }
    pub(crate) fn compute_profile(&self, c: usize) -> Option<Profile> {
        if c >= self.result.cols.len() {
            return None;
        }
        let vals: Vec<&String> = self.result.rows.iter().map(|r| &r[c]).collect();
        let total = vals.len();
        let nulls = vals.iter().filter(|v| v.as_str() == "NULL").count();
        let present: Vec<&String> = vals.iter().copied().filter(|v| v.as_str() != "NULL").collect();
        let blanks = present.iter().filter(|v| v.trim().is_empty()).count();
        let mut counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for v in &present {
            *counts.entry(v.as_str()).or_insert(0) += 1;
        }
        let distinct = counts.len();
        let nonblank: Vec<&String> = present.iter().copied().filter(|v| !v.trim().is_empty()).collect();
        let nums: Vec<f64> = nonblank.iter().filter_map(|v| v.trim().parse::<f64>().ok()).collect();
        let numeric = !nonblank.is_empty() && nums.len() == nonblank.len();
        let (min, max, avg) = if numeric {
            let mn = nonblank.iter().min_by(|a, b| a.trim().parse::<f64>().unwrap().partial_cmp(&b.trim().parse::<f64>().unwrap()).unwrap_or(std::cmp::Ordering::Equal));
            let mx = nonblank.iter().max_by(|a, b| a.trim().parse::<f64>().unwrap().partial_cmp(&b.trim().parse::<f64>().unwrap()).unwrap_or(std::cmp::Ordering::Equal));
            (mn.map(|s| s.to_string()).unwrap_or_default(), mx.map(|s| s.to_string()).unwrap_or_default(), Some(nums.iter().sum::<f64>() / nums.len() as f64))
        } else {
            (
                nonblank.iter().min_by_key(|v| v.to_lowercase()).map(|s| s.to_string()).unwrap_or_default(),
                nonblank.iter().max_by_key(|v| v.to_lowercase()).map(|s| s.to_string()).unwrap_or_default(),
                None,
            )
        };
        let min_len = nonblank.iter().map(|v| v.chars().count()).min().unwrap_or(0);
        let max_len = nonblank.iter().map(|v| v.chars().count()).max().unwrap_or(0);
        let mut top: Vec<(String, usize)> = counts.into_iter().map(|(k, n)| (k.to_string(), n)).collect();
        top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        top.truncate(10);
        Some(Profile { col: self.result.cols[c].clone(), total, nulls, blanks, distinct, numeric, min, max, avg, min_len, max_len, top, scope: "loaded page".into() })
    }

    pub(crate) fn profile_window(&mut self, ctx: &egui::Context) {
        if !self.show_profile {
            return;
        }
        if self.table_mode() {
            let key = format!("W|{}|{}|{:?}|{}", self.bv.table, self.prof_col, self.bv.filters, self.bv.search);
            if key != self.profile_key {
                self.profile_key = key;
                if let Some(r) = &self.extra.prof { r.job.cancel.store(true, std::sync::atomic::Ordering::Relaxed); }
                self.extra.prof = None;
                self.profile = None;
                self.start_profile(ctx, self.prof_col);
            }
        } else {
            let key = format!("{}|{}|{}|{:?}", self.browse_table.clone().unwrap_or_default(), self.prof_col, self.result.rows.len(), self.result.cols);
            if key != self.profile_key {
                self.profile = self.compute_profile(self.prof_col);
                self.profile_key = key;
            }
        }
        let mut open = true;
        let cols = self.result.cols.clone();
        egui::Window::new("Column profile").open(&mut open).default_width(480.0).show(ctx, |ui| {
            if cols.is_empty() {
                ui.label("Open a table first.");
                return;
            }
            ui.horizontal(|ui| {
                ui.label("Column:");
                egui::ComboBox::from_id_salt("prof_col").selected_text(cols.get(self.prof_col).cloned().unwrap_or_default()).show_ui(ui, |ui| {
                    for (i, c) in cols.iter().enumerate() {
                        ui.selectable_value(&mut self.prof_col, i, c);
                    }
                });
            });
            let Some(p) = &self.profile else {
                if self.extra.prof.is_some() {
                    ui.horizontal(|ui| { ui.spinner(); ui.label("Calculating over the whole table..."); });
                    if ui.button("Cancel").clicked() { if let Some(r) = &self.extra.prof { r.job.cancel.store(true, std::sync::atomic::Ordering::Relaxed); } }
                }
                return;
            };
            ui.weak(format!("Based on: {} ({} rows)", p.scope, p.total));
            ui.add_space(4.0);
            let pct = |n: usize| if p.total == 0 { 0.0 } else { n as f32 * 100.0 / p.total as f32 };
            egui::Grid::new("prof_grid").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                ui.label("Rows"); ui.label(p.total.to_string()); ui.end_row();
                ui.label("Empty (NULL)"); ui.label(format!("{}  ({:.1}%)", p.nulls, pct(p.nulls))); ui.end_row();
                ui.label("Blank text"); ui.label(format!("{}  ({:.1}%)", p.blanks, pct(p.blanks))); ui.end_row();
                ui.label("Distinct values"); ui.label(format!("{}  ({:.1}% of rows)", p.distinct, pct(p.distinct))); ui.end_row();
                ui.label("Smallest"); ui.label(egui::RichText::new(&p.min).strong()); ui.end_row();
                ui.label("Largest"); ui.label(egui::RichText::new(&p.max).strong()); ui.end_row();
                if let Some(a) = p.avg {
                    ui.label("Average"); ui.label(format!("{a:.4}")); ui.end_row();
                } else if p.scope == "loaded page" {
                    ui.label("Text length"); ui.label(format!("{} to {} characters", p.min_len, p.max_len)); ui.end_row();
                }
                ui.label("Type guess"); ui.label(if p.numeric { "numbers" } else { "text" }); ui.end_row();
            });
            ui.separator();
            ui.strong("Most common values");
            let maxn = p.top.first().map(|t| t.1).unwrap_or(1).max(1);
            egui::Grid::new("prof_top").num_columns(3).spacing([12.0, 3.0]).show(ui, |ui| {
                for (v, n) in &p.top {
                    let shown = if v.is_empty() { "(blank)".to_string() } else if v.chars().count() > 32 { format!("{}...", v.chars().take(32).collect::<String>()) } else { v.clone() };
                    ui.label(shown);
                    ui.add(egui::ProgressBar::new(*n as f32 / maxn as f32).desired_width(150.0).fill(egui::Color32::from_rgb(70, 130, 190)));
                    ui.label(format!("{n}  ({:.1}%)", pct(*n)));
                    ui.end_row();
                }
            });
            if ui.button("Copy profile").clicked() {
                let mut t = format!("Column {}\r\nRows {}\r\nNULL {}\r\nBlank {}\r\nDistinct {}\r\nMin {}\r\nMax {}\r\n", p.col, p.total, p.nulls, p.blanks, p.distinct, p.min, p.max);
                for (v, n) in &p.top { t += &format!("{v}\t{n}\r\n"); }
                ctx.copy_text(t);
            }
        });
        self.show_profile = open;
    }
}

pub(crate) fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => o += "\\\"",
            '\\' => o += "\\\\",
            '\n' => o += "\\n",
            '\r' => o += "\\r",
            '\t' => o += "\\t",
            c if (c as u32) < 0x20 => o += &format!("\\u{:04x}", c as u32),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

pub(crate) fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let text = text.trim_start_matches('\u{feff}');
    let first = text.lines().next().unwrap_or("");
    let delim = [',', ';', '\t'].into_iter().max_by_key(|d| first.matches(*d).count()).unwrap_or(',');
    let mut rows = vec![];
    let mut row = vec![];
    let mut cell = String::new();
    let mut inq = false;
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        if inq {
            if c == '"' {
                if it.peek() == Some(&'"') { cell.push('"'); it.next(); } else { inq = false; }
            } else { cell.push(c); }
        } else if c == '"' && cell.is_empty() {
            inq = true;
        } else if c == delim {
            row.push(std::mem::take(&mut cell));
        } else if c == '\n' || c == '\r' {
            if c == '\r' && it.peek() == Some(&'\n') { it.next(); }
            row.push(std::mem::take(&mut cell));
            rows.push(std::mem::take(&mut row));
        } else { cell.push(c); }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

pub(crate) fn read_excel(path: &std::path::Path) -> Result<Vec<Vec<String>>, String> {
    use calamine::{open_workbook_auto, Reader};
    let mut wb = open_workbook_auto(path).map_err(|e| e.to_string())?;
    let name = wb.sheet_names().first().cloned().ok_or("The workbook has no sheets.")?;
    let range = wb.worksheet_range(&name).map_err(|e| e.to_string())?;
    Ok(range.rows().map(|r| r.iter().map(|c| c.to_string()).collect()).collect())
}

pub(crate) fn tsv_escape(s: &str) -> String {
    if s.contains(['\t', '\n', '\r', '"']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub(crate) fn csv_escape(s: &str) -> String {
    if s.contains([',', '\n', '\r', '"']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub(crate) fn parse_tsv(text: &str) -> Vec<Vec<String>> {
    let mut rows = vec![];
    let mut row: Vec<String> = vec![];
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    quoted = false;
                }
            } else {
                cell.push(c);
            }
        } else {
            match c {
                '"' if cell.is_empty() => quoted = true,
                '\t' => row.push(std::mem::take(&mut cell)),
                '\r' => {}
                '\n' => {
                    row.push(std::mem::take(&mut cell));
                    rows.push(std::mem::take(&mut row));
                }
                _ => cell.push(c),
            }
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

pub(crate) fn write_xlsx(path: &std::path::Path, name: &str, cols: &[String], rows: &[Vec<String>]) -> Result<(), String> {
    use rust_xlsxwriter::{Format, Workbook};
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    let sheet: String = name.chars().filter(|c| !"[]:*?/\\".contains(*c)).take(31).collect();
    if !sheet.is_empty() {
        ws.set_name(&sheet).map_err(|e| e.to_string())?;
    }
    let bold = Format::new().set_bold();
    for (c, h) in cols.iter().enumerate() {
        ws.write_string_with_format(0, c as u16, h, &bold).map_err(|e| e.to_string())?;
    }
    for (r, row) in rows.iter().enumerate() {
        for (c, v) in row.iter().enumerate() {
            let (r, c) = (r as u32 + 1, c as u16);
            let looks_num = !v.is_empty() && v.len() < 16 && !(v.len() > 1 && v.starts_with('0') && !v.starts_with("0.")) && v.parse::<f64>().is_ok();
            if looks_num {
                ws.write_number(r, c, v.parse::<f64>().unwrap()).map_err(|e| e.to_string())?;
            } else if !v.is_empty() {
                ws.write_string(r, c, v).map_err(|e| e.to_string())?;
            }
        }
    }
    ws.autofit();
    wb.save(path).map_err(|e| e.to_string())
}
