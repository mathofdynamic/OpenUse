//! The OS-neutral rules of the Freefall clients that OpenUse uses: backend
//! seams, event planning, key names, privacy rules and the Esc stop.

#![allow(clippy::all)] // OpenUse: kept as its authors wrote it

pub mod backend;
pub mod lines;
pub mod plan;
pub mod privacy;
pub use freefall_protocol as protocol;
pub mod safety;
