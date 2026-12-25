//! Background work on its own connection: row counts, whole-table profiles and exports run
//! next to the main connection, so the window stays usable and nothing waits for the main session.
use crate::db::{Kind, Session};
use std::sync::{atomic::{AtomicBool, AtomicU64}, mpsc, Arc};
use std::time::Instant;

pub enum Msg<T> {
    Part(T),
    Done(Result<(), String>),
}

pub struct Job<T> {
    pub rx: mpsc::Receiver<Msg<T>>,
    pub cancel: Arc<AtomicBool>,
    pub progress: Arc<AtomicU64>,
    pub started: Instant,
}

impl<T> Job<T> {
    pub fn poll(&self) -> Vec<Msg<T>> {
        let mut v = vec![];
        while let Ok(m) = self.rx.try_recv() { v.push(m); }
        v
    }
}

fn wrap(s: &Session, kind: Kind) -> Session {
    Session { kind, label: s.label.clone(), net: s.net.clone(), files: vec![], backup_before_write: false, backup_created: false, save_error: None, saved_state: None }
}

/// A second, independent connection to the same database (read use only).
pub fn side_session(s: &mut Session) -> Result<Session, String> {
    let files_empty = s.files.is_empty();
    let net = s.net.clone();
    let kind = match &mut s.kind {
        Kind::Sqlite { conn, path, enc } => {
            let plain_file = enc.is_none() && files_empty && path.is_file();
            let c = if plain_file {
                rusqlite::Connection::open_with_flags(&*path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|e| e.to_string())?
            } else {
                let bytes = conn.serialize(rusqlite::MAIN_DB).map_err(|e| e.to_string())?;
                crate::db_safety::memory_database(&bytes)?
            };
            Kind::Sqlite { conn: c, path: ":memory:".into(), enc: None }
        }
        Kind::Odbc { cs, sqlserver } => Kind::Odbc { cs: cs.clone(), sqlserver: *sqlserver },
        Kind::Mysql { .. } | Kind::Pg { .. } => {
            let n = net.ok_or("No connection details to open a second connection.")?;
            return if matches!(s.kind, Kind::Mysql { .. }) { crate::net::open_mysql(&n) } else { crate::net::open_pg(&n) };
        }
    };
    Ok(wrap(s, kind))
}

pub fn spawn<T: Send + 'static>(
    side: Session,
    ctx: eframe::egui::Context,
    f: impl FnOnce(&mut Session, &AtomicBool, &AtomicU64, &mut dyn FnMut(T)) -> Result<(), String> + Send + 'static,
) -> Job<T> {
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let progress = Arc::new(AtomicU64::new(0));
    let (c2, p2) = (cancel.clone(), progress.clone());
    let spawned = std::thread::Builder::new().name("db-background".into()).spawn({
        let tx = tx.clone();
        let ctx = ctx.clone();
        move || {
            let mut s = side;
            let t2 = tx.clone();
            let c3 = ctx.clone();
            let r = f(&mut s, &c2, &p2, &mut |t| { let _ = t2.send(Msg::Part(t)); c3.request_repaint(); });
            let _ = tx.send(Msg::Done(r));
            ctx.request_repaint();
        }
    });
    if let Err(e) = spawned {
        let (tx2, rx2) = mpsc::channel();
        let _ = tx2.send(Msg::Done(Err(format!("Could not start the background task: {e}"))));
        return Job { rx: rx2, cancel, progress, started: Instant::now() };
    }
    Job { rx, cancel, progress, started: Instant::now() }
}
