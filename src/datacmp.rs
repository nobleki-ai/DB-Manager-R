//! Data compare and sync, independent of the window: a merge-join over two key-sorted row streams
//! (so tables of millions of rows never have to fit in memory) and the sync script in the target's dialect.
use crate::db::{qi, Session};
use std::cmp::Ordering;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;

#[derive(Clone, Debug)]
pub struct Opts {
    pub ignore_case: bool,
    pub trim: bool,
    pub empty_is_null: bool,
    /// numbers closer than this are the same (0 = exactly equal as numbers, so 1.0 equals 1)
    pub tolerance: f64,
    /// dates are compared to the second ("2020-01-01T10:00:00.250" equals "2020-01-01 10:00:00")
    pub date_to_second: bool,
}

impl Default for Opts {
    fn default() -> Self { Opts { ignore_case: false, trim: false, empty_is_null: false, tolerance: 0.0, date_to_second: false } }
}

/// One row: the key columns first (`nkeys` of them), then the other compared columns.
#[derive(Clone, Debug, PartialEq)]
pub struct Rec {
    pub vals: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Same,
    /// `changed` = indexes into `vals` (never a key column)
    Diff { left: Rec, right: Rec, changed: Vec<usize> },
    OnlyLeft(Rec),
    OnlyRight(Rec),
}

fn norm(v: &str, o: &Opts) -> Option<String> {
    if v == "NULL" { return None; }
    let t = if o.trim { v.trim() } else { v };
    if o.empty_is_null && t.trim().is_empty() { return None; }
    Some(if o.ignore_case { t.to_lowercase() } else { t.to_string() })
}

/// "2020-01-01T10:00:00.250" -> "2020-01-01 10:00:00"
fn date_second(s: &str) -> Option<String> {
    let s = s.trim();
    let b = s.as_bytes();
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' || !s[..4].bytes().all(|c| c.is_ascii_digit()) { return None; }
    let (d, t) = (&s[..10], s.get(11..).unwrap_or(""));
    if b.len() > 10 && b[10] != b' ' && b[10] != b'T' { return None; }
    let t = t.split(['.', '+', 'Z']).next().unwrap_or("");
    let t = if t.len() == 5 { format!("{t}:00") } else { t.to_string() };
    Some(if t.is_empty() { d.to_string() } else { format!("{d} {t}") })
}

fn bool_word(s: &str) -> Option<bool> {
    match s.to_lowercase().as_str() { "true" | "t" | "1" => Some(true), "false" | "f" | "0" => Some(false), _ => None }
}

pub fn values_equal(a: &str, b: &str, o: &Opts) -> bool {
    match (norm(a, o), norm(b, o)) {
        (None, None) => true,
        (Some(x), Some(y)) => {
            if x == y { return true; }
            if let (Ok(p), Ok(q)) = (x.trim().parse::<f64>(), y.trim().parse::<f64>()) {
                if p.is_finite() && q.is_finite() { return (p - q).abs() <= o.tolerance; }
            }
            if o.date_to_second {
                if let (Some(p), Some(q)) = (date_second(&x), date_second(&y)) { return p == q; }
            }
            // a boolean written as t / f / true / false against 1 / 0
            matches!((bool_word(&x), bool_word(&y)), (Some(p), Some(q)) if p == q)
        }
        _ => false,
    }
}

/// The order both sides must be sorted in: numbers by value, everything else byte by byte; NULL first.
pub fn key_cmp(a: &[String], b: &[String]) -> Ordering {
    for (x, y) in a.iter().zip(b.iter()) {
        let o = match (x == "NULL", y == "NULL") {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            _ => match (x.trim().parse::<f64>(), y.trim().parse::<f64>()) {
                (Ok(p), Ok(q)) if p.is_finite() && q.is_finite() => p.partial_cmp(&q).unwrap_or(Ordering::Equal),
                _ => x.as_bytes().cmp(y.as_bytes()),
            },
        };
        if o != Ordering::Equal { return o; }
    }
    Ordering::Equal
}

pub fn row_changes(l: &Rec, r: &Rec, nkeys: usize, o: &Opts) -> Vec<usize> {
    (nkeys..l.vals.len().min(r.vals.len())).filter(|i| !values_equal(&l.vals[*i], &r.vals[*i], o)).collect()
}

/// Walk both sorted streams once. `sink` returns false to stop. A stream whose keys go backwards is an error:
/// the two databases sort the key differently (text keys with another collation), which cannot be merged.
pub fn merge(
    left: &mut dyn Iterator<Item = Result<Rec, String>>,
    right: &mut dyn Iterator<Item = Result<Rec, String>>,
    nkeys: usize,
    o: &Opts,
    sink: &mut dyn FnMut(Item) -> bool,
) -> Result<(), String> {
    let order_err = |side: &str| format!("The {side} rows do not arrive sorted by the key in the same way as the other side (a text key sorted with another collation?). Choose a numeric key or compare tables sorted the same way.");
    let mut l = left.next().transpose()?;
    let mut r = right.next().transpose()?;
    let (mut lp, mut rp): (Option<Vec<String>>, Option<Vec<String>>) = (None, None);
    loop {
        let ord = match (&l, &r) {
            (None, None) => return Ok(()),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (Some(a), Some(b)) => key_cmp(&a.vals[..nkeys], &b.vals[..nkeys]),
        };
        let keep = match ord {
            Ordering::Less => {
                let a = l.take().unwrap();
                if let Some(p) = &lp { if key_cmp(p, &a.vals[..nkeys]) == Ordering::Greater { return Err(order_err("source")); } }
                lp = Some(a.vals[..nkeys].to_vec());
                l = left.next().transpose()?;
                sink(Item::OnlyLeft(a))
            }
            Ordering::Greater => {
                let b = r.take().unwrap();
                if let Some(p) = &rp { if key_cmp(p, &b.vals[..nkeys]) == Ordering::Greater { return Err(order_err("target")); } }
                rp = Some(b.vals[..nkeys].to_vec());
                r = right.next().transpose()?;
                sink(Item::OnlyRight(b))
            }
            Ordering::Equal => {
                let (a, b) = (l.take().unwrap(), r.take().unwrap());
                if let Some(p) = &lp { if key_cmp(p, &a.vals[..nkeys]) == Ordering::Greater { return Err(order_err("source")); } }
                if let Some(p) = &rp { if key_cmp(p, &b.vals[..nkeys]) == Ordering::Greater { return Err(order_err("target")); } }
                lp = Some(a.vals[..nkeys].to_vec());
                rp = Some(b.vals[..nkeys].to_vec());
                l = left.next().transpose()?;
                r = right.next().transpose()?;
                let changed = row_changes(&a, &b, nkeys, o);
                sink(if changed.is_empty() { Item::Same } else { Item::Diff { left: a, right: b, changed } })
            }
        };
        if !keep { return Ok(()); }
    }
}

// ---------------------------------------------------------------- reading

/// Rows from a background reader; stops when dropped.
pub struct RecIter {
    rx: mpsc::Receiver<Result<Vec<String>, String>>,
}

impl Iterator for RecIter {
    type Item = Result<Rec, String>;
    fn next(&mut self) -> Option<Self::Item> {
        self.rx.recv().ok().map(|r| r.map(|vals| Rec { vals }))
    }
}

/// `SELECT cols FROM table ORDER BY keys`, or the person's query wrapped and sorted by the keys.
pub fn select_sorted(eng: u8, table_or_query: &str, is_query: bool, cols: &[String], nkeys: usize) -> String {
    let list = cols.iter().map(|c| qi(eng, c)).collect::<Vec<_>>().join(", ");
    let order = cols[..nkeys].iter().map(|c| qi(eng, c)).collect::<Vec<_>>().join(", ");
    if is_query {
        format!("SELECT {list} FROM ({}) AS dbm_q ORDER BY {order}", table_or_query.trim().trim_end_matches(';'))
    } else {
        format!("SELECT {list} FROM {} ORDER BY {order}", qi(eng, table_or_query))
    }
}

/// Start reading on a scoped thread; the channel holds at most 2,000 rows, so memory stays small.
pub fn read_sorted<'scope, 'env>(sc: &'scope std::thread::Scope<'scope, 'env>, s: &'env mut Session, sql: String, cancel: &'env AtomicBool) -> RecIter {
    let (tx, rx) = mpsc::sync_channel(2000);
    sc.spawn(move || {
        let t2 = tx.clone();
        let res = s.stream(&sql, &[], cancel, &mut |_| {}, &mut |r| t2.send(Ok(r.to_vec())).is_ok());
        if let Err(e) = res { let _ = tx.send(Err(e)); }
    });
    RecIter { rx }
}

// ---------------------------------------------------------------- the sync script

#[derive(Clone, Debug)]
pub struct SyncCfg {
    pub eng: u8,
    pub table: String,
    /// all compared columns, key columns first
    pub cols: Vec<String>,
    pub nkeys: usize,
    /// numeric per column (written without quotes)
    pub numeric: Vec<bool>,
    /// SQL Server: the table has an identity column
    pub identity: bool,
}

/// A value as a literal of the target's dialect.
pub fn literal(eng: u8, numeric: bool, v: &str) -> String {
    if v == "NULL" { return "NULL".into(); }
    if numeric {
        let t = v.trim();
        if t.parse::<f64>().map(|f| f.is_finite()).unwrap_or(false) { return t.to_string(); }
        match t.to_lowercase().as_str() { "true" | "t" => return "1".into(), "false" | "f" => return "0".into(), _ => {} }
    }
    let mut q = v.replace('\'', "''");
    if eng == 3 { q = q.replace('\\', "\\\\"); }
    if eng == 1 { format!("N'{q}'") } else { format!("'{q}'") }
}

fn eq(cfg: &SyncCfg, i: usize, v: &str) -> String {
    let c = qi(cfg.eng, &cfg.cols[i]);
    if v == "NULL" { format!("{c} IS NULL") } else { format!("{c} = {}", literal(cfg.eng, cfg.numeric[i], v)) }
}

fn where_key(cfg: &SyncCfg, r: &Rec) -> String {
    (0..cfg.nkeys).map(|i| eq(cfg, i, &r.vals[i])).collect::<Vec<_>>().join(" AND ")
}

pub fn insert_stmt(cfg: &SyncCfg, r: &Rec) -> String {
    let cols = cfg.cols.iter().map(|c| qi(cfg.eng, c)).collect::<Vec<_>>().join(", ");
    let vals = r.vals.iter().enumerate().map(|(i, v)| literal(cfg.eng, cfg.numeric[i], v)).collect::<Vec<_>>().join(", ");
    format!("INSERT INTO {} ({cols}) VALUES ({vals})", qi(cfg.eng, &cfg.table))
}

/// Only the changed columns are set, with the source's values.
pub fn update_stmt(cfg: &SyncCfg, src: &Rec, changed: &[usize]) -> String {
    let set = changed.iter().map(|i| format!("{} = {}", qi(cfg.eng, &cfg.cols[*i]), literal(cfg.eng, cfg.numeric[*i], &src.vals[*i]))).collect::<Vec<_>>().join(", ");
    format!("UPDATE {} SET {set} WHERE {}", qi(cfg.eng, &cfg.table), where_key(cfg, src))
}

pub fn delete_stmt(cfg: &SyncCfg, r: &Rec) -> String {
    format!("DELETE FROM {} WHERE {}", qi(cfg.eng, &cfg.table), where_key(cfg, r))
}

/// What to do with each group of differences.
pub struct Groups<'a> {
    pub only_left: &'a [Rec],
    pub diffs: &'a [(Rec, Vec<usize>)],
    pub only_right: &'a [Rec],
    pub inserts: bool,
    pub updates: bool,
    pub deletes: bool,
}

/// Statements that make the target equal to the source (deletes first, so a key can be reused).
pub fn sync_script(cfg: &SyncCfg, g: &Groups) -> Vec<String> {
    let mut out = vec![];
    if g.deletes { for r in g.only_right { out.push(delete_stmt(cfg, r)); } }
    if g.updates { for (s, ch) in g.diffs { out.push(update_stmt(cfg, s, ch)); } }
    if g.inserts && !g.only_left.is_empty() {
        let t = qi(cfg.eng, &cfg.table);
        if cfg.eng == 1 && cfg.identity { out.push(format!("SET IDENTITY_INSERT {t} ON")); }
        for r in g.only_left { out.push(insert_stmt(cfg, r)); }
        if cfg.eng == 1 && cfg.identity { out.push(format!("SET IDENTITY_INSERT {t} OFF")); }
    }
    out
}

/// The script as text: one statement per line ending in `;`, `GO` after SQL Server identity blocks is not needed.
pub fn script_text(stmts: &[String]) -> String {
    stmts.iter().map(|s| format!("{s};\n")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(v: &[&str]) -> Rec { Rec { vals: v.iter().map(|s| s.to_string()).collect() } }
    fn it(rows: Vec<Rec>) -> impl Iterator<Item = Result<Rec, String>> { rows.into_iter().map(Ok) }

    fn run(l: Vec<Rec>, r: Vec<Rec>, nk: usize, o: &Opts) -> Result<Vec<Item>, String> {
        let mut out = vec![];
        merge(&mut it(l), &mut it(r), nk, o, &mut |i| { out.push(i); true })?;
        Ok(out)
    }

    #[test]
    fn same_different_only_left_only_right() {
        let l = vec![rec(&["1", "a", "x"]), rec(&["2", "b", "y"]), rec(&["4", "d", "z"])];
        let r = vec![rec(&["1", "a", "x"]), rec(&["2", "B", "y"]), rec(&["3", "c", "w"])];
        let out = run(l, r, 1, &Opts::default()).unwrap();
        assert_eq!(out[0], Item::Same);
        assert_eq!(out[1], Item::Diff { left: rec(&["2", "b", "y"]), right: rec(&["2", "B", "y"]), changed: vec![1] });
        assert_eq!(out[2], Item::OnlyRight(rec(&["3", "c", "w"])));
        assert_eq!(out[3], Item::OnlyLeft(rec(&["4", "d", "z"])));
        assert_eq!(out.len(), 4);
        // one side empty
        assert_eq!(run(vec![rec(&["1", "a"])], vec![], 1, &Opts::default()).unwrap(), vec![Item::OnlyLeft(rec(&["1", "a"]))]);
        assert_eq!(run(vec![], vec![rec(&["1", "a"])], 1, &Opts::default()).unwrap(), vec![Item::OnlyRight(rec(&["1", "a"]))]);
    }

    #[test]
    fn nulls_tolerance_case_trim_empty_and_dates() {
        let o = Opts::default();
        assert!(values_equal("NULL", "NULL", &o) && !values_equal("NULL", "", &o) && !values_equal("NULL", "x", &o));
        assert!(values_equal("1.0", "1", &o), "numbers compare as numbers");
        assert!(!values_equal("1.004", "1", &o));
        assert!(values_equal("1.004", "1", &Opts { tolerance: 0.005, ..Opts::default() }));
        assert!(!values_equal("Abc", "abc", &o) && values_equal("Abc", "abc", &Opts { ignore_case: true, ..Opts::default() }));
        assert!(!values_equal(" a ", "a", &o) && values_equal(" a ", "a", &Opts { trim: true, ..Opts::default() }));
        assert!(!values_equal("", "NULL", &o) && values_equal("", "NULL", &Opts { empty_is_null: true, ..Opts::default() }));
        assert!(values_equal("  ", "NULL", &Opts { empty_is_null: true, trim: true, ..Opts::default() }));
        let d = Opts { date_to_second: true, ..Opts::default() };
        assert!(values_equal("2020-01-01T10:00:00.250", "2020-01-01 10:00:00", &d));
        assert!(!values_equal("2020-01-01 10:00:01", "2020-01-01 10:00:00", &d));
        assert!(!values_equal("2020-01-01T10:00:00.250", "2020-01-01 10:00:00", &o));
        assert!(values_equal("true", "1", &o) && values_equal("f", "0", &o) && !values_equal("t", "0", &o));
    }

    #[test]
    fn numeric_keys_sort_by_value_and_a_wrong_order_is_reported() {
        // 2 < 10 as numbers (as text "10" < "2")
        let l = vec![rec(&["2", "a"]), rec(&["10", "b"])];
        let r = vec![rec(&["2", "a"]), rec(&["10", "b"])];
        assert_eq!(run(l, r, 1, &Opts::default()).unwrap(), vec![Item::Same, Item::Same]);
        let l = vec![rec(&["10", "b"]), rec(&["2", "a"])];
        let e = run(l, vec![rec(&["2", "a"])], 1, &Opts::default()).unwrap_err();
        assert!(e.contains("sorted by the key"), "{e}");
        // composite keys
        let l = vec![rec(&["1", "a", "x"]), rec(&["1", "b", "y"])];
        let r = vec![rec(&["1", "b", "y"])];
        assert_eq!(run(l, r, 2, &Opts::default()).unwrap(), vec![Item::OnlyLeft(rec(&["1", "a", "x"])), Item::Same]);
    }

    #[test]
    fn the_sink_can_stop_the_walk() {
        let l: Vec<Rec> = (0..100).map(|i| rec(&[&i.to_string(), "v"])).collect();
        let mut n = 0;
        merge(&mut it(l), &mut it(vec![]), 1, &Opts::default(), &mut |_| { n += 1; n < 5 }).unwrap();
        assert_eq!(n, 5);
    }

    fn cfg(eng: u8) -> SyncCfg {
        SyncCfg { eng, table: "My T".into(), cols: vec!["id".into(), "name".into(), "qty".into()], nkeys: 1, numeric: vec![true, false, true], identity: true }
    }

    #[test]
    fn sync_script_per_engine() {
        let ins = [rec(&["1", "O'Neil", "5"]), rec(&["2", "NULL", "NULL"])];
        let diffs = [(rec(&["3", "new", "9"]), vec![1, 2])];
        let del = [rec(&["4", "gone", "1"])];
        let g = Groups { only_left: &ins, diffs: &diffs, only_right: &del, inserts: true, updates: true, deletes: true };
        let s = sync_script(&cfg(0), &g);
        assert_eq!(s[0], "DELETE FROM \"My T\" WHERE \"id\" = 4");
        assert_eq!(s[1], "UPDATE \"My T\" SET \"name\" = 'new', \"qty\" = 9 WHERE \"id\" = 3");
        assert_eq!(s[2], "INSERT INTO \"My T\" (\"id\", \"name\", \"qty\") VALUES (1, 'O''Neil', 5)");
        assert_eq!(s[3], "INSERT INTO \"My T\" (\"id\", \"name\", \"qty\") VALUES (2, NULL, NULL)");
        assert_eq!(s.len(), 4);
        // SQL Server: identity insert around the inserts, N'' strings, [] names
        let s = sync_script(&cfg(1), &g);
        assert_eq!(s[2], "SET IDENTITY_INSERT [My T] ON");
        assert!(s[3].contains("N'O''Neil'") && s[3].starts_with("INSERT INTO [My T] ([id], [name], [qty])"));
        assert_eq!(s.last().unwrap(), "SET IDENTITY_INSERT [My T] OFF");
        // no identity, no inserts: no SET statements
        let mut c = cfg(1); c.identity = false;
        assert!(sync_script(&c, &g).iter().all(|x| !x.starts_with("SET")));
        let g2 = Groups { only_left: &ins, diffs: &diffs, only_right: &del, inserts: false, updates: true, deletes: false };
        let s = sync_script(&cfg(1), &g2);
        assert_eq!(s.len(), 1);
        // MySQL escapes backslashes and uses backticks
        let s = sync_script(&cfg(3), &Groups { only_left: &[rec(&["5", "a\\b", "1"])], diffs: &[], only_right: &[], inserts: true, updates: false, deletes: false });
        assert_eq!(s[0], "INSERT INTO `My T` (`id`, `name`, `qty`) VALUES (5, 'a\\\\b', 1)");
        // a NULL key is written as IS NULL, a composite key as AND
        let mut c = cfg(4); c.nkeys = 2; c.numeric = vec![true, false, true];
        assert_eq!(delete_stmt(&c, &rec(&["1", "NULL", "2"])), "DELETE FROM \"My T\" WHERE \"id\" = 1 AND \"name\" IS NULL");
        assert_eq!(script_text(&["A".into(), "B".into()]), "A;\nB;\n");
    }

    #[test]
    fn selects_are_sorted_by_the_keys() {
        let c = vec!["id".to_string(), "name".to_string()];
        assert_eq!(select_sorted(0, "t", false, &c, 1), "SELECT \"id\", \"name\" FROM \"t\" ORDER BY \"id\"");
        assert_eq!(select_sorted(1, "SELECT * FROM a;", true, &c, 1), "SELECT [id], [name] FROM (SELECT * FROM a) AS dbm_q ORDER BY [id]");
    }

    // ---- real SQLite: compare two tables, apply the script, they are identical

    fn tables(dir: &std::path::Path) -> Session {
        let mut s = Session::new_sqlite(&dir.join("c.db"), None).unwrap();
        s.run("CREATE TABLE a(id INTEGER PRIMARY KEY, name TEXT, qty REAL); CREATE TABLE b(id INTEGER PRIMARY KEY, name TEXT, qty REAL)").unwrap();
        let mut sql = String::from("BEGIN;");
        for i in 1..=2000 {
            sql += &format!("INSERT INTO a VALUES ({i}, 'name {i}', {});", i % 17);
            // b: every 100th differs, every 250th missing, plus extra rows
            if i % 250 == 0 { continue; }
            let name = if i % 100 == 0 { format!("CHANGED {i}") } else { format!("name {i}") };
            sql += &format!("INSERT INTO b VALUES ({i}, '{name}', {});", i % 17);
        }
        for i in 3001..=3005 { sql += &format!("INSERT INTO b VALUES ({i}, 'extra', 1);"); }
        sql += "COMMIT;";
        s.run(&sql).unwrap();
        s
    }

    fn compare_sqlite(s: &mut Session, cols: &[String]) -> (Vec<Rec>, Vec<(Rec, Vec<usize>)>, Vec<Rec>, u64) {
        let mut t = crate::jobs::side_session(s).unwrap();
        let cancel = AtomicBool::new(false);
        let (mut left, mut diffs, mut right, mut same) = (vec![], vec![], vec![], 0u64);
        std::thread::scope(|sc| {
            let mut l = read_sorted(sc, s, select_sorted(0, "a", false, cols, 1), &cancel);
            let mut r = read_sorted(sc, &mut t, select_sorted(0, "b", false, cols, 1), &cancel);
            merge(&mut l, &mut r, 1, &Opts::default(), &mut |i| {
                match i { Item::Same => same += 1, Item::Diff { left: a, changed, .. } => diffs.push((a, changed)), Item::OnlyLeft(a) => left.push(a), Item::OnlyRight(b) => right.push(b) }
                true
            }).unwrap();
        });
        (left, diffs, right, same)
    }

    #[test]
    fn apply_sync_makes_two_sqlite_tables_identical() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = tables(dir.path());
        let cols: Vec<String> = ["id", "name", "qty"].iter().map(|c| c.to_string()).collect();
        let (left, diffs, right, same) = compare_sqlite(&mut s, &cols);
        assert_eq!((left.len(), diffs.len(), right.len()), (8, 20 - 4, 5), "{} {}", left.len(), diffs.len());
        assert_eq!(same, 2000 - 8 - 16);
        let cfg = SyncCfg { eng: 0, table: "b".into(), cols: cols.clone(), nkeys: 1, numeric: vec![true, false, true], identity: false };
        let stmts = sync_script(&cfg, &Groups { only_left: &left, diffs: &diffs, only_right: &right, inserts: true, updates: true, deletes: true });
        s.run("BEGIN").unwrap();
        for st in &stmts { s.run(st).unwrap(); }
        s.run("COMMIT").unwrap();
        let (l2, d2, r2, same2) = compare_sqlite(&mut s, &cols);
        assert!(l2.is_empty() && d2.is_empty() && r2.is_empty(), "left {} diff {} right {}", l2.len(), d2.len(), r2.len());
        assert_eq!(same2, 2000);
    }
}
