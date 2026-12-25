//! One query builder for table browsing: server-side filter, search, sort, keyset paging, counting,
//! column profile and "export everything". All user values travel as bound parameters, never in the SQL text.
//! Engines: 0 SQLite, 1 SQL Server, 2 Access, 3 MySQL / MariaDB, 4 PostgreSQL (CSV / Excel use SQLite).

/// What a column holds, as far as comparing and casting is concerned.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CK {
    Text,
    Num,
    Date,
    Other,
    Blob,
}

#[derive(Clone, Debug)]
pub struct Col {
    pub name: String,
    pub kind: CK,
    /// engine type name used when a date value is cast (PostgreSQL / SQL Server), may be empty
    pub cast: String,
}

pub fn col_from_desc(eng: u8, name: &str, desc: &str) -> Col {
    let d = desc.to_uppercase();
    let has = |ks: &[&str]| ks.iter().any(|k| d.contains(k));
    let kind = if has(&["BLOB", "BINARY", "IMAGE", "BYTEA", "OLE", "GEOMETRY", "GEOGRAPHY"]) {
        CK::Blob
    } else if has(&["INTERVAL", "POINT", "UUID", "JSON", "XML", "USER-DEFINED", "ARRAY", "ENUM", "SET(", "UNIQUEIDENTIFIER"]) {
        CK::Other
    } else if has(&["DATE", "TIME"]) {
        CK::Date
    } else if has(&["INT", "REAL", "FLOA", "DOUB", "DEC", "NUM", "MONEY", "BIT", "SERIAL", "COUNTER", "BYTE", "YEAR"]) {
        CK::Num
    } else if has(&["CHAR", "TEXT", "CLOB", "STRING", "NAME", "VARCHAR"]) {
        if d.contains("LONGVARCHAR") || d.contains("MEMO") { CK::Other } else { CK::Text }
    } else if desc.trim().is_empty() || eng == 0 {
        CK::Other
    } else {
        CK::Text
    };
    let cast = if kind == CK::Date {
        match eng {
            4 => {
                let base = desc.split(" PRIMARY KEY").next().unwrap_or("").split(" NOT NULL").next().unwrap_or("").trim().to_lowercase();
                if base.is_empty() { "timestamp".to_string() } else { base }
            }
            1 => {
                let base = desc.split(" NOT NULL").next().unwrap_or("").trim().to_lowercase();
                if base.is_empty() { "datetime2".to_string() } else { base }
            }
            3 => {
                if d.contains("DATETIME") || d.contains("TIMESTAMP") { "DATETIME".into() } else if d.contains("DATE") { "DATE".into() } else { "TIME".into() }
            }
            _ => String::new(),
        }
    } else {
        String::new()
    };
    Col { name: name.to_string(), kind, cast }
}

/// Where the next page starts.
#[derive(Clone, Debug)]
pub enum Mode {
    First,
    /// after the row with these key values (sort columns, then primary key)
    After(Vec<Option<String>>),
    /// before the row with these key values
    Before(Vec<Option<String>>),
    Offset(usize),
}

pub struct Built {
    pub sql: String,
    pub params: Vec<String>,
    /// the rows come back in reverse order (previous page) and must be flipped
    pub reversed: bool,
}

#[derive(Clone, Debug)]
pub struct Ord {
    pub name: String,
    pub kind: CK,
    pub cast: String,
    pub asc: bool,
    pub nullable: bool,
}

#[derive(Clone, Debug)]
pub struct Spec {
    pub eng: u8,
    pub table: String,
    pub cols: Vec<Col>,
    /// (column name, filter text)
    pub filters: Vec<(String, String)>,
    pub search: String,
    pub sort: Vec<(String, bool)>,
    /// primary key columns, or ["rowid"] for SQLite
    pub keys: Vec<String>,
}

#[derive(Debug, PartialEq)]
enum Op {
    Contains(String),
    Wild(String),
    Eq(String),
    Gt(String),
    Lt(String),
    Ge(String),
    Le(String),
    Ne(String),
    Empty,
    NotEmpty,
}

fn parse_filter(raw: &str) -> Option<Op> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    let low = t.to_lowercase();
    if low == "is empty" { return Some(Op::Empty); }
    if low == "not empty" || low == "is not empty" { return Some(Op::NotEmpty); }
    for (p, f) in [(">=", 0), ("<=", 1), ("<>", 2), (">", 3), ("<", 4), ("=", 5)] {
        if let Some(rest) = t.strip_prefix(p) {
            let v = rest.trim().to_string();
            return Some(match f { 0 => Op::Ge(v), 1 => Op::Le(v), 2 => Op::Ne(v), 3 => Op::Gt(v), 4 => Op::Lt(v), _ => Op::Eq(v) });
        }
    }
    if t.contains('*') { return Some(Op::Wild(t.to_string())); }
    Some(Op::Contains(t.to_string()))
}

fn looks_date(v: &str) -> bool {
    let v = v.trim();
    let b: Vec<char> = v.chars().collect();
    let digits = |s: &[char]| !s.is_empty() && s.iter().all(|c| c.is_ascii_digit());
    // date part yyyy-m-d, optionally followed by a time
    let (d, t) = match v.find([' ', 'T']) { Some(i) => (&v[..i], Some(&v[i + 1..])), None => (v, None) };
    let parts: Vec<&str> = d.split('-').collect();
    let date_ok = parts.len() == 3 && parts[0].len() == 4 && parts.iter().all(|p| digits(&p.chars().collect::<Vec<_>>()));
    let time_ok = |t: &str| {
        let p: Vec<&str> = t.split(':').collect();
        (p.len() == 2 || p.len() == 3) && p.iter().all(|x| x.chars().take_while(|c| *c != '.').all(|c| c.is_ascii_digit()) && !x.is_empty())
    };
    let _ = b;
    match t { None => date_ok, Some(t) => date_ok && time_ok(t) }
}

fn looks_num(v: &str) -> bool {
    let v = v.trim();
    !v.is_empty() && v.parse::<f64>().map(|f| f.is_finite()).unwrap_or(false) && !v.contains(|c: char| c.is_alphabetic() && c != 'e' && c != 'E')
}

struct B {
    eng: u8,
    params: Vec<String>,
}

impl B {
    fn marker(&mut self, v: String) -> String {
        self.params.push(v);
        let n = self.params.len();
        match self.eng {
            1 => format!("@P{n}"),
            4 => format!("${n}"),
            _ => "?".into(),
        }
    }
    fn ph(&mut self, v: &str, kind: CK, cast: &str) -> String {
        let m = self.marker(v.to_string());
        match (self.eng, kind) {
            (0, CK::Num) => format!("CAST({m} AS NUMERIC)"),
            (0, CK::Other) if looks_num(v) => format!("CAST({m} AS NUMERIC)"),
            (0, _) => m,
            (1, CK::Num) => format!("CAST({m} AS decimal(38,10))"),
            (1, CK::Date) => format!("CAST({m} AS {})", if cast.is_empty() { "datetime2" } else { cast }),
            (2, CK::Num) => format!("CDbl({m})"),
            (2, CK::Date) => format!("CDate({m})"),
            (3, CK::Num) => format!("CAST({m} AS DECIMAL(40,10))"),
            (3, CK::Date) => format!("CAST({m} AS {})", if cast.is_empty() { "DATETIME" } else { cast }),
            (4, CK::Num) => format!("CAST({m}::text AS numeric)"),
            (4, CK::Date) => format!("CAST({m}::text AS {})", if cast.is_empty() { "timestamp" } else { cast }),
            (4, _) => format!("{m}::text"),
            _ => m,
        }
    }
}

fn qcol(eng: u8, n: &str) -> String {
    if n == "rowid" { return "rowid".into(); }
    crate::db::qi(eng, n)
}

fn text_of(eng: u8, c: &str) -> String {
    match eng {
        0 => format!("CAST({c} AS TEXT)"),
        1 => format!("CAST({c} AS NVARCHAR(MAX))"),
        2 => format!("({c} & '')"),
        3 => format!("CAST({c} AS CHAR)"),
        _ => format!("CAST({c} AS text)"),
    }
}

/// Escape the user's text for a LIKE pattern on this engine.
pub fn like_escape(eng: u8, s: &str) -> String {
    let mut o = String::new();
    for ch in s.chars() {
        if eng == 2 {
            match ch {
                '[' => o.push_str("[[]"),
                '%' => o.push_str("[%]"),
                '_' => o.push_str("[_]"),
                c => o.push(c),
            }
        } else {
            if ch == '\\' || ch == '%' || ch == '_' || (eng == 1 && ch == '[') { o.push('\\'); }
            o.push(ch);
        }
    }
    o
}

fn like_sql(eng: u8, textexpr: &str, ph: &str) -> String {
    match eng {
        0 | 1 => format!("{textexpr} LIKE {ph} ESCAPE '\\'"),
        2 => format!("{textexpr} LIKE {ph}"),
        3 => format!("{textexpr} LIKE {ph} ESCAPE '\\\\'"),
        _ => format!("{textexpr} ILIKE {ph} ESCAPE '\\'"),
    }
}

impl Spec {
    fn col(&self, name: &str) -> Option<&Col> {
        self.cols.iter().find(|c| c.name.eq_ignore_ascii_case(name))
    }

    pub fn keyset_possible(&self) -> bool {
        !self.keys.is_empty() && self.keys.iter().all(|k| k == "rowid" || self.col(k).map(|c| c.kind != CK::Blob).unwrap_or(false))
    }

    /// The full ordering: chosen sort columns, then the key columns that make every row unique.
    pub fn order(&self) -> Vec<Ord> {
        let mut o: Vec<Ord> = vec![];
        for (n, asc) in &self.sort {
            if let Some(c) = self.col(n) {
                if c.kind != CK::Blob && !o.iter().any(|x| x.name.eq_ignore_ascii_case(n)) {
                    o.push(Ord { name: c.name.clone(), kind: c.kind, cast: c.cast.clone(), asc: *asc, nullable: true });
                }
            }
        }
        for k in &self.keys {
            if o.iter().any(|x| x.name.eq_ignore_ascii_case(k)) {
                if let Some(x) = o.iter_mut().find(|x| x.name.eq_ignore_ascii_case(k)) { x.nullable = false; }
                continue;
            }
            if k == "rowid" {
                o.push(Ord { name: "rowid".into(), kind: CK::Num, cast: String::new(), asc: true, nullable: false });
            } else if let Some(c) = self.col(k) {
                o.push(Ord { name: c.name.clone(), kind: c.kind, cast: c.cast.clone(), asc: true, nullable: false });
            }
        }
        o
    }

    /// Name of the result column that holds each ordering value.
    pub fn order_result_names(&self) -> Vec<String> {
        self.order().into_iter().map(|o| if o.name == "rowid" { "_rowid_".to_string() } else { o.name }).collect()
    }

    fn expr(&self, o: &Ord) -> String {
        let q = qcol(self.eng, &o.name);
        if o.kind == CK::Other && self.eng != 0 { text_of(self.eng, &q) } else { q }
    }

    fn select_list(&self) -> String {
        match self.eng {
            0 => "rowid AS _rowid_, *".into(),
            4 => {
                let l: Vec<String> = self.cols.iter().map(|c| format!("CAST({q} AS text) AS {q}", q = crate::db::qi(4, &c.name))).collect();
                if l.is_empty() { "*".into() } else { l.join(", ") }
            }
            _ => "*".into(),
        }
    }

    fn out(&self, e: &str) -> String {
        if self.eng == 4 { format!("CAST({e} AS text)") } else { e.to_string() }
    }

    fn where_filters(&self, b: &mut B) -> Vec<String> {
        let eng = self.eng;
        let mut conds: Vec<String> = vec![];
        for (name, raw) in &self.filters {
            let Some(c) = self.col(name) else { continue };
            if c.kind == CK::Blob { continue; }
            let Some(op) = parse_filter(raw) else { continue };
            let q = qcol(eng, &c.name);
            let t = text_of(eng, &q);
            let typed = |v: &str| -> bool { match c.kind { CK::Num => looks_num(v), CK::Date => looks_date(v), _ => false } };
            let like = |b: &mut B, pat: String| -> String {
                let ph = b.ph(&pat, CK::Text, "");
                like_sql(eng, &t, &ph)
            };
            let cond = match op {
                Op::Contains(v) => like(b, format!("%{}%", like_escape(eng, &v))),
                Op::Wild(v) => like(b, v.split('*').map(|s| like_escape(eng, s)).collect::<Vec<_>>().join("%")),
                Op::Eq(v) => if typed(&v) { let p = b.ph(v.trim(), c.kind, &c.cast); format!("{q} = {p}") } else { like(b, like_escape(eng, &v)) },
                Op::Ne(v) => if typed(&v) { let p = b.ph(v.trim(), c.kind, &c.cast); format!("{q} <> {p}") } else { format!("NOT ({})", like(b, like_escape(eng, &v))) },
                Op::Gt(v) | Op::Lt(v) | Op::Ge(v) | Op::Le(v) => {
                    let sym = match parse_filter(raw) { Some(Op::Gt(_)) => ">", Some(Op::Lt(_)) => "<", Some(Op::Ge(_)) => ">=", _ => "<=" };
                    if typed(&v) { let p = b.ph(v.trim(), c.kind, &c.cast); format!("{q} {sym} {p}") } else { let p = b.ph(&v, CK::Text, ""); format!("{t} {sym} {p}") }
                }
                Op::Empty => format!("({q} IS NULL OR {t} = '')"),
                Op::NotEmpty => format!("({q} IS NOT NULL AND {t} <> '')"),
            };
            conds.push(cond);
        }
        let s = self.search.trim();
        if !s.is_empty() {
            let pat = format!("%{}%", like_escape(eng, s));
            let mut parts = vec![];
            for c in self.cols.iter().filter(|c| c.kind != CK::Blob).take(200) {
                let t = text_of(eng, &qcol(eng, &c.name));
                let ph = b.ph(&pat, CK::Text, "");
                parts.push(like_sql(eng, &t, &ph));
            }
            if !parts.is_empty() { conds.push(format!("({})", parts.join(" OR "))); }
        }
        conds
    }

    /// Rows strictly after (or before) the row with these key values, in the chosen ordering.
    fn keyset(&self, b: &mut B, ords: &[Ord], vals: &[Option<String>], after: bool) -> String {
        let mut terms: Vec<String> = vec![];
        for i in 0..ords.len().min(vals.len()) {
            let mut parts: Vec<String> = vec![];
            for j in 0..i {
                let x = self.expr(&ords[j]);
                match &vals[j] {
                    Some(v) => { let p = b.ph(v, ords[j].kind, &ords[j].cast); parts.push(format!("{x} = {p}")); }
                    None => parts.push(format!("{x} IS NULL")),
                }
            }
            let o = &ords[i];
            let x = self.expr(o);
            let rel = match (&vals[i], after) {
                (Some(v), true) => {
                    let p = b.ph(v, o.kind, &o.cast);
                    let cmp = if o.asc { ">" } else { "<" };
                    if o.nullable { format!("({x} {cmp} {p} OR {x} IS NULL)") } else { format!("{x} {cmp} {p}") }
                }
                (None, true) => continue,
                (Some(v), false) => {
                    let p = b.ph(v, o.kind, &o.cast);
                    let cmp = if o.asc { "<" } else { ">" };
                    format!("{x} {cmp} {p}")
                }
                (None, false) => format!("{x} IS NOT NULL"),
            };
            parts.push(rel);
            terms.push(format!("({})", parts.join(" AND ")));
        }
        if terms.is_empty() { "1 = 0".into() } else { format!("({})", terms.join(" OR ")) }
    }

    fn order_by(&self, ords: &[Ord], reverse: bool) -> String {
        let mut p: Vec<String> = vec![];
        for o in ords {
            let x = self.expr(o);
            if o.nullable {
                let (a, b) = if reverse { (0, 1) } else { (1, 0) };
                p.push(if self.eng == 2 { format!("IIf({x} IS NULL,{a},{b})") } else { format!("CASE WHEN {x} IS NULL THEN {a} ELSE {b} END") });
            }
            let asc = o.asc != reverse;
            let sort_x = if self.eng == 4 && o.kind == CK::Num {
                format!("CASE WHEN {x} IS NULL THEN NULL ELSE CAST({x} AS numeric) END")
            } else { x };
            p.push(format!("{sort_x} {}", if asc { "ASC" } else { "DESC" }));
        }
        p.join(", ")
    }

    /// SQL (and bound values) for one page of `limit` rows.
    pub fn page(&self, mode: &Mode, limit: usize) -> Result<Built, String> {
        let mut b = B { eng: self.eng, params: vec![] };
        let t = crate::db::qi(self.eng, &self.table);
        let ords = self.order();
        let mut conds = self.where_filters(&mut b);
        let mut reversed = false;
        let mut offset = 0usize;
        match mode {
            Mode::First => {}
            Mode::Offset(n) => offset = *n,
            Mode::After(v) | Mode::Before(v) => {
                if !self.keyset_possible() { return Err("This table has no primary key, so only offset paging is possible.".into()); }
                let after = matches!(mode, Mode::After(_));
                reversed = !after;
                conds.push(self.keyset(&mut b, &ords, v, after));
            }
        }
        let wh = if conds.is_empty() { String::new() } else { format!(" WHERE {}", conds.join(" AND ")) };
        let ob = if ords.is_empty() { String::new() } else { format!(" ORDER BY {}", self.order_by(&ords, reversed)) };
        let sel = self.select_list();
        let sql = match self.eng {
            1 => {
                if offset > 0 {
                    let ob = if ob.is_empty() { " ORDER BY (SELECT NULL)".to_string() } else { ob };
                    format!("SELECT {sel} FROM {t}{wh}{ob} OFFSET {offset} ROWS FETCH NEXT {limit} ROWS ONLY")
                } else {
                    format!("SELECT TOP ({limit}) {sel} FROM {t}{wh}{ob}")
                }
            }
            2 => format!("SELECT TOP {} {sel} FROM {t}{wh}{ob}", limit + offset),
            _ => format!("SELECT {sel} FROM {t}{wh}{ob} LIMIT {limit}{}", if offset > 0 { format!(" OFFSET {offset}") } else { String::new() }),
        };
        Ok(Built { sql, params: b.params, reversed })
    }

    /// Every row matching the filters, in the chosen order (for export).
    pub fn all_rows(&self) -> Built {
        let mut b = B { eng: self.eng, params: vec![] };
        let t = crate::db::qi(self.eng, &self.table);
        let ords = self.order();
        let conds = self.where_filters(&mut b);
        let wh = if conds.is_empty() { String::new() } else { format!(" WHERE {}", conds.join(" AND ")) };
        let ob = if ords.is_empty() { String::new() } else { format!(" ORDER BY {}", self.order_by(&ords, false)) };
        let sel = if self.eng == 0 { "*".to_string() } else { self.select_list() };
        Built { sql: format!("SELECT {sel} FROM {t}{wh}{ob}"), params: b.params, reversed: false }
    }

    pub fn count(&self) -> Built {
        let mut b = B { eng: self.eng, params: vec![] };
        let t = crate::db::qi(self.eng, &self.table);
        let conds = self.where_filters(&mut b);
        let wh = if conds.is_empty() { String::new() } else { format!(" WHERE {}", conds.join(" AND ")) };
        Built { sql: format!("SELECT {} FROM {t}{wh}", self.out("COUNT(*)")), params: b.params, reversed: false }
    }

    pub fn is_filtered(&self) -> bool {
        !self.search.trim().is_empty() || self.filters.iter().any(|(_, f)| !f.trim().is_empty())
    }

    /// A fast row-count estimate for big unfiltered tables (None when the engine has no cheap one).
    pub fn estimate(&self) -> Option<Built> {
        match self.eng {
            4 => Some(Built { sql: "SELECT CAST(reltuples::bigint AS text) FROM pg_class WHERE oid = to_regclass($1::text)".into(), params: vec![crate::db::qi(4, &self.table)], reversed: false }),
            1 => Some(Built { sql: "SELECT SUM(p.rows) FROM sys.partitions p WHERE p.object_id = OBJECT_ID(@P1) AND p.index_id IN (0, 1)".into(), params: vec![crate::db::qi(1, &self.table)], reversed: false }),
            3 => Some(Built { sql: "SELECT TABLE_ROWS FROM information_schema.TABLES WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = ?".into(), params: vec![self.table.clone()], reversed: false }),
            _ => None,
        }
    }

    /// Aggregate queries for the whole (filtered) table: [summary, blanks, average, top 5].
    pub fn profile(&self, col: &str) -> Result<Vec<Built>, String> {
        let c = self.col(col).ok_or("Unknown column")?.clone();
        if c.kind == CK::Blob { return Err("Binary columns cannot be profiled.".into()); }
        let eng = self.eng;
        let t = crate::db::qi(eng, &self.table);
        let q = qcol(eng, &c.name);
        let tx = text_of(eng, &q);
        let mk = |extra: &str, sel: &str, tail: &str| -> Built {
            let mut b = B { eng, params: vec![] };
            let mut conds = self.where_filters(&mut b);
            if !extra.is_empty() { conds.push(extra.to_string()); }
            let wh = if conds.is_empty() { String::new() } else { format!(" WHERE {}", conds.join(" AND ")) };
            Built { sql: format!("SELECT {sel} FROM {t}{wh}{tail}"), params: b.params, reversed: false }
        };
        let mut v = vec![];
        let minmax = |f: &str| if c.kind == CK::Other && eng != 0 { format!("{f}({tx})") } else { format!("{f}({q})") };
        if eng == 2 {
            v.push(mk("", &format!("{}, {}, {}, {}", self.out("COUNT(*)"), self.out(&format!("COUNT({q})")), self.out(&minmax("MIN")), self.out(&minmax("MAX"))), ""));
        } else {
            v.push(mk("", &format!("{}, {}, {}, {}, {}", self.out("COUNT(*)"), self.out(&format!("COUNT({q})")), self.out(&format!("COUNT(DISTINCT {q})")), self.out(&minmax("MIN")), self.out(&minmax("MAX"))), ""));
        }
        v.push(mk(&format!("{q} IS NOT NULL AND {tx} = ''"), &self.out("COUNT(*)"), ""));
        v.push(if c.kind == CK::Num { mk("", &self.out(&format!("AVG({q})")), "") } else { mk("1 = 0", &self.out("COUNT(*)"), "") });
        let top = match eng {
            1 | 2 => mk("", &format!("TOP 5 {}, {}", self.out(&q), self.out("COUNT(*)")), &format!(" GROUP BY {q} ORDER BY COUNT(*) DESC, {q}")),
            _ => mk("", &format!("{}, {}", self.out(&q), self.out("COUNT(*)")), &format!(" GROUP BY {q} ORDER BY COUNT(*) DESC, {q} LIMIT 5")),
        };
        v.push(top);
        if eng == 2 {
            // Access has no COUNT(DISTINCT): count distinct values with a subquery
            let mut b = B { eng, params: vec![] };
            let mut conds = self.where_filters(&mut b);
            conds.push(format!("{q} IS NOT NULL"));
            let sql = format!("SELECT COUNT(*) FROM (SELECT DISTINCT {q} FROM {t} WHERE {})", conds.join(" AND "));
            v.push(Built { sql, params: b.params, reversed: false });
        }
        Ok(v)
    }
}

/// Key values of a result row for the given ordering (None = NULL).
pub fn key_of(cols: &[String], names: &[String], row: &[String]) -> Option<Vec<Option<String>>> {
    let mut out = vec![];
    for n in names {
        let i = cols.iter().position(|c| c.eq_ignore_ascii_case(n))?;
        let v = row.get(i)?;
        out.push(if v == "NULL" { None } else { Some(v.clone()) });
    }
    Some(out)
}

pub fn kinds_of(spec: &Spec, cols: &[String]) -> Vec<u8> {
    cols.iter().map(|n| match spec.cols.iter().find(|c| c.name.eq_ignore_ascii_case(n)).map(|c| c.kind) {
        Some(CK::Num) => 1,
        Some(CK::Text) => 0,
        _ => 2,
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(eng: u8) -> Spec {
        Spec {
            eng,
            table: "T".into(),
            cols: vec![
                Col { name: "id".into(), kind: CK::Num, cast: String::new() },
                Col { name: "name".into(), kind: CK::Text, cast: String::new() },
                Col { name: "born".into(), kind: CK::Date, cast: "date".into() },
                Col { name: "pic".into(), kind: CK::Blob, cast: String::new() },
            ],
            filters: vec![("name".into(), "50%_off".into())],
            search: "a_b".into(),
            sort: vec![("name".into(), true)],
            keys: vec![if eng == 0 { "rowid".into() } else { "id".into() }],
        }
    }

    #[test]
    fn quoting_markers_and_no_user_values_in_sql() {
        for eng in 0..5u8 {
            let s = spec(eng);
            let b = s.page(&Mode::First, 500).unwrap();
            assert!(!b.sql.contains("50%_off") && !b.sql.contains("a_b"), "{eng}: {}", b.sql);
            assert!(!b.params.is_empty());
            match eng {
                0 => { assert!(b.sql.contains("\"T\"") && b.sql.contains("LIMIT 500") && b.sql.contains("?")); assert!(b.sql.starts_with("SELECT rowid AS _rowid_, *")); }
                1 => { assert!(b.sql.contains("[T]") && b.sql.contains("TOP (500)") && b.sql.contains("@P1") && b.sql.contains("NVARCHAR(MAX)")); }
                2 => { assert!(b.sql.contains("[T]") && b.sql.starts_with("SELECT TOP 500") && b.sql.contains("& ''") && b.sql.contains("IIf(")); assert!(!b.sql.contains("ESCAPE")); }
                3 => { assert!(b.sql.contains("`T`") && b.sql.contains("AS CHAR") && b.sql.contains("ESCAPE '\\\\'")); }
                _ => { assert!(b.sql.contains("ILIKE") && b.sql.contains("$1::text") && b.sql.contains("AS text")); }
            }
            assert!(b.sql.contains("CASE WHEN") || eng == 2);
        }
    }

    #[test]
    fn like_escaping_of_percent_and_underscore() {
        assert_eq!(like_escape(0, "50%_off"), "50\\%\\_off");
        assert_eq!(like_escape(2, "50%_off"), "50[%][_]off");
        assert_eq!(like_escape(1, "a[b"), "a\\[b");
        let b = spec(0).page(&Mode::First, 10).unwrap();
        assert!(b.params.contains(&"%50\\%\\_off%".to_string()));
        assert!(b.params.contains(&"%a\\_b%".to_string()));
    }

    #[test]
    fn nulls_last_and_blob_skipped() {
        let s = spec(0);
        let b = s.page(&Mode::First, 10).unwrap();
        assert!(b.sql.contains("ORDER BY CASE WHEN \"name\" IS NULL THEN 1 ELSE 0 END, \"name\" ASC, rowid ASC"), "{}", b.sql);
        assert!(!b.sql.contains("\"pic\" LIKE") && !b.sql.contains("CAST(\"pic\""));
    }

    #[test]
    fn keyset_condition_for_one_two_and_three_columns() {
        let mut s = spec(0);
        s.filters.clear();
        s.search.clear();
        s.sort.clear();
        let b = s.page(&Mode::After(vec![Some("7".into())]), 10).unwrap();
        assert!(b.sql.contains("WHERE ((rowid > CAST(? AS NUMERIC)))"), "{}", b.sql);
        s.sort = vec![("name".into(), true)];
        let b = s.page(&Mode::After(vec![Some("bob".into()), Some("7".into())]), 10).unwrap();
        assert!(b.sql.contains("((\"name\" > ? OR \"name\" IS NULL)) OR (\"name\" = ? AND rowid > CAST(? AS NUMERIC))"), "{}", b.sql);
        assert_eq!(b.params, vec!["bob", "bob", "7"]);
        s.sort = vec![("name".into(), false), ("born".into(), true)];
        let b = s.page(&Mode::After(vec![Some("bob".into()), None, Some("7".into())]), 10).unwrap();
        // a NULL in the date column has nothing after it: that term is dropped
        assert!(b.sql.contains("\"name\" = ? AND \"born\" IS NULL AND rowid >"), "{}", b.sql);
        let b = s.page(&Mode::Before(vec![Some("bob".into()), None, Some("7".into())]), 10).unwrap();
        assert!(b.reversed && b.sql.contains("\"born\" IS NOT NULL"), "{}", b.sql);
        assert!(b.sql.contains("ORDER BY CASE WHEN \"name\" IS NULL THEN 0 ELSE 1 END, \"name\" ASC"), "{}", b.sql);
    }

    #[test]
    fn filter_syntax() {
        let mut s = spec(0);
        s.search.clear();
        for (f, want) in [(">5", "> CAST(? AS NUMERIC)"), ("is empty", "IS NULL OR"), ("not empty", "IS NOT NULL AND"), ("a*b", "LIKE ?"), ("<>x", "NOT ("), ("=x", "LIKE ?")] {
            s.filters = vec![(if f == ">5" { "id" } else { "name" }.into(), f.into())];
            let b = s.page(&Mode::First, 5).unwrap();
            assert!(b.sql.contains(want), "{f}: {}", b.sql);
        }
        s.filters = vec![("born".into(), ">=2020-01-31".into())];
        assert!(s.page(&Mode::First, 5).unwrap().sql.contains("\"born\" >= ?"));
        s.eng = 4;
        assert!(s.page(&Mode::First, 5).unwrap().sql.contains("CAST($1::text AS date)"));
        s.eng = 3;
        s.cols[2].cast = "DATE".into();
        assert!(s.page(&Mode::First, 5).unwrap().sql.contains("CAST(? AS DATE)"));
    }

    #[test]
    fn offset_forms() {
        let mut s = spec(1);
        s.filters.clear(); s.search.clear();
        assert!(s.page(&Mode::Offset(1000), 500).unwrap().sql.contains("OFFSET 1000 ROWS FETCH NEXT 500 ROWS ONLY"));
        s.eng = 2;
        assert!(s.page(&Mode::Offset(1000), 500).unwrap().sql.starts_with("SELECT TOP 1500"));
        s.eng = 0;
        assert!(s.page(&Mode::Offset(1000), 500).unwrap().sql.ends_with("LIMIT 500 OFFSET 1000"));
        s.keys.clear();
        assert!(s.page(&Mode::After(vec![]), 5).is_err());
    }
}

/// Build the query description for a table from its live schema.
pub fn spec_for(s: &mut crate::db::Session, table: &str) -> Result<Spec, String> {
    let eng = s.engine();
    let (cols, _) = s.schema(table)?;
    let cols: Vec<Col> = cols.iter().map(|(n, d)| col_from_desc(eng, n, d)).collect();
    let keys = if eng == 0 { vec!["rowid".to_string()] } else { s.primary_keys(table).unwrap_or_default() };
    Ok(Spec { eng, table: table.to_string(), cols, filters: vec![], search: String::new(), sort: vec![], keys })
}

#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::db::Session;

    const PAGE: usize = 500;

    fn make(encrypted: bool) -> (tempfile::TempDir, Session) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        let mut s = Session::new_sqlite(&path, if encrypted { Some("pw-test") } else { None }).unwrap();
        s.run("CREATE TABLE big(id INTEGER PRIMARY KEY, grp TEXT, score REAL, born TEXT, note TEXT)").unwrap();
        let mut sql = String::from("BEGIN;");
        for i in 1..=10_000 {
            let score = if i % 7 == 0 { "NULL".to_string() } else { ((i % 50) as f64 / 2.0).to_string() };
            sql += &format!("INSERT INTO big VALUES({i}, 'g{}', {score}, '2020-01-{:02}', 'row {i} 100%_x');", i % 13, 1 + i % 28);
        }
        sql += "COMMIT;";
        s.run(&sql).unwrap();
        (dir, s)
    }

    fn pages(s: &mut Session, spec: &Spec) -> Vec<Vec<Vec<String>>> {
        let names = spec.order_result_names();
        let mut out = vec![];
        let mut mode = Mode::First;
        loop {
            let b = spec.page(&mode, PAGE + 1).unwrap();
            let r = s.fetch(&b.sql, &b.params, PAGE + 1).unwrap();
            let mut rows = r.rows.clone();
            let more = rows.len() > PAGE;
            rows.truncate(PAGE);
            if rows.is_empty() { break; }
            let last = key_of(&r.cols, &names, rows.last().unwrap()).unwrap();
            out.push(rows);
            if !more { break; }
            mode = Mode::After(last);
        }
        out
    }

    fn ids(p: &[Vec<Vec<String>>]) -> Vec<i64> { p.iter().flatten().map(|r| r[1].parse().unwrap()).collect() }

    fn run_all(encrypted: bool) {
        let (_d, mut s) = make(encrypted);
        let mut spec = spec_for(&mut s, "big").unwrap();
        assert!(spec.keyset_possible());
        // forward walk visits every row exactly once
        let p = pages(&mut s, &spec);
        let mut seen = ids(&p);
        assert_eq!(seen.len(), 10_000);
        seen.sort(); seen.dedup();
        assert_eq!(seen.len(), 10_000);
        // sort by a nullable column with duplicates (NULLs last), descending, then ascending
        for asc in [true, false] {
            spec.sort = vec![("score".into(), asc)];
            let p = pages(&mut s, &spec);
            let v = ids(&p);
            assert_eq!(v.len(), 10_000, "asc={asc}");
            let mut u = v.clone(); u.sort(); u.dedup();
            assert_eq!(u.len(), 10_000);
            let rows: Vec<&Vec<String>> = p.iter().flatten().collect();
            let first_null = rows.iter().position(|r| r[3] == "NULL").unwrap();
            assert!(rows[first_null..].iter().all(|r| r[3] == "NULL"), "NULLs must come last");
            assert_eq!(rows.len() - first_null, 10_000 / 7);
        }
        // backward returns the same pages
        spec.sort = vec![("score".into(), false), ("grp".into(), true)];
        let fwd = pages(&mut s, &spec);
        let names = spec.order_result_names();
        let mut back: Vec<Vec<Vec<String>>> = vec![];
        let mut cur = fwd.last().unwrap().clone();
        back.push(cur.clone());
        while back.len() < fwd.len() {
            let key = key_of(&s.fetch("SELECT 1", &[], 1).unwrap().cols.iter().map(|_| String::new()).collect::<Vec<_>>(), &[], &[]).unwrap();
            let _ = key;
            let cols: Vec<String> = ["_rowid_", "id", "grp", "score", "born", "note"].iter().map(|x| x.to_string()).collect();
            let k = key_of(&cols, &names, &cur[0]).unwrap();
            let b = spec.page(&Mode::Before(k), PAGE + 1).unwrap();
            let r = s.fetch(&b.sql, &b.params, PAGE + 1).unwrap();
            let mut rows = r.rows; rows.truncate(PAGE); rows.reverse();
            cur = rows.clone();
            back.push(rows);
        }
        back.reverse();
        assert_eq!(back, fwd);
        // an insert before the current page does not shift the next page
        let names = spec.order_result_names();
        let cols: Vec<String> = ["_rowid_", "id", "grp", "score", "born", "note"].iter().map(|x| x.to_string()).collect();
        let k = key_of(&cols, &names, fwd[2].last().unwrap()).unwrap();
        let b = spec.page(&Mode::After(k.clone()), PAGE + 1).unwrap();
        let before = s.fetch(&b.sql, &b.params, PAGE + 1).unwrap().rows;
        s.run("INSERT INTO big VALUES(20001, 'g0', 24.5, '2020-01-01', 'new top'); DELETE FROM big WHERE id = 5").unwrap();
        let after = s.fetch(&b.sql, &b.params, PAGE + 1).unwrap().rows;
        assert_eq!(before, after);
        s.run("DELETE FROM big WHERE id = 20001").unwrap();
        s.run("INSERT INTO big VALUES(5, 'g5', 2.0, '2020-01-06', 'row 5 100%_x')").unwrap();
        // filters, search over the whole table
        spec.sort.clear();
        spec.filters = vec![("grp".into(), "g3".into())];
        assert_eq!(ids(&pages(&mut s, &spec)).len(), (1..=10_000).filter(|i| i % 13 == 3).count());
        spec.filters = vec![("score".into(), ">=24".into()), ("grp".into(), "=g1".into())];
        let want: i64 = s.run("SELECT COUNT(*) FROM big WHERE score >= 24 AND grp = 'g1'").unwrap().rows[0][0].parse().unwrap();
        assert_eq!(ids(&pages(&mut s, &spec)).len() as i64, want);
        spec.filters = vec![("score".into(), "is empty".into())];
        assert_eq!(ids(&pages(&mut s, &spec)).len(), 10_000 / 7);
        spec.filters.clear();
        spec.search = "row 9999 ".into();
        assert_eq!(ids(&pages(&mut s, &spec)), vec![9999]);
        spec.search = "100%_x".into();
        assert_eq!(ids(&pages(&mut s, &spec)).len(), 10_000);
        spec.search = "100_%x".into();
        assert!(ids(&pages(&mut s, &spec)).is_empty(), "% and _ are plain characters");
        spec.search.clear();
        // count and profile cover the whole filtered table
        spec.filters = vec![("grp".into(), "g2".into())];
        let c = spec.count();
        let n: i64 = s.fetch(&c.sql, &c.params, 1).unwrap().rows[0][0].parse().unwrap();
        assert_eq!(n, (1..=10_000).filter(|i| i % 13 == 2).count() as i64);
        spec.filters.clear();
        let pr = spec.profile("score").unwrap();
        let direct = s.run("SELECT COUNT(*), COUNT(score), COUNT(DISTINCT score), MIN(score), MAX(score) FROM big").unwrap().rows[0].clone();
        let got = s.fetch(&pr[0].sql, &pr[0].params, 1).unwrap().rows[0].clone();
        assert_eq!(got, direct);
        let top = s.fetch(&pr[3].sql, &pr[3].params, 5).unwrap().rows;
        let dtop = s.run("SELECT score, COUNT(*) FROM big GROUP BY score ORDER BY COUNT(*) DESC, score LIMIT 5").unwrap().rows;
        assert_eq!(top, dtop);
        // offset paging (tables without a key)
        spec.keys.clear();
        assert!(spec.page(&Mode::After(vec![]), 5).is_err());
        let b = spec.page(&Mode::Offset(9_700), PAGE + 1).unwrap();
        assert_eq!(s.fetch(&b.sql, &b.params, PAGE + 1).unwrap().rows.len(), 300);
        // injection attempts are plain text
        spec.filters = vec![("grp".into(), "' OR 1=1 --".into())];
        assert!(pages(&mut s, &spec).is_empty());
        spec.filters.clear();
        spec.search = "'; DROP TABLE big; --".into();
        assert!(spec.keys.is_empty());
        let b = spec.page(&Mode::First, 10).unwrap();
        assert!(!b.sql.contains("DROP") && b.params.iter().any(|p| p.contains("DROP")));
        assert!(s.fetch(&b.sql, &b.params, 10).unwrap().rows.is_empty());
        assert_eq!(s.run("SELECT COUNT(*) FROM big").unwrap().rows[0][0], "10000");
    }

    /// Runs only on a PC that has the sample Access file and the Access driver.
    #[test]
    #[cfg(windows)]
    fn access_browse_if_present() {
        let p = "C:/Users/kinob/OneDrive - MSFT/Documents/Craft Anything/database4/Master_DB.accdb";
        if !std::path::Path::new(p).exists() { return; }
        let cs = crate::db::access_connection_string(p, "");
        let Ok(mut s) = Session::open_odbc(cs, false, "a".into()) else { return };
        let mut spec = spec_for(&mut s, "ASSET_TABLE").unwrap();
        println!("kinds {:?}", spec.cols.iter().map(|c| (c.name.clone(), c.kind)).collect::<Vec<_>>());
        for (f, sv, sort) in [("", "", ""), ("", "a_", ""), ("QTY", ">1", "QTY")] {
            spec.filters.clear(); spec.sort.clear(); spec.search = sv.into();
            if !f.is_empty() { spec.filters = vec![(f.into(), sv.into())]; spec.search.clear(); }
            if !sort.is_empty() { spec.sort = vec![(sort.into(), false)]; }
            let b = spec.page(&Mode::First, 501).unwrap();
            println!("{}", b.sql);
            let r = s.fetch(&b.sql, &b.params, 501).unwrap();
            println!("rows {}", r.rows.len());
            let c = spec.count();
            println!("count {:?}", s.fetch(&c.sql, &c.params, 1).unwrap().rows);
        }
        spec.filters.clear(); spec.search.clear();
        for p in spec.profile("AREA").unwrap() { println!("{:?}", s.fetch(&p.sql, &p.params, 10).map(|r| r.rows)); }
    }

    #[test]
    fn plain_sqlite_browse() { run_all(false); }

    #[test]
    fn encrypted_sqlite_browse() { run_all(true); }
}
