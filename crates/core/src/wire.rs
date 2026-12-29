//! What our own server and its clients say to each other, as JSON. See
//! `docs/sync.md`.
use crate::records::Record;
use serde::{Deserialize, Serialize};

/// Changes when old clients would misunderstand a server.
pub const VERSION: u32 = 1;
/// Largest request with changes that a server takes, unpacked.
pub const MOST_BYTES: usize = 32 << 20;
/// Longest a request for news may wait, in seconds.
pub const LONGEST_WAIT: u64 = 55;

/// Answer to `GET /v1/hello`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub version: u32,
    /// Names this server's data. Another name means that everything has to be
    /// compared again, such as after a backup was put back.
    pub server: String,
    /// The number of the last change.
    pub last: u64,
}

/// A change, and the number of the record it was made to. For the removal of
/// a page: the highest number of anything on it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Put {
    pub record: Record,
    pub base: u64,
}

/// `POST /v1/changes`
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Push {
    pub changes: Vec<Put>,
}

/// What became of one change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Done {
    pub rev: u64,
    pub at: i64,
    /// It was refused, because the server has this instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflict: Option<Record>,
}

/// One result for each change, in the same order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pushed {
    pub results: Vec<Done>,
}

/// Answer to `GET /v1/changes`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct News {
    pub records: Vec<Record>,
    /// Ask from here the next time.
    pub cursor: u64,
    /// There is more right away.
    pub more: bool,
}
