pub mod antigravity;
pub mod aside;
pub mod bridge;
pub mod call;
pub mod claude;
pub mod codex;
pub mod copy;
pub mod now;
pub mod order;
pub mod rpc;

use crate::agents::proposal::Proposed;
use crate::agents::steps::{Ending, Step};
use crate::agents::work::Todo;
use crate::mailbox::Mailbox;
use crate::standing::Doing;
use beacon_core::PermissionKind;
use call::Called;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Ready,
    Session(String),
    Saved,
    Began,
    Taken(String),
    Refused(String),
    Text {
        at: String,
        piece: String,
    },
    Thought {
        at: String,
        piece: String,
    },
    Wrote {
        at: String,
        text: Option<String>,
        on_the_way: bool,
    },
    Step(Step),
    Printed {
        id: String,
        piece: String,
    },
    Todos(Vec<Todo>),
    Background(Vec<(String, String)>),
    Ended(String),
    Sees {
        key: String,
        surrounding: Surrounding,
    },
    Draws {
        key: String,
        said: Value,
    },
    Asks(Asked),
    Shown(Asked),
    Settled(String),
    Blocked {
        id: String,
        why: String,
    },
    Allowed(String),
    Plan(String),
    AsksInTerminal(bool),
    Status(Status),
    Applied(bool),
    Offers(Offers),
    Over(Ending),
    Suggested(String),
    Called(Called),
    Ruled(bool),
    Left(Option<u64>),
    StillRuns(usize),
    Waits(Vec<Wait>),
    Waited(String),
    Rests,
    Helper {
        id: String,
        name: String,
    },
    Through(String),
    Tells(Option<Doing>),
    Fills(Vec<(String, u64)>),
    Servers(Vec<(String, String)>),
    Saves {
        path: Option<String>,
        until: Until,
    },
    Meets {
        key: String,
        until: Until,
    },
    Notice(String),
    Sandbox(Option<Sandbox>),
    Problem(String),
    Gone(Option<String>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Awaited {
    Agent(String),
    Command(String),
    WakeUp(Option<u64>),
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Wait {
    pub id: String,
    pub what: Awaited,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sandbox {
    Missing,
    Outdated,
    SettingUp,
}

#[derive(Clone, Debug)]
pub struct Until {
    waits: Sender<()>,
    pub is_over: Arc<Mutex<bool>>,
}

impl Until {
    pub fn new() -> (Self, Receiver<()>) {
        let (waits, over) = channel();
        let is_over = Arc::default();
        (Self { waits, is_over }, over)
    }

    pub fn is_done(&self) {
        let _ = self.waits.send(());
    }
}

impl PartialEq for Until {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Surrounding {
    Terminals(usize),
    Tabs,
    Problems(Option<String>),
    Page(PageAsk),
    Terminal(TerminalAsk),
    Start(StartAsk),
    Show {
        file: String,
        line: Option<u32>,
        changes: bool,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Look {
    #[default]
    View,
    Page,
    Thing,
    Phone,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StartAsk {
    pub prompt: String,
    pub agent: Option<String>,
    pub folder: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerminalAsk {
    pub what: String,
    pub text: String,
    pub terminal: Option<u64>,
    pub folder: Option<String>,
    pub wait: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageAsk {
    pub page: Option<u64>,
    pub part: usize,
    pub picture: bool,
    pub look: Look,
    pub at: Option<u64>,
    pub to: Option<u64>,
    pub find: Option<String>,
    pub wait_for: Option<String>,
    pub log: Option<bool>,
    pub script: Option<String>,
    pub act: Option<PageAct>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct PageAct {
    #[serde(rename = "do")]
    pub what: String,
    pub at: Option<u64>,
    pub text: Option<String>,
    pub enter: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    pub key: String,
    pub kind: PermissionKind,
    pub tool: String,
    pub input: Value,
    pub changes: Vec<Proposed>,
    pub why: Option<String>,
    pub plan: Option<String>,
    pub lasting: Vec<(String, String)>,
    pub offers: Value,
    pub kept: Option<&'static str>,
    pub helper: Option<String>,
}

impl Asked {
    fn new(key: &str, kind: PermissionKind, tool: &str, input: Value) -> Self {
        Self {
            key: key.to_owned(),
            kind,
            tool: tool.to_owned(),
            input,
            changes: Vec::new(),
            why: None,
            plan: None,
            lasting: Vec::new(),
            offers: Value::Null,
            kept: None,
            helper: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Allow,
    Changed(Value),
    Lasting(String),
    Rules(Vec<Value>),
    Deny { message: Option<String>, stop: bool },
    Answers(Map<String, Value>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub ultracode: Option<bool>,
    pub speed: Option<String>,
    pub mode: Option<String>,
    pub used: Option<u64>,
    pub window: Option<u64>,
    pub cost: Option<f64>,
    pub background: Option<usize>,
}

impl Status {
    pub fn take(&mut self, new: Self) {
        self.model = new.model.or(self.model.take());
        self.effort = new.effort.or(self.effort.take());
        self.ultracode = new.ultracode.or(self.ultracode);
        self.speed = new.speed.or(self.speed.take());
        self.mode = new.mode.or(self.mode.take());
        self.used = new.used.or(self.used);
        self.window = new.window.or(self.window);
        self.cost = new.cost.or(self.cost);
        self.background = new.background.or(self.background);
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offers {
    pub models: Option<Vec<Model>>,
    pub modes: Option<Vec<Offer>>,
    pub commands: Option<Vec<Offer>>,
}

impl Offers {
    pub fn take(&mut self, new: Self) {
        self.models = new.models.or(self.models.take());
        self.modes = new.modes.or(self.modes.take());
        self.commands = new.commands.or(self.commands.take());
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    pub key: String,
    pub id: String,
    pub name: String,
    pub about: String,
    pub efforts: Vec<String>,
    pub has_ultracode: bool,
    pub speeds: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offer {
    pub key: String,
    pub name: String,
    pub about: String,
    pub opens_terminal: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Join {
        servers: Vec<Value>,
        about: String,
        known: Status,
    },
    Send {
        id: String,
        text: String,
        pictures: Vec<PathBuf>,
    },
    Comment {
        id: String,
        text: String,
        about: Option<String>,
    },
    Stop,
    Answer {
        key: String,
        answer: Answer,
    },
    Set(Status),
    StopTask(String),
    Retry {
        id: String,
        words: String,
    },
    Seen {
        key: String,
        seen: String,
        picture: Option<String>,
    },
    SetUpSandbox {
        as_admin: bool,
    },
    Look,
    Front(bool),
    FrontForForms(bool),
    Unsaved(bool),
    Name(String),
    Beside(Option<String>),
    End,
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn offer(key: &str, name: &str, about: &str) -> Offer {
    Offer {
        key: key.to_owned(),
        name: name.to_owned(),
        about: about.to_owned(),
        opens_terminal: false,
    }
}

fn questions(asked: impl Iterator<Item = (String, String, bool, Vec<(String, String)>)>) -> Value {
    let questions = asked.map(|(question, header, several, options)| {
        let options = options
            .iter()
            .map(|(label, about)| json!({"label": label, "description": about}))
            .collect::<Vec<_>>();
        json!({"question": question, "header": header, "multiSelect": several, "options": options})
    });
    json!({"questions": questions.collect::<Vec<_>>()})
}

fn told_apart(asked: impl Iterator<Item = (String, String)>) -> Vec<String> {
    let mut told = Vec::<String>::new();
    for (mut question, mut name) in asked {
        if name.is_empty() {
            name = (told.len() + 1).to_string();
        }
        while told.contains(&question) {
            question = format!("{question} ({name})");
        }
        told.push(question);
    }
    told
}

fn picked<'a>(said: &'a str, labels: impl Iterator<Item = &'a str>) -> Option<(usize, &'a str)> {
    labels
        .enumerate()
        .filter_map(|(at, label)| {
            let rest = said.strip_prefix(label)?;
            let rest = rest.strip_prefix(", ").or(rest.is_empty().then_some(""))?;
            Some((at, rest))
        })
        .min_by_key(|(_, rest)| rest.len())
}

fn unnamed(text: String) -> Command {
    Command::Send {
        id: String::new(),
        text,
        pictures: Vec::new(),
    }
}

fn refused(later: &mut VecDeque<Command>) -> Vec<Event> {
    let mut refused = Vec::new();
    later.retain(|command| match command {
        Command::Send { id, .. } => {
            refused.push(Event::Refused(id.clone()));
            false
        }
        _ => true,
    });
    refused
}

pub struct Connection {
    pub told: Mailbox<Event>,
    tell: Box<dyn Fn(Command) + Send>,
}

impl Connection {
    pub fn new(told: Mailbox<Event>, tell: impl Fn(Command) + Send + 'static) -> Self {
        Self {
            told,
            tell: Box::new(tell),
        }
    }

    pub fn tell(&self, command: Command) {
        (self.tell)(command);
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.tell(Command::End);
    }
}
