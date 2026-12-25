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

#[test]
fn scripts_transactions_and_production_guard_work_through_the_window_logic() {
    let dir = tempfile::tempdir().unwrap();
    let s = Session::new_sqlite(&dir.path().join("script.db"), None).unwrap();
    let mut app = App::new(Some("not-saved.png".into()));
    app.screenshot = None;
    app.attach(s);
    wait_for_query(&mut app);
    // several statements: messages with lines and several results
    app.sql = "CREATE TABLE z(a);\nINSERT INTO z VALUES (1);\nSELECT * FROM z;\nSELECT 2;".into();
    app.run_sql();
    wait_for_query(&mut app);
    assert_eq!(app.ss.msgs.len(), 4, "{}", app.status);
    assert_eq!(app.ss.msgs.iter().map(|m| m.line).collect::<Vec<_>>(), vec![1, 2, 3, 4]);
    assert_eq!(app.ss.results.len(), 2);
    // a failing statement stops the script and points at its line
    app.sql = "SELECT 1;\nSELEC oops;\nSELECT 3".into();
    app.run_sql();
    wait_for_query(&mut app);
    assert_eq!(app.ss.msgs.len(), 2);
    assert_eq!(app.sui.goto_line, Some(2));
    // auto-commit OFF: the change stays in a transaction until Commit / Rollback
    app.ss.ts.tx.autocommit = false;
    app.sql = "INSERT INTO z VALUES (2)".into();
    app.run_sql();
    wait_for_query(&mut app);
    assert!(app.ss.ts.tx.open);
    assert!(!app.changes_guard());
    app.tx_command("ROLLBACK");
    wait_for_query(&mut app);
    assert!(!app.ss.ts.tx.open);
    assert_eq!(app.session.as_mut().unwrap().run("SELECT COUNT(*) FROM z").unwrap().rows[0][0], "1");
    // Production, always read-only: changes are blocked until the database name is typed
    app.ss.ts.tx.autocommit = true;
    let ai = app.active_conn.unwrap();
    app.conns[ai].env = 2;
    app.conns[ai].ro = true;
    app.sql = "UPDATE z SET a = 5".into();
    app.run_sql();
    assert!(app.safety.job.is_none() && app.status.starts_with("Blocked"), "{}", app.status);
    assert!(!app.edit_allowed());
    let name = app.db_name_for_unlock();
    assert!(!app.guard().try_unlock("wrong", &name));
    assert!(app.guard().try_unlock(&name, &name));
    if let Some(i) = app.active_conn { app.sui.unlocked.insert(i); }
    assert!(app.edit_allowed());
    // UPDATE without WHERE on Production needs the table name typed
    app.run_sql();
    let dlg = app.sui.guard_dlg.as_ref().expect("dialog");
    assert_eq!(dlg.findings[0].level, crate::danger::Level::TypeName);
    assert_eq!(dlg.findings[0].object, "z");
    assert!(app.safety.job.is_none());
}

#[test]
fn production_guard_covers_designer_copy_and_tools() {
    use crate::guard::Action;
    use crate::guard_ui::Payload;
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new_sqlite(&dir.path().join("g.db"), None).unwrap();
    s.run("CREATE TABLE t(a, b); INSERT INTO t VALUES (1, 2)").unwrap();
    let mut app = App::new(Some("not-saved.png".into()));
    app.screenshot = None;
    app.attach(s);
    wait_for_query(&mut app);
    let ai = app.active_conn.unwrap();
    let cols = |app: &mut App| { wait_for_query(app); app.session.as_mut().unwrap().schema("t").unwrap().0.into_iter().map(|c| c.0).collect::<Vec<_>>() };
    app.design_table = "t".into();
    // Development: runs straight away, as before
    app.design_request("ALTER TABLE \"t\" ADD COLUMN \"c\" TEXT".into(), Action::AddColumn, "t".into());
    assert_eq!(cols(&mut app), vec!["a", "b", "c"]);
    assert!(app.sui.change.is_none());
    // Production, always read-only, locked: refused with the unlock hint
    app.conns[ai].env = 2;
    app.conns[ai].ro = true;
    app.design_request("ALTER TABLE \"t\" ADD COLUMN \"d\" TEXT".into(), Action::AddColumn, "t".into());
    assert!(app.status.starts_with("Blocked") && app.sui.show_unlock && app.sui.change.is_none());
    assert_eq!(cols(&mut app), vec!["a", "b", "c"]);
    app.sui.show_unlock = false;
    for (sql, a, o) in [("ALTER TABLE \"t\" RENAME COLUMN \"c\" TO \"cc\"", Action::RenameColumn, "c"), ("ALTER TABLE \"t\" DROP COLUMN \"c\"", Action::DropColumn, "c"), ("CREATE INDEX \"ix\" ON \"t\" (\"a\")", Action::CreateIndex, "t"), ("DROP INDEX \"ix\"", Action::DropIndex, "t")] {
        app.design_request(sql.into(), a, o.into());
        assert!(app.sui.change.is_none(), "{sql}");
    }
    assert_eq!(cols(&mut app), vec!["a", "b", "c"]);
    // unlocked Production: the column / table name must be typed
    app.sui.unlocked.insert(ai);
    app.design_request("ALTER TABLE \"t\" DROP COLUMN \"c\"".into(), Action::DropColumn, "c".into());
    let ch = app.sui.change.take().expect("typed confirmation");
    assert!(ch.need_typed && ch.object == "c");
    assert_eq!(cols(&mut app), vec!["a", "b", "c"]);
    assert!(!crate::danger::name_matches("x", &ch.object) && crate::danger::name_matches("C", &ch.object));
    app.perform(ch.payload);
    assert_eq!(cols(&mut app), vec!["a", "b"]);
    // Copy table: the TARGET connection decides
    let tpath = dir.path().join("target.db");
    drop(Session::new_sqlite(&tpath, None).unwrap());
    app.conns.push(crate::Conn { group: 0, name: "target.db".into(), key: tpath.display().to_string(), src: crate::Src::Sqlite(tpath.clone()), color: None, env: 2, ro: true });
    let ti = app.conns.len() - 1;
    app.cp_table = "t".into();
    app.cp_name = "t2".into();
    app.cp_other = Some(ti);
    app.cp_mode = 0;
    app.copy_request();
    assert!(app.cp_msg.starts_with("Blocked"), "{}", app.cp_msg);
    assert!(Session::open_sqlite(&tpath, None).unwrap().list_tables().unwrap().is_empty());
    app.sui.unlocked.insert(ti);
    app.copy_request(); // create / append mode: allowed once unlocked (target shown in red in the window)
    assert!(app.cp_msg.contains("opied") || app.cp_msg.contains("rows"), "{}", app.cp_msg);
    assert!(app.sui.change.is_none());
    app.cp_mode = 2; // replace needs the target table name
    app.copy_request();
    let ch = app.sui.change.take().expect("replace needs the name");
    assert!(ch.need_typed && ch.object == "t2" && matches!(ch.payload, Payload::Copy));
    // tools: only changing ones are guarded
    app.conns[ai].ro = true;
    app.sui.unlocked.remove(&ai);
    app.health_request("compact");
    assert!(app.status.starts_with("Blocked") && app.sui.change.is_none());
    app.sui.show_unlock = false;
    app.health_request("size");
    assert!(!app.health_report.is_empty());
    app.sui.unlocked.insert(ai);
    app.health_request("analyze");
    let ch = app.sui.change.take().expect("confirm");
    assert!(!ch.need_typed);
    let f = dir.path().join("b.db");
    std::fs::write(&f, b"").unwrap();
    app.restore_request(f.clone());
    let ch = app.sui.change.take().expect("restore asks for the database name");
    assert!(ch.need_typed && ch.object == app.db_name_of(ai));
    assert!(app.confirm_restore.is_none());
    // Development: the old confirmation, unchanged
    app.conns[ai].env = 0;
    app.restore_request(f.clone());
    assert!(app.confirm_restore.is_some() && app.sui.change.is_none());
    app.health_request("analyze");
    assert!(app.sui.change.is_none());
}

// ---- encrypted file compatibility (DB-3C-lite)

const GOLDEN_PW: &str = "correct horse battery";

fn data_file(name: &str) -> std::path::PathBuf { std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("data").join(name) }

/// Writes tests/data/sqlcipher4_sample.db (run once with --ignored). It is written by this program's own
/// SQLCipher-4 writer, so it pins the file format; a file made by DB Browser for SQLite can be dropped next to it.
#[test]
#[ignore]
fn make_golden_fixture() {
    let p = data_file("sqlcipher4_sample.db");
    let _ = std::fs::remove_file(&p);
    let mut s = Session::new_sqlite(&p, Some(GOLDEN_PW)).unwrap();
    s.run("CREATE TABLE people(id INTEGER PRIMARY KEY, name TEXT, city TEXT); INSERT INTO people(name, city) VALUES ('Ada','London'),('Alan','Wilmslow'),('Grace','New York')").unwrap();
}

fn page_count(path: &std::path::Path) -> usize { std::fs::metadata(path).unwrap().len() as usize / 4096 }

#[test]
fn golden_file_opens_reads_and_saves_back_in_the_same_format() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("copy.db");
    std::fs::copy(data_file("sqlcipher4_sample.db"), &p).unwrap();
    let before = std::fs::read(&p).unwrap();
    assert!(!crate::cipher::is_plain_sqlite(&before));
    let mut s = Session::open_sqlite(&p, Some(GOLDEN_PW)).unwrap();
    assert!(s.is_encrypted());
    assert_eq!(s.run("SELECT name FROM people ORDER BY id").unwrap().rows.iter().map(|r| r[0].clone()).collect::<Vec<_>>(), vec!["Ada", "Alan", "Grace"]);
    s.run("INSERT INTO people(name, city) VALUES ('Linus','Portland')").unwrap();
    drop(s);
    // what was saved is still a SQLCipher-4 file: same salt, whole pages, every page authenticates, header complete
    let after = std::fs::read(&p).unwrap();
    assert_ne!(before, after);
    assert_eq!(&before[..16], &after[..16], "the salt must stay the same");
    assert_eq!(after.len() % 4096, 0);
    let (plain, _keys) = crate::cipher::decrypt(&after, GOLDEN_PW).expect("every page must pass its HMAC check");
    crate::cipher::check_complete(&plain, after.len()).unwrap();
    assert_eq!(plain[16..18], [0x10, 0x00]);
    assert_eq!(plain[20], 80);
    let mut conn = crate::db_safety::memory_database(&plain).unwrap();
    let ok: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(ok, "ok");
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM people", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 4);
    let _ = &mut conn;
}

/// If a file made by DB Browser for SQLite (SQLCipher 4 defaults) is placed at tests/data/dbbrowser_sqlcipher4.db
/// with the password in tests/data/dbbrowser_sqlcipher4.password, it must open, read and save back.
#[test]
fn db_browser_file_opens_when_present() {
    let (f, pwf) = (data_file("dbbrowser_sqlcipher4.db"), data_file("dbbrowser_sqlcipher4.password"));
    if !f.exists() || !pwf.exists() { eprintln!("skipped: no DB Browser sample in tests/data"); return; }
    let pw = std::fs::read_to_string(pwf).unwrap().trim().to_string();
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("dbb.db");
    std::fs::copy(f, &p).unwrap();
    let mut s = Session::open_sqlite(&p, Some(&pw)).unwrap();
    let t = s.list_tables().unwrap();
    assert!(!t.is_empty());
    assert!(!s.run(&s.browse_sql(&t[0])).unwrap().cols.is_empty());
    s.run("CREATE TABLE dbm_saved_check(a)").unwrap();
    drop(s);
    let after = std::fs::read(&p).unwrap();
    crate::cipher::decrypt(&after, &pw).expect("still readable by the SQLCipher-4 reader");
}

#[test]
fn wrong_password_damaged_page_and_cut_off_file_give_clear_messages() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("big.db");
    {
        let mut s = Session::new_sqlite(&p, Some("pw-1")).unwrap();
        s.run("CREATE TABLE t(a, b)").unwrap();
        let mut sql = String::from("BEGIN;");
        for i in 0..3000 { sql += &format!("INSERT INTO t VALUES ({i}, 'some text to fill the pages {i}');"); }
        sql += "COMMIT;";
        s.run(&sql).unwrap();
    }
    assert!(page_count(&p) >= 5, "need several pages, got {}", page_count(&p));
    let good = std::fs::read(&p).unwrap();
    let e = Session::open_sqlite(&p, Some("not the password")).err().unwrap();
    assert!(e.contains("Wrong password"), "{e}");
    // one damaged page in the middle
    let mut bad = good.clone();
    bad[3 * 4096 + 100] ^= 0xff;
    std::fs::write(&p, &bad).unwrap();
    let e = Session::open_sqlite(&p, Some("pw-1")).err().unwrap();
    assert!(e.contains("damaged") && e.contains("page 4"), "{e}");
    // a file cut off at a page boundary
    std::fs::write(&p, &good[..good.len() - 4096]).unwrap();
    let e = Session::open_sqlite(&p, Some("pw-1")).err().unwrap();
    assert!(e.contains("incomplete or damaged"), "{e}");
    // not a multiple of the page size
    std::fs::write(&p, &good[..good.len() - 100]).unwrap();
    assert!(Session::open_sqlite(&p, Some("pw-1")).is_err());
    // the untouched file still opens
    std::fs::write(&p, &good).unwrap();
    assert!(Session::open_sqlite(&p, Some("pw-1")).is_ok());
}

#[test]
fn large_encrypted_files_ask_first_and_hopeless_ones_are_refused() {
    use crate::cipher::{check_size, memory_needed_mb};
    assert_eq!(memory_needed_mb(600 * 1_048_576), 1800);
    assert!(check_size(10 * 1_048_576, 500, false).is_ok());
    let e = check_size(700 * 1_048_576, 500, false);
    match crate::cipher::free_memory_mb() {
        Some(free) if free < 2100 => assert!(e.unwrap_err().contains("too large")),
        _ => assert_eq!(e.unwrap_err(), "LARGE:2100:700"),
    }
    // confirmed: no question (unless the memory is clearly not enough)
    if crate::cipher::free_memory_mb().map(|f| f >= 2100).unwrap_or(true) { assert!(check_size(700 * 1_048_576, 500, true).is_ok()); }
    // far more than any machine has: refused with the numbers
    if crate::cipher::free_memory_mb().is_some() {
        let e = check_size(1 << 50, 500, true).unwrap_err();
        assert!(e.contains("too large to open") && e.contains("MB"), "{e}");
    }
    // the threshold is a setting
    assert!(check_size(2 * 1_048_576, 1, false).unwrap_err().starts_with("LARGE:"));
}

#[test]
fn row_detail_layout_is_saved_per_table_by_column_name() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new_sqlite(&dir.path().join("d.db"), None).unwrap();
    s.run("CREATE TABLE t(id INTEGER PRIMARY KEY, a TEXT, b TEXT); INSERT INTO t(a, b) VALUES ('x', 'y')").unwrap();
    let mut app = App::new(Some("not-saved.png".into()));
    app.attach(s);
    app.open_table("t", false);
    app.detail_sync_layout();
    assert_eq!(app.detail_visible().len(), 3);
    app.detail_layout.toggle("a");
    app.detail_layout.move_down("id");
    app.detail_save();
    // another table, then back: the choice returns by column names
    let key = app.detail_layout_key.clone();
    app.detail_layout_key = "elsewhere".into();
    app.detail_layout = Default::default();
    app.detail_layout_key = String::new();
    app.detail_sync_layout();
    assert_eq!(app.detail_layout_key, key);
    assert_eq!(app.detail_layout.order, vec!["a", "id", "b"].into_iter().map(String::from).collect::<Vec<_>>());
    let vis: Vec<String> = app.detail_visible().iter().map(|c| app.result.cols[*c].clone()).collect();
    assert_eq!(vis, vec!["id", "b"]);
    // Copy row follows the pane; hidden fields only with the extra choice
    let row = app.result.rows[0].clone();
    assert_eq!(app.detail_row_fields(&row, false).0, vec!["id", "b"]);
    assert_eq!(app.detail_row_fields(&row, true).0, vec!["a", "id", "b"]);
}

#[test]
fn new_actions_go_through_the_production_guard() {
    use crate::guard::Action;
    let dir = tempfile::tempdir().unwrap();
    let s = Session::new_sqlite(&dir.path().join("p.db"), None).unwrap();
    let mut app = App::new(Some("not-saved.png".into()));
    app.screenshot = None;
    app.attach(s);
    wait_for_query(&mut app);
    let ai = app.active_conn.unwrap();
    let ran = std::rc::Rc::new(std::cell::Cell::new(0));
    let db = app.db_name_of(ai);
    let cases = [(Action::ApplySync, "orders"), (Action::RunScriptFile, "x.sql"), (Action::CopyDatabase, "x"), (Action::ImportReplace, "orders"), (Action::ImportUpsert, "orders")];
    // Development: runs at once
    for (a, o) in cases {
        let r = ran.clone();
        app.guarded(&app.guard_of(ai), &db, a, "x".into(), o, true, move |_| r.set(r.get() + 1));
    }
    assert_eq!(ran.get(), 5);
    assert!(app.sui.change.is_none());
    // Production, always read-only, locked: refused, nothing runs
    app.conns[ai].env = 2;
    app.conns[ai].ro = true;
    for (a, o) in cases {
        let r = ran.clone();
        app.guarded(&app.guard_of(ai), &db, a, "x".into(), o, true, move |_| r.set(r.get() + 100));
        assert!(app.sui.change.is_none() && app.status.starts_with("Blocked"), "{a:?}");
    }
    assert_eq!(ran.get(), 5);
    app.sui.show_unlock = false;
    // unlocked Production: the name must be typed, then it runs
    app.sui.unlocked.insert(ai);
    for (a, o) in cases {
        let r = ran.clone();
        app.guarded(&app.guard_of(ai), &db, a, "x".into(), o, true, move |_| r.set(r.get() + 1000));
        let ch = app.sui.change.take().expect("typed confirmation");
        assert!(ch.need_typed);
        let want = if matches!(a, Action::CopyDatabase | Action::RunScriptFile) { db.clone() } else { o.to_string() };
        assert_eq!(ch.object, want, "{a:?}");
        app.perform(ch.payload);
    }
    assert_eq!(ran.get(), 5005);
}

#[test]
fn ending_sessions_goes_through_the_production_guard() {
    let dir = tempfile::tempdir().unwrap();
    let s = Session::new_sqlite(&dir.path().join("a.db"), None).unwrap();
    let mut app = App::new(Some("not-saved.png".into()));
    app.screenshot = None;
    app.attach(s);
    wait_for_query(&mut app);
    let ai = app.active_conn.unwrap();
    app.act.eng = 4;
    app.act.own = "10".into();
    // the monitor's own session is never offered, and only numbers are accepted
    app.request_kill("10".into(), true);
    assert!(app.sui.change.is_none() && app.status.contains("own session"));
    app.request_kill("1; DROP TABLE x".into(), true);
    assert!(app.sui.change.is_none());
    // Development: a confirmation, no typing
    app.request_kill("42".into(), false);
    let ch = app.sui.change.take().expect("confirm");
    assert!(!ch.need_typed && ch.what.contains("42"));
    // Production, always read-only and locked: refused
    app.conns[ai].env = 2;
    app.conns[ai].ro = true;
    app.request_kill("42".into(), true);
    assert!(app.sui.change.is_none() && app.status.starts_with("Blocked"));
    app.sui.show_unlock = false;
    // unlocked Production: the session id must be typed
    app.sui.unlocked.insert(ai);
    app.request_kill("42".into(), true);
    let ch = app.sui.change.take().expect("typed");
    assert!(ch.need_typed && ch.object == "42");
    // SQL Server: the cancel text warns that the session ends
    app.act.eng = 1;
    app.request_kill("42".into(), false);
    assert!(app.sui.change.take().unwrap().what.contains("ends the whole session"));
}
