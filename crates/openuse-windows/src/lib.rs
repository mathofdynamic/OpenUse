//! OpenUse on Windows: the real desktop behind `openuse_core::desktop::Desktop`,
//! the Esc-twice stop, and the few Windows features the interface uses.
//! Seeing and controlling windows is Freefall's code (vendor/freefall, MIT).
#![cfg(windows)]

pub mod apps;
pub mod desktop;
pub mod stop;
pub mod system;

pub use desktop::WinDesktop;
