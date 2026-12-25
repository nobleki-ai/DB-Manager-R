//! Looking at statements before they run: what kind they are, whether they change data, and whether they are
//! dangerous (UPDATE / DELETE without WHERE, DROP, TRUNCATE, ALTER ... DROP). Strings and comments are
//! blanked first, so a WHERE inside a string or comment does not count.
use crate::split::{self, Stmt};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Select,
    Insert,
    Update,
    Delete,
    Drop,
    Truncate,
    AlterDrop,
    Begin,
    Commit,
    Rollback,
    /// CREATE / ALTER / MERGE / GRANT ... : changes things, nothing special to check
    OtherChange,
    Other,
}

#[derive(Clone, Debug)]
pub struct Info {
    pub kind: Kind,
    pub changes: bool,
    pub has_where: bool,
    /// table (UPDATE / DELETE / TRUNCATE / ALTER) or object (DROP), as written, without quotes
    pub object: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Level {
    /// a warning or confirmation dialog
    Confirm,
    /// Production: the person must type the name
    TypeName,
}

#[derive(Clone, Debug)]
pub struct Finding {
    pub line: usize,
    pub preview: String,
    pub what: String,
    pub level: Level,
    pub object: String,
    pub kind: Kind,
    /// Production only: SQL that counts the rows the statement will change
    pub count_sql: Option<String>,
    pub count_note: Option<String>,
}

struct Tok {
    up: String,
    pos: usize,
    end: usize,
    depth: i32,
}

fn tokens(masked: &str) -> Vec<Tok> {
    let b = masked.as_bytes();
    let mut v = vec![];
    let mut depth = 0i32;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'(' { depth += 1; i += 1; }
        else if c == b')' { depth -= 1; i += 1; }
        else if c.is_ascii_alphanumeric() || c == b'_' || c == b'@' || c == b'#' {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'@' || b[i] == b'#') { i += 1; }
            v.push(Tok { up: masked[s..i].to_uppercase(), pos: s, end: i, depth });
        } else { i += 1; }
    }
    v
}

/// The raw (quotes included) possibly dotted name starting at or after `pos` of the original text.
fn raw_name(orig: &str, pos: usize) -> (usize, usize) {
    let b = orig.as_bytes();
    let mut i = pos;
    while i < b.len() && b[i].is_ascii_whitespace() { i += 1; }
    let start = i;
    loop {
        if i < b.len() && (b[i] == b'"' || b[i] == b'`' || b[i] == b'[') {
            let close = if b[i] == b'[' { b']' } else { b[i] };
            i += 1;
            while i < b.len() && b[i] != close { i += 1; }
            i += 1;
        } else {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$' || b[i] >= 0x80) { i += 1; }
        }
        if i < b.len() && b[i] == b'.' { i += 1; } else { break; }
    }
    (start, i.min(b.len()))
}

fn unquote(raw: &str) -> String {
    raw.split('.').map(|p| p.trim_matches(|c| c == '"' || c == '`' || c == '[' || c == ']').to_string()).collect::<Vec<_>>().join(".")
}

/// Skip modifier words after the verb; returns the position where the table name starts.
fn after_modifiers(orig: &str, mut pos: usize, mods: &[&str]) -> usize {
    loop {
        let rest = &orig[pos..];
        let lead = rest.len() - rest.trim_start().len();
        let w: String = rest[lead..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        if !w.is_empty() && mods.contains(&w.to_uppercase().as_str()) { pos += lead + w.len(); } else { return pos + lead; }
    }
}

pub fn classify(stmt: &str, eng: u8) -> Info {
    let masked = split::mask(stmt, eng);
    let t = tokens(&masked);
    let first = t.first().map(|x| x.up.as_str()).unwrap_or("");
    let has_where = t.iter().any(|x| x.up == "WHERE" && x.depth == 0);
    let word = |i: usize| t.get(i).map(|x| x.up.as_str()).unwrap_or("");
    let mut info = Info { kind: Kind::Other, changes: false, has_where, object: String::new() };
    match first {
        "SELECT" | "WITH" | "EXPLAIN" | "SHOW" | "DESCRIBE" | "VALUES" | "PRAGMA" => {
            info.kind = Kind::Select;
            // WITH ... INSERT / UPDATE / DELETE changes data
            if first == "WITH" && t.iter().any(|x| x.depth == 0 && ["INSERT", "UPDATE", "DELETE"].contains(&x.up.as_str())) { info.kind = Kind::OtherChange; info.changes = true; }
            if first == "PRAGMA" && masked.contains('=') { info.changes = true; info.kind = Kind::OtherChange; }
        }
        "INSERT" | "REPLACE" => { info.kind = Kind::Insert; info.changes = true; }
        "UPDATE" => {
            info.kind = Kind::Update; info.changes = true;
            let p = after_modifiers(stmt, t[0].end, &["ONLY", "LOW_PRIORITY", "IGNORE", "OR", "ROLLBACK", "ABORT", "REPLACE", "FAIL"]);
            let (a, z) = raw_name(stmt, p);
            info.object = unquote(&stmt[a..z]);
        }
        "DELETE" => {
            info.kind = Kind::Delete; info.changes = true;
            let mut p = after_modifiers(stmt, t[0].end, &["LOW_PRIORITY", "QUICK", "IGNORE", "ONLY"]);
            if stmt[p..].to_uppercase().starts_with("TOP") {
                if let Some(c) = stmt[p..].find(')') { p += c + 1; }
            }
            let p = after_modifiers(stmt, p, &["FROM"]);
            let (a, z) = raw_name(stmt, p);
            info.object = unquote(&stmt[a..z]);
        }
        "DROP" => {
            info.kind = Kind::Drop; info.changes = true;
            let p = after_modifiers(stmt, t[0].end, &["TEMP", "TEMPORARY", "MATERIALIZED", "UNIQUE", "CLUSTERED", "NONCLUSTERED"]);
            let p = after_modifiers(stmt, p, &[word(if t.len() > 1 { 1 } else { 0 })]); // TABLE / VIEW / INDEX / DATABASE ...
            let p = after_modifiers(stmt, p, &["IF", "EXISTS"]);
            let (a, z) = raw_name(stmt, p);
            info.object = unquote(&stmt[a..z]);
        }
        "TRUNCATE" => {
            info.kind = Kind::Truncate; info.changes = true;
            let p = after_modifiers(stmt, t[0].end, &["TABLE"]);
            let (a, z) = raw_name(stmt, p);
            info.object = unquote(&stmt[a..z]);
        }
        "ALTER" => {
            info.changes = true;
            info.kind = Kind::OtherChange;
            if let Some(i) = t.iter().position(|x| x.depth == 0 && x.up == "DROP") {
                info.kind = Kind::AlterDrop;
                if let Some(tab) = t.iter().position(|x| x.up == "TABLE") { let (a, z) = raw_name(stmt, t[tab].end); info.object = unquote(&stmt[a..z]); }
                let _ = i;
            }
        }
        "BEGIN" => {
            // BEGIN TRANSACTION / BEGIN TRAN / BEGIN; start one. BEGIN ATOMIC / DECLARE blocks do not.
            let nxt = word(1);
            if nxt.is_empty() || ["TRANSACTION", "TRAN", "WORK", "DEFERRED", "IMMEDIATE", "EXCLUSIVE", "ISOLATION", "READ"].contains(&nxt) { info.kind = Kind::Begin; }
            else { info.changes = true; info.kind = Kind::OtherChange; }
        }
        "START" if word(1) == "TRANSACTION" => info.kind = Kind::Begin,
        "COMMIT" | "END" => info.kind = Kind::Commit,
        "ROLLBACK" => info.kind = if word(1) == "TO" { Kind::Other } else { Kind::Rollback },
        "CREATE" | "MERGE" | "GRANT" | "REVOKE" | "RENAME" | "EXEC" | "EXECUTE" | "CALL" | "VACUUM" | "REINDEX" | "ATTACH" | "DETACH" | "ANALYZE" | "SET" | "USE" | "COPY" | "LOCK" => {
            // EXEC / CALL can change anything; SET / USE do not change data
            info.changes = !["SET", "USE", "ANALYZE"].contains(&first);
            info.kind = if info.changes { Kind::OtherChange } else { Kind::Other };
        }
        _ => {}
    }
    info
}

fn plain(name: &str) -> String { name.to_lowercase() }

/// Does what the person typed match the object (full name or the last part)?
pub fn name_matches(typed: &str, object: &str) -> bool {
    let (t, o) = (plain(typed.trim()), plain(object));
    !t.is_empty() && (t == o || o.rsplit('.').next() == Some(t.as_str()))
}

/// `SELECT COUNT(*) FROM t WHERE ...` for a simple UPDATE / DELETE, else why not.
pub fn count_rewrite(stmt: &str, eng: u8) -> Result<String, String> {
    let info = classify(stmt, eng);
    if info.kind != Kind::Update && info.kind != Kind::Delete { return Err("not an UPDATE or DELETE".into()); }
    let masked = split::mask(stmt, eng);
    let t = tokens(&masked);
    let top = |w: &str| t.iter().position(|x| x.depth == 0 && x.up == w);
    let Some(wi) = top("WHERE") else { return Err("no WHERE".into()) };
    for w in ["JOIN", "RETURNING", "OUTPUT", "LIMIT", "ORDER", "USING", "TOP", "WITH", "CURRENT"] {
        if top(w).is_some() { return Err(format!("it uses {w}")); }
    }
    let (name_start, name_end) = if info.kind == Kind::Update {
        let Some(si) = top("SET") else { return Err("no SET".into()) };
        if let Some(fi) = top("FROM") { if fi < wi { return Err("it updates from another table".into()); } }
        if si > wi { return Err("unexpected order".into()); }
        let p = after_modifiers(stmt, t[0].end, &["ONLY", "LOW_PRIORITY", "IGNORE", "OR", "ROLLBACK", "ABORT", "REPLACE", "FAIL"]);
        let (a, z) = raw_name(stmt, p);
        if !masked[z..t[si].pos].trim().is_empty() { return Err("it names several tables or an alias".into()); }
        (a, z)
    } else {
        let p = after_modifiers(stmt, t[0].end, &["LOW_PRIORITY", "QUICK", "IGNORE", "ONLY"]);
        let p = after_modifiers(stmt, p, &["FROM"]);
        let (a, z) = raw_name(stmt, p);
        if !masked[z..t[wi].pos].trim().is_empty() { return Err("it names several tables or an alias".into()); }
        (a, z)
    };
    if name_end <= name_start { return Err("the table name was not found".into()); }
    let tail = stmt[t[wi].end..].trim().trim_end_matches(';').trim();
    if tail.is_empty() { return Err("empty WHERE".into()); }
    Ok(format!("SELECT COUNT(*) FROM {} WHERE {tail}", &stmt[name_start..name_end]))
}

fn preview(s: &str) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 90 { format!("{}...", one.chars().take(90).collect::<String>()) } else { one }
}

/// Everything worth a confirmation in `stmts`. `prod`: a Production connection (checks cannot be turned
/// off, names must be typed). `dev_warnings`: show the warnings on other environments.
pub fn analyze(stmts: &[Stmt], eng: u8, prod: bool, dev_warnings: bool) -> Vec<Finding> {
    let mut out = vec![];
    for s in stmts {
        let info = classify(&s.text, eng);
        let mk = |what: String, level: Level, count: Option<(Option<String>, Option<String>)>| Finding {
            line: s.line, preview: preview(&s.text), what, level, object: info.object.clone(), kind: info.kind,
            count_sql: count.as_ref().and_then(|c| c.0.clone()), count_note: count.and_then(|c| c.1),
        };
        match info.kind {
            Kind::Update | Kind::Delete if !info.has_where => {
                if prod || dev_warnings {
                    let verb = if info.kind == Kind::Update { "UPDATE" } else { "DELETE" };
                    out.push(mk(format!("{verb} without WHERE changes every row of {}", if info.object.is_empty() { "the table" } else { &info.object }), if prod { Level::TypeName } else { Level::Confirm }, None));
                }
            }
            Kind::Update | Kind::Delete if prod => {
                let (sql, note) = match count_rewrite(&s.text, eng) {
                    Ok(q) => (Some(q), None),
                    Err(why) => (None, Some(format!("The row count was skipped: the statement is too complex to rewrite safely ({why}).")))
                };
                out.push(mk(format!("{} on {} (Production)", if info.kind == Kind::Update { "UPDATE" } else { "DELETE" }, info.object), Level::Confirm, Some((sql, note))));
            }
            Kind::Drop | Kind::Truncate | Kind::AlterDrop => {
                if prod || dev_warnings {
                    let verb = match info.kind { Kind::Drop => "DROP", Kind::Truncate => "TRUNCATE", _ => "ALTER ... DROP" };
                    out.push(mk(format!("{verb} {}", info.object), if prod { Level::TypeName } else { Level::Confirm }, None));
                }
            }
            _ => {}
        }
    }
    out
}

/// Statements that change anything (blocked on an always-read-only connection).
pub fn changing(stmts: &[Stmt], eng: u8) -> Vec<(usize, String)> {
    stmts.iter().filter(|s| classify(&s.text, eng).changes).map(|s| (s.line, preview(&s.text))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::split::split;

    fn kinds(sql: &str, eng: u8) -> Vec<(Kind, bool)> { split(sql, eng).iter().map(|s| { let i = classify(&s.text, eng); (i.kind, i.has_where) }).collect() }

    #[test]
    fn update_and_delete_with_and_without_where() {
        assert_eq!(kinds("UPDATE t SET a = 1", 0), vec![(Kind::Update, false)]);
        assert_eq!(kinds("update t set a = 1 where id = 2", 0), vec![(Kind::Update, true)]);
        assert_eq!(kinds("DELETE FROM t", 0), vec![(Kind::Delete, false)]);
        assert_eq!(kinds("Delete From t Where x > 1", 0), vec![(Kind::Delete, true)]);
        // WHERE only inside a subquery, a comment or a string is no WHERE
        assert_eq!(kinds("UPDATE t SET a = (SELECT b FROM u WHERE u.id = 1)", 0), vec![(Kind::Update, false)]);
        assert_eq!(kinds("DELETE FROM t -- WHERE id = 1", 0), vec![(Kind::Delete, false)]);
        assert_eq!(kinds("DELETE FROM t /* WHERE x */", 0), vec![(Kind::Delete, false)]);
        assert_eq!(kinds("UPDATE t SET a = 'x WHERE y'", 0), vec![(Kind::Update, false)]);
        assert_eq!(kinds("UPDATE t SET a = 1 WHERE id IN (SELECT id FROM u)", 0), vec![(Kind::Update, true)]);
    }

    #[test]
    fn drop_truncate_alter_drop_and_the_rest() {
        assert_eq!(kinds("DROP TABLE x", 0)[0].0, Kind::Drop);
        assert_eq!(kinds("drop table if exists \"My Table\"", 0)[0].0, Kind::Drop);
        assert_eq!(classify("DROP TABLE IF EXISTS \"My Table\"", 4).object, "My Table");
        assert_eq!(classify("DROP INDEX ix ON t", 1).object, "ix");
        assert_eq!(kinds("TRUNCATE TABLE x", 1)[0].0, Kind::Truncate);
        assert_eq!(classify("TRUNCATE TABLE dbo.[Big Table]", 1).object, "dbo.Big Table");
        assert_eq!(kinds("ALTER TABLE t DROP COLUMN c", 1)[0].0, Kind::AlterDrop);
        assert_eq!(classify("ALTER TABLE t DROP COLUMN c", 1).object, "t");
        assert_eq!(kinds("ALTER TABLE t ADD c INT", 1)[0].0, Kind::OtherChange);
        assert_eq!(kinds("SELECT * FROM t WHERE a = 1", 0)[0].0, Kind::Select);
        assert_eq!(kinds("BEGIN; COMMIT; ROLLBACK; BEGIN TRAN; START TRANSACTION", 0).iter().map(|k| k.0).collect::<Vec<_>>(), vec![Kind::Begin, Kind::Commit, Kind::Rollback, Kind::Begin, Kind::Begin]);
        assert!(!classify("SELECT 1", 0).changes && classify("INSERT INTO t VALUES (1)", 0).changes);
    }

    #[test]
    fn scripts_are_checked_statement_by_statement() {
        let sql = "SELECT 1;\nUPDATE a SET x = 1;\nDELETE FROM b WHERE id = 3;\nDROP TABLE c;\nTRUNCATE d;";
        let s = split(sql, 0);
        let f = analyze(&s, 0, false, true);
        assert_eq!(f.iter().map(|x| (x.line, x.kind)).collect::<Vec<_>>(), vec![(2, Kind::Update), (4, Kind::Drop), (5, Kind::Truncate)]);
        assert!(f.iter().all(|x| x.level == Level::Confirm));
        // development warnings can be turned off, production ones cannot
        assert!(analyze(&s, 0, false, false).is_empty());
        let p = analyze(&s, 0, true, false);
        assert_eq!(p.len(), 4);
        assert_eq!(p.iter().filter(|x| x.level == Level::TypeName).count(), 3);
        assert_eq!(p.iter().find(|x| x.kind == Kind::Delete).unwrap().count_sql.as_deref(), Some("SELECT COUNT(*) FROM b WHERE id = 3"));
    }

    #[test]
    fn typed_name_must_match() {
        assert!(name_matches("Orders", "orders"));
        assert!(name_matches("orders", "dbo.Orders"));
        assert!(name_matches("dbo.orders", "dbo.Orders"));
        assert!(!name_matches("order", "orders"));
        assert!(!name_matches("", "orders"));
    }

    #[test]
    fn count_rewrite_simple_and_complex() {
        assert_eq!(count_rewrite("UPDATE t SET a = 1, b = 2 WHERE id = 5 AND x = 'q;'", 0).unwrap(), "SELECT COUNT(*) FROM t WHERE id = 5 AND x = 'q;'");
        assert_eq!(count_rewrite("DELETE FROM \"My T\" WHERE a > 1;", 0).unwrap(), "SELECT COUNT(*) FROM \"My T\" WHERE a > 1");
        assert_eq!(count_rewrite("delete from dbo.[Big Table] where x is null", 1).unwrap(), "SELECT COUNT(*) FROM dbo.[Big Table] WHERE x is null");
        assert_eq!(count_rewrite("UPDATE t SET a = (SELECT 1 WHERE 1=1) WHERE id = 1", 0).unwrap(), "SELECT COUNT(*) FROM t WHERE id = 1");
        assert!(count_rewrite("UPDATE t SET a = u.b FROM u WHERE u.id = t.id", 1).is_err());
        assert!(count_rewrite("DELETE FROM t USING u WHERE t.id = u.id", 4).is_err());
        assert!(count_rewrite("DELETE FROM t WHERE a = 1 LIMIT 5", 3).is_err());
        assert!(count_rewrite("UPDATE t SET a = 1 WHERE b = 2 RETURNING id", 4).is_err());
        assert!(count_rewrite("DELETE TOP (5) FROM t WHERE a = 1", 1).is_err());
        assert!(count_rewrite("UPDATE t JOIN u ON t.id = u.id SET t.a = 1 WHERE u.b = 2", 3).is_err());
        assert!(count_rewrite("UPDATE t SET a = 1", 0).is_err());
        assert!(count_rewrite("SELECT 1", 0).is_err());
    }
}
