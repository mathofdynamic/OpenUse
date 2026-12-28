//! A stand-in for Claude Code in tests of the installed app: it speaks the same
//! format and answers a few known requests from what the window really shows.

use std::io::{BufRead, Write};

use serde_json::{Value, json};

fn say(event: Value) {
    println!("{event}");
    let _ = std::io::stdout().flush();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version") {
        println!("9.9.9 (stand-in)");
        return;
    }
    if args.iter().any(|a| a == "status") {
        println!("{}", json!({"loggedIn": true, "authMethod": "claude.ai", "apiProvider": "firstParty"}));
        return;
    }
    let mut request = String::new();
    let mut turn = 0;
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        let content = message["message"]["content"].as_array().cloned().unwrap_or_default();
        let text = content.iter().filter_map(|c| c["text"].as_str()).collect::<String>();
        let picture = content.iter().any(|c| c["type"] == "image");
        if let Some(new) = text.lines().find_map(|l| l.strip_prefix("Request: ")) {
            request = new.to_lowercase();
            turn = 0;
        }
        turn += 1;
        eprintln!("--- turn {turn}\n{text}");
        if let Ok(path) = std::env::var("OPENUSE_FAKE_LOG")
            && let Ok(mut log) = std::fs::OpenOptions::new().create(true).append(true).open(path)
        {
            let _ = writeln!(log, "--- turn {turn}, picture: {picture}\n{text}");
        }
        let editor = text.lines().find(|l| l.starts_with("document ") || l.starts_with("field ")).and_then(name_of);
        let answer = if turn > 6 {
            "done \"FAILED: it did not work\"".to_string()
        } else if request.contains("greeting") {
            match (&editor, turn) {
                _ if text.contains("Hello from OpenUse") && turn > 1 => "done \"Notepad shows the greeting\"".into(),
                (Some(name), 2..) => format!("type {name} \"Hello from OpenUse\""),
                _ => "open \"Notepad\"".into(),
            }
        } else if request.contains("wait") {
            "wait 10000".into()
        } else if request.contains("picture") {
            if picture { "done \"The picture arrived\"".into() } else { "look".into() }
        } else if request.contains("paint") {
            if text.contains("the user said no") { "done \"You said no\"".into() } else { "open \"Paint\"".into() }
        } else {
            "done \"I do not know that request\"".into()
        };
        say(json!({"type": "system", "subtype": "init", "apiKeySource": "none"}));
        std::thread::sleep(std::time::Duration::from_millis(300));
        for part in [answer.split_at(answer.len() / 2).0, answer.split_at(answer.len() / 2).1] {
            say(json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": part}}}));
        }
        say(json!({"type": "result", "is_error": false, "usage": {"output_tokens": 10}}));
    }
}

/// `document "Text editor" = "..."` -> `"Text editor"`
fn name_of(line: &str) -> Option<String> {
    let start = line.find('"')?;
    let mut end = start + 1;
    let bytes = line.as_bytes();
    while end < bytes.len() && bytes[end] != b'"' {
        end += if bytes[end] == b'\\' { 2 } else { 1 };
    }
    line.get(start..=end).map(str::to_string)
}
