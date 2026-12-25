//! Microsoft Access over ODBC (Windows only). The tests skip themselves when no Access driver is installed.
#![cfg(windows)]

use database4_core::db::{access_connection_string, Session};

fn driver_available() -> bool {
    database4_core::db_safety::access_diagnostic().map(|t| t.contains("Microsoft Access Driver")).unwrap_or(false)
}

/// A file named by DB4_ACCESS_FILE (a copy of an .accdb / .mdb with at least one table), when given.
#[test]
fn opens_an_access_file_when_one_is_provided() {
    let Ok(path) = std::env::var("DB4_ACCESS_FILE") else { eprintln!("skipped: DB4_ACCESS_FILE not set"); return };
    if !driver_available() { eprintln!("skipped: no Access driver"); return; }
    let mut s = Session::open_odbc(access_connection_string(&path, ""), false, "Access".into()).expect("open");
    let t = s.list_tables().unwrap();
    assert!(!t.is_empty());
    let r = s.run(&s.browse_sql(&t[0])).unwrap();
    assert!(!r.cols.is_empty());
}

#[test]
fn reports_the_driver_state() {
    // never fails: it documents what the runner has
    eprintln!("access driver available: {}", driver_available());
}
