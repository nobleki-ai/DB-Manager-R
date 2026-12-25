//! Streaming export of a whole result (CSV, JSON, Excel): rows go from the database to a temporary file
//! next to the target in batches, and the file is renamed into place only when everything was written.
use crate::browse::CK;
use crate::db::Session;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fmt {
    Csv,
    Json,
    Xlsx,
}

#[derive(Clone, Debug)]
pub struct Opts {
    pub fmt: Fmt,
    /// UTF-8 byte-order mark for CSV, so Excel opens it with the right encoding
    pub bom: bool,
    pub sep: char,
    /// workbook sheet title (table or query name)
    pub name: String,
}

impl Opts {
    pub fn for_path(path: &Path, name: &str, bom: bool, sep: char) -> Opts {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let fmt = match ext.as_str() { "csv" | "txt" => Fmt::Csv, "json" => Fmt::Json, _ => Fmt::Xlsx };
        Opts { fmt, bom, sep, name: name.to_string() }
    }
}

/// Excel allows 1,048,576 rows per sheet: one header row plus this many data rows.
pub const XLSX_DATA_ROWS: u64 = 1_048_575;

fn csv_field(s: &str, sep: char) -> String {
    if s.contains(sep) || s.contains('"') || s.contains('\n') || s.contains('\r') { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

fn number_like(v: &str) -> bool {
    !v.is_empty() && v.len() < 16 && !(v.len() > 1 && v.starts_with('0') && !v.starts_with("0.")) && !v.starts_with('+') && !v.ends_with('.') && !v.starts_with('.') && v.parse::<f64>().map(|f| f.is_finite()).unwrap_or(false)
}

trait Sink {
    fn header(&mut self, cols: &[String], kinds: &[CK]) -> Result<(), String>;
    fn row(&mut self, row: &[String]) -> Result<(), String>;
    fn finish(self: Box<Self>, tmp: &Path) -> Result<(), String>;
}

struct CsvSink {
    out: std::io::BufWriter<std::fs::File>,
    sep: char,
}
impl Sink for CsvSink {
    fn header(&mut self, cols: &[String], _: &[CK]) -> Result<(), String> {
        let l = cols.iter().map(|c| csv_field(c, self.sep)).collect::<Vec<_>>().join(&self.sep.to_string());
        write!(self.out, "{l}\r\n").map_err(|e| e.to_string())
    }
    fn row(&mut self, row: &[String]) -> Result<(), String> {
        let l = row.iter().map(|c| csv_field(if c == "NULL" { "" } else { c }, self.sep)).collect::<Vec<_>>().join(&self.sep.to_string());
        write!(self.out, "{l}\r\n").map_err(|e| e.to_string())
    }
    fn finish(mut self: Box<Self>, _: &Path) -> Result<(), String> {
        self.out.flush().map_err(|e| e.to_string())
    }
}

struct JsonSink {
    out: std::io::BufWriter<std::fs::File>,
    cols: Vec<String>,
    kinds: Vec<CK>,
    n: u64,
}
impl Sink for JsonSink {
    fn header(&mut self, cols: &[String], kinds: &[CK]) -> Result<(), String> {
        self.cols = cols.to_vec();
        self.kinds = kinds.to_vec();
        self.out.write_all(b"[").map_err(|e| e.to_string())
    }
    fn row(&mut self, row: &[String]) -> Result<(), String> {
        let mut s = String::from(if self.n == 0 { "\n  {" } else { ",\n  {" });
        for (i, c) in self.cols.iter().enumerate() {
            if i > 0 { s += ", "; }
            let v = row.get(i).map(|x| x.as_str()).unwrap_or("");
            let val = if v == "NULL" {
                "null".to_string()
            } else if matches!(self.kinds.get(i), Some(CK::Num) | Some(CK::Other)) && number_like(v) {
                v.to_string()
            } else {
                crate::json_str(v)
            };
            s += &format!("{}: {}", crate::json_str(c), val);
        }
        s += "}";
        self.n += 1;
        self.out.write_all(s.as_bytes()).map_err(|e| e.to_string())
    }
    fn finish(mut self: Box<Self>, _: &Path) -> Result<(), String> {
        self.out.write_all(b"\n]\n").map_err(|e| e.to_string())?;
        self.out.flush().map_err(|e| e.to_string())
    }
}

struct XlsxSink {
    wb: rust_xlsxwriter::Workbook,
    cols: Vec<String>,
    kinds: Vec<CK>,
    sheet: usize,
    row_in_sheet: u64,
    base: String,
    bold: rust_xlsxwriter::Format,
    date: rust_xlsxwriter::Format,
}
impl XlsxSink {
    fn new_sheet(&mut self) -> Result<(), String> {
        let name = if self.sheet == 0 { format!("{}", self.base) } else { format!("{} ({})", self.base, self.sheet + 1) };
        let ws = self.wb.add_worksheet_with_constant_memory().map_err(|e| e.to_string())?;
        ws.set_name(&name).map_err(|e| e.to_string())?;
        for (c, h) in self.cols.iter().enumerate() {
            ws.write_string_with_format(0, c as u16, h, &self.bold).map_err(|e| e.to_string())?;
        }
        self.sheet += 1;
        self.row_in_sheet = 0;
        Ok(())
    }
}
impl Sink for XlsxSink {
    fn header(&mut self, cols: &[String], kinds: &[CK]) -> Result<(), String> {
        self.cols = cols.to_vec();
        self.kinds = kinds.to_vec();
        self.new_sheet()
    }
    fn row(&mut self, row: &[String]) -> Result<(), String> {
        if self.row_in_sheet >= XLSX_DATA_ROWS { self.new_sheet()?; }
        self.row_in_sheet += 1;
        let r = self.row_in_sheet as u32;
        let idx = self.sheet - 1;
        let ws = self.wb.worksheet_from_index(idx).map_err(|e| e.to_string())?;
        for (c, v) in row.iter().enumerate() {
            let c = c as u16;
            if v == "NULL" || v.is_empty() { continue; }
            let k = self.kinds.get(c as usize).copied().unwrap_or(CK::Other);
            let done = match k {
                CK::Num | CK::Other if number_like(v) => { ws.write_number(r, c, v.parse::<f64>().unwrap()).map_err(|e| e.to_string())?; true }
                CK::Date => match rust_xlsxwriter::ExcelDateTime::parse_from_str(v) {
                    Ok(d) => { ws.write_datetime_with_format(r, c, &d, &self.date).map_err(|e| e.to_string())?; true }
                    Err(_) => false,
                },
                _ => false,
            };
            if !done { ws.write_string(r, c, v).map_err(|e| e.to_string())?; }
        }
        Ok(())
    }
    fn finish(mut self: Box<Self>, tmp: &Path) -> Result<(), String> {
        self.wb.save(tmp).map_err(|e| e.to_string())
    }
}

/// Run `sql` and write every row to `target`. `kind_of` tells the kind of each column by name
/// (so numbers and dates keep their type). Returns the number of rows written.
pub fn run(s: &mut Session, sql: &str, params: &[String], kind_of: &dyn Fn(&str) -> CK, target: &Path, o: &Opts, cancel: &AtomicBool, progress: &AtomicU64) -> Result<u64, String> {
    let parent = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let tmp = tempfile::Builder::new().prefix(".dbmanager-export-").suffix(".tmp").tempfile_in(parent).map_err(|e| format!("Cannot create a temporary file next to the target: {e}"))?;
    let tmp_path = tmp.path().to_path_buf();
    let file = tmp.reopen().map_err(|e| e.to_string())?;
    let mut sink: Option<Box<dyn Sink>> = Some(match o.fmt {
        Fmt::Csv => {
            let mut out = std::io::BufWriter::new(file);
            if o.bom { out.write_all(&[0xEF, 0xBB, 0xBF]).map_err(|e| e.to_string())?; }
            Box::new(CsvSink { out, sep: o.sep })
        }
        Fmt::Json => Box::new(JsonSink { out: std::io::BufWriter::new(file), cols: vec![], kinds: vec![], n: 0 }),
        Fmt::Xlsx => {
            drop(file);
            let base: String = o.name.chars().filter(|c| !"[]:*?/\\".contains(*c)).take(20).collect();
            Box::new(XlsxSink {
                wb: rust_xlsxwriter::Workbook::new(), cols: vec![], kinds: vec![], sheet: 0, row_in_sheet: 0,
                base: if base.is_empty() { "Sheet1".into() } else { base },
                bold: rust_xlsxwriter::Format::new().set_bold(),
                date: rust_xlsxwriter::Format::new().set_num_format("yyyy-mm-dd hh:mm:ss"),
            })
        }
    });
    let state = std::cell::RefCell::new((sink.take(), None::<String>, 0u64));
    progress.store(0, Ordering::Relaxed);
    let res = s.stream(sql, params, cancel, &mut |h| {
        let kinds: Vec<CK> = h.iter().map(|c| kind_of(c)).collect();
        let mut st = state.borrow_mut();
        if let Some(k) = st.0.as_mut() {
            if let Err(e) = k.header(h, &kinds) { st.1 = Some(e); }
        }
    }, &mut |r| {
        let mut st = state.borrow_mut();
        if st.1.is_some() { return false; }
        if cancel.load(Ordering::Relaxed) { st.1 = Some(crate::fetch::CANCELLED.into()); return false; }
        let res = st.0.as_mut().map(|k| k.row(r)).unwrap_or(Ok(()));
        if let Err(e) = res { st.1 = Some(e); return false; }
        st.2 += 1;
        if st.2 % 500 == 0 { progress.store(st.2, Ordering::Relaxed); }
        true
    });
    let (sink_back, err, n) = state.into_inner();
    sink = sink_back;
    progress.store(n, Ordering::Relaxed);
    if let Some(e) = err { return Err(e); }
    res?;
    if cancel.load(Ordering::Relaxed) { return Err(crate::fetch::CANCELLED.into()); }
    sink.take().unwrap().finish(&tmp_path)?;
    tmp.persist(target).map_err(|e| format!("Could not put the finished file in place: {}", e.error))?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browse::{self, Mode};

    fn session(encrypted: bool) -> (tempfile::TempDir, Session) {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new_sqlite(&dir.path().join("e.db"), if encrypted { Some("pw") } else { None }).unwrap();
        s.run("CREATE TABLE big(id INTEGER PRIMARY KEY, grp TEXT, score REAL, born TEXT)").unwrap();
        let mut sql = String::from("BEGIN;");
        for i in 1..=10_000 { sql += &format!("INSERT INTO big VALUES({i}, 'g,{}', {}, '2021-03-{:02} 10:00:00');", i % 5, if i % 9 == 0 { "NULL".to_string() } else { format!("{}.5", i) }, 1 + i % 28); }
        sql += "COMMIT;";
        s.run(&sql).unwrap();
        (dir, s)
    }

    fn export_all(encrypted: bool) {
        let (dir, mut s) = session(encrypted);
        let spec = browse::spec_for(&mut s, "big").unwrap();
        let b = spec.all_rows();
        let kind = |n: &str| spec.cols.iter().find(|c| c.name == n).map(|c| c.kind).unwrap_or(CK::Other);
        let cancel = AtomicBool::new(false);
        let prog = AtomicU64::new(0);
        // CSV
        let p = dir.path().join("o.csv");
        let n = run(&mut s, &b.sql, &b.params, &kind, &p, &Opts { fmt: Fmt::Csv, bom: true, sep: ';', name: "big".into() }, &cancel, &prog).unwrap();
        assert_eq!(n, 10_000);
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.starts_with('\u{feff}'));
        assert_eq!(text.trim_end().lines().count(), 10_001);
        // JSON
        let p = dir.path().join("o.json");
        assert_eq!(run(&mut s, &b.sql, &b.params, &kind, &p, &Opts::for_path(&p, "big", false, ','), &cancel, &prog).unwrap(), 10_000);
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.starts_with("[\n  {") && text.trim_end().ends_with("}\n]") || text.trim_end().ends_with(']'));
        assert_eq!(text.matches("\"id\":").count(), 10_000);
        assert!(text.contains("\"score\": null"));
        // XLSX opens with calamine
        let p = dir.path().join("o.xlsx");
        assert_eq!(run(&mut s, &b.sql, &b.params, &kind, &p, &Opts::for_path(&p, "big", false, ','), &cancel, &prog).unwrap(), 10_000);
        use calamine::{open_workbook_auto, Reader};
        let mut wb = open_workbook_auto(&p).unwrap();
        let range = wb.worksheet_range_at(0).unwrap().unwrap();
        assert_eq!(range.height(), 10_001);
        // cancelling leaves an existing file untouched and no temporary file behind
        let p = dir.path().join("keep.csv");
        std::fs::write(&p, "keep me").unwrap();
        let stop = AtomicBool::new(true);
        let r = run(&mut s, &b.sql, &b.params, &kind, &p, &Opts::for_path(&p, "big", false, ','), &stop, &prog);
        assert!(r.is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "keep me");
        assert!(std::fs::read_dir(dir.path()).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with(".dbmanager-export-")));
        // a filtered export contains only the matching rows
        let mut f = spec.clone();
        f.filters = vec![("grp".into(), "=g,3".into())];
        let fb = f.all_rows();
        let p = dir.path().join("f.csv");
        assert_eq!(run(&mut s, &fb.sql, &fb.params, &kind, &p, &Opts::for_path(&p, "big", false, ','), &cancel, &prog).unwrap(), 2000);
        let _ = Mode::First;
    }

    #[test]
    fn export_plain() { export_all(false); }
    #[test]
    fn export_encrypted() { export_all(true); }
}
