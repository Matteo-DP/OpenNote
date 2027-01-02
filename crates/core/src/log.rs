//! What the sync with OneNote does, on the standard error output, for finding
//! out why something is not sent. Off unless `OPENNOTE_LOG` asks for it.
//!
//! People paste these lines in public. So: no tokens, no sign-in codes, no
//! text from notes, and ids only as short names that say which is which.
use sha2::{Digest, Sha256};
use std::{sync::OnceLock, time::Instant};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    Off,
    /// Requests that failed, and limits.
    Error,
    /// Also each step of sending a page, and what it waits for.
    Info,
    /// Also every request.
    Debug,
}

fn read(s: &str) -> Level {
    match s.trim().to_ascii_lowercase().as_str() {
        "error" => Level::Error,
        "info" => Level::Info,
        "debug" => Level::Debug,
        _ => Level::Off,
    }
}

fn start() -> &'static (Level, Instant) {
    static START: OnceLock<(Level, Instant)> = OnceLock::new();
    START.get_or_init(|| (read(&std::env::var("OPENNOTE_LOG").unwrap_or_default()), Instant::now()))
}

pub fn on(l: Level) -> bool {
    l <= start().0
}

/// Everything goes through `safe`, so a caller cannot forget it.
pub fn write(l: Level, what: impl FnOnce() -> String) {
    if on(l) {
        let t = start().1.elapsed().as_secs_f64();
        let name = format!("{l:?}").to_lowercase();
        eprintln!("{t:8.2} {name:5} {}", safe(&what()));
    }
}

/// Replace whatever looks like an id, a secret or an address of a person by a
/// short name, the same one each time.
pub fn safe(s: &str) -> String {
    let part = |c: char| c.is_alphanumeric() || "!._%-~@+*".contains(c);
    let mut out = String::new();
    let mut rest = s;
    while !rest.is_empty() {
        let n = rest.find(|c| !part(c)).unwrap_or(rest.len());
        let (word, after) = rest.split_at(n);
        let digit = word.chars().any(|c| c.is_ascii_digit());
        if word.contains('@') || word.len() >= 40 || (word.len() >= 16 && digit) {
            // Ids are escaped in addresses and not elsewhere.
            let h = Sha256::digest(word.replace("%21", "!"));
            out.push_str(&format!("<{:02x}{:02x}>", h[0], h[1]));
        } else {
            out.push_str(word);
        }
        let k = after.find(part).unwrap_or(after.len());
        out.push_str(&after[..k]);
        rest = &after[k..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_secrets_are_not_shown() {
        let id = "0-4f2b9c0d1e2f3a4b5c6d7e8f90a1b2c3!1-9F8E7D6C5B4A3210!s5d1";
        let url = format!("/v1.0/me/onenote/pages/{}?$select=id,lastModifiedDateTime", id.replace('!', "%21"));
        let shown = safe(&url);
        assert!(!shown.contains("4f2b") && !shown.contains("9F8E"), "{shown}");
        assert!(shown.starts_with("/v1.0/me/onenote/pages/<") && shown.ends_with(">?$select=id,lastModifiedDateTime"));
        assert_eq!(safe(&url).matches(&safe(id)).count(), 1, "the same id has the same name");
        assert_ne!(safe(id), safe(&id.replace("s5d1", "s5d2")));
        for secret in
            ["9F8E7D6C5B4A3210", "someone@example.com", "M.C123_BAY.0.U.-AbCdEf!gh*ij", "eyJ0eXAi.eyJhdWQi.c2ln1234"]
        {
            assert!(!safe(&format!("x {secret} y")).contains(secret), "{secret}");
        }
        let plain = "PATCH 429 after 0.31 s, 3 of 4 strokes, 2026-12-31T10:20:30Z, retry in 15 s";
        assert_eq!(safe(plain), plain);
    }

    #[test]
    fn levels_include_the_ones_before() {
        assert!(read("error") < read("info") && read("INFO") < read("debug"));
        assert_eq!((read(""), read("1")), (Level::Off, Level::Off));
    }
}
