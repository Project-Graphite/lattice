use super::asker::{About, LINES_SENT};
use super::autoscroll::{self, Autoscroll, Autoscrolls, autoscrolled};
use super::changes::review;
use super::composer::{Act, Adding, Composer};
use super::list::counted_problems;
use super::motion::Arrivals;
use super::naming::Naming;
use super::parts::{HubExt, Pressed, after, button, dispatches, follow_size};
use super::remarks::Remarks;
use super::requests::{RequestCard, press, stop_choosing, sync};
use super::saying::Message;
use super::scripts::{Ending, Run, lasted};
use super::session_details::SessionDetails;
use super::standing::{self, Look};
use super::workspace::SetUpAgents;
use super::{
    Hub, HubEvent, Open, agent_icon, ago, background, context, empty, icon, now_ms, parts,
    state_mark, tool,
};
use crate::agents::background::{self as jobs, Job};
use crate::agents::conversation::Conversation;
use crate::agents::options::Picks;
use crate::agents::transcript::{self, Transcript};
use crate::agents::{Agent, Origin, SessionRecord, antigravity, launch};
use crate::board::{Kept, Opens};
use crate::files;
use crate::live::{self, Activity, InBeacon, LiveSession};
use crate::scripts::Script;
use crate::settings::Settings;
use crate::standing::{Doing, Mark};
use crate::terminal::{
    self, Launch, NextCommand, PreviousCommand, TabNote, Terminal, TerminalEvent, tagged,
};
use crate::theme::ink;
use crate::worktime::dollars;
use crate::wsl;

use crate::ui::buttons::{Button, ButtonVariants};
use crate::ui::scroll::Scrolls;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Backspace, Enter, IndentInline, SelectToEnd, SelectToStart};
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::{Selectable, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::Cell;
use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

mod answers;
mod around;
mod aside;
mod at_rest;
mod back;
pub(super) mod board;
mod call;
mod cards;
mod code;
mod desk;
mod diagram;
mod elsewhere;
mod entries;
mod figures;
mod finding;
mod following;
mod gallery;
mod glance;
mod heading;
mod kept;
pub(super) mod link;
mod names;
mod offering;
mod place;
mod sleep;
mod start;
mod started;
mod talk;
mod work;

pub use at_rest::Holds;
pub use call::call_item;
pub use entries::{forget_printed, image_of};
pub use glance::{standing, with_own};
pub use link::Notice;

use answers::Answers;
use aside::Aside;
use back::Back;
use board::BoardView;
use diagram::Diagrams;
use elsewhere::Away;
use entries::{Row, Unfolded};
use finding::Search;
use gallery::Gallery;
use link::Direct;
use place::Place;
use work::Work;

pub const PROMPT: &str = "Prompt";
const CONVERSATION: &str = "Conversation";
const KEEP_UP: Duration = Duration::from_secs(1);
const READ_OUT_FOR: Duration = Duration::from_secs(10);
const MINUTE: u64 = 60_000;

pub fn bind_keys(cx: &mut App) {
    let inside = Some("Prompt > Input");
    let running = Some("Terminal && Running");
    cx.bind_keys([
        KeyBinding::new("tab", NoAction, running),
        KeyBinding::new("shift-tab", NoAction, running),
        KeyBinding::new("ctrl-shift-up", SelectToStart, inside),
        KeyBinding::new("ctrl-shift-down", SelectToEnd, inside),
        KeyBinding::new("tab", IndentInline, Some(CONVERSATION)),
    ]);
}

fn look(settings: &Settings) -> (f32, f32) {
    (
        settings.conversation_text_size,
        settings.conversation_line_spacing,
    )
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
    naming: Option<Naming>,
    program: Option<(String, Launch)>,
    pub opened_by: Option<EntityId>,
    script: Option<Script>,
    returns: Option<terminal::Back>,
    has_number: bool,
    noted: TabNote,
    counted_by: Option<String>,
    is_proven: bool,
    is_proving: bool,
    _proving: Option<Task<()>>,
    _proving_ahead: Option<Task<()>>,
    _held_back: Option<Task<()>>,
    away: Away,
    _noting: Subscription,
    _released: Option<Subscription>,
    known: HashSet<String>,
    started: bool,
    pub terminal: Option<Entity<Terminal>>,
    reading: bool,
    awaits: Option<u64>,
    is_turned: bool,
    seemed: Option<Activity>,
    conversation: Conversation,
    part: Option<Conversation>,
    work: Work,
    direct: Direct,
    back: Back,
    aside: Option<Aside>,
    reached: Option<usize>,
    tools: FocusHandle,
    is_working: bool,
    rested: Option<Instant>,
    gallery: Option<(Entity<Gallery>, Subscription)>,
    glanced: Option<glance::Glance>,
    rows: Vec<Row>,
    keys: Vec<String>,
    search: Option<Search>,
    read_ms: Option<u64>,
    read_to: Option<(PathBuf, u64)>,
    heading: Option<String>,
    list: ListState,
    autoscroll: Option<Autoscroll>,
    look: (f32, f32),
    opened: HashSet<String>,
    unfolded: Unfolded,
    answers: Answers,
    diagrams: Diagrams,
    seen: Option<usize>,
    arrived: Arrivals,
    unfolding: Arrivals,
    cards: Vec<Entity<RequestCard>>,
    focus: FocusHandle,
    window: AnyWindowHandle,
    pub shown: bool,
    is_out_of_sight: bool,
    seen_ms: u64,
    pub rang: bool,
    problem: Option<String>,
    unread: Option<String>,
    place: Place,
    reported: usize,
    composer: Entity<Composer>,
    sending: bool,
    remarks: Remarks,
    details: Option<Entity<SessionDetails>>,
    board: Option<Entity<BoardView>>,
    earlier: Vec<Kept>,
    past: Option<Entity<BoardView>>,
    follows_on_table: Option<Task<()>>,
    pulls_edge: bool,
    is_squat: Rc<Cell<bool>>,
    _reading: Option<Task<()>>,
    _keeping_up: Option<Task<()>>,
    _ticking: Option<Task<()>>,
    _resting: Option<Task<()>>,
    _waking: Option<Task<()>>,
    _coming_up: Option<(Instant, Task<()>)>,

    _composer: Subscription,
    _observation: Subscription,
    _visibility: Subscription,
    _told: Subscription,
    _closing: Subscription,
    _terminal: Option<Subscription>,
}

pub enum SessionEvent {
    Changed,
    LooksAround,
    Insert(SharedString),
    Menu(Point<Pixels>, Entity<PopupMenu>),
    Finished,
}

impl EventEmitter<SessionEvent> for SessionTab {}

impl Autoscrolls for SessionTab {
    fn autoscroll(&mut self) -> &mut Option<Autoscroll> {
        &mut self.autoscroll
    }
}

impl SessionTab {
    fn new(
        hub: Entity<Hub>,
        agent: Option<Agent>,
        cwd: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let list =
            ListState::new(0, ListAlignment::Top, px(600.)).with_uniform_item_height(px(80.));
        list.set_follow_mode(FollowMode::Tail);
        let (composer, writing) = Self::message_box(&hub, window, cx);
        let look = look(&hub.read(cx).settings);
        let [observer, listener] = [cx.weak_entity(), cx.weak_entity()];
        Self {
            _composer: writing,
            composer,
            sending: false,
            remarks: Remarks::default(),
            details: None,
            board: None,
            earlier: Vec::new(),
            past: None,
            follows_on_table: None,
            pulls_edge: false,
            is_squat: Rc::default(),
            _observation: App::observe(cx, &hub, move |_, cx| {
                Self::in_its_window(&observer, cx, Self::follow);
            }),
            _visibility: cx.observe_window_visibility(window, Self::come_into_sight),
            _told: App::subscribe(cx, &hub, move |_, event, cx| {
                Self::in_its_window(&listener, cx, |this, window, cx| {
                    this.told(event, window, cx);
                });
            }),
            _closing: cx.on_release(Self::let_go),
            hub,
            agent,
            id: None,
            cwd,
            account: None,
            prompt: None,
            picks: Picks::default(),
            name: None,
            naming: None,
            program: None,
            opened_by: None,
            script: None,
            returns: None,
            has_number: false,
            noted: TabNote::default(),
            counted_by: None,
            is_proven: false,
            is_proving: false,
            _proving: None,
            _proving_ahead: None,
            _held_back: None,
            away: Away::default(),
            _noting: cx.observe_self(Self::note_tab),
            _released: None,
            known: HashSet::new(),
            started: false,
            terminal: None,
            reading: false,
            awaits: None,
            is_turned: false,
            seemed: None,
            conversation: Conversation::default(),
            part: None,
            work: Work::default(),
            direct: Direct::default(),
            back: Back::default(),
            aside: None,
            reached: None,
            tools: cx.focus_handle(),
            is_working: false,
            rested: None,
            gallery: None,
            glanced: None,
            rows: Vec::new(),
            keys: Vec::new(),
            search: None,
            read_ms: None,
            read_to: None,
            heading: None,
            list,
            autoscroll: None,
            look,
            opened: HashSet::new(),
            unfolded: Unfolded::default(),
            answers: Answers::default(),
            diagrams: Diagrams::default(),
            seen: None,
            arrived: Arrivals::default(),
            unfolding: Arrivals::default(),
            cards: Vec::new(),
            focus: cx.focus_handle(),
            window: window.window_handle(),
            shown: false,
            is_out_of_sight: !window.is_visible(),
            seen_ms: 0,
            rang: false,
            problem: None,
            unread: None,
            place: Place::default(),
            reported: 0,
            _reading: None,
            _keeping_up: None,
            _ticking: None,
            _resting: None,
            _waking: None,
            _coming_up: None,

            _terminal: None,
        }
    }

    fn in_its_window(
        this: &WeakEntity<Self>,
        cx: &mut App,
        hears: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>),
    ) {
        if let Ok(window) = this.read_with(cx, |this, _| this.window) {
            let _ = window.update(cx, |_, window, cx| {
                this.update(cx, |this, cx| hears(this, window, cx))
            });
        }
    }

    pub fn settle_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.window = window.window_handle();
        self.finish_comment(cx);
        let notes = self
            .composer
            .update(cx, |composer, _| composer.take_remarks());
        let written = self.composer.read(cx).message(cx);
        (self.composer, self._composer) = Self::message_box(&self.hub.clone(), window, cx);
        self.composer.update(cx, |composer, cx| {
            composer.give_back(vec![written], window, cx);
            for note in notes {
                composer.add(Adding::Remark(note), window, cx);
            }
        });
        self.show_offers(cx);
        self._visibility = cx.observe_window_visibility(window, Self::come_into_sight);
        self.is_out_of_sight = !window.is_visible();
        if let Some(terminal) = &self.terminal {
            terminal.update(cx, |terminal, _| terminal.settle_in());
        }
        self.cards.clear();
        self.unfolded.clear();
        self.details = None;
        if self.gallery.take().is_some() {
            cx.notify();
        }
        self.listen(window, cx);
        self.go_on_moving(cx);
    }

    fn come_into_sight(
        &mut self,
        visibility: WindowVisibility,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_out_of_sight = !visibility.is_visible();
        self.look_at_place(cx);
        if self.shown && !self.is_out_of_sight {
            self.look_again(cx);
        } else {
            self.keep_up(cx);
        }
    }

    fn told(&mut self, event: &HubEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            HubEvent::Typed(id, message) if self.id.as_ref() == Some(id) => {
                self.show_said(message);
                self.comments_went(message, cx);
                cx.notify();
            }
            HubEvent::Deliver(id, message) if self.id.as_ref() == Some(id) => {
                self.receive(message.clone(), window, cx);
            }
            HubEvent::Interrupt(id) if self.id.as_ref() == Some(id) => self.stop_turn(window, cx),
            HubEvent::Named(id, name) if self.id.as_ref() == Some(id) => self.take_name(name),
            HubEvent::Reviewed(id) if self.id.as_ref() == Some(id) => self.recount(cx),
            HubEvent::Wake(id) if self.id.as_ref() == Some(id) => self.wake(cx),
            _ => {}
        }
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
        let mut this = Self::new(hub, Some(agent), Some(cwd), window, cx);
        this.account = account;
        this.start_new(cx);
        this.name = this
            .hub
            .update(cx, |hub, _| hub.naming.take())
            .filter(|_| agent == Agent::Claude);
        this
    }

    fn start_new(&mut self, cx: &App) {
        let hub = self.hub.read(cx);
        let saved = hub.index.sessions.iter().map(|session| &session.id);
        let live = hub.live.sessions.iter().map(|session| &session.id);
        self.known = saved.chain(live).cloned().collect();
        self.started = true;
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

    pub fn runs(&self, script: &Script, cx: &App) -> bool {
        self.script.as_ref().is_some_and(|own| {
            own == script || self.is_coming_back(cx) && *own == script.without_values()
        })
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
        self.hub.open(Open::About(about), cx);
    }

    fn note_run(&self, window: &Window, cx: &mut Context<Self>) {
        let Some(script) = &self.script else {
            return;
        };
        let (key, tab) = (script.key(), cx.weak_entity());
        let terminal = self.terminal.as_ref().map(|terminal| terminal.read(cx));
        let took = terminal.map(Terminal::ran).unwrap_or_default();
        let ended = terminal.and_then(|terminal| {
            Some(match terminal.exit_code()? {
                _ if terminal.was_stopped() => Ending::Stopped,
                0 => Ending::Passed,
                code => Ending::Failed(code),
            })
        });
        let unseen = !self.shown || !window.is_window_active();
        let name = script.name.clone();
        self.hub.update(cx, |hub, cx| {
            let now = Instant::now();
            let since = now.checked_sub(took).unwrap_or(now);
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
        let is_unsure = hub.update(cx, |hub, _| {
            hub.claimed.insert(id.clone());
            hub.awaits_keeper
        });
        let mut this = Self::new(hub, agent, cwd, window, cx);
        this.id = Some(id);
        this.fetch_board(cx);
        this.reading = true;
        this.bring_draft(window, cx);
        if is_unsure {
            this.hold_back(cx);
        }
        this
    }

    pub fn window(&self) -> AnyWindowHandle {
        self.window
    }

    pub fn title(&self, cx: &App) -> String {
        let known = self
            .record(cx)
            .map(|session| &session.title)
            .or_else(|| self.live(cx).map(|session| &session.title))
            .or_else(|| self.job(cx).map(|job| &job.name))
            .cloned();
        let folder = || self.cwd.as_deref().map(files::name);
        if let Some((title, _)) = &self.program {
            return title.clone();
        }
        known
            .or_else(|| self.name.clone())
            .unwrap_or_else(|| match self.agent {
                Some(agent) => agent.unnamed(),
                None => self
                    .heading
                    .clone()
                    .or_else(folder)
                    .unwrap_or_else(|| "Terminal".to_owned()),
            })
    }

    pub fn activity(&self, cx: &App) -> Option<Activity> {
        self.state(|session| session.activity, cx)
    }

    fn turn_state(&self, cx: &App) -> Option<Activity> {
        self.state(LiveSession::turn, cx)
    }

    pub fn stands(&self, cx: &App) -> Option<Activity> {
        self.state(LiveSession::shown, cx)
    }

    pub fn mark(&self, cx: &App) -> Option<Look> {
        if let Some(live) = self.live(cx) {
            return Some(standing::look(live));
        }
        let Some(job) = self.job(cx) else {
            return self.rang.then_some((Mark::NeedsYou, false));
        };
        let is_new = self.hub.read(cx).job_activity(job) == Activity::Finished;
        Some((job.state.doing().mark(), is_new))
    }

    fn state(&self, of: fn(&LiveSession) -> Activity, cx: &App) -> Option<Activity> {
        self.live(cx)
            .map(of)
            .or_else(|| Some(self.hub.read(cx).job_activity(self.job(cx)?)))
            .or_else(|| self.rang.then_some(Activity::NeedsYou))
    }

    pub fn is_running(&self, cx: &App) -> bool {
        self.has_taken_over()
            || self
                .terminal
                .as_ref()
                .is_some_and(|terminal| terminal.read(cx).exit_code().is_none())
    }

    pub fn closing_stops(&self, cx: &App) -> Option<&'static str> {
        if self.is_on_call() {
            Some("You are on a call.")
        } else if self.is_busy(cx) {
            Some(match self.agent {
                Some(_) => "The agent is still working.",
                None => "Something still running in terminal.",
            })
        } else {
            let is_waiting = self.activity(cx) == Some(Activity::Waiting);
            let runs_on = self.is_running(cx)
                && self.job(cx).is_none()
                && (is_waiting || self.still_runs(cx));
            runs_on.then_some("A task the agent started is still running.")
        }
    }

    fn is_busy(&self, cx: &App) -> bool {
        if self.has_taken_over() {
            return self.is_working;
        }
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

    fn record<'a>(&self, cx: &'a App) -> Option<&'a SessionRecord> {
        self.hub.read(cx).session(self.id.as_ref()?)
    }

    fn live<'a>(&self, cx: &'a App) -> Option<&'a LiveSession> {
        self.hub.read(cx).live_session(self.id.as_ref()?)
    }

    pub fn loses_notes(&self, cx: &App) -> bool {
        self.id.is_none() && self.composer.read(cx).loses_notes(cx)
    }

    pub fn stays(&self, cx: &App) -> Option<String> {
        if self.composer.read(cx).has_notes() {
            return Some(match self.id {
                Some(_) => "Your notes are kept in the session's message box".to_owned(),
                None => "Your notes are kept with their lines".to_owned(),
            });
        }
        let job = self
            .job(cx)
            .filter(|job| job.running && self.is_running(cx))?;
        let name = self.hub.read(cx).job_name(job);
        Some(format!("{name} keeps running in the background"))
    }

    pub fn used(&self, cx: &App) -> bool {
        self.is_open_here() || !self.composer.read(cx).is_empty(cx)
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
        if std::mem::replace(&mut self.shown, shown) != shown {
            self.seen_ms = now_ms();
        }
        self.show_keys(cx);
        self.be_in_front(cx);
        self.tick(cx);
        self.look_at_place(cx);
        if !shown {
            return;
        }
        self.rang = false;
        self.answers.is_stale = true;
        if self.unread.is_some() {
            self.read_ms = None;
        }
        if !self.is_open_here() && self.problem.is_none() && !self.reading {
            self.launch(window, cx);
        }
        self.follow(window, cx);
    }

    pub fn waits_for_a_command(&self, cx: &App) -> bool {
        let terminal = self.terminal.as_ref();
        self.untouched_shell(cx)
            || self.agent.is_none() && terminal.is_some_and(|known| known.read(cx).can_run())
    }

    pub fn begin(&mut self, command: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_open_here() {
            return;
        }
        self.launch(window, cx);
        if let (Some(terminal), Some(command)) = (&self.terminal, command) {
            terminal.read(cx).write(format!("{command}\r").into_bytes());
        }
    }

    fn type_into_box(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Keystroke {
            modifiers,
            key,
            key_char,
        } = &event.keystroke;
        if !self.has_box(cx) || self.gallery.is_some() || window.has_focused_input(cx) {
            return;
        }
        let on_a_button = window.focused(cx).is_some_and(|focus| focus.tab_stop);
        let is_plain = !modifiers.control && !modifiers.alt && !modifiers.platform;
        let typed = key_char
            .as_ref()
            .filter(|typed| is_plain && !typed.trim().is_empty());
        let action: Option<Box<dyn Action>> = match key.as_str() {
            _ if on_a_button || modifiers.alt || modifiers.platform => None,
            "backspace" if is_plain => Some(Box::new(Backspace)),
            "enter" => Some(Box::new(Enter {
                secondary: modifiers.control,
                shift: modifiers.shift,
            })),
            _ => None,
        };
        if typed.is_none() && action.is_none() {
            return;
        }
        cx.stop_propagation();
        self.composer.update(cx, |composer, cx| {
            composer.focus(window, cx);
            match action {
                Some(action) => window.dispatch_action(action, cx),
                None => composer.type_in(typed.map_or("", String::as_str), window, cx),
            }
        });
    }

    fn follow_link(&self, link: &str, cx: &mut Context<Self>) {
        let folder = self.cwd.as_deref();
        self.hub
            .update(cx, |hub, cx| hub.follow_link(link, folder, cx));
    }

    pub(super) fn open_place(&self, opens: Opens, cx: &mut Context<Self>) {
        let (folder, id) = (self.cwd.as_deref(), self.id.as_deref());
        self.hub.update(cx, |hub, cx| {
            hub.open_place(opens, folder, id.unwrap_or_default(), cx);
        });
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        if let Some((gallery, _)) = &self.gallery {
            return window.focus(&gallery.read(cx).focus.clone(), cx);
        }
        if self.has_box(cx) {
            self.composer
                .update(cx, |composer, cx| composer.focus(window, cx));
            return;
        }
        match self.terminal.as_ref().filter(|_| !self.reading) {
            Some(terminal) => window.focus(&terminal.focus_handle(cx), cx),
            None => window.focus(&self.focus, cx),
        }
    }

    pub fn resume(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_asleep(cx) {
            self.wake(cx);
            return self.focus(window, cx);
        }
        let told = self
            .id
            .as_ref()
            .is_some_and(|id| self.hub.read(cx).first_words.contains_key(id));
        if self.has_taken_over() {
            return self.focus(window, cx);
        }
        if self.terminal.is_some() && !told {
            return self.is_resumed(true, window, cx);
        }
        self.once_asked(window, cx, |this, is_free, window, cx| {
            if is_free {
                this.launch(window, cx);
            }
            this.is_resumed(false, window, cx);
        });
    }

    fn is_resumed(&mut self, runs: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.terminal.is_some() {
            self.reading &=
                self.hub.read(cx).settings.conversation_first && (runs || self.job(cx).is_none());
            cx.emit(SessionEvent::Changed);
        }
        self.focus(window, cx);
        cx.notify();
    }

    fn prepare(&self, words: Option<&str>, cx: &App) -> Result<Launch, String> {
        let hub = self.hub.read(cx);
        let home = &hub.paths.home;
        let settings = self.agent.map_or_else(
            || hub.settings.clone(),
            |agent| self.direct.settings(agent, &hub.settings),
        );
        match (self.agent, &self.id) {
            (None, _) if let Some((_, launch)) = &self.program => Ok(launch.clone()),
            (None, _) => Ok(tagged(
                launch::shell(self.cwd.clone(), &hub.settings),
                &hub.paths.data,
            )),
            (_, Some(id)) if let Some(job) = hub.job(id) => jobs::attach(home, job),
            (_, Some(id)) => {
                let session = hub.session(id).ok_or("Session history not read yet")?;
                let mut launch = match words {
                    Some(words) => launch::resume_with(session, words, &settings, home),
                    None => launch::resume(session, &settings, home),
                }?;
                if self.is_asleep(cx) || hub.is_coming_back(id) {
                    launch.env.extend(self.as_before());
                }
                Ok(launch)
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
        if self.waits_for_its_end(cx) {
            return;
        }
        if self.needs_proof(cx) {
            return self.once_proven(window, cx, Self::launch);
        }
        let returns = self.returns.is_some();
        if !returns {
            self.noted = TabNote {
                since_ms: now_ms(),
                number: self.noted.number,
                opener: self.noted.opener.take(),
                begun: self.noted.begun.take(),
                ..TabNote::default()
            };
        }
        let named = self.name.clone().filter(|_| self.id.is_none());
        let words = self
            .id
            .as_ref()
            .and_then(|id| self.hub.update(cx, |hub, _| hub.first_words.remove(id)));
        self.goes_on(words.is_some() || self.wakes_to_words(cx), cx);
        self.disconnect(cx);
        let (mut bridge, mut told) = (None, None);
        let opened = self.come_back(cx).map_or_else(
            || self.prepare(words.as_deref(), cx).map(Err),
            |terminal| Ok(Ok(terminal)),
        );
        let opened = opened.and_then(|opened| {
            let mut launch = match opened {
                Ok(terminal) => return Ok(terminal),
                Err(launch) => launch,
            };
            if let Some(name) = named {
                launch::give_name(&mut launch, name);
            }
            if let Some((agent, id)) = self.agent.zip(self.id.as_ref()) {
                self.hub.update(cx, |hub, cx| {
                    hub.give_name(id, &mut launch);
                    hub.leave_deleted_folder(&mut launch, agent, cx);
                });
            }
            bridge = self.offer_a_bridge(&mut launch, cx);
            told = self.listen_to_terminal(&mut launch, cx);
            self.let_playwright_in(&mut launch, cx);
            if self.agent == Some(Agent::Codex) && self.job(cx).is_none() {
                self.offer_tools(&mut launch, cx);
            }
            self.open_terminal(launch, cx)
                .map_err(|error| not_started(&error))
        });
        match opened {
            Ok(terminal) => {
                if self.agent.is_some() && self.cwd.as_deref().and_then(wsl::split).is_some() {
                    wsl::expect_a_session();
                }
                if let Some(file) = told {
                    self.noted.tells = Some(file.clone());
                    terminal.update(cx, |terminal, _| terminal.tells_in(file));
                }
                let this = cx.weak_entity();
                self._terminal = Some(App::subscribe(cx, &terminal, move |terminal, event, cx| {
                    Self::in_its_window(&this, cx, |this, window, cx| {
                        this.heard(&terminal, event, window, cx);
                    });
                }));
                self.learn_from_launch(&terminal, cx);
                self.terminal = Some(terminal);
                self.heading = None;
                self.problem = None;
                self.awaits = None;
                if let Some(connection) = bridge {
                    self.connect(connection, false, window, cx);
                }
                if self.agent.is_some() && self.job(cx).is_none() && !returns {
                    self.reading |= self.hub.read(cx).settings.conversation_first;
                    self.come_up(cx);
                }
                self.note_run(window, cx);
                self.offer(cx);
                self.keep_up(cx);
                self.seen_ms = now_ms();
                self.work.is_stale = true;
                self.work.since_ms = self.job(cx).map_or(self.seen_ms, |_| 0);
                self.direct.left = self.direct.left.filter(|_| self._waking.is_some());
                self.rest(cx);
                if returns {
                    self.reach_again(window, cx);
                }
                if self.is_kept(cx) {
                    cx.emit(SessionEvent::Changed);
                }
            }
            Err(problem) => {
                self.problem = Some(problem);
                let written = self.composer.read(cx).text(cx);
                let words = words.map(|words| words.trim_start().to_owned());
                if let Some(words) = words.filter(|words| written.trim() != words) {
                    self.put_in_box(vec![Message::new(words, Vec::new())], window, cx);
                }
            }
        }
        self.look_at_place(cx);
        cx.notify();
    }

    fn offer(&self, cx: &mut Context<Self>) {
        if let (Some(_), Some(id), Some(terminal)) = (self.agent, &self.id, &self.terminal) {
            let (id, terminal, tab) = (id.clone(), terminal.downgrade(), cx.weak_entity());
            self.hub.update(cx, |hub, cx| {
                hub.tabs.insert(id.clone(), tab);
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
                    self.hub.open(open, cx);
                }
            }
            TerminalEvent::Bell => {
                if !self.shown || !window.is_window_active() {
                    self.rang = true;
                    cx.emit(SessionEvent::Changed);
                }
            }
            TerminalEvent::Exited => {
                if self.id.is_none() {
                    self.give_back_begun(cx);
                }
                self.reported = if self.program.is_some() {
                    terminal.read(cx).problem_count(None)
                } else {
                    0
                };
                self.note_run(window, cx);
                self.work.is_stale = true;
                self.disconnect(cx);
                self.give_back(window, cx);
                self.show_why_it_ended(window, cx);
                self.say_whether_it_resumed(cx);
                if let Some(id) = self.id.clone().filter(|_| terminal.read(cx).is_lost()) {
                    self.hub.update(cx, |hub, cx| hub.was_lost(id, cx));
                }
                self.hub.read(cx).indexer.refresh();
                let clean = self.terminal.as_ref().is_some_and(|terminal| {
                    let terminal = terminal.read(cx);
                    terminal.exit_code() == Some(0) && !terminal.ended_away()
                });
                if self.agent.is_none() && self.program.is_none() && clean {
                    cx.emit(SessionEvent::Finished);
                }
            }
            #[cfg(windows)]
            TerminalEvent::Standing => {
                self.know_script(terminal, cx);
                if terminal.read(cx).exit_code().is_none() {
                    self.note_run(window, cx);
                }
            }
            #[cfg(windows)]
            TerminalEvent::Missing => self.is_missing(window, cx),
            TerminalEvent::Failed(problem) => {
                self.terminal = None;
                self.problem = Some(not_started(problem));
                self.give_back_begun(cx);
            }
            TerminalEvent::Held => self.wake(cx),
            TerminalEvent::Written => self.person_wrote(cx),
            TerminalEvent::OpenUrl(url) => self.follow_link(url, cx),
            TerminalEvent::Offered(at, named) => {
                let folder = self.cwd.as_deref();
                self.hub.update(cx, |hub, cx| {
                    hub.offer_from_terminal(named, folder, *at, window, cx);
                });
            }
        }
        cx.notify();
    }

    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let look = look(&self.hub.read(cx).settings);
        if self.look != look {
            self.look = look;
            self.list.remeasure();
        }
        self.follow_its_job(cx);
        self.adopt_meant(cx);
        self.own_up(cx);
        if self.agent.is_some()
            && self.id.is_none()
            && !self.has_meant()
            && self.terminal.as_ref().is_some_and(|terminal| {
                let terminal = terminal.read(cx);
                terminal.pid().is_some()
                    && terminal.exit_code().is_none()
                    && (terminal.sent || self.prompt.is_some())
            })
        {
            self.adopt(cx);
        }
        self.look_at_terminal(cx);
        self.look_elsewhere(cx);
        self.be_in_front(cx);
        let Some(id) = self.id.clone() else {
            return cx.notify();
        };
        if self.turn_state(cx) == Some(Activity::Failed) {
            self.unqueue(window, cx);
        }
        if self.agent.is_none() || self.cwd.is_none() {
            if let Some(record) = self.record(cx) {
                self.agent = Some(record.agent);
                self.cwd = record.cwd.clone();
            } else if let Some(job) = self.job(cx) {
                self.agent = Some(Agent::Claude);
                self.cwd = Some(job.cwd.clone());
            }
        }
        self.learn_from_terminal(cx);
        if self.awaits.is_some_and(|since| self.has_begun(since, cx)) {
            self.awaits = None;
            self.show_by_itself(true, window, cx);
        }

        if self.shown {
            let keys = self.keys();
            sync(
                &mut self.cards,
                &self.hub.clone(),
                |_, asking| asking == id,
                keys,
                window,
                cx,
            );
            self.show_keys(cx);
            if self.is_watched(cx) {
                self.read(cx);
                self.count_answers(cx);
            }
            self.keep_up(cx);
            self.tick(cx);
        }
        self.find_answers(cx);
        self.look_at_place(cx);
        cx.notify();
    }

    fn keep_working(&mut self, cx: &mut Context<Self>) {
        let is_working = self.works(cx);
        if self.is_working != is_working {
            self.is_working = is_working;
            if is_working {
                self.place.turn_began();
                self.drop_old_comments(cx);
            }
            self.rested = (!is_working).then(Instant::now);
            self.arrange();
            self.measure_from(self.conversation.turn());
        }
    }

    fn read_out(&self, cx: &App) -> String {
        if !self.reading || !self.shown {
            return String::new();
        }
        if !self.asking().is_empty() || self.asks_in_terminal(cx) {
            return String::new();
        }
        let has_rested = |since: Instant| since.elapsed() < READ_OUT_FOR;
        let answer = self.conversation.answer();
        let answer = answer.filter(|_| self.helper_said().is_none());
        let answer = answer.filter(|_| self.rested.is_some_and(has_rested));
        answer.unwrap_or_default().to_owned()
    }

    fn has_begun(&self, since: u64, cx: &App) -> bool {
        if self.is_linked() {
            return self.direct.began.is_some();
        }
        self.transcript(cx)
            .is_some_and(|(.., updated_ms)| match self.turn_state(cx) {
                Some(activity) => activity == Activity::Working,
                None => updated_ms > since,
            })
    }

    fn is_unnamed(&self) -> bool {
        self.id.is_none() && self.agent.is_some() && self.program.is_none() && !self.has_meant()
    }

    fn look_for_its_name(&mut self, cx: &App) {
        if let Some((agent, terminal)) = self.agent.zip(self.terminal.as_ref()) {
            let terminal = terminal.read(cx);
            let seems = terminal.seems(agent).filter(|_| terminal.typed);
            if seems == Some(Activity::Working) || seems != self.seemed {
                self.hub.read(cx).indexer.refresh_only(agent);
            }
            self.seemed = seems;
        }
    }

    fn keep_up(&mut self, cx: &mut Context<Self>) {
        let here = self.is_running(cx) || self.activity(cx).is_some();
        let is_quiet = (!self.is_watched(cx) || self.is_out_of_sight)
            && self.awaits.is_none()
            && !self.is_unnamed();
        if !self.shown || !here || is_quiet {
            self._keeping_up = None;
        } else if self._keeping_up.is_none() {
            self._keeping_up = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(KEEP_UP).await;
                    if this.update(cx, Self::look_again).is_err() {
                        break;
                    }
                }
            }));
        }
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let began = self.began(cx).filter(|_| self.shown && !self.reading);
        self._ticking = began.map(|began| {
            let left = MINUTE - now_ms().saturating_sub(began) % MINUTE;
            let minute = cx.background_executor().timer(Duration::from_millis(left));
            after(minute, cx, |this, (), cx| {
                this.tick(cx);
                cx.notify();
            })
        });
    }

    fn look_at_saved(&self, cx: &App) {
        let saved = self.transcript(cx).map(|(_, path, _)| path);
        if let Some(path) = saved.filter(|path| wsl::split(path).is_none()) {
            self.hub.read(cx).indexer.refresh_open(path);
        }
    }

    fn look_again(&mut self, cx: &mut Context<Self>) {
        self.learn_from_terminal(cx);
        let was_working = self.is_working;
        self.look_at_terminal(cx);
        if was_working || self.is_working {
            cx.notify();
        }
        if was_working && !self.is_working {
            self.look_at_saved(cx);
        }
        if self.is_unnamed() {
            self.look_for_its_name(cx);
        }
        let unknown = self.awaits.is_some() || self.transcript(cx).is_none();
        if unknown && self.turn_state(cx) == Some(Activity::Working) {
            let indexer = &self.hub.read(cx).indexer;
            match self.agent {
                Some(agent) => indexer.refresh_only(agent),
                None => indexer.refresh(),
            }
        }
        if self.is_watched(cx) {
            self.look_at_work(cx);
            if self._reading.is_none() {
                self.read_again(cx);
            }
        }
        self.count_answers(cx);
        self.keep_up(cx);
        self.tell_hub(cx);
    }

    fn read_again(&mut self, cx: &mut Context<Self>) {
        if self._reading.is_some() {
            self.direct.is_stale = true;
            return;
        }
        self.read_ms = None;
        self.read(cx);
    }

    fn start_over(&mut self, cx: &mut Context<Self>) {
        self.conversation = Conversation::default();
        self.composer
            .update(cx, |composer, cx| composer.propose(None, cx));
        self.part = None;
        self.work = Work::default();
        self.work.since_ms = now_ms();
        self.search = None;
        self.rested = None;
        self.read_ms = None;
        self.read_to = None;
        self.unread = None;
        self.answers = Answers::default();
        self._reading = None;
        self.opened.clear();
        self.unfolded = Unfolded::default();
        self.show_anew();
    }

    fn show_anew(&mut self) {
        self.gallery = None;
        self.rows.clear();
        self.list.reset(0);
        self.show_again();
    }

    fn show_again(&mut self) {
        self.unfolded.clear();
        (self.seen, self.reached) = (None, None);
        self.arrived.clear();
        self.unfolding.clear();
        self.arrange();
        self.measure_from(0);
    }

    pub fn is_still_unnamed(&self, cx: &App) -> bool {
        self.id.is_none() && self.is_running(cx)
    }

    fn follow_its_job(&mut self, cx: &App) {
        if let Some((id, terminal)) = self.id.as_ref().zip(self.terminal.as_ref()) {
            let args = terminal.read(cx).args();
            let attached = self.hub.read(cx).jobs.iter().find(|job| {
                let mut pairs = args.windows(2);
                pairs.any(|pair| pair[0] == "attach" && pair[1] == job.id)
            });
            if let Some(job) = attached.filter(|job| job.session_id != *id) {
                self.direct.meant = Some(job.session_id.clone());
            }
        }
    }

    fn own_session(&self, cx: &App) -> Option<String> {
        let terminal = self.terminal.as_ref().filter(|_| self.is_running(cx))?;
        let pid = terminal.read(cx).pid()?;
        self.direct.meant.clone().or_else(|| {
            let home = &self.hub.read(cx).paths.home;
            live::session_of(home, pid).filter(|_| self.agent == Some(Agent::Claude))
        })
    }

    fn own_up(&self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let is_strange = |session: &LiveSession| {
            session.agent == self.agent
                && !hub.claimed.contains(&session.id)
                && hub.session(&session.id).is_none()
        };
        if self.id.is_some() || self.agent.is_none() || !hub.live.sessions.iter().any(is_strange) {
            return;
        }
        let own = self.own_session(cx);
        if let Some(id) = own.filter(|id| self.hub.read(cx).live_session(id).is_some()) {
            let tab = cx.weak_entity();
            self.hub.update(cx, |hub, cx| {
                hub.unnamed.insert(id, tab);
                hub.hear_again(cx);
            });
        }
    }

    fn adopt(&mut self, cx: &mut Context<Self>) {
        let own = self.own_session(cx);
        let hub = self.hub.read(cx);
        let live = hub.live.sessions.iter();
        let live = live.map(|live| (&live.id, live.agent, &live.cwd));
        let saved = hub.index.sessions.iter();
        let saved = saved.map(|saved| (&saved.id, Some(saved.agent), &saved.cwd));
        let began_since = |id: &str| {
            let began = hub.session(id).and_then(|saved| match saved.agent {
                Agent::Antigravity => antigravity::began_ms(&saved.transcript),
                _ => saved.tally.started_ms,
            });
            began.is_some_and(|began| began >= self.noted.since_ms)
        };
        let is_new = |id: &String| match self.known.is_empty() && self.noted.since_ms > 0 {
            true => began_since(id),
            false => !self.known.contains(id),
        };
        let found = live.chain(saved).find(|(id, agent, cwd)| {
            *agent == self.agent
                && cwd.is_some()
                && **cwd == self.cwd
                && !hub.claimed.contains(*id)
                && is_new(id)
        });
        let is_known = |id: &String| hub.unnamed.contains_key(id) || hub.session(id).is_some();
        let found = match own {
            Some(own) => Some(own).filter(|id| is_known(id) && !hub.claimed.contains(id)),
            None => found.map(|(id, ..)| id.clone()),
        };
        if let Some(id) = found {
            self.hub.update(cx, |hub, _| hub.claimed.insert(id.clone()));
            self.id = Some(id);
            self.keep_begun(cx);
            self.fetch_board(cx);
            self.offer(cx);
            cx.emit(SessionEvent::Changed);
        }
    }

    fn transcript(&self, cx: &App) -> Option<(Agent, PathBuf, u64)> {
        let job = self.job(cx);
        let written_ms = job.map_or(0, |job| job.written_ms);
        Some(match self.record(cx) {
            Some(record) => (
                record.agent,
                record.transcript.clone(),
                record.updated_ms.max(written_ms),
            ),
            None => (Agent::Claude, job?.transcript.clone()?, written_ms),
        })
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let Some((agent, path, updated_ms)) = self.transcript(cx) else {
            return;
        };
        let stopped = self.read_to.is_some() && wsl::asleep(&path);
        if self.part.is_some() || stopped || self.read_ms == Some(updated_ms) {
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
            if let Ok(window) = this.read_with(cx, |this, _| this.window) {
                cx.update_window(window, |_, window, cx| {
                    this.update(cx, |this, cx| this.catch_up(window, cx))
                })
                .ok();
            }
            this.update(cx, |this, cx| {
                this._reading = None;
                if this.transcript(cx).is_none_or(|(_, now, _)| now != path) {
                    return this.read_again(cx);
                }
                if let Ok(read) = &read
                    && this.direct.is_ruled
                    && !read.from_the_start
                {
                    this.hear_commands(&read.command_output, cx);
                }
                let same = read.as_ref().is_ok_and(|read| !read.has_news())
                    && !this.conversation.is_live();
                match read {
                    Ok(read) if same => {
                        this.read_to = Some((path, read.read_to));
                        if this.unread.take().is_some() {
                            cx.notify();
                        }
                    }
                    read => this.take(read, path),
                }
                this.find_answers(cx);
                this.land(cx);
                if std::mem::take(&mut this.direct.is_stale) {
                    this.read_again(cx);
                }
                if same {
                    this.count_answers(cx);
                } else {
                    this.recount(cx);
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    fn what_failed(&self) -> Option<&String> {
        let unread = self.unread.as_ref().or(self.answers.problem.as_ref());
        self.problem.as_ref().or(unread)
    }

    fn take(&mut self, read: std::io::Result<Transcript>, path: PathBuf) {
        match read {
            Ok(transcript) => {
                let turn = self.conversation.turn();
                let is_new = transcript.from_the_start;
                self.read_to = Some((path, transcript.read_to));
                self.unread = None;
                self.conversation.take(transcript);
                self.follow_new_names();
                self.work.is_stale = true;
                self.settle_turn();
                if is_new {
                    if self.conversation.truncated {
                        self.forget_unnamed();
                    }
                    self.work.logs.clear();
                    self.show_again();
                } else {
                    self.arrange();
                    self.measure_from(turn);
                }
            }
            Err(error) => {
                self.unread = Some(format!("Couldn't read session history: {error}"));
            }
        }
    }

    fn take_part(&mut self, read: std::io::Result<Transcript>, path: PathBuf) {
        self.part = None;
        match read {
            Ok(read) if !read.ended => {
                let mut part = Conversation::default();
                part.take(Transcript {
                    from_the_start: true,
                    ..read
                });
                self.part = Some(part);
                self.show_anew();
            }
            read => self.take(
                read.map(|read| Transcript {
                    from_the_start: true,
                    ..read
                }),
                path,
            ),
        }
    }

    fn show_latest(&mut self, cx: &mut Context<Self>) {
        self.search = None;
        if self.part.take().is_some() {
            self.show_anew();
        }
        self.list.set_follow_mode(FollowMode::Tail);
        self.read_again(cx);
        cx.notify();
    }

    pub fn turns(&self) -> bool {
        self.is_open_here() && (self.id.is_some() || self.agent.is_some())
    }

    pub fn turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.turns() {
            return;
        }
        (self.awaits, self.is_turned) = (None, true);
        self.leave_helper();
        if self.has_taken_over() {
            return self.go_back(cx);
        }
        self.reading = !self.reading;
        self.gallery = None;
        if self.reading {
            self.look_at_saved(cx);
        }
        self.follow(window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    fn header(&self, agent: Agent, cx: &mut Context<Self>) -> Div {
        let goes_along = self.goes_along(cx);
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let (record, live) = (self.record(cx), self.live(cx));
        let job = self.job(cx).cloned();
        let elsewhere = self.place_elsewhere(cx);
        let tally = record.map(|record| &record.tally);
        let below = self.reading && self.takes_messages(cx);
        let is_told_below = self.reading && self.situation(cx).is_some();
        let is_told_there = is_told_below && self.told_elsewhere(cx).is_some();
        let goes_on = self.stands(cx).is_some_and(Activity::goes_on);
        let asks = matches!(self.standing(cx).doing, Doing::Permission(_));
        let progress = self
            .progress(cx)
            .filter(|_| !self.reading && !goes_on && !asks);
        let tasks = self.tasks(cx).filter(|_| !is_told_below);
        let facts = [
            self.cwd.as_deref().map(|cwd| hub.short(cwd)),
            live.and_then(|live| live.branch.clone())
                .or_else(|| record.and_then(|record| record.branch.clone())),
            live.and_then(|live| live.model.clone())
                .or_else(|| record.and_then(|record| record.model.clone()))
                .filter(|_| !below),
            tally
                .and_then(|tally| tally.effort.as_ref())
                .filter(|_| !below)
                .map(|effort| format!("{effort} effort")),
            live.and_then(|live| live.account.clone()),
            tally
                .and_then(|tally| tally.started_ms)
                .map(|at| match ago(at).as_str() {
                    "now" => "just started".to_owned(),
                    ago => format!("started {ago} ago"),
                }),
            tally
                .and_then(|tally| tally.cost)
                .filter(|_| !below)
                .map(dollars),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let can_continue =
            !self.is_open_here() && (job.is_some() || record.is_some_and(launch::can_resume));
        let goes_to_terminal =
            can_continue && job.is_none() && elsewhere.is_none() && !self.is_held_back();
        let fill = self
            .id
            .as_ref()
            .filter(|_| !below)
            .and_then(|id| hub.fill(id));
        let request = tally.and_then(|tally| tally.pull_request.clone());
        let archived = record.filter(|record| record.archived);
        let archived = archived.map(|record| BTreeSet::from([record.id.clone()]));
        let is_told = live.is_some() || job.is_some() || self.is_open_here() || can_continue;
        let is_in_app = record.is_some_and(|record| record.origin == Origin::App);
        let place = match elsewhere {
            _ if archived.is_some() => Some("Archived"),
            Some(place) => (!is_told_there).then_some(place.label()),
            None if is_in_app && agent == Agent::Antigravity && !can_continue => {
                Some("In the Antigravity app, read only")
            }
            None => None,
        };
        let about = h_flex()
            .flex_1()
            .min_w(px(240.))
            .h(px(37.))
            .gap_2()
            .child(agent_icon(Some(agent), 14.))
            .children(self.name_here(cx))
            .children((is_told && !is_told_below).then(|| {
                let words = self.words(cx);
                h_flex()
                    .gap_1p5()
                    .min_w_0()
                    .child(words.mark(cx))
                    .child(words.spoken())
            }))
            .children(tasks.map(|tasks| tasks.text_color(ink.muted)))
            .children(progress.map(|words| div().min_w_0().truncate().child(words)))
            .when(job.is_some(), |this| {
                this.child(parts::chip("Background", cx))
            })
            .children(place.map(|place| parts::chip(place, cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(ink.muted)
                    .child(facts),
            );
        let actions = h_flex()
            .flex_wrap()
            .py_1()
            .gap_2()
            .children(request.map(|(number, url)| {
                Button::new("pull-request")
                    .ghost()
                    .xsmall()
                    .icon(icon(IconName::GitPullRequest, 13.))
                    .label(format!("#{number}"))
                    .tooltip("Open pull request")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.hub.open(Open::Web(url.clone()), cx);
                    }))
            }))
            .children(self.started_by(cx))
            .children(goes_along)
            .children(fill.map(|fill| context::mark(fill, "context", cx)))
            .children(
                self.read_plan(cx)
                    .filter(|_| !self.reading)
                    .map(|read| read.xsmall().label("Read the plan")),
            )
            .children(self.board_button(cx))
            .when(self.turns(), |this| {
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
                            "Show conversation"
                        },
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.turn(window, cx))),
                )
            })
            .children(self.id.clone().map(|id| {
                tool("review", IconName::GitCompare, "Review changes").on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.hub
                            .update(cx, |hub, cx| hub.open(review(hub, &id, None), cx));
                    },
                ))
            }))
            .children(self.id.as_ref().map(|_| {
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
                .on_click(cx.listener(|this, _, _, cx| this.turn_details(cx)))
            }))
            .children(self.in_beacon(cx).filter(|_| !is_told_there).map(|_| {
                Button::new("show-window")
                    .ghost()
                    .xsmall()
                    .label(Act::Show.label())
                    .tooltip(Act::Show.about())
                    .on_click(cx.listener(|this, _, window, cx| this.act(Act::Show, window, cx)))
            }))
            .children(job.clone().filter(|job| job.running).map(|job| {
                tool("stop-job", IconName::CircleStop, "Stop").on_click(cx.listener(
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
            .children(archived.map(|id| {
                Button::new("unarchive")
                    .xsmall()
                    .primary()
                    .label("Unarchive")
                    .tooltip("Unarchive Codex session to resume")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.hub
                            .update(cx, |hub, cx| hub.set_archived(&id, false, cx));
                    }))
            }))
            .when(can_continue && job.is_some(), |this| {
                this.child(
                    Button::new("attach")
                        .xsmall()
                        .primary()
                        .label("Attach")
                        .tooltip("Open background session terminal")
                        .on_click(cx.listener(|this, _, window, cx| this.resume(window, cx))),
                )
            })
            .when(goes_to_terminal, |this| {
                this.child(
                    Button::new("terminal")
                        .xsmall()
                        .loading(self.is_proving)
                        .label(Act::Terminal.label())
                        .tooltip(Act::Terminal.about())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.act(Act::Terminal, window, cx);
                        })),
                )
            });
        h_flex()
            .flex_wrap()
            .flex_shrink_0()
            .px_3()
            .gap_x_2()
            .border_b_1()
            .border_color(ink.outline)
            .text_size(px(12.))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.prevent_default();
                    if !this.focus.contains_focused(window, cx) {
                        this.focus(window, cx);
                    }
                }),
            )
            .child(about)
            .child(actions)
    }

    fn asking(&self) -> Vec<Entity<RequestCard>> {
        let here = self.asks_here().iter().map(|(_, card)| card.clone());
        self.cards.iter().cloned().chain(here).collect()
    }

    fn in_beacon<'a>(&self, cx: &'a App) -> Option<&'a InBeacon> {
        let beacon = self.live(cx)?.beacon.as_ref();
        beacon.filter(|_| !self.is_running(cx) && self.job(cx).is_none())
    }

    fn how_it_ended(&self, cx: &App) -> Option<String> {
        let terminal = self.terminal.as_ref()?.read(cx);
        let code = terminal.exit_code()?;
        let what = if self.program.is_some() {
            "This"
        } else {
            "This session"
        };
        Some(if terminal.was_stopped() {
            "Stopped by you".to_owned()
        } else if terminal.is_lost() {
            format!("{what} ended unexpectedly")
        } else if code == 0 {
            format!("{what} has ended")
        } else {
            format!("{what} ended with code {code}")
        })
    }

    fn ending(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let told = self.how_it_ended(cx)?;
        let terminal = self.terminal.as_ref()?;
        let code = terminal.read(cx).exit_code()?;
        let stopped = terminal.read(cx).was_stopped();
        Some(
            foot(cx)
                .child(div().flex_1().text_color(ink.muted).child(told))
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

fn not_started(problem: &impl std::fmt::Display) -> String {
    format!("Couldn't start terminal: {problem}")
}

fn foot(cx: &App) -> Div {
    let ink = ink(cx);
    h_flex()
        .h(px(40.))
        .flex_shrink_0()
        .px_3()
        .gap_2()
        .border_t_1()
        .border_color(ink.outline)
        .bg(ink.surface)
        .text_size(px(12.5))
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.notice_arrivals(cx);
        let autoscroll = autoscrolled(self, window, cx).map(|(moved, mark)| {
            self.list.scroll_by(moved);
            mark
        });
        let way_down = self.way_down(window, cx);
        let ink = ink(cx);
        let asking = self.asking();
        let is_low = window.viewport_size().height < px(640.);
        let talk = self.talk(cx);
        let glance = self.glance(window, cx).filter(|_| talk.is_some());
        let nap = self.nap(cx);
        let is_asleep = nap.is_some();
        let ending = match nap {
            Some(nap) => talk.is_none().then(|| self.asleep_bar(nap, cx)),
            None => self
                .ending(cx)
                .filter(|_| talk.is_none())
                .map(Div::into_any_element),
        };
        let live = self.live(cx);
        let asks = live.and_then(|live| live.beacon.as_ref()?.asks.clone());
        let elsewhere = asks.is_none() && self.asks_in_terminal(cx);
        follow_size(v_flex().size_full(), board::is_squat, &self.is_squat, cx)
            .relative()
            .track_focus(&self.focus)
            .when(self.reading, |this| {
                this.key_context(CONVERSATION)
                    .on_action(cx.listener(Self::open_find))
                    .on_action(cx.listener(|this, _: &PreviousCommand, _, cx| this.go_up(cx)))
                    .on_action(cx.listener(|this, _: &NextCommand, _, cx| this.go_down(cx)))
            })
            .when(self.reached.is_some(), |this| {
                let ends = |this: &mut Self, cx: &mut Context<Self>| {
                    this.reached = None;
                    cx.notify();
                };
                this.capture_action(cx.listener(Self::go_to_tools))
                    .on_mouse_move(cx.listener(move |this, _, _, cx| ends(this, cx)))
                    .on_scroll(cx.listener(move |this, _, _, cx| ends(this, cx)))
                    .capture_any_mouse_down(cx.listener(move |this, _, _, cx| ends(this, cx)))
            })
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let Keystroke { key, modifiers, .. } = &event.keystroke;
                let asks = key == "menu" || key == "f10" && modifiers.shift;
                if asks && this.offer_reached(window, cx) {
                    cx.stop_propagation();
                } else if event.keystroke.key == "escape" && this.helper_said().is_some() {
                    cx.stop_propagation();
                    this.close_helper(window, cx);
                } else {
                    this.type_into_box(event, window, cx);
                }
            }))
            .capture_key_down(cx.listener(autoscroll::key_pressed))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let is_covered = this.composer.read(cx).is_choosing() || this.gallery.is_some();
                let is_escape = event.keystroke.key == "escape" && !is_covered && this.reading;
                if is_escape && stop_choosing(&this.asking(), window, cx) {
                    return cx.stop_propagation();
                }
                let presses = event.keystroke.key == "enter"
                    && event.keystroke.modifiers == Modifiers::control()
                    && !is_covered;
                if presses && this.press_shut_box(window, cx) {
                    return cx.stop_propagation();
                }
                let key = match event.keystroke.key.as_str() {
                    "escape" if is_escape && this.direct.glance.is_some() => {
                        this.direct.glance = None;
                        cx.notify();
                        return cx.stop_propagation();
                    }
                    "y" => "a",
                    "n" => "d",
                    digit if digit.parse::<u8>().is_ok() => digit,
                    _ => return,
                };
                if this.reading && event.keystroke.modifiers == Modifiers::alt() {
                    let pressed = KeyDownEvent {
                        keystroke: Keystroke {
                            key: key.to_owned(),
                            ..Keystroke::default()
                        },
                        ..event.clone()
                    };
                    let asking = this.asking();
                    match key.parse::<usize>().ok().and_then(|key| key.checked_sub(1)) {
                        Some(at) if asking.is_empty() && this.asks_in_terminal(cx) => {
                            cx.stop_propagation();
                            this.choose_in_terminal(at, cx);
                        }
                        _ => press(&asking, &pressed, window, cx),
                    }
                }
            }))
            .when_some(self.agent, |this, agent| this.child(self.header(agent, cx)))
            .when_some(self.what_failed().cloned(), |this, problem| {
                let is_missing = self.problem.is_some()
                    && self.cwd.as_deref().and_then(wsl::split).is_none()
                    && self
                        .agent
                        .is_some_and(|agent| !self.hub.read(cx).is_installed(agent));
                this.child(
                    h_flex()
                        .px_4()
                        .py_2()
                        .gap_2()
                        .bg(ink.raised)
                        .text_size(px(12.5))
                        .child(icon(IconName::TriangleAlert, 13.).text_color(ink.danger))
                        .child(div().flex_1().child(problem))
                        .when(is_missing, |row| {
                            row.child(
                                button("set-up-agents", "Set up your agents")
                                    .on_click(dispatches(SetUpAgents)),
                            )
                        }),
                )
            })
            .children(self.trouble(cx))
            .children(self.place_note(cx))
            .child({
                let is_over = self.lies_over(window, cx);
                let main = v_flex().flex_1().min_w_0().h_full().map(|this| {
                    if self.reading {
                        let this = this.children(self.helper_bar(cx));
                        if self.said().entries.is_empty() {
                            return this.child(empty(
                                IconName::MessageSquareText,
                                "No messages yet",
                                if self.takes_messages(cx) && self.helper_said().is_none() {
                                    "Write the first message below."
                                } else {
                                    "Messages will appear here when the conversation starts."
                                },
                                None,
                                cx,
                            ));
                        }
                        return this
                            .when(self.said().truncated || self.shows_part(), |this| {
                                this.child(
                                    h_flex()
                                        .px_4()
                                        .py_1()
                                        .gap_2()
                                        .text_size(px(13.))
                                        .text_color(ink.muted)
                                        .child(if self.shows_part() {
                                            "Showing part of a long session"
                                        } else {
                                            "Showing the latest part of a long session"
                                        })
                                        .when(self.shows_part(), |this| {
                                            this.child(
                                                div()
                                                    .id("latest")
                                                    .pressable("Latest messages", ink)
                                                    .underline()
                                                    .hover(|style| style.text_color(ink.text))
                                                    .child("Latest messages")
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.show_latest(cx);
                                                    })),
                                            )
                                        }),
                                )
                            })
                            .child(
                                div()
                                    .relative()
                                    .flex_1()
                                    .min_h_0()
                                    .pt(self.room())
                                    .on_mouse_down(
                                        MouseButton::Middle,
                                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                                            if this.list.max_offset_for_scrollbar().y > px(0.) {
                                                this.autoscroll = Some(Autoscroll::new(
                                                    event.position,
                                                    window,
                                                    cx,
                                                ));
                                                cx.notify();
                                            }
                                        }),
                                    )
                                    .child(
                                        list(
                                            self.list.clone(),
                                            cx.processor(|this, at, window, cx| {
                                                this.row(at, window, cx)
                                            }),
                                        )
                                        .size_full()
                                        .scrolls_by(&self.list),
                                    )
                                    .children(self.search_bar(cx))
                                    .children(way_down)
                                    .children(autoscroll),
                            );
                    }
                    this.when_some(self.terminal.clone(), |this, terminal| {
                        let screen = div()
                            .flex_1()
                            .min_h_0()
                            .capture_key_down(cx.listener(|this, _, _, cx| this.doubt_the_mute(cx)))
                            .capture_any_mouse_down(
                                cx.listener(|this, _, _, cx| this.doubt_the_mute(cx)),
                            )
                            .child(terminal);
                        this.child(screen.when(is_asleep, |this| this.opacity(0.6)))
                    })
                });
                let main = main.relative().children(glance);
                let side = self.side(is_over, cx);
                let row = div().flex().flex_1().min_h_0();
                let row = row.on_drag_move(cx.listener(Self::pull_edge));
                if is_over {
                    row.flex_col().children(side).child(main.min_h_0())
                } else {
                    row.items_start().child(main).children(side)
                }
            })
            .when_some(asking.first(), |this, card| {
                let more = asking.len() - 1;
                this.child(
                    v_flex()
                        .id("requests")
                        .min_h(px(96.))
                        .max_h(relative(if is_low { 0.7 } else { 0.6 }))
                        .scrolls()
                        .border_t_1()
                        .border_color(ink.outline_strong)
                        .bg(ink.surface)
                        .child(v_flex().min_h_0().child(card.clone()))
                        .when(more > 0, |this| {
                            this.child(
                                div()
                                    .flex_shrink_0()
                                    .px_4()
                                    .pb_3()
                                    .text_size(self.small())
                                    .text_color(ink.muted)
                                    .child(format!("{more} more after this")),
                            )
                        }),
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
            .children(elsewhere.then(|| self.question_in_terminal(cx)))
            .children(self.aside_card(window, cx))
            .children(self.call_strip(cx))
            .children(talk)
            .children(ending)
            .child(
                LiveRegion::new("read-out", self.read_out(cx))
                    .absolute()
                    .size_0()
                    .overflow_hidden(),
            )
            .children(self.gallery.as_ref().map(|(gallery, _)| gallery.clone()))
            .font_normal()
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::entries::{ARRIVING, rows, used};
    pub use super::sleep::tests::install_in;
    use super::*;
    use crate::agents::steps::Step;
    use crate::agents::transcript::Entry;
    use crate::settings::State;
    use crate::theme;
    use crate::ui::saying::tests::{echoing, live};
    use crate::ui::{Paths, bind_keys};
    use gpui_kit::component::Root;
    use gpui_kit::{Empty, TestAppContext, VisualTestContext};
    use serde_json::json;
    use std::fs;
    use std::io::Write as _;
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

    pub fn rests_with(tab: &mut SessionTab, runs: usize) {
        (tab.agent, tab.program) = (Some(Agent::Claude), None);
        tab.direct.still_runs = Some(runs);
    }

    #[gpui_kit::test]
    fn only_what_is_said_while_you_watch_moves_in(cx: &mut TestAppContext) {
        let mut told = Told::new("arrivals", cx);
        let hub = told.hub.clone();
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.show(true, window, cx)));
        told.until(|cx| tab.read_with(cx, |tab, _| tab.seen == Some(121)));
        let after = |more: usize, told: &mut Told| {
            tab.update(told.cx, |tab, cx| {
                let said = (0..more).map(|at| Entry::User(format!("Plum {at}")));
                tab.conversation.entries.extend(said);
                cx.notify();
            });
            told.cx.run_until_parked();
            tab.read_with(told.cx, |tab, _| tab.arrived.places())
        };
        assert!(after(0, &mut told).is_empty());
        assert_eq!(after(2, &mut told), [121, 122]);
        assert_eq!(after(ARRIVING + 1, &mut told), [121, 122]);
        drop((tab, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn a_middle_click_scrolls_the_conversation_until_escape(cx: &mut TestAppContext) {
        let mut told = Told::new("autoscroll", cx);
        let hub = told.hub.clone();
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.show(true, window, cx)));
        told.until(|cx| tab.read_with(cx, |tab, _| tab.seen == Some(121)));
        let passes = |told: &mut Told| {
            for _ in 0..20 {
                told.cx.executor().advance_clock(Duration::from_millis(16));
                told.cx.update(|window, cx| window.simulate_next_frame(cx));
                told.cx.run_until_parked();
            }
            tab.read_with(told.cx, |tab, _| {
                let top = tab.list.logical_scroll_top();
                (top.item_ix, top.offset_in_item)
            })
        };
        let start = passes(&mut told);
        let at = tab.read_with(told.cx, |tab, _| tab.list.viewport_bounds().center());
        let (middle, none) = (MouseButton::Middle, Modifiers::none());
        told.cx.simulate_mouse_down(at, middle, none);
        told.cx.simulate_mouse_up(at, middle, none);
        assert_eq!(passes(&mut told), start);
        told.cx
            .simulate_mouse_move(at - point(px(0.), px(150.)), None, none);
        let moved = passes(&mut told);
        assert!(moved.0 < start.0);
        told.cx.update(|window, cx| {
            let focus = tab.read(cx).focus.clone();
            window.focus(&focus, cx);
        });
        told.cx.simulate_keystrokes("escape");
        let stopped = passes(&mut told);
        assert!(stopped.0 <= moved.0);
        assert_eq!(passes(&mut told), stopped);
        drop((tab, hub));
        told.end();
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
                assert!(tab.search.as_ref().unwrap().spot().is_none());
            });
        });
        let at_the_top = |tab: &SessionTab| {
            let top = tab.list.logical_scroll_top().item_ix;
            match tab.said().entries.get(top) {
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
        tab.read_with(told.cx, |tab, _| {
            assert!(tab.part.is_some() && !tab.said().truncated)
        });

        tab.update(told.cx, |tab, cx| tab.step(1, cx));
        told.until(|cx| tab.read_with(cx, |tab, _| at_the_top(tab) == "Paint the gate"));
        tab.update(told.cx, |tab, cx| tab.show_latest(cx));
        told.until(|cx| {
            tab.read_with(cx, |tab, _| {
                tab.part.is_none()
                    && tab.said().truncated
                    && tab.search.is_none()
                    && tab.said().entries.len() == 121
            })
        });
        drop((tab, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn a_history_that_could_not_be_read_once_does_not_stop_the_session(cx: &mut TestAppContext) {
        let mut told = Told::new("history-unread", cx);
        let hub = told.hub.clone();
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.show(true, window, cx)));
        told.until(|cx| tab.read_with(cx, |tab, _| tab.said().entries.len() == 121));
        told.until(|cx| tab.read_with(cx, |tab, _| !tab.answers.is_stale));
        let path = told.folder.join(".claude/projects/orchard/gate.jsonl");
        let aside = path.with_extension("aside");
        fs::rename(&path, &aside).unwrap();
        let read_again = |told: &mut Told| {
            tab.update(told.cx, |tab, cx| {
                tab.read_ms = None;
                tab.answers.is_stale = true;
                tab.read(cx);
            });
        };
        read_again(&mut told);
        told.until(|cx| {
            tab.read_with(cx, |tab, _| {
                tab.unread.is_some() && tab.answers.problem.is_some()
            })
        });
        tab.read_with(told.cx, |tab, _| {
            assert_eq!(tab.problem, None);
            assert_eq!(tab.what_failed(), tab.unread.as_ref());
        });
        fs::rename(&aside, &path).unwrap();
        read_again(&mut told);
        told.until(|cx| tab.read_with(cx, |tab, _| tab.what_failed().is_none()));
        tab.read_with(told.cx, |tab, _| assert_eq!(tab.said().entries.len(), 121));
        drop((tab, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn a_draft_comes_back_with_the_pictures_that_are_still_there(cx: &mut TestAppContext) {
        let mut told = Told::new("draft-pictures", cx);
        let hub = told.hub.clone();
        let pictures = ["kept.pdf", "gone.pdf"].map(|name| told.folder.join(name));
        for picture in &pictures {
            fs::write(picture, "").unwrap();
        }
        let open = |told: &mut Told| {
            let tab = told.cx.update(|window, cx| {
                cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
            });
            told.cx.run_until_parked();
            tab
        };
        let first = open(&mut told);
        first.update(told.cx, |tab, cx| {
            tab.composer
                .update(cx, |composer, cx| composer.attach(&pictures, cx));
        });
        told.cx.run_until_parked();
        drop(first);
        fs::remove_file(&pictures[1]).unwrap();
        let again = open(&mut told);
        again.read_with(told.cx, |tab, cx| {
            assert_eq!(tab.composer.read(cx).pictures(), pictures[..1]);
            let kept = &tab.hub.read(cx).state.draft_pictures;
            assert_eq!(kept["gate"], pictures[..1]);
        });
        told.cx
            .update(|window, cx| again.update(cx, |tab, cx| tab.clear_box(window, cx)));
        told.cx.run_until_parked();
        hub.read_with(told.cx, |hub, _| {
            assert!(hub.state.draft_pictures.is_empty())
        });
        drop((again, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn the_keys_go_from_one_of_your_messages_to_the_next(cx: &mut TestAppContext) {
        let mut told = Told::new("your-messages", cx);
        let hub = told.hub.clone();
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.show(true, window, cx)));
        told.until(|cx| tab.read_with(cx, |tab, _| tab.said().entries.len() == 121));
        tab.update(told.cx, |tab, cx| {
            let said = (0..3).flat_map(|at| {
                let answer = Entry::Reply("A line of the answer\n\n".repeat(80));
                [Entry::User(format!("Plum {at}")), answer]
            });
            tab.conversation.entries.extend(said);
            tab.arrange();
            cx.notify();
        });
        told.cx.run_until_parked();
        let press = |goes_up: bool, told: &mut Told| {
            tab.update(told.cx, |tab, cx| match goes_up {
                true => tab.go_up(cx),
                false => tab.go_down(cx),
            });
            told.cx.run_until_parked();
            tab.read_with(told.cx, |tab, _| {
                let row = tab.rows.get(tab.list.logical_scroll_top().item_ix);
                match row.and_then(|row| match row {
                    Row::Entry(index) => tab.said().entries.get(*index),
                    Row::Steps(..) => None,
                }) {
                    Some(Entry::User(text)) => text.clone(),
                    _ => String::new(),
                }
            })
        };
        assert_eq!(press(true, &mut told), "Plum 2");
        assert_eq!(press(true, &mut told), "Plum 1");
        assert_eq!(press(true, &mut told), "Plum 0");
        assert_eq!(press(false, &mut told), "Plum 1");
        assert_eq!(press(false, &mut told), "Plum 2");
        assert_eq!(press(false, &mut told), "");
        drop((tab, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn a_conversation_rests_until_something_is_new_and_you_can_see_it(cx: &mut TestAppContext) {
        let mut told = Told::new("rests", cx);
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, _| {
            hub.live.sessions = vec![live("gate", Activity::Idle, 1)];
        });
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.show(true, window, cx)));
        told.until(|cx| tab.read_with(cx, |tab, _| tab.said().entries.len() == 121));
        let pass = |told: &mut Told| {
            for _ in 0..5 {
                told.cx.executor().advance_clock(KEEP_UP);
                told.cx.run_until_parked();
            }
            tab.read_with(told.cx, |tab, _| {
                (tab.said().entries.len(), tab.rows.as_ptr())
            })
        };
        let arranged = tab.read_with(told.cx, |tab, _| tab.rows.as_ptr());
        assert_eq!(pass(&mut told), (121, arranged));

        let path = told.folder.join(".claude/projects/orchard/gate.jsonl");
        let say = |text: &str| {
            let line = json!({ "type": "user", "message": { "content": text } });
            let mut file = fs::File::options().append(true).open(&path).unwrap();
            writeln!(file, "{line}").unwrap();
        };
        say("Oil the hinge");
        assert_eq!(pass(&mut told).0, 122);
        told.cx.simulate_visibility_change(WindowVisibility::Hidden);
        say("Sand the post");
        assert_eq!(pass(&mut told).0, 122);
        told.cx
            .simulate_visibility_change(WindowVisibility::Visible);
        told.cx.run_until_parked();
        tab.read_with(told.cx, |tab, _| assert_eq!(tab.said().entries.len(), 123));
        drop((tab, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn a_message_for_a_session_that_does_not_start_goes_in_its_box(cx: &mut TestAppContext) {
        let mut told = Told::new("not-started", cx);
        let hub = told.hub.clone();
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        for _ in 0..2 {
            hub.update(told.cx, |hub, _| {
                hub.index.sessions.clear();
                hub.first_words.insert("gate".to_owned(), " oil".to_owned());
            });
            told.cx
                .update(|window, cx| tab.update(cx, |tab, cx| tab.resume(window, cx)));
            tab.read_with(told.cx, |tab, cx| {
                assert!(tab.problem.is_some() && tab.terminal.is_none());
                assert_eq!(tab.composer.read(cx).text(cx), "oil");
            });
        }
        drop((tab, hub));
        told.end();
    }

    #[test]
    fn steps_fold_into_one_line_and_the_answer_stays() {
        let note = |text: &str| Entry::Note(text.to_owned());
        let tool = |name: &str| Entry::Step(Box::new(Step::new("", name, &json!({}))));
        let mut said = vec![
            Entry::User("Fix the gate".to_owned()),
            note("Looking"),
            tool("Read"),
            tool("Read"),
            tool("Edit"),
        ];
        let folded = |said: &[Entry], opened: &[usize]| {
            rows(said, &opened.iter().copied().collect::<HashSet<_>>())
        };
        let steps = [Row::Entry(0), Row::Steps(1, 5)];
        assert_eq!(folded(&said, &[]), steps);
        assert_eq!(used(&said[1..]), "Read ×2, Edit");

        said.push(Entry::Reply("It opens again".to_owned()));
        assert_eq!(folded(&said, &[]), [&steps[..], &[Row::Entry(5)]].concat());
        let all = (1..6).map(Row::Entry).collect::<Vec<_>>();
        assert_eq!(folded(&said, &[1]), [&steps[..], &all].concat());

        said.push(tool("Bash"));
        assert_eq!(folded(&said, &[]).last(), Some(&Row::Steps(6, 7)));
    }

    #[gpui_kit::test]
    fn a_running_session_is_followed_and_answered_from_its_conversation(cx: &mut TestAppContext) {
        let mut told = Told::new("answered", cx);
        let hub = told.hub.clone();
        let terminal = told.cx.update(|_, cx| {
            let settings = hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        told.until(|cx| terminal.read_with(cx, |terminal, _| terminal.takes_a_paste()));
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| {
                let mut tab = SessionTab::past(hub.clone(), "gate".to_owned(), window, cx);
                tab.terminal = Some(terminal.clone());
                (tab.reading, tab.awaits) = (false, Some(now_ms()));
                tab.offer(cx);
                tab.show(true, window, cx);
                tab
            })
        });
        told.show(&tab);
        let state = |told: &mut Told, activity, since| {
            told.hub.clone().update(told.cx, |hub, cx| {
                hub.live.sessions = vec![live("gate", activity, since)];
                hub.type_held(cx);
                cx.notify();
            });
            told.cx.run_until_parked();
        };
        let mut started = crate::alerts::tests::session("gate", None);
        started.beacon.as_mut().unwrap().starting = true;
        let typed = told.hub.clone().update(told.cx, |hub, cx| {
            hub.live.sessions = vec![started];
            cx.notify();
            hub.say_to("gate", "good morning".to_owned(), cx)
        });
        assert_eq!(typed, Ok(false));
        told.cx.run_until_parked();
        tab.read_with(told.cx, |tab, _| assert!(!tab.reading));
        state(&mut told, Activity::Working, 2);
        told.until(|cx| tab.read_with(cx, |tab, _| tab.reading && tab.said().entries.len() == 121));

        let spoken = |stopped: &str, content: serde_json::Value| json!({ "type": "assistant", "message": { "stop_reason": stopped, "content": content } });
        let path = told.folder.join(".claude/projects/orchard/gate.jsonl");
        let more = [
            spoken("tool_use", json!([{ "type": "text", "text": "Looking" }])),
            spoken(
                "tool_use",
                json!([{ "type": "tool_use", "name": "Read", "input": {} }]),
            ),
            spoken(
                "end_turn",
                json!([{ "type": "text", "text": "It opens again" }]),
            ),
        ];
        let more = more.map(|line| format!("{line}\n")).concat();
        fs::write(&path, fs::read_to_string(&path).unwrap() + &more).unwrap();
        told.until(|cx| tab.read_with(cx, |tab, _| tab.said().entries.len() == 124));
        tab.read_with(told.cx, |tab, _| {
            assert_eq!(tab.rows[121..], [Row::Steps(121, 123), Row::Entry(123)]);
            assert_eq!(tab.list.item_count(), 123);
        });

        told.cx.update(|window, cx| {
            let conversation = tab.read(cx).focus.clone();
            window.focus(&conversation, cx);
        });
        told.cx.simulate_keystrokes("ctrl-p space b o");
        tab.read_with(told.cx, |tab, cx| {
            assert_eq!(tab.composer.read(cx).text(cx), "bo");
        });
        let mut typed = |keys: &str, text: &str| {
            told.cx.simulate_keystrokes(keys);
            told.cx.simulate_input(text);
            tab.read_with(told.cx, |tab, cx| tab.composer.read(cx).text(cx))
        };
        assert_eq!(
            typed("backspace backspace", "oil the hinge"),
            "oil the hinge"
        );
        assert_eq!(typed("ctrl-shift-left", "post"), "oil the post");
        assert_eq!(typed("shift-enter", "and gate"), "oil the post\nand gate");
        assert_eq!(typed("ctrl-shift-up", "paint"), "paint");
        assert_eq!(typed("home ctrl-shift-down", "sand"), "sand");
        assert_eq!(typed("ctrl-a", "oil the hinge"), "oil the hinge");
        assert_eq!(typed("enter", ""), "");
        let waiting = |cx: &mut VisualTestContext| {
            hub.read_with(cx, |hub, _| {
                hub.waiting_for("gate").cloned().collect::<Vec<_>>()
            })
        };
        assert_eq!(waiting(told.cx), ["oil the hinge"]);
        state(&mut told, Activity::Finished, 3);
        assert!(waiting(told.cx).is_empty());
        told.until(|cx| {
            terminal.read_with(cx, |terminal, _| {
                terminal.last_lines(20).contains("oil the hinge")
            })
        });
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((tab, terminal, hub));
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
