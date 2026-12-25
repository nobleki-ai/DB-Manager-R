//! Schema compare.

use crate::*;

impl App {
    pub(crate) fn run_compare(&mut self) {
        let other = if !self.cmp_path.trim().is_empty() {
            let pw = if self.cmp_pw.is_empty() { None } else { Some(self.cmp_pw.as_str()) };
            Session::open_sqlite(std::path::Path::new(self.cmp_path.trim()), pw)
        } else if let Some(i) = self.cmp_other {
            Self::open_src(&self.conns[i].src, if self.cmp_pw.is_empty() { None } else { Some(self.cmp_pw.as_str()) })
        } else {
            Err("Choose the second database first.".into())
        };
        let mut b = match other {
            Ok(b) => b,
            Err(e) if e == "ENCRYPTED" => {
                self.cmp_report = vec!["The second database is encrypted: type its password and compare again.".into()];
                return;
            }
            Err(e) => {
                self.cmp_report = vec![format!("Could not open the second database: {e}")];
                return;
            }
        };
        let Some(a) = self.session.as_mut() else {
            self.cmp_report = vec!["Connect to the first database first.".into()];
            return;
        };
        let (na, nb) = (a.label.clone(), b.label.clone());
        self.cmp_report = tools::compare(a, &mut b, &na, &nb);
    }

}
