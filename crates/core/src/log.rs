//! What the sync does, on the standard error output, for finding out why
//! something is not sent. Off unless `OPENNOTE_LOG` asks for it.
//!
//! People paste these lines in public. So: no tokens, no sign-in codes, no
//! text from notes, and ids only as short names that say which is which.
//! `observe` takes care of ids and secrets.
use crate::observe::{Exchange, Level, Observer};
use std::{sync::OnceLock, time::Instant};

fn read(s: &str) -> Option<Level> {
    match s.trim().to_ascii_lowercase().as_str() {
        "error" => Some(Level::Error),
        "info" => Some(Level::Info),
        "debug" => Some(Level::Debug),
        _ => None,
    }
}

fn start() -> &'static (Option<Level>, Instant) {
    static START: OnceLock<(Option<Level>, Instant)> = OnceLock::new();
    START.get_or_init(|| (read(&std::env::var("OPENNOTE_LOG").unwrap_or_default()), Instant::now()))
}

pub fn on(l: Level) -> bool {
    Some(l) <= start().0
}

fn write(l: Level, what: &str) {
    if on(l) {
        let t = start().1.elapsed().as_secs_f64();
        let name = format!("{l:?}").to_lowercase();
        eprintln!("{t:8.2} {name:5} {what}");
    }
}

pub struct Log;

impl Observer for Log {
    fn exchange(&self, e: &Exchange) {
        let (m, p) = (&e.method, &e.path);
        match &e.answer {
            Ok(s) => {
                let size = e.size.map_or("-".into(), |n| n.to_string());
                write(Level::Debug, &format!("{m} {p} -> {s} in {:.2} s, {size} bytes", e.took.as_secs_f32()));
            }
            Err(why) => write(Level::Error, &format!("{m} {p} -> no answer: {why}")),
        }
    }
    fn refused(&self, method: &str, path: &str, why: &str) {
        write(Level::Error, &format!("{method} {path} -> {why}"));
    }
    fn note(&self, level: Level, text: &str) {
        write(level, text);
    }
    fn wants(&self, level: Level) -> bool {
        on(level)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_include_the_ones_before() {
        assert!(read("error") < read("info") && read("INFO") < read("debug"));
        assert!(read("") < read("error"), "nothing is shown unless asked for");
        assert_eq!((read(""), read("1")), (None, None));
    }
}
