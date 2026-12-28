//! Freefall's Windows backends: UI Automation, input, capture and the Esc
//! monitor. Decisions are OS-neutral and tested on any OS; `win` calls Windows.

#![allow(clippy::all)] // OpenUse: kept as its authors wrote it

pub mod background;
pub mod frame;
pub mod hooks;
pub mod keys;
pub mod uia;
pub mod winlist;

#[cfg(windows)]
pub mod win;
