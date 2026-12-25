//! Schema diagram.

use crate::*;

impl App {
    pub(crate) fn open_diagram(&mut self) {
        let Some(s) = self.session.as_mut() else {
            self.status = "Connect to a database first.".into();
            return;
        };
        match tools::load_diagram(s) {
            Ok((d, l)) => {
                self.diagram = d;
                self.links = l;
                self.show_diagram = true;
            }
            Err(e) => self.status = format!("Diagram failed: {e}"),
        }
    }

}
