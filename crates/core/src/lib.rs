//! Toolkit-independent core: page model, local store, Graph client and sync.
//!
//! Without the feature `desktop` it is what an app on a tablet needs: pages,
//! the store, and our own server. OneNote accounts and importing PDFs start
//! other programs, which only a desktop has.
#![forbid(unsafe_code)]
#[cfg(feature = "desktop")]
mod adopt;
#[cfg(feature = "desktop")]
pub mod auth;
#[cfg(feature = "desktop")]
pub mod backup;
pub mod deck;
pub mod demo;
pub mod doc;
pub mod draw;
pub mod event;
pub mod export;
mod fetch;
#[cfg(feature = "desktop")]
pub mod graph;
pub mod html;
pub mod ink;
#[cfg(feature = "desktop")]
pub mod live;
#[cfg(feature = "desktop")]
pub mod log;
pub mod merge;
pub mod onenote;
pub mod order;
pub mod own_sync;
pub mod paste;
#[cfg(feature = "desktop")]
pub mod pdf;
pub mod picture;
pub mod records;
pub mod split;
pub mod store;
#[cfg(feature = "desktop")]
pub mod sync;
pub mod tags;
pub mod templates;
pub mod wire;

/// Changes with the sources of this crate, see `build.rs`.
const BUILD: &str = env!("OPENNOTE_BUILD");

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    Db(rusqlite::Error),
    Io(std::io::Error),
    /// Network trouble: worth retrying later.
    Offline(String),
    /// The service answered with an error status.
    Http(u16, String),
    /// Request budget is spent; background work should wait.
    Budget,
    SignedOut,
    Other(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Db(e) => write!(f, "database: {e}"),
            Error::Io(e) => write!(f, "i/o: {e}"),
            Error::Offline(e) => write!(f, "offline: {e}"),
            Error::Http(s, m) => write!(f, "server returned {s}: {m}"),
            Error::Budget => f.write_str("waiting for the request limit"),
            Error::SignedOut => f.write_str("signed out"),
            Error::Other(m) => f.write_str(m),
        }
    }
}
impl std::error::Error for Error {}
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Db(e)
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Other(format!("json: {e}"))
    }
}
