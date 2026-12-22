use super::index::{Usage, UsageEntry};
use super::{Agent, Origin, SessionRecord, text};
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
        .join(r".system_generated\logs\transcript.jsonl")
}

pub fn sessions(gemini: &Path) -> rusqlite::Result<Vec<SessionRecord>> {
    let mut found = HashMap::new();
    for folder in FOLDERS {
        let database = gemini.join(folder).join("conversation_summaries.db");
        if !database.is_file() {
            continue;
        }
        let connection = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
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
