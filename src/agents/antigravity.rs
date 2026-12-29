use super::edits::{self, Did, swapped};
use super::index::{Usage, UsageEntry};
use super::{Agent, Origin, SessionRecord, Tally, read_only, text};
use rusqlite::Connection;
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const FOLDERS: [&str; 2] = ["antigravity-cli", "antigravity"];
const SUMMARIES: &str = "conversation_summaries.db";
const FINISHED_STEP: &str = "SELECT step_payload FROM steps WHERE idx = ?1 AND status = 3";
const MADE: u64 = 1;
const ADDED: u64 = 1;
const REMOVED: u64 = 2;

pub fn transcript(gemini: &Path, folder: &str, id: &str) -> PathBuf {
    let cut = gemini
        .join(folder)
        .join("brain")
        .join(id)
        .join(".system_generated")
        .join("logs")
        .join("transcript.jsonl");
    edits::uncut(Agent::Antigravity, &cut).unwrap_or(cut)
}

pub fn sessions(gemini: &Path) -> rusqlite::Result<Vec<SessionRecord>> {
    let mut found = HashMap::new();
    for folder in FOLDERS {
        let database = gemini.join(folder).join(SUMMARIES);
        if !database.is_file() {
            continue;
        }
        let connection = read_only(&database)?;
        let marks_jobs = connection
            .prepare("SELECT non_top_level FROM conversation_summaries")
            .is_ok();
        let is_job = if marks_jobs { "non_top_level" } else { "0" };
        let mut statement = connection.prepare(&format!(
            "SELECT conversation_id, title, preview, last_modified_time, workspace_uris, \
             app_data_dir, {is_job} FROM conversation_summaries WHERE parent_conversation_id = ''",
        ))?;
        let rows = statement.query_map([], |row| {
            let id: String = row.get(0)?;
            let title: String = row.get(1)?;
            let preview: String = row.get(2)?;
            let modified: String = row.get(3)?;
            let uris: String = row.get(4)?;
            let home: String = row.get(5)?;
            let home = if home.is_empty() { folder } else { &home };
            Ok(SessionRecord {
                agent: Agent::Antigravity,
                title: text::titled(Agent::Antigravity, [&title, &preview]),
                cwd: serde_json::from_str::<Vec<String>>(&uris)
                    .unwrap_or_default()
                    .first()
                    .and_then(|uri| text::path_from_uri(uri)),
                branch: None,
                model: None,
                updated_ms: text::iso_ms(&modified).unwrap_or_default(),
                origin: match home {
                    _ if row.get(6)? => Origin::Headless,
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

pub fn helpers(transcript: &Path) -> rusqlite::Result<Vec<PathBuf>> {
    let mut above = transcript.ancestors().skip(3);
    let (Some(id), Some(home), Some(gemini)) = (
        above.next().and_then(Path::file_name),
        above.nth(1),
        above.next(),
    ) else {
        return Ok(Vec::new());
    };
    let database = home.join(SUMMARIES);
    if !database.is_file() {
        return Ok(Vec::new());
    }
    let own = home.file_name().unwrap_or_default().to_string_lossy();
    let helpers = read_only(&database)?
        .prepare(
            "WITH RECURSIVE helper (id, home) AS (
                 SELECT conversation_id, app_data_dir FROM conversation_summaries
                 WHERE parent_conversation_id = ?1
                 UNION
                 SELECT next.conversation_id, next.app_data_dir FROM conversation_summaries next
                 JOIN helper ON next.parent_conversation_id = helper.id
             ) SELECT id, home FROM helper",
        )?
        .query_map([id.to_string_lossy()], |row| {
            let (id, home): (String, String) = (row.get(0)?, row.get(1)?);
            let home = if home.is_empty() { &*own } else { &home };
            Ok(self::transcript(gemini, home, &id))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(helpers.into_iter().filter(|path| path.is_file()).collect())
}

pub fn database(transcript: &Path) -> Option<PathBuf> {
    let conversation = transcript.ancestors().nth(3)?;
    let conversations = conversation.parent()?.parent()?.join("conversations");
    let database = conversations.join(conversation.file_name()?);
    Some(database.with_extension("db"))
}

pub fn began_ms(transcript: &Path) -> Option<u64> {
    let made = fs::metadata(database(transcript)?).ok()?.created().ok()?;
    Some(made.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64)
}

fn conversation(transcript: &Path) -> Option<Connection> {
    read_only(&database(transcript)?).ok()
}

pub struct Steps(Connection);

impl Steps {
    pub fn of(transcript: &Path) -> Option<Self> {
        let conversation = conversation(transcript)?;
        conversation.prepare_cached(FINISHED_STEP).ok()?;
        Some(Self(conversation))
    }

    pub fn hold(&self, index: u64) -> rusqlite::Result<bool> {
        self.0
            .prepare_cached("SELECT 1 FROM steps WHERE idx = ?1")?
            .exists([index])
    }

    pub fn edit(&self, index: u64) -> rusqlite::Result<Option<(String, Did)>> {
        let payload: Vec<u8> = self
            .0
            .prepare_cached(FINISHED_STEP)?
            .query_row([index], |row| row.get(0))?;
        Ok(read_edit(&payload))
    }
}

fn read_edit(payload: &[u8]) -> Option<(String, Did)> {
    let edit = inside(payload, &[140, 2, 6, 2])?;
    let kind = number(edit, 1)?;
    let path = String::from_utf8_lossy(inside(edit, &[2])?).into_owned();
    let lines = messages(edit, 3)
        .filter_map(|part| inside(part, &[3]))
        .flat_map(|part| messages(part, 3))
        .map(|line| {
            let text = String::from_utf8_lossy(inside(line, &[1]).unwrap_or_default());
            (number(line, 2), text)
        })
        .collect::<Vec<_>>();
    let without = |gone| {
        let kept = lines.iter().filter(|(kind, _)| *kind != Some(gone));
        kept.map(|(_, text)| &**text).collect::<Vec<_>>().join("\n")
    };
    let now = without(REMOVED);
    let did = if kind == MADE {
        Did::Made(now)
    } else {
        Did::Changed(swapped(&without(ADDED), &now))
    };
    Some((path, did))
}

pub fn context(transcript: &Path) -> Option<(u64, u64)> {
    let data: Vec<u8> = conversation(transcript)?
        .query_row(
            "SELECT data FROM gen_metadata ORDER BY idx DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .ok()?;
    read_context(&data)
}

fn read_context(data: &[u8]) -> Option<(u64, u64)> {
    let held = inside(data, &[1, 9, 10])?;
    Some((number(held, 1)?, number(held, 4)?))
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

fn next_field<'a>(message: &mut &'a [u8]) -> Option<(u64, Option<Value<'a>>)> {
    let key = varint(message)?;
    let value = match key & 7 {
        0 => Some(Value::Number(varint(message)?)),
        2 => {
            let length = usize::try_from(varint(message)?).ok()?;
            let (inner, rest) = message.split_at_checked(length)?;
            *message = rest;
            Some(Value::Message(inner))
        }
        1 => {
            *message = message.get(8..)?;
            None
        }
        5 => {
            *message = message.get(4..)?;
            None
        }
        _ => return None,
    };
    Some((key >> 3, value))
}

fn fields(mut message: &[u8], wanted: u64) -> impl Iterator<Item = Value<'_>> {
    std::iter::from_fn(move || next_field(&mut message))
        .filter_map(move |(number, value)| value.filter(|_| number == wanted))
}

fn messages(message: &[u8], wanted: u64) -> impl Iterator<Item = &[u8]> {
    fields(message, wanted).filter_map(|value| match value {
        Value::Message(inner) => Some(inner),
        Value::Number(_) => None,
    })
}

fn inside<'a>(message: &'a [u8], path: &[u64]) -> Option<&'a [u8]> {
    path.iter()
        .try_fold(message, |message, &wanted| messages(message, wanted).next())
}

fn number(message: &[u8], wanted: u64) -> Option<u64> {
    fields(message, wanted).find_map(|value| match value {
        Value::Number(number) => Some(number),
        Value::Message(_) => None,
    })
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
    use crate::agents::edits::{Kind, Record};
    use serde_json::json;
    use std::fs;

    fn sized(mut size: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        while size >= 0x80 {
            bytes.push(size as u8 | 0x80);
            size >>= 7;
        }
        bytes.push(size as u8);
        bytes
    }

    fn message(number: usize, inner: &[u8]) -> Vec<u8> {
        [sized(number << 3 | 2), sized(inner.len()), inner.to_vec()].concat()
    }

    fn edit(path: &str, kind: u8, lines: &[(&str, u8)]) -> Vec<u8> {
        let lines = lines.iter().flat_map(|(text, kind)| {
            message(
                3,
                &[message(1, text.as_bytes()), vec![0x10, *kind]].concat(),
            )
        });
        let part = message(3, &lines.collect::<Vec<_>>());
        let edit = [
            vec![0x08, kind],
            message(2, path.as_bytes()),
            message(3, &part),
        ]
        .concat();
        message(140, &message(2, &message(6, &message(2, &edit))))
    }

    fn saves(gemini: &Path, id: &str, steps: &[(u64, u8, Vec<u8>)]) {
        let talks = gemini.join("antigravity-cli").join("conversations");
        fs::create_dir_all(&talks).unwrap();
        let connection = Connection::open(talks.join(format!("{id}.db"))).unwrap();
        connection
            .execute_batch("CREATE TABLE steps (idx INTEGER PRIMARY KEY, status, step_payload)")
            .unwrap();
        for step in steps {
            connection
                .execute("INSERT INTO steps VALUES (?1, ?2, ?3)", step.clone())
                .unwrap();
        }
        let logs = transcript(gemini, "antigravity-cli", id);
        fs::create_dir_all(logs.parent().unwrap()).unwrap();
        let lines = steps.iter().map(|(index, ..)| {
            json!({"type":"GENERIC","status":"DONE","step_index":index,
                "created_at":format!("1970-01-01T00:00:{index:02}Z"),"content":"Created file."})
            .to_string()
        });
        let asked = json!({"type":"USER_INPUT","step_index":0,
            "created_at":"1970-01-01T00:00:01Z","content":"Oil the hinge"});
        let lines = std::iter::once(asked.to_string()).chain(lines);
        let written = lines.map(|line| line + "\n").collect::<String>();
        fs::write(logs.with_file_name("transcript_full.jsonl"), written).unwrap();
    }

    fn paths(record: &Record) -> Vec<PathBuf> {
        record.edits.iter().map(|edit| edit.path.clone()).collect()
    }

    #[test]
    fn edits_are_read_from_the_saved_steps_of_a_session_and_its_helpers() {
        let gemini = std::env::temp_dir().join(format!("lattice-agy-edits-{}", std::process::id()));
        fs::remove_dir_all(&gemini).ok();
        let home = gemini.join("antigravity-cli");
        let save = |id: &str, steps: &[(u64, u8, Vec<u8>)]| saves(&gemini, id, steps);
        let oiled = [("one", 3), ("dry", 2), ("oiled", 1), ("", 3)];
        let steps = [
            (2, 3, edit(r"C:\work\hinge.rs", 2, &oiled)),
            (3, 3, message(140, b"")),
            (
                5,
                3,
                message(
                    140,
                    &message(2, &message(6, &message(2, &message(2, b"call_tool")))),
                ),
            ),
            (6, 3, edit(r"C:\work\gate.rs", 1, &[("new", 1)])),
            (7, 1, Vec::new()),
            (8, 3, edit(r"C:\work\late.rs", 1, &[("new", 1)])),
        ];
        save("talk", &steps);
        save(
            "helper",
            &[(4, 3, edit(r"C:\work\plum.rs", 1, &[("x", 1)]))],
        );
        save("deeper", &[(5, 3, edit(r"C:\work\fig.rs", 1, &[("x", 1)]))]);
        save("other", &[(5, 3, edit(r"C:\work\no.rs", 1, &[("x", 1)]))]);
        Connection::open(home.join(SUMMARIES))
            .unwrap()
            .execute_batch(
                "CREATE TABLE conversation_summaries
                     (conversation_id, parent_conversation_id, app_data_dir);
                 INSERT INTO conversation_summaries VALUES ('talk', '', ''),
                     ('helper', 'talk', ''), ('deeper', 'helper', 'antigravity-cli'),
                     ('unsaved', 'talk', ''), ('other', '', '');",
            )
            .unwrap();
        let mut record = Record::default();
        let talk = transcript(&gemini, "antigravity-cli", "talk");
        record.read_on(Agent::Antigravity, &talk).unwrap();
        let until_the_open_step = ["hinge", "plum", "fig", "gate"]
            .map(|name| PathBuf::from(format!(r"C:\work\{name}.rs")));
        assert_eq!(paths(&record), until_the_open_step);
        assert_eq!(record.asked.len(), 1);
        assert_eq!(record.edits[3].did, Did::Made("new".to_owned()));
        let Did::Changed(parts) = &record.edits[0].did else {
            unreachable!()
        };
        let lines = parts[0].lines.iter();
        let lines = lines.map(|line| (line.kind, line.text.as_str()));
        assert_eq!(
            lines.collect::<Vec<_>>(),
            [
                (Kind::Same, "one"),
                (Kind::Removed, "dry"),
                (Kind::Added, "oiled")
            ]
        );
        Connection::open(home.join("conversations").join("talk.db"))
            .unwrap()
            .execute("UPDATE steps SET status = 3", [])
            .unwrap();
        record.read_on(Agent::Antigravity, &talk).unwrap();
        assert_eq!(paths(&record)[4], PathBuf::from(r"C:\work\late.rs"));
        fs::remove_dir_all(gemini).unwrap();
    }

    #[test]
    fn a_job_another_agent_gave_is_told_apart_from_your_own_session() {
        let gemini = std::env::temp_dir().join(format!("lattice-agy-jobs-{}", std::process::id()));
        fs::remove_dir_all(&gemini).ok();
        let save = |folder: &str, mark: &str, rows: &str| {
            let home = gemini.join(folder);
            fs::create_dir_all(&home).unwrap();
            Connection::open(home.join(SUMMARIES))
                .unwrap()
                .execute_batch(&format!(
                    "CREATE TABLE conversation_summaries (conversation_id, title, preview,
                         last_modified_time, workspace_uris, app_data_dir,
                         parent_conversation_id{mark});
                     INSERT INTO conversation_summaries VALUES {rows};"
                ))
                .unwrap();
        };
        save(
            "antigravity-cli",
            ", non_top_level NUMERIC NOT NULL DEFAULT 0",
            "('typed', 'Oil the hinge', '', '', '', '', '', 0),
             ('job', 'Review the gate', '', '', '', '', '', 1),
             ('helper', 'Look at the plum', '', '', '', '', 'typed', 1)",
        );
        save("antigravity", "", "('app', 'Paint', '', '', '', '', '')");
        let mut found = sessions(&gemini)
            .unwrap()
            .into_iter()
            .map(|session| (session.id, session.origin))
            .collect::<Vec<_>>();
        found.sort_by(|(a, _), (b, _)| a.cmp(b));
        let wanted = [
            ("app", Origin::App),
            ("job", Origin::Headless),
            ("typed", Origin::Terminal),
        ];
        assert_eq!(found, wanted.map(|(id, origin)| (id.to_owned(), origin)));
        fs::remove_dir_all(gemini).unwrap();
    }

    #[test]
    fn a_copy_goes_on_reading_a_helper_whose_step_was_still_open() {
        let gemini =
            std::env::temp_dir().join(format!("lattice-agy-open-step-{}", std::process::id()));
        fs::remove_dir_all(&gemini).ok();
        let made = |path: &str| edit(path, 1, &[("new", 1)]);
        saves(&gemini, "copied", &[]);
        saves(&gemini, "original", &[]);
        saves(
            &gemini,
            "helping",
            &[
                (2, 3, made(r"C:\work\plum.rs")),
                (3, 1, Vec::new()),
                (4, 3, made(r"C:\work\fig.rs")),
                (8, 3, made(r"C:\work\late.rs")),
            ],
        );
        let home = gemini.join("antigravity-cli");
        Connection::open(home.join(SUMMARIES))
            .unwrap()
            .execute_batch(
                "CREATE TABLE conversation_summaries
                     (conversation_id, parent_conversation_id, app_data_dir);
                 INSERT INTO conversation_summaries VALUES ('helping', 'original', '');",
            )
            .unwrap();
        let of = |id: &str| transcript(&gemini, "antigravity-cli", id);
        let mut record = Record::default();
        let mut reads = |wanted: &[&str]| {
            record
                .read_all(
                    Agent::Antigravity,
                    &of("copied"),
                    &[(of("original"), 5_000)],
                )
                .unwrap();
            let wanted = wanted.iter();
            let wanted = wanted.map(|name| PathBuf::from(format!(r"C:\work\{name}.rs")));
            assert_eq!(paths(&record), wanted.collect::<Vec<_>>());
        };
        reads(&["plum"]);
        reads(&["plum"]);
        Connection::open(home.join("conversations").join("helping.db"))
            .unwrap()
            .execute(
                "UPDATE steps SET status = 3, step_payload = ?1 WHERE idx = 3",
                [made(r"C:\work\hinge.rs")],
            )
            .unwrap();
        reads(&["plum", "hinge", "fig"]);
        reads(&["plum", "hinge", "fig"]);
        fs::remove_dir_all(gemini).unwrap();
    }

    #[test]
    fn a_step_that_is_not_among_the_saved_ones_is_read_from_the_log() {
        let gemini = std::env::temp_dir().join(format!("lattice-agy-copy-{}", std::process::id()));
        fs::remove_dir_all(&gemini).ok();
        let home = gemini.join("antigravity-cli");
        fs::create_dir_all(home.join("conversations")).unwrap();
        let connection = Connection::open(home.join("conversations").join("copy.db")).unwrap();
        connection
            .execute_batch("CREATE TABLE steps (idx INTEGER PRIMARY KEY, status, step_payload)")
            .unwrap();
        let own = edit(r"C:\work\gate.rs", 1, &[("new", 1)]);
        connection
            .execute("INSERT INTO steps VALUES (5, 3, ?1)", [own])
            .unwrap();
        drop(connection);
        let copy = transcript(&gemini, "antigravity-cli", "copy");
        fs::create_dir_all(copy.parent().unwrap()).unwrap();
        let done = |step: u32| {
            json!({"type":"GENERIC","status":"DONE","step_index":step,
                "created_at":format!("1970-01-01T00:00:{step:02}Z"),"content":"Done."})
        };
        let asks = |step: u32, name: &str| {
            json!({"type":"PLANNER_RESPONSE","step_index":step,"tool_calls":[
                {"name":name,"args":{"Path":r"C:\work\hinge.rs","Target":"dry","Replacement":"oiled"}}]})
        };
        let lines = [
            asks(0, "edit_file"),
            done(1),
            asks(2, "write_file"),
            done(3),
            asks(4, "write_file"),
            done(5),
        ];
        fs::write(&copy, lines.map(|line| format!("{line}\n")).concat()).unwrap();
        let mut record = Record::default();
        record.read_on(Agent::Antigravity, &copy).unwrap();
        let did = record.edits.into_iter().map(|edit| (edit.at_ms, edit.did));
        assert_eq!(
            did.collect::<Vec<_>>(),
            [
                (
                    1_000,
                    Did::Replaced {
                        at: None,
                        pieces: vec![("dry".to_owned(), "oiled".to_owned())]
                    }
                ),
                (3_000, Did::Wrote),
                (5_000, Did::Made("new".to_owned())),
            ]
        );
        fs::remove_dir_all(gemini).unwrap();
    }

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
