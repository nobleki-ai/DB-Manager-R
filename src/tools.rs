//! Compare two databases and build the schema diagram data.
use crate::db::Session;
use std::collections::HashMap;

fn qt(eng: u8, t: &str) -> String {
    crate::db::qi(eng, t)
}

fn table_rows(s: &mut Session, t: &str) -> Result<(Vec<String>, Vec<Vec<String>>), String> {
    let eng = s.engine();
    let sql = if eng != 1 && eng != 2 {
        format!("SELECT * FROM {} LIMIT 20001", qt(eng, t))
    } else {
        format!("SELECT TOP 20001 * FROM {}", qt(1, t))
    };
    let r = s.run(&sql)?;
    Ok((r.cols, r.rows))
}

fn count(s: &mut Session, t: &str) -> Option<i64> {
    let eng = s.engine();
    s.run(&format!("SELECT COUNT(*) FROM {}", qt(eng, t))).ok().and_then(|r| r.rows.first().and_then(|x| x.first()).and_then(|v| v.parse().ok()))
}

fn names(list: &[String]) -> String {
    list.join(", ")
}

/// Compare structure and rows of two databases; returns report lines.
pub fn compare(a: &mut Session, b: &mut Session, na: &str, nb: &str) -> Vec<String> {
    let mut out = vec![format!("A = {na}"), format!("B = {nb}"), String::new()];
    let ta = a.list_tables().unwrap_or_default();
    let tb = b.list_tables().unwrap_or_default();
    let mb: HashMap<String, String> = tb.iter().map(|t| (t.to_lowercase(), t.clone())).collect();
    let ma: HashMap<String, String> = ta.iter().map(|t| (t.to_lowercase(), t.clone())).collect();
    let only_a: Vec<String> = ta.iter().filter(|t| !mb.contains_key(&t.to_lowercase())).cloned().collect();
    let only_b: Vec<String> = tb.iter().filter(|t| !ma.contains_key(&t.to_lowercase())).cloned().collect();
    if !only_a.is_empty() { out.push(format!("Tables only in A: {}", names(&only_a))); }
    if !only_b.is_empty() { out.push(format!("Tables only in B: {}", names(&only_b))); }
    let mut same = 0;
    for t in &ta {
        let Some(tbn) = mb.get(&t.to_lowercase()) else { continue };
        let mut lines: Vec<String> = vec![];
        let same_engine = a.engine() == b.engine();
        let ca = a.schema(t).map(|x| x.0).unwrap_or_default();
        let cb = b.schema(tbn).map(|x| x.0).unwrap_or_default();
        let la: HashMap<String, String> = ca.iter().map(|(n, d)| (n.to_lowercase(), d.clone())).collect();
        let lb: HashMap<String, String> = cb.iter().map(|(n, d)| (n.to_lowercase(), d.clone())).collect();
        let oa: Vec<String> = ca.iter().filter(|(n, _)| !lb.contains_key(&n.to_lowercase())).map(|(n, _)| n.clone()).collect();
        let ob: Vec<String> = cb.iter().filter(|(n, _)| !la.contains_key(&n.to_lowercase())).map(|(n, _)| n.clone()).collect();
        if !oa.is_empty() { lines.push(format!("  columns only in A: {}", names(&oa))); }
        if !ob.is_empty() { lines.push(format!("  columns only in B: {}", names(&ob))); }
        if same_engine {
            for (n, d) in &ca {
                if let Some(d2) = lb.get(&n.to_lowercase()) {
                    if d.to_uppercase() != d2.to_uppercase() && !d.is_empty() {
                        lines.push(format!("  column {n}: A is '{d}', B is '{d2}'"));
                    }
                }
            }
        }
        let (n1, n2) = (count(a, t), count(b, tbn));
        if n1 != n2 {
            lines.push(format!("  row count: A has {}, B has {}", n1.map(|x| x.to_string()).unwrap_or("?".into()), n2.map(|x| x.to_string()).unwrap_or("?".into())));
        }
        if oa.is_empty() && ob.is_empty() && !ca.is_empty() {
            match (table_rows(a, t), table_rows(b, tbn)) {
                (Ok((c1, r1)), Ok((c2, r2))) => {
                    if r1.len() > 20000 || r2.len() > 20000 {
                        lines.push("  row contents not compared (more than 20,000 rows)".into());
                    } else {
                        let skip1 = if a.engine() == 0 && c1.first().map(|c| c == "_rowid_").unwrap_or(false) { 1 } else { 0 };
                        let _ = skip1;
                        let order: Vec<usize> = c1.iter().filter_map(|c| c2.iter().position(|d| d.eq_ignore_ascii_case(c))).collect();
                        let mut bag: HashMap<Vec<String>, i64> = HashMap::new();
                        for r in &r1 { *bag.entry(r.clone()).or_insert(0) += 1; }
                        let mut only_b_rows: Vec<Vec<String>> = vec![];
                        for r in &r2 {
                            let aligned: Vec<String> = order.iter().map(|&i| r[i].clone()).collect();
                            match bag.get_mut(&aligned) {
                                Some(n) if *n > 0 => *n -= 1,
                                _ => only_b_rows.push(aligned),
                            }
                        }
                        let mut only_a_rows: Vec<Vec<String>> = vec![];
                        for (k, n) in &bag { for _ in 0..(*n).max(0) { only_a_rows.push(k.clone()); } }
                        if !only_a_rows.is_empty() || !only_b_rows.is_empty() {
                            lines.push(format!("  rows only in A: {}, rows only in B: {}", only_a_rows.len(), only_b_rows.len()));
                            for r in only_a_rows.iter().take(3) { lines.push(format!("    A: {}", r.join(" | "))); }
                            for r in only_b_rows.iter().take(3) { lines.push(format!("    B: {}", r.join(" | "))); }
                        }
                    }
                }
                (Err(e), _) | (_, Err(e)) => lines.push(format!("  rows not compared: {e}")),
            }
        }
        if lines.is_empty() {
            same += 1;
        } else {
            out.push(format!("Table {t}: differences"));
            out.extend(lines);
        }
    }
    out.push(String::new());
    out.push(format!("{same} common table(s) are identical."));
    if only_a.is_empty() && only_b.is_empty() && same == ta.len() {
        out.push("The two databases match.".into());
    }
    out
}

pub struct DTable {
    pub name: String,
    pub cols: Vec<(String, String, bool)>,
    pub pos: (f32, f32),
}

pub type Links = Vec<(usize, usize, usize, bool)>;

/// Tables with their columns and the links between them (from_table, from_col, to_table, guessed).
pub fn load_diagram(s: &mut Session) -> Result<(Vec<DTable>, Links), String> {
    let mut tables: Vec<DTable> = vec![];
    let all = s.list_tables()?;
    for t in all.iter().take(40) {
        let cols = s.schema(t).map(|x| x.0).unwrap_or_default();
        let cols = cols.into_iter().map(|(n, d)| { let pk = d.contains("PRIMARY KEY"); (n, d, pk) }).collect();
        tables.push(DTable { name: t.clone(), cols, pos: (0.0, 0.0) });
    }
    let find = |tables: &Vec<DTable>, n: &str| tables.iter().position(|t| t.name.eq_ignore_ascii_case(n));
    let mut links: Links = vec![];
    let eng = s.engine();
    if eng == 0 {
        for ti in 0..tables.len() {
            let q = format!("PRAGMA foreign_key_list(\"{}\")", tables[ti].name.replace('"', "\"\""));
            if let Ok(r) = s.run(&q) {
                for row in r.rows {
                    if let (Some(to), Some(ci)) = (find(&tables, &row[2]), tables[ti].cols.iter().position(|c| c.0.eq_ignore_ascii_case(&row[3]))) {
                        links.push((ti, ci, to, false));
                    }
                }
            }
        }
    } else if eng == 1 || eng == 3 || eng == 4 {
        let q = match eng {
            3 => "SELECT TABLE_NAME, COLUMN_NAME, REFERENCED_TABLE_NAME FROM INFORMATION_SCHEMA.KEY_COLUMN_USAGE WHERE TABLE_SCHEMA = DATABASE() AND REFERENCED_TABLE_NAME IS NOT NULL",
            4 => "SELECT tc.table_name, kcu.column_name, ccu.table_name FROM information_schema.table_constraints tc JOIN information_schema.key_column_usage kcu ON tc.constraint_name = kcu.constraint_name AND tc.table_schema = kcu.table_schema JOIN information_schema.constraint_column_usage ccu ON ccu.constraint_name = tc.constraint_name AND ccu.table_schema = tc.table_schema WHERE tc.constraint_type = 'FOREIGN KEY' AND tc.table_schema = 'public'",
            _ => "SELECT OBJECT_NAME(fk.parent_object_id), COL_NAME(fkc.parent_object_id, fkc.parent_column_id), OBJECT_NAME(fk.referenced_object_id) FROM sys.foreign_keys fk JOIN sys.foreign_key_columns fkc ON fk.object_id = fkc.constraint_object_id",
        };
        if let Ok(r) = s.run(q) {
            for row in r.rows {
                if let (Some(ti), Some(to)) = (find(&tables, &row[0]), find(&tables, &row[2])) {
                    if let Some(ci) = tables[ti].cols.iter().position(|c| c.0.eq_ignore_ascii_case(&row[1])) {
                        links.push((ti, ci, to, false));
                    }
                }
            }
        }
    }
    // guess links from names such as customer_id -> customers
    for ti in 0..tables.len() {
        for ci in 0..tables[ti].cols.len() {
            if links.iter().any(|l| l.0 == ti && l.1 == ci) || tables[ti].cols[ci].2 {
                continue;
            }
            let cl = tables[ti].cols[ci].0.to_lowercase();
            for (ui, u) in tables.iter().enumerate() {
                if ui == ti { continue; }
                let ul = u.name.to_lowercase();
                let mut stems = vec![ul.clone(), ul.trim_end_matches('s').to_string()];
                if let Some(p) = ul.strip_suffix("ies") { stems.push(format!("{p}y")); }
                if stems.iter().any(|st| !st.is_empty() && (cl == format!("{st}_id") || cl == format!("{st}id"))) {
                    links.push((ti, ci, ui, true));
                    break;
                }
            }
        }
    }
    // place boxes in a grid
    let per_row = 3;
    let mut y = 20.0;
    for chunk_start in (0..tables.len()).step_by(per_row) {
        let end = (chunk_start + per_row).min(tables.len());
        let mut h: f32 = 0.0;
        for (k, i) in (chunk_start..end).enumerate() {
            tables[i].pos = (20.0 + k as f32 * 270.0, y);
            h = h.max(26.0 + 18.0 * tables[i].cols.len() as f32);
        }
        y += h + 40.0;
    }
    Ok((tables, links))
}

fn cat_of(desc: &str) -> u8 {
    let d = desc.to_uppercase();
    if d.contains("INT") || d.contains("BIT") || d.contains("BOOL") {
        1
    } else if ["REAL", "FLOA", "DOUB", "DEC", "NUM", "MONEY"].iter().any(|k| d.contains(k)) {
        2
    } else {
        0
    }
}

fn type_name(eng: u8, cat: u8) -> &'static str {
    match (eng, cat) {
        (0, 1) => "INTEGER",
        (0, 2) => "REAL",
        (0, _) => "TEXT",
        (1, 1) => "BIGINT",
        (1, 2) => "FLOAT",
        (1, _) => "NVARCHAR(MAX)",
        (3, 1) => "BIGINT",
        (3, 2) => "DOUBLE",
        (3, _) => "LONGTEXT",
        (4, 1) => "BIGINT",
        (4, 2) => "DOUBLE PRECISION",
        (4, _) => "TEXT",
        (_, 1) => "LONG",
        (_, 2) => "DOUBLE",
        _ => "LONGTEXT",
    }
}

fn literal(eng: u8, cat: u8, v: &str) -> String {
    if v == "NULL" || v.starts_with("<blob ") || v.starts_with("<binary ") {
        return "NULL".into();
    }
    if cat > 0 {
        if v.trim().parse::<f64>().is_ok() {
            return v.trim().to_string();
        }
        match v.to_lowercase().as_str() {
            "true" => return "1".into(),
            "false" => return "0".into(),
            _ => {}
        }
    }
    let mut q = v.replace('\'', "''");
    if eng == 3 { q = q.replace('\\', "\\\\"); }
    if eng == 1 { format!("N'{q}'") } else { format!("'{q}'") }
}

/// Copy one table (structure and rows) into another database. mode: 0 create, 1 append, 2 replace.
pub fn copy_table(src: &mut Session, table: &str, dst: &mut Session, new_name: &str, mode: u8) -> Result<String, String> {
    let sdesc = src.schema(table)?.0;
    let seng = src.engine();
    let deng = dst.engine();
    let sel = format!("SELECT * FROM {}", qt(seng, table));
    let data = src.run(&sel)?;
    let cats: Vec<u8> = data
        .cols
        .iter()
        .map(|c| sdesc.iter().find(|(n, _)| n.eq_ignore_ascii_case(c)).map(|(_, d)| cat_of(d)).unwrap_or(0))
        .collect();
    let exists = dst.list_tables()?.iter().any(|t| t.eq_ignore_ascii_case(new_name));
    if exists && mode == 0 {
        return Err(format!("A table named {new_name} already exists there. Choose Append or Replace, or another name."));
    }
    let mut use_cols: Vec<usize> = (0..data.cols.len()).collect();
    if exists && mode == 1 {
        let tc = dst.schema(new_name)?.0;
        use_cols.retain(|&i| tc.iter().any(|(n, _)| n.eq_ignore_ascii_case(&data.cols[i])));
        if use_cols.is_empty() {
            return Err("No column names match the existing table.".into());
        }
    } else {
        if exists {
            dst.run(&format!("DROP TABLE {}", qt(deng, new_name)))?;
        }
        let defs: Vec<String> = data.cols.iter().enumerate().map(|(i, c)| format!("{} {}", qt(deng, c), type_name(deng, cats[i]))).collect();
        dst.run(&format!("CREATE TABLE {} ({})", qt(deng, new_name), defs.join(", ")))?;
    }
    let head = format!(
        "INSERT INTO {} ({}) VALUES ",
        qt(deng, new_name),
        use_cols.iter().map(|&i| qt(deng, &data.cols[i])).collect::<Vec<_>>().join(", ")
    );
    let chunk = if deng == 2 { 1 } else { 200 };
    let mut done = 0;
    for rows in data.rows.chunks(chunk) {
        let vals: Vec<String> = rows
            .iter()
            .map(|r| format!("({})", use_cols.iter().map(|&i| literal(deng, cats[i], &r[i])).collect::<Vec<_>>().join(", ")))
            .collect();
        dst.run(&format!("{head}{}", vals.join(", "))).map_err(|e| format!("Stopped after {done} row(s): {e}"))?;
        done += rows.len();
    }
    Ok(format!("Copied {done} row(s) into {new_name}."))
}

fn table_lines(r: &crate::db::QueryResult, out: &mut Vec<String>) {
    if !r.cols.is_empty() {
        out.push(r.cols.join(" | "));
    }
    for row in r.rows.iter().take(200) {
        out.push(row.join(" | "));
    }
}

/// Health and maintenance actions. Returns report lines.
pub fn health(s: &mut Session, action: &str) -> Vec<String> {
    let eng = s.engine();
    let mut out = vec![];
    let t0 = std::time::Instant::now();
    match (action, eng) {
        ("integrity", 0) => match s.run("PRAGMA integrity_check") {
            Ok(r) if r.rows.len() == 1 && r.rows[0][0] == "ok" => out.push("Integrity check: OK. No problems found.".into()),
            Ok(r) => { out.push("Integrity check found problems:".into()); table_lines(&r, &mut out); }
            Err(e) => out.push(format!("Integrity check failed: {e}")),
        },
        ("fk", 0) => match s.run("PRAGMA foreign_key_check") {
            Ok(r) if r.rows.is_empty() => out.push("Foreign key check: OK. No broken links between tables.".into()),
            Ok(r) => { out.push("Rows that point to missing rows (table | row | parent | key):".into()); table_lines(&r, &mut out); }
            Err(e) => out.push(format!("Foreign key check failed: {e}")),
        },
        ("analyze", 4) => match s.run("ANALYZE") { Ok(_) => out.push("Statistics updated (ANALYZE).".into()), Err(e) => out.push(format!("Failed: {e}")) },
        ("compact", 4) => match s.run("VACUUM") { Ok(_) => out.push("Cleaned up (VACUUM) done.".into()), Err(e) => out.push(format!("Failed: {e}")) },
        ("compact", 0) => match s.run("VACUUM") { Ok(_) => out.push("Compacted (VACUUM) done.".into()), Err(e) => out.push(format!("Compact failed: {e}")) },
        ("analyze", 0) => match s.run("ANALYZE") { Ok(_) => out.push("Statistics updated (ANALYZE).".into()), Err(e) => out.push(format!("Failed: {e}")) },
        ("reindex", 0) => match s.run("REINDEX") { Ok(_) => out.push("All indexes rebuilt (REINDEX).".into()), Err(e) => out.push(format!("Failed: {e}")) },
        ("integrity", 1) => match s.run("DBCC CHECKDB WITH NO_INFOMSGS") { Ok(_) => out.push("DBCC CHECKDB finished with no errors reported.".into()), Err(e) => out.push(format!("DBCC CHECKDB reported: {e}")) },
        ("analyze", 1) => match s.run("EXEC sp_updatestats") { Ok(_) => out.push("Statistics updated (sp_updatestats).".into()), Err(e) => out.push(format!("Failed: {e}")) },
        ("reindex", 1) => {
            let q = "DECLARE @s nvarchar(max) = N''; SELECT @s += N'ALTER INDEX ALL ON ' + QUOTENAME(SCHEMA_NAME(schema_id)) + N'.' + QUOTENAME(name) + N' REBUILD; ' FROM sys.tables; EXEC sp_executesql @s;";
            match s.run(q) { Ok(_) => out.push("All indexes rebuilt.".into()), Err(e) => out.push(format!("Failed: {e}")) }
        }
        ("size", _) => {
            if eng == 0 {
                let get = |s: &mut Session, p: &str| s.run(p).ok().and_then(|r| r.rows.first().and_then(|x| x.first()).and_then(|v| v.parse::<i64>().ok())).unwrap_or(0);
                let pages = get(s, "PRAGMA page_count");
                let size = get(s, "PRAGMA page_size");
                let free = get(s, "PRAGMA freelist_count");
                out.push(format!("Data size: {:.1} KB in {pages} pages of {size} bytes.", (pages * size) as f64 / 1024.0));
                out.push(format!("Free space that Compact can give back: {:.1} KB ({free} pages).", (free * size) as f64 / 1024.0));
            } else if eng == 1 {
                if let Ok(r) = s.run("EXEC sp_spaceused") { table_lines(&r, &mut out); }
            }
            out.push("Rows per table:".into());
            for t in s.list_tables().unwrap_or_default() {
                let n = count(s, &t).map(|x| x.to_string()).unwrap_or("?".into());
                out.push(format!("  {t}: {n}"));
            }
        }
        (_, 2) => out.push("This action is not available for Access. Use Microsoft Access: Database Tools > Compact and Repair. The size report works here.".into()),
        _ => out.push("This action is not available for this kind of database.".into()),
    }
    out.push(format!("({} ms)", t0.elapsed().as_millis()));
    out
}
