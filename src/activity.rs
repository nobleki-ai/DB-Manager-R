//! Activity monitor logic: the session queries per engine, the blocking tree, and the kill statements.
//! Engines: 1 SQL Server, 3 MySQL / MariaDB, 4 PostgreSQL.
use crate::db::Session;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sess {
    pub id: String,
    pub user: String,
    pub host: String,
    pub program: String,
    pub db: String,
    pub state: String,
    pub secs: u64,
    pub wait: String,
    /// the session this one waits for
    pub blocked_by: Option<String>,
    pub sql: String,
}

/// The column order every query returns.
pub const COLS: [&str; 10] = ["id", "user", "host", "program", "db", "state", "secs", "wait", "blocked_by", "sql"];

pub fn sessions_sql(eng: u8) -> Option<&'static str> {
    Some(match eng {
        1 => "SELECT s.session_id, s.login_name, s.host_name, s.program_name, DB_NAME(r.database_id), COALESCE(r.status, s.status), \
              COALESCE(r.total_elapsed_time, DATEDIFF(MILLISECOND, s.last_request_start_time, GETDATE())) / 1000, r.wait_type, r.blocking_session_id, \
              SUBSTRING(t.text, 1, 4000) \
              FROM sys.dm_exec_sessions s LEFT JOIN sys.dm_exec_requests r ON r.session_id = s.session_id \
              OUTER APPLY sys.dm_exec_sql_text(r.sql_handle) t WHERE s.is_user_process = 1 ORDER BY s.session_id",
        4 => "SELECT pid, usename, COALESCE(client_addr::text, ''), application_name, datname, state, \
              EXTRACT(EPOCH FROM (now() - COALESCE(query_start, backend_start)))::bigint, \
              COALESCE(wait_event_type || ':' || wait_event, ''), COALESCE(array_to_string(pg_blocking_pids(pid), ','), ''), query \
              FROM pg_stat_activity WHERE backend_type = 'client backend' ORDER BY pid",
        3 => "SELECT ID, USER, HOST, '', DB, COMMAND, TIME, STATE, '', INFO FROM information_schema.PROCESSLIST ORDER BY ID",
        _ => return None,
    })
}

/// MySQL / MariaDB: who waits for whom (needs the sys schema; optional).
pub const MYSQL_BLOCKING_SQL: &str = "SELECT waiting_pid, blocking_pid FROM sys.innodb_lock_waits";

/// The statement that returns this connection's own session id.
pub fn own_id_sql(eng: u8) -> &'static str {
    match eng { 1 => "SELECT @@SPID", 4 => "SELECT pg_backend_pid()", _ => "SELECT CONNECTION_ID()" }
}

fn zero_or_empty(v: &str) -> Option<String> {
    let first = v.split(',').next().unwrap_or("").trim();
    if first.is_empty() || first == "0" || first == "NULL" { None } else { Some(first.to_string()) }
}

fn clean(v: &str) -> String { if v == "NULL" { String::new() } else { v.to_string() } }

/// Turn the rows of `sessions_sql` into sessions (and fill `blocked_by` from `blocking` pairs when given).
pub fn parse_rows(rows: &[Vec<String>], blocking: &[(String, String)]) -> Vec<Sess> {
    rows.iter().filter(|r| r.len() >= 10).map(|r| {
        let id = r[0].trim().to_string();
        let mut blocked_by = zero_or_empty(&r[8]);
        if blocked_by.is_none() { blocked_by = blocking.iter().find(|(w, _)| *w == id).map(|(_, b)| b.clone()); }
        Sess {
            id, user: clean(&r[1]), host: clean(&r[2]), program: clean(&r[3]), db: clean(&r[4]), state: clean(&r[5]),
            secs: r[6].trim().parse::<f64>().map(|f| f.max(0.0) as u64).unwrap_or(0), wait: clean(&r[7]), blocked_by, sql: clean(&r[9]),
        }
    }).collect()
}

/// (indent, index) in display order: head blockers first with the sessions they block beneath them;
/// the other sessions follow. `head` marks sessions that block others but wait for nobody.
pub fn blocking_tree(s: &[Sess]) -> Vec<(usize, usize, bool)> {
    let idx = |id: &str| s.iter().position(|x| x.id == id);
    let blocks_someone = |i: usize| s.iter().any(|x| x.blocked_by.as_deref() == Some(s[i].id.as_str()));
    let mut out: Vec<(usize, usize, bool)> = vec![];
    let mut seen = vec![false; s.len()];
    fn walk(s: &[Sess], i: usize, depth: usize, out: &mut Vec<(usize, usize, bool)>, seen: &mut Vec<bool>, head: bool) {
        if seen[i] { return; }
        seen[i] = true;
        out.push((depth, i, head));
        for j in 0..s.len() {
            if s[j].blocked_by.as_deref() == Some(s[i].id.as_str()) { walk(s, j, depth + 1, out, seen, false); }
        }
    }
    for i in 0..s.len() {
        let waits_for_known = s[i].blocked_by.as_deref().and_then(idx).is_some();
        if !waits_for_known && blocks_someone(i) { walk(s, i, 0, &mut out, &mut seen, true); }
    }
    for i in 0..s.len() {
        if !seen[i] && s[i].blocked_by.as_deref().and_then(idx).is_none() { walk(s, i, 0, &mut out, &mut seen, false); }
    }
    // a cycle (deadlock waiting) or anything left over
    for i in 0..s.len() { if !seen[i] { walk(s, i, 0, &mut out, &mut seen, false); } }
    out
}

/// A session id is only digits: nothing else may reach a KILL statement.
pub fn valid_id(id: &str) -> bool { !id.is_empty() && id.len() <= 12 && id.bytes().all(|b| b.is_ascii_digit()) }

/// Stop the running query. SQL Server has no such statement: KILL ends the whole session.
pub fn cancel_sql(eng: u8, id: &str) -> Result<String, String> {
    if !valid_id(id) { return Err("Not a session id.".into()); }
    Ok(match eng { 4 => format!("SELECT pg_cancel_backend({id})"), 3 => format!("KILL QUERY {id}"), _ => format!("KILL {id}") })
}

pub fn end_sql(eng: u8, id: &str) -> Result<String, String> {
    if !valid_id(id) { return Err("Not a session id.".into()); }
    Ok(match eng { 4 => format!("SELECT pg_terminate_backend({id})"), _ => format!("KILL {id}") })
}

/// Cancel on SQL Server ends the session: say so.
pub fn cancel_warning(eng: u8) -> Option<&'static str> {
    if eng == 1 { Some("SQL Server cannot cancel only the query: this ends the whole session and rolls back its open transaction.") } else { None }
}

pub fn permission_hint(eng: u8) -> &'static str {
    match eng {
        1 => "Only your own session is visible. The VIEW SERVER STATE permission shows all sessions.",
        4 => "Other users' queries are hidden. Membership of the pg_read_all_stats role shows them.",
        _ => "Only your own session is visible. The PROCESS privilege shows all sessions.",
    }
}

/// Everything the monitor shows, read on `s` (its own connection). Also returns the monitor's own session id.
pub fn read(s: &mut Session) -> Result<(Vec<Sess>, String, Option<&'static str>), String> {
    let eng = s.engine();
    let sql = sessions_sql(eng).ok_or("The activity monitor works with SQL Server, PostgreSQL and MySQL / MariaDB.")?;
    let own = s.run(own_id_sql(eng)).ok().and_then(|r| r.rows.first().and_then(|x| x.first()).cloned()).unwrap_or_default().trim().to_string();
    let rows = s.run(sql)?.rows;
    let blocking: Vec<(String, String)> = if eng == 3 {
        s.run(MYSQL_BLOCKING_SQL).map(|r| r.rows.into_iter().filter(|x| x.len() >= 2).map(|x| (x[0].clone(), x[1].clone())).collect()).unwrap_or_default()
    } else { vec![] };
    let sess = parse_rows(&rows, &blocking);
    let limited = sess.iter().filter(|x| x.id != own).count() == 0 || (eng == 4 && sess.iter().any(|x| x.sql.contains("insufficient privilege")));
    Ok((sess, own, if limited { Some(permission_hint(eng)) } else { None }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(id: &str, by: Option<&str>) -> Sess { Sess { id: id.into(), blocked_by: by.map(|b| b.to_string()), ..Default::default() } }

    #[test]
    fn the_queries_exist_and_have_ten_columns() {
        for eng in [1u8, 3, 4] {
            let q = sessions_sql(eng).unwrap();
            assert!(q.to_uppercase().starts_with("SELECT"));
        }
        let ss = sessions_sql(1).unwrap();
        assert!(ss.contains("sys.dm_exec_sessions") && ss.contains("sys.dm_exec_requests") && ss.contains("dm_exec_sql_text") && ss.contains("blocking_session_id"));
        let pg = sessions_sql(4).unwrap();
        assert!(pg.contains("pg_stat_activity") && pg.contains("pg_blocking_pids"));
        let my = sessions_sql(3).unwrap();
        assert!(my.contains("PROCESSLIST"));
        assert!(MYSQL_BLOCKING_SQL.contains("innodb_lock_waits"));
        assert_eq!(sessions_sql(0), None);
        assert_eq!(COLS.len(), 10);
        assert_eq!(own_id_sql(1), "SELECT @@SPID");
    }

    #[test]
    fn rows_become_sessions() {
        let rows = vec![
            vec!["51".into(), "sa".into(), "PC1".into(), "App".into(), "Sales".into(), "suspended".into(), "12".into(), "LCK_M_U".into(), "52".into(), "UPDATE t SET a = 1".into()],
            vec!["52".into(), "bob".into(), "NULL".into(), "".into(), "NULL".into(), "sleeping".into(), "300".into(), "NULL".into(), "0".into(), "NULL".into()],
        ];
        let v = parse_rows(&rows, &[]);
        assert_eq!(v[0].blocked_by.as_deref(), Some("52"));
        assert_eq!(v[0].secs, 12);
        assert_eq!(v[1].blocked_by, None);
        assert_eq!(v[1].host, "");
        // PostgreSQL lists several blockers: the first is shown
        let pg = vec![vec!["10".into(), "u".into(), "".into(), "".into(), "db".into(), "active".into(), "1.9".into(), "Lock:transactionid".into(), "7,8".into(), "select 1".into()]];
        assert_eq!(parse_rows(&pg, &[])[0].blocked_by.as_deref(), Some("7"));
        assert_eq!(parse_rows(&pg, &[])[0].secs, 1);
        // MySQL: the blocking pairs come from a second query
        let my = vec![vec!["5".into(), "u".into(), "h".into(), "".into(), "db".into(), "Query".into(), "3".into(), "updating".into(), "".into(), "UPDATE x".into()]];
        assert_eq!(parse_rows(&my, &[("5".into(), "4".into())])[0].blocked_by.as_deref(), Some("4"));
        // short rows are ignored
        assert!(parse_rows(&[vec!["1".into()]], &[]).is_empty());
    }

    #[test]
    fn the_blocking_chain_is_a_tree_with_the_head_first() {
        // 3 waits for 2, 2 waits for 1, 4 waits for 1, 9 is idle
        let v = vec![s("9", None), s("3", Some("2")), s("2", Some("1")), s("1", None), s("4", Some("1"))];
        let t = blocking_tree(&v);
        let shape: Vec<(usize, &str, bool)> = t.iter().map(|(d, i, h)| (*d, v[*i].id.as_str(), *h)).collect();
        assert_eq!(shape, vec![(0, "1", true), (1, "2", false), (2, "3", false), (1, "4", false), (0, "9", false)]);
        // a session waiting for one that is not listed still appears, once
        let v = vec![s("5", Some("99"))];
        assert_eq!(blocking_tree(&v), vec![(0, 0, false)]);
        // a loop (deadlock) neither hangs nor repeats
        let v = vec![s("1", Some("2")), s("2", Some("1"))];
        assert_eq!(blocking_tree(&v).len(), 2);
    }

    #[test]
    fn kill_statements_per_engine_and_only_numbers() {
        assert_eq!(cancel_sql(4, "123").unwrap(), "SELECT pg_cancel_backend(123)");
        assert_eq!(cancel_sql(3, "123").unwrap(), "KILL QUERY 123");
        assert_eq!(cancel_sql(1, "55").unwrap(), "KILL 55");
        assert_eq!(end_sql(4, "123").unwrap(), "SELECT pg_terminate_backend(123)");
        assert_eq!(end_sql(3, "123").unwrap(), "KILL 123");
        assert_eq!(end_sql(1, "55").unwrap(), "KILL 55");
        for bad in ["", "1; DROP TABLE x", "-1", "1 2", "abc", "1234567890123"] {
            assert!(cancel_sql(1, bad).is_err() && end_sql(4, bad).is_err(), "{bad}");
        }
        assert!(cancel_warning(1).unwrap().contains("ends the whole session"));
        assert!(cancel_warning(4).is_none() && cancel_warning(3).is_none());
        assert!(permission_hint(1).contains("VIEW SERVER STATE") && permission_hint(4).contains("pg_read_all_stats") && permission_hint(3).contains("PROCESS"));
    }
}
