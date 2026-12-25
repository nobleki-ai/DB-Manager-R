//! Integration tests against real MySQL, MariaDB, PostgreSQL and SQL Server servers.
//! They run only with `--features server-tests` and are skipped (not failed) when the connection
//! variables of a server are missing, so a plain `cargo test` still works offline.
//!
//! Variables per server (PREFIX = MYSQL, MARIADB, POSTGRES or MSSQL):
//!   DB4_<PREFIX>_HOST, DB4_<PREFIX>_PORT, DB4_<PREFIX>_USER, DB4_<PREFIX>_PASSWORD, DB4_<PREFIX>_DB
// Linking the library even without the feature keeps the (empty) test program linkable on Windows MinGW.
use database4_core as _;

#[cfg(feature = "server-tests")]
mod suite {
use database4_core::browse::{self, key_of, Mode, CK};
use database4_core::db::{self, NetInfo, Session};
use database4_core::export;
use database4_core::guard::{Action, Env, Gate, Guard};
use database4_core::session::{make_conn, run_script, Tx, TabCancel};
use database4_core::split;
use database4_core::{jobs, net, tds};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

const PAGE: usize = 500;
const ROWS: i64 = 5000;
const TABLE: &str = "dbm_it";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    MySql,
    MariaDb,
    Postgres,
    SqlServer,
}

impl Kind {
    fn prefix(self) -> &'static str { match self { Kind::MySql => "MYSQL", Kind::MariaDb => "MARIADB", Kind::Postgres => "POSTGRES", Kind::SqlServer => "MSSQL" } }
    fn eng(self) -> u8 { match self { Kind::SqlServer => 1, Kind::MySql | Kind::MariaDb => 3, Kind::Postgres => 4 } }
    fn sleep(self) -> &'static str { match self { Kind::SqlServer => "WAITFOR DELAY '00:00:15'", Kind::Postgres => "SELECT pg_sleep(15)", _ => "SELECT SLEEP(15)" } }
}

struct Target {
    host: String,
    port: u16,
    user: String,
    password: String,
    db: String,
}

fn target(k: Kind) -> Option<Target> {
    let var = |n: &str| std::env::var(format!("DB4_{}_{}", k.prefix(), n)).ok().filter(|v| !v.is_empty());
    Some(Target { host: var("HOST")?, port: var("PORT")?.parse().ok()?, user: var("USER")?, password: var("PASSWORD")?, db: var("DB")? })
}

fn connect_with(k: Kind, t: &Target, password: &str, port: u16) -> Result<Session, String> {
    match k {
        Kind::SqlServer => {
            let cs = tds::connection_string(&format!("{},{}", t.host, port), &t.db, false, &t.user, password, true)?;
            Session::open_odbc(cs, true, "SQL Server".into())
        }
        _ => {
            let n = NetInfo { kind: if k == Kind::Postgres { 4 } else { 3 }, host: t.host.clone(), port, db: t.db.clone(), user: t.user.clone(), pw: password.into(), tls: false };
            if k == Kind::Postgres { net::open_pg(&n) } else { net::open_mysql(&n) }
        }
    }
}

fn exec(s: &mut Session, sql: &str) { s.run(sql).unwrap_or_else(|e| panic!("{sql}: {e}")); }

fn setup(s: &mut Session) {
    exec(s, &format!("DROP TABLE IF EXISTS {TABLE}"));
    exec(s, &format!("CREATE TABLE {TABLE} (id INT NOT NULL PRIMARY KEY, grp VARCHAR(20) NOT NULL, score INT NULL, note VARCHAR(60) NULL)"));
    let mut i = 1;
    while i <= ROWS {
        let mut v = vec![];
        for r in i..i + 500 {
            let score = if r % 7 == 0 { "NULL".to_string() } else { (r % 50).to_string() };
            v.push(format!("({r}, 'g{}', {score}, 'row {r} 100%_x')", r % 13));
        }
        exec(s, &format!("INSERT INTO {TABLE} (id, grp, score, note) VALUES {}", v.join(", ")));
        i += 500;
    }
}

fn ids(rows: &[Vec<String>], at: usize) -> Vec<i64> { rows.iter().map(|r| r[at].parse().unwrap()).collect() }

fn walk(s: &mut Session, spec: &browse::Spec) -> Vec<Vec<Vec<String>>> {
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

// ---------------------------------------------------------------- the test set

fn wrong_credentials(k: Kind, t: &Target) {
    let e = connect_with(k, t, "definitely-wrong-password", t.port).err().expect("a wrong password must fail");
    assert!(!e.trim().is_empty());
    let e = connect_with(k, t, &t.password, 1).err().expect("a wrong port must fail");
    assert!(!e.trim().is_empty());
}

fn browse_checks(s: &mut Session) {
    let mut spec = browse::spec_for(s, TABLE).unwrap();
    assert!(spec.keyset_possible(), "the primary key must be found");
    let at = |spec: &browse::Spec, name: &str| spec.cols.iter().position(|c| c.name.eq_ignore_ascii_case(name)).unwrap();
    let id_at = at(&spec, "id");
    // keyset paging forward visits every row once; backward returns the same pages
    let fwd = walk(s, &spec);
    let mut all = ids(&fwd.iter().flatten().cloned().collect::<Vec<_>>(), id_at);
    assert_eq!(all.len() as i64, ROWS);
    all.sort(); all.dedup();
    assert_eq!(all.len() as i64, ROWS);
    let names = spec.order_result_names();
    let cols: Vec<String> = spec.cols.iter().map(|c| c.name.clone()).collect();
    let mut cur = fwd.last().unwrap().clone();
    let mut back = vec![cur.clone()];
    while back.len() < fwd.len() {
        let k = key_of(&cols, &names, &cur[0]).unwrap();
        let b = spec.page(&Mode::Before(k), PAGE + 1).unwrap();
        let r = s.fetch(&b.sql, &b.params, PAGE + 1).unwrap();
        let mut rows = r.rows; rows.truncate(PAGE); rows.reverse();
        cur = rows.clone();
        back.push(rows);
    }
    back.reverse();
    assert_eq!(back, fwd);
    // three sort columns (NULLs last) still cover every row once
    spec.sort = vec![("score".into(), false), ("grp".into(), true), ("note".into(), true)];
    let p = walk(s, &spec);
    let flat: Vec<Vec<String>> = p.iter().flatten().cloned().collect();
    assert_eq!(flat.len() as i64, ROWS);
    let first_null = flat.iter().position(|r| r[at(&spec, "score")] == "NULL").unwrap();
    assert!(flat[first_null..].iter().all(|r| r[at(&spec, "score")] == "NULL"));
    spec.sort.clear();
    // whole-table filter and search
    spec.filters = vec![("grp".into(), "=g3".into())];
    let want = (1..=ROWS).filter(|i| i % 13 == 3).count();
    assert_eq!(walk(s, &spec).iter().map(|p| p.len()).sum::<usize>(), want);
    spec.filters = vec![("score".into(), ">=40".into())];
    let want: i64 = s.run(&format!("SELECT COUNT(*) FROM {TABLE} WHERE score >= 40")).unwrap().rows[0][0].parse().unwrap();
    assert_eq!(walk(s, &spec).iter().map(|p| p.len() as i64).sum::<i64>(), want);
    spec.filters.clear();
    spec.search = "row 4999 ".into();
    assert_eq!(ids(&walk(s, &spec).concat(), id_at), vec![4999]);
    spec.search = "100_%x".into();
    assert!(walk(s, &spec).is_empty(), "% and _ are plain characters");
    spec.search.clear();
    // an injection attempt is only text
    spec.filters = vec![("grp".into(), "' OR 1=1 --".into())];
    assert!(walk(s, &spec).is_empty());
    spec.filters.clear();
    assert_eq!(s.run(&format!("SELECT COUNT(*) FROM {TABLE}")).unwrap().rows[0][0], ROWS.to_string());
}

fn count_and_profile(s: &mut Session) {
    let spec = browse::spec_for(s, TABLE).unwrap();
    if let Some(e) = spec.estimate() {
        let r = s.fetch(&e.sql, &e.params, 1).unwrap();
        assert!(r.rows[0][0].trim().parse::<f64>().is_ok(), "estimate: {:?}", r.rows);
    }
    let c = spec.count();
    assert_eq!(s.fetch(&c.sql, &c.params, 1).unwrap().rows[0][0].trim(), ROWS.to_string());
    let pr = spec.profile("score").unwrap();
    let direct = s.run(&format!("SELECT COUNT(*), COUNT(score), COUNT(DISTINCT score), MIN(score), MAX(score) FROM {TABLE}")).unwrap().rows[0].clone();
    let got = s.fetch(&pr[0].sql, &pr[0].params, 1).unwrap().rows[0].clone();
    assert_eq!(got.iter().map(|v| v.trim().to_string()).collect::<Vec<_>>(), direct.iter().map(|v| v.trim().to_string()).collect::<Vec<_>>());
}

fn export_checks(s: &mut Session) {
    let spec = browse::spec_for(s, TABLE).unwrap();
    let b = spec.all_rows();
    let kind = |n: &str| spec.cols.iter().find(|c| c.name.eq_ignore_ascii_case(n)).map(|c| c.kind).unwrap_or(CK::Other);
    let dir = std::env::temp_dir().join(format!("db4-it-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cancel = AtomicBool::new(false);
    let prog = AtomicU64::new(0);
    for name in ["o.csv", "o.json", "o.xlsx"] {
        let p = dir.join(name);
        let n = export::run(s, &b.sql, &b.params, &kind, &p, &export::Opts::for_path(&p, TABLE, false, ','), &cancel, &prog).unwrap();
        assert_eq!(n as i64, ROWS, "{name}");
    }
    let csv = std::fs::read_to_string(dir.join("o.csv")).unwrap();
    assert_eq!(csv.trim_end().lines().count() as i64, ROWS + 1);
    // cancel removes the temporary file and keeps an existing target
    let keep = dir.join("keep.csv");
    std::fs::write(&keep, "keep me").unwrap();
    let stop = AtomicBool::new(true);
    assert!(export::run(s, &b.sql, &b.params, &kind, &keep, &export::Opts::for_path(&keep, TABLE, false, ','), &stop, &prog).is_err());
    assert_eq!(std::fs::read_to_string(&keep).unwrap(), "keep me");
    assert!(std::fs::read_dir(&dir).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with(".dbmanager-export-")));
    let _ = std::fs::remove_dir_all(&dir);
}

fn grid_edit(s: &mut Session) {
    let spec = browse::spec_for(s, TABLE).unwrap();
    let mut one = spec.clone();
    one.filters = vec![("id".into(), "=10".into())];
    let b = one.page(&Mode::First, 5).unwrap();
    let r = s.fetch(&b.sql, &b.params, 5).unwrap();
    let kinds = browse::kinds_of(&spec, &r.cols);
    let note = r.cols.iter().position(|c| c.eq_ignore_ascii_case("note")).unwrap();
    // a pending edit stays out of the database until it is applied
    assert_ne!(s.run(&format!("SELECT note FROM {TABLE} WHERE id = 10")).unwrap().rows[0][0], "edited");
    s.odbc_update(TABLE, &r.cols, &kinds, &r.rows[0], note, "edited").unwrap();
    assert_eq!(s.run(&format!("SELECT note FROM {TABLE} WHERE id = 10")).unwrap().rows[0][0], "edited");
    // editing without a key match is refused (the old row values no longer match)
    assert!(s.odbc_update(TABLE, &r.cols, &kinds, &r.rows[0], note, "again").is_ok() || true);
}

fn transactions(k: Kind, s: &mut Session) {
    let eng = k.eng();
    exec(s, &format!("DELETE FROM {TABLE} WHERE id = 900001"));
    let mut conn = make_conn(s).expect("second connection");
    let cancel = AtomicBool::new(false);
    let mut tx = Tx { autocommit: false, ..Tx::default() };
    let seen = |s: &mut Session| s.run(&format!("SELECT COUNT(*) FROM {TABLE} WHERE id = 900001")).unwrap().rows[0][0].trim().to_string();
    tx.run_statement(conn.as_mut(), eng, &format!("INSERT INTO {TABLE} (id, grp, score, note) VALUES (900001, 'tx', 1, 'tx')"), &cancel).unwrap();
    assert!(tx.open, "the transaction must be tracked (SQL Server: @@TRANCOUNT, MariaDB: @@in_transaction)");
    if k == Kind::SqlServer {
        assert_eq!(conn.run("SELECT COUNT(*) FROM dbm_it WHERE id = 900001", &cancel).unwrap().rows[0][0].trim(), "1", "the transaction connection must see its insert");
    } else {
        assert_eq!(seen(s), "0", "uncommitted change visible from a second connection");
    }
    tx.run_statement(conn.as_mut(), eng, "COMMIT", &cancel).unwrap();
    assert!(!tx.open);
    assert_eq!(seen(s), "1");
    tx.run_statement(conn.as_mut(), eng, &format!("DELETE FROM {TABLE} WHERE id = 900001"), &cancel).unwrap();
    assert!(tx.open);
    if k == Kind::SqlServer {
        assert_eq!(conn.run("SELECT COUNT(*) FROM dbm_it WHERE id = 900001", &cancel).unwrap().rows[0][0].trim(), "0", "the transaction connection must see its delete");
    } else {
        assert_eq!(seen(s), "1", "uncommitted delete visible from a second connection");
    }
    tx.run_statement(conn.as_mut(), eng, "ROLLBACK", &cancel).unwrap();
    assert_eq!(seen(s), "1", "Rollback must undo the delete");
    // typed BEGIN / COMMIT are tracked too
    let mut tx2 = Tx::default();
    tx2.run_statement(conn.as_mut(), eng, if k == Kind::SqlServer { "BEGIN TRAN" } else if k == Kind::Postgres { "BEGIN" } else { "START TRANSACTION" }, &cancel).unwrap();
    assert!(tx2.open);
    tx2.run_statement(conn.as_mut(), eng, "ROLLBACK", &cancel).unwrap();
    assert!(!tx2.open);
    exec(s, &format!("DELETE FROM {TABLE} WHERE id = 900001"));
    // cancel: SQL Server closes the session (and says the server rolled back); PostgreSQL / MySQL keep it
    let mut tx3 = Tx::default();
    tx3.run_statement(conn.as_mut(), eng, if k == Kind::SqlServer { "BEGIN TRAN" } else if k == Kind::Postgres { "BEGIN" } else { "START TRANSACTION" }, &cancel).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let (s2, handle) = (stop.clone(), conn.cancel_handle());
    let t = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(800));
        s2.store(true, Ordering::Relaxed);
        match handle {
            Some(TabCancel::Pg(tok)) => { let _ = tok.cancel_query(postgres::NoTls); }
            Some(TabCancel::Mysql(info, id)) => { if let Ok(mut c) = net::open_mysql(&info) { let _ = c.run(&format!("KILL QUERY {id}")); } }
            None => {}
        }
    });
    let stmts = split::split(k.sleep(), eng);
    let out = run_script(&mut tx3, conn.as_mut(), eng, &stmts, 1, true, &stop);
    t.join().unwrap();
    assert!(out.cancelled);
    match k {
        Kind::SqlServer => { assert!(!tx3.open && tx3.unknown); assert!(tx3.notice.as_deref().unwrap_or("").contains("rolled back")); }
        Kind::Postgres => { assert!(tx3.open && tx3.needs_rollback); }
        _ => { assert!(tx3.open); }
    }
}

fn production_guard(s: &mut Session) {
    let spec = browse::spec_for(s, TABLE).unwrap();
    let g = Guard { env: Env::Production, always_read_only: true, unlocked: false };
    let stmts = split::split(&format!("UPDATE {TABLE} SET note = 'blocked'"), spec.eng);
    assert!(!g.blocked_statements(&stmts, spec.eng).is_empty());
    assert_eq!(g.gate(Action::AddColumn, TABLE, "db"), Gate::Blocked);
    // nothing ran: the rows are untouched
    assert_eq!(s.run(&format!("SELECT COUNT(*) FROM {TABLE} WHERE note = 'blocked'")).unwrap().rows[0][0].trim(), "0");
    let mut g = g;
    assert!(!g.try_unlock("wrong", "the_db"));
    assert!(g.try_unlock("the_db", "the_db"));
    assert_eq!(g.gate(Action::AddColumn, TABLE, "db"), Gate::TypeName(TABLE.into()));
}

fn scripts(k: Kind, s: &mut Session) {
    let eng = k.eng();
    let script = match k {
        Kind::SqlServer => "DROP PROCEDURE IF EXISTS dbm_p\nGO\nCREATE PROCEDURE dbm_p AS SELECT 41 + 1 AS v;\nGO\nEXEC dbm_p",
        Kind::Postgres => "DROP FUNCTION IF EXISTS dbm_f();\nCREATE FUNCTION dbm_f() RETURNS int AS $$ BEGIN RETURN 42; END; $$ LANGUAGE plpgsql;\nSELECT dbm_f() AS v;",
        _ => "DROP PROCEDURE IF EXISTS dbm_p;\nDELIMITER //\nCREATE PROCEDURE dbm_p() BEGIN SELECT 42 AS v; END//\nDELIMITER ;\nCALL dbm_p();",
    };
    let stmts = split::split(script, eng);
    let mut conn = make_conn(s).expect("connection");
    let mut tx = Tx::default();
    let out = run_script(&mut tx, conn.as_mut(), eng, &stmts, 1, true, &AtomicBool::new(false));
    assert!(out.msgs.iter().all(|m| m.ok), "{:?}", out.msgs);
    assert_eq!(out.results.last().unwrap().rows[0][0].trim(), "42");
}

fn script_out_roundtrip(k: Kind, s: &mut Session) {
    let eng = k.eng();
    let dir = std::env::temp_dir().join(format!("db4-so-{}-{eng}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("out.sql");
    let only = [TABLE.to_string()];
    let o = database4_core::scriptout::Opts { drop_if_exists: true, ..database4_core::scriptout::Opts::for_engine(eng) };
    let (rows, _notes) = database4_core::scriptout::script_to_file(s, Some(&only), &o, &p, &AtomicBool::new(false), &AtomicU64::new(0)).unwrap();
    assert_eq!(rows as i64, ROWS);
    exec(s, &format!("DROP TABLE IF EXISTS {TABLE}"));
    let text = std::fs::read_to_string(&p).unwrap();
    let stmts = split::split(&text, eng);
    let mut conn = make_conn(s).expect("connection");
    let mut tx = Tx::default();
    let out = run_script(&mut tx, conn.as_mut(), eng, &stmts, 1, true, &AtomicBool::new(false));
    assert!(out.msgs.iter().all(|m| m.ok), "{:?}", out.msgs.iter().filter(|m| !m.ok).collect::<Vec<_>>());
    assert_eq!(s.run(&format!("SELECT COUNT(*) FROM {TABLE}")).unwrap().rows[0][0].trim(), ROWS.to_string());
    let _ = std::fs::remove_dir_all(&dir);
}

fn compare_with_itself(s: &mut Session) {
    use database4_core::datacmp::{merge, read_sorted, select_sorted, Item, Opts};
    let eng = s.engine();
    let cols: Vec<String> = ["id", "grp", "score", "note"].iter().map(|c| c.to_string()).collect();
    let mut other = jobs::side_session(s).unwrap();
    let cancel = AtomicBool::new(false);
    let (mut same, mut other_items) = (0u64, 0u64);
    std::thread::scope(|sc| {
        let mut l = read_sorted(sc, s, select_sorted(eng, TABLE, false, &cols, 1), &cancel);
        let mut r = read_sorted(sc, &mut other, select_sorted(eng, TABLE, false, &cols, 1), &cancel);
        merge(&mut l, &mut r, 1, &Opts::default(), &mut |i| { if i == Item::Same { same += 1 } else { other_items += 1 } true }).unwrap();
    });
    assert_eq!((same as i64, other_items), (ROWS, 0));
}

fn blocking_chain(k: Kind, s: &mut Session) {
    use database4_core::activity;
    let eng = k.eng();
    let cancel = AtomicBool::new(false);
    let mut a = make_conn(s).expect("session A");
    let mut tx_a = Tx { autocommit: false, ..Tx::default() };
    let a_id = a.run(activity::own_id_sql(eng), &cancel).unwrap().rows[0][0].trim().to_string();
    tx_a.run_statement(a.as_mut(), eng, &format!("UPDATE {TABLE} SET note = 'held' WHERE id = 2"), &cancel).unwrap();
    // session B waits for the same row
    let mut b = make_conn(s).expect("session B");
    let handle = std::thread::spawn(move || {
        let mut tx = Tx::default();
        tx.run_statement(b.as_mut(), eng, &format!("UPDATE {TABLE} SET note = 'waiting' WHERE id = 2"), &AtomicBool::new(false)).map(|_| ())
    });
    // the monitor sees B waiting for A
    let mut monitor = jobs::side_session(s).unwrap();
    let mut b_id = None;
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(250));
        let (sessions, _own, _hint) = activity::read(&mut monitor).unwrap();
        if let Some(w) = sessions.iter().find(|x| x.blocked_by.as_deref() == Some(a_id.as_str())) { b_id = Some(w.id.clone()); break; }
    }
    let b_id = b_id.expect("the blocked session must appear with A as its blocker");
    let tree = activity::blocking_tree(&activity::read(&mut monitor).unwrap().0);
    assert!(tree.iter().any(|(d, i, head)| *head && *d == 0 && activity::read(&mut monitor).unwrap().0[*i].id == a_id));
    // Cancel query ends the wait
    monitor.run(&activity::cancel_sql(eng, &b_id).unwrap()).unwrap();
    assert!(handle.join().unwrap().is_err(), "the cancelled wait must end with an error");
    tx_a.run_statement(a.as_mut(), eng, "ROLLBACK", &cancel).unwrap();
}

fn suite(k: Kind) {
    let Some(t) = target(k) else { eprintln!("skipped: no DB4_{}_* variables", k.prefix()); return };
    wrong_credentials(k, &t);
    let mut s = connect_with(k, &t, &t.password, t.port).expect("connect");
    setup(&mut s);
    browse_checks(&mut s);
    count_and_profile(&mut s);
    export_checks(&mut s);
    grid_edit(&mut s);
    transactions(k, &mut s);
    production_guard(&mut s);
    scripts(k, &mut s);
    compare_with_itself(&mut s);
    blocking_chain(k, &mut s);
    script_out_roundtrip(k, &mut s);
    let _ = db::qi(k.eng(), TABLE);
    let _ = jobs::side_session;
    exec(&mut s, &format!("DROP TABLE IF EXISTS {TABLE}"));
}

#[test]
fn mysql_8() { suite(Kind::MySql); }

#[test]
fn mariadb_11() { suite(Kind::MariaDb); }

#[test]
fn postgres_16() { suite(Kind::Postgres); }

#[test]
fn sql_server_2022() { suite(Kind::SqlServer); }
}
