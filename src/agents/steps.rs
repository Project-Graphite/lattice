use super::edits::{self, Did, Kind, Line, Part};
use super::work::{self, Background, Progress, Settled, Todo};
use super::{Agent, text};
use crate::base64;
use crate::direct::claude::REFUSED;
use crate::log_text::plain;
use crate::tools::{STARTS_ONE, started_in};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;

const DETAIL_CHARS: usize = 4_000;
const OUTPUT_START: usize = 4_000;
const PRINTED_BYTES: usize = 32_000;
const OUTPUT_END: usize = 16_000;
const CHANGED_LINES: usize = 600;
const LARGEST_PICTURE: usize = 12 * 1024 * 1024;
const MAKES_A_PICTURE: &str = "Make an image";
const HELPERS: [&str; 5] = [
    "Agent",
    "Task",
    "Subagent",
    "spawn_agent",
    "invoke_subagent",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ending {
    #[default]
    Done,
    Failed,
    Refused,
    Stopped,
}

pub type Picture = Arc<Vec<u8>>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    pub path: String,
    pub made: bool,
    pub parts: Vec<Part>,
    pub added: usize,
    pub removed: usize,
    pub left_out: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub ending: Ending,
    pub code: Option<i64>,
    pub took_ms: Option<u64>,
    pub at_ms: Option<u64>,
    pub summary: Option<String>,
    pub output: String,
    pub left_out: usize,
    pub whole: Option<Arc<str>>,
    pub changes: Vec<Change>,
    pub pictures: Vec<Picture>,
    pub background: Option<Background>,
    pub raw: bool,
    pub is_final: bool,
}

impl Outcome {
    fn printed(self, text: &str) -> Self {
        let text = plain(text);
        let (output, left_out) = output(&text);
        Self {
            whole: (output != bare(&text)).then(|| text.into()),
            output,
            left_out,
            ..self
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub file: String,
    pub line: Option<u64>,
    pub summary: String,
    pub scenario: String,
    pub outcome: Option<&'static str>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    pub id: String,
    pub name: String,
    pub detail: String,
    pub at_ms: Option<u64>,
    pub changes: Vec<Change>,
    pub printed: String,
    pub todos: Vec<Todo>,
    pub outcome: Option<Outcome>,
    pub findings: Option<Vec<Finding>>,
}

fn findings(input: &Value) -> Option<Vec<Finding>> {
    let found = input["findings"].as_array()?.iter().map(|one| Finding {
        file: text::of(&one["file"]).to_owned(),
        line: one["line"].as_u64().filter(|line| *line > 0),
        summary: text::of(&one["summary"]).to_owned(),
        scenario: text::of(&one["failure_scenario"]).to_owned(),
        outcome: match one["outcome"].as_str() {
            Some("fixed") => Some("Fixed"),
            Some("skipped") => Some("Skipped"),
            Some("no_change_needed") => Some("No change needed"),
            _ => None,
        },
    });
    Some(found.collect())
}

impl Step {
    pub fn new(id: &str, name: &str, input: &Value) -> Self {
        let todos = match name {
            "update_plan" => written(input).map_or_else(
                || work::todos(&input["plan"]),
                |input| work::todos(&input["plan"]),
            ),
            "update_steps" => written(&input["steps"])
                .map_or_else(|| work::todos(&input["steps"]), |steps| work::todos(&steps)),
            _ => Vec::new(),
        };
        let doing = todos.iter().find(|todo| todo.progress == Progress::Doing);
        Self {
            id: id.to_owned(),
            name: named(name),
            detail: match doing.or(todos.last()) {
                Some(todo) => todo.text.clone(),
                None if name == "mcp__lattice__board" => {
                    let said = input["title"].as_str().or(input["action"].as_str());
                    said.unwrap_or_default().to_owned()
                }
                None => detail(input),
            },
            todos,
            findings: (name == "ReportFindings")
                .then(|| findings(input))
                .flatten(),
            ..Self::default()
        }
    }

    pub fn is_helper(&self) -> bool {
        HELPERS.contains(&self.name.as_str())
    }

    pub fn background(&self) -> Option<&Background> {
        self.outcome.as_ref()?.background.as_ref()
    }

    pub fn is_in_background(&self) -> bool {
        self.background().is_some_and(|task| task.is_running)
    }

    pub fn settle(&mut self, settled: &Settled) {
        let Some(outcome) = &mut self.outcome else {
            return;
        };
        let task = outcome.background.as_mut();
        if let Some(task) = task.filter(|task| task.is_running) {
            task.is_running = false;
            outcome.ending = settled.ending;
            outcome.summary = None;
            outcome.at_ms = settled.at_ms;
            outcome.took_ms = settled
                .at_ms
                .zip(self.at_ms)
                .map(|(ended, started)| ended.saturating_sub(started));
        }
    }

    pub fn line(&self) -> String {
        if self.detail.is_empty() || self.detail.starts_with('{') {
            self.name.clone()
        } else {
            format!("{}: {}", self.name, self.detail)
        }
    }

    pub fn print(&mut self, piece: &str) {
        self.printed.push_str(&plain(piece));
        if self.printed.len() > 2 * PRINTED_BYTES {
            let cut = self
                .printed
                .floor_char_boundary(self.printed.len() - PRINTED_BYTES);
            self.printed.drain(..cut);
        }
    }

    pub fn learn(&mut self, newer: Self) {
        if !newer.name.is_empty() {
            self.name = newer.name;
        }
        if !newer.detail.is_empty() {
            self.detail = newer.detail;
        }
        if !newer.changes.is_empty() {
            self.changes = newer.changes;
        }
        if !newer.printed.is_empty() {
            self.printed = newer.printed;
        }
        self.findings = newer.findings.or(self.findings.take());
        if !newer.todos.is_empty() {
            self.todos = newer.todos;
        }
        self.at_ms = self.at_ms.or(newer.at_ms);
        if let Some(outcome) = newer.outcome {
            self.end(outcome);
        }
    }

    pub fn end(&mut self, mut outcome: Outcome) {
        let stays = |known: &Outcome| known.is_final || outcome.raw;
        if self.outcome.as_ref().is_some_and(stays) {
            return;
        }
        let known = self.background().cloned();
        if outcome.background.is_some() {
            outcome.whole = None;
            if self.printed.is_empty() {
                self.printed = std::mem::take(&mut outcome.output);
            }
        } else {
            if outcome.output.is_empty() {
                outcome = outcome.printed(&self.printed);
            }
            self.printed.clear();
            outcome.background = known.map(|known| Background {
                is_running: false,
                ..known
            });
        }
        if !outcome.changes.is_empty() {
            self.changes = std::mem::take(&mut outcome.changes);
        }
        if outcome.took_ms.is_none() {
            outcome.took_ms = outcome
                .at_ms
                .zip(self.at_ms)
                .map(|(ended, started)| ended.saturating_sub(started))
                .or(self.outcome.as_ref().and_then(|known| known.took_ms));
        }
        self.outcome = Some(outcome);
    }

    pub fn started(&self) -> Option<(Agent, u64)> {
        let outcome = self.outcome.as_ref()?;
        let is_it = self.name.ends_with(STARTS_ONE) && outcome.ending == Ending::Done;
        is_it.then(|| started_in(&outcome.output)).flatten()
    }

    pub fn stands_alone(&self) -> bool {
        self.findings.is_some()
            || self.started().is_some()
            || self.name == MAKES_A_PICTURE
                && matches!(&self.outcome, Some(outcome) if !outcome.pictures.is_empty())
    }

    pub fn ending(&self) -> Option<Ending> {
        self.outcome.as_ref().map(|outcome| outcome.ending)
    }

    pub fn lines(&self) -> (usize, usize) {
        self.changes.iter().fold((0, 0), |(added, removed), one| {
            (added + one.added, removed + one.removed)
        })
    }
}

impl Change {
    pub fn new(path: &str, did: Did) -> Self {
        let (made, parts) = match did {
            Did::Changed(parts) => (false, parts),
            Did::Made(_) | Did::Wrote => (true, Vec::new()),
            Did::Replaced { .. } => (false, Vec::new()),
            Did::Deleted(text) => (false, whole(&text, Kind::Removed)),
        };
        Self {
            path: path.to_owned(),
            made,
            parts,
            ..Self::default()
        }
        .counted()
    }

    pub fn made(path: &str, text: &str) -> Self {
        Self {
            path: path.to_owned(),
            made: true,
            parts: whole(text, Kind::Added),
            ..Self::default()
        }
        .counted()
    }

    fn counted(mut self) -> Self {
        let of = |kind| {
            let lines = self.parts.iter().flat_map(|part| &part.lines);
            lines.filter(|line| line.kind == kind).count()
        };
        (self.added, self.removed) = (of(Kind::Added), of(Kind::Removed));
        let mut room = CHANGED_LINES;
        for part in &mut self.parts {
            let kept = part.lines.len().min(room);
            self.left_out += part.lines.len() - kept;
            part.lines.truncate(kept);
            room -= kept;
        }
        self.parts.retain(|part| !part.lines.is_empty());
        self
    }
}

fn whole(text: &str, kind: Kind) -> Vec<Part> {
    vec![Part {
        at: 0,
        lines: text
            .lines()
            .map(|line| Line {
                kind,
                text: line.to_owned(),
                unended: false,
            })
            .collect(),
    }]
}

pub fn named(name: &str) -> String {
    match name
        .strip_prefix("mcp__")
        .and_then(|name| name.split_once("__"))
    {
        Some((server, tool)) => format!("{server}: {tool}"),
        None => name.to_owned(),
    }
}

fn written(value: &Value) -> Option<Value> {
    serde_json::from_str(value.as_str()?).ok()
}

pub fn detail(input: &Value) -> String {
    let parsed = written(input);
    let input = parsed.as_ref().unwrap_or(input);
    let questions = written(&input["questions"]);
    let questions = questions.as_ref().unwrap_or(&input["questions"]);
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
    .or(questions[0]["question"].as_str())
    .or(input.as_str())
    .map_or_else(
        || match input {
            Value::Object(fields) if fields.is_empty() => String::new(),
            Value::Null => String::new(),
            other => other.to_string(),
        },
        str::to_owned,
    );
    detail
        .trim_matches('"')
        .chars()
        .take(DETAIL_CHARS)
        .collect()
}

fn bare(text: &str) -> &str {
    text.trim_end().trim_start_matches(['\r', '\n'])
}

fn output(text: &str) -> (String, usize) {
    let text = bare(text);
    let letters = text.chars().count();
    if letters <= OUTPUT_START + OUTPUT_END {
        return (text.to_owned(), 0);
    }
    let at = |letter: usize| {
        text.char_indices()
            .nth(letter)
            .map_or(text.len(), |(at, _)| at)
    };
    let start = &text[..at(OUTPUT_START)];
    let start = &start[..start.rfind('\n').unwrap_or(start.len())];
    let end = &text[at(letters - OUTPUT_END)..];
    let end = &end[end.find('\n').map_or(0, |line| line + 1)..];
    let kept = start.lines().count() + end.lines().count();
    let left_out = text.lines().count().saturating_sub(kept);
    let gap = if left_out > 0 {
        format!("{left_out} lines left out")
    } else {
        "the middle is left out".to_owned()
    };
    (format!("{start}\n… {gap} …\n{end}"), left_out)
}

fn texts(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

pub fn picture(block: &Value) -> Option<Picture> {
    let data = match block["type"].as_str()? {
        "image" => block["source"]["data"].as_str().or(block["data"].as_str()),
        "input_image" => {
            let (_, data) = block["image_url"].as_str()?.split_once(";base64,")?;
            Some(data)
        }
        _ => None,
    };
    data.and_then(decoded)
}

fn decoded(data: &str) -> Option<Picture> {
    let fits = !data.is_empty() && data.len() < LARGEST_PICTURE;
    fits.then(|| base64::decode(data))?.map(Arc::new)
}

fn pictures(content: &Value) -> Vec<Picture> {
    let blocks = text::each(content);
    blocks.filter_map(picture).collect()
}

fn count(number: u64, one: &str) -> String {
    if number == 1 {
        format!("1 {one}")
    } else {
        format!("{number} {one}s")
    }
}

pub fn claude(line: &Value, block: &Value, alone: bool) -> Outcome {
    let nothing = Value::Null;
    let result = if alone {
        &line["toolUseResult"]
    } else {
        &nothing
    };
    let said = texts(&block["content"]);
    let failed = block["is_error"] == true;
    let refused = failed
        && (result.as_str() == Some("User rejected tool use")
            || said.starts_with("The user doesn't want to proceed")
            || said.starts_with(REFUSED)
            || said.starts_with("Permission to use")
            || said.starts_with("Permission for this action was denied"));
    let code = failed.then(|| {
        let after = said.split_once("Exit code ")?.1;
        after.split_whitespace().next()?.parse().ok()
    });
    let mut changes = text::each(&result["bashEditDiff"]["files"])
        .filter_map(|file| {
            Some(Change::new(
                file["filePath"].as_str()?,
                hunks(&file["hunks"]),
            ))
        })
        .collect::<Vec<_>>();
    if let Some(path) = result["filePath"].as_str()
        && result["structuredPatch"].is_array()
    {
        changes.push(match result["content"].as_str() {
            Some(text) if result["type"] == "create" => Change::made(path, text),
            _ => Change::new(path, hunks(&result["structuredPatch"])),
        });
    }
    let printed = [&result["stdout"], &result["stderr"]]
        .into_iter()
        .filter_map(|part| Some(part.as_str()?.trim_end()))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    let edited = changes.iter().any(|change| !change.parts.is_empty()) && printed.is_empty();
    let background = ["backgroundTaskId", "taskId", "agentId"]
        .iter()
        .find_map(|name| result[name].as_str())
        .filter(|_| {
            result["backgroundTaskId"].is_string()
                || result["isAsync"] == true
                || result["persistent"].is_boolean()
        })
        .map(|id| {
            let log = result["backgroundOutputPath"].as_str();
            Background::new(id, log.map(PathBuf::from))
        });
    let shown = match (failed || printed.is_empty(), edited) {
        (_, true) => String::new(),
        (true, _) if background.is_some() => String::new(),
        (true, false) => said,
        (false, false) => printed.join("\n"),
    };
    let summary = if let Some(lines) = result["file"]["numLines"].as_u64() {
        Some(count(lines, "line"))
    } else if let Some(files) = result["numFiles"].as_u64().filter(|files| *files > 0) {
        Some(count(files, "file"))
    } else if let Some(lines) = result["numLines"].as_u64() {
        Some(count(lines, "line"))
    } else {
        result["totalToolUseCount"]
            .as_u64()
            .map(|steps| count(steps, "step"))
    };
    Outcome {
        ending: if refused {
            Ending::Refused
        } else if result["interrupted"] == true {
            Ending::Stopped
        } else if failed {
            Ending::Failed
        } else {
            Ending::Done
        },
        code: code.flatten(),
        took_ms: result["totalDurationMs"].as_u64(),
        at_ms: text::at_ms(line),
        summary,
        changes,
        pictures: pictures(&block["content"]),
        background,
        ..Outcome::default()
    }
    .printed(&shown)
}

fn hunks(patch: &Value) -> Did {
    let parts = text::each(patch);
    Did::Changed(parts.map(edits::part).collect())
}

pub fn codex_output(line: &Value) -> Outcome {
    let output = &line["payload"]["output"];
    let parsed = written(output).unwrap_or_default();
    let code = parsed["metadata"]["exit_code"].as_i64();
    let said = parsed["output"]
        .as_str()
        .map_or_else(|| texts(output), str::to_owned);
    let (head, said) = match said.split_once("\nOutput:\n") {
        Some((head, said)) if head.starts_with("Chunk ID: ") => (head, said),
        _ => ("", said.as_str()),
    };
    Outcome {
        ending: if code.is_some_and(|code| code != 0) {
            Ending::Failed
        } else {
            Ending::Done
        },
        code: code.filter(|code| *code != 0),
        at_ms: text::at_ms(line),
        background: head
            .split_once("\nProcess running with session ID ")
            .and_then(|(_, id)| Some(Background::new(id.split_whitespace().next()?, None))),
        raw: true,
        ..Outcome::default()
    }
    .printed(said)
}

fn first<'a>(item: &'a Value, names: [&str; 2]) -> &'a Value {
    names
        .into_iter()
        .map(|name| &item[name])
        .find(|value| !value.is_null())
        .unwrap_or(&Value::Null)
}

fn asked(item: &Value) -> (String, String) {
    let actions = first(item, ["parsed_cmd", "commandActions"]);
    let actions = actions.as_array().map(Vec::as_slice).unwrap_or_default();
    let commands = actions
        .iter()
        .filter_map(|action| first(action, ["cmd", "command"]).as_str())
        .collect::<Vec<_>>();
    let whole = match &item["command"] {
        Value::Array(parts) => parts.last().and_then(Value::as_str),
        command => command.as_str(),
    };
    let only = |kinds: &[&str]| {
        !actions.is_empty()
            && actions.iter().all(|action| {
                let kind = text::of(&action["type"]);
                kinds.contains(&kind)
            })
    };
    let name = if only(&["read"]) {
        "Read"
    } else if only(&["read", "search", "list_files", "listFiles"]) {
        "Search"
    } else {
        "Shell"
    };
    let detail = if commands.is_empty() {
        whole.unwrap_or_default().to_owned()
    } else {
        commands.join("; ")
    };
    (name.to_owned(), detail)
}

fn codex_change(path: &str, change: &Value) -> Option<Change> {
    let kind = match &change["kind"] {
        Value::Null => change,
        kind => kind,
    };
    let text = |name| change[name].as_str().or(change["diff"].as_str());
    let path = kind["move_path"].as_str().unwrap_or(path);
    Some(match kind["type"].as_str()? {
        "add" => Change::made(path, text("content")?),
        "delete" => Change::new(path, Did::Deleted(text("content")?.to_owned())),
        _ => Change::new(path, Did::Changed(codex_parts(text("unified_diff")?))),
    })
}

pub fn codex_parts(diff: &str) -> Vec<Part> {
    let moved = diff.find("\n\nMoved to: ").unwrap_or(diff.len());
    edits::parts(&diff[..moved])
}

pub fn codex_task(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or_default();
    let words = name.replace('_', " ");
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

pub fn codex_item(item: &Value) -> Option<Step> {
    let kind = item["type"].as_str()?;
    let kind = kind[..1].to_uppercase() + &kind[1..];
    let ending = match item["status"].as_str() {
        Some("failed") => Ending::Failed,
        Some("declined") => Ending::Refused,
        Some("interrupted") => Ending::Stopped,
        _ => Ending::Done,
    };
    let is_running = matches!(item["status"].as_str(), Some("inProgress" | "in_progress"));
    let took_ms = first(item, ["durationMs", "duration_ms"])
        .as_u64()
        .or_else(|| {
            let took = &item["duration"];
            Some(took["secs"].as_u64()? * 1000 + took["nanos"].as_u64()? / 1_000_000)
        });
    let said = |text: &str| {
        Outcome {
            ending,
            took_ms,
            ..Outcome::default()
        }
        .printed(text)
    };
    let (name, detail, outcome) = match kind.as_str() {
        "CommandExecution" => {
            let (name, detail) = asked(item);
            let printed = first(item, ["aggregated_output", "aggregatedOutput"]);
            let code = first(item, ["exit_code", "exitCode"]).as_i64();
            let outcome = Outcome {
                code: code.filter(|code| *code != 0),
                ..said(text::of(printed))
            };
            (name, detail, outcome)
        }
        "FileChange" => {
            let mut changes = match &item["changes"] {
                Value::Object(changes) => changes
                    .iter()
                    .filter_map(|(path, change)| codex_change(path, change))
                    .collect::<Vec<_>>(),
                changes => text::each(changes)
                    .filter_map(|change| codex_change(change["path"].as_str()?, change))
                    .collect(),
            };
            changes.sort_by(|one, other| one.path.cmp(&other.path));
            let paths = changes.iter().map(|change| change.path.clone());
            let detail = paths.collect::<Vec<_>>().join(", ");
            let outcome = Outcome {
                changes,
                ..said(text::of(&item["stderr"]))
            };
            ("Edit".to_owned(), detail, outcome)
        }
        "McpToolCall" => {
            let result = &item["result"]["content"];
            let problem = item["error"]["message"].as_str();
            let outcome = Outcome {
                pictures: pictures(result),
                ..said(problem.unwrap_or(&texts(result)))
            };
            let name = format!("{}: {}", text::of(&item["server"]), text::of(&item["tool"]));
            (name, self::detail(&item["arguments"]), outcome)
        }
        "WebSearch" => ("Web search".to_owned(), self::detail(item), said("")),
        "ImageView" => ("Look at an image".to_owned(), path_of(item), said("")),
        "ImageGeneration" => {
            let outcome = Outcome {
                pictures: item["result"]
                    .as_str()
                    .and_then(decoded)
                    .into_iter()
                    .collect(),
                ..said("")
            };
            (MAKES_A_PICTURE.to_owned(), path_of(item), outcome)
        }
        "Extension" => match item["kind"].as_str()? {
            "web.search" => ("Web search".to_owned(), self::detail(item), said("")),
            "clock.sleep" => return None,
            other => (other.to_owned(), self::detail(item), said("")),
        },
        "SubAgentActivity" => {
            let path = first(item, ["agent_path", "agentPath"]);
            if item["kind"] != "started" {
                return None;
            }
            ("Subagent".to_owned(), codex_task(text::of(path)), said(""))
        }
        "CollabAgentToolCall" => (
            "Subagent".to_owned(),
            ["prompt", "tool"]
                .iter()
                .find_map(|key| item[key].as_str())
                .unwrap_or_default()
                .to_owned(),
            said(""),
        ),
        "DynamicToolCall" => (
            named(item["tool"].as_str()?),
            self::detail(&item["arguments"]),
            said(""),
        ),
        _ => return None,
    };
    let mut step = Step {
        id: text::of(&item["id"]).to_owned(),
        name,
        detail: detail.chars().take(DETAIL_CHARS).collect(),
        ..Step::default()
    };
    if is_running {
        step.changes = outcome.changes;
    } else {
        step.end(outcome);
    }
    Some(step)
}

fn path_of(item: &Value) -> String {
    ["path", "savedPath", "saved_path"]
        .iter()
        .find_map(|key| item[key].as_str())
        .map(|path| match text::path_from_uri(path) {
            Some(path) => path.display().to_string(),
            None => path.to_owned(),
        })
        .unwrap_or_default()
}

fn given(call: &Value, name: &str) -> Value {
    let value = &call["args"][name];
    let path = call["args"]["Path"].as_str();
    let is_plain = path.is_some_and(|path| !path.starts_with('"'));
    written(value)
        .filter(|_| !is_plain)
        .unwrap_or_else(|| value.clone())
}

pub fn argument(call: &Value, name: &str) -> Option<String> {
    match given(call, name) {
        Value::Null => None,
        Value::String(text) => Some(text),
        value => Some(value.to_string()),
    }
}

pub fn swapped(call: &Value) -> Vec<(String, String)> {
    let edits = match given(call, "Edits") {
        Value::Array(edits) => edits,
        _ => vec![serde_json::json!({
            "Target": given(call, "Target"),
            "Replacement": given(call, "Replacement"),
        })],
    };
    let sides = edits.iter().map(|edit| {
        let side = |name: &str| text::of(&edit[name]).to_owned();
        (side("Target"), side("Replacement"))
    });
    sides.collect()
}

pub fn swaps(call: &Value) -> Vec<Part> {
    let ended = |text: &str| format!("{}\n", text.trim_end_matches('\n'));
    swapped(call)
        .iter()
        .flat_map(|(old, new)| edits::swapped(&ended(old), &ended(new)))
        .collect()
}

pub fn antigravity(call: &Value, id: u64) -> Step {
    let changes = argument(call, "Path").and_then(|path| match call["name"].as_str()? {
        "write_file" => Some(Change::made(&path, &argument(call, "Content")?)),
        "edit_file" => Some(Change::new(&path, Did::Changed(swaps(call)))),
        _ => None,
    });
    let args = call["args"].as_object().into_iter().flatten();
    let args = args
        .map(|(name, _)| {
            let value = argument(call, name).map_or(Value::Null, Value::String);
            (name.clone(), value)
        })
        .collect();
    Step {
        changes: changes.into_iter().collect(),
        ..Step::new(
            &id.to_string(),
            call["name"].as_str().unwrap_or("Tool"),
            &Value::Object(args),
        )
    }
}

pub fn antigravity_output(line: &Value) -> Outcome {
    let mut said = text::of(&line["content"]);
    let mut at = |name: &str| {
        let (first, rest) = said.split_once('\n').unwrap_or((said, ""));
        let when = first.strip_prefix(name)?;
        said = rest;
        text::iso_ms(when.trim())
    };
    let (started, ended) = (at("Created At:"), at("Completed At:"));
    let first = said.trim_start().lines().next().unwrap_or_default();
    let code = line["exit_code"].as_i64().filter(|code| *code != 0);
    let background = work::antigravity_background(said);
    let said = match &background {
        Some(_) => said.split_once("Log output:").map_or("", |(_, said)| said),
        None => said,
    };
    Outcome {
        ending: match line["status"].as_str() {
            _ if first.contains("ser denied permission") => Ending::Refused,
            Some("CANCELED") => Ending::Stopped,
            Some("ERROR") => Ending::Failed,
            _ if code.is_some() => Ending::Failed,
            _ => Ending::Done,
        },
        code,
        took_ms: ended
            .zip(started)
            .map(|(ended, started)| ended.saturating_sub(started)),
        at_ms: ended,
        background,
        ..Outcome::default()
    }
    .printed(said)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn result(content: Value, more: Value) -> Outcome {
        let block = json!({"type":"tool_result","content":content,"is_error":more["error"]});
        claude(
            &json!({"timestamp":"1970-01-01T00:00:03Z","toolUseResult":more["result"]}),
            &block,
            true,
        )
    }

    #[test]
    fn a_command_keeps_what_it_printed_and_how_it_ended() {
        let passed = result(
            json!("one"),
            json!({"result":{"stdout":"\u{1b}[32mone\u{1b}[0m\n","stderr":"two","interrupted":false}}),
        );
        assert_eq!(
            (passed.ending, passed.output.as_str()),
            (Ending::Done, "one\ntwo")
        );
        let failed = result(
            json!("Error: Exit code 2\nls: no such file"),
            json!({"error":true,"result":"Error: Exit code 2\nls: no such file"}),
        );
        assert_eq!((failed.ending, failed.code), (Ending::Failed, Some(2)));
        assert!(failed.output.contains("no such file"));
        let refused = result(
            json!("The user doesn't want to proceed with this tool use."),
            json!({"error":true,"result":"User rejected tool use"}),
        );
        assert_eq!(refused.ending, Ending::Refused);
        let sent_back = result(
            json!(format!("{REFUSED} and said: Oil it")),
            json!({"error":true}),
        );
        assert_eq!(sent_back.ending, Ending::Refused);
        let blocked = result(
            json!("Permission for this action was denied by the Claude Code auto mode classifier."),
            json!({"error":true,"result":"Error: Permission for this action was denied"}),
        );
        assert_eq!(blocked.ending, Ending::Refused);
        let mut step = Step {
            at_ms: Some(1000),
            ..Step::new("a", "mcp__files__read", &json!({"path":"a"}))
        };
        step.end(passed);
        assert_eq!(step.name, "files: read");
        assert_eq!(step.outcome.unwrap().took_ms, Some(2000));
    }

    #[test]
    fn a_board_is_told_by_its_title() {
        for (input, told) in [
            (
                json!({"action": "show", "title": "Harvest", "parts": []}),
                "Harvest",
            ),
            (json!({"action": "remove"}), "remove"),
        ] {
            let step = Step::new("a", "mcp__lattice__board", &input);
            assert_eq!(
                (step.name.as_str(), &*step.detail),
                ("lattice: board", told)
            );
        }
    }

    #[test]
    fn an_edit_shows_its_lines_instead_of_the_tools_words() {
        let changed = result(
            json!("The file a.rs has been updated."),
            json!({"result":{"filePath":"a.rs","structuredPatch":[{"oldStart":4,"newStart":4,
                "lines":[" same","-old","+new","+more"]}]}}),
        );
        assert_eq!(changed.output, "");
        let change = &changed.changes[0];
        assert_eq!((change.added, change.removed, change.made), (2, 1, false));
        assert_eq!(change.parts[0].at, 3);
        let made = result(
            json!("File created"),
            json!({"result":{"type":"create","filePath":"b.rs","content":"one\ntwo\n","structuredPatch":[]}}),
        );
        assert_eq!((made.changes[0].added, made.changes[0].made), (2, true));
        let long = Change::made("c.rs", &"line\n".repeat(CHANGED_LINES + 5));
        assert_eq!((long.added, long.left_out), (CHANGED_LINES + 5, 5));
    }

    #[test]
    fn a_long_output_keeps_its_start_and_its_end() {
        let text = (0..9000)
            .map(|line| format!("line {line}\n"))
            .collect::<String>();
        let (kept, left_out) = output(&text);
        assert!(kept.starts_with("line 0\n") && kept.ends_with("line 8999"));
        assert!(kept.contains(&format!("… {left_out} lines left out …")));
        assert_eq!(kept.lines().count() - 1 + left_out, 9000);
        let (kept, left_out) = output(&"a".repeat(20_001));
        assert!(left_out == 0 && kept.contains("… the middle is left out …"));
        assert_eq!(output("short\n"), ("short".to_owned(), 0));
        let whole = |text: &str| Outcome::default().printed(text).whole;
        assert_eq!(whole(&text).as_deref(), Some(text.as_str()));
        assert_eq!(whole("\nshort\n"), None);
    }

    #[test]
    fn codex_steps_read_the_same_from_its_file_and_its_connection() {
        let saved = codex_item(
            &json!({"type":"CommandExecution","id":"exec-1","command":["pwsh","-Command","dir"],
            "parsed_cmd":[{"type":"unknown","cmd":"dir"}],"status":"failed","aggregated_output":"no\r\n",
            "exit_code":1,"duration":{"secs":1,"nanos":500_000_000}}),
        );
        let told = codex_item(
            &json!({"type":"commandExecution","id":"exec-1","command":"\"pwsh\" -Command dir",
            "commandActions":[{"type":"unknown","command":"dir"}],"status":"failed","aggregatedOutput":"no\r\n",
            "exitCode":1,"durationMs":1500}),
        );
        assert_eq!(saved, told);
        let step = saved.unwrap();
        assert_eq!((step.name.as_str(), step.detail.as_str()), ("Shell", "dir"));
        assert_eq!(step.outcome.as_ref().unwrap().code, Some(1));
        let running = codex_item(&json!({"type":"fileChange","id":"exec-2","status":"inProgress",
            "changes":[{"path":"a.txt","kind":{"type":"update"},"diff":"@@ -1,2 +1,2 @@\n one\n-two\n+TWO\n"}]}))
        .unwrap();
        assert_eq!((running.lines(), running.outcome), ((1, 1), None));
        let saved = codex_item(
            &json!({"type":"FileChange","id":"exec-2","status":"completed",
            "changes":{"a.txt":{"type":"add","content":"one\ntwo\n"}}}),
        )
        .unwrap();
        assert_eq!((saved.lines(), saved.changes[0].made), ((2, 0), true));
    }

    #[test]
    fn antigravity_steps_show_the_text_they_replaced() {
        let step = antigravity(
            &json!({"name":"edit_file","args":{"Path":"\"C:\\\\a.txt\"","Target":"\"one\\ntwo\"","Replacement":"\"one\\nTWO\""}}),
            7,
        );
        assert_eq!((step.id.as_str(), step.detail.as_str()), ("7", r"C:\a.txt"));
        assert_eq!(step.lines(), (1, 1));
        let several = antigravity(
            &json!({"name":"edit_file","args":{"Path":r"C:\a.txt","Edits":[
                {"Target":"one","Replacement":"ONE"},{"Target":"two","Replacement":"two\nmore"}]}}),
            7,
        );
        assert_eq!(several.lines(), (2, 1));
        let plain = antigravity(
            &json!({"name":"write_file","args":{"Path":"a.json","Content":"{\n\"a\": 1\n}"}}),
            7,
        );
        assert_eq!(plain.lines(), (3, 0));
        let told = antigravity_output(&json!({"status":"CANCELED",
            "content":"Created At: 1970-01-01T00:00:01Z\nCompleted At: 1970-01-01T00:00:03Z\nStep was canceled"}));
        assert_eq!(
            (told.ending, told.took_ms, told.output.as_str()),
            (Ending::Stopped, Some(2000), "Step was canceled")
        );
        let asked = antigravity(
            &json!({"name":"ask_question","args":{"questions":"[{\"question\":\"A \\u0026 B?\", \"options\":[\"Yes\"]}]"}}),
            8,
        );
        assert!(asked.detail.contains("A & B?") && !asked.detail.contains(", "));
        let refused =
            json!({"status":"ERROR","content":"User denied permission to run command:\ndir"});
        assert_eq!(antigravity_output(&refused).ending, Ending::Refused);
        let failed = json!({"status":"DONE","exit_code":1,"content":"Command exited with code 1."});
        let failed = antigravity_output(&failed);
        assert_eq!((failed.ending, failed.code), (Ending::Failed, Some(1)));
    }

    #[test]
    fn a_picture_is_kept_with_its_step() {
        let seen = result(
            json!([{"type":"image","source":{"type":"base64","media_type":"image/png","data":"aGk="}}]),
            json!({"result":{"type":"image"}}),
        );
        assert_eq!(*seen.pictures[0], b"hi");
    }
}
