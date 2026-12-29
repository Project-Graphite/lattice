use super::Agent;
use super::saved::Saved;
use super::steps::{self, Outcome, Picture, Step};
use super::text::{self, OnCard};
use super::work::{self, Settled};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;

const TAIL_BYTES: u64 = 6 * 1024 * 1024;
pub const STOPPED: &str = "You stopped the turn";
const SUMMARISED: &str = "What was said before is summarised from here on";
const ON_A_CALL: &str = "voice-call";
const YOU_ON_A_CALL: &str = "User (voice): ";
const SPEAKERS: [(&str, Option<bool>); 4] = [
    (YOU_ON_A_CALL, Some(true)),
    ("Claude (voice): ", Some(false)),
    ("Voice assistant: ", Some(false)),
    ("Tool call: ", None),
];

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    User(String),
    Reply(String),
    Note(String),
    Thought(String),
    Mark(String),
    Summary(String),
    Heard { from: String, text: String },
    Spoken { by_you: bool, text: String },
    Picture(Picture),
    Step(Box<Step>),
}

impl Entry {
    pub fn is_work(&self) -> bool {
        match self {
            Self::Note(_) | Self::Thought(_) => true,
            Self::Step(step) => !step.stands_alone(),
            _ => false,
        }
    }

    pub fn is_hidden(&self) -> bool {
        matches!(self, Self::Thought(_) | Self::Step(_))
    }

    pub fn begins_an_answer(&self) -> bool {
        matches!(
            self,
            Self::User(_)
                | Self::Picture(_)
                | Self::Heard { .. }
                | Self::Spoken { by_you: true, .. }
        )
    }
}

#[derive(Default)]
struct Found {
    entries: Vec<Entry>,
    outcomes: Vec<(String, Outcome)>,
    settled: Vec<Settled>,
    command_output: Vec<String>,
    inherits: bool,
    asked_aloud: HashSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transcript {
    pub entries: Vec<Entry>,
    pub places: Vec<u64>,
    pub times: Vec<(u64, u64)>,
    pub on_cards: Vec<(u64, OnCard)>,
    pub outcomes: Vec<(String, Outcome)>,
    pub settled: Vec<(u64, Settled)>,
    pub command_output: Vec<String>,
    pub truncated: bool,
    pub from_the_start: bool,
    pub read_to: u64,
    pub ended: bool,
}

impl Transcript {
    pub fn has_news(&self) -> bool {
        let is_empty = self.entries.is_empty() && self.outcomes.is_empty();
        !is_empty
            || !self.settled.is_empty()
            || !self.command_output.is_empty()
            || !self.on_cards.is_empty()
            || self.from_the_start
    }
}

#[derive(Debug, PartialEq)]
pub struct Said {
    pub by_you: bool,
    pub at_ms: Option<u64>,
    pub text: String,
}

pub fn read(agent: Agent, path: &Path, from: u64) -> io::Result<Transcript> {
    let saved = Saved::open(agent, path)?;
    let size = saved.size()?;
    if from == 0 || size < from {
        Ok(Transcript {
            from_the_start: true,
            ..part(agent, path, saved, size.saturating_sub(TAIL_BYTES), size)?
        })
    } else {
        Ok(Transcript {
            truncated: false,
            ..part(agent, path, saved, from, size)?
        })
    }
}

pub fn whole(agent: Agent, path: &Path) -> io::Result<Transcript> {
    part(agent, path, Saved::open(agent, path)?, 0, u64::MAX)
}

pub fn around(agent: Agent, path: &Path, place: u64) -> io::Result<Transcript> {
    let from = place.saturating_sub(TAIL_BYTES / 2);
    part(
        agent,
        path,
        Saved::open(agent, path)?,
        from,
        from + TAIL_BYTES,
    )
}

pub fn is_helper(path: &Path) -> bool {
    path.parent()
        .is_some_and(|folder| folder.ends_with("subagents"))
}

fn part(
    agent: Agent,
    path: &Path,
    mut saved: Saved,
    from: u64,
    until: u64,
) -> io::Result<Transcript> {
    let mut read_to = from.saturating_sub(1);
    saved.go_to(read_to);
    let mut reader = BufReader::new(saved);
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
    let (mut read, mut places, mut times) = (Found::default(), Vec::new(), Vec::new());
    let (mut notes, mut on_cards) = (Vec::new(), Vec::new());
    let whole = String::from_utf8_lossy(&bytes);
    let aloud = whole.lines().filter(|line| {
        line.contains(r#""requestUuid":""#) && line.contains(&format!("\\n{YOU_ON_A_CALL}"))
    });
    read.asked_aloud = aloud
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|line| Some(line["origin"]["requestUuid"].as_str()?.to_owned()))
        .collect();
    for text in bytes.split_inclusive(|&byte| byte == b'\n') {
        match serde_json::from_str::<Value>(&String::from_utf8_lossy(text)) {
            Ok(mut line) => {
                if let Some(line) = line.as_object_mut().filter(|_| is_helper(path)) {
                    line.insert("isSidechain".to_owned(), false.into());
                }
                read_line(agent, &line, &mut read);
                let is_said = read.entries[places.len()..].iter().any(|entry| {
                    matches!(
                        entry,
                        Entry::User(_)
                            | Entry::Reply(_)
                            | Entry::Heard { .. }
                            | Entry::Spoken { .. }
                    )
                });
                if is_said {
                    times.extend(text::at_ms(&line).map(|at_ms| (read_to, at_ms)));
                }
                let mut new = read.entries[places.len()..].iter();
                if new.any(|entry| matches!(entry, Entry::User(_)))
                    || line["attachment"]["type"] == "hook_additional_context"
                {
                    let found = text::on_cards(&line).into_iter();
                    on_cards.extend(found.map(|card| (read_to, card)));
                }
                places.resize(read.entries.len(), read_to);
                notes.resize(read.settled.len(), read_to);
            }
            Err(_) if !text.ends_with(b"\n") => break,
            Err(_) => {}
        }
        read_to += text.len() as u64;
    }
    let outcomes = end_steps(&mut read.entries, read.outcomes);
    Ok(Transcript {
        entries: read.entries,
        places,
        times,
        on_cards,
        outcomes,
        settled: notes.into_iter().zip(read.settled).collect(),
        command_output: read.command_output,
        truncated: from > 0,
        from_the_start: false,
        read_to,
        ended,
    })
}

pub fn end_steps(
    entries: &mut [Entry],
    outcomes: Vec<(String, Outcome)>,
) -> Vec<(String, Outcome)> {
    let mut steps = HashMap::new();
    for entry in entries {
        if let Entry::Step(step) = entry
            && !step.id.is_empty()
        {
            steps.insert(step.id.clone(), step);
        }
    }
    let mut unknown = Vec::new();
    for (id, outcome) in outcomes {
        match steps.get_mut(&id) {
            Some(step) => step.end(outcome),
            None => unknown.push((id, outcome)),
        }
    }
    unknown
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
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    (!text.is_empty()).then(|| Said {
        by_you,
        at_ms: text::at_ms(&line),
        text,
    })
}

pub fn entries(agent: Agent, line: &Value) -> Vec<Entry> {
    let mut read = Found::default();
    read_line(agent, line, &mut read);
    read.entries
}

fn read_line(agent: Agent, line: &Value, read: &mut Found) {
    match agent {
        Agent::Claude => claude(line, read),
        Agent::Codex => codex(line, read),
        Agent::Antigravity => antigravity(line, read),
    }
}

fn user(text: &str, entries: &mut Vec<Entry>) {
    if text.starts_with("[Request interrupted by user") {
        entries.push(Entry::Mark(STOPPED.to_owned()));
    } else if let Some(text) = text::spoken(text) {
        entries.push(Entry::User(text));
    }
}

fn told(content: &Value, entries: &mut Vec<Entry>) {
    user(text::of(content), entries);
    for block in text::each(content) {
        match block["type"].as_str() {
            Some("text") => user(text::of(&block["text"]), entries),
            Some("image") => entries.extend(steps::picture(block).map(Entry::Picture)),
            _ => {}
        }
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

fn thought(text: &str, entries: &mut Vec<Entry>) {
    let text = text.trim();
    if !text.is_empty() {
        entries.push(Entry::Thought(text.to_owned()));
    }
}

fn step(step: Step, line: &Value, entries: &mut Vec<Entry>) {
    entries.push(Entry::Step(Box::new(Step {
        at_ms: text::at_ms(line),
        ..step
    })));
}

fn heard(origin: &Value) -> Option<Entry> {
    let is_a_session = origin["kind"] == "peer" && origin["senderTaskId"].is_null();
    is_a_session.then_some(())?;
    Some(Entry::Heard {
        from: origin["name"].as_str()?.to_owned(),
        text: origin["body"].as_str()?.trim().to_owned(),
    })
}

fn spoken(line: &Value, content: &Value) -> Vec<Entry> {
    let blocks = text::each(content).map(|block| text::of(&block["text"]));
    let whole = blocks.chain([text::of(content)]).collect::<Vec<_>>();
    let mut said = Vec::<(Option<bool>, String)>::new();
    for words in whole.iter().flat_map(|text| text.lines()) {
        let begins = SPEAKERS.iter().find_map(|(name, by_you)| {
            let words = words.strip_prefix(name)?;
            Some((*by_you, words.to_owned()))
        });
        match (begins, said.last_mut()) {
            (Some(begins), _) => said.push(begins),
            (None, Some((_, text))) => *text += &format!("\n{words}"),
            (None, None) if line["isMeta"] != true => said.push((Some(true), words.to_owned())),
            (None, None) => {}
        }
    }
    let said = said.into_iter().filter_map(|(by_you, text)| {
        let (by_you, text) = (by_you?, text.trim().to_owned());
        (!text.is_empty()).then_some(Entry::Spoken { by_you, text })
    });
    said.collect()
}

fn claude(line: &Value, read: &mut Found) {
    let kind = text::of(&line["type"]);
    let entries = &mut read.entries;
    if line["isSidechain"] == true {
        return;
    }
    let queued = &line["attachment"];
    for (origin, content) in [
        (&line["origin"], &line["content"]),
        (&line["origin"], &line["message"]["content"]),
        (&queued["origin"], &queued["prompt"]),
    ] {
        if origin["kind"] == ON_A_CALL && !content.is_null() {
            return entries.extend(spoken(line, content));
        }
    }
    let mut lines = text::each(&line["spokenOnCall"]["lineUuids"]);
    let id = line["uuid"].as_str();
    if lines.next().is_some() || id.is_some_and(|id| read.asked_aloud.contains(id)) {
        return;
    }
    if line["isMeta"] == true {
        return entries.extend(heard(&line["origin"]));
    }
    let settled = work::claude_note(line).or_else(|| work::claude_end(line));
    read.settled.extend(settled);
    let content = &line["message"]["content"];
    let output = [&line["content"], content].into_iter().filter_map(|said| {
        let said = said.as_str()?.strip_prefix("<local-command-stdout>")?;
        said.strip_suffix("</local-command-stdout>")
    });
    read.command_output.extend(output.map(str::to_owned));
    match (kind, content) {
        ("user", Value::String(text)) if line["isCompactSummary"] == true => {
            entries.push(Entry::Summary(text.trim().to_owned()));
        }
        ("user", Value::String(text)) => user(text, entries),
        ("user", Value::Array(blocks)) => {
            let results = || blocks.iter().filter(|block| block["type"] == "tool_result");
            let alone = results().count() == 1;
            read.outcomes.extend(results().filter_map(|block| {
                let id = block["tool_use_id"].as_str()?.to_owned();
                Some((id, steps::claude(line, block, alone)))
            }));
            told(content, entries);
        }
        ("assistant", Value::Array(blocks)) => {
            let on_the_way = line["message"]["stop_reason"] == "tool_use";
            for block in blocks {
                match block["type"].as_str() {
                    Some("text")
                        if line["message"]["model"] != "<synthetic>"
                            || block["text"] != "No response requested." =>
                    {
                        reply(text::of(&block["text"]), on_the_way, entries);
                    }
                    Some("thinking") => {
                        thought(text::of(&block["thinking"]), entries);
                    }
                    Some("tool_use") => step(
                        Step::new(
                            text::of(&block["id"]),
                            block["name"].as_str().unwrap_or("Tool"),
                            &block["input"],
                        ),
                        line,
                        entries,
                    ),
                    _ => {}
                }
            }
        }
        ("attachment", _) => {
            let said = &line["attachment"];
            if said["type"] == "queued_command" {
                match said["origin"]["kind"].as_str() {
                    Some("plugin") if said["origin"]["asUser"] == true => {
                        told(&said["prompt"], entries);
                    }
                    Some("human") => told(&said["prompt"], entries),
                    _ => entries.extend(heard(&said["origin"])),
                }
            }
        }
        ("system", _) if line["subtype"] == "compact_boundary" => {
            entries.push(Entry::Mark(SUMMARISED.to_owned()));
        }
        _ => {}
    }
}

fn codex(line: &Value, read: &mut Found) {
    if line["type"] == "response_item" {
        read.inherits = line["metadata"]["inherited_user_message"] == true;
    }
    if read.inherits {
        return;
    }
    let entries = &mut read.entries;
    let item = &line["payload"];
    match (line["type"].as_str(), item["type"].as_str()) {
        (Some("response_item"), Some("message")) => {
            for part in text::each(&item["content"]) {
                entries.extend(steps::picture(part).map(Entry::Picture));
                let text = text::of(&part["text"]);
                match item["role"].as_str() {
                    Some("user") => user(text, entries),
                    Some("assistant") => {
                        for text in text.split("<proposed_plan>") {
                            for text in text.split("</proposed_plan>") {
                                reply(text, item["phase"] == "commentary", entries);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        (Some("response_item"), Some("function_call" | "custom_tool_call")) => {
            let name = item["name"].as_str().unwrap_or("Tool");
            let input = match &item["arguments"] {
                Value::Null => &item["input"],
                arguments => arguments,
            };
            if ![
                "exec",
                "wait",
                "request_user_input_async",
                "send_message_to_user_async",
            ]
            .contains(&name)
            {
                let id = text::of(&item["call_id"]);
                step(Step::new(id, name, input), line, entries);
            }
        }
        (Some("response_item"), Some("function_call_output" | "custom_tool_call_output")) => {
            if let Some(id) = item["call_id"].as_str() {
                let outcome = steps::codex_output(line);
                read.outcomes.push((id.to_owned(), outcome));
            }
        }
        (Some("event_msg"), Some("item_completed")) => codex_item(line, read),
        (Some("event_msg"), Some("turn_aborted")) if item["reason"] == "interrupted" => {
            entries.push(Entry::Mark(STOPPED.to_owned()));
        }
        _ => {}
    }
}

fn codex_item(line: &Value, read: &mut Found) {
    let item = &line["payload"]["item"];
    match item["type"].as_str() {
        Some("Reasoning") => {
            let parts = text::each(&item["summary_text"]);
            let parts = parts.filter_map(Value::as_str).collect::<Vec<_>>();
            thought(&parts.join("\n\n"), &mut read.entries);
        }
        Some("ContextCompaction") => read.entries.push(Entry::Mark(SUMMARISED.to_owned())),
        Some("AgentMessage") if item["delivery"] == "async" => {
            for part in text::each(&item["content"]) {
                let text = text::of(&part["text"]);
                reply(text, item["phase"] == "commentary", &mut read.entries);
            }
        }
        _ => {
            let Some(done) = steps::codex_item(item) else {
                return;
            };
            let known = read.entries.iter_mut().find_map(|entry| match entry {
                Entry::Step(step) if step.id == done.id => Some(step),
                _ => None,
            });
            match known {
                Some(known) => known.learn(done),
                None => step(done, line, &mut read.entries),
            }
        }
    }
}

fn antigravity(line: &Value, read: &mut Found) {
    let entries = &mut read.entries;
    let at = line["step_index"].as_u64();
    match line["type"].as_str() {
        Some("USER_INPUT") => {
            let said = text::of(&line["content"]);
            let said = text::spoken(said).unwrap_or_else(|| said.to_owned());
            user(said.strip_prefix("/plan ").unwrap_or(&said), entries);
        }
        Some("PLANNER_RESPONSE") => {
            thought(text::of(&line["thinking"]), entries);
            reply(text::of(&line["content"]), false, entries);
            let calls = text::each(&line["tool_calls"]);
            for (call, id) in calls.zip(at.unwrap_or_default() + 1..) {
                step(steps::antigravity(call, id), line, entries);
            }
        }
        Some("GENERIC") => {
            let outcome = steps::antigravity_output(line);
            read.outcomes.extend(at.map(|at| (at.to_string(), outcome)));
        }
        Some("SYSTEM_MESSAGE") => read.settled.extend(work::antigravity_note(line)),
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
    fn what_a_command_of_claude_answered_is_news_but_no_entry() {
        let wrapped = |words: &str| format!("<local-command-stdout>{words}</local-command-stdout>");
        let (path, read) = written(
            "command-output",
            Agent::Claude,
            &[
                json!({"type":"system","subtype":"local_command","isMeta":false,"content":wrapped("Ended the call.")}),
                json!({"type":"user","message":{"role":"user","content":wrapped("Fast mode ON")}}),
                json!({"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"c1","content":wrapped("Fast mode OFF")}]}}),
            ],
        );
        fs::remove_file(path).unwrap();
        assert_eq!(read.command_output, ["Ended the call.", "Fast mode ON"]);
        assert!(read.entries.is_empty());
        let grown = Transcript {
            command_output: read.command_output,
            ..Transcript::default()
        };
        assert!(grown.has_news() && !Transcript::default().has_news());
    }

    #[test]
    fn a_card_told_along_with_an_earlier_message_is_news() {
        let told = "<board_comment on=\"Plums\" at=\"7\">\nToo ripe\n</board_comment>";
        let (path, read) = written(
            "card-news",
            Agent::Claude,
            &[json!({"type":"attachment","attachment":
                {"type":"hook_additional_context","content":[told]}})],
        );
        fs::remove_file(path).unwrap();
        assert!(read.entries.is_empty() && read.on_cards.len() == 1);
        let grown = Transcript {
            from_the_start: false,
            ..read
        };
        assert!(grown.has_news());
    }

    #[test]
    fn a_filler_of_claude_after_a_cut_turn_is_left_out() {
        let said = |model: &str, text: &str| json!({"type":"assistant","message":{"model":model,"stop_reason":"stop_sequence","content":[{"type":"text","text":text}]}});
        let read = |model, text| entries(Agent::Claude, &said(model, text));
        assert!(read("<synthetic>", "No response requested.").is_empty());
        for (model, text) in [
            ("<synthetic>", "The server is busy"),
            ("claude-opus-5-6", "No response requested."),
        ] {
            assert_eq!(read(model, text), [Entry::Reply(text.to_owned())]);
        }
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
        let expected = |id: &str| {
            vec![
                Entry::User("Fix it".to_owned()),
                Entry::Reply("Done".to_owned()),
                Entry::Step(Box::new(Step::new(id, "Bash", &json!("ls")))),
            ]
        };
        let mut read = Found::default();
        for line in [
            json!({"type":"user","isMeta":true,"message":{"content":"hidden"}}),
            json!({"type":"user","message":{"content":"Fix it"}}),
            json!({"type":"assistant","message":{"content":[{"type":"text","text":"Done"},{"type":"tool_use","name":"Bash","input":{"command":"ls"}}]}}),
        ] {
            claude(&line, &mut read);
        }
        assert_eq!(read.entries, expected(""));

        let mut read = Found::default();
        for payload in [
            json!({"type":"message","role":"developer","content":[{"text":"rules"}]}),
            json!({"type":"message","role":"user","content":[{"text":"<environment_context>x</environment_context>"}]}),
            json!({"type":"message","role":"user","content":[{"text":"Fix it"}]}),
            json!({"type":"message","role":"assistant","content":[{"text":"Done"}]}),
            json!({"type":"function_call","name":"Bash","arguments":"{\"cmd\":\"ls\"}"}),
        ] {
            codex(
                &json!({"type":"response_item","payload":payload}),
                &mut read,
            );
        }
        assert_eq!(read.entries, expected(""));

        let mut read = Found::default();
        for line in [
            json!({"type":"USER_INPUT","content":"<USER_REQUEST>\nFix it\n</USER_REQUEST>"}),
            json!({"type":"PLANNER_RESPONSE","content":"Done","tool_calls":[{"name":"Bash","args":{"CommandLine":"\"ls\""}}]}),
        ] {
            antigravity(&line, &mut read);
        }
        assert_eq!(read.entries, expected("1"));
    }

    fn written(name: &str, agent: Agent, lines: &[Value]) -> (std::path::PathBuf, Transcript) {
        let path = std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
        let text = lines.iter().map(|line| format!("{line}\n"));
        fs::write(&path, text.collect::<String>()).unwrap();
        let read = super::read(agent, &path, 0).unwrap();
        (path, read)
    }

    fn endings(entries: &[Entry]) -> Vec<(&str, &str)> {
        let steps = entries.iter().filter_map(|entry| match entry {
            Entry::Step(step) => Some(step),
            _ => None,
        });
        steps
            .map(|step| {
                let outcome = step.outcome.as_ref();
                let output = outcome.map_or("running", |outcome| &outcome.output);
                (step.name.as_str(), output)
            })
            .collect()
    }

    #[test]
    fn a_result_finds_its_step_also_when_it_comes_later() {
        let call = |id: &str| json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":id,"name":"Bash","input":{"command":"ls"}}]}});
        let result = |id: &str, text: &str| json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":id,"content":text}]}});
        let lines = [call("a"), call("b"), result("b", "two")];
        let (path, mut first) = written("later", Agent::Claude, &lines);
        assert_eq!(
            endings(&first.entries),
            [("Bash", "running"), ("Bash", "two")]
        );
        let more = fs::read_to_string(&path).unwrap() + &result("a", "one").to_string() + "\n";
        fs::write(&path, more).unwrap();
        let next = super::read(Agent::Claude, &path, first.read_to).unwrap();
        assert_eq!((next.entries.len(), next.outcomes.len()), (0, 1));
        assert_eq!(end_steps(&mut first.entries, next.outcomes), []);
        assert_eq!(endings(&first.entries), [("Bash", "one"), ("Bash", "two")]);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn codex_shows_the_commands_and_not_the_script_around_them() {
        let item = |item: Value| json!({"type":"event_msg","payload":{"type":"item_completed","item":item}});
        let lines = [
            json!({"type":"response_item","payload":{"type":"custom_tool_call","call_id":"c1","name":"exec","input":"await tools.shell()"}}),
            item(json!({"type":"Reasoning","id":"r","summary_text":["**Looking**"]})),
            item(
                json!({"type":"CommandExecution","id":"exec-1","command":["pwsh","-c","dir"],"status":"completed","aggregated_output":"a.rs","exit_code":0}),
            ),
            json!({"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"c1","output":"a.rs"}}),
            json!({"type":"response_item","payload":{"type":"function_call","call_id":"call-2","name":"shell_command","arguments":"{\"command\":\"ls\"}"}}),
            item(
                json!({"type":"CommandExecution","id":"call-2","command":["ls"],"status":"completed","aggregated_output":"b.rs","exit_code":0}),
            ),
            json!({"type":"event_msg","payload":{"type":"turn_aborted","reason":"interrupted"}}),
        ];
        let (path, read) = written("codex-steps", Agent::Codex, &lines);
        assert_eq!(
            endings(&read.entries),
            [("Shell", "a.rs"), ("Shell", "b.rs")]
        );
        assert_eq!(read.entries[0], Entry::Thought("**Looking**".to_owned()));
        assert_eq!(read.entries.last(), Some(&Entry::Mark(STOPPED.to_owned())));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn antigravity_results_belong_to_the_calls_before_them() {
        let lines = [
            json!({"type":"PLANNER_RESPONSE","step_index":4,"tool_calls":[
                {"name":"run_command","args":{"CommandLine":"\"dir\""}},{"name":"read_file","args":{"Path":"\"a\""}}]}),
            json!({"type":"GENERIC","step_index":5,"status":"DONE","content":"one"}),
            json!({"type":"GENERIC","step_index":6,"status":"ERROR","content":"two"}),
        ];
        let (path, read) = written("agy-steps", Agent::Antigravity, &lines);
        assert_eq!(
            endings(&read.entries),
            [("run_command", "one"), ("read_file", "two")]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_helper_of_codex_begins_where_its_parent_stopped() {
        let said = |role: &str, text: &str, inherits: bool| {
            json!({"type":"response_item","metadata":{"inherited_user_message":inherits},
                "payload":{"type":"message","role":role,"content":[{"text":text}]}})
        };
        let lines = [
            said("user", "Mend the gate", true),
            json!({"type":"event_msg","payload":{"type":"turn_aborted","reason":"interrupted"}}),
            said("developer", "You help another agent", false),
            said("assistant", "I found both hinges", false),
            json!({"type":"event_msg","payload":{"type":"turn_aborted","reason":"interrupted"}}),
        ];
        let (path, read) = written("codex-helper", Agent::Codex, &lines);
        assert_eq!(
            read.entries,
            [
                Entry::Reply("I found both hinges".to_owned()),
                Entry::Mark(STOPPED.to_owned())
            ]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn what_you_say_to_antigravity_in_plan_mode_is_shown_as_you_wrote_it() {
        let said = "<USER_REQUEST>\n/plan Mend the gate\n</USER_REQUEST>";
        assert_eq!(
            entries(
                Agent::Antigravity,
                &json!({"type":"USER_INPUT","content":said})
            ),
            [Entry::User("Mend the gate".to_owned())]
        );
    }

    #[test]
    fn a_message_from_another_session_says_who_sent_it() {
        let origin = |more: Value| {
            let mut origin =
                json!({"kind":"peer","from":"pipe-1","name":"Paint the gate","body":"It is dry\n"});
            origin
                .as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            origin
        };
        let read = |line: Value| entries(Agent::Claude, &line);
        let met = Entry::Heard {
            from: "Paint the gate".to_owned(),
            text: "It is dry".to_owned(),
        };
        let started = |origin: Value| json!({"type":"user","isMeta":true,"origin":origin,"message":{"content":"<cross-session-message>It is dry</cross-session-message>"}});
        let queued = |origin: Value| json!({"type":"attachment","attachment":{"type":"queued_command","origin":origin}});
        for line in [started(origin(json!({}))), queued(origin(json!({})))] {
            assert_eq!(read(line), std::slice::from_ref(&met));
        }
        for other in [
            json!({"senderTaskId":"t1"}),
            json!({"name":null}),
            json!({"kind":"task"}),
        ] {
            assert_eq!(read(started(origin(other.clone()))), []);
            assert_eq!(read(queued(origin(other))), []);
        }
    }

    #[test]
    fn words_of_a_call_are_shown_once_and_never_as_typed() {
        let talk = |words: &str, origin: Value| {
            json!({"type":"system","subtype":"voice_call_talk","isMeta":true,"uuid":"l1","origin":origin,
                "content":format!("[TALK FROM A VOICE CALL - NOT USER INPUT]\n{words}")})
        };
        let on_a_call = || json!({"kind":"voice-call"});
        let asks = |id: &str, more: Value| json!({"type":"user","uuid":id,"spokenOnCall":more,"message":{"content":"Oil it"}});
        let lines = [
            talk("User (voice): Oil it", json!({"kind":"voice-call"})),
            asks("p1", json!({"lineUuids":["l1"]})),
            asks("p2", Value::Null),
            talk(
                "User (voice): Oil it\nTwice",
                json!({"kind":"voice-call","requestUuid":"p2"}),
            ),
            talk("Tool call: Bash\nClaude (voice): On it", on_a_call()),
            json!({"type":"attachment","isMeta":true,"attachment":{"type":"queued_command","origin":on_a_call(),
                "prompt":"[TALK FROM A VOICE CALL - NOT USER INPUT]\nVoice assistant: Done"}}),
            json!({"type":"user","message":{"content":"Typed"}}),
        ];
        let (path, read) = written("on-a-call", Agent::Claude, &lines);
        let spoken = |by_you: bool, text: &str| Entry::Spoken {
            by_you,
            text: text.to_owned(),
        };
        assert_eq!(
            read.entries,
            [
                spoken(true, "Oil it"),
                spoken(true, "Oil it\nTwice"),
                spoken(false, "On it"),
                spoken(false, "Done"),
                Entry::User("Typed".to_owned()),
            ]
        );
        for line in [&lines[..2], &lines[3..6]].concat() {
            assert_eq!(said_in(Agent::Claude, &line), None);
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn what_is_said_keeps_its_time() {
        let at = |kind: &str, content: Value| json!({"type":kind,"timestamp":"2026-03-01T10:00:00Z","message":{"content":content}});
        let lines = [
            at("user", json!("Mend the gate")),
            at(
                "assistant",
                json!([{"type":"tool_use","id":"a","name":"Bash","input":{}}]),
            ),
            at("assistant", json!([{"type":"text","text":"Done"}])),
            json!({"type":"user","message":{"content":"Thanks"}}),
        ];
        let (path, read) = written("times", Agent::Claude, &lines);
        assert_eq!(read.entries.len(), 4);
        let at_ms = 1_772_359_200_000;
        assert_eq!(
            read.times,
            [(read.places[0], at_ms), (read.places[2], at_ms)]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn what_you_say_while_claude_works_is_yours() {
        let queued = |kind: &str, prompt: Value| json!({"type":"attachment","attachment":{"type":"queued_command","prompt":prompt,"origin":{"kind":kind}}});
        let read = |line: Value| entries(Agent::Claude, &line);
        assert_eq!(
            read(queued("human", json!("Also this"))),
            [Entry::User("Also this".to_owned())]
        );
        assert_eq!(read(queued("task", json!("Also this"))), []);
        let blocks = json!([{"type":"text","text":"Also this"},
            {"type":"image","source":{"type":"base64","data":"iVBORw=="}}]);
        let picture = Entry::Picture(std::sync::Arc::new(b"\x89PNG".to_vec()));
        assert_eq!(
            read(queued("human", blocks)),
            [Entry::User("Also this".to_owned()), picture]
        );
        let stopped = json!({"type":"user","message":{"content":[{"type":"text","text":"[Request interrupted by user for tool use]"}]}});
        assert_eq!(read(stopped), [Entry::Mark(STOPPED.to_owned())]);
        let summarised = json!({"type":"system","subtype":"compact_boundary"});
        assert_eq!(read(summarised), [Entry::Mark(SUMMARISED.to_owned())]);
        let summary = json!({"type":"user","isCompactSummary":true,"isVisibleInTranscriptOnly":true,"message":{"role":"user","content":"This session is being continued from a previous conversation"}});
        assert_eq!(said_in(Agent::Claude, &summary), None);
        assert_eq!(
            read(summary),
            [Entry::Summary(
                "This session is being continued from a previous conversation".to_owned()
            )]
        );
    }
}
