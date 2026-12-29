//! What the threads that talk to a server tell the interface.
use crate::{onenote::Imported, store::Node};
use std::{path::PathBuf, sync::Arc};

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Tree,
    Pages(String),
    Page(String),
    /// A section or notebook was made.
    Made(Node),
    Renamed(String, String),
    /// A section or notebook got its id on the server: old, new.
    Moved(String, String),
    Resource {
        url: String,
        path: PathBuf,
    },
    Status(String),
    /// A copy into our own notebooks is complete.
    Copied(Imported),
    /// How it goes with our own server; empty when all is well.
    Server(String),
    SignedOut,
    /// Open this address in a browser.
    Browse(String),
}

pub type Notify = Arc<dyn Fn(Event) + Send + Sync>;
