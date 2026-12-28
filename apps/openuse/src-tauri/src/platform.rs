//! The operating system, behind one door. Only Windows can really be operated;
//! elsewhere the app opens with a simulated computer so it can be developed.

#[cfg(windows)]
pub use openuse_windows::{WinDesktop as Computer, stop::StopKeys};

#[cfg(windows)]
pub mod system {
    pub use openuse_windows::apps::launch;
    pub use openuse_windows::system::{accent_shades, build, transparency, win_key};
}

#[cfg(windows)]
pub fn computer() -> Result<Computer, String> {
    Computer::new()
}

#[cfg(windows)]
pub fn start_request(computer: &mut Computer) {
    computer.forget_target();
}

#[cfg(not(windows))]
pub use other::*;

#[cfg(not(windows))]
mod other {
    pub use openuse_core::fake::FakeDesktop as Computer;

    pub struct StopKeys;
    impl StopKeys {
        pub fn listen(_: impl Fn() + Send + 'static) -> Result<StopKeys, String> {
            Ok(StopKeys)
        }
    }
    pub fn computer() -> Result<Computer, String> {
        Ok(Computer::new(&["Notepad"]))
    }
    pub fn start_request(_: &mut Computer) {}

    pub mod system {
        pub fn accent_shades() -> Option<[[u8; 3]; 8]> {
            None
        }
        pub fn build() -> u32 {
            0
        }
        pub fn transparency() -> bool {
            false
        }
        pub fn win_key(_: char) {}
        pub fn launch(_: &str) -> Result<(), String> {
            Err("only available on Windows".into())
        }
    }
}
