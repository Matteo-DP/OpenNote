//! Choices kept on this computer, as `key=value` lines. For things the service
//! has no place for, and for the state of the window.
use std::{cell::RefCell, collections::BTreeMap, path::PathBuf};

pub struct Prefs {
    path: PathBuf,
    map: RefCell<BTreeMap<String, String>>,
}

impl Prefs {
    pub fn open(path: PathBuf) -> Prefs {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let map = text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.into(), v.into())).collect();
        Prefs { path, map: RefCell::new(map) }
    }
    pub fn get(&self, key: &str) -> Option<String> {
        self.map.borrow().get(key).cloned()
    }
    pub fn is(&self, key: &str) -> bool {
        self.get(key).as_deref() == Some("1")
    }
    /// An empty value forgets the choice.
    pub fn set(&self, key: &str, value: &str) {
        // Ids and names from elsewhere must not break the format.
        let (key, value) = (key.replace(['=', '\n', '\r'], "_"), value.replace(['\n', '\r'], " "));
        let mut m = self.map.borrow_mut();
        let was = if value.is_empty() { m.remove(&key) } else { m.insert(key, value.clone()) };
        if was.unwrap_or_default() == value {
            return;
        }
        let text: String = m.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
        let tmp = self.path.with_extension("tmp");
        // Losing a preference is no reason to interrupt anyone.
        let _ = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &self.path));
    }
    pub fn flip(&self, key: &str) -> bool {
        let on = !self.is(key);
        self.set(key, if on { "1" } else { "" });
        on
    }
    /// What follows a prefix, for everything stored under it.
    pub fn names(&self, prefix: &str) -> Vec<String> {
        self.map.borrow().keys().filter_map(|k| k.strip_prefix(prefix)).map(String::from).collect()
    }
    /// Forget everything stored under a prefix, such as `colour:`.
    pub fn clear(&self, prefix: &str) {
        self.clear_but(prefix, "\n");
    }
    /// The same, except choices that have to do with `keep`.
    pub fn clear_but(&self, prefix: &str, keep: &str) {
        let m = self.map.borrow().clone();
        let keys = m.iter().filter(|(k, v)| k.starts_with(prefix) && !k.contains(keep) && !v.contains(keep));
        let keys: Vec<_> = keys.map(|k| k.0.clone()).collect();
        keys.iter().for_each(|k| self.set(k, ""));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_are_remembered() {
        let path = std::env::temp_dir().join(format!("opennote-prefs-{}", std::process::id()));
        let p = Prefs::open(path.clone());
        p.set("a", "x=y\nz");
        assert!(p.flip("light") && p.is("light"));
        p.set("colour:1", "red");
        p.set("colour:2", "blue");
        p.clear("colour:");
        let q = Prefs::open(path.clone());
        assert_eq!((q.get("a").as_deref(), q.is("light"), q.get("colour:1")), (Some("x=y z"), true, None));
        assert!(!q.flip("light") && Prefs::open(path.clone()).get("light").is_none());
        std::fs::remove_file(path).unwrap();
    }
}
