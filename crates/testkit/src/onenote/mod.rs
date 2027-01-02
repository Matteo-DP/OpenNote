//! An imitation of the parts of OneNote that OpenNote uses, in this process.
//! What it does was seen on the real service, and `contract` checks that both
//! still do the same.
mod faults;
mod http;
mod multipart;
mod rig;
mod routes;
mod state;
pub use faults::{Fault, On};
pub use rig::{BODY, ONENOTE, OTHERS, Rig, US, rig};
pub use state::Server;
