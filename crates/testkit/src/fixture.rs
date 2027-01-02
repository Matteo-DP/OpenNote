//! Small things that nearly every test needs.
use opennote_core::{
    doc::{Body, Doc, Line, Style},
    ink::Stroke,
    store::Store,
};
use std::path::{Path, PathBuf};

/// An empty folder that goes away with this.
pub struct Folder(PathBuf);

impl Folder {
    /// `name` must be used by one test only.
    pub fn new(name: &str) -> Folder {
        let d = std::env::temp_dir().join(format!("opennote-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Folder(d)
    }
}
impl std::ops::Deref for Folder {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn line(t: &str) -> Body {
    let mut l = Line::default();
    l.push(t, Style::default());
    Body::Text(l)
}

/// A short one, `x` from the left.
pub fn stroke(x: i32) -> Stroke {
    Stroke {
        id: String::new(),
        pts: vec![(x, 5000, 9000), (x + 300, 5200, 20000)],
        width: 70,
        height: 70,
        color: "#1D3F8C".into(),
        transparency: 0,
        highlighter: false,
        rect: false,
    }
}

/// Change a page as the editor does: from what it shows to what it becomes.
pub fn edit(store: &mut Store, id: &str, f: impl FnOnce(&mut Doc)) {
    let was = store.page(id).unwrap().unwrap_or_else(|| panic!("there is no page {id} here"));
    let mut d = was.clone();
    f(&mut d);
    assert!(store.save_local(id, &was, &d).unwrap(), "the page {id} is not here any more");
}
