use super::rpc::{Out, Protocol};
use super::{
    Answer, Asked, Command, Event, Model, Offer, Offers, Status, list, offer, picked, questions,
    refused, text, told_apart, unnamed,
};
use crate::agents::proposal;
use crate::agents::steps::{self, Ending, Outcome, Step};
use crate::base64;
use crate::lsp::text::uri;
use crate::tools;
use beacon_core::PermissionKind;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::{fs, mem};

const OLDEST: [u32; 3] = [1, 6, 2];
const EFFORTS: [&str; 6] = ["none", "low", "medium", "high", "xhigh", "max"];
const UNCHECKED: &str = "skip";
const GO_AHEAD: &str = "The plan is approved. Go ahead.";

enum Waits {
    Hello,
    List,
    Resume,
    Setting(Setting),
}

struct Setting {
    what: &'static str,
    value: String,
    message: String,
}

struct Prompt {
    call: u64,
    message: String,
}

struct Request {
    id: Value,
    params: Value,
}

#[derive(Default)]
pub struct Antigravity {
    id: String,
    folder: String,
    servers: Vec<Value>,
    about: String,
    known: Status,
    status: Status,
    offers: Offers,
    options: HashMap<String, String>,
    variants: Vec<String>,
    usual_mode: String,
    applied: Option<bool>,
    is_ahead: bool,
    is_ready: bool,
    waits: Option<(u64, Waits)>,
    settings: VecDeque<Setting>,
    later: VecDeque<Command>,
    prompts: VecDeque<Prompt>,
    answered: u64,
    open: Option<String>,
    requests: Vec<Request>,
    refused: HashSet<String>,
    plan: Option<(String, String)>,
    stops: usize,
}

fn media_type(path: &Path) -> String {
    let ending = path.extension().unwrap_or_default().to_string_lossy();
    let ending = ending.to_lowercase();
    match ending.as_str() {
        "pdf" => "application/pdf".to_owned(),
        "mp3" => "audio/mpeg".to_owned(),
        "m4a" => "audio/mp4".to_owned(),
        "aac" | "flac" | "ogg" | "wav" => format!("audio/{ending}"),
        "mov" => "video/quicktime".to_owned(),
        "mpg" => "video/mpeg".to_owned(),
        "mp4" | "mpeg" | "webm" => format!("video/{ending}"),
        "jpg" => "image/jpeg".to_owned(),
        _ => format!("image/{ending}"),
    }
}

fn attached(path: &Path, data: String) -> Value {
    let kind = media_type(path);
    match kind.split_once('/') {
        Some((block @ ("image" | "audio"), _)) => {
            json!({"type": block, "mimeType": kind, "data": data})
        }
        _ => json!({
            "type": "resource",
            "resource": {"uri": uri(path), "mimeType": kind, "blob": data}
        }),
    }
}

pub(super) fn hello() -> Value {
    json!({
        "protocolVersion": 1,
        "clientCapabilities": {"elicitation": {"form": {}}},
        "clientInfo": {"name": "lattice", "version": env!("CARGO_PKG_VERSION")}
    })
}

pub(super) fn outdated(message: &Value) -> Option<String> {
    let version = message["result"]["agentInfo"]["version"]
        .as_str()
        .unwrap_or_default();
    let numbers = version
        .split('.')
        .filter_map(|number| number.parse().ok())
        .collect::<Vec<u32>>();
    (numbers[..] < OLDEST[..])
        .then(|| format!("Unsupported in agent version {version}. Update the agent and try again"))
}

pub(super) fn trouble(error: &Value) -> String {
    match error["code"].as_i64() {
        Some(-32000) => "You are signed out. Sign in from the terminal, then try again".to_owned(),
        Some(-32002) => "The agent no longer has the conversation".to_owned(),
        _ => error["message"]
            .as_str()
            .unwrap_or("The agent gave no reason")
            .to_owned(),
    }
}

fn taken(message: String, out: &mut Out) {
    if !message.is_empty() {
        out.tell(Event::Taken(message));
    }
}

fn wrote(open: Option<String>, out: &mut Out) {
    if let Some(at) = open {
        out.tell(Event::Wrote {
            at,
            text: None,
            on_the_way: false,
        });
    }
}

fn offered(choice: &Value) -> Option<Offer> {
    let key = choice["value"].as_str()?;
    let name = choice["name"].as_str().unwrap_or(key);
    Some(offer(key, name, &text(&choice["description"])))
}

fn is_command(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | ':'))
}

impl Request {
    fn key(&self) -> String {
        self.id.to_string()
    }

    fn step(&self) -> &str {
        self.params["toolCallId"]
            .as_str()
            .or(self.params["toolCall"]["toolCallId"].as_str())
            .unwrap_or_default()
    }

    fn is_question(&self) -> bool {
        self.params["requestedSchema"].is_object()
    }

    fn picks(&self, kind: &str) -> Value {
        let option = list(&self.params["options"]).find(|option| option["kind"] == kind);
        json!({"outcome": option.map_or(json!({"outcome": "cancelled"}), |option| {
            json!({"outcome": "selected", "optionId": option["optionId"]})
        })})
    }

    fn fields(&self) -> impl Iterator<Item = (&String, &Value, &str, &[Value])> {
        self.params["requestedSchema"]["properties"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(name, _)| !name.ends_with("_other"))
            .map(|(name, field)| {
                let choices = field["oneOf"]
                    .as_array()
                    .or(field["items"]["anyOf"].as_array());
                (
                    name,
                    field,
                    field["title"].as_str().unwrap_or(name),
                    choices.map(Vec::as_slice).unwrap_or_default(),
                )
            })
    }

    fn asked(&self) -> Vec<String> {
        let fields = self.fields();
        told_apart(fields.map(|(name, _, title, _)| (title.to_owned(), name.clone())))
    }

    fn questions(&self) -> Value {
        let asked = self.asked().into_iter().zip(self.fields());
        questions(asked.map(|(question, (_, field, _, choices))| {
            let options = choices.iter().filter_map(|choice| {
                let label = choice["title"].as_str()?.to_owned();
                Some((label, text(&choice["description"])))
            });
            let is_several = field["type"] == "array";
            (question, String::new(), is_several, options.collect())
        }))
    }

    fn reply(&self, given: &Map<String, Value>) -> Value {
        let mut content = Map::new();
        for (question, (name, field, _, choices)) in self.asked().iter().zip(self.fields()) {
            let Some(mut said) = given.get(question).and_then(Value::as_str) else {
                continue;
            };
            let mut chosen = Vec::new();
            while !said.is_empty()
                && let Some((at, rest)) = picked(
                    said,
                    choices
                        .iter()
                        .map(|choice| choice["title"].as_str().unwrap_or_default()),
                )
            {
                chosen.push(choices[at]["const"].clone());
                said = rest;
            }
            if !said.is_empty() {
                let is_free = choices.is_empty();
                content.insert(
                    format!("{name}{}", if is_free { "" } else { "_other" }),
                    said.into(),
                );
            }
            if !chosen.is_empty() {
                let chosen = if field["type"] == "array" {
                    chosen.into()
                } else {
                    chosen.swap_remove(0)
                };
                content.insert(name.clone(), chosen);
            }
        }
        json!({"action": "accept", "content": content})
    }
}

impl Antigravity {
    pub fn new(id: String, folder: String, known: Status) -> Self {
        Self {
            id,
            folder,
            known,
            usual_mode: "default".to_owned(),
            ..Self::default()
        }
    }

    pub fn with(mut self, servers: Vec<Value>, about: String) -> Self {
        (self.servers, self.about) = (servers, about);
        self
    }

    pub fn ahead(mut self) -> Self {
        self.is_ahead = true;
        self
    }

    fn is_unchecked(&self) -> bool {
        self.known.mode.as_deref() == Some(UNCHECKED)
    }

    fn met(&mut self, message: &Value, out: &mut Out) {
        if let Some(problem) = outdated(message) {
            out.tell(Event::Gone(Some(problem)));
        } else if self.is_ahead {
            let call = out.ask("session/list", json!({"cwd": self.folder}));
            self.waits = Some((call, Waits::List));
        } else {
            self.resume(out);
        }
    }

    fn resume(&mut self, out: &mut Out) {
        let mut asked =
            json!({"sessionId": self.id, "cwd": self.folder, "mcpServers": self.servers});
        if !self.about.is_empty() {
            asked["_meta"] = json!({"antigravity": {"systemPrompt": {"append": self.about}}});
        }
        let call = out.ask("session/resume", asked);
        self.waits = Some((call, Waits::Resume));
    }

    fn resumed(&mut self, message: &Value, out: &mut Out) {
        self.variants = list(&message["result"]["models"]["availableModels"])
            .filter_map(|model| model["modelId"].as_str().map(str::to_owned))
            .collect();
        self.read_options(&message["result"]["configOptions"], out);
        self.choose_all(self.known.clone(), out);
    }

    fn choose_all(&mut self, wanted: Status, out: &mut Out) {
        self.choose(wanted.model.as_deref(), wanted.effort, String::new());
        self.want("mode", wanted.mode.filter(|mode| mode != UNCHECKED));
        self.go_on(out);
    }

    fn want(&mut self, what: &'static str, value: Option<String>) {
        self.settings.extend(value.map(|value| Setting {
            what,
            value,
            message: String::new(),
        }));
    }

    fn choose(&mut self, model: Option<&str>, effort: Option<String>, message: String) {
        let split = model.and_then(|model| {
            self.offers.models.iter().flatten().find_map(|known| {
                let effort = model.strip_prefix(&known.key)?.strip_prefix('-')?;
                let effort = known.efforts.iter().find(|one| *one == effort)?;
                Some((known.key.clone(), effort.clone()))
            })
        });
        let (model, own) = match split {
            Some((model, effort)) => (Some(model), Some(effort)),
            None => (model.map(str::to_owned), None),
        };
        self.want("model", model);
        let effort = effort.filter(|effort| !effort.is_empty());
        self.want("thought_level", effort.or(own));
        if let Some(last) = self.settings.back_mut() {
            last.message = message;
        }
    }

    fn end_message(&self, ending: Ending, out: &mut Out) {
        if self.prompts.is_empty() {
            out.tell(Event::Over(ending));
        }
    }

    fn refuse(&self, id: String, problem: String, out: &mut Out) {
        out.tell(Event::Problem(problem));
        out.tell(Event::Refused(id));
        self.end_message(Ending::Failed, out);
    }

    fn give_back(&mut self, ending: Ending, out: &mut Out) {
        let refused = refused(&mut self.later);
        if !refused.is_empty() {
            out.events.extend(refused);
            self.end_message(ending, out);
        }
    }

    fn settle(&self, message: String, out: &mut Out) {
        if !message.is_empty() {
            taken(message, out);
            self.end_message(Ending::Done, out);
        }
    }

    fn go_on(&mut self, out: &mut Out) {
        while self.waits.is_none() {
            if let Some(setting) = self.settings.pop_front() {
                if self.options.get(setting.what) == Some(&setting.value) {
                    self.settle(setting.message, out);
                    continue;
                }
                let call = out.ask(
                    "session/set_config_option",
                    json!({"sessionId": self.id, "configId": setting.what, "value": setting.value}),
                );
                self.waits = Some((call, Waits::Setting(setting)));
            } else if !self.is_ready {
                self.is_ready = true;
                out.tell(Event::Ready);
                out.tell(Event::Status(self.status.clone()));
                out.tell(Event::Offers(self.offers.clone()));
            } else if let Some(is_applied) = self.applied.take() {
                out.tell(Event::Applied(is_applied));
            } else if let Some(command) = self.later.pop_front() {
                self.obey(command, out);
            } else {
                return;
            }
        }
    }

    fn set(&mut self, setting: Setting, message: &Value, out: &mut Out) {
        self.read_options(&message["result"]["configOptions"], out);
        if self.options.get(setting.what) == Some(&setting.value) {
            self.settle(setting.message, out);
        } else {
            let what = match setting.what {
                "thought_level" => "effort",
                what => what,
            };
            let why = message["error"]["message"].as_str();
            let problem = format!(
                "Couldn't change {what} to {}{}",
                setting.value,
                why.map_or(String::new(), |why| format!(": {why}"))
            );
            if what == "mode" && !self.is_ready {
                return out.tell(Event::Gone(Some(problem)));
            }
            if setting.message.is_empty() {
                self.applied = self.applied.map(|_| false);
                out.tell(Event::Problem(problem));
            } else {
                self.refuse(setting.message, problem, out);
            }
            if what == "mode" {
                self.later.retain(|command| match command {
                    Command::Answer { key, .. } => {
                        out.tell(Event::Settled(key.clone()));
                        false
                    }
                    _ => true,
                });
                self.give_back(Ending::Failed, out);
            }
        }
        self.go_on(out);
    }

    fn read_options(&mut self, options: &Value, out: &mut Out) {
        let Some(options) = options.as_array() else {
            return;
        };
        self.options.clear();
        let mut offers = self.offers.clone();
        for option in options {
            let (Some(id), Some(current)) =
                (option["id"].as_str(), option["currentValue"].as_str())
            else {
                continue;
            };
            self.options.insert(id.to_owned(), current.to_owned());
            let choices = list(&option["options"]).filter_map(offered);
            match id {
                "model" => {
                    offers.models = Some(choices.map(|choice| self.model(choice)).collect());
                }
                "mode" => offers.modes = Some(choices.collect()),
                _ => {}
            }
        }
        self.offer(offers, out);
        self.learn(Status::default(), out);
    }

    fn model(&self, choice: Offer) -> Model {
        let efforts = EFFORTS
            .iter()
            .filter(|effort| self.variants.contains(&format!("{}-{effort}", choice.key)));
        Model {
            efforts: efforts.map(|&effort| effort.to_owned()).collect(),
            key: choice.key,
            name: choice.name,
            about: choice.about,
            ..Model::default()
        }
    }

    fn offer(&mut self, offers: Offers, out: &mut Out) {
        if self.is_ready && offers != self.offers {
            out.tell(Event::Offers(offers.clone()));
        }
        self.offers = offers;
    }

    fn learn(&mut self, news: Status, out: &mut Out) {
        let option = |what: &str| self.options.get(what).cloned();
        let mode = option("mode");
        let mut status = self.status.clone();
        status.take(news);
        status.take(Status {
            model: option("model"),
            effort: Some(option("thought_level").unwrap_or_default()),
            mode: if self.is_unchecked() {
                Some(UNCHECKED.to_owned())
            } else {
                mode.clone()
            },
            ..Status::default()
        });
        if self.is_ready && status != self.status {
            out.tell(Event::Status(status.clone()));
        }
        self.status = status;
        if let Some(mode) = mode.filter(|mode| mode != "plan") {
            self.usual_mode = mode;
        }
    }

    fn confirm(&mut self, out: &mut Out) {
        if let Some(prompt) = self.prompts.front_mut() {
            taken(mem::take(&mut prompt.message), out);
        }
    }

    fn send(&mut self, id: String, text: &str, pictures: &[PathBuf], out: &mut Out) {
        if let Some(line) = text.strip_prefix('/') {
            let (name, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            let commands = self.offers.commands.as_ref();
            match (name, rest.trim()) {
                ("model", model) if !model.is_empty() => {
                    self.choose(Some(model), None, id);
                    return self.go_on(out);
                }
                ("effort", effort) if !effort.is_empty() => {
                    self.choose(None, Some(effort.to_owned()), id);
                    return self.go_on(out);
                }
                _ if is_command(name)
                    && commands.is_some_and(|known| known.iter().all(|one| one.key != name)) =>
                {
                    let problem = "does not work here. Open the terminal to use it";
                    out.tell(Event::Problem(format!("/{name} {problem}")));
                    out.tell(Event::Refused(id));
                    return self.end_message(Ending::Refused, out);
                }
                _ => {}
            }
        }
        let mut blocks = Vec::new();
        for path in pictures {
            match fs::read(path) {
                Ok(bytes) => blocks.push(attached(path, base64::encode(&bytes))),
                Err(error) => {
                    let problem = format!("Couldn't read {}: {error}", path.display());
                    return self.refuse(id, problem, out);
                }
            }
        }
        if !text.is_empty() {
            blocks.push(json!({"type": "text", "text": text}));
        }
        if self.prompts.is_empty() {
            if let Some((plan, _)) = self.plan.take() {
                out.tell(Event::Settled(plan));
            }
            out.tell(Event::Began);
        }
        let call = out.ask(
            "session/prompt",
            json!({"sessionId": self.id, "prompt": blocks}),
        );
        self.prompts.push_back(Prompt { call, message: id });
    }

    fn replied(&mut self, at: usize, message: &Value, out: &mut Out) {
        self.answered += 1;
        let prompt = self.prompts.remove(at);
        if at < self.stops {
            self.stops -= 1;
        }
        let failed = |problem: &str| (Ending::Failed, Some(problem.to_owned()));
        let (ending, problem) = match message["result"]["stopReason"].as_str() {
            _ if message["error"].is_object() => failed(&trouble(&message["error"])),
            Some("cancelled") => (Ending::Stopped, None),
            Some("max_tokens") => failed("Answer too long and cut off"),
            Some("max_turn_requests") => {
                failed("The turn ended because it exceeded the request limit")
            }
            Some("refusal") => failed("The model declined to continue"),
            _ => (Ending::Done, None),
        };
        let id = prompt.map(|prompt| prompt.message).unwrap_or_default();
        let is_taken = message["error"].is_null();
        if is_taken {
            taken(id.clone(), out);
        }
        out.events.extend(problem.map(Event::Problem));
        if !is_taken && !id.is_empty() {
            out.tell(Event::Refused(id));
        }
        if self.prompts.is_empty() {
            self.over(ending, out);
        } else if ending == Ending::Done {
            self.confirm(out);
        }
    }

    fn over(&mut self, ending: Ending, out: &mut Out) {
        let open = self.open.take();
        if ending == Ending::Done {
            wrote(open, out);
        } else {
            self.plan = None;
        }
        for request in mem::take(&mut self.requests) {
            out.tell(Event::Settled(request.key()));
        }
        self.stops = 0;
        self.refused.clear();
        out.tell(Event::Over(ending));
        if let Some((key, plan)) = &self.plan {
            out.tell(Event::Asks(Asked {
                plan: Some(plan.clone()),
                ..Asked::new(key, PermissionKind::Plan, "write_file", json!({}))
            }));
        }
        self.go_on(out);
    }

    fn write(&mut self, update: &Value, is_thought: bool, out: &mut Out) {
        let Some(piece) = update["content"]["text"].as_str().map(str::to_owned) else {
            return;
        };
        let at = update["messageId"]
            .as_str()
            .map_or_else(|| format!("answer-{}", self.answered), str::to_owned);
        let at = if is_thought {
            format!("thought-{at}")
        } else {
            at
        };
        self.confirm(out);
        wrote(
            self.open.replace(at.clone()).filter(|open| *open != at),
            out,
        );
        out.tell(if is_thought {
            Event::Thought { at, piece }
        } else {
            Event::Text { at, piece }
        });
    }

    fn step(&mut self, update: &Value, out: &mut Out) {
        let Some(id) = update["toolCallId"].as_str() else {
            return;
        };
        self.confirm(out);
        let input = &update["rawInput"];
        let mut step = update["name"].as_str().map_or_else(Step::default, |name| {
            let args = input.as_object().into_iter().flatten();
            let args = args
                .map(|(name, value)| (name.clone(), value.to_string().into()))
                .collect::<Map<_, _>>();
            steps::antigravity(&json!({"name": name, "args": args}), 0)
        });
        step.id = id.to_owned();
        let status = match update["status"].as_str() {
            Some("completed") => "DONE",
            Some("failed") if self.stops > 0 => "CANCELED",
            Some("failed") => "ERROR",
            _ => return out.tell(Event::Step(step)),
        };
        step.end(self.outcome(id, status, update));
        self.requests.retain(|request| {
            let stays = request.step() != id;
            if !stays {
                out.tell(Event::Settled(request.key()));
            }
            stays
        });
        let mut texts = list(&update["content"]).filter_map(|part| part["newText"].as_str());
        if status == "DONE"
            && input["ArtifactMetadata"]["RequestFeedback"] == true
            && let Some(plan) = texts.next()
        {
            self.plan = Some((id.to_owned(), plan.to_owned()));
        }
        out.tell(Event::Step(step));
    }

    fn outcome(&mut self, id: &str, status: &str, update: &Value) -> Outcome {
        let parts = || list(&update["content"]).map(|part| &part["content"]);
        let said = parts()
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>();
        let mut outcome = steps::antigravity_output(&json!({
            "status": status,
            "content": said.join("\n"),
            "exit_code": update["rawOutput"]["exit_code"]
        }));
        outcome.pictures = parts().filter_map(steps::picture).collect();
        if self.refused.remove(id) {
            outcome.ending = Ending::Refused;
        }
        outcome
    }

    fn update(&mut self, update: &Value, out: &mut Out) {
        match update["sessionUpdate"].as_str() {
            Some("agent_message_chunk") => self.write(update, false, out),
            Some("agent_thought_chunk") => self.write(update, true, out),
            Some("tool_call" | "tool_call_update") => self.step(update, out),
            Some("usage_update") => {
                if update["_meta"]["antigravity"]["turnUsage"].is_object() {
                    self.confirm(out);
                    wrote(self.open.take(), out);
                }
                let status = Status {
                    used: update["used"].as_u64(),
                    window: update["size"].as_u64(),
                    ..Status::default()
                };
                self.learn(status, out);
            }
            Some("config_option_update") => self.read_options(&update["configOptions"], out),
            Some("current_mode_update") => {
                let mode = update["currentModeId"].as_str();
                self.options
                    .extend(mode.map(|mode| ("mode".to_owned(), mode.to_owned())));
                self.learn(Status::default(), out);
            }
            Some("available_commands_update") => {
                let commands = list(&update["availableCommands"]).filter_map(|command| {
                    let name = command["name"].as_str()?;
                    let about = text(&command["description"]);
                    Some(offer(name, &format!("/{name}"), &about))
                });
                let offers = Offers {
                    commands: Some(commands.collect()),
                    ..self.offers.clone()
                };
                self.offer(offers, out);
            }
            _ => {}
        }
    }

    fn shaped(&self, call: &Value) -> (String, Value) {
        let input = &call["rawInput"];
        let (name, input) = match call["name"].as_str().unwrap_or("Tool") {
            "run_command" => {
                let mut fields = input.as_object().cloned().unwrap_or_default();
                for (from, to) in [("CommandLine", "command"), ("toolSummary", "description")] {
                    let value = fields.remove(from);
                    fields.extend(value.map(|value| (to.to_owned(), value)));
                }
                fields.remove("WaitMsBeforeAsync");
                fields.remove("NotificationTimeoutSeconds");
                let shell = if self.folder.starts_with('/') {
                    "Bash"
                } else {
                    "PowerShell"
                };
                (shell, fields.into())
            }
            "edit_file" => {
                let swapped = steps::swapped(&json!({ "args": input }));
                let (old, new) = swapped.into_iter().unzip::<_, _, Vec<_>, Vec<_>>();
                (
                    "Edit",
                    json!({
                        "file_path": input["Path"],
                        "old_string": old.join("\n"),
                        "new_string": new.join("\n")
                    }),
                )
            }
            "write_file" => (
                "Write",
                json!({"file_path": input["Path"], "content": input["Content"]}),
            ),
            "call_mcp_tool" => {
                let (server, tool) = (text(&input["ServerName"]), text(&input["ToolName"]));
                return (format!("mcp__{server}__{tool}"), input["Arguments"].clone());
            }
            name => (name, input.clone()),
        };
        (name.to_owned(), input)
    }

    fn asks(&mut self, request: Request, out: &mut Out) {
        let is_question = request.is_question();
        let (tool, input) = if is_question {
            ("ask_question".to_owned(), request.questions())
        } else {
            self.shaped(&request.params["toolCall"])
        };
        let kind = if is_question {
            PermissionKind::Question
        } else {
            PermissionKind::Tool
        };
        let call = &request.params["toolCall"];
        out.tell(Event::Asks(Asked {
            changes: proposal::antigravity(&text(&call["name"]), &call["rawInput"]),
            lasting: list(&request.params["options"])
                .filter(|option| option["kind"] == "allow_always")
                .filter_map(|option| {
                    let text = |name: &str| option[name].as_str().map(str::to_owned);
                    Some((text("optionId")?, text("name")?))
                })
                .collect(),
            why: tools::why(&tool).map(str::to_owned),
            ..Asked::new(&request.key(), kind, &tool, input)
        }));
        self.requests.push(request);
    }

    fn answer(&mut self, key: &str, answer: Answer, out: &mut Out) {
        if self.plan.take_if(|(plan, _)| plan == key).is_some() {
            return self.answer_plan(answer, out);
        }
        let Some(at) = self
            .requests
            .iter()
            .position(|request| request.key() == key)
        else {
            return;
        };
        let request = self.requests.remove(at);
        let (message, stop) = match answer {
            Answer::Allow => {
                return out.answer(&request.id, request.picks("allow_once"));
            }
            Answer::Lasting(option) => {
                return out.answer(
                    &request.id,
                    json!({"outcome": {"outcome": "selected", "optionId": option}}),
                );
            }
            Answer::Rules(_) => return,
            Answer::Answers(given) => return out.answer(&request.id, request.reply(&given)),
            Answer::Changed(_) => (None, false),
            Answer::Deny { message, stop } => (message, stop),
        };
        self.refused.insert(request.step().to_owned());
        out.answer(
            &request.id,
            if request.is_question() {
                json!({"action": "decline"})
            } else {
                request.picks("reject_once")
            },
        );
        if stop {
            self.stop(out);
        }
        match message.map(unnamed) {
            Some(send) if self.stops > 0 => self.later.push_back(send),
            Some(send) => self.obey(send, out),
            None => {}
        }
    }

    fn answer_plan(&mut self, answer: Answer, out: &mut Out) {
        match answer {
            Answer::Deny { message, .. } => {
                if let Some(message) = message {
                    self.obey(unnamed(message), out);
                }
            }
            _ => {
                if self.options.get("mode").is_some_and(|mode| mode == "plan") {
                    self.want("mode", Some(self.usual_mode.clone()));
                    self.go_on(out);
                }
                self.obey(unnamed(GO_AHEAD.to_owned()), out);
            }
        }
    }

    fn stop(&mut self, out: &mut Out) {
        self.stops = self.prompts.len();
        self.give_back(Ending::Stopped, out);
        out.notify("session/cancel", json!({"sessionId": self.id}));
        for request in mem::take(&mut self.requests) {
            out.answer(
                &request.id,
                if request.is_question() {
                    json!({"action": "cancel"})
                } else {
                    json!({"outcome": {"outcome": "cancelled"}})
                },
            );
            out.tell(Event::Settled(request.key()));
        }
    }
}

impl Protocol for Antigravity {
    const MARKED: bool = true;

    fn begin(&mut self, out: &mut Out) {
        let call = out.ask("initialize", hello());
        self.waits = Some((call, Waits::Hello));
    }

    fn hear(&mut self, message: Value, out: &mut Out) {
        let id = message["id"].clone();
        match message["method"].as_str() {
            Some("session/update") if message["params"]["sessionId"] == self.id => {
                self.update(&message["params"]["update"], out);
            }
            Some("session/request_permission" | "elicitation/create") => {
                let params = message["params"].clone();
                self.asks(Request { id, params }, out);
            }
            Some(_) if !id.is_null() => out.refuse(&id),
            Some(_) => {}
            None => {
                let call = id.as_u64();
                let prompt = self
                    .prompts
                    .iter()
                    .position(|prompt| Some(prompt.call) == call);
                if let Some(at) = prompt {
                    return self.replied(at, &message, out);
                }
                match self.waits.take_if(|(waits, _)| Some(*waits) == call) {
                    Some((_, Waits::Hello | Waits::Resume)) if message["error"].is_object() => {
                        out.tell(Event::Gone(Some(trouble(&message["error"]))));
                    }
                    Some((_, Waits::Hello)) => self.met(&message, out),
                    Some((_, Waits::List)) if self.is_ahead => {}
                    Some((_, Waits::List)) => self.resume(out),
                    Some((_, Waits::Resume)) => self.resumed(&message, out),
                    Some((_, Waits::Setting(setting))) => self.set(setting, &message, out),
                    None => {}
                }
            }
        }
    }

    fn is_idle(&self) -> bool {
        self.is_ahead && self.waits.is_none()
    }

    fn obey(&mut self, command: Command, out: &mut Out) {
        match command {
            Command::Join {
                servers,
                about,
                known,
            } => {
                (self.servers, self.about, self.known) = (servers, about, known);
                self.is_ahead = false;
                if self.waits.is_none() {
                    self.resume(out);
                }
            }
            Command::Send { .. } | Command::Set(_) if self.waits.is_some() => {
                self.later.push_back(command);
            }
            Command::Answer { ref key, .. }
                if self.waits.is_some()
                    && self.plan.as_ref().is_some_and(|(plan, _)| plan == key) =>
            {
                self.later.push_back(command);
            }
            Command::Send { id, text, pictures } => self.send(id, &text, &pictures, out),
            Command::Set(wanted) => {
                self.applied = Some(true);
                self.choose_all(wanted, out);
            }
            Command::Stop => self.stop(out),
            Command::Answer { key, answer } => self.answer(&key, answer, out),
            Command::StopTask(_)
            | Command::Retry { .. }
            | Command::Seen { .. }
            | Command::SetUpSandbox { .. }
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
    use crate::agents::Agent;
    use crate::agents::conversation::Conversation;
    use crate::agents::transcript::{self, Entry, Transcript};

    struct Talk {
        agent: Antigravity,
        out: Out,
    }

    fn configured(model: &str, effort: &str, mode: &str) -> Value {
        let option = |id: &str, now: &str, choices: &[(&str, &str)]| {
            let choices = choices
                .iter()
                .map(|(value, name)| json!({"value": value, "name": name, "description": "About"}));
            json!({"id": id, "type": "select", "currentValue": now, "options": choices.collect::<Vec<_>>()})
        };
        let models = [
            ("gemini-4-neon", "Gemini Neon"),
            ("gemini-pro-orchestrator", "Orchestrator"),
        ];
        let modes = [
            ("default", "Default"),
            ("accept-edits", "Accept edits"),
            ("plan", "Plan"),
        ];
        let mut options = vec![
            option("model", model, &models),
            option("mode", mode, &modes),
        ];
        if !effort.is_empty() {
            options.push(option("thought_level", effort, &[("low", "Low")]));
        }
        options.into()
    }

    fn status(model: &str, effort: &str, mode: &str) -> Status {
        Status {
            model: Some(model.to_owned()),
            effort: Some(effort.to_owned()),
            mode: Some(mode.to_owned()),
            ..Status::default()
        }
    }

    fn mode(key: &str) -> Status {
        Status {
            mode: Some(key.to_owned()),
            ..Status::default()
        }
    }

    fn message(id: &str, text: &str) -> Command {
        Command::Send {
            id: id.to_owned(),
            text: text.to_owned(),
            pictures: Vec::new(),
        }
    }

    fn answer(key: &str, answer: Answer) -> Command {
        Command::Answer {
            key: key.to_owned(),
            answer,
        }
    }

    fn deny(message: Option<&str>, stop: bool) -> Answer {
        Answer::Deny {
            message: message.map(str::to_owned),
            stop,
        }
    }

    fn text(at: &str, piece: &str) -> Event {
        Event::Text {
            at: at.to_owned(),
            piece: piece.to_owned(),
        }
    }

    fn wrote(at: &str) -> Event {
        Event::Wrote {
            at: at.to_owned(),
            text: None,
            on_the_way: false,
        }
    }

    fn taken(id: &str) -> Event {
        Event::Taken(id.to_owned())
    }

    fn settled(key: &str) -> Event {
        Event::Settled(key.to_owned())
    }

    fn chunk(at: &str, text: &str) -> Value {
        json!({"sessionUpdate": "agent_message_chunk", "messageId": at, "content": {"type": "text", "text": text}})
    }

    fn call(id: &str, name: &str, status: &str, input: Value) -> Value {
        json!({"sessionUpdate": "tool_call_update", "toolCallId": id, "name": name, "status": status, "rawInput": input})
    }

    fn command(id: &str, status: &str) -> Value {
        call(
            id,
            "run_command",
            status,
            json!({"CommandLine": "echo done", "WaitMsBeforeAsync": 5000, "toolSummary": "Echo done"}),
        )
    }

    fn printed(mut update: Value, text: &str) -> Value {
        update["content"] = json!([{"type": "content", "content": {"type": "text", "text": text}}]);
        update
    }

    fn used() -> Value {
        json!({"sessionUpdate": "usage_update", "used": 24100, "size": 1048576,
            "_meta": {"antigravity": {"turnUsage": {"totalTokens": 24100}}}})
    }

    fn permission(id: &str, call: Value) -> Value {
        json!({"id": id, "method": "session/request_permission", "params": {"sessionId": "s1", "toolCall": call,
            "options": [{"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                {"optionId": "deny", "name": "Deny", "kind": "reject_once"}]}})
    }

    fn selected(id: &str, option: &str) -> Value {
        json!({"id": id, "result": {"outcome": {"outcome": "selected", "optionId": option}}})
    }

    fn ending(events: &[Event]) -> Option<Ending> {
        events.iter().find_map(|event| match event {
            Event::Step(step) => step.outcome.as_ref().map(|outcome| outcome.ending),
            _ => None,
        })
    }

    fn asked(events: Vec<Event>) -> Asked {
        let mut asked = events.into_iter().filter_map(|event| match event {
            Event::Asks(asked) => Some(asked),
            _ => None,
        });
        asked.next().unwrap()
    }

    fn saved(name: &str, lines: &[Value]) -> Transcript {
        let path = std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
        let text = lines.iter().map(|line| format!("{line}\n"));
        fs::write(&path, text.collect::<String>()).unwrap();
        let read = transcript::read(Agent::Antigravity, &path, 0).unwrap();
        fs::remove_file(path).unwrap();
        read
    }

    impl Talk {
        fn new(known: Status) -> Self {
            let mut talk = Self {
                agent: Antigravity::new("s1".to_owned(), r"C:\work".to_owned(), known),
                out: Out::default(),
            };
            talk.agent.begin(&mut talk.out);
            talk
        }

        fn ready(known: Status, mode: &str) -> Self {
            let mut talk = Self::new(known);
            talk.meet(mode);
            talk.lines();
            talk
        }

        fn idle() -> Self {
            Self::ready(Status::default(), "default")
        }

        fn working() -> Self {
            let mut talk = Self::idle();
            talk.obey(message("m1", "Go"));
            talk.lines();
            talk
        }

        fn meet(&mut self, mode: &str) -> Vec<Event> {
            self.hear(json!({"id": 1, "result": {"protocolVersion": 1, "agentInfo": {"version": "1.6.4"}}}));
            self.hear(json!({"id": 2, "result": {
                "models": {"currentModelId": "gemini-4-neon-high", "availableModels": [
                    {"modelId": "gemini-4-neon-high"}, {"modelId": "gemini-4-neon-low"},
                    {"modelId": "gemini-pro-orchestrator"}]},
                "configOptions": configured("gemini-4-neon", "high", mode)}}))
        }

        fn events(&mut self) -> Vec<Event> {
            mem::take(&mut self.out.events)
        }

        fn lines(&mut self) -> Vec<Value> {
            mem::take(&mut self.out.lines)
        }

        fn hear(&mut self, message: Value) -> Vec<Event> {
            self.agent.hear(message, &mut self.out);
            self.events()
        }

        fn update(&mut self, update: Value) -> Vec<Event> {
            self.hear(json!({"method": "session/update", "params": {"sessionId": "s1", "update": update}}))
        }

        fn ends(&mut self, call: u64, reason: &str) -> Vec<Event> {
            self.hear(json!({"id": call, "result": {"stopReason": reason}}))
        }

        fn obey(&mut self, command: Command) -> Vec<Event> {
            self.agent.obey(command, &mut self.out);
            self.events()
        }
    }

    #[test]
    fn the_settings_of_the_terminal_are_carried_over_before_the_first_message() {
        let mut talk = Talk::new(Status {
            model: Some("gemini-4-neon-low".to_owned()),
            mode: Some("accept-edits".to_owned()),
            ..Status::default()
        });
        assert_eq!(
            talk.lines()[0]["params"]["clientCapabilities"],
            json!({"elicitation": {"form": {}}})
        );
        assert_eq!(talk.meet("default"), []);
        talk.obey(message("m1", "Hi"));
        let lines = talk.lines();
        assert_eq!(
            lines,
            [
                json!({"id": 2, "method": "session/resume", "params": {"sessionId": "s1", "cwd": r"C:\work", "mcpServers": []}}),
                json!({"id": 3, "method": "session/set_config_option", "params": {"sessionId": "s1", "configId": "thought_level", "value": "low"}}),
            ]
        );
        let options = configured("gemini-4-neon", "low", "default");
        talk.hear(json!({"id": 3, "result": {"configOptions": options}}));
        assert_eq!(talk.lines()[0]["params"]["value"], "accept-edits");
        let options = configured("gemini-4-neon", "low", "accept-edits");
        let events = talk.hear(json!({"id": 4, "result": {"configOptions": options}}));
        assert_eq!(events[0], Event::Ready);
        assert_eq!(
            events[1],
            Event::Status(status("gemini-4-neon", "low", "accept-edits"))
        );
        let Event::Offers(offers) = &events[2] else {
            panic!("nothing is offered");
        };
        let models = offers.models.as_ref().unwrap();
        assert_eq!(models[0].efforts, ["low", "high"]);
        assert!(models[1].efforts.is_empty());
        assert_eq!(offers.modes.as_ref().unwrap()[1].name, "Accept edits");
        assert_eq!(events[3], Event::Began);
        assert_eq!(talk.lines()[0]["method"], "session/prompt");
    }

    #[test]
    fn a_program_started_ahead_opens_the_session_only_once_you_send() {
        let hello = json!({"id": 1, "result": {"agentInfo": {"version": "1.6.4"}}});
        let listed = json!({"id": 2, "error": {"code": -32601, "message": "Unknown"}});
        let ahead = || {
            let agent = Antigravity::new("s1".to_owned(), "work".to_owned(), Status::default());
            let mut talk = Talk {
                agent: agent.ahead(),
                out: Out::default(),
            };
            talk.agent.begin(&mut talk.out);
            talk
        };
        let join = || Command::Join {
            servers: vec![json!({"name": "lattice"})],
            about: String::new(),
            known: mode("plan"),
        };
        let resumes = |id: u64| {
            json!({"id": id, "method": "session/resume", "params":
                {"sessionId": "s1", "cwd": "work", "mcpServers": [{"name": "lattice"}]}})
        };

        let mut talk = ahead();
        talk.lines();
        assert_eq!(talk.hear(hello.clone()), []);
        let lists = json!({"id": 2, "method": "session/list", "params": {"cwd": "work"}});
        assert_eq!(talk.lines(), [lists]);
        assert!(!talk.agent.is_idle());
        assert_eq!(talk.hear(listed.clone()), []);
        assert!(talk.lines().is_empty() && talk.agent.is_idle());
        talk.obey(join());
        assert_eq!(talk.lines(), [resumes(3)]);
        assert!(!talk.agent.is_idle());
        talk.hear(json!({"id": 3, "result":
            {"configOptions": configured("gemini-4-neon", "low", "default")}}));
        assert_eq!(talk.lines()[0]["params"]["value"], "plan");

        let mut talk = ahead();
        talk.hear(hello.clone());
        talk.lines();
        talk.obey(join());
        assert!(talk.lines().is_empty());
        talk.hear(listed);
        assert_eq!(talk.lines(), [resumes(3)]);

        let mut talk = ahead();
        talk.obey(join());
        talk.lines();
        talk.hear(hello);
        assert_eq!(talk.lines(), [resumes(2)]);
    }

    #[test]
    fn what_stands_on_the_board_is_said_where_the_person_does_not_see_it() {
        let known = Status::default();
        let agent = Antigravity::new("s1".to_owned(), "work".to_owned(), known);
        let mut talk = Talk {
            agent: agent.with(Vec::new(), "Your board stands".to_owned()),
            out: Out::default(),
        };
        talk.agent.begin(&mut talk.out);
        talk.lines();
        talk.hear(json!({"id": 1, "result": {"agentInfo": {"version": "1.6.4"}}}));
        let append = json!({"antigravity": {"systemPrompt": {"append": "Your board stands"}}});
        assert_eq!(talk.lines()[0]["params"]["_meta"], append);
    }

    #[test]
    fn a_refused_effort_is_said_but_a_refused_mode_ends_the_move() {
        let refused = |known: Status, why: &str| {
            let mut talk = Talk::new(known);
            talk.meet("default");
            talk.hear(json!({"id": 3, "error": {"code": -32602, "message": why}}))
        };
        let effort = Status {
            effort: Some("max".to_owned()),
            ..Status::default()
        };
        let problem = "Couldn't change effort to max: Unknown effort";
        assert_eq!(
            refused(effort, "Unknown effort")[..3],
            [
                Event::Problem(problem.to_owned()),
                Event::Ready,
                Event::Status(status("gemini-4-neon", "high", "default")),
            ]
        );
        let problem = "Couldn't change mode to plan: Unknown mode";
        assert_eq!(
            refused(mode("plan"), "Unknown mode"),
            [Event::Gone(Some(problem.to_owned()))]
        );
    }

    #[test]
    fn a_message_waits_for_the_mode_you_chose_and_never_runs_without_it() {
        let waits = || {
            let mut talk = Talk::idle();
            talk.obey(Command::Set(mode("plan")));
            assert_eq!(talk.obey(message("m1", "Go")), []);
            assert_eq!(talk.lines().len(), 1);
            talk
        };
        let not_sent = |ending| [Event::Refused("m1".to_owned()), Event::Over(ending)];
        let mut talk = waits();
        let refused = json!({"id": 3, "error": {"code": -32602, "message": "Unknown mode"}});
        let events = talk.hear(refused);
        assert_eq!(events[1..3], not_sent(Ending::Failed));
        assert_eq!(events[3..], [Event::Applied(false)]);
        assert!(talk.lines().is_empty());
        let mut talk = waits();
        assert_eq!(talk.obey(Command::Stop), not_sent(Ending::Stopped));
        talk.lines();
        let options = configured("gemini-4-neon", "high", "plan");
        talk.hear(json!({"id": 3, "result": {"configOptions": options}}));
        assert!(talk.lines().is_empty());
    }

    #[test]
    fn a_failed_start_says_why() {
        let old = json!({"id": 1, "result": {"agentInfo": {"version": "1.6.1"}}});
        let events = Talk::new(Status::default()).hear(old);
        assert!(matches!(&events[..], [Event::Gone(Some(why))] if why.contains("1.6.1")));
        for (code, said, shown) in [
            (-32000, "Authentication required", "signed out"),
            (
                -32002,
                "Session not found: s1",
                "no longer has the conversation",
            ),
            (-32603, "The disk is full", "The disk is full"),
        ] {
            let mut talk = Talk::new(Status::default());
            talk.hear(json!({"id": 1, "result": {"agentInfo": {"version": "1.6.2"}}}));
            let events = talk.hear(json!({"id": 2, "error": {"code": code, "message": said}}));
            assert!(matches!(&events[..], [Event::Gone(Some(why))] if why.contains(shown)));
        }
    }

    #[test]
    fn a_plain_turn_is_told_piece_by_piece_and_gives_way_to_the_saved_one() {
        let mut talk = Talk::idle();
        let mut told = talk.obey(message("m1", "Do it"));
        assert_eq!(told, [Event::Began]);
        assert_eq!(
            talk.lines(),
            [
                json!({"id": 3, "method": "session/prompt", "params": {"sessionId": "s1", "prompt": [{"type": "text", "text": "Do it"}]}})
            ]
        );
        let path = r"C:\work\a.txt";
        let made = json!({"Path": path, "Content": "one\ntwo\n", "Overwrite": true});
        let changed = json!({"Path": path, "Target": "one\ntwo", "Replacement": "one\nthree"});
        let mut written = call("call_1", "write_file", "completed", made.clone());
        written["rawOutput"] = json!({});
        written["content"] =
            json!([{"type": "diff", "path": "/C:/work/a.txt", "newText": "one\ntwo\n"}]);
        let output = "Command exited with code 0.\n\nCommand output:\ndone\r\n";
        for update in [
            json!({"sessionUpdate": "agent_thought_chunk", "messageId": "step-1", "content": {"type": "text", "text": "Two files"}}),
            chunk("step-1", "I start"),
            used(),
            call("call_1", "write_file", "in_progress", made),
            written,
            used(),
            call("call_2", "edit_file", "in_progress", changed.clone()),
            call("call_2", "edit_file", "completed", changed),
            used(),
            command("call_3", "in_progress"),
            command("call_3", "in_progress"),
            printed(command("call_3", "completed"), output),
            command("call_4", "in_progress"),
            printed(command("call_4", "completed"), output),
            chunk("step-8", "All "),
            chunk("step-8", "done"),
            used(),
        ] {
            told.extend(talk.update(update));
        }
        told.extend(talk.ends(3, "end_turn"));
        assert_eq!(told[1], taken("m1"));
        assert_eq!(
            told[3..6],
            [
                wrote("thought-step-1"),
                text("step-1", "I start"),
                wrote("step-1")
            ]
        );
        assert_eq!(
            told[told.len() - 2..],
            [wrote("step-8"), Event::Over(Ending::Done)]
        );
        let planner = |at: u64, thinking: &str, content: &str, calls: Value| {
            json!({"type": "PLANNER_RESPONSE", "step_index": at, "status": "DONE",
                "thinking": thinking, "content": content, "tool_calls": calls})
        };
        let generic = |at: u64, said: &str| {
            json!({"type": "GENERIC", "step_index": at, "status": "DONE",
                "content": format!("Created At: 2026-01-01T10:00:00Z\nCompleted At: 2026-01-01T10:00:02Z\n{said}")})
        };
        let echo = json!({"name": "run_command", "args": {"CommandLine": "\"echo done\"",
            "WaitMsBeforeAsync": "5000", "toolSummary": "\"Echo done\""}});
        let file = r#""C:\\work\\a.txt""#;
        let lines = [
            json!({"type": "USER_INPUT", "step_index": 0, "content": "<USER_REQUEST>\nDo it\n</USER_REQUEST>"}),
            planner(
                1,
                "Two files",
                "I start",
                json!([{"name": "write_file", "args": {"Path": file,
                "Content": "\"one\\ntwo\\n\"", "Overwrite": "true"}}]),
            ),
            generic(2, "Created file"),
            planner(
                3,
                "",
                "",
                json!([{"name": "edit_file", "args": {"Path": file,
                "Target": "\"one\\ntwo\"", "Replacement": "\"one\\nthree\""}}]),
            ),
            generic(4, "Made 1 replacement"),
            planner(5, "", "", json!([echo, echo])),
            generic(6, output),
            generic(7, output),
            planner(8, "", "All done", Value::Null),
        ];
        let mut alone = Conversation::default();
        alone.take(saved("agy-alone", &lines));
        assert_eq!(alone.entries.len(), 8);
        for lines_first in 1..=told.len() {
            let mut view = Conversation::default();
            view.take(Transcript {
                from_the_start: true,
                ..Transcript::default()
            });
            view.say("m1".to_owned(), "Do it".to_owned());
            let (before, after) = told.split_at(lines_first);
            for event in before {
                view.hear(event.clone());
            }
            view.take(Transcript {
                from_the_start: false,
                ..saved("agy-joined", &lines)
            });
            for event in after {
                view.hear(event.clone());
            }
            view.finish();
            let steps = |view: &Conversation| {
                let steps = view.entries.iter().filter_map(|entry| match entry {
                    Entry::Step(step) => Some((step.id.clone(), step.detail.clone(), step.lines())),
                    _ => None,
                });
                steps.collect::<Vec<_>>()
            };
            assert_eq!(steps(&view), steps(&alone), "after {lines_first} events");
            if lines_first == told.len() {
                assert_eq!(view.entries, alone.entries);
            }
        }
    }

    #[test]
    fn a_steered_turn_is_over_only_when_every_message_was_answered() {
        let mut talk = Talk::working();
        assert_eq!(
            talk.update(chunk("step-3", "At the")),
            [taken("m1"), text("step-3", "At the")]
        );
        assert_eq!(talk.obey(message("m2", "Now ping")), []);
        assert_eq!(talk.lines()[0]["id"], 4);
        assert_eq!(talk.ends(3, "end_turn"), [taken("m2")]);
        assert_eq!(
            talk.update(chunk("step-3", " coast")),
            [text("step-3", " coast")]
        );
        assert_eq!(talk.update(used())[0], wrote("step-3"));
        assert_eq!(
            talk.update(chunk("step-5", "Done")),
            [text("step-5", "Done")]
        );
        assert_eq!(
            talk.ends(4, "end_turn"),
            [wrote("step-5"), Event::Over(Ending::Done)]
        );
    }

    #[test]
    fn a_message_the_agent_refuses_is_a_problem_and_not_taken() {
        let mut talk = Talk::working();
        assert_eq!(
            talk.hear(json!({"id": 3, "error": {"code": -32603, "message": "Your limit is used up until 15:00"}})),
            [
                Event::Problem("Your limit is used up until 15:00".to_owned()),
                Event::Refused("m1".to_owned()),
                Event::Over(Ending::Failed)
            ]
        );
        talk.obey(message("m2", "Again"));
        assert_eq!(
            talk.ends(4, "refusal"),
            [
                taken("m2"),
                Event::Problem("The model declined to continue".to_owned()),
                Event::Over(Ending::Failed)
            ]
        );
    }

    #[test]
    fn stopping_withdraws_the_request_and_leaves_the_text_cut_off() {
        let mut talk = Talk::working();
        talk.update(chunk("step-1", "Half an"));
        talk.hear(permission("1", command("call_1", "pending")));
        assert_eq!(talk.obey(Command::Stop), [settled("\"1\"")]);
        assert_eq!(
            talk.lines(),
            [
                json!({"method": "session/cancel", "params": {"sessionId": "s1"}}),
                json!({"id": "1", "result": {"outcome": {"outcome": "cancelled"}}}),
            ]
        );
        let events = talk.update(printed(command("call_1", "failed"), ""));
        assert_eq!(ending(&events), Some(Ending::Stopped));
        assert_eq!(talk.ends(3, "cancelled"), [Event::Over(Ending::Stopped)]);
        talk.obey(message("m2", "Again"));
        let events = talk.update(printed(command("call_2", "failed"), "No such file"));
        assert_eq!(ending(&events), Some(Ending::Failed));
    }

    #[test]
    fn a_command_waits_for_your_answer() {
        let mut talk = Talk::working();
        talk.update(command("call_1", "in_progress"));
        let request = asked(talk.hear(permission("1", command("call_1", "pending"))));
        assert_eq!(
            request,
            Asked {
                key: "\"1\"".to_owned(),
                kind: PermissionKind::Tool,
                tool: "PowerShell".to_owned(),
                input: json!({"command": "echo done", "description": "Echo done"}),
                changes: Vec::new(),
                why: None,
                plan: None,
                lasting: Vec::new(),
                offers: Value::Null,
                kept: None,
                helper: None,
            }
        );
        assert_eq!(talk.obey(answer("\"1\"", Answer::Allow)), []);
        assert_eq!(talk.lines(), [selected("1", "allow")]);
        talk.obey(answer("\"1\"", Answer::Allow));
        assert!(talk.lines().is_empty());
        talk.hear(permission("2", command("call_2", "pending")));
        talk.obey(answer("\"2\"", deny(Some("Use dir"), false)));
        let lines = talk.lines();
        assert_eq!(lines[0], selected("2", "deny"));
        assert_eq!(lines[1]["params"]["prompt"][0]["text"], "Use dir");
        let events = talk.update(command("call_2", "failed"));
        assert_eq!(ending(&events), Some(Ending::Refused));
        talk.hear(permission("3", command("call_3", "pending")));
        talk.obey(answer("\"3\"", deny(Some("Do nothing"), true)));
        let lines = talk.lines();
        assert_eq!(lines[0], selected("3", "deny"));
        assert_eq!(
            (lines[1]["method"].as_str(), lines.len()),
            (Some("session/cancel"), 2)
        );
        talk.ends(3, "cancelled");
        assert_eq!(
            talk.ends(4, "cancelled"),
            [Event::Over(Ending::Stopped), Event::Began]
        );
        assert_eq!(talk.lines()[0]["params"]["prompt"][0]["text"], "Do nothing");
    }

    #[test]
    fn a_permission_that_lasts_is_offered_only_when_the_agent_offers_it() {
        let mut talk = Talk::working();
        let mut request = permission("1", command("call_1", "pending"));
        request["params"]["options"][1] =
            json!({"optionId": "always", "name": "Allow from now on", "kind": "allow_always"});
        assert_eq!(
            asked(talk.hear(request)).lasting,
            [("always".to_owned(), "Allow from now on".to_owned())]
        );
        talk.obey(answer("\"1\"", Answer::Lasting("always".to_owned())));
        assert_eq!(talk.lines(), [selected("1", "always")]);
    }

    #[test]
    fn changes_to_files_and_tools_of_others_are_asked_in_the_shape_that_is_drawn() {
        let mut talk = Talk::working();
        let mut shape = |name: &str, input: Value| {
            let asked = asked(talk.hear(permission("1", call("call_1", name, "pending", input))));
            (asked.tool, asked.input)
        };
        assert_eq!(
            shape(
                "write_file",
                json!({"Path": r"C:\a", "Content": "one", "Overwrite": true})
            ),
            (
                "Write".to_owned(),
                json!({"file_path": r"C:\a", "content": "one"})
            )
        );
        assert_eq!(
            shape(
                "edit_file",
                json!({"Path": r"C:\a", "Target": "one", "Replacement": "two"})
            ),
            (
                "Edit".to_owned(),
                json!({"file_path": r"C:\a", "old_string": "one", "new_string": "two"})
            )
        );
        assert_eq!(
            shape(
                "edit_file",
                json!({"Path": r"C:\a", "Edits": [{"Target": "one", "Replacement": "1"}, {"Target": "two", "Replacement": "2"}]})
            )
            .1,
            json!({"file_path": r"C:\a", "old_string": "one\ntwo", "new_string": "1\n2"})
        );
        assert_eq!(
            shape(
                "call_mcp_tool",
                json!({"ServerName": "files", "ToolName": "find", "Arguments": {"query": "a"}})
            ),
            ("mcp__files__find".to_owned(), json!({"query": "a"}))
        );
        assert_eq!(
            shape("open_url", json!({"Url": "https://example.com"})),
            ("open_url".to_owned(), json!({"Url": "https://example.com"}))
        );
    }

    #[test]
    fn questions_are_answered_with_the_choices_and_your_own_words() {
        let form = json!({"id": "1", "method": "elicitation/create", "params": {"sessionId": "s1", "toolCallId": "call_1",
            "mode": "form", "message": "The agent has 3 questions.", "requestedSchema": {"type": "object", "properties": {
                "q1": {"type": "string", "title": "Which color?", "oneOf": [{"const": "1", "title": "Red"}, {"const": "2", "title": "Red, dark"}]},
                "q1_other": {"type": "string", "title": "Other"},
                "q2": {"type": "array", "title": "Which sizes?", "items": {"anyOf": [{"const": "1", "title": "S"}, {"const": "2", "title": "M"}]}},
                "q2_other": {"type": "string", "title": "Other"},
                "q3": {"type": "string", "title": "Why?"}}}}});
        let mut talk = Talk::working();
        let request = asked(talk.hear(form.clone()));
        assert_eq!(request.kind, PermissionKind::Question);
        assert_eq!(
            request.input["questions"][1],
            json!({"question": "Which sizes?", "header": "", "multiSelect": true, "options": [
                {"label": "S", "description": ""}, {"label": "M", "description": ""}]})
        );
        let given = json!({"Which color?": "Red, dark", "Which sizes?": "M, S, and one more", "Why?": "So"});
        talk.obey(answer(
            "\"1\"",
            Answer::Answers(given.as_object().unwrap().clone()),
        ));
        assert_eq!(
            talk.lines(),
            [json!({"id": "1", "result": {"action": "accept", "content":
                {"q1": "2", "q2": ["2", "1"], "q2_other": "and one more", "q3": "So"}}})]
        );
        for (given, action) in [
            (answer("\"1\"", deny(None, false)), "decline"),
            (Command::Stop, "cancel"),
        ] {
            talk.hear(form.clone());
            talk.obey(given);
            let lines = talk.lines();
            assert_eq!(lines.last().unwrap()["result"], json!({"action": action}));
        }
    }

    #[test]
    fn questions_with_the_same_words_keep_their_own_answers() {
        let mut talk = Talk::working();
        let same = json!({"type": "string", "title": "Which one?"});
        let request = asked(talk.hear(json!({"id": "1", "method": "elicitation/create",
            "params": {"sessionId": "s1", "toolCallId": "call_1", "mode": "form", "message": "",
                "requestedSchema": {"type": "object", "properties": {"q1": same, "q2": same}}}})));
        assert_eq!(request.input["questions"][1]["question"], "Which one? (q2)");
        let given = json!({"Which one?": "Red", "Which one? (q2)": "Blue"});
        talk.obey(answer(
            "\"1\"",
            Answer::Answers(given.as_object().unwrap().clone()),
        ));
        assert_eq!(
            talk.lines()[0]["result"]["content"],
            json!({"q1": "Red", "q2": "Blue"})
        );
    }

    #[test]
    fn a_plan_asks_for_approval_once_the_turn_is_over() {
        let plan = |talk: &mut Talk, turn: u64| {
            let mut written = call(
                "call_1",
                "write_file",
                "completed",
                json!({"Path": r"C:\brain\plan.md", "Content": "1. Rename", "ArtifactMetadata": {"RequestFeedback": true}}),
            );
            written["content"] =
                json!([{"type": "diff", "path": "/C:/brain/plan.md", "newText": "1. Rename"}]);
            talk.update(written);
            let events = talk.ends(turn, "end_turn");
            assert_eq!(events[0], Event::Over(Ending::Done));
            let request = asked(events);
            assert_eq!(
                (request.kind, request.plan.as_deref()),
                (PermissionKind::Plan, Some("1. Rename"))
            );
        };
        let mut talk = Talk::ready(status("gemini-4-neon", "high", "plan"), "accept-edits");
        let options = configured("gemini-4-neon", "high", "plan");
        talk.hear(json!({"id": 3, "result": {"configOptions": options}}));
        talk.obey(message("m1", "Plan it"));
        plan(&mut talk, 4);
        talk.lines();
        talk.obey(answer("call_1", deny(Some("Shorter"), false)));
        assert_eq!(talk.lines()[0]["params"]["prompt"][0]["text"], "Shorter");
        plan(&mut talk, 5);
        assert_eq!(
            talk.obey(message("m2", "Wait")),
            [settled("call_1"), Event::Began]
        );
        plan(&mut talk, 6);
        talk.lines();
        talk.obey(answer("call_1", Answer::Allow));
        let lines = talk.lines();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["params"]["value"], "accept-edits");
        let options = configured("gemini-4-neon", "high", "accept-edits");
        let events = talk.hear(json!({"id": 7, "result": {"configOptions": options}}));
        assert_eq!(
            events,
            [
                Event::Status(status("gemini-4-neon", "high", "accept-edits")),
                Event::Began
            ]
        );
        assert_eq!(talk.lines()[0]["params"]["prompt"][0]["text"], GO_AHEAD);

        talk.ends(8, "end_turn");
        talk.obey(Command::Set(mode("plan")));
        let options = configured("gemini-4-neon", "high", "plan");
        let events = talk.hear(json!({"id": 9, "result": {"configOptions": options}}));
        assert_eq!(events.last(), Some(&Event::Applied(true)));
        talk.obey(message("m3", "Plan the rest"));
        plan(&mut talk, 10);
        talk.obey(Command::Set(mode("default")));
        talk.lines();
        assert_eq!(talk.obey(answer("call_1", Answer::Allow)), []);
        let options = configured("gemini-4-neon", "high", "default");
        talk.hear(json!({"id": 11, "result": {"configOptions": options}}));
        let lines = talk.lines();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["params"]["prompt"][0]["text"], GO_AHEAD);

        talk.ends(12, "end_turn");
        talk.obey(Command::Set(mode("plan")));
        let options = configured("gemini-4-neon", "high", "plan");
        talk.hear(json!({"id": 13, "result": {"configOptions": options}}));
        talk.obey(message("m4", "Plan once more"));
        plan(&mut talk, 14);
        talk.obey(Command::Set(mode("default")));
        talk.obey(answer("call_1", Answer::Allow));
        talk.lines();
        let refused = json!({"id": 15, "error": {"code": -32602, "message": "Not now"}});
        let events = talk.hear(refused);
        assert_eq!(events[1..], [settled("call_1"), Event::Applied(false)]);
        assert!(talk.lines().is_empty());
    }

    #[test]
    fn model_and_mode_are_told_when_they_took_effect() {
        let mut talk = Talk::idle();
        talk.obey(Command::Set(Status {
            model: Some("gemini-pro-orchestrator".to_owned()),
            ..Status::default()
        }));
        talk.obey(Command::Set(mode("plan")));
        assert_eq!(talk.lines().len(), 1);
        let options = configured("gemini-pro-orchestrator", "", "default");
        assert_eq!(
            talk.hear(json!({"id": 3, "result": {"configOptions": options}})),
            [
                Event::Status(status("gemini-pro-orchestrator", "", "default")),
                Event::Applied(true)
            ]
        );
        assert_eq!(talk.lines()[0]["params"]["configId"], "mode");
        let planned = Event::Status(status("gemini-pro-orchestrator", "", "plan"));
        let options = configured("gemini-pro-orchestrator", "", "plan");
        assert_eq!(
            talk.hear(json!({"id": 4, "result": {"configOptions": options.clone()}})),
            [planned, Event::Applied(true)]
        );
        for repeated in [
            json!({"sessionUpdate": "config_option_update", "configOptions": options}),
            json!({"sessionUpdate": "current_mode_update", "currentModeId": "plan"}),
        ] {
            assert_eq!(talk.update(repeated), []);
        }
    }

    #[test]
    fn a_session_that_skips_all_checks_keeps_doing_so() {
        let mut talk = Talk::new(status("gemini-4-neon", "high", "skip"));
        let events = talk.meet("default");
        assert_eq!(
            events[1],
            Event::Status(status("gemini-4-neon", "high", "skip"))
        );
        talk.lines();
        let events = talk.obey(Command::Set(mode("skip")));
        assert_eq!(events, [Event::Applied(true)]);
        assert!(talk.lines().is_empty());
    }

    #[test]
    fn commands_of_the_terminal_become_settings_or_are_refused() {
        let mut talk = Talk::idle();
        let commands = json!({"sessionUpdate": "available_commands_update",
            "availableCommands": [{"name": "usage", "description": "Shows what is left"}]});
        assert!(
            matches!(&talk.update(commands.clone())[..], [Event::Offers(offers)]
            if offers.commands.as_ref().unwrap()[0].name == "/usage")
        );
        assert_eq!(talk.update(commands), []);
        let events = talk.obey(message("m1", "/rewind"));
        let [
            Event::Problem(why),
            Event::Refused(id),
            Event::Over(Ending::Refused),
        ] = &events[..]
        else {
            panic!("{events:?}");
        };
        assert!(why.contains("/rewind") && id == "m1");
        assert!(talk.lines().is_empty());
        talk.obey(message("m2", "/effort low"));
        assert_eq!(talk.lines()[0]["params"]["value"], "low");
        let options = configured("gemini-4-neon", "low", "default");
        assert_eq!(
            talk.hear(json!({"id": 3, "result": {"configOptions": options}}))[1..],
            [taken("m2"), Event::Over(Ending::Done)]
        );
        for (at, line) in ["/usage", "/usage", "/home/me is full"].iter().enumerate() {
            assert_eq!(talk.obey(message("m3", line)), [Event::Began]);
            assert_eq!(talk.lines()[0]["params"]["prompt"][0]["text"], *line);
            let mut said = chunk("", "Half left");
            said["messageId"].take();
            let key = format!("answer-{at}");
            assert_eq!(talk.update(said)[1], text(&key, "Half left"));
            assert_eq!(talk.ends(4 + at as u64, "end_turn")[0], wrote(&key));
        }
    }

    #[test]
    fn a_picture_goes_with_its_message_or_the_message_stays() {
        let path = std::env::temp_dir().join(format!("lattice-agy-{}.JPG", std::process::id()));
        let send = || Command::Send {
            id: "m1".to_owned(),
            text: "What is it?".to_owned(),
            pictures: vec![path.clone()],
        };
        let mut talk = Talk::idle();
        assert!(matches!(
            &talk.obey(send())[..],
            [
                Event::Problem(_),
                Event::Refused(_),
                Event::Over(Ending::Failed)
            ]
        ));
        assert!(talk.lines().is_empty());
        fs::write(&path, "hi").unwrap();
        assert_eq!(talk.obey(send()), [Event::Began]);
        fs::remove_file(&path).unwrap();
        assert_eq!(
            talk.lines()[0]["params"]["prompt"],
            json!([{"type": "image", "mimeType": "image/jpeg", "data": "aGk="},
                {"type": "text", "text": "What is it?"}])
        );
    }

    #[test]
    fn recordings_and_papers_go_along_as_what_they_are() {
        let data = || "aGk=".to_owned();
        assert_eq!(
            attached(Path::new("creak.MP3"), data()),
            json!({"type": "audio", "mimeType": "audio/mpeg", "data": "aGk="})
        );
        for (name, kind) in [
            ("plan.pdf", "application/pdf"),
            ("walk.mov", "video/quicktime"),
        ] {
            let path = std::env::temp_dir().join(name);
            assert_eq!(
                attached(&path, data()),
                json!({"type": "resource", "resource": {"uri": uri(&path), "mimeType": kind, "blob": "aGk="}})
            );
        }
        assert_eq!(media_type(Path::new("gate.webp")), "image/webp");
    }

    #[test]
    fn work_that_goes_on_after_the_turn_is_shown_without_starting_one() {
        let mut talk = Talk::working();
        talk.ends(3, "end_turn");
        assert_eq!(
            talk.update(chunk("step-9", "The build passed")),
            [text("step-9", "The build passed")]
        );
        assert_eq!(talk.update(used())[0], wrote("step-9"));
        talk.hear(permission("1", command("call_1", "pending")));
        assert_eq!(
            talk.update(command("call_1", "completed"))[0],
            settled("\"1\"")
        );
    }

    #[test]
    fn what_the_view_does_not_know_is_refused_or_ignored() {
        let mut talk = Talk::idle();
        assert_eq!(
            talk.hear(json!({"id": "7", "method": "fs/read_text_file", "params": {}})),
            []
        );
        let lines = talk.lines();
        assert_eq!(
            (&lines[0]["id"], &lines[0]["error"]["code"]),
            (&json!("7"), &json!(-32601))
        );
        assert_eq!(
            talk.update(json!({"sessionUpdate": "session_info_update", "title": "Hello"})),
            []
        );
        assert_eq!(talk.hear(json!({"method": "something/new"})), []);
        let other = json!({"method": "session/update", "params": {"sessionId": "s2", "update": chunk("step-1", "Hi")}});
        assert_eq!(talk.hear(other), []);
        assert!(talk.lines().is_empty());
    }
}
