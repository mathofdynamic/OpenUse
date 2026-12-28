//! The main window and the small panel shown while OpenUse works.

use openuse_core::color;
use openuse_core::threads::TaskRecord;
use serde::Serialize;
use tauri::utils::config::Color;
use tauri::window::{Effect, EffectsBuilder};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, Theme, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::App;
use crate::platform::system;

/// What the page's browser is started with; Tauri's own defaults plus, only in
/// the test build, a port to drive it.
const BROWSER_ARGS: &str = if cfg!(feature = "drive-test") {
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --remote-debugging-port=9333"
} else {
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection"
};

pub fn trace(step: &str) {
    if cfg!(feature = "drive-test") {
        eprintln!("start: {step}");
    }
}

const MICA_BUILD: u32 = 22_000;
const PANEL_WIDTH: f64 = 408.0;
const PANEL_HEIGHT: f64 = 76.0;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Look {
    pub dark: bool,
    /// Windows draws the material behind the page; otherwise the page is solid.
    pub glass: bool,
    pub material: String,
    pub accent: String,
    pub on_accent: String,
    pub motion: String,
    pub language: String,
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let clear = Color(0, 0, 0, 0);
    // Never larger than the screen it opens on.
    let (mut width, mut height) = (1120.0_f64, 740.0_f64);
    if let Ok(Some(monitor)) = app.primary_monitor() {
        let room = monitor.work_area().size.to_logical::<f64>(monitor.scale_factor());
        (width, height) = (width.min(room.width - 32.0), height.min(room.height - 32.0));
    }
    let main = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("OpenUse")
        .inner_size(width, height)
        .min_inner_size(560.0, 440.0)
        .center()
        .decorations(false)
        .shadow(true)
        .transparent(true)
        .background_color(clear)
        .visible(false)
        .additional_browser_args(BROWSER_ARGS)
        .build()?;
    trace("main window made");
    let panel = WebviewWindowBuilder::new(app, "panel", WebviewUrl::App("index.html#panel".into()))
        .title("OpenUse is working")
        .inner_size(PANEL_WIDTH, PANEL_HEIGHT)
        .decorations(false)
        .shadow(true)
        .transparent(true)
        .background_color(clear)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focusable(false)
        .focused(false)
        .content_protected(true)
        .visible(false)
        .additional_browser_args(BROWSER_ARGS)
        .build()?;
    trace("panel made");
    set_theme(app);
    apply_look(app);
    trace("look applied");
    // Shown by the page once it is drawn (`ready`).
    drop((main, panel));
    Ok(())
}

pub fn look(app: &AppHandle) -> Look {
    let settings = app.state::<App>().settings.lock().unwrap().clone();
    let dark = match settings.theme.as_str() {
        "dark" => true,
        "light" => false,
        _ => app.get_webview_window("main").and_then(|w| w.theme().ok()) != Some(Theme::Light),
    };
    let (accent, on) = color::accent(system::accent_shades(), dark);
    Look {
        dark,
        glass: settings.material != "solid" && system::build() >= MICA_BUILD && system::transparency(),
        material: settings.material,
        accent: color::hex(accent),
        on_accent: color::hex(on),
        motion: settings.motion,
        language: settings.language,
    }
}

/// Follow Windows, or force light or dark. Only when the choice changes.
pub fn set_theme(app: &AppHandle) {
    let theme = match app.state::<App>().settings.lock().unwrap().theme.as_str() {
        "dark" => Some(Theme::Dark),
        "light" => Some(Theme::Light),
        _ => None,
    };
    for window in app.webview_windows().values() {
        let _ = window.set_theme(theme);
    }
}

/// The material of both windows, and the colours for the page.
pub fn apply_look(app: &AppHandle) {
    let look = look(app);
    for (label, window) in app.webview_windows() {
        let effect = match (label.as_str(), look.material.as_str(), look.dark) {
            ("panel", ..) | (_, "acrylic", _) => Effect::Acrylic,
            (_, "tabbed", true) => Effect::TabbedDark,
            (_, "tabbed", false) => Effect::TabbedLight,
            (_, _, true) => Effect::MicaDark,
            (_, _, false) => Effect::MicaLight,
        };
        let _ = window.set_effects(look.glass.then(|| EffectsBuilder::new().effect(effect).build()));
    }
    let _ = app.emit("look", look);
}

fn main_window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window("main")
}

/// Show the panel in the corner above the taskbar, taller for a question.
pub fn panel(app: &AppHandle, tall: bool) {
    let Some(panel) = app.get_webview_window("panel") else { return };
    let height = if tall { 190.0 } else { PANEL_HEIGHT };
    let _ = panel.set_size(LogicalSize::new(PANEL_WIDTH, height));
    let monitor = main_window(app).and_then(|w| w.current_monitor().ok().flatten()).or_else(|| panel.primary_monitor().ok().flatten());
    if let Some(monitor) = monitor {
        let (area, scale) = (monitor.work_area(), monitor.scale_factor());
        let right = area.position.x + area.size.width as i32;
        let bottom = area.position.y + area.size.height as i32;
        let away = |length: f64| ((length + 14.0) * scale) as i32;
        let _ = panel.set_position(PhysicalPosition::new(right - away(PANEL_WIDTH), bottom - away(height)));
    }
    let _ = panel.show();
}

pub fn hide_panel(app: &AppHandle) {
    if let Some(panel) = app.get_webview_window("panel") {
        let _ = panel.hide();
    }
}

/// Get out of the way of the work. True when the main window was put away.
pub fn step_aside(app: &AppHandle, wanted: bool) -> bool {
    let Some(main) = main_window(app).filter(|_| wanted) else { return false };
    panel(app, false);
    if main.is_minimized().unwrap_or(false) {
        return false;
    }
    let _ = main.minimize();
    // Windows picks the next window to be in front.
    std::thread::sleep(std::time::Duration::from_millis(280));
    true
}

/// A short good result stays in the panel; anything that needs the user, or
/// more room, brings the main window back.
pub fn come_back(app: &AppHandle, was_aside: bool, task: &TaskRecord) {
    let small = task.status == "done" && task.reply.chars().count() <= 130;
    if was_aside && small {
        panel(app, false);
        return;
    }
    hide_panel(app);
    if was_aside {
        show_main(app);
    }
}

pub fn show_main(app: &AppHandle) {
    if let Some(main) = main_window(app) {
        let _ = main.show();
        let _ = main.unminimize();
        let _ = main.set_focus();
    }
}
