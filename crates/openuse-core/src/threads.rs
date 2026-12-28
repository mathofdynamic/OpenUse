//! Sessions: threads with their requests and results, sorted into folders.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{clip, new_id, now_ms};

const MAX_THREADS: usize = 300;
const MAX_TASKS: usize = 100;
const MEMORY_TASKS: usize = 8;
const MEMORY_CHARS: usize = 6_000;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TaskRecord {
    pub id: String,
    pub request: String,
    /// "running", "done", "question", "stopped" or "failed".
    pub status: String,
    pub reply: String,
    /// Why it failed, as a code the interface translates.
    pub error: String,
    pub error_detail: String,
    /// Facts Claude asked to remember.
    pub notes: Vec<String>,
    pub steps: Vec<StepRecord>,
    pub model: String,
    pub started_at: u64,
    pub duration_ms: u64,
    pub actions: u32,
    pub output_tokens: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StepRecord {
    pub id: String,
    pub verb: String,
    pub target: String,
    pub app: String,
    pub state: String,
    pub error: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Thread {
    pub id: String,
    pub title: String,
    pub folder_id: String,
    pub created_at: u64,
    pub updated_at: u64,
    pub tasks: Vec<TaskRecord>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Folder {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Library {
    pub version: u32,
    pub current: String,
    pub folders: Vec<Folder>,
    pub threads: Vec<Thread>,
}

pub struct ThreadStore {
    path: PathBuf,
    library: Library,
}

impl ThreadStore {
    /// `older` is the file of OpenUse 0.2, read once when there is none yet.
    pub fn open(path: &Path, older: Option<&Path>) -> ThreadStore {
        let library = match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|_| {
                // Keep what could not be read instead of writing over it.
                let _ = std::fs::rename(path, path.with_extension("damaged.json"));
                Library::default()
            }),
            Err(_) => older.and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| import(&t)).unwrap_or_default(),
        };
        let mut store = ThreadStore { path: path.to_path_buf(), library };
        store.library.version = 2;
        // Whatever was running when the app closed is not running now.
        for task in store.library.threads.iter_mut().flat_map(|t| &mut t.tasks) {
            if task.status == "running" {
                task.status = "stopped".into();
            }
        }
        store.repair();
        store
    }

    fn repair(&mut self) {
        let library = &mut self.library;
        for thread in &mut library.threads {
            if !library.folders.iter().any(|f| f.id == thread.folder_id) {
                thread.folder_id.clear();
            }
        }
        if library.threads.is_empty() {
            library.threads.push(new_thread(""));
        }
        if !library.threads.iter().any(|t| t.id == library.current) {
            library.current = library.threads[0].id.clone();
        }
    }

    pub fn library(&self) -> &Library {
        &self.library
    }

    pub fn save(&self) -> Result<(), String> {
        let text = serde_json::to_string(&self.library).map_err(|e| e.to_string())?;
        crate::write_file(&self.path, &text).map_err(|e| format!("could not save the sessions: {e}"))
    }

    pub fn thread(&self, id: &str) -> Option<&Thread> {
        self.library.threads.iter().find(|t| t.id == id)
    }

    fn thread_mut(&mut self, id: &str) -> Result<&mut Thread, String> {
        self.library.threads.iter_mut().find(|t| t.id == id).ok_or_else(|| "that session no longer exists".to_string())
    }

    /// An untouched new session is used again instead of adding another one.
    pub fn create(&mut self, folder: &str) -> String {
        if let Some(empty) = self.library.threads.iter().find(|t| t.tasks.is_empty() && t.title.is_empty() && t.folder_id == folder) {
            self.library.current = empty.id.clone();
            return empty.id.clone();
        }
        let thread = new_thread(folder);
        let id = thread.id.clone();
        self.library.threads.insert(0, thread);
        self.library.threads.truncate(MAX_THREADS);
        self.library.current = id.clone();
        self.repair();
        id
    }

    pub fn select(&mut self, id: &str) -> Result<(), String> {
        self.thread_mut(id)?;
        self.library.current = id.to_string();
        Ok(())
    }

    pub fn rename(&mut self, id: &str, title: &str) -> Result<(), String> {
        self.thread_mut(id)?.title = clip(title.trim(), 160);
        Ok(())
    }

    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        self.thread_mut(id)?;
        self.library.threads.retain(|t| t.id != id);
        self.repair();
        Ok(())
    }

    pub fn move_to(&mut self, id: &str, folder: &str) -> Result<(), String> {
        self.thread_mut(id)?.folder_id = folder.to_string();
        self.repair();
        Ok(())
    }

    pub fn create_folder(&mut self, name: &str) -> Result<String, String> {
        let name = clip(name.trim(), 80);
        if name.is_empty() {
            return Err("a folder needs a name".into());
        }
        if let Some(same) = self.library.folders.iter().find(|f| f.name.to_lowercase() == name.to_lowercase()) {
            return Ok(same.id.clone());
        }
        let folder = Folder { id: new_id("f"), name };
        let id = folder.id.clone();
        self.library.folders.push(folder);
        Ok(id)
    }

    pub fn rename_folder(&mut self, id: &str, name: &str) -> Result<(), String> {
        let name = clip(name.trim(), 80);
        let folder = self.library.folders.iter_mut().find(|f| f.id == id).ok_or("that folder no longer exists")?;
        if !name.is_empty() {
            folder.name = name;
        }
        Ok(())
    }

    /// The sessions inside stay, without a folder.
    pub fn delete_folder(&mut self, id: &str) {
        self.library.folders.retain(|f| f.id != id);
        self.repair();
    }

    pub fn begin(&mut self, thread: &str, request: &str, model: &str) -> Result<TaskRecord, String> {
        let task = TaskRecord {
            id: new_id("t"),
            request: clip(request.trim(), 10_000),
            status: "running".into(),
            model: model.into(),
            started_at: now_ms(),
            ..Default::default()
        };
        let thread = self.thread_mut(thread)?;
        if thread.title.is_empty() {
            thread.title = clip(&task.request.split_whitespace().collect::<Vec<_>>().join(" "), 64);
        }
        thread.updated_at = task.started_at;
        thread.tasks.push(task.clone());
        let extra = thread.tasks.len().saturating_sub(MAX_TASKS);
        thread.tasks.drain(..extra);
        Ok(task)
    }

    pub fn update(&mut self, thread: &str, task: &TaskRecord) -> Result<(), String> {
        let thread = self.thread_mut(thread)?;
        thread.updated_at = now_ms();
        if let Some(old) = thread.tasks.iter_mut().find(|t| t.id == task.id) {
            *old = task.clone();
        }
        Ok(())
    }

    /// What a Claude that was not there should know: earlier requests, what came
    /// of them, and the facts it chose to remember.
    pub fn memory(&self, thread: &str) -> String {
        let Some(thread) = self.thread(thread) else { return String::new() };
        let finished: Vec<&TaskRecord> = thread.tasks.iter().filter(|t| t.status != "running").collect();
        let recent = finished.len().saturating_sub(MEMORY_TASKS);
        let mut lines: Vec<String> = Vec::new();
        for (at, task) in finished.iter().enumerate() {
            if at >= recent {
                lines.push(format!("- asked: {}", clip(&one_line(&task.request), 300)));
                let result = if task.reply.is_empty() { String::new() } else { format!(": {}", clip(&one_line(&task.reply), 500)) };
                lines.push(format!("  result: {}{result}", task.status));
            }
            lines.extend(task.notes.iter().map(|note| format!("  remember: {}", clip(&one_line(note), 300))));
        }
        // The newest lines matter most.
        let mut size = 0;
        let keep = lines.iter().rev().take_while(|line| {
            size += line.chars().count() + 1;
            size <= MEMORY_CHARS
        });
        let mut kept: Vec<&str> = keep.map(String::as_str).collect();
        kept.reverse();
        kept.join("\n")
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn new_thread(folder: &str) -> Thread {
    let now = now_ms();
    Thread { id: new_id("th"), folder_id: folder.into(), created_at: now, updated_at: now, ..Default::default() }
}

/// The sessions of OpenUse 0.2.
fn import(text: &str) -> Option<Library> {
    let old: Value = serde_json::from_str(text).ok()?;
    let string = |v: &Value| v.as_str().unwrap_or("").to_string();
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let folders = list(&old["folders"]).iter().map(|f| Folder { id: string(&f["id"]), name: string(&f["name"]) }).collect();
    let threads = list(&old["threads"])
        .iter()
        .map(|t| Thread {
            id: string(&t["id"]),
            title: Some(string(&t["title"])).filter(|title| title != "New thread").unwrap_or_default(),
            folder_id: string(&t["folderId"]),
            created_at: iso_ms(&string(&t["createdAt"])),
            updated_at: iso_ms(&string(&t["updatedAt"])),
            tasks: list(&t["tasks"])
                .iter()
                .map(|task| TaskRecord {
                    id: string(&task["id"]),
                    request: string(&task["command"]),
                    status: match task["status"].as_str() {
                        Some("completed") => "done",
                        Some("error") => "failed",
                        _ => "stopped",
                    }
                    .into(),
                    model: string(&task["modelId"]),
                    started_at: iso_ms(&string(&task["startedAt"])),
                    duration_ms: task["durationMs"].as_u64().unwrap_or(0),
                    actions: task["actions"].as_u64().unwrap_or(0) as u32,
                    output_tokens: task["outputTokens"].as_u64().unwrap_or(0),
                    ..Default::default()
                })
                .collect(),
        })
        .filter(|t| !t.id.is_empty())
        .collect();
    Some(Library { version: 2, current: string(&old["currentThreadId"]), folders, threads })
}

/// "2026-09-05T13:20:06.123Z" to milliseconds since 1970; 0 when unreadable.
fn iso_ms(text: &str) -> u64 {
    let parts: Vec<i64> = text.split(|c: char| !c.is_ascii_digit()).filter_map(|p| p.parse().ok()).collect();
    let [year, month, day, hour, minute, second, rest @ ..] = parts.as_slice() else { return 0 };
    // Days since 1970 (Howard Hinnant's civil calendar formula).
    let y = if *month <= 2 { year - 1 } else { *year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    let ms = ((days * 24 + hour) * 60 + minute) * 60_000 + second * 1000 + rest.first().unwrap_or(&0);
    ms.max(0) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> ThreadStore {
        let path = std::env::temp_dir().join(format!("openuse-{}-{name}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        ThreadStore::open(&path, None)
    }

    #[test]
    fn remembers_results_and_notes_after_a_restart() {
        let mut s = store("memory");
        let id = s.library().current.clone();
        let mut task = s.begin(&id, "Find the\nreport", "haiku").unwrap();
        task.status = "done".into();
        task.reply = "It is in Documents".into();
        task.notes.push("The report is called Q4.docx".into());
        s.update(&id, &task).unwrap();
        s.save().unwrap();
        let again = ThreadStore::open(&s.path, None);
        assert_eq!(again.library(), s.library());
        let memory = again.memory(&id);
        assert!(
            memory.contains("asked: Find the report") && memory.contains("done: It is in Documents") && memory.contains("Q4.docx"),
            "{memory}"
        );
        assert_eq!(again.thread(&id).unwrap().title, "Find the report");
    }

    #[test]
    fn a_task_cut_off_by_closing_the_app_is_not_running() {
        let mut s = store("cut");
        let id = s.library().current.clone();
        s.begin(&id, "x", "haiku").unwrap();
        s.save().unwrap();
        assert_eq!(ThreadStore::open(&s.path, None).library().threads[0].tasks[0].status, "stopped");
    }

    #[test]
    fn folders_and_deleting() {
        let mut s = store("folders");
        let first = s.library().current.clone();
        s.rename(&first, "Kept").unwrap();
        let folder = s.create_folder(" Work ").unwrap();
        assert_eq!(s.create_folder("work").unwrap(), folder);
        let id = s.create(&folder);
        assert_eq!(s.create(&folder), id, "an empty session is used again");
        s.delete_folder(&folder);
        assert_eq!(s.thread(&id).unwrap().folder_id, "");
        s.delete(&id).unwrap();
        s.delete(&first).unwrap();
        assert_eq!(s.library().threads.len(), 1, "there is always one session");
        assert!(s.select("nope").is_err());
    }

    #[test]
    fn a_damaged_file_is_kept_aside() {
        let s = store("damaged");
        std::fs::write(&s.path, "{oops").unwrap();
        assert_eq!(ThreadStore::open(&s.path, None).library().threads.len(), 1);
        assert_eq!(std::fs::read_to_string(s.path.with_extension("damaged.json")).unwrap(), "{oops");
    }

    #[test]
    fn brings_over_the_sessions_of_0_2() {
        let old = r#"{"version":1,"currentThreadId":"b","folders":[{"id":"f","name":"Work"}],"threads":[{"id":"b","title":"Hi","folderId":"f",
          "createdAt":"1970-01-02T00:00:01.500Z","updatedAt":"2026-09-05T13:20:06.000Z","tasks":[{"id":"t","command":"Open Notepad","status":"completed","actions":3}]}]}"#;
        let library = import(old).unwrap();
        assert_eq!(library.threads[0].created_at, 86_401_500);
        assert_eq!(library.threads[0].updated_at, 1_788_614_406_000);
        assert_eq!((library.threads[0].tasks[0].status.as_str(), library.threads[0].tasks[0].actions), ("done", 3));
    }
}
