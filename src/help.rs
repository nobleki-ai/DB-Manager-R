//! Built-in help documentation with screenshots.
use crate::App;
use eframe::egui;

const IMGS: &[(&str, &[u8])] = &[
    ("main", include_bytes!("../assets/help/main.png")),
    ("connect", include_bytes!("../assets/help/connect.png")),
    ("edit", include_bytes!("../assets/help/edit.png")),
    ("find", include_bytes!("../assets/help/find.png")),
    ("sqlhist", include_bytes!("../assets/help/sqlhist.png")),
    ("design", include_bytes!("../assets/help/design.png")),
    ("compare", include_bytes!("../assets/help/compare.png")),
    ("copy", include_bytes!("../assets/help/copy.png")),
    ("diagram", include_bytes!("../assets/help/diagram.png")),
    ("health", include_bytes!("../assets/help/health.png")),
    ("encrypt", include_bytes!("../assets/help/encrypt.png")),
    ("export", include_bytes!("../assets/help/export.png")),
    ("detail", include_bytes!("../assets/help/detail.png")),
    ("chart", include_bytes!("../assets/help/chart.png")),
    ("activity", include_bytes!("../assets/help/activity.png")),
    ("saved", include_bytes!("../assets/help/saved.png")),
    ("cmpdata", include_bytes!("../assets/help/cmpdata.png")),
    ("scriptout", include_bytes!("../assets/help/scriptout.png")),
    ("script", include_bytes!("../assets/help/script.png")),
    ("guard", include_bytes!("../assets/help/guard.png")),
];

struct Topic {
    title: &'static str,
    image: Option<(&'static str, &'static str)>, // (file key, caption)
    body: &'static [&'static str],
}

const TOPICS: &[Topic] = &[
    Topic {
        title: "Getting started",
        image: Some(("main", "The main window: connection list on the left, tabs, SQL editor and results in the middle, row detail on the right.")),
        body: &[
            "DB Manager -R opens and edits SQLite, Microsoft Access, SQL Server, MySQL / MariaDB and PostgreSQL databases, plus CSV and Excel files, including password-protected SQLite files.",
            "Open a database with the buttons on the toolbar or the File menu. Every database you open is added to the connection list on the left, grouped by type, and is remembered for next time.",
            "Click a table in the list to view it. The arrow next to a table shows its columns and types.",
            "At the bottom, the status bar shows the connection, the open table, how many rows are shown, how long the last query took, and the text-size slider.",
        ],
    },
    Topic {
        title: "Connecting to a database",
        image: Some(("connect", "The SQL Server connection window.")),
        body: &[
            "SQLite: choose Open SQLite and pick the file. If the file is encrypted, you are asked for its password. New SQLite creates an empty database (with an optional password).",
            "Access: choose Access, pick the .mdb or .accdb file and type its password if it has one. This uses the Microsoft Access driver installed on your PC.",
            "SQL Server: choose SQL Server, type the server (for example localhost,1433), the database name, and either use Windows login or a user name and password. Named instances written as host\\instance are not supported; use host,port instead.",
            "MySQL / MariaDB and PostgreSQL: enter the server (host or host:port), database, user and password. Verified TLS is on by default. SQL Server also requests encryption and verifies certificates. Do not disable TLS or enable SQL Server's unsafe certificate bypass on untrusted networks. These use built-in drivers.",
            "For Access driver problems, Tools > Access driver diagnostic shows the available drivers and the app bitness. Driver and app bitness must match.",
            "CSV / Excel: choose CSV / Excel and pick one or more files. Each CSV file (or Excel sheet) becomes a table you can browse, sort, filter and query with SQL. The first row is used as column names. Changes stay in memory; use Export rows to save, or copy the table into a SQLite file.",
            "Click a database in the connection list to switch to it. Passwords for SQL Server, Access, MySQL and PostgreSQL are never saved.",
        ],
    },
    Topic {
        title: "Browsing and editing data",
        image: Some(("edit", "A table opened for editing, with the row detail form on the right.")),
        body: &[
            "A plain click on a table opens it read-only, so nothing is changed by accident. Right-click the table and choose Edit to change data.",
            "In edit mode, double-click a cell, type the new value and press Enter. Use Add row to insert a row and the x at the end of a row to delete it.",
            "Click any cell to see the whole row in the Row detail panel. In edit mode you can change several fields there and press Save changes.",
            "Duplicate copies the ticked rows (or the clicked row) as new rows; key columns get new values automatically. Set column... gives one column the same value in all ticked rows (or all rows shown) in one step.",
            "Review before saving: edits stay orange until Apply all. Apply stops at the first failure and keeps unattempted edits; earlier successful changes remain applied. Remove the last edit first, or Discard all. Apply/discard pending edits and finish the active cell before changing tabs or connections.",
            "Server and Access grid edits/deletes require a primary key. SQLite single-row changes stop if the identity matches more than one row. Use explicit SQL when the grid cannot safely identify a row.",
            "Tables load 500 rows per page. The status bar shows where you are (for example Rows 1-500 of 12,345) and Previous / Next move by keys, so rows added or deleted by other users do not skip or repeat. Type a number in the page box and press Go to jump; the status then says the position may shift. Tables without a primary key use position paging and say so. Sorting, search, filters, the column profile and export cover the whole table. Set column for many rows, delete selected, duplicate and Find and replace apply to the loaded page only. Custom SQL can show up to 200,000 rows.",
            "Made a mistake? Press Ctrl+Z (or the Undo edit button) to take back the last cell edit. A Replace all is undone in one step.",
            "Tabs: each table opens in its own tab. Use + for a blank SQL tab.",
        ],
    },
    Topic {
        title: "Sorting, filtering, find and replace",
        image: Some(("find", "Find and replace with matches highlighted in the grid.")),
        body: &[
            "Click a column title to sort the whole table ascending, again for descending, and a third time to remove the sort. Shift+click adds a second or third sort column; empty values always sort last.",
            "Type in the small filter box under a column title and press Enter to filter the whole table. Plain text matches anywhere in the value. You can also use =value, >value, <value, >=value, <=value, <>value, is empty, not empty, and a*b wildcards. Numbers and dates compare as numbers and dates. The Search box above the table looks in every text column of the whole table. What you type is sent as a parameter, so quotes and symbols are just text.",
            "Ctrl+F opens Find and replace. Matching cells are highlighted. Replace all changes every match in the open table (edit mode is required) and can be undone with Ctrl+Z.",
        ],
    },
    Topic {
        title: "SQL editor, history and snippets",
        image: Some(("sqlhist", "The history and snippets window.")),
        body: &[
            "Type SQL in the editor and press Run (F5). The editor colours your SQL: keywords in bold blue, functions and table names in bold teal / green, text in brown, numbers in purple and comments in grey. While you type, a suggestion list opens under the cursor: fields of the tables you have open or mention in the query (green), table names (blue) and SQL words (grey). Use Up / Down to choose, Tab or Enter to insert, Esc to close. Type a table name or alias and a dot (for example c.) to see only that table's fields. Click a suggestion to complete the word.",
            "Format (or Ctrl+Shift+F) tidies the query: keywords in capitals, one clause per line, the column list and AND / OR conditions indented.",
            "Drag the line under the editor to make it taller or shorter, or use Hide editor to give all the room to the results.",
            "Every query you run is remembered. Open History / Snippets to run an old query again, or save the SQL as a named snippet. Do not put passwords or secrets in SQL history.",
            "Run and table browsing work in the background. Cancel requests interruption; it cannot undo already committed statements. Check server state before retrying writes. SQL Server times out after 60 seconds. Access has no driver timeout and no immediate cancellation.",
            "Commit or roll back SQL transactions before leaving the connection. SQLite navigation and close warnings track open transactions; server transaction state is not yet tracked. Access/SQL Server use a new connection per Run, so transaction scripts must be submitted together.",
        ],
    },
    Topic {
        title: "Run selection, Messages and results",
        image: Some(("script", "Run with several statements: Messages under the grid and Result 1 / Result 2 tabs.")),
        body: &[
            "Run (F5) runs the text you selected in the editor, or the whole editor when nothing is selected. Ctrl+Enter runs only the statement under the cursor; it is highlighted (selected) before it runs.",
            "Statements are split at semicolons that are not inside text, quoted names or comments. PostgreSQL $$ bodies stay whole, SQL Server GO lines separate batches, MySQL DELIMITER lines change the separator, and CREATE PROCEDURE / FUNCTION / TRIGGER bodies (BEGIN ... END) stay as one statement.",
            "Under the grid, Messages lists each statement: its line, the time it took, the rows returned or changed, and any error text. When several statements return rows you get Result 1, Result 2 ... tabs.",
            "Stop at first error (on by default) stops the script at a failing statement and moves the editor cursor to its line. Turn it off to run the rest.",
        ],
    },
    Topic {
        title: "Auto-commit, Commit and Rollback",
        image: Some(("script", "Auto-commit off: the amber badge shows the open transaction.")),
        body: &[
            "Every query tab on Access, SQL Server, MySQL / MariaDB and PostgreSQL has its own connection for as long as the tab is open, so BEGIN ... COMMIT works across several runs. Table browsing and grid edits use other connections and never run inside the tab's transaction. SQLite tabs share the open database connection.",
            "Auto-commit (on by default) commits every statement. Turn it off and a transaction starts before the first changing statement; use Commit or Rollback. You can also type BEGIN / BEGIN TRAN / START TRANSACTION, COMMIT and ROLLBACK yourself; Access maps them to its connection setting.",
            "The amber badge next to Run shows the open transaction, its statements and minutes. After 10 minutes it reminds you that open transactions hold locks for other users.",
            "Changing connection, closing the tab, Disconnect or closing the app asks Commit, Roll back or Cancel while a transaction is open.",
            "If the connection is lost during a transaction the server rolls it back; the app says so and shows the state as unknown until the next successful Run. Cancelling on SQL Server closes the session (the server rolls back); on PostgreSQL and MySQL the session stays, and PostgreSQL then needs Rollback. The app reconnects by itself only when no transaction is open.",
        ],
    },
    Topic {
        title: "Production guard",
        image: Some(("guard", "Typing the table name to confirm a DELETE without WHERE on a Production connection.")),
        body: &[
            "Right-click a connection in the left list and choose its Environment: Development, Test or Production. Production shows a red PRODUCTION label in the connection bar and on the tabs and keeps Review before saving on.",
            "Production can also be Always read-only: Edit mode and statements that change data are blocked until you choose Unlock for this session and type the database name exactly.",
            "Before a script runs, each statement is checked (comments and text are ignored). UPDATE or DELETE without WHERE asks for confirmation on every environment, and on Production you must type the table name. DROP, TRUNCATE and ALTER ... DROP ask for confirmation, and on Production you must type the object name. The dialog lists the statements and their line numbers.",
            "On Production, UPDATE or DELETE with a WHERE first shows how many rows it will change, from a SELECT COUNT(*) with the same WHERE. When the statement is too complex to rewrite safely (joins, LIMIT, RETURNING ...), the count is skipped and the dialog says so.",
            "The warnings for Development and Test can be switched off in the Messages bar (Warn on risky statements). Production checks cannot be turned off.",
        ],
    },
    Topic {
        title: "Row detail",
        image: Some(("detail", "The Fields list: show or hide a field, move it up or down.")),
        body: &[
            "Click a row in the grid to see its fields in the Row detail pane on the right. Up and Down arrow keys (and PgUp / PgDn) move to the previous and next row when no text box has the keyboard; the pane follows.",
            "Fields (next to the close button) opens a list of all columns. The box next to a name shows or hides that field; the ^ and v buttons move it up or down. Select a line and press Alt+Up or Alt+Down to move it, and Space to show or hide it. Show all, Hide all except key and Reset order are at the bottom; Done goes back to the fields. The search box filters the list for wide tables.",
            "The pane title is the first field that is shown. Short fields still sit side by side in the new order. A grey line at the bottom says how many fields are hidden; click it to open the list.",
            "The choice is remembered for each table of each connection by column names (new columns appear at the end, shown; removed columns are forgotten). Results of your own SQL share one layout for the same column list. Tick Same as grid to follow the columns hidden in the grid instead; the order is still kept here. Hiding in the pane never hides grid columns.",
            "Save changes saves only the fields that are shown; if you typed in a field and then hid it, the pane says Hidden fields are not edited and keeps your typing. Copy row copies the shown fields in the pane order (right-click it for Copy with hidden fields). Export row asks whether to Include hidden fields.",
        ],
    },
    Topic {
        title: "Compare data",
        image: Some(("cmpdata", "Two tables compared: counts, the changed cells, and the sync choices.")),
        body: &[
            "Tools > Compare data... compares a table (or a SQL query) of the open connection with a table of the same connection, another connection or a SQLite file, row by row. Rows are matched by key columns (the source table's primary key unless you type others) and the columns with the same names are compared; you can name the columns.",
            "Both sides are read sorted by the key and walked once, so tables with millions of rows do not need to fit in memory. Numeric keys work everywhere; a text key must sort the same way on both sides, otherwise the compare stops and says so.",
            "Options: ignore case, trim spaces, treat empty text as NULL, a number tolerance (for example 0.005) and dates compared to the second. The result shows counts for same, different, only in source and only in target, a list per group with the changed cells highlighted (source -> target), a column filter, and Export differences to Excel, CSV or JSON.",
            "Make the target match the source: tick INSERT for rows only in the source, UPDATE (only the changed columns) for different rows and DELETE for rows only in the target. Show script displays the statements in the target's own SQL dialect (SQL Server inserts are wrapped in SET IDENTITY_INSERT ON and OFF), Save .sql saves them, and Apply now runs them in one transaction on the target; if one fails everything is rolled back. After Apply the tables are compared again. On a Production target Apply now asks you to type the target table name, and an always-read-only target is blocked.",
            "A target in an encrypted SQLite file can be compared (it is read from a memory copy) but not changed this way: save the script and run it on the open database.",
        ],
    },
    Topic {
        title: "Script out and Run script file",
        image: Some(("scriptout", "Script database: choose schema, data or both, and the tables.")),
        body: &[
            "Right-click a table > Script..., or Tools > Script database..., writes a script to a .sql file. Choose Schema, Data or Both and which tables to include; views, procedures, functions and triggers are included when ticked. Add DROP ... IF EXISTS makes the script runnable twice, and SQL Server scripts can use GO between batches.",
            "Tables come in dependency order: a table after the tables its foreign keys point to. A cycle of foreign keys is reported in the script and in the message; self-referencing keys are fine. Data is written as multi-row INSERT statements (500 rows each) with the right literals for the engine (binary as X'..', 0x.. or a hex string, text with escaped quotes, NULL), streamed to a temporary file with progress and Cancel; the file appears only when it is finished.",
            "SQLite and MySQL scripts use the engine's own CREATE statements; PostgreSQL, SQL Server and Access are built from their catalogs (Access: tables and column types only, because the driver reports no keys or indexes).",
            "Tools > Run script file... runs a .sql file through the normal Run path: statements are split (strings, comments, dollar-quoted bodies, GO and DELIMITER lines), shown in the Messages area with Stop at first error, and checked by the production guard; on a Production connection you also type the database name first.",
        ],
    },
    Topic {
        title: "Named instances and Windows login",
        image: Some(("connect", "The SQL Server connection window.")),
        body: &[
            "In the SQL Server window, write the server as host,port (for example localhost,1433) or as host\\INSTANCE (for example PC01\\SQLEXPRESS). For an instance name the program asks the SQL Server Browser service (UDP port 1434) which TCP port the instance uses, then connects to that port.",
            "If the Browser does not answer in 2 seconds you are told to start the SQL Server Browser service or to enter host,port. If the instance does not listen on TCP/IP you are told to enable it in SQL Server Configuration Manager.",
            "On Windows, tick Windows authentication to sign in with your Windows account; the user and password boxes disappear. This option is not offered on Linux and macOS.",
        ],
    },
    Topic {
        title: "Remember passwords",
        image: Some(("saved", "Window > Saved passwords.")),
        body: &[
            "Remembering passwords is off until you tick Remember password on this computer in a MySQL, PostgreSQL or encrypted SQLite window. The password is then stored only in the system's secure store (Windows Credential Manager, macOS Keychain, or the Linux kernel keyring), under the name DB Manager -R/<connection>. It is never written to a settings file or a log. SQL Server connections are not remembered (use Windows authentication).",
            "Window > Saved passwords lists the connections that have one, with Forget and Forget all. You can also turn the whole feature off, for example on a shared PC: then nothing is saved or used and the tick is greyed out. If the system has no working secure store the tick is greyed out with the reason.",
            "A Production connection asks once per session before it uses a remembered password; this can be switched off in the same window.",
        ],
    },
    Topic {
        title: "Activity monitor",
        image: Some(("activity", "Sessions with the blocking chain; session 12 blocks 14, which blocks 19.")),
        body: &[
            "Tools > Activity... shows the sessions of a SQL Server, PostgreSQL or MySQL / MariaDB server and refreshes every 2, 5 or 10 seconds (Pause stops it). Columns: session id, user, host and program, database, state, seconds running, wait type and the current SQL (first 200 characters; click a session for the full text).",
            "Sessions that wait for another one are shown beneath it, so a blocking chain reads as a tree; the head blocker (it blocks others and waits for nobody) is highlighted.",
            "Cancel query stops the running statement (PostgreSQL pg_cancel_backend, MySQL KILL QUERY). SQL Server has no such statement: Cancel query there ends the whole session and says so. End session closes the connection and rolls back its open transaction. Both always ask for confirmation, on a Production connection you must type the session id, and an always-read-only connection is blocked. The monitor's own session is never offered.",
            "If you lack the permission to see other sessions (VIEW SERVER STATE on SQL Server, pg_read_all_stats on PostgreSQL, PROCESS on MySQL) you see only what is visible, with a note naming the permission. The monitor uses its own connection and stops refreshing when you close the window.",
        ],
    },
    Topic {
        title: "Charts",
        image: Some(("chart", "A bar chart of the loaded rows.")),
        body: &[
            "The Chart button above the grid draws the loaded rows as a bar, stacked bar, line, area, pie or scatter chart. Pick the X column, one or more Y columns and, if you like, a Group by column that makes one series per value. When X repeats the values are summed, counted, averaged or reduced to the smallest or largest. Dates on X can be grouped by day, week, month or year. Sort by X or by value, and show only the top N with the rest added up as Other.",
            "Chart all rows runs the query again with GROUP BY in the database, so tables too big to load can be charted; the note above the chart says whether the loaded rows or the database's grouping was used (Use loaded rows goes back).",
            "Save PNG... and Copy picture take a picture of the chart. Save with query stores the chart settings as a comment line in front of the SQL in History / Snippets; running that entry later draws the chart again.",
        ],
    },
    Topic {
        title: "Import and export",
        image: Some(("export", "Exporting every row with progress and a Cancel button.")),
        body: &[
            "Export: Export rows opens a dialog. Choose Loaded page, or All rows matching the current filters and sort (for a SQL result: Run the query again and export every row). Every-row export reads the database in batches, shows the rows written and the time, and can be cancelled; it writes a temporary file that replaces the target only when finished. Excel starts a new sheet every 1,048,575 rows; CSV can add a byte-order mark and use a comma, semicolon, tab or pipe; JSON is written row by row. Export selected saves only the rows you ticked.",
            "Copy rows / Copy selected put the data on the clipboard with headers so you can paste into Excel.",
            "Import: open a table for editing, then choose Import CSV / Excel and pick a file. The first line is used as column names when they match the table; otherwise columns are matched by position. Paste from Excel does the same from the clipboard.",
        ],
    },
    Topic {
        title: "Table designer",
        image: Some(("design", "Adding, renaming and dropping columns and indexes.")),
        body: &[
            "Open a table and choose Design table. You can add a column (name and type), rename or drop a column, and create or drop indexes.",
            "Dropping asks for confirmation first. Microsoft Access cannot rename a column with SQL, so that action is explained instead of run.",
        ],
    },
    Topic {
        title: "Encryption (SQLite)",
        image: Some(("encrypt", "Setting, changing or removing the password of an SQLite file.")),
        body: &[
            "Choose Encryption... on the toolbar to protect the open SQLite file with a password, change the password, or remove it.",
            "Encrypted databases stay in memory, without decrypted working files. A file larger than 500 MB asks before it opens, because it needs about three times its size in free memory. Committed changes are encrypted and atomically saved. Uncommitted transactions stay in memory. A lock symbol marks encrypted files. Only 4096-byte pages with 80 reserved bytes are supported; incompatible conversions stop without overwriting the original.",
            "If saving fails, further changes stop. Retry saving or save an encrypted recovery copy before closing. An edit already applied in memory will not be replayed. A detected external file change blocks overwriting it: save a recovery copy, close and reconcile. Use only one writer per encrypted file.",
            "Existing backups retain their old passwords, or remain plaintext if made before encryption. OS swap, crash dumps, clipboard and explicit exports may expose sensitive information; this pre-release build has not completed its security review.",
        ],
    },
    Topic {
        title: "Backup, restore, compare, copy table",
        image: Some(("compare", "Comparing two databases.")),
        body: &[
            "Tools > Backup database saves a dated copy of the open SQLite or Access file. For SQL Server it prepares a BACKUP command in the SQL box, because the server writes the backup.",
            "Tools > Restore from backup replaces the open file after asking, and stops if the previous database cannot first be saved with the ending .before_restore. SQLite backups include committed WAL changes; encrypted backups stay encrypted. Close other Access users before file backups/restores.",
            "Tools > Safety backup before first operation optionally creates a unique backup beside a SQLite/Access database once per connection. A backup failure stops the operation. Backups made before encrypting are still plaintext, so store them securely.",
            "Tools > Compare with another database lists tables, columns, row counts and differing rows between the open database and another one.",
            "Tools > Copy table to another database copies a table (structure and rows) into another database, which can be a different type, for example Access to SQLite.",
        ],
    },
    Topic {
        title: "Copying a table",
        image: Some(("copy", "Copy table window.")),
        body: &[
            "Choose the table, the destination (a known database, or an SQLite file that is created if it does not exist), and whether to create a new table, add rows to an existing one, or replace it.",
            "Column names and data are copied. Keys, indexes and default values are not.",
        ],
    },
    Topic {
        title: "Schema diagram",
        image: Some(("diagram", "Tables as boxes with arrows for links between them.")),
        body: &[
            "Tools > Schema diagram draws every table as a box with its columns. Drag a box by its title to rearrange.",
            "Solid arrows are real foreign keys. Dashed arrows are guesses from column names such as customer_id.",
        ],
    },
    Topic {
        title: "Database health",
        image: Some(("health", "Integrity check and size report.")),
        body: &[
            "Tools > Database health offers a size report, an integrity check, a check of links between tables, compact (VACUUM), update statistics and rebuild indexes. Which ones appear depends on the database type.",
            "Compact shows the file size before and after. Use Copy report to keep the result.",
        ],
    },
    Topic {
        title: "Keyboard shortcuts and tips",
        image: None,
        body: &[
            "F1: this help.   Ctrl+F: find and replace.   Ctrl+Z: undo the last cell edit.",
            "Ctrl + mouse wheel, Ctrl+Plus, Ctrl+Minus: change the text size. Ctrl+0: reset it.",
            "Ctrl+K: command palette. Type a table name or a command (Design table, Schema diagram, Backup...) and press Enter.",
            "Explain (SQL editor header) shows the plan the database will use for your query. Orange lines read a whole table; green lines use an index. Handy for finding queries that need an index.",
            "Colour tag: right-click a database in the left list and choose a colour (for example red for production). The colour shows as a strip at the very top of the window, on the connection name and in the list, so you always know where you are.",
            "Customize toolbar: right-click the table bar (or Window > Customize toolbar) to choose which buttons show and in what order.",
            "Column profile: right-click a column title > Profile this column. It runs over the whole table (with the current filters) and shows how many values are empty or blank, how many are distinct, the smallest and largest value, the average (for numbers) and the five most common values with bars.",
            "The left list can be made wider or narrower by dragging its right edge; long names wrap onto the next line instead of being cut off or squeezing the table. Databases show only their file name (hover to see the full path).",
            "Right-click a table in the list to open it for editing. Right-click a tab to pin it (pinned tabs cannot be closed by accident), duplicate it, move it, or close the other tabs.",
            "Right-click a column title to sort or hide the column. Active filters and hidden columns appear as small tags above the table; click a tag to remove it.",
            "Window menu > Row height switches between compact and comfortable rows. Numbers are right-aligned; negative numbers are red and zeros are grey.",
            "The Window menu switches between the light and dark colour themes.",
        ],
    },
];

impl App {
    fn help_texture(&mut self, ctx: &egui::Context, key: &'static str) -> Option<egui::TextureHandle> {
        if let Some(t) = self.help_tex.get(key) {
            return Some(t.clone());
        }
        let bytes = IMGS.iter().find(|(k, _)| *k == key)?.1;
        let img = image::load_from_memory(bytes).ok()?;
        let img = img.resize(1000, 1000, image::imageops::FilterType::Triangle).to_rgba8();
        let (w, h) = (img.width() as usize, img.height() as usize);
        let ci = egui::ColorImage::from_rgba_unmultiplied([w, h], img.as_raw());
        let tex = ctx.load_texture(format!("help_{key}"), ci, egui::TextureOptions::LINEAR);
        self.help_tex.insert(key, tex.clone());
        Some(tex)
    }

    pub fn help_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let topic = self.help_topic.min(TOPICS.len() - 1);
        let tex = TOPICS[topic].image.and_then(|(k, _)| self.help_texture(ctx, k));
        egui::Window::new("Help").open(&mut open).default_width(980.0).default_height(580.0).resizable(true).show(ctx, |ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(190.0);
                    egui::ScrollArea::vertical().id_salt("help_list").show(ui, |ui| {
                        for (i, t) in TOPICS.iter().enumerate() {
                            if ui.selectable_label(i == topic, t.title).clicked() {
                                self.help_topic = i;
                            }
                        }
                    });
                });
                ui.separator();
                let body_w = (ui.available_width() - 8.0).clamp(300.0, 760.0);
                ui.allocate_ui_with_layout(egui::vec2(body_w, 540.0), egui::Layout::top_down(egui::Align::LEFT), |ui| {
                ui.set_width(body_w);
                egui::ScrollArea::vertical().id_salt("help_body").auto_shrink([false, false]).max_height(540.0).show(ui, |ui| {
                    let t = &TOPICS[topic];
                    ui.heading(t.title);
                    ui.add_space(6.0);
                    for p in t.body {
                        ui.label(*p);
                        ui.add_space(4.0);
                    }
                    if let (Some(tex), Some((_, cap))) = (tex, t.image) {
                        ui.add_space(6.0);
                        let w = ui.available_width().min(680.0);
                        let size = tex.size_vec2();
                        let scale = w / size.x;
                        ui.add(egui::Image::new(&tex).fit_to_exact_size(size * scale).corner_radius(4.0));
                        ui.weak(cap);
                    }
                });
                });
            });
        });
        self.show_help = open;
    }
}
