//! SQL editor helpers: browse, run, auto-complete, explain plan.

use crate::*;

impl App {
    pub(crate) fn browse(&mut self, t: &str) {
        if !self.pending.is_empty() || self.safety.job.is_some() {
            self.status = "Apply or discard pending changes and wait for the current query first.".into();
            return;
        }
        if let Some(s) = &self.session {
            self.sql = s.browse_sql(t);
            self.browse_first(t);
        }
    }

    pub(crate) fn run_sql(&mut self) {
        self.run_editor(false);
    }

    /// Load (once) the columns of a table so they can be suggested.
    pub(crate) fn ensure_cols(&mut self, t: &str) {
        if self.col_cache.contains_key(t) {
            return;
        }
        let cols = self.session.as_mut().and_then(|s| s.schema(t).ok()).map(|x| x.0).unwrap_or_default();
        self.col_cache.insert(t.to_string(), cols);
    }

    /// Suggestions for the word being typed: (text, kind) with kind 1 table, 2 field, 0 SQL word.
    pub(crate) fn ac_candidates(&mut self, chars: &[char], start: usize, prefix: &str) -> Vec<(String, u8)> {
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
    /// Ask the database how it would run the SQL in the editor (first statement).
    pub(crate) fn explain_plan(&mut self) {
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

    pub(crate) fn plan_window(&mut self, ctx: &egui::Context) {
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
