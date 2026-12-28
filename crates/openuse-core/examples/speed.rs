//! Real Claude Code on simulated apps: is it right, and how long does it take?
//! `cargo run --release --example speed -- [--inherit] [--runs=2] [--model=haiku] [--reuse]`
//! `--reuse` gives every request to the same Claude, like follow-ups do.
//! `--inherit` keeps the caller's own Claude settings (developer checks only).

use std::time::{Duration, Instant};

use openuse_core::agent::{self, Ending, PROMPT, Task};
use openuse_core::claude::{self, Claude, ClaudeOptions};
use openuse_core::fake::{FakeDesktop, TestHost};
use openuse_core::policy::default_permissions;

type Case = (&'static str, &'static str, &'static str, fn(&FakeDesktop) -> bool);
const CASES: &[Case] = &[
    ("note", "Notepad", "Type \"Hello from OpenUse\" into Notepad.", |d| d.value("Notepad", "Text editor") == "Hello from OpenUse"),
    ("open", "Calculator", "Open Notepad and type \"Buy milk\".", |d| d.value("Notepad", "Text editor") == "Buy milk"),
    ("sum", "Calculator", "Use the open Calculator to work out 128 times 46.", |d| d.value("Calculator", "Display") == "5888"),
    ("minus", "Calculator", "Use the open Calculator to work out 973 minus 58.", |d| d.value("Calculator", "Display") == "915"),
    ("form", "Contacts", "In Contacts, add Sara Miller, email sara@example.com, city Berlin, turn on Newsletter, and save.", |d| {
        d.value("Contacts", "Full name") == "Sara Miller"
            && d.value("Contacts", "Email") == "sara@example.com"
            && d.value("Contacts", "City") == "Berlin"
            && d.value("Contacts", "Newsletter") == "on"
            && d.value("Contacts", "Status") == "Contact saved"
    }),
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let option = |name: &str| args.iter().find_map(|a| a.strip_prefix(&format!("--{name}=")).map(str::to_string));
    let inherit = args.iter().any(|a| a == "--inherit");
    let runs: usize = option("runs").and_then(|r| r.parse().ok()).unwrap_or(2);
    let status = claude::check("", inherit);
    println!("Claude Code {}: {}", status.version, status.state);
    let options = ClaudeOptions { program: status.program.into(), model: option("model").unwrap_or("haiku".into()), inherit };
    let mut times = Vec::new();
    let mut wrong = 0;
    let reuse = args.iter().any(|a| a == "--reuse");
    let mut kept: Option<Claude> = None;
    for (name, app, request, passed) in CASES.iter().cycle().take(CASES.len() * runs) {
        if !reuse || kept.is_none() {
            kept = Some(Claude::start(&options, PROMPT).expect("Claude starts"));
            std::thread::sleep(Duration::from_secs(2));
        }
        let brain = kept.as_mut().expect("just started");
        let mut desktop = FakeDesktop::new(&[app]);
        desktop.delay = Duration::from_millis(40);
        let mut host = TestHost::default();
        let started = Instant::now();
        let task = Task { request, memory: "", permissions: &default_permissions(), pictures: false, settle: Duration::from_millis(150) };
        let outcome = agent::run(&task, &mut desktop, brain, &mut host);
        let seconds = started.elapsed().as_secs_f32();
        let ok = matches!(outcome.ending, Ending::Done(_)) && passed(&desktop);
        println!("{name:6} {} {seconds:5.1}s {:2} actions  {:?}", if ok { "PASS" } else { "FAIL" }, outcome.actions, outcome.ending);
        wrong += usize::from(!ok);
        times.push(seconds);
    }
    times.sort_by(f32::total_cmp);
    println!("\n{} of {} right, median {:.1}s", times.len() - wrong, times.len(), times[times.len() / 2]);
    std::process::exit(i32::from(wrong > 0));
}
