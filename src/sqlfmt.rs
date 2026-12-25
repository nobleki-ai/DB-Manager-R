//! A small SQL formatter: capital keywords, one clause per line, indented lists.

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Word(String),
    Quoted(String),
    Comment(String), // line comment, ends the line
    Block(String),
    Punct(char),
    Op(String),
}

pub const KEYWORDS: &[&str] = &[
    "SELECT", "FROM", "WHERE", "INSERT", "INTO", "VALUES", "UPDATE", "SET", "DELETE", "CREATE", "DROP", "ALTER", "TABLE", "INDEX",
    "VIEW", "ORDER", "GROUP", "BY", "HAVING", "JOIN", "LEFT", "RIGHT", "INNER", "OUTER", "FULL", "CROSS", "NATURAL", "ON", "AND",
    "OR", "NOT", "NULL", "LIKE", "IN", "IS", "BETWEEN", "DISTINCT", "LIMIT", "OFFSET", "TOP", "AS", "ASC", "DESC", "UNION", "ALL",
    "EXISTS", "CASE", "WHEN", "THEN", "ELSE", "END", "PRIMARY", "KEY", "FOREIGN", "REFERENCES", "DEFAULT", "UNIQUE", "CHECK",
    "ADD", "COLUMN", "RENAME", "TO", "PRAGMA", "BEGIN", "COMMIT", "ROLLBACK", "TRANSACTION", "IF", "WITH", "EXCEPT", "INTERSECT",
    "TRUE", "FALSE", "COLLATE", "AUTOINCREMENT", "CONSTRAINT", "REPLACE", "TRUNCATE", "USING", "ILIKE", "ESCAPE",
];

/// Words after which a "(" gets a space (keywords, not function calls).
const SPACE_BEFORE_PAREN: &[&str] = &[
    "IN", "VALUES", "AS", "ON", "AND", "OR", "NOT", "WHERE", "FROM", "JOIN", "SET", "EXISTS", "SELECT", "UNION", "ALL", "BETWEEN",
    "HAVING", "BY", "WHEN", "THEN", "ELSE", "CASE", "TABLE", "INTO", "USING", "WITH", "ANY", "SOME", "IS",
];

fn tokenize(s: &str) -> Vec<Tok> {
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = vec![];
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch == '-' && c.get(i + 1) == Some(&'-') {
            let st = i;
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
            out.push(Tok::Comment(c[st..i].iter().collect::<String>().trim_end().to_string()));
        } else if ch == '/' && c.get(i + 1) == Some(&'*') {
            let st = i;
            i += 2;
            while i + 1 < c.len() && !(c[i] == '*' && c[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(c.len());
            out.push(Tok::Block(c[st..i].iter().collect()));
        } else if ch == '\'' || ch == '"' || ch == '`' {
            let st = i;
            i += 1;
            while i < c.len() {
                if c[i] == ch {
                    if c.get(i + 1) == Some(&ch) {
                        i += 2;
                        continue;
                    }
                    break;
                }
                i += 1;
            }
            i = (i + 1).min(c.len());
            out.push(Tok::Quoted(c[st..i].iter().collect()));
        } else if ch == '[' {
            let st = i;
            while i < c.len() && c[i] != ']' {
                i += 1;
            }
            i = (i + 1).min(c.len());
            out.push(Tok::Quoted(c[st..i].iter().collect()));
        } else if "(),.;".contains(ch) {
            out.push(Tok::Punct(ch));
            i += 1;
        } else if "=<>!+-/%|*&^~".contains(ch) {
            let st = i;
            i += 1;
            while i < c.len() && "=<>|".contains(c[i]) && ch != '*' && ch != '+' && ch != '-' && ch != '/' {
                i += 1;
            }
            out.push(Tok::Op(c[st..i].iter().collect()));
        } else {
            let st = i;
            while i < c.len() && !c[i].is_whitespace() && !"(),.;=<>!+-/%|*&^~'\"`[".contains(c[i]) {
                i += 1;
            }
            if i == st {
                i += 1;
            }
            out.push(Tok::Word(c[st..i].iter().collect()));
        }
    }
    out
}

fn upper(w: &str) -> String {
    w.to_uppercase()
}

#[allow(unused_assignments)]
pub fn format_sql(sql: &str) -> String {
    let toks = tokenize(sql);
    let mut out = String::new();
    let mut depth: i32 = 0;
    let mut clause = String::new();
    let mut between = false;
    // what the last emitted token was, for spacing: 0 start/line start, 1 word, 2 "(" or ".", 3 operator, 4 other (")", comma, string)
    let mut last = 0u8;
    let mut last_word = String::new();
    let mut unary = false;
    let mut i = 0;
    let word_at = |k: usize| -> Option<String> {
        match toks.get(k) {
            Some(Tok::Word(w)) => Some(upper(w)),
            _ => None,
        }
    };
    #[allow(clippy::reversed_empty_ranges)]
    macro_rules! newline {
        ($indent:expr) => {{
            while out.ends_with(' ') {
                out.pop();
            }
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            for _ in 0..$indent {
                out.push(' ');
            }
            last = 0;
            unary = false;
        }};
    }
    while i < toks.len() {
        let t = toks[i].clone();
        match t {
            Tok::Word(w) => {
                let u = upper(&w);
                // clause keywords at the top level start a new line
                let mut clause_kw: Option<(String, usize)> = None;
                if depth == 0 {
                    let next = word_at(i + 1);
                    clause_kw = match u.as_str() {
                        "SELECT" | "FROM" | "WHERE" | "HAVING" | "LIMIT" | "OFFSET" | "VALUES" | "UPDATE" | "SET" | "WITH" => Some((u.clone(), 1)),
                        "GROUP" | "ORDER" if next.as_deref() == Some("BY") => Some((format!("{u} BY"), 2)),
                        "INSERT" if next.as_deref() == Some("INTO") => Some(("INSERT INTO".into(), 2)),
                        "DELETE" if next.as_deref() == Some("FROM") => Some(("DELETE FROM".into(), 2)),
                        "UNION" | "EXCEPT" | "INTERSECT" => {
                            if next.as_deref() == Some("ALL") { Some((format!("{u} ALL"), 2)) } else { Some((u.clone(), 1)) }
                        }
                        "JOIN" => Some(("JOIN".into(), 1)),
                        "LEFT" | "RIGHT" | "INNER" | "FULL" | "CROSS" | "NATURAL" => {
                            let mut n = 1;
                            let mut name = u.clone();
                            if word_at(i + n).as_deref() == Some("OUTER") { name += " OUTER"; n += 1; }
                            if word_at(i + n).as_deref() == Some("JOIN") { name += " JOIN"; n += 1; Some((name, n)) } else { None }
                        }
                        _ => None,
                    };
                }
                if let Some((name, n)) = clause_kw {
                    newline!(0);
                    if name == "UNION" || name.starts_with("UNION ") || name.starts_with("EXCEPT") || name.starts_with("INTERSECT") {
                        // keep set operators on their own line
                    }
                    out.push_str(&name);
                    clause = name.clone();
                    i += n;
                    last = 1;
                    last_word = name.clone();
                    if name == "SELECT" {
                        // SELECT DISTINCT stays on the first line
                        while let Some(nw) = word_at(i) {
                            if nw == "DISTINCT" || nw == "ALL" {
                                out.push(' ');
                                out.push_str(&nw);
                                i += 1;
                            } else {
                                break;
                            }
                        }
                        newline!(4);
                    }
                    continue;
                }
                if depth == 0 && (u == "AND" || u == "OR") && matches!(clause.as_str(), "WHERE" | "HAVING") || (depth == 0 && (u == "AND" || u == "OR") && clause.ends_with("JOIN")) {
                    if u == "AND" && between {
                        between = false;
                    } else {
                        newline!(4);
                        out.push_str(&u);
                        last = 1;
                        last_word = u;
                        i += 1;
                        continue;
                    }
                }
                if u == "BETWEEN" {
                    between = true;
                }
                let text = if KEYWORDS.contains(&u.as_str()) { u.clone() } else { w.clone() };
                if last != 0 && !(last == 2 || unary) {
                    out.push(' ');
                }
                out.push_str(&text);
                last = 1;
                unary = false;
                last_word = u;
            }
            Tok::Quoted(q) => {
                if last != 0 && !(last == 2 || unary) {
                    out.push(' ');
                }
                out.push_str(&q);
                last = 4;
                unary = false;
            }
            Tok::Comment(cm) => {
                if last != 0 {
                    out.push(' ');
                }
                out.push_str(&cm);
                newline!(if depth == 0 && (clause == "SELECT" || clause == "SET") { 4 } else { 0 });
            }
            Tok::Block(b) => {
                if last != 0 {
                    out.push(' ');
                }
                out.push_str(&b);
                last = 4;
            }
            Tok::Punct(p) => match p {
                '(' => {
                    let tight = last == 1 && !SPACE_BEFORE_PAREN.contains(&last_word.as_str());
                    if last != 0 && !tight && last != 2 && !unary {
                        out.push(' ');
                    }
                    out.push('(');
                    depth += 1;
                    last = 2;
                    unary = false;
                }
                ')' => {
                    depth = (depth - 1).max(0);
                    out.push(')');
                    last = 4;
                    unary = false;
                }
                ',' => {
                    out.push(',');
                    if depth == 0 && (clause == "SELECT" || clause == "SET") {
                        newline!(4);
                    } else {
                        out.push(' ');
                        last = 0;
                    }
                    unary = false;
                }
                '.' => {
                    out.push('.');
                    last = 2;
                    unary = false;
                }
                _ => {
                    // ';'
                    out.push(';');
                    out.push_str("\n\n");
                    last = 0;
                    clause.clear();
                    depth = 0;
                    between = false;
                    unary = false;
                }
            },
            Tok::Op(o) => {
                // unary minus / plus after an operator, "(" , "," or a clause keyword
                let is_unary = (o == "-" || o == "+") && (last == 0 || last == 3 || last == 2 && out.ends_with('(') || (last == 1 && matches!(last_word.as_str(), "SELECT" | "WHERE" | "AND" | "OR" | "BY" | "SET" | "VALUES" | "THEN" | "ELSE" | "WHEN" | "ON" | "HAVING" | "IN" | "BETWEEN")));
                let star_tight = o == "*" && (last == 2 || matches!(toks.get(i + 1), Some(Tok::Punct(')'))));
                if last == 2 && o == "*" && out.ends_with('.') {
                    out.push('*');
                } else if is_unary {
                    if last != 0 && !out.ends_with('(') {
                        out.push(' ');
                    }
                    out.push_str(&o);
                    unary = true;
                    last = 3;
                    i += 1;
                    continue;
                } else if star_tight {
                    out.push('*');
                } else {
                    if last != 0 {
                        out.push(' ');
                    }
                    out.push_str(&o);
                }
                last = 3;
                unary = false;
            }
        }
        i += 1;
    }
    out.trim().to_string() + "\n"
}

#[cfg(test)]
mod tests {
    use super::format_sql;

    #[test]
    fn formats_a_query() {
        let s = format_sql("select a,b from t left join u on t.id=u.tid where x=1 and y='a b' order by a desc");
        assert_eq!(s, "SELECT\n    a,\n    b\nFROM t\nLEFT JOIN u ON t.id = u.tid\nWHERE x = 1\n    AND y = 'a b'\nORDER BY a DESC\n");
    }
}
