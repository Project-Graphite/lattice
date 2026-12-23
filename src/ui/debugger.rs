use super::viewer::language::pool::{same, within};
use super::{Hub, HubEvent, Open};
use crate::debug::adapters::{self, Reached};
use crate::debug::client::{Connection, Event};
use crate::debug::{Breakpoint, configs, expression_at};
use crate::files;
use crate::log_text::{Level, Line, LogText};
use crate::lsp::client::Answer;
use crate::lsp::process::Running;
use crate::lsp::servers::Places;
use crate::mailbox::Mailbox;
use crate::theme::ink;
use gpui_kit::component::input::LineDecoration;
use gpui_kit::*;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

const SETTLE: Duration = Duration::from_millis(150);
const SAVE_AFTER: Duration = Duration::from_millis(500);
const GOODBYE: Duration = Duration::from_secs(2);
const FRAMES: usize = 50;
const CHILDREN: usize = 500;
const OUTPUTS: [&str; 3] = ["stdout", "stderr", "console"];

#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub name: String,
    pub folder: PathBuf,
    pub configuration: Value,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    Starting,
    Running,
    Paused,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    id: i64,
    pub name: String,
    pub path: Option<PathBuf>,
    pub line: usize,
    own: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Variable {
    pub name: String,
    pub value: String,
    pub kind: String,
    pub reference: i64,
}

pub struct Node {
    pub key: String,
    pub depth: usize,
    pub variable: Variable,
    pub open: bool,
}

struct Mark {
    id: Option<i64>,
    verified: bool,
    message: Option<String>,
}

pub struct Session {
    pub wanted: Wanted,
    pub phase: Phase,
    pub why: String,
    pub thread: i64,
    pub threads: Vec<(i64, String)>,
    pub frames: Vec<Frame>,
    pub frame: usize,
    scopes: Vec<Variable>,
    children: HashMap<i64, Vec<Variable>>,
    marks: HashMap<PathBuf, Vec<Mark>>,
    configured: bool,
    capabilities: Value,
    connection: Option<Connection>,
    port: Option<u16>,
    running: Option<Running>,
    looking: Option<Task<()>>,
    tasks: Vec<Task<()>>,
}

impl Session {
    fn new(wanted: Wanted) -> Self {
        Self {
            wanted,
            phase: Phase::Starting,
            why: String::new(),
            thread: 0,
            threads: Vec::new(),
            frames: Vec::new(),
            frame: 0,
            scopes: Vec::new(),
            children: HashMap::new(),
            marks: HashMap::new(),
            configured: false,
            capabilities: Value::Null,
            connection: None,
            port: None,
            running: None,
            looking: None,
            tasks: Vec::new(),
        }
    }

    fn can(&self, what: &str) -> bool {
        self.capabilities[what] == true
    }
}

pub struct Debugger {
    hub: WeakEntity<Hub>,
    places: Places,
    pub session: Option<Session>,
    pub output: LogText,
    pub problem: Option<(String, Option<&'static str>)>,
    pub asking: Option<Wanted>,
    open: HashSet<String>,
    seen: HashSet<String>,
    saving: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

pub enum DebuggerEvent {
    Marks,
    Said,
}

impl EventEmitter<DebuggerEvent> for Debugger {}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn frames(answer: &Value) -> Vec<Frame> {
    list(&answer["stackFrames"])
        .map(|frame| {
            let source = &frame["source"];
            let path = source["path"]
                .as_str()
                .filter(|_| source["sourceReference"].as_i64().unwrap_or(0) == 0)
                .map(|path| Path::new(path).components().collect::<PathBuf>())
                .filter(|path| path.is_file());
            Frame {
                id: frame["id"].as_i64().unwrap_or_default(),
                name: text(&frame["name"]),
                line: frame["line"].as_u64().unwrap_or(1).max(1) as usize,
                own: path.is_some()
                    && frame["presentationHint"] != "subtle"
                    && source["presentationHint"] != "deemphasize",
                path,
            }
        })
        .collect()
}

fn variables(answer: &Answer) -> Vec<Variable> {
    let note = |name: &str, value: String| Variable {
        name: name.to_owned(),
        value,
        kind: String::new(),
        reference: 0,
    };
    let answer = match answer {
        Ok(answer) => &answer["variables"],
        Err(problem) => return vec![note("", problem.clone())],
    };
    let mut found = list(answer)
        .take(CHILDREN)
        .map(|variable| Variable {
            name: text(&variable["name"]),
            value: text(&variable["value"]),
            kind: text(&variable["type"]),
            reference: variable["variablesReference"].as_i64().unwrap_or(0),
        })
        .collect::<Vec<_>>();
    let more = list(answer).count() - found.len();
    if more > 0 {
        found.push(note("…", format!("{more} more")));
    }
    found
}

fn mark(answer: &Value) -> Mark {
    Mark {
        id: answer["id"].as_i64(),
        verified: answer["verified"] == true,
        message: answer["message"].as_str().map(str::to_owned),
    }
}

impl Debugger {
    pub fn of(hub: &Entity<Hub>, cx: &mut App) -> Entity<Self> {
        if let Some(debugger) = &hub.read(cx).debugger {
            return debugger.clone();
        }
        let paths = hub.read(cx).paths.clone();
        let debugger = cx.new(|cx| Self {
            hub: hub.downgrade(),
            places: Places::new(paths.home, paths.data),
            session: None,
            output: LogText::default(),
            problem: None,
            asking: None,
            open: HashSet::new(),
            seen: HashSet::new(),
            saving: None,
            _subscriptions: [
                cx.on_app_quit(|this: &mut Self, _| {
                    this.session = None;
                    async {}
                }),
                cx.subscribe(hub, |this, _, event, cx| {
                    if let HubEvent::FilesMoved(pairs) = event {
                        this.files_moved(pairs, cx);
                    }
                }),
            ],
        });
        hub.update(cx, |hub, _| hub.debugger = Some(debugger.clone()));
        debugger
    }

    pub fn breakpoints<'a>(&self, path: &Path, cx: &'a App) -> &'a [Breakpoint] {
        self.hub
            .upgrade()
            .and_then(|hub| hub.read(cx).state.breakpoints.get(path))
            .map_or(&[], Vec::as_slice)
    }

    fn change(
        &mut self,
        path: &Path,
        change: impl FnOnce(&mut Vec<Breakpoint>),
        cx: &mut Context<Self>,
    ) {
        self.hub
            .update(cx, |hub, cx| {
                let known = hub.state.breakpoints.entry(path.to_owned()).or_default();
                change(known);
                known.sort_by_key(|breakpoint| breakpoint.line);
                if known.is_empty() {
                    hub.state.breakpoints.remove(path);
                }
                hub.save_state(cx);
            })
            .ok();
        if let Some(connection) = self
            .session
            .as_ref()
            .filter(|session| session.configured)
            .and_then(|session| session.connection.clone())
        {
            let placed = self.place(&connection, path, cx);
            let path = path.to_owned();
            cx.spawn(async move |this, cx| {
                let placed = placed.await;
                this.update(cx, |this, cx| this.placed(path, placed, cx))
                    .ok();
            })
            .detach();
        }
        cx.emit(DebuggerEvent::Marks);
        cx.notify();
    }

    pub fn toggle(&mut self, path: &Path, line: usize, cx: &mut Context<Self>) {
        self.change(
            path,
            |known| match known.iter().position(|known| known.line == line) {
                Some(at) => {
                    known.remove(at);
                }
                None => known.push(Breakpoint {
                    line,
                    condition: None,
                }),
            },
            cx,
        );
    }

    pub fn set_condition(
        &mut self,
        path: &Path,
        line: usize,
        condition: &str,
        cx: &mut Context<Self>,
    ) {
        let condition = Some(condition.trim().to_owned()).filter(|text| !text.is_empty());
        self.change(
            path,
            |known| match known.iter_mut().find(|known| known.line == line) {
                Some(known) => known.condition = condition,
                None => known.push(Breakpoint { line, condition }),
            },
            cx,
        );
    }

    pub fn follow(&mut self, path: &Path, moved: impl Fn(usize) -> usize, cx: &mut Context<Self>) {
        let changed = self.hub.update(cx, |hub, _| {
            let Some(known) = hub.state.breakpoints.get_mut(path) else {
                return false;
            };
            let before = known.clone();
            for breakpoint in known.iter_mut() {
                breakpoint.line = moved(breakpoint.line);
            }
            known.dedup_by_key(|breakpoint| breakpoint.line);
            *known != before
        });
        if changed.unwrap_or(false) {
            self.saving = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SAVE_AFTER).await;
                this.update(cx, |this, cx| {
                    this.hub.update(cx, |hub, cx| hub.save_state(cx)).ok();
                })
                .ok();
            }));
            cx.emit(DebuggerEvent::Marks);
            cx.notify();
        }
    }

    fn files_moved(&mut self, pairs: &[(PathBuf, PathBuf)], cx: &mut Context<Self>) {
        self.hub
            .update(cx, |hub, cx| {
                let known = std::mem::take(&mut hub.state.breakpoints);
                hub.state.breakpoints = known
                    .into_iter()
                    .map(|(path, lines)| {
                        let moved = pairs.iter().find_map(|(from, to)| {
                            let rest = path.strip_prefix(from).ok()?;
                            Some(to.join(rest).components().collect())
                        });
                        (moved.unwrap_or(path), lines)
                    })
                    .collect();
                hub.save_state(cx);
            })
            .ok();
        cx.notify();
    }

    pub fn verdict(&self, path: &Path, at: usize) -> (bool, Option<&str>) {
        let mark = self
            .session
            .as_ref()
            .filter(|session| session.configured)
            .map(|session| session.marks.get(path).and_then(|marks| marks.get(at)));
        match mark {
            Some(Some(mark)) => (mark.verified, mark.message.as_deref()),
            Some(None) => (false, None),
            None => (true, None),
        }
    }

    pub fn paused_at(&self) -> Option<&Frame> {
        let session = self.session.as_ref()?;
        session.frames.get(session.frame)
    }

    pub fn paused_line(&self, path: &Path, cx: &App) -> Option<(usize, Hsla)> {
        let frame = self
            .paused_at()
            .filter(|frame| frame.path.as_ref().is_some_and(|paused| same(paused, path)))?;
        let ink = ink(cx);
        Some((
            frame.line - 1,
            match self.session.as_ref()?.frame {
                0 => ink.warning,
                _ => ink.positive,
            },
        ))
    }

    pub fn decorations(
        &self,
        path: &Path,
        hovered: Option<usize>,
        cx: &App,
    ) -> Vec<LineDecoration> {
        let ink = ink(cx);
        let known = self.breakpoints(path, cx);
        let free = |line: usize| !known.iter().any(|breakpoint| breakpoint.line == line);
        let mut found = known
            .iter()
            .enumerate()
            .map(|(at, breakpoint)| {
                let (icon, color) = match self.verdict(path, at) {
                    (false, _) => ("icons/circle.svg", ink.muted),
                    _ if breakpoint.condition.is_some() => {
                        ("lattice/breakpoint-condition.svg", ink.danger)
                    }
                    _ => ("lattice/breakpoint.svg", ink.danger),
                };
                LineDecoration::new(breakpoint.line).with_gutter_icon(icon, color)
            })
            .collect::<Vec<_>>();
        let paused = self.paused_line(path, cx);
        if let Some((line, color)) = paused.filter(|&(line, _)| free(line)) {
            found.push(LineDecoration::new(line).with_gutter_icon("icons/arrow-right.svg", color));
        }
        if let Some(line) =
            hovered.filter(|&line| free(line) && paused.is_none_or(|(paused, _)| paused != line))
        {
            found.push(
                LineDecoration::new(line)
                    .with_gutter_icon("lattice/breakpoint.svg", ink.danger.opacity(0.4)),
            );
        }
        found
    }

    pub fn start(&mut self, wanted: Wanted, cx: &mut Context<Self>) {
        self.problem = None;
        cx.notify();
        let Some(hub) = self.hub.upgrade() else {
            return;
        };
        let settings = &hub.read(cx).settings;
        if settings.language.trusts(&wanted.folder) != Some(true) {
            self.asking = Some(wanted);
            return;
        }
        let config = settings.debug.clone();
        self.asking = None;
        self.finish(cx);
        self.output = LogText::default();
        let left_out = configs::left_out(&wanted.configuration);
        if !left_out.is_empty() {
            self.note(
                &format!("Not used by Lattice: {}", left_out.join(", ")),
                Level::Warning,
                cx,
            );
        }
        let kind = adapters::kind(&wanted.configuration).to_owned();
        let (configuration, folder) = (wanted.configuration.clone(), wanted.folder.clone());
        let places = self.places.clone();
        let starting = cx.background_spawn(async move {
            adapters::command(&configuration, &folder, &places, &config)
                .map(|command| adapters::start(command, &folder))
                .transpose()
        });
        let mut session = Session::new(wanted);
        session.tasks.push(cx.spawn(async move |this, cx| {
            let started = starting.await;
            this.update(cx, |this, cx| match started {
                Ok(Some(reached)) => this.reached(reached, cx),
                Ok(None) => {
                    let (problem, install) = adapters::missing(&kind);
                    this.fail(problem, install, cx);
                }
                Err(error) => {
                    this.fail(format!("The debugger did not start: {error}"), None, cx);
                }
            })
            .ok();
        }));
        self.session = Some(session);
    }

    pub fn trust(&mut self, trusted: bool, cx: &mut Context<Self>) {
        let Some(wanted) = self.asking.take() else {
            return;
        };
        if trusted {
            self.hub
                .update(cx, |hub, cx| {
                    hub.change_settings(
                        |settings| {
                            settings
                                .language
                                .trusted
                                .insert(wanted.folder.clone(), true);
                        },
                        cx,
                    );
                })
                .ok();
            self.start(wanted, cx);
        }
        cx.notify();
    }

    #[cfg(test)]
    pub fn adopt(
        &mut self,
        wanted: Wanted,
        connection: Connection,
        events: Mailbox<Event>,
        cx: &mut Context<Self>,
    ) {
        self.session = Some(Session::new(wanted));
        self.reached(
            Reached {
                connection,
                events,
                running: None,
                port: None,
            },
            cx,
        );
    }

    fn reached(&mut self, reached: Reached, cx: &mut Context<Self>) {
        let Some(session) = &mut self.session else {
            return;
        };
        session.port = reached.port;
        session.running = reached.running;
        let configuration = session.wanted.configuration.clone();
        self.greet(
            reached.connection,
            reached.events,
            text(&configuration["request"]),
            configuration,
            cx,
        );
    }

    fn greet(
        &mut self,
        connection: Connection,
        events: Mailbox<Event>,
        request: String,
        configuration: Value,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = &mut self.session else {
            return;
        };
        session.connection = Some(connection.clone());
        session.configured = false;
        let hello = connection.request(
            "initialize",
            json!({
                "clientID": "lattice",
                "clientName": "Lattice",
                "adapterID": adapters::kind(&configuration),
                "locale": "en",
                "linesStartAt1": true,
                "columnsStartAt1": true,
                "pathFormat": "path",
                "supportsVariableType": true,
                "supportsStartDebuggingRequest": true,
            }),
        );
        session.tasks.push(cx.spawn(async move |this, cx| {
            let hello = hello.await;
            let greeted = this.update(cx, |this, cx| match hello {
                Ok(capabilities) => {
                    if let Some(session) = &mut this.session {
                        session.capabilities = capabilities;
                    }
                    this.launch(&connection, &request, configuration, cx);
                }
                Err(problem) => this.fail(problem, None, cx),
            });
            if greeted.is_err() {
                return;
            }
            loop {
                let batch = events.receive().await;
                let heard = this.update(cx, |this, cx| {
                    for event in batch {
                        this.heard(&connection, event, cx);
                    }
                });
                if heard.is_err() {
                    break;
                }
            }
        }));
    }

    fn launch(
        &mut self,
        connection: &Connection,
        request: &str,
        configuration: Value,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = &mut self.session else {
            return;
        };
        let launched = connection.request(request, configuration);
        session.tasks.push(cx.spawn(async move |this, cx| {
            let launched = launched.await;
            this.update(cx, |this, cx| match launched {
                Ok(_) => {
                    if let Some(session) = &mut this.session
                        && session.phase == Phase::Starting
                    {
                        session.phase = Phase::Running;
                        cx.notify();
                    }
                }
                Err(problem) => this.fail(problem, None, cx),
            })
            .ok();
        }));
    }

    fn heard(&mut self, connection: &Connection, event: Event, cx: &mut Context<Self>) {
        let Some(session) = &mut self.session else {
            return;
        };
        match event {
            Event::Told { event, body } => match event.as_str() {
                "initialized" => self.configure(connection, cx),
                "stopped" => self.paused(&body, cx),
                "continued"
                    if session.phase == Phase::Paused
                        && (body["allThreadsContinued"] != false
                            || body["threadId"] == session.thread) =>
                {
                    self.went_on(cx);
                }
                "capabilities" => {
                    if let (Some(known), Some(new)) = (
                        session.capabilities.as_object_mut(),
                        body["capabilities"].as_object(),
                    ) {
                        known.extend(new.clone());
                    }
                }
                "breakpoint" => {
                    let changed = mark(&body["breakpoint"]);
                    if let Some(known) = session
                        .marks
                        .values_mut()
                        .flatten()
                        .find(|known| known.id.is_some() && known.id == changed.id)
                    {
                        *known = changed;
                        cx.emit(DebuggerEvent::Marks);
                        cx.notify();
                    }
                }
                "output" if body["category"] != "telemetry" => {
                    let source = body["category"].as_str().unwrap_or("console");
                    let said = text(&body["output"]);
                    self.output.add(source, said.as_bytes());
                    cx.emit(DebuggerEvent::Said);
                    cx.notify();
                }
                "exited" => {
                    let code = body["exitCode"].as_i64().unwrap_or(0);
                    self.flush();
                    self.note(
                        &format!("The program ended with code {code}"),
                        if code == 0 {
                            Level::Plain
                        } else {
                            Level::Warning
                        },
                        cx,
                    );
                }
                "terminated" => self.finish(cx),
                _ => {}
            },
            Event::Asked {
                seq,
                command,
                mut arguments,
            } => match session.port.take_if(|_| command == "startDebugging") {
                Some(port) => {
                    connection.respond(seq, &command, None);
                    let events = Mailbox::new();
                    let dialling = cx.background_spawn({
                        let events = events.clone();
                        async move { Connection::dial(port, events) }
                    });
                    session.tasks.push(cx.spawn(async move |this, cx| {
                        let dialled = dialling.await;
                        this.update(cx, |this, cx| match dialled {
                            Ok(connection) => this.greet(
                                connection,
                                events,
                                text(&arguments["request"]),
                                arguments["configuration"].take(),
                                cx,
                            ),
                            Err(error) => this.fail(error.to_string(), None, cx),
                        })
                        .ok();
                    }));
                }
                None => {
                    connection.respond(seq, &command, Some("Lattice does not support this"));
                }
            },
            Event::Exited => {
                self.flush();
                self.note("The debugger stopped", Level::Warning, cx);
                self.finish(cx);
            }
        }
    }

    fn place(
        &self,
        connection: &Connection,
        path: &Path,
        cx: &App,
    ) -> impl Future<Output = Answer> + Send + use<> {
        let lines = self
            .breakpoints(path, cx)
            .iter()
            .map(|breakpoint| match &breakpoint.condition {
                Some(condition) => json!({ "line": breakpoint.line + 1, "condition": condition }),
                None => json!({ "line": breakpoint.line + 1 }),
            })
            .collect::<Vec<_>>();
        connection.request(
            "setBreakpoints",
            json!({
                "source": { "name": files::name(path), "path": path.to_string_lossy() },
                "breakpoints": lines,
            }),
        )
    }

    fn placed(&mut self, path: PathBuf, answer: Answer, cx: &mut Context<Self>) {
        let marks = match answer {
            Ok(answer) => list(&answer["breakpoints"]).map(mark).collect(),
            Err(problem) => self
                .breakpoints(&path, cx)
                .iter()
                .map(|_| Mark {
                    id: None,
                    verified: false,
                    message: Some(problem.clone()),
                })
                .collect(),
        };
        if let Some(session) = &mut self.session {
            session.marks.insert(path, marks);
            cx.emit(DebuggerEvent::Marks);
            cx.notify();
        }
    }

    fn configure(&mut self, connection: &Connection, cx: &mut Context<Self>) {
        let files = self.hub.read_with(cx, |hub, _| {
            hub.state.breakpoints.keys().cloned().collect::<Vec<_>>()
        });
        let placing = files
            .unwrap_or_default()
            .into_iter()
            .map(|path| (self.place(connection, &path, cx), path))
            .collect::<Vec<_>>();
        let Some(session) = &mut self.session else {
            return;
        };
        session.configured = true;
        let ready = session.can("supportsConfigurationDoneRequest");
        let filters = list(&session.capabilities["exceptionBreakpointFilters"])
            .filter(|filter| filter["default"] == true)
            .map(|filter| filter["filter"].clone())
            .collect::<Vec<_>>();
        let exceptions =
            connection.request("setExceptionBreakpoints", json!({ "filters": filters }));
        let connection = connection.clone();
        session.tasks.push(cx.spawn(async move |this, cx| {
            for (placed, path) in placing {
                let placed = placed.await;
                this.update(cx, |this, cx| this.placed(path, placed, cx))
                    .ok();
            }
            let _ = exceptions.await;
            if ready
                && let Err(problem) = connection.request("configurationDone", Value::Null).await
            {
                this.update(cx, |this, cx| this.fail(problem, None, cx))
                    .ok();
            }
        }));
    }

    fn paused(&mut self, body: &Value, cx: &mut Context<Self>) {
        let Some(session) = &mut self.session else {
            return;
        };
        session.phase = Phase::Paused;
        session.why = [
            text(&body["description"]),
            text(&body["reason"]),
            text(&body["text"]),
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .fold(String::new(), |said, part| {
            if said.to_lowercase().contains(&part.to_lowercase()) {
                said
            } else if said.is_empty() {
                part
            } else {
                format!("{said}: {part}")
            }
        });
        self.look(body["threadId"].as_i64(), cx);
        cx.notify();
    }

    pub fn look(&mut self, thread: Option<i64>, cx: &mut Context<Self>) {
        let Some(session) = &mut self.session else {
            return;
        };
        let Some(connection) = session.connection.clone() else {
            return;
        };
        let looking = cx.background_spawn(async move {
            let threads = list(&connection.request("threads", Value::Null).await?["threads"])
                .map(|thread| {
                    (
                        thread["id"].as_i64().unwrap_or_default(),
                        text(&thread["name"]),
                    )
                })
                .collect::<Vec<_>>();
            let thread = thread
                .or_else(|| threads.first().map(|(id, _)| *id))
                .ok_or("The program has no thread to look at")?;
            let stack = connection
                .request(
                    "stackTrace",
                    json!({ "threadId": thread, "startFrame": 0, "levels": FRAMES }),
                )
                .await?;
            Ok::<_, String>((threads, thread, frames(&stack)))
        });
        session.looking = Some(cx.spawn(async move |this, cx| {
            let looked = looking.await;
            this.update(cx, |this, cx| {
                let (threads, thread, frames) = match looked {
                    Ok(looked) => looked,
                    Err(problem) => return this.note(&problem, Level::Error, cx),
                };
                let Some(session) = &mut this.session else {
                    return;
                };
                let own = frames.iter().position(|frame| frame.own).unwrap_or(0);
                session.threads = threads;
                session.thread = thread;
                session.frames = frames;
                this.show_frame(own, cx);
            })
            .ok();
        }));
    }

    fn spelled(&self, path: &Path, cx: &App) -> PathBuf {
        self.hub
            .upgrade()
            .and_then(|hub| {
                let state = &hub.read(cx).state;
                state
                    .recent_files
                    .iter()
                    .chain(state.breakpoints.keys())
                    .find(|known| same(known, path))
                    .cloned()
            })
            .unwrap_or_else(|| path.to_owned())
    }

    pub fn show_frame(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(frame) = self
            .session
            .as_ref()
            .and_then(|session| session.frames.get(at))
            .cloned()
        else {
            return;
        };
        if let Some(path) = &frame.path {
            let open = Open::FileAt {
                path: self.spelled(path, cx),
                line: frame.line as u32,
                column: 1,
            };
            self.hub.update(cx, |hub, cx| hub.open(open, cx)).ok();
        }
        let Some(session) = &mut self.session else {
            return;
        };
        session.frame = at;
        let Some(connection) = session.connection.clone() else {
            return;
        };
        let scopes = connection.request("scopes", json!({ "frameId": frame.id }));
        session.looking = Some(cx.spawn(async move |this, cx| {
            let scopes = scopes.await;
            this.update(cx, |this, cx| {
                let Some(session) = &mut this.session else {
                    return;
                };
                session.children.clear();
                session.scopes = match &scopes {
                    Ok(answer) => list(&answer["scopes"])
                        .enumerate()
                        .map(|(at, scope)| {
                            let name = text(&scope["name"]);
                            if this.seen.insert(name.clone())
                                && match scope["presentationHint"].as_str() {
                                    Some(hint) => matches!(hint, "arguments" | "locals"),
                                    None => at == 0,
                                }
                            {
                                this.open.insert(name.clone());
                            }
                            Variable {
                                name,
                                value: String::new(),
                                kind: String::new(),
                                reference: scope["variablesReference"].as_i64().unwrap_or(0),
                            }
                        })
                        .collect(),
                    Err(_) => variables(&scopes),
                };
                cx.notify();
            })
            .ok();
            Self::read_variables(&this, &connection, cx).await;
        }));
        cx.emit(DebuggerEvent::Marks);
        cx.notify();
    }

    pub fn tree(&self) -> Vec<Node> {
        fn add(
            this: &Debugger,
            session: &Session,
            within: Option<&str>,
            variables: &[Variable],
            depth: usize,
            nodes: &mut Vec<Node>,
        ) {
            for variable in variables {
                let key = match within {
                    Some(within) => format!("{within}\n{}", variable.name),
                    None => variable.name.clone(),
                };
                let open = variable.reference > 0 && this.open.contains(&key);
                nodes.push(Node {
                    key: key.clone(),
                    depth,
                    variable: variable.clone(),
                    open,
                });
                if open && let Some(children) = session.children.get(&variable.reference) {
                    add(this, session, Some(&key), children, depth + 1, nodes);
                }
            }
        }
        let mut nodes = Vec::new();
        if let Some(session) = &self.session {
            add(self, session, None, &session.scopes, 0, &mut nodes);
        }
        nodes
    }

    fn unread(&self) -> Option<i64> {
        let children = &self.session.as_ref()?.children;
        self.tree()
            .into_iter()
            .filter(|node| node.open)
            .map(|node| node.variable.reference)
            .find(|reference| !children.contains_key(reference))
    }

    async fn read_variables(this: &WeakEntity<Self>, connection: &Connection, cx: &mut AsyncApp) {
        while let Ok(Some(reference)) = this.update(cx, |this, _| this.unread()) {
            let read = connection
                .request("variables", json!({ "variablesReference": reference }))
                .await;
            this.update(cx, |this, cx| {
                if let Some(session) = &mut this.session {
                    session.children.insert(reference, variables(&read));
                    cx.notify();
                }
            })
            .ok();
        }
    }

    pub fn fold(&mut self, key: &str, cx: &mut Context<Self>) {
        if !self.open.remove(key) {
            self.open.insert(key.to_owned());
        }
        self.read_again(cx);
        cx.notify();
    }

    fn read_again(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = &mut self.session
            && session.phase == Phase::Paused
            && let Some(connection) = session.connection.clone()
        {
            session.looking = Some(cx.spawn(async move |this, cx| {
                Self::read_variables(&this, &connection, cx).await;
            }));
        }
    }

    fn evaluate(
        &self,
        expression: &str,
        context: &str,
    ) -> Option<impl Future<Output = Answer> + Send + use<>> {
        let mut arguments = json!({ "expression": expression, "context": context });
        if let Some(frame) = self.paused_at() {
            arguments["frameId"] = frame.id.into();
        }
        let connection = self.session.as_ref()?.connection.as_ref()?;
        Some(connection.request("evaluate", arguments))
    }

    pub fn explain(
        &self,
        path: &Path,
        text: &str,
        offset: usize,
    ) -> Option<(String, impl Future<Output = Answer> + Send + use<>)> {
        self.session.as_ref().filter(|session| {
            session.phase == Phase::Paused && session.can("supportsEvaluateForHovers")
        })?;
        self.paused_at()?
            .path
            .as_ref()
            .filter(|paused| same(paused, path))?;
        let expression = expression_at(text, offset)?.to_owned();
        let asked = self.evaluate(&expression, "hover")?;
        Some((expression, asked))
    }

    pub fn run(&mut self, expression: &str, cx: &mut Context<Self>) {
        self.note(&format!("> {expression}"), Level::Plain, cx);
        let Some(asked) = self.session.as_ref().and_then(|session| {
            self.evaluate(
                expression,
                adapters::console(adapters::kind(&session.wanted.configuration)),
            )
        }) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            this.update(cx, |this, cx| {
                match answer {
                    Ok(answer) => this.note(&text(&answer["result"]), Level::Plain, cx),
                    Err(problem) => this.note(&problem, Level::Error, cx),
                }
                if let Some(session) = &mut this.session {
                    session.children.clear();
                }
                this.read_again(cx);
            })
            .ok();
        })
        .detach();
    }

    pub fn go(&mut self, command: &'static str, cx: &mut Context<Self>) {
        let Some(session) = self
            .session
            .as_mut()
            .filter(|session| session.phase == Phase::Paused)
        else {
            return;
        };
        let Some(connection) = &session.connection else {
            return;
        };
        let asked = connection.request(command, json!({ "threadId": session.thread }));
        session.phase = Phase::Running;
        session.looking = Some(cx.spawn(async move |this, cx| {
            if let Err(problem) = asked.await {
                this.update(cx, |this, cx| {
                    if let Some(session) = &mut this.session {
                        session.phase = Phase::Paused;
                    }
                    this.note(&problem, Level::Error, cx);
                })
                .ok();
                return;
            }
            cx.background_executor().timer(SETTLE).await;
            this.update(cx, |this, cx| this.went_on(cx)).ok();
        }));
        cx.notify();
    }

    fn went_on(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = &mut self.session {
            session.phase = Phase::Running;
            session.frames.clear();
            session.scopes.clear();
            session.children.clear();
            session.looking = None;
            cx.emit(DebuggerEvent::Marks);
            cx.notify();
        }
    }

    pub fn pause(&mut self, cx: &mut Context<Self>) {
        let Some(connection) = self
            .session
            .as_ref()
            .filter(|session| session.phase == Phase::Running)
            .and_then(|session| session.connection.clone())
        else {
            return;
        };
        let pausing = cx.background_spawn(async move {
            let threads = connection.request("threads", Value::Null).await?;
            connection
                .request(
                    "pause",
                    json!({ "threadId": threads["threads"][0]["id"].as_i64().unwrap_or(0) }),
                )
                .await
        });
        cx.spawn(async move |this, cx| {
            if let Err(problem) = pausing.await {
                this.update(cx, |this, cx| this.note(&problem, Level::Error, cx))
                    .ok();
            }
        })
        .detach();
    }

    pub fn restart(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            self.start(session.wanted.clone(), cx);
        }
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if self.session.is_some() {
            self.flush();
            self.note("Stopped", Level::Plain, cx);
            self.finish(cx);
        }
    }

    pub fn fail(&mut self, problem: String, install: Option<&'static str>, cx: &mut Context<Self>) {
        self.problem = Some((problem, install));
        self.finish(cx);
        cx.notify();
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session.take() else {
            return;
        };
        self.flush();
        if let Some(connection) = &session.connection {
            let goodbye = connection.request(
                "disconnect",
                json!({ "terminateDebuggee": session.wanted.configuration["request"] != "attach" }),
            );
            let (running, executor) = (session.running, cx.background_executor().clone());
            cx.background_spawn(async move {
                let _ = within(goodbye, GOODBYE, executor).await;
                drop(running);
            })
            .detach();
        }
        cx.emit(DebuggerEvent::Marks);
        cx.notify();
    }

    fn flush(&mut self) {
        for source in OUTPUTS {
            self.output.add(source, b"\n");
        }
    }

    fn note(&mut self, said: &str, level: Level, cx: &mut Context<Self>) {
        self.output.lines.extend(said.lines().map(|line| Line {
            source: "lattice".to_owned(),
            text: line.to_owned(),
            level,
        }));
        cx.emit(DebuggerEvent::Said);
        cx.notify();
    }
}
