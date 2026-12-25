//! The production guard: environment of a connection, always-read-only, and the typed unlock.
use crate::danger;
use crate::split::Stmt;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Env {
    #[default]
    Development,
    Test,
    Production,
}

impl Env {
    pub fn from_u8(n: u8) -> Env { match n { 1 => Env::Test, 2 => Env::Production, _ => Env::Development } }
}

#[derive(Clone, Debug, Default)]
pub struct Guard {
    pub env: Env,
    pub always_read_only: bool,
    /// unlocked for this session by typing the database name
    pub unlocked: bool,
}

impl Guard {
    pub fn is_prod(&self) -> bool { self.env == Env::Production }
    /// Edit mode and changing statements are blocked
    pub fn locked(&self) -> bool { self.is_prod() && self.always_read_only && !self.unlocked }
    /// Review before saving is always on for grid edits
    pub fn review_forced(&self) -> bool { self.is_prod() }
    /// Unlock only when the exact database name was typed.
    pub fn try_unlock(&mut self, typed: &str, db_name: &str) -> bool {
        if !db_name.is_empty() && typed.trim() == db_name { self.unlocked = true; true } else { false }
    }
    /// The changing statements that are blocked on a locked connection.
    pub fn blocked_statements(&self, stmts: &[Stmt], eng: u8) -> Vec<(usize, String)> {
        if self.locked() { danger::changing(stmts, eng) } else { vec![] }
    }
}

/// Everything that can change a database outside the SQL editor.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    AddColumn,
    RenameColumn,
    DropColumn,
    CreateIndex,
    DropIndex,
    CopyAppend,
    CopyReplace,
    Restore,
    Compact,
    Statistics,
    Reindex,
    /// explorer actions (the table list has none yet; the rule is ready for them)
    #[allow(dead_code)]
    TableDrop,
    #[allow(dead_code)]
    TableRename,
    #[allow(dead_code)]
    TableEmpty,
    /// Data compare: apply the sync script to the target table
    ApplySync,
    /// Run a script file
    RunScriptFile,
    /// Copy a whole database into this one
    CopyDatabase,
    /// Import: empty the table first, or update rows by key
    ImportReplace,
    ImportUpsert,
}

/// What a change needs before it may run.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Gate {
    /// go ahead (Development / Test keep the confirmations they already had)
    Allow,
    /// always-read-only Production connection that is not unlocked
    Blocked,
    /// Production: a yes / no confirmation
    YesNo,
    /// Production: this name must be typed
    TypeName(String),
}

impl Guard {
    /// `object`: the column, index or table the change is about; `db_name`: the database (for Restore).
    pub fn gate(&self, a: Action, object: &str, db_name: &str) -> Gate {
        if !self.is_prod() { return Gate::Allow; }
        if self.locked() { return Gate::Blocked; }
        match a {
            Action::CopyAppend => Gate::Allow,
            Action::Restore | Action::CopyDatabase | Action::RunScriptFile => Gate::TypeName(db_name.to_string()),
            Action::Compact | Action::Statistics | Action::Reindex => Gate::YesNo,
            _ => Gate::TypeName(object.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::split::split;

    #[test]
    fn always_read_only_blocks_edit_and_changing_statements() {
        let mut g = Guard { env: Env::Production, always_read_only: true, unlocked: false };
        assert!(g.locked() && g.review_forced());
        let s = split("SELECT 1; UPDATE t SET a = 1 WHERE id = 2; DELETE FROM t WHERE id = 3;", 0);
        let b = g.blocked_statements(&s, 0);
        assert_eq!(b.iter().map(|x| x.0).collect::<Vec<_>>(), vec![1, 1]);
        assert!(g.blocked_statements(&split("SELECT * FROM t", 0), 0).is_empty());
        // other environments and an unchecked box never lock
        assert!(!Guard { env: Env::Test, always_read_only: true, unlocked: false }.locked());
        assert!(!Guard { env: Env::Production, always_read_only: false, unlocked: false }.locked());
        assert!(Guard { env: Env::Production, always_read_only: false, unlocked: false }.review_forced());
        assert!(!Guard::default().review_forced());
        // unlocking needs the exact database name
        assert!(!g.try_unlock("master_db", "Master_DB"));
        assert!(!g.try_unlock("", ""));
        assert!(g.locked());
        assert!(g.try_unlock("  Master_DB ", "Master_DB"));
        assert!(!g.locked());
        assert!(g.blocked_statements(&s, 0).is_empty());
    }

    const ALL: [Action; 19] = [Action::ApplySync, Action::RunScriptFile, Action::CopyDatabase, Action::ImportReplace, Action::ImportUpsert, Action::AddColumn, Action::RenameColumn, Action::DropColumn, Action::CreateIndex, Action::DropIndex, Action::CopyAppend, Action::CopyReplace, Action::Restore, Action::Compact, Action::Statistics, Action::Reindex, Action::TableDrop, Action::TableRename, Action::TableEmpty];

    #[test]
    fn locked_production_refuses_every_change_path() {
        let g = Guard { env: Env::Production, always_read_only: true, unlocked: false };
        for a in ALL { assert_eq!(g.gate(a, "orders", "Sales"), Gate::Blocked, "{a:?}"); }
    }

    #[test]
    fn unlocked_or_open_production_needs_the_typed_name_or_a_confirm() {
        for g in [Guard { env: Env::Production, always_read_only: true, unlocked: true }, Guard { env: Env::Production, always_read_only: false, unlocked: false }] {
            assert_eq!(g.gate(Action::DropColumn, "price", "Sales"), Gate::TypeName("price".into()));
            assert_eq!(g.gate(Action::RenameColumn, "price", "Sales"), Gate::TypeName("price".into()));
            assert_eq!(g.gate(Action::AddColumn, "orders", "Sales"), Gate::TypeName("orders".into()));
            assert_eq!(g.gate(Action::CreateIndex, "orders", "Sales"), Gate::TypeName("orders".into()));
            assert_eq!(g.gate(Action::DropIndex, "orders", "Sales"), Gate::TypeName("orders".into()));
            assert_eq!(g.gate(Action::CopyReplace, "target_t", "Sales"), Gate::TypeName("target_t".into()));
            assert_eq!(g.gate(Action::CopyAppend, "target_t", "Sales"), Gate::Allow);
            assert_eq!(g.gate(Action::Restore, "", "Sales"), Gate::TypeName("Sales".into()));
            assert_eq!(g.gate(Action::ApplySync, "orders", "Sales"), Gate::TypeName("orders".into()));
            assert_eq!(g.gate(Action::ImportReplace, "orders", "Sales"), Gate::TypeName("orders".into()));
            assert_eq!(g.gate(Action::ImportUpsert, "orders", "Sales"), Gate::TypeName("orders".into()));
            assert_eq!(g.gate(Action::CopyDatabase, "orders", "Sales"), Gate::TypeName("Sales".into()));
            assert_eq!(g.gate(Action::RunScriptFile, "x.sql", "Sales"), Gate::TypeName("Sales".into()));
            for a in [Action::Compact, Action::Statistics, Action::Reindex] { assert_eq!(g.gate(a, "", "Sales"), Gate::YesNo); }
            for a in [Action::TableDrop, Action::TableRename, Action::TableEmpty] { assert_eq!(g.gate(a, "orders", "Sales"), Gate::TypeName("orders".into())); }
        }
    }

    #[test]
    fn development_and_test_are_unchanged() {
        for env in [Env::Development, Env::Test] {
            for ro in [false, true] {
                let g = Guard { env, always_read_only: ro, unlocked: false };
                for a in ALL { assert_eq!(g.gate(a, "x", "db"), Gate::Allow, "{env:?} {a:?}"); }
            }
        }
    }
}
