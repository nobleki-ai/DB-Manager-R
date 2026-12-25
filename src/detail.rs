//! Which fields the Row detail pane shows and in what order (pure logic, no window code).
use std::collections::HashSet;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// column names in pane order
    pub order: Vec<String>,
    pub hidden: Vec<String>,
    /// follow the grid's hidden columns (the order still comes from this layout)
    pub same_as_grid: bool,
}

fn same(a: &str, b: &str) -> bool { a.eq_ignore_ascii_case(b) }

impl Layout {
    /// Match the layout to the columns that exist now: removed ones are dropped, new ones go to the end, visible.
    pub fn reconcile(&mut self, cols: &[String]) {
        self.order.retain(|n| cols.iter().any(|c| same(c, n)));
        self.hidden.retain(|n| cols.iter().any(|c| same(c, n)));
        for c in cols {
            if !self.order.iter().any(|n| same(n, c)) { self.order.push(c.clone()); }
        }
    }

    pub fn is_hidden(&self, name: &str, grid_hidden: &HashSet<String>) -> bool {
        if self.same_as_grid { grid_hidden.iter().any(|g| same(g, name)) } else { self.hidden.iter().any(|h| same(h, name)) }
    }

    /// Indexes into `cols` of the fields to show, in pane order.
    pub fn visible(&self, cols: &[String], grid_hidden: &HashSet<String>) -> Vec<usize> {
        self.order.iter().filter(|n| !self.is_hidden(n, grid_hidden)).filter_map(|n| cols.iter().position(|c| same(c, n))).collect()
    }

    /// All fields in pane order (hidden ones included).
    pub fn all(&self, cols: &[String]) -> Vec<usize> {
        self.order.iter().filter_map(|n| cols.iter().position(|c| same(c, n))).collect()
    }

    pub fn hidden_count(&self, grid_hidden: &HashSet<String>) -> usize {
        self.order.iter().filter(|n| self.is_hidden(n, grid_hidden)).count()
    }

    pub fn toggle(&mut self, name: &str) {
        if let Some(i) = self.hidden.iter().position(|h| same(h, name)) { self.hidden.remove(i); } else { self.hidden.push(name.to_string()); }
    }

    pub fn show_all(&mut self) { self.hidden.clear(); self.same_as_grid = false; }

    pub fn hide_all_except(&mut self, keep: &[String]) {
        self.same_as_grid = false;
        self.hidden = self.order.iter().filter(|n| !keep.iter().any(|k| same(k, n))).cloned().collect();
    }

    pub fn reset_order(&mut self, cols: &[String]) { self.order = cols.to_vec(); }

    /// Move one place up (false at the top).
    pub fn move_up(&mut self, name: &str) -> bool {
        match self.order.iter().position(|n| same(n, name)) {
            Some(i) if i > 0 => { self.order.swap(i, i - 1); true }
            _ => false,
        }
    }

    pub fn move_down(&mut self, name: &str) -> bool {
        match self.order.iter().position(|n| same(n, name)) {
            Some(i) if i + 1 < self.order.len() => { self.order.swap(i, i + 1); true }
            _ => false,
        }
    }

    /// One line of text for the settings file (names separated by control characters).
    pub fn encode(&self) -> String {
        format!("{}\u{1e}{}\u{1e}{}", if self.same_as_grid { "1" } else { "0" }, self.order.join("\u{1f}"), self.hidden.join("\u{1f}"))
    }

    pub fn decode(s: &str) -> Layout {
        let mut p = s.split('\u{1e}');
        let same_as_grid = p.next() == Some("1");
        let list = |t: Option<&str>| t.unwrap_or("").split('\u{1f}').filter(|x| !x.is_empty()).map(|x| x.to_string()).collect::<Vec<_>>();
        Layout { order: list(p.next()), hidden: list(p.next()), same_as_grid }
    }
}

/// Key of the saved layout: per connection and table, or one shared layout for custom results (by column list).
pub fn layout_key(conn: &str, table: Option<&str>, cols: &[String]) -> String {
    match table { Some(t) => format!("{conn}|{t}"), None => format!("query|{}", cols.join(",")) }
}

/// Cells whose typing may be saved: only fields that are shown (`visible` = column indexes) and really changed.
pub fn changed_visible(src: &[String], buf: &[String], visible: &[usize], first: usize) -> Vec<(usize, String)> {
    visible.iter().copied().filter(|c| *c >= first && *c < src.len() && *c < buf.len()).filter_map(|c| {
        let orig = if src[c] == "NULL" { "" } else { src[c].as_str() };
        if buf[c] != orig { Some((c, buf[c].clone())) } else { None }
    }).collect()
}

/// Is there unsaved typing in a field that is hidden?
pub fn typing_in_hidden(src: &[String], buf: &[String], visible: &[usize], first: usize) -> bool {
    (first..src.len().min(buf.len())).any(|c| !visible.contains(&c) && buf[c] != (if src[c] == "NULL" { "" } else { src[c].as_str() }))
}

/// Header and values of one row for Copy row / Export row: the pane's visible fields in pane order,
/// or every field in pane order when `include_hidden`. `first` skips the SQLite row id column.
pub fn row_fields(cols: &[String], row: &[String], layout: &Layout, grid_hidden: &HashSet<String>, include_hidden: bool, first: usize) -> (Vec<String>, Vec<String>) {
    let idx: Vec<usize> = if include_hidden { layout.all(cols) } else { layout.visible(cols, grid_hidden) };
    let idx: Vec<usize> = idx.into_iter().filter(|c| *c >= first && *c < row.len()).collect();
    (idx.iter().map(|c| cols[*c].clone()).collect(), idx.iter().map(|c| if row[*c] == "NULL" { String::new() } else { row[*c].clone() }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cols(v: &[&str]) -> Vec<String> { v.iter().map(|s| s.to_string()).collect() }
    fn layout(v: &[&str]) -> Layout { let mut l = Layout::default(); l.reconcile(&cols(v)); l }
    fn names(l: &Layout, c: &[String], g: &HashSet<String>) -> Vec<String> { l.visible(c, g).into_iter().map(|i| c[i].clone()).collect() }

    #[test]
    fn moving_up_and_down_stops_at_the_ends() {
        let mut l = layout(&["a", "b", "c"]);
        assert!(!l.move_up("a"));
        assert!(!l.move_down("c"));
        assert!(l.move_down("a") && l.order == cols(&["b", "a", "c"]));
        assert!(l.move_up("c") && l.order == cols(&["b", "c", "a"]));
        assert!(!l.move_up("nope"));
    }

    #[test]
    fn hide_show_and_reset() {
        let c = cols(&["id", "name", "city"]);
        let g = HashSet::new();
        let mut l = layout(&["id", "name", "city"]);
        l.toggle("name");
        assert_eq!(names(&l, &c, &g), cols(&["id", "city"]));
        assert_eq!(l.hidden_count(&g), 1);
        l.toggle("NAME");
        assert_eq!(names(&l, &c, &g), c);
        l.hide_all_except(&cols(&["id"]));
        assert_eq!(names(&l, &c, &g), cols(&["id"]));
        l.show_all();
        l.move_down("id");
        assert_eq!(names(&l, &c, &g), cols(&["name", "id", "city"]));
        l.reset_order(&c);
        assert_eq!(names(&l, &c, &g), c);
    }

    #[test]
    fn saving_and_loading_use_column_names_and_follow_schema_changes() {
        let mut l = layout(&["id", "name", "city"]);
        l.move_down("id");
        l.toggle("city");
        let saved = l.encode();
        let mut back = Layout::decode(&saved);
        assert_eq!(back, l);
        // a column was added and one removed: new ones at the end and visible, removed ones dropped
        let now = cols(&["id", "city", "zip", "name"]);
        back.reconcile(&now);
        assert_eq!(back.order, cols(&["name", "id", "city", "zip"]));
        assert_eq!(names(&back, &now, &HashSet::new()), cols(&["name", "id", "zip"]));
        let gone = cols(&["name", "zip"]);
        back.reconcile(&gone);
        assert_eq!(back.order, cols(&["name", "zip"]));
        assert!(back.hidden.is_empty());
        // odd names survive
        let odd = cols(&["a b", "c,d", "e=f"]);
        let mut o = layout(&["a b", "c,d", "e=f"]);
        o.toggle("c,d");
        assert_eq!(Layout::decode(&o.encode()), o);
        let _ = odd;
    }

    #[test]
    fn same_as_grid_follows_the_grids_hidden_columns_but_keeps_the_order() {
        let c = cols(&["id", "name", "city"]);
        let mut l = layout(&["id", "name", "city"]);
        l.toggle("id"); // own hiding is ignored while "same as grid" is on
        l.same_as_grid = true;
        l.move_down("name");
        let grid: HashSet<String> = ["city".to_string()].into_iter().collect();
        assert_eq!(names(&l, &c, &grid), cols(&["id", "name"]));
        assert_eq!(l.order, cols(&["id", "city", "name"]));
        l.same_as_grid = false;
        assert_eq!(names(&l, &c, &grid), cols(&["city", "name"]));
    }

    #[test]
    fn save_changes_ignores_hidden_fields() {
        let src = cols(&["NULL", "1", "old", "x"]);
        let buf = cols(&["", "1", "typed", "typed too"]);
        // column 0 is a row id (first = 1); column 3 is hidden
        assert_eq!(changed_visible(&src, &buf, &[1, 2], 1), vec![(2, "typed".to_string())]);
        assert!(typing_in_hidden(&src, &buf, &[1, 2], 1));
        assert!(!typing_in_hidden(&src, &buf, &[1, 2, 3], 1));
        assert!(changed_visible(&src, &src, &[1, 2, 3], 1).is_empty());
    }

    #[test]
    fn copy_and_export_field_lists() {
        let c = cols(&["_rowid_", "id", "name", "city"]);
        let row = cols(&["7", "1", "Ada", "NULL"]);
        let mut l = layout(&["_rowid_", "id", "name", "city"]);
        l.move_down("id");
        l.toggle("name");
        let g = HashSet::new();
        let (h, v) = row_fields(&c, &row, &l, &g, false, 1);
        assert_eq!((h, v), (cols(&["id", "city"]), cols(&["1", ""])));
        let (h, v) = row_fields(&c, &row, &l, &g, true, 1);
        assert_eq!((h, v), (cols(&["name", "id", "city"]), cols(&["Ada", "1", ""])));
    }

    #[test]
    fn layout_keys() {
        assert_eq!(layout_key("c1", Some("t"), &[]), "c1|t");
        assert_eq!(layout_key("c1", None, &cols(&["a", "b"])), "query|a,b");
    }
}
