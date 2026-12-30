use super::call::Call;
use super::desk::Desk;
use super::glance::Glance;
use super::{SessionEvent, SessionTab};
use crate::ui::parts::{HubExt, after};

use crate::agents::steps::Ending;
use crate::agents::terminal_state::{self, Told};
use crate::agents::{Agent, accounts, codex, launch, options};
use crate::alerts::{self, FINISHED, risky_script};
use crate::board;
use crate::direct::antigravity::Antigravity;
use crate::direct::codex::Codex;
use crate::direct::now::Now;
use crate::direct::{
    Answer, Asked, Command, Connection, Event, Offers, Sandbox, Status, Surrounding, Until, bridge,
    claude, rpc,
};
use crate::live::{Activity, LiveSession, first_line};
use crate::playwright::VARIABLE;
use crate::settings::Settings;
use crate::standing::{Doing, Standing};
use crate::system::is_running;
use crate::terminal::{LIVES_ON, Launch, Question, Reached, Terminal};
use crate::tools::Offer;
use crate::ui::HubEvent;
use crate::ui::composer::ULTRACODE;
use crate::ui::linked::Linked;
use crate::ui::now_ms;
use crate::ui::plan::Plan;
use crate::ui::requests::{Keys, RequestCard, WITH_ALT, show_keys};
use crate::ui::restarting::every_session;
use crate::ui::resuming::is_ours;
use crate::ui::saying::{COMMAND_ENDS, Message, type_into, written};
use crate::wsl;
use beacon_core::PermissionKind;
use gpui_kit::*;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const TOGETHER: Duration = Duration::from_millis(30);
const LOOKS_AGAIN: Duration = Duration::from_millis(50);
const ENDS_WITHIN: Duration = Duration::from_secs(8);
const SAVED_WITHIN: Duration = Duration::from_secs(2);
const TAKEN_WITHIN: Duration = Duration::from_secs(20);
const MODE_TURNS_WITHIN: Duration = Duration::from_secs(3);
const MODES_TRIED: u8 = 6;
const NEXT_MODE: &[u8] = b"\x1b[Z";
const BACK_UP: &[u8] = b"\x1b[A";
const DOWN: &[u8] = b"\x1b[B";
const POINTS_EVERY: Duration = Duration::from_millis(50);
const POINTS_WITHIN: usize = 40;
const GOES_ON_WITHIN: Duration = Duration::from_secs(4);
const TAKING: &str = "taking";
const STAYS_AHEAD: Duration = Duration::from_secs(60);

pub struct Link {
    connection: Connection,
    has_taken_over: bool,
    is_ready: bool,
    is_leaving: bool,
    is_in_front: bool,
    takes_forms: bool,
    is_unsaved: bool,
    beside: Option<String>,
    asks: Vec<Asked>,
    in_terminal: Vec<Asked>,
    shown: Option<(String, Entity<RequestCard>)>,
    pub cards: Vec<(String, Entity<RequestCard>)>,
    _hearing: Option<Task<()>>,
}

#[derive(PartialEq)]
struct Moment {
    activity: Activity,
    over: Option<Instant>,
    needs: Option<&'static str>,
    about: Option<String>,
}

type Served = (Option<String>, Option<PathBuf>, bool, Option<Vec<String>>);

struct Ahead {
    connection: Option<Connection>,
    serves: Served,
    _ends: Task<()>,
}

#[derive(Clone, Copy)]
pub struct Over {
    at: Instant,
    pub ending: Ending,
    pub took_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Notice {
    Unsent,
    Lost,
    Background,
}

#[derive(Default)]
pub struct Direct {
    pub link: Option<Link>,
    pub desk: Option<Desk>,
    ahead: Option<Ahead>,
    pub status: Status,
    pub offers: Offers,
    pub began: Option<u64>,
    pub over: Option<Over>,
    asked: Vec<(Instant, Message)>,
    pub failed_with: Option<Message>,
    pub latest: Option<String>,
    pub failed: Option<String>,
    pub call: Option<Call>,
    pub call_over: Option<String>,
    pub notice: Option<Notice>,
    pub notices: Vec<(String, bool)>,
    pub sandbox: Option<Sandbox>,
    pub asks_in_terminal: bool,
    pub plan: Option<String>,
    pub paper: Option<Entity<Plan>>,
    pub question: Option<Question>,
    chose: Option<(usize, String)>,
    _pointing: Option<Task<()>>,
    pub seems: Option<Activity>,
    pub is_returning: bool,
    pub is_stale: bool,
    pub returns_with: Option<Status>,
    pub picked: Vec<(u64, Status)>,
    pub glance: Option<Glance>,
    pub fills: Vec<(String, u64)>,
    pub servers: Vec<(String, String)>,
    taking: Option<Message>,
    outgoing: Vec<(String, Message)>,
    had_terminal: bool,
    pub(super) is_alone: bool,
    is_unchecked: bool,
    pub ending: Option<u32>,
    pub is_ruled: bool,
    pub left: Option<u64>,
    pub still_runs: Option<usize>,
    pub now: Now,
    _goes_on: Option<Task<()>>,
    known_ms: u64,
    said_at: Option<Instant>,
    sent: usize,
    told: Option<(Moment, Linked)>,
    terminal_told: Option<Told>,
    pub(super) meant: Option<String>,
    wants_mode: Option<(String, u8, Instant)>,
    _taking: Option<Task<()>>,
}

fn needs(asked: &Asked) -> &'static str {
    match asked.kind {
        PermissionKind::Tool => "needs permission",
        PermissionKind::Question => "has a question",
        PermissionKind::Plan => "wants plan approval",
    }
}

fn wants(asked: &Asked) -> Doing {
    match asked.kind {
        PermissionKind::Tool => Doing::permission(&asked.tool, &asked.input),
        PermissionKind::Question => Doing::Question,
        PermissionKind::Plan => Doing::Plan,
    }
}

fn about(asked: &Asked) -> Option<String> {
    match asked.kind {
        PermissionKind::Tool => Some(alerts::asks(&asked.tool, &asked.input)),
        PermissionKind::Question => first_line(asked.input["questions"][0]["question"].as_str()?),
        PermissionKind::Plan => first_line(asked.plan.as_deref()?),
    }
}

impl Direct {
    fn awaited(&self, agent: Option<Agent>) -> Option<Doing> {
        let helpers = self.still_runs.filter(|_| agent == Some(Agent::Codex));
        let helpers = helpers.filter(|count| *count > 0);
        self.now
            .awaited()
            .or_else(|| helpers.map(|count| Doing::ForAgents(vec![String::new(); count])))
            .or_else(|| (self.left > Some(0)).then_some(Doing::Waiting))
            .or_else(|| self._goes_on.as_ref().map(|_| Doing::Waiting))
            .filter(|_| self.over.is_some_and(|over| over.ending == Ending::Done))
    }

    pub fn is_moving(&self) -> bool {
        self.taking.is_some() || self.link.as_ref().is_some_and(|link| link.is_leaving)
    }

    pub fn moves(&self, agent: Option<Agent>) -> Doing {
        match agent.filter(|_| self.had_terminal) {
            _ if self.taking.is_none() => Doing::OpeningTerminal,
            Some(agent) => Doing::MovingHere(agent.name()),
            None => Doing::Starting,
        }
    }

    pub fn move_on(&mut self) {
        let now = self.now();
        *self = Self {
            status: Status {
                model: now.model,
                effort: now.effort,
                mode: now.mode,
                ..Status::default()
            },
            offers: std::mem::take(&mut self.offers),
            returns_with: self.returns_with.take(),
            known_ms: now_ms(),
            ..Self::default()
        };
    }

    fn forget_asked(&mut self) {
        self.asked.retain(|(at, message)| {
            let begins_within = match message.is_command() {
                true => COMMAND_ENDS,
                false => TAKEN_WITHIN,
            };
            at.elapsed() < begins_within
        });
    }

    fn with_picks(&self, mut status: Status) -> Status {
        for (_, picked) in &self.picked {
            if picked.model.is_some() {
                status.effort = None;
            }
            status.take(picked.clone());
        }
        status
    }

    pub fn now(&self) -> Status {
        self.with_picks(self.status.clone())
    }

    fn changed_in_terminal(&mut self, at: Option<u64>) -> bool {
        let is_new = at > Some(self.known_ms);
        if is_new {
            self.known_ms = at.unwrap_or_default();
            let status = &mut self.status;
            (status.model, status.effort, status.mode) = (None, None, None);
            self.picked.retain(|(picked, _)| Some(*picked) > at);
        }
        is_new
    }

    fn is_ending(&self) -> bool {
        self.ending.is_some_and(is_running)
    }

    pub fn settings(&self, agent: Agent, settings: &Settings) -> Settings {
        let status = self.with_picks(self.returns_with.clone().unwrap_or_default());
        let effort = status.effort.as_ref().filter(|effort| !effort.is_empty());
        let picks = options::Picks {
            model: match (agent, &status.model, effort) {
                (Agent::Antigravity, Some(model), Some(effort)) => {
                    Some(format!("{model}-{effort}"))
                }
                (_, model, _) => model.clone(),
            },
            permissions: status.mode.clone(),
        };
        let mut settings = picks.settings(agent, settings);
        let speed = status.speed.filter(|speed| !speed.is_empty());
        let speed = speed.filter(|_| agent == Agent::Codex);
        let speed = speed.map(|speed| ["-c".to_owned(), format!("service_tier=\"{speed}\"")]);
        let effort = effort.and_then(|effort| match agent {
            Agent::Codex => Some([
                "-c".to_owned(),
                format!("model_reasoning_effort=\"{effort}\""),
            ]),
            Agent::Claude if effort.parse::<f64>().is_err() => {
                Some(["--effort".to_owned(), effort.clone()])
            }
            _ => None,
        });
        for args in [effort, speed].into_iter().flatten() {
            let own = settings.agent_args.entry(agent.key().to_owned());
            own.or_default().extend(args);
        }
        settings
    }
}

impl SessionTab {
    pub(super) fn has_taken_over(&self) -> bool {
        self.direct.taking.is_some()
            || self
                .direct
                .link
                .as_ref()
                .is_some_and(|link| link.has_taken_over)
    }

    pub(super) fn take_name(&self, name: &str) {
        if let Some(link) = &self.direct.link {
            link.connection.tell(Command::Name(name.to_owned()));
        }
    }

    pub(super) fn is_linked(&self) -> bool {
        self.direct.link.as_ref().is_some_and(|link| link.is_ready)
    }

    pub(super) fn asks_here(&self) -> &[(String, Entity<RequestCard>)] {
        let link = self.direct.link.as_ref();
        link.map(|link| &link.cards[..]).unwrap_or_default()
    }

    pub(super) fn shown_from_terminal(&self) -> Option<&Entity<RequestCard>> {
        let link = self.direct.link.as_ref()?;
        let (key, card) = link.shown.as_ref()?;
        let asked = link.in_terminal.iter().find(|asked| asked.key == *key)?;
        let question = self.direct.question.as_ref();
        let is_it = question.is_none_or(|question| {
            let command = asked.input["command"].as_str();
            command.is_some_and(|command| question.is_about(command))
        });
        is_it.then_some(card)
    }

    pub(super) fn asks_for(&self, helper: &str) -> bool {
        let link = self.direct.link.iter();
        let mut asked = link.flat_map(|link| link.asks.iter().chain(&link.in_terminal));
        asked.any(|asked| asked.helper.as_deref() == Some(helper))
    }

    pub(super) fn asks_in_terminal(&self, cx: &App) -> bool {
        self.reading && self.waits_in_terminal(cx)
    }

    pub(super) fn waits_in_terminal(&self, cx: &App) -> bool {
        self.terminal.is_some()
            && self.is_running(cx)
            && self.cards.is_empty()
            && self.asks_here().is_empty()
            && !self.has_taken_over()
            && (self.direct.asks_in_terminal
                || self.activity(cx).or(self.direct.seems) == Some(Activity::NeedsYou))
    }

    pub(super) fn look_at_terminal(&mut self, cx: &mut Context<Self>) {
        let terminal = self.terminal.as_ref().zip(self.agent);
        self.direct.seems = terminal.and_then(|(terminal, agent)| {
            let terminal = terminal.read(cx);
            match terminal.question(agent, false) {
                Some(_) if self.is_coming_up() => Some(Activity::NeedsYou),
                _ => terminal.seems(agent),
            }
        });
        if !self.works(cx) {
            let state = self.turn_state(cx).or(self.direct.seems);
            self.place.asks = state == Some(Activity::NeedsYou);
        }
        self.keep_working(cx);
        self.read_question(cx);
    }

    fn read_question(&mut self, cx: &mut Context<Self>) {
        let terminal = self.terminal.as_ref().zip(self.agent);
        let is_plan_known = self.direct.plan.is_some();
        let is_read = self.reading || is_plan_known;
        let terminal = terminal.filter(|_| is_read && self.waits_in_terminal(cx));
        let question = terminal
            .and_then(|(terminal, agent)| terminal.read(cx).question(agent, is_plan_known))
            .filter(|question| !risky_script(&question.text));
        let is_the_same = |text: &str| {
            let question = question.as_ref();
            question.is_some_and(|question| question.text == text)
        };
        self.direct.chose = self
            .direct
            .chose
            .take()
            .filter(|(_, text)| is_the_same(text));
        if self.direct.question != question {
            self.direct.question = question;
            cx.notify();
        }
        self.follow_plan(cx);
    }

    fn plan_asked(&self) -> Option<&Asked> {
        let link = self.direct.link.as_ref()?;
        link.asks
            .iter()
            .find(|asked| self.is_approved_in_terminal(asked))
    }

    fn is_approved_in_terminal(&self, asked: &Asked) -> bool {
        asked.kind == PermissionKind::Plan && self.agent == Some(Agent::Claude)
    }

    fn follow_plan(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.direct.plan.clone() else {
            self.direct.paper = None;
            return;
        };
        let choices = self.direct.question.iter();
        let choices = choices.flat_map(|question| question.choices.iter().enumerate());
        let approvals = choices
            .filter(|(_, choice)| choice.words.starts_with("Yes"))
            .map(|(at, choice)| (at, choice.words.clone()))
            .collect();
        let takes_notes = self.plan_asked().is_some();
        let paper = self.direct.paper.take();
        let paper = paper.filter(|paper| paper.read(cx).text == text);
        let paper = paper.unwrap_or_else(|| {
            let (folder, tab) = (self.cwd.clone(), cx.weak_entity());
            cx.new(|_| Plan::in_terminal(text, folder, tab))
        });
        paper.update(cx, |paper, cx| paper.offer(approvals, takes_notes, cx));
        self.direct.paper = Some(paper);
    }

    pub fn keep_planning(&mut self, notes: String, cx: &mut Context<Self>) -> bool {
        let key = self.plan_asked().map(|asked| asked.key.clone());
        if let (Some(key), Some(link)) = (key, &mut self.direct.link) {
            link.asks.retain(|asked| asked.key != key);
            let answer = Answer::Deny {
                message: Some(notes),
                stop: false,
            };
            link.connection.tell(Command::Answer { key, answer });
            self.follow_plan(cx);
            return true;
        }
        false
    }

    pub(super) fn takes_words(&self) -> bool {
        let question = self.direct.question.as_ref();
        question
            .zip(self.direct.chose.as_ref())
            .is_some_and(|(question, (at, _))| *at == question.marked)
    }

    pub(super) fn answer_in_words(
        &mut self,
        message: &Message,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let terminal = self.terminal.as_ref().ok_or("Terminal ended")?;
        type_into(terminal, message, cx)?;
        self.direct.question = None;
        self.direct.chose = None;
        Ok(())
    }

    pub(super) fn choose_again(&mut self, cx: &mut Context<Self>) {
        if let Some(terminal) = &self.terminal {
            terminal.read(cx).write(BACK_UP);
        }
        self.direct.chose = None;
        cx.notify();
    }

    pub fn choose_in_terminal(&mut self, at: usize, cx: &mut Context<Self>) {
        let asked = self.direct.question.clone();
        self.read_question(cx);
        if let Some(terminal) = &self.terminal
            && let Some(asked) = asked.filter(|asked| at < asked.choices.len())
            && self.direct.question.as_ref() == Some(&asked)
            && !self.takes_words()
        {
            if terminal.read(cx).is_pointed_at() {
                return self.point_at(at, asked, cx);
            }
            terminal.read(cx).write(format!("{}", at + 1).into_bytes());
            self.direct.question = None;
            self.direct.chose = Some((at, asked.text));
            cx.notify();
        }
    }

    fn point_at(&mut self, at: usize, asked: Question, cx: &mut Context<Self>) {
        let (key, steps) = if at < asked.marked {
            (BACK_UP, asked.marked - at)
        } else {
            (DOWN, at - asked.marked)
        };
        if let Some(terminal) = &self.terminal {
            terminal.read(cx).write(key.repeat(steps));
        }
        self.direct._pointing = Some(cx.spawn(async move |this, cx| {
            for _ in 0..POINTS_WITHIN {
                let is_done = this.update(cx, |this, cx| {
                    this.read_question(cx);
                    let now = this.direct.question.as_ref();
                    let is_the_same =
                        |now: &&Question| now.text == asked.text && now.choices == asked.choices;
                    let Some(now) = now.filter(is_the_same) else {
                        return true;
                    };
                    if now.marked != at {
                        return false;
                    }
                    if let Some(terminal) = &this.terminal {
                        terminal.read(cx).write(&b"\r"[..]);
                    }
                    this.direct.question = None;
                    cx.notify();
                    true
                });
                if is_done.unwrap_or(true) {
                    break;
                }
                cx.background_executor().timer(POINTS_EVERY).await;
            }
        }));
    }

    pub(super) fn can_take_over(&self, cx: &App) -> bool {
        self.hub.read(cx).settings.live_view
            && matches!(self.agent, Some(Agent::Codex | Agent::Antigravity))
            && !self.has_taken_over()
            && self.transcript(cx).is_some()
            && !self.is_held_back()
            && (self.agent == Some(Agent::Codex) || self.terminal.is_none() || self.direct.is_alone)
    }

    pub(super) fn offer_a_bridge(&mut self, launch: &mut Launch, cx: &App) -> Option<Connection> {
        let hub = self.hub.read(cx);
        let is_wanted = hub.settings.live_view
            && self.agent == Some(Agent::Claude)
            && self.program.is_none()
            && self.job(cx).is_none();
        if !is_wanted {
            return None;
        }
        let data = &hub.paths.data;
        let (address, connection) = bridge::open(data, hub.keeper.is_some()).ok()?;
        claude::equip(launch, data, &address).ok()?;
        self.noted.bridge = Some(Reached {
            address,
            ..Reached::default()
        });
        Some(connection)
    }

    pub(super) fn let_playwright_in(&mut self, launch: &mut Launch, cx: &mut Context<Self>) {
        if self.agent == Some(Agent::Claude) {
            let tab = cx.weak_entity();
            self.hub
                .update(cx, |hub, cx| hub.let_playwright_in(tab, launch, cx));
            self.noted.playwright = launch.env.get(VARIABLE).cloned();
        }
    }

    pub(super) fn listen_to_terminal(&mut self, launch: &mut Launch, cx: &App) -> Option<PathBuf> {
        let hub = self.hub.read(cx);
        let paths = &hub.paths;
        if self.agent != Some(Agent::Antigravity) {
            return None;
        }
        let is_live = hub.settings.live_view;
        let equipped = terminal_state::equip(launch, &paths.data, &paths.home, is_live);
        self.direct.is_alone = is_live
            && equipped.is_some()
            && !launch.args.iter().any(|arg| arg.starts_with("--server"));
        equipped.flatten()
    }

    pub(super) fn learn_from_terminal(&mut self, cx: &mut Context<Self>) {
        let (Some(agent), Some(terminal)) = (self.agent, &self.terminal) else {
            return;
        };
        if agent == Agent::Codex {
            let set_ms = self.record(cx).and_then(|session| session.tally.set_ms);
            if self.direct.changed_in_terminal(set_ms) {
                cx.notify();
            }
            return;
        }
        let terminal = terminal.read(cx);
        let Some(told) = terminal
            .told()
            .filter(|told| self.direct.terminal_told.as_ref() != Some(told))
        else {
            return;
        };
        let started = options::mode_of(agent, terminal.args());
        if let Some(before) = self.direct.terminal_told.replace(told.clone()) {
            let is_same_mode = before.mode == told.mode;
            let is_same_model =
                (before.model, before.effort) == (told.model.clone(), told.effort.clone());
            self.direct.picked.retain(|(_, picked)| match picked.mode {
                Some(_) => is_same_mode,
                None => is_same_model,
            });
        }
        let status = &mut self.direct.status;
        status.model = told.model.or(status.model.take());
        status.effort = told.effort;
        if started.as_deref() != Some("skip") {
            status.mode = Some(told.mode);
        }
        cx.notify();
    }

    pub(super) fn learn_from_launch(&mut self, terminal: &Entity<Terminal>, cx: &App) {
        self.direct.returns_with = None;
        self.direct.had_terminal = false;
        self.direct.ending = None;
        self.direct.over = None;
        self.direct.known_ms = now_ms();
        self.direct.terminal_told = None;
        let status = self.direct.now();
        self.direct.picked.clear();
        let started = |agent| options::mode_of(agent, terminal.read(cx).args());
        match self.agent {
            Some(agent @ Agent::Codex) => {
                self.direct.status = Status {
                    mode: started(agent),
                    ..Status::default()
                };
            }
            Some(agent @ Agent::Antigravity) => {
                self.direct.status = Status {
                    mode: started(agent).or(status.mode.clone().filter(|mode| mode != "skip")),
                    ..status
                };
            }
            _ => {}
        }
    }

    pub(super) fn connect(
        &mut self,
        connection: Connection,
        has_taken_over: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.direct.told = None;
        self.direct.link = Some(Link {
            connection,
            has_taken_over,
            is_ready: false,
            is_leaving: false,
            is_in_front: false,
            takes_forms: false,
            is_unsaved: false,
            beside: None,
            asks: Vec::new(),
            in_terminal: Vec::new(),
            shown: None,
            cards: Vec::new(),
            _hearing: None,
        });
        self.tell_beside(cx);
        self.listen(window, cx);
    }

    pub(super) fn tell_beside(&mut self, cx: &App) {
        let beside = self.composer.read(cx).tells();
        let link = self.direct.link.as_mut();
        if let Some(link) = link.filter(|link| !link.has_taken_over && link.beside != beside) {
            link.beside.clone_from(&beside);
            link.connection.tell(Command::Beside(beside));
        }
    }

    pub(super) fn goes_along(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        (!self.reading && self.is_linked() && self.is_running(cx)).then(|| {
            self.composer
                .update(cx, |composer, cx| composer.goes_along(false, cx))
        })?
    }

    pub(super) fn listen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(link) = &mut self.direct.link else {
            return;
        };
        let told = link.connection.told.clone();
        link.cards.clear();
        link._hearing = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                let events = told.receive().await;
                let heard = cx
                    .update(|window, cx| this.update(cx, |this, cx| this.hear(events, window, cx)));
                if !matches!(heard, Ok(Ok(()))) {
                    break;
                }
                cx.background_executor().timer(TOGETHER).await;
            }
        }));
        self.show_asks(window, cx);
    }

    pub(super) fn catch_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(link) = &self.direct.link {
            let events = link.connection.told.empty();
            if !events.is_empty() {
                self.hear(events, window, cx);
            }
        }
    }

    pub(super) fn disconnect(&mut self, cx: &mut Context<Self>) {
        self.direct.link = None;
        self.direct.told = None;
        self.direct.began = None;
        (self.direct.call, self.direct.call_over) = (None, None);
        self.direct.wants_mode = None;
        self.direct.is_returning = false;
        self.direct.notices.clear();
        self.direct.sandbox = None;
        self.direct.still_runs = None;
        (self.direct.now, self.direct._goes_on) = Default::default();
        self.work.blocked.clear();
        if let Some(id) = self.id.clone() {
            self.hub.update(cx, |hub, cx| hub.unlink(&id, cx));
        }
    }

    pub(super) fn let_go(&mut self, cx: &mut App) {
        self.diagrams.let_go(cx);
        let is_asleep = self.is_asleep(cx);
        let terminal = self.terminal.as_ref().filter(|_| self.agent.is_some());
        let typed = terminal.and_then(|terminal| {
            let terminal = terminal.read(cx);
            let stays = LIVES_ON.load(Ordering::Relaxed) && terminal.kept_id().is_some();
            terminal.unsent().filter(|_| !stays)
        });
        let typed = typed.filter(|typed| typed.is_plain).map(|typed| typed.text);
        let direct = &mut self.direct;
        let is_told = direct.link.is_some() || direct.taking.is_some() || typed.is_some();
        let Some(id) = self.id.clone().filter(|_| is_told || is_asleep) else {
            return;
        };
        let outgoing = std::mem::take(&mut direct.outgoing).into_iter();
        let unsent = outgoing
            .map(|(_, message)| message)
            .chain(direct.taking.take());
        self.hub.update(cx, |hub, cx| {
            hub.unlink(&id, cx);
            hub.wake_up(&id, cx);
            let draft = hub.state.drafts.get(&id).cloned();
            let texts = written(unsent.chain(hub.take_back(&id)));
            let texts = texts.into_iter().chain(draft).chain(typed);
            hub.keep_draft(&id, texts.collect::<Vec<_>>().join("\n\n"), cx);
        });
    }

    pub fn look(&mut self) {
        if self.is_linked() && !self.has_taken_over() {
            self.tell_agent(Command::Look);
        }
    }

    pub fn servers(&self) -> &[(String, String)] {
        &self.direct.servers
    }

    pub(super) fn tell_agent(&self, command: Command) {
        if let (Some(desk), Command::Seen { .. }) = (&self.direct.desk, &command) {
            return desk.tell(command);
        }
        if let Some(link) = &self.direct.link {
            link.connection.tell(command);
        }
    }

    pub(super) fn hear(
        &mut self,
        events: VecDeque<Event>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let turn = self.conversation.turn();
        let (mut is_saved, mut gives_back, mut has_ended) = (false, false, false);
        let was_waiting = self.direct.awaited(self.agent).is_some();
        let (mut refused, mut taken_comments) = (Vec::new(), Vec::new());
        for event in events {
            self.direct.now.hear(&event);
            match &event {
                Event::Ready => self.ready(cx),
                Event::Session(id) => {
                    self.direct.meant = Some(id.clone());
                    self.adopt_meant(cx);
                }
                Event::Saved => is_saved = true,
                Event::Called(called) => self.called(called, cx),
                Event::Ruled(is_ruled) => self.direct.is_ruled = *is_ruled,
                Event::Left(left) => {
                    self.direct.left = *left;
                    self.direct.still_runs = None;
                }
                Event::StillRuns(count) => self.direct.still_runs = Some(*count),
                Event::Fills(fills) => self.direct.fills.clone_from(fills),
                Event::Servers(servers) => self.direct.servers.clone_from(servers),
                Event::Taken(id) => {
                    let direct = &mut self.direct;
                    let taken = direct.outgoing.extract_if(.., |(sent, _)| sent == id);
                    let taken = taken.map(|(_, message)| (Instant::now(), message));
                    let taken = taken.collect::<Vec<_>>();
                    let comments = taken.iter().filter(|(_, message)| message.has_comments());
                    taken_comments.extend(comments.map(|(_, message)| message.clone()));
                    direct.asked.extend(taken);
                }
                Event::Refused(id) => refused.push(id.clone()),
                Event::Began => {
                    if self.read_to.is_none() && (!self.reading || self.transcript(cx).is_some()) {
                        self.conversation.forget();
                    }
                    self.direct.notices.retain(|(_, is_of_turn)| !is_of_turn);
                    self.direct.began = Some(now_ms());
                    self.direct.over = None;
                    self.direct._goes_on = None;
                    self.direct.forget_asked();
                    self.direct.latest = None;
                    self.direct.failed = None;
                    self.direct.left = None;
                    self.composer
                        .update(cx, |composer, cx| composer.propose(None, cx));
                    if !self.has_taken_over() {
                        self.direct.still_runs = None;
                    }
                    self.adopt_meant(cx);
                }
                Event::Suggested(words) => {
                    self.composer
                        .update(cx, |composer, cx| composer.propose(Some(words), cx));
                }
                Event::Over(ending) => {
                    is_saved = true;
                    gives_back = matches!(ending, Ending::Failed | Ending::Stopped);
                    let asked = self.direct.asked.pop().map(|(_, message)| message);
                    self.direct.failed_with = asked.filter(|_| self.direct.asked.is_empty());
                    self.direct.asked.clear();
                    let began = self.direct.began.take();
                    let result = self.conversation.last_reply();
                    let result = result.filter(|_| *ending == Ending::Done);
                    self.direct.latest = result.and_then(first_line);
                    self.direct.left = self.direct.left.filter(|_| *ending == Ending::Done);
                    if *ending == Ending::Refused {
                        (self.direct.over, self.direct.told) = (None, None);
                        continue;
                    }
                    if *ending == Ending::Failed {
                        self.direct
                            .failed
                            .get_or_insert_with(|| "Turn failed".to_owned());
                    }
                    self.direct.over = Some(Over {
                        at: Instant::now(),
                        ending: *ending,
                        took_ms: began.map_or(0, |began| now_ms().saturating_sub(began)),
                    });
                    self.look_for_glance();
                }
                Event::Status(status) => {
                    self.direct.status.take(status.clone());
                    if status.mode.is_some() {
                        self.follow_mode(cx);
                    }
                }
                Event::Offers(offers) => {
                    self.direct.offers.take(offers.clone());
                    self.show_offers(cx);
                }
                Event::Sees { key, surrounding } => {
                    self.tell_surrounding(key.clone(), surrounding.clone(), cx)
                }
                Event::Draws { key, said } => self.draw_board(key.clone(), said, cx),
                Event::Asks(asked) => {
                    if let Some(link) = &mut self.direct.link {
                        link.asks.push(asked.clone());
                    }
                }
                Event::Shown(asked) => {
                    if let Some(link) = &mut self.direct.link {
                        link.in_terminal.push(asked.clone());
                    }
                }
                Event::Blocked { id, why } => self.was_blocked(id, why),
                Event::Allowed(id) => self.was_allowed(id, cx),
                Event::Settled(key) => {
                    if let Some(link) = &mut self.direct.link {
                        link.asks.retain(|asked| asked.key != *key);
                        link.in_terminal.retain(|asked| asked.key != *key);
                    }
                }
                Event::Step(step) => {
                    let line = first_line(&step.line());
                    self.direct.latest = line.or(self.direct.latest.take());
                }
                Event::Plan(plan) => {
                    self.direct.plan = Some(plan.clone()).filter(|plan| !plan.is_empty());
                }
                Event::AsksInTerminal(asks) => {
                    self.direct.asks_in_terminal = *asks;
                    self.direct.plan = self.direct.plan.take().filter(|_| *asks);
                }
                Event::Waited(_) | Event::Rests => {
                    has_ended = true;
                    self.direct.left = self.direct.now.left().or(self.direct.left);
                }
                Event::Ended(id) => {
                    has_ended = true;
                    self.has_ended(id);
                    let left = self.direct.left.map(|left| left.saturating_sub(1));
                    self.direct.left = self.direct.now.left().or(left);
                    let running = self.direct.still_runs;
                    self.direct.still_runs = running.map(|count| count.saturating_sub(1));
                }
                Event::Applied(is_applied) => {
                    if !self.direct.picked.is_empty() {
                        self.direct.picked.remove(0);
                    }
                    if !is_applied {
                        self.unqueue(window, cx);
                    }
                }
                Event::Problem(problem) => {
                    self.direct.failed = Some(problem.clone()).filter(|said| !said.is_empty());
                }
                Event::Notice(words)
                    if self.direct.notices.iter().all(|(known, _)| known != words) =>
                {
                    let is_of_turn = self.direct.began.is_some();
                    self.direct.notices.push((words.clone(), is_of_turn));
                }
                Event::Sandbox(sandbox) => self.direct.sandbox = *sandbox,
                Event::Meets { key, until } => {
                    self.note_key(|noted| &mut noted.bridge, key, until, cx);
                }
                Event::Saves { path, until } => self.save_files(path.as_deref(), until, cx),
                Event::Gone(problem) => self.lost(problem.clone(), window, cx),
                _ => {}
            }
            self.conversation.hear(event);
        }
        if gives_back && self.has_taken_over() {
            self.give_back(window, cx);
        }
        let refused = self
            .direct
            .outgoing
            .extract_if(.., |(sent, _)| refused.contains(sent))
            .map(|(_, message)| message)
            .collect::<Vec<_>>();
        self.put_in_box(refused, window, cx);
        for message in &taken_comments {
            self.comments_went(message, cx);
        }
        let id = self.id.as_ref();
        let has_more = id.is_some_and(|id| self.hub.read(cx).waiting_for(id).next().is_some());
        if self.direct.is_returning && self.direct.began.is_none() && !has_more {
            self.leave(cx);
        }
        let has_waited = has_ended
            && was_waiting
            && self.direct.awaited(self.agent).is_none()
            && self
                .direct
                .over
                .is_some_and(|over| over.ending == Ending::Done);
        if has_waited {
            let goes_on = cx.background_executor().timer(GOES_ON_WITHIN);
            self.direct._goes_on = Some(after(goes_on, cx, |this, (), cx| {
                this.direct._goes_on = None;
                this.tell_hub(cx);
                cx.notify();
            }));
        }
        self.tell_hub(cx);
        self.show_asks(window, cx);
        self.read_question(cx);
        if self.part.is_none() {
            self.arrange();
            self.measure_from(turn);
        }
        if is_saved {
            if self.transcript(cx).is_none() {
                self.hub.read(cx).indexer.refresh();
            }
            if self.shown && self.reading {
                self.read_again(cx);
            }
        }
        self.follow(window, cx);
    }

    pub(super) fn hear_commands(&mut self, output: &[String], cx: &mut Context<Self>) {
        for event in output.iter().flat_map(|words| claude::command_said(words)) {
            match event {
                Event::Status(status) => self.direct.status.take(status),
                Event::Called(called) => self.called(&called, cx),
                _ => {}
            }
        }
    }

    fn save_files(&self, path: Option<&str>, until: &Until, cx: &mut Context<Self>) {
        let Some(folder) = &self.cwd else {
            return;
        };
        let path = wsl::joined(folder, path.unwrap_or_default());
        self.hub
            .update(cx, |_, cx| cx.emit(HubEvent::Save(path, until.clone())));
    }

    pub(super) fn tell_surrounding(&self, key: String, what: Surrounding, cx: &mut Context<Self>) {
        let (tab, hub) = (cx.entity(), self.hub.clone());
        cx.defer(move |cx| {
            if !matches!(
                what,
                Surrounding::Terminals(_) | Surrounding::Tabs | Surrounding::Problems(_)
            )
                && let Some(screen) = hub.read(cx).screen_of(&tab, cx).cloned()
            {
                screen.update(cx, move |workspace, window, cx| {
                    let told = workspace.serve(&tab, what, window, cx);
                    cx.spawn(async move |_, cx| {
                        let told = told.await;
                        tab.update(cx, |tab, _| {
                            tab.tell_agent(Command::Seen {
                                key,
                                seen: told.text,
                                picture: told.picture,
                            });
                        });
                    })
                    .detach();
                });
                return;
            }
            let screens = hub.read(cx).screens.all().iter();
            let seen = screens
                .filter_map(|screen| screen.workspace.upgrade())
                .find_map(|workspace| workspace.read(cx).seen_from(&tab, &what, cx));
            tab.read(cx).tell_agent(Command::Seen {
                key,
                seen: seen.unwrap_or_else(|| {
                    "The tab of this conversation is closed in Lattice, so nothing is open beside it".to_owned()
                }),
                picture: None,
            });
        });
    }

    fn ready(&mut self, cx: &mut Context<Self>) {
        if let Some(link) = &mut self.direct.link {
            link.is_ready = true;
            if !link.has_taken_over {
                self.direct.began = None;
            }
            (link.is_in_front, link.takes_forms, link.is_unsaved) = (false, false, false);
        }
        if !self.direct.picked.is_empty() {
            let picked = self.direct.with_picks(Status::default());
            self.direct.picked = vec![(now_ms(), picked.clone())];
            self.tell_agent(Command::Set(picked));
        }
        self.conversation.hear(Event::Refused(TAKING.to_owned()));
        let message = self.direct.taking.take();
        if let Some(message) = message.filter(|message| !message.is_empty()) {
            self.deliver(message, cx);
        }
    }

    pub(super) fn adopt_meant(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.direct.meant.clone() else {
            return;
        };
        if self.id.as_ref() == Some(&id)
            || self.id.is_none()
                && self.direct.began.is_none()
                && self.hub.read(cx).session(&id).is_none()
        {
            return;
        }
        let old = self.id.replace(id.clone());
        self.hub.update(cx, |hub, cx| {
            if let Some(old) = &old {
                hub.unlink(old, cx);
                hub.terminals.remove(old);
                hub.tabs.remove(old);
                hub.hand_on(old, &id);
                hub.carry_begun(old, &id);
                hub.save_state(cx);
            }
            hub.claimed.insert(id.clone());
            hub.indexer.refresh();
        });
        if let Some(old) = old.clone() {
            let hub = self.hub.clone();
            cx.defer(move |cx| {
                for tab in every_session(&hub, cx) {
                    if tab.read(cx).noted.opener.as_ref() == Some(&old) {
                        tab.update(cx, |tab, cx| {
                            tab.noted.opener = Some(id.clone());
                            tab.note_tab(cx);
                        });
                    }
                }
            });
        }
        self.keep_begun(cx);
        self.direct.told = None;
        if old.is_some() {
            self.direct.over = None;
            self.direct.left = None;
            self.direct.still_runs = None;
            (self.direct.now, self.direct._goes_on) = Default::default();
            self.direct.failed = None;
            self.start_over(cx);
        }
        if !self.composer.read(cx).is_empty(cx) {
            self.keep_draft(cx);
        }
        self.fetch_board(cx);
        self.offer(cx);
        cx.emit(SessionEvent::Changed);
    }

    pub(super) fn has_meant(&self) -> bool {
        self.direct.meant.is_some()
    }

    pub(super) fn tell_hub(&mut self, cx: &mut Context<Self>) {
        let (Some(id), Some(link)) = (self.id.clone(), &self.direct.link) else {
            return;
        };
        if !link.is_ready {
            return;
        }
        let over = self.direct.over;
        let awaited = self.direct.awaited(self.agent);
        let activity = match over {
            _ if !link.asks.is_empty() || self.direct.asks_in_terminal => Activity::NeedsYou,
            _ if self.direct.began.is_some() => Activity::Working,
            _ if awaited.is_some() => Activity::Waiting,
            Some(over) if over.ending == Ending::Done => Activity::Finished,
            Some(over) if over.ending == Ending::Failed => Activity::Failed,
            _ => Activity::Idle,
        };
        let plan = self.direct.plan.as_deref();
        let (needs, doing) = match (activity, link.asks.first().or(link.in_terminal.first())) {
            (Activity::NeedsYou, Some(asked)) => (Some(needs(asked)), about(asked)),
            (Activity::NeedsYou, None) => (
                Some(plan.map_or("needs you", |_| "wants plan approval")),
                plan.and_then(first_line),
            ),
            (Activity::Finished, _) => (Some(FINISHED), self.direct.latest.clone()),
            (Activity::Failed, _) => (Some("failed"), self.direct.failed.clone()),
            _ => (None, None),
        };
        let moment = Moment {
            activity,
            over: over.map(|over| over.at),
            needs,
            about: doing.clone().filter(|_| activity == Activity::NeedsYou),
        };
        let known = self.direct.told.as_ref();
        let known = known.filter(|(known, _)| *known == moment);
        let since_ms = known.map_or_else(now_ms, |(_, known)| known.since_ms);
        let now = &self.direct.now;
        let doing_now = match activity {
            Activity::NeedsYou => match link.asks.first().or(link.in_terminal.first()) {
                Some(asked) => wants(asked),
                None if plan.is_some() => Doing::Plan,
                None => Doing::InTerminal,
            },
            Activity::Waiting => awaited.unwrap_or(Doing::Waiting),
            Activity::Failed => now.trouble().cloned().unwrap_or(Doing::Failed(None)),
            Activity::Idle if over.is_some() => Doing::Stopped,
            activity => activity.into(),
        };
        let standing = match self.direct.began {
            Some(began) if activity == Activity::Working => now.at_work(began),
            _ => Standing::new(doing_now, since_ms),
        };
        let standing = Standing {
            took_ms: over.map(|over| over.took_ms),
            ..standing
        };
        let linked = Linked {
            tasks: self.conversation.tasks(),
            still_runs: self.still_runs(cx),
            standing: standing.clone(),
            ..known.map_or_else(
                || Linked {
                    activity,
                    since_ms,
                    has_taken_over: link.has_taken_over,
                    takes_words: self.asks_after_the_turn(),
                    needs,
                    doing,
                    tasks: (0, 0),
                    still_runs: false,
                    standing: standing.clone(),
                },
                |(_, linked)| linked.clone(),
            )
        };
        if known.is_none_or(|(_, known)| *known != linked) {
            self.direct.told = Some((moment, linked.clone()));
            self.hub.update(cx, |hub, cx| hub.link(&id, linked, cx));
        }
        let (now, started) = (self.settings_now(cx), &self.picks);
        let status = Status {
            model: now.model.or_else(|| started.model.clone()),
            effort: now.effort,
            speed: now.speed,
            mode: now.mode.or_else(|| started.permissions.clone()),
            ..Status::default()
        };
        self.hub
            .update(cx, |hub, cx| hub.know_settings(&id, status, cx));
    }

    pub(super) fn asks_after_the_turn(&self) -> bool {
        let link = self.direct.link.as_ref();
        self.direct.began.is_none()
            && link.is_some_and(|link| link.has_taken_over && !link.asks.is_empty())
    }

    pub(super) fn works(&self, cx: &App) -> bool {
        if self.is_linked() {
            return self.direct.began.is_some();
        }
        matches!(
            self.turn_state(cx).or(self.direct.seems),
            Some(Activity::Working | Activity::Stalled)
        )
    }

    pub(super) fn is_mid_turn(&self, cx: &App) -> bool {
        let told = self.live(cx).map(|session| session.activity);
        self.is_working || told.or(self.direct.seems) == Some(Activity::NeedsYou)
    }

    pub(super) fn be_in_front(&mut self, cx: &App) {
        let live = self.live(cx);
        let by_beacon = live.is_some_and(LiveSession::is_told_by_beacon);
        let mut cards = self.asks_here().iter();
        let is_looked_at = self.shown || cards.any(|(_, card)| card.read(cx).has_open_proposal(cx));
        let is_in_front = self.reading && is_looked_at && !by_beacon;
        let takes_forms = self.reading && self.shown && by_beacon;
        let is_unsaved = self.hub.read(cx).has_unsaved_files();
        let link = self.direct.link.as_mut();
        if let Some(link) = link.filter(|link| link.is_ready && !link.has_taken_over) {
            let mut news = Vec::new();
            if link.is_in_front != is_in_front {
                link.is_in_front = is_in_front;
                news.push(Command::Front(is_in_front));
            }
            if link.takes_forms != takes_forms {
                link.takes_forms = takes_forms;
                news.push(Command::FrontForForms(takes_forms));
            }
            if takes_forms {
                news.reverse();
            }
            for command in news {
                link.connection.tell(command);
            }
            if link.is_unsaved != is_unsaved {
                link.is_unsaved = is_unsaved;
                link.connection.tell(Command::Unsaved(is_unsaved));
            }
        }
    }

    fn show_asks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(link) = &mut self.direct.link else {
            return;
        };
        let asks = &link.asks;
        link.cards
            .retain(|(key, _)| asks.iter().any(|asked| asked.key == *key));
        let is_new = |asked: &&Asked| link.cards.iter().all(|(key, _)| *key != asked.key);
        let new = asks.iter().filter(is_new).cloned().collect::<Vec<_>>();
        let only = match &link.in_terminal[..] {
            [only] if only.kind == PermissionKind::Tool => Some(only.clone()),
            _ => None,
        };
        let shown = link.shown.take();
        let shown = match only {
            Some(only) if shown.as_ref().is_none_or(|(key, _)| *key != only.key) => {
                Some((only.key.clone(), self.card(only, true, window, cx)))
            }
            only => shown.filter(|_| only.is_some()),
        };
        let new = new
            .into_iter()
            .filter(|asked| !self.is_approved_in_terminal(asked));
        let new = new.map(|asked| {
            let card = self.card(asked.clone(), false, window, cx);
            cx.observe(&card, |this, _, cx| this.be_in_front(cx))
                .detach();
            (asked.key, card)
        });
        let new = new.collect::<Vec<_>>();
        if let Some(link) = &mut self.direct.link {
            link.shown = shown;
            link.cards.extend(new);
        }
        self.show_keys(cx);
    }

    fn card(
        &self,
        asked: Asked,
        is_only_shown: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<RequestCard> {
        let (tab, key) = (cx.weak_entity(), asked.key.clone());
        let answer = Rc::new(move |answer, cx: &mut App| {
            let (tab, key) = (tab.clone(), key.clone());
            cx.defer(move |cx| {
                tab.update(cx, |tab, cx| tab.answer(key, answer, cx)).ok();
            });
        });
        let agent = self.agent.unwrap_or(Agent::Claude);
        let session = self.id.clone().unwrap_or_default();
        let cwd = self.cwd.clone();
        let hub = self.hub.clone();
        cx.new(|cx| {
            let card = RequestCard::here(hub, asked, (agent, session, cwd), answer, window, cx);
            if is_only_shown {
                card.only_shown()
            } else {
                card
            }
        })
    }

    pub(super) fn show_keys(&self, cx: &mut Context<Self>) {
        show_keys(&self.asking(), self.keys(), cx);
    }

    pub(super) fn keys(&self) -> Option<Keys> {
        (self.reading && self.shown).then_some(WITH_ALT)
    }

    fn answer(&mut self, key: String, answer: Answer, cx: &mut Context<Self>) {
        let Some(link) = &mut self.direct.link else {
            return;
        };
        let Some(at) = link.asks.iter().position(|asked| asked.key == key) else {
            return;
        };
        let asked = link.asks.remove(at);
        link.cards.retain(|(known, _)| *known != key);
        link.in_terminal
            .retain(|other| (&other.tool, &other.input) != (&asked.tool, &asked.input));
        self.direct.asks_in_terminal &= !link.in_terminal.is_empty();
        self.show_keys(cx);
        let (window, composer) = (self.window, self.composer.clone());
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, cx| {
                    composer.update(cx, |composer, cx| composer.focus(window, cx));
                })
                .ok();
        });
        self.tell_agent(Command::Answer { key, answer });
        self.tell_hub(cx);
        cx.notify();
    }

    fn lost(&mut self, problem: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(link) = &mut self.direct.link else {
            return;
        };
        let began = self.direct.began.take();
        if !link.has_taken_over {
            link.asks.clear();
            link.in_terminal.clear();
            link.is_ready = false;
            self.work.blocked.clear();
            self.direct.over = None;
            (self.direct.now, self.direct._goes_on) = Default::default();
            self.direct.status = Status::default();
            (self.direct.fills, self.direct.servers) = Default::default();
            self.direct.left = self.direct.left.filter(|_| self.is_asleep(cx));
            self.direct.told = None;
            self.direct.asks_in_terminal = false;
            self.direct.plan = None;
            if let Some(id) = self.id.clone() {
                self.hub.update(cx, |hub, cx| hub.unlink(&id, cx));
            }
            let outgoing = &mut self.direct.outgoing;
            let comments = outgoing.extract_if(.., |(_, message)| message.is_comment());
            let comments = comments.map(|(_, message)| message).collect();
            return self.put_in_box(comments, window, cx);
        }
        if began.is_some() {
            self.direct.over = Some(Over {
                at: Instant::now(),
                ending: match problem {
                    Some(_) if !link.is_leaving => Ending::Failed,
                    _ => Ending::Stopped,
                },
                took_ms: 0,
            });
        }
        let is_leaving = link.is_leaving;
        let returns = is_leaving || link.is_ready || self.direct.had_terminal;
        if returns {
            self.keep_settings(cx);
        }
        self.disconnect(cx);
        if let Some(problem) = problem.filter(|_| !is_leaving) {
            let agent = self.agent.map_or("The agent", Agent::name);
            self.direct.failed = Some(if returns {
                format!("{agent} is back in its terminal. {problem}")
            } else {
                problem
            });
        }
        let is_unsent = !self.direct.outgoing.is_empty();
        self.give_back(window, cx);
        self.conversation.finish();
        if returns {
            self.proven(window, cx, Self::launch);
        }
        if self.terminal.is_some() {
            self.reading = !is_leaving || is_unsent;
            self.awaits = None;
            self.focus(window, cx);
        }
        cx.emit(SessionEvent::Changed);
    }

    pub(super) fn give_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.conversation.hear(Event::Refused(TAKING.to_owned()));
        let mut unsent = self.conversation.unsent();
        unsent.retain(|text| self.prompt.as_ref() != Some(text));
        self.arrange();
        let outgoing = std::mem::take(&mut self.direct.outgoing).into_iter();
        let outgoing = outgoing.map(|(_, message)| message).collect::<Vec<_>>();
        let typed = unsent
            .into_iter()
            .filter(|text| outgoing.iter().all(|message| message.shown() != *text))
            .map(|text| Message::new(text, Vec::new()))
            .collect::<Vec<_>>();
        let taking = self.direct.taking.take();
        let held = self.take_held(cx);
        let unsent = typed.into_iter().chain(outgoing).chain(taking).chain(held);
        self.put_in_box(unsent.collect(), window, cx);
    }

    fn take_held(&self, cx: &mut Context<Self>) -> Vec<Message> {
        let id = self.id.as_ref();
        id.map(|id| self.hub.update(cx, |hub, _| hub.take_back(id)))
            .unwrap_or_default()
    }

    pub(super) fn put_in_box(
        &self,
        messages: Vec<Message>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let messages = messages.into_iter().flat_map(Message::apart);
        let messages = messages.filter(|message| !is_ours(&message.text));
        let messages = messages.filter_map(|message| self.back_on_its_card(message, cx));
        let messages = messages.collect::<Vec<_>>();
        if messages.iter().all(Message::is_empty) {
            return;
        }
        self.composer
            .update(cx, |composer, cx| composer.give_back(messages, window, cx));
    }

    pub(super) fn on_their_way(&self) -> impl Iterator<Item = &Message> {
        let outgoing = self.direct.outgoing.iter().map(|(_, message)| message);
        outgoing.chain(&self.direct.taking)
    }

    pub(super) fn hand_over(&mut self, message: Message) {
        let is_plain = !message.shown().starts_with(['/', '!']);
        let answers = message.comments().into_iter();
        let answers = answers.filter(|about| about.on.answer.is_some()).count();
        let is_apart = self.direct.began.is_none() && is_plain && answers < 2;
        let about = is_apart.then(|| message.on_cards());
        let text = match about {
            Some(_) => message.shown(),
            None => message.whole(),
        };
        let id = self.show_sent(message.shown());
        self.direct.outgoing.push((id.clone(), message));
        self.tell_agent(Command::Comment { id, text, about });
    }

    pub(super) fn show_said(&mut self, message: &Message) {
        if self.direct.link.is_none() && self.agent == Some(Agent::Claude) {
            return;
        }
        self.direct.forget_asked();
        match self.direct.began {
            Some(_) => self.direct.asked.clear(),
            None if self.direct.link.is_none() => {}
            None => self.direct.asked.push((Instant::now(), message.clone())),
        }
        let text = message.shown();
        if message.about.is_none() && text.starts_with('/') || text.is_empty() {
            return;
        }
        self.show_sent(text);
    }

    pub(super) fn show_sent(&mut self, text: String) -> String {
        self.direct.sent += 1;
        self.direct.said_at = Some(Instant::now());
        let key = format!("said-{}", self.direct.sent);
        self.conversation.say(key.clone(), text);
        self.arrange();
        key
    }

    pub(super) fn keep_unsent(&mut self, message: Message) {
        let key = self.show_sent(message.shown());
        self.direct.outgoing.push((key, message));
    }

    pub(super) fn next_unsent(&mut self) -> Option<(Message, bool)> {
        if self.direct.outgoing.is_empty() {
            return None;
        }
        let (key, message) = self.direct.outgoing.remove(0);
        self.conversation.hear(Event::Refused(key));
        self.arrange();
        Some((message, self.direct.outgoing.is_empty()))
    }

    pub(super) fn deliver(&mut self, message: Message, cx: &mut Context<Self>) {
        self.direct.sent += 1;
        self.direct.began.get_or_insert_with(now_ms);
        let id = format!("said-{}", self.direct.sent);
        self.show_on_its_way(id.clone(), &message);
        let is_inside =
            self.agent == Some(Agent::Codex) && self.cwd.as_deref().and_then(wsl::split).is_some();
        let pictures = message.pictures.iter();
        let pictures = pictures.map(|path| match is_inside {
            true => wsl::inside(path).into(),
            false => path.clone(),
        });
        self.tell_agent(Command::Send {
            id: id.clone(),
            text: message.whole(),
            pictures: pictures.collect(),
        });
        self.direct.outgoing.push((id, message));
        cx.notify();
    }

    fn show_on_its_way(&mut self, key: String, message: &Message) {
        let shown = message.shown();
        if !shown.is_empty() && !message.is_command() {
            self.conversation.say(key, shown);
            self.arrange();
        }
        self.list.set_follow_mode(FollowMode::Tail);
    }

    pub(super) fn receive(
        &mut self,
        message: Message,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.direct.is_moving() {
            self.direct.outgoing.push((String::new(), message));
        } else if self.has_taken_over() {
            self.deliver(message, cx);
        } else if message.is_comment() {
            self.receive_comment(message, window, cx);
        } else if let Some(terminal) = self.terminal.clone().filter(|_| !self.reading) {
            let has_draft = terminal.read(cx).unsent().is_some();
            let typed = if has_draft || !self.direct.picked.is_empty() {
                Err("Message returned to conversation. Terminal has unsent text or doesn't support selected settings".to_owned())
            } else {
                type_into(&terminal, &message, cx)
            };
            match typed {
                Ok(()) => self.show_said(&message),
                Err(problem) => {
                    self.take_back(message, window, cx);
                    self.hub.fail(problem, cx);
                }
            }
        } else if self.is_clear(true, cx) || self.direct.notice == message.accepts {
            self.take_draft(window, cx);
            self.take_over(message, window, cx);
        } else {
            self.take_back(message, window, cx);
        }
    }

    fn usual_mode(&self, cx: &App) -> Option<String> {
        let agent = self.agent.filter(|agent| *agent == Agent::Antigravity)?;
        let usual = self.hub.read(cx).settings.agent_args.get(agent.key())?;
        options::mode_of(agent, usual)
            .filter(|_| self.terminal.is_none() && !self.direct.had_terminal)
    }

    fn take_back(&self, message: Message, window: &mut Window, cx: &mut Context<Self>) {
        let held = self.take_held(cx);
        self.put_in_box([message].into_iter().chain(held).collect(), window, cx);
    }

    fn serve(&self, cx: &App) -> Result<(Launch, Status), String> {
        let session = self.record(cx).ok_or("Session history not read yet")?;
        let known = self.known(cx);
        let is_unchecked = known.mode.as_deref() == Some("skip");
        let hub = self.hub.read(cx);
        let launch = launch::serve(session, is_unchecked, &hub.settings, &hub.paths.home)?;
        Ok((launch, known))
    }

    fn served(&self, cx: &App) -> Served {
        let is_unchecked = self.mode(cx).as_deref() == Some("skip");
        let given = &self.hub.read(cx).settings.agent_args;
        let given = given.get(Agent::Antigravity.key()).cloned();
        (self.id.clone(), self.cwd.clone(), is_unchecked, given)
    }

    pub(super) fn get_ahead(&mut self, cx: &mut Context<Self>) {
        if self.agent != Some(Agent::Antigravity) || self.has_taken_over() {
            return;
        }
        let is_writing = self.reading && self.shown && !self.composer.read(cx).is_empty(cx);
        if !is_writing || !self.can_take_over(cx) {
            self.direct.ahead = None;
            return;
        }
        if self.direct.ahead.is_none() && self.terminal.is_none() && self.needs_proof(cx) {
            return self.get_ahead_once_proven(cx);
        }
        let serves = self.served(cx);
        let ahead = self.direct.ahead.take();
        let connection = match ahead.filter(|ahead| ahead.serves == serves) {
            Some(ahead) => ahead.connection,
            None => self.serve(cx).ok().and_then(|(launch, known)| {
                let id = self.id.clone().unwrap_or_default();
                let place = self.cwd.clone().unwrap_or_default();
                let antigravity = Antigravity::new(id, wsl::shown(&place), known);
                rpc::connect(launch, antigravity.ahead()).ok()
            }),
        };
        let ends = cx.background_executor().timer(STAYS_AHEAD);
        self.direct.ahead = Some(Ahead {
            connection,
            serves,
            _ends: after(ends, cx, |this, (), _| this.direct.ahead = None),
        });
    }

    fn take_ahead(&mut self, cx: &App) -> Option<Connection> {
        let ahead = self.direct.ahead.take()?;
        let connection = ahead
            .connection
            .filter(|_| ahead.serves == self.served(cx))?;
        let mut told = connection.told.empty().into_iter();
        let has_ended = told.any(|event| matches!(event, Event::Gone(_)));
        (!has_ended).then_some(connection)
    }

    fn join(
        &mut self,
        mut launch: Launch,
        known: Status,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let id = self.id.clone().unwrap_or_default();
        let place = self.cwd.clone().unwrap_or_default();
        self.let_playwright_in(&mut launch, cx);
        let offer = self.offer_tools(&mut launch, cx);
        let is_unchecked = known.mode.as_deref() == Some("skip");
        let (agent, connected) = match self.agent {
            Some(Agent::Codex) => {
                let home = match wsl::split(&place) {
                    Some((distro, _)) => wsl::home_of(&distro).map(|(_, home)| home),
                    None => Some(self.hub.read(cx).paths.home.clone()),
                };
                let prompts = accounts::codex_home(&home.unwrap_or_default()).join("prompts");
                let codex = Codex::new(id, place, prompts);
                (Agent::Codex, rpc::connect(launch, codex))
            }
            _ => {
                let servers = offer.iter().map(Offer::for_acp).collect();
                let about = offer.map(|_| {
                    let data = &self.hub.read(cx).paths.data;
                    board::introduced(data, &id)
                });
                let about = about.unwrap_or_default();
                let connected = match self.take_ahead(cx) {
                    Some(connection) => {
                        connection.tell(Command::Join {
                            servers,
                            about,
                            known,
                        });
                        Ok(connection)
                    }
                    None => {
                        let antigravity = Antigravity::new(id, wsl::shown(&place), known);
                        rpc::connect(launch, antigravity.with(servers, about))
                    }
                };
                (Agent::Antigravity, connected)
            }
        };
        let connection =
            connected.map_err(|error| format!("Couldn't start {}: {error}", agent.name()))?;
        self.direct.is_unchecked = is_unchecked;
        self.work.since_ms = now_ms();
        self.connect(connection, true, window, cx);
        Ok(())
    }

    pub(super) fn take_over(
        &mut self,
        message: Message,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.terminal.is_none() && self.needs_proof(cx) {
            return self.once_asked(window, cx, |this, is_free, window, cx| match is_free {
                true => this.take_over(message, window, cx),
                false => this.put_in_box(vec![message], window, cx),
            });
        }
        self.learn_from_terminal(cx);
        self.direct.notice = None;
        if let Err(problem) = self.serve(cx) {
            self.direct.failed = Some(problem);
            self.direct.taking = Some(message);
            return self.give_back(window, cx);
        }
        self.is_up(window, cx);
        let runs = self.is_running(cx);
        let terminal = self.terminal.take();
        self._terminal = None;
        if let Some(terminal) = &terminal {
            terminal.update(cx, |terminal, cx| terminal.stop(cx));
        }
        self.direct.had_terminal |= terminal.is_some();
        let terminal = terminal.filter(|_| runs);
        let pid = terminal.and_then(|terminal| terminal.read(cx).pid());
        self.direct.ending = pid.or(self.direct.ending);
        self.direct.failed = None;
        self.show_on_its_way(TAKING.to_owned(), &message);
        self.direct.taking = Some(message);
        if let Some(id) = &self.id {
            let linked = Linked {
                activity: Activity::Working,
                since_ms: now_ms(),
                has_taken_over: true,
                takes_words: false,
                needs: None,
                doing: None,
                tasks: (0, 0),
                still_runs: false,
                standing: Standing::new(self.direct.moves(self.agent), now_ms()),
            };
            self.hub.update(cx, |hub, cx| hub.link(id, linked, cx));
        }
        self.wait_to_move(cx);
        cx.emit(SessionEvent::Changed);
        cx.notify();
    }

    fn wait_to_move(&mut self, cx: &mut Context<Self>) {
        let pid = self.direct.ending;
        let saved = self.transcript(cx);
        let saved = saved.filter(|(agent, ..)| *agent == Agent::Codex);
        let answers = saved.as_ref().and_then(|(agent, ..)| {
            let (launch, _) = self.serve(cx).ok()?;
            let hub = self.hub.read(cx);
            hub.answers(*agent, self.cwd.as_deref()?, &launch)
        });
        self.direct._taking = Some(cx.spawn(async move |this, cx| {
            let since = Instant::now();
            while pid.is_some_and(is_running) && since.elapsed() < ENDS_WITHIN {
                cx.background_executor().timer(LOOKS_AGAIN).await;
            }
            let last_set = cx.background_spawn(async move {
                if let Some(answers) = answers {
                    answers.save();
                }
                codex::set_ms(&saved?.1)
            });
            let set_ms = last_set.await;
            let Ok(window) = this.read_with(cx, |this, _| this.window) else {
                return;
            };
            cx.update_window(window, |_, window, cx| {
                this.update(cx, |this, cx| {
                    this.direct.changed_in_terminal(set_ms);
                    this.move_in(window, cx);
                })
            })
            .ok();
        }));
    }

    pub(super) fn go_on_moving(&mut self, cx: &mut Context<Self>) {
        if self.direct.taking.is_some() && self.direct.link.is_none() {
            self.wait_to_move(cx);
        }
    }

    fn move_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let agent = self.agent.map_or("The agent", Agent::name);
        let has_stayed = self.direct.is_ending();
        let joined = if has_stayed {
            Err(format!(
                "{agent} is still running in the terminal. Wait a moment and try switching again"
            ))
        } else {
            self.direct.ending = None;
            self.serve(cx)
                .and_then(|(launch, known)| self.join(launch, known, window, cx))
        };
        let Err(problem) = joined else {
            return;
        };
        if self.direct.had_terminal {
            self.keep_settings(cx);
        }
        self.disconnect(cx);
        self.direct.failed = Some(problem);
        self.give_back(window, cx);
        if !has_stayed && self.direct.had_terminal {
            self.proven(window, cx, Self::launch);
        }
        self.reading = true;
        self.awaits = None;
        cx.emit(SessionEvent::Changed);
    }

    pub(super) fn waits_for_its_end(&mut self, cx: &mut Context<Self>) -> bool {
        let is_ending = self.direct.is_ending();
        if is_ending {
            let agent = self.agent.map_or("The agent", Agent::name);
            self.direct.failed = Some(format!(
                "{agent} is still closing in its terminal. Try again shortly"
            ));
            cx.notify();
        }
        is_ending
    }

    pub(super) fn go_back(&mut self, cx: &mut Context<Self>) {
        if self.direct.taking.is_some() || self.direct.began.is_some() {
            self.direct.is_returning = !self.direct.is_returning;
            cx.notify();
        } else {
            self.leave(cx);
        }
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        self.direct.is_returning = false;
        if let Some(link) = &mut self.direct.link {
            link.is_leaving = true;
            link.connection.tell(Command::End);
        }
        cx.notify();
    }

    pub(super) fn settle_turn(&mut self) {
        let over = self.direct.over.map(|over| over.at);
        let is_over = over.is_none_or(|at| at.elapsed() >= SAVED_WITHIN);
        if !is_over || self.is_working || !self.conversation.is_live() {
            return;
        }
        self.conversation.finish();
        let is_on_its_way = self.direct.said_at.is_some_and(|said| {
            said.elapsed() < TAKEN_WITHIN && over.is_none_or(|over| said > over)
        });
        if !self.has_taken_over() && !is_on_its_way && self.direct.outgoing.is_empty() {
            self.conversation.unsent();
        }
    }

    pub(super) fn unqueue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let held = self.take_held(cx);
        self.put_in_box(held, window, cx);
    }

    pub(super) fn stop_turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.unqueue(window, cx);
        if let Some(message) = self.direct.taking.as_mut().map(std::mem::take) {
            self.conversation.hear(Event::Refused(TAKING.to_owned()));
            self.arrange();
            return self.put_in_box(vec![message], window, cx);
        }
        if self.is_linked() {
            return self.tell_agent(Command::Stop);
        }
        if let Some(id) = &self.id {
            self.hub.update(cx, |hub, cx| {
                if let Err(problem) = hub.interrupt(id, cx) {
                    hub.fail(problem, cx);
                }
            });
        }
    }

    pub(super) fn pick_mode(&mut self, mode: String, cx: &mut Context<Self>) {
        cx.notify();
        let is_fixed = self.agent == Some(Agent::Antigravity) && self.direct.link.is_some();
        if is_fixed && (mode == "skip") != self.direct.is_unchecked {
            self.direct.failed = Some("Change Skip all checks in the terminal".to_owned());
        } else if self.agent != Some(Agent::Claude) {
            self.pick(Status {
                mode: Some(mode),
                ..Status::default()
            });
        } else if self.direct.status.mode.as_ref() != Some(&mode) {
            self.direct.wants_mode = Some((mode, 0, Instant::now()));
            self.step_mode(cx);
        }
    }

    fn pick(&mut self, picked: Status) {
        if self.has_taken_over() && self.is_linked() {
            self.tell_agent(Command::Set(picked.clone()));
        }
        self.direct.picked.push((now_ms(), picked));
    }

    pub(super) fn keep_settings(&mut self, cx: &App) {
        self.direct.returns_with = Some(self.settings_now(cx));
    }

    fn settings_now(&self, cx: &App) -> Status {
        let now = self.direct.now();
        Status {
            mode: now
                .mode
                .clone()
                .or_else(|| self.mode(cx).filter(|mode| mode != "skip")),
            ..now
        }
    }

    pub(super) fn known(&self, cx: &App) -> Status {
        let (live, record) = (self.live(cx), self.record(cx));
        let now = self.direct.now();
        let mut picked = self.direct.picked.iter();
        let has_new_model = picked.any(|(_, picked)| picked.model.is_some());
        Status {
            model: now
                .model
                .or_else(|| live?.model.clone())
                .or_else(|| record?.tally.model.clone())
                .or_else(|| record?.model.clone()),
            effort: now.effort.or_else(|| {
                let effort = record?.tally.effort.clone();
                effort.filter(|_| !has_new_model)
            }),
            mode: self.mode(cx),
            ..Status::default()
        }
    }

    pub(in crate::ui) fn mode(&self, cx: &App) -> Option<String> {
        let known = self.direct.now().mode;
        known
            .or_else(|| self.usual_mode(cx))
            .or_else(|| self.record(cx)?.tally.mode.clone())
    }

    pub(super) fn next_mode(&mut self, cx: &mut Context<Self>) {
        let agent = match self.agent {
            Some(Agent::Claude) => {
                self.direct.wants_mode = None;
                return self.step_mode(cx);
            }
            Some(agent) => agent,
            None => return,
        };
        let modes = match &self.direct.offers.modes {
            Some(modes) => modes.iter().map(|mode| mode.key.clone()).collect(),
            None => options::modes(agent)
                .iter()
                .map(|mode| mode.key.to_owned())
                .collect::<Vec<_>>(),
        };
        let now = self.mode(cx);
        let at = modes.iter().position(|mode| Some(mode) == now.as_ref());
        let next = modes
            .iter()
            .cycle()
            .skip(at.map_or(0, |at| at + 1))
            .take(modes.len())
            .find(|mode| *mode != "skip");
        if let Some(mode) = next.cloned() {
            self.pick_mode(mode, cx);
        }
    }

    fn step_mode(&mut self, cx: &mut Context<Self>) {
        let Some(terminal) = &self.terminal else {
            return;
        };
        if terminal.read(cx).has_prompt() {
            return terminal.read(cx).write(NEXT_MODE);
        }
        self.direct.wants_mode = None;
        self.hub.fail(
            "Finish the current step in the Claude Code terminal first",
            cx,
        );
    }

    fn follow_mode(&mut self, cx: &mut Context<Self>) {
        let Some((wanted, tried, since)) = self.direct.wants_mode.take() else {
            return;
        };
        if self.direct.status.mode.as_ref() == Some(&wanted) || since.elapsed() > MODE_TURNS_WITHIN
        {
            return;
        }
        if tried == MODES_TRIED {
            return self
                .hub
                .fail("Not available in this Claude Code session", cx);
        }
        self.direct.wants_mode = Some((wanted, tried + 1, Instant::now()));
        self.step_mode(cx);
    }

    pub(super) fn pick_model(
        &mut self,
        model: Option<String>,
        effort: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        if self.agent == Some(Agent::Claude) {
            if let Some(model) = model {
                self.type_command(format!("/model {model}"), window, cx);
            }
            match effort {
                Some(effort) if effort == ULTRACODE => {
                    let is_on = self.direct.status.ultracode == Some(true);
                    let word = if is_on { "off" } else { "on" };
                    self.type_command(format!("/effort {effort} {word}"), window, cx);
                }
                Some(effort) if self.type_command(format!("/effort {effort}"), window, cx) => {
                    self.direct.status.effort = Some(effort);
                }
                _ => {}
            }
        } else {
            self.pick(Status {
                model,
                effort,
                ..Status::default()
            });
        }
    }

    pub(super) fn pick_speed(
        &mut self,
        speed: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        if self.agent == Some(Agent::Claude) {
            let word = if speed.is_empty() { "off" } else { "on" };
            self.type_command(format!("/fast {word}"), window, cx);
        } else {
            self.pick(Status {
                speed: Some(speed),
                ..Status::default()
            });
        }
    }

    pub(super) fn type_command(
        &mut self,
        command: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let message = Message::new(command, Vec::new());
        if self.is_coming_up() {
            self.keep_unsent(message);
            return true;
        }
        if !self.look_before(false, window, cx) {
            return false;
        }
        let told = match (&self.id, &self.terminal) {
            (Some(id), _) => {
                let hub = self.hub.clone();
                hub.update(cx, |hub, cx| hub.send_to(id, message, cx))
                    .map(drop)
            }
            (None, Some(terminal)) => type_into(terminal, &message, cx),
            _ => return false,
        };
        if let Err(problem) = &told {
            self.hub.fail(problem.clone(), cx);
        }
        told.is_ok()
    }

    pub(super) fn look_before(
        &mut self,
        takes_over: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let is_typing = |id: &String| self.hub.read(cx).is_typing(id, cx);
        if self.id.as_ref().is_some_and(is_typing) {
            return true;
        }
        let is_clear = self.is_clear(takes_over, cx);
        if !takes_over {
            self.take_draft(window, cx);
        }
        is_clear
    }

    pub(super) fn take_draft(&self, window: &mut Window, cx: &mut Context<Self>) {
        let terminal = self.terminal.as_ref();
        let left = terminal
            .and_then(|terminal| terminal.update(cx, |terminal, cx| terminal.take_unsent(cx)));
        if let Some(left) = left {
            cx.defer_in(window, move |this, window, cx| {
                this.put_in_box(vec![Message::new(left, Vec::new())], window, cx);
            });
        }
    }

    pub(super) fn is_clear(&mut self, takes_over: bool, cx: &mut Context<Self>) -> bool {
        let Some(terminal) = self.terminal.clone() else {
            return true;
        };
        let unsent = terminal.read(cx).unsent();
        self.direct.notice = if unsent.is_some_and(|unsent| !unsent.is_plain) {
            Some(if takes_over {
                Notice::Lost
            } else {
                Notice::Unsent
            })
        } else if takes_over
            && self.agent == Some(Agent::Codex)
            && terminal
                .read(cx)
                .last_lines(12)
                .contains("background terminal")
        {
            Some(Notice::Background)
        } else {
            None
        };
        cx.notify();
        self.direct.notice.is_none()
    }
}

#[cfg(test)]
pub(in crate::ui) mod tests {
    use super::*;
    use crate::agents::steps::Step;
    use crate::direct::{Answer, Awaited, Wait};
    use crate::mailbox::{Mailbox, locked};
    use crate::ui::HubEvent;
    use crate::ui::asker::About;
    use crate::ui::changes::{ChangesTab, What};
    use crate::ui::composer::{Adding, Beside};
    use crate::ui::remarks::{At, Remark};
    use crate::ui::requests::tests::{choose_always, chooses, proposal_on, shows_what_it_asks};
    use crate::ui::saying::tests::{echoing, live};
    use crate::ui::session::READ_OUT_FOR;
    use crate::ui::session::entries::Row;
    use crate::ui::session::tests::Told;
    use gpui_kit::{Empty, TestAppContext};
    use serde_json::json;
    use std::prelude::v1::test;
    use std::sync::{Arc, Mutex};

    pub struct Wire {
        told: Mailbox<Event>,
        pub commands: Arc<Mutex<Vec<Command>>>,
        pub tab: Entity<SessionTab>,
    }

    impl Wire {
        pub fn new(told: &mut Told, terminal: Option<Entity<Terminal>>) -> Self {
            let mailbox = Mailbox::new();
            let commands = Arc::<Mutex<Vec<_>>>::default();
            let (hub, heard) = (told.hub.clone(), commands.clone());
            let connection = Connection::new(mailbox.clone(), move |command| {
                locked(&heard).push(command);
            });
            let tab = told.cx.update(|window, cx| {
                cx.new(|cx| {
                    let mut tab = SessionTab::past(hub, "gate".to_owned(), window, cx);
                    let has_taken_over = terminal.is_none();
                    if has_taken_over {
                        tab.agent = Some(Agent::Codex);
                    }
                    tab.terminal = terminal;
                    tab.offer(cx);
                    tab.show(true, window, cx);
                    tab.connect(connection, has_taken_over, window, cx);
                    tab
                })
            });
            told.show(&tab);
            Self {
                told: mailbox,
                commands,
                tab,
            }
        }

        pub fn say(&self, told: &mut Told, events: impl IntoIterator<Item = Event>) {
            for event in events {
                self.told.send(event);
            }
            told.cx.executor().advance_clock(TOGETHER);
            told.cx.run_until_parked();
        }

        pub fn send(&self, told: &mut Told, text: &str) {
            told.cx.update(|window, cx| {
                self.tab.update(cx, |tab, cx| {
                    tab.composer
                        .update(cx, |composer, cx| composer.write(text, window, cx));
                    tab.send(false, window, cx);
                });
            });
            told.cx.run_until_parked();
        }

        pub fn press(&self, told: &mut Told, keys: &str) -> String {
            told.cx.update(|window, cx| {
                let composer = self.tab.read(cx).composer.clone();
                composer.update(cx, |composer, cx| composer.focus(window, cx));
            });
            told.cx.simulate_keystrokes(keys);
            self.written(told)
        }

        pub fn sent(&self) -> Vec<String> {
            let commands = locked(&self.commands);
            let sent = commands.iter().filter_map(|command| match command {
                Command::Send { text, .. } => Some(text.clone()),
                _ => None,
            });
            sent.collect()
        }

        pub fn written(&self, told: &mut Told) -> String {
            self.tab
                .read_with(told.cx, |tab, cx| tab.composer.read(cx).text(cx))
        }

        pub fn looked(&self) -> usize {
            let commands = locked(&self.commands);
            let looks = commands.iter();
            looks.filter(|command| **command == Command::Look).count()
        }

        fn activity(&self, told: &mut Told) -> Option<Activity> {
            told.hub
                .read_with(told.cx, |hub, _| Some(hub.live_session("gate")?.activity))
        }
    }

    #[gpui_kit::test]
    fn what_goes_along_with_a_message_is_sent_and_comes_back(cx: &mut TestAppContext) {
        let mut told = Told::new("goes-along", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        let gate = PathBuf::from("gate.rs");
        let beside = Beside {
            about: About::file(&gate, None),
            path: gate.clone(),
        };
        let long = "The hinge is bent\n".repeat(40);
        told.cx.update(|window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(long.clone()));
            wire.tab.update(cx, |tab, cx| {
                tab.sit_beside(Some(beside), cx);
                tab.composer.update(cx, |composer, cx| {
                    let copied = cx.read_from_clipboard().unwrap();
                    assert!(composer.paste(&copied, window, cx));
                    let short = ClipboardItem::new_string("Mend".to_owned());
                    assert!(!composer.paste(&short, window, cx));
                    composer.write("Mend", window, cx);
                });
                let place = || Adding::Place(gate.clone(), Some((4, 9)));
                tab.reading = false;
                assert!(tab.add(place(), window, cx).is_err());
                tab.reading = true;
                assert!(tab.add(place(), window, cx).is_ok());
            });
        });
        assert_eq!(wire.written(&mut told), "Mend gate.rs:4-9 ");
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| tab.send(false, window, cx));
        });
        told.cx.run_until_parked();
        assert_eq!(
            wire.sent(),
            [format!(
                "<open_file>\nOpen beside this conversation: gate.rs.\n</open_file>\n\n\
                 <pasted_content from=\"Pasted text, 40 lines\">\n{long}\n</pasted_content>\n\n\
                 Mend gate.rs:4-9"
            )]
        );
        let is_empty = |told: &mut Told| {
            wire.tab
                .read_with(told.cx, |tab, cx| tab.message(cx).is_empty())
        };
        assert!(is_empty(&mut told));
        let refused = Event::Refused("said-1".to_owned());
        wire.say(&mut told, [refused, Event::Over(Ending::Failed)]);
        assert_eq!(wire.written(&mut told), "Mend gate.rs:4-9");
        assert!(!is_empty(&mut told));
        let pieces = wire
            .tab
            .read_with(told.cx, |tab, cx| tab.message(cx).pieces);
        assert_eq!(pieces[0].text, long);
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn a_terminal_is_told_what_is_open_beside_it(cx: &mut TestAppContext) {
        let mut told = Told::new("told-beside", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        wire.say(&mut told, [Event::Ready]);
        let sit = |told: &mut Told, name: Option<&str>| {
            let beside = name.map(PathBuf::from).map(|path| Beside {
                about: About::file(&path, None),
                path,
            });
            wire.tab
                .update(told.cx, |tab, cx| tab.sit_beside(beside, cx));
            told.cx.run_until_parked();
            let commands = locked(&wire.commands);
            let told = commands.iter().filter_map(|command| match command {
                Command::Beside(words) => Some(words.clone()),
                _ => None,
            });
            told.collect::<Vec<_>>()
        };
        let gate = "<open_file>\nOpen beside this conversation: gate.rs.\n</open_file>";
        let gate = Some(gate.to_owned());
        assert_eq!(sit(&mut told, Some("gate.rs")), std::slice::from_ref(&gate));
        assert_eq!(sit(&mut told, Some("gate.rs")), std::slice::from_ref(&gate));
        assert_eq!(sit(&mut told, None), [gate, None]);
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal));
        told.end();
    }

    #[gpui_kit::test]
    fn what_the_agent_proposes_waits_in_the_empty_box(cx: &mut TestAppContext) {
        let mut told = Told::new("proposes", cx);
        let wire = Wire::new(&mut told, None);
        let proposed = || Event::Suggested("Oil the hinge too\n".to_owned());
        wire.say(&mut told, [Event::Ready, proposed()]);
        assert_eq!(wire.written(&mut told), "");
        assert_eq!(wire.press(&mut told, "tab"), "Oil the hinge too");
        assert_eq!(wire.press(&mut told, "ctrl-a backspace"), "");
        assert_eq!(wire.press(&mut told, "tab"), "");
        wire.say(&mut told, [proposed()]);
        assert_eq!(wire.press(&mut told, "p backspace"), "");
        assert_eq!(wire.press(&mut told, "tab"), "");
        wire.say(&mut told, [proposed(), Event::Began]);
        assert_eq!(wire.press(&mut told, "tab"), "");
        wire.say(&mut told, [Event::Over(Ending::Failed), proposed()]);
        wire.say(&mut told, [Event::Session("other".to_owned())]);
        assert_eq!(wire.press(&mut told, "tab"), "");
        let failed = |tab: &SessionTab, _: &App| tab.direct.failed.clone();
        assert_eq!(wire.tab.read_with(told.cx, failed), None);
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn enter_adds_a_line_when_ctrl_enter_sends(cx: &mut TestAppContext) {
        let mut told = Told::new("which-key", cx);
        told.hub
            .update(told.cx, |hub, _| hub.settings.ctrl_enter_sends = true);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        assert_eq!(wire.press(&mut told, "o i l enter i t"), "oil\nit");
        assert!(wire.sent().is_empty());
        assert_eq!(wire.press(&mut told, "ctrl-enter"), "");
        assert_eq!(wire.sent(), ["oil\nit"]);
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn an_answer_is_read_out_once_its_turn_is_over(cx: &mut TestAppContext) {
        let mut told = Told::new("read-out", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        wire.send(&mut told, "Oil the hinge");
        let reply = Event::Text {
            at: "a".to_owned(),
            piece: "It opens again.".to_owned(),
        };
        let taken = Event::Taken("said-1".to_owned());
        wire.say(&mut told, [Event::Began, taken, reply]);
        let read_out = |told: &mut Told| {
            wire.tab
                .read_with(told.cx, |tab, cx| tab.read_out(cx).clone())
        };
        assert_eq!(read_out(&mut told), "");
        wire.say(&mut told, [Event::Over(Ending::Done)]);
        assert_eq!(read_out(&mut told), "It opens again.");
        wire.tab.update(told.cx, |tab, _| {
            tab.rested = Some(Instant::now() - READ_OUT_FOR)
        });
        assert_eq!(read_out(&mut told), "");
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn a_session_that_moved_here_is_talked_to_one_turn_at_a_time(cx: &mut TestAppContext) {
        let mut told = Told::new("moved-here", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        assert_eq!(wire.activity(&mut told), Some(Activity::Idle));
        wire.send(&mut told, "Oil the hinge");
        assert_eq!(wire.sent(), ["Oil the hinge"]);
        assert_eq!(wire.written(&mut told), "");
        let taken = Event::Taken("said-1".to_owned());
        wire.say(&mut told, [Event::Began, taken]);
        assert_eq!(wire.activity(&mut told), Some(Activity::Working));

        wire.tab
            .update(told.cx, |tab, cx| tab.pick_mode("read-only".to_owned(), cx));
        wire.send(&mut told, "Paint the post");
        assert_eq!(wire.sent().len(), 1);
        wire.say(&mut told, [Event::Applied(false)]);
        assert_eq!(wire.written(&mut told), "Paint the post");
        wire.tab.update(told.cx, |tab, cx| {
            assert_eq!(tab.direct.now().mode, None);
            tab.pick_mode("read-only".to_owned(), cx);
            assert_eq!(tab.direct.now().mode.as_deref(), Some("read-only"));
        });
        wire.send(&mut told, "Paint the post");
        wire.say(&mut told, [Event::Applied(true)]);
        wire.tab
            .read_with(told.cx, |tab, _| assert!(tab.direct.picked.is_empty()));
        wire.say(&mut told, [Event::Over(Ending::Done)]);
        assert_eq!(wire.sent(), ["Oil the hinge", "Paint the post"]);

        wire.send(&mut told, "Close the gate");
        let trouble = Event::Problem("The model is busy".to_owned());
        wire.say(&mut told, [trouble, Event::Over(Ending::Failed)]);
        assert_eq!(wire.sent().len(), 2);
        assert_eq!(wire.written(&mut told), "Paint the post\n\nClose the gate");
        wire.tab.read_with(told.cx, |tab, _| {
            assert_eq!(tab.direct.failed.as_deref(), Some("The model is busy"));
        });

        wire.send(&mut told, "Close the gate");
        assert_eq!(wire.sent().len(), 3);
        let turn = |told: &mut Told| {
            told.cx
                .update(|window, cx| wire.tab.update(cx, |tab, cx| tab.turn(window, cx)));
        };
        turn(&mut told);
        assert!(!locked(&wire.commands).contains(&Command::End));
        wire.say(&mut told, [Event::Began, Event::Over(Ending::Done)]);
        assert!(locked(&wire.commands).contains(&Command::End));
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn a_terminal_with_a_bridge_asks_in_its_conversation(cx: &mut TestAppContext) {
        let mut told = Told::new("bridged", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        told.hub.clone().update(told.cx, |hub, _| {
            hub.live.sessions = vec![live("gate", Activity::Working, 1)];
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        let asked = asks_to_run("7");
        told.cx
            .update(|window, cx| wire.tab.update(cx, |tab, cx| tab.focus(window, cx)));
        wire.say(
            &mut told,
            [
                Event::Session("gate".to_owned()),
                Event::Ready,
                Event::Began,
                Event::Text {
                    at: "a".to_owned(),
                    piece: "Let me look".to_owned(),
                },
                Event::Asks(asked),
            ],
        );
        assert_eq!(locked(&wire.commands)[..], [Command::Front(true)]);
        assert_eq!(wire.activity(&mut told), Some(Activity::NeedsYou));
        wire.tab.read_with(told.cx, |tab, _| {
            assert!(tab.is_working);
            assert_eq!(tab.asks_here().len(), 1);
        });
        std::thread::sleep(Duration::from_millis(450));
        told.cx.simulate_keystrokes("alt-y");
        told.cx.run_until_parked();
        let allowed = Command::Answer {
            key: "7".to_owned(),
            answer: Answer::Allow,
        };
        assert_eq!(locked(&wire.commands).last(), Some(&allowed));
        wire.say(&mut told, [Event::Settled("7".to_owned())]);
        assert_eq!(wire.activity(&mut told), Some(Activity::Working));
        wire.tab
            .read_with(told.cx, |tab, _| assert!(tab.asks_here().is_empty()));

        let options = [json!({"label": "Green"}), json!({"label": "Red"})];
        let question = Asked {
            key: "8".to_owned(),
            kind: PermissionKind::Question,
            tool: "AskUserQuestion".to_owned(),
            input: json!({"questions": [{"question": "Which paint?", "options": options}]}),
            changes: Vec::new(),
            why: None,
            plan: None,
            lasting: Vec::new(),
            offers: serde_json::Value::Null,
            kept: None,
            helper: None,
        };
        wire.say(&mut told, [Event::Asks(question)]);
        std::thread::sleep(Duration::from_millis(450));
        told.cx.simulate_keystrokes("alt-y alt-1 alt-2 alt-y");
        told.cx.run_until_parked();
        let given = json!({"Which paint?": "Red"}).as_object().cloned();
        let answered = Command::Answer {
            key: "8".to_owned(),
            answer: Answer::Answers(given.unwrap()),
        };
        assert_eq!(locked(&wire.commands)[2..], [answered]);
        wire.say(&mut told, [Event::Settled("8".to_owned())]);

        wire.say(&mut told, [Event::Over(Ending::Done), Event::Gone(None)]);
        wire.tab.read_with(told.cx, |tab, cx| {
            assert!(!tab.is_linked() && tab.is_running(cx));
        });
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal));
        told.end();
    }

    #[gpui_kit::test]
    fn a_live_view_that_breaks_off_forgets_what_it_showed_and_comes_back(cx: &mut TestAppContext) {
        let mut told = Told::new("broken-off", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        let status = Status {
            model: Some("opus".to_owned()),
            ..Status::default()
        };
        let events = [Event::Ready, Event::Began, Event::Status(status.clone())];
        wire.say(&mut told, events.clone());
        wire.say(&mut told, [Event::Gone(None)]);
        wire.tab.read_with(told.cx, |tab, _| {
            assert!(!tab.is_linked() && tab.direct.over.is_none());
            assert_eq!(tab.direct.status, Status::default());
        });
        wire.say(&mut told, events);
        wire.tab.read_with(told.cx, |tab, _| {
            assert!(tab.is_linked() && tab.is_working);
            assert_eq!(tab.direct.status, status);
        });
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal));
        told.end();
    }

    #[gpui_kit::test]
    fn a_session_that_starts_over_shows_nothing_of_the_one_before(cx: &mut TestAppContext) {
        let mut told = Told::new("cleared", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        let is = |id: &str| [Event::Session(id.to_owned()), Event::Ready];
        let answer = [
            Event::Began,
            Event::Text {
                at: "a".to_owned(),
                piece: "It opens again".to_owned(),
            },
            Event::Over(Ending::Done),
        ];
        wire.say(&mut told, is("gate").into_iter().chain(answer));
        wire.tab.read_with(told.cx, |tab, _| {
            assert!(!tab.said().entries.is_empty() && tab.direct.over.is_some());
        });
        wire.say(&mut told, is("plum"));
        wire.tab.read_with(told.cx, |tab, cx| {
            assert_eq!(tab.id.as_deref(), Some("plum"));
            assert!(tab.said().entries.is_empty() && tab.direct.over.is_none());
            let hub = tab.hub.read(cx);
            assert!(hub.terminal_of("plum", cx).is_some());
            assert!(hub.terminal_of("gate", cx).is_none());
        });

        wire.say(&mut told, [Event::Began, Event::Over(Ending::Stopped)]);
        wire.tab.update(told.cx, |tab, cx| {
            assert!(tab.direct.over.is_some());
            tab.learn_from_launch(&terminal, cx);
            assert!(tab.direct.over.is_none());
        });
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal));
        told.end();
    }

    #[gpui_kit::test]
    fn a_message_beside_an_open_plan_is_sent_at_once(cx: &mut TestAppContext) {
        let mut told = Told::new("beside-a-plan", cx);
        let wire = Wire::new(&mut told, None);
        let plan = Asked {
            kind: PermissionKind::Plan,
            plan: Some("1. Oil the hinge".to_owned()),
            ..asks_to_run("plan")
        };
        let trouble = |problem: &str| Event::Problem(problem.to_owned());
        wire.say(
            &mut told,
            [
                Event::Ready,
                Event::Began,
                trouble("Reconnecting... 1/5"),
                trouble(""),
                Event::Over(Ending::Done),
                Event::Asks(plan),
            ],
        );
        wire.tab
            .read_with(told.cx, |tab, _| assert!(tab.direct.failed.is_none()));
        assert_eq!(wire.activity(&mut told), Some(Activity::NeedsYou));
        wire.send(&mut told, "Paint it too");
        assert_eq!(wire.sent(), ["Paint it too"]);
        wire.send(&mut told, "Then the post");
        assert_eq!(wire.sent().len(), 1);
        let settled = Event::Settled("plan".to_owned());
        wire.say(&mut told, [settled, Event::Began]);
        assert_eq!(wire.activity(&mut told), Some(Activity::Working));
        wire.say(&mut told, [Event::Asks(asks_to_run("1"))]);
        assert_eq!(wire.activity(&mut told), Some(Activity::NeedsYou));
        assert_eq!(wire.sent().len(), 1);
        wire.say(
            &mut told,
            [Event::Settled("1".to_owned()), Event::Over(Ending::Done)],
        );
        assert_eq!(wire.sent(), ["Paint it too", "Then the post"]);
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn the_cost_a_session_tells_wins_over_the_saved_one(cx: &mut TestAppContext) {
        let mut told = Told::new("cost", cx);
        let wire = Wire::new(&mut told, None);
        told.hub.clone().update(told.cx, |hub, _| {
            hub.index.sessions[0].tally.cost = Some(1.5);
        });
        for (tells, shows) in [(None, 1.5), (Some(0.), 1.5), (Some(2.), 2.)] {
            wire.tab.update(told.cx, |tab, cx| {
                tab.direct.status.cost = tells;
                assert_eq!(tab.cost(cx), Some(shows));
            });
        }
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn the_header_tells_what_a_turn_does_and_then_what_came_of_it(cx: &mut TestAppContext) {
        let mut told = Told::new("progress", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        let header = |told: &mut Told, activity| {
            told.hub.clone().update(told.cx, |hub, cx| {
                hub.live.sessions = vec![live("gate", activity, now_ms())];
                cx.notify();
            });
            told.cx.run_until_parked();
            wire.tab.update(told.cx, |tab, cx| {
                tab.reading = false;
                tab.tick(cx);
                (
                    tab.standing(cx).line(now_ms() + 125_000).text(),
                    tab.progress(cx),
                    tab._ticking.is_some(),
                )
            })
        };
        let began = |told: &mut Told| {
            wire.say(told, [Event::Began]);
            wire.tab.update(told.cx, |tab, _| {
                tab.direct.began = Some(now_ms() - 125_000);
            });
        };
        wire.say(&mut told, [Event::Session("gate".to_owned()), Event::Ready]);
        began(&mut told);
        let step = Step::new("1", "Bash", &json!({"command": "cargo test"}));
        wire.say(&mut told, [Event::Step(step)]);
        let (state, now, is_ticking) = header(&mut told, Activity::Working);
        assert_eq!(state, "Running cargo test · 2m");
        assert_eq!(now.as_deref(), Some("Bash: cargo test"));
        assert!(is_ticking);

        let reply = Event::Text {
            at: "a".to_owned(),
            piece: "\nThe `gate` opens again.\nIt was the hinge.".to_owned(),
        };
        wire.say(&mut told, [reply, Event::Over(Ending::Done)]);
        let (state, result, is_ticking) = header(&mut told, Activity::Idle);
        assert_eq!(state, "Finished · 2m 5s");
        assert_eq!(result.as_deref(), Some("The gate opens again."));
        assert!(!is_ticking);

        began(&mut told);
        wire.say(&mut told, [Event::Over(Ending::Stopped)]);
        let (state, result, _) = header(&mut told, Activity::Idle);
        assert_eq!(state, "Stopped by you · 2m 5s");
        assert_eq!(result, None);

        began(&mut told);
        header(&mut told, Activity::Working);
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| {
                tab.show(false, window, cx);
                assert!(tab._ticking.is_none());
            });
        });
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal));
        told.end();
    }

    #[gpui_kit::test]
    fn a_turn_that_left_work_waits_for_it_and_finishes_when_it_does_not_go_on(
        cx: &mut TestAppContext,
    ) {
        let mut told = Told::new("work-left", cx);
        let wire = Wire::new(&mut told, None);
        let hub = told.hub.clone();
        let shown = |told: &mut Told| {
            let words = wire
                .tab
                .read_with(told.cx, |tab, cx| tab.standing(cx).doing.words().text());
            (wire.activity(told).unwrap(), words)
        };
        let waits = |names: &[&str]| {
            let waits = names.iter().enumerate().map(|(at, name)| Wait {
                id: at.to_string(),
                what: Awaited::Command((*name).to_owned()),
            });
            Event::Waits(waits.collect())
        };
        let over = || Event::Over(Ending::Done);
        wire.say(
            &mut told,
            [
                Event::Session("gate".to_owned()),
                Event::Ready,
                Event::Began,
            ],
        );
        let left = Event::Left(Some(2));
        wire.say(
            &mut told,
            [left, waits(&["npm test", "npm run lint"]), over()],
        );
        let two = (Activity::Waiting, "Waiting for 2 commands".to_owned());
        assert_eq!(shown(&mut told), two);
        hub.read_with(told.cx, |hub, _| {
            let session = hub.live_session("gate").unwrap();
            assert_eq!(crate::alerts::alerting(session), None);
        });
        wire.say(&mut told, [Event::Waited("1".to_owned())]);
        let one = (Activity::Waiting, "Waiting for npm test".to_owned());
        assert_eq!(shown(&mut told), one);
        wire.say(&mut told, [Event::Waited("0".to_owned())]);
        assert_eq!(shown(&mut told).0, Activity::Waiting);
        told.cx.executor().advance_clock(GOES_ON_WITHIN);
        told.cx.run_until_parked();
        let finished = (Activity::Finished, "Finished".to_owned());
        assert_eq!(shown(&mut told), finished);

        wire.say(&mut told, [Event::Began, waits(&["npm test"]), over()]);
        wire.say(&mut told, [Event::Waited("0".to_owned()), Event::Began]);
        assert_eq!(shown(&mut told).0, Activity::Working);
        wire.say(
            &mut told,
            [waits(&["npm test"]), Event::Over(Ending::Stopped)],
        );
        let stopped = (Activity::Idle, "Stopped by you".to_owned());
        assert_eq!(shown(&mut told), stopped);
        drop((wire, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn the_time_counts_from_what_it_does_now_and_not_from_the_turn(cx: &mut TestAppContext) {
        let mut told = Told::new("own-time", cx);
        let wire = Wire::new(&mut told, None);
        wire.tab.update(told.cx, |tab, _| tab.id = None);
        wire.say(&mut told, [Event::Ready, Event::Began]);
        let began = now_ms() - 60_000;
        wire.tab
            .update(told.cx, |tab, _| tab.direct.began = Some(began));
        let writes = Event::Text {
            at: "a".to_owned(),
            piece: "The gate opens again.".to_owned(),
        };
        wire.say(&mut told, [writes]);
        wire.tab.read_with(told.cx, |tab, cx| {
            let standing = tab.standing(cx);
            assert_eq!(standing.doing, Doing::Writing);
            assert!(standing.since_ms >= began + 60_000);
        });
        wire.say(&mut told, [Event::Session("gate".to_owned())]);
        told.hub.read_with(told.cx, |hub, _| {
            let standing = &hub.links["gate"].standing;
            assert_eq!(standing.doing, Doing::Writing);
            assert!(standing.since_ms >= began + 60_000);
        });
        drop(wire);
        told.end();
    }

    fn asks_to_run(key: &str) -> Asked {
        Asked {
            key: key.to_owned(),
            kind: PermissionKind::Tool,
            tool: "Bash".to_owned(),
            input: json!({"command": "cargo test"}),
            changes: Vec::new(),
            why: None,
            plan: None,
            lasting: Vec::new(),
            offers: serde_json::Value::Null,
            kept: None,
            helper: None,
        }
    }

    #[gpui_kit::test]
    fn a_request_leaves_room_for_the_box_and_keeps_its_buttons(cx: &mut TestAppContext) {
        let mut told = Told::new("low-pane", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready, Event::Began]);
        let sizes = [(716., 300.), (716., 344.), (1316., 344.), (716., 1400.)];
        let lines = [1, 200];
        let cases = sizes
            .into_iter()
            .flat_map(|size| lines.map(|count| (size, count)));
        for (at, ((width, height), count)) in cases.enumerate() {
            let what = format!("{width}x{height}, {count}");
            told.cx.simulate_resize(size(px(width), px(height)));
            let mut asked = asks_to_run(&at.to_string());
            asked.why = Some("The tests have to pass first".to_owned());
            asked.input = json!({"command": "cargo test\n".repeat(count)});
            wire.say(&mut told, [Event::Asks(asked)]);
            let is_box = |y: f32, told: &mut Told| {
                let at = point(px(width / 2.), px(y));
                wire.tab
                    .read_with(told.cx, |tab, cx| tab.composer.read(cx).is_at(at))
            };
            let mut rows = (0..height as u32).map(|y| y as f32);
            let top = rows.find(|&y| is_box(y, &mut told)).expect(&what);
            let end = rows.find(|&y| !is_box(y, &mut told)).expect(&what);
            assert!(
                end - top > 70. && end + 24. <= height,
                "{what}: {top} {end}"
            );
            let card = wire
                .tab
                .read_with(told.cx, |tab, _| tab.asks_here()[0].1.clone());
            for chooses in [false, true, false] {
                told.cx.update(|_, cx| choose_always(&card, chooses, cx));
                told.cx.run_until_parked();
                let is_seen = told.cx.update(|_, cx| shows_what_it_asks(&card, cx));
                assert!(is_seen, "{what}, {chooses}");
            }
            locked(&wire.commands).clear();
            std::thread::sleep(Duration::from_millis(450));
            let mut answers = |up: &i32| {
                let at = point(px(40.), px(top - *up as f32));
                told.cx.simulate_click(at, Modifiers::none());
                told.cx.run_until_parked();
                let commands = locked(&wire.commands);
                let mut commands = commands.iter();
                commands.any(|command| matches!(command, Command::Answer { .. }))
            };
            assert!((1..90).step_by(6).any(|up| answers(&up)), "{what}");
            wire.say(&mut told, [Event::Settled(at.to_string())]);
        }
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn escape_in_the_message_box_closes_the_list_of_what_to_always_allow(cx: &mut TestAppContext) {
        let mut told = Told::new("escape-choosing", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready, Event::Began]);
        wire.say(&mut told, [Event::Asks(asks_to_run("1"))]);
        let card = wire
            .tab
            .read_with(told.cx, |tab, _| tab.asks_here()[0].1.clone());
        told.cx.update(|_, cx| choose_always(&card, true, cx));
        assert_eq!(wire.press(&mut told, "o i l escape"), "oil");
        assert!(!told.cx.update(|_, cx| chooses(&card, cx)));
        drop((wire, card));
        told.end();
    }

    #[gpui_kit::test]
    fn what_only_the_terminal_can_answer_is_shown_as_it_is(cx: &mut TestAppContext) {
        let mut told = Told::new("only-shown", cx);
        let settings = told.hub.read_with(told.cx, |hub, _| hub.settings.clone());
        let terminal = told
            .cx
            .update(|_, cx| Terminal::open(echoing(), &settings, cx).unwrap());
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        let shown = |told: &Told, key: &str| {
            wire.tab.read_with(told.cx, |tab, cx| {
                let link = tab.direct.link.as_ref().unwrap();
                let key = Some(key).filter(|key| !key.is_empty());
                assert_eq!(link.shown.as_ref().map(|(key, _)| key.as_str()), key);
                assert_eq!(tab.asks_in_terminal(cx), link.cards.is_empty());
            });
        };
        let waits = || Event::AsksInTerminal(true);
        wire.say(&mut told, [Event::Ready, Event::Began, waits()]);
        shown(&told, "");
        wire.say(&mut told, [Event::Shown(asks_to_run("a"))]);
        shown(&told, "a");
        wire.say(&mut told, [Event::Shown(asks_to_run("b"))]);
        shown(&told, "");
        wire.say(&mut told, [Event::Settled("a".to_owned())]);
        shown(&told, "b");
        wire.tab.update(told.cx, |tab, _| {
            assert!(tab.shown_from_terminal().is_some());
            for (command, is_it) in [("cargo test", true), ("cargo test --release", false)] {
                tab.direct.question = Some(Question {
                    text: format!("Bash command\n\n{command}\n\nDo you want to proceed?"),
                    choices: Vec::new(),
                    marked: 0,
                });
                assert_eq!(tab.shown_from_terminal().is_some(), is_it);
            }
            tab.direct.question = None;
        });
        wire.say(&mut told, [Event::Asks(asks_to_run("1"))]);
        shown(&told, "b");
        wire.tab.update(told.cx, |tab, cx| {
            tab.answer("1".to_owned(), Answer::Allow, cx);
            assert!(!tab.asks_in_terminal(cx) && !tab.direct.asks_in_terminal);
        });
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal));
        told.end();
    }

    #[gpui_kit::test]
    fn what_was_blocked_gets_one_more_try(cx: &mut TestAppContext) {
        let mut told = Told::new("once-more", cx);
        let wire = Wire::new(&mut told, None);
        let step = |id: &str, command: &str| {
            Event::Step(Step::new(id, "Bash", &json!({"command": command})))
        };
        let (seen, step) = (step("c0", "git status"), step("c1", "git push --force"));
        let blocked = Event::Blocked {
            id: "c1".to_owned(),
            why: "It pushes by force".to_owned(),
        };
        let events = [Event::Ready, Event::Began, seen, step, blocked];
        wire.say(&mut told, events);
        wire.say(&mut told, [Event::Over(Ending::Done)]);
        let [steps, step, sent] = wire.tab.update(told.cx, |tab, _| {
            assert_eq!(tab.work.blocked["c1"], "It pushes by force");
            let [.., Row::Steps(from, to), Row::Entry(at)] = tab.rows[..] else {
                panic!("the blocked step is hidden");
            };
            assert_eq!((to - from, to - at), (2, 1));
            let folded = tab.rows.clone();
            tab.opened.insert(tab.keys[from].clone());
            tab.arrange();
            let opened = [Row::Steps(from, to), Row::Entry(from), Row::Entry(at)];
            assert!(tab.rows.ends_with(&opened));
            tab.opened.clear();
            tab.arrange();
            assert_eq!(tab.rows, folded);
            tab.allow_once_more("c1");
            [Row::Steps(from, to), Row::Entry(at), Row::Entry(to)]
        });
        let words =
            "Try “Bash: git push --force” once more, exactly as it was. I allow it this time.";
        let retry = Command::Retry {
            id: "c1".to_owned(),
            words: words.to_owned(),
        };
        assert!(locked(&wire.commands).contains(&retry));
        let allowed = || Event::Allowed("c1".to_owned());
        let refused = Event::Problem("It could not be allowed: too late".to_owned());
        for (id, event) in [("gate", refused), ("elsewhere", allowed())] {
            wire.tab
                .update(told.cx, |tab, _| tab.id = Some(id.to_owned()));
            wire.say(&mut told, [event]);
            assert_eq!(wire.sent().len(), 0);
            wire.tab.update(told.cx, |tab, _| {
                assert_eq!(tab.rows.last(), Some(&step));
                assert!(tab.work.blocked.contains_key("c1"));
                tab.id = Some("gate".to_owned());
            });
        }
        wire.say(&mut told, [allowed(), allowed()]);
        wire.tab.read_with(told.cx, |tab, _| {
            assert!(tab.rows.ends_with(&[steps, sent]));
            assert!(tab.work.blocked.is_empty());
        });
        assert_eq!(wire.sent(), [words]);
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn an_organisations_rule_is_known_until_the_session_moves_on(cx: &mut TestAppContext) {
        let mut told = Told::new("ruled", cx);
        let wire = Wire::new(&mut told, None);
        let step = Step::new("c1", "Bash", &json!({"command": "git push --force"}));
        let blocked = Event::Blocked {
            id: "c1".to_owned(),
            why: "Destructive".to_owned(),
        };
        wire.say(&mut told, [Event::Ready, Event::Began, Event::Step(step)]);
        wire.say(&mut told, [Event::Ruled(true), blocked]);
        wire.tab.update(told.cx, |tab, cx| {
            assert!(tab.is_ruled() && tab.work.blocked.contains_key("c1"));
            tab.hear_commands(&["Fast mode ON".to_owned()], cx);
            assert_eq!(tab.direct.status.speed.as_deref(), Some("on"));
            tab.called(&crate::direct::call::Called::Calling, cx);
            tab.hear_commands(&["Muted the microphone.".to_owned()], cx);
            assert!(tab.is_watched(cx) && tab.is_on_call());
            tab.hear_commands(&["Ended the call.".to_owned()], cx);
            assert!(!tab.is_on_call());
            tab.direct.move_on();
            assert!(!tab.is_ruled());
        });
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn one_more_try_names_the_whole_command(cx: &mut TestAppContext) {
        let mut told = Told::new("whole-command", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready, Event::Began]);
        let commands = ["oak", "elm"].map(|wood| format!("cd shed\n  saw {wood}"));
        for (id, command) in commands.iter().enumerate() {
            let id = id.to_string();
            let step = Step::new(&id, "Bash", &json!({"command": command}));
            let why = String::new();
            wire.say(&mut told, [Event::Step(step), Event::Blocked { id, why }]);
        }
        wire.tab.update(told.cx, |tab, _| {
            for id in ["0", "1"] {
                tab.allow_once_more(id);
            }
        });
        let tries = ["oak", "elm"].map(|wood| {
            format!(
                "Try “Bash: cd shed saw {wood}” once more, exactly as it was. I allow it this time."
            )
        });
        let told_agent = locked(&wire.commands).clone();
        let told_agent = told_agent.iter().filter_map(|command| match command {
            Command::Retry { words, .. } => Some(words),
            _ => None,
        });
        assert!(told_agent.eq(&tries));
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn what_runs_in_one_session_is_not_told_of_the_next(cx: &mut TestAppContext) {
        let mut told = Told::new("not-of-the-next", cx);
        let wire = Wire::new(&mut told, None);
        let closing_stops =
            |told: &mut Told| wire.tab.read_with(told.cx, |tab, cx| tab.closing_stops(cx));
        wire.say(&mut told, [Event::Ready, Event::Began]);
        assert_eq!(
            closing_stops(&mut told),
            Some("The agent is still working.")
        );
        wire.say(&mut told, [Event::StillRuns(1), Event::Over(Ending::Done)]);
        assert_eq!(
            closing_stops(&mut told),
            Some("A task the agent started is still running.")
        );
        wire.say(&mut told, [Event::Session("other".to_owned())]);
        assert_eq!(closing_stops(&mut told), None);
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn a_background_command_of_codex_is_stopped_by_its_step(cx: &mut TestAppContext) {
        let mut told = Told::new("by-its-step", cx);
        let wire = Wire::new(&mut told, None);
        let step = Step::new("c1", "Bash", &json!({"command": "npm run dev"}));
        let running = vec![("c1".to_owned(), "7".to_owned())];
        let events = [Event::Ready, Event::Began, Event::Step(step)];
        wire.say(&mut told, events);
        wire.say(&mut told, [Event::Background(running)]);
        wire.tab.update(told.cx, |tab, _| {
            let step = tab.conversation.steps().next().unwrap();
            assert_eq!(step.background().unwrap().id, "7");
            assert_eq!(tab.task_of(step).as_deref(), Some("c1"));
            tab.agent = Some(Agent::Claude);
            let step = tab.conversation.steps().next().unwrap();
            assert_eq!(tab.task_of(step).as_deref(), Some("7"));
        });
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn what_a_session_needs_is_told_outside_it_with_its_tab_open_or_closed(
        cx: &mut TestAppContext,
    ) {
        let mut told = Told::new("told-outside", cx);
        let settings = told.hub.read_with(told.cx, |hub, _| hub.settings.clone());
        let terminal = told
            .cx
            .update(|_, cx| Terminal::open(echoing(), &settings, cx).unwrap());
        let ask = |kind: PermissionKind, input: serde_json::Value, plan: Option<&str>| {
            Event::Asks(Asked {
                kind,
                input,
                plan: plan.map(str::to_owned),
                ..asks_to_run("1")
            })
        };
        let options = [json!({"label": "Green"}), json!({"label": "Red"})];
        let asked = json!({"questions": [{"question": "Which paint?", "options": options}]});
        let over = |ending: Ending| vec![Event::Over(ending)];
        let cases = [
            (
                vec![Event::Asks(asks_to_run("1"))],
                Some(("needs permission", "Bash: cargo test")),
            ),
            (vec![Event::Settled("1".to_owned())], None),
            (
                vec![ask(PermissionKind::Question, asked, None)],
                Some(("has a question", "Which paint?")),
            ),
            (vec![Event::Settled("1".to_owned())], None),
            (
                vec![ask(
                    PermissionKind::Plan,
                    json!({}),
                    Some("# Oil the hinge"),
                )],
                Some(("wants plan approval", "Oil the hinge")),
            ),
            (vec![Event::Settled("1".to_owned())], None),
            (over(Ending::Stopped), None),
            (vec![Event::Began], None),
            (
                [
                    vec![Event::Wrote {
                        at: "a".to_owned(),
                        text: Some("The gate is green".to_owned()),
                        on_the_way: false,
                    }],
                    over(Ending::Done),
                ]
                .concat(),
                Some((FINISHED, "The gate is green")),
            ),
            (vec![Event::Began], None),
            (
                [
                    vec![Event::Problem("No paint left".to_owned())],
                    over(Ending::Failed),
                ]
                .concat(),
                Some(("failed", "No paint left")),
            ),
            (vec![Event::Began], None),
        ];
        for terminal in [None, Some(terminal.clone())] {
            told.hub.clone().update(told.cx, |hub, _| {
                hub.live.sessions = vec![live("gate", Activity::Working, 1)];
            });
            let wire = Wire::new(&mut told, terminal);
            wire.say(&mut told, [Event::Ready, Event::Began]);
            for is_closed in [false, true] {
                if is_closed {
                    let view = wire.tab.clone();
                    told.cx.update(|window, cx| {
                        view.update(cx, |tab, cx| tab.show(false, window, cx));
                    });
                    told.hub.clone().update(told.cx, |hub, _| {
                        hub.without_tab.insert("gate".to_owned(), view);
                    });
                    let nothing = told.cx.update(|_, cx| cx.new(|_| Empty));
                    told.show(&nothing);
                }
                for (events, needs) in cases.clone() {
                    wire.say(&mut told, events);
                    let known = told.hub.read_with(told.cx, |hub, _| {
                        let here = hub.live_session("gate")?.lattice.clone()?;
                        Some((here.needs?, here.about.unwrap_or_default()))
                    });
                    let known = known
                        .as_ref()
                        .map(|(needs, about)| (*needs, about.as_str()));
                    assert_eq!(known, needs, "closed: {is_closed}");
                }
            }
            wire.say(&mut told, [Event::Over(Ending::Done)]);
            let needs = |told: &mut Told| {
                told.hub.read_with(told.cx, |hub, _| {
                    hub.live_session("gate")?.lattice.as_ref()?.needs
                })
            };
            assert_eq!(needs(&mut told), Some(FINISHED));
            told.hub
                .clone()
                .update(told.cx, |hub, cx| hub.saw("gate", cx));
            told.cx.run_until_parked();
            assert_eq!(needs(&mut told), None);
            told.hub.clone().update(told.cx, |hub, cx| {
                hub.without_tab.clear();
                hub.unlink("gate", cx);
            });
        }
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop(terminal);
        told.end();
    }

    #[gpui_kit::test]
    fn a_new_session_is_listed_as_soon_as_its_file_is_known(cx: &mut TestAppContext) {
        let mut told = Told::new("listed", cx);
        let index = told
            .hub
            .clone()
            .update(told.cx, |hub, _| std::mem::take(&mut hub.index));
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready, Event::Began]);
        let activity = |told: &mut Told| {
            told.hub.read_with(told.cx, |hub, _| {
                hub.live_session("gate").map(|session| session.activity)
            })
        };
        assert_eq!(activity(&mut told), None);
        told.hub.clone().update(told.cx, |hub, cx| {
            hub.index = index;
            hub.meet_linked(cx);
        });
        told.cx.run_until_parked();
        assert_eq!(activity(&mut told), Some(Activity::Working));
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn a_lost_link_keeps_the_session_listed_and_its_end_is_told_once(cx: &mut TestAppContext) {
        let mut told = Told::new("lost-link", cx);
        let settings = told.hub.read_with(told.cx, |hub, _| hub.settings.clone());
        let terminal = told
            .cx
            .update(|_, cx| Terminal::open(echoing(), &settings, cx).unwrap());
        told.hub.clone().update(told.cx, |hub, _| {
            hub.live.sessions = vec![live("gate", Activity::Working, 1)];
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        let activity = |told: &mut Told| {
            told.hub.read_with(told.cx, |hub, _| {
                hub.live_session("gate").map(|session| session.activity)
            })
        };
        wire.say(&mut told, [Event::Ready, Event::Began]);
        wire.say(&mut told, [Event::Over(Ending::Done)]);
        assert_eq!(activity(&mut told), Some(Activity::Finished));
        wire.say(&mut told, [Event::Gone(None)]);
        assert!(activity(&mut told).is_some());
        wire.say(&mut told, [Event::Ready]);
        assert_eq!(activity(&mut told), Some(Activity::Idle));
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal));
        told.end();
    }

    #[gpui_kit::test]
    fn the_keys_answer_the_first_of_two_requests_and_the_next_one_waits(cx: &mut TestAppContext) {
        let mut told = Told::new("two-asks", cx);
        let wire = Wire::new(&mut told, None);
        told.cx
            .update(|window, cx| wire.tab.update(cx, |tab, cx| tab.focus(window, cx)));
        let asks = ["1", "2"].map(|key| Event::Asks(asks_to_run(key)));
        let started = [Event::Ready, Event::Began];
        wire.say(&mut told, started.into_iter().chain(asks));
        std::thread::sleep(Duration::from_millis(450));
        told.cx.simulate_keystrokes("alt-y alt-y");
        told.cx.run_until_parked();
        let answered = |wire: &Wire| {
            let commands = locked(&wire.commands);
            let keys = commands.iter().filter_map(|command| match command {
                Command::Answer { key, .. } => Some(key.clone()),
                _ => None,
            });
            keys.collect::<Vec<_>>()
        };
        assert_eq!(answered(&wire), ["1"]);
        for shown in [false, true] {
            std::thread::sleep(Duration::from_millis(450));
            told.cx
                .update(|window, cx| wire.tab.update(cx, |tab, cx| tab.show(shown, window, cx)));
        }
        told.cx.simulate_keystrokes("alt-n");
        told.cx.run_until_parked();
        assert_eq!(answered(&wire), ["1"]);
        std::thread::sleep(Duration::from_millis(450));
        told.cx.simulate_keystrokes("alt-n");
        told.cx.run_until_parked();
        assert_eq!(answered(&wire), ["1", "2"]);
        wire.tab.update(told.cx, |tab, cx| {
            tab.answer("2".to_owned(), Answer::Allow, cx);
        });
        assert_eq!(answered(&wire), ["1", "2"]);
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn a_message_that_was_not_sent_comes_back_whole(cx: &mut TestAppContext) {
        let mut told = Told::new("came-back", cx);
        let picture = std::env::temp_dir().join(format!("lattice-back-{}.png", std::process::id()));
        std::fs::write(&picture, "").unwrap();
        let wire = Wire::new(&mut told, None);
        let message = Message::new("/tidy it".to_owned(), vec![picture.clone()]);
        wire.tab.update(told.cx, |tab, cx| {
            tab.direct.taking = Some(message.clone());
            tab.pick_mode("read-only".to_owned(), cx);
            assert_eq!(tab.mode(cx).as_deref(), Some("read-only"));
        });
        assert!(locked(&wire.commands).is_empty());
        wire.say(&mut told, [Event::Ready]);
        assert!(
            matches!(&locked(&wire.commands)[..], [Command::Set(picked), Command::Send { .. }]
            if picked.mode.as_deref() == Some("read-only"))
        );
        assert_eq!(wire.sent(), ["/tidy it"]);
        let refused = Event::Refused("said-1".to_owned());
        wire.say(&mut told, [refused, Event::Over(Ending::Failed)]);
        assert_eq!(wire.written(&mut told), "/tidy it");
        wire.send(&mut told, "/theme");
        let refused = Event::Refused("said-2".to_owned());
        wire.say(&mut told, [refused, Event::Over(Ending::Refused)]);
        assert_eq!(wire.activity(&mut told), Some(Activity::Idle));
        assert_eq!(wire.written(&mut told), "/theme");
        wire.tab.read_with(told.cx, |tab, cx| {
            assert_eq!(tab.composer.read(cx).pictures()[..], message.pictures);
            assert!(tab.direct.outgoing.is_empty());
        });
        std::fs::remove_file(&picture).unwrap();
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn a_message_is_in_the_conversation_while_its_session_moves(cx: &mut TestAppContext) {
        let mut told = Told::new("on-its-way", cx);
        told.hub.clone().update(told.cx, |hub, _| {
            let folder = hub.paths.home.join(".codex").join("bin");
            std::fs::create_dir_all(&folder).unwrap();
            let name = format!("codex{}", std::env::consts::EXE_SUFFIX);
            std::fs::write(folder.join(name), "").unwrap();
            hub.index.sessions[0].agent = Agent::Codex;
        });
        let wire = Wire::new(&mut told, None);
        let shown = |tab: &SessionTab| {
            let said = tab.conversation.said().into_iter();
            said.filter(|said| said == "Oil the hinge").count()
        };
        let send = |told: &mut Told| {
            told.cx.update(|window, cx| {
                wire.tab.update(cx, |tab, cx| {
                    let message = Message::new("Oil the hinge".to_owned(), Vec::new());
                    tab.take_over(message, window, cx);
                    tab.direct._taking = None;
                    assert_eq!(tab.direct.failed, None);
                    assert_eq!(shown(tab), 1);
                    assert_eq!(tab.standing(cx).doing, Doing::Starting);
                    tab.direct.had_terminal = true;
                    assert_eq!(tab.standing(cx).doing, Doing::MovingHere("Codex"));
                    tab.direct.had_terminal = false;
                });
            });
        };
        send(&mut told);
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| {
                tab.stop_turn(window, cx);
                assert_eq!(shown(tab), 0);
                tab.composer
                    .update(cx, |composer, cx| composer.clear(window, cx));
                tab.direct.taking = None;
            });
        });
        send(&mut told);
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| {
                tab.give_back(window, cx);
                assert_eq!(shown(tab), 0);
            });
        });
        assert_eq!(wire.press(&mut told, "ctrl-a"), "Oil the hinge");
        send(&mut told);
        wire.say(&mut told, [Event::Ready, Event::Began]);
        assert_eq!(wire.sent(), ["Oil the hinge"]);
        assert_eq!(wire.tab.read_with(told.cx, |tab, _| shown(tab)), 1);
        wire.say(&mut told, [Event::Refused("said-1".to_owned())]);
        assert_eq!(wire.tab.read_with(told.cx, |tab, _| shown(tab)), 0);
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn what_you_type_into_a_terminal_without_a_link_is_shown_too(cx: &mut TestAppContext) {
        let mut told = Told::new("no-link", cx);
        let wire = Wire::new(&mut told, None);
        wire.tab.update(told.cx, |tab, _| {
            tab.direct.link = None;
            for text in ["Oil the hinge", "/clear"] {
                tab.show_said(&Message::new(text.to_owned(), Vec::new()));
            }
            let said = tab.conversation.said();
            assert_eq!(said.last().unwrap(), "Oil the hinge");
            assert!(tab.direct.asked.is_empty());
            tab.settle_turn();
            assert_eq!(tab.conversation.said(), said);
            tab.direct.said_at = Instant::now().checked_sub(TAKEN_WITHIN);
            tab.settle_turn();
            assert_eq!(tab.conversation.said().len() + 1, said.len());
        });
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn antigravity_is_started_while_you_write_and_only_for_its_session(cx: &mut TestAppContext) {
        let mut told = Told::new("ahead", cx);
        told.hub.clone().update(told.cx, |hub, _| {
            hub.index.sessions[0].agent = Agent::Antigravity;
        });
        let wire = Wire::new(&mut told, None);
        let (mailbox, commands) = (Mailbox::new(), Arc::<Mutex<Vec<_>>>::default());
        let start = |tab: &mut SessionTab, cx: &mut Context<SessionTab>| {
            let heard = commands.clone();
            let connection = Connection::new(mailbox.clone(), move |command| {
                locked(&heard).push(command);
            });
            tab.direct.link = None;
            tab.direct.ahead = Some(Ahead {
                connection: Some(connection),
                serves: tab.served(cx),
                _ends: Task::ready(()),
            });
        };
        let write = |told: &mut Told, text: &str| {
            told.cx.update(|window, cx| {
                wire.tab.update(cx, |tab, cx| {
                    tab.composer
                        .update(cx, |composer, cx| composer.write(text, window, cx));
                    tab.get_ahead(cx);
                });
            });
        };
        let last = || locked(&commands).last().cloned();
        wire.tab.update(told.cx, |tab, cx| {
            tab.agent = Some(Agent::Antigravity);
            start(tab, cx);
        });
        write(&mut told, "Oil");
        write(&mut told, "Oil the hinge");
        assert_eq!(last(), None);
        told.cx.executor().advance_clock(STAYS_AHEAD);
        told.cx.run_until_parked();
        assert_eq!(last(), Some(Command::End));

        wire.tab.update(told.cx, |tab, cx| start(tab, cx));
        write(&mut told, "Oil the hinge");
        locked(&commands).clear();
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| {
                tab.join(echoing(), mode("plan"), window, cx).unwrap();
                assert!(tab.direct.ahead.is_none());
            });
        });
        assert!(matches!(last(), Some(Command::Join { known, .. }) if known == mode("plan")));

        wire.tab.update(told.cx, |tab, cx| {
            start(tab, cx);
            tab.direct.status = mode("skip");
            assert!(tab.take_ahead(cx).is_none());
            start(tab, cx);
            tab.hub.update(cx, |hub, _| {
                let given = vec!["--sandbox".to_owned()];
                hub.settings
                    .agent_args
                    .insert("antigravity".to_owned(), given);
            });
            assert!(tab.take_ahead(cx).is_none());
            start(tab, cx);
            mailbox.send(Event::Gone(None));
            assert!(tab.take_ahead(cx).is_none());
            start(tab, cx);
        });
        locked(&commands).clear();
        write(&mut told, "");
        assert_eq!(last(), Some(Command::End));
        drop(wire);
        told.end();
    }

    fn mode(key: &str) -> Status {
        Status {
            mode: Some(key.to_owned()),
            ..Status::default()
        }
    }

    #[gpui_kit::test]
    fn a_session_that_cannot_move_here_opens_no_second_one(cx: &mut TestAppContext) {
        let mut told = Told::new("elsewhere", cx);
        let wire = Wire::new(&mut told, None);
        let message = Message::new("Oil the hinge".to_owned(), Vec::new());
        wire.tab
            .update(told.cx, |tab, _| tab.direct.taking = Some(message.clone()));
        told.hub.clone().update(told.cx, |_, cx| {
            cx.emit(HubEvent::Interrupt("gate".to_owned()));
        });
        assert_eq!(wire.written(&mut told), "Oil the hinge");
        assert!(locked(&wire.commands).is_empty());
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| {
                tab.composer
                    .update(cx, |composer, cx| composer.clear(window, cx));
                tab.direct.taking = Some(message);
            });
        });
        let problem = "This session is open somewhere else".to_owned();
        wire.say(&mut told, [Event::Gone(Some(problem.clone()))]);
        assert_eq!(wire.written(&mut told), "Oil the hinge");
        wire.tab.read_with(told.cx, |tab, _| {
            assert_eq!(tab.direct.failed, Some(problem));
            assert!(tab.terminal.is_none() && tab.reading && !tab.has_taken_over());
        });
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| {
                tab.direct.ending = Some(std::process::id());
                tab.resume(window, cx);
                let failed = tab.direct.failed.as_ref().unwrap();
                assert!(tab.terminal.is_none() && failed.contains("still closing"));
            });
        });
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn closing_a_session_on_its_way_here_keeps_your_message(cx: &mut TestAppContext) {
        let mut told = Told::new("closed", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        assert_eq!(wire.activity(&mut told), Some(Activity::Idle));
        wire.tab.update(told.cx, |tab, _| {
            tab.direct.link = None;
            let pictures = vec![PathBuf::from("gate.png")];
            tab.direct.taking = Some(Message::new("Oil the hinge".to_owned(), pictures));
        });
        let nothing = told.cx.update(|_, cx| cx.new(|_| Empty));
        told.show(&nothing);
        drop(wire);
        told.cx.update(|window, _| window.refresh());
        told.cx.run_until_parked();
        told.hub.clone().read_with(told.cx, |hub, _| {
            let draft = hub.state.drafts.get("gate").unwrap();
            assert_eq!(draft, "Oil the hinge\n\ngate.png");
            assert!(!hub.has_taken_over("gate"));
        });
        told.end();
    }

    #[gpui_kit::test]
    fn what_you_change_in_the_terminal_wins_over_an_older_choice(cx: &mut TestAppContext) {
        let mut told = Told::new("changed", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        let changed = |told: &mut Told, set_ms: u64| {
            told.hub.clone().update(told.cx, |hub, _| {
                let session = &mut hub.index.sessions[0];
                session.tally.mode = Some("read-only".to_owned());
                session.tally.set_ms = Some(set_ms);
            });
            wire.tab.update(told.cx, |tab, cx| {
                tab.learn_from_terminal(cx);
                tab.mode(cx)
            })
        };
        wire.tab.update(told.cx, |tab, cx| {
            tab.agent = Some(Agent::Codex);
            tab.pick_mode("skip".to_owned(), cx);
            let status = Status {
                model: Some("gpt-a".to_owned()),
                ..Status::default()
            };
            tab.direct.picked.push((now_ms() + 2_000, status));
        });
        assert_eq!(changed(&mut told, 1).as_deref(), Some("skip"));
        let later = now_ms() + 1_000;
        assert_eq!(changed(&mut told, later).as_deref(), Some("read-only"));
        wire.tab.read_with(told.cx, |tab, _| {
            let now = tab.direct.now();
            assert_eq!((now.model.as_deref(), now.mode), (Some("gpt-a"), None));
        });
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal));
        told.end();
    }

    fn wait_for(told: &mut Told, terminal: &Entity<Terminal>, words: &str) {
        let shows = |terminal: &Terminal, _: &App| {
            terminal.takes_a_paste() && terminal.last_lines(12).contains(words)
        };
        for _ in 0..200 {
            told.cx.run_until_parked();
            if terminal.read_with(told.cx, shows) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let shown = terminal.read_with(told.cx, |terminal, _| terminal.last_lines(12));
        panic!("{words} is not in\n{shown}");
    }

    #[gpui_kit::test]
    fn a_question_in_the_terminal_is_answered_from_its_conversation(cx: &mut TestAppContext) {
        let mut told = Told::new("asked", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            let mut launch = echoing();
            let script = launch.args.last_mut().unwrap();
            *script = if cfg!(windows) {
                format!("'Which paint?'; '> 1. Say it yourself'; '  2. Red'; {script}")
            } else {
                format!("printf 'Which paint?\\n> 1. Say it yourself\\n  2. Red\\n'; {script}")
            };
            Terminal::open(launch, &settings, cx).unwrap()
        });
        told.hub.clone().update(told.cx, |hub, _| {
            hub.live.sessions = vec![live("gate", Activity::Working, 1)];
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        wait_for(&mut told, &terminal, "2. Red");
        told.cx
            .update(|window, cx| wire.tab.update(cx, |tab, cx| tab.focus(window, cx)));
        let look = |told: &mut Told| {
            wire.tab.update(told.cx, |tab, cx| tab.look_at_terminal(cx));
        };
        wire.say(
            &mut told,
            [
                Event::Session("gate".to_owned()),
                Event::Ready,
                Event::Began,
                Event::Plan("# Paint the gate".to_owned()),
            ],
        );
        look(&mut told);
        wire.tab
            .read_with(told.cx, |tab, _| assert_eq!(tab.direct.question, None));

        wire.say(&mut told, [Event::AsksInTerminal(true)]);
        look(&mut told);
        assert_eq!(wire.activity(&mut told), Some(Activity::NeedsYou));
        wire.tab.read_with(told.cx, |tab, _| {
            let question = tab.direct.question.as_ref().unwrap();
            assert_eq!(question.text, "Which paint?");
            assert_eq!(question.choices.len(), 2);
            assert_eq!(tab.direct.plan.as_deref(), Some("# Paint the gate"));
        });
        told.cx.simulate_keystrokes("alt-3");
        wire.tab
            .read_with(told.cx, |tab, _| assert_eq!(tab.direct.chose, None));
        told.cx.simulate_keystrokes("alt-1");
        look(&mut told);
        wire.tab
            .read_with(told.cx, |tab, _| assert!(tab.takes_words()));
        told.cx.simulate_keystrokes("alt-2");
        wire.tab.update(told.cx, |tab, _| {
            assert_eq!(tab.direct.chose, Some((0, "Which paint?".to_owned())));
            tab.direct.chose = Some((0, "Which brush?".to_owned()));
        });
        look(&mut told);
        wire.tab
            .read_with(told.cx, |tab, _| assert!(!tab.takes_words()));
        told.cx.simulate_keystrokes("alt-1");
        look(&mut told);
        wire.send(&mut told, "Blue");
        wait_for(&mut told, &terminal, "Blue");
        assert_eq!(wire.written(&mut told), "");
        assert!(wire.sent().is_empty());

        wire.say(&mut told, [Event::AsksInTerminal(false)]);
        look(&mut told);
        assert_eq!(wire.activity(&mut told), Some(Activity::Working));
        wire.tab.read_with(told.cx, |tab, _| {
            assert!(tab.direct.question.is_none() && tab.direct.plan.is_none());
        });
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal));
        told.end();
    }

    #[gpui_kit::test]
    fn a_plan_in_the_terminal_is_read_in_a_tab_and_judged_there(cx: &mut TestAppContext) {
        let mut told = Told::new("plan-asked", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            let mut launch = echoing();
            let script = launch.args.last_mut().unwrap();
            *script = if cfg!(windows) {
                format!(
                    "'Ready?'; '> 1. Yes, go'; '  2. Yes, ask me'; '  3. No, change it'; {script}"
                )
            } else {
                format!(
                    "printf 'Ready?\\n> 1. Yes, go\\n  2. Yes, ask me\\n  3. No, change it\\n'; {script}"
                )
            };
            Terminal::open(launch, &settings, cx).unwrap()
        });
        told.hub.clone().update(told.cx, |hub, _| {
            hub.live.sessions = vec![live("gate", Activity::Working, 1)];
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        wait_for(&mut told, &terminal, "3. No");
        let asked = Asked {
            kind: PermissionKind::Plan,
            tool: "ExitPlanMode".to_owned(),
            ..asks_to_run("7")
        };
        wire.say(
            &mut told,
            [
                Event::Session("gate".to_owned()),
                Event::Ready,
                Event::Began,
                Event::Plan("# Paint the gate".to_owned()),
                Event::AsksInTerminal(true),
                Event::Asks(asked),
            ],
        );
        let look = |told: &mut Told| {
            wire.tab.update(told.cx, |tab, cx| tab.look_at_terminal(cx));
        };
        look(&mut told);
        wire.tab.update(told.cx, |tab, cx| {
            assert!(tab.asks_here().is_empty() && tab.asks_in_terminal(cx));
            tab.reading = false;
            tab.look_at_terminal(cx);
            let paper = tab.direct.paper.as_ref().unwrap().read(cx);
            assert_eq!(paper.title(), "Plan: Paint the gate");
            assert_eq!(paper.offered(), (vec![0, 1], true));
            tab.keep_planning("Use red".to_owned(), cx);
            let paper = tab.direct.paper.as_ref().unwrap().read(cx);
            assert_eq!(paper.offered(), (vec![0, 1], false));
        });
        let answer = Answer::Deny {
            message: Some("Use red".to_owned()),
            stop: false,
        };
        let key = "7".to_owned();
        assert_eq!(
            locked(&wire.commands).last(),
            Some(&Command::Answer { key, answer })
        );
        wire.say(&mut told, [Event::AsksInTerminal(false)]);
        wire.tab
            .read_with(told.cx, |tab, _| assert!(tab.direct.paper.is_none()));
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal));
        told.end();
    }

    #[gpui_kit::test]
    fn a_proposed_edit_waits_here_while_its_tab_is_open(cx: &mut TestAppContext) {
        let mut told = Told::new("looked-at", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        let input = json!({"file_path": "gate.txt", "content": "red"});
        let asked = claude::asked(&json!({"tool": "Write", "input": input}));
        wire.say(
            &mut told,
            [
                Event::Session("gate".to_owned()),
                Event::Ready,
                Event::Began,
                Event::Asks(asked),
            ],
        );
        let hub = told.hub.clone();
        let proposal = wire.tab.read_with(told.cx, |tab, cx| {
            proposal_on(&tab.asks_here()[0].1, cx).unwrap()
        });
        let what = What::Proposal(proposal.downgrade());
        let looked = told
            .cx
            .update(|_, cx| cx.new(|cx| ChangesTab::new(hub, PathBuf::new(), what, cx)));
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| tab.show(false, window, cx));
        });
        told.cx.run_until_parked();
        let last = || locked(&wire.commands).last().cloned();
        assert_eq!(last(), Some(Command::Front(true)));
        drop(looked);
        told.cx.update(|_, _| {});
        told.cx.run_until_parked();
        assert_eq!(last(), Some(Command::Front(false)));
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal, proposal));
        told.end();
    }

    #[gpui_kit::test]
    fn notes_on_lines_go_with_the_next_message(cx: &mut TestAppContext) {
        let mut told = Told::new("noted", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        let note = |told: &mut Told, line: usize, words: &str| {
            let at = At::Lines {
                path: PathBuf::from("gate.rs"),
                lines: (line, line),
                of: None,
            };
            told.cx.update(|window, cx| {
                let remark = cx.new(|_| Remark::new(at, "hinge\n"));
                remark.update(cx, |remark, _| remark.words = words.to_owned());
                wire.tab.update(cx, |tab, cx| {
                    tab.reading = true;
                    tab.add(Adding::Remark(remark.clone()), window, cx).unwrap();
                });
                remark
            })
        };
        let oil = note(&mut told, 4, "Oil it");
        let paint = note(&mut told, 9, "Paint it");
        oil.update(told.cx, |remark, cx| {
            remark.words = "Oil it well".to_owned();
            cx.notify();
        });
        paint.update(told.cx, Remark::drop_it);
        told.cx.run_until_parked();
        wire.say(&mut told, [Event::Session("plum".to_owned())]);
        told.hub.read_with(told.cx, |hub, _| {
            assert!(hub.state.drafts["plum"].contains("Oil it well"));
        });
        wire.send(&mut told, "Then close the gate");
        assert_eq!(
            wire.sent(),
            ["On gate.rs:4:\n> hinge\n\nOil it well\n\nThen close the gate"]
        );
        let is_empty = wire
            .tab
            .read_with(told.cx, |tab, cx| tab.message(cx).is_empty());
        assert!(is_empty);
        drop((wire, oil, paint));
        told.end();
    }

    #[gpui_kit::test]
    fn a_message_that_waited_is_typed_when_you_are_in_the_terminal(cx: &mut TestAppContext) {
        let mut told = Told::new("waited", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        wait_for(&mut told, &terminal, "");
        let message = Message::new("Oil the hinge".to_owned(), Vec::new());
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| {
                tab.reading = false;
                tab.agent = Some(Agent::Codex);
                tab.pick_mode("read-only".to_owned(), cx);
                tab.receive(message.clone(), window, cx);
            });
        });
        assert_eq!(wire.written(&mut told), "Oil the hinge");
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| {
                tab.direct.picked.clear();
                tab.receive(message, window, cx);
                assert!(tab.terminal.is_some() && !tab.has_taken_over());
            });
        });
        wait_for(&mut told, &terminal, "Oil the hinge");
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal));
        told.end();
    }

    #[gpui_kit::test]
    fn only_the_message_lattice_typed_for_a_turn_counts_as_its_own(cx: &mut TestAppContext) {
        let mut told = Told::new("typed-for-it", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        wire.say(&mut told, [Event::Ready]);
        wait_for(&mut told, &terminal, "");
        let types = |told: &mut Told, text: &str| {
            told.cx.update(|window, cx| {
                wire.tab.update(cx, |tab, cx| {
                    tab.reading = false;
                    let message = Message::new(text.to_owned(), Vec::new());
                    tab.receive(message, window, cx);
                });
            });
        };
        let fails = |told: &mut Told| {
            wire.say(told, [Event::Began, Event::Over(Ending::Failed)]);
            wire.tab.read_with(told.cx, |tab, _| {
                let failed = tab.direct.failed_with.as_ref();
                failed.map(|message| message.text.clone())
            })
        };
        types(&mut told, "Oil the hinge");
        assert_eq!(fails(&mut told).as_deref(), Some("Oil the hinge"));
        assert_eq!(fails(&mut told), None);
        types(&mut told, "/review");
        wire.tab
            .update(told.cx, |tab, _| tab.direct.asked[0].0 += COMMAND_ENDS);
        assert_eq!(fails(&mut told).as_deref(), Some("/review"));
        types(&mut told, "/model opus");
        wire.tab
            .update(told.cx, |tab, _| tab.direct.asked[0].0 -= COMMAND_ENDS);
        assert_eq!(fails(&mut told), None);
        types(&mut told, "Oil the hinge");
        wire.say(&mut told, [Event::Began]);
        types(&mut told, "And the post");
        wire.say(&mut told, [Event::Over(Ending::Failed)]);
        assert_eq!(fails(&mut told), None);
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal));
        told.end();
    }

    #[gpui_kit::test]
    fn sending_anyway_does_not_ask_again(cx: &mut TestAppContext) {
        let mut told = Told::new("anyway", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        told.hub.clone().update(told.cx, |hub, _| {
            hub.index.sessions[0].agent = Agent::Codex;
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        wait_for(&mut told, &terminal, "");
        told.cx.update(|_, cx| {
            let runs = Message::new("1 background terminal".to_owned(), Vec::new());
            type_into(&terminal, &runs, cx).unwrap();
        });
        wait_for(&mut told, &terminal, "1 background terminal");
        let mut message = Message::new("Oil the hinge".to_owned(), Vec::new());
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| {
                tab.agent = Some(Agent::Codex);
                tab.reading = true;
                tab.receive(message.clone(), window, cx);
                assert_eq!(tab.direct.notice, Some(Notice::Background));
                assert!(!tab.has_taken_over() && tab.direct.failed.is_none());
                message.accepts = tab.direct.notice.take();
                tab.receive(message, window, cx);
                assert!(tab.direct.notice.is_none());
                assert!(tab.has_taken_over() || tab.direct.failed.is_some());
                tab.direct._taking = None;
            });
        });
        drop((wire, terminal));
        told.end();
    }

    #[gpui_kit::test]
    fn what_you_left_in_the_terminal_comes_along_once(cx: &mut TestAppContext) {
        let mut told = Told::new("left", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            let mut launch = echoing();
            let script = launch.args.last_mut().unwrap();
            *script = if cfg!(windows) {
                format!("[Console]::OutputEncoding = [Text.Encoding]::UTF8; [Console]::Write([char]0x203a + ' My own words'); {script}")
            } else {
                format!("printf '\\342\\200\\272 My own words'; {script}")
            };
            Terminal::open(launch, &settings, cx).unwrap()
        });
        told.hub.clone().update(told.cx, |hub, _| {
            hub.index.sessions[0].agent = Agent::Codex;
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        wait_for(&mut told, &terminal, "My own words");
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| {
                tab.agent = Some(Agent::Codex);
                tab.reading = true;
                assert!(tab.look_before(true, window, cx));
                let message = Message::new("Oil the hinge".to_owned(), Vec::new());
                tab.receive(message, window, cx);
                tab.direct._taking = None;
            });
        });
        told.cx.run_until_parked();
        let written = wire.written(&mut told);
        assert_eq!(written.matches("My own words").count(), 1, "{written}");
        drop((wire, terminal));
        told.end();
    }

    #[gpui_kit::test]
    fn a_choice_the_terminal_cannot_take_stops_the_message(cx: &mut TestAppContext) {
        let mut told = Told::new("switched-off", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        wait_for(&mut told, &terminal, "");
        told.hub.clone().update(told.cx, |hub, _| {
            hub.settings.live_view = false;
        });
        wire.tab.update(told.cx, |tab, cx| {
            tab.agent = Some(Agent::Codex);
            tab.reading = true;
            tab.pick_mode("read-only".to_owned(), cx);
        });
        wire.send(&mut told, "Oil the hinge");
        assert_eq!(wire.written(&mut told), "Oil the hinge");
        wire.tab.read_with(told.cx, |tab, _| {
            assert!(tab.direct.picked.is_empty() && tab.direct.failed.is_some());
        });
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal));
        told.end();
    }

    #[gpui_kit::test]
    fn skipping_all_checks_is_decided_when_antigravity_starts(cx: &mut TestAppContext) {
        let mut told = Told::new("unchecked", cx);
        let unchecked = "--dangerously-skip-permissions".to_owned();
        told.hub.clone().update(told.cx, |hub, _| {
            let args = &mut hub.settings.agent_args;
            args.insert("antigravity".to_owned(), vec![unchecked.clone()]);
        });
        let wire = Wire::new(&mut told, None);
        wire.tab.update(told.cx, |tab, cx| {
            tab.agent = Some(Agent::Antigravity);
            tab.direct.status = Status {
                model: Some("gemini-4-neon".to_owned()),
                effort: Some("high".to_owned()),
                mode: Some("skip".to_owned()),
                ..Status::default()
            };
            tab.direct.is_unchecked = true;
            tab.pick_mode("plan".to_owned(), cx);
            assert!(tab.direct.picked.is_empty() && tab.direct.failed.is_some());
            tab.pick(Status {
                model: Some("gemini-pro".to_owned()),
                ..Status::default()
            });
            assert_eq!(tab.known(cx).effort, None);
            tab.direct.is_unchecked = false;
            tab.direct.status.mode = None;
            assert_eq!(tab.mode(cx).as_deref(), Some("skip"));
            tab.direct.had_terminal = true;
            assert_eq!(tab.mode(cx), None);
            tab.direct.status.mode = Some("default".to_owned());
            tab.keep_settings(cx);
            let settings = tab
                .direct
                .settings(Agent::Antigravity, &tab.hub.read(cx).settings);
            assert!(!settings.agent_args["antigravity"].contains(&unchecked));

            let mut launch = echoing();
            tab.listen_to_terminal(&mut launch, cx);
            assert!(tab.direct.is_alone);
            launch.args = vec!["--server".to_owned()];
            tab.listen_to_terminal(&mut launch, cx);
            assert!(!tab.direct.is_alone);
        });
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn only_the_start_of_a_terminal_can_switch_the_checks_off(cx: &mut TestAppContext) {
        let mut told = Told::new("own-start", cx);
        let file = std::env::temp_dir().join(format!("lattice-mode-{}.json", std::process::id()));
        let unchecked = "--dangerously-skip-permissions".to_owned();
        let own = ["#".to_owned(), unchecked.clone()];
        for (given, written, mode) in [
            (&[][..], "skip", "default"),
            (&own, "default", "skip"),
            (&own, "skip", "skip"),
        ] {
            std::fs::write(&file, json!({ "mode": written }).to_string()).unwrap();
            let terminal = told.cx.update(|_, cx| {
                let settings = told.hub.read(cx).settings.clone();
                let mut launch = echoing();
                launch.args.extend_from_slice(given);
                Terminal::open(launch, &settings, cx).unwrap()
            });
            terminal.update(told.cx, |terminal, _| terminal.tells_in(file.clone()));
            let wire = Wire::new(&mut told, Some(terminal.clone()));
            wire.tab.update(told.cx, |tab, cx| {
                tab.agent = Some(Agent::Antigravity);
                tab.direct.status.mode = Some("skip".to_owned());
                tab.learn_from_launch(&terminal, cx);
                tab.learn_from_terminal(cx);
                assert_eq!(tab.mode(cx).as_deref(), Some(mode), "{written}");
                tab.keep_settings(cx);
                let settings = tab
                    .direct
                    .settings(Agent::Antigravity, &tab.hub.read(cx).settings);
                let args = &settings.agent_args["antigravity"];
                assert_eq!(args.contains(&unchecked), mode == "skip", "{written}");
            });
            terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
            drop((wire, terminal));
        }
        std::fs::remove_file(file).unwrap();
        told.end();
    }

    #[gpui_kit::test]
    fn a_model_can_be_picked_before_the_first_message(cx: &mut TestAppContext) {
        let mut told = Told::new("picked", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        wait_for(&mut told, &terminal, "");
        wire.tab.update(told.cx, |tab, _| tab.id = None);
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| {
                tab.pick_model(Some("sonnet".to_owned()), None, window, cx);
            });
        });
        wait_for(&mut told, &terminal, "/model sonnet");
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal));
        told.end();
    }
}
