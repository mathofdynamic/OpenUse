//! Finding and starting installed apps by the name people use for them. Only
//! what Windows itself lists in the Start menu can be started: never a path,
//! never with arguments.

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT, SHGetKnownFolderItem, SIGDN, SIGDN_NORMALDISPLAY,
    SIGDN_PARENTRELATIVEPARSING, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, w};

pub struct Program {
    pub name: String,
    pub address: String,
}

/// Program names that differ from what people call the app.
const NAMES: &[(&str, &str)] = &[
    ("calculatorapp", "Calculator"),
    ("explorer", "File Explorer"),
    ("msedge", "Microsoft Edge"),
    ("chrome", "Google Chrome"),
    ("firefox", "Firefox"),
    ("winword", "Word"),
    ("excel", "Excel"),
    ("powerpnt", "PowerPoint"),
    ("onenote", "OneNote"),
    ("outlook", "Outlook"),
    ("olk", "Outlook"),
    ("mspaint", "Paint"),
    ("code", "Visual Studio Code"),
    ("ms-teams", "Teams"),
    ("systemsettings", "Settings"),
    ("taskmgr", "Task Manager"),
    ("windowsterminal", "Terminal"),
    ("snippingtool", "Snipping Tool"),
    ("photos", "Photos"),
];

/// Tools every Windows has, for a Start menu in another language.
const BUILT_IN: &[(&str, &str)] = &[
    ("notepad", "notepad.exe"),
    ("calculator", "calc.exe"),
    ("paint", "mspaint.exe"),
    ("file explorer", "explorer.exe"),
    ("explorer", "explorer.exe"),
    ("settings", "ms-settings:"),
];

pub fn friendly_name(identity: &str, title: &str) -> String {
    if let Some((_, name)) = NAMES.iter().find(|(id, _)| *id == identity) {
        return name.to_string();
    }
    if identity.is_empty() {
        return title.to_string();
    }
    let mut letters = identity.chars();
    letters.next().map(|first| first.to_uppercase().collect::<String>() + letters.as_str()).unwrap_or_default()
}

/// Run on a thread of its own with the kind of COM the shell expects.
fn in_shell<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    std::thread::spawn(move || {
        // SAFETY: balanced on this thread, which owns every object made here.
        unsafe {
            let started = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let result = work();
            if started {
                CoUninitialize();
            }
            result
        }
    })
    .join()
    .ok()
}

fn installed() -> Vec<Program> {
    let list = || -> windows::core::Result<Vec<Program>> {
        let mut out = Vec::new();
        // SAFETY: shell calls on this thread; every returned string is freed once.
        unsafe {
            let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
            let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
            let text = |item: &IShellItem, kind: SIGDN| -> Option<String> {
                let raw = item.GetDisplayName(kind).ok()?;
                let text = raw.to_string().ok();
                CoTaskMemFree(Some(raw.0 as *const _));
                text
            };
            loop {
                let mut next = [None];
                let mut count = 0;
                if items.Next(&mut next, Some(&mut count)).is_err() || count == 0 {
                    break;
                }
                let Some(item) = next[0].take() else { break };
                if let (Some(name), Some(id)) = (text(&item, SIGDN_NORMALDISPLAY), text(&item, SIGDN_PARENTRELATIVEPARSING)) {
                    out.push(Program { name, address: format!("shell:AppsFolder\\{id}") });
                }
            }
        }
        Ok(out)
    };
    in_shell(move || list().unwrap_or_default()).unwrap_or_default()
}

pub fn find(name: &str) -> Option<Program> {
    let wanted = openuse_core::policy::normalize(name);
    if wanted.is_empty() {
        return None;
    }
    let mut all = installed();
    all.sort_by_key(|p| p.name.chars().count());
    let lower = |p: &Program| p.name.to_lowercase();
    let at = all
        .iter()
        .position(|p| lower(p) == wanted)
        .or_else(|| all.iter().position(|p| lower(p).starts_with(&wanted)))
        .or_else(|| all.iter().position(|p| lower(p).split_whitespace().any(|w| w == wanted)))
        .or_else(|| all.iter().position(|p| wanted.chars().count() >= 4 && lower(p).contains(&wanted)));
    let built_in = BUILT_IN.iter().find(|(n, _)| *n == wanted);
    match (at, built_in) {
        (_, Some((_, address))) if at.is_none_or(|i| lower(&all[i]) != wanted) => {
            Some(Program { name: name.into(), address: address.to_string() })
        }
        (Some(at), _) => Some(all.swap_remove(at)),
        _ => None,
    }
}

/// Start what `find` returned, or open a web address in the default browser.
pub fn launch(address: &str) -> Result<(), String> {
    let address = HSTRING::from(address);
    // SAFETY: strings live through the call; no window and no arguments are passed.
    let code = in_shell(move || unsafe { ShellExecuteW(None, w!("open"), &address, None, None, SW_SHOWNORMAL).0 as isize }).unwrap_or(0);
    // Above 32 means it worked, by the function's own definition.
    if code > 32 { Ok(()) } else { Err(format!("Windows could not open it (code {code})")) }
}
