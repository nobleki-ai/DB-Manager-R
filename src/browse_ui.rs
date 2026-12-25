//! The browsing actions of the window: server-side filter / search / sort, keyset paging, row count,
//! whole-table column profile and "export every row". The query text comes from `browse.rs`.
use crate::browse::{self, Mode};
use crate::db::{self, PAGE_ROWS};
use crate::export;
use crate::jobs::{self, Job, Msg};
use crate::paging::{self, BView, PageReq};
use crate::{egui, App, Profile};
use std::sync::atomic::Ordering;

pub enum CountMsg {
    Estimate(i64),
    Exact(i64),
}

pub(crate) struct ExportRun {
    pub job: Job<u64>,
    pub target: String,
}

pub(crate) struct ProfileRun {
    pub job: Job<Profile>,
}

#[derive(Default)]
pub(crate) struct Extra {
    pub count_job: Option<(Job<CountMsg>, String)>,
    pub export: Option<ExportRun>,
    pub prof: Option<ProfileRun>,
    pub show_export: bool,
    pub exp_all: bool,
    pub exp_bom: bool,
    pub exp_sep: usize,
    pub exp_msg: String,
    pub ran_sql: String,
    pub apply_req: bool,
}

pub const SEPARATORS: [(&str, char); 4] = [("Comma ,", ','), ("Semicolon ;", ';'), ("Tab", '\t'), ("Pipe |", '|')];

impl App {
    /// True when the grid shows a table page that the database filtered and sorted itself.
    pub fn table_mode(&self) -> bool {
        self.browse_table.is_some() && self.bv.base.is_some() && self.browse_table.as_deref() == Some(self.bv.table.as_str())
    }

    pub fn live_filters(&self) -> Vec<(String, String)> {
        self.result.cols.iter().enumerate()
            .filter(|(_, c)| c.as_str() != "_rowid_")
            .filter_map(|(i, c)| self.col_filters.get(i).map(|f| (c.clone(), f.trim().to_string())))
            .filter(|(_, f)| !f.is_empty())
            .collect()
    }

    fn make_req(&self, table: &str, mode: Mode, page_no: usize, jumped: bool) -> PageReq {
        PageReq {
            table: table.to_string(),
            base: if self.bv.table == table { self.bv.base.clone() } else { None },
            filters: self.bv.filters.clone(),
            search: self.bv.search.clone(),
            sort: self.bv.sort.clone(),
            mode,
            page_no,
            jumped,
            inline_count: self.session.as_ref().map(|s| s.is_sqlite()).unwrap_or(false),
        }
    }

    /// Load one page of the open table.
    pub fn load_page(&mut self, table: &str, mode: Mode, page_no: usize, jumped: bool) {
        if !self.pending.is_empty() || self.safety.job.is_some() {
            self.status = "Apply or discard pending changes and wait for the current query first.".into();
            return;
        }
        if self.bv.table != table { self.bv = BView { table: table.to_string(), ..Default::default() }; }
        let req = self.make_req(table, mode, page_no, jumped);
        self.safety.page_req = Some(req);
        self.start_query(String::new(), Some(table.to_string()), 0);
    }

    /// Open (or reload) a table from its first page, keeping filters / sort when it is the same table.
    pub fn browse_first(&mut self, table: &str) {
        if self.bv.table != table {
            self.bv = BView { table: table.to_string(), ..Default::default() };
            self.col_filters.clear();
            self.search.clear();
        }
        self.bv.count_sig.clear();
        self.bv.count = None;
        self.load_page(table, Mode::First, 1, false);
    }

    fn keyset_ok(&self) -> bool {
        self.bv.base.as_ref().map(|b| b.keyset_possible()).unwrap_or(false)
    }

    pub fn page_next(&mut self) {
        let Some(t) = self.browse_table.clone() else { return };
        let n = self.bv.page_no.max(1);
        let mode = match (&self.bv.last_key, self.keyset_ok()) {
            (Some(k), true) => Mode::After(k.clone()),
            _ => Mode::Offset(self.safety.offset + PAGE_ROWS),
        };
        self.load_page(&t, mode, n + 1, false);
    }

    pub fn page_prev(&mut self) {
        let Some(t) = self.browse_table.clone() else { return };
        let n = self.bv.page_no.max(1);
        let mode = match (&self.bv.first_key, self.keyset_ok()) {
            (Some(k), true) => Mode::Before(k.clone()),
            _ => Mode::Offset(self.safety.offset.saturating_sub(PAGE_ROWS)),
        };
        self.load_page(&t, mode, n.saturating_sub(1).max(1), false);
    }

    /// Jump to page N with one OFFSET query; paging continues with keys from there.
    pub fn page_jump(&mut self, n: usize) {
        let Some(t) = self.browse_table.clone() else { return };
        let n = n.max(1);
        let mut max_page = usize::MAX;
        if let Some(c) = self.bv.count { max_page = ((c.max(1) as usize) + PAGE_ROWS - 1) / PAGE_ROWS; }
        let n = n.min(max_page);
        self.load_page(&t, Mode::Offset((n - 1) * PAGE_ROWS), n, n > 1);
    }

    /// Apply typed filters / search to the whole table (called when an edit box loses focus).
    pub fn apply_view_if_changed(&mut self) {
        if !self.table_mode() || self.safety.job.is_some() { return; }
        let live = self.live_filters();
        let search = self.search.trim().to_string();
        if live == self.bv.filters && search == self.bv.search { return; }
        self.bv.filters = live;
        self.bv.search = search;
        self.bv.count = None;
        self.bv.count_sig.clear();
        let t = self.browse_table.clone().unwrap();
        self.load_page(&t, Mode::First, 1, false);
    }

    /// Header click: sort the whole table. Shift+click adds up to three sort columns.
    pub fn click_sort(&mut self, col: &str, shift: bool) {
        if !self.table_mode() || self.safety.job.is_some() { return; }
        let cur = self.bv.sort.iter().position(|(n, _)| n == col);
        let next = |asc: Option<bool>| match asc { None => Some(true), Some(true) => Some(false), Some(false) => None };
        if shift {
            match cur {
                Some(i) => match next(Some(self.bv.sort[i].1)) { Some(a) => self.bv.sort[i].1 = a, None => { self.bv.sort.remove(i); } },
                None => { if self.bv.sort.len() < 3 { self.bv.sort.push((col.to_string(), true)); } else { self.status = "At most 3 sort columns.".into(); return; } }
            }
        } else {
            let state = cur.map(|i| self.bv.sort[i].1);
            let only = self.bv.sort.len() == 1;
            self.bv.sort.clear();
            if let Some(a) = next(if only { state } else { None }) { self.bv.sort.push((col.to_string(), a)); }
        }
        let t = self.browse_table.clone().unwrap();
        self.load_page(&t, Mode::First, 1, false);
    }

    pub fn set_sort(&mut self, col: &str, asc: Option<bool>) {
        if !self.table_mode() || self.safety.job.is_some() { return; }
        self.bv.sort.clear();
        if let Some(a) = asc { self.bv.sort.push((col.to_string(), a)); }
        let t = self.browse_table.clone().unwrap();
        self.load_page(&t, Mode::First, 1, false);
    }

    /// After a page arrives on a server database: count the filtered rows in the background.
    pub fn maybe_count(&mut self, req: &PageReq, ctx: &egui::Context) {
        if req.inline_count { return; }
        let sig = req.view_sig();
        if self.bv.count_sig == sig || self.extra.count_job.as_ref().map(|(_, s)| *s == sig).unwrap_or(false) { return; }
        let (Some(base), Some(session)) = (self.bv.base.clone(), self.session.as_mut()) else { return };
        let spec = paging::spec_of(req, &base);
        let side = match jobs::side_session(session) { Ok(s) => s, Err(_) => return };
        self.bv.count = None;
        self.bv.count_exact = false;
        self.bv.counting = true;
        let job = jobs::spawn(side, ctx.clone(), move |s, cancel, _p, out: &mut dyn FnMut(CountMsg)| {
            let scalar = |s: &mut db::Session, b: &browse::Built| -> Option<i64> {
                let r = s.fetch_cancellable(&b.sql, &b.params, 1, cancel).ok()?;
                r.rows.first()?.first()?.trim().parse::<f64>().ok().map(|f| f as i64)
            };
            if !spec.is_filtered() {
                if let Some(e) = spec.estimate() {
                    if let Some(n) = scalar(s, &e) { if n >= 0 { out(CountMsg::Estimate(n)); } }
                }
            }
            let c = spec.count();
            let r = s.fetch_cancellable(&c.sql, &c.params, 1, cancel)?;
            let n = r.rows.first().and_then(|r| r.first()).and_then(|v| v.trim().parse::<i64>().ok()).ok_or("The row count query returned nothing.")?;
            out(CountMsg::Exact(n));
            Ok(())
        });
        self.extra.count_job = Some((job, sig));
    }

    /// Collect messages from the background jobs (called every frame).
    pub fn poll_background(&mut self, ctx: &egui::Context) {
        if let Some((job, sig)) = &self.extra.count_job {
            let mut finished = false;
            for m in job.poll() {
                match m {
                    Msg::Part(CountMsg::Estimate(n)) => { self.bv.count = Some(n); self.bv.count_exact = false; }
                    Msg::Part(CountMsg::Exact(n)) => { self.bv.count = Some(n); self.bv.count_exact = true; self.bv.count_sig = sig.clone(); }
                    Msg::Done(r) => { finished = true; if r.is_err() && !self.bv.count_exact { self.bv.count = None; } }
                }
            }
            if finished { self.extra.count_job = None; self.bv.counting = false; }
            else { ctx.request_repaint_after(std::time::Duration::from_millis(200)); }
        }
        if let Some(run) = &self.extra.prof {
            let mut finished = false;
            let mut result: Option<Result<Profile, String>> = None;
            for m in run.job.poll() {
                match m {
                    Msg::Part(p) => result = Some(Ok(p)),
                    Msg::Done(Err(e)) => { if result.is_none() { result = Some(Err(e)); } finished = true; }
                    Msg::Done(Ok(())) => finished = true,
                }
            }
            match result {
                Some(Ok(mut p)) => { p.col = self.result.cols.get(self.prof_col).cloned().unwrap_or_default(); self.profile = Some(p); }
                Some(Err(e)) => {
                    self.profile = self.compute_profile(self.prof_col);
                    if let Some(p) = self.profile.as_mut() { p.scope = format!("loaded page (the whole-table profile failed: {e})"); }
                }
                None => {}
            }
            if finished { self.extra.prof = None; } else { ctx.request_repaint_after(std::time::Duration::from_millis(200)); }
        }
        if let Some(run) = &self.extra.export {
            let mut done: Option<Result<u64, String>> = None;
            for m in run.job.poll() {
                match m {
                    Msg::Part(n) => done = Some(Ok(n)),
                    Msg::Done(Err(e)) => { if done.is_none() { done = Some(Err(e)); } }
                    Msg::Done(Ok(())) => { if done.is_none() { done = Some(Ok(0)); } }
                }
            }
            if let Some(res) = done {
                let target = run.target.clone();
                self.status = match res {
                    Ok(n) => format!("Exported {} row(s) to {target}", db::group_number(n as i64)),
                    Err(e) if e == crate::fetch::CANCELLED => "Export cancelled. The temporary file was removed and any existing file was left unchanged.".into(),
                    Err(e) => format!("Export failed: {e}. The temporary file was removed and any existing file was left unchanged."),
                };
                self.extra.export = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(150));
            }
        }
    }

    /// Whole-table column profile (aggregate SQL with the current filters) on its own connection.
    pub fn start_profile(&mut self, ctx: &egui::Context, col: usize) {
        let Some(name) = self.result.cols.get(col).cloned() else { return };
        let (Some(base), Some(session)) = (self.bv.base.clone(), self.session.as_mut()) else { return };
        let mut spec = base;
        spec.filters = self.bv.filters.clone();
        spec.search = self.bv.search.clone();
        let Ok(queries) = spec.profile(&name) else { self.profile = self.compute_profile(col); return };
        let numeric = spec.cols.iter().any(|c| c.name.eq_ignore_ascii_case(&name) && c.kind == browse::CK::Num);
        let eng = spec.eng;
        let side = match jobs::side_session(session) { Ok(s) => s, Err(_) => { self.profile = self.compute_profile(col); return } };
        let job = jobs::spawn(side, ctx.clone(), move |s, cancel, _p, out: &mut dyn FnMut(Profile)| {
            let mut get = |i: usize, cap: usize| s.fetch_cancellable(&queries[i].sql, &queries[i].params, cap, cancel).map(|r| r.rows);
            let first = get(0, 1)?;
            let r0 = first.first().cloned().unwrap_or_default();
            let n = |s: Option<&String>| s.and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0) as usize;
            let total = n(r0.first());
            let count = n(r0.get(1));
            let (distinct, min, max) = if eng == 2 {
                let d = get(4, 1)?;
                (n(d.first().and_then(|r| r.first())), r0.get(2).cloned().unwrap_or_default(), r0.get(3).cloned().unwrap_or_default())
            } else {
                (n(r0.get(2)), r0.get(3).cloned().unwrap_or_default(), r0.get(4).cloned().unwrap_or_default())
            };
            let blanks = n(get(1, 1)?.first().and_then(|r| r.first()));
            let avg = if numeric { get(2, 1)?.first().and_then(|r| r.first()).and_then(|v| v.trim().parse::<f64>().ok()) } else { None };
            let top = get(3, 5)?.into_iter().map(|r| (if r.first().map(|v| v == "NULL").unwrap_or(false) { "(NULL)".to_string() } else { r.first().cloned().unwrap_or_default() }, n(r.get(1)))).collect();
            out(Profile {
                col: String::new(), total, nulls: total.saturating_sub(count), blanks, distinct, numeric, min: if min == "NULL" { String::new() } else { min }, max: if max == "NULL" { String::new() } else { max },
                avg, min_len: 0, max_len: 0, top, scope: "whole table (filtered)".into(),
            });
            Ok(())
        });
        // the column name is filled in when the result is shown
        self.profile = None;
        self.extra.prof = Some(ProfileRun { job });
    }

    /// Open the export dialog (loaded page / every row).
    pub fn open_export(&mut self) {
        if self.result.cols.is_empty() { self.status = "Nothing to export yet.".into(); return; }
        self.extra.show_export = true;
        self.extra.exp_msg.clear();
    }

    pub fn start_export_all(&mut self, ctx: &egui::Context) {
        let (sql, params, kinds_spec, name) = if self.table_mode() {
            let mut spec = self.bv.base.clone().unwrap();
            spec.filters = self.bv.filters.clone();
            spec.search = self.bv.search.clone();
            spec.sort = self.bv.sort.clone();
            let b = spec.all_rows();
            let n = spec.table.clone();
            (b.sql, b.params, Some(spec), n)
        } else {
            let sql = self.extra.ran_sql.trim().to_string();
            if sql.is_empty() { self.extra.exp_msg = "Run the query first.".into(); return; }
            (sql, vec![], None, "query".to_string())
        };
        let Some(path) = rfd::FileDialog::new()
            .set_file_name(format!("{name}.xlsx"))
            .add_filter("Excel workbook", &["xlsx"])
            .add_filter("CSV", &["csv"])
            .add_filter("JSON", &["json"])
            .save_file() else { return };
        let Some(session) = self.session.as_mut() else { self.status = "Connect to a database first.".into(); return };
        let side = match jobs::side_session(session) { Ok(s) => s, Err(e) => { self.extra.exp_msg = format!("Could not open a second connection for the export: {e}"); return } };
        let opts = export::Opts::for_path(&path, &name, self.extra.exp_bom, SEPARATORS[self.extra.exp_sep.min(3)].1);
        let target = path.display().to_string();
        let job = jobs::spawn(side, ctx.clone(), move |s, cancel, progress, out: &mut dyn FnMut(u64)| {
            if let db::Kind::Sqlite { conn, .. } = &s.kind {
                // lets Cancel stop a long SQLite statement
                let _ = conn;
            }
            let kind = |n: &str| match &kinds_spec { Some(sp) => sp.cols.iter().find(|c| c.name.eq_ignore_ascii_case(n)).map(|c| c.kind).unwrap_or(browse::CK::Other), None => browse::CK::Other };
            let n = export::run(s, &sql, &params, &kind, &path, &opts, cancel, progress)?;
            out(n);
            Ok(())
        });
        self.extra.export = Some(ExportRun { job, target });
        self.extra.show_export = false;
        self.status = "Exporting...".into();
    }

    pub fn export_windows(&mut self, ctx: &egui::Context) {
        if self.extra.show_export {
            let mut open = true;
            let table = self.table_mode();
            let can_all = table || !self.extra.ran_sql.trim().is_empty();
            egui::Window::new("Export rows").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
                ui.strong("What to export:");
                let (page_label, all_label) = if table {
                    (format!("Loaded page ({} rows)", self.result.rows.len()), "All rows matching the current filters and sort".to_string())
                } else {
                    (format!("Rows shown ({})", self.result.rows.len()), "Run the query again and export every row".to_string())
                };
                ui.radio_value(&mut self.extra.exp_all, false, page_label);
                ui.add_enabled_ui(can_all, |ui| ui.radio_value(&mut self.extra.exp_all, true, all_label));
                if self.extra.exp_all && can_all {
                    ui.weak("Rows are read from the database in batches and written to a temporary file that replaces the target only when finished. The 200,000-row display limit does not apply.");
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.extra.exp_bom, "CSV: add a byte-order mark (Excel opens it as UTF-8)");
                });
                ui.horizontal(|ui| {
                    ui.label("CSV separator:");
                    egui::ComboBox::from_id_salt("exp_sep").selected_text(SEPARATORS[self.extra.exp_sep.min(3)].0).show_ui(ui, |ui| {
                        for (i, (n, _)) in SEPARATORS.iter().enumerate() { ui.selectable_value(&mut self.extra.exp_sep, i, *n); }
                    });
                });
                if !self.extra.exp_msg.is_empty() { ui.colored_label(egui::Color32::from_rgb(200, 60, 40), &self.extra.exp_msg); }
                ui.add_space(4.0);
                if ui.button("Choose file and export...").clicked() {
                    if self.extra.exp_all && can_all {
                        self.start_export_all(ctx);
                    } else {
                        self.extra.show_export = false;
                        self.export_data(false);
                    }
                }
            });
            if !open { self.extra.show_export = false; }
        }
        if let Some(run) = &self.extra.export {
            let rows = run.job.progress.load(Ordering::Relaxed);
            let secs = run.job.started.elapsed().as_secs_f32();
            let cancel = run.job.cancel.clone();
            let target = run.target.clone();
            egui::Window::new("Exporting").collapsible(false).resizable(false).min_width(380.0).anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0)).show(ctx, |ui| {
                ui.horizontal(|ui| { ui.spinner(); ui.label(format!("{} rows written  -  {:.0} s", db::group_number(rows as i64), secs)); });
                ui.weak(target);
                if ui.add_enabled(!cancel.load(Ordering::Relaxed), egui::Button::new("Cancel")).clicked() { cancel.store(true, Ordering::Relaxed); }
            });
        }
    }

    /// The row-position text of the status bar.
    pub fn rows_label(&self) -> String {
        let shown = self.result.rows.len();
        if !self.table_mode() {
            return format!("Rows: {} of {}", self.shown_rows, shown);
        }
        let from = if shown == 0 { 0 } else { self.safety.offset + 1 };
        let to = self.safety.offset + shown;
        let filtered = !self.bv.filters.is_empty() || !self.bv.search.is_empty();
        let total = match (self.bv.count, self.bv.count_exact) {
            (Some(n), true) => format!("of {}", db::group_number(n)),
            (Some(n), false) => format!("of ~{}", approx(n)),
            (None, _) => if self.bv.counting { "of ... (counting)".to_string() } else { String::new() },
        };
        format!("Rows {}\u{2013}{} {}{}", db::group_number(from as i64), db::group_number(to as i64), total, if filtered { " (filtered on the server)" } else { "" })
    }
}

fn approx(n: i64) -> String {
    if n >= 1_000_000 { format!("{:.1} million", n as f64 / 1_000_000.0) } else { db::group_number(n) }
}
