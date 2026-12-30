use super::aside::ASIDE;
use super::glance::Glance;
use super::link::Notice;
use super::{SessionEvent, SessionTab};
use crate::agents::steps::Ending;
use crate::agents::{Agent, launch};
use crate::board::Comment;
use crate::direct::claude::SAY_ONE_LINE;
use crate::direct::{Offer, aside};
use crate::files;
use crate::live::Activity;
use crate::standing::{Doing, Standing};
use crate::theme::{Ink, corner, ink, mono};
use crate::ui::cast::model_name;
use crate::ui::composer::{Adding, Beside, Composer, ComposerEvent, Situation, place, quoted};
use crate::ui::context::{self, Fill};
use crate::ui::floating::GAP;
use crate::ui::links::on_link;
use crate::ui::motion::comes;
use crate::ui::nearby::Nearby;
use crate::ui::parts::{HubExt, Pressed};
use crate::ui::resuming::is_ours;
use crate::ui::saying::{Message, NOT_READY, as_a_prompt, type_into};
use crate::ui::scroll::Scrolls;
use crate::ui::session_details::SessionDetails;
use crate::ui::standing::Words;
use crate::ui::viewer::media::linked;
use crate::ui::{Open, drag, icon, near_limit, now_ms, state_mark, tool};
use crate::worktime::dollars;
use beacon_core::Request;
use beacon_core::prompts::PromptPath;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::text::TextView;
use gpui_kit::component::{StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::PathBuf;

fn note(text: impl Into<SharedString>, ink: &Ink) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .text_color(ink.muted)
        .child(text.into())
}

#[derive(Clone)]
struct CarriedMessage {
    number: u64,
    text: SharedString,
}

impl Render for CarriedMessage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        drag::chip(self.text.clone(), cx)
    }
}

pub(super) fn so_far(began: u64) -> Option<String> {
    let minutes = now_ms().saturating_sub(began) / 60_000;
    (minutes > 0).then(|| match minutes {
        ..60 => format!("{minutes}m"),
        _ => format!("{}h {}m", minutes / 60, minutes % 60),
    })
}

pub(super) fn beside(words: &str, time: Option<String>) -> String {
    match time {
        Some(time) => format!("{words} · {time}"),
        None => words.to_owned(),
    }
}

impl SessionTab {
    pub(super) fn message_box(
        hub: &Entity<super::Hub>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<Composer>, Subscription) {
        let composer = cx.new(|cx| Composer::new(hub.clone(), window, cx));
        let heard = cx.subscribe_in(
            &composer,
            window,
            |this, _, event, window, cx| match event {
                ComposerEvent::Changed => {
                    this.reached = None;
                    if this.composer.read(cx).is_empty(cx) {
                        this.direct.notice = None;
                    } else if this.problem.is_none() && !this.can_take_over(cx) {
                        this.wake(cx);
                    }
                    this.get_ahead(cx);
                    this.keep_draft(cx);
                    this.note_tab(cx);
                    cx.emit(SessionEvent::Changed);
                }
                ComposerEvent::LooksAround => cx.emit(SessionEvent::LooksAround),
                ComposerEvent::Beside => {
                    this.tell_beside(cx);
                    cx.notify();
                }
                ComposerEvent::Send { now } => this.send(*now, window, cx),
                ComposerEvent::Call => this.call_or_hang_up(window, cx),
                ComposerEvent::Stop => this.stop_turn(window, cx),
                ComposerEvent::Recall(by) => {
                    let said = this.conversation.said();
                    this.composer
                        .update(cx, |composer, cx| composer.recall(&said, *by, window, cx));
                }
                ComposerEvent::Model(model) => {
                    this.pick_model(Some(model.clone()), None, window, cx)
                }
                ComposerEvent::Effort(effort) => {
                    this.pick_model(None, Some(effort.clone()), window, cx)
                }
                ComposerEvent::Speed(speed) => this.pick_speed(speed.clone(), window, cx),
                ComposerEvent::Mode(mode) => this.pick_mode(mode.clone(), cx),
                ComposerEvent::NextMode => this.next_mode(cx),
                ComposerEvent::Act(act) => this.act(*act, window, cx),
            },
        );
        (composer, heard)
    }

    pub(super) fn show_offers(&self, cx: &mut Context<Self>) {
        let mut offers = self.direct.offers.clone();
        if self.agent.is_some_and(aside::is_possible)
            && let Some(commands) = &mut offers.commands
        {
            commands.retain(|known| known.key != ASIDE);
            commands.push(Offer {
                key: ASIDE.to_owned(),
                name: ASIDE.to_owned(),
                about: "Ask a side question".to_owned(),
                opens_terminal: false,
            });
        }
        self.composer
            .update(cx, |composer, cx| composer.know(offers, cx));
    }

    pub(super) fn keep_draft(&self, cx: &mut Context<Self>) {
        if let Some(id) = &self.id {
            let composer = self.composer.read(cx);
            let (draft, pictures) = (composer.draft(cx), composer.pictures());
            let notes = composer.notes();
            self.hub.update(cx, |hub, cx| {
                for note in &notes {
                    hub.forget_note(note, cx);
                }
                hub.keep_draft(id, draft, cx);
                hub.keep_draft_pictures(id, pictures, cx);
            });
        }
    }

    pub(super) fn bring_draft(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self
            .id
            .as_ref()
            .filter(|_| self.composer.read(cx).is_empty(cx))
        else {
            return;
        };
        let state = &self.hub.read(cx).state;
        let draft = state.drafts.get(id).cloned();
        let pictures = state.draft_pictures.get(id).cloned().unwrap_or_default();
        if let Some(draft) = draft {
            self.composer
                .update(cx, |composer, cx| composer.write(&draft, window, cx));
        }
        if pictures.is_empty() {
            return;
        }
        let (left, gone) = pictures
            .into_iter()
            .partition::<Vec<_>, _>(|path| path.is_file());
        self.composer
            .update(cx, |composer, cx| composer.attach(&left, cx));
        if !gone.is_empty() {
            let gone = gone.iter().map(|path| files::name(path));
            let gone = gone.collect::<Vec<_>>().join(", ");
            self.hub
                .fail(format!("No longer there, so not attached: {gone}"), cx);
        }
    }

    pub(super) fn is_open_here(&self) -> bool {
        self.terminal.is_some() || self.has_taken_over()
    }

    pub(super) fn takes_messages(&self, cx: &App) -> bool {
        self.agent.is_some() && self.is_running(cx) && self.reading
    }

    pub(super) fn can_go_on(&self, cx: &App) -> bool {
        self.reading && self.can_continue(cx)
    }

    pub(super) fn rests(&self, cx: &App) -> bool {
        (!self.is_running(cx) || self.is_asleep(cx))
            && self.job(cx).is_none()
            && self.activity(cx).is_none()
            && self.elsewhere(cx).is_none()
            && !self.is_awaited()
    }

    pub(super) fn can_continue(&self, cx: &App) -> bool {
        self.rests(cx)
            && self.problem.is_none()
            && self.record(cx).is_some_and(|session| {
                let hub = self.hub.read(cx);
                let folder = session.cwd.as_deref();
                launch::can_resume(session) && hub.can_be_told(session.agent, folder).is_ok()
            })
    }

    pub(super) fn go_on(&mut self, message: Message, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_asleep(cx) && self.needs_proof(cx) {
            return self.once_proven(window, cx, |this, window, cx| {
                this.go_on(message, window, cx);
            });
        }
        if self.can_take_over(cx) {
            self.clear_box(window, cx);
            return self.take_over(message, window, cx);
        }
        if self.is_asleep(cx) {
            return self.tell(message, false, window, cx);
        }
        let Some(id) = self.id.clone() else {
            return;
        };
        let waits = !message.pictures.is_empty();
        if !waits {
            let words = as_a_prompt(message.whole());
            self.hub
                .update(cx, |hub, _| hub.first_words.insert(id, words));
        }
        self.terminal = None;
        self.launch(window, cx);
        if self.terminal.is_some() {
            if waits {
                self.goes_on(true, cx);
                self.look_at_place(cx);
                self.say_once_up(message, window, cx);
            } else {
                self.clear_box(window, cx);
                self.show_said(&message);
            }
            (self.reading, self.awaits) = (true, None);
            cx.emit(SessionEvent::Changed);
        }
    }

    pub(super) fn clear_box(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer
            .update(cx, |composer, cx| composer.clear(window, cx));
        self.keep_draft(cx);
    }

    fn tell(&mut self, message: Message, now: bool, window: &mut Window, cx: &mut Context<Self>) {
        let is_owned = self.has_taken_over();
        if !self.direct.picked.is_empty() && !message.takes_over && !is_owned {
            self.direct.picked.clear();
            self.direct.failed = Some("Live conversations is off, so the selected settings won't apply. Send again to use the terminal's settings".to_owned());
            return cx.notify();
        }
        let told = match (&self.id, self.terminal.clone()) {
            _ if now && is_owned => {
                self.deliver(message.clone(), cx);
                Ok(false)
            }
            (id, Some(terminal)) if now => {
                let typed = self.hub.update(cx, |hub, cx| {
                    hub.type_now(id.as_deref(), &terminal, &message, cx)
                });
                typed.map(|()| {
                    self.show_said(&message);
                    false
                })
            }
            (None, Some(terminal)) => type_into(&terminal, &message, cx).map(|()| {
                self.show_said(&message);
                false
            }),
            (Some(id), _) => {
                let id = id.clone();
                self.hub
                    .update(cx, |hub, cx| hub.send_to(&id, message.clone(), cx))
            }
            _ => return,
        };
        match told {
            Ok(waits) => {
                self.place.message_sent();
                self.clear_box(window, cx);
                self.direct.failed = self.direct.failed.take().filter(|_| waits);
                self.list.set_follow_mode(FollowMode::Tail);
                if !waits && !is_owned && !message.takes_over {
                    self.show_what_opens(&message.text, window, cx);
                }
            }
            Err(problem) => self.hub.fail(problem, cx),
        }
        cx.notify();
    }

    pub(super) fn show_what_opens(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if text.starts_with('/') && self.reading && self.answers_in_terminal(text) {
            self.turn(window, cx);
            self.awaits = Some(now_ms());
        }
    }

    fn answers_in_terminal(&self, text: &str) -> bool {
        let mut words = text[1..].split_whitespace();
        let name = words.next().unwrap_or_default();
        let is_answered = SAY_ONE_LINE.contains(&name) && words.next().is_some();
        let commands = self.direct.offers.commands.iter().flatten();
        let mut commands = commands.filter(|known| known.key == name);
        !is_answered && commands.all(|known| known.opens_terminal)
    }

    fn written(&self, cx: &App) -> Option<Message> {
        let message = Message {
            takes_over: self.reading && self.can_take_over(cx),
            ..self.composer.read(cx).message(cx)
        };
        Some(message).filter(|message| !message.is_empty() && !self.direct.is_moving())
    }

    pub(super) fn send_anyway(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let accepts = self.direct.notice.take();
        if let Some(mut message) = self.written(cx).filter(|_| self.takes_messages(cx))
            && !self.asks_aside(&message, window, cx)
        {
            self.person_wrote(cx);
            message.accepts = accepts;
            self.tell(message, false, window, cx);
        }
        cx.notify();
    }

    fn can_send_now(&self, cx: &App) -> bool {
        self.takes_messages(cx)
            && self.is_working
            && self.activity(cx) != Some(Activity::NeedsYou)
            && (self.agent == Some(Agent::Claude) || self.has_taken_over())
    }

    pub(super) fn can_send_waiting(&self, cx: &App) -> bool {
        self.can_send_now(cx)
            || self.takes_messages(cx) && self.activity(cx) == Some(Activity::Failed)
    }

    fn change_waiting(&mut self, number: u64, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.id.as_ref();
        let message = id.and_then(|id| self.hub.update(cx, |hub, cx| hub.unsay(id, number, cx)));
        if let Some(about) = message.as_ref().and_then(|message| message.about.clone()) {
            return self.change_comment(about, window, cx);
        }
        self.put_in_box(message.into_iter().collect(), window, cx);
        self.composer
            .update(cx, |composer, cx| composer.focus(window, cx));
    }

    fn sends_again(&self, cx: &App) -> bool {
        let over = self.direct.over.as_ref();
        over.is_some_and(|over| over.ending == Ending::Failed)
            && self
                .direct
                .failed_with
                .as_ref()
                .is_some_and(|sent| !is_ours(&sent.text))
            && !self.was_turn_blocked()
            && !self.is_working
            && self.takes_messages(cx)
            && self.composer.read(cx).is_empty(cx)
    }

    fn say_again(&mut self, at_once: bool, window: &mut Window, cx: &mut Context<Self>) {
        let message = self.direct.failed_with.clone();
        if let Some(message) = &message
            && let Some(about) = &message.about
        {
            self.direct.failed_with = None;
            let comments = message.comments().into_iter().cloned();
            if at_once {
                return self.say_comments(comments.collect(), window, cx);
            }
            let is_changed = |one: &Comment| one.on.answer.is_some() || one.at_ms == about.at_ms;
            for comment in comments.filter(is_changed) {
                self.change_comment(comment, window, cx);
            }
            return;
        }
        self.put_in_box(message.into_iter().collect(), window, cx);
        self.composer
            .update(cx, |composer, cx| composer.focus(window, cx));
        if at_once {
            self.send(false, window, cx);
        }
    }

    pub(super) fn send_waiting(&self, only: Option<u64>, cx: &mut Context<Self>) {
        if let Some(id) = &self.id {
            self.hub.update(cx, |hub, cx| {
                if let Err(problem) = hub.say_now(id, only, cx) {
                    hub.fail(problem, cx);
                }
            });
        }
    }

    pub(super) fn send(&mut self, now: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(message) = self.written(cx) else {
            let first = self.id.as_ref().and_then(|id| {
                let mut held = self.hub.read(cx).held_for(id);
                held.next().map(|message| message.number)
            });
            let is_free = self.composer.read(cx).is_empty(cx) && self.can_send_waiting(cx);
            if now && is_free && first.is_some() {
                self.send_waiting(first, cx);
            }
            return;
        };
        self.person_wrote(cx);
        if self.asks_aside(&message, window, cx) || !self.is_done_going_back() {
            return;
        }
        if self.takes_words() {
            match self.answer_in_words(&message, cx) {
                Ok(()) => self.clear_box(window, cx),
                Err(problem) => self.hub.fail(problem, cx),
            }
            return;
        }
        if self.answer_here(&message, window, cx) {
            return;
        }
        if self.can_go_on(cx) {
            return self.go_on(message, window, cx);
        }
        if self.takes_messages(cx) {
            if self.is_coming_up() && !message.takes_over {
                self.say_once_up(message, window, cx);
            } else if self.look_before(message.takes_over, window, cx) {
                self.tell(message, now && self.can_send_now(cx), window, cx);
            }
            return;
        }
        let Some((beacon, path)) = self
            .in_beacon(cx)
            .and_then(|beacon| Some((beacon.clone(), beacon.path?)))
            .filter(|_| !message.shown().is_empty() && !self.sending)
        else {
            return;
        };
        self.sending = true;
        let sending = self
            .hub
            .read(cx)
            .message(&beacon, path, message.shown(), cx);
        cx.spawn_in(window, async move |this, cx| {
            let sent = sending.await;
            this.update_in(cx, |this, window, cx| {
                this.sending = false;
                if sent.is_ok() {
                    this.clear_box(window, cx);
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

    pub fn sit_beside(&self, beside: Option<Beside>, cx: &mut Context<Self>) {
        self.composer
            .update(cx, |composer, cx| composer.sit_beside(beside, cx));
    }

    pub fn look_around(&self, around: Vec<Nearby>, cx: &mut Context<Self>) {
        self.composer
            .update(cx, |composer, cx| composer.look_around(around, cx));
    }

    #[cfg(test)]
    pub fn message(&self, cx: &App) -> Message {
        self.composer.read(cx).message(cx)
    }

    pub fn is_read(&self) -> bool {
        self.reading
    }

    pub(super) fn has_box(&self, cx: &App) -> bool {
        self.reading && self.situation(cx).is_some_and(|now| !now.is_shut)
    }

    pub(super) fn press_shut_box(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_on_another = window.focused(cx).is_some_and(|focus| focus.tab_stop);
        let is_free = !is_on_another || self.composer.read(cx).is_focused(window, cx);
        let shut = self
            .situation(cx)
            .filter(|now| self.reading && is_free && now.is_shut && !now.is_sending);
        let act = shut.and_then(|now| now.acts.first().copied());
        if let Some(act) = act {
            self.act(act, window, cx);
        }
        act.is_some()
    }

    pub fn has_box_at(&self, at: Point<Pixels>, cx: &App) -> bool {
        self.has_box(cx) && self.composer.read(cx).is_at(at)
    }

    pub fn can_add(&self, cx: &App) -> bool {
        !self.sending
            && self.agent.is_some()
            && if self.reading {
                self.has_box(cx)
            } else {
                self.terminal.is_some() && self.is_running(cx)
            }
    }

    pub fn add(
        &self,
        adding: Adding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        if self.reading {
            let is_remark = matches!(adding, Adding::Remark(_));
            self.composer.update(cx, |composer, cx| {
                composer.add(adding, window, cx);
                if !is_remark {
                    composer.focus(window, cx);
                }
            });
            return Ok(());
        }
        let terminal = self.terminal.as_ref();
        let terminal = terminal
            .filter(|terminal| terminal.read(cx).takes_a_paste())
            .ok_or(NOT_READY)?;
        let text = match adding {
            Adding::Place(path, lines) => {
                let path = match self
                    .cwd
                    .as_deref()
                    .and_then(|cwd| path.strip_prefix(cwd).ok())
                {
                    Some(path) => path.to_owned(),
                    None => PathBuf::from(terminal.read(cx).seen(&path)),
                };
                place(self.agent, &path, lines)
            }
            Adding::Piece(piece) => piece.text,
            Adding::Remark(remark) => remark.read(cx).told(self.cwd.as_deref()) + "\n\n",
            Adding::Quote(words) => quoted(&words),
            Adding::Words(words) => words + " ",
        };
        terminal.update(cx, |terminal, cx| terminal.paste_text(&text, cx));
        Ok(())
    }

    pub(super) fn situation(&self, cx: &App) -> Option<Situation> {
        let here = self.takes_messages(cx);
        let goes_on = !here && self.can_go_on(cx);
        let path = self.in_beacon(cx).and_then(|beacon| beacon.path);
        let there = self.told_elsewhere(cx);
        let is_away = there.is_some();
        let is_cut = self.is_cut(cx);
        let has_way = here || goes_on || path.is_some() || is_away || is_cut;
        if self.helper_said().is_some() || !has_way {
            return None;
        }
        let (says, acts) = match there {
            Some((words, acts)) => (Some(words), acts),
            None if is_cut => (
                Some(if goes_on {
                    "Write something new, or resume"
                } else {
                    "Resume before you write"
                }),
                vec![self.way_on(cx)],
            ),
            None if goes_on && !self.is_asleep(cx) => {
                (Some("Write to continue where you left off"), Vec::new())
            }
            None => (None, Vec::new()),
        };
        let (known, now) = (self.known(cx), self.direct.now());
        let is_working = self.is_working;
        let is_asking = self.activity(cx) == Some(Activity::NeedsYou);
        let is_claude = self.agent == Some(Agent::Claude);
        let is_owned = self.has_taken_over();
        let can_send_now = self.can_send_now(cx) && !self.hub.read(cx).settings.ctrl_enter_sends;
        let moves = self.can_take_over(cx);
        let is_steered =
            here && (is_claude || moves || is_owned) || goes_on && (moves || self.is_asleep(cx));
        Some(Situation {
            agent: self.agent,
            folder: self.cwd.clone(),
            account: self.account.clone(),
            label: match path {
                Some(PromptPath::Prefill) => "Open in VS Code",
                Some(PromptPath::CopyAndJump) => "Copy and show it",
                Some(PromptPath::AtTurnEnd) => "Send after this turn",
                None if is_working || is_asking && !self.asks_after_the_turn() => {
                    "Send after this turn"
                }
                _ => "Send",
            },
            says,
            acts,
            is_shut: is_away && (path.is_none() || self.is_awaited()) || is_cut && !goes_on,
            hint: match () {
                () if can_send_now => Some("Ctrl+Enter sends immediately"),
                () if here && moves => Some("Sending moves the session here from its terminal"),
                () if goes_on && !self.is_asleep(cx) => Some("Sending resumes the session here"),
                () => None,
            },
            is_sending: self.sending || self.is_proving || self.direct.is_moving(),
            can_call: self.can_call(cx),
            on_call: self.is_on_call(),
            can_stop: here && is_working,
            takes_pictures: is_steered,
            takes_media: self.agent == Some(Agent::Antigravity) && (is_owned || moves),
            hears_what_is_open: here || goes_on,
            has_settings: is_steered,
            has_modes: !is_claude || self.is_linked(),
            model_name: known.model.as_deref().map(model_name),
            model: known.model,
            effort: known.effort,
            ultracode: now.ultracode == Some(true),
            speed: now.speed,
            mode: known.mode,
            size: self.look.0,
        })
    }

    pub(super) fn bar(
        &self,
        id: impl Into<ElementId>,
        glyph: IconName,
        color: Hsla,
        text: String,
    ) -> Div {
        h_flex()
            .min_h(px(36.))
            .gap_2()
            .text_size(self.small())
            .child(icon(glyph, 14.).text_color(color))
            .child(div().id(id).flex_1().min_w_0().child(text))
    }

    pub(super) fn read_plan(&self, cx: &mut Context<Self>) -> Option<Button> {
        let plan = self.direct.paper.as_ref()?.downgrade();
        let read = Button::new("read-plan").label("Read the plan");
        Some(read.on_click(cx.listener(move |this, _, _, cx| {
            this.hub.open(Open::Plan(plan.clone()), cx);
        })))
    }

    pub(super) fn question_in_terminal(&self, cx: &mut Context<Self>) -> Div {
        let read = self.read_plan(cx);
        let ink = ink(cx);
        let agent = self.agent.map_or("The agent", Agent::name);
        let question = self.direct.question.as_ref();
        let show = Button::new("show-terminal")
            .label("Show the terminal")
            .on_click(cx.listener(|this, _, window, cx| this.turn(window, cx)));
        let takes_words = self.takes_words();
        let shown = self.shown_from_terminal();
        let choices = question.filter(|_| !takes_words).into_iter();
        let choices = choices.flat_map(|question| &question.choices);
        let choices = choices.enumerate().map(|(at, choice)| {
            Button::new(("choice", at))
                .max_w_full()
                .when(at == 0, ButtonVariants::primary)
                .label(choice.words.clone())
                .when(!choice.more.is_empty(), |this| {
                    let more = choice.more.clone();
                    this.child(div().min_w_0().truncate().opacity(0.9).child(more.clone()))
                        .tooltip(format!("{} {more}", choice.words))
                })
                .child(
                    div()
                        .font_family(mono(cx))
                        .opacity(0.9)
                        .child(format!("Alt+{}", at + 1)),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.choose_in_terminal(at, cx)))
        });
        v_flex()
            .flex_shrink_0()
            .border_t_1()
            .border_color(ink.outline_strong)
            .bg(ink.surface)
            .children(shown.cloned())
            .child(
                v_flex()
                    .w_full()
                    .px_4()
                    .pb_3()
                    .when(shown.is_none(), |this| this.pt_3())
                    .gap_3()
                    .children(shown.is_none().then(|| {
                        h_flex()
                            .gap_2()
                            .child(state_mark(Activity::NeedsYou, cx))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(self.look.0))
                                    .font_semibold()
                                    .child(if self.direct.plan.is_some() {
                                        format!("{agent} has a plan ready")
                                    } else {
                                        format!("{agent} has a question in the terminal")
                                    }),
                            )
                    }))
                    .children(self.direct.plan.clone().map(|plan| {
                        div()
                            .id("plan")
                            .max_h(px(360.))
                            .scrolls()
                            .in_the_edge()
                            .text_size(px(self.look.0))
                            .child(
                                TextView::markdown("plan-text", plan)
                                    .image_source(|link| linked(link, None))
                                    .on_link_click(on_link(self.hub.clone(), self.cwd.clone())),
                            )
                    }))
                    .children(read.map(|read| h_flex().child(read)))
                    .children(question.filter(|_| shown.is_none()).map(|question| {
                        div()
                            .id("question")
                            .max_h(px(280.))
                            .scrolls()
                            .in_the_edge()
                            .text_size(self.small())
                            .child(question.text.clone())
                    }))
                    .when(takes_words, |this| {
                        this.child(
                            div()
                                .text_size(self.small())
                                .child("Type your answer below and send it"),
                        )
                    })
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .children(choices)
                            .children(takes_words.then(|| {
                                Button::new("again")
                                    .label("Choose something else")
                                    .on_click(cx.listener(|this, _, _, cx| this.choose_again(cx)))
                            }))
                            .child(match question {
                                Some(_) => show.ghost(),
                                None => show.primary(),
                            }),
                    ),
            )
    }

    fn notice(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let agent = self.agent.map_or("The agent", Agent::name);
        let notice = self.direct.notice?;
        let words = match notice {
            Notice::Lost => "The terminal has an unsent message with a picture or a long paste. Moving the session here discards it".to_owned(),
            Notice::Unsent => "The terminal has an unsent message with a picture or a long paste. Send or clear it first".to_owned(),
            Notice::Background => format!("{agent} is running a command in the background of its terminal. Moving the session here stops it"),
        };
        let anyway = (notice != Notice::Unsent).then(|| {
            Button::new("anyway")
                .label("Send anyway")
                .on_click(cx.listener(|this, _, window, cx| this.send_anyway(window, cx)))
        });
        Some(
            self.bar("notice", IconName::TriangleAlert, ink.warning, words)
                .child(
                    Button::new("look")
                        .label("Show the terminal")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.direct.notice = None;
                            this.turn(window, cx);
                        })),
                )
                .children(anyway),
        )
    }

    fn above(&self, cx: &mut Context<Self>) -> Vec<Div> {
        let ink = ink(cx);
        let held = self
            .id
            .iter()
            .flat_map(|id| self.hub.read(cx).held_for(id))
            .map(|message| {
                let text = match &message.about {
                    Some(about) => format!("{}: {}", about.on.spot.label(), message.shown()),
                    None => message.shown(),
                };
                (message.number, text, message.is_command())
            })
            .collect::<Vec<_>>();
        let waiting = |glyph: IconName, text: String| {
            h_flex()
                .min_h(px(32.))
                .gap_2()
                .text_size(self.small())
                .child(icon(glyph, 13.).text_color(ink.muted))
                .child(note(text, ink))
        };
        let can_move = held.len() > 1;
        let glyph = if can_move {
            IconName::GripVertical
        } else {
            IconName::Clock
        };
        let can_send = self.can_send_waiting(cx);
        let can_send_all =
            can_send && held.len() > 1 && held.iter().all(|(.., is_command)| !is_command);
        let mut rows = held
            .into_iter()
            .enumerate()
            .map(|(at, (number, text, _))| {
                let carried = CarriedMessage {
                    number,
                    text: text.lines().next().unwrap_or_default().to_owned().into(),
                };
                let row = waiting(glyph, text)
                    .when(at == 0 && can_send_all, |this| {
                        this.child(
                            Button::new("say-all")
                                .ghost()
                                .label("Send all now")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.send_waiting(None, cx);
                                })),
                        )
                    })
                    .when(can_send, |this| {
                        this.child(
                            Button::new(("say-now", number))
                                .ghost()
                                .label("Send now")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.send_waiting(Some(number), cx);
                                })),
                        )
                    })
                    .child(
                        tool(("change", number), IconName::SquarePen, "Edit").on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.change_waiting(number, window, cx);
                            }),
                        ),
                    )
                    .child(
                        tool(("unsay", number), IconName::Close, "Cancel send").on_click(
                            cx.listener(move |this, _, _, cx| {
                                if let Some(id) = &this.id {
                                    this.hub.update(cx, |hub, cx| hub.unsay(id, number, cx));
                                }
                            }),
                        ),
                    );
                let row = div().child(row.id(("waits", number)).when(can_move, |this| {
                    this.rounded(corner(6.))
                        .cursor_grab()
                        .on_drag(carried, |carried, _, _, cx| cx.new(|_| carried.clone()))
                        .drag_over::<CarriedMessage>(move |style, _, _, _| style.bg(ink.overlay))
                        .on_drop(cx.listener(move |this, carried: &CarriedMessage, _, cx| {
                            if let Some(id) = &this.id {
                                this.hub.update(cx, |hub, cx| {
                                    hub.put_in_place_of(id, carried.number, number, cx);
                                });
                            }
                        }))
                }));
                div().child(comes(("waits-in", number), GAP, row))
            })
            .collect::<Vec<_>>();
        let beacon = self.in_beacon(cx).cloned();
        let queued = beacon.iter().flat_map(|beacon| &beacon.queued);
        rows.extend(queued.map(|(id, preview)| {
            let id = *id;
            waiting(IconName::Clock, preview.clone()).child(
                tool(("unqueue", id), IconName::Close, "Cancel send").on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.hub.update(cx, |hub, cx| {
                            hub.tell_beacon(Request::CancelPrompt { id }, cx);
                        });
                    },
                )),
            )
        }));
        rows.extend(beacon.and_then(|beacon| beacon.undelivered).map(|reason| {
            let words = format!("Your last message wasn't delivered. {reason}");
            self.bar("undelivered", IconName::TriangleAlert, ink.danger, words)
        }));
        rows.extend(self.around(cx));
        rows.extend(self.notice(cx));
        rows.extend(self.back_rows(cx));
        if self.is_slow_to_start() {
            let agent = self.agent.map_or("The agent", Agent::name);
            let words = format!("{agent} is still starting");
            rows.push(
                self.bar("slow", IconName::Clock, ink.muted, words).child(
                    Button::new("show-start")
                        .label("Show the terminal")
                        .on_click(cx.listener(|this, _, window, cx| this.turn(window, cx))),
                ),
            );
        }
        if self.direct.is_returning {
            let words = "The terminal opens when this turn ends".to_owned();
            rows.push(
                self.bar("returning", IconName::SquareTerminal, ink.muted, words)
                    .child(
                        Button::new("stay")
                            .ghost()
                            .label("Stay here")
                            .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
                    )
                    .child(
                        Button::new("now").label("Stop and open terminal").on_click(
                            cx.listener(|this, _, window, cx| this.stop_turn(window, cx)),
                        ),
                    ),
            );
        }
        rows.extend(self.direct.failed.clone().map(|problem| {
            let again = [("change-it", "Edit"), ("send-again", "Resend")];
            let again = again.map(|(id, label)| {
                let say_again = cx.listener(move |this, _, window, cx| {
                    this.say_again(id == "send-again", window, cx);
                });
                Button::new(id).ghost().label(label).on_click(say_again)
            });
            self.bar("failed", IconName::TriangleAlert, ink.danger, problem)
                .when(self.sends_again(cx), |this| this.children(again))
                .child(tool("seen", IconName::Close, "Hide").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.direct.failed = None;
                        cx.notify();
                    },
                )))
        }));
        rows
    }

    pub(super) fn began(&self, cx: &App) -> Option<u64> {
        let began = self.direct.began;
        began
            .or_else(|| Some(self.live(cx)?.since_ms))
            .filter(|_| self.is_working)
    }

    pub(super) fn standing(&self, cx: &App) -> Standing {
        let direct = &self.direct;
        let now = |doing| Standing::new(doing, 0);
        if self._waking.is_some() {
            return now(Doing::Waking);
        }
        if self.is_asleep(cx) {
            return now(Doing::Asleep);
        }
        if direct.is_moving() {
            return now(direct.moves(self.agent));
        }
        let live = self.live(cx);
        let live = live.map(|live| self.hub.read(cx).standing_of(live, cx));
        let asks = |standing: &Standing| standing.doing.activity() == Activity::NeedsYou;
        if let Some(live) = live.clone().filter(asks) {
            return live;
        }
        if !self.asks_here().is_empty() {
            return now(Doing::NeedsYou);
        }
        if self.waits_in_terminal(cx) {
            let question = direct.question.as_ref();
            let trust = question.and_then(|question| Doing::trusts(&question.text));
            let plan = direct.plan.as_ref().map(|_| Doing::Plan);
            return now(trust.or(plan).unwrap_or(Doing::InTerminal));
        }
        if self.is_coming_up() {
            return now(Doing::Starting);
        }
        if let Some(live) = live {
            return live;
        }
        if self.is_working {
            return direct.now.at_work(self.began(cx).unwrap_or_default());
        }
        let lost = direct.failed.as_ref();
        let lost = lost.filter(|_| direct.link.is_none() && !self.is_running(cx));
        if let Some(why) = lost {
            let is_out = ["Not signed in", "You are signed out"];
            return now(if is_out.iter().any(|out| why.starts_with(out)) {
                Doing::NotSignedIn
            } else if direct.over.is_some() {
                Doing::Disconnected
            } else {
                Doing::Unavailable(self.agent.map_or("The agent", Agent::name))
            });
        }
        let known = match direct.over.as_ref().map(|over| over.ending) {
            Some(Ending::Done) => Doing::Finished,
            Some(Ending::Failed) => Doing::Failed(None),
            Some(_) => Doing::Stopped,
            None => match self.job(cx) {
                Some(job) => job.state.doing(),
                None if self.is_running(cx) => Doing::Ready,
                None => Doing::Ended,
            },
        };
        Standing {
            took_ms: direct.over.map(|over| over.took_ms),
            ..now(known)
        }
    }

    pub(super) fn words(&self, cx: &App) -> Words {
        let hub = self.hub.read(cx);
        let standing = self.standing(cx);
        let live = self.live(cx).map(|live| hub.words_of(live, cx));
        let is_new = self.activity(cx) == Some(Activity::Finished);
        live.filter(|words| words.tells(&standing))
            .unwrap_or_else(|| hub.words(standing))
            .unseen(is_new)
    }

    pub(super) fn progress(&self, cx: &App) -> Option<String> {
        let live = self.live(cx)?;
        let latest = &self.direct.latest;
        match live.activity {
            Activity::Finished | Activity::Idle if self.direct.over.is_some() => latest.clone(),
            Activity::Finished | Activity::Idle => live.beacon.as_ref()?.result.clone(),
            _ => live.doing.clone().or_else(|| latest.clone()),
        }
    }

    pub(super) fn tasks(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let ink = ink(cx);
        let (done, all) = match self.conversation.tasks() {
            (_, 0) => self.live(cx)?.tasks,
            known => known,
        };
        (all > 0).then(|| {
            h_flex()
                .id("tasks")
                .pressable("Steps", ink)
                .flex_shrink_0()
                .gap_1p5()
                .cursor_pointer()
                .hover(|style| style.text_color(ink.text))
                .child(icon(IconName::ListTodo, 13.))
                .child(format!("{done} of {all}"))
                .on_click(cx.listener(|this, _, _, cx| this.turn_details(cx)))
        })
    }

    pub(super) fn cost(&self, cx: &App) -> Option<f64> {
        let saved = self.record(cx).and_then(|record| record.tally.cost);
        let costs = [self.direct.status.cost, saved].into_iter();
        costs.flatten().find(|cost| *cost > 0.)
    }

    pub(super) fn fill(&self, cx: &App) -> Option<Fill> {
        let status = &self.direct.status;
        let window = self.record(cx).and_then(|record| record.tally.window);
        let window = window.or(status.window);
        match status.used {
            Some(tokens) if tokens > 0 => Some(Fill { tokens, window }),
            _ => self.id.as_ref().and_then(|id| self.hub.read(cx).fill(id)),
        }
    }

    fn status_line(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let model = self.known(cx).model.unwrap_or_default();
        let plan = self
            .plan(cx)
            .and_then(|plan| near_limit::mark(&plan, &model, cx));
        let words = self.words(cx);
        let is_cut = self.is_cut(cx);
        let nap = self.nap(cx).or_else(|| self.how_it_rests(cx));
        let is_asked = !self.asking().is_empty() || self.asks_in_terminal(cx);
        h_flex()
            .min_h(px(24.))
            .px_1()
            .gap_4()
            .text_size(self.small())
            .text_color(ink.muted)
            .child(
                h_flex()
                    .id("doing")
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .when(!is_asked, |this| {
                        this.when(!is_cut, |this| this.child(words.mark(cx))).map(
                            |this| match nap {
                                Some(nap) => this.child(div().min_w_0().truncate().child(nap)),
                                None => this.child(words.spoken()),
                            },
                        )
                    })
                    .when(is_cut, |this| this.child(self.leave_it(cx)))
                    .when(self.is_asleep(cx), |this| {
                        this.pressable("Wake session", ink)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| this.wake(cx)))
                    }),
            )
            .children(self.what_runs(cx))
            .children(self.tasks(cx))
            .children(
                self.cost(cx)
                    .map(|cost| div().flex_shrink_0().child(dollars(cost))),
            )
            .children(plan.map(|plan| {
                plan.on_click(cx.listener(|this, _, _, cx| this.turn_glance(Glance::Usage, cx)))
            }))
            .children(self.fill(cx).map(|fill| {
                context::mark(fill, "status-context", cx)
                    .pressable("Context usage", ink)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.turn_glance(Glance::Context, cx);
                    }))
            }))
    }

    pub(super) fn turn_details(&mut self, cx: &mut Context<Self>) {
        self.details = match (self.details.take(), &self.id) {
            (None, Some(id)) => {
                let (hub, id, tab) = (self.hub.clone(), id.clone(), cx.weak_entity());
                Some(cx.new(|cx| SessionDetails::new(hub, id, tab, cx)))
            }
            _ => None,
        };
        if self.details.is_some() {
            self.work.is_stale = true;
            self.look_again(cx);
        }
        cx.notify();
    }

    pub(super) fn talk(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let situation = self.situation(cx)?;
        self.composer
            .update(cx, |composer, cx| composer.meet(situation, cx));
        Some(
            v_flex()
                .flex_shrink_0()
                .border_t_1()
                .border_color(ink.outline)
                .bg(ink.surface)
                .child(
                    v_flex()
                        .w_full()
                        .px_4()
                        .pt_3()
                        .pb_2()
                        .gap_1p5()
                        .children(self.above(cx))
                        .child(self.composer.clone())
                        .child(self.status_line(cx)),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::conversation::Conversation;
    use crate::agents::steps::Step;
    use crate::agents::transcript::{Entry, Transcript};
    use crate::direct::Event;
    use crate::ui::saying::Piece;
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use serde_json::json;
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn nothing_joins_a_message_that_is_on_its_way(cx: &mut TestAppContext) {
        let mut told = Told::new("on-its-way", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        for is_sending in [false, true] {
            wire.tab.update(told.cx, |tab, cx| {
                tab.sending = is_sending;
                assert_eq!(tab.can_add(cx), !is_sending);
            });
        }
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn a_message_whose_turn_failed_can_be_changed_or_sent_again(cx: &mut TestAppContext) {
        let mut told = Told::new("again", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        wire.send(&mut told, "Oil the hinge");
        let taken = |id: &str| [Event::Began, Event::Taken(id.to_owned())];
        wire.say(&mut told, taken("said-1"));
        let offered = |told: &mut Told| {
            wire.tab.read_with(told.cx, |tab, cx| {
                let direct = &tab.direct;
                let failed = direct.failed.as_ref().filter(|_| tab.sends_again(cx));
                let message = failed.and(direct.failed_with.as_ref());
                message.map(|message| message.text.clone())
            })
        };
        assert_eq!(offered(&mut told), None);
        wire.say(&mut told, [Event::Over(Ending::Failed)]);
        assert_eq!(offered(&mut told).as_deref(), Some("Oil the hinge"));
        let say_again = |at_once: bool, told: &mut Told| {
            told.cx.update(|window, cx| {
                wire.tab.update(cx, |tab, cx| {
                    tab.composer
                        .update(cx, |composer, cx| composer.clear(window, cx));
                    tab.say_again(at_once, window, cx);
                });
            });
            told.cx.run_until_parked();
            (wire.written(told), wire.sent().len())
        };
        let written = "Oil the hinge".to_owned();
        assert_eq!(say_again(false, &mut told), (written, 1));
        assert_eq!(offered(&mut told), None);
        assert_eq!(say_again(true, &mut told), (String::new(), 2));
        assert_eq!(offered(&mut told), None);
        wire.say(&mut told, taken("said-2"));
        wire.say(&mut told, [Event::Over(Ending::Done)]);
        assert_eq!(offered(&mut told), None);
        for said in [1, now_ms() + 60_000] {
            wire.say(&mut told, [Event::Began]);
            wire.tab.update(told.cx, |tab, _| {
                tab.conversation = Conversation::default();
                tab.conversation.take(Transcript {
                    entries: vec![Entry::User("Oil the hinge".to_owned())],
                    places: vec![1],
                    times: vec![(1, said)],
                    from_the_start: true,
                    ..Transcript::default()
                });
            });
            wire.say(&mut told, [Event::Over(Ending::Failed)]);
            assert_eq!(offered(&mut told), None);
        }
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn a_turn_is_offered_as_failed_or_as_cut_off_and_never_as_both(cx: &mut TestAppContext) {
        let mut told = Told::new("failed-or-cut", cx);
        let wire = Wire::new(&mut told, None);
        told.hub
            .update(told.cx, |hub, _| hub.installed = vec![Agent::Claude]);
        let offered = |told: &mut Told| {
            told.hub
                .update(told.cx, |hub, _| hub.cut_short.insert("gate".to_owned()));
            wire.tab
                .update(told.cx, |tab, cx| (tab.sends_again(cx), tab.is_cut(cx)))
        };
        wire.say(&mut told, [Event::Ready]);
        wire.send(&mut told, "Oil the hinge");
        let taken = Event::Taken("said-1".to_owned());
        wire.say(
            &mut told,
            [Event::Began, taken, Event::Over(Ending::Failed)],
        );
        assert_eq!(offered(&mut told), (true, false));
        wire.tab.update(told.cx, |tab, cx| tab.disconnect(cx));
        told.cx.run_until_parked();
        assert_eq!(offered(&mut told), (false, true));
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn a_failed_message_is_sent_again_with_all_that_was_in_it(cx: &mut TestAppContext) {
        let mut told = Told::new("again-whole", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        let film = PathBuf::from("gate.mp4");
        let paste = Piece {
            label: "Pasted text, 2 lines".to_owned(),
            text: "bent\nrusty".to_owned(),
            is_own: false,
        };
        wire.tab.update(told.cx, |tab, cx| {
            tab.composer.update(cx, |composer, cx| {
                composer.attach(std::slice::from_ref(&film), cx)
            });
        });
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| {
                tab.add(Adding::Piece(paste.clone()), window, cx).unwrap();
            });
        });
        wire.send(&mut told, "Oil the hinge");
        let fails = |id: &str| {
            let taken = Event::Taken(id.to_owned());
            [Event::Began, taken, Event::Over(Ending::Failed)]
        };
        wire.say(&mut told, fails("said-1"));
        let say_again = |at_once: bool, told: &mut Told| {
            told.cx.update(|window, cx| {
                wire.tab.update(cx, |tab, cx| {
                    tab.composer
                        .update(cx, |composer, cx| composer.clear(window, cx));
                    tab.say_again(at_once, window, cx);
                    tab.message(cx)
                })
            })
        };
        let written = say_again(false, &mut told);
        assert_eq!(written.text, "Oil the hinge");
        assert_eq!(
            (written.pieces, written.pictures),
            (vec![paste], vec![film])
        );
        assert!(say_again(true, &mut told).is_empty());
        let sent = wire.sent();
        assert!(sent[0].contains("bent\nrusty"));
        assert_eq!(sent, [sent[0].clone(), sent[0].clone()]);
        wire.say(&mut told, fails("said-2"));
        wire.say(&mut told, [Event::Began, Event::Over(Ending::Failed)]);
        assert!(!wire.tab.read_with(told.cx, |tab, cx| tab.sends_again(cx)));
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn a_failed_turn_with_a_blocked_step_offers_one_more_try_alone(cx: &mut TestAppContext) {
        let mut told = Told::new("blocked-and-failed", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        wire.send(&mut told, "Oil the hinge");
        let fails = |said: &str, ran: Vec<Event>, told: &mut Told| {
            wire.say(told, [Event::Began, Event::Taken(said.to_owned())]);
            wire.say(told, ran);
            wire.say(told, [Event::Over(Ending::Failed)]);
            wire.tab.read_with(told.cx, |tab, cx| {
                (tab.direct.failed.is_some(), tab.sends_again(cx))
            })
        };
        let id = "c1".to_owned();
        let step = Event::Step(Step::new(&id, "Bash", &json!({"command": "oil"})));
        let blocked = Event::Blocked {
            id: id.clone(),
            why: String::new(),
        };
        assert_eq!(
            fails("said-1", vec![step, blocked], &mut told),
            (true, false)
        );
        wire.say(&mut told, [Event::Allowed(id)]);
        assert!(
            wire.tab
                .read_with(told.cx, |tab, _| tab.direct.failed.is_none())
        );
        assert_eq!(fails("said-2", Vec::new(), &mut told), (true, true));
        drop(wire);
        told.end();
    }

    #[test]
    fn a_turn_tells_its_minutes_and_not_its_seconds() {
        let ago = |minutes: u64| so_far(now_ms() - minutes * 60_000 - 500);
        assert_eq!(ago(0), None);
        assert_eq!(ago(4).as_deref(), Some("4m"));
        assert_eq!(ago(61).as_deref(), Some("1h 1m"));
        assert_eq!(beside("Working", ago(4)), "Working · 4m");
        assert_eq!(beside("Working", None), "Working");
    }
}
