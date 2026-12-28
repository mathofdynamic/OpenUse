//! A simulated computer and a scripted Claude, for tests and speed checks.

use std::cell::Cell;
use std::collections::VecDeque;
use std::time::Duration;

use crate::agent::{Approval, Event, Host};
use crate::claude::{Brain, BrainEvent, Failure};
use crate::desktop::{Click, Desktop, Element, Picture, View, Window};
use crate::policy::Answer;

type Control = (&'static str, &'static str);
const CHROME: &[&str] = &[
    "Minimize",
    "Maximize",
    "Close",
    "File",
    "Edit menu",
    "View",
    "Help",
    "Zoom in",
    "Zoom out",
    "Settings",
    "Undo",
    "Redo",
    "Print",
    "Search",
];
const NOTEPAD: &[Control] = &[("document", "Text editor")];
const CALCULATOR: &[Control] = &[
    ("text", "Display"),
    ("button", "0"),
    ("button", "1"),
    ("button", "2"),
    ("button", "3"),
    ("button", "4"),
    ("button", "5"),
    ("button", "6"),
    ("button", "7"),
    ("button", "8"),
    ("button", "9"),
    ("button", "Plus"),
    ("button", "Minus"),
    ("button", "Multiply by"),
    ("button", "Divide by"),
    ("button", "Equals"),
    ("button", "Clear"),
];
const CONTACTS: &[Control] =
    &[("field", "Full name"), ("field", "Email"), ("field", "City"), ("checkbox", "Newsletter"), ("button", "Save"), ("text", "Status")];

struct App {
    name: &'static str,
    elements: Vec<Element>,
}

pub struct FakeDesktop {
    apps: Vec<App>,
    front: usize,
    expression: String,
    /// Time every look and every action takes.
    pub delay: Duration,
}

impl FakeDesktop {
    pub fn new(apps: &[&str]) -> Self {
        let mut desktop = FakeDesktop { apps: Vec::new(), front: 0, expression: String::new(), delay: Duration::ZERO };
        for app in apps {
            desktop.open_app(app).expect("a known app");
        }
        desktop
    }

    pub fn value(&self, app: &str, name: &str) -> String {
        let app = self.apps.iter().find(|a| a.name == app);
        app.and_then(|a| a.elements.iter().find(|e| e.name == name)).and_then(|e| e.value.clone()).unwrap_or_default()
    }

    pub fn set(&mut self, app: &str, name: &str, value: &str) {
        for app in self.apps.iter_mut().filter(|a| a.name == app) {
            for element in app.elements.iter_mut().filter(|e| e.name == name) {
                element.value = Some(value.to_string());
            }
        }
    }

    fn calculate(&mut self, key: &str) {
        match key {
            "Clear" => self.expression.clear(),
            "Equals" => {
                if let Some(at) = self.expression.find(['+', '-', '*', '/'])
                    && let (Ok(a), Ok(b)) = (self.expression[..at].parse::<f64>(), self.expression[at + 1..].parse::<f64>())
                {
                    let result = match &self.expression[at..=at] {
                        "+" => a + b,
                        "-" => a - b,
                        "*" => a * b,
                        _ => a / b,
                    };
                    self.expression = result.to_string();
                }
            }
            "Plus" => self.expression.push('+'),
            "Minus" => self.expression.push('-'),
            "Multiply by" => self.expression.push('*'),
            "Divide by" => self.expression.push('/'),
            digit => self.expression.push_str(digit),
        }
        let shown = self.expression.clone();
        self.set("Calculator", "Display", &shown);
    }

    fn keys(&mut self, text: &str) {
        for c in text.chars() {
            match c {
                '0'..='9' => self.calculate(&c.to_string()),
                '+' => self.calculate("Plus"),
                '-' => self.calculate("Minus"),
                '*' | '×' => self.calculate("Multiply by"),
                '/' => self.calculate("Divide by"),
                '=' => self.calculate("Equals"),
                _ => {}
            }
        }
    }
}

impl Desktop for FakeDesktop {
    fn view(&mut self, with_picture: bool) -> Result<View, String> {
        std::thread::sleep(self.delay);
        let window = |a: &App| Window { title: a.name.into(), app: a.name.into(), identity: a.name.to_lowercase() };
        Ok(View {
            windows: self.apps.iter().map(window).collect(),
            front: self.apps.get(self.front).map(window),
            elements: self.apps.get(self.front).map(|a| a.elements.clone()).unwrap_or_default(),
            truncated: false,
            picture: with_picture.then(|| Picture { jpeg: vec![1], width: 100, height: 100 }),
        })
    }

    fn press(&mut self, element: u32, _: Click) -> Result<(), String> {
        std::thread::sleep(self.delay);
        let app = &mut self.apps[self.front];
        let name = app.name;
        let pressed = app.elements.iter_mut().find(|e| e.id == element).ok_or("gone")?;
        let label = pressed.name.clone();
        if pressed.role == "checkbox" {
            pressed.value = Some(if pressed.value.as_deref() == Some("on") { "off" } else { "on" }.into());
        }
        if name == "Calculator" && CALCULATOR.iter().any(|(role, n)| *role == "button" && *n == label) {
            self.calculate(&label);
        }
        if name == "Contacts" && label == "Save" {
            self.set("Contacts", "Status", "Contact saved");
        }
        Ok(())
    }

    fn type_into(&mut self, element: u32, text: &str, replace: bool) -> Result<(), String> {
        std::thread::sleep(self.delay);
        let field = self.apps[self.front].elements.iter_mut().find(|e| e.id == element).ok_or("gone")?;
        if !matches!(field.role.as_str(), "field" | "document") {
            return Err("element takes no text".into());
        }
        let before = if replace { String::new() } else { field.value.clone().unwrap_or_default() };
        field.value = Some(before + text);
        Ok(())
    }

    fn type_text(&mut self, text: &str) -> Result<(), String> {
        std::thread::sleep(self.delay);
        match self.apps.get(self.front).map(|a| a.name) {
            Some("Calculator") => self.keys(text),
            Some("Notepad") => {
                let before = self.value("Notepad", "Text editor");
                self.set("Notepad", "Text editor", &(before + text));
            }
            _ => return Err("no text field has the focus".into()),
        }
        Ok(())
    }

    fn press_key(&mut self, chord: &str) -> Result<(), String> {
        std::thread::sleep(self.delay);
        if self.apps.get(self.front).is_some_and(|a| a.name == "Calculator") {
            if chord.eq_ignore_ascii_case("enter") {
                self.calculate("Equals");
            } else {
                self.keys(chord);
            }
        }
        Ok(())
    }

    fn scroll(&mut self, _: i32) -> Result<(), String> {
        Ok(())
    }
    fn click_at(&mut self, _: u32, _: u32, _: Click) -> Result<(), String> {
        Ok(())
    }
    fn drag(&mut self, _: (u32, u32), _: (u32, u32)) -> Result<(), String> {
        Ok(())
    }

    fn open_app(&mut self, name: &str) -> Result<(), String> {
        std::thread::sleep(self.delay);
        let known = [("Notepad", NOTEPAD), ("Calculator", CALCULATOR), ("Contacts", CONTACTS)];
        let (name, controls) = known.into_iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).ok_or(format!("{name} is not installed"))?;
        if let Some(at) = self.apps.iter().position(|a| a.name == name) {
            self.front = at;
            return Ok(());
        }
        let all = CHROME.iter().map(|n| ("button", *n)).chain(controls.iter().copied());
        let elements = all.enumerate().map(|(i, (role, name))| Element {
            id: i as u32 + 1,
            role: role.into(),
            name: name.into(),
            value: match role {
                "checkbox" => Some("off".into()),
                "field" | "document" | "text" => Some(String::new()),
                _ => None,
            },
            enabled: true,
            ..Default::default()
        });
        self.apps.push(App { name, elements: elements.collect() });
        self.front = self.apps.len() - 1;
        Ok(())
    }

    fn open_link(&mut self, _: &str) -> Result<(), String> {
        Ok(())
    }

    fn switch_to(&mut self, title: &str) -> Result<(), String> {
        self.front = self.apps.iter().position(|a| a.name == title).ok_or("no such window")?;
        Ok(())
    }
}

/// Answers with prepared turns and records what it was told.
pub struct Script {
    turns: VecDeque<String>,
    pending: VecDeque<BrainEvent>,
    pub sent: Vec<String>,
}

impl Script {
    pub fn new(turns: &[&str]) -> Self {
        Script { turns: turns.iter().map(|t| t.to_string()).collect(), pending: VecDeque::new(), sent: Vec::new() }
    }
}

impl Brain for Script {
    fn send(&mut self, text: &str, _: Option<&Picture>) -> Result<(), Failure> {
        self.sent.push(text.to_string());
        let turn = self.turns.pop_front().ok_or_else(|| Failure::new("script-ended", ""))?;
        self.pending.extend(turn.lines().map(|l| BrainEvent::Line(l.to_string())));
        self.pending.push_back(BrainEvent::TurnDone { output_tokens: 1 });
        Ok(())
    }
    fn next(&mut self, _: Duration) -> Option<BrainEvent> {
        self.pending.pop_front()
    }
}

#[derive(Default)]
pub struct TestHost {
    pub events: Vec<Event>,
    pub asked: Vec<Approval>,
    /// None allows once.
    pub answer: Option<Answer>,
    /// Stop once this many steps are finished.
    pub stop_after: Option<usize>,
    pub finished: Cell<usize>,
}

impl Host for TestHost {
    fn emit(&mut self, event: Event) {
        if matches!(&event, Event::Step { step } if step.state == "done") {
            self.finished.set(self.finished.get() + 1);
        }
        self.events.push(event);
    }
    fn ask(&mut self, approval: &Approval) -> Option<Answer> {
        self.asked.push(approval.clone());
        Some(self.answer.unwrap_or(Answer::AllowOnce))
    }
    fn stopped(&self) -> bool {
        self.stop_after.is_some_and(|n| self.finished.get() >= n)
    }
}
