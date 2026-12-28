//! Windows features the interface uses.

use std::ffi::c_void;

use freefall_windows::keys::EXTRA_INFO;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_ROUTINE_FLAGS, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_LWIN,
};
use windows::core::{HSTRING, PCWSTR};

use windows::Win32::System::Registry::HKEY;

fn registry(root: HKEY, key: &str, value: &str, kind: REG_ROUTINE_FLAGS, buffer: &mut [u8]) -> Option<usize> {
    let mut size = buffer.len() as u32;
    let (key, value) = (HSTRING::from(key), HSTRING::from(value));
    // SAFETY: the buffer is valid for `size` bytes and the names are terminated.
    unsafe {
        RegGetValueW(
            root,
            PCWSTR(key.as_ptr()),
            PCWSTR(value.as_ptr()),
            kind,
            None,
            Some(buffer.as_mut_ptr() as *mut c_void),
            Some(&mut size),
        )
    }
    .is_ok()
    .then_some(size as usize)
}

/// The Windows build, e.g. 22631. Mica needs 22000.
pub fn build() -> u32 {
    let mut buffer = [0u8; 64];
    let size =
        registry(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber", RRF_RT_REG_SZ, &mut buffer);
    let units: Vec<u16> = buffer[..size.unwrap_or(0)].as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    String::from_utf16_lossy(&units).trim_end_matches('\0').parse().unwrap_or(0)
}

/// "Transparency effects" in Windows' own settings.
pub fn transparency() -> bool {
    let mut buffer = [0u8; 4];
    let key = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    registry(HKEY_CURRENT_USER, key, "EnableTransparency", RRF_RT_REG_DWORD, &mut buffer).is_none_or(|_| buffer != [0; 4])
}

/// The user's accent colour in eight shades, lightest first.
pub fn accent_shades() -> Option<[[u8; 3]; 8]> {
    let mut buffer = [0u8; 32];
    let key = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent";
    let size = registry(HKEY_CURRENT_USER, key, "AccentPalette", RRF_RT_REG_BINARY, &mut buffer)?;
    (size == 32).then(|| std::array::from_fn(|i| [buffer[i * 4], buffer[i * 4 + 1], buffer[i * 4 + 2]]))
}

/// Win plus a letter, e.g. Win+Z for snap layouts or Win+H for dictation.
pub fn win_key(letter: char) {
    let key = |vk: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() },
                dwExtraInfo: EXTRA_INFO,
                ..Default::default()
            },
        },
    };
    let letter = VIRTUAL_KEY(letter.to_ascii_uppercase() as u16);
    let keys = [key(VK_LWIN, false), key(letter, false), key(letter, true), key(VK_LWIN, true)];
    // SAFETY: a complete array of keyboard records.
    unsafe {
        SendInput(&keys, size_of::<INPUT>() as i32);
    }
}
