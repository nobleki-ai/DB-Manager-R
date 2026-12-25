//! Opening, reconnecting and attaching connections.

use crate::*;

impl App {
    pub(crate) fn open_table(&mut self, t: &str, edit: bool) {
        if !self.changes_guard() { return; }
        if self.browse_table.as_deref() != Some(t) {
            if let Some(j) = self.tabs.iter().enumerate().position(|(k, tb)| k != self.active && tb.table.as_deref() == Some(t)) {
                self.switch_tab(j);
            } else if self.browse_table.is_some() || !self.result.cols.is_empty() {
                self.new_tab();
            }
        }
        self.edit_mode = edit && self.edit_allowed();
        self.browse(t);
    }
    /// Open a stored connection. Err("ENCRYPTED") means a password is needed.
    pub(crate) fn open_src(src: &Src, pw: Option<&str>) -> Result<Session, String> {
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

    pub(crate) fn reconnect(&mut self, i: usize) {
        if !self.changes_guard() { return; }
        let c = self.conns[i].clone();
        match c.src {
            Src::Sqlite(p) => self.open_sqlite(p, None),
            Src::Net(n) if n.pw.is_empty() => {
                // a remembered password (Production asks once per session)
                let secret_id = Self::net_secret_id(&n);
                if let Some(pw) = self.recall_for(&secret_id, Some(i)) {
                    let mut n2 = n.clone();
                    n2.pw = pw;
                    match Self::open_src(&Src::Net(n2), None) {
                        Ok(s) => { self.attach(s); return; }
                        Err(e) => self.status = format!("Error (remembered password): {e}"),
                    }
                } else if self.recall_prompt.is_some() { return; }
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

    pub(crate) fn attach(&mut self, mut s: Session) {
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
                self.conns.push(Conn { group, name, key, src, color: None, env: 0, ro: false });
                self.conns.len() - 1
            }
        };
        self.active_conn = Some(idx);
        self.tabs = vec![Tab::default()];
        self.active = 0;
        self.bv = Default::default();
        self.ss.ts.close();
        self.ss = Default::default();
        if let Some(i) = self.active_conn { self.sui.unlocked.remove(&i); }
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
        self.safety.offset = 0;
        self.safety.next_page = false;
        self.restore.retain(|t| self.tables.contains(t));
        self.restore_next_table();
    }

    pub(crate) fn open_sqlite(&mut self, path: PathBuf, pw: Option<String>) {
        if !self.changes_guard() { return; }
        match Session::open_sqlite(&path, pw.as_deref()) {
            Ok(s) => {
                self.pending_encrypted = None;
                self.dialog = Dialog::None;
                self.attach(s);
                if let Some(pw) = pw.as_deref() { let id = Self::sqlite_secret_id(&path); self.remember_after_connect(&id, pw); }
            }
            Err(e) if e == "ENCRYPTED" => {
                if pw.is_none() {
                    let id = Self::sqlite_secret_id(&path);
                    let conn = self.conns.iter().position(|c| c.key == path.display().to_string());
                    if let Some(saved) = self.recall_for(&id, conn) { return self.open_sqlite(path, Some(saved)); }
                    if self.recall_prompt.is_some() { return; }
                }
                self.pending_encrypted = Some(path);
                self.password.clear();
                self.status = "This database is encrypted. Enter its password.".into();
            }
            Err(e) if e.starts_with("LARGE:") => {
                let mut it = e[6..].split(':').map(|v| v.parse::<u64>().unwrap_or(0));
                let (need, size) = (it.next().unwrap_or(0), it.next().unwrap_or(0));
                self.pending_large = Some((path, pw, size, need));
            }
            Err(e) => {
                self.status = format!("Error: {e}");
                if pw.is_some() {
                    self.pending_encrypted = Some(path);
                }
            }
        }
    }

    pub(crate) fn open_net_dialog(&mut self, kind: u8) {
        self.server = "localhost".into();
        self.database.clear();
        self.user = if kind == 3 { "root".into() } else { "postgres".into() };
        self.password.clear();
        self.use_tls = true;
        self.status.clear();
        self.dialog = if kind == 3 { Dialog::MySql } else { Dialog::Postgres };
    }

    pub(crate) fn open_files_dialog(&mut self) {
        let Some(files) = rfd::FileDialog::new().add_filter("CSV or Excel", &["csv", "txt", "tsv", "xlsx", "xls", "xlsm", "xlsb", "ods"]).pick_files() else { return };
        match net::open_files(&files) {
            Ok(s) => self.attach(s),
            Err(e) => self.status = format!("Could not open the file(s): {e}"),
        }
    }
}

impl App {
    /// "Encrypted files are loaded into memory" - Open / Cancel for a file over the size setting.
    pub(crate) fn large_file_window(&mut self, ctx: &egui::Context) {
        let Some((path, pw, size, need)) = self.pending_large.clone() else { return };
        let mut open = false;
        let mut cancel = false;
        egui::Modal::new(egui::Id::new("large-encrypted")).show(ctx, |ui| {
            ui.heading("Large encrypted file");
            ui.label(format!("Encrypted files are loaded into memory \u{2013} this file ({size} MB) needs about {need} MB of free memory."));
            if let Some(free) = cipher::free_memory_mb() { ui.weak(format!("About {free} MB is free now.")); }
            ui.horizontal(|ui| {
                if ui.button("Open").clicked() { open = true; }
                if ui.button("Cancel").clicked() { cancel = true; }
            });
        });
        if open {
            self.pending_large = None;
            match Session::open_sqlite_opts(&path, pw.as_deref(), true) {
                Ok(s) => { self.pending_encrypted = None; self.dialog = Dialog::None; self.attach(s); }
                Err(e) => self.status = format!("Error: {e}"),
            }
        } else if cancel {
            self.pending_large = None;
            self.status = "Opening cancelled.".into();
        }
    }
}
