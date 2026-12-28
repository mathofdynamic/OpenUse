//! What a client may capture and read.
//!
//! Two capture scopes. Full screen is the default: the display the user picked.
//! Private mode binds the session to one app instance (pid plus process start
//! time) and fails closed: frames hold only that process's windows, a frame
//! from anything else or after the process is gone stops capture for good, and
//! no window means no frame (never a fallback to the full display).
//!
//! Accessibility reads are always limited to the bound target: element tables
//! never hold another process's elements, and secure (password) fields and
//! everything under them are never listed. The OS crates normalize roles
//! (UI Automation control types, AT-SPI roles) before calling in here.

use crate::protocol::{AxElement, DisplayInfo};

/// One app instance. A pid alone can be reused; the start time pins it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TargetBinding {
    pub pid: u32,
    /// OS process start time (Windows: creation FILETIME, Linux: /proc start ticks).
    pub start_time: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CaptureScope {
    FullScreen {
        display: u32,
    },
    Private {
        display: u32,
        binding: TargetBinding,
        name: String,
    },
}

impl CaptureScope {
    pub fn binding(&self) -> Option<TargetBinding> {
        match self {
            CaptureScope::Private { binding, .. } => Some(*binding),
            CaptureScope::FullScreen { .. } => None,
        }
    }
    pub fn display(&self) -> u32 {
        match self {
            CaptureScope::FullScreen { display } | CaptureScope::Private { display, .. } => *display,
        }
    }
}

/// A top-level window as the OS lists it, rect in global points.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowInfo {
    pub owner: TargetBinding,
    pub rect: [f64; 4],
    pub on_screen: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CapturePlan {
    /// Area captured, `[x, y, w, h]` in global points.
    pub region: [f64; 4],
    /// Private mode: everything outside these rects (global points) is blacked out.
    pub keep: Option<Vec<[f64; 4]>>,
    /// Private mode: number of the target's windows in the frame.
    pub windows: Option<u32>,
    /// The visible parts of password manager windows (global points), read
    /// before the grab: blacked out of the frame in both scopes, before
    /// encoding. Empty when the user turned it off.
    pub hide: Vec<[f64; 4]>,
    /// Private mode: the bound target's pid. Its vaults are covered only by
    /// its own windows, since only those are in the frame. None in full screen.
    pub target_pid: Option<u32>,
    /// Hiding is on: the backend reads the windows again right after it
    /// grabs the pixels and blacks out both sets (one that opened during
    /// the grab is covered too).
    pub hide_password_managers: bool,
}

impl CapturePlan {
    /// `plan.hide` plus what `now` (the list read after the grab) adds, inside the region.
    pub fn hidden_after_grab(&self, now: impl FnOnce() -> Vec<[f64; 4]>) -> Vec<[f64; 4]> {
        let mut hide = self.hide.clone();
        if self.hide_password_managers {
            hide.extend(hidden_rects(&now(), self.region));
        }
        hide
    }
}

/// Password managers and the system's password windows, by process name
/// (the file name of the executable, case and punctuation ignored).
pub const PASSWORD_MANAGER_APPS: &[&str] = &[
    "1password",
    "bitwarden",
    "keepassxc",
    "keepass",
    "dashlane",
    "lastpass",
    "protonpass",
    // Windows: the credential prompt (Windows Security).
    "credentialuibroker",
    // Linux: GNOME Passwords and Keys, its prompt, KDE Wallet Manager.
    "seahorse",
    "gcrprompter",
    "kwalletmanager",
];

/// System password windows owned by a general process, by the exact window
/// title (case and punctuation ignored), and only for these owners: Explorer
/// shows Credential Manager, GNOME's Seahorse "Passwords and Keys", KDE's
/// wallet daemon "KDE Wallet". A browser page with the same words in its
/// title is not one.
pub const PASSWORD_MANAGER_TITLES: &[(&str, &str)] = &[
    ("explorer", "credentialmanager"),
    ("seahorse", "passwordsandkeys"),
    ("kwalletd", "kdewallet"),
];

fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether a window belongs to a password manager: `exe` is the owner's
/// executable path or name, `title` the window's title.
pub fn is_password_manager(exe: &str, title: &str) -> bool {
    let file = exe.rsplit(['/', '\\']).next().unwrap_or(exe);
    let stem = file
        .strip_suffix(".exe")
        .or_else(|| file.strip_suffix(".EXE"))
        .unwrap_or(file);
    let app = squash(stem);
    if !app.is_empty() && PASSWORD_MANAGER_APPS.iter().any(|m| app.starts_with(m)) {
        return true;
    }
    let title = squash(title);
    PASSWORD_MANAGER_TITLES
        .iter()
        .any(|(owner, t)| app.starts_with(owner) && title == *t)
}

/// The parts of `hide` inside `display`, for the plan.
pub fn hidden_rects(hide: &[[f64; 4]], display: [f64; 4]) -> Vec<[f64; 4]> {
    hide.iter().filter_map(|r| intersect(*r, display)).collect()
}

/// `rect` minus every rect in `above`: the part of a window that windows in
/// front of it leave visible, as non-overlapping rects (empty when covered).
pub fn visible_parts(rect: [f64; 4], above: &[[f64; 4]]) -> Vec<[f64; 4]> {
    let mut parts = vec![rect];
    for hole in above {
        let mut next = Vec::with_capacity(parts.len() + 3);
        for p in parts {
            let Some([hx, hy, hw, hh]) = intersect(p, *hole) else {
                next.push(p);
                continue;
            };
            let [x, y, w, h] = p;
            // Above, below, then left and right of the hole within its rows.
            if hy > y {
                next.push([x, y, w, hy - y]);
            }
            if hy + hh < y + h {
                next.push([x, hy + hh, w, y + h - (hy + hh)]);
            }
            if hx > x {
                next.push([x, hy, hx - x, hh]);
            }
            if hx + hw < x + w {
                next.push([hx + hw, hy, x + w - (hx + hw), hh]);
            }
        }
        parts = next;
    }
    parts
}

/// Password manager windows in a list ordered front to back, each as the
/// parts no window in front of it covers. `is_vault` names a password
/// manager window, `covers` a window whose pixels hide what is behind it
/// (on screen, opaque, captured); `rect` gives a window's rect. When
/// `scoped_to_target`, a target window (`is_target`) covers and is covered
/// only by the target's own windows: Private mode captures only its pixels.
pub fn visible_vaults_for<W>(
    front_to_back: &[W],
    is_vault: impl Fn(&W) -> bool,
    covers: impl Fn(&W) -> bool,
    is_target: impl Fn(&W) -> bool,
    scoped_to_target: bool,
    rect: impl Fn(&W) -> [f64; 4],
) -> Vec<[f64; 4]> {
    let mut out = Vec::new();
    let mut above: Vec<[f64; 4]> = Vec::new();
    let mut above_target: Vec<[f64; 4]> = Vec::new();
    for w in front_to_back {
        let target = scoped_to_target && is_target(w);
        if is_vault(w) {
            out.extend(visible_parts(rect(w), if target { &above_target } else { &above }));
        }
        if covers(w) {
            above.push(rect(w));
            if target {
                above_target.push(rect(w));
            }
        }
    }
    out
}

pub fn visible_vaults<W>(
    front_to_back: &[W],
    is_vault: impl Fn(&W) -> bool,
    covers: impl Fn(&W) -> bool,
    rect: impl Fn(&W) -> [f64; 4],
) -> Vec<[f64; 4]> {
    visible_vaults_for(front_to_back, is_vault, covers, |_| false, false, rect)
}

/// Black out `hide` (global points) in a frame of `width` x `height` pixels
/// that shows `region`; `bytes` pixels of `channels` bytes each, rows top
/// first. Rounded outward, so no edge of a hidden window survives.
pub fn black_out(pixels: &mut [u8], width: u32, height: u32, channels: usize, region: [f64; 4], hide: &[[f64; 4]]) {
    if region[2] <= 0.0 || region[3] <= 0.0 {
        return;
    }
    let sx = width as f64 / region[2];
    let sy = height as f64 / region[3];
    for r in hide {
        let Some([x, y, w, h]) = intersect(*r, region) else {
            continue;
        };
        let x0 = (((x - region[0]) * sx).floor().max(0.0) as usize).min(width as usize);
        let y0 = (((y - region[1]) * sy).floor().max(0.0) as usize).min(height as usize);
        let x1 = (((x + w - region[0]) * sx).ceil().max(0.0) as usize).min(width as usize);
        let y1 = (((y + h - region[1]) * sy).ceil().max(0.0) as usize).min(height as usize);
        for row in y0..y1 {
            let start = (row * width as usize + x0) * channels;
            let end = (row * width as usize + x1) * channels;
            if let Some(line) = pixels.get_mut(start..end) {
                line.fill(0);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Private mode and the target has no on-screen window: capture nothing.
    NoTargetWindow,
}

pub const CROP_PADDING_PT: f64 = 8.0;

fn intersect(a: [f64; 4], b: [f64; 4]) -> Option<[f64; 4]> {
    let x1 = a[0].max(b[0]);
    let y1 = a[1].max(b[1]);
    let x2 = (a[0] + a[2]).min(b[0] + b[2]);
    let y2 = (a[1] + a[3]).min(b[1] + b[3]);
    (x2 > x1 && y2 > y1).then_some([x1, y1, x2 - x1, y2 - y1])
}

/// Windows lists windows topmost first. For the first visible window of
/// this app instance, pick the display showing the largest part of it.
/// On equal areas keep the earlier display (primary first).
#[allow(dead_code)] // OpenUse: used by the runner, which is not vendored
pub(crate) fn private_display(binding: TargetBinding, displays: &[DisplayInfo], windows: &[WindowInfo]) -> Option<u32> {
    for window in windows.iter().filter(|w| w.owner == binding && w.on_screen) {
        let mut best = None;
        let mut area = 0.0;
        for d in displays {
            let [x, y] = d.origin;
            if let Some([_, _, w, h]) = intersect(window.rect, [x, y, d.width_pt, d.height_pt])
                && w * h > area
            {
                area = w * h;
                best = Some(d.id);
            }
        }
        if best.is_some() {
            return best;
        }
    }
    None
}

/// Decide what one frame may show.
pub fn plan_capture(
    scope: &CaptureScope,
    display_bounds: [f64; 4],
    windows: &[WindowInfo],
) -> Result<CapturePlan, Refusal> {
    let binding = match scope {
        CaptureScope::FullScreen { .. } => {
            return Ok(CapturePlan {
                region: display_bounds,
                keep: None,
                windows: None,
                hide: Vec::new(),
                target_pid: None,
                hide_password_managers: false,
            });
        }
        CaptureScope::Private { binding, .. } => *binding,
    };
    let mine: Vec<[f64; 4]> = windows
        .iter()
        .filter(|w| w.owner == binding && w.on_screen && w.rect[2] > 0.0 && w.rect[3] > 0.0)
        .filter_map(|w| intersect(w.rect, display_bounds))
        .collect();
    if mine.is_empty() {
        return Err(Refusal::NoTargetWindow);
    }
    let (mut x1, mut y1, mut x2, mut y2) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for r in &mine {
        x1 = x1.min(r[0]);
        y1 = y1.min(r[1]);
        x2 = x2.max(r[0] + r[2]);
        y2 = y2.max(r[1] + r[3]);
    }
    let p = CROP_PADDING_PT;
    let region = intersect([x1 - p, y1 - p, x2 - x1 + 2.0 * p, y2 - y1 + 2.0 * p], display_bounds)
        .ok_or(Refusal::NoTargetWindow)?;
    Ok(CapturePlan {
        region,
        windows: Some(mine.len() as u32),
        keep: Some(mine),
        hide: Vec::new(),
        target_pid: Some(binding.pid),
        hide_password_managers: false,
    })
}

/// Answers whether a pid is still the same process.
pub trait ProcessProbe {
    fn start_time(&self, pid: u32) -> Option<u64>;
}

/// Checks every frame before it is sent. In Private mode the first frame from
/// another process, or any frame after the target exited or its pid was
/// reused, latches the guard: capture stops for the rest of the session.
#[derive(Debug, Clone)]
pub struct FrameGuard {
    binding: Option<TargetBinding>,
    tripped: Option<String>,
}

impl FrameGuard {
    pub fn new(scope: &CaptureScope) -> Self {
        FrameGuard {
            binding: scope.binding(),
            tripped: None,
        }
    }
    pub fn tripped(&self) -> Option<&str> {
        self.tripped.as_deref()
    }
    /// `owner` is the process the capture backend says the frame came from.
    pub fn allow(&mut self, owner: Option<TargetBinding>, probe: &dyn ProcessProbe) -> bool {
        if self.tripped.is_some() {
            return false;
        }
        let Some(binding) = self.binding else { return true };
        let why = if owner != Some(binding) {
            Some("frame not from the bound target")
        } else if probe.start_time(binding.pid) != Some(binding.start_time) {
            Some("target exited or its pid was reused")
        } else {
            None
        };
        if let Some(why) = why {
            self.tripped = Some(why.to_string());
            return false;
        }
        true
    }
}

/// One accessibility node as an OS backend reads it, rect in frame pixels.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AxNode {
    /// Normalized role: button, field, link, tab, menuitem, cell, row, checkbox,
    /// radio, combobox, slider, text, image, group, window, ...
    pub role: String,
    pub title: Option<String>,
    pub label: Option<String>,
    pub placeholder: Option<String>,
    pub id: Option<String>,
    pub value: Option<String>,
    pub enabled: bool,
    /// Password or other protected text: listed by role (`SECURE_ROLE`) and
    /// frame only, never a name or value, and nothing under it is listed.
    pub secure: bool,
    /// It has keyboard focus (UIA HasKeyboardFocus or the target's focus
    /// window, AT-SPI STATE_FOCUSED). Read so the client knows when typing
    /// would land in a password field; never sent.
    pub focused: bool,
    pub owner: Option<TargetBinding>,
    pub rect: [i64; 4],
    /// A dialog, sheet or alert (AT-SPI dialog, alert or file chooser; a UI
    /// Automation dialog or modal window). Its title and text become the
    /// `dialog` of every element under it, as on macOS: the gate reads an OK
    /// button under "Delete Report 12? This cannot be undone." as a delete.
    pub dialog: bool,
    /// Out of view (UI Automation: scrolled or collapsed away), kept only so
    /// the brain's gate still reads its names (`gate_table`): never a row of
    /// the element table, though what is under it may be.
    pub offscreen: bool,
    /// Among what the read would have kept before out-of-view elements were
    /// left out (Windows: the first elements it looks at). `gate_table` lists
    /// these as before, so the gate never reads fewer names than it did.
    /// Backends that keep everything they read leave it false.
    pub first_read: bool,
    pub children: Vec<AxNode>,
}

/// Longest `dialog` text, in characters (as on macOS).
pub const DIALOG_LIMIT: usize = 200;
/// Nodes read under a dialog for its text.
const DIALOG_NODES: usize = 80;

/// A dialog's title (its name, else its description), then the text nodes
/// under it, whitespace collapsed, repeats dropped, on one line and capped
/// at DIALOG_LIMIT characters. A bounded walk that never reads under a
/// secure field nor into another process's nodes.
pub fn dialog_text(d: &AxNode, binding: TargetBinding) -> String {
    let own = d
        .title
        .as_deref()
        .filter(|t| !t.trim().is_empty())
        .or(d.label.as_deref());
    let mut parts: Vec<&str> = own.into_iter().collect();
    let mut stack: Vec<&AxNode> = d.children.iter().rev().collect();
    let mut seen = 0;
    while let Some(n) = stack.pop() {
        if seen >= DIALOG_NODES {
            break;
        }
        seen += 1;
        if n.secure || n.owner != Some(binding) {
            continue; // and nothing under it
        }
        if n.role == "text"
            && let Some(t) = n.title.as_deref().or(n.value.as_deref())
        {
            parts.push(t);
        }
        stack.extend(n.children.iter().rev());
    }
    let mut out: Vec<String> = Vec::new();
    for p in parts {
        let p = p.split_whitespace().collect::<Vec<_>>().join(" ");
        if !p.is_empty() && !out.contains(&p) {
            out.push(p);
        }
    }
    out.join(" ").chars().take(DIALOG_LIMIT).collect()
}

pub const MAX_ELEMENTS: usize = 150;
/// The role of a password field in the element table. The brain reads it as
/// a text field that always asks (credentials) and keeps no text with it.
pub const SECURE_ROLE: &str = "password";
/// The error of a line that would type into a password field without the
/// user's yes on that line (`WireCommand::confirmed`). Nothing is typed.
pub const SECURE_FIELD: &str = "secure_field";
/// The error of an element line on a password row in Background mode: it
/// would focus the field and bring the app to the front. A click into the
/// field (Background keys follow it) and then a confirmed `type` work.
pub const SECURE_BACKGROUND_FOCUS: &str = "background_focus: a password field is focused before typing, which would steal the foreground in Background mode; click it, then type";
const CONTROLS: [&str; 13] = [
    "button", "field", "link", "tab", "menuitem", "cell", "row", "checkbox", "radio", "combobox", "slider", "document",
    "terminal",
];
const CONTENT: [&str; 2] = ["text", "image"];

/// Build the numbered element table of the bound target: enabled controls,
/// then disabled ones, then text and images, each in reading order; at most
/// 150 (`truncated` when more). Nodes of other processes and their subtrees,
/// everything under a password field, nodes whose centre is outside the
/// frame, and nodes out of view (`AxNode::offscreen`, though not what is in
/// view under them) are dropped. A password field itself is listed by role
/// (`SECURE_ROLE`) and frame only, so the brain's gate can tell that a click
/// or typing lands in one; its name and value never leave. A node needs
/// positive dimensions to be listed, but its children can qualify
/// independently.
pub fn element_table(roots: &[AxNode], binding: TargetBinding, frame: [u32; 2]) -> (Vec<AxElement>, bool) {
    let found = rows(roots, binding, frame, &|n| !n.offscreen);
    let truncated = found.len() > MAX_ELEMENTS;
    (number(found), truncated)
}

/// The rows for the brain's safety gate only (`ax.elements` `offscreen`):
/// the table the read gave before out-of-view nodes were dropped (its
/// `first_read` nodes, out of view or not, by the same rules and limit),
/// less the rows `table` already holds. The gate reads their names: a weak
/// field name ("Expiry date") asks when "Card number" is on the page, also
/// scrolled out of view. Unnumbered, so no element line can name one.
pub fn gate_table(roots: &[AxNode], binding: TargetBinding, frame: [u32; 2], table: &[AxElement]) -> Vec<AxElement> {
    let before = number(rows(roots, binding, frame, &|n| n.first_read));
    let same = |a: &AxElement, b: &AxElement| {
        (&a.role, &a.title, &a.label, &a.placeholder, &a.id, a.x, a.y, a.w, a.h)
            == (&b.role, &b.title, &b.label, &b.placeholder, &b.id, b.x, b.y, b.w, b.h)
    };
    before
        .into_iter()
        .filter(|e| !table.iter().any(|t| same(t, e)))
        .map(|e| AxElement { n: None, ..e })
        .collect()
}

type Found<'a> = Vec<(u8, &'a AxNode, Option<String>)>;

/// The nodes of the bound target that make a row (`listed`: which may),
/// sorted as the table lists them.
fn rows<'a>(
    roots: &'a [AxNode],
    binding: TargetBinding,
    frame: [u32; 2],
    listed: &dyn Fn(&AxNode) -> bool,
) -> Found<'a> {
    let mut found: Found = Vec::new();
    /// `dialog`: the text of the innermost dialog `n` sits in. A dialog with
    /// no text keeps the one around it: the field is never dropped.
    fn walk<'a>(
        n: &'a AxNode,
        binding: TargetBinding,
        frame: [u32; 2],
        listed: &dyn Fn(&AxNode) -> bool,
        dialog: Option<&str>,
        out: &mut Found<'a>,
    ) {
        if n.owner != Some(binding) {
            return; // the whole subtree
        }
        let [x, y, w, h] = n.rect;
        let (cx, cy) = (x + w / 2, y + h / 2);
        let inside = w > 0 && h > 0 && cx >= 0 && cy >= 0 && cx < frame[0] as i64 && cy < frame[1] as i64 && listed(n);
        if n.secure {
            if inside && w > 1 && h > 1 {
                out.push((if n.enabled { 0 } else { 1 }, n, None));
            }
            return; // nothing under it
        }
        let group = if CONTROLS.contains(&n.role.as_str()) {
            Some(if n.enabled { 0 } else { 1 })
        } else if CONTENT.contains(&n.role.as_str()) {
            Some(2)
        } else {
            None
        };
        if let (Some(g), true) = (group, inside) {
            out.push((g, n, dialog.map(str::to_string)));
        }
        let own = n.dialog.then(|| dialog_text(n, binding)).filter(|t| !t.is_empty());
        let inner = own.as_deref().or(dialog);
        for c in &n.children {
            walk(c, binding, frame, listed, inner, out);
        }
    }
    for r in roots {
        walk(r, binding, frame, listed, None, &mut found);
    }
    found.sort_by_key(|(g, n, _)| (*g, n.rect[1], n.rect[0]));
    found
}

/// The first MAX_ELEMENTS rows, numbered from 1.
fn number(found: Found) -> Vec<AxElement> {
    found
        .into_iter()
        .take(MAX_ELEMENTS)
        .enumerate()
        .map(|(i, (_, n, dialog))| {
            if n.secure {
                // Role and frame only: no name, value or dialog text.
                AxElement {
                    n: Some(i as u32 + 1),
                    role: SECURE_ROLE.to_string(),
                    x: n.rect[0],
                    y: n.rect[1],
                    w: n.rect[2],
                    h: n.rect[3],
                    ..Default::default()
                }
            } else {
                AxElement {
                    n: Some(i as u32 + 1),
                    role: n.role.clone(),
                    title: n.title.clone(),
                    label: n.label.clone(),
                    placeholder: n.placeholder.clone(),
                    id: n.id.clone(),
                    value: n.value.clone(),
                    enabled: (!n.enabled).then_some(false),
                    dialog,
                    x: n.rect[0],
                    y: n.rect[1],
                    w: n.rect[2],
                    h: n.rect[3],
                }
            }
        })
        .collect()
}

/// Whether typing would land in a password field of the bound target: one
/// that has keyboard focus, or the one under `clicked` (the last click, in
/// the frame pixels the tree was read in). Only roles, frames and focus are
/// read; other processes' nodes are skipped.
pub fn types_into_secure(roots: &[AxNode], binding: TargetBinding, clicked: Option<(i64, i64)>) -> bool {
    fn walk(n: &AxNode, binding: TargetBinding, clicked: Option<(i64, i64)>) -> bool {
        if n.owner != Some(binding) {
            return false;
        }
        if n.secure {
            let [x, y, w, h] = n.rect;
            return n.focused || clicked.is_some_and(|(cx, cy)| cx >= x && cy >= y && cx < x + w && cy < y + h);
        }
        n.children.iter().any(|c| walk(c, binding, clicked))
    }
    roots.iter().any(|r| walk(r, binding, clicked))
}

/// Longest name `focused_element` reports, in characters.
pub const FOCUS_NAME_LIMIT: usize = 120;

/// The bound target's focused element for `client.state` `ax_focus`: its role
/// and its name (title, label or placeholder, else the nearest named
/// ancestor's), never its value. The innermost focused node counts. A
/// password field is reported by role only (`SECURE_ROLE`, no name), also
/// when something under it has focus. Nodes of other processes and their
/// subtrees are skipped. None when nothing of the target has focus.
pub fn focused_element(roots: &[AxNode], binding: TargetBinding) -> Option<(String, String)> {
    fn own_name(n: &AxNode) -> Option<String> {
        [&n.title, &n.label, &n.placeholder]
            .into_iter()
            .flatten()
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            .find(|s| !s.is_empty())
    }
    fn any_focused(n: &AxNode) -> bool {
        n.focused || n.children.iter().any(any_focused)
    }
    fn walk(n: &AxNode, binding: TargetBinding, named: Option<&str>) -> Option<(String, String)> {
        if n.owner != Some(binding) {
            return None;
        }
        if n.secure {
            return any_focused(n).then(|| (SECURE_ROLE.to_string(), String::new()));
        }
        let own = own_name(n);
        let named = own.as_deref().or(named);
        if let Some(inner) = n.children.iter().find_map(|c| walk(c, binding, named)) {
            return Some(inner);
        }
        n.focused.then(|| {
            let name = named.unwrap_or_default().chars().take(FOCUS_NAME_LIMIT).collect();
            (n.role.clone(), name)
        })
    }
    roots.iter().find_map(|r| walk(r, binding, None))
}

/// `client.state.frontmost_app`: the target's name when it is frontmost, else
/// None. Another app's name never leaves the client.
pub fn frontmost_for_wire(frontmost: Option<TargetBinding>, scope: &CaptureScope) -> Option<String> {
    match scope {
        CaptureScope::Private { binding, name, .. } if frontmost == Some(*binding) => Some(name.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: TargetBinding = TargetBinding {
        pid: 42,
        start_time: 1000,
    };
    const OTHER: TargetBinding = TargetBinding { pid: 7, start_time: 5 };
    const REUSED: TargetBinding = TargetBinding {
        pid: 42,
        start_time: 2000,
    };

    fn private() -> CaptureScope {
        CaptureScope::Private {
            display: 1,
            binding: APP,
            name: "FixtureApp".into(),
        }
    }

    struct Probe(Option<u64>);
    impl ProcessProbe for Probe {
        fn start_time(&self, _pid: u32) -> Option<u64> {
            self.0
        }
    }

    #[test]
    fn full_screen_is_the_default_scope_and_captures_the_display() {
        let plan = plan_capture(
            &CaptureScope::FullScreen { display: 1 },
            [0.0, 0.0, 1920.0, 1080.0],
            &[],
        )
        .unwrap();
        assert_eq!(
            plan,
            CapturePlan {
                region: [0.0, 0.0, 1920.0, 1080.0],
                keep: None,
                windows: None,
                hide: Vec::new(),
                target_pid: None,
                hide_password_managers: false,
            }
        );
    }

    #[test]
    fn private_display_follows_the_top_window_of_the_bound_instance() {
        let display = |id, origin| DisplayInfo {
            id,
            origin,
            width_pt: 1280.0,
            height_pt: 800.0,
            scale: 1.0,
        };
        let displays = [display(1, [0.0, 0.0]), display(7, [-1280.0, -200.0])];
        let win = |owner, rect, on_screen| WindowInfo { owner, rect, on_screen };
        let primary = [50.0, 50.0, 800.0, 500.0];
        let windows = [
            win(OTHER, primary, true),
            win(REUSED, primary, true),
            win(APP, primary, false),
            win(APP, [10.0, -150.0, 100.0, 50.0], true), // gap between displays
            win(APP, [-320.0, 50.0, 400.0, 200.0], true),
            win(APP, primary, true),
        ];
        assert_eq!(private_display(APP, &displays, &windows), Some(7));
        assert_eq!(private_display(APP, &displays, &windows[..4]), None);
        let tie = win(APP, [-100.0, 10.0, 200.0, 50.0], true);
        assert_eq!(private_display(APP, &displays, &[tie]), Some(1));
    }

    #[test]
    fn private_mode_crops_to_the_target_and_fails_closed() {
        let win = |owner, rect, on_screen| WindowInfo { owner, rect, on_screen };
        let windows = [
            win(APP, [100.0, 100.0, 400.0, 300.0], true),
            win(APP, [600.0, 120.0, 100.0, 100.0], true),
            win(OTHER, [0.0, 0.0, 1920.0, 1080.0], true),
            win(REUSED, [50.0, 50.0, 10.0, 10.0], true),
            win(APP, [900.0, 900.0, 50.0, 50.0], false),
        ];
        let plan = plan_capture(&private(), [0.0, 0.0, 1920.0, 1080.0], &windows).unwrap();
        assert_eq!(plan.region, [92.0, 92.0, 616.0, 316.0]);
        assert_eq!(plan.windows, Some(2));
        assert_eq!(plan.target_pid, Some(APP.pid));
        assert_eq!(plan.keep.unwrap().len(), 2);
        // Only other apps' windows, or the target minimized: nothing at all.
        assert_eq!(
            plan_capture(&private(), [0.0, 0.0, 1920.0, 1080.0], &windows[2..]),
            Err(Refusal::NoTargetWindow)
        );
    }

    #[test]
    fn frame_guard_latches_on_a_foreign_frame_or_pid_reuse() {
        let alive = Probe(Some(1000));
        let mut g = FrameGuard::new(&private());
        assert!(g.allow(Some(APP), &alive));
        assert!(!g.allow(Some(OTHER), &alive));
        assert!(!g.allow(Some(APP), &alive), "stays stopped for good");
        let mut g = FrameGuard::new(&private());
        assert!(!g.allow(Some(APP), &Probe(Some(2000))), "pid reused");
        let mut g = FrameGuard::new(&private());
        assert!(!g.allow(None, &alive), "unknown owner");
        let mut g = FrameGuard::new(&CaptureScope::FullScreen { display: 1 });
        assert!(g.allow(None, &Probe(None)));
    }

    fn node(role: &str, title: &str, owner: TargetBinding, rect: [i64; 4]) -> AxNode {
        AxNode {
            role: role.into(),
            title: Some(title.into()),
            enabled: true,
            owner: Some(owner),
            rect,
            ..Default::default()
        }
    }

    #[test]
    fn element_table_holds_only_the_target_and_lists_password_fields_by_role_and_frame_only() {
        let mut login = node("group", "login", APP, [0, 0, 400, 300]);
        let mut password = node("field", "Password", APP, [10, 50, 200, 20]);
        password.secure = true;
        password.label = Some("Your password".into());
        password.placeholder = Some("hunter2 hint".into());
        password.id = Some("pw".into());
        password.value = Some("hunter2".into());
        password.children.push(node("text", "inner", APP, [12, 52, 10, 10]));
        let mut other_pw = node("field", "Other password", OTHER, [10, 250, 200, 20]);
        other_pw.secure = true;
        let mut disabled = node("button", "Later", APP, [10, 10, 50, 20]);
        disabled.enabled = false;
        login.children = vec![
            node("text", "Welcome", APP, [10, 0, 80, 10]),
            password,
            node("button", "Sign in", APP, [100, 100, 60, 20]),
            disabled,
            node("field", "User", APP, [10, 20, 200, 20]),
            node("button", "Other app", OTHER, [10, 200, 60, 20]),
            other_pw,
            node("button", "Offscreen", APP, [5000, 5000, 10, 10]),
        ];
        let (table, truncated) = element_table(&[login], APP, [400, 300]);
        let names: Vec<_> = table
            .iter()
            .map(|e| (e.n.unwrap(), e.role.as_str(), e.title.clone(), e.enabled))
            .collect();
        assert_eq!(
            names,
            vec![
                (1, "field", Some("User".to_string()), None),
                (2, SECURE_ROLE, None, None),
                (3, "button", Some("Sign in".to_string()), None),
                (4, "button", Some("Later".to_string()), Some(false)),
                (5, "text", Some("Welcome".to_string()), None),
            ]
        );
        // The password row: role and frame, nothing else, nothing under it.
        assert_eq!(
            table[1],
            AxElement {
                n: Some(2),
                role: "password".into(),
                x: 10,
                y: 50,
                w: 200,
                h: 20,
                ..Default::default()
            }
        );
        let wire = serde_json::to_string(&table).unwrap();
        for secret in ["hunter2", "Your password", "\"pw\"", "inner", "Other password"] {
            assert!(!wire.contains(secret), "{secret} leaked: {wire}");
        }
        assert!(!truncated);
        let many: Vec<AxNode> = (0..200).map(|i| node("button", "b", APP, [i, 0, 1, 1])).collect();
        let (table, truncated) = element_table(&many, APP, [400, 300]);
        assert_eq!((table.len(), truncated), (MAX_ELEMENTS, true));
    }

    #[test]
    fn elements_in_a_dialog_carry_its_title_and_text() {
        let mut win = node("window", "Reports", APP, [0, 0, 400, 300]);
        let mut dialog = node("group", "Delete report", APP, [50, 50, 300, 200]);
        dialog.dialog = true;
        let mut pw = node("field", "Password", APP, [60, 100, 100, 20]);
        pw.secure = true;
        pw.children.push(node("text", "hunter2", APP, [60, 100, 10, 10]));
        dialog.children = vec![
            node("text", "Delete  \"Report 12\"?", APP, [60, 60, 200, 20]),
            node("text", "This cannot\nbe undone.", APP, [60, 80, 200, 20]),
            node("text", "Delete report", APP, [60, 90, 200, 5]), // the title again: once
            pw,
            node("text", "Other app", OTHER, [60, 120, 50, 10]),
            node("button", "OK", APP, [60, 150, 50, 20]),
        ];
        win.children = vec![node("button", "New", APP, [10, 10, 50, 20]), dialog];
        let (table, _) = element_table(&[win], APP, [400, 300]);
        let ok = table.iter().find(|e| e.title.as_deref() == Some("OK")).unwrap();
        let text = "Delete report Delete \"Report 12\"? This cannot be undone.";
        assert_eq!(ok.dialog.as_deref(), Some(text));
        let new = table.iter().find(|e| e.title.as_deref() == Some("New")).unwrap();
        assert_eq!(new.dialog, None, "outside the dialog");
        assert!(
            serde_json::to_value(new).unwrap().get("dialog").is_none(),
            "omitted outside"
        );
        assert_eq!(serde_json::to_value(ok).unwrap()["dialog"], text);
        // The password row in it: role and frame only, no dialog text.
        let pw = table.iter().find(|e| e.role == SECURE_ROLE).unwrap();
        assert_eq!((pw.title.as_deref(), pw.dialog.as_deref()), (None, None));
        assert!(!serde_json::to_string(&table).unwrap().contains("hunter2"));
    }

    #[test]
    fn dialog_text_is_capped_and_an_empty_inner_dialog_keeps_the_outer_one() {
        let mut outer = node("window", "Erase disk?", APP, [0, 0, 400, 300]);
        outer.dialog = true;
        let mut inner = node("group", "", APP, [0, 0, 400, 300]);
        inner.title = None;
        inner.dialog = true;
        inner.children = vec![node("button", "Erase", APP, [10, 10, 50, 20])];
        outer.children = vec![inner];
        let (table, _) = element_table(&[outer], APP, [400, 300]);
        assert_eq!(table[0].dialog.as_deref(), Some("Erase disk?"));
        let mut long = node("window", &"x".repeat(500), APP, [0, 0, 400, 300]);
        long.dialog = true;
        assert_eq!(dialog_text(&long, APP).chars().count(), DIALOG_LIMIT);
    }

    #[test]
    fn typing_lands_in_a_password_field_when_it_has_focus_or_was_clicked() {
        let mut window = node("window", "Sign in", APP, [0, 0, 400, 300]);
        let mut password = node("field", "Password", APP, [10, 50, 200, 20]);
        password.secure = true;
        let mut foreign = node("field", "Other", OTHER, [10, 200, 200, 20]);
        foreign.secure = true;
        foreign.focused = true;
        let mut user = node("field", "User", APP, [10, 20, 200, 20]);
        user.focused = true;
        window.children = vec![user, password, foreign];
        let roots = [window];
        assert!(!types_into_secure(&roots, APP, None), "a focused plain field");
        assert!(
            types_into_secure(&roots, APP, Some((20, 55))),
            "clicked into the password field"
        );
        assert!(
            !types_into_secure(&roots, APP, Some((20, 25))),
            "clicked into the user field"
        );
        assert!(
            !types_into_secure(&roots, APP, Some((20, 205))),
            "another app's field is never read"
        );
        let mut focused = roots.clone();
        focused[0].children[1].focused = true;
        assert!(types_into_secure(&focused, APP, None), "the password field has focus");
        assert!(types_into_secure(&focused, APP, Some((20, 25))));
    }

    #[test]
    fn empty_controls_do_not_count_toward_the_element_limit() {
        let mut roots = vec![node("button", "Empty", APP, [0; 4]); MAX_ELEMENTS];
        roots.push(node("button", "Save", APP, [20, 20, 80, 30]));

        let (table, truncated) = element_table(&roots, APP, [400, 300]);
        assert!(!truncated);
        assert_eq!(table.len(), 1);
        assert_eq!(table[0].n, Some(1));
        assert_eq!(table[0].title.as_deref(), Some("Save"));
    }

    #[test]
    fn non_positive_bounds_skip_the_node_but_keep_visible_children() {
        for (w, h) in [(0, 10), (10, 0), (-1, 10), (10, -1)] {
            let mut parent = node("row", "Empty", APP, [10, 10, w, h]);
            parent.children.push(node("button", "Child", APP, [20, 20, 1, 1]));

            let (table, _) = element_table(&[parent], APP, [400, 300]);
            assert_eq!(table.len(), 1);
            assert_eq!(table[0].title.as_deref(), Some("Child"));
        }
    }

    #[test]
    fn the_focused_element_is_named_by_role_and_name_never_by_value() {
        // public #3003, #1966: the gate asked before every spaced `type`
        // because a Windows or Linux client never said what had focus.
        let mut window = node("window", "Untitled - Notepad", APP, [0, 0, 400, 300]);
        let mut editor = node("document", "", APP, [0, 20, 400, 280]);
        editor.value = Some("secret draft".into());
        editor.focused = true;
        let mut foreign = node("button", "Send", OTHER, [0, 0, 10, 10]);
        foreign.focused = true;
        window.children = vec![foreign, editor];
        let roots = [window];
        // No name of its own: the nearest named ancestor's. Never the value.
        assert_eq!(
            focused_element(&roots, APP),
            Some(("document".to_string(), "Untitled - Notepad".to_string()))
        );
        // Its own name first, whitespace folded and the length capped.
        let mut named = roots.clone();
        named[0].children[1].label = Some(format!("Text  editor {}", "x".repeat(300)));
        let (_, name) = focused_element(&named, APP).unwrap();
        assert!(name.starts_with("Text editor x"), "{name}");
        assert_eq!(name.chars().count(), FOCUS_NAME_LIMIT);
        // The innermost focused node counts (UIA can mark a pane and its edit).
        let mut nested = roots.clone();
        nested[0].focused = true;
        assert_eq!(focused_element(&nested, APP).unwrap().0, "document");
        // A password field: its role only, whatever has focus under it.
        let mut password = node("field", "Password", APP, [10, 50, 200, 20]);
        password.secure = true;
        let mut inner = node("text", "hunter2", APP, [10, 50, 200, 20]);
        inner.focused = true;
        password.children = vec![inner];
        assert_eq!(
            focused_element(&[password], APP),
            Some((SECURE_ROLE.to_string(), String::new()))
        );
        // Another app's focus is never read; no focus at all is None.
        let mut other = node("window", "Mail", OTHER, [0, 0, 400, 300]);
        other.focused = true;
        assert_eq!(focused_element(&[other], APP), None);
        assert_eq!(
            focused_element(&[node("window", "Notepad", APP, [0, 0, 9, 9])], APP),
            None
        );
    }

    #[test]
    fn other_apps_names_never_reach_the_wire() {
        assert_eq!(frontmost_for_wire(Some(APP), &private()), Some("FixtureApp".into()));
        assert_eq!(frontmost_for_wire(Some(OTHER), &private()), None);
        assert_eq!(
            frontmost_for_wire(Some(OTHER), &CaptureScope::FullScreen { display: 1 }),
            None
        );
    }

    #[test]
    fn password_managers_are_known_by_process_name_or_system_title() {
        for exe in [
            r"C:\Program Files\1Password\app\8\1Password.exe",
            r"C:\Program Files\Bitwarden\Bitwarden.exe",
            r"C:\Program Files\KeePassXC\KeePassXC.exe",
            r"C:\Program Files\KeePass Password Safe 2\KeePass.exe",
            "Dashlane.exe",
            "LastPass.exe",
            r"C:\Program Files\Proton\Pass\Proton Pass.exe",
            r"C:\Windows\System32\CredentialUIBroker.exe",
            "/usr/bin/keepassxc",
            "/opt/1Password/1password",
            "/usr/bin/seahorse",
            "/usr/libexec/gcr-prompter",
            "/usr/bin/kwalletmanager5",
        ] {
            assert!(is_password_manager(exe, ""), "{exe}");
        }
        assert!(is_password_manager(r"C:\Windows\explorer.exe", "Credential Manager"));
        assert!(is_password_manager("/usr/bin/kwalletd6", "KDE Wallet"));
        for (exe, title) in [
            (r"C:\Windows\System32\notepad.exe", "passwords.txt - Notepad"),
            ("/usr/bin/FixtureApp", "FixtureApp"),
            (r"C:\Program Files\Mozilla Firefox\firefox.exe", "Bitwarden blog"),
            // The title rule is for the system's own windows, with the exact title.
            (r"C:\Program Files\Mozilla Firefox\firefox.exe", "Credential Manager"),
            (r"C:\Windows\explorer.exe", "Credential Manager tips"),
            ("/usr/bin/FixtureApp", "Passwords and Keys"),
            ("", ""),
        ] {
            assert!(!is_password_manager(exe, title), "{exe} {title}");
        }
    }

    #[test]
    fn only_the_visible_part_of_a_vault_is_hidden() {
        let vault = [0.0, 0.0, 100.0, 100.0];
        // Nothing in front: the whole window.
        assert_eq!(visible_parts(vault, &[]), vec![vault]);
        // A browser over its right half: the left half only.
        assert_eq!(
            visible_parts(vault, &[[50.0, -10.0, 200.0, 200.0]]),
            vec![[0.0, 0.0, 50.0, 100.0]]
        );
        // Fully covered: nothing.
        assert!(visible_parts(vault, &[[-1.0, -1.0, 102.0, 102.0]]).is_empty());
        // A hole in the middle: four pieces that cover the rest exactly.
        let parts = visible_parts(vault, &[[40.0, 40.0, 20.0, 20.0]]);
        let area: f64 = parts.iter().map(|r| r[2] * r[3]).sum();
        assert_eq!(area, 100.0 * 100.0 - 20.0 * 20.0);
        assert!(parts.iter().all(|r| intersect(*r, [40.0, 40.0, 20.0, 20.0]).is_none()));
    }

    #[test]
    fn a_vault_under_another_window_is_hidden_only_where_it_shows() {
        // Front to back: a FixtureApp window (the Private-mode target, say),
        // a 1Password window under it, a see-through overlay that covers nothing.
        struct W(&'static str, [f64; 4], bool);
        let list = [
            W("FixtureApp", [100.0, 0.0, 400.0, 300.0], true),
            W("overlay", [0.0, 0.0, 2000.0, 2000.0], false),
            W("1Password", [0.0, 0.0, 300.0, 200.0], true),
        ];
        let hidden = visible_vaults(&list, |w| w.0 == "1Password", |w| w.2, |w| w.1);
        assert_eq!(hidden, vec![[0.0, 0.0, 100.0, 200.0]]);
    }

    #[test]
    fn private_mode_target_vaults_are_covered_only_by_the_targets_own_windows() {
        struct W(u32, &'static str, [f64; 4], bool);
        let vault = |pid, rect| W(pid, "1Password", rect, true);
        let app = |pid, rect| W(pid, "FixtureApp", rect, true);
        let covers = |w: &W| w.3;
        let rect = |w: &W| w.2;
        let is_vault = |w: &W| w.1 == "1Password";

        // Private mode targets 1Password (pid 11): an opaque FixtureApp
        // window (pid 10) in front of it is not captured and covers nothing.
        let list = [
            W(10, "FixtureApp", [200.0, 0.0, 600.0, 400.0], true),
            vault(11, [0.0, 0.0, 400.0, 300.0]),
        ];
        let target11 = |w: &W| w.0 == 11;
        assert_eq!(
            visible_vaults_for(&list, is_vault, covers, target11, true, rect),
            vec![[0.0, 0.0, 400.0, 300.0]]
        );
        let list = [
            W(10, "FixtureApp", [-10.0, -10.0, 420.0, 320.0], true),
            vault(11, [0.0, 0.0, 400.0, 300.0]),
        ];
        assert_eq!(
            visible_vaults_for(&list, is_vault, covers, target11, true, rect),
            vec![[0.0, 0.0, 400.0, 300.0]]
        );

        // Private mode targets System Settings (pid 50): its own "Wi-Fi"
        // window in front of "Passwords" covers half; Safari (pid 10) in
        // front of both covers nothing.
        let list = [
            W(10, "Safari", [0.0, 0.0, 800.0, 600.0], true),
            W(50, "System Settings Wi-Fi", [0.0, 0.0, 200.0, 300.0], true),
            W(50, "System Settings Passwords", [0.0, 0.0, 400.0, 300.0], true),
        ];
        let target50 = |w: &W| w.0 == 50;
        let passwords = |w: &W| w.1 == "System Settings Passwords";
        assert_eq!(
            visible_vaults_for(&list, passwords, covers, target50, true, rect),
            vec![[200.0, 0.0, 200.0, 300.0]]
        );

        // Private mode targets FixtureApp (pid 10) in front of a background
        // 1Password (pid 11): the target window is in the frame, so it still
        // covers the vault (no false blackout of the target).
        let list = [app(10, [200.0, 0.0, 600.0, 400.0]), vault(11, [0.0, 0.0, 400.0, 300.0])];
        let target10 = |w: &W| w.0 == 10;
        assert_eq!(
            visible_vaults_for(&list, is_vault, covers, target10, true, rect),
            vec![[0.0, 0.0, 200.0, 300.0]]
        );
        let list = [
            app(10, [-10.0, -10.0, 420.0, 320.0]),
            vault(11, [0.0, 0.0, 400.0, 300.0]),
        ];
        assert!(visible_vaults_for(&list, is_vault, covers, target10, true, rect).is_empty());
    }

    #[test]
    fn black_out_clears_every_pixel_of_a_hidden_window() {
        // A 4x2 RGB frame showing region (100, 50) 8x4 points: 2 points a pixel.
        let mut px = vec![200u8; 4 * 2 * 3];
        black_out(&mut px, 4, 2, 3, [100.0, 50.0, 8.0, 4.0], &[[103.0, 50.0, 2.0, 2.0]]);
        // Points 103..105 are pixels 1 (from 1.5 down) to 3 (from 2.5 up), row 0 only.
        let row0: Vec<u8> = px[..12].to_vec();
        assert_eq!(row0, [200, 200, 200, 0, 0, 0, 0, 0, 0, 200, 200, 200]);
        assert!(px[12..].iter().all(|&v| v == 200));
        // Outside the region: nothing changes.
        let mut px2 = vec![9u8; 4 * 2 * 4];
        black_out(&mut px2, 4, 2, 4, [0.0, 0.0, 4.0, 2.0], &[[10.0, 10.0, 5.0, 5.0]]);
        assert!(px2.iter().all(|&v| v == 9));
        assert_eq!(
            hidden_rects(
                &[[-10.0, 0.0, 20.0, 5.0], [50.0, 50.0, 1.0, 1.0]],
                [0.0, 0.0, 30.0, 30.0]
            ),
            vec![[0.0, 0.0, 10.0, 5.0]]
        );
    }

    #[test]
    fn the_gate_rows_hold_what_the_read_listed_before_out_of_view_was_left_out() {
        let mut card = node("field", "Card number", APP, [10, 20, 200, 20]);
        card.offscreen = true;
        card.first_read = true;
        let mut expiry = node("field", "Expiry date", APP, [10, 60, 200, 20]);
        expiry.first_read = true;
        // In view, but past what the read used to keep (a long list's end).
        let late = node("button", "Late", APP, [10, 100, 80, 20]);
        let mut late_away = node("button", "Late and away", APP, [10, 140, 80, 20]);
        late_away.offscreen = true;
        let mut win = node("window", "Checkout", APP, [0, 0, 400, 300]);
        win.first_read = true;
        win.children = vec![card, expiry, late, late_away];
        let (table, _) = element_table(std::slice::from_ref(&win), APP, [400, 300]);
        let titles = |t: &[AxElement]| t.iter().map(|e| e.title.clone().unwrap()).collect::<Vec<_>>();
        assert_eq!(titles(&table), ["Expiry date", "Late"]);
        let gate = gate_table(std::slice::from_ref(&win), APP, [400, 300], &table);
        // Card number, out of view: unnumbered. Expiry date is a row already;
        // what the read did not keep before stays out.
        assert_eq!(titles(&gate), ["Card number"]);
        assert!(gate.iter().all(|e| e.n.is_none()));
        // A backend that marks nothing (Linux) sends no gate rows.
        let mut plain = win.clone();
        plain.first_read = false;
        plain.children.iter_mut().for_each(|c| {
            c.offscreen = false;
            c.first_read = false;
        });
        let (table, _) = element_table(std::slice::from_ref(&plain), APP, [400, 300]);
        assert_eq!(table.len(), 4);
        assert!(gate_table(std::slice::from_ref(&plain), APP, [400, 300], &table).is_empty());
    }

    #[test]
    fn the_gate_rows_never_name_a_password_field_or_another_app() {
        let mut pw = node("field", "Password", APP, [10, 20, 200, 20]);
        pw.secure = true;
        pw.offscreen = true;
        pw.first_read = true;
        pw.children.push(node("text", "inner", APP, [12, 22, 10, 10]));
        let mut foreign = node("field", "Card number", OTHER, [10, 60, 200, 20]);
        foreign.offscreen = true;
        foreign.first_read = true;
        let mut win = node("window", "Sign in", APP, [0, 0, 400, 300]);
        win.first_read = true;
        win.children = vec![pw, foreign];
        let (table, _) = element_table(std::slice::from_ref(&win), APP, [400, 300]);
        let gate = gate_table(std::slice::from_ref(&win), APP, [400, 300], &table);
        assert_eq!(gate.len(), 1);
        assert_eq!((gate[0].role.as_str(), gate[0].title.as_ref()), (SECURE_ROLE, None));
    }
}
