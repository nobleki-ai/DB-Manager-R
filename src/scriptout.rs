//! Script out: CREATE statements (tables, keys, indexes, views, routines, triggers) and INSERT statements for
//! SQLite, SQL Server, Access, MySQL / MariaDB and PostgreSQL, in dependency order, as one script.
use crate::db::{qi, Session};
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ColDef {
    pub name: String,
    /// the type as the engine writes it (`varchar(50)`, `numeric(10,2)` ...)
    pub ty: String,
    pub not_null: bool,
    pub default: Option<String>,
    pub identity: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableDef {
    pub name: String,
    pub cols: Vec<ColDef>,
    /// the engine gave the complete CREATE TABLE (SQLite, MySQL): it already holds keys and foreign keys
    pub raw_create: Option<String>,
    pub pk: Vec<String>,
    pub uniques: Vec<(String, Vec<String>)>,
    pub checks: Vec<(String, String)>,
    /// (referenced table, complete ALTER TABLE ... ADD CONSTRAINT statement)
    pub fks: Vec<(String, String)>,
    /// tables this one points to (also for raw CREATE statements), for the order
    pub refs: Vec<String>,
    /// statements that follow the table: indexes
    pub after: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Schema {
    pub tables: Vec<TableDef>,
    /// (name, complete CREATE VIEW)
    pub views: Vec<(String, String)>,
    /// (kind, name, complete CREATE statement): procedures, functions, triggers
    pub routines: Vec<(String, String, String)>,
}

#[derive(Clone, Debug)]
pub struct Opts {
    pub schema: bool,
    pub data: bool,
    pub drop_if_exists: bool,
    /// SQL Server: `GO` between batches
    pub go: bool,
    pub rows_per_insert: usize,
    pub views_routines: bool,
}

impl Opts {
    pub fn for_engine(eng: u8) -> Opts {
        Opts { schema: true, data: true, drop_if_exists: false, go: eng == 1, rows_per_insert: if eng == 2 { 1 } else { 500 }, views_routines: true }
    }
}

// ---------------------------------------------------------------- literals

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lit {
    Text,
    Num,
    Bool,
    Binary,
}

pub fn lit_kind(eng: u8, ty: &str) -> Lit {
    let t = ty.to_lowercase();
    if t.contains("blob") || t.contains("binary") || t.contains("bytea") || t == "image" { return Lit::Binary; }
    if t == "bool" || t == "boolean" || (eng == 1 && t == "bit") { return if eng == 4 { Lit::Bool } else { Lit::Num }; }
    if t.contains("char") || t.contains("text") || t.contains("clob") || t.contains("date") || t.contains("time") || t.contains("uuid") || t.contains("json") || t.contains("xml") || t.contains("guid") || t.contains("unique") { return Lit::Text; }
    if ["int", "real", "floa", "doub", "dec", "num", "money", "serial", "bit", "year"].iter().any(|k| t.contains(k)) { return Lit::Num; }
    Lit::Text
}

/// A value as the engine's literal. Binary values arrive as hex digits (see `select_expr`).
pub fn literal(eng: u8, kind: Lit, v: &str) -> String {
    if v == "NULL" { return "NULL".into(); }
    match kind {
        Lit::Num => {
            let t = v.trim();
            if t.parse::<f64>().map(|f| f.is_finite()).unwrap_or(false) { return t.to_string(); }
            match t.to_lowercase().as_str() { "true" | "t" => "1".into(), "false" | "f" => "0".into(), _ => format!("'{}'", t.replace('\'', "''")) }
        }
        Lit::Bool => match v.trim().to_lowercase().as_str() { "t" | "true" | "1" => "TRUE".into(), _ => "FALSE".into() },
        Lit::Binary => {
            let h: String = v.chars().filter(|c| c.is_ascii_hexdigit()).collect();
            match eng { 1 => format!("0x{h}"), 4 => format!("'\\x{h}'"), _ => format!("X'{h}'") }
        }
        Lit::Text => {
            let mut q = v.replace('\'', "''");
            if eng == 3 { q = q.replace('\\', "\\\\"); }
            if eng == 1 { format!("N'{q}'") } else { format!("'{q}'") }
        }
    }
}

/// How a column is read for the data script (binary columns as hex text).
pub fn select_expr(eng: u8, name: &str, kind: Lit) -> String {
    let q = qi(eng, name);
    if kind != Lit::Binary { return q; }
    match eng { 0 => format!("CASE WHEN {q} IS NULL THEN NULL ELSE hex({q}) END"), 3 => format!("HEX({q})"), 4 => format!("encode({q}, 'hex')"), 1 => format!("CONVERT(VARCHAR(MAX), {q}, 2)"), _ => q }
}

// ---------------------------------------------------------------- order

/// Tables in dependency order (a table after the tables it points to) and a note for every cycle.
pub fn order_tables(tables: &[TableDef]) -> (Vec<usize>, Vec<String>) {
    let n = tables.len();
    let idx = |name: &str| tables.iter().position(|t| t.name.eq_ignore_ascii_case(name));
    let deps: Vec<Vec<usize>> = tables.iter().enumerate().map(|(i, t)| {
        let mut d: Vec<usize> = t.refs.iter().filter_map(|r| idx(r)).filter(|j| *j != i).collect();
        d.sort(); d.dedup(); d
    }).collect();
    let mut done = vec![false; n];
    let mut order = vec![];
    loop {
        let mut progressed = false;
        for i in 0..n {
            if !done[i] && deps[i].iter().all(|j| done[*j]) { done[i] = true; order.push(i); progressed = true; }
        }
        if !progressed { break; }
    }
    let mut notes = vec![];
    let left: Vec<usize> = (0..n).filter(|i| !done[*i]).collect();
    if !left.is_empty() {
        notes.push(format!("Circular foreign keys between: {}. Their foreign keys are added after all tables are created; load data with checks off if the engine needs it.", left.iter().map(|i| tables[*i].name.clone()).collect::<Vec<_>>().join(", ")));
        order.extend(left);
    }
    for t in tables { if t.refs.iter().any(|r| r.eq_ignore_ascii_case(&t.name)) { notes.push(format!("{} refers to itself (a self-referencing foreign key); rows are inserted in key order.", t.name)); } }
    (order, notes)
}

/// Views after the views they use.
pub fn order_views(views: &[(String, String)]) -> Vec<usize> {
    let n = views.len();
    let uses = |a: usize, b: usize| {
        // does view a mention view b as a whole word?
        let (sql, name) = (views[a].1.to_lowercase(), views[b].0.to_lowercase());
        sql.match_indices(&name).any(|(p, _)| {
            let before = sql[..p].chars().last().map(|c| !(c.is_alphanumeric() || c == '_')).unwrap_or(true);
            let after = sql[p + name.len()..].chars().next().map(|c| !(c.is_alphanumeric() || c == '_')).unwrap_or(true);
            before && after
        })
    };
    let mut done = vec![false; n];
    let mut order = vec![];
    for _ in 0..n {
        for i in 0..n {
            if !done[i] && (0..n).all(|j| j == i || done[j] || !uses(i, j)) { done[i] = true; order.push(i); }
        }
    }
    order.extend((0..n).filter(|i| !done[*i]));
    order
}

// ---------------------------------------------------------------- the schema script

fn sep(eng: u8, o: &Opts, out: &mut String) {
    if eng == 1 && o.go { out.push_str("GO\n"); }
}

pub fn create_table_sql(eng: u8, t: &TableDef) -> String {
    if let Some(r) = &t.raw_create { return r.trim().trim_end_matches(';').to_string(); }
    let mut lines: Vec<String> = t.cols.iter().map(|c| {
        let mut l = format!("  {} {}", qi(eng, &c.name), c.ty);
        if c.identity && eng == 1 { l.push_str(" IDENTITY(1,1)"); }
        if c.not_null { l.push_str(" NOT NULL"); }
        if let Some(d) = &c.default { l.push_str(&format!(" DEFAULT {d}")); }
        l
    }).collect();
    let list = |cols: &[String]| cols.iter().map(|c| qi(eng, c)).collect::<Vec<_>>().join(", ");
    if !t.pk.is_empty() { lines.push(format!("  PRIMARY KEY ({})", list(&t.pk))); }
    for (n, c) in &t.uniques { lines.push(format!("  CONSTRAINT {} UNIQUE ({})", qi(eng, n), list(c))); }
    for (n, e) in &t.checks { lines.push(format!("  CONSTRAINT {} CHECK {}", qi(eng, n), if e.trim_start().starts_with('(') { e.trim().to_string() } else { format!("({})", e.trim()) })); }
    format!("CREATE TABLE {} (\n{}\n)", qi(eng, &t.name), lines.join(",\n"))
}

/// The schema part of the script. Returns the text and notes for the person (cycles and so on).
pub fn schema_script(eng: u8, s: &Schema, o: &Opts) -> (String, Vec<String>) {
    let (order, notes) = order_tables(&s.tables);
    let mut out = String::new();
    let stmt = |out: &mut String, sql: &str| { out.push_str(sql.trim().trim_end_matches(';')); out.push_str(";\n"); sep(eng, o, out); };
    if eng == 3 { out.push_str("SET FOREIGN_KEY_CHECKS = 0;\n"); }
    if o.drop_if_exists {
        if o.views_routines {
            for (kind, name, _) in s.routines.iter().filter(|r| r.0 == "TRIGGER") { let _ = kind; stmt(&mut out, &format!("DROP TRIGGER IF EXISTS {}", qi(eng, name))); }
            for v in order_views(&s.views).into_iter().rev() { stmt(&mut out, &format!("DROP VIEW IF EXISTS {}", qi(eng, &s.views[v].0))); }
        }
        for i in order.iter().rev() {
            if eng == 4 { stmt(&mut out, &format!("DROP TABLE IF EXISTS {} CASCADE", qi(eng, &s.tables[*i].name))); }
            else { stmt(&mut out, &format!("DROP TABLE IF EXISTS {}", qi(eng, &s.tables[*i].name))); }
        }
    }
    for i in &order {
        let t = &s.tables[*i];
        stmt(&mut out, &create_table_sql(eng, t));
    }
    for i in &order { for a in &s.tables[*i].after { stmt(&mut out, a); } }
    for i in &order { for (_, a) in &s.tables[*i].fks { stmt(&mut out, a); } }
    if o.views_routines {
        for v in order_views(&s.views) { stmt(&mut out, &s.views[v].1); }
        for (kind, name, sql) in &s.routines {
            if eng == 3 && kind != "VIEW" {
                out.push_str(&format!("DELIMITER //\n{}//\nDELIMITER ;\n", sql.trim().trim_end_matches(';')));
            } else if eng == 4 || eng == 0 {
                // PostgreSQL function bodies hold semicolons; the splitter keeps $$ bodies and BEGIN ... END whole
                stmt(&mut out, sql);
            } else { stmt(&mut out, sql); }
            let _ = name;
        }
    }
    if eng == 3 { out.push_str("SET FOREIGN_KEY_CHECKS = 1;\n"); }
    (out, notes)
}

// ---------------------------------------------------------------- reading the schema

fn rows(s: &mut Session, sql: &str) -> Result<Vec<Vec<String>>, String> { Ok(s.run(sql)?.rows) }

fn nullv(v: &str) -> Option<String> { if v == "NULL" { None } else { Some(v.to_string()) } }

fn sqlite_schema(s: &mut Session, only: Option<&[String]>) -> Result<Schema, String> {
    let mut sc = Schema::default();
    let wanted = |n: &str| only.map(|o| o.iter().any(|x| x.eq_ignore_ascii_case(n))).unwrap_or(true);
    for r in rows(s, "SELECT name, sql FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND sql IS NOT NULL ORDER BY name")? {
        if !wanted(&r[0]) { continue; }
        let mut t = TableDef { name: r[0].clone(), raw_create: Some(r[1].clone()), ..Default::default() };
        for c in rows(s, &format!("PRAGMA table_info({})", qi(0, &t.name)))? {
            t.cols.push(ColDef { name: c[1].clone(), ty: c[2].clone(), not_null: c[3] == "1", default: nullv(&c[4]), identity: false });
        }
        for f in rows(s, &format!("PRAGMA foreign_key_list({})", qi(0, &t.name)))? { t.refs.push(f[2].clone()); }
        sc.tables.push(t);
    }
    for r in rows(s, "SELECT name, tbl_name, sql FROM sqlite_master WHERE type = 'index' AND sql IS NOT NULL ORDER BY name")? {
        if let Some(t) = sc.tables.iter_mut().find(|t| t.name == r[1]) { t.after.push(r[2].clone()); }
    }
    if only.is_none() {
        for r in rows(s, "SELECT name, sql FROM sqlite_master WHERE type = 'view' AND sql IS NOT NULL ORDER BY name")? { sc.views.push((r[0].clone(), r[1].clone())); }
        for r in rows(s, "SELECT name, sql FROM sqlite_master WHERE type = 'trigger' AND sql IS NOT NULL ORDER BY name")? { sc.routines.push(("TRIGGER".into(), r[0].clone(), r[1].clone())); }
    }
    Ok(sc)
}

fn mysql_schema(s: &mut Session, only: Option<&[String]>) -> Result<Schema, String> {
    let mut sc = Schema::default();
    let wanted = |n: &str| only.map(|o| o.iter().any(|x| x.eq_ignore_ascii_case(n))).unwrap_or(true);
    for r in rows(s, "SHOW FULL TABLES WHERE Table_type = 'BASE TABLE'")? {
        if !wanted(&r[0]) { continue; }
        let create = rows(s, &format!("SHOW CREATE TABLE {}", qi(3, &r[0])))?;
        let mut t = TableDef { name: r[0].clone(), raw_create: create.first().and_then(|c| c.get(1)).cloned(), ..Default::default() };
        for c in s.schema(&t.name)?.0 { t.cols.push(ColDef { name: c.0, ty: c.1.replace(" PRIMARY KEY", "").replace(" NOT NULL", ""), ..Default::default() }); }
        let tn = t.name.replace('\'', "''");
        for f in rows(s, &format!("SELECT DISTINCT REFERENCED_TABLE_NAME FROM information_schema.KEY_COLUMN_USAGE WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = '{tn}' AND REFERENCED_TABLE_NAME IS NOT NULL"))? { t.refs.push(f[0].clone()); }
        sc.tables.push(t);
    }
    if only.is_none() {
        for r in rows(s, "SHOW FULL TABLES WHERE Table_type = 'VIEW'")? {
            if let Some(c) = rows(s, &format!("SHOW CREATE VIEW {}", qi(3, &r[0])))?.first() { sc.views.push((r[0].clone(), c[1].clone())); }
        }
        for r in rows(s, "SELECT ROUTINE_TYPE, ROUTINE_NAME FROM information_schema.ROUTINES WHERE ROUTINE_SCHEMA = DATABASE()")? {
            if let Some(c) = rows(s, &format!("SHOW CREATE {} {}", r[0], qi(3, &r[1])))?.first() { sc.routines.push((r[0].clone(), r[1].clone(), c.get(2).cloned().unwrap_or_default())); }
        }
        for r in rows(s, "SHOW TRIGGERS")? {
            if let Some(c) = rows(s, &format!("SHOW CREATE TRIGGER {}", qi(3, &r[0])))?.first() { sc.routines.push(("TRIGGER".into(), r[0].clone(), c.get(2).cloned().unwrap_or_default())); }
        }
    }
    Ok(sc)
}

fn pg_schema(s: &mut Session, only: Option<&[String]>) -> Result<Schema, String> {
    let mut sc = Schema::default();
    let wanted = |n: &str| only.map(|o| o.iter().any(|x| x.eq_ignore_ascii_case(n))).unwrap_or(true);
    for r in rows(s, "SELECT table_name FROM information_schema.tables WHERE table_schema = 'public' AND table_type = 'BASE TABLE' ORDER BY 1")? {
        if !wanted(&r[0]) { continue; }
        let rc = format!("'{}'::regclass", qi(4, &r[0]).replace('\'', "''"));
        let mut t = TableDef { name: r[0].clone(), ..Default::default() };
        for c in rows(s, &format!("SELECT a.attname, format_type(a.atttypid, a.atttypmod), a.attnotnull, pg_get_expr(d.adbin, d.adrelid) FROM pg_attribute a LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum WHERE a.attrelid = {rc} AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum"))? {
            t.cols.push(ColDef { name: c[0].clone(), ty: c[1].clone(), not_null: c[2] == "t" || c[2] == "true", default: nullv(&c[3]), identity: false });
        }
        for c in rows(s, &format!("SELECT conname, contype, pg_get_constraintdef(oid), confrelid::regclass::text FROM pg_constraint WHERE conrelid = {rc} ORDER BY contype, conname"))? {
            match c[1].as_str() {
                "p" => t.pk = bracket_cols(&c[2]),
                "u" => t.uniques.push((c[0].clone(), bracket_cols(&c[2]))),
                "c" => t.checks.push((c[0].clone(), c[2].trim_start_matches("CHECK").trim().to_string())),
                "f" => {
                    let target = c[3].trim_matches('"').to_string();
                    t.refs.push(target.clone());
                    t.fks.push((target, format!("ALTER TABLE {} ADD CONSTRAINT {} {}", qi(4, &t.name), qi(4, &c[0]), c[2])));
                }
                _ => {}
            }
        }
        for c in rows(s, &format!("SELECT indexname, indexdef FROM pg_indexes WHERE schemaname = 'public' AND tablename = '{}'", r[0].replace('\'', "''")))? {
            let backs_constraint = t.pk.is_empty().then_some(false).unwrap_or(false) || t.uniques.iter().any(|(n, _)| *n == c[0]) || c[0].ends_with("_pkey");
            if !backs_constraint { t.after.push(c[1].clone()); }
        }
        sc.tables.push(t);
    }
    if only.is_none() {
        for r in rows(s, "SELECT table_name, view_definition FROM information_schema.views WHERE table_schema = 'public'")? {
            sc.views.push((r[0].clone(), format!("CREATE VIEW {} AS {}", qi(4, &r[0]), r[1].trim().trim_end_matches(';'))));
        }
        for r in rows(s, "SELECT p.proname, pg_get_functiondef(p.oid) FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace WHERE n.nspname = 'public' AND p.prokind IN ('f', 'p') ORDER BY p.proname")? {
            sc.routines.push(("FUNCTION".into(), r[0].clone(), r[1].clone()));
        }
        for r in rows(s, "SELECT t.tgname, pg_get_triggerdef(t.oid) FROM pg_trigger t JOIN pg_class c ON c.oid = t.tgrelid JOIN pg_namespace n ON n.oid = c.relnamespace WHERE NOT t.tgisinternal AND n.nspname = 'public'")? {
            sc.routines.push(("TRIGGER".into(), r[0].clone(), r[1].clone()));
        }
    }
    Ok(sc)
}

/// "PRIMARY KEY (a, b)" -> [a, b]
fn bracket_cols(def: &str) -> Vec<String> {
    let (a, b) = (def.find('('), def.rfind(')'));
    match (a, b) { (Some(a), Some(b)) if b > a => def[a + 1..b].split(',').map(|c| c.trim().trim_matches('"').to_string()).collect(), _ => vec![] }
}

fn mssql_type(name: &str, max_len: &str, prec: &str, scale: &str) -> String {
    let n = name.to_lowercase();
    let len: i64 = max_len.parse().unwrap_or(0);
    match n.as_str() {
        "varchar" | "char" | "varbinary" | "binary" => if len < 0 { format!("{n}(MAX)") } else { format!("{n}({len})") },
        "nvarchar" | "nchar" => if len < 0 { format!("{n}(MAX)") } else { format!("{n}({})", len / 2) },
        "decimal" | "numeric" => format!("{n}({prec},{scale})"),
        "datetime2" | "time" | "datetimeoffset" => format!("{n}({scale})"),
        _ => n,
    }
}

fn mssql_schema(s: &mut Session, only: Option<&[String]>) -> Result<Schema, String> {
    let mut sc = Schema::default();
    let wanted = |n: &str| only.map(|o| o.iter().any(|x| x.eq_ignore_ascii_case(n))).unwrap_or(true);
    for r in rows(s, "SELECT name FROM sys.tables WHERE is_ms_shipped = 0 ORDER BY name")? {
        if !wanted(&r[0]) { continue; }
        let id = format!("OBJECT_ID(N'{}')", qi(1, &r[0]).replace('\'', "''"));
        let mut t = TableDef { name: r[0].clone(), ..Default::default() };
        for c in rows(s, &format!("SELECT c.name, ty.name, c.max_length, c.precision, c.scale, c.is_nullable, c.is_identity, dc.definition FROM sys.columns c JOIN sys.types ty ON c.user_type_id = ty.user_type_id LEFT JOIN sys.default_constraints dc ON dc.object_id = c.default_object_id WHERE c.object_id = {id} ORDER BY c.column_id"))? {
            t.cols.push(ColDef { name: c[0].clone(), ty: mssql_type(&c[1], &c[2], &c[3], &c[4]), not_null: c[5] == "0" || c[5].eq_ignore_ascii_case("false"), identity: c[6] == "1" || c[6].eq_ignore_ascii_case("true"), default: nullv(&c[7]) });
        }
        for c in rows(s, &format!("SELECT i.name, i.is_primary_key, i.is_unique_constraint, i.is_unique, STRING_AGG(c.name, ',') WITHIN GROUP (ORDER BY ic.key_ordinal) FROM sys.indexes i JOIN sys.index_columns ic ON ic.object_id = i.object_id AND ic.index_id = i.index_id JOIN sys.columns c ON c.object_id = ic.object_id AND c.column_id = ic.column_id WHERE i.object_id = {id} AND i.type > 0 AND ic.is_included_column = 0 GROUP BY i.name, i.is_primary_key, i.is_unique_constraint, i.is_unique"))? {
            let cols: Vec<String> = c[4].split(',').map(|x| x.to_string()).collect();
            let yes = |v: &str| v == "1" || v.eq_ignore_ascii_case("true");
            if yes(&c[1]) { t.pk = cols; }
            else if yes(&c[2]) { t.uniques.push((c[0].clone(), cols)); }
            else { t.after.push(format!("CREATE {}INDEX {} ON {} ({})", if yes(&c[3]) { "UNIQUE " } else { "" }, qi(1, &c[0]), qi(1, &t.name), cols.iter().map(|x| qi(1, x)).collect::<Vec<_>>().join(", "))); }
        }
        for c in rows(s, &format!("SELECT name, definition FROM sys.check_constraints WHERE parent_object_id = {id}"))? { t.checks.push((c[0].clone(), c[1].clone())); }
        for c in rows(s, &format!("SELECT fk.name, OBJECT_NAME(fk.referenced_object_id), STRING_AGG(pc.name, ',') WITHIN GROUP (ORDER BY fkc.constraint_column_id), STRING_AGG(rc.name, ',') WITHIN GROUP (ORDER BY fkc.constraint_column_id) FROM sys.foreign_keys fk JOIN sys.foreign_key_columns fkc ON fkc.constraint_object_id = fk.object_id JOIN sys.columns pc ON pc.object_id = fkc.parent_object_id AND pc.column_id = fkc.parent_column_id JOIN sys.columns rc ON rc.object_id = fkc.referenced_object_id AND rc.column_id = fkc.referenced_column_id WHERE fk.parent_object_id = {id} GROUP BY fk.name, fk.referenced_object_id"))? {
            let q = |l: &str| l.split(',').map(|x| qi(1, x)).collect::<Vec<_>>().join(", ");
            t.refs.push(c[1].clone());
            t.fks.push((c[1].clone(), format!("ALTER TABLE {} ADD CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({})", qi(1, &t.name), qi(1, &c[0]), q(&c[2]), qi(1, &c[1]), q(&c[3]))));
        }
        sc.tables.push(t);
    }
    if only.is_none() {
        for r in rows(s, "SELECT o.name, o.type, m.definition FROM sys.sql_modules m JOIN sys.objects o ON o.object_id = m.object_id WHERE o.is_ms_shipped = 0 AND o.type IN ('V', 'P', 'FN', 'IF', 'TF', 'TR') ORDER BY o.create_date")? {
            let def = r[2].trim().to_string();
            match r[1].trim() { "V" => sc.views.push((r[0].clone(), def)), "TR" => sc.routines.push(("TRIGGER".into(), r[0].clone(), def)), "P" => sc.routines.push(("PROCEDURE".into(), r[0].clone(), def)), _ => sc.routines.push(("FUNCTION".into(), r[0].clone(), def)) }
        }
    }
    Ok(sc)
}

/// Access: tables and column types only (the driver reports no keys, indexes or relations through ODBC here).
fn access_schema(s: &mut Session, only: Option<&[String]>) -> Result<Schema, String> {
    let mut sc = Schema::default();
    for name in s.list_tables()? {
        if only.map(|o| !o.iter().any(|x| x.eq_ignore_ascii_case(&name))).unwrap_or(false) { continue; }
        let mut t = TableDef { name: name.clone(), ..Default::default() };
        for (c, d) in s.schema(&name)?.0 {
            let d = d.to_lowercase();
            let ty = if d.contains("varchar") && !d.contains("long") { "TEXT(255)" } else if d.contains("longvarchar") { "MEMO" } else if d.contains("timestamp") || d.contains("date") { "DATETIME" } else if d.contains("double") || d.contains("float") || d.contains("real") { "DOUBLE" } else if d.contains("bit") { "YESNO" } else if d.contains("binary") { "LONGBINARY" } else if d.contains("int") { "LONG" } else if d.contains("numeric") || d.contains("decimal") { "CURRENCY" } else { "TEXT(255)" };
            t.cols.push(ColDef { name: c, ty: ty.into(), ..Default::default() });
        }
        sc.tables.push(t);
    }
    Ok(sc)
}

/// Read the schema (`only` = just these tables, without views and routines).
pub fn read_schema(s: &mut Session, only: Option<&[String]>) -> Result<Schema, String> {
    match s.engine() { 0 => sqlite_schema(s, only), 1 => mssql_schema(s, only), 2 => access_schema(s, only), 3 => mysql_schema(s, only), _ => pg_schema(s, only) }
}

// ---------------------------------------------------------------- the data script

/// Stream every row of the tables as multi-row INSERT statements.
pub fn write_data(s: &mut Session, sc: &Schema, o: &Opts, out: &mut dyn Write, cancel: &AtomicBool, progress: &AtomicU64) -> Result<u64, String> {
    let eng = s.engine();
    let (order, _) = order_tables(&sc.tables);
    let mut total = 0u64;
    let io = |e: std::io::Error| e.to_string();
    if eng == 3 { writeln!(out, "SET FOREIGN_KEY_CHECKS = 0;").map_err(io)?; }
    for i in order {
        let t = &sc.tables[i];
        if t.cols.is_empty() { continue; }
        let kinds: Vec<Lit> = t.cols.iter().map(|c| lit_kind(eng, &c.ty)).collect();
        let sel = format!("SELECT {} FROM {}", t.cols.iter().zip(&kinds).map(|(c, k)| select_expr(eng, &c.name, *k)).collect::<Vec<_>>().join(", "), qi(eng, &t.name));
        let head = format!("INSERT INTO {} ({}) VALUES", qi(eng, &t.name), t.cols.iter().map(|c| qi(eng, &c.name)).collect::<Vec<_>>().join(", "));
        let ident = eng == 1 && t.cols.iter().any(|c| c.identity);
        if ident { writeln!(out, "SET IDENTITY_INSERT {} ON;", qi(eng, &t.name)).map_err(io)?; }
        let mut batch: Vec<String> = vec![];
        let mut werr: Option<String> = None;
        let flush = |batch: &mut Vec<String>, out: &mut dyn Write| -> Result<(), String> {
            if batch.is_empty() { return Ok(()); }
            writeln!(out, "{head}\n{};", batch.join(",\n")).map_err(|e| e.to_string())?;
            batch.clear();
            Ok(())
        };
        let n = o.rows_per_insert.max(1);
        let r = s.stream(&sel, &[], cancel, &mut |_| {}, &mut |row| {
            let vals: Vec<String> = row.iter().zip(&kinds).map(|(v, k)| literal(eng, *k, v)).collect();
            batch.push(format!("({})", vals.join(", ")));
            total += 1;
            if total % 500 == 0 { progress.store(total, Ordering::Relaxed); }
            if batch.len() >= n { if let Err(e) = flush(&mut batch, out) { werr = Some(e); return false; } }
            true
        });
        r?;
        if let Some(e) = werr { return Err(e); }
        flush(&mut batch, out)?;
        if ident { writeln!(out, "SET IDENTITY_INSERT {} OFF;", qi(eng, &t.name)).map_err(io)?; }
        if eng == 1 && o.go { writeln!(out, "GO").map_err(io)?; }
    }
    if eng == 3 { writeln!(out, "SET FOREIGN_KEY_CHECKS = 1;").map_err(io)?; }
    progress.store(total, Ordering::Relaxed);
    Ok(total)
}

/// The whole script into a file (temporary file next to it, renamed when finished). Returns the rows written.
pub fn script_to_file(s: &mut Session, only: Option<&[String]>, o: &Opts, target: &std::path::Path, cancel: &AtomicBool, progress: &AtomicU64) -> Result<(u64, Vec<String>), String> {
    let eng = s.engine();
    let parent = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
    let tmp = tempfile::Builder::new().prefix(".dbmanager-script-").suffix(".tmp").tempfile_in(parent).map_err(|e| e.to_string())?;
    let mut w = std::io::BufWriter::new(tmp.reopen().map_err(|e| e.to_string())?);
    let sc = read_schema(s, only)?;
    let mut notes = vec![];
    writeln!(w, "-- Script made by DB Manager -R").map_err(|e| e.to_string())?;
    if o.schema {
        let (text, n) = schema_script(eng, &sc, o);
        notes = n;
        for l in &notes { writeln!(w, "-- NOTE: {l}").map_err(|e| e.to_string())?; }
        w.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    }
    let mut rows = 0;
    if o.data { rows = write_data(s, &sc, o, &mut w, cancel, progress)?; }
    w.flush().map_err(|e| e.to_string())?;
    drop(w);
    if cancel.load(Ordering::Relaxed) { return Err(crate::fetch::CANCELLED.into()); }
    tmp.persist(target).map_err(|e| format!("Could not put the finished file in place: {}", e.error))?;
    Ok((rows, notes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(name: &str, refs: &[&str]) -> TableDef { TableDef { name: name.into(), refs: refs.iter().map(|s| s.to_string()).collect(), ..Default::default() } }

    #[test]
    fn tables_come_after_the_tables_they_point_to() {
        let tables = vec![t("order_items", &["orders", "products"]), t("orders", &["customers"]), t("customers", &[]), t("products", &[])];
        let (o, notes) = order_tables(&tables);
        let pos = |n: &str| o.iter().position(|i| tables[*i].name == n).unwrap();
        assert!(pos("customers") < pos("orders") && pos("orders") < pos("order_items") && pos("products") < pos("order_items"));
        assert!(notes.is_empty());
    }

    #[test]
    fn self_references_are_fine_and_cycles_are_reported_clearly() {
        let (o, notes) = order_tables(&[t("emp", &["emp"]), t("dept", &[])]);
        assert_eq!(o.len(), 2);
        assert!(notes.iter().any(|n| n.contains("refers to itself")));
        let tables = vec![t("a", &["b"]), t("b", &["a"]), t("c", &[])];
        let (o, notes) = order_tables(&tables);
        assert_eq!(o.len(), 3);
        assert_eq!(tables[o[0]].name, "c");
        assert!(notes.iter().any(|n| n.contains("Circular foreign keys between: a, b")), "{notes:?}");
    }

    #[test]
    fn views_follow_the_views_they_use() {
        let v = vec![("v2".to_string(), "CREATE VIEW v2 AS SELECT * FROM v1".to_string()), ("v1".to_string(), "CREATE VIEW v1 AS SELECT * FROM t".to_string())];
        assert_eq!(order_views(&v), vec![1, 0]);
        // a longer name that merely contains another is not a use
        let v = vec![("a".to_string(), "CREATE VIEW a AS SELECT * FROM abcd".to_string()), ("abc".to_string(), "CREATE VIEW abc AS SELECT 1".to_string())];
        assert_eq!(order_views(&v), vec![0, 1]);
    }

    #[test]
    fn literals_per_engine() {
        assert_eq!(literal(0, Lit::Text, "O'Neil"), "'O''Neil'");
        assert_eq!(literal(1, Lit::Text, "x"), "N'x'");
        assert_eq!(literal(3, Lit::Text, "a\\b"), "'a\\\\b'");
        assert_eq!(literal(4, Lit::Text, "a\\b"), "'a\\b'");
        assert_eq!(literal(0, Lit::Text, "NULL"), "NULL");
        assert_eq!(literal(0, Lit::Num, " 12.5 "), "12.5");
        assert_eq!(literal(0, Lit::Num, "true"), "1");
        assert_eq!(literal(4, Lit::Bool, "t"), "TRUE");
        assert_eq!(literal(4, Lit::Bool, "f"), "FALSE");
        assert_eq!(literal(0, Lit::Binary, "DEADBEEF"), "X'DEADBEEF'");
        assert_eq!(literal(3, Lit::Binary, "00ff"), "X'00ff'");
        assert_eq!(literal(1, Lit::Binary, "00FF"), "0x00FF");
        assert_eq!(literal(4, Lit::Binary, "00ff"), "'\\x00ff'");
        assert_eq!(literal(0, Lit::Text, "2020-01-01 10:00:00"), "'2020-01-01 10:00:00'");
        assert_eq!(lit_kind(0, "BLOB"), Lit::Binary);
        assert_eq!(lit_kind(1, "varbinary(MAX)"), Lit::Binary);
        assert_eq!(lit_kind(4, "bytea"), Lit::Binary);
        assert_eq!(lit_kind(4, "boolean"), Lit::Bool);
        assert_eq!(lit_kind(1, "bit"), Lit::Num);
        assert_eq!(lit_kind(3, "decimal(10,2)"), Lit::Num);
        assert_eq!(lit_kind(1, "datetime2(7)"), Lit::Text);
        assert_eq!(select_expr(0, "pic", Lit::Binary), "CASE WHEN \"pic\" IS NULL THEN NULL ELSE hex(\"pic\") END");
        assert_eq!(select_expr(1, "pic", Lit::Binary), "CONVERT(VARCHAR(MAX), [pic], 2)");
        assert_eq!(select_expr(4, "pic", Lit::Binary), "encode(\"pic\", 'hex')");
        assert_eq!(select_expr(0, "n", Lit::Num), "\"n\"");
    }

    #[test]
    fn generated_create_table_per_engine() {
        let tab = TableDef {
            name: "My T".into(),
            cols: vec![ColDef { name: "id".into(), ty: "int".into(), not_null: true, identity: true, ..Default::default() }, ColDef { name: "name".into(), ty: "nvarchar(50)".into(), default: Some("'x'".into()), ..Default::default() }],
            pk: vec!["id".into()], uniques: vec![("uq".into(), vec!["name".into()])], checks: vec![("ck".into(), "[id] > 0".into())],
            ..Default::default()
        };
        let s = create_table_sql(1, &tab);
        assert_eq!(s, "CREATE TABLE [My T] (\n  [id] int IDENTITY(1,1) NOT NULL,\n  [name] nvarchar(50) DEFAULT 'x',\n  PRIMARY KEY ([id]),\n  CONSTRAINT [uq] UNIQUE ([name]),\n  CONSTRAINT [ck] CHECK ([id] > 0)\n)");
        let s = create_table_sql(4, &tab);
        assert!(s.starts_with("CREATE TABLE \"My T\" (") && !s.contains("IDENTITY"));
        // a raw CREATE from the engine is kept as it is
        let raw = TableDef { name: "t".into(), raw_create: Some("CREATE TABLE t (a INTEGER);".into()), ..Default::default() };
        assert_eq!(create_table_sql(0, &raw), "CREATE TABLE t (a INTEGER)");
    }

    #[test]
    fn schema_script_order_drops_go_and_foreign_keys_last() {
        let mut a = t("child", &["parent"]);
        a.cols = vec![ColDef { name: "id".into(), ty: "int".into(), ..Default::default() }];
        a.fks = vec![("parent".into(), "ALTER TABLE [child] ADD CONSTRAINT [fk] FOREIGN KEY ([id]) REFERENCES [parent] ([id])".into())];
        let mut b = t("parent", &[]);
        b.cols = vec![ColDef { name: "id".into(), ty: "int".into(), ..Default::default() }];
        let sc = Schema { tables: vec![a, b], views: vec![("v".into(), "CREATE VIEW [v] AS SELECT 1 AS x".into())], routines: vec![] };
        let o = Opts { drop_if_exists: true, ..Opts::for_engine(1) };
        let (text, notes) = schema_script(1, &sc, &o);
        assert!(notes.is_empty());
        let pos = |p: &str| text.find(p).unwrap_or_else(|| panic!("{p} in {text}"));
        assert!(pos("DROP VIEW IF EXISTS [v]") < pos("DROP TABLE IF EXISTS [child]"));
        assert!(pos("DROP TABLE IF EXISTS [child]") < pos("DROP TABLE IF EXISTS [parent]"));
        assert!(pos("CREATE TABLE [parent]") < pos("CREATE TABLE [child]"));
        assert!(pos("CREATE TABLE [child]") < pos("ADD CONSTRAINT [fk]"));
        assert!(pos("ADD CONSTRAINT [fk]") < pos("CREATE VIEW [v]"));
        assert!(text.contains("GO\n"));
        // other engines: no GO
        let (text, _) = schema_script(4, &sc, &Opts::for_engine(4));
        assert!(!text.contains("GO\n"));
    }

    #[test]
    fn mysql_routines_get_delimiter_lines() {
        let sc = Schema { tables: vec![], views: vec![], routines: vec![("PROCEDURE".into(), "p".into(), "CREATE PROCEDURE `p`() BEGIN SELECT 1; END".into())] };
        let (text, _) = schema_script(3, &sc, &Opts::for_engine(3));
        assert!(text.contains("DELIMITER //\nCREATE PROCEDURE `p`() BEGIN SELECT 1; END//\nDELIMITER ;"));
        // and the script splits back into whole statements
        let stmts = crate::split::split(&text, 3);
        assert!(stmts.iter().any(|s| s.text.starts_with("CREATE PROCEDURE") && s.text.contains("SELECT 1; END")));
    }

    // ---- real SQLite: script out -> run into a new file -> same schema and data

    fn make_source(dir: &std::path::Path) -> Session {
        let mut s = Session::new_sqlite(&dir.join("src.db"), None).unwrap();
        s.run("CREATE TABLE parent(id INTEGER PRIMARY KEY, name TEXT NOT NULL, pic BLOB); \
               CREATE TABLE child(id INTEGER PRIMARY KEY, parent_id INTEGER REFERENCES parent(id), note TEXT, qty REAL DEFAULT 1.5); \
               CREATE INDEX child_note ON child(note); \
               CREATE VIEW kids AS SELECT c.id, p.name FROM child c JOIN parent p ON p.id = c.parent_id; \
               CREATE TRIGGER child_ins AFTER INSERT ON child BEGIN UPDATE parent SET name = name WHERE id = new.parent_id; END").unwrap();
        let mut sql = String::from("BEGIN;INSERT INTO parent(id, name, pic) VALUES (1, 'O''Neil', X'00FF10'), (2, 'Ünï ¢ode ; semi', NULL);");
        for i in 1..=1200 { sql += &format!("INSERT INTO child(parent_id, note, qty) VALUES ({}, 'line {i}\nsecond line', {});", 1 + i % 2, i as f64 / 4.0); }
        sql += "COMMIT;";
        s.run(&sql).unwrap();
        s
    }

    fn dump(s: &mut Session, sql: &str) -> Vec<Vec<String>> { s.run(sql).unwrap().rows }

    #[test]
    fn script_out_and_back_gives_the_same_schema_and_data() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = make_source(dir.path());
        let target = dir.path().join("out.sql");
        let (rows, notes) = script_to_file(&mut a, None, &Opts::for_engine(0), &target, &AtomicBool::new(false), &AtomicU64::new(0)).unwrap();
        assert_eq!(rows, 1202);
        assert!(notes.is_empty());
        let text = std::fs::read_to_string(&target).unwrap();
        assert!(text.contains("CREATE TABLE parent") && text.contains("CREATE VIEW kids") && text.contains("CREATE TRIGGER child_ins") && text.contains("X'00FF10'"));
        // run it through the statement splitter into a new database
        let mut b = Session::new_sqlite(&dir.path().join("copy.db"), None).unwrap();
        let stmts = crate::split::split(&text, 0);
        let mut tx = crate::session::Tx::default();
        let out = {
            let mut c = crate::session::MainSqlite(&mut b);
            crate::session::run_script(&mut tx, &mut c, 0, &stmts, 1, true, &AtomicBool::new(false))
        };
        assert!(out.msgs.iter().all(|m| m.ok), "{:?}", out.msgs.iter().filter(|m| !m.ok).collect::<Vec<_>>());
        // same objects, same SQL text, same rows
        let q = "SELECT type, name, sql FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name";
        assert_eq!(dump(&mut a, q), dump(&mut b, q));
        for t in ["parent", "child"] {
            let q = format!("SELECT * FROM {t} ORDER BY id");
            assert_eq!(dump(&mut a, &q), dump(&mut b, &q), "{t}");
        }
        assert_eq!(dump(&mut b, "SELECT hex(pic) FROM parent WHERE id = 1")[0][0], "00FF10");
        // schema only / data only
        let (_, _) = script_to_file(&mut a, None, &Opts { data: false, ..Opts::for_engine(0) }, &dir.path().join("s.sql"), &AtomicBool::new(false), &AtomicU64::new(0)).unwrap();
        assert!(!std::fs::read_to_string(dir.path().join("s.sql")).unwrap().contains("INSERT INTO"));
        let (r, _) = script_to_file(&mut a, Some(&["parent".to_string()]), &Opts { schema: false, ..Opts::for_engine(0) }, &dir.path().join("d.sql"), &AtomicBool::new(false), &AtomicU64::new(0)).unwrap();
        assert_eq!(r, 2);
        // cancel leaves no temporary file and no target
        let stop = AtomicBool::new(true);
        let t2 = dir.path().join("never.sql");
        assert!(script_to_file(&mut a, None, &Opts::for_engine(0), &t2, &stop, &AtomicU64::new(0)).is_err());
        assert!(!t2.exists());
        assert!(std::fs::read_dir(dir.path()).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with(".dbmanager-script-")));
    }

    #[test]
    fn drop_if_exists_lets_the_script_run_twice() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = make_source(dir.path());
        let target = dir.path().join("o.sql");
        script_to_file(&mut a, None, &Opts { drop_if_exists: true, ..Opts::for_engine(0) }, &target, &AtomicBool::new(false), &AtomicU64::new(0)).unwrap();
        let text = std::fs::read_to_string(&target).unwrap();
        let mut b = Session::new_sqlite(&dir.path().join("c.db"), None).unwrap();
        for _ in 0..2 {
            let stmts = crate::split::split(&text, 0);
            let mut tx = crate::session::Tx::default();
            let mut c = crate::session::MainSqlite(&mut b);
            let out = crate::session::run_script(&mut tx, &mut c, 0, &stmts, 1, true, &AtomicBool::new(false));
            assert!(out.msgs.iter().all(|m| m.ok), "{:?}", out.msgs.iter().filter(|m| !m.ok).collect::<Vec<_>>());
        }
        assert_eq!(dump(&mut b, "SELECT COUNT(*) FROM child")[0][0], "1200");
    }
}
