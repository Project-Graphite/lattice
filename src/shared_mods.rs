use crate::mods::{self, Manifest, Mod};
use crate::remote::{self, Ask};
use crate::{TITLE, system};
use graphite_mods::{App, Event, Fields, Host, Json, Limits, Listed, Offered, Place};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

pub const ID: &str = "lattice";
pub const HOLD: Duration = Duration::from_millis(600);
pub const AGO: Duration = Duration::from_secs(60);
pub const TRY_AGAIN: Duration = Duration::from_secs(5);
const KEYS: &str = "shared";
const TOPICS: [(&str, &str); 2] = [
    (
        WORKSPACE,
        "the workspace you have open: its name and folders",
    ),
    (SESSIONS, "your agents' sessions: title, agent and state"),
];
const ACTS: [(&str, &str); 5] = [
    (
        START,
        "start an agent in a folder, with an optional message",
    ),
    (SAY, "send messages to your agents"),
    (SHOW, "show one of your sessions"),
    (TERMINAL, "open a terminal"),
    (RUN, "run commands in a terminal tab"),
];
const COMMON: [(&str, &str); 2] = [
    (OPEN, "open web pages in your browser"),
    (NOTIFY, "show notifications"),
];
pub const WORKSPACE: &str = "workspace";
pub const SESSIONS: &str = "sessions";
const START: &str = "session.start";
const SAY: &str = "session.say";
const SHOW: &str = "session.show";
const TERMINAL: &str = "terminal.open";
const RUN: &str = "terminal.run";
const OPEN: &str = "open";
const NOTIFY: &str = "notify";

pub fn limits() -> Limits {
    Limits::default()
}

fn app() -> App {
    let offered = |all: &[(&str, &str)]| {
        all.iter()
            .map(|(id, about)| Offered {
                id: (*id).to_owned(),
                about: (*about).to_owned(),
            })
            .collect()
    };
    App {
        id: ID.to_owned(),
        name: TITLE.to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        shows: ["keys", "widgets", "pages", "notices"]
            .map(str::to_owned)
            .into(),
        topics: offered(&TOPICS),
        acts: offered(&[&ACTS[..], &COMMON].concat()),
        limits: limits(),
        ..App::default()
    }
}

pub enum Heard {
    Answer(u64, Result<Value, String>),
    View {
        mod_id: String,
        place: Place,
        view: Box<View>,
    },
    Event(Event),
}

impl From<Event> for Heard {
    fn from(event: Event) -> Self {
        let value = |json: Json| serde_json::from_str::<Value>(json.get()).unwrap_or_default();
        match event {
            Event::Answer { id, answer } => {
                Self::Answer(id.as_u64().unwrap_or_default(), answer.map(value))
            }
            Event::View {
                mod_id,
                place,
                view,
            } => Self::View {
                mod_id,
                place,
                view: View::read(&value(view)).into(),
            },
            event => Self::Event(event),
        }
    }
}

pub fn open(place: &Path, heard: impl Fn(Heard) + Send + Sync + 'static) -> Result<Host, String> {
    let heard = move |event: Event| heard(event.into());
    if graphite_mods::root().is_ok_and(|standard| standard == place) {
        Host::open(app(), heard)
    } else {
        Host::open_in(place.to_owned(), app(), heard)
    }
}

pub fn leave() -> Result<(), String> {
    if graphite_mods::root().is_ok_and(|root| root.is_dir()) {
        graphite_mods::leave(None, ID)?;
    }
    Ok(())
}

pub fn key(id: &str) -> String {
    format!("{KEYS}/{id}")
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Key,
    Widget,
}

impl Part {
    const ALL: [(Self, &'static str); 2] = [(Self::Key, "key"), (Self::Widget, "widget")];

    pub fn key(self, mod_id: &str, id: &str) -> String {
        let part = Self::ALL.iter().find(|(part, _)| *part == self);
        format!(
            "{}/{}/{id}",
            key(mod_id),
            part.map_or("key", |(_, name)| name)
        )
    }

    pub fn read(key: &str) -> Option<(&str, Self, &str)> {
        let mut parts = key.strip_prefix(KEYS)?.strip_prefix('/')?.split('/');
        let (mod_id, name, id) = (parts.next()?, parts.next()?, parts.next()?);
        let part = Self::ALL.iter().find(|(_, known)| *known == name)?.0;
        parts.next().is_none().then_some((mod_id, part, id))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Brought {
    pub id: String,
    pub icon: String,
    pub keys: Vec<Key>,
    pub widgets: Vec<Widget>,
    pub part: Option<Mod>,
}

pub fn brought(mods: &[Listed]) -> Vec<Brought> {
    mods.iter()
        .filter(|listed| listed.on && listed.agreed)
        .map(|listed| Brought {
            id: listed.id.clone(),
            icon: listed.icon.clone(),
            keys: read_all(&listed.keys),
            widgets: read_all(&listed.widgets),
            part: for_lattice(listed),
        })
        .collect()
}

fn read_all<T: for<'de> Deserialize<'de>>(all: &Value) -> Vec<T> {
    all.as_array()
        .into_iter()
        .flatten()
        .filter_map(|one| serde_json::from_value(one.clone()).ok())
        .collect()
}

pub fn for_lattice(listed: &Listed) -> Option<Mod> {
    if listed.extras.as_object().is_none_or(|part| part.is_empty()) {
        return None;
    }
    Some(Mod {
        id: key(&listed.id),
        folder: listed.folder.clone(),
        manifest: mods::extras(&listed.extras).map(|manifest| Manifest {
            name: listed.name.clone(),
            about: listed.about.clone(),
            icon: Some(listed.icon.clone()),
            ..manifest
        }),
        files: Vec::new(),
        fingerprint: listed.fingerprint.clone(),
    })
}

pub fn may_do(listed: &Listed) -> Vec<(String, String)> {
    let (runs, note) = listed
        .asks
        .runs
        .split_once(". ")
        .map_or((listed.asks.runs.as_str(), None), |(runs, note)| {
            (runs, Some(note.to_owned()))
        });
    let secrets = listed
        .settings
        .iter()
        .filter(|setting| setting.get("ask").is_some_and(|ask| ask == "secret"))
        .filter_map(|setting| setting.get("title")?.as_str())
        .collect::<Vec<_>>();
    let mut lines = vec![(runs.to_owned(), note.unwrap_or_default())];
    lines.extend(
        [
            ("May read", listed.asks.reads.join("\n")),
            ("May do", listed.asks.does.join("\n")),
            ("Asks for", secrets.join("\n")),
        ]
        .into_iter()
        .filter(|(_, what)| !what.is_empty())
        .map(|(when, what)| (when.to_owned(), what)),
    );
    lines
}

pub fn unknown(said: &str) -> String {
    format!("{TITLE} does not know {said}")
}

pub fn card_of(mod_id: &str) -> String {
    format!("{KEYS} {mod_id}")
}

#[derive(Debug, PartialEq)]
pub enum Act {
    Ask(Ask),
    Terminal(Option<PathBuf>),
    Run {
        title: String,
        program: String,
        args: Vec<String>,
        folder: PathBuf,
    },
    Link(String),
    Notify {
        title: String,
        text: String,
    },
}

impl Act {
    pub fn read(act: &str, rest: &Fields, held: &Arc<OnceLock<()>>) -> Result<Self, String> {
        let said = |name: &str| {
            rest.get(name)
                .and_then(Value::as_str)
                .filter(|said| !said.trim().is_empty())
                .map(str::to_owned)
        };
        let ask = |op: &str, names: &[&str]| {
            let mut request = json!({ "op": op });
            for name in names {
                request[*name] = rest.get(*name).cloned().unwrap_or_default();
            }
            remote::read(&request, held).map(Self::Ask)
        };
        match act {
            START => ask("start", &["agent", "folder", "text"]),
            SAY => ask("say", &["id", "text"]),
            SHOW => ask("open", &["id"]),
            TERMINAL => {
                let folder = said("folder").map(PathBuf::from);
                match folder.as_ref().filter(|folder| !folder.is_dir()) {
                    Some(folder) => Err(remote::not_there(folder)),
                    None => Ok(Self::Terminal(folder)),
                }
            }
            RUN => {
                let run = rest.get("run").map(Vec::<String>::deserialize);
                let mut run = run.and_then(Result::ok).unwrap_or_default().into_iter();
                let program = run.next().ok_or("a program is needed")?;
                Ok(Self::Run {
                    title: said("title").unwrap_or_else(|| program.clone()),
                    program,
                    args: run.collect(),
                    folder: said("folder").ok_or("a folder is needed")?.into(),
                })
            }
            OPEN => Ok(Self::Link(said("link").ok_or("a link is needed")?)),
            NOTIFY => Ok(Self::Notify {
                title: said("title").ok_or("a title is needed")?,
                text: said("text").unwrap_or_default(),
            }),
            _ => Err(unknown(act)),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Key {
    pub id: String,
    pub title: String,
    pub icon: String,
    pub on: String,
    pub title_on: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Widget {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub filters: Vec<Filter>,
    pub page: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Filter {
    pub key: String,
    pub title: String,
    pub all: String,
    pub choices: Vec<(Value, String)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Tone {
    #[default]
    Plain,
    Good,
    Accent,
    Danger,
    Muted,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Does {
    Press(Value),
    Open(Value),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    pub title: String,
    pub icon: String,
    pub does: Does,
    pub strong: bool,
    pub danger: bool,
    pub hold: bool,
    pub confirm: String,
    pub write: Option<Typed>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Typed {
    pub hint: String,
    pub send: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Here {
    Below,
    Instead(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub title: String,
    pub sub: String,
    pub note: String,
    pub value: String,
    pub icon: String,
    pub tone: Tone,
    pub bar: Option<f32>,
    pub mark: Option<f32>,
    pub open: Option<Value>,
    pub here: Option<Here>,
    pub press: Option<Value>,
    pub buttons: Vec<Arc<Button>>,
    pub at: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Look {
    #[default]
    Plain,
    Quiet,
    Markdown,
    Code,
    Diff,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Person,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub name: String,
    pub value: f64,
    pub said: String,
    pub open: Option<Value>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Write {
    pub typed: Typed,
    pub lines: usize,
    pub press: Value,
    pub most: Option<usize>,
    pub keep: bool,
    pub about: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choose {
    pub id: String,
    pub many: bool,
    pub own: bool,
    pub from: Vec<(String, String, String)>,
    pub chosen: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Heading {
        head: String,
        note: String,
    },
    Line(Arc<Line>),
    Text {
        text: Arc<str>,
        look: Look,
        side: Option<Side>,
    },
    Numbers(Vec<(String, String)>),
    Bars(Vec<Bar>),
    Write(Arc<Write>),
    Choose(Arc<Choose>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: String,
    of: Value,
    pub content: Content,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub title: String,
    pub note: String,
    pub empty: String,
    pub problem: String,
    pub rows: Vec<Row>,
    pub buttons: Vec<Arc<Button>>,
    pub now: bool,
    pub again: Option<Duration>,
    pub earlier: Option<Value>,
    pub about: String,
}

fn text(from: &Value, name: &str) -> String {
    match &from[name] {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}

fn given(from: &Value, name: &str) -> Option<Value> {
    Some(from[name].clone()).filter(|value| !value.is_null())
}

fn share(from: &Value, name: &str) -> Option<f32> {
    from[name].as_f64().map(|share| share.clamp(0., 1.) as f32)
}

fn each<'a>(from: &'a Value, name: &str) -> impl Iterator<Item = &'a Value> {
    from[name].as_array().into_iter().flatten()
}

fn typed(from: &Value) -> Typed {
    Typed {
        hint: text(from, "hint"),
        send: Some(text(from, "send"))
            .filter(|send| !send.is_empty())
            .unwrap_or_else(|| "Send".to_owned()),
    }
}

fn buttons(from: &Value) -> Vec<Arc<Button>> {
    each(from, "buttons")
        .filter_map(|button| {
            let button = Button {
                title: text(button, "title"),
                icon: text(button, "icon"),
                does: given(button, "press")
                    .map(Does::Press)
                    .or_else(|| given(button, "open").map(Does::Open))?,
                strong: button["strong"] == true,
                danger: button["danger"] == true,
                hold: button["hold"] == true,
                confirm: text(button, "confirm"),
                write: given(button, "write").as_ref().map(typed),
            };
            Some(button.into())
        })
        .collect()
}

fn line(row: &Value) -> Option<Line> {
    let line = Line {
        title: text(row, "title"),
        sub: text(row, "sub"),
        note: text(row, "note"),
        value: text(row, "value"),
        icon: text(row, "icon"),
        tone: match row["tone"].as_str() {
            Some("good") => Tone::Good,
            Some("accent") => Tone::Accent,
            Some("danger") => Tone::Danger,
            Some("muted") => Tone::Muted,
            _ => Tone::Plain,
        },
        bar: share(row, "bar"),
        mark: share(row, "mark"),
        open: given(row, "open"),
        here: match &row["here"] {
            Value::Bool(true) => Some(Here::Below),
            Value::String(id) => Some(Here::Instead(id.clone())),
            _ => None,
        },
        press: given(row, "press"),
        buttons: buttons(row),
        at: row["at"].as_u64(),
    };
    let says = [&line.title, &line.sub, &line.value]
        .iter()
        .any(|said| !said.is_empty());
    (says || !line.buttons.is_empty()).then_some(line)
}

fn fenced(code: &str) -> String {
    let longest = code.split(|letter| letter != '`').map(str::len).max();
    let fence = "`".repeat(longest.unwrap_or_default().max(2) + 1);
    format!("{fence}\n{code}\n{fence}")
}

fn content(row: &Value) -> Option<Content> {
    if row["head"].is_string() {
        return Some(Content::Heading {
            head: text(row, "head"),
            note: text(row, "note"),
        });
    }
    if row["text"].is_string() {
        let said = text(row, "text");
        let look = match row["as"].as_str() {
            Some("quiet") => Look::Quiet,
            Some("markdown") => Look::Markdown,
            Some("code") => Look::Code,
            Some("diff") => Look::Diff,
            _ => Look::Plain,
        };
        return Some(Content::Text {
            text: match look {
                Look::Code => fenced(&said).into(),
                _ => said.into(),
            },
            look,
            side: match row["from"].as_str() {
                Some("person") => Some(Side::Person),
                Some("other") => Some(Side::Other),
                _ => None,
            },
        });
    }
    if row["numbers"].is_array() {
        let numbers = each(row, "numbers");
        return Some(Content::Numbers(
            numbers
                .map(|one| (text(one, "name"), text(one, "value")))
                .collect(),
        ));
    }
    if row["bars"].is_array() {
        let bars = each(row, "bars");
        return Some(Content::Bars(
            bars.map(|one| Bar {
                name: text(one, "name"),
                value: one["value"].as_f64().unwrap_or_default().max(0.),
                said: text(one, "said"),
                open: given(one, "open"),
            })
            .collect(),
        ));
    }
    if let Some(write) = given(row, "write") {
        let press = given(&write, "press")?;
        let write = Write {
            typed: typed(&write),
            lines: write["lines"].as_u64().unwrap_or(1).max(1) as usize,
            most: row["most"].as_u64().map(|most| most as usize),
            keep: row["keep"] == true,
            about: Some(text(row, "about"))
                .filter(|about| !about.is_empty())
                .unwrap_or_else(|| press.to_string()),
            press,
        };
        return Some(Content::Write(write.into()));
    }
    if let Some(choose) = given(row, "choose") {
        let choose = Choose {
            id: text(&choose, "id"),
            many: choose["many"] == true,
            own: choose["own"] == true,
            from: each(&choose, "from")
                .map(|one| (text(one, "id"), text(one, "title"), text(one, "sub")))
                .collect(),
            chosen: each(row, "chosen")
                .filter_map(|id| id.as_str().map(str::to_owned))
                .collect(),
        };
        return Some(Content::Choose(choose.into()));
    }
    line(row).map(|line| Content::Line(line.into()))
}

impl Row {
    pub fn fits(&self, key: &str, wanted: &Value) -> bool {
        self.of[key].is_null() || self.of[key] == *wanted
    }
}

impl View {
    pub fn read(view: &Value) -> Self {
        Self {
            title: text(view, "title"),
            note: text(view, "note"),
            empty: text(view, "empty"),
            problem: text(view, "problem"),
            rows: each(view, "rows")
                .filter_map(|row| {
                    Some(Row {
                        id: text(row, "id"),
                        of: row["of"].clone(),
                        content: content(row)?,
                    })
                })
                .collect(),
            buttons: buttons(view),
            now: view["now"] == true,
            again: view["again"].as_u64().map(Duration::from_millis),
            earlier: given(view, "earlier"),
            about: text(view, "about"),
        }
    }

    pub fn problem(problem: String) -> Self {
        Self {
            problem,
            ..Self::default()
        }
    }

    pub fn rows_inside(&self) -> Vec<Row> {
        if !self.problem.is_empty() {
            return vec![Row {
                id: String::new(),
                of: Value::Null,
                content: Content::Text {
                    text: self.problem.as_str().into(),
                    look: Look::Quiet,
                    side: None,
                },
            }];
        }
        let mut rows = self.rows.clone();
        for row in &mut rows {
            if let Content::Line(line) = &mut row.content
                && line.here.is_some()
            {
                Arc::make_mut(line).here = None;
            }
        }
        rows
    }

    pub fn is_talk(&self) -> bool {
        self.rows
            .iter()
            .any(|row| matches!(row.content, Content::Text { side: Some(_), .. }))
    }

    pub fn has_said(&self, said: &str) -> bool {
        self.rows.iter().any(|row| {
            matches!(&row.content, Content::Text { text, side: Some(Side::Person), .. } if text.trim() == said)
        })
    }

    pub fn is_about(&self, about: &str) -> bool {
        let is_kept = |write: &Arc<Write>| write.keep && write.about == about;
        self.about == about || self.writes().any(is_kept)
    }

    pub fn writes(&self) -> impl Iterator<Item = &Arc<Write>> {
        self.rows.iter().filter_map(|row| match &row.content {
            Content::Write(write) => Some(write),
            _ => None,
        })
    }

    pub fn choices(&self) -> impl Iterator<Item = &Arc<Choose>> {
        self.rows.iter().filter_map(|row| match &row.content {
            Content::Choose(choose) => Some(choose),
            _ => None,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub say: String,
    pub view: Option<View>,
    pub close: bool,
}

impl Answer {
    pub fn read(answer: &Value) -> Self {
        Self {
            say: answer
                .as_str()
                .map_or_else(|| text(answer, "say"), str::to_owned),
            view: given(answer, "view").as_ref().map(View::read),
            close: answer["close"] == true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    Sending,
    Waiting(String),
    Unsure,
    Failed(String),
    Sent,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeptText {
    pub once: String,
    #[serde(rename = "mod")]
    pub mod_id: String,
    pub about: String,
    pub press: Value,
    #[serde(default)]
    pub chosen: Value,
    pub text: String,
    pub standing: Standing,
}

impl KeptText {
    pub fn hear(&mut self, answer: &Result<Value, String>) {
        self.standing = match answer {
            Ok(answer) if answer["unsure"] == true => Standing::Unsure,
            Ok(answer) => match answer["later"].as_str() {
                Some(why) => Standing::Waiting(why.to_owned()),
                None => Standing::Sent,
            },
            Err(why) => Standing::Failed(why.clone()),
        };
    }
}

pub fn new_name() -> Result<String, String> {
    let mut random = [0; 16];
    system::random(&mut random).map_err(|error| error.to_string())?;
    Ok(random.map(|byte| format!("{byte:02x}")).concat())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub mod_id: String,
    pub id: String,
    pub title: String,
    pub text: String,
    pub open: Option<Value>,
    pub buttons: Vec<Arc<Button>>,
    pub until: Option<u64>,
    pub quiet: bool,
    pub about: String,
    pub away: bool,
    pub at: Option<u64>,
}

#[derive(Debug, PartialEq)]
pub enum Due {
    Now,
    Never,
    In(Duration),
}

impl Notice {
    pub fn read(notice: &Value) -> Self {
        Self {
            mod_id: text(notice, "mod"),
            id: text(notice, "id"),
            title: text(notice, "title"),
            text: text(notice, "text"),
            open: given(notice, "open"),
            buttons: buttons(notice),
            until: notice["until"].as_u64(),
            quiet: notice["quiet"] == true,
            about: text(notice, "about"),
            away: notice["away"] == true,
            at: notice["at"].as_u64(),
        }
    }

    pub fn tag(&self) -> String {
        format!("{} {}", card_of(&self.mod_id), self.id)
    }

    pub fn mod_of(tag: &str) -> Option<&str> {
        tag.strip_prefix(KEYS)?.strip_prefix(' ')?.split(' ').next()
    }

    pub fn due(&self, now: u64, unused: Duration, is_locked: bool) -> Due {
        let last_used = now.saturating_sub(unused.as_millis() as u64);
        let away = Duration::from_millis(limits().away);
        if self.until.is_some_and(|until| until <= now)
            || self.away && self.at.is_some_and(|at| at < last_used)
        {
            Due::Never
        } else if !self.away || is_locked || unused >= away {
            Due::Now
        } else {
            Due::In(away - unused)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(extras: Value) -> Listed {
        Listed {
            id: "dice".to_owned(),
            name: "Dice".to_owned(),
            icon: "sparkle".to_owned(),
            extras,
            ..Listed::default()
        }
    }

    #[test]
    fn a_view_keeps_the_rows_lattice_knows_and_leaves_out_the_others() {
        let view = View::read(&json!({
            "title": "Dice",
            "rows": [
                {"head": "Today", "note": "2 throws"},
                {"hologram": {"depth": 3}},
                {"id": "a", "title": "Four", "value": 4, "bar": 1.4, "here": true, "open": {"n": 1}, "of": {"kind": "d6"}},
                {"text": "**Hi**", "as": "markdown", "from": "person"},
                {"numbers": [{"name": "Throws", "value": 12}]},
                {"bars": [{"name": "Mon", "value": 3, "said": "3 throws"}]},
                {"write": {"hint": "Say", "press": 1}, "most": 5, "keep": true, "about": "a/b"},
                {"write": {"hint": "Nowhere to send it"}},
                {"choose": {"id": "c", "from": [{"id": "x", "title": "X"}], "own": true}, "chosen": ["x"]},
                "not a row"
            ],
            "buttons": [{"title": "Throw", "press": "throw", "hold": true}, {"title": "Nothing"}],
            "again": 1500,
            "later": "a field of a newer standard"
        }));
        let kinds = view.rows.iter().map(|row| match &row.content {
            Content::Heading { .. } => "heading",
            Content::Line(_) => "line",
            Content::Text { .. } => "text",
            Content::Numbers(_) => "numbers",
            Content::Bars(_) => "bars",
            Content::Write(_) => "write",
            Content::Choose(_) => "choose",
        });
        assert_eq!(
            kinds.collect::<Vec<_>>(),
            [
                "heading", "line", "text", "numbers", "bars", "write", "choose"
            ]
        );
        let Content::Line(line) = &view.rows[1].content else {
            panic!("{:?}", view.rows[1]);
        };
        assert_eq!((line.value.as_str(), line.bar), ("4", Some(1.)));
        assert_eq!(line.here, Some(Here::Below));
        assert!(view.rows[1].fits("kind", &json!("d6")) && view.rows[1].fits("size", &json!(1)));
        assert!(!view.rows[1].fits("kind", &json!("d20")));
        assert!(view.is_talk() && view.is_about("a/b") && !view.is_about("a"));
        assert_eq!(view.again, Some(Duration::from_millis(1500)));
        assert_eq!(view.buttons.len(), 1);
        assert!(view.buttons[0].hold);
    }

    #[test]
    fn an_answer_is_a_sentence_nothing_or_what_happens_next() {
        assert_eq!(Answer::read(&json!("Done")).say, "Done");
        assert_eq!(Answer::read(&Value::Null), Answer::default());
        let answer = Answer::read(&json!({"say": "Gone", "close": true, "view": {"title": "T"}}));
        assert_eq!((answer.say.as_str(), answer.close), ("Gone", true));
        assert_eq!(answer.view.unwrap().title, "T");
    }

    #[test]
    fn a_kept_text_waits_fails_or_leaves_it_to_the_person() {
        let mut kept = KeptText {
            once: "a".to_owned(),
            mod_id: "dice".to_owned(),
            about: "x".to_owned(),
            press: json!(1),
            chosen: Value::Null,
            text: "Hi".to_owned(),
            standing: Standing::Sending,
        };
        for (answer, standing) in [
            (
                Ok(json!({"later": "Not now"})),
                Standing::Waiting("Not now".to_owned()),
            ),
            (Ok(json!({"unsure": true})), Standing::Unsure),
            (Err("Gone".to_owned()), Standing::Failed("Gone".to_owned())),
            (Ok(json!("Sent")), Standing::Sent),
            (Ok(Value::Null), Standing::Sent),
        ] {
            kept.hear(&answer);
            assert_eq!(kept.standing, standing, "{answer:?}");
            let written = serde_json::to_string(&kept).unwrap();
            assert_eq!(serde_json::from_str::<KeptText>(&written).unwrap(), kept);
        }
        assert_ne!(new_name().unwrap(), new_name().unwrap());
    }

    #[test]
    fn a_notice_for_an_empty_chair_waits_until_nobody_uses_the_pc() {
        let limit = Duration::from_millis(limits().away);
        let second = Duration::from_secs(1);
        let now = 10_000_000;
        let ago = |time: Duration| now - time.as_millis() as u64;
        let notice = |fields: Value| {
            let mut notice = json!({"mod": "dice", "id": "a", "title": "Four"});
            notice
                .as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            Notice::read(&notice)
        };
        let plain = notice(json!({}));
        assert_eq!(plain.due(now, Duration::ZERO, false), Due::Now);
        assert_eq!(Notice::mod_of(&plain.tag()), Some("dice"));
        assert_eq!(Notice::mod_of("lattice"), None);
        let over = notice(json!({"until": now}));
        assert_eq!(over.due(now, Duration::ZERO, false), Due::Never);
        let away = notice(json!({"away": true}));
        assert_eq!(away.due(now, second, false), Due::In(limit - second));
        assert_eq!(away.due(now, limit, false), Due::Now);
        assert_eq!(away.due(now, second, true), Due::Now);
        let dated = notice(json!({"away": true, "at": ago(limit)}));
        assert_eq!(dated.due(now, second, false), Due::Never);
        assert_eq!(dated.due(now, limit, false), Due::Now);
    }

    #[test]
    fn a_part_of_a_shared_mod_has_a_key_no_folder_can_take() {
        let key = Part::Widget.key("dice", "last");
        assert_eq!(Part::read(&key), Some(("dice", Part::Widget, "last")));
        for other in [
            "shared/panel/0",
            "shared/dice/panel/0",
            "sessions",
            "dice/key/a",
            "shared/a/key/b/c",
        ] {
            assert_eq!(Part::read(other), None, "{other}");
        }
    }

    #[test]
    fn what_a_mod_may_do_is_said_in_words() {
        let mut dice = listed(json!({}));
        dice.asks.runs =
            "Runs dice.py with python. A program has all the rights of your account".to_owned();
        dice.asks.reads = vec![TOPICS[0].1.to_owned(), "Reads from Lamp: light".to_owned()];
        dice.asks.does = [ACTS[0], ACTS[1], ACTS[2], COMMON[1]]
            .map(|(_, about)| about.to_owned())
            .to_vec();
        dice.settings = vec![
            json!({"key": "token", "title": "Token", "ask": "secret"})
                .as_object()
                .unwrap()
                .clone(),
        ];
        let said = may_do(&dice)
            .into_iter()
            .map(|(when, what)| format!("{when}: {what}"))
            .collect::<Vec<_>>();
        assert_eq!(
            said,
            [
                "Runs dice.py with python: A program has all the rights of your account",
                "May read: the workspace you have open: its name and folders\nReads from Lamp: light",
                "May do: start an agent in a folder, with an optional message\nsend messages to your agents\nshow one of your sessions\nshow notifications",
                "Asks for: Token",
            ]
        );
    }

    #[test]
    fn the_part_for_lattice_is_read_like_a_mod_of_lattice() {
        assert_eq!(for_lattice(&listed(json!({}))), None);
        let part = for_lattice(&listed(
            json!({"pages": [{"title": "Docs", "url": "https://a.b"}]}),
        ));
        let part = part.unwrap();
        assert_eq!(part.id, "shared/dice");
        let manifest = part.manifest.unwrap();
        assert_eq!((manifest.name.as_str(), manifest.pages.len()), ("Dice", 1));
        let wrong = for_lattice(&listed(
            json!({"pages": [{"title": "Docs", "url": "ftp:"}]}),
        ));
        assert_eq!(
            wrong.unwrap().manifest.unwrap_err(),
            "for.lattice.pages[0].url: needs to start with https:// or http://"
        );
    }

    #[test]
    fn an_act_goes_by_the_rules_for_other_programs() {
        let read =
            |act: &str, rest: Value| Act::read(act, rest.as_object().unwrap(), &Arc::default());
        let here = std::env::temp_dir();
        assert!(matches!(
            read(START, json!({"agent": "claude", "folder": here})),
            Ok(Act::Ask(Ask::Start { .. }))
        ));
        assert_eq!(
            read(SAY, json!({"id": "a", "text": "!rm"})),
            Err("A message that starts with ! would run as a command".to_owned())
        );
        assert_eq!(
            read(SHOW, json!({"id": "a", "resume": true})),
            Ok(Act::Ask(Ask::Open {
                id: "a".to_owned(),
                resume: false
            }))
        );
        assert_eq!(read(TERMINAL, json!({})), Ok(Act::Terminal(None)));
        assert!(
            read(TERMINAL, json!({"folder": here.join("not-there")}))
                .unwrap_err()
                .ends_with("is not there any more")
        );
        assert_eq!(
            read(RUN, json!({"folder": here, "run": ["git", "log"]})),
            Ok(Act::Run {
                title: "git".to_owned(),
                program: "git".to_owned(),
                args: vec!["log".to_owned()],
                folder: here.clone(),
            })
        );
        assert!(read(RUN, json!({"folder": here, "run": []})).is_err());
        assert!(read(RUN, json!({"run": ["git"]})).is_err());
        assert!(read("session.stop", json!({})).is_err());
        let about = app();
        for (id, _) in ACTS {
            assert_ne!(read(id, json!({})), Err(unknown(id)));
            assert!(about.acts.iter().any(|act| act.id == id));
        }
    }
}
