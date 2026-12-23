use super::transcript::{self, Entry};
use super::{Agent, text};
use crate::wsl;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Same,
    Added,
    Removed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub kind: Kind,
    pub text: String,
    pub unended: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub at: usize,
    pub lines: Vec<Line>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Did {
    Changed(Vec<Part>),
    Made,
    Deleted(String),
    Wrote,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub at_ms: u64,
    pub path: PathBuf,
    pub did: Did,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    pub at_ms: u64,
    pub text: String,
}

#[derive(Default)]
pub struct Record {
    pub edits: Vec<Edit>,
    pub asked: Vec<Asked>,
    read_to: BTreeMap<PathBuf, u64>,
}

fn helpers(transcript: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![transcript.with_extension("").join("subagents")];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                folders.push(path);
            } else if path.extension().is_some_and(|end| end == "jsonl") {
                found.push(path);
            }
        }
    }
    found
}

impl Record {
    pub fn read_on(&mut self, agent: Agent, transcript: &Path) -> io::Result<()> {
        let files = std::iter::once(transcript.to_owned())
            .chain(helpers(transcript))
            .map(|file| Ok((fs::metadata(&file)?.len(), file)))
            .collect::<io::Result<Vec<_>>>()?;
        let shrank = |(size, file): &(u64, PathBuf)| Some(size) < self.read_to.get(file);
        if files.iter().any(shrank) {
            *self = Self::default();
        }
        for (size, file) in &files {
            if self.read_to.get(file).is_none_or(|read_to| read_to < size) {
                self.read_file(agent, transcript, file)?;
            }
        }
        self.edits.sort_by_key(|edit| edit.at_ms);
        Ok(())
    }

    fn read_file(&mut self, agent: Agent, transcript: &Path, path: &Path) -> io::Result<()> {
        let mut read_to = self.read_to.get(path).copied().unwrap_or(0);
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(read_to))?;
        let mut reader = BufReader::with_capacity(1 << 20, file);
        let distro = wsl::split(transcript).map(|(distro, _)| distro);
        let mut line = Vec::new();
        while reader.read_until(b'\n', &mut line)? > 0 && line.ends_with(b"\n") {
            read_to += line.len() as u64;
            if let Ok(text) = std::str::from_utf8(&line)
                && matters(agent, text)
                && let Ok(value) = serde_json::from_str(text)
            {
                self.take(agent, &value, path == transcript, distro.as_deref());
            }
            line.clear();
        }
        self.read_to.insert(path.to_owned(), read_to);
        Ok(())
    }

    fn take(&mut self, agent: Agent, line: &Value, own: bool, distro: Option<&str>) {
        let at_ms = ["timestamp", "created_at"]
            .iter()
            .find_map(|key| line[key].as_str())
            .and_then(text::iso_ms)
            .unwrap_or_default();
        let did = match agent {
            Agent::Claude => claude(line).into_iter().collect(),
            Agent::Codex => codex(line),
            Agent::Antigravity => antigravity(line),
        };
        self.edits.extend(did.into_iter().map(|(path, did)| Edit {
            at_ms,
            path: distro.map_or_else(|| PathBuf::from(&path), |distro| wsl::unc(distro, &path)),
            did,
        }));
        if own {
            self.asked.extend(
                transcript::entries(agent, line)
                    .into_iter()
                    .filter_map(|entry| match entry {
                        Entry::User(text) => Some(Asked { at_ms, text }),
                        _ => None,
                    }),
            );
        }
    }
}

fn matters(agent: Agent, line: &str) -> bool {
    match agent {
        Agent::Claude => {
            line.contains("\"structuredPatch\"")
                || line.contains("\"type\":\"user\"") && !line.contains("\"tool_result\"")
        }
        Agent::Codex => line.contains("\"FileChange\"") || line.contains("\"role\":\"user\""),
        Agent::Antigravity => line.contains("\"write_file\"") || line.contains("\"USER_INPUT\""),
    }
}

fn lines<'a>(written: impl Iterator<Item = &'a str>) -> Vec<Line> {
    let mut lines = Vec::<Line>::new();
    for line in written {
        let (kind, text) = match line.split_at_checked(1) {
            Some(("+", text)) => (Kind::Added, text),
            Some(("-", text)) => (Kind::Removed, text),
            Some((" ", text)) => (Kind::Same, text),
            Some(("\\", _)) => {
                if let Some(last) = lines.last_mut() {
                    last.unended = true;
                }
                continue;
            }
            _ => (Kind::Same, line),
        };
        lines.push(Line {
            kind,
            text: text.trim_end_matches('\r').to_owned(),
            unended: false,
        });
    }
    lines
}

fn claude(line: &Value) -> Option<(String, Did)> {
    let done = &line["toolUseResult"];
    let path = done["filePath"].as_str()?;
    let parts = done["structuredPatch"].as_array()?;
    let did = if done["type"] == "create" {
        Did::Made
    } else {
        Did::Changed(
            parts
                .iter()
                .map(|part| Part {
                    at: part["newStart"].as_u64().unwrap_or(1).max(1) as usize - 1,
                    lines: lines(
                        part["lines"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str),
                    ),
                })
                .collect(),
        )
    };
    Some((path.to_owned(), did))
}

pub fn parts(diff: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut written = diff.lines().peekable();
    while let Some(header) = written.next() {
        let Some(at) = header
            .strip_prefix("@@ -")
            .and_then(|rest| rest.split_once(" +"))
            .and_then(|(_, new)| new.split([',', ' ']).next()?.parse::<usize>().ok())
        else {
            continue;
        };
        let inside = std::iter::from_fn(|| written.next_if(|line| !line.starts_with("@@ ")));
        parts.push(Part {
            at: at.max(1) - 1,
            lines: lines(inside),
        });
    }
    parts
}

fn codex(line: &Value) -> Vec<(String, Did)> {
    let item = &line["payload"]["item"];
    if item["type"] != "FileChange" || item["status"] != "completed" {
        return Vec::new();
    }
    let changes = item["changes"].as_object().into_iter().flatten();
    changes
        .filter_map(|(path, change)| {
            let did = match change["type"].as_str()? {
                "add" => Did::Made,
                "delete" => Did::Deleted(change["content"].as_str()?.to_owned()),
                _ => Did::Changed(parts(change["unified_diff"].as_str()?)),
            };
            let path = change["move_path"].as_str().unwrap_or(path);
            Some((path.to_owned(), did))
        })
        .collect()
}

fn antigravity(line: &Value) -> Vec<(String, Did)> {
    let calls = line["tool_calls"].as_array().into_iter().flatten();
    calls
        .filter(|call| call["name"] == "write_file")
        .filter_map(|call| {
            let path = call["args"]["Path"].as_str()?;
            Some((path.trim_matches('"').replace(r"\\", r"\"), Did::Wrote))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    fn written(name: &str, lines: &[Value]) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
        fs::remove_dir_all(&folder).ok();
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("talk.jsonl");
        add(&path, lines);
        path
    }

    fn add(path: &Path, lines: &[Value]) {
        let mut file = File::options()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        for line in lines {
            writeln!(file, "{line}").unwrap();
        }
    }

    fn changed(from: &str, to: &str) -> Did {
        let line = |kind, text: &str| Line {
            kind,
            text: text.to_owned(),
            unended: false,
        };
        Did::Changed(vec![Part {
            at: 0,
            lines: vec![
                line(Kind::Same, "top"),
                line(Kind::Removed, from),
                line(Kind::Added, to),
            ],
        }])
    }

    fn edited(path: &str, second: u32, from: &str, to: &str) -> Value {
        json!({"type":"user","timestamp":format!("1970-01-01T00:00:{second:02}Z"),
            "message":{"content":[{"type":"tool_result","content":"ok"}]},
            "toolUseResult":{"filePath":path,"structuredPatch":[{"oldStart":1,"newStart":1,
                "lines":[" top", format!("-{from}"), format!("+{to}")]}]}})
    }

    #[test]
    fn edits_and_questions_are_read_as_the_conversation_and_its_helpers_grow() {
        let path = written(
            "edits",
            &[
                json!({"type":"user","timestamp":"1970-01-01T00:00:01Z","message":{"content":"Fix it"}}),
                edited("a.rs", 2, "one", "two"),
                json!({"type":"user","timestamp":"1970-01-01T00:00:03Z",
                    "message":{"content":[{"type":"tool_result","content":"no"}]},
                    "toolUseResult":"Refused"}),
            ],
        );
        let mut record = Record::default();
        record.read_on(Agent::Claude, &path).unwrap();
        assert_eq!(record.asked[0].text, "Fix it");
        assert_eq!(record.edits.len(), 1);
        assert_eq!(record.edits[0].did, changed("one", "two"));
        add(&path, &[edited("a.rs", 9, "two", "three")]);
        let helper = path.with_extension("").join("subagents").join("deep");
        fs::create_dir_all(&helper).unwrap();
        add(
            &helper.join("agent-1.jsonl"),
            &[
                json!({"type":"user","message":{"content":"Told by the agent"}}),
                json!({"type":"user","timestamp":"1970-01-01T00:00:05Z","message":{"content":[]},
                    "toolUseResult":{"type":"create","filePath":"b.rs","structuredPatch":[]}}),
            ],
        );
        record.read_on(Agent::Claude, &path).unwrap();
        let order = record
            .edits
            .iter()
            .map(|edit| (edit.at_ms, edit.path.to_str().unwrap()))
            .collect::<Vec<_>>();
        assert_eq!(order, [(2_000, "a.rs"), (5_000, "b.rs"), (9_000, "a.rs")]);
        assert_eq!(record.edits[1].did, Did::Made);
        assert_eq!(record.asked.len(), 1);
        fs::write(&path, "").unwrap();
        record.read_on(Agent::Claude, &path).unwrap();
        assert!(record.asked.is_empty());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn codex_and_antigravity_edits_read_the_same_way() {
        let path = written(
            "codex-edits",
            &[
                json!({"timestamp":"1970-01-01T00:00:01Z","type":"response_item","payload":
                    {"type":"message","role":"user","content":[{"text":"Fix it"}]}}),
                json!({"timestamp":"1970-01-01T00:00:02Z","type":"event_msg","payload":
                    {"type":"item_completed","item":{"type":"FileChange","status":"completed","changes":{
                        "a.rs":{"type":"update","move_path":null,"unified_diff":"@@ -1,2 +1,2 @@\n top\n-one\n+two\n"},
                        "b.rs":{"type":"delete","content":"gone\n"},
                        "c.rs":{"type":"add","content":"new\n"}}}}}),
                json!({"timestamp":"1970-01-01T00:00:03Z","type":"event_msg","payload":
                    {"type":"item_completed","item":{"type":"FileChange","status":"declined","changes":{
                        "d.rs":{"type":"add","content":"new\n"}}}}}),
            ],
        );
        let mut record = Record::default();
        record.read_on(Agent::Codex, &path).unwrap();
        let did = record
            .edits
            .iter()
            .map(|edit| edit.did.clone())
            .collect::<Vec<_>>();
        assert_eq!(
            did,
            [
                changed("one", "two"),
                Did::Deleted("gone\n".to_owned()),
                Did::Made
            ]
        );
        assert_eq!(record.asked[0].at_ms, 1_000);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();

        let path = written(
            "antigravity-edits",
            &[
                json!({"type":"PLANNER_RESPONSE","created_at":"1970-01-01T00:00:02Z","tool_calls":[
                {"name":"write_file","args":{"Path":r#""C:\\work\\a.rs""#,"Content":"\"x\""}}]}),
            ],
        );
        let mut record = Record::default();
        record.read_on(Agent::Antigravity, &path).unwrap();
        assert_eq!(
            record.edits,
            [Edit {
                at_ms: 2_000,
                path: PathBuf::from(r"C:\work\a.rs"),
                did: Did::Wrote
            }]
        );
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
