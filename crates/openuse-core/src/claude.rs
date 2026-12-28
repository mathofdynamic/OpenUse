//! The user's own Claude Code program, kept open so a request does not wait for
//! it to start. It answers one line at a time and each line is handed over the
//! moment it is complete.
//!
//! It is used as the user set it up, with the login it already has. The one
//! thing refused is a plain API key, which would cost money per request.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use base64::Engine;
use serde::Serialize;
use serde_json::{Value, json};

use crate::desktop::Picture;

/// A problem with a code the interface can translate.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Failure {
    pub code: String,
    pub detail: String,
}

impl Failure {
    pub fn new(code: &str, detail: impl Into<String>) -> Failure {
        Failure { code: code.into(), detail: detail.into() }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum BrainEvent {
    /// One complete line of the answer.
    Line(String),
    /// The answer is complete.
    TurnDone {
        output_tokens: u64,
    },
    Failed(Failure),
}

/// Whoever writes the command lines: Claude, or a script in tests.
pub trait Brain {
    fn send(&mut self, text: &str, picture: Option<&Picture>) -> Result<(), Failure>;
    /// None when nothing arrived within `wait`.
    fn next(&mut self, wait: Duration) -> Option<BrainEvent>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClaudeOptions {
    pub program: PathBuf,
    pub model: String,
    /// An API key in the environment hides the login: start without it.
    pub without_key: bool,
}

const API_KEY: &str = "ANTHROPIC_API_KEY";

fn command(program: &Path, without_key: bool) -> Command {
    let mut command = Command::new(program);
    if without_key {
        command.env_remove(API_KEY);
    }
    // Left behind when OpenUse is started from inside a Claude session.
    command.env_remove("CLAUDECODE");
    // Notes meant for coding would only slow it down and confuse it here.
    command.env("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1").env("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1");
    command.env("CLAUDE_CODE_MAX_RETRIES", "4").env("NO_COLOR", "1").current_dir(std::env::temp_dir());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

pub struct Claude {
    child: Child,
    stdin: Option<ChildStdin>,
    events: Receiver<BrainEvent>,
    answering: bool,
}

impl Claude {
    pub fn start(options: &ClaudeOptions, prompt: &str) -> Result<Claude, Failure> {
        let mut child = command(&options.program, options.without_key)
            .args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"])
            .args(["--include-partial-messages", "--no-session-persistence", "--strict-mcp-config", "--tools", ""])
            .args(["--disable-slash-commands", "--no-chrome", "--effort", "low"])
            // The user's hooks are for their own sessions.
            .args(["--settings", r#"{"disableAllHooks":true}"#])
            .args(["--model", &options.model, "--system-prompt", prompt])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| Failure::new("claude-missing", e.to_string()))?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().ok_or_else(|| Failure::new("claude-stopped", ""))?;
        let (send, events) = channel();
        std::thread::spawn(move || {
            let mut reader = StreamReader::new();
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                for event in reader.read(&line) {
                    if send.send(event).is_err() {
                        return;
                    }
                }
            }
            let _ = send.send(BrainEvent::Failed(reader.failure().unwrap_or_else(|| Failure::new("claude-stopped", ""))));
        });
        Ok(Claude { child, stdin, events, answering: false })
    }

    /// Running, and done with its last answer.
    pub fn free(&mut self) -> bool {
        !self.answering && matches!(self.child.try_wait(), Ok(None))
    }
}

impl Brain for Claude {
    fn send(&mut self, text: &str, picture: Option<&Picture>) -> Result<(), Failure> {
        let mut content = Vec::new();
        if let Some(picture) = picture {
            let data = base64::engine::general_purpose::STANDARD.encode(&picture.jpeg);
            content.push(json!({"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": data}}));
        }
        content.push(json!({"type": "text", "text": text}));
        let message = json!({"type": "user", "message": {"role": "user", "content": content}});
        let stdin = self.stdin.as_mut().ok_or_else(|| Failure::new("claude-stopped", ""))?;
        self.answering = true;
        writeln!(stdin, "{message}").and_then(|()| stdin.flush()).map_err(|e| {
            // The reason it stopped, when it gave one, is worth more than "broken pipe".
            let said = self.events.try_iter().find_map(|e| if let BrainEvent::Failed(f) = e { Some(f) } else { None });
            said.unwrap_or_else(|| Failure::new("claude-stopped", e.to_string()))
        })
    }

    fn next(&mut self, wait: Duration) -> Option<BrainEvent> {
        let event = self.events.recv_timeout(wait).ok();
        if matches!(event, Some(BrainEvent::TurnDone { .. })) {
            self.answering = false;
        }
        event
    }
}

impl Drop for Claude {
    fn drop(&mut self) {
        drop(self.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Turns Claude's stream into lines and explains failures.
#[derive(Default)]
pub struct StreamReader {
    buffer: String,
    category: Option<String>,
    fatal: Option<Failure>,
}

impl StreamReader {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn read(&mut self, line: &str) -> Vec<BrainEvent> {
        let Ok(event) = serde_json::from_str::<Value>(line) else { return Vec::new() };
        let text = |key: &str| event[key].as_str();
        let mut out = Vec::new();
        match (text("type").unwrap_or(""), text("subtype").unwrap_or("")) {
            ("system", "init") => {
                let source = text("apiKeySource").unwrap_or("none");
                if source != "none" && source != "oauth" {
                    let failure = Failure::new("claude-api-key", source);
                    self.fatal = Some(failure.clone());
                    out.push(BrainEvent::Failed(failure));
                }
            }
            ("system", "api_retry") => {
                let network = event["error_status"].is_null();
                self.category = Some(if network { "network" } else { text("error").unwrap_or("unknown") }.to_string());
            }
            ("stream_event", _) => {
                let delta = &event["event"]["delta"];
                if delta["type"] == "text_delta" {
                    self.buffer.push_str(delta["text"].as_str().unwrap_or(""));
                    while let Some(end) = self.buffer.find('\n') {
                        let line: String = self.buffer.drain(..=end).collect();
                        if !line.trim().is_empty() {
                            out.push(BrainEvent::Line(line.trim().to_string()));
                        }
                    }
                }
            }
            ("assistant", _) => match text("error") {
                // A failed attempt already gave the more exact reason.
                Some(error) if self.category.is_none() || error != "server_error" => self.category = Some(error.to_string()),
                Some(_) => {}
                None => self.category = None,
            },
            ("result", _) if event["is_error"] == true => {
                self.buffer.clear();
                let failure = explain(self.category.take().as_deref(), text("result").unwrap_or(""));
                out.push(BrainEvent::Failed(failure));
            }
            ("result", _) => {
                let rest = std::mem::take(&mut self.buffer);
                if !rest.trim().is_empty() {
                    out.push(BrainEvent::Line(rest.trim().to_string()));
                }
                self.category = None;
                out.push(BrainEvent::TurnDone { output_tokens: event["usage"]["output_tokens"].as_u64().unwrap_or(0) });
            }
            _ => {}
        }
        out
    }

    fn failure(&self) -> Option<Failure> {
        self.fatal.clone().or_else(|| self.category.as_deref().map(|c| explain(Some(c), "")))
    }
}

fn explain(category: Option<&str>, text: &str) -> Failure {
    let lower = text.to_lowercase();
    let said = |parts: &[&str]| parts.iter().any(|p| lower.contains(p));
    let code = match category.unwrap_or("") {
        "authentication_failed" => "claude-signed-out",
        _ if said(&["not logged in", "please run /login"]) => "claude-signed-out",
        "oauth_org_not_allowed" => "claude-org",
        "account_on_hold" => "claude-on-hold",
        "rate_limit" => "claude-limit",
        _ if said(&["session limit", "usage limit", "weekly limit"]) => "claude-limit",
        "billing_error" => "claude-billing",
        "network" => "claude-network",
        _ if said(&["econn", "enotfound", "etimedout", "firewall", "proxy", "connection refused"]) => "claude-network",
        "overloaded" | "server_error" => "claude-busy",
        "model_not_found" => "claude-model",
        _ => "claude-unknown",
    };
    Failure::new(code, crate::clip(text, 300))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeStatus {
    /// "missing", "signed-out", "api-key", "ready" or "unknown".
    pub state: String,
    pub version: String,
    pub program: String,
    #[serde(skip)]
    pub without_key: bool,
}

fn run(program: &Path, without_key: bool, arguments: &[&str]) -> Option<(bool, String)> {
    let mut child =
        command(program, without_key).args(arguments).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = std::io::Read::read_to_string(&mut stdout, &mut text);
        text
    });
    let deadline = Instant::now() + Duration::from_secs(15);
    let ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(30)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    Some((ok, reader.join().unwrap_or_default()))
}

/// Finds Claude Code and asks it how it is signed in. The first one that is
/// ready wins; otherwise the first one found explains what is missing.
pub fn check(configured: &str) -> ClaudeStatus {
    let mut best: Option<ClaudeStatus> = None;
    for program in candidates(configured) {
        let Some((true, version)) = run(&program, false, &["--version"]) else { continue };
        let ask = |without_key| run(&program, without_key, &["auth", "status", "--json"]).map_or("unknown", |(_, text)| login_state(&text));
        let mut state = ask(false);
        let without_key = state == "api-key" && std::env::var_os(API_KEY).is_some() && ask(true) == "ready";
        if without_key {
            state = "ready";
        }
        let status = ClaudeStatus {
            state: state.into(),
            version: version.split_whitespace().next().unwrap_or("").into(),
            program: program.to_string_lossy().into_owned(),
            without_key,
        };
        if state == "ready" {
            return status;
        }
        best.get_or_insert(status);
    }
    best.unwrap_or(ClaudeStatus { state: "missing".into(), version: String::new(), program: String::new(), without_key: false })
}

fn login_state(text: &str) -> &'static str {
    let Ok(status) = serde_json::from_str::<Value>(text) else { return "unknown" };
    let method = status["authMethod"].as_str().unwrap_or("").to_lowercase();
    if status["loggedIn"] == false || method == "none" {
        return "signed-out";
    }
    let api = ["api_key", "apikey", "api key", "third_party", "third party", "console", "profile"];
    let provider = status["apiProvider"].as_str().unwrap_or("firstParty");
    if api.iter().any(|m| method.contains(m)) || provider != "firstParty" {
        return "api-key";
    }
    if status["loggedIn"] == true || !method.is_empty() { "ready" } else { "unknown" }
}

/// Where Claude Code can be, best first. Never a .cmd file: starting one goes
/// through the command prompt, which reads quotes in the prompt its own way.
fn candidates(configured: &str) -> Vec<PathBuf> {
    let configured = configured.trim().trim_matches('"');
    if !configured.is_empty() {
        return vec![PathBuf::from(configured)];
    }
    let name = if cfg!(windows) { "claude.exe" } else { "claude" };
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let package = |root: PathBuf| root.join("node_modules/@anthropic-ai/claude-code/bin").join(name);
    let mut found: Vec<PathBuf> = Vec::new();
    for folder in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
        found.push(folder.join(name));
        found.push(package(folder));
    }
    found.extend(var("USERPROFILE").or_else(|| var("HOME")).map(|home| home.join(".local/bin").join(name)));
    found.extend(var("APPDATA").map(|root| package(root.join("npm"))));
    found.extend(var("LOCALAPPDATA").map(|root| package(root.join("npm"))));
    found.extend(var("ProgramFiles").map(|root| package(root.join("nodejs"))));
    let mut unique: Vec<PathBuf> = Vec::new();
    for path in found {
        if path.is_file() && !unique.contains(&path) {
            unique.push(path);
        }
    }
    unique
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delta(text: &str) -> String {
        json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": text}}}).to_string()
    }
    fn failed(text: &str) -> String {
        json!({"type": "result", "is_error": true, "result": text}).to_string()
    }
    fn code(events: Vec<BrainEvent>) -> String {
        match events.last() {
            Some(BrainEvent::Failed(f)) => f.code.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn hands_over_each_line_when_it_is_complete() {
        let mut r = StreamReader::new();
        assert_eq!(r.read(&delta("click \"1")), vec![]);
        assert_eq!(
            r.read(&delta("\"\nclick \"2\"\ncli")),
            vec![BrainEvent::Line("click \"1\"".into()), BrainEvent::Line("click \"2\"".into())]
        );
        r.read(&delta("ck \"3\""));
        let end = r.read(&json!({"type": "result", "is_error": false, "usage": {"output_tokens": 9}}).to_string());
        assert_eq!(end, vec![BrainEvent::Line("click \"3\"".into()), BrainEvent::TurnDone { output_tokens: 9 }]);
        assert_eq!(r.read("not json"), vec![]);
    }

    #[test]
    fn an_api_key_stops_the_task() {
        let init = json!({"type": "system", "subtype": "init", "apiKeySource": "ANTHROPIC_API_KEY"}).to_string();
        assert_eq!(code(StreamReader::new().read(&init)), "claude-api-key");
        assert_eq!(StreamReader::new().read(&init.replace("ANTHROPIC_API_KEY", "none")), vec![]);
    }

    #[test]
    fn explains_failures() {
        let mut r = StreamReader::new();
        r.read(&json!({"type": "assistant", "error": "authentication_failed"}).to_string());
        assert_eq!(code(r.read(&failed("Not logged in"))), "claude-signed-out");
        r.read(&json!({"type": "system", "subtype": "api_retry", "error": "unknown", "error_status": null}).to_string());
        r.read(&json!({"type": "assistant", "error": "server_error"}).to_string());
        assert_eq!(code(r.read(&failed("API Error"))), "claude-network");
        r.read(&json!({"type": "system", "subtype": "api_retry", "error": "rate_limit", "error_status": 429}).to_string());
        assert_eq!(code(r.read(&failed("x"))), "claude-limit");
        assert_eq!(code(r.read(&failed("x"))), "claude-unknown");
    }

    #[test]
    fn the_login_the_cli_already_has_is_used() {
        assert_eq!(login_state(r#"{"loggedIn":true,"authMethod":"oauth_token","apiProvider":"firstParty"}"#), "ready");
        // Its own settings and environment reach it untouched.
        let command = command(Path::new("claude"), false);
        assert!(!command.get_args().any(|a| a == "--setting-sources"));
        assert!(!command.get_envs().any(|(name, _)| name.to_string_lossy().starts_with("ANTHROPIC_")));
        assert_eq!(login_state(r#"{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty"}"#), "ready");
        assert_eq!(login_state(r#"{"loggedIn":true,"authMethod":"api_key"}"#), "api-key");
        assert_eq!(login_state(r#"{"loggedIn":true,"authMethod":"third_party","apiProvider":"bedrock"}"#), "api-key");
        assert_eq!(login_state(r#"{"loggedIn":false,"authMethod":"none"}"#), "signed-out");
        assert_eq!(login_state("Signed in"), "unknown");
    }
}
