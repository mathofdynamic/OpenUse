//! Simple requests that need no model: they run at once. Anything that is not
//! clearly one of these goes to Claude.

use crate::command::Command;

const JOINERS: &[&str] = &["and", "then", "in", "into", "on", "with", "to", "for", "from", "و", "بعد", "سپس", "در", "داخل"];

pub fn match_instant(request: &str) -> Option<Command> {
    let text = request.trim().trim_end_matches(['.', '!']).trim();
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower.split_whitespace().collect();
    match words.as_slice() {
        ["scroll", way @ ("down" | "up")] => return Some(Command::Scroll { notches: if *way == "down" { 5 } else { -5 } }),
        ["undo"] => return Some(Command::Press { chord: "CTRL+Z".into() }),
        ["redo"] => return Some(Command::Press { chord: "CTRL+Y".into() }),
        ["press", chord] if chord.len() <= 24 => return Some(Command::Press { chord: chord.to_uppercase() }),
        _ => {}
    }
    // "open Paint", «پینت را باز کن»
    let name = if lower.starts_with("open ") { text.get(5..)? } else { text.strip_suffix("را باز کن")? }.trim();
    let simple = !name.is_empty()
        && name.chars().count() <= 40
        && name.split_whitespace().count() <= 4
        && !name.split_whitespace().any(|w| JOINERS.contains(&w.to_lowercase().as_str()))
        && !name.split_whitespace().next().is_some_and(|w| ["the", "a", "an", "my", "this", "new"].contains(&w.to_lowercase().as_str()))
        && name.chars().all(|c| c.is_alphanumeric() || " .+&-".contains(c));
    simple.then(|| Command::Open { target: name.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_clear_requests_match() {
        assert_eq!(match_instant("Open Paint."), Some(Command::Open { target: "Paint".into() }));
        assert_eq!(match_instant("Calculator را باز کن"), Some(Command::Open { target: "Calculator".into() }));
        assert_eq!(match_instant("scroll down"), Some(Command::Scroll { notches: 5 }));
        assert_eq!(match_instant("press ctrl+s"), Some(Command::Press { chord: "CTRL+S".into() }));
        for request in [
            "Open Notepad and type hi",
            "open the last file",
            "open my mail",
            "delete it",
            "open",
            "open C:\\x.exe",
            "scroll down to the end",
        ] {
            assert_eq!(match_instant(request), None, "{request}");
        }
    }
}
