//! Chart logic without any window code: grouping, aggregation, date buckets, top N with "Other",
//! the settings saved with a query, and the GROUP BY query that charts a table too big to load.
use crate::db::qi;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind { Bar, StackedBar, Line, Area, Pie, Scatter }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Agg { Sum, Count, Avg, Min, Max }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DateGroup { None, Day, Week, Month, Year }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortBy { X, Value }

#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub kind: Kind,
    pub x: usize,
    pub ys: Vec<usize>,
    pub group: Option<usize>,
    pub agg: Agg,
    pub sort: SortBy,
    pub top_n: Option<usize>,
    pub date: DateGroup,
}

impl Default for Spec {
    fn default() -> Self { Spec { kind: Kind::Bar, x: 0, ys: vec![], group: None, agg: Agg::Sum, sort: SortBy::X, top_n: None, date: DateGroup::None } }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub name: String,
    /// one value per category (0 where the series has none)
    pub values: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Data {
    pub categories: Vec<String>,
    pub series: Vec<Series>,
    /// the X values as numbers when every category is one (scatter, line)
    pub numeric_x: Option<Vec<f64>>,
}

#[derive(Clone, Copy, Debug)]
struct Acc { sum: f64, count: u64, min: f64, max: f64 }

impl Acc {
    fn new() -> Acc { Acc { sum: 0.0, count: 0, min: f64::INFINITY, max: f64::NEG_INFINITY } }
    fn add(&mut self, v: f64) { self.sum += v; self.count += 1; self.min = self.min.min(v); self.max = self.max.max(v); }
    fn merge(&mut self, o: &Acc) { self.sum += o.sum; self.count += o.count; self.min = self.min.min(o.min); self.max = self.max.max(o.max); }
    fn value(&self, a: Agg) -> f64 {
        match a {
            Agg::Sum => self.sum,
            Agg::Count => self.count as f64,
            Agg::Avg => if self.count == 0 { 0.0 } else { self.sum / self.count as f64 },
            Agg::Min => if self.count == 0 { 0.0 } else { self.min },
            Agg::Max => if self.count == 0 { 0.0 } else { self.max },
        }
    }
}

// ---------------------------------------------------------------- dates

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// ISO week "YYYY-Www" of a date.
pub fn iso_week(y: i64, m: i64, d: i64) -> String {
    let days = days_from_civil(y, m, d);
    let wd = (days + 3).rem_euclid(7); // Monday = 0
    // the Thursday of this week decides the year
    let thursday = days - wd + 3;
    let ty = {
        // year of that Thursday
        let mut yy = y + 1;
        while days_from_civil(yy, 1, 1) > thursday { yy -= 1; }
        yy
    };
    let week = (thursday - days_from_civil(ty, 1, 1)) / 7 + 1;
    format!("{ty}-W{week:02}")
}

fn parse_date(s: &str) -> Option<(i64, i64, i64)> {
    let s = s.trim();
    let b = s.as_bytes();
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' { return None; }
    let (y, m, d) = (s[..4].parse::<i64>().ok()?, s[5..7].parse::<i64>().ok()?, s[8..10].parse::<i64>().ok()?);
    if (1..=12).contains(&m) && (1..=31).contains(&d) { Some((y, m, d)) } else { None }
}

/// The bucket a date belongs to ("2024-03", "2024-W10", ...); other text stays as it is.
pub fn bucket(v: &str, g: DateGroup) -> String {
    if g == DateGroup::None { return v.to_string(); }
    match parse_date(v) {
        Some((y, m, d)) => match g {
            DateGroup::Day => format!("{y:04}-{m:02}-{d:02}"),
            DateGroup::Week => iso_week(y, m, d),
            DateGroup::Month => format!("{y:04}-{m:02}"),
            _ => format!("{y:04}"),
        },
        None => v.to_string(),
    }
}

// ---------------------------------------------------------------- compute

fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    match (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
        (Ok(p), Ok(q)) => p.partial_cmp(&q).unwrap_or(std::cmp::Ordering::Equal),
        _ => a.cmp(b),
    }
}

pub fn compute(cols: &[String], rows: &[Vec<String>], spec: &Spec) -> Result<Data, String> {
    if spec.x >= cols.len() { return Err("Choose the X column.".into()); }
    // the series: one per Y (and per group value); with no Y the rows are counted
    let ys: Vec<Option<usize>> = if spec.ys.is_empty() { vec![None] } else { spec.ys.iter().map(|y| Some(*y)).collect() };
    let mut acc: BTreeMap<(String, String), Acc> = BTreeMap::new();
    let mut series_order: Vec<String> = vec![];
    for r in rows {
        let Some(xv) = r.get(spec.x) else { continue };
        let xk = bucket(if xv == "NULL" { "(empty)" } else { xv }, spec.date);
        let gk = spec.group.and_then(|g| r.get(g)).map(|g| if g == "NULL" { "(empty)".to_string() } else { g.clone() });
        for y in &ys {
            let name = match (y, &gk) {
                (Some(yi), Some(g)) if ys.len() > 1 => format!("{} / {g}", cols[*yi]),
                (Some(_), Some(g)) => g.clone(),
                (Some(yi), None) => cols[*yi].clone(),
                (None, Some(g)) => g.clone(),
                (None, None) => "count".to_string(),
            };
            let value = match y {
                Some(yi) => match r.get(*yi) {
                    Some(v) if v != "NULL" => match v.trim().parse::<f64>() { Ok(f) if f.is_finite() => Some(f), _ => if spec.agg == Agg::Count { Some(0.0) } else { None } },
                    _ => None,
                },
                None => Some(1.0),
            };
            let Some(v) = value else { continue };
            if !series_order.contains(&name) { series_order.push(name.clone()); }
            acc.entry((xk.clone(), name)).or_insert_with(Acc::new).add(v);
        }
    }
    let agg = if spec.ys.is_empty() { Agg::Count } else { spec.agg };
    let mut cats: Vec<String> = acc.keys().map(|(x, _)| x.clone()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    cats.sort_by(|a, b| natural_cmp(a, b));
    fn total(acc: &BTreeMap<(String, String), Acc>, series: &[String], c: &str, agg: Agg) -> f64 { series.iter().filter_map(|s| acc.get(&(c.to_string(), s.clone()))).map(|a| a.value(agg)).sum() }
    // top N with "Other"
    if let Some(n) = spec.top_n.filter(|n| *n > 0 && *n < cats.len()) {
        let mut ranked = cats.clone();
        ranked.sort_by(|a, b| total(&acc, &series_order, b, agg).partial_cmp(&total(&acc, &series_order, a, agg)).unwrap_or(std::cmp::Ordering::Equal));
        let keep: Vec<String> = ranked.iter().take(n).cloned().collect();
        let dropped: Vec<String> = cats.iter().filter(|c| !keep.contains(c)).cloned().collect();
        for s in &series_order {
            let mut other = Acc::new();
            let mut any = false;
            for d in &dropped {
                if let Some(a) = acc.remove(&(d.clone(), s.clone())) { other.merge(&a); any = true; }
            }
            if any { acc.insert(("Other".to_string(), s.clone()), other); }
        }
        cats = cats.into_iter().filter(|c| keep.contains(c)).collect();
        cats.push("Other".to_string());
    }
    if spec.sort == SortBy::Value {
        let (mut named, other): (Vec<String>, Vec<String>) = cats.into_iter().partition(|c| c != "Other" || spec.top_n.is_none());
        named.sort_by(|a, b| total(&acc, &series_order, b, agg).partial_cmp(&total(&acc, &series_order, a, agg)).unwrap_or(std::cmp::Ordering::Equal));
        named.extend(other.into_iter().filter(|c| acc.keys().any(|(x, _)| x == c)));
        cats = named;
    }
    let series = series_order.iter().map(|s| Series { name: s.clone(), values: cats.iter().map(|c| acc.get(&(c.clone(), s.clone())).map(|a| a.value(agg)).unwrap_or(0.0)).collect() }).collect();
    let nums: Vec<f64> = cats.iter().filter_map(|c| c.trim().parse::<f64>().ok()).collect();
    let numeric_x = if !cats.is_empty() && nums.len() == cats.len() { Some(nums) } else { None };
    Ok(Data { categories: cats, series, numeric_x })
}

// ---------------------------------------------------------------- saving with a query

fn kind_name(k: Kind) -> &'static str { match k { Kind::Bar => "bar", Kind::StackedBar => "stacked", Kind::Line => "line", Kind::Area => "area", Kind::Pie => "pie", Kind::Scatter => "scatter" } }
fn agg_name(a: Agg) -> &'static str { match a { Agg::Sum => "sum", Agg::Count => "count", Agg::Avg => "avg", Agg::Min => "min", Agg::Max => "max" } }
fn date_name(d: DateGroup) -> &'static str { match d { DateGroup::None => "none", DateGroup::Day => "day", DateGroup::Week => "week", DateGroup::Month => "month", DateGroup::Year => "year" } }

pub const MARK: &str = "-- dbm-chart:";

/// A comment line stored in front of the SQL in the history, so reopening the query redraws the chart.
pub fn encode(spec: &Spec, cols: &[String]) -> String {
    let name = |i: usize| cols.get(i).cloned().unwrap_or_default();
    format!("{MARK} kind={};x={};y={};group={};agg={};sort={};top={};date={}",
        kind_name(spec.kind), name(spec.x), spec.ys.iter().map(|y| name(*y)).collect::<Vec<_>>().join("|"),
        spec.group.map(name).unwrap_or_default(), agg_name(spec.agg), if spec.sort == SortBy::X { "x" } else { "value" },
        spec.top_n.map(|n| n.to_string()).unwrap_or_default(), date_name(spec.date))
}

/// Settings from the first line of a history entry, matched to the columns of the result by name.
pub fn decode(first_line: &str, cols: &[String]) -> Option<Spec> {
    let body = first_line.trim().strip_prefix(MARK)?;
    let mut sp = Spec::default();
    let find = |n: &str| cols.iter().position(|c| c.eq_ignore_ascii_case(n));
    for kv in body.trim().split(';') {
        let (k, v) = kv.split_once('=')?;
        match k.trim() {
            "kind" => sp.kind = match v { "stacked" => Kind::StackedBar, "line" => Kind::Line, "area" => Kind::Area, "pie" => Kind::Pie, "scatter" => Kind::Scatter, _ => Kind::Bar },
            "x" => sp.x = find(v).unwrap_or(0),
            "y" => sp.ys = v.split('|').filter(|s| !s.is_empty()).filter_map(find).collect(),
            "group" => sp.group = if v.is_empty() { None } else { find(v) },
            "agg" => sp.agg = match v { "count" => Agg::Count, "avg" => Agg::Avg, "min" => Agg::Min, "max" => Agg::Max, _ => Agg::Sum },
            "sort" => sp.sort = if v == "value" { SortBy::Value } else { SortBy::X },
            "top" => sp.top_n = v.parse().ok(),
            "date" => sp.date = match v { "day" => DateGroup::Day, "week" => DateGroup::Week, "month" => DateGroup::Month, "year" => DateGroup::Year, _ => DateGroup::None },
            _ => {}
        }
    }
    Some(sp)
}

// ---------------------------------------------------------------- GROUP BY in the database

fn date_expr(eng: u8, x: &str, g: DateGroup) -> String {
    match (eng, g) {
        (_, DateGroup::None) => x.to_string(),
        (0, DateGroup::Day) => format!("strftime('%Y-%m-%d', {x})"),
        (0, DateGroup::Week) => format!("strftime('%Y-W%W', {x})"),
        (0, DateGroup::Month) => format!("strftime('%Y-%m', {x})"),
        (0, DateGroup::Year) => format!("strftime('%Y', {x})"),
        (4, DateGroup::Day) => format!("to_char({x}, 'YYYY-MM-DD')"),
        (4, DateGroup::Week) => format!("to_char({x}, 'IYYY-\"W\"IW')"),
        (4, DateGroup::Month) => format!("to_char({x}, 'YYYY-MM')"),
        (4, DateGroup::Year) => format!("to_char({x}, 'YYYY')"),
        (3, DateGroup::Day) => format!("DATE_FORMAT({x}, '%Y-%m-%d')"),
        (3, DateGroup::Week) => format!("DATE_FORMAT({x}, '%x-W%v')"),
        (3, DateGroup::Month) => format!("DATE_FORMAT({x}, '%Y-%m')"),
        (3, DateGroup::Year) => format!("DATE_FORMAT({x}, '%Y')"),
        (1, DateGroup::Day) => format!("CONVERT(VARCHAR(10), {x}, 23)"),
        (1, DateGroup::Week) => format!("CONCAT(DATEPART(ISO_WEEK, {x}) * 0 + YEAR(DATEADD(day, 3 - (DATEPART(weekday, {x}) + @@DATEFIRST - 2) % 7, {x})), '-W', RIGHT('0' + CAST(DATEPART(ISO_WEEK, {x}) AS VARCHAR(2)), 2))"),
        (1, DateGroup::Month) => format!("CONVERT(VARCHAR(7), {x}, 23)"),
        (1, DateGroup::Year) => format!("CONVERT(VARCHAR(4), {x}, 23)"),
        (_, DateGroup::Day) => format!("Format({x}, 'yyyy-mm-dd')"),
        (_, DateGroup::Week) => format!("Format({x}, 'yyyy-ww')"),
        (_, DateGroup::Month) => format!("Format({x}, 'yyyy-mm')"),
        (_, DateGroup::Year) => format!("Format({x}, 'yyyy')"),
    }
}

fn agg_expr(a: Agg, y: &str) -> String {
    match a { Agg::Sum => format!("SUM({y})"), Agg::Count => format!("COUNT({y})"), Agg::Avg => format!("AVG({y})"), Agg::Min => format!("MIN({y})"), Agg::Max => format!("MAX({y})") }
}

/// `SELECT x [, group], AGG(y)... FROM (source) GROUP BY ...` run in the database. `source` is the table's
/// SELECT or the person's query. Returns the SQL; the column order is x, [group], y1, y2 ...
pub fn group_by_sql(eng: u8, source: &str, cols: &[String], spec: &Spec) -> Result<String, String> {
    let name = |i: usize| cols.get(i).map(|c| qi(eng, c)).ok_or_else(|| "A chart column is missing.".to_string());
    let x = date_expr(eng, &name(spec.x)?, spec.date);
    let mut sel = vec![format!("{x} AS {}", qi(eng, "x"))];
    let mut group = vec![x.clone()];
    if let Some(g) = spec.group { sel.push(format!("{} AS {}", name(g)?, qi(eng, "grp"))); group.push(name(g)?); }
    if spec.ys.is_empty() { sel.push(format!("COUNT(*) AS {}", qi(eng, "y1"))); }
    for (i, y) in spec.ys.iter().enumerate() { sel.push(format!("{} AS {}", agg_expr(spec.agg, &name(*y)?), qi(eng, &format!("y{}", i + 1)))); }
    let order = if spec.sort == SortBy::Value { format!("{} DESC", if spec.ys.is_empty() { "COUNT(*)".to_string() } else { agg_expr(spec.agg, &name(spec.ys[0])?) }) } else { x.clone() };
    Ok(format!("SELECT {} FROM ({}) AS dbm_chart GROUP BY {} ORDER BY {order}", sel.join(", "), source.trim().trim_end_matches(';'), group.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cols(v: &[&str]) -> Vec<String> { v.iter().map(|s| s.to_string()).collect() }
    fn rows(v: &[&[&str]]) -> Vec<Vec<String>> { v.iter().map(|r| r.iter().map(|s| s.to_string()).collect()).collect() }

    fn sales() -> (Vec<String>, Vec<Vec<String>>) {
        (cols(&["day", "region", "amount"]), rows(&[
            &["2024-01-05", "north", "10"], &["2024-01-20", "north", "5"], &["2024-02-03", "south", "7"],
            &["2024-02-10", "north", "3"], &["2024-03-01", "south", "NULL"], &["2024-03-02", "south", "20"],
        ]))
    }

    #[test]
    fn aggregates_when_x_repeats() {
        let (c, r) = sales();
        let mut sp = Spec { x: 1, ys: vec![2], ..Spec::default() };
        let d = compute(&c, &r, &sp).unwrap();
        assert_eq!(d.categories, vec!["north", "south"]);
        assert_eq!(d.series[0].values, vec![18.0, 27.0]);
        sp.agg = Agg::Avg;
        assert_eq!(compute(&c, &r, &sp).unwrap().series[0].values, vec![6.0, 13.5]); // the NULL is not counted
        sp.agg = Agg::Max;
        assert_eq!(compute(&c, &r, &sp).unwrap().series[0].values, vec![10.0, 20.0]);
        sp.agg = Agg::Min;
        assert_eq!(compute(&c, &r, &sp).unwrap().series[0].values, vec![3.0, 7.0]);
        sp.agg = Agg::Count;
        assert_eq!(compute(&c, &r, &sp).unwrap().series[0].values, vec![3.0, 2.0]);
        // no Y column: count the rows
        let d = compute(&c, &r, &Spec { x: 1, ..Spec::default() }).unwrap();
        assert_eq!((d.series[0].name.as_str(), d.series[0].values.clone()), ("count", vec![3.0, 3.0]));
    }

    #[test]
    fn dates_group_by_day_week_month_year() {
        assert_eq!(bucket("2024-03-17 10:20:30", DateGroup::Day), "2024-03-17");
        assert_eq!(bucket("2024-03-17", DateGroup::Month), "2024-03");
        assert_eq!(bucket("2024-03-17", DateGroup::Year), "2024");
        assert_eq!(bucket("not a date", DateGroup::Month), "not a date");
        // ISO weeks, including the year boundaries
        assert_eq!(bucket("2024-01-01", DateGroup::Week), "2024-W01");
        assert_eq!(bucket("2023-01-01", DateGroup::Week), "2022-W52");
        assert_eq!(bucket("2020-12-31", DateGroup::Week), "2020-W53");
        assert_eq!(bucket("2021-01-03", DateGroup::Week), "2020-W53");
        assert_eq!(bucket("2024-12-30", DateGroup::Week), "2025-W01");
        assert_eq!(bucket("2024-03-17", DateGroup::Week), "2024-W11");
        let (c, r) = sales();
        let d = compute(&c, &r, &Spec { x: 0, ys: vec![2], date: DateGroup::Month, ..Spec::default() }).unwrap();
        assert_eq!(d.categories, vec!["2024-01", "2024-02", "2024-03"]);
        assert_eq!(d.series[0].values, vec![15.0, 10.0, 20.0]);
    }

    #[test]
    fn group_by_series_and_several_y_columns() {
        let (c, r) = sales();
        let d = compute(&c, &r, &Spec { x: 0, ys: vec![2], group: Some(1), date: DateGroup::Month, ..Spec::default() }).unwrap();
        assert_eq!(d.series.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), vec!["north", "south"]);
        assert_eq!(d.series[0].values, vec![15.0, 3.0, 0.0]);
        assert_eq!(d.series[1].values, vec![0.0, 7.0, 20.0]);
        let c2 = cols(&["k", "a", "b"]);
        let r2 = rows(&[&["x", "1", "10"], &["x", "2", "20"], &["y", "3", "30"]]);
        let d = compute(&c2, &r2, &Spec { x: 0, ys: vec![1, 2], ..Spec::default() }).unwrap();
        assert_eq!(d.series.len(), 2);
        assert_eq!(d.series[1].values, vec![30.0, 30.0]);
    }

    #[test]
    fn top_n_keeps_the_biggest_and_adds_other() {
        let c = cols(&["k", "v"]);
        let r = rows(&[&["a", "50"], &["b", "40"], &["c", "5"], &["d", "3"], &["e", "2"]]);
        let d = compute(&c, &r, &Spec { x: 0, ys: vec![1], top_n: Some(2), sort: SortBy::Value, ..Spec::default() }).unwrap();
        assert_eq!(d.categories, vec!["a", "b", "Other"]);
        assert_eq!(d.series[0].values, vec![50.0, 40.0, 10.0]);
        // by X the order is natural, with Other last
        let d = compute(&c, &r, &Spec { x: 0, ys: vec![1], top_n: Some(2), ..Spec::default() }).unwrap();
        assert_eq!(d.categories, vec!["a", "b", "Other"]);
        // a limit at least as big as the number of categories changes nothing
        assert_eq!(compute(&c, &r, &Spec { x: 0, ys: vec![1], top_n: Some(9), ..Spec::default() }).unwrap().categories.len(), 5);
        // sorted by value without a limit
        let d = compute(&c, &r, &Spec { x: 0, ys: vec![1], sort: SortBy::Value, ..Spec::default() }).unwrap();
        assert_eq!(d.categories, vec!["a", "b", "c", "d", "e"]);
    }

    #[test]
    fn numeric_x_is_sorted_by_value_and_detected() {
        let c = cols(&["n", "v"]);
        let r = rows(&[&["10", "1"], &["2", "2"], &["33", "3"]]);
        let d = compute(&c, &r, &Spec { x: 0, ys: vec![1], kind: Kind::Scatter, ..Spec::default() }).unwrap();
        assert_eq!(d.categories, vec!["2", "10", "33"]);
        assert_eq!(d.numeric_x, Some(vec![2.0, 10.0, 33.0]));
        assert!(compute(&c, &r, &Spec { x: 9, ..Spec::default() }).is_err());
    }

    #[test]
    fn settings_travel_with_the_query() {
        let c = cols(&["day", "region", "amount"]);
        let sp = Spec { kind: Kind::StackedBar, x: 0, ys: vec![2], group: Some(1), agg: Agg::Avg, sort: SortBy::Value, top_n: Some(5), date: DateGroup::Month };
        let line = encode(&sp, &c);
        assert!(line.starts_with("-- dbm-chart:"));
        assert_eq!(decode(&line, &c), Some(sp));
        // columns are found by name even when they moved
        let moved = cols(&["amount", "day", "region"]);
        let back = decode(&line, &moved).unwrap();
        assert_eq!((back.x, back.ys.clone(), back.group), (1, vec![0], Some(2)));
        assert_eq!(decode("SELECT 1", &c), None);
    }

    #[test]
    fn group_by_sql_per_engine() {
        let c = cols(&["day", "region", "amount"]);
        let sp = Spec { x: 0, ys: vec![2], group: Some(1), agg: Agg::Sum, date: DateGroup::Month, ..Spec::default() };
        assert_eq!(group_by_sql(0, "SELECT * FROM sales;", &c, &sp).unwrap(),
            "SELECT strftime('%Y-%m', \"day\") AS \"x\", \"region\" AS \"grp\", SUM(\"amount\") AS \"y1\" FROM (SELECT * FROM sales) AS dbm_chart GROUP BY strftime('%Y-%m', \"day\"), \"region\" ORDER BY strftime('%Y-%m', \"day\")");
        assert!(group_by_sql(4, "t", &c, &sp).unwrap().contains("to_char(\"day\", 'YYYY-MM') AS \"x\""));
        assert!(group_by_sql(3, "t", &c, &sp).unwrap().contains("DATE_FORMAT(`day`, '%Y-%m') AS `x`"));
        assert!(group_by_sql(1, "t", &c, &sp).unwrap().contains("CONVERT(VARCHAR(7), [day], 23) AS [x]"));
        assert!(group_by_sql(2, "t", &c, &sp).unwrap().contains("Format([day], 'yyyy-mm')"));
        // count rows, order by the biggest first
        let s = group_by_sql(0, "t", &c, &Spec { x: 1, sort: SortBy::Value, ..Spec::default() }).unwrap();
        assert!(s.contains("COUNT(*) AS \"y1\"") && s.ends_with("ORDER BY COUNT(*) DESC"));
        // no value of the person's reaches the SQL text except names (quoted) and the query itself
        assert!(group_by_sql(0, "t", &c, &Spec { x: 7, ..Spec::default() }).is_err());
    }
}
