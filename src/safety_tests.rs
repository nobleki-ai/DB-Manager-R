use crate::{db::{self, Session}, db_safety, egui, App};

#[test]
fn encrypted_database_has_no_plaintext_working_file_and_persists_returning() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("secret.db");
    let mut session = Session::new_sqlite(&path, Some("correct-password")).unwrap();
    session.run("CREATE TABLE secrets(id INTEGER PRIMARY KEY, value TEXT)").unwrap();
    session.run("INSERT INTO secrets(value) VALUES ('private-sentinel') RETURNING id").unwrap();
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    let bytes = std::fs::read(&path).unwrap();
    assert!(!bytes.windows(16).any(|w| w == b"private-sentinel"));
    assert!(session.run("ATTACH ':memory:' AS other").is_err());
    assert!(session.run("PRAGMA temp_store=FILE").is_err());
    assert!(session.run("PRAGMA writable_schema=ON").is_err());
    assert!(session.run(&format!("VACUUM INTO '{}'", dir.path().join("leak.db").display().to_string().replace('\'', "''"))).is_err());
    assert!(!dir.path().join("leak.db").exists());
    drop(session);
    assert!(Session::open_sqlite(&path, Some("wrong")).is_err());
    let mut reopened = Session::open_sqlite(&path, Some("correct-password")).unwrap();
    assert_eq!(reopened.run("SELECT value FROM secrets").unwrap().rows[0][0], "private-sentinel");
    let mut changed = bytes;
    changed[120] ^= 1;
    std::fs::write(&path, changed).unwrap();
    assert!(Session::open_sqlite(&path, Some("correct-password")).is_err());
}

#[test]
fn refuses_overwrite_ambiguous_edits_and_missing_primary_keys() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("existing.db");
    std::fs::write(&path, b"original bytes").unwrap();
    assert!(Session::new_sqlite(&path, None).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"original bytes");
    let mut session = Session::new_sqlite(&dir.path().join("rows.db"), None).unwrap();
    session.run("CREATE TABLE t(rowid INTEGER, value TEXT); INSERT INTO t VALUES(1, 'a'),(1, 'b')").unwrap();
    assert!(session.update_cell("t", "value", "1", "overwrite").is_err());
    assert_eq!(session.run("SELECT value FROM t ORDER BY value").unwrap().rows, vec![vec!["a"], vec!["b"]]);
    assert!(session.update_cell("t", "value", "invalid", "x").is_err());
    assert!(session.delete_sqlite_row("t", "1").is_err());
    assert_eq!(session.run("SELECT count(*) FROM t").unwrap().rows[0][0], "2");
    assert!(db_safety::primary_predicate(1, &[], &["value".into()], &[0], &["same".into()]).is_err());
    assert_eq!(db_safety::primary_predicate(1, &["id".into()], &["id".into(), "value".into()], &[1,0], &["7".into(), "same".into()]).unwrap(), "[id] = 7");
    assert_eq!(db::qi(1, "a]b"), "[a]]b]");
}

#[test]
fn credentials_are_redacted_even_with_braces_and_semicolons() {
    let text = db_safety::redact_connection_string("Driver={Access};Dbq=C:\\data.accdb;PWD={secret;other}}value};Uid=alice;password=another-secret;");
    assert_eq!(text, "Driver={Access};Dbq=C:\\data.accdb;Uid=alice");
    assert!(!db_safety::redact_connection_string("server=localhost;password={unterminated").contains("unterminated"));
}

#[test]
fn sqlite_scripts_run_every_statement_and_finish_returning_writes() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new_sqlite(&dir.path().join("script.db"), None).unwrap();
    s.run("SELECT 1; CREATE TABLE t(id INTEGER PRIMARY KEY); INSERT INTO t VALUES(1); SELECT count(*) FROM t").unwrap();
    assert_eq!(s.run("SELECT count(*) FROM t").unwrap().rows[0][0], "1");
    let result = s.run("WITH RECURSIVE n(x) AS (SELECT 2 UNION ALL SELECT x+1 FROM n WHERE x<200003) INSERT INTO t SELECT x FROM n RETURNING id").unwrap();
    assert_eq!(result.rows.len(), db::MAX_ROWS);
    assert!(result.message.contains("Display limit"));
    assert_eq!(s.run("SELECT count(*) FROM t").unwrap().rows[0][0], "200003");
    assert!(s.delete_sqlite_row("t", "invalid").is_err());
}

#[test]
fn encrypted_reads_do_not_rewrite_files_and_stale_writes_are_blocked() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shared.db");
    let mut first = Session::new_sqlite(&path, Some("password")).unwrap();
    first.run("CREATE TABLE t(id INTEGER PRIMARY KEY, value TEXT); INSERT INTO t VALUES(1,'old')").unwrap();
    let mut stale = Session::open_sqlite(&path, Some("password")).unwrap();
    first.update_cell("t", "value", "1", "new").unwrap();
    let current = std::fs::read(&path).unwrap();
    assert_eq!(stale.run("SELECT value FROM t").unwrap().rows[0][0], "old");
    assert_eq!(std::fs::read(&path).unwrap(), current);
    assert!(stale.update_cell("t", "value", "1", "stale").is_err());
    assert!(stale.save_error.is_some());
    assert_eq!(std::fs::read(&path).unwrap(), current);
}

