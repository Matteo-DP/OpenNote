//! Who wants to know what goes over the network, and why. This module knows
//! nothing of what they do with it: `log` writes it down, tests draw it.
//!
//! An observer never gets headers or contents, and what it gets went through
//! `safe`. So none of them can leak a token, however it is written.
use sha2::{Digest, Sha256};
use std::{
    sync::{Arc, RwLock},
    time::{Duration, Instant},
};
use ureq::{
    Body, SendBody,
    http::{Request, Response},
    middleware::{Middleware, MiddlewareNext},
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    /// Requests that failed, and limits.
    Error,
    /// Also each step of sending a page, and what it waits for.
    Info,
    /// Also every request.
    Debug,
}

/// A request and how it ended.
#[derive(Clone, Debug)]
pub struct Exchange {
    pub method: String,
    /// Without the server.
    pub path: String,
    /// The status, or why there is none.
    pub answer: Result<u16, String>,
    pub took: Duration,
    /// Of the answer, if it was told.
    pub size: Option<u64>,
}

pub trait Observer: Send + Sync {
    fn exchange(&self, e: &Exchange);
    /// The service refused the last request of this kind, and said why.
    fn refused(&self, method: &str, path: &str, why: &str);
    /// What the program does, or waits for.
    fn note(&self, level: Level, text: &str);
    /// Saves the work of writing notes for nobody.
    fn wants(&self, _: Level) -> bool {
        true
    }
}

/// All who listen. Copies share them.
#[derive(Clone, Default)]
pub struct Observers(Arc<RwLock<Vec<Arc<dyn Observer>>>>);

impl Observers {
    /// With only the log, as the application has it.
    pub fn log() -> Observers {
        let o = Observers::default();
        o.add(Arc::new(crate::log::Log));
        o
    }

    pub fn add(&self, o: Arc<dyn Observer>) {
        self.0.write().unwrap().push(o);
    }

    fn each(&self, f: impl FnMut(&Arc<dyn Observer>)) {
        self.0.read().unwrap().iter().for_each(f);
    }

    pub fn note(&self, level: Level, text: impl FnOnce() -> String) {
        let mut wanted = false;
        self.each(|o| wanted |= o.wants(level));
        if wanted {
            let text = safe(&text());
            self.each(|o| o.note(level, &text));
        }
    }

    pub fn refused(&self, method: &str, path: &str, why: &str) {
        let (path, why) = (safe(path), safe(why));
        self.each(|o| o.refused(method, &path, &why));
    }

    fn exchange(&self, mut e: Exchange) {
        e.path = safe(&e.path);
        e.answer = e.answer.map_err(|m| safe(&m));
        self.each(|o| o.exchange(&e));
    }
}

/// Shown instead of the address of a request.
#[derive(Clone)]
pub struct ShownAs(pub String);

/// This makes every request of an agent seen.
impl Middleware for Observers {
    fn handle(&self, r: Request<SendBody>, next: MiddlewareNext) -> Result<Response<Body>, ureq::Error> {
        let method = r.method().to_string();
        let path = match r.extensions().get::<ShownAs>() {
            Some(s) => s.0.clone(),
            None => r.uri().path_and_query().map_or_else(String::new, |p| p.to_string()),
        };
        let start = Instant::now();
        let answer = next.handle(r);
        let size = answer.as_ref().ok().and_then(|a| a.headers().get("content-length")?.to_str().ok()?.parse().ok());
        self.exchange(Exchange {
            method,
            path,
            answer: answer.as_ref().map(|a| a.status().as_u16()).map_err(|e| e.to_string()),
            took: start.elapsed(),
            size,
        });
        answer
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
}
