use super::rpc::{Out, Protocol};
use super::{
    Answer, Asked, Command, Event, Model, Offer, Offers, Sandbox, Status, list, offer, picked,
    questions, refused, text, told_apart, unnamed,
};
use crate::agents::edits::Kind;
use crate::agents::proposal;
use crate::agents::steps::{self, Ending, Step};
use crate::agents::{Agent, options, prompts, work};
use crate::risk;
use crate::standing::Doing;
use crate::tools;
use crate::wsl;
use beacon_core::PermissionKind;
use regex::{Captures, Regex};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::mem;
use std::path::{Path, PathBuf};

struct Mode {
    key: &'static str,
    profile: &'static str,
    sandbox: &'static str,
    approval: &'static str,
    reviewer: &'static str,
}

const MODES: [Mode; 4] = [
    Mode {
        key: "read-only",
        profile: ":read-only",
        sandbox: "readOnly",
        approval: "on-request",
        reviewer: "user",
    },
    Mode {
        key: "workspace-write",
        profile: ":workspace",
        sandbox: "workspaceWrite",
        approval: "on-request",
        reviewer: "user",
    },
    Mode {
        key: "approve-for-me",
        profile: ":workspace",
        sandbox: "workspaceWrite",
        approval: "on-request",
        reviewer: "auto_review",
    },
    Mode {
        key: "skip",
        profile: ":danger-full-access",
        sandbox: "dangerFullAccess",
        approval: "never",
        reviewer: "user",
    },
];
const PLAN: &str = "plan";
const PROMPTS: &str = "prompts:";
const COMMANDS: [(&str, &str); 5] = [
    (
        "compact",
        "Summarises the conversation to free up context space",
    ),
    (
        "review",
        "Reviews uncommitted changes by default. For another scope, add branch main, commit 1a2b3c4 or your own instructions",
    ),
    ("init", "Creates an AGENTS.md project guide"),
    ("rename", "Renames the session using the name you enter"),
    ("stop", "Stops background commands"),
];
const FIRST_GUIDE: &str = "Write AGENTS.md in this folder: what someone who has never seen this project must know before changing it. Read the code, the build files and the existing documentation first. Cover how the project is laid out, the exact commands that build, run, test and lint it, the conventions its code really follows, and what is easy to get wrong. Keep it short and about this project only, and leave out what you could not find in it.";

enum Asking {
    Hello,
    Account,
    Resume,
    Models,
    Skills,
    Background(Option<String>),
    Sandbox,
    Setup,
    Message(Option<String>),
    Order {
        id: String,
        begins: bool,
        stops: Vec<String>,
    },
    Change,
    StopTask(String),
    Retry(String, Value),
}

pub(super) enum Reply {
    Choice {
        allow: Value,
        lasting: Vec<(String, String, Value)>,
        deny: Value,
        stop: Value,
    },
    Questions(Vec<(String, String)>),
    Form(Map<String, Value>),
    Later(Vec<String>),
    Plan,
}

pub(super) type Request = (String, Value, Option<String>, Reply);

#[derive(Default)]
pub struct Codex {
    id: String,
    place: PathBuf,
    folder: String,
    prompts: PathBuf,
    on_windows: bool,
    now: Status,
    wants: Option<Status>,
    is_ready: bool,
    asked: HashMap<u64, Asking>,
    open: HashMap<String, (Value, Reply)>,
    models: Vec<Value>,
    skills: Option<Vec<(String, String)>>,
    later: VecDeque<Command>,
    background: usize,
    running: Vec<(String, String)>,
    helpers: HashMap<String, String>,
    stopped: HashSet<String>,
    ends: HashMap<String, Step>,
    commands: HashSet<String>,
    denied: HashMap<String, Value>,
    turn: Option<String>,
    is_busy: bool,
    is_stopping: bool,
    over: Option<(Value, Ending)>,
    text: Option<String>,
    files: HashMap<String, Value>,
    plan: Option<String>,
    said: Option<String>,
    is_retrying: bool,
    tells: Option<Doing>,
}

pub fn models(said: &Value) -> Vec<Model> {
    list(&said["data"])
        .filter(|model| model["hidden"] != true)
        .map(|model| Model {
            key: text(&model["id"]),
            name: text(&model["displayName"]),
            about: text(&model["description"]),
            efforts: list(&model["supportedReasoningEfforts"])
                .map(|effort| text(&effort["reasoningEffort"]))
                .collect(),
            speeds: list(&model["serviceTiers"])
                .map(|tier| (text(&tier["id"]), text(&tier["name"])))
                .collect(),
            ..Model::default()
        })
        .collect()
}

fn settings(said: &Value) -> Status {
    let sandbox = match &said["sandbox"] {
        Value::Null => &said["sandboxPolicy"],
        sandbox => sandbox,
    };
    let mode = MODES.iter().find(|mode| {
        sandbox["type"] == mode.sandbox
            && said["approvalPolicy"] == mode.approval
            && (mode.approval == "never" || said["approvalsReviewer"] == mode.reviewer)
    });
    let mode = if said["collaborationMode"]["mode"] == PLAN {
        PLAN
    } else {
        mode.map_or("custom", |mode| mode.key)
    };
    Status {
        model: said["model"].as_str().map(str::to_owned),
        effort: said["reasoningEffort"]
            .as_str()
            .or(said["effort"].as_str())
            .map(str::to_owned),
        speed: Some(text(&said["serviceTier"])),
        mode: Some(mode.to_owned()),
        ..Status::default()
    }
}

pub(super) fn hello() -> Value {
    json!({
        "clientInfo": {
            "name": "lattice",
            "title": "Lattice",
            "version": env!("CARGO_PKG_VERSION"),
        },
        "capabilities": {"experimentalApi": true},
    })
}

pub(super) fn complaint(error: &Value) -> String {
    let said = text(&error["message"]);
    let inner = serde_json::from_str::<Value>(&said).unwrap_or_default();
    let said = inner["error"]["message"].as_str().unwrap_or(&said);
    match error["additionalDetails"].as_str() {
        Some(more) => format!("{said}: {more}"),
        None => said.to_owned(),
    }
}

fn doing_after(error: &Value, retries: bool) -> Option<Doing> {
    let said = text(&error["message"]);
    if retries {
        let count = said.split_whitespace().last();
        let count = count.and_then(|count| count.split_once('/'));
        let count = count.and_then(|(at, of)| Some((at.parse().ok()?, of.parse().ok()?)));
        return Some(Doing::Retrying(count));
    }
    let info = &error["codexErrorInfo"];
    let kind = info.as_object().and_then(|info| info.keys().next());
    Some(match kind.map(String::as_str).or(info.as_str()) {
        Some("usageLimitExceeded") => Doing::LimitReached(None),
        Some("contextWindowExceeded") => Doing::Full,
        Some("unauthorized") => Doing::SignIn,
        Some(
            "httpConnectionFailed"
            | "responseStreamConnectionFailed"
            | "responseStreamDisconnected",
        ) => Doing::Disconnected,
        Some("serverOverloaded") => Doing::Failed(Some("Model overloaded")),
        Some("internalServerError") => Doing::Failed(Some("Server error")),
        _ => return None,
    })
}

fn snake(name: &str) -> String {
    let letters = name.chars().flat_map(|letter| {
        let gap = letter.is_ascii_uppercase().then_some('_');
        gap.into_iter().chain([letter.to_ascii_lowercase()])
    });
    letters.collect()
}

fn in_snake_case(name: &str, value: &Value) -> Value {
    match value {
        Value::Object(fields) => fields
            .iter()
            .map(|(name, field)| (snake(name), in_snake_case(name, field)))
            .collect(),
        Value::Array(items) => items.iter().map(|item| in_snake_case(name, item)).collect(),
        Value::String(word) if ["type", "source", "protocol"].contains(&name) => snake(word).into(),
        other => other.clone(),
    }
}

fn given(answers: &Map<String, Value>, question: &str) -> String {
    answers.get(question).map(text).unwrap_or_default()
}

fn decision(lasting: Vec<(String, String, Value)>) -> Reply {
    Reply::Choice {
        allow: json!({"decision": "accept"}),
        lasting,
        deny: json!({"decision": "decline"}),
        stop: json!({"decision": "cancel"}),
    }
}

fn command(params: &Value) -> Request {
    let whole = params["command"].as_str().unwrap_or_default();
    let script = [" -Command '", " -lc '"]
        .iter()
        .find_map(|call| whole.split_once(call)?.1.strip_suffix('\''))
        .filter(|script| !script.contains('\''));
    let shown = match params["commandActions"].as_array().map(Vec::as_slice) {
        Some([only]) if only["type"] == "unknown" => only["command"].as_str().unwrap_or(whole),
        _ => script.unwrap_or(whole),
    };
    let program = whole.split(" -").next().unwrap_or_default().to_lowercase();
    let reach = &params["networkApprovalContext"];
    let (tool, input) = if let Some(host) = reach["host"].as_str() {
        (
            "Network",
            json!({"host": host, "protocol": reach["protocol"], "command": shown}),
        )
    } else if program.contains("pwsh") || program.contains("powershell") {
        ("PowerShell", json!({"command": shown}))
    } else {
        ("Bash", json!({"command": shown}))
    };
    let lasting = list(&params["availableDecisions"]).filter_map(|decision| {
        let words = &decision["acceptWithExecpolicyAmendment"]["execpolicy_amendment"];
        let network = &decision["applyNetworkPolicyAmendment"]["network_policy_amendment"];
        let (key, label) = if decision == "acceptForSession" {
            ("session", "Allow for this session".to_owned())
        } else if words.is_array() {
            let words = list(words).filter_map(Value::as_str).collect::<Vec<_>>();
            (
                "always",
                if words.len() > 1 && words.last() == Some(&shown) {
                    "Always allow exact command".to_owned()
                } else {
                    format!("Always allow commands starting with {}", words.join(" "))
                },
            )
        } else if network["action"] == "allow" {
            let host = text(&network["host"]);
            ("host", format!("Always allow access to {host}"))
        } else {
            return None;
        };
        Some((key.to_owned(), label, json!({"decision": decision})))
    });
    let why = params["reason"].as_str().map(str::to_owned);
    (tool.to_owned(), input, why, decision(lasting.collect()))
}

fn permissions(params: &Value) -> Request {
    let wanted = params["permissions"].as_object().into_iter().flatten();
    let wanted = wanted
        .filter(|(_, value)| !value.is_null())
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect::<Map<_, _>>();
    let given = |scope: &str| json!({"permissions": wanted, "scope": scope});
    let denied = json!({"permissions": {}, "scope": "turn"});
    let reply = Reply::Choice {
        allow: given("turn"),
        lasting: vec![(
            "session".to_owned(),
            "Allow for this session".to_owned(),
            given("session"),
        )],
        deny: denied.clone(),
        stop: denied,
    };
    let why = params["reason"].as_str().map(str::to_owned);
    ("Permissions".to_owned(), Value::Object(wanted), why, reply)
}

fn asked_question(params: &Value) -> Request {
    let named =
        list(&params["questions"]).map(|one| (text(&one["question"]), text(&one["header"])));
    let told = told_apart(named);
    let asked = told.iter().zip(list(&params["questions"]));
    let asked = questions(asked.map(|(question, one)| {
        let options = list(&one["options"])
            .map(|option| (text(&option["label"]), text(&option["description"])));
        (
            question.clone(),
            text(&one["header"]),
            false,
            options.collect(),
        )
    }));
    let ids = list(&params["questions"]).map(|one| text(&one["id"]));
    let reply = Reply::Questions(told.into_iter().zip(ids).collect());
    ("AskUserQuestion".to_owned(), asked, None, reply)
}

fn choices(field: &Value) -> Vec<(String, Value)> {
    let of = match &field["items"] {
        Value::Null => field,
        items => items,
    };
    if field["type"] == "boolean" {
        return vec![
            ("Yes".to_owned(), true.into()),
            ("No".to_owned(), false.into()),
        ];
    }
    let named = list(&of["oneOf"]).chain(list(&of["anyOf"]));
    let named = named.map(|one| (text(&one["title"]), one["const"].clone()));
    let plain = list(&of["enum"]).enumerate().map(|(at, value)| {
        let name = of["enumNames"][at].as_str().or(value.as_str());
        (name.unwrap_or_default().to_owned(), value.clone())
    });
    named.chain(plain).collect()
}

fn asked_for<'a>(
    fields: impl Iterator<Item = (&'a String, &'a Value)>,
) -> Vec<(String, &'a String, &'a Value)> {
    let fields = fields.collect::<Vec<_>>();
    let told = told_apart(fields.iter().map(|(name, field)| {
        let title = field["title"].as_str().unwrap_or(name);
        let question = match field["description"].as_str() {
            Some(about) => format!("{title}: {about}"),
            None => title.to_owned(),
        };
        (question, name.to_string())
    }));
    let asked = told.into_iter().zip(fields);
    asked
        .map(|(question, (name, field))| (question, name, field))
        .collect()
}

fn filled(field: &Value, answer: &str) -> Value {
    let choices = choices(field);
    let chosen = |label: &str| {
        let known = choices.iter().find(|(name, _)| name == label);
        known.map_or_else(|| label.into(), |(_, value)| value.clone())
    };
    match field["type"].as_str() {
        Some("array") => {
            let (mut rest, mut values) = (answer, Vec::new());
            while !rest.is_empty() {
                let labels = choices.iter().map(|(label, _)| label.as_str());
                if let Some((at, more)) = picked(rest, labels) {
                    values.push(choices[at].1.clone());
                    rest = more;
                } else {
                    let (one, more) = rest.split_once(", ").unwrap_or((rest, ""));
                    values.push(one.into());
                    rest = more;
                }
            }
            values.into()
        }
        Some("number" | "integer") => {
            serde_json::from_str(answer).unwrap_or_else(|_| answer.into())
        }
        _ => chosen(answer),
    }
}

pub(super) fn filled_in<'a>(
    fields: impl Iterator<Item = (&'a String, &'a Value)>,
    answers: &Map<String, Value>,
) -> Value {
    let fields = asked_for(fields)
        .into_iter()
        .filter_map(|(question, name, field)| {
            let answer = answers.get(&question)?;
            Some((name.clone(), filled(field, &text(answer))))
        });
    Value::Object(fields.collect())
}

pub(super) fn form(params: &Value) -> Option<Request> {
    let server = text(&params["serverName"]);
    let message = text(&params["message"]);
    let meta = &params["_meta"];
    let fields = params["requestedSchema"]["properties"].as_object();
    let fields = fields.filter(|fields| !fields.is_empty());
    let (tool, input, why) = match (params["mode"].as_str()?, meta["tool_name"].as_str()) {
        ("form", Some(tool)) => (
            format!("mcp__{server}__{tool}"),
            meta["tool_params"].clone(),
            tools::why(&format!("mcp__{server}__{tool}"))
                .or(meta["tool_description"].as_str())
                .map(str::to_owned),
        ),
        ("form", None) if let Some(fields) = fields => {
            let mut asked = questions(asked_for(fields.iter()).into_iter().map(
                |(question, name, field)| {
                    let options = choices(field).into_iter();
                    (
                        question,
                        name.clone(),
                        field["type"] == "array",
                        options.map(|(label, _)| (label, String::new())).collect(),
                    )
                },
            ));
            let asks = asked["questions"].as_array_mut().into_iter().flatten();
            for (question, (name, field)) in asks.zip(fields) {
                let choices = choices(field);
                let label = |value: &Value| {
                    let known = choices.iter().find(|(_, known)| known == value);
                    match known {
                        Some((label, _)) => Some(label.clone()),
                        None if choices.is_empty() => Some(
                            value
                                .as_str()
                                .map_or_else(|| value.to_string(), str::to_owned),
                        ),
                        None => None,
                    }
                };
                let default = match &field["default"] {
                    Value::Null => Vec::new(),
                    Value::Array(values) => values.iter().filter_map(label).collect(),
                    value => label(value).into_iter().collect(),
                };
                let mut required = list(&params["requestedSchema"]["required"]);
                question["optional"] = (!required.any(|known| known == name)).into();
                question["fixed"] = (!choices.is_empty()).into();
                question["default"] = default.into();
            }
            asked["from"] = server.into();
            let reply = Reply::Form(fields.clone());
            return Some(("AskUserQuestion".to_owned(), asked, Some(message), reply));
        }
        ("form", None) => (server, Value::Null, Some(message)),
        ("url", _) => (server, json!({"url": params["url"]}), Some(message)),
        _ => return None,
    };
    let given =
        |persist: Value| json!({"action": "accept", "content": {}, "_meta": {"persist": persist}});
    let is_own = tools::why(&tool).is_some();
    let lasting = list(&meta["persist"]).filter_map(|persist| {
        let label = match persist.as_str()? {
            "session" => "Allow tool for this session",
            "always" if !is_own => "Always allow tool",
            _ => return None,
        };
        Some((text(persist), label.to_owned(), given(persist.clone())))
    });
    let reply = Reply::Choice {
        allow: json!({"action": "accept", "content": {}, "_meta": null}),
        lasting: lasting.collect(),
        deny: json!({"action": "decline", "content": null, "_meta": null}),
        stop: json!({"action": "cancel", "content": null, "_meta": null}),
    };
    Some((tool, input, why, reply))
}

fn sides(change: &Value) -> (String, String) {
    let diff = text(&change["diff"]);
    match change["kind"]["type"].as_str() {
        Some("add") => (String::new(), diff),
        Some("delete") => (diff, String::new()),
        _ => {
            let parts = steps::codex_parts(&diff);
            let without = |gone: Kind| {
                let parts = parts.iter().map(|part| {
                    let kept = part.lines.iter().filter(|line| line.kind != gone);
                    kept.map(|line| format!("{}\n", line.text)).collect()
                });
                parts.collect::<Vec<String>>().join("…\n")
            };
            (without(Kind::Added), without(Kind::Removed))
        }
    }
}

impl Codex {
    pub fn new(id: String, place: PathBuf, prompts: PathBuf) -> Self {
        Self {
            id,
            folder: wsl::shown(&place),
            place,
            prompts,
            ..Self::default()
        }
    }

    fn ask(&mut self, what: Asking, method: &str, params: Value, out: &mut Out) {
        self.asked.insert(out.ask(method, params), what);
    }

    fn ask_skills(&mut self, out: &mut Out) {
        let folder = json!({"cwds": [self.folder]});
        self.ask(Asking::Skills, "skills/list", folder, out);
    }

    fn ask_background(&mut self, stops: Option<String>, out: &mut Out) {
        let thread = json!({"threadId": self.id});
        self.ask(
            Asking::Background(stops),
            "thread/backgroundTerminals/list",
            thread,
            out,
        );
    }

    fn change(&self, wanted: &Status) -> Value {
        let mut params = json!({"threadId": self.id});
        for (name, value) in [("model", &wanted.model), ("effort", &wanted.effort)] {
            if let Some(value) = value {
                params[name] = value.as_str().into();
            }
        }
        if let Some(speed) = &wanted.speed {
            params["serviceTier"] = match speed.as_str() {
                "" => Value::Null,
                speed => speed.into(),
            };
        }
        if let Some(mode) = &wanted.mode {
            params["collaborationMode"] = json!({
                "mode": if mode == PLAN { PLAN } else { "default" },
                "settings": {
                    "model": wanted.model.as_ref().or(self.now.model.as_ref()),
                    "reasoning_effort": wanted.effort.as_ref().or(self.now.effort.as_ref()),
                    "developer_instructions": null,
                },
            });
            if let Some(mode) = MODES.iter().find(|known| known.key == mode) {
                params["permissions"] = mode.profile.into();
                params["approvalPolicy"] = mode.approval.into();
                params["approvalsReviewer"] = mode.reviewer.into();
            }
        }
        params
    }

    fn has(&self, mode: &str) -> bool {
        let now = self.now.mode.as_deref();
        if mode == "default" {
            now != Some(PLAN)
        } else {
            now == Some(mode)
        }
    }

    fn learn(&mut self, said: &Value) {
        self.now = settings(said);
        if self.now.effort.is_none() {
            self.now.effort = self.now.model.as_deref().and_then(|now| self.usual(now));
        }
    }

    fn model(&self, key: &str) -> Option<&Value> {
        self.models.iter().find(|model| model["id"] == key)
    }

    fn usual(&self, model: &str) -> Option<String> {
        let effort = &self.model(model)?["defaultReasoningEffort"];
        effort.as_str().map(str::to_owned)
    }

    fn effort_with(&self, model: &str) -> Option<String> {
        let mut efforts = list(&self.model(model)?["supportedReasoningEfforts"]);
        let now = self.now.effort.clone()?;
        if efforts.any(|effort| effort["reasoningEffort"] == now) {
            Some(now)
        } else {
            self.usual(model)
        }
    }

    fn answered(&mut self, what: Asking, message: &Value, out: &mut Out) {
        let result = &message["result"];
        if let Some(problem) = message["error"]["message"].as_str() {
            return self.refused(what, problem, out);
        }
        match what {
            Asking::Hello => {
                self.on_windows = result["platformOs"] == "windows";
                out.notify("initialized", json!({}));
                self.ask(Asking::Account, "account/read", json!({}), out);
            }
            Asking::Account
                if result["account"].is_null() && result["requiresOpenaiAuth"] == true =>
            {
                out.tell(Event::Gone(Some(
                    "Not signed in. Sign in from the terminal and open the session again"
                        .to_owned(),
                )));
            }
            Asking::Account => {
                let thread = json!({"threadId": self.id, "excludeTurns": true, "cwd": self.folder});
                self.ask(Asking::Resume, "thread/resume", thread, out);
            }
            Asking::Resume => self.ready(result, out),
            Asking::Models => {
                self.models = list(&result["data"]).cloned().collect();
                if self.now.effort.is_none() {
                    self.now.effort = self.now.model.as_deref().and_then(|now| self.usual(now));
                    out.tell(Event::Status(self.now.clone()));
                }
                out.tell(Event::Offers(Offers {
                    models: Some(models(result)),
                    ..Offers::default()
                }));
                self.go_on(out);
            }
            Asking::Skills => {
                let (mut skills, mut paths) = (Vec::new(), Vec::<(String, String)>::new());
                for skill in list(&result["data"][0]["skills"]) {
                    let name = text(&skill["name"]);
                    let is_known = paths.iter().any(|(known, _)| *known == name);
                    if skill["enabled"] == true && !is_known {
                        let about = text(&skill["description"]);
                        skills.push(offer(&name, &format!("/{name}"), &about));
                        paths.push((name, text(&skill["path"])));
                    }
                }
                self.skills = Some(paths);
                out.tell(Event::Offers(Offers {
                    commands: Some(self.commands().chain(skills).collect()),
                    ..Offers::default()
                }));
                self.go_on(out);
            }
            Asking::Background(stops) => {
                let count = list(&result["data"]).count();
                if mem::replace(&mut self.background, count) != count {
                    out.tell(Event::Status(Status {
                        background: Some(count),
                        ..Status::default()
                    }));
                }
                let running = list(&result["data"]).filter_map(|one| {
                    Some((one["itemId"].as_str()?.to_owned(), text(&one["processId"])))
                });
                let running = running.collect::<Vec<_>>();
                let mut known = running.iter();
                let known = known.find(|(item, _)| Some(item) == stops.as_ref());
                let known = known.cloned();
                if self.running != running || stops.is_some() {
                    self.running.clone_from(&running);
                    out.tell(Event::Background(running));
                }
                if let Some((item, process)) = known {
                    let params = json!({"threadId": self.id, "processId": process});
                    let method = "thread/backgroundTerminals/terminate";
                    self.ask(Asking::StopTask(item), method, params, out);
                }
            }
            Asking::Sandbox => out.tell(Event::Sandbox(match result["status"].as_str() {
                Some("notConfigured") => Some(Sandbox::Missing),
                Some("updateRequired") => Some(Sandbox::Outdated),
                _ => None,
            })),
            Asking::StopTask(id) => {
                self.end(id, result["terminated"] == true, out);
                self.ask_background(None, out);
            }
            Asking::Retry(id, _) => out.tell(Event::Allowed(id)),
            Asking::Message(_) => {
                self.over.take_if(|(turn, _)| *turn != result["turn"]["id"]);
                self.rest(out);
            }
            Asking::Order { id, begins, stops } => {
                out.tell(Event::Taken(id));
                if !begins {
                    self.no_turn(Ending::Done, out);
                }
                if !stops.is_empty() {
                    self.ask_background(None, out);
                }
                for id in stops {
                    self.end(id, true, out);
                }
            }
            Asking::Setup | Asking::Change => {}
        }
    }

    fn refused(&mut self, what: Asking, problem: &str, out: &mut Out) {
        match what {
            Asking::Hello | Asking::Account | Asking::Resume => {
                let problem = if problem.contains("already has an active writer") {
                    "Session open elsewhere. Close it there first".to_owned()
                } else if problem.contains("no rollout found") {
                    "No messages yet. Send the first one from the terminal".to_owned()
                } else {
                    format!("This session could not be opened: {problem}")
                };
                out.tell(Event::Gone(Some(problem)));
            }
            Asking::Message(id) => {
                out.tell(Event::Problem(if problem.contains("NotSteerable") {
                    "Step takes no messages. Send again when done".to_owned()
                } else {
                    format!("Message not sent: {problem}")
                }));
                out.events.extend(id.map(Event::Refused));
                self.no_turn(Ending::Failed, out);
            }
            Asking::Order { id, stops, .. } => {
                for id in stops {
                    self.end(id, false, out);
                }
                out.tell(Event::Problem(format!("Action failed: {problem}")));
                out.tell(Event::Refused(id));
                self.no_turn(Ending::Failed, out);
            }
            Asking::Change => {
                out.tell(Event::Problem(format!("Nothing was changed: {problem}")));
                out.tell(Event::Status(self.now.clone()));
                if let Some(wanted) = self.wants.take() {
                    if wanted.mode.is_some() {
                        self.give_back(Ending::Failed, out);
                    }
                    applied(&wanted, false, out);
                }
                self.go_on(out);
            }
            Asking::Skills => {
                self.skills.get_or_insert_default();
                self.go_on(out);
            }
            Asking::Models => self.go_on(out),
            Asking::StopTask(id) | Asking::Background(Some(id)) => {
                self.end(id, false, out);
                out.tell(Event::Problem(format!("Couldn't stop: {problem}")));
            }
            Asking::Retry(id, event) => {
                self.denied.insert(id, event);
                out.tell(Event::Problem(format!("Couldn't allow: {problem}")));
            }
            Asking::Setup => self.not_set_up(problem, out),
            Asking::Background(None) | Asking::Sandbox => {}
        }
    }

    fn end(&mut self, id: String, is_stopped: bool, out: &mut Out) {
        if let Some(step) = self.ends.remove(&id) {
            tell_step(step, is_stopped, out);
        } else if is_stopped {
            self.stopped.insert(id);
        }
    }

    fn give_back(&mut self, ending: Ending, out: &mut Out) {
        let refused = refused(&mut self.later);
        if !refused.is_empty() {
            out.events.extend(refused);
            self.no_turn(ending, out);
        }
    }

    fn go_on(&mut self, out: &mut Out) {
        for command in mem::take(&mut self.later) {
            self.obey(command, out);
        }
    }

    fn comes_too_early(&self, command: &Command) -> bool {
        let is_named = |text: &str| text.trim_start().starts_with('/');
        match command {
            Command::Send { text, .. } if is_named(text) && self.skills.is_none() => true,
            Command::Set(wanted)
                if wanted.model.is_some()
                    && wanted.effort.is_none()
                    && self
                        .asked
                        .values()
                        .any(|what| matches!(what, Asking::Models)) =>
            {
                true
            }
            Command::Answer { .. }
            | Command::Stop
            | Command::StopTask(_)
            | Command::Retry { .. }
            | Command::Seen { .. }
            | Command::Join { .. }
            | Command::Look
            | Command::Comment { .. }
            | Command::Front(_)
            | Command::FrontForForms(_)
            | Command::Unsaved(_)
            | Command::Beside(_)
            | Command::Name(_)
            | Command::End => false,
            Command::Set(_) if self.wants.is_some() => true,
            _ => {
                !self.is_ready
                    || !self.later.is_empty()
                    || self
                        .wants
                        .as_ref()
                        .is_some_and(|wanted| wanted.mode.is_some())
            }
        }
    }

    fn ready(&mut self, resumed: &Value, out: &mut Out) {
        self.learn(resumed);
        self.is_ready = true;
        out.tell(Event::Ready);
        out.tell(Event::Status(self.now.clone()));
        let modes = options::modes(Agent::Codex).iter();
        let modes = modes.map(|mode| offer(mode.key, mode.name, mode.about));
        out.tell(Event::Offers(Offers {
            modes: Some(
                modes
                    .chain([offer(
                        PLAN,
                        "Plan",
                        "Plans changes and waits for approval before making them",
                    )])
                    .collect(),
            ),
            commands: Some(self.commands().collect()),
            ..Offers::default()
        }));
        self.ask(Asking::Models, "model/list", json!({}), out);
        self.ask_skills(out);
        if self.on_windows && !self.has("skip") {
            self.ask(
                Asking::Sandbox,
                "windowsSandbox/readiness",
                Value::Null,
                out,
            );
        }
        self.go_on(out);
    }

    fn commands(&self) -> impl Iterator<Item = Offer> {
        let commands = COMMANDS.iter();
        let own = prompts::of(&self.prompts).into_iter();
        commands
            .map(|(name, about)| offer(name, &format!("/{name}"), about))
            .chain(own.map(|prompt| {
                let name = format!("{PROMPTS}{}", prompt.name);
                offer(&name, &format!("/{name}"), &prompt.about)
            }))
    }

    fn written_out(&self, command: &str, rest: &str) -> Option<String> {
        let command = command.strip_prefix('/')?;
        let text = if command == "init" {
            FIRST_GUIDE.to_owned()
        } else {
            let name = command.strip_prefix(PROMPTS)?;
            let mut own = prompts::of(&self.prompts).into_iter();
            own.find(|prompt| prompt.name == name)?.text
        };
        if rest.is_empty() {
            return Some(text);
        }
        let mut is_filled = false;
        let places = Regex::new(r"\$(ARGUMENTS|[1-9])").expect("the pattern is right");
        let filled = places.replace_all(&text, |place: &Captures| {
            let word = match place[1].parse::<usize>() {
                Ok(at) => rest.split_whitespace().nth(at - 1),
                Err(_) => Some(rest),
            };
            is_filled |= word.is_some();
            word.unwrap_or(&place[0]).to_owned()
        });
        Some(if is_filled {
            filled.into_owned()
        } else {
            format!("{text}\n{rest}")
        })
    }

    fn not_set_up(&self, problem: &str, out: &mut Out) {
        out.tell(Event::Problem(format!("Sandbox not set up: {problem}")));
        out.tell(Event::Sandbox(Some(Sandbox::Missing)));
    }

    fn told(&mut self, method: &str, params: &Value, out: &mut Out) {
        let item = &params["item"];
        if item["type"] == "fileChange" {
            let at = text(&item["id"]);
            if method == "item/started" {
                self.files.insert(at, item["changes"].clone());
            } else {
                self.files.remove(&at);
            }
        }
        if method == "serverRequest/resolved" {
            let key = params["requestId"].to_string();
            if self.open.remove(&key).is_some() {
                out.tell(Event::Settled(key));
            }
        }
        if let Some(thread) = params["threadId"].as_str()
            && thread != self.id
        {
            if method == "turn/started" {
                let turn = text(&params["turn"]["id"]);
                self.helpers.insert(thread.to_owned(), turn);
            } else if method == "turn/completed" {
                self.helpers.remove(thread);
                out.tell(Event::StillRuns(self.helpers.len()));
            }
            return;
        }
        let goes_on = method.starts_with("item/") || method == "turn/completed";
        if goes_on && mem::take(&mut self.is_retrying) {
            self.said = None;
            out.tell(Event::Problem(String::new()));
            self.tells(None, out);
        }
        let at = text(&params["itemId"]);
        let piece = text(&params["delta"]);
        match method {
            "turn/started" => {
                self.turn = params["turn"]["id"].as_str().map(str::to_owned);
                (self.said, self.tells) = (None, None);
                if !mem::replace(&mut self.is_busy, true) {
                    out.tell(Event::Began);
                }
                if mem::take(&mut self.is_stopping) {
                    self.stop(out);
                }
            }
            "turn/completed" => self.ended(&params["turn"], out),
            "item/started" => self.item(item, false, out),
            "item/completed" => self.item(item, true, out),
            "item/agentMessage/delta" => {
                if self.text.as_ref() != Some(&at) {
                    self.cut(out);
                    self.text = Some(at.clone());
                }
                out.tell(Event::Text { at, piece });
            }
            "item/plan/delta" => out.tell(Event::Text { at, piece }),
            "item/reasoning/summaryTextDelta" => out.tell(Event::Thought { at, piece }),
            "item/reasoning/summaryPartAdded" if params["summaryIndex"] != 0 => {
                out.tell(Event::Thought {
                    at,
                    piece: "\n\n".to_owned(),
                });
            }
            "item/commandExecution/outputDelta" => out.tell(Event::Printed { id: at, piece }),
            "turn/plan/updated" => out.tell(Event::Todos(work::todos(&params["plan"]))),
            "thread/tokenUsage/updated" => {
                let usage = &params["tokenUsage"];
                out.tell(Event::Status(Status {
                    used: usage["last"]["totalTokens"].as_u64(),
                    window: usage["modelContextWindow"].as_u64(),
                    ..Status::default()
                }));
            }
            "thread/settings/updated" if self.is_ready => {
                self.learn(&params["threadSettings"]);
                out.tell(Event::Status(self.now.clone()));
                if let Some(wanted) = self.wants.take() {
                    let is_applied = wanted.mode.as_ref().is_none_or(|mode| self.has(mode));
                    if !is_applied {
                        out.tell(Event::Problem("Couldn't change permissions".to_owned()));
                        self.give_back(Ending::Failed, out);
                    }
                    applied(&wanted, is_applied, out);
                    self.go_on(out);
                }
            }
            "skills/changed" => self.ask_skills(out),
            "error" => {
                self.is_retrying = params["willRetry"] == true;
                let doing = doing_after(&params["error"], self.is_retrying);
                self.tells(doing, out);
                self.complain(&params["error"], out);
            }
            "guardianWarning" => self.complain(params, out),
            "warning" => out.tell(Event::Notice(text(&params["message"]))),
            "configWarning" | "deprecationNotice" => {
                let details = params["details"].as_str();
                let said = [&text(&params["summary"]), details.unwrap_or_default()].join("\n");
                out.tell(Event::Notice(said.trim().to_owned()));
            }
            "model/rerouted" => {
                let (from, to) = (text(&params["fromModel"]), text(&params["toModel"]));
                let why = if params["reason"] == "highRiskCyberActivity" {
                    ", because the request looks like risky security work"
                } else {
                    ""
                };
                out.tell(Event::Notice(format!(
                    "{to} answers instead of {from}{why}"
                )));
            }
            "windowsSandbox/setupCompleted" if params["success"] == true => {
                out.tell(Event::Sandbox(None));
            }
            "windowsSandbox/setupCompleted" => {
                let problem = params["error"].as_str().unwrap_or("Codex did not say why");
                self.not_set_up(problem, out);
            }
            "item/autoApprovalReview/completed" => {
                let why = text(&params["review"]["rationale"]);
                let is_told = match params["review"]["status"].as_str() {
                    Some("approved") => true,
                    Some("denied") => self.blocked(params, out),
                    _ => false,
                };
                let is_said = |said: &mut String| !why.is_empty() && said.contains(&why);
                if is_told && self.said.take_if(is_said).is_some() {
                    out.tell(Event::Problem(String::new()));
                }
            }
            _ => {}
        }
    }

    fn blocked(&mut self, params: &Value, out: &mut Out) -> bool {
        let mut event = params["review"].clone();
        for name in ["turnId", "targetItemId", "startedAtMs", "completedAtMs"] {
            event[name] = params[name].clone();
        }
        event["id"] = params["reviewId"].clone();
        event["decisionSource"] = params["decisionSource"].clone();
        event["action"] = params["action"].clone();
        let mut running = self.commands.iter().cloned();
        let only = running.next().filter(|_| running.next().is_none());
        let Some(id) = params["targetItemId"].as_str().map(str::to_owned).or(only) else {
            return false;
        };
        self.denied.insert(id.clone(), in_snake_case("", &event));
        out.tell(Event::Blocked {
            id,
            why: text(&event["rationale"]),
        });
        true
    }

    fn tells(&mut self, doing: Option<Doing>, out: &mut Out) {
        if self.tells != doing {
            self.tells.clone_from(&doing);
            out.tell(Event::Tells(doing));
        }
    }

    fn complain(&mut self, error: &Value, out: &mut Out) {
        let said = complaint(error);
        if self.said.as_ref() != Some(&said) {
            self.said = Some(said.clone());
            out.tell(Event::Problem(said));
        }
    }

    fn ended(&mut self, turn: &Value, out: &mut Out) {
        self.turn = None;
        self.cut(out);
        if turn["error"].is_object() {
            self.tells(doing_after(&turn["error"], false), out);
            self.complain(&turn["error"], out);
        }
        let ending = match turn["status"].as_str() {
            Some("interrupted") => Ending::Stopped,
            Some("failed") => Ending::Failed,
            _ => Ending::Done,
        };
        self.over = Some((turn["id"].clone(), ending));
        if !self.helpers.is_empty() {
            out.tell(Event::StillRuns(self.helpers.len()));
        }
        self.rest(out);
        self.ask_background(None, out);
    }

    fn is_sending(&self) -> bool {
        let mut asked = self.asked.values();
        asked.any(|what| matches!(what, Asking::Message(_)))
    }

    fn rest(&mut self, out: &mut Out) {
        if self.is_sending() {
            return;
        }
        let Some((_, ending)) = self.over.take() else {
            return;
        };
        self.is_busy = false;
        out.tell(Event::Over(ending));
        if let Some(plan) = self.plan.take()
            && ending == Ending::Done
        {
            self.open
                .insert(PLAN.to_owned(), (Value::Null, Reply::Plan));
            out.tell(Event::Asks(Asked {
                plan: Some(plan),
                ..Asked::new(PLAN, PermissionKind::Plan, "ExitPlanMode", json!({}))
            }));
        }
    }

    fn no_turn(&mut self, ending: Ending, out: &mut Out) {
        if !self.is_busy {
            self.over = Some((Value::Null, ending));
        }
        self.rest(out);
    }

    fn cut(&mut self, out: &mut Out) {
        if let Some(at) = self.text.take() {
            out.tell(Event::Wrote {
                at,
                text: None,
                on_the_way: true,
            });
        }
    }

    fn item(&mut self, item: &Value, is_over: bool, out: &mut Out) {
        let at = text(&item["id"]);
        let said = text(&item["text"]);
        match (item["type"].as_str(), is_over) {
            (Some("userMessage"), false) => {
                self.cut(out);
                if let Some(id) = item["clientId"].as_str() {
                    out.tell(Event::Taken(id.to_owned()));
                }
            }
            (Some("agentMessage"), true) => {
                if self.text.take().is_some() || !said.trim().is_empty() {
                    out.tell(Event::Wrote {
                        at: at.clone(),
                        text: Some(said),
                        on_the_way: item["phase"] == "commentary",
                    });
                }
                if item["questions"].is_array() {
                    self.ask_later(at, &item["questions"], out);
                }
            }
            (Some("plan"), true) => {
                self.plan = Some(said.clone());
                out.tell(Event::Wrote {
                    at,
                    text: Some(said),
                    on_the_way: false,
                });
            }
            (Some("reasoning"), true) => out.tell(Event::Wrote {
                at,
                text: None,
                on_the_way: false,
            }),
            (Some("contextCompaction"), _) => {
                self.tells((!is_over).then_some(Doing::Summarising), out);
            }
            (kind, _) => {
                if let Some(mut step) = steps::codex_item(item) {
                    step.at_ms = item["startedAtMs"].as_u64();
                    let mut asked = self.asked.values();
                    let is_ending = asked.any(|what| match what {
                        Asking::StopTask(id) => *id == step.id,
                        Asking::Order { stops, .. } => stops.contains(&step.id),
                        _ => false,
                    });
                    if is_over && is_ending {
                        self.ends.insert(step.id.clone(), step);
                    } else {
                        let is_stopped = is_over && self.stopped.remove(&step.id);
                        tell_step(step, is_stopped, out);
                    }
                }
                if kind == Some("commandExecution") && !is_over {
                    self.commands.insert(at);
                } else if kind == Some("commandExecution") {
                    self.commands.remove(&at);
                    if !self.is_busy {
                        self.ask_background(None, out);
                    }
                }
            }
        }
    }

    fn ask_later(&mut self, key: String, asked: &Value, out: &mut Out) {
        let titles = told_apart(list(asked).map(|one| (text(&one["title"]), String::new())));
        let input = questions(titles.iter().zip(list(asked)).map(|(title, one)| {
            let options = list(&one["options"]).map(|label| (text(label), String::new()));
            (title.clone(), String::new(), false, options.collect())
        }));
        out.tell(Event::Asks(Asked::new(
            &key,
            PermissionKind::Question,
            "AskUserQuestion",
            input,
        )));
        self.open.insert(key, (Value::Null, Reply::Later(titles)));
    }

    fn asks(&mut self, method: &str, id: &Value, params: &Value, out: &mut Out) {
        let request = match method {
            "item/commandExecution/requestApproval" => Some(command(params)),
            "item/fileChange/requestApproval" => Some(self.edit(params)),
            "item/permissions/requestApproval" => Some(permissions(params)),
            "item/tool/requestUserInput" => Some(asked_question(params)),
            "mcpServer/elicitation/request" => form(params),
            _ => None,
        };
        let Some((tool, input, why, reply)) = request else {
            out.refuse(id);
            return;
        };
        let (kind, lasting) = match &reply {
            Reply::Choice { lasting, .. } => (PermissionKind::Tool, lasting.as_slice()),
            _ => (PermissionKind::Question, &[][..]),
        };
        let is_kept = lasting
            .iter()
            .any(|(key, ..)| ["always", "host"].contains(&key.as_str()));
        out.tell(Event::Asks(Asked {
            changes: match method {
                "item/fileChange/requestApproval" => proposal::codex(self.changes(params)),
                _ => Vec::new(),
            },
            why,
            kept: is_kept.then_some(match method {
                "mcpServer/elicitation/request" => "Codex saves the permission in config.toml",
                _ => "Codex saves the permission for all projects in rules/default.rules",
            }),
            lasting: lasting
                .iter()
                .map(|(key, label, _)| (key.clone(), label.clone()))
                .collect(),
            helper: params["threadId"]
                .as_str()
                .filter(|thread| *thread != self.id)
                .map(str::to_owned),
            ..Asked::new(&id.to_string(), kind, &tool, input)
        }));
        self.open.insert(id.to_string(), (id.clone(), reply));
    }

    fn changes(&self, params: &Value) -> &Value {
        let known = self.files.get(&text(&params["itemId"]));
        known.unwrap_or(&Value::Null)
    }

    fn edit(&self, params: &Value) -> Request {
        let changes = self.changes(params);
        let is_several = list(changes).count() > 1;
        let short = |path: &Value| {
            let path = text(path);
            Path::new(&path)
                .strip_prefix(&self.folder)
                .map_or_else(|_| path.clone(), |path| path.display().to_string())
        };
        let does = |change: &Value| {
            let (path, kind) = (short(&change["path"]), &change["kind"]);
            Some(match kind["type"].as_str() {
                Some("delete") => format!("Deletes {path}"),
                _ if kind["move_path"].is_string() => {
                    format!("Moves {path} to {}", short(&kind["move_path"]))
                }
                _ if !is_several => return None,
                Some("add") => format!("Makes {path}"),
                _ => format!("Changes {path}"),
            })
        };
        let paths = || {
            list(changes)
                .flat_map(|change| [&change["path"], &change["kind"]["move_path"]])
                .filter_map(Value::as_str)
        };
        let is_outside = |path: &&str| {
            risk::reason("Edit", &json!({"file_path": path}), Some(&self.folder)).is_some()
        };
        let path = paths().find(is_outside).or(paths().next());
        let (tool, input) = match changes.as_array().map(Vec::as_slice) {
            Some([only]) if only["kind"]["type"] == "add" => {
                ("Write", json!({"file_path": path, "content": only["diff"]}))
            }
            changed => {
                let (old, new) = match changed {
                    Some([only]) => sides(only),
                    _ => list(changes)
                        .map(|change| {
                            let does = does(change).unwrap_or_default();
                            let (old, new) = sides(change);
                            (format!("{does}\n{old}\n"), format!("{does}\n{new}\n"))
                        })
                        .unzip(),
                };
                (
                    "Edit",
                    json!({"file_path": path, "old_string": old, "new_string": new}),
                )
            }
        };
        let why = params["reason"].as_str().map(str::to_owned);
        let why = why.into_iter().chain(list(changes).filter_map(does));
        let why = why.collect::<Vec<_>>().join("\n");
        let lasting = vec![(
            "session".to_owned(),
            "Allow changes to the files for this session".to_owned(),
            json!({"decision": "acceptForSession"}),
        )];
        let why = Some(why).filter(|why| !why.is_empty());
        (tool.to_owned(), input, why, decision(lasting))
    }

    fn reply(&mut self, key: &str, answer: Answer, out: &mut Out) {
        let Some((id, reply)) = self.open.remove(key) else {
            return;
        };
        out.tell(Event::Settled(key.to_owned()));
        let (mut note, is_stop) = match &answer {
            Answer::Deny { message, stop } => (message.clone(), *stop),
            _ => (None, false),
        };
        match (reply, answer) {
            (Reply::Choice { allow, .. }, Answer::Allow) => out.answer(&id, allow),
            (Reply::Choice { allow, lasting, .. }, Answer::Lasting(kind)) => {
                let kind = lasting.into_iter().find(|(key, ..)| *key == kind);
                out.answer(&id, kind.map_or(allow, |(_, _, answer)| answer));
            }
            (Reply::Choice { deny, stop, .. }, _) => {
                out.answer(&id, if is_stop { stop } else { deny });
            }
            (Reply::Questions(asked), answer) => {
                let mut answers = Map::new();
                if let Answer::Answers(given) = answer {
                    for (question, id) in asked {
                        answers.insert(id, json!({"answers": [self::given(&given, &question)]}));
                    }
                }
                out.answer(&id, json!({"answers": answers}));
            }
            (Reply::Form(fields), Answer::Answers(given)) => {
                let content = filled_in(fields.iter(), &given);
                out.answer(
                    &id,
                    json!({"action": "accept", "content": content, "_meta": null}),
                );
            }
            (Reply::Form(_), _) => out.answer(
                &id,
                json!({"action": "decline", "content": null, "_meta": null}),
            ),
            (Reply::Later(asked), Answer::Answers(given)) => {
                let answers = asked
                    .iter()
                    .map(|question| format!("{question}\n{}", self::given(&given, question)));
                note = Some(answers.collect::<Vec<_>>().join("\n\n"));
            }
            (Reply::Plan, Answer::Allow) => {
                self.obey(
                    Command::Set(Status {
                        mode: Some("default".to_owned()),
                        ..Status::default()
                    }),
                    out,
                );
                self.obey(unnamed("Implement the plan.".to_owned()), out);
            }
            (Reply::Later(_) | Reply::Plan, _) => {}
        }
        match note {
            Some(note) if is_stop => {
                let note = json!({"type": "message", "role": "user",
                    "content": [{"type": "input_text", "text": note}]});
                out.ask(
                    "thread/inject_items",
                    json!({"threadId": self.id, "items": [note]}),
                );
            }
            Some(note) => self.say(None, vec![json!({"type": "text", "text": note})], out),
            None => {}
        }
        if is_stop {
            self.stop(out);
        }
    }

    fn stop(&mut self, out: &mut Out) {
        self.give_back(Ending::Stopped, out);
        match &self.turn {
            Some(turn) => {
                out.ask(
                    "turn/interrupt",
                    json!({"threadId": self.id, "turnId": turn}),
                );
            }
            None => self.is_stopping = true,
        }
    }

    fn say(&mut self, id: Option<String>, input: Vec<Value>, out: &mut Out) {
        self.is_stopping = false;
        let params = json!({"threadId": self.id, "clientUserMessageId": id, "input": input});
        self.ask(Asking::Message(id), "turn/start", params, out);
    }

    fn turn_down(&mut self, id: String, problem: String, out: &mut Out) {
        out.tell(Event::Problem(problem));
        out.tell(Event::Refused(id));
        self.no_turn(Ending::Refused, out);
    }

    fn send(&mut self, id: String, said: &str, pictures: &[PathBuf], out: &mut Out) {
        self.plan = None;
        let is_past =
            |_: &String, (_, reply): &mut _| matches!(reply, Reply::Plan | Reply::Later(_));
        for (key, _) in self.open.extract_if(is_past) {
            out.tell(Event::Settled(key));
        }
        let line = said.trim();
        let (first, rest) = line
            .split_once(char::is_whitespace)
            .map_or((line, ""), |(first, rest)| (first, rest.trim()));
        if first == "/init" && self.place.join("AGENTS.md").exists() {
            let problem = "AGENTS.md already exists here. Say what to change in it instead";
            return self.turn_down(id, problem.to_owned(), out);
        }
        let own = self.written_out(first, rest);
        let order = match (first, rest) {
            _ if own.is_some() => None,
            ("/compact" | "/review", _) if self.is_busy || self.is_sending() => {
                out.tell(Event::Problem(format!(
                    "Wait for the reply to finish, then send {first} again"
                )));
                out.tell(Event::Refused(id));
                return;
            }
            ("/compact", "") => Some(("thread/compact/start", json!({}))),
            ("/review", _) => Some((
                "review/start",
                json!({"delivery": "inline", "target": reviewed(rest)}),
            )),
            ("/rename", name) if !name.is_empty() => {
                Some(("thread/name/set", json!({"name": name})))
            }
            ("/stop", "") => Some(("thread/backgroundTerminals/clean", json!({}))),
            _ => line
                .strip_prefix('!')
                .filter(|command| !command.is_empty())
                .map(|command| ("thread/shellCommand", json!({"command": command}))),
        };
        if let Some((method, mut params)) = order {
            if !pictures.is_empty() {
                let problem = format!("{first} doesn't take pictures. Remove them and send again");
                return self.turn_down(id, problem, out);
            }
            self.is_stopping = false;
            params["threadId"] = self.id.as_str().into();
            let stops = self.running.iter().map(|(item, _)| item.clone());
            let order = Asking::Order {
                id,
                begins: !["thread/name/set", "thread/backgroundTerminals/clean"].contains(&method),
                stops: stops.filter(|_| first == "/stop").collect(),
            };
            self.ask(order, method, params, out);
            return;
        }
        let mut input = pictures
            .iter()
            .map(|path| json!({"type": "localImage", "path": path}))
            .collect::<Vec<_>>();
        if !line.is_empty() {
            input.push(json!({"type": "text", "text": own.as_deref().unwrap_or(said)}));
        }
        if own.is_none()
            && let Some(name) = first.strip_prefix('/')
            && !name.is_empty()
            && !name.contains('/')
        {
            let is_called = |skill: &str| {
                let rest = line[1..].strip_prefix(skill);
                rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
            };
            let skills = self.skills.iter().flatten();
            let called = skills.filter(|(skill, _)| is_called(skill));
            let Some((name, path)) = called.max_by_key(|(skill, _)| skill.len()) else {
                return self.turn_down(id, format!("{first} works only in the terminal"), out);
            };
            input.push(json!({"type": "skill", "name": name, "path": path}));
        }
        self.say(Some(id).filter(|id| !id.is_empty()), input, out);
    }
}

fn reviewed(what: &str) -> Value {
    match what.split_whitespace().collect::<Vec<_>>()[..] {
        [] => json!({"type": "uncommittedChanges"}),
        ["branch", branch] => json!({"type": "baseBranch", "branch": branch}),
        ["commit", sha] if sha.chars().all(|digit| digit.is_ascii_hexdigit()) => {
            json!({"type": "commit", "sha": sha, "title": null})
        }
        _ => json!({"type": "custom", "instructions": what}),
    }
}

fn tell_step(mut step: Step, is_stopped: bool, out: &mut Out) {
    if is_stopped && let Some(outcome) = &mut step.outcome {
        (outcome.ending, outcome.code) = (Ending::Stopped, None);
        outcome.is_final = true;
    }
    out.tell(Event::Step(step));
}

fn applied(wanted: &Status, is_applied: bool, out: &mut Out) {
    if wanted.mode.as_deref() != Some("default") {
        out.tell(Event::Applied(is_applied));
    }
}

impl Protocol for Codex {
    const MARKED: bool = false;

    fn begin(&mut self, out: &mut Out) {
        self.ask(Asking::Hello, "initialize", hello(), out);
    }

    fn hear(&mut self, message: Value, out: &mut Out) {
        let id = &message["id"];
        match message["method"].as_str() {
            Some(method) if id.is_null() => self.told(method, &message["params"], out),
            Some(method) => self.asks(method, id, &message["params"], out),
            None => {
                if let Some(what) = id.as_u64().and_then(|id| self.asked.remove(&id)) {
                    self.answered(what, &message, out);
                }
            }
        }
    }

    fn obey(&mut self, command: Command, out: &mut Out) {
        if self.comes_too_early(&command) {
            return self.later.push_back(command);
        }
        match command {
            Command::Send { id, text, pictures } => self.send(id, &text, &pictures, out),
            Command::Stop => self.stop(out),
            Command::Answer { key, answer } => self.reply(&key, answer, out),
            Command::Set(mut wanted) => {
                let asked = wanted.clone();
                wanted.model = wanted
                    .model
                    .filter(|model| self.now.model.as_ref() != Some(model));
                wanted.mode = wanted.mode.filter(|mode| !self.has(mode));
                if let Some(model) = &wanted.model {
                    wanted.effort = wanted.effort.or_else(|| self.effort_with(model));
                } else if wanted.effort == self.now.effort {
                    wanted.effort = None;
                }
                if wanted == Status::default() {
                    applied(&asked, true, out);
                } else {
                    let params = self.change(&wanted);
                    self.wants = Some(wanted);
                    self.ask(Asking::Change, "thread/settings/update", params, out);
                }
            }
            Command::StopTask(id) => match self.helpers.get(&id) {
                Some(turn) => {
                    let params = json!({"threadId": id, "turnId": turn});
                    self.ask(Asking::StopTask(id), "turn/interrupt", params, out);
                }
                None => self.ask_background(Some(id), out),
            },
            Command::Retry { id, .. } => {
                if let Some(event) = self.denied.remove(&id) {
                    let params = json!({"threadId": self.id, "event": event});
                    self.ask(
                        Asking::Retry(id, event),
                        "thread/approveGuardianDeniedAction",
                        params,
                        out,
                    );
                }
            }
            Command::SetUpSandbox { as_admin } => {
                let mode = if as_admin { "elevated" } else { "unelevated" };
                let how = json!({"mode": mode, "cwd": self.folder});
                self.ask(Asking::Setup, "windowsSandbox/setupStart", how, out);
                out.tell(Event::Sandbox(Some(Sandbox::SettingUp)));
            }
            Command::Seen { .. }
            | Command::Join { .. }
            | Command::Look
            | Command::Comment { .. }
            | Command::Front(_)
            | Command::FrontForForms(_)
            | Command::Unsaved(_)
            | Command::Beside(_)
            | Command::Name(_)
            | Command::End => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::conversation::Conversation;
    use crate::agents::transcript::{self, Entry};
    use std::fs;

    struct Talk {
        codex: Codex,
        out: Out,
        sent: Vec<Value>,
    }

    impl Talk {
        fn new() -> Self {
            let folder = if cfg!(windows) { r"C:\work" } else { "/work" };
            let mut talk = Self {
                codex: Codex::new("t1".to_owned(), folder.into(), PathBuf::new()),
                out: Out::default(),
                sent: Vec::new(),
            };
            talk.codex.begin(&mut talk.out);
            talk.events();
            talk.answer("initialize", json!({"platformOs": "windows"}));
            talk
        }

        fn open() -> Self {
            let mut talk = Self::new();
            talk.answer("account/read", json!({"account": {"type": "chatgpt"}}));
            talk.answer("thread/resume", resumed("workspaceWrite", "on-request"));
            talk.answer(
                "model/list",
                json!({"data": [model("gpt-a", &["low", "high"]), model("gpt-b", &["medium"])]}),
            );
            talk.skills(&[]);
            talk.sent.clear();
            talk
        }

        fn events(&mut self) -> Vec<Event> {
            self.sent.append(&mut self.out.lines);
            mem::take(&mut self.out.events)
        }

        fn hear(&mut self, lines: &[Value]) -> Vec<Event> {
            for line in lines {
                self.codex.hear(line.clone(), &mut self.out);
            }
            self.events()
        }

        fn obey(&mut self, command: Command) -> Vec<Event> {
            self.codex.obey(command, &mut self.out);
            self.events()
        }

        fn back(&mut self, method: &str, mut line: Value) -> Vec<Event> {
            let mut sent = self.sent.iter().rev();
            line["id"] = sent.find(|line| line["method"] == method).unwrap()["id"].clone();
            self.hear(&[line])
        }

        fn skills(&mut self, skills: &[Value]) -> Vec<Event> {
            self.answer("skills/list", json!({"data": [{"skills": skills}]}))
        }

        fn answer(&mut self, method: &str, result: Value) -> Vec<Event> {
            self.back(method, json!({"result": result}))
        }

        fn refuse(&mut self, method: &str, problem: &str) -> Vec<Event> {
            self.back(method, json!({"error": {"message": problem}}))
        }

        fn last(&self) -> &Value {
            self.sent.last().unwrap()
        }

        fn send(&mut self, id: &str, text: &str) -> Vec<Event> {
            self.obey(Command::Send {
                id: id.to_owned(),
                text: text.to_owned(),
                pictures: Vec::new(),
            })
        }

        fn ask(&mut self, id: u64, method: &str, params: Value) -> Asked {
            let mut events = self.hear(&[json!({"id": id, "method": method, "params": params})]);
            match events.pop() {
                Some(Event::Asks(asked)) if events.is_empty() => asked,
                other => panic!("{other:?}"),
            }
        }

        fn say(&mut self, key: &str, answer: Answer) -> Value {
            let events = self.obey(Command::Answer {
                key: key.to_owned(),
                answer,
            });
            assert_eq!(events, [Event::Settled(key.to_owned())]);
            self.last()["result"].clone()
        }
    }

    fn resumed(sandbox: &str, approval: &str) -> Value {
        json!({"model": "gpt-a", "reasoningEffort": "low", "approvalPolicy": approval,
            "approvalsReviewer": "user", "sandbox": {"type": sandbox},
            "collaborationMode": {"mode": "default"}})
    }

    fn updated(mode: &str, sandbox: &str, reviewer: &str) -> Value {
        told(
            "thread/settings/updated",
            json!({"threadSettings": {"model": "gpt-a", "effort": "low", "approvalPolicy": "on-request",
                "approvalsReviewer": reviewer, "sandboxPolicy": {"type": sandbox},
                "collaborationMode": {"mode": mode}}}),
        )
    }

    fn model(id: &str, efforts: &[&str]) -> Value {
        let efforts = efforts
            .iter()
            .map(|effort| json!({"reasoningEffort": effort}));
        json!({"id": id, "displayName": id.to_uppercase(), "description": "Good at it", "hidden": false,
            "defaultReasoningEffort": "medium",
            "supportedReasoningEfforts": efforts.collect::<Vec<_>>()})
    }

    fn told(method: &str, mut params: Value) -> Value {
        params["threadId"] = "t1".into();
        json!({"method": method, "params": params})
    }

    fn began(turn: &str) -> Value {
        told("turn/started", json!({"turn": {"id": turn}}))
    }

    fn done(turn: &str, status: &str) -> Value {
        told(
            "turn/completed",
            json!({"turn": {"id": turn, "status": status, "error": null}}),
        )
    }

    fn started(item: Value) -> Value {
        told("item/started", json!({"item": item}))
    }

    fn completed(item: Value) -> Value {
        told("item/completed", json!({"item": item}))
    }

    fn written(id: &str, piece: &str) -> Value {
        told(
            "item/agentMessage/delta",
            json!({"itemId": id, "delta": piece}),
        )
    }

    fn you(id: &str) -> Value {
        started(json!({"type": "userMessage", "id": "u", "clientId": id}))
    }

    fn piece(at: &str, piece: &str) -> Event {
        Event::Text {
            at: at.to_owned(),
            piece: piece.to_owned(),
        }
    }

    fn wrote(at: &str, text: Option<&str>, on_the_way: bool) -> Event {
        Event::Wrote {
            at: at.to_owned(),
            text: text.map(str::to_owned),
            on_the_way,
        }
    }

    fn taken(id: &str) -> Event {
        Event::Taken(id.to_owned())
    }

    fn problem(text: &str) -> Event {
        Event::Problem(text.to_owned())
    }

    fn mode(key: &str) -> Status {
        Status {
            mode: Some(key.to_owned()),
            ..Status::default()
        }
    }

    fn deny(message: Option<&str>, stop: bool) -> Answer {
        Answer::Deny {
            message: message.map(str::to_owned),
            stop,
        }
    }

    fn answers(given: Value) -> Answer {
        Answer::Answers(given.as_object().unwrap().clone())
    }

    fn inside(name: &str) -> String {
        let folder = if cfg!(windows) { r"C:\work\" } else { "/work/" };
        format!("{folder}{name}")
    }

    #[test]
    fn a_session_opens_without_its_history_and_says_what_it_offers() {
        let mut talk = Talk::new();
        assert_eq!(talk.sent[1], json!({"method": "initialized", "params": {}}));
        talk.answer("account/read", json!({"account": null}));
        assert_eq!(talk.last()["params"]["excludeTurns"], true);
        let events = talk.answer("thread/resume", resumed("readOnly", "on-request"));
        assert_eq!(events[0], Event::Ready);
        assert!(matches!(&events[1], Event::Status(now)
            if now.model.as_deref() == Some("gpt-a") && now.mode.as_deref() == Some("read-only")));
        let Event::Offers(offers) = &events[2] else {
            panic!("{events:?}");
        };
        let modes = offers.modes.iter().flatten().map(|mode| mode.key.as_str());
        assert_eq!(
            modes.collect::<Vec<_>>(),
            [
                "read-only",
                "workspace-write",
                "approve-for-me",
                "skip",
                "plan"
            ]
        );
        let events = talk.answer("model/list", json!({"data": [model("gpt-a", &["low"])]}));
        assert!(matches!(&events[..], [Event::Offers(offers)]
            if offers.models.as_ref().unwrap()[0].efforts == ["low"]));
        let events = talk.answer(
            "skills/list",
            json!({"data": [{"skills": [
                {"name": "tidy", "description": "Tidies up", "path": "/s/SKILL.md", "enabled": true},
                {"name": "tidy", "description": "Another", "path": "/a/SKILL.md", "enabled": true},
                {"name": "off", "description": "", "path": "/o/SKILL.md", "enabled": false}]}]}),
        );
        assert!(matches!(&events[..], [Event::Offers(offers)]
            if offers.commands.as_ref().unwrap()[COMMANDS.len()..] == [offer("tidy", "/tidy", "Tidies up")]));
    }

    #[test]
    fn a_session_that_cannot_open_says_why() {
        let mut talk = Talk::new();
        let events = talk.answer(
            "account/read",
            json!({"account": null, "requiresOpenaiAuth": true}),
        );
        assert!(
            matches!(&events[..], [Event::Gone(Some(why))] if why.starts_with("Not signed in"))
        );
        for (problem, said) in [
            ("thread t1 already has an active writer", "open elsewhere"),
            ("no rollout found for thread id t1", "No messages yet"),
            ("disk full", "could not be opened: disk full"),
        ] {
            let mut talk = Talk::new();
            talk.answer("account/read", json!({"requiresOpenaiAuth": false}));
            let events = talk.refuse("thread/resume", problem);
            assert!(
                matches!(&events[..], [Event::Gone(Some(why))] if why.contains(said)),
                "{events:?}"
            );
        }
    }

    #[test]
    fn a_message_waits_for_the_permissions_you_chose() {
        let open = || {
            let mut talk = Talk::open();
            talk.obey(Command::Set(Status {
                model: Some("gpt-b".to_owned()),
                ..mode("approve-for-me")
            }));
            let wanted = &talk.last()["params"];
            assert_eq!(wanted["permissions"], ":workspace");
            assert_eq!(wanted["approvalsReviewer"], "auto_review");
            assert_eq!(
                (&wanted["model"], &wanted["effort"]),
                (&json!("gpt-b"), &json!("medium"))
            );
            assert_eq!(talk.send("m1", "Go on"), []);
            talk
        };
        let not_sent = [
            Event::Refused("m1".to_owned()),
            Event::Over(Ending::Failed),
            Event::Applied(false),
        ];
        let mut talk = open();
        assert_eq!(talk.answer("thread/settings/update", json!({})), []);
        assert_eq!(talk.last()["method"], "thread/settings/update");
        talk.hear(&[updated("default", "workspaceWrite", "auto_review")]);
        assert_eq!(talk.last()["method"], "turn/start");
        let events = open().hear(&[updated("default", "readOnly", "user")]);
        assert_eq!(events[2..], not_sent);
        let events = open().refuse("thread/settings/update", "not allowed here");
        assert_eq!(events[0], problem("Nothing was changed: not allowed here"));
        assert_eq!(events[2..], not_sent);
        let mut talk = open();
        let stopped = [
            Event::Refused("m1".to_owned()),
            Event::Over(Ending::Stopped),
        ];
        assert_eq!(talk.obey(Command::Stop), stopped);
        talk.hear(&[updated("default", "workspaceWrite", "auto_review")]);
        assert_eq!(talk.last()["method"], "thread/settings/update");
    }

    #[test]
    fn a_turn_begins_works_writes_and_ends_once() {
        let mut talk = Talk::open();
        assert_eq!(talk.send("m1", "Look"), []);
        assert_eq!(
            talk.last()["params"],
            json!({"threadId": "t1", "clientUserMessageId": "m1", "input": [{"type": "text", "text": "Look"}]})
        );
        let turn = json!({"turn": {"id": "a", "status": "inProgress"}});
        assert_eq!(talk.answer("turn/start", turn), []);
        assert_eq!(
            talk.hear(&[began("a"), you("m1")]),
            [Event::Began, taken("m1")]
        );
        let thought = |method: &str, more: Value| {
            let mut params =
                json!({"itemId": "r", "summaryIndex": more["part"], "delta": more["text"]});
            params["itemId"] = "r".into();
            told(&format!("item/reasoning/{method}"), params)
        };
        let events = talk.hear(&[
            thought("summaryPartAdded", json!({"part": 0})),
            thought("summaryTextDelta", json!({"part": 0, "text": "One"})),
            thought("summaryPartAdded", json!({"part": 1})),
            thought("summaryTextDelta", json!({"part": 1, "text": "Two"})),
            completed(json!({"type": "reasoning", "id": "r", "summary": ["One", "Two"]})),
        ]);
        let thoughts = events.iter().filter_map(|event| match event {
            Event::Thought { piece, .. } => Some(piece.as_str()),
            _ => None,
        });
        assert_eq!(thoughts.collect::<String>(), "One\n\nTwo");
        assert_eq!(events.last(), Some(&wrote("r", None, false)));
        let shell = |status: &str, output: Value| {
            json!({"type": "commandExecution", "id": "s", "command": "bash -lc ls", "status": status,
                "commandActions": [{"type": "unknown", "command": "ls"}], "startedAtMs": 5,
                "aggregatedOutput": output})
        };
        let events = talk.hear(&[
            started(shell("inProgress", Value::Null)),
            told(
                "item/commandExecution/outputDelta",
                json!({"itemId": "s", "delta": "a.rs\n"}),
            ),
            completed(shell("completed", json!("a.rs\n"))),
        ]);
        let [
            Event::Step(running),
            Event::Printed { id, piece: printed },
            Event::Step(ended),
        ] = &events[..]
        else {
            panic!("{events:?}");
        };
        assert_eq!(
            (running.name.as_str(), running.at_ms, &running.outcome),
            ("Shell", Some(5), &None)
        );
        assert_eq!((id.as_str(), printed.as_str()), ("s", "a.rs\n"));
        assert_eq!(ended.outcome.as_ref().unwrap().output, "a.rs");
        let usage = json!({"last": {"totalTokens": 900}, "total": {"totalTokens": 5000}, "modelContextWindow": 2000});
        let events = talk.hear(&[
            written("x", "All "),
            written("x", "done"),
            completed(json!({"type": "agentMessage", "id": "x", "text": "All done", "phase": "final_answer"})),
            told("thread/tokenUsage/updated", json!({"tokenUsage": usage})),
            done("a", "completed"),
        ]);
        assert_eq!(
            events,
            [
                piece("x", "All "),
                piece("x", "done"),
                wrote("x", Some("All done"), false),
                Event::Status(Status {
                    used: Some(900),
                    window: Some(2000),
                    ..Status::default()
                }),
                Event::Over(Ending::Done)
            ]
        );
    }

    #[test]
    fn a_message_during_a_turn_cuts_the_text_and_counts_when_it_arrives() {
        let mut talk = Talk::open();
        talk.hear(&[began("a"), written("x", "Half")]);
        talk.send("m2", "Wait");
        assert_eq!(talk.answer("turn/start", json!({"turn": {"id": "a"}})), []);
        assert_eq!(
            talk.hear(&[you("m2"), written("y", "New"), written("z", "Newer")]),
            [
                wrote("x", None, true),
                taken("m2"),
                piece("y", "New"),
                wrote("y", None, true),
                piece("z", "Newer")
            ]
        );
        let whole = json!({"type": "agentMessage", "id": "z", "text": "Newer"});
        assert_eq!(
            talk.hear(&[completed(whole), done("a", "completed")]),
            [wrote("z", Some("Newer"), false), Event::Over(Ending::Done)]
        );
        talk.send("m3", "More");
        assert_eq!(
            talk.refuse(
                "turn/start",
                "ActiveTurnNotSteerable { turn_kind: Compact }"
            ),
            [
                problem("Step takes no messages. Send again when done"),
                Event::Refused("m3".to_owned()),
                Event::Over(Ending::Failed)
            ]
        );
    }

    #[test]
    fn a_message_sent_as_the_turn_ends_keeps_the_session_busy() {
        let mut talk = Talk::open();
        talk.hear(&[began("a")]);
        talk.send("m2", "More");
        assert_eq!(talk.hear(&[done("a", "completed")]), []);
        assert_eq!(talk.answer("turn/start", json!({"turn": {"id": "b"}})), []);
        assert_eq!(
            talk.hear(&[began("b"), you("m2"), done("b", "completed")]),
            [taken("m2"), Event::Over(Ending::Done)]
        );
        talk.hear(&[began("c")]);
        talk.send("m3", "Late");
        talk.hear(&[done("c", "completed")]);
        assert_eq!(
            talk.answer("turn/start", json!({"turn": {"id": "c"}})),
            [Event::Over(Ending::Done)]
        );
    }

    #[test]
    fn a_turn_can_be_stopped_also_before_it_began() {
        let mut talk = Talk::open();
        talk.hear(&[began("a")]);
        talk.obey(Command::Stop);
        assert_eq!(talk.last()["method"], "turn/interrupt");
        assert_eq!(talk.last()["params"]["turnId"], "a");
        assert_eq!(
            talk.hear(&[written("x", "Half"), done("a", "interrupted")]),
            [
                piece("x", "Half"),
                wrote("x", None, true),
                Event::Over(Ending::Stopped)
            ]
        );
        talk.send("m1", "Go");
        talk.obey(Command::Stop);
        assert_eq!(talk.last()["method"], "turn/start");
        talk.hear(&[began("b")]);
        assert_eq!(talk.last()["params"]["turnId"], "b");
    }

    #[test]
    fn a_command_is_asked_as_it_is_written_and_each_answer_goes_back() {
        let mut talk = Talk::open();
        let params = json!({"threadId": "t1", "itemId": "s", "reason": "May I?",
            "command": r#""C:\Program Files\PowerShell\7\pwsh.exe" -Command 'git push --force'"#,
            "commandActions": [{"type": "unknown", "command": "git push --force"}],
            "availableDecisions": ["accept",
                {"acceptWithExecpolicyAmendment": {"execpolicy_amendment": ["git", "push"]}},
                {"applyNetworkPolicyAmendment": {"network_policy_amendment": {"host": "a.com", "action": "deny"}}},
                "cancel"]});
        let approval = "item/commandExecution/requestApproval";
        let asked = talk.ask(7, approval, params.clone());
        assert_eq!(
            (asked.key.as_str(), asked.tool.as_str()),
            ("7", "PowerShell")
        );
        assert_eq!(asked.input, json!({"command": "git push --force"}));
        assert_eq!(asked.why.as_deref(), Some("May I?"));
        assert!(risk::reason(&asked.tool, &asked.input, None).is_some());
        assert_eq!(
            asked.lasting,
            [(
                "always".to_owned(),
                "Always allow commands starting with git push".to_owned()
            )]
        );
        for (answer, sent) in [
            (Answer::Allow, json!("accept")),
            (
                Answer::Lasting("always".to_owned()),
                params["availableDecisions"][1].clone(),
            ),
            (deny(None, false), json!("decline")),
        ] {
            talk.ask(8, approval, params.clone());
            assert_eq!(talk.say("8", answer), json!({"decision": sent}));
        }
        let mut whole = params.clone();
        whole["availableDecisions"][1]["acceptWithExecpolicyAmendment"]["execpolicy_amendment"] =
            json!(["C:\\pwsh.exe", "-Command", "git push --force"]);
        assert_eq!(
            talk.ask(8, approval, whole).lasting[0].1,
            "Always allow exact command"
        );
        let several = json!({"command": "/bin/bash -lc 'cat a.rs; git push --force'",
            "commandActions": [{"type": "read", "command": "cat a.rs"}, {"type": "unknown", "command": "git push"}]});
        let asked = talk.ask(8, approval, several);
        assert_eq!(asked.tool, "Bash");
        assert_eq!(asked.input["command"], "cat a.rs; git push --force");
        let mut reach = params.clone();
        reach["networkApprovalContext"] = json!({"host": "a.com", "protocol": "https"});
        reach["availableDecisions"] = json!(["acceptForSession",
            {"applyNetworkPolicyAmendment": {"network_policy_amendment": {"host": "a.com", "action": "allow"}}}]);
        let asked = talk.ask(9, approval, reach);
        assert_eq!(
            (asked.tool.as_str(), &asked.input["host"]),
            ("Network", &json!("a.com"))
        );
        assert_eq!(asked.lasting[1].1, "Always allow access to a.com");
        assert_eq!(
            talk.hear(&[told("serverRequest/resolved", json!({"requestId": 9}))]),
            [Event::Settled("9".to_owned())]
        );
        talk.ask(10, approval, json!({"command": "ls", "threadId": "helper"}));
        let mut resolved = told("serverRequest/resolved", json!({"requestId": 10}));
        resolved["params"]["threadId"] = "helper".into();
        assert_eq!(talk.hear(&[resolved]), [Event::Settled("10".to_owned())]);
    }

    #[test]
    fn a_no_can_say_what_to_do_instead_or_stop_the_turn() {
        let mut talk = Talk::open();
        let approval = "item/commandExecution/requestApproval";
        talk.hear(&[began("a")]);
        talk.ask(1, approval, json!({"command": "ls"}));
        talk.obey(Command::Answer {
            key: "1".to_owned(),
            answer: deny(Some("Use the tests"), false),
        });
        let [.., no, note] = &talk.sent[..] else {
            panic!("{:?}", talk.sent);
        };
        assert_eq!(no["result"], json!({"decision": "decline"}));
        assert_eq!(note["method"], "turn/start");
        assert_eq!(note["params"]["input"][0]["text"], "Use the tests");
        talk.ask(2, approval, json!({"command": "ls"}));
        talk.obey(Command::Answer {
            key: "2".to_owned(),
            answer: deny(Some("Not today"), true),
        });
        let [.., no, note, stop] = &talk.sent[..] else {
            panic!("{:?}", talk.sent);
        };
        assert_eq!(no["result"], json!({"decision": "cancel"}));
        assert_eq!(note["method"], "thread/inject_items");
        assert_eq!(stop["method"], "turn/interrupt");
    }

    #[test]
    fn changes_to_files_are_shown_before_they_are_allowed() {
        let mut talk = Talk::open();
        let mut show = |changes: Value| {
            talk.hear(&[started(
                json!({"type": "fileChange", "id": "f", "status": "inProgress", "changes": changes}),
            )]);
            let asked = talk.ask(3, "item/fileChange/requestApproval", json!({"itemId": "f"}));
            let session = Answer::Lasting("session".to_owned());
            assert_eq!(
                talk.say("3", session),
                json!({"decision": "acceptForSession"})
            );
            asked
        };
        let made = json!({"path": inside("a.rs"), "kind": {"type": "add"}, "diff": "one\n"});
        let asked = show(json!([made]));
        assert_eq!((asked.tool.as_str(), &asked.why), ("Write", &None));
        assert_eq!(
            asked.input,
            json!({"file_path": inside("a.rs"), "content": "one\n"})
        );
        let diff = "@@ -1,2 +1,2 @@\n one\n-two\n+TWO\n";
        let asked =
            show(json!([{"path": inside("b.rs"), "kind": {"type": "update"}, "diff": diff}]));
        assert_eq!(
            asked.input,
            json!({"file_path": inside("b.rs"), "old_string": "one\ntwo\n", "new_string": "one\nTWO\n"})
        );
        let away = if cfg!(windows) {
            r"D:\c.rs"
        } else {
            "/other/c.rs"
        };
        let asked = show(json!([made,
            {"path": inside("b.rs"), "kind": {"type": "update", "move_path": away},
                "diff": format!("{diff}\n\nMoved to: {away}")},
            {"path": inside("d.rs"), "kind": {"type": "delete"}, "diff": "gone\n"}]));
        assert_eq!(asked.input["file_path"], away);
        assert_eq!(
            asked.why.unwrap(),
            format!("Makes a.rs\nMoves b.rs to {away}\nDeletes d.rs")
        );
        assert_eq!(
            asked.input["new_string"],
            format!("Makes a.rs\none\n\nMoves b.rs to {away}\none\nTWO\n\nDeletes d.rs\n\n")
        );
    }

    #[test]
    fn a_subagent_shows_the_changes_it_asks_about() {
        let mut talk = Talk::open();
        let item = json!({"type": "fileChange", "id": "f",
            "changes": [{"path": inside("a.rs"), "kind": {"type": "add"}, "diff": "one\n"}]});
        let line = json!({"method": "item/started", "params": {"threadId": "t2", "item": item}});
        assert_eq!(talk.hear(&[line]), []);
        let place = json!({"threadId": "t2", "itemId": "f"});
        let asked = talk.ask(3, "item/fileChange/requestApproval", place);
        assert_eq!(asked.input["content"], "one\n");
    }

    #[test]
    fn a_question_is_answered_by_its_id() {
        let mut talk = Talk::open();
        let params = json!({"questions": [{"id": "color", "header": "Colour", "question": "Which one?",
            "options": [{"label": "Red", "description": "Warm"}]}, {"id": "name", "question": "What name?", "options": null}]});
        let asked = talk.ask(4, "item/tool/requestUserInput", params.clone());
        assert_eq!(asked.kind, PermissionKind::Question);
        assert_eq!(
            asked.input["questions"][0],
            json!({"question": "Which one?", "header": "Colour", "multiSelect": false,
                "options": [{"label": "Red", "description": "Warm"}]})
        );
        let given = answers(json!({"Which one?": "Red", "What name?": "Rose"}));
        assert_eq!(
            talk.say("4", given),
            json!({"answers": {"color": {"answers": ["Red"]}, "name": {"answers": ["Rose"]}}})
        );
        talk.ask(5, "item/tool/requestUserInput", params);
        assert_eq!(talk.say("5", deny(None, false)), json!({"answers": {}}));
    }

    #[test]
    fn questions_with_the_same_words_keep_their_own_answers() {
        let mut talk = Talk::open();
        let same =
            |id: &str, header: &str| json!({"id": id, "header": header, "question": "Which one?"});
        let params = json!({"questions": [same("a", "Gate"), same("b", "Fence"), same("c", "")]});
        let asked = talk.ask(4, "item/tool/requestUserInput", params);
        let told = asked.input["questions"].as_array().unwrap().iter();
        let told = told.map(|one| text(&one["question"])).collect::<Vec<_>>();
        assert_eq!(told, ["Which one?", "Which one? (Fence)", "Which one? (3)"]);
        let given = json!({&told[0]: "Red", &told[1]: "Blue", &told[2]: "Green"});
        assert_eq!(
            talk.say("4", answers(given)),
            json!({"answers": {"a": {"answers": ["Red"]}, "b": {"answers": ["Blue"]},
                "c": {"answers": ["Green"]}}})
        );
    }

    #[test]
    fn choices_with_commas_are_told_apart() {
        let field = json!({"type": "array", "items": {"anyOf": [{"const": 1, "title": "Red"},
            {"const": 2, "title": "Red, dark"}, {"const": 3, "title": "Blue"}]}});
        assert_eq!(filled(&field, "Red, dark, Blue"), json!([2, 3]));
        assert_eq!(filled(&field, "Red, Blue"), json!([1, 3]));
        assert_eq!(filled(&field, "Red, Rose, Blue"), json!([1, "Rose", 3]));
    }

    #[test]
    fn a_question_asked_on_the_way_is_answered_with_a_message() {
        let mut talk = Talk::open();
        let asks = completed(
            json!({"type": "agentMessage", "id": "q", "text": "Which one?\n- Red", "phase": "final_answer",
            "delivery": "async", "questions": [{"title": "Which one?", "options": ["Red"]}]}),
        );
        let events = talk.hear(std::slice::from_ref(&asks));
        assert_eq!(events[0], wrote("q", Some("Which one?\n- Red"), false));
        assert!(matches!(&events[1], Event::Asks(asked) if asked.key == "q"
            && asked.input["questions"][0]["options"][0]["label"] == "Red"));
        talk.say("q", answers(json!({"Which one?": "Red"})));
        assert_eq!(talk.last()["params"]["input"][0]["text"], "Which one?\nRed");
        talk.hear(&[asks]);
        assert_eq!(
            talk.send("m1", "Blue, please"),
            [Event::Settled("q".to_owned())]
        );
    }

    #[test]
    fn more_permissions_are_given_for_a_turn_or_a_session() {
        let mut talk = Talk::open();
        let params = json!({"reason": "I need the network",
            "permissions": {"network": {"enabled": true}, "fileSystem": null}});
        let wanted = json!({"network": {"enabled": true}});
        for (answer, given) in [
            (
                Answer::Allow,
                json!({"permissions": wanted, "scope": "turn"}),
            ),
            (
                Answer::Lasting("session".to_owned()),
                json!({"permissions": wanted, "scope": "session"}),
            ),
            (
                deny(None, false),
                json!({"permissions": {}, "scope": "turn"}),
            ),
        ] {
            let asked = talk.ask(5, "item/permissions/requestApproval", params.clone());
            assert_eq!(asked.input, wanted);
            assert_eq!(talk.say("5", answer), given);
        }
    }

    #[test]
    fn a_server_asks_to_run_a_tool_or_to_fill_in_a_form() {
        let mut talk = Talk::open();
        let ask = "mcpServer/elicitation/request";
        let params = json!({"serverName": "notes", "mode": "form", "message": "Allow it?",
            "_meta": {"codex_approval_kind": "mcp_tool_call", "persist": ["session", "always"],
                "tool_name": "write", "tool_params": {"text": "hello"}, "tool_description": "Writes a note"},
            "requestedSchema": {"type": "object", "properties": {}}});
        for (answer, action, persist) in [
            (Answer::Allow, "accept", Value::Null),
            (
                Answer::Lasting("always".to_owned()),
                "accept",
                json!("always"),
            ),
            (deny(None, false), "decline", Value::Null),
        ] {
            let asked = talk.ask(6, ask, params.clone());
            assert_eq!(asked.tool, "mcp__notes__write");
            assert_eq!(asked.input, json!({"text": "hello"}));
            let sent = talk.say("6", answer);
            assert_eq!(
                (&sent["action"], &sent["_meta"]["persist"]),
                (&json!(action), &persist)
            );
        }
        let mut own = params.clone();
        own["serverName"] = "lattice".into();
        own["_meta"]["tool_name"] = "use_page".into();
        let asked = talk.ask(6, ask, own);
        assert_eq!(asked.lasting.len(), 1);
        assert_eq!(asked.lasting[0].0, "session");
        assert!(asked.kept.is_none() && asked.why.as_deref() != Some("Writes a note"));
        talk.say("6", Answer::Allow);
        let form = json!({"serverName": "notes", "mode": "form", "message": "Fill this in", "_meta": null,
            "requestedSchema": {"type": "object", "properties": {
                "count": {"type": "integer", "description": "How many"},
                "gift": {"type": "boolean", "title": "Gift wrap"},
                "size": {"type": "string", "oneOf": [{"const": "s", "title": "Small"}]},
                "tags": {"type": "array", "items": {"enum": ["a", "b"]}}}}});
        let asked = talk.ask(7, ask, form.clone());
        assert_eq!(asked.why.as_deref(), Some("Fill this in"));
        let given = answers(
            json!({"count: How many": "2", "Gift wrap": "Yes", "size": "Small", "tags": "a, b"}),
        );
        assert_eq!(
            talk.say("7", given)["content"],
            json!({"count": 2, "gift": true, "size": "s", "tags": ["a", "b"]})
        );
        talk.ask(8, ask, form.clone());
        assert_eq!(talk.say("8", deny(None, false))["action"], "decline");
        let mut form = form;
        form["requestedSchema"]["required"] = json!(["size"]);
        form["requestedSchema"]["properties"]["size"]["default"] = "s".into();
        form["requestedSchema"]["properties"]["count"]["default"] = 3.into();
        form["requestedSchema"]["properties"]["tags"]["default"] = json!(["b", "z"]);
        let asked = talk.ask(10, ask, form);
        let told = ["count: How many", "Gift wrap", "size", "tags"]
            .into_iter()
            .zip(asked.input["questions"].as_array().unwrap())
            .map(|(name, asked)| {
                assert_eq!(asked["question"], name);
                (&asked["optional"], &asked["fixed"], &asked["default"])
            })
            .collect::<Vec<_>>();
        assert_eq!(asked.input["from"], "notes");
        assert_eq!(
            told,
            [
                (&json!(true), &json!(false), &json!(["3"])),
                (&json!(true), &json!(true), &json!([])),
                (&json!(false), &json!(true), &json!(["Small"])),
                (&json!(true), &json!(true), &json!(["b"])),
            ]
        );
        let given = answers(json!({"size": "Small"}));
        assert_eq!(talk.say("10", given)["content"], json!({"size": "s"}));
        let tree = json!({"type": "string", "title": "Tree"});
        let form = json!({"serverName": "notes", "mode": "form", "message": "Which trees?",
            "requestedSchema": {"type": "object", "properties": {
                "a": tree, "b": tree, "c": {"type": "string", "title": "Tree (b)"}}}});
        let asked = talk.ask(11, ask, form);
        let asked = asked.input["questions"].as_array().unwrap().iter();
        let given = asked.zip(["plum", "pear", "fig"]);
        let given = given.map(|(asked, tree)| (text(&asked["question"]), tree.into()));
        let given = answers(Value::Object(given.collect()));
        assert_eq!(
            talk.say("11", given)["content"],
            json!({"a": "plum", "b": "pear", "c": "fig"})
        );
        let url = json!({"serverName": "notes", "mode": "url", "message": "Sign in there", "url": "https://a.com"});
        let asked = talk.ask(9, ask, url);
        assert_eq!(asked.input, json!({"url": "https://a.com"}));
    }

    #[test]
    fn a_plan_waits_for_a_yes_and_then_leaves_plan_mode() {
        let mut talk = Talk::open();
        talk.hear(&[updated("plan", "workspaceWrite", "user"), began("a")]);
        let plan = completed(json!({"type": "plan", "id": "p", "text": "# The plan\n"}));
        let events = talk.hear(&[
            told(
                "item/plan/delta",
                json!({"itemId": "p", "delta": "# The plan\n"}),
            ),
            plan.clone(),
            done("a", "completed"),
        ]);
        let [text, whole, over, Event::Asks(asked)] = &events[..] else {
            panic!("{events:?}");
        };
        assert_eq!(*text, piece("p", "# The plan\n"));
        assert_eq!(*whole, wrote("p", Some("# The plan\n"), false));
        assert_eq!(*over, Event::Over(Ending::Done));
        assert_eq!(
            (asked.kind, asked.plan.as_deref()),
            (PermissionKind::Plan, Some("# The plan\n"))
        );
        talk.say(PLAN, Answer::Allow);
        let leave = &talk.last()["params"];
        assert_eq!(leave["collaborationMode"]["mode"], "default");
        assert_eq!(leave["permissions"], Value::Null);
        let events = talk.hear(&[updated("default", "workspaceWrite", "user")]);
        assert!(matches!(&events[..], [Event::Status(_)]));
        let go = &talk.last()["params"];
        assert_eq!(go["input"][0]["text"], "Implement the plan.");
        assert_eq!(go["clientUserMessageId"], Value::Null);
        talk.answer("turn/start", json!({"turn": {"id": "b"}}));
        let events = talk.hear(&[began("b"), plan, done("b", "interrupted")]);
        assert_eq!(events.last(), Some(&Event::Over(Ending::Stopped)));
    }

    #[test]
    fn a_plan_starts_in_the_mode_you_chose_for_it() {
        let mut talk = Talk::open();
        let plan = completed(json!({"type": "plan", "id": "p", "text": "# The plan"}));
        talk.hear(&[updated("plan", "workspaceWrite", "user"), began("a")]);
        talk.hear(&[plan, done("a", "completed")]);
        talk.obey(Command::Set(mode("read-only")));
        let sent = talk.sent.len();
        talk.say(PLAN, Answer::Allow);
        assert_eq!(talk.sent.len(), sent);
        let events = talk.hear(&[updated("default", "readOnly", "user")]);
        assert_eq!(events[1..], [Event::Applied(true)]);
        assert_eq!(talk.sent.len(), sent + 1);
        let go = &talk.last()["params"];
        assert_eq!(go["input"][0]["text"], "Implement the plan.");
    }

    #[test]
    fn a_skill_waits_until_the_skills_are_known() {
        let mut talk = Talk::open();
        talk.codex.skills = None;
        talk.codex.ask_skills(&mut talk.out);
        assert_eq!(talk.send("m1", "/tidy the tests"), []);
        assert_eq!(talk.send("m2", "And then this"), []);
        assert_eq!(talk.last()["method"], "skills/list");
        talk.skills(&[json!({"name": "tidy", "path": "/s/SKILL.md", "enabled": true})]);
        let [.., first, second] = &talk.sent[..] else {
            panic!("{:?}", talk.sent);
        };
        assert_eq!(first["params"]["input"][1]["path"], "/s/SKILL.md");
        assert_eq!(second["params"]["input"][0]["text"], "And then this");
    }

    #[test]
    fn commands_of_the_terminal_become_requests_or_are_refused() {
        let mut talk = Talk::open();
        let skills = [("tidy", "/s/SKILL.md"), ("tidy up", "/u/SKILL.md")]
            .map(|(name, path)| (name.to_owned(), path.to_owned()));
        talk.codex.skills = Some(skills.to_vec());
        for (text, method, params) in [
            (
                "/compact",
                "thread/compact/start",
                json!({"threadId": "t1"}),
            ),
            (
                "/review",
                "review/start",
                json!({"threadId": "t1", "delivery": "inline", "target": {"type": "uncommittedChanges"}}),
            ),
            (
                "/review the names",
                "review/start",
                json!({"threadId": "t1", "delivery": "inline",
                    "target": {"type": "custom", "instructions": "the names"}}),
            ),
            (
                "/review branch  seats/new",
                "review/start",
                json!({"threadId": "t1", "delivery": "inline",
                    "target": {"type": "baseBranch", "branch": "seats/new"}}),
            ),
            (
                "/review commit 1a2B3c4",
                "review/start",
                json!({"threadId": "t1", "delivery": "inline",
                    "target": {"type": "commit", "sha": "1a2B3c4", "title": null}}),
            ),
            (
                "/review commit messages",
                "review/start",
                json!({"threadId": "t1", "delivery": "inline",
                    "target": {"type": "custom", "instructions": "commit messages"}}),
            ),
            (
                "/review branch names in the menu",
                "review/start",
                json!({"threadId": "t1", "delivery": "inline",
                    "target": {"type": "custom", "instructions": "branch names in the menu"}}),
            ),
            (
                "/rename Tidy up",
                "thread/name/set",
                json!({"threadId": "t1", "name": "Tidy up"}),
            ),
            (
                "/stop",
                "thread/backgroundTerminals/clean",
                json!({"threadId": "t1"}),
            ),
            (
                "!ls -a",
                "thread/shellCommand",
                json!({"threadId": "t1", "command": "ls -a"}),
            ),
        ] {
            assert_eq!(talk.send("m1", text), []);
            assert_eq!(
                (&talk.last()["method"], &talk.last()["params"]),
                (&json!(method), &params)
            );
            assert_eq!(talk.answer(method, json!({}))[0], taken("m1"));
        }
        talk.send("m2", "/tidy the tests");
        assert_eq!(
            talk.last()["params"]["input"],
            json!([{"type": "text", "text": "/tidy the tests"},
                {"type": "skill", "name": "tidy", "path": "/s/SKILL.md"}])
        );
        talk.send("m2", "/tidy up the tests");
        assert_eq!(
            talk.last()["params"]["input"][1],
            json!({"type": "skill", "name": "tidy up", "path": "/u/SKILL.md"})
        );
        assert_eq!(
            talk.send("m3", "/theme")[0],
            problem("/theme works only in the terminal")
        );
        talk.hear(&[began("a")]);
        assert_eq!(
            talk.send("m4", "/compact"),
            [
                problem("Wait for the reply to finish, then send /compact again"),
                Event::Refused("m4".to_owned())
            ]
        );
        talk.obey(Command::Send {
            id: "m5".to_owned(),
            text: "/work/a.png is it".to_owned(),
            pictures: vec![PathBuf::from("/work/a.png")],
        });
        assert_eq!(
            talk.last()["params"]["input"],
            json!([{"type": "localImage", "path": "/work/a.png"},
                {"type": "text", "text": "/work/a.png is it"}])
        );
    }

    #[test]
    fn a_message_that_starts_no_turn_is_over_unless_one_runs() {
        let mut talk = Talk::open();
        let over = |ending: Ending| [Event::Over(ending)];
        let refused = |id: &str| Event::Refused(id.to_owned());
        let failed = |id: &str| [refused(id), Event::Over(Ending::Failed)];
        talk.send("m1", "/rename Tidy up");
        assert_eq!(
            talk.answer("thread/name/set", json!({}))[1..],
            over(Ending::Done)
        );
        talk.send("m2", "Look");
        assert_eq!(talk.refuse("turn/start", "no")[1..], failed("m2"));
        talk.send("m3", "/compact");
        assert_eq!(talk.refuse("thread/compact/start", "no")[1..], failed("m3"));
        assert_eq!(
            talk.send("m4", "/theme")[1..],
            [refused("m4"), Event::Over(Ending::Refused)]
        );
        talk.send("m5", "/compact");
        assert_eq!(talk.answer("thread/compact/start", json!({}))[1..], []);
        talk.send("m6", "Look");
        assert_eq!(talk.send("m7", "/compact")[1..], [refused("m7")]);
        assert_eq!(talk.last()["method"], "turn/start");
        assert_eq!(talk.answer("turn/start", json!({"turn": {"id": "a"}})), []);
        talk.hear(&[began("a")]);
        assert_eq!(talk.send("m8", "/theme")[1..], [refused("m8")]);
        talk.send("m9", "/rename Tidy up");
        assert_eq!(talk.answer("thread/name/set", json!({}))[1..], []);
        assert_eq!(talk.hear(&[done("a", "completed")]), over(Ending::Done));
    }

    #[test]
    fn a_problem_is_told_once_and_a_retry_is_told_too() {
        let mut talk = Talk::open();
        let limit = json!({"message": "You've hit your usage limit", "codexErrorInfo": "usageLimitExceeded"});
        let events = talk.hear(&[
            began("a"),
            told(
                "error",
                json!({"willRetry": true, "error": {"message": "Reconnecting... 1/5", "additionalDetails": "Too busy"}}),
            ),
            told("error", json!({"willRetry": false, "error": limit})),
            told(
                "turn/completed",
                json!({"turn": {"id": "a", "status": "failed", "error": limit}}),
            ),
        ]);
        assert_eq!(
            events,
            [
                Event::Began,
                Event::Tells(Some(Doing::Retrying(Some((1, 5))))),
                problem("Reconnecting... 1/5: Too busy"),
                Event::Tells(Some(Doing::LimitReached(None))),
                problem("You've hit your usage limit"),
                Event::Over(Ending::Failed)
            ]
        );
        assert_eq!(
            complaint(&json!({"message": r#"{"error":{"message":"No such model"}}"#})),
            "No such model"
        );
    }

    #[test]
    fn a_problem_goes_away_once_a_retry_works() {
        let mut talk = Talk::open();
        let retry = || {
            let error = json!({"message": "Reconnecting... 1/5"});
            told("error", json!({"willRetry": true, "error": error}))
        };
        let mut events = talk.hear(&[
            began("a"),
            retry(),
            written("b", "Oiled"),
            written("b", " it"),
            retry(),
            done("a", "completed"),
        ]);
        events.retain(|event| matches!(event, Event::Problem(_)));
        let reconnecting = problem("Reconnecting... 1/5");
        assert_eq!(
            events,
            [reconnecting.clone(), problem(""), reconnecting, problem("")]
        );
    }

    #[test]
    fn a_command_that_takes_no_pictures_comes_back_with_them() {
        let mut talk = Talk::open();
        for (text, command) in [("/review the gate", "/review"), ("!dir", "!dir")] {
            let events = talk.obey(Command::Send {
                id: "m1".to_owned(),
                text: text.to_owned(),
                pictures: vec![PathBuf::from("gate.png")],
            });
            let refusal = format!("{command} doesn't take pictures. Remove them and send again");
            assert_eq!(
                events,
                [
                    problem(&refusal),
                    Event::Refused("m1".to_owned()),
                    Event::Over(Ending::Refused)
                ]
            );
        }
        assert!(talk.sent.is_empty());
    }

    #[test]
    fn a_change_of_model_or_mode_shows_when_it_took_effect() {
        let mut talk = Talk::open();
        talk.obey(Command::Set(Status {
            model: Some("gpt-b".to_owned()),
            ..Status::default()
        }));
        assert_eq!(
            talk.last()["params"],
            json!({"threadId": "t1", "model": "gpt-b", "effort": "medium"})
        );
        assert_eq!(talk.answer("thread/settings/update", json!({})), []);
        assert_eq!(talk.obey(Command::Set(mode(PLAN))), []);
        assert_eq!(talk.last()["params"]["model"], "gpt-b");
        let mut changed = updated("default", "workspaceWrite", "user");
        changed["params"]["threadSettings"]["model"] = "gpt-b".into();
        changed["params"]["threadSettings"]["effort"] = "medium".into();
        talk.hear(&[changed]);
        assert_eq!(
            talk.last()["params"],
            json!({"threadId": "t1", "collaborationMode": {"mode": "plan", "settings":
                {"model": "gpt-b", "reasoning_effort": "medium", "developer_instructions": null}}})
        );
        let events = talk.hear(&[updated("plan", "workspaceWrite", "user")]);
        assert!(
            matches!(&events[..], [Event::Status(now), Event::Applied(true)]
            if now.mode.as_deref() == Some("plan"))
        );
        talk.sent.clear();
        talk.obey(Command::Set(Status {
            model: Some("gpt-a".to_owned()),
            effort: Some("low".to_owned()),
            ..mode(PLAN)
        }));
        assert!(talk.sent.is_empty());
        talk.obey(Command::Set(mode("skip")));
        assert_eq!(talk.last()["params"]["approvalPolicy"], "never");
        let events = talk.refuse("thread/settings/update", "not allowed here");
        assert_eq!(events[0], problem("Nothing was changed: not allowed here"));
        assert!(matches!(&events[1], Event::Status(now) if now.mode.as_deref() == Some("plan")));
    }

    #[test]
    fn commands_left_in_the_background_are_counted() {
        let mut talk = Talk::open();
        let status = |count| {
            [Event::Status(Status {
                background: Some(count),
                ..Status::default()
            })]
        };
        talk.hear(&[began("a"), done("a", "completed")]);
        let list = "thread/backgroundTerminals/list";
        assert_eq!(
            talk.answer(list, json!({"data": [{"processId": "1"}]})),
            status(1)
        );
        talk.hear(&[completed(
            json!({"type": "commandExecution", "id": "s", "status": "completed"}),
        )]);
        assert_eq!(talk.answer(list, json!({"data": []})), status(0));
    }

    #[test]
    fn a_prompt_of_your_own_is_sent_as_its_text() {
        let folder = std::env::temp_dir().join(format!("lattice-own-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let text = "---\ndescription: Cuts dead wood\n---\n!Prune the tree.\n";
        fs::write(folder.join("prune.md"), text).unwrap();
        let mut talk = Talk::open();
        (talk.codex.prompts, talk.codex.place) = (folder.clone(), folder.clone());
        talk.hear(&[json!({"method": "skills/changed", "params": {}})]);
        let events =
            talk.skills(&[json!({"name": "tidy", "path": "/s/SKILL.md", "enabled": true})]);
        assert!(matches!(&events[..], [Event::Offers(offers)]
            if offers.commands.as_ref().unwrap()[COMMANDS.len()..]
                == [offer("prompts:prune", "/prompts:prune", "Cuts dead wood"),
                    offer("tidy", "/tidy", "")]));
        talk.send("m1", "/prompts:prune the old pear");
        assert_eq!(talk.last()["method"], "turn/start");
        assert_eq!(
            talk.last()["params"]["input"],
            json!([{"type": "text", "text": "!Prune the tree.\nthe old pear"}])
        );
        fs::write(folder.join("dig.md"), "Dig at $1 with $2: $ARGUMENTS").unwrap();
        for (said, sent) in [
            ("/prompts:dig", "Dig at $1 with $2: $ARGUMENTS"),
            ("/prompts:dig row spade", "Dig at row with spade: row spade"),
            ("/prompts:dig $2 $1", "Dig at $2 with $1: $2 $1"),
        ] {
            talk.send("m2", said);
            assert_eq!(talk.last()["params"]["input"][0]["text"], sent);
        }
        assert_eq!(
            talk.send("m2", "/prompts:water")[0],
            problem("/prompts:water works only in the terminal")
        );
        talk.send("m3", "/init");
        assert_eq!(talk.last()["params"]["input"][0]["text"], FIRST_GUIDE);
        fs::write(folder.join("AGENTS.md"), "Here already").unwrap();
        let sent = talk.sent.len();
        assert_eq!(
            talk.send("m4", "/init"),
            [
                problem("AGENTS.md already exists here. Say what to change in it instead"),
                Event::Refused("m4".to_owned())
            ]
        );
        assert_eq!(talk.sent.len(), sent);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_codex_wants_you_to_know_is_told() {
        let mut talk = Talk::open();
        let events = talk.hear(&[
            json!({"method": "warning", "params": {"threadId": null, "message": "Skills were cut"}}),
            json!({"method": "warning", "params": {"threadId": "helper", "message": "Not yours"}}),
            json!({"method": "configWarning", "params": {"summary": "A key is unknown", "details": "colour"}}),
            json!({"method": "deprecationNotice", "params": {"summary": "This ends soon", "details": null}}),
            told("model/rerouted", json!({"fromModel": "gpt-a", "toModel": "gpt-b",
                "reason": "highRiskCyberActivity"})),
        ]);
        let notices = [
            "Skills were cut",
            "A key is unknown\ncolour",
            "This ends soon",
            "gpt-b answers instead of gpt-a, because the request looks like risky security work",
        ];
        assert_eq!(events, notices.map(|said| Event::Notice(said.to_owned())));
    }

    #[test]
    fn the_sandbox_of_windows_is_set_up_when_you_ask_for_it() {
        let mut talk = Talk::open();
        let readiness = "windowsSandbox/readiness";
        for (status, sandbox) in [
            ("ready", None),
            ("notConfigured", Some(Sandbox::Missing)),
            ("updateRequired", Some(Sandbox::Outdated)),
        ] {
            talk.codex
                .ask(Asking::Sandbox, readiness, Value::Null, &mut talk.out);
            talk.events();
            assert_eq!(
                talk.answer(readiness, json!({"status": status})),
                [Event::Sandbox(sandbox)]
            );
        }
        for (as_admin, mode) in [(true, "elevated"), (false, "unelevated")] {
            let events = talk.obey(Command::SetUpSandbox { as_admin });
            assert_eq!(events, [Event::Sandbox(Some(Sandbox::SettingUp))]);
            assert_eq!(talk.last()["method"], "windowsSandbox/setupStart");
            assert_eq!(talk.last()["params"]["mode"], mode);
        }
        talk.answer("windowsSandbox/setupStart", json!({"started": true}));
        let over = |success, error: Value| {
            json!({"method": "windowsSandbox/setupCompleted",
                "params": {"mode": "elevated", "success": success, "error": error}})
        };
        let failed = [
            problem("Sandbox not set up: You said no"),
            Event::Sandbox(Some(Sandbox::Missing)),
        ];
        assert_eq!(talk.hear(&[over(false, "You said no".into())]), failed);
        assert_eq!(
            talk.hear(&[over(true, Value::Null)]),
            [Event::Sandbox(None)]
        );
        talk.obey(Command::SetUpSandbox { as_admin: true });
        assert_eq!(
            talk.refuse("windowsSandbox/setupStart", "You said no"),
            failed
        );
    }

    #[test]
    fn the_plan_and_what_runs_are_told_and_each_can_be_stopped() {
        let mut talk = Talk::open();
        let mut shown = Conversation::default();
        let plan = json!({"explanation": null, "plan": [
            {"step": "Oil the hinge", "status": "completed"},
            {"step": "Paint the gate", "status": "inProgress"}]});
        let running = json!({"type": "commandExecution", "id": "c1", "command": "npm run dev",
            "commandActions": [], "status": "inProgress"});
        for event in talk.hear(&[
            began("a"),
            told("turn/plan/updated", plan),
            started(running),
        ]) {
            shown.hear(event);
        }
        assert_eq!(shown.tasks(), (1, 2));
        talk.hear(&[done("a", "completed")]);
        let list = "thread/backgroundTerminals/list";
        let runs = json!({"data": [{"itemId": "c1", "processId": "7"}]});
        for event in talk.answer(list, runs) {
            shown.hear(event);
        }
        let printed = |piece: &str| {
            told(
                "item/commandExecution/outputDelta",
                json!({"itemId": "c1", "delta": piece}),
            )
        };
        for event in talk.hear(&[printed("ready\n")]) {
            shown.hear(event);
        }
        let step = shown.steps().next().unwrap().clone();
        assert_eq!(step.background().unwrap().id, "7");
        assert!(step.is_in_background() && step.printed == "ready\n");
        talk.obey(Command::StopTask("c1".to_owned()));
        talk.answer(list, json!({"data": [{"itemId": "c1", "processId": "7"}]}));
        assert_eq!(
            talk.last()["method"],
            "thread/backgroundTerminals/terminate"
        );
        assert_eq!(talk.last()["params"]["processId"], "7");
        for event in talk.hear(&[told(
            "item/completed",
            json!({"item": {"type": "commandExecution", "id": "c1", "command": "npm start",
                "status": "failed", "exitCode": 1}}),
        )]) {
            shown.hear(event);
        }
        for event in talk.answer(
            "thread/backgroundTerminals/terminate",
            json!({"terminated": true}),
        ) {
            shown.hear(event);
        }
        for event in talk.answer(list, json!({"data": []})) {
            shown.hear(event);
        }
        let step = shown.steps().next().unwrap().clone();
        assert!(!step.is_in_background() && step.ending() == Some(Ending::Stopped));
        assert_eq!(step.outcome.unwrap().code, None);

        let helper = |method: &str| json!({"method": method, "params": {"threadId": "h1", "turn": {"id": "t9"}}});
        talk.hear(&[helper("turn/started")]);
        talk.obey(Command::StopTask("h1".to_owned()));
        assert_eq!(talk.last()["method"], "turn/interrupt");
        assert_eq!(
            talk.last()["params"],
            json!({"threadId": "h1", "turnId": "t9"})
        );
        assert_eq!(
            talk.refuse("turn/interrupt", "no turn"),
            [Event::Problem("Couldn't stop: no turn".to_owned())]
        );
    }

    fn command(id: &str, status: &str, code: Option<i64>) -> Value {
        json!({"type": "commandExecution", "id": id, "command": "npm run dev",
            "commandActions": [], "status": status, "exitCode": code})
    }

    #[test]
    fn only_a_confirmed_stop_changes_how_a_command_ended() {
        let (list, stop) = (
            "thread/backgroundTerminals/list",
            "thread/backgroundTerminals/terminate",
        );
        let ended = || completed(command("c1", "failed", Some(1)));
        let ways = [
            (json!({"result": {"terminated": true}}), Ending::Stopped),
            (json!({"result": {"terminated": false}}), Ending::Failed),
            (json!({"error": {"message": "gone"}}), Ending::Failed),
        ];
        for (answer, ending) in ways {
            for is_early in [true, false] {
                let mut talk = Talk::open();
                talk.hear(&[began("a"), started(command("c1", "inProgress", None))]);
                talk.hear(&[done("a", "completed")]);
                let runs = json!({"data": [{"itemId": "c1", "processId": "7"}]});
                talk.answer(list, runs.clone());
                talk.obey(Command::StopTask("c1".to_owned()));
                talk.answer(list, runs);
                let told = if is_early {
                    assert_eq!(talk.hear(&[ended()]), []);
                    talk.back(stop, answer.clone())
                } else {
                    talk.back(stop, answer.clone());
                    talk.hear(&[ended()])
                };
                let Event::Step(step) = &told[0] else {
                    panic!("the end of the command is not told");
                };
                assert_eq!(step.ending(), Some(ending));
                let outcome = step.outcome.as_ref().unwrap();
                assert_eq!(outcome.code, (ending == Ending::Failed).then_some(1));
                assert_eq!(outcome.is_final, ending == Ending::Stopped);
            }
        }
    }

    #[test]
    fn a_confirmed_stop_of_all_commands_changes_how_they_ended() {
        let list = "thread/backgroundTerminals/list";
        let clean = "thread/backgroundTerminals/clean";
        for (answer, ending) in [
            (json!({"result": {}}), Ending::Stopped),
            (json!({"error": {"message": "gone"}}), Ending::Failed),
        ] {
            let mut talk = Talk::open();
            talk.hear(&[began("a"), started(command("c1", "inProgress", None))]);
            talk.hear(&[done("a", "completed")]);
            talk.answer(list, json!({"data": [{"itemId": "c1", "processId": "7"}]}));
            talk.send("m1", "/stop");
            assert_eq!(
                talk.hear(&[completed(command("c1", "failed", Some(1)))]),
                []
            );
            let told = talk.back(clean, answer);
            let mut ends = told.iter().filter_map(|event| match event {
                Event::Step(step) => step.ending(),
                _ => None,
            });
            assert_eq!(ends.next(), Some(ending));
        }
    }

    #[test]
    fn helpers_that_go_on_after_the_turn_are_told() {
        let mut talk = Talk::open();
        let helper = |method: &str| json!({"method": method, "params": {"threadId": "h1", "turn": {"id": "t9"}}});
        talk.hear(&[began("a"), helper("turn/started")]);
        let told = talk.hear(&[done("a", "completed")]);
        assert!(told.contains(&Event::StillRuns(1)));
        assert_eq!(
            talk.hear(&[helper("turn/completed")]),
            [Event::StillRuns(0)]
        );
    }

    #[test]
    fn what_a_blocked_step_says_is_not_said_above_the_box_too() {
        let review = |status: &str| {
            told(
                "item/autoApprovalReview/completed",
                json!({"turnId": "a", "reviewId": "r1", "targetItemId": null,
                    "review": {"status": status, "rationale": "It pushes by force"},
                    "action": {"type": "command"}}),
            )
        };
        let warning = told(
            "guardianWarning",
            json!({"message": "Automatic approval review denied (risk: high): It pushes by force"}),
        );
        for (status, has_step, is_said_once) in [
            ("denied", true, true),
            ("denied", false, false),
            ("approved", false, true),
            ("timedOut", true, false),
        ] {
            let mut talk = Talk::open();
            talk.hear(&[began("a")]);
            if has_step {
                talk.hear(&[started(command("c1", "inProgress", None))]);
            }
            let events = talk.hear(&[warning.clone(), review(status)]);
            assert_eq!(events.last() == Some(&problem("")), is_said_once);
        }
    }

    #[test]
    fn what_the_live_list_does_not_know_is_not_stopped() {
        let mut talk = Talk::open();
        let list = "thread/backgroundTerminals/list";
        for id in ["c0", "7"] {
            talk.obey(Command::StopTask(id.to_owned()));
            assert_eq!(talk.last()["method"], list);
            let runs = json!({"data": [{"itemId": "c1", "processId": "7"}]});
            let running = vec![("c1".to_owned(), "7".to_owned())];
            assert!(
                talk.answer(list, runs)
                    .contains(&Event::Background(running))
            );
            assert_eq!(talk.last()["method"], list);
        }
        talk.obey(Command::StopTask("c1".to_owned()));
        talk.answer(list, json!({"data": [{"itemId": "c1", "processId": "8"}]}));
        assert_eq!(talk.last()["params"]["processId"], "8");
    }

    #[test]
    fn what_the_reviewer_refused_can_be_allowed_once_more() {
        let mut talk = Talk::open();
        let running = json!({"type": "commandExecution", "id": "c2", "command": "npm install",
            "commandActions": [], "status": "inProgress"});
        talk.hear(&[began("a"), started(running)]);
        let review = |status: &str, item: Value, action: Value| {
            told(
                "item/autoApprovalReview/completed",
                json!({"turnId": "a", "reviewId": "r1", "targetItemId": item,
                    "startedAtMs": 1, "completedAtMs": 2, "decisionSource": "agent",
                    "review": {"status": status, "riskLevel": "high",
                        "userAuthorization": "low", "rationale": "It pushes by force"},
                    "action": action}),
            )
        };
        let push = json!({"type": "command", "source": "unifiedExec",
            "command": "git push --force", "cwd": "C:\\orchard"});
        let reach = json!({"type": "networkAccess", "target": "https://a.com:443",
            "host": "a.com", "protocol": "socks5Tcp", "port": 443});
        let blocked = |id: &str| Event::Blocked {
            id: id.to_owned(),
            why: "It pushes by force".to_owned(),
        };
        assert_eq!(
            talk.hear(&[
                review("approved", json!("c0"), push.clone()),
                review("denied", json!("c1"), push),
                review("denied", Value::Null, reach),
            ]),
            [blocked("c1"), blocked("c2")]
        );
        let approve = "thread/approveGuardianDeniedAction";
        let retry = |id: &str| Command::Retry {
            id: id.to_owned(),
            words: "Once more".to_owned(),
        };
        assert_eq!(talk.obey(retry("c1")), []);
        assert_eq!(talk.last()["method"], "thread/approveGuardianDeniedAction");
        assert_eq!(
            talk.last()["params"],
            json!({"threadId": "t1", "event": {
                "id": "r1", "turn_id": "a", "target_item_id": "c1",
                "started_at_ms": 1, "completed_at_ms": 2, "decision_source": "agent",
                "status": "denied", "risk_level": "high", "user_authorization": "low",
                "rationale": "It pushes by force",
                "action": {"type": "command", "source": "unified_exec",
                    "command": "git push --force", "cwd": "C:\\orchard"}}})
        );
        assert_eq!(
            talk.answer(approve, json!({})),
            [Event::Allowed("c1".to_owned())]
        );
        talk.obey(retry("c2"));
        let event = &talk.last()["params"]["event"];
        assert_eq!(event["action"]["type"], "network_access");
        assert_eq!(event["action"]["protocol"], "socks5_tcp");
        assert_eq!(
            talk.refuse(approve, "too late"),
            [Event::Problem("Couldn't allow: too late".to_owned())]
        );
        let known = talk.sent.len();
        talk.obey(retry("c1"));
        assert_eq!(talk.sent.len(), known);
        talk.obey(retry("c2"));
        assert_eq!(
            talk.last()["params"]["event"]["target_item_id"],
            Value::Null
        );
        assert_eq!(talk.sent.len(), known + 1);

        let other = || command("c3", "inProgress", None);
        talk.hear(&[started(other())]);
        let unsure = || review("denied", Value::Null, json!({"type": "networkAccess"}));
        assert_eq!(talk.hear(&[unsure()]), []);
        talk.hear(&[completed(command("c2", "completed", Some(0)))]);
        assert_eq!(talk.hear(&[unsure()]), [blocked("c3")]);
    }

    #[test]
    fn what_is_not_known_is_refused_or_left_alone() {
        let mut talk = Talk::open();
        let events = talk.hear(&[
            json!({"id": 3, "method": "item/tool/call", "params": {}}),
            json!({"method": "turn/started", "params": {"threadId": "helper", "turn": {"id": "h"}}}),
            told("something/new", json!({})),
            started(json!({"type": "somethingNew", "id": "n"})),
            json!({"id": 99, "result": {}}),
        ]);
        assert_eq!(events, []);
        assert!(talk.last()["error"].is_object());
    }

    #[test]
    fn what_is_written_live_gives_way_to_what_is_saved() {
        let mut talk = Talk::open();
        let mut shown = Conversation::default();
        let path = std::env::temp_dir().join(format!("lattice-codex-live-{}", std::process::id()));
        let mut saved = String::new();
        let mut from = 0;
        let mut save = |shown: &mut Conversation, lines: &[Value]| {
            for line in lines {
                let kind = if line["type"] == "item_completed" {
                    "event_msg"
                } else {
                    "response_item"
                };
                saved += &format!("{}\n", json!({"type": kind, "payload": line}));
            }
            fs::write(&path, &saved).unwrap();
            let read = transcript::read(Agent::Codex, &path, from).unwrap();
            from = read.read_to;
            shown.take(read);
        };
        let message = |role: &str, phase: &str, text: &str| json!({"type": "message", "role": role, "phase": phase, "content": [{"text": text}]});
        save(&mut shown, &[message("user", "", "Before")]);
        shown.say("m1".to_owned(), "Look".to_owned());
        talk.send("m1", "Look");
        let command = |status: &str| {
            json!({"type": "commandExecution", "id": "c1", "command": "bash -lc ls", "status": status,
                "commandActions": [{"type": "unknown", "command": "ls"}], "aggregatedOutput": "no", "exitCode": 3, "durationMs": 9})
        };
        for event in talk.hear(&[
            began("a"),
            you("m1"),
            written("x", "I will "),
            written("x", "look"),
            completed(json!({"type": "agentMessage", "id": "x", "text": "I will look", "phase": "commentary"})),
            started(command("inProgress")),
        ]) {
            shown.hear(event);
        }
        save(
            &mut shown,
            &[
                message("user", "", "Look"),
                message("assistant", "commentary", "I will look"),
                json!({"type": "function_call", "call_id": "c1", "name": "exec_command", "arguments": "{\"cmd\":\"ls\"}"}),
            ],
        );
        assert!(!shown.is_live());
        assert!(matches!(shown.entries.last(), Some(Entry::Step(step))
            if step.name == "Shell" && step.outcome.is_none()));
        for event in talk.hear(&[
            completed(command("failed")),
            written("y", "Here it is\n"),
            told(
                "item/plan/delta",
                json!({"itemId": "p", "delta": "# The plan\n"}),
            ),
            completed(json!({"type": "agentMessage", "id": "y", "text": "Here it is\n", "phase": "final_answer"})),
            completed(json!({"type": "plan", "id": "p", "text": "# The plan\n"})),
            completed(json!({"type": "agentMessage", "id": "q", "text": "Which one?", "phase": "final_answer", "delivery": "async"})),
            done("a", "completed"),
        ]) {
            shown.hear(event);
        }
        shown.finish();
        save(
            &mut shown,
            &[
                json!({"type": "item_completed", "item": {"type": "CommandExecution", "id": "c1",
                    "command": ["bash", "-lc", "ls"], "parsed_cmd": [{"type": "unknown", "cmd": "ls"}],
                    "status": "failed", "aggregated_output": "no", "exit_code": 3, "duration": {"secs": 0, "nanos": 9_000_000}}}),
                json!({"type": "function_call_output", "call_id": "c1",
                    "output": "Chunk ID: 1\nWall time: 0.1 seconds\nProcess exited with code 3\nOutput:\nno"}),
                message(
                    "assistant",
                    "final_answer",
                    "Here it is\n<proposed_plan>\n# The plan\n</proposed_plan>\n",
                ),
                json!({"type": "function_call", "call_id": "q", "name": "request_user_input_async", "arguments": "{}"}),
                json!({"type": "item_completed", "item": {"type": "AgentMessage", "id": "q", "phase": "final_answer",
                    "delivery": "async", "content": [{"type": "Text", "text": "Which one?"}]}}),
            ],
        );
        let whole = transcript::read(Agent::Codex, &path, 0).unwrap();
        assert_eq!(shown.entries, whole.entries);
        assert_eq!(whole.entries.len(), 7);
        assert!(matches!(&whole.entries[3], Entry::Step(step)
            if step.name == "Shell" && step.outcome.as_ref().unwrap().code == Some(3)));
        fs::remove_file(path).unwrap();
    }
}
