//! Loading one page of a table with the query builder (server-side filter, search, sort, keyset paging).
use crate::browse::{self, Mode, Spec};
use crate::db::{QueryResult, Session, MAX_ROWS, PAGE_ROWS};
use std::sync::atomic::AtomicBool;

#[derive(Clone)]
pub struct PageReq {
    pub table: String,
    pub base: Option<Spec>,
    pub filters: Vec<(String, String)>,
    pub search: String,
    pub sort: Vec<(String, bool)>,
    pub mode: Mode,
    pub page_no: usize,
    pub jumped: bool,
    /// SQLite counts inline (cheap); other engines count in the background
    pub inline_count: bool,
}

pub struct PageMeta {
    pub base: Spec,
    pub more_after: bool,
    pub more_before: bool,
    pub count: Option<Result<i64, String>>,
}

pub fn spec_of(req: &PageReq, base: &Spec) -> Spec {
    let mut s = base.clone();
    s.filters = req.filters.clone();
    s.search = req.search.clone();
    s.sort = req.sort.clone();
    s
}

pub fn load(s: &mut Session, req: &PageReq, cancel: &AtomicBool) -> Result<(QueryResult, PageMeta), String> {
    let base = match &req.base { Some(b) => b.clone(), None => browse::spec_for(s, &req.table)? };
    let spec = spec_of(req, &base);
    let mut mode = req.mode.clone();
    if matches!(mode, Mode::After(_) | Mode::Before(_)) && !spec.keyset_possible() { mode = Mode::Offset(0); }
    let offset = if let Mode::Offset(n) = &mode { *n } else { 0 };
    if spec.eng == 2 && offset + PAGE_ROWS + 1 > MAX_ROWS {
        return Err("Access browsing is limited to 200,000 rows by position. Use a filter or sort, or export all rows.".into());
    }
    let built = spec.page(&mode, PAGE_ROWS + 1)?;
    let mut r = s.fetch_cancellable(&built.sql, &built.params, PAGE_ROWS + 1 + if spec.eng == 2 { offset } else { 0 }, cancel)?;
    if spec.eng == 2 { r.rows = r.rows.into_iter().skip(offset).collect(); }
    let more = r.rows.len() > PAGE_ROWS;
    r.rows.truncate(PAGE_ROWS);
    if built.reversed { r.rows.reverse(); }
    r.kinds = browse::kinds_of(&spec, &r.cols);
    let (more_after, more_before) = match &mode {
        Mode::First => (more, false),
        Mode::After(_) => (more, true),
        Mode::Before(_) => (true, more),
        Mode::Offset(n) => (more, *n > 0),
    };
    r.message = format!("{} rows on this page.", r.rows.len());
    let count = if req.inline_count {
        let c = spec.count();
        Some(s.fetch_cancellable(&c.sql, &c.params, 1, cancel).and_then(|x| x.rows.first().and_then(|r| r.first()).and_then(|v| v.parse::<i64>().ok()).ok_or_else(|| "no count".to_string())))
    } else { None };
    Ok((r, PageMeta { base, more_after, more_before, count }))
}

impl PageReq {
    /// Identifies the filtered view (a new count is needed when it changes).
    pub fn view_sig(&self) -> String {
        format!("{}|{:?}|{}", self.table, self.filters, self.search)
    }
}

/// Per-tab browsing state: the applied filters / sort, where the page starts and ends, and the row count.
#[derive(Default, Clone)]
pub struct BView {
    pub table: String,
    pub filters: Vec<(String, String)>,
    pub search: String,
    pub sort: Vec<(String, bool)>,
    pub base: Option<Spec>,
    pub first_key: Option<Vec<Option<String>>>,
    pub last_key: Option<Vec<Option<String>>>,
    pub page_no: usize,
    pub jumped: bool,
    pub has_before: bool,
    pub count: Option<i64>,
    pub count_exact: bool,
    pub count_sig: String,
    pub counting: bool,
    pub jump_text: String,
}
