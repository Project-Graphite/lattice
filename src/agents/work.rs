use super::steps::Ending;
use super::text;
use serde_json::Value;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Waiting,
    Doing,
    Done,
    Dropped,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Todo {
    pub text: String,
    pub progress: Progress,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Background {
    pub id: String,
    pub log: Option<PathBuf>,
    pub is_running: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settled {
    pub id: Option<String>,
    pub ending: Ending,
    pub at_ms: Option<u64>,
}

impl Background {
    pub fn new(id: &str, log: Option<PathBuf>) -> Self {
        Self {
            id: id.to_owned(),
            log,
            is_running: true,
        }
    }
}

pub fn todos(steps: &Value) -> Vec<Todo> {
    let todos = text::each(steps).filter_map(|step| {
        Some(Todo {
            text: step["step"].as_str().or(step["title"].as_str())?.to_owned(),
            progress: match step["status"].as_str() {
                Some("completed" | "done") => Progress::Done,
                Some("inProgress" | "in_progress") => Progress::Doing,
                Some("skipped" | "failed") => Progress::Dropped,
                _ => Progress::Waiting,
            },
        })
    });
    todos.collect()
}

fn tagged<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let (_, after) = text.split_once(&format!("<{tag}>"))?;
    Some(after.split_once(&format!("</{tag}>"))?.0)
}

pub fn claude_end(line: &Value) -> Option<Settled> {
    let result = &line["toolUseResult"];
    let (id, ending) = match result["task_id"].as_str() {
        Some(id) => (id, Ending::Stopped),
        None => {
            let task = &result["task"];
            let ending = match task["status"].as_str()? {
                "completed" => Ending::Done,
                "failed" => Ending::Failed,
                "killed" => Ending::Stopped,
                _ => return None,
            };
            (task["task_id"].as_str()?, ending)
        }
    };
    Some(Settled {
        id: Some(id.to_owned()),
        ending,
        at_ms: text::at_ms(line),
    })
}

pub fn claude_note(line: &Value) -> Option<Settled> {
    let note = match (&line["attachment"], &line["origin"]["kind"]) {
        (said, _) if said["commandMode"] == "task-notification" => &said["prompt"],
        (_, kind) if kind == "task-notification" => &line["message"]["content"],
        _ => return None,
    };
    let note = note.as_str()?;
    Some(Settled {
        id: Some(tagged(note, "task-id")?.to_owned()),
        ending: match tagged(note, "status") {
            Some("completed") => Ending::Done,
            Some("failed") => Ending::Failed,
            Some(_) => Ending::Stopped,
            None if tagged(note, "summary")?.ends_with(" stream ended") => Ending::Done,
            None => return None,
        },
        at_ms: text::at_ms(line),
    })
}

pub fn antigravity_background(said: &str) -> Option<Background> {
    let mut lines = said
        .trim_start()
        .strip_prefix("Tool is running as a background task with task id: ")?
        .lines();
    let id = lines.next()?.trim();
    let log = lines.find_map(|line| line.trim().strip_prefix("Task logs are available at: "));
    Some(Background::new(id, log.and_then(text::path_from_uri)))
}

pub fn antigravity_note(line: &Value) -> Option<Settled> {
    let said = text::of(&line["content"]);
    let at_ms = text::at_ms(line);
    if said.contains("[Notice] All your subagents and background tasks have been stopped") {
        return Some(Settled {
            id: None,
            ending: Ending::Stopped,
            at_ms,
        });
    }
    let (id, how) = said.split_once("Task id \"")?.1.split_once("\" ")?;
    Some(Settled {
        id: Some(id.to_owned()),
        ending: if how.starts_with("finished") {
            Ending::Done
        } else {
            Ending::Stopped
        },
        at_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_lists_of_codex_and_antigravity_read_the_same() {
        let codex = json!([
            {"step":"Oil the hinge","status":"completed"},
            {"step":"Paint the gate","status":"inProgress"},
            {"step":"Water the trees","status":"pending"},
        ]);
        let antigravity = json!([
            {"title":"Oil the hinge","status":"done"},
            {"title":"Paint the gate","status":"in_progress"},
            {"title":"Water the trees","status":"pending"},
        ]);
        let list = todos(&codex);
        assert_eq!(list, todos(&antigravity));
        assert_eq!(
            list.iter().map(|todo| todo.progress).collect::<Vec<_>>(),
            [Progress::Done, Progress::Doing, Progress::Waiting]
        );
        let dropped = ["skipped", "failed"].map(|status| json!({"title":"Oil","status":status}));
        let dropped = todos(&dropped.to_vec().into());
        assert!(
            dropped
                .iter()
                .all(|todo| todo.progress == Progress::Dropped)
        );
        assert_eq!(dropped.len(), 2);
        assert!(todos(&Value::Null).is_empty());
    }

    #[test]
    fn a_note_tells_which_command_of_claude_ended_and_how() {
        let note = |status: &str, summary: &str| {
            let said = format!(
                "<task-notification>\n<task-id>b1</task-id>\n{status}<summary>{summary}</summary>\n</task-notification>"
            );
            let queued = json!({"type":"attachment","attachment":{"type":"queued_command",
                "commandMode":"task-notification","prompt":said}});
            let sent = json!({"type":"user","origin":{"kind":"task-notification"},
                "message":{"content":said}});
            let ended = [queued, sent].map(|line| claude_note(&line).map(|note| note.ending));
            assert_eq!(ended[0], ended[1]);
            ended[0]
        };
        assert_eq!(
            note("<status>completed</status>\n", "Done"),
            Some(Ending::Done)
        );
        assert_eq!(
            note("<status>failed</status>\n", "Exit 1"),
            Some(Ending::Failed)
        );
        assert_eq!(
            note("<status>killed</status>\n", "Stopped"),
            Some(Ending::Stopped)
        );
        assert_eq!(note("", "Monitor event: \"rain\""), None);
        assert_eq!(
            note("", "Monitor \"rain\" stream ended"),
            Some(Ending::Done)
        );
        let human = json!({"type":"user","message":{"content":"<task-id>b1</task-id>"}});
        assert_eq!(claude_note(&human), None);
        let end = |result: Value| claude_end(&json!({"toolUseResult":result}));
        let stopped = end(json!({"task_id":"b1","task_type":"local_bash","message":"Stopped"}));
        assert_eq!(stopped.unwrap().ending, Ending::Stopped);
        let looked = |status: &str| end(json!({"task":{"task_id":"b1","status":status}}));
        assert_eq!(looked("running"), None);
        assert_eq!(looked("completed").unwrap().id.as_deref(), Some("b1"));
    }

    #[test]
    fn a_background_task_of_antigravity_is_known_by_its_words() {
        let running = antigravity_background(
            "Tool is running as a background task with task id: c1/task-3\nTask Description: Water\nTask logs are available at: file:///logs/task-3.log\nLog output:\n",
        );
        assert_eq!(
            running,
            Some(Background::new(
                "c1/task-3",
                text::path_from_uri("file:///logs/task-3.log")
            ))
        );
        assert_eq!(antigravity_background("The hinge is oiled"), None);
        let note = |said: &str| antigravity_note(&json!({"type":"SYSTEM_MESSAGE","content":said}));
        let ended = note("Task id \"c1/task-3\" finished with result:\nwet").unwrap();
        assert_eq!(
            (ended.id.as_deref(), ended.ending),
            (Some("c1/task-3"), Ending::Done)
        );
        let ended = note("Task id \"c1/task-3\" was canceled with result:\n").unwrap();
        assert_eq!(ended.ending, Ending::Stopped);
        let all = note(
            "[Notice] All your subagents and background tasks have been stopped due to server restart",
        );
        assert_eq!(all.unwrap().id, None);
        assert_eq!(note("Remember the gate"), None);
    }
}
