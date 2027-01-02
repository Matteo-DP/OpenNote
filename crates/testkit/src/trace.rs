//! What happened in a test, as plain data. It knows nothing of how that is
//! shown.
use opennote_core::observe::{Exchange, Level, Observer};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Step {
    /// A request and its answer.
    Exchange {
        from: String,
        to: String,
        method: String,
        path: String,
        /// The status, or why there is none.
        answer: Result<u16, String>,
        /// What the service said was wrong.
        why: Option<String>,
        ms: u64,
    },
    /// Something the test did in the name of someone.
    Act { from: String, to: String, what: String },
    /// What someone does on its own, or waits for.
    Note { who: String, text: String },
    /// Made by `tidy`.
    Loop { times: usize, steps: Vec<Step> },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Trace {
    pub title: String,
    pub steps: Vec<Step>,
}

/// Collects the steps of everybody in a test. Copies share them.
#[derive(Clone, Default)]
pub struct Recorder(Arc<Mutex<Vec<Step>>>);

impl Recorder {
    fn add(&self, s: Step) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push(s);
    }

    /// To see the requests of `from`, which all go to `to`.
    pub fn between(&self, from: &str, to: &str) -> Arc<dyn Observer> {
        Arc::new(Between { from: from.into(), to: to.into(), all: self.clone() })
    }
    pub fn act(&self, from: &str, to: &str, what: &str) {
        self.add(Step::Act { from: from.into(), to: to.into(), what: what.into() });
    }
    pub fn note(&self, who: &str, text: &str) {
        self.add(Step::Note { who: who.into(), text: text.into() });
    }

    pub fn steps(&self) -> Vec<Step> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    /// What was recorded since the last time.
    pub fn take(&self) -> Vec<Step> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

struct Between {
    from: String,
    to: String,
    all: Recorder,
}

impl Observer for Between {
    fn exchange(&self, e: &Exchange) {
        self.all.add(Step::Exchange {
            from: self.from.clone(),
            to: self.to.clone(),
            method: e.method.clone(),
            path: e.path.clone(),
            answer: e.answer.clone(),
            why: None,
            ms: e.took.as_millis() as u64,
        });
    }
    fn refused(&self, m: &str, p: &str, reason: &str) {
        let mut all = self.all.0.lock().unwrap_or_else(|e| e.into_inner());
        let last = all.iter_mut().rev().find_map(|s| match s {
            Step::Exchange { from, method, path, why, .. } if *from == self.from && method == m && path == p => {
                Some(why)
            }
            _ => None,
        });
        if let Some(why) = last {
            *why = Some(reason.into());
        }
    }
    fn note(&self, _: Level, text: &str) {
        self.all.note(&self.from, text);
    }
}

/// Writes down what was recorded when a test ends: if it failed, or if
/// `OPENNOTE_DIAGRAMS=all`.
pub struct Recording {
    pub recorder: Recorder,
    name: String,
    failed: bool,
}

impl Recording {
    /// `name` is used where the test has no name of its own.
    pub fn new(name: &str, recorder: Recorder) -> Recording {
        let t = std::thread::current();
        let name = t.name().filter(|n| *n != "main" && !n.is_empty()).unwrap_or(name).into();
        Recording { recorder, name, failed: false }
    }

    /// Run something that says itself whether it went well.
    pub fn of<T>(name: &str, recorder: Recorder, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        recorder.take(); // of whatever came before
        let mut r = Recording { recorder, name: name.into(), failed: false };
        let done = f();
        r.failed = done.is_err();
        let file = r.finish();
        done.map_err(|e| file.map_or(e.clone(), |f| format!("{e}\n       diagram: {}", f.display())))
    }

    /// Where it was written, if it was.
    fn finish(&mut self) -> Option<PathBuf> {
        let steps = self.recorder.take();
        if steps.is_empty() {
            return None; // or written already, by someone who knew its name
        }
        let all = std::env::var("OPENNOTE_DIAGRAMS").is_ok_and(|v| v == "all");
        let wanted = all || self.failed || std::thread::panicking();
        save(&folder(), &Trace { title: self.name.clone(), steps }, wanted)
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        if let Some(f) = self.finish() {
            eprintln!("diagram: {}", f.display());
        }
    }
}

/// One for each test program: the checks have the same names on the imitation
/// and on the real service, and a run of one must not remove those of the other.
fn folder() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let exe = exe.file_stem().unwrap_or_default().to_string_lossy();
    let program = exe.rsplit_once('-').map_or(&*exe, |e| e.0); // without the hash
    let target = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from);
    let target = target.filter(|t| t.is_absolute());
    target
        .unwrap_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/../../target").into())
        .join("test-diagrams")
        .join(program)
}

/// The diagram, and next to it everything as it was. If it is not wanted, that
/// of an earlier run goes, because it is no longer true.
fn save(dir: &Path, t: &Trace, wanted: bool) -> Option<PathBuf> {
    let name: String = t.title.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    let (md, json) = (dir.join(format!("{name}.md")), dir.join(format!("{name}.json")));
    if !wanted {
        let _ = (std::fs::remove_file(md), std::fs::remove_file(json));
        return None;
    }
    // A test that failed must not fail again here: that would end the program.
    std::fs::create_dir_all(dir).ok()?;
    std::fs::write(json, serde_json::to_string_pretty(t).ok()?).ok()?;
    std::fs::write(&md, crate::diagram::for_debugging(t)).ok()?;
    md.canonicalize().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::Folder;
    use std::time::Duration;

    fn recorded() -> Recorder {
        let r = Recorder::default();
        let o = r.between("A", "B");
        let (method, path) = ("GET".to_string(), "/v1.0/me/onenote/pages/p".to_string());
        o.exchange(&Exchange { method, path, answer: Ok(500), took: Duration::from_millis(7), size: None });
        o.refused("GET", "/v1.0/me/onenote/pages/p", "500 19999: broken");
        r
    }

    #[test]
    fn the_reason_goes_with_its_request() {
        let steps = recorded().take();
        let [Step::Exchange { answer: Ok(500), why: Some(w), ms: 7, .. }] = &steps[..] else { panic!("{steps:?}") };
        assert_eq!(w, "500 19999: broken");
    }

    #[test]
    fn only_what_is_wanted_is_written() {
        let dir = Folder::new("traces");
        let t = Trace { title: "a: test".into(), steps: recorded().take() };
        let f = save(&dir, &t, true).unwrap();
        assert!(std::fs::read_to_string(&f).unwrap().contains("500 19999: broken"));
        assert_eq!(std::fs::read_dir(&*dir).unwrap().count(), 2);
        assert_eq!(save(&dir, &t, false), None);
        assert_eq!(std::fs::read_dir(&*dir).unwrap().count(), 0, "the old ones are gone");
    }
}
