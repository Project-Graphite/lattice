use super::saved::Saved;
use super::transcript::{self, Entry};
use super::{Agent, text};
use crate::{files, wsl};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader};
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
    Replaced {
        at: Option<usize>,
        pieces: Vec<(String, String)>,
    },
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

#[derive(Clone, Debug, PartialEq)]
pub struct Whole {
    pub at_ms: u64,
    pub path: PathBuf,
    pub text: String,
}

#[derive(Default)]
pub struct Record {
    pub edits: Vec<Edit>,
    pub asked: Vec<Asked>,
    pub whole: Vec<Whole>,
    pub moved: Vec<(u64, PathBuf)>,
    read_to: BTreeMap<PathBuf, u64>,
    begun: BTreeMap<u64, (String, Vec<(String, String)>)>,
}

struct Made {
    path: String,
    did: Did,
    whole: Option<String>,
    is_moved: bool,
}

impl Made {
    fn new(path: String, did: Did) -> Self {
        Self {
            path,
            did,
            whole: None,
            is_moved: false,
        }
    }
}

pub fn uncut(agent: Agent, transcript: &Path) -> Option<PathBuf> {
    let uncut = transcript.with_file_name("transcript_full.jsonl");
    (agent == Agent::Antigravity && uncut.is_file()).then_some(uncut)
}

fn helpers(transcript: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![transcript.with_extension("").join("subagents")];
    while let Some(folder) = folders.pop() {
        for entry in files::entries(&folder) {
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
        let uncut = uncut(agent, transcript);
        let transcript = uncut.as_deref().unwrap_or(transcript);
        let files = std::iter::once(transcript.to_owned())
            .chain(helpers(transcript))
            .map(|file| Ok((Saved::open(agent, &file)?.size()?, file)))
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

    pub fn read_helpers(
        &mut self,
        agent: Agent,
        transcript: &Path,
        until_ms: u64,
    ) -> io::Result<()> {
        let mut earlier = Self::default();
        for file in helpers(transcript) {
            if !self.read_to.contains_key(&file) {
                earlier.read_file(agent, transcript, &file)?;
            }
        }
        let edits = earlier.edits.into_iter();
        self.edits
            .extend(edits.filter(|edit| edit.at_ms < until_ms));
        let whole = earlier.whole.into_iter();
        self.whole
            .extend(whole.filter(|whole| whole.at_ms < until_ms));
        self.read_to.append(&mut earlier.read_to);
        self.edits.sort_by_key(|edit| edit.at_ms);
        Ok(())
    }

    fn read_file(&mut self, agent: Agent, transcript: &Path, path: &Path) -> io::Result<()> {
        let mut read_to = self.read_to.get(path).copied().unwrap_or(0);
        let mut saved = Saved::open(agent, path)?;
        saved.go_to(read_to);
        let mut reader = BufReader::with_capacity(1 << 20, saved);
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
        let at_ms = text::at_ms(line).unwrap_or_default();
        let did = match agent {
            Agent::Claude => claude(line).into_iter().collect(),
            Agent::Codex => codex(line),
            Agent::Antigravity => self.antigravity(line),
        };
        for made in did {
            let path = distro.map_or_else(
                || PathBuf::from(&made.path),
                |distro| wsl::unc(distro, &made.path),
            );
            self.whole.extend(made.whole.map(|text| Whole {
                at_ms,
                path: path.clone(),
                text,
            }));
            if made.is_moved {
                self.moved.push((at_ms, path.clone()));
            }
            self.edits.push(Edit {
                at_ms,
                path,
                did: made.did,
            });
        }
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

    fn antigravity(&mut self, line: &Value) -> Vec<Made> {
        let step = line["step_index"].as_u64().unwrap_or_default();
        if line["type"] == "GENERIC" {
            let begun = self.begun.remove(&step);
            let done = begun.filter(|_| line["status"] == "DONE");
            let once = text::of(&line["content"]).split_once("Made 1 replacement in ");
            let at = once
                .and_then(|(_, said)| said.split_once("starting at line "))
                .and_then(|(_, at)| at.split(' ').next()?.parse().ok());
            return done
                .map(|(path, pieces)| Made::new(path, Did::Replaced { at, pieces }))
                .into_iter()
                .collect();
        }
        let mut made = Vec::new();
        for (call, step) in text::each(&line["tool_calls"]).zip(step + 1..) {
            let given = &call["args"];
            let Some(path) = given["Path"].as_str() else {
                continue;
            };
            let path = serde_json::from_str(path).unwrap_or_else(|_| path.to_owned());
            if call["name"] == "write_file" {
                made.push(Made::new(path, Did::Wrote));
            } else if call["name"] == "edit_file" {
                let several = text::each(&given["Edits"]);
                let pieces = std::iter::once(given).chain(several).filter_map(|piece| {
                    let side = |name: &str| piece[name].as_str().map(str::to_owned);
                    side("Target").zip(side("Replacement"))
                });
                self.begun.insert(step, (path, pieces.collect()));
            }
        }
        made
    }
}

fn matters(agent: Agent, line: &str) -> bool {
    match agent {
        Agent::Claude => {
            line.contains("\"structuredPatch\"")
                || line.contains("\"type\":\"user\"") && !line.contains("\"tool_result\"")
        }
        Agent::Codex => line.contains("\"FileChange\"") || line.contains("\"role\":\"user\""),
        Agent::Antigravity => [
            "\"write_file\"",
            "\"edit_file\"",
            "\"GENERIC\"",
            "\"USER_INPUT\"",
        ]
        .iter()
        .any(|mark| line.contains(mark)),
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

fn claude(line: &Value) -> Option<Made> {
    let done = &line["toolUseResult"];
    let path = done["filePath"].as_str()?.to_owned();
    let parts = done["structuredPatch"].as_array()?;
    Some(if done["type"] == "create" {
        Made {
            whole: done["content"].as_str().map(str::to_owned),
            ..Made::new(path, Did::Made)
        }
    } else {
        Made::new(path, Did::Changed(parts.iter().map(part).collect()))
    })
}

pub fn part(part: &Value) -> Part {
    Part {
        at: part["newStart"].as_u64().unwrap_or(1).max(1) as usize - 1,
        lines: lines(text::each(&part["lines"]).filter_map(Value::as_str)),
    }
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

fn codex(line: &Value) -> Vec<Made> {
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
            let moved = change["move_path"].as_str();
            let whole = change["content"].as_str().filter(|_| did == Did::Made);
            Some(Made {
                whole: whole.map(str::to_owned),
                is_moved: moved.is_some(),
                ..Made::new(moved.unwrap_or(path).to_owned(), did)
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs::{self, File};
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
    fn a_copy_knows_what_the_helpers_of_its_original_did_before_it_was_made() {
        let copy = written("copied-edits", &[edited("a.rs", 2, "one", "two")]);
        let original = copy.with_file_name("original.jsonl");
        let helpers = original.with_extension("").join("subagents");
        fs::create_dir_all(&helpers).unwrap();
        let made = |second: u32, name: &str| {
            json!({"type":"user","timestamp":format!("1970-01-01T00:00:{second:02}Z"),
                "message":{"content":[]},
                "toolUseResult":{"type":"create","filePath":name,"content":"x","structuredPatch":[]}})
        };
        add(
            &helpers.join("agent-1.jsonl"),
            &[made(1, "b.rs"), made(8, "late.rs")],
        );
        let mut record = Record::default();
        for _ in 0..2 {
            record.read_on(Agent::Claude, &copy).unwrap();
            record
                .read_helpers(Agent::Claude, &original, 5_000)
                .unwrap();
            let paths = record.edits.iter().map(|edit| edit.path.to_str().unwrap());
            assert_eq!(paths.collect::<Vec<_>>(), ["b.rs", "a.rs"]);
            assert_eq!(record.whole.len(), 1);
        }
        fs::remove_dir_all(copy.parent().unwrap()).unwrap();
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

    #[test]
    fn antigravity_edits_are_read_from_its_uncut_log_once_they_are_done() {
        let path = written("antigravity-uncut", &[]);
        let edit = |step: u32, target: &str| {
            json!({"type":"PLANNER_RESPONSE","step_index":step,"created_at":"1970-01-01T00:00:02Z",
                "tool_calls":[
                    {"name":"edit_file","args":{"Path":r"C:\work\a.rs","Target":target,"Replacement":"new"}},
                    {"name":"edit_file","args":{"Path":r"C:\work\b.rs",
                        "Edits":[{"Target":"one","Replacement":"two"}]}}]})
        };
        let done = |step: u32, status: &str, said: &str| {
            json!({"type":"GENERIC","step_index":step,"status":status,
                "created_at":"1970-01-01T00:00:03Z","content":said})
        };
        let once = r"Made 1 replacement in C:\work\a.rs starting at line 12 (+1/-1 lines).";
        add(
            &path.with_file_name("transcript_full.jsonl"),
            &[
                edit(4, "old"),
                done(5, "DONE", once),
                done(
                    6,
                    "DONE",
                    r"Applied 1 edit (1 replacement) in C:\work\b.rs (+1/-1 lines).",
                ),
                edit(9, "refused"),
                done(10, "ERROR", "No edits were applied"),
            ],
        );
        let mut record = Record::default();
        record.read_on(Agent::Antigravity, &path).unwrap();
        let replaced = |path: &str, at, old: &str, new: &str| Edit {
            at_ms: 3_000,
            path: PathBuf::from(path),
            did: Did::Replaced {
                at,
                pieces: vec![(old.to_owned(), new.to_owned())],
            },
        };
        assert_eq!(
            record.edits,
            [
                replaced(r"C:\work\a.rs", Some(12), "old", "new"),
                replaced(r"C:\work\b.rs", None, "one", "two"),
            ]
        );
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
