//! The application state: tabs, connections, settings and the App struct.

use crate::*;


#[derive(PartialEq, Clone, Copy)]
pub(crate) enum Dialog {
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
pub(crate) struct UndoEntry {
    pub(crate) group: u64,
    pub(crate) table: String,
    pub(crate) col: usize,
    pub(crate) cols: Vec<String>,
    pub(crate) kinds: Vec<u8>,
    pub(crate) before_row: Vec<String>,
    pub(crate) old: String,
    pub(crate) new: String,
}

pub(crate) struct PendingEdit {
    pub(crate) table: String,
    pub(crate) r: usize,
    pub(crate) c: usize,
    pub(crate) cols: Vec<String>,
    pub(crate) kinds: Vec<u8>,
    pub(crate) before_row: Vec<String>,
    pub(crate) old: String,
    pub(crate) new: String,
}

pub(crate) struct Profile {
    pub(crate) col: String,
    pub(crate) total: usize,
    pub(crate) nulls: usize,
    pub(crate) blanks: usize,
    pub(crate) distinct: usize,
    pub(crate) numeric: bool,
    pub(crate) min: String,
    pub(crate) max: String,
    pub(crate) avg: Option<f64>,
    pub(crate) min_len: usize,
    pub(crate) max_len: usize,
    pub(crate) top: Vec<(String, usize)>,
    pub(crate) scope: String,
}

#[derive(Default, Clone)]
pub(crate) struct Tab {
    pub(crate) page_offset: usize,
    pub(crate) next_page: bool,
    pub(crate) table: Option<String>,
    pub(crate) edit_mode: bool,
    pub(crate) sql: String,
    pub(crate) result: QueryResult,
    pub(crate) selected: std::collections::BTreeSet<usize>,
    pub(crate) search: String,
    pub(crate) bv: paging::BView,
    pub(crate) ss: script_ui::ScriptState,
}

#[derive(Clone)]
pub(crate) enum Src {
    Sqlite(PathBuf),
    Odbc(String, bool, String),
    Net(db::NetInfo),
    Files(Vec<PathBuf>),
}

#[derive(Clone)]
pub(crate) struct Conn {
    pub(crate) group: usize, // 0 SQLite, 1 SQL Server, 2 Access, 3 MySQL, 4 PostgreSQL, 5 CSV / Excel
    pub(crate) name: String,
    pub(crate) key: String,
    pub(crate) src: Src,
    pub(crate) color: Option<usize>,
    pub(crate) env: u8,
    pub(crate) ro: bool,
}

pub(crate) const GROUP_NAMES: [&str; 6] = ["SQLite", "SQL Server", "Access", "MySQL / MariaDB", "PostgreSQL", "CSV / Excel"];
pub(crate) const GROUP_COLORS: [egui::Color32; 6] = [
    egui::Color32::from_rgb(0, 122, 160),
    egui::Color32::from_rgb(70, 80, 160),
    egui::Color32::from_rgb(190, 40, 40),
    egui::Color32::from_rgb(210, 120, 20),
    egui::Color32::from_rgb(50, 100, 170),
    egui::Color32::from_rgb(40, 140, 80),
];

pub(crate) const TAGS: [(&str, [u8; 3]); 6] = [
    ("Red (production)", [200, 50, 50]),
    ("Orange", [225, 135, 30]),
    ("Yellow", [205, 175, 20]),
    ("Green", [50, 160, 80]),
    ("Blue", [50, 110, 200]),
    ("Purple", [140, 80, 190]),
];

pub(crate) fn tag_color(i: usize) -> egui::Color32 {
    let c = TAGS[i.min(5)].1;
    egui::Color32::from_rgb(c[0], c[1], c[2])
}

pub(crate) const TOOL_ITEMS: [(u8, &str); 9] = [
    (0, "Add row"), (1, "Rows menu (duplicate, set column, review)"), (3, "Undo"), (4, "Find / replace"),
    (5, "Design table"), (6, "Export menu"), (7, "Import menu"), (8, "Explain plan"), (9, "Format SQL"),
];

pub(crate) struct App {
    pub(crate) safety: safeguards::State,
    pub(crate) bv: paging::BView,
    pub(crate) ss: script_ui::ScriptState,
    pub(crate) sui: script_ui::Ui,
    pub(crate) extra: browse_ui::Extra,
    pub(crate) cancel_reply: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    pub(crate) tabs: Vec<Tab>,
    pub(crate) active: usize,
    pub(crate) conns: Vec<Conn>,
    pub(crate) active_conn: Option<usize>,
    pub(crate) session: Option<Session>,
    pub(crate) tables: Vec<String>,
    pub(crate) sql: String,
    pub(crate) result: QueryResult,
    pub(crate) browse_table: Option<String>,
    pub(crate) edit_mode: bool,
    pub(crate) search: String,
    pub(crate) selected: std::collections::BTreeSet<usize>,
    pub(crate) theme: egui::ThemePreference,
    pub(crate) theme_applied: bool,
    pub(crate) new_row: Vec<String>,
    pub(crate) status: String,
    pub(crate) dialog: Dialog,
    // dialog fields
    pub(crate) path: String,
    pub(crate) password: String,
    pub(crate) server: String,
    pub(crate) database: String,
    pub(crate) user: String,
    pub(crate) windows_auth: bool,
    pub(crate) trust_cert: bool,
    pub(crate) use_tls: bool,
    pub(crate) pending_encrypted: Option<PathBuf>,
    /// a large encrypted file waiting for Open / Cancel: path, password, file MB, memory MB
    pub(crate) pending_large: Option<(PathBuf, Option<String>, u64, u64)>,
    pub(crate) edit: Option<(usize, usize, String)>,
    pub(crate) screenshot: Option<String>,
    pub(crate) frames: u32,
    pub(crate) shot_requested: bool,
    pub(crate) show_help: bool,
    pub(crate) help_topic: usize,
    pub(crate) help_tex: std::collections::HashMap<&'static str, egui::TextureHandle>,
    pub(crate) show_hist: bool,
    pub(crate) restore: Vec<String>,
    pub(crate) saved_snap: String,
    pub(crate) zoom: f32,
    /// the slider value while the mouse is still dragging (the size changes when it is let go)
    pub(crate) zoom_drag: Option<f32>,
    pub(crate) undo: Vec<UndoEntry>,
    pub(crate) undo_seq: u64,
    pub(crate) cur_group: Option<u64>,
    pub(crate) show_copy: bool,
    pub(crate) cp_table: String,
    pub(crate) cp_other: Option<usize>,
    pub(crate) cp_path: String,
    pub(crate) cp_pw: String,
    pub(crate) cp_name: String,
    pub(crate) cp_mode: u8,
    pub(crate) cp_msg: String,
    pub(crate) show_health: bool,
    pub(crate) health_report: Vec<String>,
    pub(crate) show_diagram: bool,
    pub(crate) diagram: Vec<tools::DTable>,
    pub(crate) links: tools::Links,
    pub(crate) confirm_restore: Option<PathBuf>,
    pub(crate) show_cmp: bool,
    pub(crate) cmp_other: Option<usize>,
    pub(crate) cmp_path: String,
    pub(crate) cmp_pw: String,
    pub(crate) cmp_report: Vec<String>,
    pub(crate) editor_open: bool,
    pub(crate) last_ms: Option<u128>,
    pub(crate) shown_rows: usize,
    pub(crate) expanded: std::collections::HashSet<String>,
    pub(crate) col_cache: std::collections::HashMap<String, Vec<(String, String)>>,
    pub(crate) show_detail: bool,
    pub(crate) ac: Option<(String, usize, usize, Vec<(String, u8)>)>,
    pub(crate) ac_sel: usize,
    pub(crate) fonts_state: u8,
    pub(crate) grp_closed: std::collections::HashSet<usize>,
    pub(crate) show_profile: bool,
    pub(crate) prof_col: usize,
    pub(crate) profile: Option<Profile>,
    pub(crate) profile_key: String,
    pub(crate) toolbar: Vec<(u8, bool)>,
    pub(crate) show_toolbar_cfg: bool,
    pub(crate) show_plan: bool,
    pub(crate) plan_lines: Vec<String>,
    pub(crate) plan_sql: String,
    pub(crate) last_title: String,
    pub(crate) show_about: bool,
    pub(crate) ac_hidden_for: Option<String>,
    pub(crate) pending_mode: bool,
    pub(crate) pending: Vec<PendingEdit>,
    pub(crate) show_pending: bool,
    pub(crate) show_bulk: bool,
    pub(crate) bulk_col: usize,
    pub(crate) bulk_val: String,
    pub(crate) bulk_null: bool,
    pub(crate) bulk_all: bool,
    pub(crate) visible_rows: Vec<usize>,
    pub(crate) row_h: f32,
    pub(crate) hidden_cols: std::collections::HashSet<String>,
    pub(crate) pinned: std::collections::HashSet<String>,
    pub(crate) palette_open: bool,
    pub(crate) palette_q: String,
    pub(crate) explorer_filter: String,
    pub(crate) focus_row: Option<usize>,
    pub(crate) detail_buf: Vec<String>,
    pub(crate) dcmp: crate::app::compare_data::State,
    pub(crate) vault: crate::secrets::Vault,
    pub(crate) remember_pw: bool,
    pub(crate) sec_open: bool,
    pub(crate) recall_prompt: Option<(Option<usize>, String)>,
    pub(crate) ch: crate::app::chart_ui::State,
    pub(crate) act: crate::app::activity_ui::State,
    pub(crate) sout: crate::app::script_out::State,
    pub(crate) detail_layout: crate::detail::Layout,
    pub(crate) detail_layout_key: String,
    pub(crate) detail_layouts: std::collections::HashMap<String, String>,
    pub(crate) detail_fields_open: bool,
    pub(crate) detail_filter: String,
    pub(crate) detail_sel: Option<String>,
    pub(crate) detail_warned: bool,
    pub(crate) export_row_dlg: Option<usize>,
    pub(crate) export_include_hidden: bool,
    pub(crate) scroll_to: Option<usize>,
    pub(crate) detail_src: Vec<String>,
    pub(crate) sort: Option<(usize, bool)>,
    pub(crate) col_filters: Vec<String>,
    pub(crate) view_sig: Vec<String>,
    pub(crate) show_find: bool,
    pub(crate) find_text: String,
    pub(crate) repl_text: String,
    pub(crate) find_case: bool,
    pub(crate) show_design: bool,
    pub(crate) design_table: String,
    pub(crate) design_cols: Vec<(String, String)>,
    pub(crate) design_idx: Vec<(String, bool, bool, String)>,
    pub(crate) design_note: String,
    pub(crate) new_col_name: String,
    pub(crate) new_col_type: String,
    pub(crate) rename_from: String,
    pub(crate) rename_to: String,
    pub(crate) idx_name: String,
    pub(crate) idx_cols: String,
    pub(crate) idx_unique: bool,
    pub(crate) design_confirm: Option<(String, String)>,
    pub(crate) history: Vec<String>,
    pub(crate) snippets: Vec<(String, String)>,
    pub(crate) snippet_name: String,
}

pub(crate) const SQL_WORDS: &[&str] = &[
    "SELECT", "FROM", "WHERE", "INSERT INTO", "VALUES", "UPDATE", "SET", "DELETE FROM", "CREATE TABLE", "DROP TABLE",
    "ALTER TABLE", "ORDER BY", "GROUP BY", "HAVING", "JOIN", "LEFT JOIN", "INNER JOIN", "ON", "AND", "OR", "NOT", "NULL",
    "LIKE", "IN", "BETWEEN", "DISTINCT", "LIMIT", "TOP", "COUNT", "SUM", "AVG", "MIN", "MAX", "AS", "ASC", "DESC",
    "UNION", "CREATE INDEX", "PRIMARY KEY", "INTEGER", "TEXT", "REAL", "VARCHAR", "PRAGMA", "BEGIN", "COMMIT", "ROLLBACK",
];

/// The file name of an Access connection string (the part after Dbq=).
pub(crate) fn access_name(cs: &str) -> String {
    let path = cs.split(';').find(|p| p.to_lowercase().starts_with("dbq=")).map(|p| p[4..].to_string()).unwrap_or_else(|| cs.to_string());
    path.rsplit(['\\', '/']).next().unwrap_or(&path).to_string()
}

/// One row of the left list: optional colour bar, optional database icon, wrapping text.
/// style 0 = table (dark selected row), style 1 = database (orange selected row).
pub(crate) fn list_row(ui: &mut egui::Ui, indent: f32, text: &str, selected: bool, style: u8, lead: Option<egui::Color32>, icon: bool) -> egui::Response {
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
pub(crate) fn group_digits(s: &str) -> String {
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
pub(crate) fn type_label(desc: &str) -> String {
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
pub(crate) fn detail_field(ui: &mut egui::Ui, name: &str, ty: &str, value: &mut String, enabled: bool) {
    ui.label(egui::RichText::new(format!("{name} \u{00B7} {ty}")).small().color(egui::Color32::GRAY));
    let align = if ty == "number" || ty == "currency" { egui::Align::RIGHT } else { egui::Align::LEFT };
    let multi = value.chars().count() > 40 || value.contains('\n');
    let te = if multi { egui::TextEdit::multiline(value).desired_rows(2) } else { egui::TextEdit::singleline(value) };
    ui.add_enabled(enabled, te.hint_text("Empty").horizontal_align(align).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(8, 6)));
    ui.add_space(4.0);
}

/// Where the small settings files live: %APPDATA%\Database4 on Windows, ~/Library/Application Support/Database4
/// on macOS, ~/.config/Database4 (or $XDG_CONFIG_HOME) on Linux.
pub(crate) fn config_dir() -> Option<std::path::PathBuf> {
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

pub(crate) fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "").replace('\t', "\\t")
}
pub(crate) fn unesc(s: &str) -> String {
    let mut o = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() { Some('n') => o.push('\n'), Some('t') => o.push('\t'), Some(x) => o.push(x), None => {} }
        } else { o.push(c); }
    }
    o
}
pub(crate) fn hist_file(name: &str) -> Option<std::path::PathBuf> {
    let mut p = config_dir()?;
    std::fs::create_dir_all(&p).ok()?;
    p.push(name);
    Some(p)
}
pub(crate) fn load_list(p: &Option<std::path::PathBuf>) -> Vec<String> {
    p.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| t.lines().map(|l| l.to_string()).collect()).unwrap_or_default()
}
pub(crate) fn save_list(p: &Option<std::path::PathBuf>, lines: &[String]) {
    if let Some(p) = p { let _ = std::fs::write(p, lines.join("\n")); }
}

impl App {
    pub(crate) fn new(screenshot: Option<String>) -> Self {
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
            pending_large: None,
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
            zoom_drag: None,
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
            bv: Default::default(),
            ss: Default::default(),
            sui: Default::default(),
            extra: browse_ui::Extra { exp_bom: true, ..Default::default() },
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
            dcmp: Default::default(),
            vault: crate::secrets::Vault::new(Box::new(crate::secrets::OsStore), hist_file("saved_secrets.txt")),
            remember_pw: false,
            sec_open: false,
            recall_prompt: None,
            ch: Default::default(),
            act: Default::default(),
            sout: Default::default(),
            detail_layout: Default::default(),
            detail_layout_key: String::new(),
            detail_layouts: load_list(&hist_file("detail_layouts.txt")).iter().filter_map(|l| l.split_once(char::from(9u8)).map(|(k, v)| (unesc(k), unesc(v)))).collect(),
            detail_fields_open: false,
            detail_filter: String::new(),
            detail_sel: None,
            detail_warned: false,
            export_row_dlg: None,
            export_include_hidden: false,
            scroll_to: None,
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

    pub(crate) fn save_current(&mut self) {
        let t = Tab {
            page_offset: self.safety.offset,
            next_page: self.safety.next_page,
            table: self.browse_table.clone(),
            edit_mode: self.edit_mode,
            sql: self.sql.clone(),
            result: std::mem::take(&mut self.result),
            selected: std::mem::take(&mut self.selected),
            search: std::mem::take(&mut self.search),
            bv: std::mem::take(&mut self.bv),
            ss: std::mem::take(&mut self.ss),
        };
        if self.active < self.tabs.len() {
            self.tabs[self.active] = t;
        }
    }
    pub(crate) fn load_tab(&mut self, i: usize) {
        let t = std::mem::take(&mut self.tabs[i]);
        self.safety.offset = t.page_offset;
        self.safety.next_page = t.next_page;
        self.browse_table = t.table;
        self.edit_mode = t.edit_mode;
        self.sql = t.sql;
        self.result = t.result;
        self.selected = t.selected;
        self.search = t.search;
        self.bv = t.bv;
        self.ss = t.ss;
        self.col_filters.clear();
        self.edit = None;
        self.active = i;
    }
    pub(crate) fn switch_tab(&mut self, i: usize) {
        if !self.changes_guard_with(false) { return; }
        if i != self.active && i < self.tabs.len() {
            self.save_current();
            self.load_tab(i);
        }
    }
    pub(crate) fn new_tab(&mut self) {
        if !self.changes_guard_with(false) { return; }
        self.save_current();
        self.tabs.push(Tab::default());
        let i = self.tabs.len() - 1;
        self.load_tab(i);
    }
    pub(crate) fn close_tab(&mut self, i: usize) {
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
    /// Remember recent databases and the open tables, so the next start can pick up where this one ended.
    pub(crate) fn save_session(&mut self) {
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
        let snap = format!("{}\n{}\n{}\n{:?}", self.conns.len(), self.conns[ai].key, tables.join("\t"), self.conns.iter().map(|c| (c.color, c.env, c.ro)).collect::<Vec<_>>());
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
            }).map(|l| format!("{l}	{}	{}	{}", c.color.map(|x| x as i32).unwrap_or(-1), c.env, if c.ro { 1 } else { 0 })))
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

    pub(crate) fn load_recent(&mut self) {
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
            let env = f.get(5).and_then(|x| x.parse::<u8>().ok()).filter(|x| *x <= 2).unwrap_or(0);
            let ro = f.get(6).map(|x| *x == "1").unwrap_or(false);
            let color = if color.is_none() && env == 2 && f.get(4).map(|x| *x == "-1").unwrap_or(false) && false { Some(0) } else { color };
            self.conns.push(Conn { group, name, key, src, color, env, ro });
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

    pub(crate) fn refresh_tables(&mut self) {
        if let Some(s) = &self.session {
            self.tables = s.list_tables().unwrap_or_default();
        }
    }

    pub(crate) fn disconnect(&mut self) {
        if !self.changes_guard() { return; }
        self.session = None;
        self.tables.clear();
        self.active_conn = None;
        self.bv = Default::default();
        self.ss.ts.close();
        self.ss = Default::default();
        self.sui.unlocked.clear();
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

/// A value from `settings.txt` (one `key=value` per line), kept next to the history files.
pub(crate) fn settings_get(key: &str) -> Option<String> {
    let t = std::fs::read_to_string(hist_file("settings.txt")?).ok()?;
    t.lines().find_map(|l| l.trim().strip_prefix(key)?.strip_prefix('=').map(|v| v.trim().to_string()))
}

/// Change one setting and keep the others.
pub(crate) fn settings_set(key: &str, value: &str) {
    let Some(p) = hist_file("settings.txt") else { return };
    let old = std::fs::read_to_string(&p).unwrap_or_default();
    let mut lines: Vec<String> = old.lines().filter(|l| !l.trim().starts_with(&format!("{key}="))).map(|l| l.to_string()).collect();
    lines.push(format!("{key}={value}"));
    let _ = std::fs::write(p, lines.join("\n"));
}
