//! The real Windows backends. Compiled on Windows only; every decision they
//! make lives in the OS-neutral modules next to this one, tested on any OS.

pub mod ax;
pub mod capture;
pub mod input;
pub mod jpeg;
pub mod monitor;
pub mod probe;

use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoIncrementMTAUsage, CoInitializeEx};
use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};

/// Once per process, on the thread that runs the session: per-monitor DPI
/// awareness (every coordinate is a physical pixel) and a COM apartment.
pub fn init() -> Result<(), String> {
    // SAFETY: process-wide settings, called before any window or COM object.
    unsafe {
        // Fails when already set (by a manifest): fine either way.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        if hr.is_err() {
            return Err(format!("COM: {}", windows::core::Error::from(hr)));
        }
        // The apartment must outlive this thread. windows-rs keeps the WinRT
        // factories it has used for the whole process, and the apartment
        // ends with the last thread that initialized it: the next thread to
        // call through one of them then crashes (an access violation in the
        // second end-to-end test, each on a thread of its own). A usage count
        // that is never given back keeps the apartment for the process.
        let _ = CoIncrementMTAUsage();
    }
    Ok(())
}

/// False only where Windows records "Deny" for a privacy consent
/// (CapabilityAccessManager's ConsentStore): for the whole PC, for this
/// user, or for this user's desktop (non-packaged) apps. A missing or
/// unreadable value is Windows' default, which allows.
pub fn consent_allows(capability: &str) -> bool {
    let base =
        format!("Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\{capability}");
    let read = |root: HKEY, key: &str| -> Option<String> {
        let key: Vec<u16> = key.encode_utf16().chain(std::iter::once(0)).collect();
        let mut buf = [0u16; 32];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: a NUL-terminated key name and a buffer of `len` bytes.
        unsafe {
            RegGetValueW(
                root,
                windows::core::PCWSTR(key.as_ptr()),
                windows::core::w!("Value"),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut len),
            )
        }
        .ok()
        .ok()?;
        let n = (len as usize / 2).saturating_sub(1).min(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]))
    };
    let denied = |v: Option<String>| v.is_some_and(|v| v.trim().eq_ignore_ascii_case("Deny"));
    !(denied(read(HKEY_LOCAL_MACHINE, &base))
        || denied(read(HKEY_CURRENT_USER, &base))
        || denied(read(HKEY_CURRENT_USER, &format!("{base}\\NonPackaged"))))
}

