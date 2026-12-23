use super::index::{Usage, UsageEntry};
use super::{Agent, Origin, SessionRecord, Tally, text};
use crate::wsl;
use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const FOLDERS: [&str; 2] = ["antigravity-cli", "antigravity"];

pub fn transcript(gemini: &Path, folder: &str, id: &str) -> PathBuf {
    gemini
        .join(folder)
        .join("brain")
        .join(id)
        .join(".system_generated")
        .join("logs")
        .join("transcript.jsonl")
}

pub fn sessions(gemini: &Path) -> rusqlite::Result<Vec<SessionRecord>> {
    let mut found = HashMap::new();
    for folder in FOLDERS {
        let database = gemini.join(folder).join("conversation_summaries.db");
        if !database.is_file() {
            continue;
        }
        let connection = Connection::open_with_flags(
            wsl::readable(&database),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        let mut statement = connection.prepare(
            "SELECT conversation_id, title, preview, last_modified_time, workspace_uris, \
             app_data_dir FROM conversation_summaries WHERE parent_conversation_id = ''",
        )?;
        let rows = statement.query_map([], |row| {
            let id: String = row.get(0)?;
            let title: String = row.get(1)?;
            let preview: String = row.get(2)?;
            let modified: String = row.get(3)?;
            let uris: String = row.get(4)?;
            let home: String = row.get(5)?;
            let home = if home.is_empty() { folder } else { &home };
            let delegated = ["job delegated by", "delegated-job-"]
                .iter()
                .any(|mark| preview.contains(mark));
            Ok(SessionRecord {
                agent: Agent::Antigravity,
                title: text::title(&title)
                    .or_else(|| text::title(&preview))
                    .unwrap_or_else(|| "Untitled session".to_owned()),
                cwd: serde_json::from_str::<Vec<String>>(&uris)
                    .unwrap_or_default()
                    .first()
                    .and_then(|uri| text::path_from_uri(uri)),
                branch: None,
                model: None,
                updated_ms: text::iso_ms(&modified).unwrap_or_default(),
                origin: match home {
                    _ if delegated => Origin::Headless,
                    "antigravity-cli" => Origin::Terminal,
                    _ => Origin::App,
                },
                archived: false,
                transcript: transcript(gemini, home, &id),
                tally: Tally::default(),
                id,
            })
        })?;
        for row in rows {
            let row = row?;
            found.entry(row.id.clone()).or_insert(row);
        }
    }
    Ok(found.into_values().collect())
}

pub fn context(transcript: &Path) -> Option<(u64, u64)> {
    let conversation = transcript.ancestors().nth(3)?;
    let database = conversation
        .parent()?
        .parent()?
        .join("conversations")
        .join(conversation.file_name()?)
        .with_extension("db");
    let connection =
        Connection::open_with_flags(wsl::readable(&database), OpenFlags::SQLITE_OPEN_READ_ONLY)
            .ok()?;
    let data: Vec<u8> = connection
        .query_row(
            "SELECT data FROM gen_metadata ORDER BY idx DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .ok()?;
    read_context(&data)
}

fn read_context(data: &[u8]) -> Option<(u64, u64)> {
    let held =
        [1, 9, 10]
            .into_iter()
            .try_fold(data, |message, number| match field(message, number)? {
                Value::Message(inner) => Some(inner),
                Value::Number(_) => None,
            })?;
    let number = |wanted| match field(held, wanted)? {
        Value::Number(number) => Some(number),
        Value::Message(_) => None,
    };
    Some((number(1)?, number(4)?))
}

enum Value<'a> {
    Number(u64),
    Message(&'a [u8]),
}

fn varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut number = 0;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = bytes.split_first()?;
        *bytes = rest;
        number |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(number);
        }
    }
    None
}

fn field(mut message: &[u8], wanted: u64) -> Option<Value<'_>> {
    while !message.is_empty() {
        let key = varint(&mut message)?;
        let value = match key & 7 {
            0 => Some(Value::Number(varint(&mut message)?)),
            2 => {
                let length = usize::try_from(varint(&mut message)?).ok()?;
                let (inner, rest) = message.split_at_checked(length)?;
                message = rest;
                Some(Value::Message(inner))
            }
            1 => {
                message = message.get(8..)?;
                None
            }
            5 => {
                message = message.get(4..)?;
                None
            }
            _ => return None,
        };
        if key >> 3 == wanted {
            return value;
        }
    }
    None
}

#[derive(Deserialize)]
struct Line {
    step_index: u64,
    created_at: String,
    model: Option<String>,
    input_tokens: Option<u64>,
    #[serde(default)]
    cache_read_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
}

pub fn read_line(line: &str, conversation: &str) -> Option<UsageEntry> {
    if !line.contains(r#""type":"PLANNER_RESPONSE""#) {
        return None;
    }
    let line: Line = serde_json::from_str(line).ok()?;
    Some(UsageEntry {
        id: format!("{conversation}:{}", line.step_index),
        at_ms: text::iso_ms(&line.created_at)?,
        model: line.model?,
        usage: Usage {
            input: line.input_tokens?,
            output: line.output_tokens,
            cache_read: line.cache_read_tokens,
            cache_write: 0,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_context_and_its_window_are_read_from_the_last_step() {
        let held = [0x08, 0xac, 0x02, 0x20, 0x80, 0xa0, 0x1f];
        let step = [&[0x10, 0x01, 0x52, held.len() as u8][..], &held].concat();
        let generated = [&[0x4a, step.len() as u8 - 2][..], &step[2..]].concat();
        let data = [&[0x0a, generated.len() as u8][..], &generated].concat();
        assert_eq!(read_context(&data), Some((300, 512_000)));
        assert_eq!(read_context(&data[..5]), None);
        assert_eq!(read_context(&[]), None);
    }

    #[test]
    fn planner_steps_report_their_tokens() {
        let entry = read_line(
            r#"{"step_index":4,"type":"PLANNER_RESPONSE","created_at":"1970-01-02T00:00:00Z","model":"gemini-4-neon-high","input_tokens":10,"cache_read_tokens":90,"output_tokens":3}"#,
            "abc",
        )
        .unwrap();
        assert_eq!(entry.id, "abc:4");
        assert_eq!((entry.usage.input, entry.usage.cache_read), (10, 90));
    }
}
