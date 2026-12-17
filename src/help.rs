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
            "Tables load 500 rows per page. Previous/Next at the bottom change pages; later server/Access pages need a primary key. Sorting, search, filters, bulk edits, profiles and export operate on the loaded page, not the whole table. Custom SQL can load up to 200,000 displayed rows; use LIMIT for large PostgreSQL queries.",
            "Made a mistake? Press Ctrl+Z (or the Undo edit button) to take back the last cell edit. A Replace all is undone in one step.",
            "Tabs: each table opens in its own tab. Use + for a blank SQL tab.",
        ],
    },
    Topic {
        title: "Sorting, filtering, find and replace",
        image: Some(("find", "Find and replace with matches highlighted in the grid.")),
        body: &[
            "Click a column title to sort ascending, again for descending, and a third time to remove the sort.",
            "Type in the small filter box under a column title to show only rows whose value contains the text. The Search box above the table looks in all columns.",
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
            "Run and table browsing work in the background. Cancel requests interruption; it cannot undo already committed statements. Check server state before retrying writes. SQL Server times out after 60 seconds. Access requests a 30-second driver timeout and has no immediate cancellation button.",
            "Commit or roll back SQL transactions before leaving the connection. SQLite navigation and close warnings track open transactions; server transaction state is not yet tracked. Access/SQL Server use a new connection per Run, so transaction scripts must be submitted together.",
        ],
    },
    Topic {
        title: "Import and export",
        image: None,
        body: &[
            "Export: Export rows saves the rows shown (after search and filters) as Excel, CSV or JSON. Export selected saves only the rows you ticked.",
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
            "Encrypted databases stay in memory, without decrypted working files. Committed changes are encrypted and atomically saved. Uncommitted transactions stay in memory. A lock symbol marks encrypted files. Only 4096-byte pages with 80 reserved bytes are supported; incompatible conversions stop without overwriting the original.",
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
            "Column profile: right-click a column title > Profile this column. It shows how many values are empty or blank, how many are distinct, the smallest and largest value, the average (for numbers) and the ten most common values with bars.",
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
