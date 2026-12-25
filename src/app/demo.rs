//! The demo database used for screenshots (and, with the test-hooks feature, scripted help screens).

use crate::*;

impl App {
    pub(crate) fn demo(&mut self) {
        let dir = match tempfile::Builder::new().prefix("db4-demo-").tempdir() {
            Ok(dir) => dir,
            Err(e) => { self.status = format!("Could not create demo: {e}"); return; }
        };
        let p = dir.path().join("db4_demo_sample.db");
        self.safety.demo_dir = Some(dir);
        if let Ok(mut s) = Session::new_sqlite(&p, Some("demo")) {
            if let Err(e) = s.run("CREATE TABLE customers(id INTEGER PRIMARY KEY, name TEXT, city TEXT, balance REAL); \
                INSERT INTO customers(name,city,balance) VALUES('Ada Lovelace','London',120.5),('Alan Turing','Wilmslow',99),('Grace Hopper','New York',310.25),('Linus Torvalds','Portland',-42.75),('Zero Sum','Nowhere',0);\
                CREATE TABLE orders(id INTEGER PRIMARY KEY, customer_id INTEGER, item TEXT);") {
                eprintln!("Demo setup failed: {e}"); self.status = format!("Demo setup failed: {e}");
            }
            drop(s);
            // reopen from the encrypted file to prove the round trip
            match Session::open_sqlite(&p, Some("demo")) {
                Ok(s2) => {
                    self.attach(s2);
                    self.open_table("customers", false);
                    self.new_tab();
                    self.sql = "SELECT name, city FROM customers ORDER BY name;".into();
                    self.run_sql();
                    self.switch_tab(0);
                    if let Some(Ok((c, _))) = self.session.as_mut().map(|s| s.schema("customers")) {
                        self.col_cache.insert("customers".into(), c);
                        self.expanded.insert("customers".into());
                    }
                    self.focus_row = Some(1);
                    #[cfg(feature = "test-hooks")]
                    {
                    match std::env::var("DB4_SHOW").as_deref() {
                        Ok("diagram") => self.open_diagram(),
                        Ok("connect") => { self.dialog = Dialog::SqlServer; self.server = "localhost,1433".into(); self.database = "Sales".into(); }
                        Ok("edit") => { self.edit_mode = true; self.show_detail = true; }
                        Ok("find") => {
                            self.edit_mode = true;
                            self.show_find = true;
                            self.find_text = "on".into();
                            self.repl_text = "ON".into();
                            self.sort = Some((3, true));
                        }
                        Ok("sqlhist") => {
                            self.show_hist = true;
                            self.history = vec!["SELECT name, city FROM customers ORDER BY name;".into(), "SELECT * FROM orders WHERE customer_id = 2;".into(), "SELECT city, COUNT(*) FROM customers GROUP BY city;".into()];
                            self.snippets = vec![("Top balances".into(), "SELECT * FROM customers ORDER BY balance DESC LIMIT 10;".into()), ("Orders per customer".into(), "SELECT customer_id, COUNT(*) FROM orders GROUP BY customer_id;".into())];
                        }
                        Ok("export") => { self.extra.exp_all = true; self.open_export(); }
                        Ok("exportrun") => {
                            self.extra.exp_all = true;
                            let (_tx, rx) = std::sync::mpsc::channel();
                            let job = jobs::Job { rx, cancel: Default::default(), progress: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1_234_567)), started: std::time::Instant::now() - std::time::Duration::from_secs(47) };
                            self.extra.export = Some(browse_ui::ExportRun { job, target: "customers.xlsx".into() });
                        }
                        Ok("script") => {
                            self.ss.ts.tx.autocommit = false;
                            self.sql = "UPDATE customers SET balance = balance + 10 WHERE id = 1;
SELECT name, balance FROM customers ORDER BY id;
SELECT COUNT(*) AS customers FROM customers;".into();
                            self.run_sql();
                        }
                        Ok("guard") => {
                            if let Some(c) = self.conns.get_mut(0) { c.env = 2; c.color = Some(0); }
                            self.sql = "DELETE FROM customers;
DROP TABLE orders;".into();
                            self.run_sql();
                        }
                        Ok("detail") => {
                            self.show_detail = true;
                            self.focus_row = Some(1);
                            self.detail_src.clear();
                            self.detail_sync_layout();
                            self.detail_layout.toggle("city");
                            self.detail_layout.move_down("name");
                            self.detail_fields_open = true;
                            self.detail_sel = Some("name".into());
                        }
                        Ok("cmpdata") => {
                            if let Some(s) = self.session.as_mut() { let _ = s.run("CREATE TABLE customers_copy AS SELECT * FROM customers; UPDATE customers_copy SET city = 'Paris' WHERE id = 2; DELETE FROM customers_copy WHERE id = 4; INSERT INTO customers_copy VALUES (9, 'Extra', 'Rome', 1)"); }
                            self.refresh_tables();
                            self.dcmp.open = true;
                            self.dcmp.src_table = "customers".into();
                            self.dcmp.tgt_table = "customers_copy".into();
                            self.dcmp.auto = true;
                        }
                        Ok("scriptout") => { self.open_script_out(None); self.sout.what = 2; }
                        Ok("chart") => { self.open_chart(); self.ch.spec.x = 3; self.ch.spec.ys = vec![4]; self.ch.spec.agg = crate::chart::Agg::Sum; }
                        Ok("activity") => {
                            self.act.open = true;
                            self.act.eng = 4;
                            self.act.own = "30".into();
                            let s = |id: &str, user: &str, by: Option<&str>, state: &str, secs: u64, wait: &str, sql: &str| crate::activity::Sess { id: id.into(), user: user.into(), host: "10.0.0.5".into(), program: "app".into(), db: "sales".into(), state: state.into(), secs, wait: wait.into(), blocked_by: by.map(|b| b.into()), sql: sql.into() };
                            self.act.sessions = vec![s("30", "monitor", None, "active", 0, "", "SELECT pid, usename FROM pg_stat_activity"), s("12", "batch", None, "idle in transaction", 412, "", "UPDATE orders SET status = 'x' WHERE id = 7"), s("14", "web", Some("12"), "active", 95, "Lock:transactionid", "UPDATE orders SET status = 'y' WHERE id = 7"), s("19", "report", Some("14"), "active", 40, "Lock:tuple", "UPDATE orders SET total = 0 WHERE id = 7"), s("21", "web", None, "idle", 3, "", "SELECT 1")];
                            self.act.selected = Some("12".into());
                        }
                        Ok("saved") => { self.sec_open = true; }
                        Ok("design") => self.open_design(),
                        Ok("polish") => {
                            self.pinned.insert("customers".into());
                            self.view_sig = self.result.cols.clone();
                            self.col_filters = vec![String::new(); self.result.cols.len()];
                            self.col_filters[3] = "o".into();
                            self.hidden_cols.insert("id".into());
                        }
                        Ok("bulk") => {
                            self.edit_mode = true;
                            self.selected.insert(0);
                            self.selected.insert(2);
                            self.duplicate_rows();
                            let dup = self.status.clone();
                            self.selected.insert(0);
                            self.selected.insert(1);
                            self.bulk_col = 3;
                            self.bulk_val = "Paris".into();
                            self.bulk_apply();
                            self.status = format!("{dup} | {}", self.status);
                            self.show_bulk = true;
                        }
                        Ok("pending") | Ok("pendingapply") => {
                            self.edit_mode = true;
                            self.pending_mode = true;
                            let _ = self.set_cell(0, 3, "Paris".into());
                            let _ = self.set_cell(1, 2, "Zed Turing".into());
                            if std::env::var("DB4_SHOW").as_deref() == Ok("pendingapply") {
                                self.apply_pending();
                                let n = self.result.rows[1][2].clone();
                                self.status = format!("{} (row 2 name now: {n}; undo entries: {})", self.status, self.undo.len());
                            } else {
                                self.show_pending = true;
                            }
                        }
                        Ok("format") => {
                            self.sql = sqlfmt::format_sql("select c.name,c.city,o.item from customers c left join orders o on o.customer_id=c.id where c.balance>-5 and c.city like 'L%' and c.id between 1 and 9 order by c.name desc; update customers set city='X',balance=balance+1 where id=2");
                            let a: Vec<char> = "SELECT c.na FROM customers c".chars().collect();
                            let r1 = self.ac_candidates(&a, 9, "na");
                            let b: Vec<char> = "SELECT * FROM cust".chars().collect();
                            let r2 = self.ac_candidates(&b, 14, "cust");
                            let c2: Vec<char> = "SELECT ci FROM customers".chars().collect();
                            let r3 = self.ac_candidates(&c2, 7, "ci");
                            self.status = format!("dot: {:?} | table: {:?} | field: {:?}", r1, r2, r3);
                        }
                        Ok("typing") => {
                            self.sql = "SELECT name, ci FROM customers c\nWHERE balance > 10 AND city LIKE 'L%'  -- big spenders\nORDER BY COUNT(*) DESC;".into();
                            let chars: Vec<char> = self.sql.chars().collect();
                            let mut cands = self.ac_candidates(&chars, 14, "ci");
                            cands.extend(self.ac_candidates(&chars, 14, "c"));
                            cands.dedup();
                            self.ac = Some((self.sql.clone(), 14, 16, cands));
                            self.ac_sel = 1;
                        }
                        Ok("plan") => {
                            if let Some(c) = self.conns.get_mut(0) { c.color = Some(0); }
                            self.sql = "SELECT c.name, o.item FROM customers c JOIN orders o ON o.customer_id = c.id WHERE c.city = 'London' ORDER BY c.name".into();
                            self.explain_plan();
                        }
                        Ok("toolbarcfg") => {
                            if let Some(c) = self.conns.get_mut(0) { c.color = Some(3); }
                            self.toolbar = vec![(4, true), (0, true), (1, true), (3, true), (5, false), (6, true), (7, true), (8, true), (9, true)];
                            self.show_toolbar_cfg = true;
                        }
                        Ok("sidepane") => {
                            for p in ["C:\\Users\\kinob\\OneDrive - MSFT\\Documents\\Craft Anything\\database4\\Master_DB.accdb", "C:\\Users\\kinob\\OneDrive - MSFT\\Documents\\Craft Anything\\database4\\Master_DB.mdb"] {
                                let cs = db::access_connection_string(p, "");
                                self.conns.push(Conn { group: 2, name: access_name(&cs), key: cs.clone(), src: Src::Odbc(cs, false, "Access".into()), env: 0, ro: false, color: if p.ends_with("accdb") { Some(5) } else { None } });
                            }
                            if let Some(s) = self.session.as_mut() {
                                let _ = s.run("CREATE TABLE \"a_very_long_table_name_that_should_wrap_nicely_in_the_side_pane\"(x)");
                            }
                            self.refresh_tables();
                        }
                        Ok("profile") => { self.prof_col = 3; self.show_profile = true; }
                        Ok("longnames") => {
                            if let Some(s) = self.session.as_mut() {
                                let _ = s.run("CREATE TABLE \"a_very_long_table_name_that_used_to_make_the_left_panel_grow_too_wide_for_everything_else\"(x)");
                            }
                            self.refresh_tables();
                        }
                        Ok("palette") => { self.palette_open = true; self.palette_q = "des".into(); }
                        Ok("files") => {
                            let f = std::env::temp_dir().join(format!("db4_people_{}.csv", std::process::id()));
                            let _ = std::fs::write(&f, "Name;Age;Score;City\nAda;36;91.5;London\nAlan;41;88;Wilmslow\n\"Grace, H\";85;99.25;New York\n");
                            match net::open_files(&[f]) {
                                Ok(s) => { self.attach(s); self.open_table(&self.tables.first().cloned().unwrap_or_default(), false); }
                                Err(e) => self.status = e,
                            }
                        }
                        Ok("netfail") => {
                            self.open_net_dialog(3);
                            self.server = "127.0.0.1:1".into();
                            let n = db::NetInfo { kind: 3, host: "127.0.0.1".into(), port: 1, db: String::new(), user: "root".into(), pw: String::new(), tls: false };
                            let a = Self::open_src(&Src::Net(n.clone()), None).err().unwrap_or("connected?".into());
                            let n4 = db::NetInfo { kind: 4, ..n };
                            let b = Self::open_src(&Src::Net(n4), None).err().unwrap_or("connected?".into());
                            self.status = format!("MySQL: {a} | PG: {b}");
                        }
                        Ok("help") => { self.show_help = true; self.help_topic = 3; }
                        Ok("encrypt") => { self.dialog = Dialog::SetPassword; }
                        Ok("undo") => {
                            self.edit_mode = true;
                            let a = self.set_cell(0, 2, "Zed".into()).is_ok();
                            let mid = self.result.rows[0][2].clone();
                            self.undo_edit();
                            let end = self.result.rows[0][2].clone();
                            self.status = format!("undo test: edit ok={a}, after edit={mid}, after undo={end}; {}", self.status);
                        }
                        Ok("copy") => {
                            self.cp_table = "customers".into();
                            self.cp_name = "customers_copy".into();
                            self.cp_path = std::env::temp_dir().join(format!("db4_copy_{}.db", std::process::id())).display().to_string();
                            self.show_copy = true;
                            self.cp_msg = self.run_copy();
                            let p = PathBuf::from(&self.cp_path);
                            if let Ok(mut t) = Session::open_sqlite(&p, None) {
                                let n = t.run("SELECT name, balance FROM customers_copy ORDER BY id").map(|r| format!("{:?}", r.rows)).unwrap_or_default();
                                self.cp_msg = format!("{} Target now has: {n}", self.cp_msg);
                            }
                        }
                        Ok("health") => {
                            self.show_health = true;
                            self.run_health("integrity");
                            let mut r = self.health_report.clone();
                            self.run_health("size");
                            r.extend(self.health_report.clone());
                            self.health_report = r;
                        }
                        Ok("compare") => {
                            self.cmp_path = p.display().to_string();
                            self.cmp_pw = "demo".into();
                            self.show_cmp = true;
                            self.run_compare();
                        }
                        _ => {}
                    }
                    }
                }
                Err(e) => self.status = format!("Round trip failed: {e}"),
            }
        }
    }

}
