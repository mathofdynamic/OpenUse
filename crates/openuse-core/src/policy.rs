//! What may happen without asking, what needs a yes, and what never happens.

use serde::{Deserialize, Serialize};

use crate::command::Command;
use crate::desktop::{Element, Window};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Risk {
    /// Ordinary control of an app: asked once per app.
    Control,
    /// Sends, buys, installs, changes the system: asked every time.
    Sensitive,
    /// Deletes or discards: asked every time.
    Destructive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Level {
    Allow,
    Ask,
    Deny,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Permission {
    pub app: String,
    pub identity: String,
    pub level: Level,
}

pub fn default_permissions() -> Vec<Permission> {
    [("Notepad", "notepad"), ("Calculator", "calculatorapp")]
        .map(|(app, identity)| Permission { app: app.into(), identity: identity.into(), level: Level::Allow })
        .into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Answer {
    AllowOnce,
    AlwaysAllow,
    Deny,
}

#[derive(Debug, PartialEq)]
pub enum Verdict {
    Go,
    Ask(Risk),
    Never(String),
}

const DESTRUCTIVE: &[&str] = &[
    "delete",
    "remove",
    "uninstall",
    "format",
    "erase",
    "empty",
    "discard",
    "overwrite",
    "replace all",
    "reset",
    "don't save",
    "don’t save",
    "clear history",
    "حذف",
    "پاک کردن",
    "ذخیره نشود",
];
const SENSITIVE: &[&str] = &[
    "submit",
    "send",
    "purchase",
    "buy",
    "checkout",
    "place order",
    "pay",
    "install",
    "grant",
    "allow",
    "publish",
    "post",
    "share",
    "transfer",
    "sign in",
    "log in",
    "accept",
    "agree",
    "ارسال",
    "خرید",
    "پرداخت",
    "انتشار",
    "نصب",
];
const SECRET: &[&str] =
    &["password", "passcode", "credential", "secret", "security code", "one-time code", "otp", "cvv", "رمز عبور", "گذرواژه"];
const PASSWORD_APPS: &[&str] = &["password manager", "1password", "bitwarden", "lastpass", "keepass", "dashlane", "protonpass", "nordpass"];
/// Command lines and the registry: OpenUse operates apps, it does not run code.
const NEVER_APPS: &[&str] = &[
    "cmd",
    "wt",
    "windowsterminal",
    "openconsole",
    "conhost",
    "mintty",
    "alacritty",
    "wezterm-gui",
    "powershell_ise",
    "pwsh",
    "regedit",
    "mmc",
    "wscript",
    "cscript",
    "run",
];
/// The same anywhere in a name: "PowerShell 7 (x64)", "Git Bash".
const NEVER_WORDS: &[&str] = &["powershell", "command prompt", "terminal", "registry editor", "bash", "wsl", "git cmd"];
const SETTINGS_APPS: &[&str] = &["systemsettings", "settings", "control", "control panel", "taskmgr", "task manager"];

/// The phrase as whole words, so "Format" matches and "Information" does not.
fn has(text: &str, phrases: &[&str]) -> bool {
    let text = text.to_lowercase();
    phrases.iter().any(|phrase| {
        text.match_indices(phrase).any(|(at, found)| {
            let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
            edge(text[..at].chars().next_back()) && edge(text[at + found.len()..].chars().next())
        })
    })
}

pub fn normalize(app: &str) -> String {
    let app = app.trim().to_lowercase();
    app.strip_suffix(".exe").unwrap_or(&app).split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn never_app(app: &str, identity: &str) -> Option<String> {
    let names = [normalize(app), normalize(identity)];
    if names.iter().any(|n| PASSWORD_APPS.iter().any(|p| n.contains(p))) {
        return Some(format!("{app} keeps passwords, so OpenUse never controls it"));
    }
    names
        .iter()
        .any(|n| NEVER_APPS.contains(&n.as_str()) || has(n, NEVER_WORDS))
        .then(|| format!("{app} can run commands or change Windows itself, so OpenUse never controls it"))
}

/// The keys of a chord, lower case: "Ctrl+Shift+S" -> ctrl, shift, s.
pub fn chord_keys(chord: &str) -> Vec<String> {
    let chord = chord.trim().to_lowercase();
    if chord == "+" {
        return vec!["+".into()];
    }
    let plus = chord.ends_with("++");
    let mut keys: Vec<String> = chord.split('+').map(str::trim).filter(|k| !k.is_empty()).map(str::to_string).collect();
    if plus {
        keys.push("+".into());
    }
    for key in &mut keys {
        *key = match key.as_str() {
            "control" => "ctrl",
            "windows" | "super" | "meta" | "cmd" => "win",
            "return" => "enter",
            "escape" => "esc",
            "del" => "delete",
            other => other,
        }
        .to_string();
    }
    keys
}

/// Is this step safe in this window? `element` is the control it names.
pub fn judge(command: &Command, front: &Window, element: Option<&Element>, permissions: &[Permission], allowed_now: &[String]) -> Verdict {
    if matches!(command, Command::Wait { .. } | Command::Look | Command::Note { .. } | Command::Ask { .. } | Command::Done { .. }) {
        return Verdict::Go;
    }
    // Opening or switching concerns the app it goes to, not the one in front.
    let (app, identity) = match command {
        Command::Open { target } if is_link(target) => ("Web browser".to_string(), "web browser".to_string()),
        Command::Open { target } => (target.clone(), normalize(target)),
        _ => (front.app.clone(), front.identity.clone()),
    };
    if let Some(why) = never_app(&app, &identity) {
        return Verdict::Never(why);
    }
    let typing = matches!(command, Command::Type { .. } | Command::Replace { .. });
    if typing && element.is_some_and(|e| e.secure || has(&e.name, SECRET)) {
        return Verdict::Never("OpenUse never types passwords or codes. Please type it yourself".into());
    }
    let keys = match command {
        Command::Press { chord } => chord_keys(chord),
        _ => Vec::new(),
    };
    let key = |k: &str| keys.iter().any(|x| x == k);
    if key("win") && (key("r") || key("x")) {
        return Verdict::Never("the Run box and the system menu can run commands, so OpenUse never opens them".into());
    }
    let level = permissions
        .iter()
        .find(|p| normalize(&p.identity) == normalize(&identity))
        .or_else(|| permissions.iter().find(|p| normalize(&p.app) == normalize(&app)))
        .map_or(Level::Ask, |p| p.level);
    if level == Level::Deny {
        return Verdict::Never(format!("you blocked {app} in Settings"));
    }
    // What the pressed control says, and the question of the dialog around it.
    let mut about = String::new();
    if let (Command::Click { .. }, Some(e)) = (command, element) {
        about = format!("{} . {}", e.name, e.dialog.as_deref().unwrap_or(""));
        // Cancel in "Delete the file?" is the safe answer.
        if has(&e.name, &["cancel", "no", "close", "keep", "لغو", "خیر", "بستن"]) && !has(&e.name, DESTRUCTIVE) {
            about.clear();
        }
    }
    if has(&about, DESTRUCTIVE) || key("delete") {
        return Verdict::Ask(Risk::Destructive);
    }
    if has(&about, SENSITIVE) || has(&about, SECRET) || SETTINGS_APPS.contains(&normalize(&identity).as_str()) {
        return Verdict::Ask(Risk::Sensitive);
    }
    // A click on a bare point says nothing about what it presses, so it always
    // falls under the permission of the app.
    if level == Level::Allow || allowed_now.contains(&normalize(&identity)) || allowed_now.contains(&normalize(&app)) {
        return Verdict::Go;
    }
    Verdict::Ask(Risk::Control)
}

pub fn is_link(target: &str) -> bool {
    let target = target.to_lowercase();
    target.starts_with("https://") || target.starts_with("http://")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::parse;

    fn window(app: &str) -> Window {
        Window { title: app.into(), app: app.into(), identity: normalize(app) }
    }
    fn button(name: &str) -> Element {
        Element { id: 1, role: "button".into(), name: name.into(), enabled: true, ..Default::default() }
    }
    fn check(line: &str, app: &str, element: Option<Element>) -> Verdict {
        judge(&parse(line).unwrap().unwrap(), &window(app), element.as_ref(), &default_permissions(), &[])
    }

    #[test]
    fn known_apps_run_and_new_apps_ask() {
        assert_eq!(check(r#"click "Bold""#, "Notepad", Some(button("Bold"))), Verdict::Go);
        assert_eq!(check(r#"click "Bold""#, "Word", Some(button("Bold"))), Verdict::Ask(Risk::Control));
        assert_eq!(check(r#"open "Calculator""#, "Word", None), Verdict::Go);
        assert_eq!(check(r#"open "Paint""#, "Notepad", None), Verdict::Ask(Risk::Control));
        assert_eq!(check(r#"open "https://example.com""#, "Notepad", None), Verdict::Ask(Risk::Control));
    }

    #[test]
    fn risky_buttons_ask_even_in_allowed_apps() {
        assert_eq!(check(r#"click "Delete""#, "Notepad", Some(button("Delete"))), Verdict::Ask(Risk::Destructive));
        assert_eq!(check(r#"click "Don't save""#, "Notepad", Some(button("Don't save"))), Verdict::Ask(Risk::Destructive));
        assert_eq!(check(r#"click "Send""#, "Notepad", Some(button("Send"))), Verdict::Ask(Risk::Sensitive));
        assert_eq!(check(r#"click "Information""#, "Notepad", Some(button("Information"))), Verdict::Go);
        let ok = Element { dialog: Some("Delete Report 12? This cannot be undone.".into()), ..button("OK") };
        assert_eq!(check(r#"click "OK""#, "Notepad", Some(ok.clone())), Verdict::Ask(Risk::Destructive));
        assert_eq!(check(r#"click "Cancel""#, "Notepad", Some(Element { name: "Cancel".into(), ..ok })), Verdict::Go);
        assert_eq!(check("press DELETE", "Notepad", None), Verdict::Ask(Risk::Destructive));
    }

    #[test]
    fn passwords_and_command_lines_are_never_touched() {
        let secret = Element { secure: true, ..button("") };
        assert!(matches!(check(r#"type "field" "x""#, "Notepad", Some(secret)), Verdict::Never(_)));
        assert!(matches!(check(r#"type "Password" "x""#, "Notepad", Some(button("Password"))), Verdict::Never(_)));
        for app in [
            "PowerShell",
            "cmd.exe",
            "Terminal",
            "1Password",
            "regedit",
            "PowerShell 7 (x64)",
            "Windows PowerShell ISE",
            "Git Bash",
            "mintty",
            "Developer Command Prompt for VS 2022",
            "Windows Terminal",
            "Run",
        ] {
            assert!(matches!(check("press A", app, None), Verdict::Never(_)), "{app}");
            assert!(matches!(check(&format!("open \"{app}\""), "Notepad", None), Verdict::Never(_)), "{app}");
        }
        assert!(matches!(check("press WIN+R", "Notepad", None), Verdict::Never(_)));
    }

    #[test]
    fn a_blocked_app_stays_blocked() {
        let blocked = [Permission { app: "Word".into(), identity: "winword".into(), level: Level::Deny }];
        let w = Window { title: "a".into(), app: "Word".into(), identity: "winword".into() };
        let c = parse("press A").unwrap().unwrap();
        assert!(matches!(judge(&c, &w, None, &blocked, &["winword".into()]), Verdict::Never(_)));
        assert_eq!(judge(&c, &w, None, &[], &["winword".into()]), Verdict::Go);
    }

    #[test]
    fn chords() {
        assert_eq!(chord_keys("Control+Shift+Return"), ["ctrl", "shift", "enter"]);
        assert_eq!(chord_keys("ctrl++"), ["ctrl", "+"]);
        assert_eq!(chord_keys("+"), ["+"]);
    }
}
