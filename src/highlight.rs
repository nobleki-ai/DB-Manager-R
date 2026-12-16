//! Colours for the SQL editor: bold coloured keywords, strings, numbers, comments, table names.
use eframe::egui::{self, text::{LayoutJob, TextFormat}, Color32, FontFamily, FontId};
use std::collections::HashSet;

pub fn job(text: &str, dark: bool, size: f32, tables: &HashSet<String>, bold_ready: bool) -> LayoutJob {
    let c = |r: u8, g: u8, b: u8| Color32::from_rgb(r, g, b);
    let (kw, st, num, com, func, tab, op, plain) = if dark {
        (c(110, 170, 255), c(230, 160, 90), c(200, 140, 230), c(130, 160, 130), c(90, 200, 200), c(120, 210, 150), c(170, 170, 170), c(225, 225, 225))
    } else {
        (c(0, 70, 170), c(170, 80, 0), c(130, 40, 160), c(100, 130, 100), c(0, 120, 120), c(0, 110, 60), c(100, 100, 100), c(25, 25, 25))
    };
    let regular = FontId::new(size, FontFamily::Monospace);
    let bold = if bold_ready { FontId::new(size, FontFamily::Name("mono_bold".into())) } else { regular.clone() };
    let mut job = LayoutJob::default();
    let chars: Vec<char> = text.chars().collect();
    let mut add = |s: String, font: &FontId, color: Color32, italics: bool| {
        job.append(&s, 0.0, TextFormat { font_id: font.clone(), color, italics, ..Default::default() });
    };
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '-' && chars.get(i + 1) == Some(&'-') {
            let st_i = i;
            while i < chars.len() && chars[i] != '\n' { i += 1; }
            add(chars[st_i..i].iter().collect(), &regular, com, true);
        } else if ch == '/' && chars.get(i + 1) == Some(&'*') {
            let st_i = i;
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') { i += 1; }
            i = (i + 2).min(chars.len());
            add(chars[st_i..i].iter().collect(), &regular, com, true);
        } else if ch == '\'' || ch == '"' || ch == '`' {
            let st_i = i;
            i += 1;
            while i < chars.len() && chars[i] != ch { i += 1; }
            i = (i + 1).min(chars.len());
            add(chars[st_i..i].iter().collect(), &regular, st, false);
        } else if ch.is_ascii_digit() {
            let st_i = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') { i += 1; }
            add(chars[st_i..i].iter().collect(), &regular, num, false);
        } else if ch.is_alphabetic() || ch == '_' {
            let st_i = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') { i += 1; }
            let w: String = chars[st_i..i].iter().collect();
            let up = w.to_uppercase();
            let mut j = i;
            while j < chars.len() && chars[j] == ' ' { j += 1; }
            if crate::sqlfmt::KEYWORDS.contains(&up.as_str()) {
                add(w, &bold, kw, false);
            } else if chars.get(j) == Some(&'(') {
                add(w, &bold, func, false);
            } else if tables.contains(&w.to_lowercase()) {
                add(w, &bold, tab, false);
            } else {
                add(w, &regular, plain, false);
            }
        } else if ch.is_whitespace() {
            let st_i = i;
            while i < chars.len() && chars[i].is_whitespace() { i += 1; }
            add(chars[st_i..i].iter().collect(), &regular, plain, false);
        } else {
            add(ch.to_string(), &regular, op, false);
            i += 1;
        }
    }
    job
}

/// Use Consolas (regular + bold) from the Windows fonts folder when it is there, so keywords can be bold.
pub fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let (reg, bld) = if cfg!(windows) {
        let dir = std::env::var_os("WINDIR").map(std::path::PathBuf::from).unwrap_or_else(|| "C:\\Windows".into()).join("Fonts");
        (std::fs::read(dir.join("consola.ttf")).ok(), std::fs::read(dir.join("consolab.ttf")).ok())
    } else {
        // common monospace fonts on Linux; macOS keeps the built-in font (keywords are coloured but not bold)
        let dirs = ["/usr/share/fonts/truetype/dejavu", "/usr/share/fonts/dejavu", "/usr/share/fonts/TTF"];
        let mut found = (None, None);
        for d in dirs {
            let r = std::fs::read(format!("{d}/DejaVuSansMono.ttf")).ok();
            let b = std::fs::read(format!("{d}/DejaVuSansMono-Bold.ttf")).ok();
            if r.is_some() && b.is_some() { found = (r, b); break; }
        }
        found
    };
    let mut bold_family: Vec<String> = fonts.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    if let (Some(r), Some(b)) = (reg, bld) {
        fonts.font_data.insert("consola".into(), std::sync::Arc::new(egui::FontData::from_owned(r)));
        fonts.font_data.insert("consolab".into(), std::sync::Arc::new(egui::FontData::from_owned(b)));
        fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "consola".into());
        bold_family = fonts.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
        bold_family.insert(0, "consolab".into());
    }
    fonts.families.insert(FontFamily::Name("mono_bold".into()), bold_family);
    ctx.set_fonts(fonts);
}
