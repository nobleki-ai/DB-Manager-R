pub mod app;
pub mod cipher;
pub mod browse;
pub mod chart;
pub mod browse_ui;
pub mod db;
pub mod activity;
pub mod danger;
pub mod datacmp;
pub mod detail;
pub mod export;
pub mod guard;
pub mod guard_ui;
pub mod jobs;
pub mod paging;
pub mod fetch;
pub mod db_safety;
pub mod safeguards;
#[cfg(test)]
mod safety_tests;
pub mod help;
pub mod highlight;
pub mod net;
pub mod script_ui;
pub mod scriptout;
pub mod secrets;
pub mod session;
pub mod split;
pub mod ssrp;
pub mod sqlfmt;
pub mod tds;
pub mod tools;

use db::{QueryResult, Session};
use eframe::egui;
use std::path::PathBuf;
pub(crate) use app::*;

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _f: &mut eframe::Frame) {
        self.poll_query(ctx);
        self.poll_background(ctx);
        self.poll_datacmp(ctx);
        self.poll_script_out(ctx);
        self.poll_activity(ctx);
        self.poll_chart(ctx);
        self.ui_all(ctx);
        if self.extra.apply_req { self.extra.apply_req = false; self.apply_view_if_changed(); }
        let title = match &self.session { Some(s) => format!("DB Manager -R  -  {}", s.label), None => "DB Manager -R".to_string() };
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
        if self.show_about {
            let mut open = true;
            egui::Window::new("About").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
                ui.heading("DB Manager -R");
                ui.label("A light database manager for SQLite (including encrypted files), Microsoft Access, SQL Server, MySQL / MariaDB, PostgreSQL and CSV / Excel files.");
                ui.weak("Press F1 for the help documentation.");
            });
            self.show_about = open;
        }
        self.dialogs(ctx);
        self.tool_windows(ctx);
        self.safety_windows(ctx);
        self.script_windows(ctx);
        self.export_windows(ctx);
        self.compare_data_window(ctx);
        self.script_out_window(ctx);
        self.security_windows(ctx);
        self.activity_window(ctx);
        self.chart_window(ctx);
        self.save_session();
        if let Some(path) = self.screenshot.clone() {
            self.frames += 1;
            ctx.request_repaint();
            if self.frames >= 120 && !self.shot_requested {
                self.shot_requested = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            }
            let img = ctx.input(|i| {
                i.raw.events.iter().find_map(|e| match e {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
            });
            if let Some(img) = img {
                let [w, h] = img.size;
                let mut bytes = Vec::with_capacity(w * h * 4);
                for p in &img.pixels {
                    bytes.extend_from_slice(&p.to_array());
                }
                if let Err(e) = image::save_buffer(&path, &bytes, w as u32, h as u32, image::ColorType::Rgba8) {
                    eprintln!("Screenshot could not be saved: {e}");
                    std::process::exit(1);
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

pub fn run() -> eframe::Result {
    // the program has no console: keep the reason of a crash in a small file
    std::panic::set_hook(Box::new(|info| {
        let _ = std::fs::write(std::env::temp_dir().join("db4_crash.txt"), info.to_string());
    }));
    let args: Vec<String> = std::env::args().collect();
    // Microsoft's Access driver is usually 32-bit; a 64-bit copy of this program cannot see it.
    // If we are 64-bit and a 32-bit build sits next to us, run that one instead.
    #[cfg(windows)]
    {
        if cfg!(target_pointer_width = "64") && std::env::var_os("DB4_RELAUNCHED").is_none() {
            if let Ok(me) = std::env::current_exe() {
                let mut cands = vec![];
                for anc in me.ancestors().skip(1).take(4) {
                    for prof in ["debug", "release"] {
                        cands.push(anc.join("i686-pc-windows-gnu").join(prof).join("database4_rs.exe"));
                    }
                }
                if let Some(c) = cands.into_iter().find(|c| c.exists()) {
                    if let Ok(mut ch) = std::process::Command::new(c).args(&args[1..]).env("DB4_RELAUNCHED", "1").spawn() {
                        let _ = ch.wait();
                        return Ok(());
                    }
                }
            }
        }
    }
    if let Some(i) = args.iter().position(|a| a == "--probe") {
        // diagnostic: open a file and list its tables
        let p = args.get(i + 1).cloned().unwrap_or_default();
        let pw = args.get(i + 2).cloned();
        let ext = p.to_lowercase();
        let r = if ext.ends_with(".mdb") || ext.ends_with(".accdb") {
            Session::open_odbc(db::access_connection_string(&p, pw.as_deref().unwrap_or("")), false, "Access".into())
        } else {
            Session::open_sqlite(std::path::Path::new(&p), pw.as_deref())
        };
        match r {
            Ok(mut s) => {
                let t = s.list_tables().unwrap_or_default();
                println!("OK {} tables: {:?}", s.label, t);
                if let Some(f) = t.get(3).or(t.first()) {
                    if pw.as_deref() == Some("selftest-edit") {
                        let sql = s.browse_sql(f);
                        let r = s.run(&sql).unwrap();
                        let first = r.cols[0].clone();
                        let vals: Vec<String> = r.kinds.iter().map(|k| match k {0=>"ZZ".to_string(),1=>"1".to_string(),_=>String::new()}).collect(); println!("add: {:?}", s.odbc_insert(f, &r.cols, &r.kinds, &vals)); let _ = &first;
                        let r2 = s.run(&sql).unwrap();
                        println!("rows {} -> {}", r.rows.len(), r2.rows.len());
                        let last = r2.rows.iter().rev().find(|x| x[0] == "ZZ").cloned().unwrap_or(r2.rows[0].clone());
                        println!("update: {:?}", s.odbc_update(f, &r2.cols, &r2.kinds, &last, 0, "ZZTEST"));
                        let r3 = s.run(&sql).unwrap();
                        println!("has ZZTEST: {}", r3.rows.iter().any(|x| x[0] == "ZZTEST"));
                        let z = r3.rows.iter().find(|x| x[0] == "ZZTEST").cloned().unwrap_or(last);
                        println!("delete: {:?}", s.odbc_delete(f, &r3.cols, &r3.kinds, &z));
                        println!("kinds {:?}", &r3.kinds[..6.min(r3.kinds.len())]);
                    }
                    let sql = s.browse_sql(f);
                    match s.run(&sql) {
                        Ok(r) => println!("{}: {} cols, {} rows; first row {:?}", f, r.cols.len(), r.rows.len(), r.rows.first()),
                        Err(e) => println!("browse ERR {e}"),
                    }
                }
            }
            Err(e) => println!("ERR {e}"),
        }
        return Ok(());
    }
    let shot = args.iter().position(|a| a == "--screenshot").and_then(|i| args.get(i + 1).cloned());
    let mut vp = egui::ViewportBuilder::default().with_inner_size([1280.0, 760.0]).with_title("DB Manager -R");
    if shot.is_some() {
        vp = vp.with_active(false);
        #[cfg(windows)]
        { vp = vp.with_window_level(egui::WindowLevel::AlwaysOnBottom); }
    }
    let opts = eframe::NativeOptions { viewport: vp, ..Default::default() };
    #[cfg(target_os = "macos")]
    let opts = if shot.is_some() {
        eframe::NativeOptions {
            event_loop_builder: Some(Box::new(|builder| {
                use winit::platform::macos::EventLoopBuilderExtMacOS;
                builder.with_activate_ignoring_other_apps(false);
            })),
            ..opts
        }
    } else { opts };
    eframe::run_native("DB Manager -R", opts, Box::new(move |_cc| Ok(Box::new(App::new(shot.clone())))))
}





fn theme_file() -> Option<std::path::PathBuf> {
    let mut p = config_dir()?;
    std::fs::create_dir_all(&p).ok()?;
    p.push("theme.txt");
    Some(p)
}

fn load_theme() -> egui::ThemePreference {
    match theme_file().and_then(|p| std::fs::read_to_string(p).ok()).as_deref().map(str::trim) {
        Some("light") => egui::ThemePreference::Light,
        Some("dark") => egui::ThemePreference::Dark,
        _ => egui::ThemePreference::Light,
    }
}

fn save_theme(t: egui::ThemePreference) {
    if let Some(p) = theme_file() {
        let _ = std::fs::write(p, match t {
            egui::ThemePreference::Light => "light",
            egui::ThemePreference::Dark => "dark",
            _ => "system",
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tsv_roundtrip_and_xlsx() {
        let g = parse_tsv("a\tb\r\n1\t\"x\ty\"\r\n2\t3");
        assert_eq!(g, vec![vec!["a", "b"], vec!["1", "x\ty"], vec!["2", "3"]]);
        let p = std::env::temp_dir().join("db4_test.xlsx");
        write_xlsx(&p, "t", &["a".into(), "b".into()], &[vec!["1".into(), "x".into()]]).unwrap();
        assert!(std::fs::metadata(&p).unwrap().len() > 1000);
    }
}
