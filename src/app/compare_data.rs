//! Tools -> Compare data...: compare two tables (or queries) row by row, see the differences and sync the target.
use crate::datacmp::{self, Groups, Item, Opts, Rec, SyncCfg};
use crate::guard::Action;
use crate::jobs::{self, Job, Msg};
use crate::session::{make_conn, Conn, MainSqlite};
use crate::*;
use std::sync::atomic::Ordering;

/// Most rows kept per group for display and for the sync script.
const CAP: usize = 100_000;

pub(crate) struct CmpResult {
    pub counts: [u64; 4], // same, different, only in source, only in target
    pub cols: Vec<String>,
    pub left: Vec<Rec>,
    pub diffs: Vec<(Rec, Rec, Vec<usize>)>,
    pub right: Vec<Rec>,
    pub capped: bool,
    pub cfg: Option<SyncCfg>,
}

pub(crate) struct State {
    pub open: bool,
    pub src_query: bool,
    pub src_table: String,
    pub src_sql: String,
    /// 0 same connection, 1 another connection, 2 a SQLite file
    pub tgt_mode: u8,
    pub tgt_conn: Option<usize>,
    pub tgt_path: String,
    pub tgt_pw: String,
    pub tgt_tables: Vec<String>,
    pub tgt_query: bool,
    pub tgt_table: String,
    pub tgt_sql: String,
    pub keys: String,
    pub cols: String,
    pub opts: Opts,
    pub tol: String,
    pub job: Option<Job<CmpResult>>,
    pub apply: Option<Job<u64>>,
    pub result: Option<CmpResult>,
    pub msg: String,
    pub tab: u8,
    pub filter_col: usize,
    pub filter_text: String,
    pub do_ins: bool,
    pub do_upd: bool,
    pub do_del: bool,
    pub script: Option<String>,
    /// start a compare as soon as the window is drawn (used for the help screenshot)
    pub auto: bool,
}

impl Default for State {
    fn default() -> Self {
        State {
            open: false, src_query: false, src_table: String::new(), src_sql: String::new(), tgt_mode: 0, tgt_conn: None, tgt_path: String::new(),
            tgt_pw: String::new(), tgt_tables: vec![], tgt_query: false, tgt_table: String::new(), tgt_sql: String::new(), keys: String::new(), cols: String::new(),
            opts: Opts::default(), tol: "0".into(), job: None, apply: None, result: None, msg: String::new(), tab: 0, filter_col: 0, filter_text: String::new(),
            do_ins: true, do_upd: true, do_del: true, script: None, auto: false,
        }
    }
}

fn split_names(t: &str) -> Vec<String> { t.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect() }

fn eq_ci(a: &str, b: &str) -> bool { a.eq_ignore_ascii_case(b) }

/// Column names of a table or query on this connection.
fn columns_of(s: &mut Session, name: &str, is_query: bool) -> Result<Vec<String>, String> {
    if is_query {
        let q = format!("SELECT * FROM ({}) AS dbm_q WHERE 1 = 0", name.trim().trim_end_matches(';'));
        Ok(s.fetch(&q, &[], 1)?.cols)
    } else {
        Ok(s.schema(name)?.0.into_iter().map(|(n, _)| n).collect())
    }
}

impl App {
    /// A second, writable connection to the chosen target.
    fn open_cmp_target(&mut self, writable: bool) -> Result<Session, String> {
        self.open_cmp_target_inner(writable).map_err(|e| match e.strip_prefix("LARGE:") {
            Some(r) => { let mut p = r.split(':'); let (need, size) = (p.next().unwrap_or("?"), p.next().unwrap_or("?")); format!("That encrypted file is large ({size} MB): encrypted files are loaded into memory and this needs about {need} MB. Open it once from the connection list to confirm, then compare.") }
            None => e,
        })
    }

    fn open_cmp_target_inner(&mut self, writable: bool) -> Result<Session, String> {
        let pw = if self.dcmp.tgt_pw.is_empty() { None } else { Some(self.dcmp.tgt_pw.clone()) };
        match self.dcmp.tgt_mode {
            2 => {
                let p = self.dcmp.tgt_path.trim().to_string();
                if p.is_empty() { return Err("Choose the target SQLite file.".into()); }
                Session::open_sqlite(std::path::Path::new(&p), pw.as_deref())
            }
            1 => {
                let i = self.dcmp.tgt_conn.ok_or("Choose the target connection.")?;
                Self::open_src(&self.conns[i].src, pw.as_deref())
            }
            _ => {
                let i = self.active_conn.ok_or("Connect first.")?;
                let s = self.session.as_mut().ok_or("Connect first.")?;
                if s.is_sqlite() {
                    if s.is_encrypted() {
                        if writable { return Err("Changes cannot be applied to an encrypted SQLite database through a second connection. Save the script (Save .sql...) and run it on the open database.".into()); }
                        // reading only: a memory copy of the open database (it is already in memory, so mind the 500 MB warning)
                        if let Some(p) = self.db_file() {
                            let warn = crate::settings_get("encrypted_warn_mb").and_then(|v| v.parse().ok()).unwrap_or(500);
                            let len = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                            cipher::check_size(len, warn, false)?;
                        }
                        let s = self.session.as_mut().ok_or("Connect first.")?;
                        return jobs::side_session(s);
                    }
                    Self::open_src(&self.conns[i].src, None)
                } else {
                    jobs::side_session(s)
                }
            }
        }
    }

    pub(crate) fn cmp_target_guard(&self) -> (crate::guard::Guard, String, String) {
        match self.dcmp.tgt_mode {
            1 => match self.dcmp.tgt_conn { Some(i) => (self.guard_of(i), self.db_name_of(i), self.conns[i].name.clone()), None => Default::default() },
            2 => Default::default(),
            _ => match self.active_conn { Some(i) => (self.guard_of(i), self.db_name_of(i), self.conns[i].name.clone()), None => Default::default() },
        }
    }

    pub(crate) fn load_cmp_target_tables(&mut self) {
        match self.open_cmp_target(false).and_then(|s| s.list_tables()) {
            Ok(t) => { self.dcmp.tgt_tables = t; self.dcmp.msg.clear(); }
            Err(e) => self.dcmp.msg = format!("Could not open the target: {e}"),
        }
    }

    pub(crate) fn start_compare(&mut self, ctx: &egui::Context) {
        if self.dcmp.job.is_some() || self.dcmp.apply.is_some() { return; }
        let d = &self.dcmp;
        if (d.src_query && d.src_sql.trim().is_empty()) || (!d.src_query && d.src_table.is_empty()) { self.dcmp.msg = "Choose the source table or type its query.".into(); return; }
        let tgt_name = if d.tgt_query { d.tgt_sql.clone() } else { d.tgt_table.clone() };
        if tgt_name.trim().is_empty() { self.dcmp.msg = "Choose the target table or type its query.".into(); return; }
        let (src_name, src_q, tgt_q) = (if d.src_query { d.src_sql.clone() } else { d.src_table.clone() }, d.src_query, d.tgt_query);
        let (keys_in, cols_in, opts) = (split_names(&d.keys), split_names(&d.cols), {
            let mut o = d.opts.clone();
            o.tolerance = d.tol.trim().replace(',', ".").parse().unwrap_or(0.0);
            o
        });
        let target_table = if d.tgt_query { None } else { Some(d.tgt_table.clone()) };
        let tgt = match self.open_cmp_target(false) { Ok(t) => t, Err(e) => { self.dcmp.msg = format!("Could not open the target: {e}"); return; } };
        let Some(main) = self.session.as_mut() else { self.dcmp.msg = "Connect first.".into(); return };
        let side = match jobs::side_session(main) { Ok(s) => s, Err(e) => { self.dcmp.msg = format!("Could not open a second connection: {e}"); return } };
        self.dcmp.msg = "Comparing...".into();
        self.dcmp.result = None;
        self.dcmp.script = None;
        let job = jobs::spawn(side, ctx.clone(), move |src: &mut Session, cancel, progress, out: &mut dyn FnMut(CmpResult)| {
            let mut tgt = tgt;
            let (seng, teng) = (src.engine(), tgt.engine());
            let scols = columns_of(src, &src_name, src_q)?;
            let tcols = columns_of(&mut tgt, &tgt_name, tgt_q)?;
            // keys: chosen, or the source table's primary key
            let mut keys = keys_in.clone();
            if keys.is_empty() && !src_q {
                keys = src.primary_keys(&src_name).map_err(|e| format!("The key could not be found ({e}). Type the key columns."))?;
            }
            if keys.is_empty() { return Err("Type the key column(s) to match rows by: this table has no primary key.".into()); }
            let wanted: Vec<String> = if cols_in.is_empty() { scols.iter().filter(|c| tcols.iter().any(|t| eq_ci(t, c))).cloned().collect() } else { cols_in.clone() };
            let mut cols: Vec<String> = keys.clone();
            for c in wanted { if !cols.iter().any(|x| eq_ci(x, &c)) { cols.push(c); } }
            for c in &cols {
                if !scols.iter().any(|x| eq_ci(x, c)) { return Err(format!("The source has no column {c}.")); }
                if !tcols.iter().any(|x| eq_ci(x, c)) { return Err(format!("The target has no column {c}.")); }
            }
            let nkeys = keys.len();
            // numeric flags and identity from the target table (needed for the sync script)
            let cfg = match &target_table {
                Some(t) => {
                    let desc = tgt.schema(t).map(|d| d.0).unwrap_or_default();
                    let numeric = cols.iter().map(|c| desc.iter().find(|(n, _)| eq_ci(n, c)).map(|(n, d)| crate::browse::col_from_desc(teng, n, d).kind == crate::browse::CK::Num).unwrap_or(false)).collect();
                    let identity = teng == 1 && tgt.fetch(&format!("SELECT COUNT(*) FROM sys.columns WHERE object_id = OBJECT_ID(N'{}') AND is_identity = 1", db::qi(1, t).replace('\'', "''")), &[], 1).ok().and_then(|r| r.rows.first().and_then(|x| x.first()).and_then(|v| v.trim().parse::<i64>().ok())).unwrap_or(0) > 0;
                    // the target's own column spelling
                    let target_cols = cols.iter().map(|c| tcols.iter().find(|x| eq_ci(x, c)).cloned().unwrap_or_else(|| c.clone())).collect();
                    Some(SyncCfg { eng: teng, table: t.clone(), cols: target_cols, nkeys, numeric, identity })
                }
                None => None,
            };
            let lsql = datacmp::select_sorted(seng, &src_name, src_q, &cols, nkeys);
            let rsql = datacmp::select_sorted(teng, &tgt_name, tgt_q, &cols, nkeys);
            let mut res = CmpResult { counts: [0; 4], cols: cols.clone(), left: vec![], diffs: vec![], right: vec![], capped: false, cfg };
            let mut seen = 0u64;
            let mut result: Result<(), String> = Ok(());
            std::thread::scope(|sc| {
                let mut l = datacmp::read_sorted(sc, src, lsql, cancel);
                let mut r = datacmp::read_sorted(sc, &mut tgt, rsql, cancel);
                result = datacmp::merge(&mut l, &mut r, nkeys, &opts, &mut |it| {
                    seen += 1;
                    if seen % 500 == 0 { progress.store(seen, Ordering::Relaxed); }
                    match it {
                        Item::Same => res.counts[0] += 1,
                        Item::Diff { left, right, changed } => { res.counts[1] += 1; if res.diffs.len() < CAP { res.diffs.push((left, right, changed)); } else { res.capped = true; } }
                        Item::OnlyLeft(a) => { res.counts[2] += 1; if res.left.len() < CAP { res.left.push(a); } else { res.capped = true; } }
                        Item::OnlyRight(b) => { res.counts[3] += 1; if res.right.len() < CAP { res.right.push(b); } else { res.capped = true; } }
                    }
                    !cancel.load(Ordering::Relaxed)
                });
            });
            result?;
            if cancel.load(Ordering::Relaxed) { return Err("Cancelled.".into()); }
            progress.store(seen, Ordering::Relaxed);
            out(res);
            Ok(())
        });
        self.dcmp.job = Some(job);
    }

    /// The sync statements for the ticked groups.
    pub(crate) fn cmp_statements(&self) -> Option<Vec<String>> {
        let r = self.dcmp.result.as_ref()?;
        let cfg = r.cfg.as_ref()?;
        let diffs: Vec<(Rec, Vec<usize>)> = r.diffs.iter().map(|(l, _, c)| (l.clone(), c.clone())).collect();
        Some(datacmp::sync_script(cfg, &Groups { only_left: &r.left, diffs: &diffs, only_right: &r.right, inserts: self.dcmp.do_ins, updates: self.dcmp.do_upd, deletes: self.dcmp.do_del }))
    }

    fn start_apply(&mut self, ctx: &egui::Context, stmts: Vec<String>) {
        let tgt = match self.open_cmp_target(true) { Ok(t) => t, Err(e) => { self.dcmp.msg = format!("Could not open the target: {e}"); return } };
        let n = stmts.len();
        self.dcmp.msg = format!("Applying {n} statements...");
        let job = jobs::spawn(tgt, ctx.clone(), move |s: &mut Session, cancel, progress, out: &mut dyn FnMut(u64)| {
            let eng = s.engine();
            let mut sqlite;
            let mut owned;
            let conn: &mut dyn Conn = if eng == 0 { sqlite = MainSqlite(s); &mut sqlite } else { owned = make_conn(s)?; owned.as_mut() };
            conn.begin()?;
            let mut done = 0u64;
            let run = (|| -> Result<(), String> {
                for batch in stmts.chunks(500) {
                    for st in batch {
                        if cancel.load(Ordering::Relaxed) { return Err("Cancelled.".into()); }
                        conn.run(st, cancel).map_err(|e| format!("{e} (statement: {st})"))?;
                        done += 1;
                    }
                    progress.store(done, Ordering::Relaxed);
                }
                Ok(())
            })();
            match run {
                Ok(()) => { conn.commit()?; out(done); Ok(()) }
                Err(e) => { let _ = conn.rollback(); Err(format!("{e}. Everything was rolled back; the target is unchanged.")) }
            }
        });
        self.dcmp.apply = Some(job);
    }

    pub(crate) fn poll_datacmp(&mut self, ctx: &egui::Context) {
        if let Some(job) = &self.dcmp.job {
            let mut fin = false;
            for m in job.poll() {
                match m {
                    Msg::Part(r) => { self.dcmp.msg = summary(&r); self.dcmp.result = Some(r); }
                    Msg::Done(Err(e)) => { fin = true; self.dcmp.msg = if e == "Cancelled." { "Cancelled.".into() } else { format!("Compare failed: {e}") }; }
                    Msg::Done(Ok(())) => fin = true,
                }
            }
            if fin { self.dcmp.job = None; } else { ctx.request_repaint_after(std::time::Duration::from_millis(200)); }
        }
        if let Some(job) = &self.dcmp.apply {
            let mut fin = false;
            let mut again = false;
            for m in job.poll() {
                match m {
                    Msg::Part(n) => { self.dcmp.msg = format!("Applied {n} statements in one transaction. Comparing again..."); again = true; }
                    Msg::Done(Err(e)) => { fin = true; self.dcmp.msg = format!("Apply failed: {e}"); }
                    Msg::Done(Ok(())) => fin = true,
                }
            }
            if fin { self.dcmp.apply = None; } else { ctx.request_repaint_after(std::time::Duration::from_millis(200)); }
            if again { self.dcmp.apply = None; self.start_compare(ctx); }
        }
    }

    fn cmp_export(&mut self) {
        let Some(r) = &self.dcmp.result else { return };
        let mut cols = vec!["Group".to_string()];
        cols.extend(r.cols.iter().cloned());
        let mut rows: Vec<Vec<String>> = vec![];
        let fix = |v: &String| if v == "NULL" { String::new() } else { v.clone() };
        for (l, rr, _) in &r.diffs {
            rows.push(std::iter::once("different (source)".to_string()).chain(l.vals.iter().map(fix)).collect());
            rows.push(std::iter::once("different (target)".to_string()).chain(rr.vals.iter().map(fix)).collect());
        }
        for l in &r.left { rows.push(std::iter::once("only in source".to_string()).chain(l.vals.iter().map(fix)).collect()); }
        for x in &r.right { rows.push(std::iter::once("only in target".to_string()).chain(x.vals.iter().map(fix)).collect()); }
        if rows.is_empty() { self.dcmp.msg = "There are no differences to export.".into(); return; }
        self.write_export(cols, rows, "differences".into());
    }

    pub(crate) fn compare_data_window(&mut self, ctx: &egui::Context) {
        if !self.dcmp.open { return; }
        if self.dcmp.auto { self.dcmp.auto = false; self.start_compare(ctx); }
        let mut open = true;
        let busy = self.dcmp.job.is_some() || self.dcmp.apply.is_some();
        let mut compare = false;
        let mut cancel = false;
        let mut load_tables = false;
        let mut export = false;
        let mut apply = false;
        let mut save_script = false;
        let conn_names: Vec<(usize, String)> = self.conns.iter().enumerate().map(|(i, c)| (i, c.name.clone())).collect();
        let src_tables = self.tables.clone();
        let progress = self.dcmp.job.as_ref().map(|j| j.progress.load(Ordering::Relaxed)).or_else(|| self.dcmp.apply.as_ref().map(|j| j.progress.load(Ordering::Relaxed)));
        egui::Window::new("Compare data").open(&mut open).default_width(760.0).default_height(620.0).show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let d = &mut self.dcmp;
                ui.strong("Source (the open connection)");
                ui.horizontal(|ui| {
                    ui.radio_value(&mut d.src_query, false, "Table");
                    ui.radio_value(&mut d.src_query, true, "SQL query");
                    if d.src_query {
                        ui.add(egui::TextEdit::singleline(&mut d.src_sql).hint_text("SELECT ...").desired_width(420.0));
                    } else {
                        egui::ComboBox::from_id_salt("cmp_src").selected_text(if d.src_table.is_empty() { "choose..." } else { d.src_table.as_str() }).show_ui(ui, |ui| {
                            for t in &src_tables { ui.selectable_value(&mut d.src_table, t.clone(), t); }
                        });
                    }
                });
                ui.add_space(4.0);
                ui.strong("Target");
                ui.horizontal(|ui| {
                    ui.radio_value(&mut d.tgt_mode, 0, "Same connection");
                    ui.radio_value(&mut d.tgt_mode, 1, "Another connection");
                    ui.radio_value(&mut d.tgt_mode, 2, "SQLite file");
                });
                if d.tgt_mode == 1 {
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("cmp_tc").selected_text(d.tgt_conn.and_then(|i| conn_names.iter().find(|(k, _)| *k == i)).map(|(_, n)| n.as_str()).unwrap_or("choose...")).show_ui(ui, |ui| {
                            for (i, n) in &conn_names { if ui.selectable_label(d.tgt_conn == Some(*i), n).clicked() { d.tgt_conn = Some(*i); d.tgt_tables.clear(); } }
                        });
                        ui.label("password:");
                        ui.add(egui::TextEdit::singleline(&mut d.tgt_pw).password(true).desired_width(130.0));
                    });
                }
                if d.tgt_mode == 2 {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut d.tgt_path).hint_text("path of the SQLite file").desired_width(330.0));
                        if ui.button("Browse...").clicked() { if let Some(f) = rfd::FileDialog::new().pick_file() { d.tgt_path = f.display().to_string(); d.tgt_tables.clear(); } }
                        ui.label("password:");
                        ui.add(egui::TextEdit::singleline(&mut d.tgt_pw).password(true).desired_width(110.0));
                    });
                }
                ui.horizontal(|ui| {
                    ui.radio_value(&mut d.tgt_query, false, "Table");
                    ui.radio_value(&mut d.tgt_query, true, "SQL query (no sync)");
                    if d.tgt_query {
                        ui.add(egui::TextEdit::singleline(&mut d.tgt_sql).hint_text("SELECT ...").desired_width(360.0));
                    } else {
                        let tables = if d.tgt_mode == 0 { src_tables.clone() } else { d.tgt_tables.clone() };
                        egui::ComboBox::from_id_salt("cmp_tgt").selected_text(if d.tgt_table.is_empty() { "choose..." } else { d.tgt_table.as_str() }).show_ui(ui, |ui| {
                            for t in &tables { ui.selectable_value(&mut d.tgt_table, t.clone(), t); }
                        });
                        if d.tgt_mode != 0 && ui.button("Load tables").clicked() { load_tables = true; }
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Key columns:");
                    ui.add(egui::TextEdit::singleline(&mut d.keys).hint_text("primary key of the source").desired_width(200.0));
                    ui.label("Compare columns:");
                    ui.add(egui::TextEdit::singleline(&mut d.cols).hint_text("all columns with the same name").desired_width(220.0));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut d.opts.ignore_case, "Ignore case");
                    ui.checkbox(&mut d.opts.trim, "Trim spaces");
                    ui.checkbox(&mut d.opts.empty_is_null, "Empty = NULL");
                    ui.checkbox(&mut d.opts.date_to_second, "Dates to the second");
                    ui.label("Number tolerance:");
                    ui.add(egui::TextEdit::singleline(&mut d.tol).desired_width(50.0));
                });
                ui.horizontal(|ui| {
                    if ui.add_enabled(!busy, egui::Button::new("Compare")).clicked() { compare = true; }
                    if busy {
                        if ui.button("Cancel").clicked() { cancel = true; }
                        ui.spinner();
                        if let Some(p) = progress { ui.label(format!("{} rows", db::group_number(p as i64))); }
                    }
                });
                if !d.msg.is_empty() { ui.label(&d.msg); }
                if let Some(r) = &d.result {
                    ui.separator();
                    ui.horizontal(|ui| {
                        for (i, (n, c)) in [("Different", r.counts[1]), ("Only in source", r.counts[2]), ("Only in target", r.counts[3])].iter().enumerate() {
                            if ui.selectable_label(d.tab == i as u8, format!("{n} ({})", db::group_number(*c as i64))).clicked() { d.tab = i as u8; }
                        }
                        ui.weak(format!("Same: {}", db::group_number(r.counts[0] as i64)));
                    });
                    if r.capped { ui.colored_label(egui::Color32::from_rgb(200, 110, 20), format!("Only the first {} rows of a group are kept; the counts are exact.", db::group_number(CAP as i64))); }
                    ui.horizontal(|ui| {
                        ui.label("Filter column:");
                        egui::ComboBox::from_id_salt("cmp_fc").selected_text(r.cols.get(d.filter_col).cloned().unwrap_or_default()).show_ui(ui, |ui| {
                            for (i, c) in r.cols.iter().enumerate() { ui.selectable_value(&mut d.filter_col, i, c); }
                        });
                        ui.add(egui::TextEdit::singleline(&mut d.filter_text).hint_text("contains").desired_width(140.0));
                        if ui.button("Export differences...").clicked() { export = true; }
                    });
                    let f = d.filter_text.to_lowercase();
                    let fc = d.filter_col;
                    let keep = |v: &Rec| f.is_empty() || v.vals.get(fc).map(|x| x.to_lowercase().contains(&f)).unwrap_or(false);
                    egui::ScrollArea::both().max_height(220.0).id_salt("cmp_rows").show(ui, |ui| {
                        egui::Grid::new("cmp_grid").striped(true).show(ui, |ui| {
                            for c in &r.cols { ui.strong(c); }
                            ui.end_row();
                            let mut shown = 0;
                            match d.tab {
                                0 => for (l, rr, ch) in r.diffs.iter().filter(|(l, _, _)| keep(l)) {
                                    if shown >= 500 { break; }
                                    shown += 1;
                                    for (i, v) in l.vals.iter().enumerate() {
                                        if ch.contains(&i) {
                                            ui.label(egui::RichText::new(format!("{} -> {}", v, rr.vals[i])).background_color(egui::Color32::from_rgb(255, 224, 160)).color(egui::Color32::BLACK));
                                        } else { ui.label(v); }
                                    }
                                    ui.end_row();
                                },
                                1 => for l in r.left.iter().filter(|x| keep(x)).take(500) { for v in &l.vals { ui.label(v); } ui.end_row(); },
                                _ => for l in r.right.iter().filter(|x| keep(x)).take(500) { for v in &l.vals { ui.label(v); } ui.end_row(); },
                            }
                        });
                    });
                    ui.weak("Differences show source -> target. At most 500 rows are listed; export or sync covers all kept rows.");
                    ui.separator();
                    ui.strong("Make the target match the source");
                    if r.cfg.is_none() { ui.weak("Sync needs a target table (not a query)."); }
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut d.do_ins, format!("INSERT {} missing", r.counts[2]));
                        ui.checkbox(&mut d.do_upd, format!("UPDATE {} different", r.counts[1]));
                        ui.checkbox(&mut d.do_del, format!("DELETE {} extra", r.counts[3]));
                    });
                    ui.horizontal(|ui| {
                        if ui.add_enabled(r.cfg.is_some(), egui::Button::new("Show script")).clicked() { d.script = Some(String::new()); }
                        if ui.add_enabled(r.cfg.is_some(), egui::Button::new("Save .sql...")).clicked() { save_script = true; }
                        if ui.add_enabled(r.cfg.is_some() && !busy, egui::Button::new("Apply now")).clicked() { apply = true; }
                    });
                }
                if let Some(s) = &mut d.script {
                    ui.add(egui::TextEdit::multiline(s).font(egui::TextStyle::Monospace).desired_rows(8).desired_width(f32::INFINITY).interactive(true));
                }
            });
        });
        if !open { self.dcmp.open = false; self.dcmp.tgt_pw.clear(); }
        if load_tables { self.load_cmp_target_tables(); }
        if compare { self.start_compare(ctx); }
        if cancel { if let Some(j) = &self.dcmp.job { j.cancel.store(true, Ordering::Relaxed); } if let Some(j) = &self.dcmp.apply { j.cancel.store(true, Ordering::Relaxed); } }
        if export { self.cmp_export(); }
        // keep the shown script in step with the ticks
        if self.dcmp.script.is_some() {
            self.dcmp.script = self.cmp_statements().map(|s| datacmp::script_text(&s));
        }
        if save_script {
            if let Some(stmts) = self.cmp_statements() {
                if let Some(p) = rfd::FileDialog::new().set_file_name("sync.sql").add_filter("SQL script", &["sql"]).save_file() {
                    self.dcmp.msg = match std::fs::write(&p, datacmp::script_text(&stmts)) { Ok(()) => format!("Saved {} statements to {}", stmts.len(), p.display()), Err(e) => format!("Could not save: {e}") };
                }
            }
        }
        if apply {
            match self.cmp_statements() {
                Some(stmts) if !stmts.is_empty() => {
                    let (g, db, _name) = self.cmp_target_guard();
                    let table = self.dcmp.result.as_ref().and_then(|r| r.cfg.as_ref()).map(|c| c.table.clone()).unwrap_or_default();
                    let what = format!("Apply {} statements to {} ({} inserts, {} updates, {} deletes) in one transaction", stmts.len(), table, if self.dcmp.do_ins { self.dcmp.result.as_ref().map(|r| r.counts[2]).unwrap_or(0) } else { 0 }, if self.dcmp.do_upd { self.dcmp.result.as_ref().map(|r| r.counts[1]).unwrap_or(0) } else { 0 }, if self.dcmp.do_del { self.dcmp.result.as_ref().map(|r| r.counts[3]).unwrap_or(0) } else { 0 });
                    let c2 = ctx.clone();
                    self.guarded(&g, &db, Action::ApplySync, what, &table, true, move |app| app.start_apply(&c2, stmts));
                }
                _ => self.dcmp.msg = "There is nothing to apply.".into(),
            }
        }
    }
}

fn summary(r: &CmpResult) -> String {
    let [same, diff, l, rr] = r.counts;
    if diff + l + rr == 0 { format!("Identical: all {} rows match.", db::group_number(same as i64)) }
    else { format!("{} same, {} different, {} only in source, {} only in target.", db::group_number(same as i64), db::group_number(diff as i64), db::group_number(l as i64), db::group_number(rr as i64)) }
}
