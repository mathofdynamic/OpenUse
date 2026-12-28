//! Top-level windows and process identity, pure: the real backend reads the
//! raw values with EnumWindows, GetWindowThreadProcessId, IsWindowVisible,
//! IsIconic, DwmGetWindowAttribute (DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS),
//! GetClassNameW, EnumChildWindows (Store app frames only) and the process
//! image path, and hands them here. Process identity is pid plus creation
//! time (GetProcessTimes); a process counts as alive only while a zero-timeout
//! wait on its handle times out (win/probe.rs), never from its exit time.

use freefall_client_core::privacy::{TargetBinding, WindowInfo, is_password_manager, visible_vaults_for};

/// Which monitor streams a re-enumerated layout invalidates (#748), pure:
/// a stream (keyed by -(display index + 1)) survives only when its monitor
/// still exists at the same index with the same handle and rect. Handles
/// and rects arrive as plain values so this runs on any OS; the Windows
/// backend maps its HMONITOR/RECT pairs in and drops the returned keys.
pub fn stale_monitor_keys(old: &[(isize, [i32; 4])], new: &[(isize, [i32; 4])]) -> Vec<isize> {
    let mut stale = Vec::new();
    for (i, (handle, rect)) in old.iter().enumerate() {
        let survives = new.get(i).is_some_and(|(h, r)| h == handle && r == rect);
        if !survives {
            stale.push(-((i as isize) + 1));
        }
    }
    stale
}

/// A FILETIME (100 ns ticks since 1601) as one number: the process creation
/// time that pins a pid to one process instance.
pub fn filetime(low: u32, high: u32) -> u64 {
    ((high as u64) << 32) | low as u64
}

/// One top-level window as EnumWindows reports it, in z-order (topmost first).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RawWindow {
    /// HWND as an integer, so this stays OS-neutral.
    pub hwnd: isize,
    pub pid: u32,
    pub visible: bool,
    /// DWMWA_CLOAKED: on another virtual desktop, or a suspended UWP frame.
    pub cloaked: bool,
    pub iconic: bool,
    /// WS_EX_TOOLWINDOW without WS_EX_APPWINDOW (tooltips, floating palettes
    /// still count: they are the app's pixels; only invisible ones are dropped).
    pub tool: bool,
    /// DWMWA_EXTENDED_FRAME_BOUNDS: `[left, top, right, bottom]` in physical
    /// pixels, without the invisible resize borders.
    pub bounds: [i32; 4],
    /// GetClassNameW.
    pub class: String,
    /// A Store app frame's child windows as (class, pid, hwnd); empty otherwise.
    pub hosted: Vec<(String, u32, isize)>,
    /// The window's own process image is ApplicationFrameHost.exe (read only
    /// for windows of FRAME_HOST_CLASS).
    pub frame_host: bool,
    /// WS_EX_LAYERED or WS_EX_TRANSPARENT: may be see-through, so it never
    /// counts as covering a password manager window behind it.
    pub see_through: bool,
    /// GetWindowDisplayAffinity is not WDA_NONE: left out of capture, so
    /// what is behind it shows in the frame.
    pub excluded_from_capture: bool,
}

/// The frame every Store (UWP) app is drawn in. It belongs to
/// ApplicationFrameHost.exe, which all Store apps share.
pub const FRAME_HOST_CLASS: &str = "ApplicationFrameWindow";
/// The Store app's own window inside that frame, owned by the app's process.
pub const CORE_WINDOW_CLASS: &str = "Windows.UI.Core.CoreWindow";
/// The process that draws every Store app frame.
pub const FRAME_HOST_IMAGE: &str = "ApplicationFrameHost.exe";

/// Top-level windows of the Windows shell that explorer.exe owns besides its
/// folder windows: the desktop (Progman, WorkerW), the taskbars, and the
/// desktop window's own class.
pub const SHELL_CLASSES: [&str; 5] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "#32769",
];

/// The window class is one of the shell's desktop or taskbar windows.
pub fn is_shell_window(class: &str) -> bool {
    SHELL_CLASSES.contains(&class)
}

/// Window classes of a File Explorer folder window.
pub const FOLDER_CLASSES: [&str; 2] = ["CabinetWClass", "ExploreWClass"];

/// The windows UI Automation reads for a target, from its windows as
/// (hwnd, class) in the order given. File Explorer owns the desktop and the
/// taskbars too; reading those returns the desktop icons instead of the open
/// folder, so while the target has a folder window the shell's windows (and
/// any window whose class could not be read) are left out. Without a folder
/// window nothing changes, for File Explorer and every other app.
pub fn ax_windows(windows: &[(isize, &str)]) -> Vec<isize> {
    let folder = windows.iter().any(|(_, class)| FOLDER_CLASSES.contains(class));
    windows
        .iter()
        .filter(|(_, class)| !folder || !(class.is_empty() || is_shell_window(class)))
        .map(|(h, _)| *h)
        .collect()
}

/// The target's windows a Private-mode frame is captured from, and whose top
/// one Background keys go through, from its windows in paint order
/// (`paint_order`) and each window's `class`: the windows UI Automation reads
/// for it too (`ax_windows`). File Explorer with a folder open shares only its
/// folder windows: the desktop and the taskbars it also owns refuse a capture
/// item, and the desktop, its largest window, failed the whole frame (public
/// #3285); read, they would show the desktop's icons and file names, not the
/// folder the user chose. The taskbar is always on top, so keys went through
/// its thread instead of the folder window's.
pub fn shared_windows(order: Vec<(isize, [f64; 4])>, class: impl Fn(isize) -> String) -> Vec<(isize, [f64; 4])> {
    let classes: Vec<(isize, String)> = order.iter().map(|(h, _)| (*h, class(*h))).collect();
    let named: Vec<(isize, &str)> = classes.iter().map(|(h, c)| (*h, c.as_str())).collect();
    let keep = ax_windows(&named);
    order.into_iter().filter(|(h, _)| keep.contains(h)).collect()
}

/// The image path names the Store frame host (any folder, any case).
pub fn is_frame_host_image(image_path: &str) -> bool {
    image_path
        .rsplit(['\\', '/'])
        .next()
        .is_some_and(|f| f.eq_ignore_ascii_case(FRAME_HOST_IMAGE))
}

/// The app process a top-level window belongs to, and the window UI
/// Automation starts from. A Store app frame is attributed to the app's own
/// process through its CoreWindow child, so binding Calculator never binds
/// the frame host that draws every Store app. Only a window whose class is
/// the frame's *and* whose process is ApplicationFrameHost.exe is
/// re-attributed: any other program can register that class name. A frame
/// without that child (the app is suspended) stays with the frame host and
/// never matches a Store app target. (From public #75 by Kaviraj19.)
pub fn owner(w: &RawWindow) -> (u32, isize) {
    if w.class == FRAME_HOST_CLASS
        && w.frame_host
        && let Some((_, pid, hwnd)) = w
            .hosted
            .iter()
            .find(|(class, pid, _)| class == CORE_WINDOW_CLASS && *pid != w.pid)
    {
        return (*pid, *hwnd);
    }
    (w.pid, w.hwnd)
}

impl RawWindow {
    pub fn on_screen(&self) -> bool {
        self.visible
            && !self.cloaked
            && !self.iconic
            && self.bounds[2] > self.bounds[0]
            && self.bounds[3] > self.bounds[1]
    }
    pub fn rect(&self) -> [f64; 4] {
        let [l, t, r, b] = self.bounds;
        [l as f64, t as f64, (r - l) as f64, (b - t) as f64]
    }
}

/// Visible windows (not cloaked, not minimized) with their owning app
/// instance; windows whose process start time cannot be read are left out
/// (they can never match a binding). Order kept: topmost first.
pub fn window_infos(raws: &[RawWindow], start_time: &dyn Fn(u32) -> Option<u64>) -> Vec<(isize, WindowInfo)> {
    raws.iter()
        .filter(|w| w.visible)
        .filter_map(|w| {
            let (pid, _) = owner(w);
            let start_time = start_time(pid)?;
            Some((
                w.hwnd,
                WindowInfo {
                    owner: TargetBinding { pid, start_time },
                    rect: w.rect(),
                    on_screen: w.on_screen(),
                },
            ))
        })
        .collect()
}

/// On-screen windows of password managers (privacy::is_password_manager), by
/// the image path of the app that owns each window (`exe`) and its title.
/// Frames black them out, in full screen and in Private mode. With
/// `target_pid` (Private mode), a vault of that process is covered only by
/// its own windows: other apps' windows are not in the frame.
pub fn password_manager_rects_for(
    raws: &[RawWindow],
    target_pid: Option<u32>,
    exe: &dyn Fn(u32) -> Option<String>,
    title: &dyn Fn(isize) -> String,
) -> Vec<[f64; 4]> {
    // EnumWindows lists top first: each vault loses the parts that opaque,
    // captured windows in front of it cover (privacy::visible_vaults_for).
    visible_vaults_for(
        raws,
        |w| {
            let (pid, _) = owner(w);
            w.on_screen() && is_password_manager(&exe(pid).unwrap_or_default(), &title(w.hwnd))
        },
        |w| w.on_screen() && !w.see_through && !w.excluded_from_capture,
        |w| target_pid.is_some_and(|pid| owner(w).0 == pid),
        target_pid.is_some(),
        RawWindow::rect,
    )
}

pub fn password_manager_rects(
    raws: &[RawWindow],
    exe: &dyn Fn(u32) -> Option<String>,
    title: &dyn Fn(isize) -> String,
) -> Vec<[f64; 4]> {
    password_manager_rects_for(raws, None, exe, title)
}

/// The target's windows to capture in Private mode, bottom first (paint
/// order), so where two of its windows overlap the upper one wins.
pub fn paint_order(windows: &[(isize, WindowInfo)], binding: TargetBinding) -> Vec<(isize, [f64; 4])> {
    windows
        .iter()
        .rev()
        .filter(|(_, w)| w.owner == binding && w.on_screen)
        .map(|(h, w)| (*h, w.rect))
        .collect()
}

/// The first non-null window of `candidates` (focus, caret, active), else
/// `fallback` (the target's topmost window). Background keys go there.
pub fn first_window(candidates: &[isize], fallback: isize) -> isize {
    candidates.iter().copied().find(|h| *h != 0).unwrap_or(fallback)
}

/// Win32 edit-control style flags checked so background typing never targets
/// a password field or read-only display box.
pub const ES_PASSWORD: u32 = 0x0020;
pub const ES_READONLY: u32 = 0x0800;

/// Win32 class names of classic and DirectWrite text-editing controls
/// (classic `Edit`, RichEdit, and Windows 11 Notepad's `RichEditD2DPT`).
pub fn is_text_control_class(class: &str) -> bool {
    let lower = class.to_ascii_lowercase();
    lower == "edit" || lower.starts_with("richedit")
}

/// One descendant child window under the target's topmost window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildWindow {
    pub hwnd: isize,
    /// An `Edit` or `RichEdit*` control by its own class or by the class it
    /// was made from (`RealGetWindowClassW`: WinForms `WindowsForms10.EDIT...`
    /// and VCL `TEdit` are edits underneath).
    pub text_control: bool,
    pub visible: bool,
    pub enabled: bool,
    pub has_area: bool,
    /// True when this is, holds or may be a password field: `ES_PASSWORD` on
    /// an edit, UI Automation `IsPassword` on it or anything inside it, for
    /// every class. Fails closed: true whenever that could not be read, and
    /// for windows the caller did not check.
    pub password: bool,
    pub read_only: bool,
    /// True when this child is (or sits inside) the last clicked child window.
    pub under_clicked: bool,
}

impl ChildWindow {
    /// True when this child is a visible, enabled, non-password, writable
    /// text control with non-zero bounds (excludes hidden tabs and secrets).
    pub fn is_writable_text(&self) -> bool {
        self.visible && self.enabled && self.has_area && !self.password && !self.read_only && self.text_control
    }
}

/// The error when the window keys would go to beyond focus and caret (the
/// clicked one, or the one picked for it) is, holds or may be a password field
/// (public #1155 review): Background never types there, and never moves on to
/// another field, where the secret would land in plain text.
pub const MAY_BE_PASSWORD: &str = "type_not_delivered: the field these keys would go to is or may be a password \
     field; Background mode types into a password field only when the app reports it has keyboard focus";

/// The last click or double line's window, as the key target sees it now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LastClick {
    /// No click line since the session began (or on another target).
    None,
    /// A live window of the target under its topmost window.
    Window(isize),
    /// Gone, or no longer under the topmost window.
    Lost,
}

/// The target thread's `GUITHREADINFO` windows, each with whether it belongs
/// to the target app instance (0 = none reported).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ThreadFocus {
    pub focus: (isize, bool),
    pub caret: (isize, bool),
    pub active: (isize, bool),
}

/// Target window chosen for background key/char messages (public #1155).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyTarget {
    /// `GUITHREADINFO` reported an active focus or caret control.
    Focus(isize),
    /// A prior click landed on (or inside a wrapper around) this writable text control.
    ClickedText(isize),
    /// The window has a single visible writable text control (e.g. Notepad).
    UniqueText(isize),
    /// A prior click hit this non-top-level child (e.g. a custom editor pane).
    Clicked(isize),
    /// Multiple writable text controls exist and none was focused or clicked.
    AmbiguousText(isize),
    /// No child editor found; fell back to `hwndActive` or `top`.
    TopFallback(isize),
}

impl KeyTarget {
    pub fn hwnd(self) -> isize {
        match self {
            KeyTarget::Focus(h)
            | KeyTarget::ClickedText(h)
            | KeyTarget::UniqueText(h)
            | KeyTarget::Clicked(h)
            | KeyTarget::AmbiguousText(h)
            | KeyTarget::TopFallback(h) => h,
        }
    }
}

/// Choose the target window for background keyboard input (public #1155).
///
/// When an app is in the background, `GetGUIThreadInfo` reports null
/// `hwndFocus` and `hwndCaret`, and `hwndActive` is the outer frame window
/// (`Notepad`, `FreefallFixture`, etc.) which discards `WM_CHAR`. Prefer a
/// focused/caret control first, then a clicked text child, then a unique
/// visible writable text child (`RichEditD2DPT`, `Edit`), never guessing
/// blindly when multiple writable fields exist.
///
/// Never laxer than `first_window` with its ownership check: focus, caret or
/// active in another process (a WebView2 or browser embed, a preview
/// handler) refuses the line with `off_target_window`; a focus or caret of the
/// target's own is used as is; with neither, the active window (else `top`)
/// stays the fallback. `last_click` is the window under the last click or
/// double line only (as the core's `clicked`); when it is, holds or may be a
/// password field the line is refused rather than sent elsewhere, and when it
/// is lost (closed, or outside `top`) nothing is guessed: main's fallback.
pub fn background_key_target(
    thread: ThreadFocus,
    last_click: LastClick,
    children: &[ChildWindow],
    top: isize,
) -> Result<KeyTarget, &'static str> {
    let ThreadFocus { focus, caret, active } = thread;
    if [focus, caret, active].iter().any(|&(h, own)| h != 0 && !own) {
        return Err("off_target_window");
    }
    if let Some(h) = [focus.0, caret.0].into_iter().find(|h| *h != 0) {
        return Ok(KeyTarget::Focus(h));
    }
    let fallback = if active.0 != 0 { active.0 } else { top };
    let clicked = match last_click {
        LastClick::None => None,
        // The click went to the top window itself (a field it draws without
        // a window of its own, maybe a password box the gate asked about), to
        // a window that is gone or to one no longer under `top`: whatever it
        // was, never pick another field; main's fallback instead.
        LastClick::Window(c) if c == 0 || c == top => return Ok(KeyTarget::TopFallback(fallback)),
        LastClick::Lost => return Ok(KeyTarget::TopFallback(fallback)),
        LastClick::Window(c) => Some(c),
    };
    let writable: Vec<&ChildWindow> = children.iter().filter(|c| c.is_writable_text()).collect();
    let mut clicked_window = None;
    if let Some(clicked) = clicked {
        // A window this list does not hold could not be checked: fail closed.
        let Some(exact) = children.iter().find(|c| c.hwnd == clicked) else {
            return Err(MAY_BE_PASSWORD);
        };
        if exact.password || children.iter().any(|c| c.under_clicked && c.password) {
            return Err(MAY_BE_PASSWORD);
        }
        if exact.is_writable_text() {
            return Ok(KeyTarget::ClickedText(clicked));
        }
        let under: Vec<isize> = writable.iter().filter(|c| c.under_clicked).map(|c| c.hwnd).collect();
        if under.len() == 1 {
            return Ok(KeyTarget::ClickedText(under[0]));
        }
        clicked_window = Some(exact);
    }
    if writable.len() == 1 {
        return Ok(KeyTarget::UniqueText(writable[0].hwnd));
    }
    if writable.len() > 1 {
        return Ok(KeyTarget::AmbiguousText(fallback));
    }
    if let Some(c) = clicked_window
        && c.visible
        && c.enabled
    {
        return Ok(KeyTarget::Clicked(c.hwnd));
    }
    Ok(KeyTarget::TopFallback(fallback))
}

/// The file name of `path` without its final `.exe`: only `.exe` or `.EXE`
/// (the 0.2.0 rule), or with `any_case` also `.Exe`, `.eXe` and the rest.
fn exe_stem(path: &str, any_case: bool) -> &str {
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
    match file.rsplit_once('.') {
        Some((stem, ext)) if ext == "exe" || ext == "EXE" || (any_case && ext.eq_ignore_ascii_case("exe")) => stem,
        _ => file,
    }
}

/// `--private NAME`: the executable's file stem, case-insensitive
/// (`notepad`, `Notepad.exe`, `NOTEPAD.Exe` and a full path all match
/// notepad.exe). Every pair the 0.2.0 rule matched still matches, so a
/// mixed-case suffix only adds apps, never loses one.
pub fn exe_matches(image_path: &str, name: &str) -> bool {
    [false, true].into_iter().any(|any_case| {
        let want = exe_stem(name, any_case);
        !want.is_empty() && exe_stem(image_path, any_case).eq_ignore_ascii_case(want)
    })
}

/// Pick the app instance for `--private NAME`: the process of the topmost
/// visible window whose executable matches. `image` answers the image path
/// of a pid (QueryFullProcessImageNameW).
pub fn find_target(
    windows: &[(isize, WindowInfo)],
    name: &str,
    image: &dyn Fn(u32) -> Option<String>,
) -> Result<TargetBinding, String> {
    if let Some(refused) = refusal(name) {
        return Err(refused);
    }
    windows
        .iter()
        .filter(|(_, w)| w.on_screen)
        .find(|(_, w)| image(w.owner.pid).is_some_and(|p| exe_matches(&p, name)))
        .map(|(_, w)| w.owner)
        .ok_or_else(|| {
            let missing = format!("no visible window of an app named {name:?}; start it first");
            // Windows Terminal draws cmd, PowerShell and every other console
            // program it hosts, so those have no window of their own and
            // `--private cmd` finds nothing (public #919). Binding Windows
            // Terminal instead would share every Terminal window and every
            // tab, other programs' included, so Private mode never does that
            // and the hint does not suggest it.
            let terminal = windows
                .iter()
                .any(|(_, w)| w.on_screen && image(w.owner.pid).is_some_and(|p| exe_matches(&p, TERMINAL)));
            if terminal && !exe_matches(name, TERMINAL) {
                let stem = name.rsplit(['\\', '/']).next().unwrap_or(name);
                format!(
                    "{missing}. If it runs in Windows Terminal, Private mode cannot share it: Windows \
                     Terminal shows it inside a window whose tabs can hold other programs. Start it in \
                     a console window of its own (conhost.exe {stem}) and try again"
                )
            } else {
                missing
            }
        })
}

/// The executable that hosts console programs on Windows 11 (public #919).
const TERMINAL: &str = "WindowsTerminal";

/// Names Private mode never binds, whatever is on screen: each one draws
/// windows that belong to other programs.
fn refusal(name: &str) -> Option<String> {
    // Windows Terminal holds many tabs, each running its own program, so
    // binding it could show or type into the wrong tab (public #919).
    if exe_matches(name, TERMINAL) {
        return Some(
            "Private mode cannot share Windows Terminal: its tabs can hold other programs, so \
             the agent could see or type into the wrong one. Start the shell in a console window \
             of its own (for example conhost.exe powershell) and name the shell instead (--private \
             powershell)"
                .to_string(),
        );
    }
    // ApplicationFrameHost draws the frame of every Store app. A frame whose
    // app cannot be read (suspended, starting) stays with it, so binding it
    // could share another Store app's window (public #1240).
    if exe_matches(name, FRAME_HOST_IMAGE) {
        return Some(
            "Private mode cannot share ApplicationFrameHost: it draws the frame of every Store \
             app, so the agent could see another app. Name the Store app itself instead (for \
             example Notepad or CalculatorApp)"
                .to_string(),
        );
    }
    None
}

/// The most windows a no-match report lists.
const MAX_CONSIDERED: usize = 40;
/// The most characters of a window title a no-match report shows.
const MAX_TITLE: usize = 60;

/// [`find_target`] over the raw window list. When no window matches, the
/// error lists the visible top-level windows that were considered (title,
/// process file name, and why each does not count), so a user can report
/// what Freefall saw (public #1240, #863). `title` reads a window's title
/// (GetWindowTextW); it is only called on that failure path.
pub fn find_target_in(
    raws: &[RawWindow],
    name: &str,
    start_time: &dyn Fn(u32) -> Option<u64>,
    image: &dyn Fn(u32) -> Option<String>,
    title: &dyn Fn(isize) -> String,
) -> Result<TargetBinding, String> {
    if let Some(refused) = refusal(name) {
        return Err(refused);
    }
    find_target(&window_infos(raws, start_time), name, image).map_err(|missing| {
        let lines = considered(raws, start_time, image, title);
        if lines.is_empty() {
            return format!("{missing}. No visible window was found at all");
        }
        format!(
            "{missing}. Windows considered (titles can name your files; edit them before sharing \
             this):\n{}",
            lines.join("\n")
        )
    })
}

/// One line per visible top-level window, topmost first: title, process
/// file name (never the folder), pid, and why it counts or not.
fn considered(
    raws: &[RawWindow],
    start_time: &dyn Fn(u32) -> Option<u64>,
    image: &dyn Fn(u32) -> Option<String>,
    title: &dyn Fn(isize) -> String,
) -> Vec<String> {
    let visible: Vec<&RawWindow> = raws.iter().filter(|w| w.visible).collect();
    let mut lines: Vec<String> = visible
        .iter()
        .take(MAX_CONSIDERED)
        .map(|w| {
            let (pid, _) = owner(w);
            let path = image(pid);
            let file = path
                .as_deref()
                .map(|p| p.rsplit(['\\', '/']).next().unwrap_or(p).to_string())
                .unwrap_or_else(|| "(process not readable)".to_string());
            let state = if start_time(pid).is_none() {
                "process not readable, so never matched"
            } else if w.class == FRAME_HOST_CLASS && w.frame_host && pid == w.pid {
                "Store app frame whose app was not found (suspended or starting)"
            } else if w.cloaked {
                "cloaked (another desktop, or a suspended Store app)"
            } else if w.iconic {
                "minimized"
            } else if !w.on_screen() {
                "zero size"
            } else {
                "on screen"
            };
            let t = title(w.hwnd);
            let mut shown: String = t.chars().take(MAX_TITLE).collect();
            if t.chars().count() > MAX_TITLE {
                shown.push('…');
            }
            format!("  {shown:?} {file} (pid {pid}): {state}")
        })
        .collect();
    if visible.len() > MAX_CONSIDERED {
        lines.push(format!("  … and {} more", visible.len() - MAX_CONSIDERED));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(hwnd: isize, pid: u32, bounds: [i32; 4]) -> RawWindow {
        RawWindow {
            hwnd,
            pid,
            visible: true,
            bounds,
            ..Default::default()
        }
    }

    #[test]
    fn password_manager_windows_are_listed_by_image_and_title() {
        // FixtureApp windows run under the names of password managers, plus
        // Credential Manager (an Explorer window) and a minimized vault.
        let raws = vec![
            raw(1, 10, [0, 0, 400, 300]),
            raw(2, 11, [500, 0, 900, 300]),
            raw(3, 12, [0, 400, 300, 600]),
            raw(4, 13, [0, 0, 100, 100]),
            RawWindow {
                iconic: true,
                ..raw(5, 14, [0, 0, 50, 50])
            },
        ];
        let exe = |pid: u32| {
            Some(
                match pid {
                    10 => r"C:\fixture\1Password.exe",
                    11 => r"C:\fixture\FixtureApp.exe",
                    12 => r"C:\Windows\explorer.exe",
                    13 => r"C:\fixture\KeePassXC.exe",
                    _ => r"C:\fixture\Bitwarden.exe",
                }
                .to_string(),
            )
        };
        let title = |hwnd: isize| {
            if hwnd == 3 {
                "Credential Manager".into()
            } else {
                "FixtureApp".into()
            }
        };
        // KeePassXC (window 4) sits under 1Password's window: nothing of it shows.
        assert_eq!(
            password_manager_rects(&raws, &exe, &title),
            vec![[0.0, 0.0, 400.0, 300.0], [0.0, 400.0, 300.0, 200.0]]
        );
    }

    #[test]
    fn a_vault_under_another_window_is_hidden_only_where_it_shows() {
        // Top first: the FixtureApp window (a Private-mode target) over the
        // right part of a 1Password window; a click-through overlay and a
        // window left out of capture cover nothing.
        let raws = vec![
            RawWindow {
                see_through: true,
                ..raw(1, 20, [0, 0, 2000, 2000])
            },
            RawWindow {
                excluded_from_capture: true,
                ..raw(2, 21, [0, 0, 150, 150])
            },
            raw(3, 11, [200, 0, 600, 400]),
            raw(4, 10, [0, 0, 400, 300]),
        ];
        let exe = |pid: u32| {
            Some(
                if pid == 10 {
                    r"C:\fixture\1Password.exe"
                } else {
                    r"C:\fixture\FixtureApp.exe"
                }
                .to_string(),
            )
        };
        let title = |_| String::from("FixtureApp");
        assert_eq!(
            password_manager_rects(&raws, &exe, &title),
            vec![[0.0, 0.0, 200.0, 300.0]]
        );
    }

    #[test]
    fn private_mode_target_vaults_are_not_covered_by_other_apps_windows() {
        // Top first: another app's opaque window over 1Password (pid 11) and
        // over Explorer's Credential Manager (pid 12). Scoped to the vault's
        // own process, the other app covers nothing; unscoped both are hidden.
        let raws = vec![
            raw(1, 10, [0, 0, 800, 600]),
            raw(2, 11, [100, 100, 500, 400]),
            raw(3, 12, [0, 0, 100, 100]),
        ];
        let exe = |pid: u32| {
            Some(
                match pid {
                    10 => r"C:\fixture\Safari.exe",
                    11 => r"C:\fixture\1Password.exe",
                    _ => r"C:\Windows\explorer.exe",
                }
                .to_string(),
            )
        };
        let title = |hwnd: isize| {
            if hwnd == 3 {
                "Credential Manager".into()
            } else {
                String::new()
            }
        };
        assert_eq!(
            password_manager_rects_for(&raws, Some(11), &exe, &title),
            vec![[100.0, 100.0, 400.0, 300.0]]
        );
        assert_eq!(
            password_manager_rects_for(&raws, Some(12), &exe, &title),
            vec![[0.0, 0.0, 100.0, 100.0]]
        );
        assert!(password_manager_rects(&raws, &exe, &title).is_empty());
    }

    #[test]
    fn private_mode_normal_target_still_covers_a_background_vault() {
        // Top first: the FixtureApp target (pid 10) over the right part of a
        // 1Password window (pid 11). Its pixels are in the Private-mode
        // frame, so it still covers the vault; the left part is blacked out.
        let raws = vec![raw(1, 10, [200, 0, 600, 400]), raw(2, 11, [0, 0, 400, 300])];
        let exe = |pid: u32| {
            Some(
                if pid == 10 {
                    r"C:\fixture\FixtureApp.exe"
                } else {
                    r"C:\fixture\1Password.exe"
                }
                .to_string(),
            )
        };
        let title = |_| String::from("FixtureApp");
        assert_eq!(
            password_manager_rects_for(&raws, Some(10), &exe, &title),
            vec![[0.0, 0.0, 200.0, 300.0]]
        );
        let covered = vec![raw(1, 10, [-10, -10, 500, 500]), raw(2, 11, [0, 0, 400, 300])];
        assert!(password_manager_rects_for(&covered, Some(10), &exe, &title).is_empty());
    }

    #[test]
    fn private_mode_store_password_manager_matches_through_owner_not_frame_host() {
        // A Store password manager is drawn in an ApplicationFrameHost.exe
        // frame; owner() attributes the frame to the app's CoreWindow process.
        let host_pid = 500;
        let store_pid = 42;
        let other_store_pid = 43;
        let store_frame = |hwnd, app_pid, core, bounds| RawWindow {
            class: FRAME_HOST_CLASS.into(),
            frame_host: true,
            hosted: vec![(CORE_WINDOW_CLASS.into(), app_pid, core)],
            ..raw(hwnd, host_pid, bounds)
        };
        let exe = |pid: u32| {
            Some(
                if pid == host_pid {
                    r"C:\Windows\System32\ApplicationFrameHost.exe"
                } else if pid == store_pid {
                    r"C:\Program Files\WindowsApps\Microsoft.1Password_8wekyb3d8bbwe\1Password.exe"
                } else if pid == other_store_pid {
                    r"C:\Program Files\WindowsApps\Microsoft.WindowsCalculator_8wekyb3d8bbwe\CalculatorApp.exe"
                } else {
                    r"C:\fixture\Safari.exe"
                }
                .to_string(),
            )
        };
        let title = |_| String::new();
        let vault = store_frame(1, store_pid, 11, [0, 0, 400, 300]);

        // Private mode targets the Store password manager: another app's
        // opaque window and another Store app's frame in front of it (both
        // drawn by the same ApplicationFrameHost.exe) cover nothing.
        let raws = vec![
            raw(2, 10, [0, 0, 800, 600]),
            store_frame(3, other_store_pid, 13, [0, 0, 800, 600]),
            vault.clone(),
        ];
        assert_eq!(
            password_manager_rects_for(&raws, Some(store_pid), &exe, &title),
            vec![[0.0, 0.0, 400.0, 300.0]]
        );

        // Targeting the raw ApplicationFrameHost.exe pid is not the Store
        // app: the vault is covered as in non-target mode.
        let raws = vec![raw(2, 10, [200, 0, 600, 400]), vault.clone()];
        assert_eq!(
            password_manager_rects_for(&raws, Some(host_pid), &exe, &title),
            vec![[0.0, 0.0, 200.0, 300.0]]
        );
        assert_eq!(
            password_manager_rects(&raws, &exe, &title),
            vec![[0.0, 0.0, 200.0, 300.0]]
        );

        // The target app's own opaque Store window in front covers the
        // overlapping part of the vault (and is itself masked).
        let raws = vec![store_frame(4, store_pid, 14, [200, 0, 400, 300]), vault];
        assert_eq!(
            password_manager_rects_for(&raws, Some(store_pid), &exe, &title),
            vec![[200.0, 0.0, 200.0, 300.0], [0.0, 0.0, 200.0, 300.0]]
        );
    }

    #[test]
    fn filetime_joins_the_halves() {
        assert_eq!(filetime(0x0000_0001, 0x01DB_0000), 0x01DB_0000_0000_0001);
    }

    #[test]
    fn lists_visible_uncloaked_windows_with_their_instance() {
        let mut cloaked = raw(3, 20, [0, 0, 100, 100]);
        cloaked.cloaked = true;
        let mut minimized = raw(4, 10, [0, 0, 100, 100]);
        minimized.iconic = true;
        let mut hidden = raw(5, 10, [0, 0, 100, 100]);
        hidden.visible = false;
        let raws = [
            raw(1, 10, [100, 50, 500, 350]),
            raw(2, 99, [0, 0, 10, 10]),
            cloaked,
            minimized,
            hidden,
        ];
        let start = |pid: u32| (pid != 99).then_some(pid as u64 * 1000);
        let list = window_infos(&raws, &start);
        assert_eq!(list.len(), 3, "hidden and unreadable processes dropped: {list:?}");
        assert_eq!(
            list[0].1,
            WindowInfo {
                owner: TargetBinding {
                    pid: 10,
                    start_time: 10000
                },
                rect: [100.0, 50.0, 400.0, 300.0],
                on_screen: true
            }
        );
        assert!(!list[1].1.on_screen, "cloaked is not on screen");
        assert!(!list[2].1.on_screen, "minimized is not on screen");
    }

    #[test]
    fn a_store_app_frame_belongs_to_the_app_not_the_frame_host() {
        let mut frame = raw(1, 500, [0, 0, 300, 400]);
        frame.class = FRAME_HOST_CLASS.into();
        frame.frame_host = true;
        frame.hosted = vec![
            ("ApplicationFrameTitleBarWindow".into(), 500, 11),
            (CORE_WINDOW_CLASS.into(), 42, 12),
        ];
        assert_eq!(owner(&frame), (42, 12), "the app's process, read from its CoreWindow");
        // The class name alone is not enough: any program can register it.
        let mut imposter = frame.clone();
        imposter.frame_host = false;
        assert_eq!(
            owner(&imposter),
            (500, 1),
            "not ApplicationFrameHost.exe: never re-attributed"
        );
        let list = window_infos(&[frame.clone()], &|pid| Some(pid as u64));
        assert_eq!(
            (list[0].0, list[0].1.owner.pid),
            (1, 42),
            "the frame is listed (captured) as the app's window"
        );
        // Suspended: the CoreWindow is gone, the frame stays with the host.
        frame.hosted.truncate(1);
        assert_eq!(owner(&frame), (500, 1));
        // Only the frame class is re-attributed, never an ordinary window.
        let mut other = raw(2, 7, [0, 0, 1, 1]);
        other.hosted = vec![(CORE_WINDOW_CLASS.into(), 42, 12)];
        assert_eq!(owner(&other), (7, 2));
    }

    #[test]
    fn names_the_frame_host_image_in_any_folder_and_case() {
        assert!(is_frame_host_image(r"C:\Windows\System32\ApplicationFrameHost.exe"));
        assert!(is_frame_host_image(r"C:\WINDOWS\system32\applicationframehost.EXE"));
        // A look-alike name in a writable folder (not a user profile path, which the leak scan refuses).
        assert!(!is_frame_host_image(r"C:\Windows\Temp\ApplicationFrameHost.exe.evil"));
        assert!(!is_frame_host_image(r"C:\x\NotApplicationFrameHost.exe"));
        assert!(!is_frame_host_image(""));
    }

    #[test]
    fn binding_one_store_app_never_captures_another() {
        let frame = |hwnd, app_pid, core| RawWindow {
            class: FRAME_HOST_CLASS.into(),
            frame_host: true,
            hosted: vec![(CORE_WINDOW_CLASS.into(), app_pid, core)],
            ..raw(hwnd, 500, [0, 0, 100, 100])
        };
        let list = window_infos(&[frame(1, 42, 11), frame(2, 43, 12)], &|pid| Some(pid as u64));
        let calculator = TargetBinding {
            pid: 42,
            start_time: 42,
        };
        let order = paint_order(&list, calculator);
        assert_eq!(
            order.iter().map(|(h, _)| *h).collect::<Vec<_>>(),
            vec![1],
            "only Calculator's frame, not every Store app"
        );
        let host = TargetBinding {
            pid: 500,
            start_time: 500,
        };
        assert!(
            paint_order(&list, host).is_empty(),
            "the frame host owns no attributed frame"
        );
    }

    /// The desktop from public #1240: Store Notepad and Store Calculator,
    /// both drawn in frames that belong to ApplicationFrameHost (pid 500),
    /// a frame whose app is suspended, and a program that registers the
    /// frame's class name to pass for a Store app.
    fn store_desktop() -> Vec<RawWindow> {
        let frame = |hwnd, hosted: Vec<(String, u32, isize)>| RawWindow {
            class: FRAME_HOST_CLASS.into(),
            frame_host: true,
            hosted,
            ..raw(hwnd, 500, [0, 0, 400, 300])
        };
        let title_bar = ("ApplicationFrameTitleBarWindow".to_string(), 500, 90);
        vec![
            frame(1, vec![title_bar.clone(), (CORE_WINDOW_CLASS.into(), 42, 11)]),
            frame(2, vec![title_bar.clone(), (CORE_WINDOW_CLASS.into(), 43, 12)]),
            frame(3, vec![title_bar]),
            RawWindow {
                class: FRAME_HOST_CLASS.into(),
                hosted: vec![(CORE_WINDOW_CLASS.into(), 42, 11)],
                ..raw(4, 600, [0, 0, 400, 300])
            },
        ]
    }

    fn store_image(pid: u32) -> Option<String> {
        Some(
            match pid {
                500 => r"C:\Windows\System32\ApplicationFrameHost.exe",
                42 => r"C:\Program Files\WindowsApps\Microsoft.WindowsNotepad_8wekyb3d8bbwe\Notepad\Notepad.exe",
                43 => r"C:\Program Files\WindowsApps\Microsoft.WindowsCalculator_8wekyb3d8bbwe\CalculatorApp.exe",
                600 => r"C:\Tools\lookalike.exe",
                _ => return None,
            }
            .to_string(),
        )
    }

    #[test]
    fn store_notepad_is_found_through_the_frame_host_and_shares_only_its_frame() {
        let raws = store_desktop();
        let start = |pid: u32| Some(pid as u64 * 10);
        let notitle = |_| String::new();
        let notepad = find_target_in(&raws, "Notepad", &start, &store_image, &notitle).unwrap();
        assert_eq!(
            notepad,
            TargetBinding {
                pid: 42,
                start_time: 420
            },
            "the app, not the frame host"
        );
        // What Private mode captures: Notepad's frame only. Calculator's
        // frame, the suspended frame and the look-alike all belong to other
        // processes, although the look-alike hosts a CoreWindow of pid 42.
        let list = window_infos(&raws, &start);
        let shared: Vec<isize> = paint_order(&list, notepad).iter().map(|(h, _)| *h).collect();
        assert_eq!(shared, vec![1]);
        let calculator = find_target_in(&raws, "calculatorapp.exe", &start, &store_image, &notitle).unwrap();
        assert_eq!(calculator.pid, 43);
        let shared: Vec<isize> = paint_order(&list, calculator).iter().map(|(h, _)| *h).collect();
        assert_eq!(shared, vec![2]);
    }

    #[test]
    fn the_frame_host_itself_is_never_bound() {
        // Binding ApplicationFrameHost would share every frame it still
        // owns, such as another Store app's suspended or starting frame
        // (here window 3). Refused in any spelling, on screen or not.
        let raws = store_desktop();
        let start = |pid: u32| Some(pid as u64);
        for name in [
            "ApplicationFrameHost",
            "applicationframehost.EXE",
            r"C:\Windows\System32\ApplicationFrameHost.exe",
        ] {
            let e = find_target_in(&raws, name, &start, &store_image, &|_| String::new()).unwrap_err();
            assert!(e.contains("cannot share ApplicationFrameHost"), "{name}: {e}");
            assert!(!e.contains("Windows considered"), "a refusal lists nothing: {e}");
            let e = find_target(&window_infos(&raws, &start), name, &store_image).unwrap_err();
            assert!(e.contains("cannot share ApplicationFrameHost"), "{name}: {e}");
        }
    }

    #[test]
    fn no_match_lists_the_windows_considered() {
        let mut minimized = raw(5, 42, [0, 0, 400, 300]);
        minimized.iconic = true;
        let mut elsewhere = raw(6, 43, [0, 0, 400, 300]);
        elsewhere.cloaked = true;
        let mut hidden = raw(7, 44, [0, 0, 400, 300]);
        hidden.visible = false;
        let mut raws = store_desktop();
        raws.extend([minimized, elsewhere, hidden, raw(8, 77, [0, 0, 400, 300])]);
        // pid 77 (an elevated app, say) cannot be opened.
        let start = |pid: u32| (pid != 77).then_some(pid as u64);
        let title = |h: isize| match h {
            1 => "Untitled - Notepad".to_string(),
            5 => "notes.txt - Notepad".to_string(),
            8 => "x".repeat(100),
            _ => format!("window {h}"),
        };
        let e = find_target_in(&raws, "Word", &start, &store_image, &title).unwrap_err();
        assert!(
            e.starts_with("no visible window of an app named \"Word\"; start it first."),
            "{e}"
        );
        for line in [
            "  \"Untitled - Notepad\" Notepad.exe (pid 42): on screen",
            "  \"window 2\" CalculatorApp.exe (pid 43): on screen",
            "  \"window 3\" ApplicationFrameHost.exe (pid 500): Store app frame whose app was not found",
            "  \"window 4\" lookalike.exe (pid 600): on screen",
            "  \"notes.txt - Notepad\" Notepad.exe (pid 42): minimized",
            "  \"window 6\" CalculatorApp.exe (pid 43): cloaked",
        ] {
            assert!(e.contains(line), "missing {line:?} in:\n{e}");
        }
        assert!(!e.contains("window 7"), "hidden windows are not listed: {e}");
        assert!(
            e.contains(&format!(
                "  \"{}…\" (process not readable) (pid 77): process not readable",
                "x".repeat(60)
            )),
            "{e}"
        );
        assert!(!e.contains("WindowsApps"), "file names only, never folders: {e}");
        // Long lists are cut.
        let many: Vec<RawWindow> = (1..=50).map(|h| raw(h, 9, [0, 0, 1, 1])).collect();
        let e = find_target_in(&many, "Word", &start, &|_| None, &|_| String::new()).unwrap_err();
        assert_eq!(e.lines().count(), 1 + MAX_CONSIDERED + 1, "{e}");
        assert!(e.ends_with("  … and 10 more"), "{e}");
        let e = find_target_in(&[], "Word", &start, &store_image, &title).unwrap_err();
        assert!(e.ends_with("No visible window was found at all"), "{e}");
    }

    #[test]
    fn private_mode_paints_only_the_target_bottom_first() {
        let me = TargetBinding { pid: 10, start_time: 1 };
        let other = TargetBinding { pid: 11, start_time: 1 };
        let reused = TargetBinding { pid: 10, start_time: 2 };
        let w = |owner, x| WindowInfo {
            owner,
            rect: [x, 0.0, 10.0, 10.0],
            on_screen: true,
        };
        let list = vec![
            (1, w(me, 1.0)),
            (2, w(other, 2.0)),
            (3, w(reused, 3.0)),
            (4, w(me, 4.0)),
        ];
        assert_eq!(
            paint_order(&list, me),
            vec![(4, [4.0, 0.0, 10.0, 10.0]), (1, [1.0, 0.0, 10.0, 10.0])]
        );
    }

    #[test]
    fn keys_go_to_the_focus_then_caret_then_active_window() {
        assert_eq!(first_window(&[7, 8, 9], 1), 7);
        assert_eq!(
            first_window(&[0, 8, 9], 1),
            8,
            "no focus (app in the background): the caret's window"
        );
        assert_eq!(first_window(&[0, 0, 9], 1), 9);
        assert_eq!(first_window(&[0, 0, 0], 1), 1, "the topmost window last");
    }

    /// The 0.2.0 matcher, kept to check the new one against.
    fn exe_matches_0_2_0(image_path: &str, name: &str) -> bool {
        let file = image_path.rsplit(['\\', '/']).next().unwrap_or(image_path);
        let stem = file
            .strip_suffix(".exe")
            .or_else(|| file.strip_suffix(".EXE"))
            .unwrap_or(file);
        let want = name.rsplit(['\\', '/']).next().unwrap_or(name);
        let want = want
            .strip_suffix(".exe")
            .or_else(|| want.strip_suffix(".EXE"))
            .unwrap_or(want);
        !want.is_empty() && stem.eq_ignore_ascii_case(want)
    }

    #[test]
    fn private_only_adds_apps_never_loses_one() {
        // Every executable name and every --private name built from these
        // stems and suffixes, bare and as a full path: whatever 0.2.0 matched
        // still matches.
        let stems = ["notepad", "Notepad", "a.EXe", "a.exe", "a.Exe", "a", "", ".", "x.y"];
        let suffixes = [
            "", ".exe", ".EXE", ".Exe", ".eXe", ".exE", ".exe.exe", ".EXe.exe", ".exe.bak",
        ];
        let names: Vec<String> = stems
            .iter()
            .flat_map(|s| suffixes.iter().map(move |x| format!("{s}{x}")))
            .flat_map(|n| [n.clone(), format!(r"C:\Program Files\App\{n}"), format!("C:/apps/{n}")])
            .collect();
        let mut added = 0;
        for image in &names {
            for name in &names {
                let (old, new) = (exe_matches_0_2_0(image, name), exe_matches(image, name));
                assert!(
                    !old || new,
                    "{image:?} with --private {name:?} matched in 0.2.0 and no longer does"
                );
                added += usize::from(new && !old);
            }
        }
        assert!(added > 0, "the mixed-case suffixes add matches");
        // The pair a stem-only rule drops: an executable whose name ends in
        // a mixed-case `.EXe`, asked for with `.exe` added.
        assert!(exe_matches(r"C:\x\a.EXe", "a.EXe.exe"));
    }

    #[test]
    fn private_matches_a_full_path_and_a_bare_exe_name_in_any_case() {
        let image = r"C:\Windows\System32\NOTEPAD.Exe";
        for name in [
            "notepad",
            "Notepad.exe",
            "notepad.EXE",
            "NotePad.eXe",
            r"C:\Windows\System32\notepad.exe",
            "c:/windows/system32/Notepad.ExE",
        ] {
            assert!(exe_matches(image, name), "{name:?}");
        }
        assert!(!exe_matches(image, "notepad.com"));
        assert!(!exe_matches(image, r"C:\Windows\notepad++.exe"));
    }

    #[test]
    fn private_matches_a_mixed_case_exe_suffix_on_either_side() {
        assert!(exe_matches("notepad.exe", "C:/Windows/Notepad.Exe"));
        assert!(exe_matches(r"C:\Apps\笔记.Pro.eXe", "笔记.pro"));
        assert!(!exe_matches("editor.exe.bak", "editor"));
        assert!(!exe_matches("editor.exe.exe", "editor"));
        // 0.2.0 matched an executable named `.ExE` by that name; it still does.
        assert!(exe_matches(".ExE", ".ExE"));
    }

    #[test]
    fn finds_the_target_by_executable_name() {
        assert!(exe_matches(r"C:\Windows\System32\notepad.exe", "Notepad"));
        assert!(exe_matches(r"C:\x\freefall-fixture.exe", "freefall-fixture.exe"));
        assert!(!exe_matches(r"C:\x\notepad++.exe", "notepad"));
        assert!(!exe_matches(r"C:\x\a.exe", ""));
        let a = TargetBinding { pid: 1, start_time: 5 };
        let b = TargetBinding { pid: 2, start_time: 6 };
        let w = |owner, on_screen| WindowInfo {
            owner,
            rect: [0.0, 0.0, 1.0, 1.0],
            on_screen,
        };
        let list = vec![(1, w(a, false)), (2, w(b, true)), (3, w(a, true))];
        let image = |pid: u32| {
            Some(if pid == 1 {
                r"C:\a\notepad.exe".to_string()
            } else {
                r"C:\b\calc.exe".to_string()
            })
        };
        assert_eq!(find_target(&list, "notepad", &image).unwrap(), a);
        assert_eq!(find_target(&list, "Notepad.ExE", &image).unwrap(), a);
        assert!(
            find_target(&list, "word", &image)
                .unwrap_err()
                .ends_with("start it first")
        );
    }

    #[test]
    fn a_console_program_in_windows_terminal_is_never_bound_to_the_terminal() {
        // public #919, Windows 11: `--private cmd` and `--private powershell`
        // found nothing while both ran, because Windows Terminal owns their
        // windows. Private mode must never fall back to the Terminal (it
        // would share every Terminal window and every tab), and the hint
        // must not tell the user to bind it either.
        let terminal = TargetBinding { pid: 1, start_time: 5 };
        let w = |on_screen| WindowInfo {
            owner: terminal,
            rect: [0.0, 0.0, 1.0, 1.0],
            on_screen,
        };
        let list = vec![(1, w(true)), (2, w(true))];
        let image = |_| Some(r"C:\Program Files\WindowsApps\Terminal\WindowsTerminal.exe".to_string());
        for (name, stem) in [
            ("cmd", "cmd"),
            ("powershell.exe", "powershell.exe"),
            (r"C:\x\pwsh", "pwsh"),
        ] {
            let e = find_target(&list, name, &image).unwrap_err();
            assert!(e.contains("Private mode cannot share it"), "{e}");
            assert!(e.contains(&format!("(conhost.exe {stem})")), "{e}");
            assert!(!e.contains("--private"), "never points at the Terminal: {e}");
        }
        // Naming the Terminal itself is refused (see the test below).
        assert!(find_target(&list, "windowsterminal", &image).is_err());
        // No Terminal on screen: the plain message.
        let hidden = vec![(1, w(false))];
        assert!(
            find_target(&hidden, "cmd", &image)
                .unwrap_err()
                .ends_with("start it first")
        );
    }

    #[test]
    fn windows_terminal_itself_is_refused_in_any_case() {
        // Windows Terminal holds many tabs, so binding it could show or type
        // into the wrong one: `--private WindowsTerminal` is refused even
        // when a Terminal window is on screen, and no window is bound.
        let terminal = TargetBinding { pid: 1, start_time: 5 };
        let w = WindowInfo {
            owner: terminal,
            rect: [0.0, 0.0, 1.0, 1.0],
            on_screen: true,
        };
        let list = vec![(1, w.clone())];
        let image = |_| Some(r"C:\Program Files\WindowsApps\Terminal\WindowsTerminal.exe".to_string());
        for name in [
            "WindowsTerminal",
            "windowsterminal",
            "WINDOWSTERMINAL",
            "WindowsTerminal.exe",
            "windowsterminal.EXE",
            r"C:\Program Files\WindowsApps\Terminal\WindowsTerminal.exe",
        ] {
            let e = find_target(&list, name, &image).unwrap_err();
            assert!(e.contains("cannot share Windows Terminal"), "{name}: {e}");
            assert!(e.contains("console window of its own"), "{name}: {e}");
            assert!(!e.contains("--private WindowsTerminal"), "{name}: {e}");
        }
        // Refused with no Terminal on screen too.
        assert!(
            find_target(&[], "WindowsTerminal", &image)
                .unwrap_err()
                .contains("cannot share Windows Terminal")
        );
        // The shell's own console window (conhost) is still accepted.
        let shell = TargetBinding { pid: 2, start_time: 7 };
        let list = vec![(1, w.clone()), (2, WindowInfo { owner: shell, ..w })];
        let image = |pid: u32| {
            Some(if pid == 1 {
                r"C:\Program Files\WindowsApps\Terminal\WindowsTerminal.exe".to_string()
            } else {
                r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe".to_string()
            })
        };
        assert_eq!(find_target(&list, "powershell", &image).unwrap(), shell);
        assert_eq!(find_target(&list, "PowerShell.exe", &image).unwrap(), shell);
    }

    fn child(hwnd: isize, class: &str) -> ChildWindow {
        ChildWindow {
            hwnd,
            text_control: is_text_control_class(class),
            visible: true,
            enabled: true,
            has_area: true,
            password: false,
            read_only: false,
            under_clicked: false,
        }
    }

    /// No focus or caret (the app is in the background); `active` is the frame.
    fn bg(active: isize) -> ThreadFocus {
        ThreadFocus {
            active: (active, active != 0),
            ..ThreadFocus::default()
        }
    }

    #[test]
    fn background_key_target_selects_writable_child_and_skips_passwords() {
        // Focus or caret of the target's own wins first.
        let focus = ThreadFocus {
            focus: (7, true),
            active: (1, true),
            ..ThreadFocus::default()
        };
        assert_eq!(
            background_key_target(focus, LastClick::Window(9), &[child(10, "RichEditD2DPT")], 1),
            Ok(KeyTarget::Focus(7))
        );
        let caret = ThreadFocus {
            caret: (8, true),
            ..ThreadFocus::default()
        };
        assert_eq!(
            background_key_target(caret, LastClick::None, &[child(10, "RichEditD2DPT")], 1),
            Ok(KeyTarget::Focus(8))
        );

        // Windows 11 Notepad in background: inactive tab is hidden, active tab
        // RichEditD2DPT is unique visible writable text child (never outer frame 1).
        let mut hidden_tab = child(11, "RichEditD2DPT");
        hidden_tab.visible = false;
        let notepad_children = vec![
            child(10, "NotepadTextBox"),
            child(12, "RichEditD2DPT"),
            hidden_tab,
            child(13, "Windows.UI.Composition.DesktopWindowContentBridge"),
        ];
        assert_eq!(
            background_key_target(bg(1), LastClick::None, &notepad_children, 1),
            Ok(KeyTarget::UniqueText(12))
        );

        // Clicking the NotepadTextBox wrapper still selects its RichEditD2DPT child.
        let mut clicked_wrapper = notepad_children.clone();
        clicked_wrapper[0].under_clicked = true;
        clicked_wrapper[1].under_clicked = true;
        assert_eq!(
            background_key_target(bg(1), LastClick::Window(10), &clicked_wrapper, 1),
            Ok(KeyTarget::ClickedText(12))
        );

        // Password and read-only edits are never auto-selected; FreefallFixture's
        // single plain EDIT is chosen over its ES_PASSWORD field.
        let mut pw = child(21, "EDIT");
        pw.password = true;
        let mut ro = child(22, "Edit");
        ro.read_only = true;
        let fixture_children = vec![child(20, "EDIT"), pw, ro, child(23, "BUTTON")];
        assert_eq!(
            background_key_target(bg(1), LastClick::None, &fixture_children, 1),
            Ok(KeyTarget::UniqueText(20))
        );

        // Multiple writable fields without focus or click report AmbiguousText;
        // clicking one selects it cleanly.
        let two_fields = vec![child(30, "EDIT"), child(31, "EDIT")];
        assert_eq!(
            background_key_target(bg(1), LastClick::None, &two_fields, 1),
            Ok(KeyTarget::AmbiguousText(1))
        );
        let mut clicked_31 = two_fields.clone();
        clicked_31[1].under_clicked = true;
        assert_eq!(
            background_key_target(bg(1), LastClick::Window(31), &clicked_31, 1),
            Ok(KeyTarget::ClickedText(31))
        );

        // Custom pane with no Win32 Edit children uses last_clicked if non-top.
        let mut custom = vec![child(40, "CustomEditorPane")];
        custom[0].under_clicked = true;
        assert_eq!(
            background_key_target(bg(1), LastClick::Window(40), &custom, 1),
            Ok(KeyTarget::Clicked(40))
        );
        assert_eq!(
            background_key_target(bg(99), LastClick::None, &custom, 1),
            Ok(KeyTarget::TopFallback(99))
        );
        // A click on the frame itself is no click on a child.
        assert_eq!(
            background_key_target(bg(0), LastClick::Window(1), &custom, 1),
            Ok(KeyTarget::TopFallback(1))
        );
    }

    /// Review: a click that landed on the top window itself may have hit a
    /// password box it draws without a window of its own (the gate asked about
    /// the secure node under the click); the secret must never move on to the
    /// app's one plain `Edit` child.
    #[test]
    fn a_click_on_the_top_window_never_moves_keys_to_another_field() {
        let plain = [child(52, "Edit")];
        assert_eq!(
            background_key_target(bg(1), LastClick::None, &plain, 9),
            Ok(KeyTarget::UniqueText(52))
        );
        assert_eq!(
            background_key_target(bg(1), LastClick::Window(9), &plain, 9),
            Ok(KeyTarget::TopFallback(1))
        );
        assert_eq!(
            background_key_target(bg(0), LastClick::Window(9), &plain, 9),
            Ok(KeyTarget::TopFallback(9))
        );
    }

    /// Review of public #1155: main's `focus_window` refuses when the focus,
    /// caret or active window belongs to another process; the key target must
    /// too, and never move on to a child or the frame.
    #[test]
    fn background_key_target_refuses_focus_in_another_process() {
        let notepad = [child(10, "RichEditD2DPT")];
        // A WebView2 or browser embed child of another process holds focus.
        let foreign_focus = ThreadFocus {
            focus: (77, false),
            active: (1, true),
            ..ThreadFocus::default()
        };
        assert_eq!(
            background_key_target(foreign_focus, LastClick::None, &notepad, 1),
            Err("off_target_window")
        );
        assert_eq!(
            background_key_target(foreign_focus, LastClick::Window(10), &notepad, 1),
            Err("off_target_window")
        );
        let foreign_caret = ThreadFocus {
            caret: (78, false),
            ..ThreadFocus::default()
        };
        assert_eq!(
            background_key_target(foreign_caret, LastClick::None, &notepad, 1),
            Err("off_target_window")
        );
        let foreign_active = ThreadFocus {
            active: (79, false),
            ..ThreadFocus::default()
        };
        assert_eq!(
            background_key_target(foreign_active, LastClick::None, &notepad, 1),
            Err("off_target_window")
        );
        // Own focus with a foreign caret: still refused (stricter than main).
        let mixed = ThreadFocus {
            focus: (7, true),
            caret: (78, false),
            ..ThreadFocus::default()
        };
        assert_eq!(
            background_key_target(mixed, LastClick::None, &notepad, 1),
            Err("off_target_window")
        );
    }

    /// Review of public #1155: a WinForms (`WindowsForms10.EDIT...`) or VCL
    /// (`TEdit`) password box is no `Edit` by its own class. The caller reads
    /// the password state for every class (real class style, UI Automation);
    /// the chooser then refuses a clicked password field on every path and
    /// never moves the secret on to another field.
    #[test]
    fn background_key_target_refuses_a_clicked_password_field_of_any_class() {
        // WinForms password box: no Edit child by class name, so the PR took
        // the Clicked path; now refused.
        let mut winforms_pw = child(50, "WindowsForms10.EDIT.app.0.141b42a_r6_ad1");
        winforms_pw.text_control = false;
        winforms_pw.password = true;
        winforms_pw.under_clicked = true;
        assert_eq!(
            background_key_target(bg(1), LastClick::Window(50), &[winforms_pw.clone()], 1),
            Err(MAY_BE_PASSWORD)
        );
        // Same with a plain field elsewhere: never typed into the other field.
        let mut vcl_pw = child(51, "TEdit");
        vcl_pw.password = true;
        vcl_pw.under_clicked = true;
        let login = vec![child(52, "Edit"), vcl_pw];
        assert_eq!(
            background_key_target(bg(1), LastClick::Window(51), &login, 1),
            Err(MAY_BE_PASSWORD)
        );
        // The clicked window closed or is outside the top window now: never
        // guess the plain field, main's fallback (the frame) instead.
        assert_eq!(
            background_key_target(bg(1), LastClick::Lost, &login, 1),
            Ok(KeyTarget::TopFallback(1))
        );
        // A clicked container holding a password field is refused too.
        let mut panel = child(60, "TPanel");
        panel.under_clicked = true;
        let mut inner_pw = child(61, "Edit");
        inner_pw.password = true;
        inner_pw.under_clicked = true;
        let mut inner_user = child(62, "Edit");
        inner_user.under_clicked = true;
        assert_eq!(
            background_key_target(bg(1), LastClick::Window(60), &[panel, inner_pw, inner_user], 1),
            Err(MAY_BE_PASSWORD)
        );
        // A clicked window the list does not hold could not be checked.
        assert_eq!(
            background_key_target(bg(1), LastClick::Window(70), &[child(52, "Edit")], 1),
            Err(MAY_BE_PASSWORD)
        );
        // Unknown password state (the caller fails closed) counts as a password.
        let mut unread = child(80, "CustomEditorPane");
        unread.password = true;
        unread.under_clicked = true;
        assert_eq!(
            background_key_target(bg(1), LastClick::Window(80), &[unread], 1),
            Err(MAY_BE_PASSWORD)
        );
        // Focus on a password field is main's path: the gate's focus mark
        // covers it, so the chooser returns it as before.
        let focused = ThreadFocus {
            focus: (50, true),
            ..ThreadFocus::default()
        };
        assert_eq!(
            background_key_target(focused, LastClick::Window(50), &[winforms_pw], 1),
            Ok(KeyTarget::Focus(50))
        );
    }
}

#[cfg(test)]
mod shell_tests {
    use super::{ax_windows, is_shell_window, shared_windows};

    #[test]
    fn desktop_taskbar_and_desktop_window_classes_are_the_shell() {
        for class in [
            "Progman",
            "WorkerW",
            "Shell_TrayWnd",
            "Shell_SecondaryTrayWnd",
            "#32769",
        ] {
            assert!(is_shell_window(class), "{class}");
        }
        for class in [
            "CabinetWClass",
            "ExploreWClass",
            "Notepad",
            "Chrome_WidgetWin_1",
            "progman",
            "",
        ] {
            assert!(!is_shell_window(class), "{class}");
        }
    }

    #[test]
    fn file_explorer_reads_its_folder_window_not_the_desktop_icons() {
        // explorer.exe owns the desktop and the taskbars as well as the open
        // folder; the element table must come from the folder window.
        let explorer = [
            (1, "Progman"),
            (2, "Shell_TrayWnd"),
            (3, "CabinetWClass"),
            (4, "WorkerW"),
            (5, "Shell_SecondaryTrayWnd"),
            (6, "CabinetWClass"),
        ];
        assert_eq!(ax_windows(&explorer), vec![3, 6]);
    }

    #[test]
    fn without_a_folder_window_explorer_keeps_every_window() {
        // Windows 11 explorer.exe also owns XAML helper windows; with no folder
        // open, the desktop is still the thing to read, not a helper window.
        let no_folder = [
            (1, "Progman"),
            (2, "Shell_TrayWnd"),
            (3, "XamlExplorerHostIslandWindow"),
        ];
        assert_eq!(ax_windows(&no_folder), vec![1, 2, 3]);
    }

    #[test]
    fn with_a_folder_window_an_unnamed_window_is_left_out_too() {
        // A class that could not be read may be one of the shell's windows.
        let explorer = [(1, "Progman"), (2, ""), (3, "CabinetWClass"), (4, "ExploreWClass")];
        assert_eq!(ax_windows(&explorer), vec![3, 4]);
    }

    #[test]
    fn other_apps_and_a_shell_only_target_are_unchanged() {
        let notepad = [(7, "Notepad"), (8, "#32770")];
        assert_eq!(ax_windows(&notepad), vec![7, 8]);
        // Nothing but the desktop: still read it rather than nothing.
        let desktop = [(1, "Progman"), (2, "Shell_TrayWnd")];
        assert_eq!(ax_windows(&desktop), vec![1, 2]);
        assert!(ax_windows(&[]).is_empty());
    }

    #[test]
    fn private_file_explorer_captures_its_folder_window_not_the_desktop() {
        // public #3285, Windows 11 23H2: `--private explorer` with one folder
        // open. The taskbar and the desktop refuse a capture item, and the
        // desktop is the largest window, so the frame failed at once.
        let rect = |w: f64, h: f64| [0.0, 0.0, w, h];
        let order = vec![
            (1, rect(1536.0, 864.0)), // Progman, bottom
            (3, rect(753.0, 420.0)),  // CabinetWClass
            (2, rect(1536.0, 72.0)),  // Shell_TrayWnd, top
        ];
        let class = |h: isize| ["", "Progman", "Shell_TrayWnd", "CabinetWClass"][h as usize].to_string();
        assert_eq!(shared_windows(order.clone(), class), vec![(3, rect(753.0, 420.0))]);
        // No folder open: unchanged (the desktop is all there is to share).
        let desktop = vec![order[0], order[2]];
        assert_eq!(shared_windows(desktop.clone(), class), desktop);
        // Any other app keeps every window, in paint order.
        let notepad = vec![(7, rect(800.0, 600.0)), (8, rect(300.0, 200.0))];
        let classes = |h: isize| if h == 7 { "Notepad" } else { "#32770" }.to_string();
        assert_eq!(shared_windows(notepad.clone(), classes), notepad);
    }
}

#[cfg(test)]
mod layout_tests {
    use super::stale_monitor_keys;

    fn m(handle: isize, rect: [i32; 4]) -> (isize, [i32; 4]) {
        (handle, rect)
    }

    #[test]
    fn unchanged_layout_keeps_every_stream() {
        let a = vec![m(1, [0, 0, 100, 100]), m(2, [100, 0, 100, 100])];
        assert!(stale_monitor_keys(&a, &a).is_empty());
    }

    #[test]
    fn moved_monitor_drops_only_its_stream() {
        let old = vec![m(1, [0, 0, 100, 100]), m(2, [100, 156, 200, 200])];
        let new = vec![m(1, [0, 0, 100, 100]), m(2, [100, 0, 200, 200])];
        assert_eq!(stale_monitor_keys(&old, &new), vec![-2]);
    }

    #[test]
    fn replugged_or_reordered_monitors_drop_their_streams() {
        let old = vec![m(1, [0, 0, 100, 100]), m(2, [100, 0, 100, 100])];
        let new = vec![m(7, [0, 0, 100, 100]), m(8, [100, 0, 100, 100])];
        assert_eq!(stale_monitor_keys(&old, &new), vec![-1, -2]);
        let shorter = vec![m(1, [0, 0, 100, 100])];
        assert_eq!(stale_monitor_keys(&old, &shorter), vec![-2]);
    }
}
