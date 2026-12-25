//! Optional "remember password on this computer". The passwords live ONLY in the operating system's secure store
//! (Windows Credential Manager, macOS Keychain, the Linux kernel keyring); the settings files hold just the list
//! of connection names that have one, so they can be shown and forgotten.
use std::collections::HashSet;
use std::path::PathBuf;

pub const SERVICE: &str = "DB Manager -R";

pub trait SecretStore {
    /// Is there a working secure store on this computer? Err = the reason.
    fn probe(&self) -> Result<(), String>;
    fn get(&self, id: &str) -> Option<String>;
    fn set(&self, id: &str, secret: &str) -> Result<(), String>;
    fn delete(&self, id: &str) -> Result<(), String>;
}

/// The operating system's store through the keyring crate.
pub struct OsStore;

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
impl OsStore {
    fn entry(id: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(&format!("{SERVICE}/{id}"), "password").map_err(|e| e.to_string())
    }
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
impl SecretStore for OsStore {
    fn probe(&self) -> Result<(), String> {
        let e = Self::entry("probe")?;
        e.set_password("probe").map_err(|e| format!("the secure store did not accept a test entry ({e})"))?;
        let ok = e.get_password().map(|p| p == "probe").unwrap_or(false);
        let _ = e.delete_credential();
        if ok { Ok(()) } else { Err("the secure store could not read back a test entry".into()) }
    }
    fn get(&self, id: &str) -> Option<String> { Self::entry(id).ok()?.get_password().ok() }
    fn set(&self, id: &str, secret: &str) -> Result<(), String> { Self::entry(id)?.set_password(secret).map_err(|e| e.to_string()) }
    fn delete(&self, id: &str) -> Result<(), String> {
        match Self::entry(id)?.delete_credential() { Ok(()) | Err(keyring::Error::NoEntry) => Ok(()), Err(e) => Err(e.to_string()) }
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
impl SecretStore for OsStore {
    fn probe(&self) -> Result<(), String> { Err("this system has no supported secure store".into()) }
    fn get(&self, _: &str) -> Option<String> { None }
    fn set(&self, _: &str, _: &str) -> Result<(), String> { Err("no secure store".into()) }
    fn delete(&self, _: &str) -> Result<(), String> { Ok(()) }
}

/// An in-memory store (tests).
#[derive(Default)]
pub struct MemStore {
    pub map: std::sync::Mutex<std::collections::HashMap<String, String>>,
    pub broken: bool,
}

impl SecretStore for MemStore {
    fn probe(&self) -> Result<(), String> { if self.broken { Err("no keyring service is running".into()) } else { Ok(()) } }
    fn get(&self, id: &str) -> Option<String> { self.map.lock().ok()?.get(id).cloned() }
    fn set(&self, id: &str, s: &str) -> Result<(), String> {
        if self.broken { return Err("no keyring service is running".into()); }
        self.map.lock().map_err(|e| e.to_string())?.insert(id.to_string(), s.to_string());
        Ok(())
    }
    fn delete(&self, id: &str) -> Result<(), String> { self.map.lock().map_err(|e| e.to_string())?.remove(id); Ok(()) }
}

pub struct Vault {
    store: Box<dyn SecretStore>,
    meta: Option<PathBuf>,
    ids: Vec<String>,
    enabled: bool,
    probe: Option<Result<(), String>>,
    /// Production connections whose remembered password was approved in this session
    asked: HashSet<String>,
}

fn esc(s: &str) -> String { s.replace('\\', "\\\\").replace('\n', "\\n") }
fn unesc(s: &str) -> String {
    let mut o = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() { if c == '\\' { match it.next() { Some('n') => o.push('\n'), Some(x) => o.push(x), None => {} } } else { o.push(c); } }
    o
}

impl Vault {
    /// `meta`: file with `enabled=on|off` and one `id=<name>` per connection that has a saved password (no secrets).
    pub fn new(store: Box<dyn SecretStore>, meta: Option<PathBuf>) -> Vault {
        let mut v = Vault { store, meta, ids: vec![], enabled: true, probe: None, asked: HashSet::new() };
        if let Some(t) = v.meta.as_ref().and_then(|p| std::fs::read_to_string(p).ok()) {
            for l in t.lines() {
                if let Some(x) = l.strip_prefix("enabled=") { v.enabled = x.trim() != "off"; }
                if let Some(x) = l.strip_prefix("id=") { v.ids.push(unesc(x)); }
            }
        }
        v
    }

    fn save_meta(&self) {
        let Some(p) = &self.meta else { return };
        let mut t = format!("enabled={}\n", if self.enabled { "on" } else { "off" });
        for i in &self.ids { t.push_str(&format!("id={}\n", esc(i))); }
        let _ = std::fs::write(p, t);
    }

    pub fn enabled(&self) -> bool { self.enabled }

    pub fn set_enabled(&mut self, on: bool) { self.enabled = on; self.save_meta(); }

    /// Whether a password can be remembered right now (feature on and a working store); Err = why not.
    pub fn available(&mut self) -> Result<(), String> {
        if !self.enabled { return Err("remembering passwords is turned off in the Security settings".into()); }
        if self.probe.is_none() { self.probe = Some(self.store.probe()); }
        self.probe.clone().unwrap_or(Ok(()))
    }

    pub fn ids(&self) -> &[String] { &self.ids }

    pub fn has(&self, id: &str) -> bool { self.ids.iter().any(|i| i == id) }

    pub fn remember(&mut self, id: &str, secret: &str) -> Result<(), String> {
        self.available()?;
        self.store.set(id, secret)?;
        if !self.has(id) { self.ids.push(id.to_string()); self.save_meta(); }
        Ok(())
    }

    /// The saved password, or None (also when the feature is turned off).
    pub fn recall(&self, id: &str) -> Option<String> {
        if !self.enabled || !self.has(id) { return None; }
        self.store.get(id)
    }

    pub fn forget(&mut self, id: &str) -> Result<(), String> {
        self.store.delete(id)?;
        self.ids.retain(|i| i != id);
        self.asked.remove(id);
        self.save_meta();
        Ok(())
    }

    pub fn forget_all(&mut self) -> Result<(), String> {
        let ids = self.ids.clone();
        let mut first_err = None;
        for i in ids { if let Err(e) = self.forget(&i) { first_err.get_or_insert(e); } }
        match first_err { Some(e) => Err(e), None => Ok(()) }
    }

    /// Production: has the person already approved using the remembered password in this session?
    pub fn production_approved(&self, id: &str) -> bool { self.asked.contains(id) }
    pub fn approve_production(&mut self, id: &str) { self.asked.insert(id.to_string()); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A store shared with the test so it can look inside.
    struct Shared(Arc<MemStore>);
    impl SecretStore for Shared {
        fn probe(&self) -> Result<(), String> { self.0.probe() }
        fn get(&self, id: &str) -> Option<String> { self.0.get(id) }
        fn set(&self, id: &str, s: &str) -> Result<(), String> { self.0.set(id, s) }
        fn delete(&self, id: &str) -> Result<(), String> { self.0.delete(id) }
    }

    fn vault(meta: &std::path::Path) -> (Vault, Arc<MemStore>) {
        let m = Arc::new(MemStore::default());
        (Vault::new(Box::new(Shared(m.clone())), Some(meta.to_path_buf())), m)
    }

    #[test]
    fn save_load_and_forget() {
        let dir = tempfile::tempdir().unwrap();
        let (mut v, store) = vault(&dir.path().join("saved.txt"));
        assert!(v.available().is_ok() && v.recall("3:app@db1:3306/sales").is_none());
        v.remember("3:app@db1:3306/sales", "s3cret!").unwrap();
        v.remember("sqlite:C:\\data\\x.db", "other").unwrap();
        assert_eq!(v.recall("3:app@db1:3306/sales").as_deref(), Some("s3cret!"));
        assert_eq!(v.ids().len(), 2);
        // a second Vault (a new run of the program) finds the same entries
        let mut again = Vault::new(Box::new(Shared(store.clone())), Some(dir.path().join("saved.txt")));
        assert_eq!(again.ids(), v.ids());
        assert_eq!(again.recall("sqlite:C:\\data\\x.db").as_deref(), Some("other"));
        again.forget("3:app@db1:3306/sales").unwrap();
        assert!(again.recall("3:app@db1:3306/sales").is_none() && store.get("3:app@db1:3306/sales").is_none());
        assert_eq!(again.ids().len(), 1);
        again.forget_all().unwrap();
        assert!(again.ids().is_empty() && store.map.lock().unwrap().is_empty());
        // forgetting something that was never saved is fine
        assert!(again.forget("nothing").is_ok());
    }

    #[test]
    fn the_feature_can_be_turned_off_for_shared_computers() {
        let dir = tempfile::tempdir().unwrap();
        let (mut v, _s) = vault(&dir.path().join("saved.txt"));
        v.remember("a", "pw").unwrap();
        v.set_enabled(false);
        assert!(v.available().unwrap_err().contains("turned off"));
        assert!(v.remember("b", "pw").is_err());
        assert!(v.recall("a").is_none(), "nothing is handed out while the feature is off");
        // the setting survives a restart, and the entry is still listed so it can be forgotten
        let (v2, _) = vault(&dir.path().join("saved.txt"));
        assert!(!v2.enabled() && v2.has("a"));
        v.set_enabled(true);
        assert_eq!(v.recall("a").as_deref(), Some("pw"));
    }

    #[test]
    fn an_unavailable_store_is_explained_and_nothing_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let mut v = Vault::new(Box::new(MemStore { broken: true, ..Default::default() }), Some(dir.path().join("saved.txt")));
        let e = v.available().unwrap_err();
        assert!(e.contains("keyring"), "{e}");
        assert!(v.remember("a", "pw").is_err());
        assert!(v.ids().is_empty());
    }

    #[test]
    fn no_password_is_ever_written_to_the_settings_files() {
        let dir = tempfile::tempdir().unwrap();
        let meta = dir.path().join("saved.txt");
        let (mut v, _s) = vault(&meta);
        v.remember("3:app@db1:3306/sales", "Tr0ub4dor&3-unique-marker").unwrap();
        v.remember("line\nbreak", "another-unique-marker").unwrap();
        v.set_enabled(true);
        for entry in std::fs::read_dir(dir.path()).unwrap() {
            let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
            assert!(!text.contains("unique-marker"), "a password reached a file: {text}");
        }
        let text = std::fs::read_to_string(&meta).unwrap();
        assert!(text.contains("id=3:app@db1:3306/sales") && text.contains("enabled=on"));
        // names with odd characters survive
        let (v2, _) = vault(&meta);
        assert!(v2.has("line\nbreak"));
    }

    #[test]
    fn production_asks_once_per_session() {
        let dir = tempfile::tempdir().unwrap();
        let (mut v, s) = vault(&dir.path().join("saved.txt"));
        v.remember("prod-db", "pw").unwrap();
        assert!(!v.production_approved("prod-db"));
        v.approve_production("prod-db");
        assert!(v.production_approved("prod-db"));
        // a new session asks again
        let again = Vault::new(Box::new(Shared(s)), Some(dir.path().join("saved.txt")));
        assert!(!again.production_approved("prod-db"));
        // forgetting clears the approval
        v.forget("prod-db").unwrap();
        assert!(!v.production_approved("prod-db"));
    }
}
