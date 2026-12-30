use super::{BoardView, copying};
use crate::agents::steps::Ending;
use crate::agents::text::OnCard;
use crate::agents::transcript::{Entry, STOPPED};
use crate::board::{Comment, Kept, Moves, OnBoard, Spot, Went, table};
use crate::files::hashed;
use crate::live::Activity;
use crate::terminal::Terminal;
use crate::theme::{corner, ink};
use crate::ui::buttons::Button;
use crate::ui::parts::{HubExt, Pressed, quiet, tip};
use crate::ui::remarks::{At, Remark, RemarkBox, Remarking, Remarks, finish, write};
use crate::ui::saying::{Message, type_comment};
use crate::ui::session::entries::Row;
use crate::ui::session::{SessionEvent, SessionTab};
use crate::ui::{Open, heading, icon, now_ms, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::{StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const BOX_HEIGHT: Pixels = px(130.);
const BRIDGED_WITHIN_MS: u64 = 20_000;
const ONCE_READY: &str = "Sent when the agent is ready";

pub(in crate::ui) struct Shown {
    pub(in crate::ui) comment: Comment,
    pub(in crate::ui) state: &'static str,
    pub(in crate::ui) why: Option<&'static str>,
    waits: Option<u64>,
    is_going: bool,
    pub(in crate::ui) can_send: bool,
}

impl Shown {
    pub(in crate::ui) fn fails(&self) -> bool {
        self.comment.went == Went::Unsent && self.waits.is_none() && !self.is_going
    }

    pub(in crate::ui) fn can_change(&self) -> bool {
        self.comment.went == Went::Unsent && !self.is_going
    }
}

#[derive(Default)]
pub(super) struct Commented {
    shown: Vec<Shown>,
    writing: Option<(OnBoard, WeakEntity<RemarkBox>)>,
    pub(super) no_agent: Option<&'static str>,
}

impl Commented {
    pub(super) fn writes_on(&self, spot: &Spot) -> bool {
        let writing = self.writing.as_ref();
        writing.is_some_and(|(on, _)| !on.is_gone && on.spot == *spot)
    }

    pub(super) fn answer_to(&self, question: &Spot) -> Option<&Shown> {
        let mut shown = self.shown.iter().rev();
        shown.find(|shown| {
            let on = &shown.comment.on;
            on.answer.is_some() && !on.is_gone && on.spot == *question
        })
    }

    pub(super) fn only_read(self) -> Self {
        Self {
            shown: self.shown,
            ..Self::default()
        }
    }

    pub(super) fn within(&self, section: &Spot) -> usize {
        let on = self.shown.iter().map(|shown| &shown.comment.on);
        on.filter(|on| !on.is_gone && on.spot.card.is_some() && on.spot.section() == *section)
            .count()
    }
}

impl Remarking for SessionTab {
    fn remarks(&mut self) -> &mut Remarks {
        &mut self.remarks
    }

    fn collect(&mut self, remark: Entity<Remark>, cx: &mut Context<Self>) {
        self.take_comment(remark, true, cx);
    }

    fn leave(&mut self, remark: Entity<Remark>, cx: &mut Context<Self>) {
        self.take_comment(remark, false, cx);
    }

    fn come_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let board = self.board.as_ref().map(|board| board.read(cx));
        let board = board.filter(|board| !board.kept.is_closed && board.chosen.is_some());
        match board.map(|board| board.focus.clone()) {
            Some(focus) => window.focus(&focus, cx),
            None => self.focus(window, cx),
        }
    }
}

impl SessionTab {
    pub(super) fn change_board(&self, change: impl FnOnce(&mut Kept), cx: &mut Context<Self>) {
        let (Some(board), Some(session)) = (&self.board, &self.id) else {
            return;
        };
        let data = self.hub.read(cx).paths.data.clone();
        let kept = board.update(cx, |board, cx| {
            change(&mut board.kept);
            board.kept.comments.retain(Comment::helps);
            cx.notify();
            board.kept.keep(&data, session)
        });
        if let Err(problem) = kept {
            self.hub.fail(format!("Couldn't save board: {problem}"), cx);
        }
        cx.notify();
    }

    fn change_comments(&self, change: impl Fn(&mut Vec<Comment>), cx: &mut Context<Self>) {
        self.change_board(|kept| change(&mut kept.comments), cx);
        self.change_on_table(|kept| change(&mut kept.comments), cx);
    }

    fn change_on_table(&self, change: impl FnOnce(&mut Kept), cx: &mut Context<Self>) {
        if let Some(id) = &self.id {
            self.hub
                .update(cx, |hub, cx| hub.change_on_table(id, change, cx));
        }
    }

    fn take_comment(&self, remark: Entity<Remark>, sends: bool, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            Self::in_its_window(&this, cx, |this, window, cx| {
                let Some(comment) = remark.read(cx).comment() else {
                    return;
                };
                if sends && this.board.is_some() {
                    this.say_comment(comment, window, cx);
                } else {
                    this.put_in_box(vec![Message::comment(comment)], window, cx);
                }
            });
        });
    }

    pub(in crate::ui::session) fn say_comment(
        &mut self,
        comment: Comment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.say_comments(vec![comment], window, cx);
    }

    pub(super) fn keep_comments(&self, written: &[Comment], cx: &mut Context<Self>) {
        let keep = |comments: &mut Vec<Comment>, is_at_table: bool| {
            let mut written = written.iter();
            for written in written
                .by_ref()
                .filter(|one| one.on.is_at_table == is_at_table)
            {
                comments.retain(|known| known.at_ms != written.at_ms);
                comments.push(written.clone());
            }
        };
        self.change_board(|kept| keep(&mut kept.comments, false), cx);
        self.change_on_table(|kept| keep(&mut kept.comments, true), cx);
    }

    pub(in crate::ui::session) fn say_comments(
        &mut self,
        comments: Vec<Comment>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.keep_comments(&comments, cx);
        if !self.can_comment(cx) {
            return;
        }
        self.person_wrote(cx);
        let is_closed = !self.is_running(cx) && !self.is_asleep(cx);
        if is_closed && self.needs_proof(cx) {
            return self.once_proven(window, cx, move |this, window, cx| {
                let left = this.all_comments(cx).filter(|known| {
                    let mut said = comments.iter();
                    known.went == Went::Unsent && said.any(|said| said.at_ms == known.at_ms)
                });
                let left = left.cloned().collect::<Vec<_>>();
                this.say_comments(left, window, cx);
            });
        }
        let Some(message) = Message::comments_on(comments) else {
            return;
        };
        if is_closed && self.can_take_over(cx) {
            return self.take_over(message, window, cx);
        }
        if is_closed {
            self.launch(window, cx);
            cx.emit(SessionEvent::Changed);
        }
        if self.is_coming_up() {
            self.keep_unsent(message);
        } else if self.is_open_here() {
            self.queue_comment(message, cx);
        }
    }

    pub(in crate::ui::session) fn queue_comment(&self, message: Message, cx: &mut Context<Self>) {
        let hub = self.hub.clone();
        let told = self
            .id
            .as_ref()
            .map(|id| hub.update(cx, |hub, cx| hub.send_to(id, message, cx)));
        if let Some(Err(problem)) = told {
            hub.fail(problem, cx);
        }
        cx.notify();
    }

    pub(in crate::ui::session) fn receive_comment(
        &mut self,
        message: Message,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((terminal, agent)) = self.terminal.clone().zip(self.agent) else {
            return self.put_in_box(vec![message], window, cx);
        };
        let is_starting = now_ms().saturating_sub(self.work.since_ms) < BRIDGED_WITHIN_MS;
        if self.is_linked() {
            self.hand_over(message);
        } else if self.direct.link.is_some() && is_starting {
            self.queue_comment(message, cx);
        } else if self.reading && self.can_take_over(cx) && self.is_clear(true, cx) {
            self.take_over(message, window, cx);
        } else {
            self.direct.notice = None;
            type_comment(&terminal, agent, &message, cx);
            self.show_said(&message);
            self.comments_went(&message, cx);
        }
        cx.notify();
    }

    pub(in crate::ui::session) fn comments_went(
        &mut self,
        message: &Message,
        cx: &mut Context<Self>,
    ) {
        if !message.has_comments() {
            return;
        }
        self.change_comments(
            |comments| {
                for comment in comments {
                    if message.is_about(comment.at_ms) {
                        comment.went = Went::Sent;
                    }
                }
            },
            cx,
        );
        self.keep_up(cx);
    }

    pub(in crate::ui::session) fn back_on_its_card(
        &self,
        message: Message,
        cx: &mut Context<Self>,
    ) -> Option<Message> {
        let Some(about) = message.about else {
            return Some(message);
        };
        let is_on_table = about.on.is_at_table && {
            let id = self.id.as_ref();
            id.is_some_and(|id| self.hub.read(cx).on_table.contains_key(id))
        };
        let back = |kept: &mut Kept| {
            let mut known = kept.comments.iter_mut();
            match known.find(|known| known.at_ms == about.at_ms) {
                Some(known) => known.went = Went::Unsent,
                None => kept.comments.push(about.clone()),
            }
        };
        if is_on_table {
            self.change_on_table(back, cx);
            return None;
        }
        if self.board.is_some() && !about.on.is_at_table {
            self.change_board(back, cx);
            return None;
        }
        let mut remark = Remark::new(At::Board(about.on, about.at_ms), &about.quote);
        remark.words = about.words;
        if !self.has_box(cx) {
            self.hub.say("Comment moved to the message box", cx);
        }
        Some(Message::new(remark.told(None), Vec::new()))
    }

    pub(in crate::ui::session) fn change_comment(
        &mut self,
        comment: Comment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.remove_comment(comment.at_ms, cx);
        self.show_now(cx);
        if comment.on.answer.is_some() && self.board.is_some() {
            return;
        }
        let mut remark = Remark::new(At::Board(comment.on, comment.at_ms), &comment.quote);
        remark.words = comment.words;
        write(self, cx.new(|_| remark), window, cx);
        if self.board.is_none() {
            self.finish_comment(cx);
        }
    }

    pub(in crate::ui) fn remove_comment(&self, at_ms: u64, cx: &mut Context<Self>) {
        if let Some(id) = &self.id {
            self.hub
                .update(cx, |hub, cx| hub.unsay_comment(id, at_ms, cx));
        }
        self.change_comments(|comments| comments.retain(|known| known.at_ms != at_ms), cx);
    }

    pub(in crate::ui) fn can_comment(&self, cx: &App) -> bool {
        self.id.is_some() && self.agent.is_some() && (self.is_running(cx) || self.can_continue(cx))
    }

    fn comments<'a>(&self, cx: &'a App) -> &'a [Comment] {
        let board = self.board.as_ref();
        board.map_or(&[], |board| &board.read(cx).kept.comments)
    }

    fn all_comments<'a>(&self, cx: &'a App) -> impl Iterator<Item = &'a Comment> + use<'a> {
        let hub = self.hub.read(cx);
        let work = self.id.as_ref().and_then(|id| hub.on_table.get(id));
        let work = work.map_or(&[][..], |work| &work.comments);
        self.comments(cx).iter().chain(work)
    }

    pub(in crate::ui::session) fn awaits_an_answer(&self, cx: &App) -> bool {
        let mut comments = self.all_comments(cx);
        comments.any(|comment| comment.went == Went::Sent)
    }

    pub(in crate::ui::session) fn drop_old_comments(&self, cx: &mut Context<Self>) {
        let is_old = |comment: &&Comment| match comment.went {
            Went::Unsent => false,
            Went::Sent => self.entry_of(comment).is_some_and(|at| {
                let mut after = self.conversation.entries[at + 1..].iter();
                after.any(|entry| entry.begins_an_answer() || is_stop(entry))
            }),
            Went::Answered => true,
        };
        let old = self.all_comments(cx);
        let old = old.filter(|comment| comment.on.answer.is_none() && is_old(comment));
        let old = old.map(|comment| comment.at_ms).collect::<Vec<_>>();
        if !old.is_empty() {
            self.change_comments(
                |comments| comments.retain(|comment| !old.contains(&comment.at_ms)),
                cx,
            );
        }
    }

    pub(in crate::ui::session) fn find_answers(&self, cx: &mut Context<Self>) {
        let sent = self.all_comments(cx);
        let sent = sent.filter(|comment| comment.went == Went::Sent);
        let answered = sent.filter(|comment| self.is_answered(comment));
        let answered = answered.map(|comment| comment.at_ms).collect::<Vec<_>>();
        if !answered.is_empty() {
            self.change_comments(
                |comments| {
                    for comment in comments {
                        if answered.contains(&comment.at_ms) {
                            comment.went = Went::Answered;
                        }
                    }
                },
                cx,
            );
        }
    }

    fn is_answered(&self, comment: &Comment) -> bool {
        let Some(at) = self.entry_of(comment) else {
            return false;
        };
        let after = &self.conversation.entries[at + 1..];
        let next = after.iter().position(Entry::begins_an_answer);
        let turn = &after[..next.unwrap_or(after.len())];
        let over = self.direct.over.filter(|_| next.is_none());
        !self.is_working
            && over.is_none_or(|over| over.ending == Ending::Done)
            && turn.iter().any(|entry| matches!(entry, Entry::Reply(_)))
            && !turn.iter().any(is_stop)
    }

    fn entry_of(&self, comment: &Comment) -> Option<usize> {
        if comment.went == Went::Unsent {
            return None;
        }
        let entries = self.conversation.entries.iter().enumerate();
        let mut entries = entries.rev();
        let found = entries.find(|(at, entry)| match self.conversation.place(*at) {
            Some(_) => {
                let mut cards = self.conversation.on_cards(*at).iter();
                cards.any(|card| card.at_ms == comment.at_ms)
            }
            None => matches!(entry, Entry::User(text) if says(text, &comment.words)),
        });
        found.map(|(at, _)| at)
    }

    pub(in crate::ui::session) fn cards_of(&self, index: usize, cx: &App) -> Vec<OnCard> {
        let known = self.said().on_cards(index);
        let entry = self.said().entries.get(index);
        let unsaved = entry.filter(|_| self.said().place(index).is_none());
        let Some(Entry::User(text)) = unsaved else {
            return known.to_vec();
        };
        let comments = self.all_comments(cx);
        let comments =
            comments.filter(|comment| comment.went != Went::Unsent && says(text, &comment.words));
        let cards = comments.map(|comment| OnCard {
            name: comment.on.spot.name_in_a_tag(),
            at_ms: comment.at_ms,
        });
        cards.collect()
    }

    pub(in crate::ui) fn comments_on_table(&self, cx: &App) -> Vec<Shown> {
        let hub = self.hub.read(cx);
        let work = self.id.as_ref().and_then(|id| hub.on_table.get(id));
        work.map_or_else(Vec::new, |work| self.commented(&work.comments, cx).shown)
    }

    pub(in crate::ui) fn say_from_table(tab: &Entity<Self>, comment: Comment, cx: &mut App) {
        Self::in_its_window(&tab.downgrade(), cx, |this, window, cx| {
            this.say_comment(comment, window, cx);
        });
    }

    fn go_to_comment(&mut self, comment: &Comment, window: &mut Window, cx: &mut Context<Self>) {
        if !self.reading {
            self.turn(window, cx);
        }
        if self.part.is_some() {
            self.show_latest(cx);
        }
        let row = self.entry_of(comment).map(Row::Entry);
        if let Some(at) = self.rows.iter().position(|known| Some(*known) == row) {
            self.reach(at);
        }
        cx.notify();
    }

    pub(in crate::ui::session) fn place_on_table(&self, card: &OnCard, cx: &App) -> Option<String> {
        let hub = self.hub.read(cx);
        let work = hub.on_table.get(self.id.as_ref()?)?;
        let mut comments = work.comments.iter();
        let is_known = comments.any(|known| known.at_ms == card.at_ms && !known.on.is_gone);
        let board = self.board.as_ref().map(|board| board.read(cx));
        let is_named = || {
            let sections = work.board.sections();
            let mut spots = sections.iter().flat_map(|section| section.spots());
            board.and_then(|board| board.place_of(card)).is_none()
                && spots.any(|spot| spot.name_in_a_tag() == card.name)
        };
        (is_known || is_named()).then(|| format!("Round table, {}", card.name))
    }

    pub(in crate::ui::session) fn show_card(
        tab: &WeakEntity<Self>,
        card: &OnCard,
        window: &mut Window,
        cx: &mut App,
    ) {
        let is_at_table = tab.read_with(cx, |tab, cx| tab.place_on_table(card, cx).is_some());
        if is_at_table.unwrap_or_default() {
            tab.update(cx, |tab, cx| tab.hub.open(Open::Table, cx)).ok();
            return;
        }
        let board = tab.update(cx, |tab, cx| {
            tab.show_now(cx);
            tab.board.clone()
        });
        if let Ok(Some(board)) = board {
            board.update(cx, |board, cx| board.show_spot(card, window, cx));
        }
    }

    pub(super) fn follow_comments(&mut self, old: Option<&Kept>, cx: &mut Context<Self>) {
        let board = self.board.as_ref();
        let kept = board.map(|board| board.read(cx).kept.clone());
        let board = kept.as_ref().map(|kept| &kept.board);
        let moves = old
            .zip(board)
            .map(|(old, board)| Moves::between(&old.board, board));
        self.remarks.follow(moves.as_ref(), board, cx);
        let known = kept.as_ref().or(old);
        let mut known = known.map(|kept| kept.comments.clone()).unwrap_or_default();
        if board.is_none() {
            for comment in &mut known {
                comment.on.follow(None, None);
            }
        }
        if let Some(id) = &self.id {
            self.hub.update(cx, |hub, _| hub.know_comments(id, &known));
        }
        if board.is_none() {
            self.finish_comment(cx);
            self.comments_back(known, cx);
        }
    }

    pub(in crate::ui) fn comments_back(&self, mut comments: Vec<Comment>, cx: &mut Context<Self>) {
        comments.retain(|comment| {
            comment.went == Went::Unsent && !self.is_on_its_way(comment.at_ms, cx)
        });
        let left = comments
            .into_iter()
            .map(Message::comment)
            .collect::<Vec<_>>();
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            Self::in_its_window(&this, cx, |this, window, cx| {
                this.put_in_box(left, window, cx);
            });
        });
    }

    pub(super) fn clear_table(&self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let work = self.id.as_ref().and_then(|id| hub.on_table.get(id));
        let work = work.filter(|work| table::cards(work).next().is_none());
        if let Some(left) = work.map(|work| work.comments.clone()) {
            self.change_on_table(|kept| kept.comments.clear(), cx);
            self.comments_back(left, cx);
        }
    }

    pub(super) fn is_on_its_way(&self, at_ms: u64, cx: &App) -> bool {
        let held = self.id.iter().flat_map(|id| self.hub.read(cx).held_for(id));
        let mut going = held.chain(self.on_their_way());
        going.any(|message| message.is_about(at_ms))
    }

    pub(in crate::ui::session) fn finish_comment(&mut self, cx: &mut Context<Self>) {
        if let Some(focus) = finish(self, cx) {
            let this = cx.weak_entity();
            cx.defer(move |cx| {
                Self::in_its_window(&this, cx, |this, window, cx| {
                    if this.shown && focus.is_focused(window) {
                        this.focus(window, cx);
                    }
                });
            });
        }
    }

    fn sent_when(&self, cx: &App) -> &'static str {
        let hub = self.hub.read(cx);
        let state = self.id.as_ref().and_then(|id| hub.turn_of(id, cx));
        let is_free = |terminal: &Entity<Terminal>| {
            let terminal = terminal.read(cx);
            terminal.has_prompt() && terminal.unsent().is_none()
        };
        match state.map(|(activity, _)| activity) {
            _ if self.is_asleep(cx) || self.is_coming_up() => ONCE_READY,
            Some(Activity::Working | Activity::Stalled | Activity::NeedsYou) => {
                "Sent when the current turn ends"
            }
            _ if self.is_linked() || self.terminal.as_ref().is_none_or(is_free) => ONCE_READY,
            _ => "Sent when the terminal's prompt is empty",
        }
    }

    pub(super) fn commented(&self, comments: &[Comment], cx: &App) -> Commented {
        let hub = self.hub.read(cx);
        let can_comment = self.can_comment(cx);
        let runs_elsewhere = self.activity(cx).is_some() && !self.is_open_here();
        let no_agent = (!can_comment).then_some(match runs_elsewhere {
            true => "Session runs outside Lattice",
            false => "No agent running",
        });
        let can_send_now = self.can_send_waiting(cx)
            || self.is_linked() && self.is_working && self.activity(cx) != Some(Activity::NeedsYou);
        let shown = comments.iter().map(|comment| {
            let is_it = |message: &&Message| message.is_about(comment.at_ms);
            let mut held = self.id.iter().flat_map(|id| hub.held_for(id));
            let waits = held.find(is_it).map(|message| message.number);
            let is_going = self.on_their_way().any(|message| is_it(&message));
            let (state, why) = match comment.went {
                Went::Answered if comment.on.answer.is_none() => ("Answered", None),
                Went::Sent | Went::Answered => ("Sent", None),
                Went::Unsent if waits.is_some() => ("Queued", Some(self.sent_when(cx))),
                Went::Unsent if is_going => ("Queued", Some(ONCE_READY)),
                Went::Unsent => ("Not sent", no_agent),
            };
            Shown {
                comment: comment.clone(),
                state,
                why,
                waits,
                is_going,
                can_send: waits.map_or(can_comment, |_| can_send_now),
            }
        });
        let writing = self.remarks.writing();
        Commented {
            shown: shown.collect(),
            writing: writing.and_then(|made| match self.remarks.is_written_at(cx)? {
                At::Board(on, _) => Some((on.clone(), made.downgrade())),
                _ => None,
            }),
            no_agent,
        }
    }
}

fn is_stop(entry: &Entry) -> bool {
    matches!(entry, Entry::Mark(mark) if mark == STOPPED)
}

fn says(text: &str, words: &str) -> bool {
    format!("\n\n{text}\n\n").contains(&format!("\n\n{words}\n\n"))
}

impl BoardView {
    pub(super) fn comment_on(&mut self, spot: &Spot, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_earlier {
            return;
        }
        let board = &self.kept.board;
        let spot = &spot.takes_comments();
        let quote = match board.card(spot) {
            Some(card) => copying::card(card),
            None => {
                let sections = board.sections();
                let mut sections = sections.iter();
                let section = sections.find(|section| section.spot == *spot);
                section
                    .map(|section| copying::section(section, None))
                    .unwrap_or_default()
            }
        };
        let on = OnBoard {
            is_at_table: false,
            title: board.title.clone(),
            spot: spot.clone(),
            is_gone: false,
            answer: None,
        };
        let remark = cx.new(|_| Remark::new(At::Board(on, now_ms()), &quote));
        self.tab
            .update(cx, |tab, cx| write(tab, remark, window, cx))
            .ok();
    }

    fn spot_of(&self, card: &OnCard) -> Option<Spot> {
        let mut comments = self.kept.comments.iter();
        let known = comments.find(|known| known.at_ms == card.at_ms && !known.on.is_gone);
        let sections = self.kept.board.sections();
        let mut spots = sections.iter().flat_map(|section| {
            let cards = section.spots().into_iter();
            cards.chain([section.spot.clone()])
        });
        known
            .map(|known| known.on.spot.clone())
            .or_else(|| spots.find(|spot| spot.name_in_a_tag() == card.name))
    }

    pub(in crate::ui::session) fn place_of(&self, card: &OnCard) -> Option<String> {
        let spot = self.spot_of(card)?;
        let names = [self.kept.board.title.clone(), spot.title()].into_iter();
        let names = names.chain(spot.card.is_some().then(|| spot.label()));
        Some(names.collect::<Vec<_>>().join(", "))
    }

    fn show_spot(&mut self, card: &OnCard, window: &mut Window, cx: &mut Context<Self>) {
        let Some(spot) = self.spot_of(card) else {
            return;
        };
        if spot.card.is_some() && self.kept.fold_of(&spot.section()).is_some() {
            self.turn(&spot.section(), cx);
        }
        window.focus(&self.focus, cx);
        if !self.places.borrow().contains_key(&spot) {
            let spot = spot.clone();
            cx.on_next_frame(window, |this, _, cx| this.choose(spot, cx));
        }
        self.choose(spot, cx);
    }

    fn comment(&self, shown: &Shown, more: usize, cx: &App) -> Div {
        let ink = ink(cx);
        let Shown {
            comment,
            state,
            why,
            waits,
            is_going,
            ..
        } = shown;
        let (at_ms, waits, is_going) = (comment.at_ms, *waits, *is_going);
        let is_unsent = comment.went == Went::Unsent;
        let is_answer = comment.on.answer.is_some();
        let fails = shown.fails();
        let mark = match comment.went {
            Went::Answered => IconName::Check,
            Went::Sent => IconName::ArrowUp,
            Went::Unsent if fails => IconName::TriangleAlert,
            Went::Unsent => IconName::Clock,
        };
        let words = comment.words.replace('\n', " ");
        let [opened, removed] = [(); 2].map(|()| self.tab.clone());
        let [pressed, taken] = [(); 2].map(|()| comment.clone());
        let line = h_flex()
            .id(("comment", at_ms))
            .pressable(format!("Your comment: {words}. {state}"), ink)
            .when_some(*why, |line, why| line.tooltip(tip(why)))
            .flex_1()
            .min_w_0()
            .px_1p5()
            .gap_1p5()
            .child(icon(mark, 12.).text_color(ink.muted))
            .child(div().flex_1().min_w_0().truncate().child(words))
            .children((more > 0).then(|| div().text_color(ink.muted).child(format!("+{more}"))))
            .child(div().flex_none().text_color(ink.muted).child(*state))
            .on_click(move |_, window, cx| {
                opened
                    .update(cx, |tab, cx| match is_unsent && !is_going {
                        true if is_answer => {}
                        true => tab.change_comment(pressed.clone(), window, cx),
                        false => tab.go_to_comment(&pressed, window, cx),
                    })
                    .ok();
            });
        let cross = tool(
            ("remove-comment", at_ms),
            IconName::Close,
            waits.map_or("Remove", |_| "Take back"),
        );
        let cross = cross.on_click(move |_, window, cx| {
            removed
                .update(cx, |tab, cx| match waits {
                    Some(_) if !is_answer => tab.change_comment(taken.clone(), window, cx),
                    _ => tab.remove_comment(at_ms, cx),
                })
                .ok();
        });
        let tools = h_flex()
            .flex_none()
            .children(self.send_now(shown))
            .children((!is_going).then_some(cross))
            .when(!fails, |tools| {
                tools
                    .absolute()
                    .top_0()
                    .right_0()
                    .rounded(corner(5.))
                    .bg(ink.raised)
                    .invisible()
                    .group_hover("comment", |style| style.visible())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            });
        h_flex()
            .group("comment")
            .relative()
            .min_w_0()
            .min_h(px(20.))
            .rounded(corner(5.))
            .bg(ink.raised)
            .text_size(px(11.5))
            .font_normal()
            .child(line)
            .children(self.try_again(shown, cx))
            .child(tools)
    }

    pub(super) fn try_again(&self, shown: &Shown, cx: &App) -> Option<Stateful<Div>> {
        let (tried, again) = (self.tab.clone(), shown.comment.clone());
        (shown.fails() && shown.can_send).then(|| {
            div()
                .id(("try-comment", again.at_ms))
                .pressable("Try again", ink(cx))
                .flex_none()
                .hover(|style| style.underline())
                .child("Try again")
                .on_click(move |_, window, cx| {
                    tried
                        .update(cx, |tab, cx| tab.say_comment(again.clone(), window, cx))
                        .ok();
                })
        })
    }

    pub(super) fn send_now(&self, shown: &Shown) -> Option<Button> {
        let (sent, at_ms) = (self.tab.clone(), shown.comment.at_ms);
        shown.waits.filter(|_| shown.can_send).map(|number| {
            tool(("send-comment", at_ms), IconName::ArrowUp, "Send now").on_click(
                move |_, _, cx| {
                    sent.update(cx, |tab, cx| tab.send_waiting(Some(number), cx))
                        .ok();
                },
            )
        })
    }

    pub(super) fn comments_on(&self, spot: &Spot, cx: &App) -> Vec<Div> {
        let shown = self.commented.shown.iter();
        let here = shown.filter(|shown| {
            let on = &shown.comment.on;
            on.answer.is_none() && !on.is_gone && on.spot == *spot
        });
        let (mut lines, went) =
            here.partition::<Vec<_>, _>(|shown| shown.comment.went == Went::Unsent);
        lines.splice(..0, went.last().copied());
        let lines = lines.into_iter().map(|shown| {
            let more = match shown.comment.went {
                Went::Unsent => 0,
                _ => went.len() - 1,
            };
            self.comment(shown, more, cx)
        });
        lines.collect()
    }

    pub(super) fn gone(&self, cx: &App) -> Option<Div> {
        let shown = self.commented.shown.iter();
        let rows = shown.filter(|shown| shown.comment.on.is_gone).map(|shown| {
            v_flex()
                .gap_1()
                .child(quiet(11.5, shown.comment.on.spot.label(), cx))
                .child(self.comment(shown, 0, cx))
        });
        let mut rows = rows.collect::<Vec<_>>();
        let writing = self.commented.writing.as_ref().filter(|(on, _)| on.is_gone);
        rows.extend(writing.map(|(on, made)| {
            v_flex()
                .gap_1()
                .child(quiet(11.5, on.spot.label(), cx))
                .children(made.upgrade())
        }));
        (!rows.is_empty()).then(|| {
            v_flex()
                .gap_1p5()
                .child(heading("Removed from board", cx))
                .children(rows)
        })
    }

    pub(super) fn anchor(&self) -> Option<Spot> {
        let writing = self.commented.writing.as_ref();
        let (on, _) = writing.filter(|(on, _)| !on.is_gone)?;
        let section = on.spot.section();
        Some(match self.kept.fold_of(&section) {
            Some(_) => section,
            None => on.spot.clone(),
        })
    }

    pub(super) fn comment_box(&self, cx: &App) -> Option<Deferred> {
        let place = self.places.borrow().get(&self.anchor()?).copied();
        let (_, made) = self.commented.writing.as_ref()?;
        let area = self.scroll.bounds();
        let top = place
            .map_or(px(0.), |place| {
                place.bottom() + self.scroll.offset().y - area.top() + px(4.)
            })
            .clamp(px(0.), (area.size.height - BOX_HEIGHT).max(px(0.)));
        let no_agent = self.commented.no_agent;
        Some(deferred(
            div().absolute().top(top).left_2().right_3().child(
                v_flex()
                    .w_full()
                    .max_w(px(640.))
                    .occlude()
                    .rounded(corner(8.))
                    .bg(ink(cx).surface)
                    .shadow_lg()
                    .child(made.upgrade()?)
                    .children(no_agent.map(|why| quiet(11.5, why, cx).px_2().py_1())),
            ),
        ))
    }

    pub(super) fn comment_button(&self, spot: &Spot, cx: &Context<Self>) -> Div {
        let commented = spot.clone();
        div()
            .absolute()
            .top(px(1.))
            .right(px(1.))
            .invisible()
            .group_hover("spot", |style| style.visible())
            .rounded(corner(5.))
            .bg(ink(cx).raised)
            .child(
                tool(
                    ("write-comment", hashed(spot)),
                    IconName::MessageSquareText,
                    "Comment",
                )
                .tab_stop(false)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.comment_on(&commented, window, cx);
                })),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board;
    use crate::direct::{Command, Event};
    use crate::mailbox::locked;
    use crate::ui::saying::tests::{echoing, keys_in, live, move_the_key, telling_keys};
    use crate::ui::session::board::tests::{asks, comment, shown, without_plums};
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::sleep::tests::{install_an_agent, show_a_prompt};
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use serde_json::json;
    use std::io::Write;
    use std::prelude::v1::test;

    const QUEUED: &str = "Queued (Sent when the current turn ends)";
    const HANDED_OVER: &str = "Queued (Sent when the agent is ready)";

    fn states(tab: &Entity<SessionTab>, told: &mut Told) -> Vec<String> {
        tab.read_with(told.cx, |tab, cx| {
            let shown = tab.commented(tab.comments(cx), cx).shown.into_iter();
            let states = shown.map(|shown| {
                let why = shown.why.map(|why| format!(" ({why})")).unwrap_or_default();
                format!("{}: {}{why}", shown.comment.words, shown.state)
            });
            states.collect()
        })
    }

    fn state(words: &str, state: &str) -> String {
        format!("{words}: {state}")
    }

    fn last_sent(wire: &Wire) -> String {
        let commands = locked(&wire.commands);
        let id = commands.iter().rev().find_map(|command| match command {
            Command::Send { id, .. } | Command::Comment { id, .. } => Some(id.clone()),
            _ => None,
        });
        id.expect("nothing was sent")
    }

    fn replies(at: &str) -> Event {
        Event::Text {
            at: at.to_owned(),
            piece: "I saw it".to_owned(),
        }
    }

    #[gpui_kit::test]
    fn comments_in_a_turn_go_one_by_one_each_about_its_own_card(cx: &mut TestAppContext) {
        let mut told = Told::new("comments-order", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        asks(&wire, &mut told, shown("waiting"));
        wire.say(&mut told, [Event::Began]);
        assert_eq!(wire.press(&mut told, "o i l"), "oil");
        comment(&wire, "Plums", "r i p e enter", &mut told);
        comment(&wire, "Pears", "s w e e t enter", &mut told);
        comment(&wire, "To pick", "m o r e enter", &mut told);
        let [ripe, sweet, more] = ["ripe", "sweet", "more"].map(|words| state(words, QUEUED));
        let known = states(&wire.tab, &mut told);
        assert_eq!(known, [ripe.clone(), sweet.clone(), more]);
        wire.tab.update(told.cx, |tab, cx| {
            let at_ms = tab.comments(cx)[2].at_ms;
            tab.remove_comment(at_ms, cx);
        });
        assert_eq!(states(&wire.tab, &mut told), [ripe, sweet.clone()]);
        assert!(wire.sent().is_empty());

        asks(&wire, &mut told, without_plums());
        wire.say(&mut told, [replies("a"), Event::Over(Ending::Done)]);
        told.until(|_| wire.sent().len() == 1);
        let sent = wire.sent().remove(0);
        assert!(sent.contains("which is no longer on your board \"Harvest\":\n> Plums (waiting)"));
        assert!(sent.ends_with("</board_comment>\n\nripe"));
        let taken = Event::Taken(last_sent(&wire));
        wire.say(&mut told, [taken, Event::Began]);
        assert_eq!(states(&wire.tab, &mut told), [sweet]);
        wire.say(&mut told, [replies("b"), Event::Over(Ending::Done)]);
        told.until(|_| wire.sent().len() == 2);
        let sent = wire.sent().remove(1);
        assert!(sent.starts_with("<board_comment on=\"Pears\""));
        assert!(sent.contains("On the card \"Pears\" in the column \"Picked\""));
        let taken = Event::Taken(last_sent(&wire));
        wire.say(&mut told, [taken, Event::Began]);
        assert_eq!(states(&wire.tab, &mut told), [state("sweet", "Sent")]);
        wire.say(&mut told, [replies("c"), Event::Over(Ending::Done)]);
        assert_eq!(states(&wire.tab, &mut told), [state("sweet", "Answered")]);
        wire.say(&mut told, [Event::Began]);
        assert!(states(&wire.tab, &mut told).is_empty());
        assert_eq!(wire.written(&mut told), "oil");
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn claude_code_takes_a_comment_beside_a_draft_in_either_view(cx: &mut TestAppContext) {
        let mut told = Told::new("comments-draft", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        told.hub.clone().update(told.cx, |hub, _| {
            hub.live.sessions = vec![live("gate", Activity::Idle, 1)];
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        told.until(|cx| terminal.read_with(cx, |terminal, _| terminal.takes_a_paste()));
        wire.say(&mut told, [Event::Session("gate".to_owned()), Event::Ready]);
        asks(&wire, &mut told, shown("waiting"));
        assert_eq!(wire.press(&mut told, "o i l"), "oil");
        let told_so_far = |wire: &Wire| {
            let commands = locked(&wire.commands);
            let comments = commands.iter().filter_map(|command| match command {
                Command::Comment { text, about, .. } => Some((text.clone(), about.clone())),
                _ => None,
            });
            comments.collect::<Vec<_>>()
        };
        for (reading, reply) in [(false, "a"), (true, "b")] {
            locked(&wire.commands).clear();
            wire.tab.update(told.cx, |tab, _| tab.reading = reading);
            show_a_prompt(told.cx, &terminal, "Oil");
            comment(&wire, "Plums", "r i p e enter", &mut told);
            told.until(|_| told_so_far(&wire).len() == 1);
            let (text, about) = told_so_far(&wire).remove(0);
            assert_eq!(text, "ripe");
            assert!(about.unwrap().starts_with("<board_comment on=\"Plums\""));
            assert_eq!(states(&wire.tab, &mut told), [state("ripe", HANDED_OVER)]);
            let taken = Event::Taken(last_sent(&wire));
            wire.say(&mut told, [taken, Event::Began]);
            comment(&wire, "Pears", "s w e e t enter", &mut told);
            let known = states(&wire.tab, &mut told);
            assert_eq!(known, [state("ripe", "Sent"), state("sweet", QUEUED)]);
            wire.tab.update(told.cx, |tab, cx| {
                let shown = tab.commented(tab.comments(cx), cx).shown;
                assert!(shown[1].can_send);
                tab.send_waiting(shown[1].waits, cx);
            });
            told.until(|_| told_so_far(&wire).len() == 2);
            let (text, about) = told_so_far(&wire).remove(1);
            assert!(text.starts_with("<board_comment on=\"Pears\"") && text.ends_with("sweet"));
            assert_eq!(about, None);
            let taken = Event::Taken(last_sent(&wire));
            wire.say(
                &mut told,
                [taken, replies(reply), Event::Over(Ending::Done)],
            );
            let known = states(&wire.tab, &mut told);
            assert_eq!(known, [state("ripe", "Sent"), state("sweet", "Answered")]);
            wire.say(&mut told, [Event::Began, Event::AsksInTerminal(true)]);
            comment(&wire, "Plums", "s o f t enter", &mut told);
            assert_eq!(states(&wire.tab, &mut told), [state("soft", QUEUED)]);
            assert_eq!(told_so_far(&wire).len(), 2);
            wire.tab.update(told.cx, |tab, cx| {
                let at_ms = tab.comments(cx)[0].at_ms;
                tab.remove_comment(at_ms, cx);
            });
            wire.say(
                &mut told,
                [Event::AsksInTerminal(false), Event::Over(Ending::Done)],
            );
        }
        let screen = terminal.read_with(told.cx, |terminal, _| terminal.screen_text());
        for words in ["ripe", "sweet", "soft"] {
            assert!(!screen.contains(words), "{screen}");
        }
        assert_eq!(wire.written(&mut told), "oil");
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal));
        told.end();
    }

    #[gpui_kit::test]
    fn a_message_or_a_comment_sent_now_presses_claude_codes_own_key(cx: &mut TestAppContext) {
        let mut told = Told::new("comments-now", cx);
        move_the_key(&mut told);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(telling_keys(), &settings, cx).unwrap()
        });
        told.hub.clone().update(told.cx, |hub, _| {
            hub.live.sessions = vec![live("gate", Activity::Idle, 1)];
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        told.until(|cx| terminal.read_with(cx, |terminal, _| terminal.takes_a_paste()));
        wire.say(&mut told, [Event::Session("gate".to_owned()), Event::Ready]);
        asks(&wire, &mut told, shown("waiting"));
        wire.say(&mut told, [Event::Began]);
        show_a_prompt(told.cx, &terminal, "");
        assert_eq!(wire.press(&mut told, "o i l ctrl-enter"), "");
        told.until(|cx| cx.read(|cx| keys_in(&terminal, cx)) == "11 14");
        let said = |tab: &SessionTab, _: &App| tab.conversation.said();
        let said = wire.tab.read_with(told.cx, said);
        assert_eq!(said.iter().filter(|text| *text == "oil").count(), 1);

        comment(&wire, "Pears", "s w e e t enter", &mut told);
        assert_eq!(states(&wire.tab, &mut told), [state("sweet", QUEUED)]);
        wire.tab.update(told.cx, |tab, cx| {
            let shown = tab.commented(tab.comments(cx), cx).shown;
            tab.send_waiting(shown[0].waits, cx);
        });
        told.until(|cx| {
            let keys = cx.read(|cx| keys_in(&terminal, cx));
            keys.len() > "11 14".len() && keys.ends_with("11 14")
        });
        assert_eq!(states(&wire.tab, &mut told), [state("sweet", "Sent")]);
        let commands = locked(&wire.commands);
        let is_comment = |command: &Command| matches!(command, Command::Comment { .. });
        assert!(!commands.iter().any(is_comment));
        drop(commands);
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal));
        told.end();
    }

    #[gpui_kit::test]
    fn a_comment_on_an_ended_session_starts_it_again(cx: &mut TestAppContext) {
        let mut told = Told::new("comments-ended", cx);
        install_an_agent(&mut told);
        let data = told.hub.read_with(told.cx, |hub, _| hub.paths.data.clone());
        board::answer(&shown("waiting"), &data, "gate", 1).unwrap();
        let hub = told.hub.clone();
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.show(true, window, cx)));
        let says = |words: &str, told: &mut Told| {
            told.cx.update(|window, cx| {
                tab.update(cx, |tab, cx| {
                    let kept = &tab.board.as_ref().unwrap().read(cx).kept;
                    let comment = Comment {
                        at_ms: now_ms(),
                        on: OnBoard {
                            title: kept.board.title.clone(),
                            spot: kept.board.sections()[1].spot.clone(),
                            is_gone: false,
                            answer: None,
                            is_at_table: false,
                        },
                        quote: String::new(),
                        words: words.to_owned(),
                        went: Went::Unsent,
                    };
                    tab.say_comment(comment, window, cx);
                });
            });
        };
        tab.update(told.cx, |tab, _| tab.problem = Some("It broke".to_owned()));
        says("ripe", &mut told);
        let not_sent = "Not sent (No agent running)";
        assert_eq!(states(&tab, &mut told), [state("ripe", not_sent)]);
        tab.update(told.cx, |tab, _| tab.problem = None);
        assert_eq!(states(&tab, &mut told), [state("ripe", "Not sent")]);
        says("sweet", &mut told);
        assert_eq!(
            states(&tab, &mut told),
            [state("ripe", "Not sent"), state("sweet", HANDED_OVER)]
        );
        tab.read_with(told.cx, |tab, cx| {
            assert!(tab.reading && tab.composer.read(cx).text(cx).is_empty());
            let args = tab.terminal.as_ref().unwrap().read(cx).args().join(" ");
            assert!(args.starts_with("--resume gate"), "{args}");
        });
        tab.update(told.cx, |tab, cx| {
            tab.terminal.clone().unwrap().update(cx, Terminal::stop);
        });
        drop((tab, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn an_old_session_shows_what_you_said_on_a_card_and_leads_there(cx: &mut TestAppContext) {
        let mut told = Told::new("comments-old", cx);
        let (home, data) = told.hub.read_with(told.cx, |hub, _| {
            (hub.paths.home.clone(), hub.paths.data.clone())
        });
        let tag = |name: &str, at_ms: u64| {
            format!("<board_comment on=\"{name}\" at=\"{at_ms}\">\nOn it:\n</board_comment>")
        };
        let lines = [
            json!({"type": "user", "message": {"content": "ripe"}}),
            json!({"type": "attachment", "attachment": {
                "type": "hook_additional_context", "content": [tag("Plums", 7)],
            }}),
            json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "Seen"}]}}),
            json!({"type": "attachment", "attachment": {
                "type": "queued_command", "origin": {"kind": "plugin", "asUser": true},
                "prompt": format!("{}\n\nsweet", tag("Pears", 8)),
            }}),
        ];
        let saved = home.join(".claude/projects/orchard/gate.jsonl");
        let opened = std::fs::File::options().append(true).open(saved);
        opened
            .unwrap()
            .write_all(lines.map(|line| format!("{line}\n")).concat().as_bytes())
            .unwrap();
        board::answer(&shown("waiting"), &data, "gate", 1).unwrap();
        let mut kept = Kept::of(&data, "gate").unwrap();
        kept.is_closed = true;
        let on = OnBoard {
            title: kept.board.title.clone(),
            spot: kept.board.sections()[1].spots()[0].clone(),
            is_gone: false,
            answer: None,
            is_at_table: false,
        };
        assert_eq!(on.spot.label(), "Plums");
        kept.comments.push(Comment {
            at_ms: 7,
            on,
            quote: String::new(),
            words: "ripe".to_owned(),
            went: Went::Sent,
        });
        kept.keep(&data, "gate").unwrap();

        let hub = told.hub.clone();
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.show(true, window, cx)));
        told.until(|cx| tab.read_with(cx, |tab, _| !tab.conversation.entries.is_empty()));
        let cards = tab.read_with(told.cx, |tab, cx| {
            let entries = tab.conversation.entries.iter().enumerate();
            let said = entries.filter_map(|(at, entry)| match entry {
                Entry::User(text) => Some((text.clone(), tab.cards_of(at, cx))),
                _ => None,
            });
            said.filter(|(_, cards)| !cards.is_empty())
                .collect::<Vec<_>>()
        });
        let card = |words: &str, name: &str, at_ms| {
            let name = name.to_owned();
            (words.to_owned(), vec![OnCard { name, at_ms }])
        };
        assert_eq!(cards, [card("ripe", "Plums", 7), card("sweet", "Pears", 8)]);
        assert_eq!(states(&tab, &mut told), [state("ripe", "Answered")]);
        let kept = Kept::of(&data, "gate").unwrap();
        assert_eq!(kept.comments[0].went, Went::Answered);

        for (_, cards) in cards {
            told.cx.update(|window, cx| {
                SessionTab::show_card(&tab.downgrade(), &cards[0], window, cx);
            });
            told.cx.run_until_parked();
            tab.read_with(told.cx, |tab, cx| {
                let board = tab.board.as_ref().unwrap().read(cx);
                assert!(!board.kept.is_closed);
                let chosen = board.chosen.as_ref().map(Spot::label);
                assert_eq!(chosen.as_ref(), Some(&cards[0].name));
            });
        }
        drop((tab, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn a_comment_that_was_not_sent_is_no_message_of_yours(cx: &mut TestAppContext) {
        let mut told = Told::new("comments-unsent", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        asks(&wire, &mut told, shown("waiting"));
        wire.tab.update(told.cx, |tab, cx| {
            let sections = tab.board.as_ref().unwrap().read(cx).kept.board.sections();
            let mut comment = Comment {
                at_ms: 7,
                on: OnBoard {
                    title: "Harvest".to_owned(),
                    spot: sections[1].spots()[0].clone(),
                    is_gone: false,
                    answer: None,
                    is_at_table: false,
                },
                quote: String::new(),
                words: "yes".to_owned(),
                went: Went::Unsent,
            };
            tab.show_sent("yes".to_owned());
            let mut entries = tab.conversation.entries.iter();
            let is_it = |entry: &Entry| matches!(entry, Entry::User(text) if text == "yes");
            let at = entries.position(is_it).unwrap();
            tab.keep_comments(std::slice::from_ref(&comment), cx);
            assert_eq!(tab.cards_of(at, cx), []);
            assert_eq!(tab.entry_of(&comment), None);
            comment.went = Went::Sent;
            tab.keep_comments(std::slice::from_ref(&comment), cx);
            assert_eq!(tab.cards_of(at, cx).len(), 1);
            assert_eq!(tab.entry_of(&comment), Some(at));
        });
        drop(wire);
        told.end();
    }
}
