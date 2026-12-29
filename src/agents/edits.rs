use super::conversation::without_images;
use super::review::Glance;
use super::saved::Saved;
use super::transcript::{self, Entry};
use super::{Agent, antigravity, helpers, steps, text};
use crate::{files, wsl};
use serde_json::Value;
use similar::TextDiff;
use std::collections::{BTreeMap, BTreeSet};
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
    Made(String),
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
    pub place: u64,
    pub text: String,
}

#[derive(Default)]
pub struct Record {
    pub edits: Vec<Edit>,
    pub asked: Vec<Asked>,
    pub moved: Vec<(u64, PathBuf)>,
    plans: BTreeSet<PathBuf>,
    changed: BTreeSet<String>,
    read_to: BTreeMap<PathBuf, u64>,
    begun: BTreeMap<(PathBuf, u64), (String, Did)>,
    pub(super) glances: BTreeMap<String, Glance>,
}

pub fn uncut(agent: Agent, transcript: &Path) -> Option<PathBuf> {
    let uncut = transcript.with_file_name("transcript_full.jsonl");
    (agent == Agent::Antigravity && uncut != transcript && uncut.is_file()).then_some(uncut)
}

fn helpers_of(agent: Agent, transcript: &Path) -> io::Result<Vec<PathBuf>> {
    if agent == Agent::Antigravity {
        return antigravity::helpers(transcript).map_err(io::Error::other);
    }
    if agent == Agent::Codex {
        return Ok(helpers::transcripts_of_codex(transcript));
    }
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
    Ok(found)
}

impl Record {
    pub fn read_all(
        &mut self,
        agent: Agent,
        transcript: &Path,
        earlier: &[(PathBuf, u64)],
    ) -> io::Result<()> {
        self.read_on(agent, transcript)?;
        let mut earlier = earlier.iter();
        earlier.try_for_each(|(from, until_ms)| self.read_helpers(agent, from, *until_ms))
    }

    pub fn read_on(&mut self, agent: Agent, transcript: &Path) -> io::Result<()> {
        let uncut = uncut(agent, transcript);
        let transcript = uncut.as_deref().unwrap_or(transcript);
        let files = std::iter::once(transcript.to_owned())
            .chain(helpers_of(agent, transcript)?)
            .map(|file| Ok((Saved::open(agent, &file)?.size()?, file)))
            .collect::<io::Result<Vec<_>>>()?;
        let shrank = |(size, file): &(u64, PathBuf)| Some(size) < self.read_to.get(file);
        if files.iter().any(shrank) {
            *self = Self::default();
        }
        for (_, file) in &files {
            self.read_file(agent, transcript, file)?;
        }
        self.arrange();
        Ok(())
    }

    fn read_helpers(&mut self, agent: Agent, transcript: &Path, until_ms: u64) -> io::Result<()> {
        let mut helpers = helpers_of(agent, transcript)?.into_iter();
        let known = std::mem::take(&mut self.edits);
        let read = helpers.try_for_each(|file| self.read_file(agent, transcript, &file));
        self.edits.retain(|edit| edit.at_ms < until_ms);
        self.edits.extend(known);
        self.arrange();
        read
    }

    fn arrange(&mut self) {
        self.edits.retain(|edit| !self.plans.contains(&edit.path));
        self.edits.sort_by_key(|edit| edit.at_ms);
    }

    fn read_file(&mut self, agent: Agent, transcript: &Path, path: &Path) -> io::Result<()> {
        let mut read_to = self.read_to.get(path).copied().unwrap_or(0);
        let mut saved = Saved::open(agent, path)?;
        if saved.size()? <= read_to {
            return Ok(());
        }
        saved.go_to(read_to);
        let mut reader = BufReader::with_capacity(1 << 20, saved);
        let distro = wsl::split(transcript).map(|(distro, _)| distro);
        let steps = if agent == Agent::Antigravity {
            antigravity::Steps::of(path)
        } else {
            None
        };
        let mut line = Vec::new();
        while reader.read_until(b'\n', &mut line)? > 0 && line.ends_with(b"\n") {
            if let Ok(text) = std::str::from_utf8(&line)
                && matters(agent, text)
                && let Ok(value) = serde_json::from_str(text)
                && !self.is_inherited(&value)
            {
                let Ok(did) = self.did(agent, path, &value, steps.as_ref()) else {
                    break;
                };
                let place = (path == transcript).then_some(read_to);
                self.take(agent, &value, did, place, distro.as_deref());
            }
            read_to += line.len() as u64;
            line.clear();
        }
        self.read_to.insert(path.to_owned(), read_to);
        Ok(())
    }

    fn is_inherited(&mut self, line: &Value) -> bool {
        let item = &line["payload"]["item"];
        item["type"] == "FileChange"
            && item["id"].is_string()
            && !self.changed.insert(item.to_string())
    }

    fn take(
        &mut self,
        agent: Agent,
        line: &Value,
        did: Vec<(String, Did)>,
        place: Option<u64>,
        distro: Option<&str>,
    ) {
        let at_ms = text::at_ms(line).unwrap_or_default();
        let here = |path: &str| {
            distro.map_or_else(|| PathBuf::from(path), |distro| wsl::unc(distro, path))
        };
        let plan = line["attachment"]["planFilePath"].as_str();
        self.plans.extend(plan.map(here));
        let changes = line["payload"]["item"]["changes"].as_object();
        let changes = changes.into_iter().flatten();
        let moved = changes.filter_map(|(_, change)| change["move_path"].as_str());
        self.moved.extend(moved.map(|path| (at_ms, here(path))));
        self.edits.extend(did.into_iter().map(|(path, did)| Edit {
            at_ms,
            path: here(&path),
            did,
        }));
        if let Some(place) = place {
            let said = transcript::entries(agent, line);
            if said.iter().any(Entry::begins_an_answer) {
                let has_picture = said.iter().any(|entry| matches!(entry, Entry::Picture(_)));
                let texts = said.iter().filter_map(|entry| match entry {
                    Entry::User(text)
                    | Entry::Heard { text, .. }
                    | Entry::Spoken { by_you: true, text } => Some(text.as_str()),
                    _ => None,
                });
                let mut text = texts.collect::<Vec<_>>().join("\n\n");
                if has_picture {
                    text = without_images(&text);
                }
                if text.is_empty() {
                    "A picture".clone_into(&mut text);
                }
                self.asked.push(Asked { at_ms, place, text });
            }
        }
    }

    fn did(
        &mut self,
        agent: Agent,
        path: &Path,
        line: &Value,
        steps: Option<&antigravity::Steps>,
    ) -> rusqlite::Result<Vec<(String, Did)>> {
        match agent {
            Agent::Claude => Ok(claude(line).into_iter().collect()),
            Agent::Codex => Ok(codex(line)),
            Agent::Antigravity => self.antigravity(path, line, steps),
        }
    }

    fn antigravity(
        &mut self,
        path: &Path,
        line: &Value,
        saved: Option<&antigravity::Steps>,
    ) -> rusqlite::Result<Vec<(String, Did)>> {
        let step = line["step_index"].as_u64().unwrap_or_default();
        if line["type"] == "GENERIC" {
            let is_done = line["status"] == "DONE";
            let exact = match saved.filter(|_| is_done) {
                Some(saved) if saved.hold(step)? => Some(saved.edit(step)?),
                _ => None,
            };
            let mut begun = self.begun.remove(&(path.to_owned(), step));
            if let Some(exact) = exact {
                return Ok(exact.into_iter().collect());
            }
            if let Some((_, Did::Replaced { at, .. })) = &mut begun {
                let once = text::of(&line["content"]).split_once("Made 1 replacement in ");
                *at = once
                    .and_then(|(_, said)| said.split_once("starting at line "))
                    .and_then(|(_, at)| at.split(' ').next()?.parse().ok());
            }
            return Ok(begun.filter(|_| is_done).into_iter().collect());
        }
        let mut wrote = Vec::new();
        for (call, step) in text::each(&line["tool_calls"]).zip(step + 1..) {
            let did = match call["name"].as_str() {
                Some("write_file") => Did::Wrote,
                Some("edit_file") => Did::Replaced {
                    at: None,
                    pieces: steps::swapped(call),
                },
                _ => continue,
            };
            let Some(name) = steps::argument(call, "Path") else {
                continue;
            };
            if did == Did::Wrote && saved.is_none() {
                wrote.push((name, did));
            } else {
                self.begun.insert((path.to_owned(), step), (name, did));
            }
        }
        Ok(wrote)
    }
}

fn matters(agent: Agent, line: &str) -> bool {
    match agent {
        Agent::Claude => {
            line.contains("\"structuredPatch\"")
                || line.contains("\"planFilePath\"")
                || line.contains("\"queued_command\"")
                || line.contains("\"type\":\"user\"") && !line.contains("\"tool_result\"")
        }
        Agent::Codex => line.contains("\"FileChange\"") || line.contains("\"role\":\"user\""),
        Agent::Antigravity => ["GENERIC", "USER_INPUT", "edit_file", "write_file"]
            .iter()
            .any(|kind| line.contains(&format!("\"{kind}\""))),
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
    let path = Path::new(text::of(&line["cwd"])).join(done["filePath"].as_str()?);
    let parts = done["structuredPatch"].as_array()?;
    let did = if done["type"] == "create" {
        Did::Made(text::of(&done["content"]).to_owned())
    } else {
        Did::Changed(parts.iter().map(part).collect())
    };
    Some((path.to_string_lossy().into_owned(), did))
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

pub fn swapped(old: &str, new: &str) -> Vec<Part> {
    parts(&TextDiff::from_lines(old, new).unified_diff().to_string())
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
                "add" => Did::Made(text::of(&change["content"]).to_owned()),
                "delete" => Did::Deleted(change["content"].as_str()?.to_owned()),
                _ => Did::Changed(parts(change["unified_diff"].as_str()?)),
            };
            let path = change["move_path"].as_str().unwrap_or(path);
            Some((path.to_owned(), did))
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
    fn a_short_path_starts_in_the_folder_the_agent_was_in() {
        let mut line = edited("src/a.rs", 1, "one", "two");
        let folder = std::env::temp_dir();
        line["cwd"] = folder.to_str().unwrap().into();
        let path = |line: &Value| PathBuf::from(claude(line).unwrap().0);
        assert_eq!(path(&line), folder.join("src/a.rs"));
        let whole = folder.join("b.rs");
        line["toolUseResult"]["filePath"] = whole.to_str().unwrap().into();
        assert_eq!(path(&line), whole);
    }

    #[test]
    fn the_file_claude_keeps_its_plan_in_is_not_an_edit_of_the_work() {
        let path = written(
            "plan-file",
            &[
                json!({"type":"attachment","timestamp":"1970-01-01T00:00:01Z",
                    "attachment":{"type":"plan_mode","planFilePath":"plans/gate.md"}}),
                edited("plans/gate.md", 2, "one", "two"),
                edited("gate.rs", 3, "one", "two"),
            ],
        );
        let mut record = Record::default();
        record.read_on(Agent::Claude, &path).unwrap();
        add(&path, &[edited("plans/gate.md", 4, "two", "three")]);
        record.read_on(Agent::Claude, &path).unwrap();
        let paths = record.edits.iter().map(|edit| edit.path.to_str().unwrap());
        assert_eq!(paths.collect::<Vec<_>>(), ["gate.rs"]);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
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
        let queued = json!({"type":"attachment","timestamp":"1970-01-01T00:00:07Z",
            "attachment":{"type":"queued_command","prompt":"Paint it","origin":{"kind":"human"}}});
        add(&path, &[queued, edited("a.rs", 9, "two", "three")]);
        let helper = path.with_extension("").join("subagents").join("deep");
        fs::create_dir_all(&helper).unwrap();
        add(
            &helper.join("agent-1.jsonl"),
            &[
                json!({"type":"user","message":{"content":"Told by the agent"}}),
                json!({"type":"user","timestamp":"1970-01-01T00:00:05Z","message":{"content":[]},
                    "toolUseResult":{"type":"create","filePath":"b.rs","content":"gate\n",
                        "structuredPatch":[]}}),
            ],
        );
        record.read_on(Agent::Claude, &path).unwrap();
        let order = record
            .edits
            .iter()
            .map(|edit| (edit.at_ms, edit.path.to_str().unwrap()))
            .collect::<Vec<_>>();
        assert_eq!(order, [(2_000, "a.rs"), (5_000, "b.rs"), (9_000, "a.rs")]);
        assert_eq!(record.edits[1].did, Did::Made("gate\n".to_owned()));
        let asked = record.asked.iter().map(|asked| (asked.at_ms, &*asked.text));
        assert_eq!(
            asked.collect::<Vec<_>>(),
            [(1_000, "Fix it"), (7_000, "Paint it")]
        );
        fs::write(&path, "").unwrap();
        record.read_on(Agent::Claude, &path).unwrap();
        assert!(record.asked.is_empty());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_message_with_only_a_picture_is_a_message_too() {
        let asks = |second: u32, said: Value| {
            json!({"type":"user","timestamp":format!("1970-01-01T00:00:{second:02}Z"),
                "message":{"content":said}})
        };
        let picture = json!({"type":"image","source":{"type":"base64","data":"iVBORw=="}});
        let words = json!({"type":"text","text":"[Image #1] Paint it"});
        let path = written(
            "asked-with-a-picture",
            &[
                asks(1, "Fix it".into()),
                asks(2, json!([picture])),
                asks(3, json!([words, picture])),
            ],
        );
        let mut record = Record::default();
        record.read_on(Agent::Claude, &path).unwrap();
        let asked = record.asked.iter().map(|asked| (asked.at_ms, &*asked.text));
        assert_eq!(
            asked.collect::<Vec<_>>(),
            [(1_000, "Fix it"), (2_000, "A picture"), (3_000, "Paint it")]
        );
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_message_of_another_session_is_a_message_too() {
        let said = json!({"type":"user","timestamp":"1970-01-01T00:00:01Z",
            "message":{"content":"Fix it"}});
        let origin = json!({"kind":"peer","name":"Paint the gate","body":"It is dry"});
        let heard = json!({"type":"user","isMeta":true,"timestamp":"1970-01-01T00:00:02Z",
            "origin":origin,"message":{"content":"It is dry"}});
        let queued = json!({"type":"attachment","timestamp":"1970-01-01T00:00:03Z",
            "attachment":{"type":"queued_command","origin":origin}});
        let path = written("asked-by-a-session", &[said, heard, queued]);
        let mut record = Record::default();
        record.read_on(Agent::Claude, &path).unwrap();
        let asked = record.asked.iter().map(|asked| (asked.at_ms, &*asked.text));
        assert_eq!(
            asked.collect::<Vec<_>>(),
            [
                (1_000, "Fix it"),
                (2_000, "It is dry"),
                (3_000, "It is dry")
            ]
        );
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
            assert_eq!(record.edits[0].did, Did::Made("x".to_owned()));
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
                Did::Made("new\n".to_owned())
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
        let swap = r#"[{"Target":"top\none","Replacement":"top\ntwo"}]"#;
        for args in [
            json!({"Path":"b.rs","Edits":serde_json::from_str::<Value>(swap).unwrap()}),
            json!({"Path":r#""b.rs""#,"Edits":swap}),
            json!({"Path":"b.rs","Target":"top\none","Replacement":"top\ntwo"}),
            json!({"Path":r#""b.rs""#,"Target":r#""top\none""#,"Replacement":r#""top\ntwo""#}),
        ] {
            let call = json!({"tool_calls":[{"name":"edit_file","args":args}]});
            assert_eq!(record.antigravity(&path, &call, None), Ok(Vec::new()));
            let done = json!({"type":"GENERIC","step_index":1,"status":"DONE"});
            let replaced = Did::Replaced {
                at: None,
                pieces: vec![("top\none".to_owned(), "top\ntwo".to_owned())],
            };
            assert_eq!(
                record.antigravity(&path, &done, None),
                Ok(vec![("b.rs".to_owned(), replaced)])
            );
        }
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn what_helpers_of_codex_changed_is_read_once() {
        let id = "01890a5d-ac96-774b-bcce-b302099a805";
        let path = written("codex-helper-edits", &[]);
        let folder = path.parent().unwrap().to_owned();
        let rollout = |at: u32| folder.join(format!("rollout-1970-01-01T00-00-00-{id}{at}.jsonl"));
        let made = |second: u32, name: &str| {
            json!({"timestamp":format!("1970-01-01T00:00:{second:02}Z"),"type":"event_msg","payload":
                {"type":"item_completed","item":{"type":"FileChange","id":name,"status":"completed",
                    "changes":{name:{"type":"add","content":"new\n"}}}}})
        };
        let database = rusqlite::Connection::open(folder.join("state_5.sqlite")).unwrap();
        database
            .execute_batch(
                "CREATE TABLE threads (id, rollout_path, created_at, agent_nickname, agent_role, \
                     first_user_message, agent_path);\
                 CREATE TABLE thread_spawn_edges (parent_thread_id, child_thread_id);",
            )
            .unwrap();
        for at in 1..4 {
            database
                .execute(
                    "INSERT INTO threads VALUES (?1, ?2, ?3, '', '', '', '')",
                    rusqlite::params![format!("{id}{at}"), rollout(at).to_str(), at],
                )
                .unwrap();
            database
                .execute(
                    "INSERT INTO thread_spawn_edges VALUES (?1, ?2)",
                    [format!("{id}{}", at - 1), format!("{id}{at}")],
                )
                .unwrap();
        }
        drop(database);
        add(&rollout(0), &[made(1, "a.rs")]);
        add(&rollout(1), &[made(2, "a.rs"), made(3, "b.rs")]);
        add(&rollout(2), &[made(4, "b.rs"), made(5, "c.rs")]);
        let mut record = Record::default();
        for _ in 0..2 {
            record.read_on(Agent::Codex, &rollout(0)).unwrap();
            let edits = record.edits.iter();
            let edits = edits.map(|edit| (edit.at_ms, edit.path.to_str().unwrap()));
            assert_eq!(
                edits.collect::<Vec<_>>(),
                [(1_000, "a.rs"), (3_000, "b.rs"), (5_000, "c.rs")]
            );
        }
        fs::remove_dir_all(folder).unwrap();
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
