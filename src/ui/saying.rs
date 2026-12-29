use super::parts::after;
use super::remarks::{At, Remark};
use super::resuming::is_ours;
use super::session::Notice;
use super::{Hub, HubEvent, now_ms};
use crate::agents::{Agent, launch};
use crate::board::Comment;
use crate::live::Activity;
use crate::terminal::Terminal;
use crate::wsl;
use gpui_kit::*;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const LOOKS_AGAIN: Duration = Duration::from_secs(1);
const PICTURE_LANDS: Duration = Duration::from_millis(600);
const PASTE_LANDS: Duration = Duration::from_millis(150);
const TURN_STARTS: Duration = Duration::from_secs(10);
pub const COMMAND_ENDS: Duration = Duration::from_millis(1500);
const NOT_HERE: &str = "Session not running in Lattice";
pub const NOT_READY: &str = "Agent not ready for messages yet";
pub const HAS_DRAFT: &str = "Send or clear the terminal text first";
static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub label: String,
    pub text: String,
    pub is_own: bool,
}

impl Piece {
    fn wrapped(&self) -> String {
        if self.is_own {
            return self.text.clone();
        }
        let from = self.label.replace(['"', '<', '>'], "'");
        format!(
            "<pasted_content from=\"{from}\">\n{}\n</pasted_content>",
            self.text
        )
    }
}

fn on_card(about: &Comment) -> String {
    let at = At::Board(about.on.clone(), about.at_ms);
    format!(
        "<board_comment on=\"{}\" at=\"{}\">\n{}\n</board_comment>",
        about.on.spot.name_in_a_tag(),
        about.at_ms,
        Remark::new(at, &about.quote).place(None).trim_end()
    )
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub number: u64,
    pub text: String,
    pub earlier: Vec<Self>,
    pub pieces: Vec<Piece>,
    pub beside: Option<String>,
    pub about: Option<Comment>,
    pub pictures: Vec<PathBuf>,
    pub takes_over: bool,
    pub accepts: Option<Notice>,
    pub at_ms: u64,
}

impl Message {
    pub fn new(text: String, pictures: Vec<PathBuf>) -> Self {
        Self {
            number: NEXT.fetch_add(1, Ordering::Relaxed),
            text,
            pictures,
            at_ms: now_ms(),
            ..Self::default()
        }
    }

    pub fn comment(about: Comment) -> Self {
        Self {
            about: Some(about.clone()),
            ..Self::new(about.words, Vec::new())
        }
    }

    pub fn is_comment(&self) -> bool {
        self.about.is_some() && self.earlier.iter().all(Self::is_comment)
    }

    pub fn is_about(&self, at_ms: u64) -> bool {
        let mut comments = self.comments().into_iter();
        comments.any(|about| about.at_ms == at_ms)
    }

    pub fn has_comments(&self) -> bool {
        !self.comments().is_empty()
    }

    pub fn comments(&self) -> Vec<&Comment> {
        let earlier = self.earlier.iter().flat_map(Self::comments);
        earlier.chain(&self.about).collect()
    }

    pub fn on_cards(&self) -> String {
        let told = self.comments().into_iter().map(on_card);
        told.collect::<Vec<_>>().join("\n\n")
    }

    fn joined(messages: &VecDeque<Self>) -> Option<Self> {
        let front = messages.front()?;
        let mut earlier = messages.iter().cloned().collect::<Vec<_>>();
        let pictures = earlier
            .iter_mut()
            .flat_map(|message| std::mem::take(&mut message.pictures))
            .collect();
        let mut told = None;
        for message in &mut earlier {
            if message.beside == told {
                message.beside = None;
            } else {
                told.clone_from(&message.beside);
            }
        }
        let last = earlier.pop()?;
        Some(Self {
            number: front.number,
            at_ms: front.at_ms,
            accepts: front.accepts,
            takes_over: messages.iter().any(|message| message.takes_over),
            earlier,
            pictures,
            ..last
        })
    }

    pub fn apart(mut self) -> Vec<Self> {
        let mut messages = std::mem::take(&mut self.earlier);
        messages.push(self);
        messages
    }

    pub fn is_command(&self) -> bool {
        self.about.is_none() && self.text.starts_with(['/', '!'])
    }

    fn laid_out(&self, piece: fn(&Piece) -> String, beside: Option<String>) -> String {
        let typed = Some(self.text.clone()).filter(|text| !text.is_empty());
        let (first, last) = match self.about.is_none() && self.text.starts_with('/') {
            true => (typed, None),
            false => (beside, typed),
        };
        let pieces = self.pieces.iter().map(piece);
        let parts = first.into_iter().chain(pieces).chain(last);
        parts.collect::<Vec<_>>().join("\n\n")
    }

    pub fn whole(&self) -> String {
        let about = self.about.as_ref().map(on_card);
        let own = self.laid_out(Piece::wrapped, about.or_else(|| self.beside.clone()));
        let earlier = self.earlier.iter().map(Self::whole);
        earlier.chain([own]).collect::<Vec<_>>().join("\n\n")
    }

    pub fn shown(&self) -> String {
        let own = self.laid_out(|piece| piece.text.clone(), None);
        let earlier = self.earlier.iter().map(Self::shown);
        earlier.chain([own]).collect::<Vec<_>>().join("\n\n")
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.pieces.is_empty() && self.pictures.is_empty()
    }
}

#[derive(Default)]
pub struct Queue {
    pub(super) terminal: Option<WeakEntity<Terminal>>,
    texts: VecDeque<Message>,
    typed_at: Option<u64>,
    waiting: Option<Task<()>>,
}

impl Queue {
    fn due(&mut self, state: Option<(Activity, u64)>) -> Option<Message> {
        let (activity, since) = state?;
        let first = self.texts.front()?;
        let has_failed = activity == Activity::Failed && since > first.at_ms;
        if !rests(activity) || has_failed || self.typed_at == Some(since) {
            return None;
        }
        let text = self.texts.pop_front()?;
        self.typed_at = Some(since);
        Some(text)
    }
}

pub(super) fn written(messages: impl IntoIterator<Item = Message>) -> Vec<String> {
    let messages = messages.into_iter().flat_map(Message::apart);
    let messages = messages.filter(|message| message.about.is_none() && !is_ours(&message.text));
    let texts = messages.flat_map(|message| {
        let text = message.shown();
        let pictures = message.pictures.into_iter();
        let pictures = pictures.map(|path| path.display().to_string());
        [text].into_iter().chain(pictures)
    });
    texts.filter(|text| !text.is_empty()).collect()
}

pub fn rests(activity: Activity) -> bool {
    matches!(
        activity,
        Activity::Waiting | Activity::Idle | Activity::Finished | Activity::Failed
    )
}

pub(super) fn type_into(
    terminal: &Entity<Terminal>,
    message: &Message,
    cx: &mut App,
) -> Result<(), String> {
    if !terminal.read(cx).takes_a_paste() {
        return Err(NOT_READY.to_owned());
    }
    let pictures = message.pictures.iter();
    let mut pieces = pictures
        .map(|path| (terminal.read(cx).seen(path), PICTURE_LANDS))
        .chain(Some((message.whole(), PASTE_LANDS)).filter(|(text, _)| !text.is_empty()))
        .collect::<VecDeque<_>>();
    let mut wait = PASTE_LANDS;
    if let Some((first, lands)) = pieces.pop_front() {
        terminal.update(cx, |terminal, cx| terminal.paste_text(&first, cx));
        wait = lands;
    }
    let pasted = terminal.downgrade();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(wait).await;
        for (piece, lands) in pieces {
            pasted
                .update(cx, |terminal, cx| terminal.paste_text(&piece, cx))
                .ok();
            cx.background_executor().timer(lands).await;
        }
        pasted.update(cx, |terminal, _| terminal.send()).ok();
    })
    .detach();
    Ok(())
}

pub(super) fn type_comment(
    terminal: &Entity<Terminal>,
    agent: Agent,
    message: &Message,
    cx: &mut App,
) {
    terminal.update(cx, |terminal, cx| {
        terminal.paste_text(&message.whole(), cx);
        terminal.hold(agent, String::new());
    });
    let pasted = terminal.downgrade();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(PASTE_LANDS).await;
        let typing = pasted.update(cx, |terminal, cx| {
            terminal.send();
            terminal.let_go(cx)
        });
        if let Ok(typing) = typing {
            typing.await;
        }
    })
    .detach();
}

pub fn as_a_prompt(text: String) -> String {
    let one_word = !text.contains(char::is_whitespace) && !text.starts_with('/');
    if one_word || text.starts_with('-') {
        format!(" {text}")
    } else {
        text
    }
}

impl Hub {
    pub fn terminal_of(&self, id: &str, cx: &App) -> Option<Entity<Terminal>> {
        self.terminals
            .get(id)?
            .upgrade()
            .filter(|terminal| terminal.read(cx).exit_code().is_none())
    }

    pub(super) fn state_of(&self, id: &str) -> Option<(Activity, u64)> {
        let mut known = self.live.sessions.iter().chain(&self.live.hidden);
        let live = known
            .find(|session| session.id == id)
            .map(|session| (session.turn(), session.since_ms));
        let told = self
            .links
            .get(id)
            .map(|link| (link.activity, link.since_ms));
        match live {
            Some((Activity::NeedsYou, _)) => live,
            _ => told.or(live),
        }
    }

    fn seen_in_terminal(&self, id: &str, cx: &App) -> Option<(Activity, u64)> {
        let agent = self.session(id)?.agent;
        let terminal = self.terminal_of(id, cx)?;
        let activity = terminal.read(cx).seems(agent)?;
        Some((activity, 0))
    }

    pub(super) fn turn_of(&self, id: &str, cx: &App) -> Option<(Activity, u64)> {
        self.state_of(id).or_else(|| self.seen_in_terminal(id, cx))
    }

    pub(super) fn is_typing(&self, id: &str, cx: &App) -> bool {
        let typed_at = self.held.get(id).and_then(|queue| queue.typed_at);
        typed_at.is_some() && typed_at == self.turn_of(id, cx).map(|(_, since)| since)
    }

    fn known_state(&self, id: &str, cx: &App) -> Result<Activity, String> {
        self.turn_of(id, cx)
            .map(|(activity, _)| activity)
            .ok_or_else(|| "Session status isn't available yet. Try again shortly".to_owned())
    }

    pub(super) fn say_to(
        &mut self,
        id: &str,
        text: String,
        cx: &mut Context<Self>,
    ) -> Result<bool, String> {
        self.send_to(id, Message::new(text, Vec::new()), cx)
    }

    pub(super) fn send_to(
        &mut self,
        id: &str,
        message: Message,
        cx: &mut Context<Self>,
    ) -> Result<bool, String> {
        let terminal = self.terminal_of(id, cx);
        let is_asleep = self.is_asleep(id);
        let is_waking = |terminal: &Entity<Terminal>| terminal.read(cx).held().is_some();
        match &terminal {
            _ if is_asleep || terminal.as_ref().is_some_and(is_waking) => {}
            None if !self.has_taken_over(id) => return Err(NOT_HERE.to_owned()),
            Some(terminal)
                if !message.takes_over
                    && rests(self.known_state(id, cx)?)
                    && !terminal.read(cx).takes_a_paste() =>
            {
                return Err(NOT_READY.to_owned());
            }
            _ => {}
        }
        let terminal = terminal.map(|terminal| terminal.downgrade());
        let queue = self.held.entry(id.to_owned()).or_default();
        if queue.terminal != terminal {
            queue.terminal = terminal;
            queue.typed_at = None;
        }
        queue.texts.push_back(message);
        if is_asleep {
            cx.emit(HubEvent::Wake(id.to_owned()));
        }
        self.type_held(cx);
        Ok(self
            .held
            .get(id)
            .is_some_and(|queue| !queue.texts.is_empty()))
    }

    pub(super) fn held_for(&self, id: &str) -> impl Iterator<Item = &Message> {
        self.held.get(id).into_iter().flat_map(|queue| &queue.texts)
    }

    pub(super) fn waiting_for(&self, id: &str) -> impl Iterator<Item = &String> {
        self.held_for(id).map(|message| &message.text)
    }

    pub(super) fn take_back(&mut self, id: &str) -> Vec<Message> {
        let queue = self.held.get_mut(id).into_iter();
        queue
            .flat_map(|queue| std::mem::take(&mut queue.texts))
            .collect()
    }

    pub(super) fn unsay(
        &mut self,
        id: &str,
        number: u64,
        cx: &mut Context<Self>,
    ) -> Option<Message> {
        cx.notify();
        let texts = &mut self.held.get_mut(id)?.texts;
        let at = texts.iter().position(|message| message.number == number)?;
        texts.remove(at)
    }

    pub(super) fn know_comments(&mut self, id: &str, known: &[Comment]) {
        let texts = self.held.get_mut(id).map(|queue| &mut queue.texts);
        let texts = texts.into_iter().flatten();
        for about in texts.filter_map(|message| message.about.as_mut()) {
            if let Some(now) = known.iter().find(|now| now.at_ms == about.at_ms) {
                about.clone_from(now);
            }
        }
    }

    fn hears_comments(&self, id: &str) -> bool {
        self.links.contains_key(id) && !self.has_taken_over(id)
    }

    pub(super) fn put_in_place_of(
        &mut self,
        id: &str,
        number: u64,
        other: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(queue) = self.held.get_mut(id) else {
            return;
        };
        let at = |number| queue.texts.iter().position(|one| one.number == number);
        if let Some((from, to)) = at(number).zip(at(other))
            && let Some(message) = queue.texts.remove(from)
        {
            queue.texts.insert(to, message);
            cx.notify();
        }
    }

    pub(super) fn say_now(
        &mut self,
        id: &str,
        only: Option<u64>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let is_resting = self
            .turn_of(id, cx)
            .is_some_and(|(activity, _)| rests(activity));
        let stays = |message: &Message| only.is_some_and(|number| message.number != number);
        let going = self.held_for(id).filter(|message| !stays(message));
        let Some(mut message) = Message::joined(&going.cloned().collect()) else {
            return Ok(());
        };
        let goes_by_itself = message.is_comment() && self.hears_comments(id);
        let terminal = self
            .terminal_of(id, cx)
            .filter(|_| !self.has_taken_over(id) && !goes_by_itself);
        let has_draft = |terminal: &Entity<Terminal>| terminal.read(cx).unsent().is_some();
        if terminal.as_ref().is_some_and(has_draft) {
            return Err(HAS_DRAFT.to_owned());
        }
        let Some(queue) = self.held.get_mut(id) else {
            return Ok(());
        };
        if is_resting {
            queue.texts.retain(stays);
            message.at_ms = now_ms();
            queue.texts.push_front(message);
            self.type_held(cx);
        } else {
            if let Some(terminal) = &terminal {
                type_into(terminal, &message, cx)?;
            }
            queue.texts.retain(stays);
            cx.emit(match terminal {
                Some(_) => HubEvent::Typed(id.to_owned(), message),
                None => HubEvent::Deliver(id.to_owned(), message),
            });
        }
        cx.notify();
        Ok(())
    }

    pub(super) fn type_held(&mut self, cx: &mut Context<Self>) {
        let awake = self.held.keys().filter(|id| !self.is_asleep(id));
        for id in awake.cloned().collect::<Vec<_>>() {
            let hears_comments = self.hears_comments(&id);
            let state = match self.links.get(&id) {
                Some(link) if link.takes_words => Some((Activity::Idle, link.since_ms)),
                _ => self.turn_of(&id, cx),
            };
            let Some(queue) = self.held.get_mut(&id) else {
                continue;
            };
            let terminal = queue.terminal.as_ref().and_then(WeakEntity::upgrade);
            let terminal = terminal.filter(|terminal| terminal.read(cx).exit_code().is_none());
            let by_tab = self.links.get(&id).is_some_and(|link| link.has_taken_over);
            if terminal.is_none() && !by_tab {
                self.held.remove(&id);
                continue;
            }
            let takes_over = queue.texts.front().is_some_and(|first| first.takes_over);
            let is_comment = queue.texts.front().is_some_and(Message::is_comment);
            let is_free = |terminal: &Entity<Terminal>| {
                let terminal = terminal.read(cx);
                terminal.held().is_none()
                    && terminal.takes_a_paste()
                    && terminal.unsent().is_none()
                    && (!is_comment || terminal.has_prompt())
            };
            let is_ready = by_tab
                || takes_over
                || is_comment && hears_comments
                || terminal.as_ref().is_some_and(is_free);
            if is_ready && let Some(message) = queue.due(state) {
                let wait = if message.is_command() {
                    COMMAND_ENDS
                } else {
                    TURN_STARTS
                };
                match &terminal {
                    Some(terminal) if !by_tab && !takes_over && !is_comment => {
                        if type_into(terminal, &message, cx).is_err() {
                            continue;
                        }
                        cx.emit(HubEvent::Typed(id.clone(), message));
                    }
                    _ => cx.emit(HubEvent::Deliver(id.clone(), message)),
                }
                let session = id.clone();
                let waited = cx.background_executor().timer(wait);
                queue.waiting = Some(after(waited, cx, move |this, (), cx| {
                    if let Some(queue) = this.held.get_mut(&session) {
                        queue.typed_at = None;
                    }
                    this.type_held(cx);
                }));
            }
        }
        self.held
            .retain(|_, queue| !queue.texts.is_empty() || queue.typed_at.is_some());
        let has_draft = |queue: &Queue| {
            let terminal = queue.terminal.as_ref().and_then(WeakEntity::upgrade);
            let is_comment = queue.texts.front().is_some_and(Message::is_comment);
            terminal.is_some_and(|terminal| {
                let terminal = terminal.read(cx);
                terminal.unsent().is_some() || is_comment && !terminal.has_prompt()
            })
        };
        let mut held = self.held.iter();
        let looks_again = held.any(|(id, queue)| self.state_of(id).is_none() || has_draft(queue));
        self._looking_again = looks_again.then(|| {
            let waited = cx.background_executor().timer(LOOKS_AGAIN);
            after(waited, cx, |this, (), cx| this.type_held(cx))
        });
        if self.keep_held() {
            self.save_state(cx);
        }
    }

    pub(super) fn keep_held(&mut self) -> bool {
        let held = self.held.iter();
        let held = held.map(|(id, queue)| (id.clone(), written(queue.texts.iter().cloned())));
        let held = held.filter(|(_, texts)| !texts.is_empty());
        let unsent = held.map(|(id, texts)| (id, texts.join("\n\n"))).collect();
        std::mem::replace(&mut self.state.unsent, unsent) != self.state.unsent
    }

    pub(super) fn hand_on(&mut self, old: &str, new: &str) {
        if let Some(queue) = self.held.remove(old) {
            let mut queue = Queue {
                typed_at: None,
                ..queue
            };
            queue.texts.retain(|message| message.about.is_none());
            self.held.insert(new.to_owned(), queue);
        }
    }

    pub(super) fn interrupt(&mut self, id: &str, cx: &mut Context<Self>) -> Result<(), String> {
        let terminal = self.terminal_of(id, cx);
        if terminal.is_none() && !self.has_taken_over(id) {
            return Err(NOT_HERE.to_owned());
        }
        match self.known_state(id, cx)? {
            Activity::Working | Activity::Stalled => {
                match terminal {
                    Some(terminal) => terminal.read(cx).write(b"\x1b"),
                    None => cx.emit(HubEvent::Interrupt(id.to_owned())),
                }
                Ok(())
            }
            Activity::NeedsYou => {
                Err("Session not interrupted. Answer the pending request first".to_owned())
            }
            _ => Err("No turn running".to_owned()),
        }
    }

    pub(super) fn can_be_told(&self, agent: Agent, folder: Option<&Path>) -> Result<(), String> {
        let inside_wsl = folder.and_then(wsl::split).is_some();
        if !self.on(agent.key()) || !(inside_wsl || self.is_installed(agent)) {
            return Err(format!("{} is not set up in Lattice", agent.name()));
        }
        let through_cmd = !inside_wsl
            && launch::binary(agent, &self.paths.home)
                .is_some_and(|program| program.extension().is_some_and(|end| end == "cmd"));
        if through_cmd {
            return Err(format!(
                "Start {} without a message, then send it once the agent is running",
                agent.name()
            ));
        }
        Ok(())
    }

    pub(super) fn continue_with(
        &mut self,
        id: &str,
        text: String,
        cx: &mut Context<Self>,
    ) -> Result<bool, String> {
        if self.runs_here(id, cx) || self.is_asleep(id) {
            return self.say_to(id, text, cx);
        }
        let session = self.session(id).ok_or("Session history not read yet")?;
        if self.job(id).is_some() {
            return Err("Session runs in the background. Open it first".to_owned());
        }
        if self.live_session(id).is_some() {
            return Err("Session running outside Lattice".to_owned());
        }
        if let Some(problem) = launch::keeps_from_going_on(session) {
            return Err(problem.to_owned());
        }
        self.can_be_told(session.agent, session.cwd.as_deref())?;
        self.first_words.insert(id.to_owned(), as_a_prompt(text));
        Ok(false)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::agents::text;
    use crate::live::LiveSession;
    use crate::terminal::Launch;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use std::collections::HashMap;
    use std::prelude::v1::test;

    pub fn echoing() -> Launch {
        #[cfg(windows)]
        crate::lsp::process::end_all_with_the_tests();
        let (program, args): (&str, &[&str]) = if cfg!(windows) {
            (
                "powershell.exe",
                &[
                    "-NoProfile",
                    "-Command",
                    "[Console]::Write([string][char]27 + '[?2004h'); \
                     while ($true) { 'heard ' + [Console]::ReadLine() }",
                ],
            )
        } else {
            ("sh", &["-c", "printf '\\033[?2004h'; exec cat"])
        };
        Launch {
            program: program.to_owned(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            cwd: None,
            env: HashMap::new(),
            image_paste: b"",
        }
    }

    pub fn live(id: &str, activity: Activity, since_ms: u64) -> LiveSession {
        LiveSession {
            id: id.to_owned(),
            agent: Some(Agent::Claude),
            activity,
            title: String::new(),
            cwd: None,
            branch: None,
            doing: None,
            model: None,
            account: None,
            since_ms,
            context_tokens: None,
            tasks: (0, 0),
            headless: false,
            beacon: None,
            wsl: None,
            lattice: None,
        }
    }

    fn now(told: &mut Told, activity: Activity, since_ms: u64) {
        told.hub.clone().update(told.cx, |hub, cx| {
            hub.live.sessions = vec![live("a", activity, since_ms)];
            hub.type_held(cx);
        });
    }

    fn say(told: &mut Told, text: &str) -> Result<bool, String> {
        told.hub
            .clone()
            .update(told.cx, |hub, cx| hub.say_to("a", text.to_owned(), cx))
    }

    fn interrupt(told: &mut Told) -> Result<(), String> {
        told.hub
            .clone()
            .update(told.cx, |hub, cx| hub.interrupt("a", cx))
    }

    fn waiting(told: &mut Told) -> usize {
        told.hub.read_with(told.cx, |hub, _| {
            hub.held.get("a").map_or(0, |queue| queue.texts.len())
        })
    }

    #[gpui_kit::test]
    fn a_message_waits_for_the_turn_to_end(cx: &mut TestAppContext) {
        let mut told = Told::new("saying", cx);
        assert_eq!(say(&mut told, "early"), Err(NOT_HERE.to_owned()));
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        told.hub.clone().update(told.cx, |hub, _| {
            hub.terminals.insert("a".to_owned(), terminal.downgrade());
        });
        told.until(|cx| terminal.read_with(cx, |terminal, _| terminal.takes_a_paste()));
        assert!(say(&mut told, "unknown").is_err());

        now(&mut told, Activity::Working, 1);
        assert_eq!(say(&mut told, "first"), Ok(true));
        assert_eq!(say(&mut told, "second"), Ok(true));
        assert_eq!(interrupt(&mut told), Ok(()));
        now(&mut told, Activity::NeedsYou, 2);
        assert!(interrupt(&mut told).is_err());
        assert_eq!(waiting(&mut told), 2);

        now(&mut told, Activity::Finished, 3);
        assert_eq!(waiting(&mut told), 1);
        now(&mut told, Activity::Finished, 3);
        assert_eq!(waiting(&mut told), 1);
        assert!(interrupt(&mut told).is_err());
        told.until(|cx| {
            terminal.read_with(cx, |terminal, _| terminal.last_lines(20).contains("first"))
        });
        now(&mut told, Activity::Working, 4);
        now(&mut told, Activity::Finished, 5);
        assert_eq!(waiting(&mut told), 0);

        let types = |told: &mut Told| {
            told.hub
                .read_with(told.cx, |hub, cx| hub.is_typing("a", cx))
        };
        now(&mut told, Activity::Working, 10);
        now(&mut told, Activity::Finished, 11);
        assert!(!types(&mut told));
        assert_eq!(say(&mut told, "/effort high"), Ok(false));
        assert!(types(&mut told));
        assert_eq!(say(&mut told, "after it"), Ok(true));
        told.cx.executor().advance_clock(COMMAND_ENDS);
        told.cx.run_until_parked();
        assert_eq!(waiting(&mut told), 0);

        let say_now = |told: &mut Told, at: Option<usize>| {
            told.hub.clone().update(told.cx, |hub, cx| {
                let number = at.map(|at| hub.held["a"].texts[at].number);
                hub.say_now("a", number, cx)
            })
        };
        now(&mut told, Activity::Working, 12);
        assert_eq!(say(&mut told, "third"), Ok(true));
        assert_eq!(say(&mut told, "fourth"), Ok(true));
        assert_eq!(say_now(&mut told, Some(1)), Ok(()));
        assert_eq!(waiting(&mut told), 1);
        told.until(|cx| {
            terminal.read_with(cx, |terminal, _| terminal.last_lines(20).contains("fourth"))
        });
        std::thread::sleep(Duration::from_millis(5));
        now(&mut told, Activity::Failed, now_ms());
        assert_eq!(waiting(&mut told), 1);
        assert_eq!(say_now(&mut told, Some(0)), Ok(()));
        assert_eq!(waiting(&mut told), 0);

        now(&mut told, Activity::Working, 13);
        assert_eq!(say(&mut told, "fifth"), Ok(true));
        assert_eq!(say(&mut told, "sixth"), Ok(true));
        let gone = told.hub.clone().update(told.cx, |hub, cx| {
            let first = hub.held["a"].texts[0].number;
            assert!(hub.unsay("a", first, cx).is_some());
            hub.unsay("a", first, cx)
        });
        assert_eq!((gone, waiting(&mut told)), (None, 1));
        assert_eq!(say(&mut told, "seventh"), Ok(true));
        let joined = Message::joined(
            &told
                .hub
                .read_with(told.cx, |hub, _| hub.held["a"].texts.clone()),
        );
        assert_eq!(joined.unwrap().shown(), "sixth\n\nseventh");
        assert_eq!(say_now(&mut told, None), Ok(()));
        assert_eq!(waiting(&mut told), 0);

        now(&mut told, Activity::Working, 6);
        assert_eq!(say(&mut told, "never"), Ok(true));
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        now(&mut told, Activity::Finished, 7);
        assert_eq!(waiting(&mut told), 0);
        assert_eq!(say(&mut told, "late"), Err(NOT_HERE.to_owned()));
        drop(terminal);
        told.end();
    }

    #[gpui_kit::test]
    fn a_message_waits_for_what_is_being_written_and_follows_the_session(cx: &mut TestAppContext) {
        let mut told = Told::new("saying-later", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        told.hub.clone().update(told.cx, |hub, _| {
            hub.terminals.insert("a".to_owned(), terminal.downgrade());
        });
        told.until(|cx| terminal.read_with(cx, |terminal, _| terminal.takes_a_paste()));
        now(&mut told, Activity::Working, 1);
        assert_eq!(say(&mut told, "first"), Ok(true));
        let write = |told: &mut Told, draft: &str| {
            let screen = format!("\x1b[2J\x1b[H{}\r\n❯ {draft}", "─".repeat(60));
            terminal.update(told.cx, |terminal, cx| terminal.feed(screen.as_bytes(), cx));
        };
        write(&mut told, "mend the gate");
        now(&mut told, Activity::Finished, 2);
        assert_eq!(waiting(&mut told), 1);
        write(&mut told, "");
        told.cx.executor().advance_clock(LOOKS_AGAIN);
        told.cx.run_until_parked();
        assert_eq!(waiting(&mut told), 0);

        now(&mut told, Activity::Working, 3);
        assert_eq!(say(&mut told, "second"), Ok(true));
        told.hub.clone().update(told.cx, |hub, _| {
            hub.hand_on("a", "b");
            assert_eq!(hub.waiting_for("a").count(), 0);
            assert_eq!(hub.waiting_for("b").next().unwrap(), "second");
        });
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop(terminal);
        told.end();
    }

    #[gpui_kit::test]
    fn a_waiting_message_can_be_moved_before_another(cx: &mut TestAppContext) {
        let mut told = Told::new("moved", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        told.hub.clone().update(told.cx, |hub, _| {
            hub.terminals.insert("a".to_owned(), terminal.downgrade());
        });
        told.until(|cx| terminal.read_with(cx, |terminal, _| terminal.takes_a_paste()));
        now(&mut told, Activity::Working, 1);
        for text in ["oil", "sand", "paint"] {
            assert_eq!(say(&mut told, text), Ok(true));
        }
        let mut put = |from: usize, to: usize| {
            told.hub.clone().update(told.cx, |hub, cx| {
                let numbers = hub.held_for("a").map(|message| message.number);
                let numbers = numbers.collect::<Vec<_>>();
                hub.put_in_place_of("a", numbers[from], numbers[to], cx);
                hub.waiting_for("a").cloned().collect::<Vec<_>>()
            })
        };
        assert_eq!(put(2, 0), ["paint", "oil", "sand"]);
        assert_eq!(put(0, 1), ["oil", "paint", "sand"]);
        assert_eq!(put(1, 1), ["oil", "paint", "sand"]);
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop(terminal);
        told.end();
    }

    #[test]
    fn what_goes_along_is_sent_and_only_what_you_added_is_shown() {
        let mut message = Message::new("Mend the gate".to_owned(), Vec::new());
        message.beside = Some("<open_file>\nOpen: gate.rs\n</open_file>".to_owned());
        assert_eq!(
            message.whole(),
            "<open_file>\nOpen: gate.rs\n</open_file>\n\nMend the gate"
        );
        assert_eq!(message.shown(), "Mend the gate");
        message.pieces.push(Piece {
            label: "Pasted <text>".to_owned(),
            text: "The hinge is bent".to_owned(),
            is_own: false,
        });
        let saved = text::spoken(&message.whole()).unwrap();
        assert_eq!(saved, "The hinge is bent\n\nMend the gate");
        assert_eq!(message.shown(), saved);
        message.text = "/review".to_owned();
        assert!(
            message
                .whole()
                .starts_with("/review\n\n<pasted_content from=\"Pasted 'text'\">")
        );
    }

    #[test]
    fn messages_sent_together_keep_their_own_files_and_pastes() {
        let message = |text: &str, file: &str, pasted: &str| Message {
            beside: Some(format!("<open_file>\n{file}\n</open_file>")),
            pieces: vec![Piece {
                label: "Pasted".to_owned(),
                text: pasted.to_owned(),
                is_own: false,
            }],
            ..Message::new(text.to_owned(), vec![PathBuf::from(file)])
        };
        let messages = [
            message("Mend it", "gate.rs", "# AGENTS.md instructions"),
            message("Oil it", "gate.rs", "the hinge"),
            message("Paint it", "post.rs", "the colour"),
        ];
        let joined = Message::joined(&messages.clone().into()).unwrap();
        let pasted =
            |text: &str| format!("<pasted_content from=\"Pasted\">\n{text}\n</pasted_content>");
        let parts = [
            "<open_file>\ngate.rs\n</open_file>".to_owned(),
            pasted("# AGENTS.md instructions"),
            "Mend it".to_owned(),
            pasted("the hinge"),
            "Oil it".to_owned(),
            "<open_file>\npost.rs\n</open_file>".to_owned(),
            pasted("the colour"),
            "Paint it".to_owned(),
        ];
        assert_eq!(joined.whole(), parts.join("\n\n"));
        assert_eq!(text::spoken(&joined.whole()).unwrap(), joined.shown());
        assert_eq!(joined.pictures.len(), 3);
        let apart = joined.apart();
        let texts = apart.iter().map(|message| message.text.as_str());
        assert_eq!(texts.collect::<Vec<_>>(), ["Mend it", "Oil it", "Paint it"]);
        assert_eq!(apart[1].pieces, messages[1].pieces);
    }

    #[test]
    fn a_word_that_could_be_a_command_is_kept_a_message() {
        assert_eq!(as_a_prompt("update".to_owned()), " update");
        assert_eq!(as_a_prompt("--help me".to_owned()), " --help me");
        assert_eq!(as_a_prompt("/compact".to_owned()), "/compact");
        assert_eq!(as_a_prompt("fix it".to_owned()), "fix it");
    }
}
