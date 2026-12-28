//! The lines Claude writes. One line is one step, and it runs as soon as it is
//! complete. Controls are named, never numbered: with numbers, "#20" for the
//! button "2" made Claude press wrong digits.

use crate::desktop::Click;

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Click { name: String, click: Click },
    ClickAt { x: u32, y: u32, click: Click },
    Drag { from: (u32, u32), to: (u32, u32) },
    Type { name: Option<String>, text: String },
    Replace { name: String, text: String },
    Press { chord: String },
    Scroll { notches: i32 },
    Open { target: String },
    Switch { title: String },
    Wait { ms: u64 },
    Look,
    Note { text: String },
    Ask { text: String },
    Done { text: String },
}

const MAX_TEXT: usize = 20_000;

enum Token {
    Word(String),
    Text(String),
}

/// Words and "quoted text" with \" \\ \n \t inside.
fn tokens(line: &str) -> Option<Vec<Token>> {
    let mut out = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == '"' {
            chars.next();
            let mut text = String::new();
            loop {
                match chars.next()? {
                    '"' => break,
                    '\\' => match chars.next()? {
                        'n' => text.push('\n'),
                        't' => text.push('\t'),
                        'r' => {}
                        other => text.push(other),
                    },
                    other => text.push(other),
                }
            }
            out.push(Token::Text(text));
        } else {
            let mut word = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() || c == '"' {
                    break;
                }
                word.push(c);
                chars.next();
            }
            out.push(Token::Word(word));
        }
    }
    Some(out)
}

/// `Ok(None)` for a line that is no command at all, such as a stray sentence:
/// it is skipped. `Err` for a command that cannot be carried out as written.
pub fn parse(line: &str) -> Result<Option<Command>, String> {
    use Token::{Text, Word};
    let line = line.trim().trim_matches('`').trim();
    let verb = line.split(|c: char| c.is_whitespace() || c == '"').next().unwrap_or("");
    const VERBS: [&str; 16] = [
        "click", "double", "right", "drag", "type", "replace", "press", "scroll", "open", "switch", "wait", "look", "note", "ask", "done",
        "say",
    ];
    if !VERBS.contains(&verb) {
        return Ok(None);
    }
    let bad = || Err(format!("could not read this line: {}", crate::clip(line, 120)));
    let Some(parts) = tokens(line) else { return bad() };
    let click = match verb {
        "double" => Click::Double,
        "right" => Click::Right,
        _ => Click::Left,
    };
    let number = |w: &str| w.trim_end_matches(',').parse::<u32>().ok();
    let command = match (verb, &parts[1..]) {
        ("click" | "double" | "right", [Text(name)]) => Command::Click { name: name.clone(), click },
        ("click" | "double" | "right", [Word(x), Word(y)]) => match (number(x), number(y)) {
            (Some(x), Some(y)) => Command::ClickAt { x, y, click },
            _ => return prose(line, bad()),
        },
        ("drag", [Word(a), Word(b), Word(c), Word(d)]) => match (number(a), number(b), number(c), number(d)) {
            (Some(a), Some(b), Some(c), Some(d)) => Command::Drag { from: (a, b), to: (c, d) },
            _ => return prose(line, bad()),
        },
        ("type", [Text(text)]) => Command::Type { name: None, text: text.clone() },
        ("type", [Text(name), Text(text)]) => Command::Type { name: Some(name.clone()), text: text.clone() },
        ("replace", [Text(name), Text(text)]) => Command::Replace { name: name.clone(), text: text.clone() },
        ("press", [Word(chord)]) | ("press", [Text(chord)]) => Command::Press { chord: chord.clone() },
        ("scroll", [Word(way), rest @ ..]) => {
            let amount = match rest {
                [] => 3,
                [Word(n)] => match n.parse::<i32>() {
                    Ok(n) => n.clamp(1, 30),
                    Err(_) => return prose(line, bad()),
                },
                _ => return prose(line, bad()),
            };
            match way.as_str() {
                "down" => Command::Scroll { notches: amount },
                "up" => Command::Scroll { notches: -amount },
                _ => return prose(line, bad()),
            }
        }
        ("open", [Text(target)]) => Command::Open { target: target.clone() },
        ("switch", [Text(title)]) => Command::Switch { title: title.clone() },
        ("wait", [Word(ms)]) => match number(ms) {
            Some(ms) => Command::Wait { ms: u64::from(ms).min(10_000) },
            None => return prose(line, bad()),
        },
        ("look", []) => Command::Look,
        ("note", [Text(text)]) => Command::Note { text: text.clone() },
        ("ask", [Text(text)]) => Command::Ask { text: text.clone() },
        ("done" | "say", [Text(text)]) => Command::Done { text: text.clone() },
        ("done", []) => Command::Done { text: String::new() },
        _ => return prose(line, bad()),
    };
    if let Command::Type { text, .. } | Command::Replace { text, .. } = &command
        && text.chars().count() > MAX_TEXT
    {
        return Err("that text is too long for one line".into());
    }
    Ok(Some(command))
}

/// "open the file first" is a sentence, `open "File` is a broken command.
fn prose(line: &str, bad: Result<Option<Command>, String>) -> Result<Option<Command>, String> {
    if line.contains('"') || line.split_whitespace().count() <= 3 { bad } else { Ok(None) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(line: &str) -> Command {
        parse(line).unwrap().unwrap()
    }

    #[test]
    fn reads_every_command() {
        assert_eq!(ok(r#"click "Save""#), Command::Click { name: "Save".into(), click: Click::Left });
        assert_eq!(ok(r#"double "Report 1""#), Command::Click { name: "Report 1".into(), click: Click::Double });
        assert_eq!(ok("right 10, 20"), Command::ClickAt { x: 10, y: 20, click: Click::Right });
        assert_eq!(ok("drag 1 2 3 4"), Command::Drag { from: (1, 2), to: (3, 4) });
        assert_eq!(
            ok(r#"type "Name" "Sara \"S\" \\ x\ny""#),
            Command::Type { name: Some("Name".into()), text: "Sara \"S\" \\ x\ny".into() }
        );
        assert_eq!(ok(r#"type "hi""#), Command::Type { name: None, text: "hi".into() });
        assert_eq!(ok("press CTRL+S"), Command::Press { chord: "CTRL+S".into() });
        assert_eq!(ok("scroll up 5"), Command::Scroll { notches: -5 });
        assert_eq!(ok("wait 99999"), Command::Wait { ms: 10_000 });
        assert_eq!(ok(r#"`done "سلام"`"#), Command::Done { text: "سلام".into() });
    }

    #[test]
    fn prose_is_skipped_and_broken_commands_are_reported() {
        assert_eq!(parse("The display shows 915, so it worked.").unwrap(), None);
        assert_eq!(parse("open the settings page and then check it").unwrap(), None);
        assert!(parse(r#"click "Save"#).is_err());
        assert!(parse(r#"type "a" "b" "c""#).is_err());
        assert!(parse("click").is_err());
    }
}
