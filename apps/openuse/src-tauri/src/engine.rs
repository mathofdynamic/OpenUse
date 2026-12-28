//! The worker: one thread that owns the desktop controller and a Claude that is
//! already open, and runs one request at a time.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use openuse_core::agent::{self, Approval, Ending, Event, Host, Outcome, PROMPT, Step, Task};
use openuse_core::claude::{Claude, ClaudeOptions, Failure};
use openuse_core::instant;
use openuse_core::policy::Answer;
use openuse_core::threads::{StepRecord, TaskRecord};
use serde::Serialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};

use crate::platform;
use crate::{App, windows};

/// A Claude that has answered this often starts fresh, so its history stays
/// short; the session's memory is handed to the new one.
const REUSE_LIMIT: u32 = 15;

pub enum Job {
    Run {
        thread: String,
        task: Box<TaskRecord>,
    },
    /// Have a Claude ready for the next request.
    Prepare,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Running {
    pub thread: String,
    pub task: TaskRecord,
    pub phase: String,
    pub approval: Option<Approval>,
}

#[derive(Default)]
pub struct Shared {
    pub stop: AtomicBool,
    pub running: Mutex<Option<Running>>,
    answer: Mutex<Option<(String, Sender<Answer>)>>,
}

impl Shared {
    pub fn answer(&self, id: &str, answer: Answer) {
        let mut waiting = self.answer.lock().unwrap();
        // An answer to an older question never approves the current one.
        if waiting.as_ref().is_some_and(|(asked, _)| asked == id)
            && let Some((_, send)) = waiting.take()
        {
            let _ = send.send(answer);
        }
    }
}

struct Ready {
    claude: Claude,
    options: ClaudeOptions,
    /// The session it already knows; empty when nothing was asked yet.
    thread: String,
    requests: u32,
}

pub fn start(app: AppHandle, jobs: Receiver<Job>) {
    std::thread::spawn(move || {
        let mut computer = platform::computer();
        let mut ready: Option<Ready> = None;
        while let Ok(job) = jobs.recv() {
            match job {
                Job::Prepare => prepare(&app, &mut ready),
                Job::Run { thread, task } => {
                    if computer.is_err() {
                        computer = platform::computer();
                    }
                    run(&app, &mut computer, &mut ready, thread, *task);
                    prepare(&app, &mut ready);
                }
            }
        }
    });
}

fn options(app: &AppHandle) -> Option<ClaudeOptions> {
    let state = app.state::<App>();
    let status = state.claude.lock().unwrap().clone();
    let model = state.settings.lock().unwrap().model.clone();
    (!status.program.is_empty()).then(|| ClaudeOptions { program: PathBuf::from(&status.program), model, without_key: status.without_key })
}

/// Keep, or start, the Claude that fits the session on screen.
fn prepare(app: &AppHandle, ready: &mut Option<Ready>) {
    let state = app.state::<App>();
    let current = state.threads.lock().unwrap().library().current.clone();
    let Some(options) = options(app).filter(|_| ["ready", "unknown"].contains(&state.claude.lock().unwrap().state.as_str())) else {
        *ready = None;
        return;
    };
    let fits = ready.as_mut().is_some_and(|r| {
        r.options == options && r.requests < REUSE_LIMIT && (r.thread.is_empty() || r.thread == current) && r.claude.free()
    });
    if !fits {
        *ready = None;
        *ready = open(options).ok();
    }
}

fn open(options: ClaudeOptions) -> Result<Ready, Failure> {
    Ok(Ready { claude: Claude::start(&options, PROMPT)?, options, thread: String::new(), requests: 0 })
}

struct AppHost {
    app: AppHandle,
    thread: String,
    task: TaskRecord,
}

impl AppHost {
    fn shared(&self) -> Arc<Shared> {
        self.app.state::<App>().shared.clone()
    }

    fn change(&self, change: impl FnOnce(&mut Running)) {
        let shared = self.shared();
        let mut running = shared.running.lock().unwrap();
        if let Some(running) = running.as_mut() {
            change(running);
        }
        let now = running.clone();
        drop(running);
        let _ = self.app.emit("running", now);
    }

    fn record(&mut self, step: &Step) {
        let record = StepRecord {
            id: step.id.clone(),
            verb: step.verb.clone(),
            target: step.target.clone(),
            app: step.app.clone(),
            state: step.state.clone(),
            error: step.error.clone(),
        };
        match self.task.steps.iter_mut().find(|s| s.id == record.id) {
            Some(old) => *old = record,
            None => self.task.steps.push(record),
        }
    }
}

impl Host for AppHost {
    fn emit(&mut self, event: Event) {
        match event {
            Event::Phase { phase } => self.change(|r| r.phase = phase.into()),
            Event::Step { step } => {
                self.record(&step);
                let task = self.task.clone();
                self.change(|r| r.task = task);
            }
        }
    }

    fn ask(&mut self, approval: &Approval) -> Option<Answer> {
        let (send, receive) = channel();
        let shared = self.shared();
        *shared.answer.lock().unwrap() = Some((approval.id.clone(), send));
        self.change(|r| r.approval = Some(approval.clone()));
        windows::panel(&self.app, true);
        let answer = loop {
            if shared.stop.load(Ordering::SeqCst) {
                break None;
            }
            if let Ok(answer) = receive.recv_timeout(Duration::from_millis(50)) {
                break Some(answer);
            }
        };
        *shared.answer.lock().unwrap() = None;
        self.change(|r| r.approval = None);
        answer
    }

    fn stopped(&self) -> bool {
        self.shared().stop.load(Ordering::SeqCst)
    }
}

fn run(app: &AppHandle, computer: &mut Result<platform::Computer, String>, ready: &mut Option<Ready>, thread: String, task: TaskRecord) {
    let state = app.state::<App>();
    let shared = state.shared.clone();
    let settings = state.settings.lock().unwrap().clone();
    let request = task.request.clone();
    let started = std::time::Instant::now();
    let mut host = AppHost { app: app.clone(), thread: thread.clone(), task };

    let aside = windows::step_aside(app, settings.step_aside);
    let stop_app = app.clone();
    let stop_keys = platform::StopKeys::listen(move || stop_app.state::<App>().shared.stop.store(true, Ordering::SeqCst));

    let failed =
        |failure: Failure| Outcome { ending: Ending::Failed(failure), actions: 0, output_tokens: 0, notes: Vec::new(), always: Vec::new() };
    let outcome = match (computer.as_mut(), stop_keys.as_ref()) {
        (Err(why), _) => failed(Failure::new("no-control", why.clone())),
        // Without a way to stop it, nothing starts.
        (_, Err(why)) => failed(Failure::new("no-stop-keys", why.clone())),
        (Ok(computer), Ok(_)) => {
            platform::start_request(computer);
            let quick = instant::match_instant(&request)
                .map(|command| agent::run_instant(&command, &settings.permissions, computer, &mut host))
                // Not that simple after all: let Claude find a way.
                .filter(|o| !matches!(&o.ending, Ending::Failed(f) if f.detail.contains("is installed")));
            match quick {
                Some(outcome) => outcome,
                None => ask_claude(app, ready, &thread, &request, &settings, computer, &mut host).unwrap_or_else(failed),
            }
        }
    };
    drop(stop_keys);

    // After a stop or an error, that Claude is in the middle of something.
    if matches!(outcome.ending, Ending::Stopped | Ending::Failed(_)) {
        *ready = None;
    }
    let task = &mut host.task;
    task.duration_ms = started.elapsed().as_millis() as u64;
    task.actions = outcome.actions;
    task.output_tokens = outcome.output_tokens;
    task.notes = outcome.notes;
    for step in task.steps.iter_mut().filter(|s| s.state == "running") {
        step.state = "stopped".into();
    }
    let status = match outcome.ending {
        Ending::Done(reply) => {
            task.reply = reply;
            "done"
        }
        Ending::Question(reply) => {
            task.reply = reply;
            "question"
        }
        Ending::Stopped => "stopped",
        Ending::Failed(failure) => {
            task.error = failure.code;
            task.error_detail = failure.detail;
            "failed"
        }
    };
    task.status = status.into();
    let task = host.task.clone();
    if !outcome.always.is_empty() {
        let mut settings = state.settings.lock().unwrap();
        for permission in outcome.always {
            settings.permissions.retain(|p| p.identity != permission.identity);
            settings.permissions.push(permission);
        }
        let _ = settings.save(&state.settings_path);
        let _ = app.emit("settings", settings.clone());
    }
    {
        let mut threads = state.threads.lock().unwrap();
        let _ = threads.update(&host.thread, &task);
        if let Err(why) = threads.save() {
            let _ = app.emit("problem", why);
        }
    }
    shared.running.lock().unwrap().take();
    shared.stop.store(false, Ordering::SeqCst);
    let _ = app.emit("running", None::<Running>);
    let _ = app.emit("finished", json!({ "thread": host.thread, "task": task }));
    let _ = app.emit("library", state.summary());
    windows::come_back(app, aside, &task);
}

fn ask_claude(
    app: &AppHandle,
    ready: &mut Option<Ready>,
    thread: &str,
    request: &str,
    settings: &openuse_core::settings::Settings,
    computer: &mut platform::Computer,
    host: &mut AppHost,
) -> Result<Outcome, Failure> {
    let state = app.state::<App>();
    // Right after the start, Claude Code is still being looked for.
    let limit = std::time::Instant::now() + Duration::from_secs(20);
    while state.claude.lock().unwrap().state == "checking" && std::time::Instant::now() < limit && !host.stopped() {
        std::thread::sleep(Duration::from_millis(50));
    }
    let status = state.claude.lock().unwrap().clone();
    match status.state.as_str() {
        "missing" => return Err(Failure::new("claude-missing", "")),
        "signed-out" => return Err(Failure::new("claude-signed-out", "")),
        "api-key" => return Err(Failure::new("claude-api-key", "")),
        _ => {}
    }
    let options = options(app).ok_or_else(|| Failure::new("claude-missing", ""))?;
    let fits = ready.as_mut().is_some_and(|r| {
        r.options == options && r.requests < REUSE_LIMIT && (r.thread.is_empty() || r.thread == thread) && r.claude.free()
    });
    if !fits {
        *ready = None;
        *ready = Some(open(options)?);
    }
    let claude = ready.as_mut().ok_or_else(|| Failure::new("claude-stopped", ""))?;
    // One that was part of this session already knows what happened.
    let memory = if claude.thread.is_empty() { state.threads.lock().unwrap().memory(thread) } else { String::new() };
    claude.thread = thread.to_string();
    claude.requests += 1;
    let task = Task {
        request,
        memory: &memory,
        permissions: &settings.permissions,
        pictures: settings.pictures != "never",
        settle: Duration::from_millis(180),
    };
    Ok(agent::run(&task, computer, &mut claude.claude, host))
}
