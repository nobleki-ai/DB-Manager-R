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
fn encrypt_change_password_decrypt_and_backup_preserve_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("roundtrip.db");
    let mut session = Session::new_sqlite(&path, None).unwrap();
    session.run("CREATE TABLE t(id INTEGER PRIMARY KEY, value TEXT)").unwrap();
    session.run("INSERT INTO t VALUES(1, 'keep me')").unwrap();
    session.set_password(Some("first")).unwrap();
    session.backup_before_write = true;
    session.update_cell("t", "value", "1", "new value").unwrap();
    let backup = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().path()).find(|p| p.extension().is_some_and(|s| s == "bak")).unwrap();
    let mut before = Session::open_sqlite(&backup, Some("first")).unwrap();
    assert_eq!(before.run("SELECT value FROM t").unwrap().rows[0][0], "keep me");
    session.set_password(Some("second")).unwrap();
    assert!(Session::open_sqlite(&path, Some("first")).is_err());
    session.run("BEGIN").unwrap();
    session.run("UPDATE t SET value='uncommitted'").unwrap();
    let mut disk = Session::open_sqlite(&path, Some("second")).unwrap();
    assert_eq!(disk.run("SELECT value FROM t").unwrap().rows[0][0], "new value");
    session.run("ROLLBACK").unwrap();
    session.set_password(None).unwrap();
    let mut plain = Session::open_sqlite(&path, None).unwrap();
    assert_eq!(plain.run("SELECT value FROM t").unwrap().rows[0][0], "new value");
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
fn failed_pending_edits_are_kept_and_navigation_is_guarded() {
    let mut app = App::new(Some("not-saved.png".into()));
    assert!(!app.result.rows.is_empty(), "{}", app.status);
    app.pending_mode = true;
    app.set_cell(0, 3, "Paris".into()).unwrap();
    app.set_cell(1, 1, "1".into()).unwrap();
    app.set_cell(2, 3, "Rome".into()).unwrap();
    let active = app.active;
    app.new_tab();
    assert_eq!(app.active, active);
    app.apply_pending();
    assert_eq!(app.pending.len(), 2, "{}", app.status);
    assert_eq!(app.pending[0].new, "1");
    assert_eq!(app.pending[1].new, "Rome");
    assert!(app.status.contains("kept for retry"));
    app.pending[0].new = "22".into();
    app.apply_pending();
    assert!(app.pending.is_empty(), "{}", app.status);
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

#[test]
fn failed_disk_save_keeps_only_unapplied_pending_edits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("retry.db");
    let mut s = Session::new_sqlite(&path, Some("password")).unwrap();
    s.run("CREATE TABLE t(id INTEGER PRIMARY KEY, value TEXT); INSERT INTO t VALUES(1,'a'),(2,'b')").unwrap();
    let mut app = App::new(Some("not-saved.png".into()));
    app.attach(s);
    app.open_table("t", true);
    app.pending_mode = true;
    app.set_cell(0, 2, "first".into()).unwrap();
    app.set_cell(1, 2, "second".into()).unwrap();
    let original = std::fs::read(&path).unwrap();
    std::fs::write(&path, b"external change").unwrap();
    app.apply_pending();
    assert_eq!(app.pending.len(), 1, "{}", app.status);
    assert_eq!(app.pending[0].new, "second");
    assert_eq!(app.undo.len(), 1);
    assert!(app.session.as_ref().unwrap().save_error.is_some());
    assert!(!app.changes_guard());
    std::fs::write(&path, original).unwrap();
    app.session.as_mut().unwrap().persist().unwrap();
    app.apply_pending();
    assert!(app.pending.is_empty(), "{}", app.status);
    let mut reopened = Session::open_sqlite(&path, Some("password")).unwrap();
    assert_eq!(reopened.run("SELECT value FROM t ORDER BY id").unwrap().rows, vec![vec!["first"], vec!["second"]]);
}

#[test]
fn paging_is_bounded_and_remembered_per_tab() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new_sqlite(&dir.path().join("pages.db"), None).unwrap();
    s.run("CREATE TABLE t(id INTEGER PRIMARY KEY); WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x<1051) INSERT INTO t SELECT x FROM n").unwrap();
    let mut app = App::new(Some("not-saved.png".into()));
    app.attach(s);
    app.open_table("t", false);
    assert_eq!(app.result.rows.len(), db::PAGE_ROWS);
    assert!(app.safety.next_page);
    app.start_query(String::new(), Some("t".into()), 500);
    assert_eq!(app.result.rows[0][1], "501");
    app.new_tab();
    assert_eq!(app.safety.offset, 0);
    assert!(!app.safety.next_page);
    app.switch_tab(0);
    assert_eq!(app.safety.offset, 500);
    assert!(app.safety.next_page);
    app.start_query(String::new(), Some("t".into()), 1000);
    assert_eq!(app.result.rows.len(), 51);
    assert!(!app.safety.next_page);
    app.session.as_mut().unwrap().run("BEGIN").unwrap();
    let active = app.active;
    app.new_tab();
    assert_eq!(app.active, active);
    app.session.as_mut().unwrap().run("ROLLBACK").unwrap();
}

#[test]
fn sqlite_primary_key_changes_keep_later_edits_and_undo_on_the_same_row() {
    let mut app = App::new(Some("not-saved.png".into()));
    let table = app.browse_table.clone().unwrap();
    let city = app.result.rows[0][3].clone();
    app.set_cell(0, 1, "101".into()).unwrap();
    assert_eq!(app.result.rows[0][0], "101");
    app.set_cell(0, 3, "Changed".into()).unwrap();
    app.undo_edit();
    app.undo_edit();
    assert_eq!(app.result.rows[0][1], "1");
    assert_eq!(app.result.rows[0][3], city);
    app.pending_mode = true;
    app.set_cell(0, 1, "101".into()).unwrap();
    app.set_cell(0, 3, "Changed again".into()).unwrap();
    app.apply_pending();
    assert!(app.pending.is_empty(), "{}", app.status);
    let result = app.session.as_mut().unwrap().run(&format!("SELECT City FROM {} WHERE id=101", db::qi(0, &table))).unwrap();
    assert_eq!(result.rows[0][0], "Changed again");
    app.undo_edit();
    assert_eq!(app.result.rows[0][1], "1");
    assert_eq!(app.result.rows[0][3], city);
}

fn wait_for_query(app: &mut App) {
    let ctx = egui::Context::default();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.safety.job.is_some() && std::time::Instant::now() < deadline {
        app.poll_query(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(app.safety.job.is_none(), "Query did not stop in time");
}

#[test]
fn background_queries_restore_tabs_and_cancellation_leaves_connection_usable() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new_sqlite(&dir.path().join("worker.db"), None).unwrap();
    s.run("CREATE TABLE a(id INTEGER PRIMARY KEY); CREATE TABLE b(id INTEGER PRIMARY KEY)").unwrap();
    let mut app = App::new(Some("not-saved.png".into()));
    app.screenshot = None;
    app.restore = vec!["a".into(), "b".into()];
    app.attach(s);
    wait_for_query(&mut app);
    assert_eq!(app.tabs.len(), 2);
    assert!(app.col_cache.contains_key("a"));
    assert!(app.col_cache.contains_key("b"));
    app.start_query("WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n) SELECT sum(x) FROM n".into(), None, 0);
    assert!(app.session.is_none());
    app.safety.job.as_ref().unwrap().request_cancel();
    wait_for_query(&mut app);
    assert!(app.status.contains("stopped"), "{}", app.status);
    app.start_query("SELECT 42".into(), None, 0);
    wait_for_query(&mut app);
    assert_eq!(app.result.rows, vec![vec!["42"]]);
}

#[test]
fn wal_backup_includes_committed_rows_without_sidecar_files() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new_sqlite(&dir.path().join("wal.db"), None).unwrap();
    s.run("PRAGMA journal_mode=WAL; CREATE TABLE t(value TEXT); INSERT INTO t VALUES('committed')").unwrap();
    let bytes = s.snapshot_bytes().unwrap();
    let path = dir.path().join("snapshot.db");
    std::fs::write(&path, bytes).unwrap();
    let mut reopened = Session::open_sqlite(&path, None).unwrap();
    assert_eq!(reopened.run("SELECT value FROM t").unwrap().rows[0][0], "committed");
}
