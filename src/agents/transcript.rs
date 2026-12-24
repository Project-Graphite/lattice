use super::{Agent, text};
use serde_json::Value;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

const TAIL_BYTES: u64 = 6 * 1024 * 1024;
const DETAIL_CHARS: usize = 4_000;

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    User(String),
    Reply(String),
    Note(String),
    Tool { name: String, detail: String },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transcript {
    pub entries: Vec<Entry>,
    pub places: Vec<u64>,
    pub truncated: bool,
    pub from_the_start: bool,
    pub read_to: u64,
    pub ended: bool,
}

#[derive(Debug, PartialEq)]
pub struct Said {
    pub by_you: bool,
    pub at_ms: Option<u64>,
    pub text: String,
}

pub fn read(agent: Agent, path: &Path, from: u64) -> io::Result<Transcript> {
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    if from == 0 || size < from {
        Ok(Transcript {
            from_the_start: true,
            ..part(agent, file, size.saturating_sub(TAIL_BYTES), size)?
        })
    } else {
        Ok(Transcript {
            truncated: false,
            ..part(agent, file, from, size)?
        })
    }
}

pub fn around(agent: Agent, path: &Path, place: u64) -> io::Result<Transcript> {
    let from = place.saturating_sub(TAIL_BYTES / 2);
    part(agent, File::open(path)?, from, from + TAIL_BYTES)
}

fn part(agent: Agent, mut file: File, from: u64, until: u64) -> io::Result<Transcript> {
    let mut read_to = from.saturating_sub(1);
    file.seek(SeekFrom::Start(read_to))?;
    let mut reader = BufReader::new(file);
    if from > 0 {
        read_to += reader.read_until(b'\n', &mut Vec::new())? as u64;
    }
    let mut bytes = Vec::new();
    reader
        .by_ref()
        .take(until.saturating_sub(read_to))
        .read_to_end(&mut bytes)?;
    if !bytes.ends_with(b"\n") {
        reader.read_until(b'\n', &mut bytes)?;
    }
    let ended = reader.fill_buf()?.is_empty();
    let (mut entries, mut places) = (Vec::new(), Vec::new());
    for text in bytes.split_inclusive(|&byte| byte == b'\n') {
        match serde_json::from_str(&String::from_utf8_lossy(text)) {
            Ok(line) => {
                entries.extend(self::entries(agent, &line));
                places.resize(entries.len(), read_to);
            }
            Err(_) if !text.ends_with(b"\n") => break,
            Err(_) => {}
        }
        read_to += text.len() as u64;
    }
    Ok(Transcript {
        entries,
        places,
        truncated: from > 0,
        from_the_start: false,
        read_to,
        ended,
    })
}

pub fn said(agent: Agent, line: &str) -> Option<Said> {
    let spoken = match agent {
        Agent::Claude => {
            line.contains(r#""type":"text""#)
                || line.contains(r#""type":"user""#) && !line.contains(r#""type":"tool_result""#)
        }
        Agent::Codex => line.contains(r#""type":"message""#),
        Agent::Antigravity => {
            line.contains(r#""type":"USER_INPUT""#) || line.contains(r#""type":"PLANNER_RESPONSE""#)
        }
    };
    let line = spoken.then(|| serde_json::from_str(line).ok())??;
    let entries = entries(agent, &line);
    let by_you = matches!(entries.first()?, Entry::User(_));
    let text = entries
        .into_iter()
        .filter_map(|entry| match entry {
            Entry::User(text) | Entry::Reply(text) | Entry::Note(text) => Some(text),
            Entry::Tool { .. } => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    (!text.is_empty()).then(|| Said {
        by_you,
        at_ms: line["timestamp"]
            .as_str()
            .or(line["created_at"].as_str())
            .and_then(text::iso_ms),
        text,
    })
}

pub fn entries(agent: Agent, line: &Value) -> Vec<Entry> {
    let mut entries = Vec::new();
    match agent {
        Agent::Claude => claude(line, &mut entries),
        Agent::Codex => codex(line, &mut entries),
        Agent::Antigravity => antigravity(line, &mut entries),
    }
    entries
}

fn user(text: &str, entries: &mut Vec<Entry>) {
    if let Some(text) = text::spoken(text) {
        entries.push(Entry::User(text.to_owned()));
    }
}

fn reply(text: &str, on_the_way: bool, entries: &mut Vec<Entry>) {
    let text = text.trim().to_owned();
    if !text.is_empty() {
        entries.push(if on_the_way {
            Entry::Note(text)
        } else {
            Entry::Reply(text)
        });
    }
}

fn tool(name: &str, input: &Value, entries: &mut Vec<Entry>) {
    let parsed = input
        .as_str()
        .and_then(|text| serde_json::from_str::<Value>(text).ok());
    let input = parsed.as_ref().unwrap_or(input);
    let detail = [
        "command",
        "cmd",
        "file_path",
        "Path",
        "CommandLine",
        "pattern",
        "query",
        "url",
        "description",
        "prompt",
    ]
    .iter()
    .find_map(|key| input[key].as_str())
    .or(input.as_str())
    .map_or_else(
        || match input {
            Value::Object(fields) if fields.is_empty() => String::new(),
            Value::Null => String::new(),
            other => other.to_string(),
        },
        str::to_owned,
    );
    entries.push(Entry::Tool {
        name: name.to_owned(),
        detail: detail
            .trim_matches('"')
            .chars()
            .take(DETAIL_CHARS)
            .collect(),
    });
}

fn claude(line: &Value, entries: &mut Vec<Entry>) {
    let kind = line["type"].as_str().unwrap_or_default();
    if line["isSidechain"] == true || line["isMeta"] == true {
        return;
    }
    let content = &line["message"]["content"];
    match (kind, content) {
        ("user", Value::String(text)) => user(text, entries),
        ("user", Value::Array(blocks)) => {
            for block in blocks.iter().filter(|block| block["type"] == "text") {
                user(block["text"].as_str().unwrap_or_default(), entries);
            }
        }
        ("assistant", Value::Array(blocks)) => {
            let on_the_way = line["message"]["stop_reason"] == "tool_use";
            for block in blocks {
                match block["type"].as_str() {
                    Some("text") => reply(
                        block["text"].as_str().unwrap_or_default(),
                        on_the_way,
                        entries,
                    ),
                    Some("tool_use") => tool(
                        block["name"].as_str().unwrap_or("Tool"),
                        &block["input"],
                        entries,
                    ),
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

fn codex(line: &Value, entries: &mut Vec<Entry>) {
    if line["type"] != "response_item" {
        return;
    }
    let item = &line["payload"];
    match item["type"].as_str() {
        Some("message") => {
            for part in item["content"].as_array().into_iter().flatten() {
                let text = part["text"].as_str().unwrap_or_default();
                match item["role"].as_str() {
                    Some("user") => user(text, entries),
                    Some("assistant") => reply(text, item["phase"] == "commentary", entries),
                    _ => {}
                }
            }
        }
        Some("function_call") => tool(
            item["name"].as_str().unwrap_or("Tool"),
            &item["arguments"],
            entries,
        ),
        Some("custom_tool_call") => tool(
            item["name"].as_str().unwrap_or("Tool"),
            &item["input"],
            entries,
        ),
        _ => {}
    }
}

fn antigravity(line: &Value, entries: &mut Vec<Entry>) {
    match line["type"].as_str() {
        Some("USER_INPUT") => user(line["content"].as_str().unwrap_or_default(), entries),
        Some("PLANNER_RESPONSE") => {
            reply(line["content"].as_str().unwrap_or_default(), false, entries);
            for call in line["tool_calls"].as_array().into_iter().flatten() {
                tool(
                    call["name"].as_str().unwrap_or("Tool"),
                    &call["args"],
                    entries,
                );
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    #[test]
    fn a_growing_conversation_is_read_from_where_it_stopped() {
        let path = std::env::temp_dir().join(format!("lattice-talk-{}", std::process::id()));
        let said = |text: &str| format!("{}\n", json!({"type":"USER_INPUT","content":text}));
        let read = |written: String, from: u64| {
            fs::write(&path, written).unwrap();
            let read = read(Agent::Antigravity, &path, from).unwrap();
            let entries = read
                .entries
                .into_iter()
                .map(|entry| match entry {
                    Entry::User(text) => text,
                    _ => unreachable!(),
                })
                .collect::<Vec<_>>();
            (entries.join(" "), read.from_the_start, read.read_to)
        };
        let (one, two) = (said("One"), said("Two"));
        let (text, again, to) = read(format!("{one}{}", &two[..12]), 0);
        assert_eq!((text.as_str(), again, to), ("One", true, one.len() as u64));
        let (text, again, to) = read(format!("{one}not json\n{}", two.trim()), to);
        assert_eq!((text.as_str(), again), ("Two", false));
        let (text, again, _) = read(said("Other"), to);
        assert_eq!((text.as_str(), again), ("Other", true));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn what_is_said_on_the_way_is_kept_apart_from_the_answer() {
        let said = |text: &str, stopped: &str| json!({"type":"assistant","message":{"stop_reason":stopped,"content":[{"type":"text","text":text}]}});
        let spoken = |text: &str, phase: &str| json!({"type":"response_item","payload":{"type":"message","role":"assistant","phase":phase,"content":[{"text":text}]}});
        for (agent, lines) in [
            (
                Agent::Claude,
                [said("Looking", "tool_use"), said("Done", "end_turn")],
            ),
            (
                Agent::Codex,
                [
                    spoken("Looking", "commentary"),
                    spoken("Done", "final_answer"),
                ],
            ),
        ] {
            let read = lines
                .iter()
                .flat_map(|line| entries(agent, line))
                .collect::<Vec<_>>();
            assert_eq!(
                read,
                [
                    Entry::Note("Looking".to_owned()),
                    Entry::Reply("Done".to_owned())
                ]
            );
            let found = said_in(agent, &lines[0]);
            assert_eq!(found.as_deref(), Some("Looking"));
        }
    }

    fn said_in(agent: Agent, line: &Value) -> Option<String> {
        super::said(agent, &line.to_string()).map(|said| said.text)
    }

    #[test]
    fn the_three_agents_read_the_same_way() {
        let expected = vec![
            Entry::User("Fix it".to_owned()),
            Entry::Reply("Done".to_owned()),
            Entry::Tool {
                name: "Bash".to_owned(),
                detail: "ls".to_owned(),
            },
        ];
        let mut entries = Vec::new();
        for line in [
            json!({"type":"user","isMeta":true,"message":{"content":"hidden"}}),
            json!({"type":"user","message":{"content":"Fix it"}}),
            json!({"type":"assistant","message":{"content":[{"type":"text","text":"Done"},{"type":"tool_use","name":"Bash","input":{"command":"ls"}}]}}),
        ] {
            claude(&line, &mut entries);
        }
        assert_eq!(entries, expected);

        let mut entries = Vec::new();
        for payload in [
            json!({"type":"message","role":"developer","content":[{"text":"rules"}]}),
            json!({"type":"message","role":"user","content":[{"text":"<environment_context>x</environment_context>"}]}),
            json!({"type":"message","role":"user","content":[{"text":"Fix it"}]}),
            json!({"type":"message","role":"assistant","content":[{"text":"Done"}]}),
            json!({"type":"function_call","name":"Bash","arguments":"{\"cmd\":\"ls\"}"}),
        ] {
            codex(
                &json!({"type":"response_item","payload":payload}),
                &mut entries,
            );
        }
        assert_eq!(entries, expected);

        let mut entries = Vec::new();
        for line in [
            json!({"type":"USER_INPUT","content":"<USER_REQUEST>\nFix it\n</USER_REQUEST>"}),
            json!({"type":"PLANNER_RESPONSE","content":"Done","tool_calls":[{"name":"Bash","args":{"CommandLine":"\"ls\""}}]}),
        ] {
            antigravity(&line, &mut entries);
        }
        assert_eq!(entries, expected);
    }
}
