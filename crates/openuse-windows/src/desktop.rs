use std::collections::HashSet;
use std::time::{Duration, Instant};

use freefall_client_core::backend::{Accessibility, AxAction, Capture, Input};
use freefall_client_core::lines::{self, Button};
use freefall_client_core::plan::{self, PlannedEvent};
use freefall_client_core::privacy::{self, CapturePlan, TargetBinding};
use freefall_client_core::protocol::{AxElement, Mode};
use freefall_windows::keys::EXTRA_INFO;
use freefall_windows::win::{self, ax::WinAx, capture::WinCapture, input::WinInput, probe};
use freefall_windows::winlist::{self, RawWindow};
use openuse_core::desktop::{Click, Desktop, Element, Picture, View, Window};
use openuse_core::policy;
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_MOUSE, MOUSEINPUT, SendInput};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow, WindowFromPoint,
};

use crate::apps;

const FRONT_WAIT: Duration = Duration::from_millis(800);
const OPEN_WAIT: Duration = Duration::from_secs(12);

/// A top-level window that can be worked in.
#[derive(Clone)]
struct Found {
    hwnd: isize,
    /// The process of the app itself (for a Store app, not its frame host).
    pid: u32,
    rect: [f64; 4],
    on_screen: bool,
    title: String,
    app: String,
    identity: String,
}

pub struct WinDesktop {
    ax: WinAx,
    input: WinInput,
    /// Open only while a task needs pictures: Windows draws a yellow border
    /// around the screen for as long as it is.
    capture: Option<WinCapture>,
    target: Option<isize>,
    known: HashSet<isize>,
    table: Vec<AxElement>,
    /// The part of the screen the last view covers.
    region: [f64; 4],
    picture: Option<[u32; 2]>,
}

/// Ordinary windows, topmost first. Our own are never listed.
fn windows() -> Vec<Found> {
    let own = std::process::id();
    probe::raw_windows().iter().filter_map(|raw| found(raw, own)).collect()
}

fn found(raw: &RawWindow, own: u32) -> Option<Found> {
    if !raw.visible || raw.cloaked || raw.tool || raw.pid == own || winlist::is_shell_window(&raw.class) {
        return None;
    }
    let title = probe::title(raw.hwnd);
    let (pid, _) = winlist::owner(raw);
    if title.trim().is_empty() || pid == own {
        return None;
    }
    let path = probe::image_path(pid).unwrap_or_default();
    let identity = path.rsplit('\\').next().map(policy::normalize).unwrap_or_default();
    let app = apps::friendly_name(&identity, &title);
    Some(Found { hwnd: raw.hwnd, pid, rect: raw.rect(), on_screen: raw.on_screen(), title, app, identity })
}

fn info(f: &Found) -> Window {
    Window { title: f.title.clone(), app: f.app.clone(), identity: f.identity.clone() }
}

fn foreground() -> isize {
    // SAFETY: a plain read.
    unsafe { GetForegroundWindow() }.0 as isize
}

fn union(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
    let (r, l) = ((a[0] + a[2]).max(b[0] + b[2]), (a[1] + a[3]).max(b[1] + b[3]));
    [x, y, r - x, l - y]
}

fn intersect(a: [f64; 4], b: [f64; 4]) -> Option<[f64; 4]> {
    let (x, y) = (a[0].max(b[0]), a[1].max(b[1]));
    let (r, l) = ((a[0] + a[2]).min(b[0] + b[2]), (a[1] + a[3]).min(b[1] + b[3]));
    (r > x && l > y).then_some([x, y, r - x, l - y])
}

impl WinDesktop {
    /// Call on the thread that will use it: UI Automation belongs to it.
    pub fn new() -> Result<WinDesktop, String> {
        win::init()?;
        Ok(WinDesktop {
            ax: WinAx::new(false)?,
            input: WinInput::default(),
            capture: None,
            target: None,
            known: HashSet::new(),
            table: Vec::new(),
            region: [0.0; 4],
            picture: None,
        })
    }

    /// Start a new request with the window the user has in front.
    pub fn forget_target(&mut self) {
        self.target = None;
        self.known = windows().iter().map(|w| w.hwnd).collect();
    }

    /// Stay with the window of the task, follow what it opens, and do not chase
    /// the windows the user turns to meanwhile.
    fn choose(&mut self, all: &[Found]) -> Option<Found> {
        let shown: Vec<&Found> = all.iter().filter(|w| w.on_screen).collect();
        let current = self.target.and_then(|t| shown.iter().find(|w| w.hwnd == t).copied());
        let chosen = match current {
            Some(current) => {
                let top = shown.first().copied().unwrap_or(current);
                let opened = !self.known.contains(&top.hwnd);
                let same_app = shown.iter().find(|w| w.pid == current.pid).copied().unwrap_or(current);
                if opened { top } else { same_app }
            }
            None => *shown.first()?,
        };
        self.target = Some(chosen.hwnd);
        self.known = all.iter().map(|w| w.hwnd).collect();
        Some(chosen.clone())
    }

    fn current(&self) -> Result<Found, String> {
        let target = self.target.ok_or("no window is chosen")?;
        windows().into_iter().find(|w| w.hwnd == target).ok_or_else(|| "the window was closed".into())
    }

    fn binding(pid: u32) -> Result<TargetBinding, String> {
        let start_time = probe::start_time(pid).ok_or("the app was closed, or it runs as administrator")?;
        Ok(TargetBinding { pid, start_time })
    }

    /// The controls of the window, with the menus and lists it has open.
    fn read(&mut self, window: &Found) -> Result<(Vec<AxElement>, bool, bool), String> {
        let binding = Self::binding(window.pid)?;
        let mut only = vec![window.hwnd];
        let mut region = window.rect;
        for raw in probe::raw_windows() {
            if raw.hwnd == window.hwnd {
                break; // topmost first: the rest is underneath
            }
            if raw.on_screen() && winlist::owner(&raw).0 == window.pid && (raw.tool || probe::title(raw.hwnd).trim().is_empty()) {
                only.push(raw.hwnd);
                region = union(region, raw.rect());
            }
        }
        self.region = region;
        self.ax.only = only;
        let frame = [region[2].max(1.0) as u32, region[3].max(1.0) as u32];
        let roots = self.ax.tree(binding, region, frame)?;
        let (table, truncated) = privacy::element_table(&roots, binding, frame);
        Ok((table, truncated, privacy::types_into_secure(&roots, binding, None)))
    }

    fn take_picture(&mut self) -> Option<Picture> {
        let region = self.region;
        if self.capture.is_none() {
            // Windows may offer no capture: work goes on without pictures.
            self.capture = WinCapture::new(None).ok();
        }
        let capture = self.capture.as_mut()?;
        capture.refresh();
        let middle = (region[0] + region[2] / 2.0, region[1] + region[3] / 2.0);
        let displays: Vec<(u32, [f64; 4])> =
            capture.displays().iter().map(|d| (d.id, [d.origin[0], d.origin[1], d.width_pt, d.height_pt])).collect();
        let inside = |b: &[f64; 4]| middle.0 >= b[0] && middle.1 >= b[1] && middle.0 < b[0] + b[2] && middle.1 < b[1] + b[3];
        let (display, bounds) = displays.iter().find(|(_, b)| inside(b)).or(displays.first())?;
        let part = intersect(region, *bounds)?;
        // Password managers are painted black wherever they show.
        let plan =
            CapturePlan { region: part, keep: None, windows: None, hide: Vec::new(), target_pid: None, hide_password_managers: true };
        let frame = capture.grab(*display, &plan).ok()?;
        self.region = part;
        self.picture = Some([frame.width, frame.height]);
        Some(Picture { jpeg: frame.jpeg, width: frame.width, height: frame.height })
    }

    /// Keys and the mouse go to the window in front, so it has to be this one.
    fn bring_forward(&mut self) -> Result<Found, String> {
        let window = self.current()?;
        let handle = probe::hwnd(window.hwnd);
        let deadline = Instant::now() + FRONT_WAIT;
        loop {
            let front = foreground();
            // Its open menu counts; another window of the same app does not.
            if front == window.hwnd || (front != 0 && self.ax.only.contains(&front)) {
                return Ok(window);
            }
            if Instant::now() > deadline {
                return Err(format!("Windows did not let OpenUse bring {} to the front", window.app));
            }
            // SAFETY: calls on a window handle; a stale one fails harmlessly. The
            // empty input lets Windows accept the change of window.
            unsafe {
                if IsIconic(handle).as_bool() {
                    let _ = ShowWindow(handle, SW_RESTORE);
                }
                let nothing = MOUSEINPUT { dwExtraInfo: EXTRA_INFO, ..Default::default() };
                SendInput(&[INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: nothing } }], size_of::<INPUT>() as i32);
                let _ = SetForegroundWindow(handle);
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    fn post(&mut self, events: &[PlannedEvent]) -> Result<(), String> {
        self.bring_forward()?;
        self.input.post(events, Mode::Drive, None).map(|_| ()).inspect_err(|_| {
            let _ = self.input.let_go();
        })
    }

    fn mouse(&mut self, x: f64, y: f64, click: Click) -> Result<(), String> {
        self.bring_forward()?;
        // SAFETY: plain window queries.
        let under = unsafe { WindowFromPoint(POINT { x: x as i32, y: y as i32 }) };
        if probe::pid_of(under) == std::process::id() {
            return Err("OpenUse's own panel covers that spot; use the keyboard or another control".into());
        }
        let button = if click == Click::Right { Button::Right } else { Button::Left };
        let mut events = vec![PlannedEvent::MouseMove { x, y }];
        for _ in 0..if click == Click::Double { 2 } else { 1 } {
            events.extend([PlannedEvent::MouseDown { button }, PlannedEvent::MouseUp { button }]);
        }
        self.post(&events)
    }

    fn element(&self, id: u32) -> Result<AxElement, String> {
        self.table.iter().find(|e| e.n == Some(id)).cloned().ok_or_else(|| "that control is gone".into())
    }

    /// The middle of a control, on the screen.
    fn middle(&self, e: &AxElement) -> (f64, f64) {
        (self.region[0] + e.x as f64 + e.w as f64 / 2.0, self.region[1] + e.y as f64 + e.h as f64 / 2.0)
    }

    fn at(&self, x: u32, y: u32) -> Result<(f64, f64), String> {
        let [w, h] = self.picture.ok_or("there is no picture to take that point from")?;
        if x >= w || y >= h {
            return Err(format!("that point is outside the picture ({w} x {h})"));
        }
        let across = |p: u32, size: u32, start: f64, length: f64| start + (f64::from(p) + 0.5) * length / f64::from(size);
        Ok((across(x, w, self.region[0], self.region[2]), across(y, h, self.region[1], self.region[3])))
    }

    fn keys(chord: &str) -> Result<Vec<PlannedEvent>, String> {
        let keys: Vec<String> = policy::chord_keys(chord)
            .into_iter()
            .map(|k| match k.as_str() {
                "delete" => "del".into(),
                "+" => "plus".into(),
                _ => k,
            })
            .collect();
        plan::plan_unmapped(&lines::parse(&format!("press {}", keys.join("+")))?)
    }

    fn wait_for<T>(limit: Duration, mut ready: impl FnMut() -> Option<T>) -> Option<T> {
        let deadline = Instant::now() + limit;
        loop {
            if let Some(found) = ready() {
                return Some(found);
            }
            if Instant::now() > deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(60));
        }
    }
}

/// Errors as Claude and the user can read them.
fn plain(error: String) -> String {
    if error.contains("stale_target") {
        return "the control changed or is gone".into();
    }
    error.strip_prefix("bad_command: ").unwrap_or(&error).to_string()
}

impl Desktop for WinDesktop {
    fn view(&mut self, with_picture: bool) -> Result<View, String> {
        let all = windows();
        let front = self.choose(&all);
        self.table.clear();
        self.picture = None;
        let mut view = View { windows: all.iter().map(info).collect(), front: front.as_ref().map(info), ..Default::default() };
        let Some(front) = front else { return Ok(view) };
        self.region = front.rect;
        if policy::never_app(&front.app, &front.identity).is_some() {
            return Ok(view);
        }
        // An app that cannot be read (it runs as administrator, or just closed)
        // is still named; its list is empty.
        if let Ok((table, truncated, _)) = self.read(&front) {
            view.truncated = truncated;
            view.elements = table
                .iter()
                .map(|e| Element {
                    id: e.n.unwrap_or(0),
                    role: e.role.clone(),
                    name: [&e.title, &e.label, &e.placeholder, &e.id]
                        .into_iter()
                        .flatten()
                        .find(|n| !n.trim().is_empty())
                        .cloned()
                        .unwrap_or_default(),
                    value: e.value.clone(),
                    enabled: e.enabled.unwrap_or(true),
                    secure: e.role == privacy::SECURE_ROLE,
                    dialog: e.dialog.clone(),
                })
                .collect();
            self.table = table;
        }
        if with_picture {
            view.picture = self.take_picture();
        }
        Ok(view)
    }

    fn press(&mut self, element: u32, click: Click) -> Result<(), String> {
        let e = self.element(element)?;
        if click == Click::Left {
            let target = Self::binding(self.current()?.pid)?;
            match self.ax.act(target, &e, &AxAction::Press) {
                Ok(_) => return Ok(()),
                Err(why) if why.contains("stale_target") => return Err(plain(why)),
                Err(_) => {} // no way to press it directly: use the mouse
            }
        }
        let (x, y) = self.middle(&e);
        self.mouse(x, y, click)
    }

    fn type_into(&mut self, element: u32, text: &str, replace: bool) -> Result<(), String> {
        let e = self.element(element)?;
        if e.role == privacy::SECURE_ROLE {
            return Err("OpenUse never types into password fields".into());
        }
        let target = Self::binding(self.current()?.pid)?;
        // A document is typed like a person would, so undo keeps working.
        if !replace && e.role != "document" && self.ax.act(target, &e, &AxAction::Insert(text.into())).is_ok() {
            return Ok(());
        }
        self.bring_forward()?;
        if self.ax.act(target, &e, &AxAction::Focus).is_err() {
            let (x, y) = self.middle(&e);
            self.mouse(x, y, Click::Left)?;
        }
        std::thread::sleep(Duration::from_millis(60));
        let mut events = Self::keys(if replace { "ctrl+a" } else { "ctrl+end" })?;
        if replace && text.is_empty() {
            events.extend(Self::keys("delete")?);
        }
        if !text.is_empty() {
            events.push(PlannedEvent::Unicode { text: text.into() });
        }
        self.post(&events)
    }

    fn type_text(&mut self, text: &str) -> Result<(), String> {
        let window = self.bring_forward()?;
        // Read again: the focus may have moved since the last look.
        let (_, _, secret) = self.read(&window)?;
        if secret {
            return Err("the keyboard focus is in a password field, and OpenUse never types there".into());
        }
        self.post(&[PlannedEvent::Unicode { text: text.into() }])
    }

    fn press_key(&mut self, chord: &str) -> Result<(), String> {
        self.post(&Self::keys(chord)?)
    }

    fn scroll(&mut self, notches: i32) -> Result<(), String> {
        let r = self.current()?.rect;
        let dy = i64::from(-notches) * plan::LINES_PER_NOTCH;
        self.post(&[PlannedEvent::MouseMove { x: r[0] + r[2] / 2.0, y: r[1] + r[3] / 2.0 }, PlannedEvent::Scroll { dx: 0, dy }])
    }

    fn click_at(&mut self, x: u32, y: u32, click: Click) -> Result<(), String> {
        let (x, y) = self.at(x, y)?;
        self.mouse(x, y, click)
    }

    fn drag(&mut self, from: (u32, u32), to: (u32, u32)) -> Result<(), String> {
        let ((ax, ay), (bx, by)) = (self.at(from.0, from.1)?, self.at(to.0, to.1)?);
        let button = Button::Left;
        let mut events = vec![PlannedEvent::MouseMove { x: ax, y: ay }, PlannedEvent::MouseDown { button }];
        for part in 1..=8 {
            let t = f64::from(part) / 8.0;
            events.extend([PlannedEvent::Sleep { ms: 12 }, PlannedEvent::MouseMove { x: ax + (bx - ax) * t, y: ay + (by - ay) * t }]);
        }
        events.push(PlannedEvent::MouseUp { button });
        self.post(&events)
    }

    fn open_app(&mut self, name: &str) -> Result<(), String> {
        let before = windows();
        let wanted = policy::normalize(name);
        let open = before.iter().find(|w| policy::normalize(&w.app) == wanted || w.identity == wanted);
        if let Some(window) = open {
            if let Some(why) = policy::never_app(&window.app, &window.identity) {
                return Err(why);
            }
            self.target = Some(window.hwnd);
            return self.bring_forward().map(|_| ());
        }
        let program = apps::find(name).ok_or_else(|| format!("no app called \"{name}\" is installed"))?;
        if let Some(why) = policy::never_app(&program.name, &program.name) {
            return Err(why);
        }
        apps::launch(&program.address)?;
        let old: HashSet<isize> = before.iter().map(|w| w.hwnd).collect();
        let front = foreground();
        let opened = Self::wait_for(OPEN_WAIT, || {
            let now = windows();
            let new = now.iter().find(|w| w.on_screen && !old.contains(&w.hwnd)).cloned();
            // Some apps show the window they already had.
            new.or_else(|| now.into_iter().find(|w| w.hwnd == foreground() && w.hwnd != front && w.on_screen))
        })
        .ok_or_else(|| format!("{} was started but showed no window", program.name))?;
        self.target = Some(opened.hwnd);
        // Its controls come a moment after the window itself.
        Self::wait_for(Duration::from_secs(3), || self.read(&opened).ok().filter(|(table, ..)| table.len() > 3));
        self.known = windows().iter().map(|w| w.hwnd).collect();
        Ok(())
    }

    fn open_link(&mut self, url: &str) -> Result<(), String> {
        if !policy::is_link(url) || url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"') {
            return Err("that is not a web address".into());
        }
        let front = foreground();
        apps::launch(url)?;
        let opened =
            Self::wait_for(OPEN_WAIT, || windows().into_iter().find(|w| w.hwnd == foreground() && (w.hwnd != front || w.on_screen)));
        if let Some(window) = opened {
            self.target = Some(window.hwnd);
        }
        std::thread::sleep(Duration::from_millis(1200));
        Ok(())
    }

    fn switch_to(&mut self, title: &str) -> Result<(), String> {
        let all = windows();
        let wanted = title.trim().to_lowercase();
        // Long titles were shortened in the list.
        let start = wanted.trim_end_matches('…');
        let window = all
            .iter()
            .find(|w| w.title.trim().to_lowercase() == wanted)
            .or_else(|| all.iter().find(|w| w.title.trim().to_lowercase().starts_with(start)))
            .ok_or("no open window has that title")?;
        if let Some(why) = policy::never_app(&window.app, &window.identity) {
            return Err(why);
        }
        self.target = Some(window.hwnd);
        self.bring_forward().map(|_| ())
    }

    fn release(&mut self) {
        self.capture = None;
        let _ = self.input.let_go();
    }
}
