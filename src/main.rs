#![windows_subsystem = "windows"]
mod cipher;
mod db;
mod db_safety;
mod safeguards;
#[cfg(test)]
mod safety_tests;
mod help;
mod highlight;
mod net;
mod sqlfmt;
mod tds;
mod tools;

use db::{QueryResult, Session};
use eframe::egui;
use std::path::PathBuf;

#[derive(PartialEq, Clone, Copy)]
enum Dialog {
    None,
    OpenSqlite,
    NewSqlite,
    Access,
    SqlServer,
    MySql,
    Postgres,
    SetPassword,
    AddRow,
}

#[derive(Clone)]
struct UndoEntry {
    group: u64,
    table: String,
    col: usize,
    cols: Vec<String>,
    kinds: Vec<u8>,
    before_row: Vec<String>,
    old: String,
    new: String,
}

struct PendingEdit {
    table: String,
    r: usize,
    c: usize,
    cols: Vec<String>,
    kinds: Vec<u8>,
    before_row: Vec<String>,
    old: String,
    new: String,
}

struct Profile {
    col: String,
    total: usize,
    nulls: usize,
    blanks: usize,
    distinct: usize,
    numeric: bool,
    min: String,
    max: String,
    avg: Option<f64>,
    min_len: usize,
    max_len: usize,
    top: Vec<(String, usize)>,
}

#[derive(Default, Clone)]
struct Tab {
    page_offset: usize,
    next_page: bool,
    table: Option<String>,
    edit_mode: bool,
    sql: String,
    result: QueryResult,
    selected: std::collections::BTreeSet<usize>,
    search: String,
}

#[derive(Clone)]
enum Src {
    Sqlite(PathBuf),
    Odbc(String, bool, String),
    Net(db::NetInfo),
    Files(Vec<PathBuf>),
}

#[derive(Clone)]
struct Conn {
    group: usize, // 0 SQLite, 1 SQL Server, 2 Access, 3 MySQL, 4 PostgreSQL, 5 CSV / Excel
    name: String,
    key: String,
    src: Src,
    color: Option<usize>,
}

const GROUP_NAMES: [&str; 6] = ["SQLite", "SQL Server", "Access", "MySQL / MariaDB", "PostgreSQL", "CSV / Excel"];
const GROUP_COLORS: [egui::Color32; 6] = [
    egui::Color32::from_rgb(0, 122, 160),
    egui::Color32::from_rgb(70, 80, 160),
    egui::Color32::from_rgb(190, 40, 40),
    egui::Color32::from_rgb(210, 120, 20),
    egui::Color32::from_rgb(50, 100, 170),
    egui::Color32::from_rgb(40, 140, 80),
];

const TAGS: [(&str, [u8; 3]); 6] = [
    ("Red (production)", [200, 50, 50]),
    ("Orange", [225, 135, 30]),
    ("Yellow", [205, 175, 20]),
    ("Green", [50, 160, 80]),
    ("Blue", [50, 110, 200]),
    ("Purple", [140, 80, 190]),
];

fn tag_color(i: usize) -> egui::Color32 {
    let c = TAGS[i.min(5)].1;
    egui::Color32::from_rgb(c[0], c[1], c[2])
}

const TOOL_ITEMS: [(u8, &str); 9] = [
    (0, "Add row"), (1, "Rows menu (duplicate, set column, review)"), (3, "Undo"), (4, "Find / replace"),
    (5, "Design table"), (6, "Export menu"), (7, "Import menu"), (8, "Explain plan"), (9, "Format SQL"),
];

struct App {
    safety: safeguards::State,
    cancel_reply: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    tabs: Vec<Tab>,
    active: usize,
    conns: Vec<Conn>,
    active_conn: Option<usize>,
    session: Option<Session>,
    tables: Vec<String>,
    sql: String,
    result: QueryResult,
    browse_table: Option<String>,
    edit_mode: bool,
    search: String,
    selected: std::collections::BTreeSet<usize>,
    theme: egui::ThemePreference,
    theme_applied: bool,
    new_row: Vec<String>,
    status: String,
    dialog: Dialog,
    // dialog fields
    path: String,
    password: String,
    server: String,
    database: String,
    user: String,
    windows_auth: bool,
    trust_cert: bool,
    use_tls: bool,
    pending_encrypted: Option<PathBuf>,
    edit: Option<(usize, usize, String)>,
    screenshot: Option<String>,
    frames: u32,
    shot_requested: bool,
    show_help: bool,
    help_topic: usize,
    help_tex: std::collections::HashMap<&'static str, egui::TextureHandle>,
    show_hist: bool,
    restore: Vec<String>,
    saved_snap: String,
    zoom: f32,
    undo: Vec<UndoEntry>,
    undo_seq: u64,
    cur_group: Option<u64>,
    show_copy: bool,
    cp_table: String,
    cp_other: Option<usize>,
    cp_path: String,
    cp_pw: String,
    cp_name: String,
    cp_mode: u8,
    cp_msg: String,
    show_health: bool,
    health_report: Vec<String>,
    show_diagram: bool,
    diagram: Vec<tools::DTable>,
    links: tools::Links,
    confirm_restore: Option<PathBuf>,
    show_cmp: bool,
    cmp_other: Option<usize>,
    cmp_path: String,
    cmp_pw: String,
    cmp_report: Vec<String>,
    editor_open: bool,
    last_ms: Option<u128>,
    shown_rows: usize,
    expanded: std::collections::HashSet<String>,
    col_cache: std::collections::HashMap<String, Vec<(String, String)>>,
    show_detail: bool,
    ac: Option<(String, usize, usize, Vec<(String, u8)>)>,
    ac_sel: usize,
    fonts_state: u8,
    grp_closed: std::collections::HashSet<usize>,
    show_profile: bool,
    prof_col: usize,
    profile: Option<Profile>,
    profile_key: String,
    toolbar: Vec<(u8, bool)>,
    show_toolbar_cfg: bool,
    show_plan: bool,
    plan_lines: Vec<String>,
    plan_sql: String,
    last_title: String,
    show_about: bool,
    ac_hidden_for: Option<String>,
    pending_mode: bool,
    pending: Vec<PendingEdit>,
    show_pending: bool,
    show_bulk: bool,
    bulk_col: usize,
    bulk_val: String,
    bulk_null: bool,
    bulk_all: bool,
    visible_rows: Vec<usize>,
    row_h: f32,
    hidden_cols: std::collections::HashSet<String>,
    pinned: std::collections::HashSet<String>,
    palette_open: bool,
    palette_q: String,
    explorer_filter: String,
    focus_row: Option<usize>,
    detail_buf: Vec<String>,
    detail_src: Vec<String>,
    sort: Option<(usize, bool)>,
    col_filters: Vec<String>,
    view_sig: Vec<String>,
    show_find: bool,
    find_text: String,
    repl_text: String,
    find_case: bool,
    show_design: bool,
    design_table: String,
    design_cols: Vec<(String, String)>,
    design_idx: Vec<(String, bool, bool, String)>,
    design_note: String,
    new_col_name: String,
    new_col_type: String,
    rename_from: String,
    rename_to: String,
    idx_name: String,
    idx_cols: String,
    idx_unique: bool,
    design_confirm: Option<(String, String)>,
    history: Vec<String>,
    snippets: Vec<(String, String)>,
    snippet_name: String,
}

const SQL_WORDS: &[&str] = &[
    "SELECT", "FROM", "WHERE", "INSERT INTO", "VALUES", "UPDATE", "SET", "DELETE FROM", "CREATE TABLE", "DROP TABLE",
    "ALTER TABLE", "ORDER BY", "GROUP BY", "HAVING", "JOIN", "LEFT JOIN", "INNER JOIN", "ON", "AND", "OR", "NOT", "NULL",
    "LIKE", "IN", "BETWEEN", "DISTINCT", "LIMIT", "TOP", "COUNT", "SUM", "AVG", "MIN", "MAX", "AS", "ASC", "DESC",
    "UNION", "CREATE INDEX", "PRIMARY KEY", "INTEGER", "TEXT", "REAL", "VARCHAR", "PRAGMA", "BEGIN", "COMMIT", "ROLLBACK",
];

/// The file name of an Access connection string (the part after Dbq=).
fn access_name(cs: &str) -> String {
    let path = cs.split(';').find(|p| p.to_lowercase().starts_with("dbq=")).map(|p| p[4..].to_string()).unwrap_or_else(|| cs.to_string());
    path.rsplit(['\\', '/']).next().unwrap_or(&path).to_string()
}

/// One row of the left list: optional colour bar, optional database icon, wrapping text.
/// style 0 = table (dark selected row), style 1 = database (orange selected row).
fn list_row(ui: &mut egui::Ui, indent: f32, text: &str, selected: bool, style: u8, lead: Option<egui::Color32>, icon: bool) -> egui::Response {
    let w = ui.available_width();
    let orange = egui::Color32::from_rgb(190, 85, 10);
    let text_color = if selected { if style == 0 { egui::Color32::WHITE } else { orange } } else { ui.visuals().text_color() };
    let pad_l = indent + 8.0 + if lead.is_some() { 12.0 } else { 0.0 } + if icon { 20.0 } else { 0.0 };
    let galley = ui.painter().layout(text.to_string(), egui::FontId::proportional(13.0), text_color, (w - pad_l - 8.0).max(40.0));
    let h = (galley.size().y + 10.0).max(28.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let body = rect.shrink2(egui::vec2(2.0, 1.0));
        if selected {
            p.rect_filled(body, 7.0, if style == 0 { egui::Color32::from_rgb(28, 52, 87) } else { egui::Color32::from_rgb(255, 236, 220) });
        } else if resp.hovered() {
            p.rect_filled(body, 7.0, egui::Color32::from_rgba_unmultiplied(120, 130, 150, 28));
        }
        let mut x = rect.left() + indent + 8.0;
        if let Some(cc) = lead {
            p.rect_filled(egui::Rect::from_center_size(egui::pos2(x + 2.0, rect.center().y), egui::vec2(5.0, 16.0)), 2.0, cc);
            x += 12.0;
        }
        if icon {
            let r = egui::Rect::from_center_size(egui::pos2(x + 6.0, rect.center().y), egui::vec2(12.0, 15.0));
            let st = egui::Stroke::new(1.3_f32, text_color);
            p.rect_stroke(r, 4.0, st, egui::StrokeKind::Inside);
            p.line_segment([egui::pos2(r.left() + 1.0, r.top() + 5.0), egui::pos2(r.right() - 1.0, r.top() + 5.0)], st);
            x += 20.0;
        }
        p.galley(egui::pos2(x, rect.top() + (h - galley.size().y) / 2.0), galley, text_color);
    }
    resp
}

/// 1234567.5 -> 1,234,567.5 (display only)
fn group_digits(s: &str) -> String {
    let t = s.trim();
    if t.parse::<f64>().is_err() || t.contains('e') || t.contains('E') {
        return s.to_string();
    }
    let (neg, rest) = match t.strip_prefix('-') { Some(r) => (true, r), None => (false, t) };
    let (int, frac) = match rest.split_once('.') { Some((a, b)) => (a, Some(b)), None => (rest, None) };
    if int.len() <= 3 || int.starts_with('0') {
        return s.to_string();
    }
    let mut out = String::new();
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 { out.push(','); }
        out.push(ch);
    }
    format!("{}{}{}", if neg { "-" } else { "" }, out, frac.map(|f| format!(".{f}")).unwrap_or_default())
}

/// A friendly type name for the Row detail labels.
fn type_label(desc: &str) -> String {
    let d = desc.to_uppercase();
    if d.is_empty() { return "text".into(); }
    if d.contains("MONEY") || d.contains("CURR") { "currency".into() }
    else if d.contains("MEMO") || d.contains("LONGTEXT") || d.contains("CLOB") { "memo".into() }
    else if ["INT", "REAL", "FLOA", "DOUB", "DEC", "NUM"].iter().any(|k| d.contains(k)) { "number".into() }
    else if d.contains("DATE") || d.contains("TIME") { "date".into() }
    else if d.contains("BIT") || d.contains("BOOL") { "yes/no".into() }
    else { "text".into() }
}

/// One labelled field of the Row detail panel.
fn detail_field(ui: &mut egui::Ui, name: &str, ty: &str, value: &mut String, enabled: bool) {
    ui.label(egui::RichText::new(format!("{name} \u{00B7} {ty}")).small().color(egui::Color32::GRAY));
    let align = if ty == "number" || ty == "currency" { egui::Align::RIGHT } else { egui::Align::LEFT };
    let multi = value.chars().count() > 40 || value.contains('\n');
    let te = if multi { egui::TextEdit::multiline(value).desired_rows(2) } else { egui::TextEdit::singleline(value) };
    ui.add_enabled(enabled, te.hint_text("Empty").horizontal_align(align).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(8, 6)));
    ui.add_space(4.0);
}

/// Where the small settings files live: %APPDATA%\Database4 on Windows, ~/Library/Application Support/Database4
/// on macOS, ~/.config/Database4 (or $XDG_CONFIG_HOME) on Linux.
fn config_dir() -> Option<std::path::PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(std::path::PathBuf::from)?
    } else if cfg!(target_os = "macos") {
        std::path::PathBuf::from(std::env::var_os("HOME")?).join("Library").join("Application Support")
    } else {
        match std::env::var_os("XDG_CONFIG_HOME") {
            Some(x) if !x.is_empty() => std::path::PathBuf::from(x),
            _ => std::path::PathBuf::from(std::env::var_os("HOME")?).join(".config"),
        }
    };
    Some(base.join("Database4"))
}

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "").replace('\t', "\\t")
}
fn unesc(s: &str) -> String {
    let mut o = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() { Some('n') => o.push('\n'), Some('t') => o.push('\t'), Some(x) => o.push(x), None => {} }
        } else { o.push(c); }
    }
    o
}
fn hist_file(name: &str) -> Option<std::path::PathBuf> {
    let mut p = config_dir()?;
    std::fs::create_dir_all(&p).ok()?;
    p.push(name);
    Some(p)
}
fn load_list(p: &Option<std::path::PathBuf>) -> Vec<String> {
    p.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| t.lines().map(|l| l.to_string()).collect()).unwrap_or_default()
}
fn save_list(p: &Option<std::path::PathBuf>, lines: &[String]) {
    if let Some(p) = p { let _ = std::fs::write(p, lines.join("\n")); }
}

impl App {
    fn new(screenshot: Option<String>) -> Self {
        let screenshot_none = screenshot.is_some();
        let mut a = App {
            safety: safeguards::State::default(),
            cancel_reply: None,
            tabs: vec![Tab::default()],
            active: 0,
            conns: vec![],
            active_conn: None,
            session: None,
            tables: vec![],
            sql: "SELECT * FROM sqlite_master;".into(),
            result: QueryResult::default(),
            browse_table: None,
            edit_mode: false,
            search: String::new(),
            selected: Default::default(),
            theme: if screenshot_none { egui::ThemePreference::Light } else { load_theme() },
            theme_applied: false,
            new_row: vec![],
            status: "Ready. Open a database from the toolbar.".into(),
            dialog: Dialog::None,
            path: String::new(),
            password: String::new(),
            server: "localhost".into(),
            database: String::new(),
            user: String::new(),
            windows_auth: cfg!(windows),
            trust_cert: false,
            use_tls: true,
            pending_encrypted: None,
            edit: None,
            screenshot,
            frames: 0,
            shot_requested: false,
            show_help: false,
            help_topic: 0,
            help_tex: Default::default(),
            show_hist: false,
            restore: vec![],
            saved_snap: String::new(),
            zoom: if screenshot_none { 1.15 } else {
                hist_file("zoom.txt").and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| t.trim().parse::<f32>().ok()).unwrap_or(1.15).clamp(0.7, 2.2)
            },
            undo: vec![],
            undo_seq: 0,
            cur_group: None,
            show_copy: false,
            cp_table: String::new(),
            cp_other: None,
            cp_path: String::new(),
            cp_pw: String::new(),
            cp_name: String::new(),
            cp_mode: 0,
            cp_msg: String::new(),
            show_health: false,
            health_report: vec![],
            show_diagram: false,
            diagram: vec![],
            links: vec![],
            confirm_restore: None,
            show_cmp: false,
            cmp_other: None,
            cmp_path: String::new(),
            cmp_pw: String::new(),
            cmp_report: vec![],
            editor_open: true,
            last_ms: None,
            shown_rows: 0,
            expanded: Default::default(),
            col_cache: Default::default(),
            show_detail: false,
            ac: None,
            ac_sel: 0,
            fonts_state: 0,
            grp_closed: Default::default(),
            show_profile: false,
            prof_col: 0,
            profile: None,
            profile_key: String::new(),
            toolbar: Self::load_toolbar(),
            show_toolbar_cfg: false,
            show_plan: false,
            plan_lines: vec![],
            plan_sql: String::new(),
            last_title: String::new(),
            show_about: false,
            ac_hidden_for: None,
            pending_mode: false,
            pending: vec![],
            show_pending: false,
            show_bulk: false,
            bulk_col: 0,
            bulk_val: String::new(),
            bulk_null: false,
            bulk_all: false,
            visible_rows: vec![],
            row_h: 26.0,
            hidden_cols: Default::default(),
            pinned: Default::default(),
            palette_open: false,
            palette_q: String::new(),
            explorer_filter: String::new(),
            focus_row: None,
            detail_buf: vec![],
            detail_src: vec![],
            sort: None,
            col_filters: vec![],
            view_sig: vec![],
            show_find: false,
            find_text: String::new(),
            repl_text: String::new(),
            find_case: false,
            show_design: false,
            design_table: String::new(),
            design_cols: vec![],
            design_idx: vec![],
            design_note: String::new(),
            new_col_name: String::new(),
            new_col_type: String::new(),
            rename_from: String::new(),
            rename_to: String::new(),
            idx_name: String::new(),
            idx_cols: String::new(),
            idx_unique: false,
            design_confirm: None,
            history: if screenshot_none { vec![] } else { load_list(&hist_file("history.txt")).iter().map(|l| unesc(l)).collect() },
            snippets: if screenshot_none { vec![] } else {
                load_list(&hist_file("snippets.txt")).iter().filter_map(|l| l.split_once('\t').map(|(n, s)| (unesc(n), unesc(s)))).collect()
            },
            snippet_name: String::new(),
        };
        if a.screenshot.is_some() {
            a.demo();
        } else {
            a.load_recent();
        }
        a
    }

    fn demo(&mut self) {
        let dir = match tempfile::Builder::new().prefix("db4-demo-").tempdir() {
            Ok(dir) => dir,
            Err(e) => { self.status = format!("Could not create demo: {e}"); return; }
        };
        let p = dir.path().join("db4_demo_sample.db");
        self.safety.demo_dir = Some(dir);
        if let Ok(mut s) = Session::new_sqlite(&p, Some("demo")) {
            if let Err(e) = s.run("CREATE TABLE customers(id INTEGER PRIMARY KEY, name TEXT, city TEXT, balance REAL); \
                INSERT INTO customers(name,city,balance) VALUES('Ada Lovelace','London',120.5),('Alan Turing','Wilmslow',99),('Grace Hopper','New York',310.25),('Linus Torvalds','Portland',-42.75),('Zero Sum','Nowhere',0);\
                CREATE TABLE orders(id INTEGER PRIMARY KEY, customer_id INTEGER, item TEXT);") {
                eprintln!("Demo setup failed: {e}"); self.status = format!("Demo setup failed: {e}");
            }
            drop(s);
            // reopen from the encrypted file to prove the round trip
            match Session::open_sqlite(&p, Some("demo")) {
                Ok(s2) => {
                    self.attach(s2);
                    self.open_table("customers", false);
                    self.new_tab();
                    self.sql = "SELECT name, city FROM customers ORDER BY name;".into();
                    self.run_sql();
                    self.switch_tab(0);
                    if let Some(Ok((c, _))) = self.session.as_mut().map(|s| s.schema("customers")) {
                        self.col_cache.insert("customers".into(), c);
                        self.expanded.insert("customers".into());
                    }
                    self.focus_row = Some(1);
                    #[cfg(feature = "test-hooks")]
                    {
                    match std::env::var("DB4_SHOW").as_deref() {
                        Ok("diagram") => self.open_diagram(),
                        Ok("connect") => { self.dialog = Dialog::SqlServer; self.server = "localhost,1433".into(); self.database = "Sales".into(); }
                        Ok("edit") => { self.edit_mode = true; self.show_detail = true; }
                        Ok("find") => {
                            self.edit_mode = true;
                            self.show_find = true;
                            self.find_text = "on".into();
                            self.repl_text = "ON".into();
                            self.sort = Some((3, true));
                        }
                        Ok("sqlhist") => {
                            self.show_hist = true;
                            self.history = vec!["SELECT name, city FROM customers ORDER BY name;".into(), "SELECT * FROM orders WHERE customer_id = 2;".into(), "SELECT city, COUNT(*) FROM customers GROUP BY city;".into()];
                            self.snippets = vec![("Top balances".into(), "SELECT * FROM customers ORDER BY balance DESC LIMIT 10;".into()), ("Orders per customer".into(), "SELECT customer_id, COUNT(*) FROM orders GROUP BY customer_id;".into())];
                        }
                        Ok("design") => self.open_design(),
                        Ok("polish") => {
                            self.pinned.insert("customers".into());
                            self.view_sig = self.result.cols.clone();
                            self.col_filters = vec![String::new(); self.result.cols.len()];
                            self.col_filters[3] = "o".into();
                            self.hidden_cols.insert("id".into());
                        }
                        Ok("bulk") => {
                            self.edit_mode = true;
                            self.selected.insert(0);
                            self.selected.insert(2);
                            self.duplicate_rows();
                            let dup = self.status.clone();
                            self.selected.insert(0);
                            self.selected.insert(1);
                            self.bulk_col = 3;
                            self.bulk_val = "Paris".into();
                            self.bulk_apply();
                            self.status = format!("{dup} | {}", self.status);
                            self.show_bulk = true;
                        }
                        Ok("pending") | Ok("pendingapply") => {
                            self.edit_mode = true;
                            self.pending_mode = true;
                            let _ = self.set_cell(0, 3, "Paris".into());
                            let _ = self.set_cell(1, 2, "Zed Turing".into());
                            if std::env::var("DB4_SHOW").as_deref() == Ok("pendingapply") {
                                self.apply_pending();
                                let n = self.result.rows[1][2].clone();
                                self.status = format!("{} (row 2 name now: {n}; undo entries: {})", self.status, self.undo.len());
                            } else {
                                self.show_pending = true;
                            }
                        }
                        Ok("format") => {
                            self.sql = sqlfmt::format_sql("select c.name,c.city,o.item from customers c left join orders o on o.customer_id=c.id where c.balance>-5 and c.city like 'L%' and c.id between 1 and 9 order by c.name desc; update customers set city='X',balance=balance+1 where id=2");
                            let a: Vec<char> = "SELECT c.na FROM customers c".chars().collect();
                            let r1 = self.ac_candidates(&a, 9, "na");
                            let b: Vec<char> = "SELECT * FROM cust".chars().collect();
                            let r2 = self.ac_candidates(&b, 14, "cust");
                            let c2: Vec<char> = "SELECT ci FROM customers".chars().collect();
                            let r3 = self.ac_candidates(&c2, 7, "ci");
                            self.status = format!("dot: {:?} | table: {:?} | field: {:?}", r1, r2, r3);
                        }
                        Ok("typing") => {
                            self.sql = "SELECT name, ci FROM customers c\nWHERE balance > 10 AND city LIKE 'L%'  -- big spenders\nORDER BY COUNT(*) DESC;".into();
                            let chars: Vec<char> = self.sql.chars().collect();
                            let mut cands = self.ac_candidates(&chars, 14, "ci");
                            cands.extend(self.ac_candidates(&chars, 14, "c"));
                            cands.dedup();
                            self.ac = Some((self.sql.clone(), 14, 16, cands));
                            self.ac_sel = 1;
                        }
                        Ok("plan") => {
                            if let Some(c) = self.conns.get_mut(0) { c.color = Some(0); }
                            self.sql = "SELECT c.name, o.item FROM customers c JOIN orders o ON o.customer_id = c.id WHERE c.city = 'London' ORDER BY c.name".into();
                            self.explain_plan();
                        }
                        Ok("toolbarcfg") => {
                            if let Some(c) = self.conns.get_mut(0) { c.color = Some(3); }
                            self.toolbar = vec![(4, true), (0, true), (1, true), (3, true), (5, false), (6, true), (7, true), (8, true), (9, true)];
                            self.show_toolbar_cfg = true;
                        }
                        Ok("sidepane") => {
                            for p in ["C:\\Users\\kinob\\OneDrive - MSFT\\Documents\\Craft Anything\\database4\\Master_DB.accdb", "C:\\Users\\kinob\\OneDrive - MSFT\\Documents\\Craft Anything\\database4\\Master_DB.mdb"] {
                                let cs = db::access_connection_string(p, "");
                                self.conns.push(Conn { group: 2, name: access_name(&cs), key: cs.clone(), src: Src::Odbc(cs, false, "Access".into()), color: if p.ends_with("accdb") { Some(5) } else { None } });
                            }
                            if let Some(s) = self.session.as_mut() {
                                let _ = s.run("CREATE TABLE \"a_very_long_table_name_that_should_wrap_nicely_in_the_side_pane\"(x)");
                            }
                            self.refresh_tables();
                        }
                        Ok("profile") => { self.prof_col = 3; self.show_profile = true; }
                        Ok("longnames") => {
                            if let Some(s) = self.session.as_mut() {
                                let _ = s.run("CREATE TABLE \"a_very_long_table_name_that_used_to_make_the_left_panel_grow_too_wide_for_everything_else\"(x)");
                            }
                            self.refresh_tables();
                        }
                        Ok("palette") => { self.palette_open = true; self.palette_q = "des".into(); }
                        Ok("files") => {
                            let f = std::env::temp_dir().join(format!("db4_people_{}.csv", std::process::id()));
                            let _ = std::fs::write(&f, "Name;Age;Score;City\nAda;36;91.5;London\nAlan;41;88;Wilmslow\n\"Grace, H\";85;99.25;New York\n");
                            match net::open_files(&[f]) {
                                Ok(s) => { self.attach(s); self.open_table(&self.tables.first().cloned().unwrap_or_default(), false); }
                                Err(e) => self.status = e,
                            }
                        }
                        Ok("netfail") => {
                            self.open_net_dialog(3);
                            self.server = "127.0.0.1:1".into();
                            let n = db::NetInfo { kind: 3, host: "127.0.0.1".into(), port: 1, db: String::new(), user: "root".into(), pw: String::new(), tls: false };
                            let a = Self::open_src(&Src::Net(n.clone()), None).err().unwrap_or("connected?".into());
                            let n4 = db::NetInfo { kind: 4, ..n };
                            let b = Self::open_src(&Src::Net(n4), None).err().unwrap_or("connected?".into());
                            self.status = format!("MySQL: {a} | PG: {b}");
                        }
                        Ok("help") => { self.show_help = true; self.help_topic = 3; }
                        Ok("encrypt") => { self.dialog = Dialog::SetPassword; }
                        Ok("undo") => {
                            self.edit_mode = true;
                            let a = self.set_cell(0, 2, "Zed".into()).is_ok();
                            let mid = self.result.rows[0][2].clone();
                            self.undo_edit();
                            let end = self.result.rows[0][2].clone();
                            self.status = format!("undo test: edit ok={a}, after edit={mid}, after undo={end}; {}", self.status);
                        }
                        Ok("copy") => {
                            self.cp_table = "customers".into();
                            self.cp_name = "customers_copy".into();
                            self.cp_path = std::env::temp_dir().join(format!("db4_copy_{}.db", std::process::id())).display().to_string();
                            self.show_copy = true;
                            self.cp_msg = self.run_copy();
                            let p = PathBuf::from(&self.cp_path);
                            if let Ok(mut t) = Session::open_sqlite(&p, None) {
                                let n = t.run("SELECT name, balance FROM customers_copy ORDER BY id").map(|r| format!("{:?}", r.rows)).unwrap_or_default();
                                self.cp_msg = format!("{} Target now has: {n}", self.cp_msg);
                            }
                        }
                        Ok("health") => {
                            self.show_health = true;
                            self.run_health("integrity");
                            let mut r = self.health_report.clone();
                            self.run_health("size");
                            r.extend(self.health_report.clone());
                            self.health_report = r;
                        }
                        Ok("compare") => {
                            self.cmp_path = p.display().to_string();
                            self.cmp_pw = "demo".into();
                            self.show_cmp = true;
                            self.run_compare();
                        }
                        _ => {}
                    }
                    }
                }
                Err(e) => self.status = format!("Round trip failed: {e}"),
            }
        }
    }

    fn save_current(&mut self) {
        let t = Tab {
            page_offset: self.safety.offset,
            next_page: self.safety.next_page,
            table: self.browse_table.clone(),
            edit_mode: self.edit_mode,
            sql: self.sql.clone(),
            result: std::mem::take(&mut self.result),
            selected: std::mem::take(&mut self.selected),
            search: std::mem::take(&mut self.search),
        };
        if self.active < self.tabs.len() {
            self.tabs[self.active] = t;
        }
    }
    fn load_tab(&mut self, i: usize) {
        let t = std::mem::take(&mut self.tabs[i]);
        self.safety.offset = t.page_offset;
        self.safety.next_page = t.next_page;
        self.browse_table = t.table;
        self.edit_mode = t.edit_mode;
        self.sql = t.sql;
        self.result = t.result;
        self.selected = t.selected;
        self.search = t.search;
        self.edit = None;
        self.active = i;
    }
    fn switch_tab(&mut self, i: usize) {
        if !self.changes_guard() { return; }
        if i != self.active && i < self.tabs.len() {
            self.save_current();
            self.load_tab(i);
        }
    }
    fn new_tab(&mut self) {
        if !self.changes_guard() { return; }
        self.save_current();
        self.tabs.push(Tab::default());
        let i = self.tabs.len() - 1;
        self.load_tab(i);
    }
    fn close_tab(&mut self, i: usize) {
        if !self.changes_guard() { return; }
        if self.tabs.len() <= 1 {
            return;
        }
        if i == self.active {
            self.tabs.remove(i);
            let n = i.min(self.tabs.len() - 1);
            self.load_tab(n);
        } else {
            self.save_current();
            self.tabs.remove(i);
            let a = if i < self.active { self.active - 1 } else { self.active };
            self.load_tab(a);
        }
    }
    fn open_table(&mut self, t: &str, edit: bool) {
        if !self.changes_guard() { return; }
        if self.browse_table.as_deref() != Some(t) {
            if let Some(j) = self.tabs.iter().enumerate().position(|(k, tb)| k != self.active && tb.table.as_deref() == Some(t)) {
                self.switch_tab(j);
            } else if self.browse_table.is_some() || !self.result.cols.is_empty() {
                self.new_tab();
            }
        }
        self.edit_mode = edit;
        self.browse(t);
    }
    /// Open a stored connection. Err("ENCRYPTED") means a password is needed.
    fn open_src(src: &Src, pw: Option<&str>) -> Result<Session, String> {
        match src {
            Src::Sqlite(p) => Session::open_sqlite(p, pw),
            Src::Odbc(cs, ss, label) => Session::open_odbc(cs.clone(), *ss, label.clone()),
            Src::Net(n) => {
                let mut n = n.clone();
                if let Some(p) = pw { n.pw = p.to_string(); }
                if n.kind == 3 { net::open_mysql(&n) } else { net::open_pg(&n) }
            }
            Src::Files(f) => net::open_files(f),
        }
    }

    fn reconnect(&mut self, i: usize) {
        if !self.changes_guard() { return; }
        let c = self.conns[i].clone();
        match c.src {
            Src::Sqlite(p) => self.open_sqlite(p, None),
            Src::Net(n) if n.pw.is_empty() => {
                // passwords are never stored: ask again
                self.server = if (n.kind == 3 && n.port == 3306) || (n.kind == 4 && n.port == 5432) { n.host.clone() } else { format!("{}:{}", n.host, n.port) };
                self.database = n.db.clone();
                self.user = n.user.clone();
                self.password.clear();
                self.use_tls = n.tls;
                self.status.clear();
                self.dialog = if n.kind == 3 { Dialog::MySql } else { Dialog::Postgres };
            }
            src => match Self::open_src(&src, None) {
                Ok(s) => self.attach(s),
                Err(e) => self.status = format!("Error: {e}"),
            },
        }
    }

    fn attach(&mut self, mut s: Session) {
        if !self.changes_guard() { return; }
        s.backup_before_write = self.safety.backup;
        let (group, name, key, src) = if !s.files.is_empty() {
            (
                5,
                s.files.iter().map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()).collect::<Vec<_>>().join(", "),
                format!("files:{}", s.files.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("|")),
                Src::Files(s.files.clone()),
            )
        } else if let Some(n) = &s.net {
            (
                n.kind as usize,
                format!("{}{}", n.host, if n.db.is_empty() { String::new() } else { format!("/{}", n.db) }),
                format!("{}://{}@{}:{}/{}", n.kind, n.user, n.host, n.port, n.db),
                Src::Net(n.clone()),
            )
        } else { match &s.kind {
            db::Kind::Sqlite { path, .. } => (
                0,
                path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                path.display().to_string(),
                Src::Sqlite(path.clone()),
            ),
            db::Kind::Odbc { cs, sqlserver } => (
                if *sqlserver { 1 } else { 2 },
                if *sqlserver { s.label.splitn(2, " - ").nth(1).unwrap_or("").to_string() } else { access_name(cs) },
                cs.clone(),
                Src::Odbc(cs.clone(), *sqlserver, s.label.clone()),
            ),
            _ => (0, String::new(), String::new(), Src::Files(vec![])),
        } };
        let idx = match self.conns.iter().position(|c| c.key == key) {
            Some(i) => i,
            None => {
                if self.conns.len() >= 15 {
                    self.conns.remove(0);
                    if let Some(a) = &mut self.active_conn {
                        *a = a.saturating_sub(1);
                    }
                }
                self.conns.push(Conn { group, name, key, src, color: None });
                self.conns.len() - 1
            }
        };
        self.active_conn = Some(idx);
        self.tabs = vec![Tab::default()];
        self.active = 0;
        self.search.clear();
        self.edit_mode = false;
        self.sql = if s.is_sqlite() { "SELECT * FROM sqlite_master;".into() } else { String::new() };
        self.status = if s.files.is_empty() { format!("Connected: {}", s.label) } else { format!("Opened {} as tables. Changes stay in memory; use Export rows to save, or copy a table into a SQLite file.", s.label) };
        self.tables = s.list_tables().unwrap_or_default();
        self.session = Some(s);
        self.expanded.clear();
        self.col_cache.clear();
        self.undo.clear();
        self.focus_row = None;
        self.result = QueryResult::default();
        self.browse_table = None;
        let restore = std::mem::take(&mut self.restore);
        for t in restore {
            if self.tables.contains(&t) {
                self.open_table(&t, false);
            }
        }
    }

    fn open_design(&mut self) {
        let Some(t) = self.browse_table.clone() else {
            self.status = "Open a table first (click it in the list), then choose Design table.".into();
            return;
        };
        self.design_table = t;
        self.new_col_type = match self.session.as_ref().map(|s| s.engine()) { Some(1) => "NVARCHAR(255)", Some(2) => "TEXT(255)", Some(3) => "VARCHAR(255)", _ => "TEXT" }.into();
        self.new_col_name.clear();
        self.rename_from.clear();
        self.rename_to.clear();
        self.idx_name.clear();
        self.idx_cols.clear();
        self.design_confirm = None;
        self.show_design = true;
        self.refresh_design();
    }

    fn refresh_design(&mut self) {
        let t = self.design_table.clone();
        let res = self.session.as_mut().map(|s| s.schema(&t));
        match res {
            Some(Ok((c, i))) => {
                self.design_cols = c;
                self.design_idx = i;
            }
            Some(Err(e)) => self.design_note = format!("Error: {e}"),
            None => {}
        }
    }

    fn design_exec(&mut self, sql: String) {
        let res = self.session.as_mut().map(|s| s.run(&sql));
        self.design_note = match res {
            Some(Ok(_)) => format!("Done: {sql}"),
            Some(Err(e)) => format!("Error: {e}"),
            None => "Not connected.".into(),
        };
        self.refresh_design();
        self.refresh_tables();
        self.undo.clear();
        self.col_cache.clear();
        let open: Vec<String> = self.expanded.iter().cloned().collect();
        for t in open {
            if let Some(Ok((c, _))) = self.session.as_mut().map(|s| s.schema(&t)) {
                self.col_cache.insert(t, c);
            }
        }
        let t = self.design_table.clone();
        if self.tables.contains(&t) {
            let edit = self.edit_mode;
            self.browse(&t);
            self.edit_mode = edit;
        }
    }

    /// Remember recent databases and the open tables, so the next start can pick up where this one ended.
    fn save_session(&mut self) {
        if self.screenshot.is_some() {
            return;
        }
        let Some(ai) = self.active_conn else { return };
        let mut tables: Vec<String> = vec![];
        for (k, t) in self.tabs.iter().enumerate() {
            let name = if k == self.active { &self.browse_table } else { &t.table };
            if let Some(n) = name {
                tables.push(n.clone());
            }
        }
        let snap = format!("{}\n{}\n{}\n{:?}", self.conns.len(), self.conns[ai].key, tables.join("\t"), self.conns.iter().map(|c| c.color).collect::<Vec<_>>());
        if snap == self.saved_snap {
            return;
        }
        self.saved_snap = snap;
        let lines: Vec<String> = self
            .conns
            .iter()
            .filter(|c| !(c.group == 1 && c.key.to_lowercase().contains("password=")))
            .filter_map(|c| (match &c.src {
                Src::Sqlite(_) => Some(format!("{}\t{}\t{}\t", c.group, esc(&c.name), esc(&c.key))),
                Src::Net(n) => Some(format!("{}\t{}\t{}\t{}", c.group, esc(&c.name), esc(&c.key), esc(&format!("{}|{}|{}|{}|{}", n.host, n.port, n.db, n.user, n.tls)))),
                Src::Files(f) => Some(format!("{}\t{}\t{}\t{}", c.group, esc(&c.name), esc(&c.key), esc(&f.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("|")))),
                Src::Odbc(cs, _, label) => {
                    let cs = db_safety::redact_connection_string(cs);
                    Some(format!("{}\t{}\t{}\t{}", c.group, esc(&c.name), esc(&cs), esc(label)))
                }
            }).map(|l| format!("{l}\t{}", c.color.map(|x| x as i32).unwrap_or(-1))))
            .collect();
        save_list(&hist_file("recent.txt"), &lines);
        let identity = match &self.conns[ai].src {
            Src::Odbc(_, _, _) => format!("odbc:{}:{}", self.conns[ai].group, self.conns[ai].name),
            _ => self.conns[ai].key.clone(),
        };
        let last = format!("{}\n{}", esc(&identity), tables.iter().map(|t| esc(t)).collect::<Vec<_>>().join("\t"));
        if let Some(p) = hist_file("last.txt") {
            let _ = std::fs::write(p, last);
        }
    }

    fn load_recent(&mut self) {
        for l in load_list(&hist_file("recent.txt")) {
            let f: Vec<&str> = l.split('\t').collect();
            if f.len() < 4 {
                continue;
            }
            let group: usize = f[0].parse().unwrap_or(0);
            let (mut name, key, label) = (unesc(f[1]), unesc(f[2]), unesc(f[3]));
            if group == 2 {
                name = access_name(&key);
            }
            let src = match group {
                0 => Src::Sqlite(PathBuf::from(&key)),
                3 | 4 => {
                    let p: Vec<&str> = label.split('|').collect();
                    if p.len() < 5 { continue; }
                    Src::Net(db::NetInfo { kind: group as u8, host: p[0].into(), port: p[1].parse().unwrap_or(0), db: p[2].into(), user: p[3].into(), pw: String::new(), tls: p[4] == "true" })
                }
                5 => Src::Files(label.split('|').filter(|s| !s.is_empty()).map(PathBuf::from).collect()),
                _ => Src::Odbc(key.clone(), group == 1, label),
            };
            let color = f.get(4).and_then(|x| x.parse::<i32>().ok()).filter(|x| *x >= 0 && *x < 6).map(|x| x as usize);
            self.conns.push(Conn { group, name, key, src, color });
        }
        if let Some(t) = hist_file("last.txt").and_then(|p| std::fs::read_to_string(p).ok()) {
            let mut it = t.splitn(2, '\n');
            let key = unesc(it.next().unwrap_or(""));
            let tabs: Vec<String> = it.next().unwrap_or("").split('\t').filter(|s| !s.is_empty()).map(unesc).collect();
            if let Some(i) = self.conns.iter().position(|c| match &c.src { Src::Odbc(_, _, _) => format!("odbc:{}:{}", c.group, c.name) == key, _ => c.key == key }) {
                if matches!(&self.conns[i].src, Src::Sqlite(p) if !p.exists()) || matches!(&self.conns[i].src, Src::Files(f) if f.iter().any(|p| !p.exists())) {
                    self.status = "The last database file was not found.".into();
                    return;
                }
                if matches!(&self.conns[i].src, Src::Net(_)) {
                    return; // network logins need a password: leave it to the user
                }
                self.restore = tabs;
                self.reconnect(i);
            }
        }
    }

    fn refresh_tables(&mut self) {
        if let Some(s) = &self.session {
            self.tables = s.list_tables().unwrap_or_default();
        }
    }

    fn browse(&mut self, t: &str) {
        if let Some(s) = &mut self.session {
            let sql = s.browse_sql(t);
            self.sql = sql.clone();
            let t0 = std::time::Instant::now();
            let res = s.run(&sql);
            self.last_ms = Some(t0.elapsed().as_millis());
            match res {
                Ok(r) => {
                    self.status = format!("{}: {}", t, r.message);
                    if !self.col_cache.contains_key(t) {
                        if let Ok((c, _)) = s.schema(t) {
                            self.col_cache.insert(t.to_string(), c);
                        }
                    }
                    self.result = r;
                    self.selected.clear();
                    self.browse_table = Some(t.to_string());
                }
                Err(e) => self.status = format!("Error: {e}"),
            }
        }
    }

    fn run_sql(&mut self) {
        let t = self.sql.trim().to_string();
        if !t.is_empty() {
            self.history.retain(|h| *h != t);
            self.history.insert(0, t);
            self.history.truncate(100);
            save_list(&hist_file("history.txt"), &self.history.iter().map(|h| esc(h)).collect::<Vec<_>>());
        }
        if let Some(s) = &mut self.session {
            let sql = self.sql.clone();
            let t0 = std::time::Instant::now();
            let res = s.run(&sql);
            self.last_ms = Some(t0.elapsed().as_millis());
            match res {
                Ok(r) => {
                    self.status = r.message.clone();
                    self.result = r;
                    self.selected.clear();
                    self.browse_table = None;
                }
                Err(e) => self.status = format!("Error: {e}"),
            }
        }
        self.refresh_tables();
    }

    fn open_sqlite(&mut self, path: PathBuf, pw: Option<String>) {
        if !self.changes_guard() { return; }
        match Session::open_sqlite(&path, pw.as_deref()) {
            Ok(s) => {
                self.pending_encrypted = None;
                self.dialog = Dialog::None;
                self.attach(s);
            }
            Err(e) if e == "ENCRYPTED" => {
                self.pending_encrypted = Some(path);
                self.password.clear();
                self.status = "This database is encrypted. Enter its password.".into();
            }
            Err(e) => {
                self.status = format!("Error: {e}");
                if pw.is_some() {
                    self.pending_encrypted = Some(path);
                }
            }
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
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
                ui.label(format!("{n} matching cell(s); matches are highlighted in the grid."));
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
                            }
                        });
                    }
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.idx_name).hint_text("index name").desired_width(140.0));
                        ui.add(egui::TextEdit::singleline(&mut self.idx_cols).hint_text("columns, comma separated").desired_width(190.0));
                        ui.checkbox(&mut self.idx_unique, "Unique");
                        if ui.button("Create index").clicked() && !self.idx_name.trim().is_empty() && !self.idx_cols.trim().is_empty() {
                            let cols = self.idx_cols.split(',').map(|c| qi(c.trim())).collect::<Vec<_>>().join(", ");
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
            if ask.is_some() {
                self.design_confirm = ask;
            }
            if let Some(sql) = run {
                self.design_exec(sql);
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
                    match Self::open_src(&Src::Net(n), None) {
                        Ok(s) => {
                            self.dialog = Dialog::None;
                            self.attach(s);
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
                                ui.text_edit_singleline(&mut self.server);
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

    /// Headers and rows to copy/export: the shown rows, or only the ticked ones. The hidden rowid column is left out.
    fn data_view(&self, only_selected: bool) -> (Vec<String>, Vec<Vec<String>>) {
        let skip = if self.session.as_ref().map(|s| s.is_sqlite()).unwrap_or(false) && self.browse_table.is_some() { 1 } else { 0 };
        let needle = self.search.to_lowercase();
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

    fn copy_data(&mut self, ctx: &egui::Context, only_selected: bool) {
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

    fn export_data(&mut self, only_selected: bool) {
        let (cols, rows) = self.data_view(only_selected);
        if only_selected && rows.is_empty() {
            self.status = "Tick the rows you want first (checkbox at the left of each row).".into();
            return;
        }
        let name = self.browse_table.clone().unwrap_or_else(|| "query".into());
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
    fn paste_rows(&mut self) {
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
    fn import_file(&mut self) {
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

    fn import_grid(&mut self, mut grid: Vec<Vec<String>>) {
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
    fn set_cell(&mut self, r: usize, c: usize, v: String) -> Result<(), String> {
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
    fn undo_edit(&mut self) {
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

    fn count_matches(&self) -> usize {
        if self.find_text.is_empty() { return 0; }
        let first = if self.session.as_ref().map(|s| s.is_sqlite()).unwrap_or(false) { 1 } else { 0 };
        let f = if self.find_case { self.find_text.clone() } else { self.find_text.to_lowercase() };
        self.result.rows.iter().flat_map(|r| r.iter().skip(first)).filter(|v| *v != "NULL" && (if self.find_case { v.contains(&f) } else { v.to_lowercase().contains(&f) })).count()
    }

    fn replace_all(&mut self) {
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

    fn grid(&mut self, ui: &mut egui::Ui) {        use egui_extras::{Column, TableBuilder};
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
        let needle = self.search.to_lowercase();
        let cf: Vec<String> = self.col_filters.iter().map(|f| f.to_lowercase()).collect();
        let mut visible: Vec<usize> = (0..self.result.rows.len())
            .filter(|&i| {
                let r = &self.result.rows[i];
                (needle.is_empty() || r.iter().any(|v| v.to_lowercase().contains(&needle)))
                    && cf.iter().enumerate().all(|(c, f)| f.is_empty() || r[c].to_lowercase().contains(f))
            })
            .collect();
        if let Some((sc, asc)) = self.sort {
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
        let mut new_focus: Option<usize> = None;
        let mut open_detail = false;
        let cur_sort = self.sort;
        let rows = visible.len();
        self.shown_rows = rows;
        self.visible_rows = visible.clone();
        egui::ScrollArea::horizontal().show(ui, |ui| {
            TableBuilder::new(ui)
                .striped(true)
                .resizable(true)
                .column(Column::exact(24.0))
                .columns(Column::initial(120.0).at_least(40.0), vis_cols.len())
                .column(Column::exact(28.0))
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
                                    .on_hover_text("Click to sort. Right-click for more.");
                                r.context_menu(|ui| {
                                    if ui.button("Sort ascending").clicked() { new_sort = Some(Some((ci, true))); ui.close_menu(); }
                                    if ui.button("Sort descending").clicked() { new_sort = Some(Some((ci, false))); ui.close_menu(); }
                                    if ui.button("Clear sort").clicked() { new_sort = Some(None); ui.close_menu(); }
                                    ui.separator();
                                    if ui.button("Profile this column...").clicked() { prof_req = Some(ci); ui.close_menu(); }
                                    if ui.button("Hide this column").clicked() { hide_col = Some(c.clone()); ui.close_menu(); }
                                    if ui.button("Show all columns").clicked() { show_all_cols = true; ui.close_menu(); }
                                });
                                if r.clicked() {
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
                                    ui.add(egui::TextEdit::singleline(&mut self.col_filters[ci]).hint_text(egui::RichText::new("filter").color(egui::Color32::from_rgb(140, 165, 200))).desired_width(f32::INFINITY));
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
            self.sort = ns;
        }
        if let Some(h) = hide_col { self.hidden_cols.insert(h); }
        if let Some(pc) = prof_req { self.prof_col = pc; self.show_profile = true; }
        if show_all_cols { self.hidden_cols.clear(); }
        if let Some(i) = clear_filter { self.col_filters[i].clear(); }
        if clear_search { self.search.clear(); }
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
    fn ui_all(&mut self, ctx: &egui::Context) {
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
                    if ui.button("Customize toolbar...").clicked() { self.show_toolbar_cfg = true; ui.close_menu(); }
                    if ui.button("Command palette (Ctrl+K)").clicked() { self.palette_open = true; self.palette_q.clear(); ui.close_menu(); }
                });
                ui.menu_button("Data", |ui| {
                    if ui.button("Import CSV / Excel...").clicked() { self.import_file(); ui.close_menu(); }
                    if ui.button("Export rows (Excel, CSV, JSON)...").clicked() { self.export_data(false); ui.close_menu(); }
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
                    if ui.button("Export rows (Excel, CSV, JSON)...").clicked() { self.export_data(false); ui.close_menu(); }
                    if ui.button("Import CSV / Excel...").clicked() { self.import_file(); ui.close_menu(); }
                    if ui.button("Design table (columns, indexes)...").clicked() { self.open_design(); ui.close_menu(); }
                    ui.separator();
                    if ui.button("Backup database...").clicked() { self.backup_db(); ui.close_menu(); }
                    if ui.button("Restore from backup...").clicked() { self.restore_pick(); ui.close_menu(); }
                    if ui.button("Compare with another database...").clicked() { self.show_cmp = true; ui.close_menu(); }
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
                                    let shown = match self.conns.get(ai).map(|c| &c.src) {
                                        Some(Src::Sqlite(p)) => p.display().to_string(),
                                        Some(Src::Files(f)) => f.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", "),
                                        _ => s.label.splitn(2, " - ").nth(1).unwrap_or(&s.label).to_string(),
                                    };
                                    ui.add(egui::Label::new(egui::RichText::new(shown).color(textc)).truncate());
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
                            if seg(ui, "Edit", self.edit_mode) { self.edit_mode = true; self.status = "Editing: double-click a cell, use Add row or the x button.".into(); }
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
                                    if ui.button("Save rows as Excel / CSV / JSON...").clicked() { self.export_data(false); ui.close_menu(); }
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
                        ui.add_space(6.0);
                        ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("\u{1F50D}  Search rows").desired_width(230.0).margin(egui::Margin::symmetric(8, 5)));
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
                    ui.label(format!("Rows: {} of {}", self.shown_rows, self.result.rows.len()));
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
                    ui.label(format!("{:.0}%", self.zoom / 1.15 * 100.0));
                    ui.scope(|ui| {
                        ui.visuals_mut().selection.bg_fill = egui::Color32::from_rgb(232, 112, 30);
                        ui.visuals_mut().widgets.inactive.bg_fill = egui::Color32::from_rgb(232, 112, 30);
                        let mut z = self.zoom;
                        if ui.add(egui::Slider::new(&mut z, 0.7..=2.2).show_value(false).step_by(0.05)).on_hover_text("Text size (Ctrl + mouse wheel)").changed() {
                            self.zoom = z;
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
                                let resp = list_row(ui, 14.0, t, sel, 0, None, false);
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
                                if resp.clicked() {
                                    clicked = Some((t.clone(), false));
                                }
                                resp.context_menu(|ui| {
                                    if ui.button("View (read-only)").clicked() {
                                        clicked = Some((t.clone(), false));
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
            });            if let Some((i, col)) = tag_set {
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
            let mut copy_row = false;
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
                        }
                        let first = if self.session.as_ref().map(|s| s.is_sqlite()).unwrap_or(false) { 1 } else { 0 };
                        let editable = self.edit_mode && self.browse_table.is_some();
                        let title = self.detail_src.get(first).cloned().unwrap_or_default();
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new("ROW DETAIL").small().strong().color(egui::Color32::GRAY));
                                ui.label(egui::RichText::new(if title == "NULL" { format!("Row {}", r + 1) } else { title }).strong().size(16.0));
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                                if ui.button("\u{00D7}").on_hover_text("Close").clicked() { close_detail = true; }
                            });
                        });
                        ui.separator();
                        let types: Vec<String> = (0..ncols).map(|c| {
                            let name = &self.result.cols[c];
                            let d = self.browse_table.as_ref().and_then(|t| self.col_cache.get(t)).and_then(|cc| cc.iter().find(|(n, _)| n.eq_ignore_ascii_case(name))).map(|(_, d)| d.clone()).unwrap_or_default();
                            type_label(&d)
                        }).collect();
                        let cols = self.result.cols.clone();
                        let avail = (ui.available_height() - 64.0).max(80.0);
                        egui::ScrollArea::vertical().max_height(avail).auto_shrink([false, false]).show(ui, |ui| {
                            let short = |v: &String| v.chars().count() <= 12 && !v.contains('\n');
                            let mut c = first;
                            while c < ncols {
                                let pair = c + 1 < ncols && short(&self.detail_buf[c]) && short(&self.detail_buf[c + 1]);
                                if pair {
                                    let (b1, b2) = self.detail_buf.split_at_mut(c + 1);
                                    ui.columns(2, |cs| {
                                        detail_field(&mut cs[0], &cols[c], &types[c], &mut b1[c], editable);
                                        detail_field(&mut cs[1], &cols[c + 1], &types[c + 1], &mut b2[0], editable);
                                    });
                                    c += 2;
                                } else {
                                    let mut v = std::mem::take(&mut self.detail_buf[c]);
                                    detail_field(ui, &cols[c], &types[c], &mut v, editable);
                                    self.detail_buf[c] = v;
                                    c += 1;
                                }
                            }
                        });
                        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                            ui.horizontal(|ui| {
                                let w = (ui.available_width() - 8.0) / 2.0;
                                if ui.add_sized([w, 28.0], egui::Button::new("Copy row")).clicked() { copy_row = true; }
                                if ui.add_sized([w, 28.0], egui::Button::new("Export row")).clicked() { export_row = Some(r); }
                            });
                            if editable {
                                ui.horizontal(|ui| {
                                    if ui.button("Save changes").clicked() {
                                        for c in first..ncols {
                                            let orig = if self.detail_src[c] == "NULL" { "" } else { self.detail_src[c].as_str() };
                                            if self.detail_buf[c] != orig {
                                                apply.push((r, c, self.detail_buf[c].clone()));
                                            }
                                        }
                                    }
                                    if ui.button("Undo typing").clicked() {
                                        self.detail_buf = self.detail_src.iter().map(|v| if v == "NULL" { String::new() } else { v.clone() }).collect();
                                    }
                                });
                            }
                        });
                        if copy_row {
                            let mut t = cols[first..].join("\t");
                            t += "\r\n";
                            t += &self.detail_src[first..].iter().map(|v| if v == "NULL" { String::new() } else { tsv_escape(v) }).collect::<Vec<_>>().join("\t");
                            ctx.copy_text(t);
                            self.status = "Row copied (paste into Excel with Ctrl+V).".into();
                        }
                    }
                }
            });
            if close_detail { self.show_detail = false; }
            if let Some(r) = export_row {
                self.selected.clear();
                self.selected.insert(r);
                self.export_data(true);
            }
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
                    let sel = i == self.active;
                    let can_close = !pinned && self.tabs.len() > 1;
                    let tcol = if sel { ui.visuals().strong_text_color() } else { egui::Color32::from_gray(110) };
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
                    if ui.button(egui::RichText::new("\u{25B6}  Run F5").strong()).clicked() { self.run_sql(); }
                });
                if ui.button("Explain").on_hover_text("Show how the database will run this SQL (plan view)").clicked() { self.explain_plan(); }
                if ui.button("Format").on_hover_text("Tidy the SQL: capital keywords, one clause per line (Ctrl+Shift+F)").clicked() { self.sql = sqlfmt::format_sql(&self.sql); }
                if ui.button("History / Snippets").clicked() { self.show_hist = !self.show_hist; }
                if ui.button("Save snippet").on_hover_text("Save the SQL under a name").clicked() { self.show_hist = true; }
                if ui.add(egui::Button::new("Hide editor").frame(false)).on_hover_text("Give all the room to the results").clicked() { self.editor_open = false; }
            });
            let id = ui.make_persistent_id("sql_editor");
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
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _f: &mut eframe::Frame) {
        self.ui_all(ctx);
        let title = match &self.session { Some(s) => format!("DB Manager -R  -  {}", s.label), None => "DB Manager -R".to_string() };
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
        if self.show_about {
            let mut open = true;
            egui::Window::new("About").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
                ui.heading("DB Manager -R");
                ui.label("A light database manager for SQLite (including encrypted files), Microsoft Access, SQL Server, MySQL / MariaDB, PostgreSQL and CSV / Excel files.");
                ui.weak("Press F1 for the help documentation.");
            });
            self.show_about = open;
        }
        self.dialogs(ctx);
        self.tool_windows(ctx);
        self.safety_windows(ctx);
        self.save_session();
        if let Some(path) = self.screenshot.clone() {
            self.frames += 1;
            ctx.request_repaint();
            if self.frames >= 120 && !self.shot_requested {
                self.shot_requested = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            }
            let img = ctx.input(|i| {
                i.raw.events.iter().find_map(|e| match e {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
            });
            if let Some(img) = img {
                let [w, h] = img.size;
                let mut bytes = Vec::with_capacity(w * h * 4);
                for p in &img.pixels {
                    bytes.extend_from_slice(&p.to_array());
                }
                if let Err(e) = image::save_buffer(&path, &bytes, w as u32, h as u32, image::ColorType::Rgba8) {
                    eprintln!("Screenshot could not be saved: {e}");
                    std::process::exit(1);
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

fn main() -> eframe::Result {
    // the program has no console: keep the reason of a crash in a small file
    std::panic::set_hook(Box::new(|info| {
        let _ = std::fs::write(std::env::temp_dir().join("db4_crash.txt"), info.to_string());
    }));
    let args: Vec<String> = std::env::args().collect();
    // Microsoft's Access driver is usually 32-bit; a 64-bit copy of this program cannot see it.
    // If we are 64-bit and a 32-bit build sits next to us, run that one instead.
    #[cfg(windows)]
    {
        if cfg!(target_pointer_width = "64") && std::env::var_os("DB4_RELAUNCHED").is_none() {
            if let Ok(me) = std::env::current_exe() {
                let mut cands = vec![];
                for anc in me.ancestors().skip(1).take(4) {
                    for prof in ["debug", "release"] {
                        cands.push(anc.join("i686-pc-windows-gnu").join(prof).join("database4_rs.exe"));
                    }
                }
                if let Some(c) = cands.into_iter().find(|c| c.exists()) {
                    if let Ok(mut ch) = std::process::Command::new(c).args(&args[1..]).env("DB4_RELAUNCHED", "1").spawn() {
                        let _ = ch.wait();
                        return Ok(());
                    }
                }
            }
        }
    }
    if let Some(i) = args.iter().position(|a| a == "--probe") {
        // diagnostic: open a file and list its tables
        let p = args.get(i + 1).cloned().unwrap_or_default();
        let pw = args.get(i + 2).cloned();
        let ext = p.to_lowercase();
        let r = if ext.ends_with(".mdb") || ext.ends_with(".accdb") {
            Session::open_odbc(db::access_connection_string(&p, pw.as_deref().unwrap_or("")), false, "Access".into())
        } else {
            Session::open_sqlite(std::path::Path::new(&p), pw.as_deref())
        };
        match r {
            Ok(mut s) => {
                let t = s.list_tables().unwrap_or_default();
                println!("OK {} tables: {:?}", s.label, t);
                if let Some(f) = t.get(3).or(t.first()) {
                    if pw.as_deref() == Some("selftest-edit") {
                        let sql = s.browse_sql(f);
                        let r = s.run(&sql).unwrap();
                        let first = r.cols[0].clone();
                        let vals: Vec<String> = r.kinds.iter().map(|k| match k {0=>"ZZ".to_string(),1=>"1".to_string(),_=>String::new()}).collect(); println!("add: {:?}", s.odbc_insert(f, &r.cols, &r.kinds, &vals)); let _ = &first;
                        let r2 = s.run(&sql).unwrap();
                        println!("rows {} -> {}", r.rows.len(), r2.rows.len());
                        let last = r2.rows.iter().rev().find(|x| x[0] == "ZZ").cloned().unwrap_or(r2.rows[0].clone());
                        println!("update: {:?}", s.odbc_update(f, &r2.cols, &r2.kinds, &last, 0, "ZZTEST"));
                        let r3 = s.run(&sql).unwrap();
                        println!("has ZZTEST: {}", r3.rows.iter().any(|x| x[0] == "ZZTEST"));
                        let z = r3.rows.iter().find(|x| x[0] == "ZZTEST").cloned().unwrap_or(last);
                        println!("delete: {:?}", s.odbc_delete(f, &r3.cols, &r3.kinds, &z));
                        println!("kinds {:?}", &r3.kinds[..6.min(r3.kinds.len())]);
                    }
                    let sql = s.browse_sql(f);
                    match s.run(&sql) {
                        Ok(r) => println!("{}: {} cols, {} rows; first row {:?}", f, r.cols.len(), r.rows.len(), r.rows.first()),
                        Err(e) => println!("browse ERR {e}"),
                    }
                }
            }
            Err(e) => println!("ERR {e}"),
        }
        return Ok(());
    }
    let shot = args.iter().position(|a| a == "--screenshot").and_then(|i| args.get(i + 1).cloned());
    let mut vp = egui::ViewportBuilder::default().with_inner_size([1280.0, 760.0]).with_title("DB Manager -R");
    if shot.is_some() {
        vp = vp.with_active(false);
        #[cfg(windows)]
        { vp = vp.with_window_level(egui::WindowLevel::AlwaysOnBottom); }
    }
    let opts = eframe::NativeOptions { viewport: vp, ..Default::default() };
    #[cfg(target_os = "macos")]
    let opts = if shot.is_some() {
        eframe::NativeOptions {
            event_loop_builder: Some(Box::new(|builder| {
                use winit::platform::macos::EventLoopBuilderExtMacOS;
                builder.with_activate_ignoring_other_apps(false);
            })),
            ..opts
        }
    } else { opts };
    eframe::run_native("DB Manager -R", opts, Box::new(move |_cc| Ok(Box::new(App::new(shot.clone())))))
}





fn theme_file() -> Option<std::path::PathBuf> {
    let mut p = config_dir()?;
    std::fs::create_dir_all(&p).ok()?;
    p.push("theme.txt");
    Some(p)
}

fn load_theme() -> egui::ThemePreference {
    match theme_file().and_then(|p| std::fs::read_to_string(p).ok()).as_deref().map(str::trim) {
        Some("light") => egui::ThemePreference::Light,
        Some("dark") => egui::ThemePreference::Dark,
        _ => egui::ThemePreference::Light,
    }
}

fn save_theme(t: egui::ThemePreference) {
    if let Some(p) = theme_file() {
        let _ = std::fs::write(p, match t {
            egui::ThemePreference::Light => "light",
            egui::ThemePreference::Dark => "dark",
            _ => "system",
        });
    }
}


fn json_str(s: &str) -> String {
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

fn parse_csv(text: &str) -> Vec<Vec<String>> {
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

fn read_excel(path: &std::path::Path) -> Result<Vec<Vec<String>>, String> {
    use calamine::{open_workbook_auto, Reader};
    let mut wb = open_workbook_auto(path).map_err(|e| e.to_string())?;
    let name = wb.sheet_names().first().cloned().ok_or("The workbook has no sheets.")?;
    let range = wb.worksheet_range(&name).map_err(|e| e.to_string())?;
    Ok(range.rows().map(|r| r.iter().map(|c| c.to_string()).collect()).collect())
}

fn tsv_escape(s: &str) -> String {
    if s.contains(['\t', '\n', '\r', '"']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn csv_escape(s: &str) -> String {
    if s.contains([',', '\n', '\r', '"']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn parse_tsv(text: &str) -> Vec<Vec<String>> {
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

fn write_xlsx(path: &std::path::Path, name: &str, cols: &[String], rows: &[Vec<String>]) -> Result<(), String> {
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tsv_roundtrip_and_xlsx() {
        let g = parse_tsv("a\tb\r\n1\t\"x\ty\"\r\n2\t3");
        assert_eq!(g, vec![vec!["a", "b"], vec!["1", "x\ty"], vec!["2", "3"]]);
        let p = std::env::temp_dir().join("db4_test.xlsx");
        write_xlsx(&p, "t", &["a".into(), "b".into()], &[vec!["1".into(), "x".into()]]).unwrap();
        assert!(std::fs::metadata(&p).unwrap().len() > 1000);
    }
}




impl App {
    /// The database file on disk (SQLite or Access), when there is one.
    fn db_file(&self) -> Option<PathBuf> {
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

    fn backup_db(&mut self) {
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

    fn restore_pick(&mut self) {
        if self.db_file().is_none() {
            self.status = "Restore works for SQLite and Access files. Open one first.".into();
            return;
        }
        if let Some(f) = rfd::FileDialog::new().pick_file() {
            self.confirm_restore = Some(f);
        }
    }

    fn restore_now(&mut self, backup: PathBuf) {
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

    fn open_diagram(&mut self) {
        let Some(s) = self.session.as_mut() else {
            self.status = "Connect to a database first.".into();
            return;
        };
        match tools::load_diagram(s) {
            Ok((d, l)) => {
                self.diagram = d;
                self.links = l;
                self.show_diagram = true;
            }
            Err(e) => self.status = format!("Diagram failed: {e}"),
        }
    }

    fn run_compare(&mut self) {
        let other = if !self.cmp_path.trim().is_empty() {
            let pw = if self.cmp_pw.is_empty() { None } else { Some(self.cmp_pw.as_str()) };
            Session::open_sqlite(std::path::Path::new(self.cmp_path.trim()), pw)
        } else if let Some(i) = self.cmp_other {
            Self::open_src(&self.conns[i].src, if self.cmp_pw.is_empty() { None } else { Some(self.cmp_pw.as_str()) })
        } else {
            Err("Choose the second database first.".into())
        };
        let mut b = match other {
            Ok(b) => b,
            Err(e) if e == "ENCRYPTED" => {
                self.cmp_report = vec!["The second database is encrypted: type its password and compare again.".into()];
                return;
            }
            Err(e) => {
                self.cmp_report = vec![format!("Could not open the second database: {e}")];
                return;
            }
        };
        let Some(a) = self.session.as_mut() else {
            self.cmp_report = vec!["Connect to the first database first.".into()];
            return;
        };
        let (na, nb) = (a.label.clone(), b.label.clone());
        self.cmp_report = tools::compare(a, &mut b, &na, &nb);
    }

    fn tool_windows(&mut self, ctx: &egui::Context) {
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
                self.cp_msg = self.run_copy();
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
                self.run_health(a);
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
}

impl App {
    fn run_copy(&mut self) -> String {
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

    fn run_health(&mut self, action: &str) {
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

impl App {
    fn open_net_dialog(&mut self, kind: u8) {
        self.server = "localhost".into();
        self.database.clear();
        self.user = if kind == 3 { "root".into() } else { "postgres".into() };
        self.password.clear();
        self.use_tls = true;
        self.status.clear();
        self.dialog = if kind == 3 { Dialog::MySql } else { Dialog::Postgres };
    }

    fn open_files_dialog(&mut self) {
        let Some(files) = rfd::FileDialog::new().add_filter("CSV or Excel", &["csv", "txt", "tsv", "xlsx", "xls", "xlsm", "xlsb", "ods"]).pick_files() else { return };
        match net::open_files(&files) {
            Ok(s) => self.attach(s),
            Err(e) => self.status = format!("Could not open the file(s): {e}"),
        }
    }
}

impl App {
    /// Tab menu actions: 0 pin/unpin, 1 duplicate, 2 move left, 3 move right, 4 close others.
    fn tab_op(&mut self, action: u8, i: usize, title: String) {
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

    fn palette_items(&self) -> Vec<(String, String)> {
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

    fn run_command(&mut self, ctx: &egui::Context, id: &str) {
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
            "export" => self.export_data(false),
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

    fn palette_window(&mut self, ctx: &egui::Context) {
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
}
impl App {
    /// Rows to act on: the ticked rows, otherwise the clicked row.
    fn target_rows(&self) -> Vec<usize> {
        let mut rows: Vec<usize> = self.selected.iter().copied().filter(|r| *r < self.result.rows.len()).collect();
        if rows.is_empty() {
            if let Some(f) = self.focus_row.filter(|r| *r < self.result.rows.len()) {
                rows.push(f);
            }
        }
        rows
    }

    fn duplicate_rows(&mut self) {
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

    fn bulk_apply(&mut self) {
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

    fn bulk_window(&mut self, ctx: &egui::Context) {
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
}
impl App {
    fn apply_pending(&mut self) {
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

    fn discard_pending(&mut self) {
        let n = self.pending.len();
        self.pending.clear();
        if let Some(t) = self.browse_table.clone() {
            let edit = self.edit_mode;
            self.browse(&t);
            self.edit_mode = edit;
        }
        self.status = format!("Discarded {n} pending change(s).");
    }

    fn pending_window(&mut self, ctx: &egui::Context) {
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
}

impl App {
    /// Load (once) the columns of a table so they can be suggested.
    fn ensure_cols(&mut self, t: &str) {
        if self.col_cache.contains_key(t) {
            return;
        }
        let cols = self.session.as_mut().and_then(|s| s.schema(t).ok()).map(|x| x.0).unwrap_or_default();
        self.col_cache.insert(t.to_string(), cols);
    }

    /// Suggestions for the word being typed: (text, kind) with kind 1 table, 2 field, 0 SQL word.
    fn ac_candidates(&mut self, chars: &[char], start: usize, prefix: &str) -> Vec<(String, u8)> {
        let p = prefix.to_lowercase();
        let text: String = chars.iter().collect();
        let words: Vec<String> = text.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).map(|w| w.to_string()).collect();
        let table_of = |name: &str, tables: &[String]| tables.iter().find(|t| t.eq_ignore_ascii_case(name)).cloned();
        let all_tables = self.tables.clone();
        // tables used in the query and tables open in tabs
        let mut used: Vec<String> = vec![];
        for t in self.tabs.iter().enumerate().filter_map(|(k, tb)| if k == self.active { self.browse_table.clone() } else { tb.table.clone() }) {
            if !used.contains(&t) { used.push(t); }
        }
        for w in &words {
            if let Some(t) = table_of(w, &all_tables) {
                if !used.contains(&t) { used.push(t); }
            }
        }
        let mut out: Vec<(String, u8)> = vec![];
        // after "name." only the fields of that table (or of the table an alias stands for)
        if start > 0 && chars[start - 1] == '.' {
            let mut q_end = start - 1;
            let mut q_start = q_end;
            while q_start > 0 && (chars[q_start - 1].is_alphanumeric() || chars[q_start - 1] == '_') {
                q_start -= 1;
            }
            let qual: String = chars[q_start..q_end].iter().collect();
            q_end = 0;
            let _ = q_end;
            let mut target = table_of(&qual, &all_tables);
            if target.is_none() {
                for i in 0..words.len() {
                    if let Some(t) = table_of(&words[i], &all_tables) {
                        let alias = if words.get(i + 1).map(|w| w.eq_ignore_ascii_case("as")).unwrap_or(false) { words.get(i + 2) } else { words.get(i + 1) };
                        if alias.map(|a| a.eq_ignore_ascii_case(&qual)).unwrap_or(false) { target = Some(t); break; }
                    }
                }
            }
            if let Some(t) = target {
                self.ensure_cols(&t);
                if let Some(cols) = self.col_cache.get(&t) {
                    for (n, _) in cols {
                        if n.to_lowercase().starts_with(&p) { out.push((n.clone(), 2)); }
                    }
                }
            }
            out.truncate(14);
            return out;
        }
        for t in used.clone() {
            self.ensure_cols(&t);
            if let Some(cols) = self.col_cache.get(&t) {
                for (n, _) in cols {
                    if n.to_lowercase().starts_with(&p) && n.to_lowercase() != p { out.push((n.clone(), 2)); }
                }
            }
        }
        for t in used.iter().chain(all_tables.iter()) {
            if t.to_lowercase().starts_with(&p) && t.to_lowercase() != p { out.push((t.clone(), 1)); }
        }
        for k in SQL_WORDS {
            if k.to_lowercase().starts_with(&p) && k.to_lowercase() != p { out.push((k.to_string(), 0)); }
        }
        let mut seen = std::collections::HashSet::new();
        out.retain(|(n, _)| seen.insert(n.to_lowercase()));
        out.truncate(14);
        out
    }
}

impl App {
    fn load_toolbar() -> Vec<(u8, bool)> {
        let default: Vec<(u8, bool)> = vec![(0, true), (1, true), (3, true), (4, true), (5, true), (7, true), (6, true), (8, false), (9, false)];
        let Some(t) = hist_file("toolbar.txt").and_then(|p| std::fs::read_to_string(p).ok()) else { return default };
        let mut v: Vec<(u8, bool)> = t.split(',').filter_map(|x| { let (a, b) = x.trim().split_once(':')?; Some((a.parse().ok()?, b == "1")) }).filter(|(a, _)| TOOL_ITEMS.iter().any(|t| t.0 == *a)).collect();
        for d in &default {
            if !v.iter().any(|x| x.0 == d.0) { v.push(*d); }
        }
        v
    }

    fn save_toolbar(&self) {
        if self.screenshot.is_some() { return; }
        if let Some(p) = hist_file("toolbar.txt") {
            let _ = std::fs::write(p, self.toolbar.iter().map(|(a, b)| format!("{a}:{}", if *b { 1 } else { 0 })).collect::<Vec<_>>().join(","));
        }
    }

    fn toolbar_window(&mut self, ctx: &egui::Context) {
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

    /// Ask the database how it would run the SQL in the editor (first statement).
    fn explain_plan(&mut self) {
        let sql = self.sql.trim().trim_end_matches(';').split(';').next().unwrap_or("").trim().to_string();
        if sql.is_empty() {
            self.status = "Type a query in the SQL editor first.".into();
            return;
        }
        let Some(s) = self.session.as_mut() else {
            self.status = "Connect to a database first.".into();
            return;
        };
        let mut lines: Vec<String> = vec![];
        match s.engine() {
            0 => match s.run(&format!("EXPLAIN QUERY PLAN {sql}")) {
                Ok(r) => {
                    let mut depth: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
                    for row in &r.rows {
                        if row.len() < 4 { continue; }
                        let d = depth.get(&row[1]).map(|d| d + 1).unwrap_or(0);
                        depth.insert(row[0].clone(), d);
                        lines.push(format!("{}{}", "    ".repeat(d), row[3]));
                    }
                }
                Err(e) => lines.push(format!("Error: {e}")),
            },
            1 => match crate::tds::plan_text(match &s.kind { db::Kind::Odbc { cs, .. } => cs, _ => "" }, &sql) {
                Ok(l) => lines = l,
                Err(e) => lines.push(format!("Error: {e}")),
            },
            2 => lines.push("The plan view is not available for Microsoft Access.".into()),
            e => {
                let q = if e == 3 { format!("EXPLAIN FORMAT=TREE {sql}") } else { format!("EXPLAIN {sql}") };
                let res = s.run(&q).or_else(|_| s.run(&format!("EXPLAIN {sql}")));
                match res {
                    Ok(r) => {
                        if r.cols.len() == 1 {
                            for row in &r.rows { for l in row[0].lines() { lines.push(l.to_string()); } }
                        } else {
                            lines.push(r.cols.join(" | "));
                            for row in &r.rows { lines.push(row.join(" | ")); }
                        }
                    }
                    Err(er) => lines.push(format!("Error: {er}")),
                }
            }
        }
        self.plan_lines = lines;
        self.plan_sql = sql;
        self.show_plan = true;
    }

    fn plan_window(&mut self, ctx: &egui::Context) {
        if !self.show_plan {
            return;
        }
        let mut open = true;
        egui::Window::new("Query plan").open(&mut open).default_width(640.0).show(ctx, |ui| {
            ui.label(egui::RichText::new(&self.plan_sql).monospace().weak());
            ui.separator();
            let is_scan = |l: &str| {
                let u = l.to_uppercase();
                (u.contains("SCAN") && !u.contains("INDEX") && !u.contains("COVERING")) || u.contains("TABLE SCAN") || u.contains("SEQ SCAN") || u.contains("TYPE: ALL") || u.contains(" ALL ")
            };
            let is_idx = |l: &str| {
                let u = l.to_uppercase();
                u.contains("INDEX") || u.contains("SEARCH") || u.contains("SEEK") || u.contains("PRIMARY KEY")
            };
            let scans = self.plan_lines.iter().filter(|l| is_scan(l)).count();
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for l in &self.plan_lines {
                    let col = if is_scan(l) { egui::Color32::from_rgb(200, 110, 20) } else if is_idx(l) { egui::Color32::from_rgb(40, 140, 80) } else { ui.visuals().text_color() };
                    ui.label(egui::RichText::new(l).monospace().color(col));
                }
            });
            ui.separator();
            if scans > 0 {
                ui.colored_label(egui::Color32::from_rgb(200, 110, 20), format!("{scans} step(s) read a whole table (orange). An index on the columns used in WHERE / JOIN can make this faster."));
            } else if !self.plan_lines.is_empty() {
                ui.colored_label(egui::Color32::from_rgb(40, 140, 80), "No full-table reads found. Green steps use an index.");
            }
            if ui.button("Copy plan").clicked() {
                ctx.copy_text(self.plan_lines.join("\r\n"));
            }
        });
        self.show_plan = open;
    }
}
impl App {
    fn compute_profile(&self, c: usize) -> Option<Profile> {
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
        Some(Profile { col: self.result.cols[c].clone(), total, nulls, blanks, distinct, numeric, min, max, avg, min_len, max_len, top })
    }

    fn profile_window(&mut self, ctx: &egui::Context) {
        if !self.show_profile {
            return;
        }
        let key = format!("{}|{}|{}|{:?}", self.browse_table.clone().unwrap_or_default(), self.prof_col, self.result.rows.len(), self.result.cols);
        if key != self.profile_key {
            self.profile = self.compute_profile(self.prof_col);
            self.profile_key = key;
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
            let Some(p) = &self.profile else { return };
            ui.weak(format!("Based on the {} rows loaded in the grid.", p.total));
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
                } else {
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
impl App {
    fn disconnect(&mut self) {
        if !self.changes_guard() { return; }
        self.session = None;
        self.tables.clear();
        self.active_conn = None;
        self.tabs = vec![Tab::default()];
        self.active = 0;
        self.result = QueryResult::default();
        self.browse_table = None;
        self.selected.clear();
        self.pending.clear();
        self.undo.clear();
        self.focus_row = None;
        self.edit_mode = false;
        self.status = "Disconnected.".into();
    }
}
