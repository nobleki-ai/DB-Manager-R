//! Table designer actions.

use crate::*;

impl App {
    pub(crate) fn open_design(&mut self) {
        let Some(t) = self.browse_table.clone() else {
            self.status = "Open a table first (click it in the list), then choose Design table.".into();
            return;
        };
        self.design_table = t;
        self.new_col_type = match self.session.as_ref().map(|s| s.engine()) { Some(1) => "NVARCHAR(255)", Some(2) => "TEXT(255)", Some(3) => "VARCHAR(255)", _ => "TEXT" }.into();
        self.new_col_name.clear();
        self.rename_from.clear();
        self.rename_to.clear();
        self.idx_name.clear();
        self.idx_cols.clear();
        self.design_confirm = None;
        self.show_design = true;
        self.refresh_design();
    }

    pub(crate) fn refresh_design(&mut self) {
        let t = self.design_table.clone();
        let res = self.session.as_mut().map(|s| s.schema(&t));
        match res {
            Some(Ok((c, i))) => {
                self.design_cols = c;
                self.design_idx = i;
            }
            Some(Err(e)) => self.design_note = format!("Error: {e}"),
            None => {}
        }
    }

    pub(crate) fn design_exec(&mut self, sql: String) {
        let res = self.session.as_mut().map(|s| s.run(&sql));
        self.design_note = match res {
            Some(Ok(_)) => format!("Done: {sql}"),
            Some(Err(e)) => format!("Error: {e}"),
            None => "Not connected.".into(),
        };
        self.refresh_design();
        self.refresh_tables();
        self.undo.clear();
        self.col_cache.clear();
        let open: Vec<String> = self.expanded.iter().cloned().collect();
        for t in open {
            if let Some(Ok((c, _))) = self.session.as_mut().map(|s| s.schema(&t)) {
                self.col_cache.insert(t, c);
            }
        }
        let t = self.design_table.clone();
        if self.tables.contains(&t) {
            let edit = self.edit_mode;
            self.browse(&t);
            self.edit_mode = edit;
        }
    }

}
