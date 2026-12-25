//! Splitting SQL text into statements: `;` outside strings, quoted names and comments; PostgreSQL `$$` bodies;
//! SQL Server `GO` lines; MySQL `DELIMITER` lines; BEGIN ... END bodies of procedures, functions and triggers.
//! Engines: 0 SQLite, 1 SQL Server, 2 Access, 3 MySQL / MariaDB, 4 PostgreSQL.

#[derive(Clone, Debug, PartialEq)]
pub struct Stmt {
    pub text: String,
    /// 1-based line of the first character of the statement
    pub line: usize,
    /// byte range of the statement in the original text (without its delimiter)
    pub start: usize,
    pub end: usize,
}

/// For every byte: true when it is SQL code (not inside a string, quoted name, comment or $$ body).
fn code_map(sql: &str, eng: u8) -> Vec<bool> {
    let b = sql.as_bytes();
    let n = b.len();
    let mut code = vec![true; n];
    let mut i = 0;
    let blank = |code: &mut Vec<bool>, a: usize, z: usize| { for k in a..z.min(code.len()) { code[k] = false; } };
    while i < n {
        let c = b[i];
        let next = if i + 1 < n { b[i + 1] } else { 0 };
        if c == b'-' && next == b'-' {
            let mut j = i;
            while j < n && b[j] != b'\n' { j += 1; }
            blank(&mut code, i, j);
            i = j;
        } else if c == b'#' && eng == 3 {
            let mut j = i;
            while j < n && b[j] != b'\n' { j += 1; }
            blank(&mut code, i, j);
            i = j;
        } else if c == b'/' && next == b'*' {
            let mut depth = 1;
            let mut j = i + 2;
            while j < n && depth > 0 {
                if b[j] == b'*' && j + 1 < n && b[j + 1] == b'/' { depth -= 1; j += 2; }
                else if eng == 4 && b[j] == b'/' && j + 1 < n && b[j + 1] == b'*' { depth += 1; j += 2; }
                else { j += 1; }
            }
            blank(&mut code, i, j);
            i = j;
        } else if c == b'\'' || c == b'"' || (c == b'`' && eng == 3) {
            let q = c;
            let backslash = eng == 3 || (eng == 4 && q == b'\'' && i > 0 && (b[i - 1] == b'E' || b[i - 1] == b'e'));
            let mut j = i + 1;
            while j < n {
                if backslash && b[j] == b'\\' { j += 2; continue; }
                if b[j] == q {
                    if j + 1 < n && b[j + 1] == q { j += 2; continue; }
                    break;
                }
                j += 1;
            }
            let z = (j + 1).min(n);
            blank(&mut code, i, z);
            i = z;
        } else if c == b'[' && (eng == 1 || eng == 2) {
            let mut j = i + 1;
            while j < n {
                if b[j] == b']' {
                    if j + 1 < n && b[j + 1] == b']' { j += 2; continue; }
                    break;
                }
                j += 1;
            }
            let z = (j + 1).min(n);
            blank(&mut code, i, z);
            i = z;
        } else if c == b'$' && eng == 4 && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')) {
            // $tag$ ... $tag$
            let mut j = i + 1;
            while j < n && (b[j].is_ascii_alphanumeric() || b[j] == b'_') { j += 1; }
            if j < n && b[j] == b'$' && !(j > i + 1 && b[i + 1].is_ascii_digit()) {
                let tag = &sql[i..=j];
                match sql[j + 1..].find(tag) {
                    Some(p) => { let z = j + 1 + p + tag.len(); blank(&mut code, i, z); i = z; }
                    None => { blank(&mut code, i, n); i = n; }
                }
            } else { i += 1; }
        } else {
            i += 1;
        }
    }
    code
}

/// The SQL with strings, quoted names and comments blanked out (same length, newlines kept).
pub fn mask(sql: &str, eng: u8) -> String {
    let code = code_map(sql, eng);
    let mut out = String::with_capacity(sql.len());
    for (i, ch) in sql.char_indices() {
        if code[i] || ch == '\n' { out.push(ch); } else { for _ in 0..ch.len_utf8() { out.push(' '); } }
    }
    out
}

fn is_word(c: u8) -> bool { c.is_ascii_alphanumeric() || c == b'_' || c == b'@' || c == b'#' || c == b'$' || c >= 0x80 }

fn line_of(sql: &str, pos: usize) -> usize { 1 + sql.as_bytes()[..pos.min(sql.len())].iter().filter(|b| **b == b'\n').count() }

pub fn split(sql: &str, eng: u8) -> Vec<Stmt> {
    let masked = mask(sql, eng);
    let m = masked.as_bytes();
    let n = m.len();
    let mut out: Vec<Stmt> = vec![];
    let mut delim: Vec<u8> = b";".to_vec();
    let mut start = 0usize;
    let mut depth: i32 = 0;
    let mut words: Vec<String> = vec![];
    let mut routine = false;
    let mut skip_case = false;
    let mut i = 0usize;
    let flush = |out: &mut Vec<Stmt>, a: usize, z: usize| {
        if z <= a { return; }
        let raw = &sql[a..z];
        if masked[a..z].trim().is_empty() { return; }
        let lead = raw.len() - raw.trim_start().len();
        let text = raw.trim().to_string();
        out.push(Stmt { text, line: line_of(sql, a + lead), start: a + lead, end: a + lead + raw.trim().len() });
    };
    while i < n {
        // line-start commands
        if i == 0 || m[i - 1] == b'\n' {
            let eol = masked[i..].find('\n').map(|p| i + p).unwrap_or(n);
            let line = masked[i..eol].trim();
            let up = line.to_uppercase();
            if up.starts_with("DELIMITER ") || up == "DELIMITER" {
                flush(&mut out, start, i);
                let d = line[9..].trim();
                delim = if d.is_empty() { b";".to_vec() } else { d.as_bytes().to_vec() };
                start = (eol + 1).min(n);
                words.clear(); routine = false; depth = 0;
                i = start;
                continue;
            }
            if eng == 1 && depth == 0 {
                let mut it = up.split_whitespace();
                if it.next() == Some("GO") && it.next().map(|c| c.chars().all(|x| x.is_ascii_digit())).unwrap_or(true) && up.split_whitespace().count() <= 2 {
                    flush(&mut out, start, i);
                    start = (eol + 1).min(n);
                    words.clear(); routine = false; depth = 0;
                    i = start;
                    continue;
                }
            }
        }
        let c = m[i];
        if is_word(c) && (i == 0 || !is_word(m[i - 1])) {
            let mut j = i;
            while j < n && is_word(m[j]) { j += 1; }
            let w = masked[i..j].to_uppercase();
            if skip_case && w == "CASE" { skip_case = false; }
            else {
                if words.len() < 14 { words.push(w.clone()); }
                if !routine && words.len() <= 14 && words.first().map(|f| f == "CREATE" || f == "ALTER").unwrap_or(false) && ["PROCEDURE", "FUNCTION", "TRIGGER", "EVENT", "PROC"].contains(&w.as_str()) { routine = true; }
                if routine {
                    match w.as_str() {
                        "BEGIN" | "CASE" => depth += 1,
                        "END" => {
                            // END IF / END LOOP / END WHILE / END REPEAT close constructs we do not count
                            let rest = masked[j..].trim_start();
                            let nxt: String = rest.chars().take_while(|ch| ch.is_alphanumeric() || *ch == '_').collect::<String>().to_uppercase();
                            if ["IF", "LOOP", "WHILE", "REPEAT"].contains(&nxt.as_str()) {}
                            else { depth -= 1; if nxt == "CASE" { skip_case = true; } }
                        }
                        _ => {}
                    }
                }
            }
            i = j;
            continue;
        }
        if depth <= 0 && m[i..].starts_with(&delim) {
            flush(&mut out, start, i);
            i += delim.len();
            start = i;
            words.clear(); routine = false; depth = 0; skip_case = false;
            continue;
        }
        i += 1;
    }
    flush(&mut out, start, n);
    out
}

/// Index of the statement the cursor (byte offset) is in or right after.
pub fn statement_at(stmts: &[Stmt], pos: usize) -> Option<usize> {
    if stmts.is_empty() { return None; }
    if let Some(i) = stmts.iter().position(|s| pos >= s.start && pos <= s.end + 1) { return Some(i); }
    // between statements: the next one when the cursor is before it, else the last before the cursor
    if let Some(i) = stmts.iter().position(|s| pos < s.start) { return Some(i); }
    Some(stmts.len() - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(sql: &str, eng: u8) -> Vec<String> { split(sql, eng).into_iter().map(|s| s.text).collect() }

    #[test]
    fn semicolons_inside_strings_names_and_comments_do_not_split() {
        let sql = "SELECT 'a;b'; SELECT \"x;y\" FROM t; -- c;d\nSELECT 1 /* e;f */; SELECT [q;r] FROM t";
        assert_eq!(texts(sql, 1), vec!["SELECT 'a;b'", "SELECT \"x;y\" FROM t", "-- c;d\nSELECT 1 /* e;f */", "SELECT [q;r] FROM t"]);
        assert_eq!(texts("SELECT 'it''s;ok'; SELECT 2", 0), vec!["SELECT 'it''s;ok'", "SELECT 2"]);
        assert_eq!(texts("SELECT `a;b`, 'c\\';d'; SELECT 3", 3), vec!["SELECT `a;b`, 'c\\';d'", "SELECT 3"]);
    }

    #[test]
    fn postgres_dollar_bodies() {
        let sql = "CREATE FUNCTION f() RETURNS int AS $$ BEGIN RETURN 1; END; $$ LANGUAGE plpgsql;\nSELECT $tag$a;b$tag$;\nSELECT 2";
        let t = texts(sql, 4);
        assert_eq!(t.len(), 3);
        assert!(t[0].ends_with("plpgsql") && t[0].contains("RETURN 1;"));
        assert_eq!(t[1], "SELECT $tag$a;b$tag$");
        // a dollar sign inside another word is not a tag
        assert_eq!(texts("SELECT a$b$c; SELECT 1", 4).len(), 2);
    }

    #[test]
    fn sql_server_go_lines() {
        let sql = "SELECT 1\nGO\nSELECT 2;\nSELECT 3\ngo 2\nSELECT 4";
        assert_eq!(texts(sql, 1), vec!["SELECT 1", "SELECT 2", "SELECT 3", "SELECT 4"]);
        // GO is only a separator for SQL Server and only alone on its line
        assert_eq!(texts("SELECT 1\nGO\nSELECT 2", 0).len(), 1);
        assert_eq!(texts("SELECT 'x\nGO\n'", 1).len(), 1);
        assert_eq!(texts("SELECT a GO FROM t", 1).len(), 1);
    }

    #[test]
    fn procedure_bodies_stay_whole() {
        let sql = "CREATE PROCEDURE p()\nBEGIN\n  DECLARE x INT;;\n  IF x = 1 THEN SELECT 1; END IF;\n  SET x = CASE WHEN x > 1 THEN 2 ELSE 3 END;\n  WHILE x < 5 DO SET x = x + 1; END WHILE;\nEND;\nSELECT 9;";
        let t = texts(sql, 3);
        assert_eq!(t.len(), 2, "{t:?}");
        assert!(t[0].starts_with("CREATE PROCEDURE") && t[0].ends_with("END"));
        assert_eq!(t[1], "SELECT 9");
        let trig = "CREATE TRIGGER tr AFTER INSERT ON t FOR EACH ROW BEGIN UPDATE a SET n = n + 1; UPDATE b SET m = 0; END;\nDELETE FROM t WHERE 1";
        assert_eq!(texts(trig, 0).len(), 2);
        let tsql = "CREATE PROCEDURE dbo.p AS\nBEGIN\n SET NOCOUNT ON; SELECT 1;\nEND\nGO\nEXEC dbo.p";
        assert_eq!(texts(tsql, 1).len(), 2);
        // a transaction BEGIN is not a body
        assert_eq!(texts("BEGIN; UPDATE t SET a = 1; COMMIT;", 0), vec!["BEGIN", "UPDATE t SET a = 1", "COMMIT"]);
    }

    #[test]
    fn mysql_delimiter_lines() {
        let sql = "DELIMITER //\nCREATE PROCEDURE p() BEGIN SELECT 1; SELECT 2; END//\nSELECT 3//\nDELIMITER ;\nSELECT 4;";
        let t = texts(sql, 3);
        assert_eq!(t.len(), 3, "{t:?}");
        assert!(t[0].contains("SELECT 1; SELECT 2;"));
        assert_eq!(t[1], "SELECT 3");
        assert_eq!(t[2], "SELECT 4");
    }

    #[test]
    fn empty_statements_and_line_numbers() {
        let sql = ";;\n  ; SELECT 1;\n\n-- only a comment\n;\nSELECT 2;\n";
        let s = split(sql, 0);
        assert_eq!(s.iter().map(|x| x.text.as_str()).collect::<Vec<_>>(), vec!["SELECT 1", "SELECT 2"]);
        assert_eq!(s.iter().map(|x| x.line).collect::<Vec<_>>(), vec![2, 6]);
        assert_eq!(&sql[s[1].start..s[1].end], "SELECT 2");
        assert!(split("   \n -- nothing\n", 0).is_empty());
    }

    #[test]
    fn statement_under_the_cursor() {
        let sql = "SELECT 1;\nSELECT 2;\nSELECT 3";
        let s = split(sql, 0);
        assert_eq!(statement_at(&s, 0), Some(0));
        assert_eq!(statement_at(&s, 12), Some(1));
        assert_eq!(statement_at(&s, 9), Some(0)); // just after the first semicolon
        assert_eq!(statement_at(&s, sql.len()), Some(2));
        assert_eq!(statement_at(&[], 3), None);
    }
}
