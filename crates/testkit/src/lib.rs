//! What the tests share. See `docs/testing.md` for how to add to it.
//!
//! - `fixture`: folders, strokes and lines to work with
//! - `onenote`: an imitation of OneNote, and a store that syncs with it
//! - `trace`, `tidy`, `diagram`: what happened in a test, and a drawing of it
//! - `contract`: what OpenNote relies on, for the imitation and the real one
#[cfg(feature = "onenote")]
pub mod contract;
pub mod diagram;
pub mod fixture;
#[cfg(feature = "onenote")]
pub mod onenote;
pub mod tidy;
pub mod trace;
