//! The Chart window: draw the loaded rows (or a GROUP BY done by the database) as bar, line, area, pie or scatter.
use crate::chart::{self, Agg, DateGroup, Kind, SortBy, Spec};
use crate::jobs::{self, Job, Msg};
use crate::*;
use egui_plot::{Bar, BarChart, Legend, Line, Plot, PlotPoints, Points};

pub(crate) struct State {
    pub open: bool,
    pub spec: Spec,
    pub top_text: String,
    /// rows from "Chart all rows" (already grouped by the database)
    pub all: Option<(Vec<String>, Vec<Vec<String>>)>,
    pub all_spec: Option<Spec>,
    pub job: Option<Job<(Vec<String>, Vec<Vec<String>>)>>,
    pub note: String,
    pub png_path: Option<std::path::PathBuf>,
    pub png_copy: bool,
    pub plot_rect: Option<egui::Rect>,
    pub shot_wait: bool,
}

impl Default for State {
    fn default() -> Self {
        State { open: false, spec: Spec::default(), top_text: String::new(), all: None, all_spec: None, job: None, note: String::new(), png_path: None, png_copy: false, plot_rect: None, shot_wait: false }
    }
}

const PALETTE: [egui::Color32; 8] = [
    egui::Color32::from_rgb(70, 130, 190), egui::Color32::from_rgb(232, 112, 30), egui::Color32::from_rgb(60, 160, 100), egui::Color32::from_rgb(190, 70, 70),
    egui::Color32::from_rgb(140, 100, 190), egui::Color32::from_rgb(160, 130, 60), egui::Color32::from_rgb(70, 170, 180), egui::Color32::from_rgb(130, 130, 130),
];

fn name_of(kind: Kind) -> &'static str {
    match kind { Kind::Bar => "Bar", Kind::StackedBar => "Stacked bar", Kind::Line => "Line", Kind::Area => "Area", Kind::Pie => "Pie", Kind::Scatter => "Scatter" }
}

impl App {
    pub(crate) fn open_chart(&mut self) {
        if self.result.cols.is_empty() { self.status = "Run a query or open a table first.".into(); return; }
        let first = if self.session.as_ref().map(|s| s.is_sqlite()).unwrap_or(false) && self.browse_table.is_some() { 1 } else { 0 };
        if self.ch.spec.x >= self.result.cols.len() || self.ch.spec.ys.iter().any(|y| *y >= self.result.cols.len()) { self.ch.spec = Spec::default(); }
        if self.ch.spec.ys.is_empty() {
            // a sensible first guess: the first text-like column against the first numeric one
            let numeric = |c: usize| self.result.kinds.get(c) == Some(&1) || self.result.rows.iter().take(20).all(|r| r.get(c).map(|v| v == "NULL" || v.trim().parse::<f64>().is_ok()).unwrap_or(false));
            if let Some(y) = (first..self.result.cols.len()).rev().find(|c| numeric(*c) && *c != first) { self.ch.spec.ys = vec![y]; self.ch.spec.x = first; }
        }
        self.ch.all = None;
        self.ch.note.clear();
        self.ch.open = true;
    }

    fn chart_source_sql(&self) -> Option<String> {
        match &self.browse_table {
            Some(t) => Some(format!("SELECT * FROM {}", db::qi(self.engine_now(), t))),
            None => { let s = self.extra.ran_sql.trim().to_string(); if s.is_empty() { None } else { Some(s) } }
        }
    }

    fn start_chart_all(&mut self, ctx: &egui::Context) {
        let Some(src) = self.chart_source_sql() else { self.ch.note = "There is no query to group. Run one first.".into(); return };
        let eng = self.engine_now();
        let cols = self.result.cols.clone();
        let sql = match chart::group_by_sql(eng, &src, &cols, &self.ch.spec) { Ok(s) => s, Err(e) => { self.ch.note = e; return } };
        let Some(main) = self.session.as_mut() else { return };
        let side = match jobs::side_session(main) { Ok(s) => s, Err(e) => { self.ch.note = format!("Could not open a second connection: {e}"); return } };
        // the grouped rows come back as x, [group], y1, y2 ...: chart them with sums of the one value per key
        let sp = &self.ch.spec;
        let mut next = 1;
        let group = if sp.group.is_some() { next += 1; Some(1) } else { None };
        let ny = sp.ys.len().max(1);
        self.ch.all_spec = Some(Spec { kind: sp.kind, x: 0, ys: (next..next + ny).collect(), group, agg: Agg::Sum, sort: sp.sort, top_n: sp.top_n, date: DateGroup::None });
        self.ch.note = "Grouping in the database...".into();
        let job = jobs::spawn(side, ctx.clone(), move |s: &mut Session, cancel, _p, out: &mut dyn FnMut((Vec<String>, Vec<Vec<String>>))| {
            let r = s.fetch_cancellable(&sql, &[], 20_000, cancel)?;
            out((r.cols, r.rows));
            Ok(())
        });
        self.ch.job = Some(job);
    }

    pub(crate) fn poll_chart(&mut self, ctx: &egui::Context) {
        if let Some(job) = &self.ch.job {
            let mut fin = false;
            for m in job.poll() {
                match m {
                    Msg::Part(d) => { self.ch.note = format!("Chart of all rows (grouped by the database, {} groups).", db::group_number(d.1.len() as i64)); self.ch.all = Some(d); }
                    Msg::Done(Err(e)) => { fin = true; self.ch.all_spec = None; self.ch.note = format!("The grouping failed: {e}"); }
                    Msg::Done(Ok(())) => fin = true,
                }
            }
            if fin { self.ch.job = None; } else { ctx.request_repaint_after(std::time::Duration::from_millis(200)); }
        }
        // a picture of the plot: crop the window screenshot
        if self.ch.shot_wait {
            let shot = ctx.input(|i| i.raw.events.iter().find_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None }));
            if let (Some(img), Some(rect)) = (shot, self.ch.plot_rect) {
                self.ch.shot_wait = false;
                let ppp = ctx.pixels_per_point();
                let part = img.region(&rect, Some(ppp));
                let (w, h) = (part.width() as u32, part.height() as u32);
                let bytes: Vec<u8> = part.pixels.iter().flat_map(|c| c.to_array()).collect();
                if self.ch.png_copy {
                    self.ch.note = match arboard::Clipboard::new().and_then(|mut c| c.set_image(arboard::ImageData { width: w as usize, height: h as usize, bytes: bytes.clone().into() })) {
                        Ok(()) => "The chart picture is on the clipboard.".into(),
                        Err(e) => format!("Could not copy the picture: {e}"),
                    };
                } else if let Some(p) = self.ch.png_path.take() {
                    self.ch.note = match image::RgbaImage::from_raw(w, h, bytes).map(|i| i.save(&p)) {
                        Some(Ok(())) => format!("Saved {}", p.display()),
                        _ => "Could not save the picture.".into(),
                    };
                }
            }
        }
    }

    pub(crate) fn chart_window(&mut self, ctx: &egui::Context) {
        if !self.ch.open { return; }
        let mut open = true;
        let mut all = false;
        let mut loaded = false;
        let mut save = false;
        let mut png = false;
        let mut copy = false;
        let (cols, rows, spec) = match (&self.ch.all, &self.ch.all_spec) {
            (Some((c, r)), Some(s)) => (c.clone(), r.clone(), s.clone()),
            _ => (self.result.cols.clone(), self.result.rows.clone(), self.ch.spec.clone()),
        };
        let using_all = self.ch.all.is_some();
        let busy = self.ch.job.is_some();
        let cols_now = self.result.cols.clone();
        egui::Window::new("Chart").open(&mut open).default_width(760.0).default_height(560.0).show(ctx, |ui| {
            let sp = &mut self.ch.spec;
            ui.horizontal_wrapped(|ui| {
                ui.label("Type:");
                egui::ComboBox::from_id_salt("ch_kind").selected_text(name_of(sp.kind)).show_ui(ui, |ui| {
                    for k in [Kind::Bar, Kind::StackedBar, Kind::Line, Kind::Area, Kind::Pie, Kind::Scatter] { ui.selectable_value(&mut sp.kind, k, name_of(k)); }
                });
                ui.label("X:");
                egui::ComboBox::from_id_salt("ch_x").selected_text(cols_now.get(sp.x).cloned().unwrap_or_default()).show_ui(ui, |ui| {
                    for (i, c) in cols_now.iter().enumerate() { ui.selectable_value(&mut sp.x, i, c); }
                });
                ui.label("Group by:");
                egui::ComboBox::from_id_salt("ch_g").selected_text(sp.group.and_then(|g| cols_now.get(g).cloned()).unwrap_or_else(|| "(none)".into())).show_ui(ui, |ui| {
                    ui.selectable_value(&mut sp.group, None, "(none)");
                    for (i, c) in cols_now.iter().enumerate() { ui.selectable_value(&mut sp.group, Some(i), c); }
                });
                ui.label("Value:");
                egui::ComboBox::from_id_salt("ch_a").selected_text(match sp.agg { Agg::Sum => "sum", Agg::Count => "count", Agg::Avg => "average", Agg::Min => "min", Agg::Max => "max" }).show_ui(ui, |ui| {
                    for (a, n) in [(Agg::Sum, "sum"), (Agg::Count, "count"), (Agg::Avg, "average"), (Agg::Min, "min"), (Agg::Max, "max")] { ui.selectable_value(&mut sp.agg, a, n); }
                });
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Y columns:");
                for (i, c) in cols_now.iter().enumerate() {
                    let mut on = sp.ys.contains(&i);
                    if ui.checkbox(&mut on, c).changed() { if on { sp.ys.push(i); } else { sp.ys.retain(|y| *y != i); } }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Dates by:");
                egui::ComboBox::from_id_salt("ch_d").selected_text(match sp.date { DateGroup::None => "as they are", DateGroup::Day => "day", DateGroup::Week => "week", DateGroup::Month => "month", DateGroup::Year => "year" }).show_ui(ui, |ui| {
                    for (d, n) in [(DateGroup::None, "as they are"), (DateGroup::Day, "day"), (DateGroup::Week, "week"), (DateGroup::Month, "month"), (DateGroup::Year, "year")] { ui.selectable_value(&mut sp.date, d, n); }
                });
                ui.label("Sort:");
                ui.selectable_value(&mut sp.sort, SortBy::X, "by X");
                ui.selectable_value(&mut sp.sort, SortBy::Value, "by value");
                ui.label("Top N + Other:");
                if ui.add(egui::TextEdit::singleline(&mut self.ch.top_text).desired_width(40.0)).changed() { sp.top_n = self.ch.top_text.trim().parse().ok().filter(|n: &usize| *n > 0); }
            });
            ui.horizontal(|ui| {
                if ui.add_enabled(!busy, egui::Button::new("Chart all rows")).on_hover_text("Run the query again with GROUP BY in the database").clicked() { all = true; }
                if using_all && ui.button("Use loaded rows").clicked() { loaded = true; }
                if ui.button("Save with query").on_hover_text("Keep these settings with the SQL in the history").clicked() { save = true; }
                if ui.button("Save PNG...").clicked() { png = true; }
                if ui.button("Copy picture").clicked() { copy = true; }
            });
            ui.weak(if !self.ch.note.is_empty() { self.ch.note.clone() } else if using_all { "Chart of all rows (grouped by the database).".into() } else { format!("Chart of the {} loaded rows.", db::group_number(rows.len() as i64)) });
            match chart::compute(&cols, &rows, &spec) {
                Err(e) => { ui.label(e); }
                Ok(d) if d.categories.is_empty() => { ui.label("Nothing to draw: pick the X and Y columns."); }
                Ok(d) => {
                    let cats = d.categories.clone();
                    let h = (ui.available_height() - 6.0).max(200.0);
                    if spec.kind == Kind::Pie {
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::hover());
                        self.ch.plot_rect = Some(rect);
                        let vals: Vec<f64> = d.series.first().map(|s| s.values.iter().map(|v| v.max(0.0)).collect()).unwrap_or_default();
                        let total: f64 = vals.iter().sum();
                        if total > 0.0 {
                            let c = egui::pos2(rect.left() + rect.height() / 2.0 + 10.0, rect.center().y);
                            let r = rect.height() / 2.0 - 8.0;
                            let mut a0 = -std::f32::consts::FRAC_PI_2;
                            let p = ui.painter();
                            for (i, v) in vals.iter().enumerate() {
                                let a1 = a0 + (*v / total) as f32 * std::f32::consts::TAU;
                                let steps = (((a1 - a0).abs() * 24.0) as usize).max(2);
                                let mut pts = vec![c];
                                for k in 0..=steps { let a = a0 + (a1 - a0) * k as f32 / steps as f32; pts.push(egui::pos2(c.x + r * a.cos(), c.y + r * a.sin())); }
                                p.add(egui::Shape::convex_polygon(pts, PALETTE[i % 8], egui::Stroke::new(1.0_f32, egui::Color32::WHITE)));
                                a0 = a1;
                            }
                            for (i, v) in vals.iter().enumerate() {
                                let y = rect.top() + 12.0 + i as f32 * 18.0;
                                if y > rect.bottom() - 10.0 { break; }
                                let x = c.x + r + 24.0;
                                p.rect_filled(egui::Rect::from_min_size(egui::pos2(x, y - 5.0), egui::vec2(10.0, 10.0)), 2.0, PALETTE[i % 8]);
                                p.text(egui::pos2(x + 16.0, y), egui::Align2::LEFT_CENTER, format!("{}  {:.1}%", cats[i], v / total * 100.0), egui::FontId::proportional(13.0), ui.visuals().text_color());
                            }
                        }
                    } else {
                        let cats2 = cats.clone();
                        let has_num = d.numeric_x.is_some();
                        let r = Plot::new("chart_plot").legend(Legend::default()).height(h).allow_scroll(false).x_axis_formatter(move |m, _| {
                            if spec.kind == Kind::Scatter || (spec.kind != Kind::Bar && spec.kind != Kind::StackedBar && has_num) { return format!("{}", m.value); }
                            let i = m.value.round();
                            if (m.value - i).abs() < 0.01 && i >= 0.0 && (i as usize) < cats2.len() { cats2[i as usize].clone() } else { String::new() }
                        }).show(ui, |pu| {
                            let n = d.series.len().max(1) as f64;
                            let xs: Vec<f64> = match (&d.numeric_x, spec.kind) { (Some(v), Kind::Line | Kind::Area | Kind::Scatter) => v.clone(), _ => (0..cats.len()).map(|i| i as f64).collect() };
                            let mut charts: Vec<BarChart> = vec![];
                            for (si, s) in d.series.iter().enumerate() {
                                let color = PALETTE[si % 8];
                                match spec.kind {
                                    Kind::Bar | Kind::StackedBar => {
                                        let stacked = spec.kind == Kind::StackedBar;
                                        let w = if stacked { 0.7 } else { 0.8 / n };
                                        let bars: Vec<Bar> = s.values.iter().enumerate().map(|(i, v)| Bar::new(if stacked { i as f64 } else { i as f64 - 0.4 + w * (si as f64 + 0.5) }, *v).width(w)).collect();
                                        let mut bc = BarChart::new(bars).name(&s.name).color(color);
                                        if stacked { let refs: Vec<&BarChart> = charts.iter().collect(); bc = bc.stack_on(&refs); }
                                        charts.push(bc);
                                    }
                                    Kind::Line | Kind::Area => {
                                        let pts: PlotPoints = xs.iter().zip(&s.values).map(|(x, y)| [*x, *y]).collect();
                                        let mut l = Line::new(pts).name(&s.name).color(color);
                                        if spec.kind == Kind::Area { l = l.fill(0.0_f32); }
                                        pu.line(l);
                                    }
                                    _ => {
                                        let pts: PlotPoints = xs.iter().zip(&s.values).map(|(x, y)| [*x, *y]).collect();
                                        pu.points(Points::new(pts).name(&s.name).color(color).radius(3.5_f32));
                                    }
                                }
                            }
                            for c in charts { pu.bar_chart(c); }
                        });
                        self.ch.plot_rect = Some(r.response.rect);
                    }
                }
            }
        });
        if !open { self.ch.open = false; }
        if all { self.start_chart_all(ctx); }
        if loaded { self.ch.all = None; self.ch.all_spec = None; self.ch.note.clear(); }
        if save {
            let line = chart::encode(&self.ch.spec, &self.result.cols);
            let sql = self.chart_source_sql().unwrap_or_default();
            let entry = format!("{line}\n{sql}");
            self.history.retain(|h| *h != entry);
            self.history.insert(0, entry);
            self.history.truncate(100);
            if self.screenshot.is_none() { save_list(&hist_file("history.txt"), &self.history.iter().map(|h| esc(h)).collect::<Vec<_>>()); }
            self.ch.note = "Saved with the query: open it from History / Snippets and run it to see the chart again.".into();
        }
        if png || copy {
            if png {
                match rfd::FileDialog::new().set_file_name("chart.png").add_filter("PNG picture", &["png"]).save_file() { Some(p) => { self.ch.png_path = Some(p); self.ch.png_copy = false; } None => return }
            } else { self.ch.png_copy = true; }
            self.ch.shot_wait = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
    }
}
