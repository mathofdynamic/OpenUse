#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod platform;
mod windows;

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

use engine::{Job, Running, Shared};
use openuse_core::claude::{self, ClaudeStatus};
use openuse_core::policy::Answer;
use openuse_core::settings::Settings;
use openuse_core::threads::{Folder, Thread, ThreadStore};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};

pub struct App {
    pub settings: Mutex<Settings>,
    pub settings_path: PathBuf,
    pub threads: Mutex<ThreadStore>,
    pub claude: Mutex<ClaudeStatus>,
    pub shared: Arc<Shared>,
    jobs: Mutex<Sender<Job>>,
}

/// The sessions without their contents, for the sidebar.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    current: String,
    folders: Vec<Folder>,
    threads: Vec<ThreadLine>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ThreadLine {
    id: String,
    title: String,
    folder_id: String,
    updated_at: u64,
    status: String,
}

impl App {
    pub fn summary(&self) -> Summary {
        let threads = self.threads.lock().unwrap();
        let library = threads.library();
        Summary {
            current: library.current.clone(),
            folders: library.folders.clone(),
            threads: library
                .threads
                .iter()
                .map(|t| ThreadLine {
                    id: t.id.clone(),
                    title: t.title.clone(),
                    folder_id: t.folder_id.clone(),
                    updated_at: t.updated_at,
                    status: t.tasks.last().map(|t| t.status.clone()).unwrap_or_default(),
                })
                .collect(),
        }
    }

    fn job(&self, job: Job) {
        let _ = self.jobs.lock().unwrap().send(job);
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    version: String,
    build: u32,
    settings: Settings,
    claude: ClaudeStatus,
    library: Summary,
    running: Option<Running>,
    look: windows::Look,
}

#[tauri::command]
fn snapshot(app: AppHandle, state: State<App>) -> Snapshot {
    // One statement each: a lock taken inside the struct below would be held to
    // its end, and `look` needs the settings too.
    let settings = state.settings.lock().unwrap().clone();
    let claude = state.claude.lock().unwrap().clone();
    let running = state.shared.running.lock().unwrap().clone();
    Snapshot {
        version: app.package_info().version.to_string(),
        build: platform::system::build(),
        settings,
        claude,
        library: state.summary(),
        running,
        look: windows::look(&app),
    }
}

/// The main page is drawn: showing it earlier would flash an empty window.
#[tauri::command]
fn ready(app: AppHandle) {
    windows::trace("page ready");
    windows::show_main(&app);
}

#[tauri::command]
fn thread(state: State<App>, id: String) -> Option<Thread> {
    state.threads.lock().unwrap().thread(&id).cloned()
}

#[tauri::command]
fn send(app: AppHandle, state: State<App>, thread: String, text: String) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err("empty".into());
    }
    let model = state.settings.lock().unwrap().model.clone();
    let mut running = state.shared.running.lock().unwrap();
    if running.is_some() {
        return Err("busy".into());
    }
    let task = {
        let mut threads = state.threads.lock().unwrap();
        threads.select(&thread)?;
        let task = threads.begin(&thread, &text, &model)?;
        threads.save()?;
        task
    };
    state.shared.stop.store(false, Ordering::SeqCst);
    *running = Some(Running { thread: thread.clone(), task: task.clone(), phase: "looking".into(), approval: None });
    let now = running.clone();
    drop(running);
    let _ = app.emit("running", now);
    let _ = app.emit("library", state.summary());
    state.job(Job::Run { thread, task: Box::new(task) });
    Ok(())
}

#[tauri::command]
fn stop(state: State<App>) {
    if state.shared.running.lock().unwrap().is_some() {
        state.shared.stop.store(true, Ordering::SeqCst);
    }
}

#[tauri::command]
fn answer(app: AppHandle, state: State<App>, id: String, answer: Answer) {
    state.shared.answer(&id, answer);
    let aside = app.get_webview_window("main").and_then(|w| w.is_minimized().ok()).unwrap_or(false);
    if aside { windows::panel(&app, false) } else { windows::hide_panel(&app) }
}

/// Every change to the sessions goes through here and answers with the new list.
fn change<T>(app: &AppHandle, change: impl FnOnce(&mut ThreadStore) -> Result<T, String>) -> Result<Summary, String> {
    let state = app.state::<App>();
    {
        let mut threads = state.threads.lock().unwrap();
        change(&mut threads)?;
        threads.save()?;
    }
    let summary = state.summary();
    let _ = app.emit("library", summary.clone());
    Ok(summary)
}

fn is_running_in(state: &App, thread: &str) -> bool {
    state.shared.running.lock().unwrap().as_ref().is_some_and(|r| r.thread == thread)
}

#[tauri::command]
fn new_thread(app: AppHandle, state: State<App>, folder: String) -> Result<Summary, String> {
    let summary = change(&app, |t| Ok(t.create(&folder)))?;
    state.job(Job::Prepare);
    Ok(summary)
}

#[tauri::command]
fn select_thread(app: AppHandle, state: State<App>, id: String) -> Result<Summary, String> {
    let summary = change(&app, |t| t.select(&id))?;
    state.job(Job::Prepare);
    Ok(summary)
}

#[tauri::command]
fn rename_thread(app: AppHandle, id: String, title: String) -> Result<Summary, String> {
    change(&app, |t| t.rename(&id, &title))
}

#[tauri::command]
fn delete_thread(app: AppHandle, state: State<App>, id: String) -> Result<Summary, String> {
    if is_running_in(&state, &id) {
        return Err("busy".into());
    }
    change(&app, |t| t.delete(&id))
}

#[tauri::command]
fn move_thread(app: AppHandle, id: String, folder: String) -> Result<Summary, String> {
    change(&app, |t| t.move_to(&id, &folder))
}

#[tauri::command]
fn new_folder(app: AppHandle, name: String) -> Result<Summary, String> {
    change(&app, |t| t.create_folder(&name))
}

#[tauri::command]
fn rename_folder(app: AppHandle, id: String, name: String) -> Result<Summary, String> {
    change(&app, |t| t.rename_folder(&id, &name))
}

#[tauri::command]
fn delete_folder(app: AppHandle, id: String) -> Result<Summary, String> {
    change(&app, |t| {
        t.delete_folder(&id);
        Ok(())
    })
}

#[tauri::command]
fn save_settings(app: AppHandle, state: State<App>, mut settings: Settings) -> Result<Settings, String> {
    settings.tidy();
    let before = std::mem::replace(&mut *state.settings.lock().unwrap(), settings.clone());
    settings.save(&state.settings_path).map_err(|e| e.to_string())?;
    let looks = |s: &Settings| (s.theme.clone(), s.material.clone(), s.motion.clone(), s.language.clone());
    if before.theme != settings.theme {
        windows::set_theme(&app);
    }
    if looks(&before) != looks(&settings) {
        windows::apply_look(&app);
    }
    if before.claude_path != settings.claude_path {
        check_in_background(&app);
    } else if before.model != settings.model {
        state.job(Job::Prepare);
    }
    let _ = app.emit("settings", settings.clone());
    Ok(settings)
}

fn check_in_background(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let state = app.state::<App>();
        let path = state.settings.lock().unwrap().claude_path.clone();
        let status = claude::check(&path, false);
        *state.claude.lock().unwrap() = status.clone();
        let _ = app.emit("claude", status);
        state.job(Job::Prepare);
    });
}

#[tauri::command]
fn check_claude(app: AppHandle) {
    check_in_background(&app);
}

/// Claude Code's own sign-in, in its own window. OpenUse sees no password or key.
#[tauri::command]
fn sign_in(state: State<App>) -> Result<(), String> {
    let program = state.claude.lock().unwrap().program.clone();
    if program.is_empty() {
        return Err("claude-missing".into());
    }
    let mut command = std::process::Command::new(program);
    command.args(["auth", "login"]);
    for (name, _) in std::env::vars_os() {
        if claude::is_dropped_variable(&name.to_string_lossy()) {
            command.env_remove(name);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x10;
        command.creation_flags(CREATE_NEW_CONSOLE);
    }
    command.spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
fn install_help() -> Result<(), String> {
    platform::system::launch("https://code.claude.com/docs/en/setup")
}

/// Windows' own snap layouts (Win+Z) or dictation (Win+H).
#[tauri::command]
fn windows_feature(name: String) {
    match name.as_str() {
        "snap" => platform::system::win_key('Z'),
        "dictate" => platform::system::win_key('H'),
        _ => {}
    }
}

#[tauri::command]
fn show_main(app: AppHandle) {
    windows::hide_panel(&app);
    windows::show_main(&app);
}

#[tauri::command]
fn hide_panel(app: AppHandle) {
    windows::hide_panel(&app);
}

fn main() {
    let (jobs, receive) = channel();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| windows::show_main(app)))
        .invoke_handler(tauri::generate_handler![
            snapshot,
            ready,
            thread,
            send,
            stop,
            answer,
            new_thread,
            select_thread,
            rename_thread,
            delete_thread,
            move_thread,
            new_folder,
            rename_folder,
            delete_folder,
            save_settings,
            check_claude,
            sign_in,
            install_help,
            windows_feature,
            show_main,
            hide_panel
        ])
        .setup(move |app| {
            let folder = app.path().app_data_dir()?;
            let settings_path = folder.join("settings.json");
            // OpenUse 0.2 kept its sessions next door.
            let older = app.path().data_dir()?.join("OpenUse").join("threads.json");
            app.manage(App {
                settings: Mutex::new(Settings::load(&settings_path)),
                settings_path,
                threads: Mutex::new(ThreadStore::open(&folder.join("threads.json"), Some(&older))),
                claude: Mutex::new(ClaudeStatus { state: "checking".into(), version: String::new(), program: String::new() }),
                shared: Arc::default(),
                jobs: Mutex::new(jobs),
            });
            windows::create(app.handle())?;
            engine::start(app.handle().clone(), receive);
            check_in_background(app.handle());
            // If the page never reports, an empty window still says more than none.
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(5));
                if handle.get_webview_window("main").is_some_and(|w| !w.is_visible().unwrap_or(true)) {
                    windows::show_main(&handle);
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::ThemeChanged(_) if window.label() == "main" => windows::apply_look(window.app_handle()),
            // The accent colour or transparency may have changed meanwhile.
            WindowEvent::Focused(true) if window.label() == "main" => {
                let _ = window.app_handle().emit("look", windows::look(window.app_handle()));
            }
            WindowEvent::CloseRequested { .. } if window.label() == "main" => {
                let app = window.app_handle();
                app.state::<App>().shared.stop.store(true, Ordering::SeqCst);
                app.exit(0);
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("OpenUse could not start");
    app.run(|_, _| {});
}
