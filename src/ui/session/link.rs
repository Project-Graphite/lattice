use super::{SessionEvent, SessionTab};

use crate::agents::steps::Ending;
use crate::agents::terminal_state::{self, Told};
use crate::agents::{Agent, launch, options};
use crate::direct::antigravity::Antigravity;
use crate::direct::codex::Codex;
use crate::direct::{
    Answer, Asked, Command, Connection, Event, Offers, Status, bridge, claude, rpc,
};
use crate::live::Activity;
use crate::settings::Settings;
use crate::system::is_running;
use crate::terminal::{Launch, Question};
use crate::ui::linked::Linked;
use crate::ui::now_ms;
use crate::ui::requests::RequestCard;
use crate::ui::saying::{Message, type_into};
use crate::wsl;
use gpui_kit::*;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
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

pub struct Link {
    connection: Connection,
    has_taken_over: bool,
    is_ready: bool,
    is_leaving: bool,
    is_in_front: bool,
    window: AnyWindowHandle,
    asks: Vec<Asked>,
    pub cards: Vec<(String, Entity<RequestCard>)>,
    _hearing: Option<Task<()>>,
}

#[derive(Clone, Copy)]
pub struct Over {
    at: Instant,
    pub ending: Ending,
    pub took_ms: u64,
}

pub enum Notice {
    Unsent(Message),
    Background(Message),
}

#[derive(Default)]
pub struct Direct {
    pub link: Option<Link>,
    pub status: Status,
    pub offers: Offers,
    pub began: Option<u64>,
    pub over: Option<Over>,
    pub failed: Option<String>,
    pub notice: Option<Notice>,
    pub asks_in_terminal: bool,
    pub plan: Option<String>,
    pub question: Option<Question>,
    chose: Option<usize>,
    seems: Option<Activity>,
    pub is_returning: bool,
    pub is_stale: bool,
    returns_with: Option<Status>,
    taking: Option<Message>,
    said_at: Option<Instant>,
    sent: usize,
    told: Option<(Activity, Option<Instant>)>,
    terminal_told: Option<Told>,
    meant: Option<String>,
    wants_mode: Option<(String, u8, Instant)>,
    _taking: Option<Task<()>>,
}

fn joined(known: &mut Offers, new: Offers) {
    known.models = new.models.or(known.models.take());
    known.modes = new.modes.or(known.modes.take());
    known.commands = new.commands.or(known.commands.take());
}

impl Direct {
    pub fn is_moving(&self) -> bool {
        self.taking.is_some() || self.link.as_ref().is_some_and(|link| link.is_leaving)
    }

    pub fn settings(&self, agent: Agent, settings: &Settings) -> Settings {
        let Some(status) = &self.returns_with else {
            return settings.clone();
        };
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
        if let Some(effort) = effort.filter(|_| agent == Agent::Codex) {
            let own = settings.agent_args.entry(agent.key().to_owned());
            let effort = format!("model_reasoning_effort=\"{effort}\"");
            own.or_default().extend(["-c".to_owned(), effort]);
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

    pub(super) fn is_linked(&self) -> bool {
        self.direct.link.as_ref().is_some_and(|link| link.is_ready)
    }

    pub(super) fn asks_here(&self) -> &[(String, Entity<RequestCard>)] {
        let link = self.direct.link.as_ref();
        link.map(|link| &link.cards[..]).unwrap_or_default()
    }

    pub(super) fn asks_in_terminal(&self, cx: &App) -> bool {
        self.reading
            && self.terminal.is_some()
            && self.is_running(cx)
            && self.cards.is_empty()
            && self.asks_here().is_empty()
            && !self.has_taken_over()
            && (self.direct.asks_in_terminal
                || self.activity(cx).or(self.direct.seems) == Some(Activity::NeedsYou))
    }

    pub(super) fn look_at_terminal(&mut self, cx: &mut Context<Self>) {
        let terminal = self.terminal.as_ref().zip(self.agent);
        self.direct.seems = terminal.and_then(|(terminal, agent)| terminal.read(cx).seems(agent));
        self.keep_working(cx);
        self.read_question(cx);
    }

    fn read_question(&mut self, cx: &mut Context<Self>) {
        let terminal = self.terminal.as_ref();
        let terminal = terminal.filter(|_| self.asks_in_terminal(cx));
        let question = terminal.and_then(|terminal| terminal.read(cx).question());
        if question.is_none() {
            self.direct.chose = None;
        }
        if self.direct.question != question {
            self.direct.question = question;
            cx.notify();
        }
    }

    pub(super) fn takes_words(&self) -> bool {
        let question = self.direct.question.as_ref();
        question.is_some_and(|question| self.direct.chose == Some(question.marked))
    }

    pub(super) fn choose_again(&mut self, cx: &mut Context<Self>) {
        if let Some(terminal) = &self.terminal {
            terminal.read(cx).write(BACK_UP);
        }
        self.direct.chose = None;
        cx.notify();
    }

    pub(super) fn choose_in_terminal(&mut self, at: usize, cx: &mut Context<Self>) {
        let asked = self.direct.question.clone();
        self.read_question(cx);
        if let Some(terminal) = &self.terminal
            && asked.as_ref().is_some_and(|asked| at < asked.choices.len())
            && asked == self.direct.question
        {
            terminal.read(cx).write(format!("{}", at + 1).into_bytes());
            self.direct.question = None;
            self.direct.chose = Some(at);
            cx.notify();
        }
    }

    pub(super) fn can_take_over(&self, cx: &App) -> bool {
        self.hub.read(cx).settings.live_view
            && matches!(self.agent, Some(Agent::Codex | Agent::Antigravity))
            && !self.has_taken_over()
            && self.transcript(cx).is_some()
    }

    pub(super) fn offer_a_bridge(&self, launch: &mut Launch, cx: &App) -> Option<Connection> {
        let hub = self.hub.read(cx);
        let is_wanted = hub.settings.live_view
            && self.agent == Some(Agent::Claude)
            && self.program.is_none()
            && self.job(cx).is_none();
        if !is_wanted {
            return None;
        }
        let data = &hub.paths.data;
        let (address, connection) = bridge::open(data).ok()?;
        claude::equip(launch, data, &address).ok()?;
        Some(connection)
    }

    pub(super) fn listen_to_terminal(&self, launch: &mut Launch, cx: &App) -> Option<PathBuf> {
        let hub = self.hub.read(cx);
        let paths = &hub.paths;
        if self.agent != Some(Agent::Antigravity) {
            return None;
        }
        terminal_state::equip(launch, &paths.data, &paths.home, hub.settings.live_view)
    }

    pub(super) fn learn_from_terminal(&mut self, cx: &mut Context<Self>) {
        let (Some(agent), Some(terminal)) = (self.agent, &self.terminal) else {
            return;
        };
        let terminal = terminal.read(cx);
        let started = options::mode_of(agent, terminal.args());
        let told = terminal.told();
        let status = &mut self.direct.status;
        if agent != Agent::Claude && status.mode.is_none() {
            status.mode = started.clone();
        }
        if told.is_none() || self.direct.terminal_told == told {
            return;
        }
        if let Some(told) = &told {
            status.model = told.model.clone().or(status.model.take());
            status.effort = told.effort.clone();
            if started.as_deref() != Some("skip") {
                status.mode = Some(told.mode.clone());
            }
        }
        self.direct.terminal_told = told;
        cx.notify();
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
            window: window.window_handle(),
            asks: Vec::new(),
            cards: Vec::new(),
            _hearing: None,
        });
        self.listen(window, cx);
    }

    pub(super) fn listen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(link) = &mut self.direct.link else {
            return;
        };
        let told = link.connection.told.clone();
        link.window = window.window_handle();
        link.cards.clear();
        link._hearing = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                let events = told.receive().await;
                let heard = this.update_in(cx, |this, window, cx| this.hear(events, window, cx));
                if heard.is_err() {
                    break;
                }
                cx.background_executor().timer(TOGETHER).await;
            }
        }));
        self.show_asks(window, cx);
    }

    pub(super) fn unheard(&self) -> Option<(AnyWindowHandle, VecDeque<Event>)> {
        let link = self.direct.link.as_ref()?;
        let events = link.connection.told.empty();
        (!events.is_empty()).then_some((link.window, events))
    }

    pub(super) fn disconnect(&mut self, cx: &mut Context<Self>) {
        self.direct.link = None;
        self.direct.told = None;
        self.direct.began = None;
        self.direct.wants_mode = None;
        self.direct.is_returning = false;
        if let Some(id) = self.id.clone() {
            self.hub.update(cx, |hub, cx| hub.unlink(&id, cx));
        }
    }

    fn tell_agent(&self, command: Command) {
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
        let (mut is_saved, mut has_failed) = (false, false);
        for event in events {
            match &event {
                Event::Ready => self.ready(cx),
                Event::Session(id) => {
                    self.direct.meant = Some(id.clone());
                    self.adopt_meant(cx);
                }
                Event::Saved => is_saved = true,
                Event::Began => {
                    self.direct.began = Some(now_ms());
                    self.direct.over = None;
                    self.direct.failed = None;
                    self.adopt_meant(cx);
                }
                Event::Over(ending) => {
                    is_saved = true;
                    has_failed = *ending == Ending::Failed;
                    let began = self.direct.began.take();
                    self.direct.over = Some(Over {
                        at: Instant::now(),
                        ending: *ending,
                        took_ms: began.map_or(0, |began| now_ms().saturating_sub(began)),
                    });
                }
                Event::Status(status) => {
                    self.direct.status.take(status.clone());
                    if status.mode.is_some() {
                        self.follow_mode(cx);
                    }
                }
                Event::Offers(offers) => {
                    joined(&mut self.direct.offers, offers.clone());
                    self.show_offers(cx);
                }
                Event::Asks(asked) => {
                    if let Some(link) = &mut self.direct.link {
                        link.asks.push(asked.clone());
                    }
                }
                Event::Settled(key) => {
                    if let Some(link) = &mut self.direct.link {
                        link.asks.retain(|asked| asked.key != *key);
                    }
                }
                Event::Plan(plan) => {
                    self.direct.plan = Some(plan.clone()).filter(|plan| !plan.is_empty());
                }
                Event::AsksInTerminal(asks) => {
                    self.direct.asks_in_terminal = *asks;
                    self.direct.plan = self.direct.plan.take().filter(|_| *asks);
                }
                Event::Problem(problem) => self.direct.failed = Some(problem.clone()),
                Event::Gone(problem) => self.lost(problem.clone(), window, cx),
                _ => {}
            }
            self.conversation.hear(event);
        }
        if has_failed && self.has_taken_over() {
            self.give_back(window, cx);
        }
        if self.direct.is_returning && self.direct.began.is_none() {
            self.leave(cx);
        }
        self.tell_hub(cx);
        self.show_asks(window, cx);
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

    fn ready(&mut self, cx: &mut Context<Self>) {
        if let Some(link) = &mut self.direct.link {
            link.is_ready = true;
            link.is_in_front = false;
        }
        if let Some(message) = self.direct.taking.take() {
            self.deliver(message, cx);
        }
    }

    pub(super) fn adopt_meant(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.direct.meant.clone() else {
            return;
        };
        if self.id.as_ref() == Some(&id)
            || self.direct.began.is_none() && self.hub.read(cx).session(&id).is_none()
        {
            return;
        }
        let old = self.id.replace(id.clone());
        self.hub.update(cx, |hub, cx| {
            if let Some(old) = &old {
                hub.unlink(old, cx);
                hub.terminals.remove(old);
            }
            hub.claimed.insert(id);
            hub.indexer.refresh();
        });
        self.direct.told = None;
        if old.is_some() {
            self.start_over();
        }
        self.offer(cx);
        cx.emit(SessionEvent::Changed);
    }

    pub(super) fn has_meant(&self) -> bool {
        self.direct.meant.is_some()
    }

    fn tell_hub(&mut self, cx: &mut Context<Self>) {
        let (Some(id), Some(link)) = (self.id.clone(), &self.direct.link) else {
            return;
        };
        if !link.is_ready {
            return;
        }
        let over = self.direct.over;
        let activity = match over {
            _ if !link.asks.is_empty() || self.direct.asks_in_terminal => Activity::NeedsYou,
            _ if self.direct.began.is_some() => Activity::Working,
            Some(over) if over.ending == Ending::Done => Activity::Finished,
            Some(over) if over.ending == Ending::Failed => Activity::Failed,
            _ => Activity::Idle,
        };
        let told = (activity, over.map(|over| over.at));
        if self.direct.told.replace(told) == Some(told) {
            return;
        }
        let linked = Linked {
            activity,
            since_ms: now_ms(),
            has_taken_over: link.has_taken_over,
        };
        self.hub.update(cx, |hub, cx| hub.link(&id, linked, cx));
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

    pub(super) fn be_in_front(&mut self, cx: &App) {
        let by_beacon = self
            .id
            .as_ref()
            .and_then(|id| self.hub.read(cx).live_session(id))
            .is_some_and(|session| session.beacon.is_some());
        let is_in_front = self.reading && self.shown && !by_beacon;
        let link = self.direct.link.as_mut();
        if let Some(link) = link
            .filter(|link| link.is_ready && !link.has_taken_over && link.is_in_front != is_in_front)
        {
            link.is_in_front = is_in_front;
            link.connection.tell(Command::Front(is_in_front));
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
        for asked in new {
            let (key, tab) = (asked.key.clone(), cx.weak_entity());
            let answered = key.clone();
            let answer = Rc::new(move |answer, cx: &mut App| {
                let (tab, key) = (tab.clone(), answered.clone());
                cx.defer(move |cx| {
                    tab.update(cx, |tab, cx| tab.answer(key, answer, cx)).ok();
                });
            });
            let agent = self.agent.unwrap_or(Agent::Claude);
            let session = self.id.clone().unwrap_or_default();
            let cwd = self.cwd.as_deref().map(wsl::shown);
            let hub = self.hub.clone();
            let card = cx
                .new(|cx| RequestCard::here(hub, asked, (agent, session, cwd), answer, window, cx));
            if let Some(link) = &mut self.direct.link {
                link.cards.push((key, card));
            }
        }
    }

    fn answer(&mut self, key: String, answer: Answer, cx: &mut Context<Self>) {
        let accepts_edits = answer == Answer::Lasting(claude::ACCEPT_EDITS.to_owned())
            && self.agent == Some(Agent::Claude);
        if let Some(link) = &mut self.direct.link {
            link.asks.retain(|asked| asked.key != key);
            link.cards.retain(|(known, _)| *known != key);
            let (window, composer) = (link.window, self.composer.clone());
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        composer.update(cx, |composer, cx| composer.focus(window, cx));
                    })
                    .ok();
            });
        }
        self.tell_agent(Command::Answer { key, answer });
        self.tell_hub(cx);
        cx.notify();
        if accepts_edits {
            self.pick_mode(claude::ACCEPT_EDITS.to_owned(), cx);
        }
    }

    fn lost(&mut self, problem: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(link) = &mut self.direct.link else {
            return;
        };
        if self.direct.began.take().is_some() {
            self.direct.over = Some(Over {
                at: Instant::now(),
                ending: Ending::Stopped,
                took_ms: 0,
            });
        }
        if !link.has_taken_over {
            link.asks.clear();
            link.is_ready = false;
            self.direct.told = None;
            self.direct.asks_in_terminal = false;
            if let Some(id) = self.id.clone() {
                self.hub.update(cx, |hub, cx| hub.unlink(&id, cx));
            }
            return;
        }
        let is_leaving = link.is_leaving;
        if link.is_ready {
            self.direct.returns_with = Some(self.direct.status.clone());
        }
        self.disconnect(cx);
        if let Some(problem) = problem.filter(|_| !is_leaving) {
            let agent = self.agent.map_or("The agent", Agent::name);
            self.direct.failed = Some(format!("{agent} is back in its terminal. {problem}"));
        }
        self.give_back(window, cx);
        self.conversation.finish();
        self.launch(window, cx);
        if self.terminal.is_some() {
            self.reading = !is_leaving;
            self.awaits = None;
            self.focus(window, cx);
        }
        cx.emit(SessionEvent::Changed);
    }

    pub(super) fn give_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let unsent = self.conversation.unsent();
        self.arrange();
        let taking = self.direct.taking.take();
        let held = match &self.id {
            Some(id) => self.hub.update(cx, |hub, _| hub.take_back(id)),
            None => Vec::new(),
        };
        let (mut texts, mut pictures) = (unsent, Vec::new());
        for message in taking.into_iter().chain(held) {
            if !message.text.is_empty() && !texts.contains(&message.text) {
                texts.push(message.text);
            }
            pictures.extend(message.pictures);
        }
        if !texts.is_empty() || !pictures.is_empty() {
            self.composer.update(cx, |composer, cx| {
                composer.give_back(texts, pictures, window, cx);
            });
        }
    }

    pub(super) fn show_said(&mut self, text: &str) {
        if self.direct.link.is_none() || text.starts_with('/') || text.is_empty() {
            return;
        }
        self.direct.sent += 1;
        self.direct.said_at = Some(Instant::now());
        let key = format!("said-{}", self.direct.sent);
        self.conversation.say(key, text.to_owned());
        self.arrange();
    }

    pub(super) fn deliver(&mut self, message: Message, cx: &mut Context<Self>) {
        self.direct.sent += 1;
        self.direct.began.get_or_insert_with(now_ms);
        let id = format!("said-{}", self.direct.sent);
        if !message.text.starts_with(['/', '!']) {
            self.conversation.say(id.clone(), message.text.clone());
            self.arrange();
        }
        self.list.set_follow_mode(FollowMode::Tail);
        self.tell_agent(Command::Send {
            id,
            text: message.text,
            pictures: message.pictures,
        });
        cx.notify();
    }

    fn serve(&self, cx: &App) -> Result<(Launch, Status), String> {
        let hub = self.hub.read(cx);
        let session = self.id.as_ref().and_then(|id| hub.session(id));
        let session = session.ok_or("Lattice has not read this session's history yet")?;
        let status = &self.direct.status;
        let usual = hub.settings.agent_args.get(session.agent.key());
        let known = Status {
            model: status.model.clone().or_else(|| session.model.clone()),
            effort: status
                .effort
                .clone()
                .or_else(|| session.tally.effort.clone()),
            mode: status
                .mode
                .clone()
                .or_else(|| options::mode_of(session.agent, usual?)),
            ..Status::default()
        };
        let is_unchecked = known.mode.as_deref() == Some("skip");
        Ok((
            launch::serve(session, is_unchecked, &hub.paths.home)?,
            known,
        ))
    }

    fn join(
        &mut self,
        launch: Launch,
        known: Status,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let id = self.id.clone().unwrap_or_default();
        let folder = self.cwd.as_deref().map(wsl::shown).unwrap_or_default();
        let (agent, connected) = match self.agent {
            Some(Agent::Codex) => (
                Agent::Codex,
                rpc::connect(launch, Codex::new(id, folder, known)),
            ),
            _ => (
                Agent::Antigravity,
                rpc::connect(launch, Antigravity::new(id, folder, known)),
            ),
        };
        let connection =
            connected.map_err(|error| format!("{} could not start: {error}", agent.name()))?;
        self.connect(connection, true, window, cx);
        Ok(())
    }

    pub(super) fn take_over(
        &mut self,
        message: Message,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.learn_from_terminal(cx);
        let (launch, known) = match self.serve(cx) {
            Ok(serving) => serving,
            Err(problem) => {
                self.direct.failed = Some(problem);
                self.direct.taking = Some(message);
                return self.give_back(window, cx);
            }
        };
        let terminal = self.terminal.take();
        self._terminal = None;
        if let Some(terminal) = &terminal {
            terminal.update(cx, |terminal, cx| terminal.stop(cx));
        }
        let pid = terminal.and_then(|terminal| terminal.read(cx).pid());
        if let Some(id) = &self.id {
            let linked = Linked {
                activity: Activity::Working,
                since_ms: now_ms(),
                has_taken_over: true,
            };
            self.hub.update(cx, |hub, cx| hub.link(id, linked, cx));
        }
        self.direct.notice = None;
        self.direct.failed = None;
        self.direct.taking = Some(message);
        self.direct._taking = Some(cx.spawn_in(window, async move |this, cx| {
            let since = Instant::now();
            while pid.is_some_and(is_running) && since.elapsed() < ENDS_WITHIN {
                cx.background_executor().timer(LOOKS_AGAIN).await;
            }
            this.update_in(cx, |this, window, cx| {
                if let Err(problem) = this.join(launch, known, window, cx) {
                    this.disconnect(cx);
                    this.direct.failed = Some(problem);
                    this.give_back(window, cx);
                    this.launch(window, cx);
                    this.reading = true;
                    this.awaits = None;
                }
                cx.notify();
            })
            .ok();
        }));
        cx.emit(SessionEvent::Changed);
        cx.notify();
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
        if !self.has_taken_over() && !is_on_its_way {
            self.conversation.unsent();
        }
    }

    pub(super) fn unqueue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let held = match &self.id {
            Some(id) => self.hub.update(cx, |hub, _| hub.take_back(id)),
            None => Vec::new(),
        };
        if held.is_empty() {
            return;
        }
        let pictures = held.iter().flat_map(|message| message.pictures.clone());
        let pictures = pictures.collect();
        let texts = held.into_iter().map(|message| message.text);
        let texts = texts.filter(|text| !text.is_empty()).collect();
        self.composer.update(cx, |composer, cx| {
            composer.give_back(texts, pictures, window, cx);
        });
    }

    pub(super) fn stop_turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.unqueue(window, cx);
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

    pub(super) fn stop_from_afar(&self) {
        self.tell_agent(Command::Stop);
    }

    pub(super) fn pick_mode(&mut self, mode: String, cx: &mut Context<Self>) {
        cx.notify();
        if self.has_taken_over() {
            return self.tell_agent(Command::Mode(mode));
        }
        if self.agent != Some(Agent::Claude) {
            self.direct.status.mode = Some(mode);
        } else if self.direct.status.mode.as_ref() != Some(&mode) {
            self.direct.wants_mode = Some((mode, 0, Instant::now()));
            self.step_mode(cx);
        }
    }

    pub(super) fn mode(&self, cx: &App) -> Option<String> {
        self.direct.status.mode.clone().or_else(|| {
            let record = self.hub.read(cx).session(self.id.as_ref()?)?;
            record.tally.mode.clone()
        })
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
        self.hub.update(cx, |hub, cx| {
            hub.fail(
                "Claude Code shows something else in its terminal. Finish that first",
                cx,
            );
        });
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
            return self.hub.update(cx, |hub, cx| {
                hub.fail("Claude Code does not offer that in this session", cx);
            });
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
            for (command, value) in [("model", model), ("effort", effort)] {
                let Some(value) = value else {
                    continue;
                };
                let message = Message::new(format!("/{command} {value}"), Vec::new());
                if !self.look_before(&message, window, cx) {
                    return;
                }
                let told = match (&self.id, &self.terminal) {
                    (Some(id), _) => {
                        let hub = self.hub.clone();
                        hub.update(cx, |hub, cx| hub.send_to(id, message, cx))
                            .map(drop)
                    }
                    (None, Some(terminal)) => type_into(terminal, &message, cx),
                    _ => return,
                };
                match told {
                    Ok(()) if command == "effort" => self.direct.status.effort = Some(value),
                    Ok(()) => {}
                    Err(problem) => self.hub.update(cx, |hub, cx| hub.fail(problem, cx)),
                }
            }
        } else if self.has_taken_over() {
            let model = model.or_else(|| self.direct.status.model.clone());
            self.tell_agent(Command::Model {
                model: model.unwrap_or_default(),
                effort,
            });
        } else {
            let status = &mut self.direct.status;
            status.model = model.or(status.model.take());
            status.effort = effort.or(status.effort.take());
        }
    }

    pub(super) fn look_before(
        &mut self,
        message: &Message,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let is_typing = |id: &String| self.hub.read(cx).is_typing(id, cx);
        let Some(terminal) = self.terminal.clone() else {
            return true;
        };
        if self.id.as_ref().is_some_and(is_typing) {
            return true;
        }
        let unsent = terminal.read(cx).unsent();
        let left = terminal.update(cx, |terminal, cx| terminal.take_unsent(cx));
        if let Some(left) = left {
            cx.defer_in(window, move |this, window, cx| {
                this.composer.update(cx, |composer, cx| {
                    composer.give_back(vec![left], Vec::new(), window, cx);
                });
            });
        }
        self.direct.notice = if unsent.is_some_and(|unsent| !unsent.is_plain) {
            Some(Notice::Unsent(message.clone()))
        } else if message.takes_over
            && self.agent == Some(Agent::Codex)
            && terminal
                .read(cx)
                .last_lines(12)
                .contains("background terminal")
        {
            Some(Notice::Background(message.clone()))
        } else {
            None
        };
        cx.notify();
        self.direct.notice.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::Answer;
    use crate::mailbox::Mailbox;
    use crate::terminal::Terminal;
    use crate::ui::saying::tests::{echoing, live};
    use crate::ui::session::tests::Told;
    use beacon_core::PermissionKind;
    use gpui_kit::TestAppContext;
    use serde_json::json;
    use std::cell::RefCell;
    use std::prelude::v1::test;

    struct Wire {
        told: Mailbox<Event>,
        commands: Rc<RefCell<Vec<Command>>>,
        tab: Entity<SessionTab>,
    }

    impl Wire {
        fn new(told: &mut Told, terminal: Option<Entity<Terminal>>) -> Self {
            let mailbox = Mailbox::new();
            let commands = Rc::<RefCell<Vec<_>>>::default();
            let (hub, heard) = (told.hub.clone(), commands.clone());
            let connection = Connection::new(mailbox.clone(), move |command| {
                heard.borrow_mut().push(command);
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

        fn say(&self, told: &mut Told, events: impl IntoIterator<Item = Event>) {
            for event in events {
                self.told.send(event);
            }
            told.cx.executor().advance_clock(TOGETHER);
            told.cx.run_until_parked();
        }

        fn send(&self, told: &mut Told, text: &str) {
            told.cx.update(|window, cx| {
                self.tab.update(cx, |tab, cx| {
                    tab.composer
                        .update(cx, |composer, cx| composer.write(text, window, cx));
                    tab.send(false, window, cx);
                });
            });
            told.cx.run_until_parked();
        }

        fn sent(&self) -> Vec<String> {
            let commands = self.commands.borrow();
            let sent = commands.iter().filter_map(|command| match command {
                Command::Send { text, .. } => Some(text.clone()),
                _ => None,
            });
            sent.collect()
        }

        fn written(&self, told: &mut Told) -> String {
            self.tab
                .read_with(told.cx, |tab, cx| tab.composer.read(cx).text(cx))
        }

        fn activity(&self, told: &mut Told) -> Option<Activity> {
            told.hub
                .read_with(told.cx, |hub, _| Some(hub.live_session("gate")?.activity))
        }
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

        wire.send(&mut told, "Paint the post");
        assert_eq!(wire.sent().len(), 1);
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
        assert!(!wire.commands.borrow().contains(&Command::End));
        wire.say(&mut told, [Event::Began, Event::Over(Ending::Done)]);
        assert!(wire.commands.borrow().contains(&Command::End));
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
        let asked = Asked {
            key: "7".to_owned(),
            kind: PermissionKind::Tool,
            tool: "Bash".to_owned(),
            input: json!({"command": "cargo test"}),
            why: None,
            plan: None,
            lasting: Vec::new(),
        };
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
        assert_eq!(wire.commands.borrow()[..], [Command::Front(true)]);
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
        assert_eq!(wire.commands.borrow().last(), Some(&allowed));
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
            why: None,
            plan: None,
            lasting: Vec::new(),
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
        assert_eq!(wire.commands.borrow()[2..], [answered]);
        wire.say(&mut told, [Event::Settled("8".to_owned())]);

        wire.say(&mut told, [Event::Over(Ending::Done), Event::Gone(None)]);
        wire.tab.read_with(told.cx, |tab, cx| {
            assert!(!tab.is_linked() && tab.is_running(cx));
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
