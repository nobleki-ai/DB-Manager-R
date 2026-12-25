//! The window: state, connections, dialogs, designer, SQL editor, grid, menus, tools, compare, diagram and demo.
pub(crate) mod activity_ui;
pub(crate) mod chart_ui;
pub(crate) mod compare_data;
pub(crate) mod compare_ui;
pub(crate) mod conn_ui;
pub(crate) mod demo;
pub(crate) mod detail_ui;
pub(crate) mod designer;
pub(crate) mod diagram;
pub(crate) mod dialogs;
pub(crate) mod grid;
pub(crate) mod menus;
pub(crate) mod script_out;
pub(crate) mod security_ui;
pub(crate) mod sql_ui;
pub(crate) mod state;
pub(crate) mod tools_ui;

pub(crate) use grid::*;
pub(crate) use state::*;
