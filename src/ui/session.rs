use super::asker::{About, LINES_SENT};
use super::changes::review;
use super::links::open_link;
use super::list::counted_problems;
use super::requests::{RequestCard, press, sync};
use super::scripts::{Ending, Run, lasted};
use super::session_details::SessionDetails;
use super::{Hub, Open, agent_icon, background, context, empty, icon, state_mark, tool};
use crate::agents::background::{self as jobs, Job};
use crate::agents::options::Picks;
use crate::agents::transcript::{self, Entry, Transcript};
use crate::agents::{Agent, launch, said};
use crate::files;
use crate::live::{Activity, InBeacon};
use crate::scripts::Script;
use crate::terminal::{Launch, Terminal, TerminalEvent, tagged};
use crate::theme::{MONO_FONT, ink};
use beacon_core::Request;
use beacon_core::prompts::PromptPath;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Disableable, Selectable, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

struct Search {
    query: String,
    places: Vec<u64>,
    at: usize,
    landed: bool,
}
pub struct SessionTab {
    hub: Entity<Hub>,
    pub agent: Option<Agent>,
    pub id: Option<String>,
    pub cwd: Option<PathBuf>,
    account: Option<PathBuf>,
    prompt: Option<String>,
    picks: Picks,
    name: Option<String>,
    program: Option<(String, Launch)>,
    script: Option<Script>,
    _released: Option<Subscription>,
    known: HashSet<String>,
    started: bool,
    pub terminal: Option<Entity<Terminal>>,
    reading: bool,
    entries: Vec<Entry>,
    places: Vec<u64>,
    search: Option<Search>,
    part: bool,
    truncated: bool,
    read_ms: Option<u64>,
    read_to: Option<(PathBuf, u64)>,
    heading: Option<String>,
    list: ListState,
    expanded: HashSet<usize>,
    cards: Vec<Entity<RequestCard>>,
    focus: FocusHandle,
    pub shown: bool,
    pub rang: bool,
    problem: Option<String>,
    reported: usize,
    message: Entity<InputState>,
    sending: bool,
    details: Option<Entity<SessionDetails>>,
    _reading: Option<Task<()>>,
    _searching: Option<Task<()>>,
    _message: Subscription,
    _observation: Subscription,
    _terminal: Option<Subscription>,
}

pub enum SessionEvent {
    Changed,
    Finished,
}

impl EventEmitter<SessionEvent> for SessionTab {}

impl SessionTab {
    fn new(
        hub: Entity<Hub>,
        agent: Option<Agent>,
        cwd: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let list = ListState::new(0, ListAlignment::Top, px(600.));
        list.set_follow_mode(FollowMode::Tail);
        let (message, writing) = Self::message_field(window, cx);
        Self {
            _message: writing,
            message,
            sending: false,
            details: None,
            _observation: cx.observe_in(&hub, window, |this, _, window, cx| {
                this.follow(window, cx);
            }),
            hub,
            agent,
            id: None,
            cwd,
            account: None,
            prompt: None,
            picks: Picks::default(),
            name: None,
            program: None,
            script: None,
            _released: None,
            known: HashSet::new(),
            started: false,
            terminal: None,
            reading: false,
            entries: Vec::new(),
            places: Vec::new(),
            search: None,
            part: false,
            truncated: false,
            read_ms: None,
            read_to: None,
            heading: None,
            list,
            expanded: HashSet::new(),
            cards: Vec::new(),
            focus: cx.focus_handle(),
            shown: false,
            rang: false,
            problem: None,
            reported: 0,
            _reading: None,
            _searching: None,
            _terminal: None,
        }
    }

    fn message_field(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let message = cx.new(|cx| InputState::new(window, cx).placeholder("Write a message"));
        let writing = cx.subscribe_in(&message, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.send(window, cx),
            InputEvent::Change => cx.emit(SessionEvent::Changed),
            _ => {}
        });
        (message, writing)
    }

    pub fn settle_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.message.read(cx).value();
        (self.message, self._message) = Self::message_field(window, cx);
        self.message
            .update(cx, |message, cx| message.set_value(text, window, cx));
        self._observation = cx.observe_in(&self.hub, window, |this, _, window, cx| {
            this.follow(window, cx);
        });
        self._terminal = self
            .terminal
            .as_ref()
            .map(|terminal| cx.subscribe_in(terminal, window, Self::heard));
        if let Some(terminal) = &self.terminal {
            terminal.update(cx, |terminal, _| terminal.settle_in());
        }
        self.cards.clear();
        self.details = None;
    }

    pub fn started_here(&self) -> bool {
        self.started
    }

    pub fn shell(
        hub: Entity<Hub>,
        cwd: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(hub, None, cwd, window, cx)
    }

    pub fn start(
        hub: Entity<Hub>,
        agent: Agent,
        cwd: PathBuf,
        account: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let known = {
            let hub = hub.read(cx);
            hub.index
                .sessions
                .iter()
                .map(|session| session.id.clone())
                .chain(hub.live.sessions.iter().map(|session| session.id.clone()))
                .collect()
        };
        let mut this = Self::new(hub, Some(agent), Some(cwd), window, cx);
        this.account = account;
        this.known = known;
        this.started = true;
        this.name = this
            .hub
            .update(cx, |hub, _| hub.naming.take())
            .filter(|_| agent == Agent::Claude);
        this
    }

    pub fn program(
        hub: Entity<Hub>,
        title: String,
        launch: Launch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self::new(hub, None, launch.cwd.clone(), window, cx);
        this.program = Some((title, launch));
        this
    }

    pub fn script(
        hub: Entity<Hub>,
        script: Script,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let launch = script.launch(&launch::shell(None, &hub.read(cx).settings));
        let mut this = Self::program(hub, script.name.clone(), launch, window, cx);
        this.script = Some(script);
        this._released = Some(cx.on_release(|this, cx| {
            if let Some(key) = this.script.as_ref().map(Script::key) {
                this.hub.update(cx, |hub, cx| {
                    hub.runs
                        .retain(|known, run| *known != key || run.tab.upgrade().is_some());
                    cx.notify();
                });
            }
        }));
        this
    }

    pub fn runs(&self, script: &Script) -> bool {
        self.script.as_ref() == Some(script)
    }

    pub fn again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.terminal = None;
        self.launch(window, cx);
        self.focus(window, cx);
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(terminal) = &self.terminal {
            terminal.update(cx, |terminal, cx| terminal.stop(cx));
        }
    }

    pub fn ask_why(&mut self, cx: &mut Context<Self>) {
        let (Some((title, launch)), Some(terminal)) = (&self.program, &self.terminal) else {
            return;
        };
        let terminal = terminal.read(cx);
        let command = self.script.as_ref().map_or_else(
            || format!("{} {}", launch.program, launch.args.join(" ")),
            |script| script.line.clone(),
        );
        let about = About::failure(
            title,
            &command,
            terminal.exit_code().unwrap_or_default(),
            &terminal.last_lines(LINES_SENT),
            launch.cwd.clone(),
        );
        self.hub
            .update(cx, |hub, cx| hub.open(Open::About(about), cx));
    }

    fn note_run(&self, window: &Window, cx: &mut Context<Self>) {
        let Some(script) = &self.script else {
            return;
        };
        let (key, tab) = (script.key(), cx.weak_entity());
        let ended = self.terminal.as_ref().and_then(|terminal| {
            let terminal = terminal.read(cx);
            Some(match terminal.exit_code()? {
                _ if terminal.was_stopped() => Ending::Stopped,
                0 => Ending::Passed,
                code => Ending::Failed(code),
            })
        });
        let unseen = !self.shown || !window.is_window_active();
        let name = script.name.clone();
        self.hub.update(cx, |hub, cx| {
            let since = hub
                .runs
                .get(&key)
                .filter(|_| ended.is_some())
                .map_or_else(Instant::now, |run| run.since);
            let took = since.elapsed();
            match ended.filter(|_| unseen) {
                Some(Ending::Passed) => {
                    hub.say(format!("{name} finished in {}", lasted(took)), cx);
                }
                Some(Ending::Failed(code)) => {
                    hub.fail(format!("{name} failed with code {code}"), cx);
                }
                _ => {}
            }
            hub.runs.insert(
                key,
                Run {
                    tab,
                    since,
                    ended: ended.map(|ending| (took, ending)),
                },
            );
            cx.notify();
        });
    }

    pub fn prompted(mut self, prompt: String, picks: Picks) -> Self {
        self.prompt = Some(prompt);
        self.picks = picks;
        self
    }

    pub fn runs_a_program(&self) -> bool {
        self.program.is_some()
    }

    pub fn past(hub: Entity<Hub>, id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (agent, cwd) = {
            let hub = hub.read(cx);
            match (hub.session(&id), hub.live_session(&id)) {
                (Some(record), _) => (Some(record.agent), record.cwd.clone()),
                (None, Some(live)) => (live.agent, live.cwd.clone()),
                (None, None) => hub.job(&id).map_or((None, None), |job| {
                    (Some(Agent::Claude), Some(job.cwd.clone()))
                }),
            }
        };
        hub.update(cx, |hub, _| hub.claimed.insert(id.clone()));
        let mut this = Self::new(hub, agent, cwd, window, cx);
        this.id = Some(id);
        this.reading = true;
        this
    }

    pub fn title(&self, cx: &App) -> String {
        let hub = self.hub.read(cx);
        let known = self.id.as_ref().and_then(|id| {
            hub.session(id)
                .map(|session| session.title.clone())
                .or_else(|| hub.live_session(id).map(|session| session.title.clone()))
                .or_else(|| hub.job(id).map(|job| job.name.clone()))
        });
        let folder = || self.cwd.as_deref().map(files::name);
        if let Some((title, _)) = &self.program {
            return title.clone();
        }
        known
            .or_else(|| self.name.clone())
            .unwrap_or_else(|| match self.agent {
                Some(agent) => format!("New {} session", agent.name()),
                None => self
                    .heading
                    .clone()
                    .or_else(folder)
                    .unwrap_or_else(|| "Terminal".to_owned()),
            })
    }

    pub fn activity(&self, cx: &App) -> Option<Activity> {
        let hub = self.hub.read(cx);
        self.id
            .as_ref()
            .and_then(|id| {
                hub.live_session(id)
                    .map(|session| session.activity)
                    .or_else(|| hub.job(id).map(|job| job.state.activity()))
            })
            .or_else(|| self.rang.then_some(Activity::NeedsYou))
    }

    pub fn is_running(&self, cx: &App) -> bool {
        self.terminal
            .as_ref()
            .is_some_and(|terminal| terminal.read(cx).exit_code().is_none())
    }

    pub fn is_busy(&self, cx: &App) -> bool {
        let Some(terminal) = self.terminal.as_ref().filter(|_| self.is_running(cx)) else {
            return false;
        };
        let terminal = terminal.read(cx);
        if self.job(cx).is_some() {
            false
        } else if self.program.is_some() {
            true
        } else if self.agent.is_none() {
            terminal.is_busy()
        } else {
            match self.activity(cx) {
                Some(activity) => matches!(
                    activity,
                    Activity::Working | Activity::NeedsYou | Activity::Stalled
                ),
                None => terminal.typed || self.prompt.is_some(),
            }
        }
    }

    fn job<'a>(&self, cx: &'a App) -> Option<&'a Job> {
        self.hub.read(cx).job(self.id.as_ref()?)
    }

    pub fn stays(&self, cx: &App) -> Option<String> {
        let job = self
            .job(cx)
            .filter(|job| job.running && self.is_running(cx))?;
        Some(format!("{} keeps running in the background", job.name))
    }

    pub fn used(&self, cx: &App) -> bool {
        self.terminal.is_some() || !self.message.read(cx).value().is_empty()
    }

    pub fn folder(&self, cx: &App) -> Option<PathBuf> {
        self.terminal
            .as_ref()
            .filter(|_| self.agent.is_none() && self.program.is_none())
            .and_then(|terminal| terminal.read(cx).folder())
            .or_else(|| self.cwd.clone())
    }

    pub fn untouched_shell(&self, cx: &App) -> bool {
        self.agent.is_none()
            && self.id.is_none()
            && self.program.is_none()
            && self.terminal.as_ref().is_none_or(|terminal| {
                let terminal = terminal.read(cx);
                !terminal.typed && terminal.exit_code().is_none() && !terminal.is_busy()
            })
    }

    pub fn show(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = shown;
        if !shown {
            return;
        }
        self.rang = false;
        if self.terminal.is_none() && self.problem.is_none() && !self.reading {
            self.launch(window, cx);
        }
        self.follow(window, cx);
    }

    pub fn begin(&mut self, command: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        if self.terminal.is_some() {
            return;
        }
        self.launch(window, cx);
        if let (Some(terminal), Some(command)) = (&self.terminal, command) {
            terminal.read(cx).write(format!("{command}\r").into_bytes());
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        match self.terminal.as_ref().filter(|_| !self.reading) {
            Some(terminal) => window.focus(&terminal.focus_handle(cx), cx),
            None => window.focus(&self.focus, cx),
        }
    }

    pub fn resume(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let told = self
            .id
            .as_ref()
            .is_some_and(|id| self.hub.read(cx).first_words.contains_key(id));
        if self.terminal.is_none() || told {
            self.launch(window, cx);
        }
        if self.terminal.is_some() {
            self.reading = false;
            cx.emit(SessionEvent::Changed);
        }
        self.focus(window, cx);
        cx.notify();
    }

    fn prepare(&self, words: Option<&str>, cx: &App) -> Result<Launch, String> {
        let hub = self.hub.read(cx);
        let home = &hub.paths.home;
        match (self.agent, &self.id) {
            (None, _) if let Some((_, launch)) = &self.program => Ok(launch.clone()),
            (None, _) => Ok(tagged(
                launch::shell(self.cwd.clone(), &hub.settings),
                &hub.paths.data,
            )),
            (_, Some(id)) if let Some(job) = hub.job(id) => jobs::attach(home, job),
            (_, Some(id)) => {
                let session = hub
                    .session(id)
                    .ok_or("Lattice has not read this session's history yet")?;
                match words {
                    Some(words) => launch::resume_with(session, words, &hub.settings, home),
                    None => launch::resume(session, &hub.settings, home),
                }
            }
            (Some(agent), None) if let Some(prompt) = &self.prompt => launch::ask(
                agent,
                prompt,
                self.cwd.clone().unwrap_or_else(|| home.clone()),
                &self.picks.settings(agent, &hub.settings),
                home,
            ),
            (Some(agent), None) => launch::start(
                agent,
                self.cwd.clone().unwrap_or_else(|| home.clone()),
                self.account.as_deref(),
                &hub.settings,
                home,
            ),
        }
    }

    fn launch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let named = self.name.clone().filter(|_| self.id.is_none());
        let words = self
            .id
            .as_ref()
            .and_then(|id| self.hub.update(cx, |hub, _| hub.first_words.remove(id)));
        let opened = self.prepare(words.as_deref(), cx).and_then(|mut launch| {
            if let Some(name) = named {
                launch.args.extend(["--name".to_owned(), name]);
            }
            let settings = self.hub.read(cx).settings.clone();
            Terminal::open(launch, &settings, cx)
                .map_err(|error| format!("The terminal could not start: {error}"))
        });
        match opened {
            Ok(terminal) => {
                self._terminal = Some(cx.subscribe_in(&terminal, window, Self::heard));
                self.terminal = Some(terminal);
                self.heading = None;
                self.problem = None;
                self.note_run(window, cx);
                self.offer(cx);
            }
            Err(problem) => self.problem = Some(problem),
        }
        cx.notify();
    }

    fn offer(&self, cx: &mut Context<Self>) {
        if let (Some(_), Some(id), Some(terminal)) = (self.agent, &self.id, &self.terminal) {
            let (id, terminal) = (id.clone(), terminal.downgrade());
            self.hub.update(cx, |hub, cx| {
                hub.terminals.insert(id, terminal);
                hub.publish(cx);
            });
        }
    }

    fn heard(
        &mut self,
        terminal: &Entity<Terminal>,
        event: &TerminalEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TerminalEvent::TitleChanged => {
                let heading = terminal
                    .read(cx)
                    .title()
                    .and_then(running)
                    .map(str::to_owned);
                if self.agent.is_some() || heading == self.heading {
                    return;
                }
                self.heading = heading;
                cx.emit(SessionEvent::Changed);
            }
            TerminalEvent::OpenFile(..) | TerminalEvent::Asked(_) => {
                if let Some(open) = Open::from_terminal(event) {
                    self.hub.update(cx, |hub, cx| hub.open(open, cx));
                }
            }
            TerminalEvent::Bell => {
                if !self.shown || !window.is_window_active() {
                    self.rang = true;
                    cx.emit(SessionEvent::Changed);
                }
            }
            TerminalEvent::Exited => {
                self.reported = if self.program.is_some() {
                    terminal.read(cx).problem_count(None)
                } else {
                    0
                };
                self.note_run(window, cx);
                self.hub.read(cx).indexer.refresh();
                let clean = self
                    .terminal
                    .as_ref()
                    .is_some_and(|terminal| terminal.read(cx).exit_code() == Some(0));
                if self.agent.is_none() && self.program.is_none() && clean {
                    cx.emit(SessionEvent::Finished);
                }
            }
            TerminalEvent::OpenUrl(url) => {
                let open = open_link(url, self.cwd.as_deref());
                self.hub.update(cx, |hub, cx| hub.open(open, cx));
            }
        }
        cx.notify();
    }

    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.agent.is_some()
            && self.id.is_none()
            && (self.prompt.is_some()
                || self
                    .terminal
                    .as_ref()
                    .is_some_and(|terminal| terminal.read(cx).typed))
        {
            self.adopt(cx);
        }
        let Some(id) = self.id.clone() else {
            return;
        };
        if self.agent.is_none() || self.cwd.is_none() {
            let hub = self.hub.read(cx);
            if let Some(record) = hub.session(&id) {
                self.agent = Some(record.agent);
                self.cwd = record.cwd.clone();
            } else if let Some(job) = hub.job(&id) {
                self.agent = Some(Agent::Claude);
                self.cwd = Some(job.cwd.clone());
            }
        }
        if self.shown {
            sync(
                &mut self.cards,
                &self.hub.clone(),
                |_, asking| asking == id,
                self.reading,
                window,
                cx,
            );
            if self.reading {
                self.read(cx);
            }
        }
        cx.notify();
    }

    fn adopt(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let mine = |id: &str, agent: Option<Agent>, cwd: Option<&Path>| {
            agent == self.agent
                && !self.known.contains(id)
                && !hub.claimed.contains(id)
                && cwd
                    .zip(self.cwd.as_deref())
                    .is_some_and(|(theirs, mine)| theirs == mine)
        };
        let found = hub
            .live
            .sessions
            .iter()
            .find(|session| mine(&session.id, session.agent, session.cwd.as_deref()))
            .map(|session| session.id.clone())
            .or_else(|| {
                hub.index
                    .sessions
                    .iter()
                    .find(|session| mine(&session.id, Some(session.agent), session.cwd.as_deref()))
                    .map(|session| session.id.clone())
            });
        if let Some(id) = found {
            self.hub.update(cx, |hub, _| hub.claimed.insert(id.clone()));
            self.id = Some(id);
            self.offer(cx);
            cx.emit(SessionEvent::Changed);
        }
    }

    fn transcript(&self, cx: &App) -> Option<(Agent, PathBuf, u64)> {
        let hub = self.hub.read(cx);
        let id = self.id.as_ref()?;
        let job = hub.job(id);
        hub.session(id)
            .map(|record| {
                let written = job.map_or(0, |job| job.written_ms);
                (
                    record.agent,
                    record.transcript.clone(),
                    record.updated_ms.max(written),
                )
            })
            .or_else(|| {
                let job = job?;
                Some((Agent::Claude, job.transcript.clone()?, job.written_ms))
            })
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let Some((agent, path, updated_ms)) = self.transcript(cx) else {
            return;
        };
        if self.part || self.read_ms == Some(updated_ms) {
            return;
        }
        self.read_ms = Some(updated_ms);
        let from = self
            .read_to
            .as_ref()
            .filter(|(known, _)| *known == path)
            .map_or(0, |(_, to)| *to);
        let reading =
            cx.background_spawn(async move { (transcript::read(agent, &path, from), path) });
        self._reading = Some(cx.spawn(async move |this, cx| {
            let (read, path) = reading.await;
            this.update(cx, |this, cx| {
                this.take(read, path);
                this.land(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    fn take(&mut self, read: std::io::Result<Transcript>, path: PathBuf) {
        match read {
            Ok(transcript) => {
                if transcript.from_the_start || self.part {
                    self.expanded.clear();
                    self.list.reset(transcript.entries.len());
                    self.entries = transcript.entries;
                    self.places = transcript.places;
                    self.truncated = transcript.truncated;
                } else {
                    let last = self.entries.len();
                    self.list.splice(last..last, transcript.entries.len());
                    self.entries.extend(transcript.entries);
                    self.places.extend(transcript.places);
                }
                self.part &= !transcript.ended;
                self.read_to = Some((path, transcript.read_to));
            }
            Err(error) => {
                self.problem = Some(format!("Its history could not be read: {error}"));
            }
        }
    }

    pub fn look_for(
        &mut self,
        query: String,
        place: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((_, path, _)) = self.transcript(cx) {
            let (database, query) = (self.hub.read(cx).paths.index(), query.clone());
            let finding =
                cx.background_spawn(async move { said::places(&database, &query, &path) });
            self._searching = Some(cx.spawn(async move |this, cx| {
                let places = finding.await.unwrap_or_default();
                this.update(cx, |this, cx| {
                    if let Some(at) = places.iter().position(|&known| known == place)
                        && let Some(search) = &mut this.search
                    {
                        (search.places, search.at) = (places, at);
                        cx.notify();
                    }
                })
                .ok();
            }));
        }
        self.search = Some(Search {
            query,
            places: vec![place],
            at: 0,
            landed: false,
        });
        self.reading = true;
        self.land(cx);
        self.follow(window, cx);
    }

    fn land(&mut self, cx: &mut Context<Self>) {
        if self.read_to.is_none() {
            return;
        }
        let Some(search) = self.search.as_mut().filter(|search| !search.landed) else {
            return;
        };
        search.landed = true;
        let place = search.places[search.at];
        if self.reveal(place) {
            return cx.notify();
        }
        let Some((agent, path, _)) = self.transcript(cx) else {
            return;
        };
        self.part = true;
        let reading =
            cx.background_spawn(async move { (transcript::around(agent, &path, place), path) });
        self._reading = Some(cx.spawn(async move |this, cx| {
            let (read, path) = reading.await;
            this.update(cx, |this, cx| {
                this.take(read, path);
                this.reveal(place);
                cx.notify();
            })
            .ok();
        }));
    }

    fn reveal(&self, place: u64) -> bool {
        let found = (0..self.entries.len()).find(|&index| self.is_at(index, place));
        if let Some(item_ix) = found {
            self.list.scroll_to(ListOffset {
                item_ix,
                offset_in_item: px(0.),
            });
        }
        found.is_some()
    }

    fn is_at(&self, index: usize, place: u64) -> bool {
        self.places.get(index) == Some(&place) && !matches!(self.entries[index], Entry::Tool { .. })
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some(search) = &mut self.search {
            search.at = (search.at as isize + by).rem_euclid(search.places.len() as isize) as usize;
            search.landed = false;
        }
        self.land(cx);
    }

    fn show_latest(&mut self, cx: &mut Context<Self>) {
        self.search = None;
        self.part = false;
        self.read_ms = None;
        self.read_to = None;
        self.list.set_follow_mode(FollowMode::Tail);
        self.read(cx);
        cx.notify();
    }

    fn search_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let search = self.search.as_ref()?;
        let step = |id, glyph, tip, by| {
            tool(id, glyph, tip)
                .disabled(search.places.len() < 2)
                .on_click(cx.listener(move |this, _, _, cx| this.step(by, cx)))
        };
        Some(
            h_flex()
                .h(px(32.))
                .flex_shrink_0()
                .px_3()
                .gap_2()
                .border_b_1()
                .border_color(ink.outline)
                .bg(ink.surface)
                .text_size(px(12.))
                .child(icon(IconName::Search, 12.).text_color(ink.muted))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(search.query.clone()),
                )
                .child(div().text_color(ink.muted).child(format!(
                    "{} of {}",
                    search.at + 1,
                    search.places.len()
                )))
                .child(step("earlier", IconName::ArrowUp, "Earlier message", -1))
                .child(step("later", IconName::ArrowDown, "Later message", 1))
                .child(
                    tool("end-search", IconName::Close, "Stop looking").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.search = None;
                            cx.notify();
                        },
                    )),
                ),
        )
    }

    fn turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reading = !self.reading;
        self.follow(window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    fn entry(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let sought = self
            .search
            .as_ref()
            .is_some_and(|search| self.is_at(index, search.places[search.at]));
        let wide = || {
            div()
                .w_full()
                .max_w(px(860.))
                .mx_auto()
                .px_5()
                .when(sought, |this| {
                    this.rounded(px(8.)).bg(ink.selection.opacity(0.6))
                })
        };
        let markdown = |text: String, cx: &mut Context<Self>| {
            let (hub, folder) = (self.hub.clone(), self.cwd.clone());
            TextView::markdown(("entry", index), text)
                .selectable(true)
                .on_link_click(move |link, _, _, cx| {
                    let open = open_link(link, folder.as_deref());
                    hub.update(cx, |hub, cx| hub.open(open, cx));
                })
                .text_color(crate::theme::ink(cx).text)
        };
        match self.entries.get(index) {
            Some(Entry::User(text)) => wide()
                .pt_5()
                .pb_2()
                .child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded(px(8.))
                        .bg(ink.raised)
                        .border_1()
                        .border_color(ink.outline)
                        .text_size(px(13.5))
                        .child(markdown(text.clone(), cx)),
                )
                .into_any_element(),
            Some(Entry::Reply(text)) => wide()
                .py_2()
                .text_size(px(13.5))
                .line_height(relative(1.55))
                .child(markdown(text.clone(), cx))
                .into_any_element(),
            Some(Entry::Tool { name, detail }) => {
                let open = self.expanded.contains(&index);
                wide()
                    .child(
                        h_flex()
                            .id(("tool", index))
                            .min_h(px(24.))
                            .gap_2()
                            .items_start()
                            .py_0p5()
                            .cursor_pointer()
                            .text_size(px(12.))
                            .text_color(ink.muted)
                            .hover(|style| style.text_color(ink.text))
                            .child(
                                icon(
                                    if open {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronRight
                                    },
                                    12.,
                                )
                                .mt(px(3.)),
                            )
                            .child(div().flex_shrink_0().child(name.clone()))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .font_family(MONO_FONT)
                                    .text_size(px(11.5))
                                    .when(!open, |this| this.truncate())
                                    .child(if open {
                                        detail.clone()
                                    } else {
                                        detail.lines().next().unwrap_or_default().to_owned()
                                    }),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.expanded.remove(&index) {
                                    this.expanded.insert(index);
                                }
                                this.list.splice(index..index + 1, 1);
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            }
            None => div().into_any_element(),
        }
    }

    fn header(&self, agent: Agent, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let record = self.id.as_ref().and_then(|id| hub.session(id));
        let live = self.id.as_ref().and_then(|id| hub.live_session(id));
        let job = self.job(cx).cloned();
        let elsewhere = live.is_some() && job.is_none() && self.terminal.is_none();
        let facts = [
            self.cwd.as_deref().map(|cwd| hub.short(cwd)),
            live.and_then(|live| live.branch.clone())
                .or_else(|| record.and_then(|record| record.branch.clone())),
            live.and_then(|live| live.model.clone())
                .or_else(|| record.and_then(|record| record.model.clone())),
            live.and_then(|live| live.account.clone()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let can_continue =
            self.terminal.is_none() && (job.is_some() || record.is_some_and(launch::can_resume));
        let fill = self.id.as_ref().and_then(|id| hub.fill(id));
        h_flex()
            .h(px(38.))
            .flex_shrink_0()
            .px_3()
            .gap_2()
            .border_b_1()
            .border_color(ink.outline)
            .text_size(px(12.))
            .child(agent_icon(Some(agent), 14.))
            .children(
                live.map(|live| (live.activity, live.activity.label()))
                    .or_else(|| {
                        job.as_ref()
                            .map(|job| (job.state.activity(), job.state.label()))
                    })
                    .map(|(activity, label)| {
                        h_flex()
                            .gap_1p5()
                            .flex_shrink_0()
                            .child(state_mark(activity, cx))
                            .child(label)
                    }),
            )
            .when(job.is_some(), |this| {
                this.child(background::chip("Background", cx))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(ink.muted)
                    .child(facts),
            )
            .children(fill.map(|fill| context::mark(fill, "context", cx)))
            .when(self.terminal.is_some() && self.id.is_some(), |this| {
                this.child(
                    tool(
                        "session-view",
                        if self.reading {
                            IconName::SquareTerminal
                        } else {
                            IconName::ScrollText
                        },
                        if self.reading {
                            "Show the terminal"
                        } else {
                            "Read it as a conversation"
                        },
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.turn(window, cx))),
                )
            })
            .children(self.id.clone().map(|id| {
                tool("review", IconName::GitCompare, "Review what it changed").on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.hub
                            .update(cx, |hub, cx| hub.open(review(hub, &id), cx));
                    }),
                )
            }))
            .children(self.id.clone().map(|id| {
                tool(
                    "details",
                    IconName::Info,
                    if self.details.is_some() {
                        "Hide the details"
                    } else {
                        "Plan, steps, tokens and time"
                    },
                )
                .selected(self.details.is_some())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.details = match this.details.take() {
                        Some(_) => None,
                        None => {
                            let (hub, id) = (this.hub.clone(), id.clone());
                            Some(cx.new(|cx| SessionDetails::new(hub, id, cx)))
                        }
                    };
                    cx.notify();
                }))
            }))
            .children(self.in_beacon(cx).map(|beacon| {
                let key = beacon.key.clone();
                Button::new("show-window")
                    .ghost()
                    .xsmall()
                    .label("Show its window")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let key = key.clone();
                        this.hub.update(cx, |hub, cx| hub.show_window(key, cx));
                    }))
            }))
            .children(job.clone().filter(|job| job.running).map(|job| {
                tool("stop-job", IconName::CircleStop, "Stop it").on_click(cx.listener(
                    move |this, _, _, cx| {
                        let job = job.clone();
                        this.hub.update(cx, |hub, cx| hub.stop_job(job, cx));
                    },
                ))
            }))
            .children(job.clone().map(|job| {
                tool(
                    "remove-job",
                    IconName::Trash,
                    "Remove from background sessions",
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    background::confirm_removal(&this.hub, job.clone(), window, cx);
                }))
            }))
            .when(can_continue, |this| {
                this.child(
                    Button::new("continue")
                        .xsmall()
                        .map(|button| if elsewhere { button } else { button.primary() })
                        .label(if job.is_some() {
                            "Attach"
                        } else {
                            "Continue here"
                        })
                        .on_click(cx.listener(|this, _, window, cx| this.resume(window, cx))),
                )
            })
    }

    fn in_beacon<'a>(&self, cx: &'a App) -> Option<&'a InBeacon> {
        self.hub
            .read(cx)
            .live_session(self.id.as_ref()?)?
            .beacon
            .as_ref()
            .filter(|_| self.terminal.is_none() && self.job(cx).is_none())
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.message.read(cx).value().trim().to_owned();
        let Some((beacon, path)) = self
            .in_beacon(cx)
            .and_then(|beacon| Some((beacon.clone(), beacon.path?)))
            .filter(|_| !text.is_empty() && !self.sending)
        else {
            return;
        };
        self.sending = true;
        let sending = self.hub.read(cx).message(&beacon, path, text, cx);
        cx.spawn_in(window, async move |this, cx| {
            let sent = sending.await;
            this.update_in(cx, |this, window, cx| {
                this.sending = false;
                if sent.is_ok() {
                    this.message
                        .update(cx, |message, cx| message.set_value("", window, cx));
                }
                this.hub.update(cx, |hub, cx| match sent {
                    Ok(Some(next)) => hub.say(next, cx),
                    Ok(None) => {}
                    Err(problem) => hub.fail(problem, cx),
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn talk(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let beacon = self.in_beacon(cx)?;
        let path = beacon.path?;
        let note = |text: String| {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(ink.muted)
                .child(text)
        };
        let queued = beacon
            .queued
            .iter()
            .map(|(id, preview)| {
                let id = *id;
                h_flex()
                    .gap_2()
                    .child(icon(IconName::Clock, 12.).text_color(ink.muted))
                    .child(note(preview.clone()))
                    .child(
                        tool(("unqueue", id), IconName::Close, "Do not send it").on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.hub.update(cx, |hub, cx| {
                                    hub.tell_beacon(Request::CancelPrompt { id }, cx);
                                });
                            }),
                        ),
                    )
            })
            .collect::<Vec<_>>();
        Some(
            v_flex()
                .flex_shrink_0()
                .px_3()
                .py_2()
                .gap_2()
                .border_t_1()
                .border_color(ink.outline)
                .bg(ink.surface)
                .text_size(px(12.))
                .children(queued)
                .children(beacon.undelivered.clone().map(|reason| {
                    h_flex()
                        .gap_2()
                        .child(icon(IconName::TriangleAlert, 12.).text_color(ink.danger))
                        .child(note(format!("Your last message did not arrive. {reason}")))
                }))
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .child(Input::new(&self.message).small().disabled(self.sending)),
                        )
                        .child(
                            Button::new("send")
                                .small()
                                .label(match path {
                                    PromptPath::AtTurnEnd => "Send after this turn",
                                    PromptPath::Wake => "Send",
                                    PromptPath::Prefill => "Open in VS Code",
                                    PromptPath::CopyAndJump => "Copy and show its window",
                                })
                                .loading(self.sending)
                                .disabled(self.message.read(cx).value().trim().is_empty())
                                .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
                        ),
                ),
        )
    }

    fn ending(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let terminal = self.terminal.as_ref()?;
        let code = terminal.read(cx).exit_code()?;
        let stopped = terminal.read(cx).was_stopped();
        let what = if self.program.is_some() {
            "This"
        } else {
            "This session"
        };
        Some(
            h_flex()
                .h(px(40.))
                .flex_shrink_0()
                .px_3()
                .gap_2()
                .border_t_1()
                .border_color(ink.outline)
                .bg(ink.surface)
                .text_size(px(12.5))
                .child(div().flex_1().text_color(ink.muted).child(if stopped {
                    "You stopped this".to_owned()
                } else if code == 0 {
                    format!("{what} has ended")
                } else {
                    format!("{what} ended with code {code}")
                }))
                .when(self.reported > 0, |this| {
                    let terminal = terminal.clone();
                    this.child(
                        Button::new("problems")
                            .small()
                            .icon(icon(IconName::TriangleAlert, 13.))
                            .label(counted_problems(self.reported))
                            .on_click(move |_, window, cx| {
                                terminal.update(cx, |terminal, cx| {
                                    terminal.show_problems(None, window, cx);
                                });
                            }),
                    )
                })
                .when(self.program.is_some() && code != 0 && !stopped, |this| {
                    this.child(
                        Button::new("why")
                            .primary()
                            .small()
                            .icon(icon(IconName::BotMessageSquare, 13.))
                            .label("Ask an agent")
                            .on_click(cx.listener(|this, _, _, cx| this.ask_why(cx))),
                    )
                })
                .child(
                    Button::new("again")
                        .small()
                        .label(if self.id.is_some() {
                            "Continue"
                        } else {
                            "Start again"
                        })
                        .on_click(cx.listener(|this, _, window, cx| this.again(window, cx))),
                )
                .child(
                    Button::new("close")
                        .ghost()
                        .small()
                        .label("Close tab")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(SessionEvent::Finished))),
                ),
        )
    }
}

fn running(title: &str) -> Option<&str> {
    let title = title
        .split_once(".exe - ")
        .map_or(title, |(_, command)| command);
    let lower = title.to_lowercase();
    let shell = lower.ends_with(".exe")
        || lower.starts_with("powershell")
        || lower.starts_with("windows powershell")
        || lower.starts_with("administrator");
    (!shell).then_some(title.trim())
}

impl Render for SessionTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let ending = self.ending(cx);
        let talk = self.talk(cx);
        let asks = self.id.as_ref().and_then(|id| {
            self.hub
                .read(cx)
                .live_session(id)?
                .beacon
                .as_ref()?
                .asks
                .clone()
        });
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event, window, cx| {
                if this.focus.is_focused(window) {
                    press(&this.cards, event, window, cx);
                }
            }))
            .when_some(self.agent, |this, agent| this.child(self.header(agent, cx)))
            .when_some(self.problem.clone(), |this, problem| {
                this.child(
                    h_flex()
                        .px_4()
                        .py_2()
                        .gap_2()
                        .bg(ink.raised)
                        .text_size(px(12.5))
                        .child(icon(IconName::TriangleAlert, 13.).text_color(ink.danger))
                        .child(div().flex_1().child(problem)),
                )
            })
            .child({
                let main = v_flex().flex_1().min_w_0().h_full().map(|this| {
                    if self.reading {
                        if self.entries.is_empty() {
                            return this.child(empty(
                                IconName::MessageSquareText,
                                "Nothing said yet",
                                "The conversation appears here once there is one.",
                                None,
                                cx,
                            ));
                        }
                        return this
                            .children(self.search_bar(cx))
                            .when(self.truncated || self.part, |this| {
                                this.child(
                                    h_flex()
                                        .py_1()
                                        .gap_2()
                                        .justify_center()
                                        .text_size(px(11.5))
                                        .text_color(ink.muted)
                                        .child(if self.part {
                                            "Showing part of a long session"
                                        } else {
                                            "Showing the latest part of a long session"
                                        })
                                        .when(self.part, |this| {
                                            this.child(
                                                div()
                                                    .id("latest")
                                                    .cursor_pointer()
                                                    .underline()
                                                    .hover(|style| style.text_color(ink.text))
                                                    .child("Go to the latest")
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.show_latest(cx);
                                                    })),
                                            )
                                        }),
                                )
                            })
                            .child(
                                div().flex_1().min_h_0().child(
                                    list(
                                        self.list.clone(),
                                        cx.processor(|this, index, _, cx| this.entry(index, cx)),
                                    )
                                    .size_full(),
                                ),
                            );
                    }
                    this.when_some(self.terminal.clone(), |this, terminal| {
                        this.child(div().flex_1().min_h_0().child(terminal))
                    })
                });
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(main)
                    .children(self.details.clone().map(|details| {
                        div()
                            .w(px(300.))
                            .h_full()
                            .flex_shrink_0()
                            .border_l_1()
                            .border_color(ink.outline)
                            .bg(ink.surface)
                            .child(details)
                    }))
            })
            .when(!self.cards.is_empty(), |this| {
                this.child(
                    v_flex()
                        .id("requests")
                        .flex_shrink_0()
                        .max_h(relative(0.6))
                        .overflow_y_scroll()
                        .border_t_1()
                        .border_color(ink.outline_strong)
                        .bg(ink.surface)
                        .children(self.cards.iter().cloned()),
                )
            })
            .children(asks.map(|asks| {
                h_flex()
                    .flex_shrink_0()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .border_t_1()
                    .border_color(ink.outline_strong)
                    .bg(ink.surface)
                    .text_size(px(12.5))
                    .child(state_mark(Activity::NeedsYou, cx))
                    .child(div().flex_1().min_w_0().child(asks))
            }))
            .children(talk)
            .children(ending)
            .font_normal()
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::settings::{Settings, State};
    use crate::theme;
    use crate::ui::{Paths, bind_keys};
    use gpui_kit::component::Root;
    use gpui_kit::{Empty, TestAppContext, VisualTestContext};
    use serde_json::json;
    use std::fs;
    use std::prelude::v1::test;
    use std::time::Duration;

    pub struct Told<'a> {
        folder: PathBuf,
        pub hub: Entity<Hub>,
        pub cx: &'a mut VisualTestContext,
    }

    impl<'a> Told<'a> {
        pub fn new(name: &str, cx: &'a mut TestAppContext) -> Self {
            cx.executor().allow_parking();
            let folder =
                std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
            let project = folder.join(".claude").join("projects").join("orchard");
            fs::create_dir_all(&project).unwrap();
            let line = |content: serde_json::Value| {
                format!(
                    "{}\n",
                    json!({ "type": "user", "cwd": folder, "message": { "content": content } })
                )
            };
            let printed = json!([{ "type": "tool_result", "content": "x".repeat(7 << 20) }]);
            let lines = [json!("Where is the orchard gate?"), printed]
                .into_iter()
                .chain((0..60).map(|at| json!(format!("Row {at} of apples"))))
                .chain([json!("Paint the gate")])
                .chain((0..60).map(|at| json!(format!("Row {at} of pears"))))
                .map(line);
            fs::write(project.join("gate.jsonl"), lines.collect::<String>()).unwrap();
            cx.update(|cx| {
                gpui_kit::init(cx);
                theme::init(Default::default(), cx);
                bind_keys(cx);
            });
            let paths = Paths {
                home: folder.clone(),
                beacon: folder.join("beacon"),
                data: folder.clone(),
                settings: folder.join("settings.json"),
                state: folder.join("state.json"),
            };
            let settings = Settings {
                strata_url: "none".to_owned(),
                ..Settings::default()
            };
            let hub = cx.update(|cx| {
                cx.new(|cx| Hub::new(paths, settings, State::default(), false, false, cx))
            });
            let (_, cx) = cx.add_window_view(|window, cx| Root::new(cx.new(|_| Empty), window, cx));
            let mut told = Self { folder, hub, cx };
            let hub = told.hub.clone();
            told.until(|cx| {
                hub.read_with(cx, |hub, _| {
                    hub.index.said.edition > 0 && hub.index.said.unread == 0
                })
            });
            told
        }

        #[track_caller]
        pub fn until(&mut self, done: impl Fn(&mut VisualTestContext) -> bool) {
            let started = Instant::now();
            loop {
                self.cx.executor().advance_clock(Duration::from_millis(200));
                self.cx.run_until_parked();
                if done(self.cx) {
                    return;
                }
                assert!(started.elapsed() < Duration::from_secs(20), "timed out");
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        pub fn show<V: Render>(&mut self, view: &Entity<V>) {
            self.cx.update(|window, cx| {
                window.replace_root(cx, |window, cx| Root::new(view.clone(), window, cx));
            });
            self.cx.run_until_parked();
        }

        pub fn end(self) {
            let Self { folder, hub, cx } = self;
            drop(hub);
            cx.update(|window, _| window.remove_window());
            cx.run_until_parked();
            let started = Instant::now();
            while fs::remove_dir_all(&folder).is_err() {
                assert!(started.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    #[gpui_kit::test]
    fn a_found_message_is_shown_even_when_it_is_far_back(cx: &mut TestAppContext) {
        let mut told = Told::new("found-message", cx);
        let hub = told.hub.clone();
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| {
                tab.show(true, window, cx);
                tab.look_for("gate".to_owned(), 0, window, cx);
            });
        });
        let at_the_top = |tab: &SessionTab| {
            let top = tab.list.logical_scroll_top().item_ix;
            match tab.entries.get(top) {
                Some(Entry::User(text)) => text.clone(),
                _ => String::new(),
            }
        };
        told.until(|cx| {
            tab.read_with(cx, |tab, _| {
                at_the_top(tab) == "Where is the orchard gate?"
                    && tab.search.as_ref().unwrap().places.len() == 2
            })
        });
        tab.read_with(told.cx, |tab, _| assert!(tab.part && !tab.truncated));

        tab.update(told.cx, |tab, cx| tab.step(1, cx));
        told.until(|cx| tab.read_with(cx, |tab, _| at_the_top(tab) == "Paint the gate"));
        tab.update(told.cx, |tab, cx| tab.show_latest(cx));
        told.until(|cx| {
            tab.read_with(cx, |tab, _| {
                !tab.part && tab.truncated && tab.search.is_none() && tab.entries.len() == 121
            })
        });
        drop((tab, hub));
        told.end();
    }

    #[test]
    fn a_shell_title_that_only_names_the_program_is_not_shown() {
        assert_eq!(running(r"C:\Program Files\PowerShell\7\pwsh.exe"), None);
        assert_eq!(running("Windows PowerShell"), None);
        assert_eq!(running("npm run dev"), Some("npm run dev"));
        assert_eq!(
            running(r"C:\WINDOWS\SYSTEM32\cmd.exe - ping -n 20"),
            Some("ping -n 20")
        );
    }
}
