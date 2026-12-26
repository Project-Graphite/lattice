use super::lines::{self, Hunk};
use super::text::{self, Code};
use super::{By, FileTab, edit};
use crate::agents::Agent;
use crate::agents::edits::Record;
use crate::agents::review::{self, Change, Kept, Reviewed};
use crate::files;
use crate::mailbox::locked;
use crate::system::BIN;
use crate::theme::{corner, ink};
use crate::ui::parts::{HubExt, Pressed, confirm, small_button, spawn_then, tip};
use crate::ui::tool;
use crate::wsl;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{
    EditorState, LineDecoration, LineDecorationProvider, Redo, Rope, RopeExt, Spacer,
    SpacerProvider, Undo,
};
use gpui_kit::component::{ActiveTheme, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::RefCell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const OLD_LINES: usize = 12;
const BAND: f32 = 0.12;
const MARK_AT: Pixels = px(13.);
const PRESSED_HEIGHT: Pixels = px(26.);

#[derive(Clone)]
struct Part {
    at: Range<usize>,
    looked_at: Range<usize>,
    old: Vec<String>,
    found: Vec<(String, Change)>,
    is_new_file: bool,
    can_undo: bool,
}

impl Part {
    fn rows(&self) -> usize {
        self.old.len().min(OLD_LINES + 1)
    }

    fn meets(&self, other: &Range<usize>) -> bool {
        if self.at.is_empty() || other.is_empty() {
            self.at.start <= other.end && other.start <= self.at.end
        } else {
            self.at.start < other.end && other.start < self.at.end
        }
    }
}

#[derive(Default)]
struct Drawn {
    parts: Vec<Part>,
    lines: usize,
    lit: Option<usize>,
    open: Option<usize>,
}

fn come_into_view(editor: &mut EditorState, cx: &mut Context<EditorState>) {
    let cursor = editor.cursor();
    let (at, view) = (
        editor.range_to_bounds(&(cursor..cursor)),
        editor.input_bounds(),
    );
    let is_seen = at.zip(editor.line_height()).is_some_and(|(at, height)| {
        at.top() > view.top() + height * (OLD_LINES + 3) as f32
            && at.bottom() < view.bottom() - height * 5.
    });
    if !is_seen {
        text::centre_cursor(editor, cx);
    }
}

struct Painted(Rc<RefCell<Drawn>>);

impl LineDecorationProvider for Painted {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let band = ink(cx).positive.opacity(BAND);
        let drawn = self.0.borrow();
        let lit = drawn.lit.and_then(|at| drawn.parts.get(at));
        let parts = lit.into_iter().filter(|part| !part.is_new_file);
        parts
            .flat_map(|part| part.at.start.max(rows.start)..part.at.end.min(rows.end))
            .map(|row| LineDecoration::new(row).with_background(band))
            .collect()
    }
}

impl SpacerProvider for Painted {
    fn spacers(&self, _: Range<usize>, cx: &App) -> Vec<Spacer> {
        let band = ink(cx).danger.opacity(BAND);
        let drawn = self.0.borrow();
        let open = drawn.open.and_then(|at| drawn.parts.get(at));
        let parts = open.into_iter().filter(|part| !part.old.is_empty());
        parts
            .map(|part| {
                let spacer = if part.at.start < drawn.lines {
                    Spacer::above(part.at.start, part.rows())
                } else {
                    Spacer::below(drawn.lines.saturating_sub(1), part.rows())
                };
                spacer.with_background(band)
            })
            .collect()
    }
}

struct Decision {
    kept: Vec<(String, Change)>,
    before: Rope,
    after: Rope,
    saves: bool,
}

struct Session {
    id: String,
    agent: Agent,
    transcript: PathBuf,
    earlier: Vec<(PathBuf, u64)>,
    updated_ms: u64,
    kept: Kept,
    record: Arc<Mutex<Record>>,
}

pub struct Reviewing {
    drawn: Rc<RefCell<Drawn>>,
    text: Rope,
    looked: Rope,
    sessions: Vec<Session>,
    touched: Vec<String>,
    pointed: Option<usize>,
    decided: Vec<Decision>,
    taken_back: Vec<Decision>,
    looking: Option<Task<()>>,
}

impl Reviewing {
    pub fn new(editor: &Entity<EditorState>, cx: &mut Context<FileTab>) -> Self {
        let drawn = Rc::<RefCell<Drawn>>::default();
        let text = editor.update(cx, |editor, cx| {
            editor.create_line_decorations_collection(Rc::new(Painted(drawn.clone())), cx);
            editor.set_spacer_provider(Some(Rc::new(Painted(drawn.clone()))), cx);
            editor.text().clone()
        });
        Self {
            drawn,
            looked: text.clone(),
            text,
            sessions: Vec::new(),
            touched: Vec::new(),
            pointed: None,
            decided: Vec::new(),
            taken_back: Vec::new(),
            looking: None,
        }
    }

    #[cfg(test)]
    pub fn places(&self) -> Vec<(usize, usize)> {
        let parts = &self.drawn.borrow().parts;
        parts
            .iter()
            .map(|part| (part.at.start, part.at.end))
            .collect()
    }

    #[cfg(test)]
    pub fn shown(&self) -> (Option<usize>, Option<usize>) {
        let drawn = self.drawn.borrow();
        (drawn.lit, drawn.open)
    }

    fn follow(&mut self, text: &Rope) {
        let mut drawn = self.drawn.borrow_mut();
        let lines = text.lines_len();
        if *text == self.looked {
            for part in &mut drawn.parts {
                part.at = part.looked_at.clone();
            }
        } else if lines != self.text.lines_len() && !drawn.parts.is_empty() {
            let hunks = lines::hunks_until(
                &self.text.to_string(),
                &text.to_string(),
                Some(Instant::now() + text::FOLLOWING),
            );
            for part in &mut drawn.parts {
                let start = lines::moved(&hunks, part.at.start);
                let end = if part.at.is_empty() {
                    start
                } else {
                    lines::moved(&hunks, part.at.end - 1) + 1
                };
                part.at = start..end.max(start);
            }
        }
        drawn.lines = lines;
        self.text = text.clone();
    }
}

fn is_uncommitted(part: &Part, hunks: &[Hunk], base: &[&str]) -> bool {
    let around = |hunk: &&Hunk| hunk.new.start <= part.at.start && part.at.end <= hunk.new.end;
    hunks.iter().find(around).is_some_and(|hunk| {
        let committed = &base[hunk.old.clone()];
        let mut left = committed.iter();
        let mut old = part.old.iter();
        let is_known = |line: &String| committed.contains(&line.as_str());
        old.all(|line| left.any(|held| held == line))
            || !part.at.is_empty() && !part.old.iter().any(is_known)
    })
}

fn parts_of(found: Vec<(String, Reviewed)>, base: Option<&str>, now: &str) -> Vec<Part> {
    if found.is_empty() {
        return Vec::new();
    }
    let uncommitted = base.map(|base| (lines::hunks(base, now), lines::split(base)));
    let mut parts = Vec::<Part>::new();
    for (session, reviewed) in found {
        for change in &reviewed.changes {
            let mut part = Part {
                at: change.new.clone(),
                looked_at: change.new.clone(),
                old: reviewed.old(change),
                found: vec![(session.clone(), change.clone())],
                is_new_file: reviewed.is_new(),
                can_undo: reviewed.can_undo,
            };
            if let Some((hunks, base)) = &uncommitted {
                part.can_undo &= is_uncommitted(&part, hunks, base);
            }
            let is_open = uncommitted
                .as_ref()
                .is_none_or(|(hunks, _)| hunks.iter().any(|hunk| part.meets(&hunk.new)));
            if !is_open {
                continue;
            }
            match parts.iter_mut().find(|known| known.meets(&part.at)) {
                Some(known) if known.at == part.at && known.old == part.old => {
                    known.found.append(&mut part.found);
                }
                Some(_) => {}
                None => parts.push(part),
            }
        }
    }
    parts.sort_by_key(|part| part.at.start);
    parts
}

impl FileTab {
    fn sessions_at_hand(&self, cx: &mut Context<Self>) -> Vec<Session> {
        self.hub.update(cx, |hub, _| {
            let records = hub.sessions_at_hand().into_iter().cloned();
            let records = records.collect::<Vec<_>>().into_iter();
            records
                .map(|session| Session {
                    kept: hub.state.kept.get(&session.id).cloned().unwrap_or_default(),
                    record: hub.record_of(&session.id),
                    earlier: hub.copied_from(&session.id),
                    agent: session.agent,
                    transcript: session.transcript,
                    updated_ms: session.updated_ms,
                    id: session.id,
                })
                .collect()
        })
    }

    pub(super) fn notice_sessions(&mut self, cx: &mut Context<Self>) {
        if self.hidden || self.code().is_none() {
            return;
        }
        let now = self.hub.read(cx).sessions_at_hand();
        let is_known = self.code().is_some_and(|code| {
            let known = code.review.sessions.iter();
            let known = known.map(|session| (&session.id, session.updated_ms));
            known.eq(now.iter().map(|session| (&session.id, session.updated_ms)))
        });
        if !is_known {
            self.look_for_changes(cx);
        }
    }

    pub(super) fn look_for_changes(&mut self, cx: &mut Context<Self>) {
        if self.hidden || self.code().is_none() {
            return;
        }
        let sessions = self.sessions_at_hand(cx);
        let path = self.path.clone();
        let Some(code) = self.code_mut() else {
            return;
        };
        code.review.sessions = sessions;
        let sessions = code.review.sessions.iter().map(|session| {
            let (record, kept) = (session.record.clone(), session.kept.clone());
            let saved = (session.transcript.clone(), session.earlier.clone());
            (session.id.clone(), session.agent, saved, record, kept)
        });
        let sessions = sessions.collect::<Vec<_>>();
        let text = code.editor.read(cx).text().clone();
        let base = code.history.base.clone();
        let pause = cx.background_executor().timer(Duration::from_millis(150));
        let looking = async move {
            pause.await;
            let now = text.to_string();
            let (mut touched, mut found) = (Vec::new(), Vec::new());
            for (id, agent, (transcript, earlier), record, kept) in sessions {
                if wsl::asleep(&transcript) {
                    continue;
                }
                let mut record = locked(&record);
                if record.read_all(agent, &transcript, &earlier).is_err() {
                    continue;
                }
                if !review::edits(&record, &path) {
                    continue;
                }
                touched.push(id.clone());
                if let Some(reviewed) =
                    review::look_at(agent, &record, &kept, &path, &now, base.is_some())
                {
                    found.push((id, reviewed));
                }
            }
            found.sort_by_key(|(_, reviewed)| std::cmp::Reverse(reviewed.edited_ms()));
            (touched, parts_of(found, base.as_deref(), &now))
        };
        code.review.looking = Some(spawn_then(cx, looking, |this, (touched, parts), cx| {
            let Some(code) = this.code_mut() else {
                return;
            };
            code.review.touched = touched;
            code.review.text = code.editor.read(cx).text().clone();
            code.review.looked = code.review.text.clone();
            let was_open = {
                let mut drawn = code.review.drawn.borrow_mut();
                drawn.parts = parts;
                drawn.lines = code.review.text.lines_len();
                drawn.open.is_some()
            };
            let open = this.part_here(cx).filter(|_| was_open);
            this.light(open, cx);
        }));
    }

    fn light(&mut self, open: Option<usize>, cx: &mut Context<Self>) {
        let here = self.part_here(cx);
        let Some(code) = self.code_mut() else {
            return;
        };
        {
            let mut drawn = code.review.drawn.borrow_mut();
            let count = drawn.parts.len();
            drawn.lit = code.review.pointed.filter(|&at| at < count).or(here);
            drawn.open = open;
        }
        code.editor
            .update(cx, |editor, cx| editor.refresh_spacers(cx));
        cx.notify();
    }

    pub(super) fn follow_cursor(&mut self, cx: &mut Context<Self>) {
        let here = self.part_here(cx);
        let Some(code) = self.code() else {
            return;
        };
        let (lit, open) = {
            let drawn = code.review.drawn.borrow();
            (drawn.lit, drawn.open)
        };
        let still = open.filter(|_| open == here);
        if still != open || code.review.pointed.or(here) != lit {
            self.light(still, cx);
        }
    }

    pub(super) fn point_at_part(&mut self, row: Option<usize>, cx: &mut Context<Self>) {
        let part = row.and_then(|row| self.part_at(row));
        if let Some(code) = self.code_mut()
            && code.review.pointed != part
        {
            code.review.pointed = part;
            self.follow_cursor(cx);
        }
    }

    pub(super) fn follow_changes(&mut self, cx: &mut Context<Self>) {
        if let Some(code) = self.code() {
            let text = code.editor.read(cx).text().clone();
            let before = code.review.text.clone();
            self.follow_remarks(&before, &text, cx);
            if let Some(code) = self.code_mut() {
                code.review.follow(&text);
            }
        }
        self.look_for_changes(cx);
    }

    pub(super) fn changed_by(&self, lines: (usize, usize)) -> Option<String> {
        let drawn = self.code()?.review.drawn.borrow();
        let mut parts = drawn.parts.iter();
        let part = parts.find(|part| part.meets(&(lines.0 - 1..lines.1)))?;
        Some(part.found[0].0.clone())
    }

    fn part_at(&self, row: usize) -> Option<usize> {
        let drawn = self.code()?.review.drawn.borrow();
        let last = drawn.lines.saturating_sub(1);
        drawn.parts.iter().position(|part| {
            part.at.contains(&row) || part.at.is_empty() && part.at.start.min(last) == row
        })
    }

    fn part_here(&self, cx: &App) -> Option<usize> {
        let editor = self.code()?.editor.read(cx);
        self.part_at(editor.cursor_position().line as usize)
    }

    pub(super) fn step_to_change(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(code) = self.code() else {
            return;
        };
        let line = code.editor.read(cx).cursor_position().line as usize;
        let drawn = code.review.drawn.borrow();
        let last = drawn.parts.len().checked_sub(1);
        let found = if forward {
            let next = drawn.parts.iter().position(|part| part.at.start > line);
            next.or(last.map(|_| 0))
        } else {
            let is_above = |part: &Part| part.at.start < line && part.at.end <= line;
            let previous = drawn.parts.iter().rposition(is_above);
            previous.or(last)
        };
        drop(drawn);
        if let Some(found) = found {
            self.go_to_part(found, window, cx);
        }
    }

    fn go_to_part(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(code) = self.code() else {
            return;
        };
        let Some(line) = code
            .review
            .drawn
            .borrow()
            .parts
            .get(at)
            .map(|part| part.at.start)
        else {
            return;
        };
        let editor = code.editor.clone();
        editor.update(cx, |editor, cx| {
            let line = line.min(editor.text().lines_len().saturating_sub(1));
            let offset = editor.text().line_start_offset(line);
            editor.set_selected_range(offset..offset, cx);
            editor.focus(window, cx);
        });
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |_, cx| editor.update(cx, come_into_view));
        });
        self.light(Some(at), cx);
    }

    fn turn_part(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.code().map(|code| code.review.drawn.borrow().open);
        if open == Some(Some(at)) {
            self.light(None, cx);
        } else {
            self.go_to_part(at, window, cx);
        }
    }

    fn keep_parts(&mut self, chosen: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(code) = self.code_mut() else {
            return;
        };
        let kept = {
            let mut drawn = code.review.drawn.borrow_mut();
            let parts = drawn.parts.drain(chosen.clone());
            parts.flat_map(|part| part.found).collect::<Vec<_>>()
        };
        let text = code.editor.read(cx).text().clone();
        self.set_kept(&kept, true, cx);
        self.decide(
            Decision {
                kept,
                before: text.clone(),
                after: text,
                saves: false,
            },
            chosen.start,
            window,
            cx,
        );
    }

    fn set_kept(&self, chosen: &[(String, Change)], is_kept: bool, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            for chosen in chosen.chunk_by(|one, next| one.0 == next.0) {
                hub.keep_changes(
                    &chosen[0].0,
                    |kept| {
                        for (_, change) in chosen {
                            if is_kept {
                                kept.change(change);
                            } else {
                                kept.forget(change);
                            }
                        }
                    },
                    cx,
                );
            }
        });
    }

    fn decide(
        &mut self,
        decision: Decision,
        next: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(code) = self.code_mut() else {
            return;
        };
        code.review.decided.push(decision);
        code.review.taken_back.clear();
        code.review.pointed = None;
        let left = code.review.drawn.borrow().parts.len();
        self.light(None, cx);
        if left > 0 {
            self.go_to_part(if next < left { next } else { 0 }, window, cx);
        }
    }

    fn undo_parts(&mut self, chosen: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let was_saved = !self.unsaved;
        let Some(code) = self.code_mut() else {
            return;
        };
        let before = code.editor.read(cx).text().clone();
        if !code.editor.read(cx).is_editable() || before != code.review.looked {
            return;
        }
        let parts = {
            let mut drawn = code.review.drawn.borrow_mut();
            let parts = drawn.parts.drain(chosen.clone()).collect::<Vec<_>>();
            for later in &mut drawn.parts[chosen.start..] {
                for part in &parts {
                    let moved = |row: usize| row - part.at.len() + part.old.len();
                    later.at = moved(later.at.start)..moved(later.at.end);
                    later.looked_at = later.at.clone();
                }
            }
            parts
        };
        let editor = code.editor.clone();
        self.change_text(
            |value, _| {
                let mut kept = lines::split(value);
                let above = &kept[..parts.first()?.at.start];
                let at = above.iter().map(|line| line.len()).sum();
                for part in parts.iter().rev() {
                    kept.splice(part.at.clone(), part.old.iter().map(String::as_str));
                }
                edit::difference(value, &kept.concat(), vec![(at..at, false)])
            },
            window,
            cx,
        );
        let after = editor.read(cx).text().clone();
        self.follow_remarks(&before, &after, cx);
        if let Some(code) = self.code_mut() {
            code.review.text = after.clone();
            code.review.looked = after.clone();
            code.review.drawn.borrow_mut().lines = after.lines_len();
        }
        if was_saved {
            self.save_decision(cx);
        }
        self.decide(
            Decision {
                kept: Vec::new(),
                before,
                after,
                saves: was_saved,
            },
            chosen.start,
            window,
            cx,
        );
    }

    fn save_decision(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        self.write(By::Decision, cx);
    }

    pub(super) fn text_looked_at(&self, cx: &App) -> Option<Rope> {
        let code = self.code()?;
        let text = code.editor.read(cx).text();
        (*text == code.review.looked).then(|| text.clone())
    }

    fn undo_new_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = files::name(&self.path);
        let Some(seen) = self.text_looked_at(cx) else {
            return;
        };
        confirm(
            &cx.entity(),
            "Undo this new file?",
            format!("{name} goes to the {BIN}."),
            "Undo",
            move |this, _, cx| this.remove_new_file(&seen, cx),
            window,
            cx,
        );
    }

    pub(super) fn remove_new_file(&mut self, seen: &Rope, cx: &mut Context<Self>) {
        if self.text_looked_at(cx).as_ref() != Some(seen) {
            return self.hub.fail(review::mixed(&files::name(&self.path)), cx);
        }
        let (path, data) = (self.path.clone(), self.hub.read(cx).paths.data.clone());
        let seen = seen.to_string();
        let removing = async move { review::remove(&path, &seen, &data) };
        spawn_then(cx, removing, |this, removed, cx| {
            if let Err(problem) = removed {
                this.hub.fail(problem, cx);
            }
            this.tell_of_changes(cx);
        })
        .detach();
    }

    pub(super) fn tell_of_changes(&self, cx: &mut Context<Self>) {
        let Some(code) = self.code() else {
            return;
        };
        let touched = code.review.touched.clone();
        self.hub.update(cx, |hub, cx| {
            for id in touched {
                hub.changed_files_of(&id, None, cx);
            }
        });
    }

    pub(super) fn decide_here(&mut self, keeps: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.part_here(cx) {
            Some(here) => self.settle_parts(here..here + 1, keeps, window, cx),
            None => self.step_to_change(true, window, cx),
        }
    }

    fn settle_parts(
        &mut self,
        chosen: Range<usize>,
        keeps: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(code) = self.code() else {
            return;
        };
        let found = code
            .review
            .drawn
            .borrow()
            .parts
            .get(chosen.clone())
            .map(|parts| {
                let is_new_file = parts.iter().any(|part| part.is_new_file);
                (is_new_file, parts.iter().all(|part| part.can_undo))
            });
        let Some((is_new_file, can_undo)) = found else {
            return;
        };
        if keeps {
            self.keep_parts(chosen, window, cx);
        } else if !can_undo {
            self.hub.fail(review::mixed(&files::name(&self.path)), cx);
        } else if is_new_file {
            self.undo_new_file(window, cx);
        } else {
            self.undo_parts(chosen, window, cx);
        }
    }

    pub(super) fn take_back_decision(
        &mut self,
        _: &Undo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.turn_decision(false, window, cx);
    }

    pub(super) fn decide_again(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        self.turn_decision(true, window, cx);
    }

    fn turn_decision(&mut self, is_decided: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(code) = self.code() else {
            return;
        };
        let editor = code.editor.read(cx);
        let last = if is_decided {
            code.review.taken_back.last()
        } else {
            code.review.decided.last()
        };
        let Some(last) = last.filter(|_| editor.focus_handle(cx).is_focused(window)) else {
            return;
        };
        let (now, next) = if is_decided {
            (&last.before, &last.after)
        } else {
            (&last.after, &last.before)
        };
        if now != editor.text() {
            return;
        }
        if !last.kept.is_empty() {
            let kept = last.kept.clone();
            cx.stop_propagation();
            self.set_kept(&kept, is_decided, cx);
            self.move_decision(is_decided);
            return;
        }
        let next = next.clone();
        cx.defer_in(window, move |this, _, cx| {
            let is_there = |code: &Code| *code.editor.read(cx).text() == next;
            if this.code().is_some_and(is_there) && this.move_decision(is_decided) {
                this.save_decision(cx);
            }
        });
    }

    fn move_decision(&mut self, is_decided: bool) -> bool {
        let Some(code) = self.code_mut() else {
            return false;
        };
        let (mut from, mut to) = (&mut code.review.decided, &mut code.review.taken_back);
        if is_decided {
            std::mem::swap(&mut from, &mut to);
        }
        let Some(decision) = from.pop() else {
            return false;
        };
        let saves = decision.saves;
        to.push(decision);
        saves
    }

    fn change_marks(&self, area: Bounds<Pixels>, cx: &mut Context<Self>) -> Option<Div> {
        let code = self.code()?;
        let ink = ink(cx);
        let editor = code.editor.read(cx);
        let height = editor.line_height()?;
        let rows = editor.visible_row_range()?;
        let last = editor.text().lines_len().saturating_sub(1);
        let drawn = code.review.drawn.borrow();
        let marks = drawn.parts.iter().enumerate();
        let marks = marks.filter_map(|(at, part)| {
            let is_open = drawn.open == Some(at);
            let above = height * if is_open { part.rows() } else { 0 } as f32;
            let start = part.at.start.clamp(rows.start, last);
            let first = editor.row_bounds(start)?;
            let top = if part.at.start <= last {
                first.top() - above
            } else {
                first.bottom()
            } - area.top();
            let bottom = match part.at.end.min(rows.end).checked_sub(1) {
                Some(end) if end >= start => editor.row_bounds(end)?.bottom() - area.top(),
                _ => top + above,
            };
            let is_past = part.at.end.max(part.at.start + 1) <= rows.start;
            if part.is_new_file || is_past || top > area.size.height {
                return None;
            }
            let title = self.hub.read(cx).session(&part.found[0].0);
            let told = title.map(|session| format!("Changed in {}", session.title));
            let told = told.unwrap_or_else(|| "Changed by an agent".to_owned());
            let mark = div()
                .id(("agent-change", at))
                .group("agent-change")
                .pressable(told.clone(), ink)
                .absolute()
                .top(top - px(3.) * f32::from(top == bottom))
                .left(MARK_AT)
                .w(px(9.))
                .h((bottom - top).max(px(6.)))
                .flex()
                .justify_center()
                .cursor_pointer()
                .child(
                    div()
                        .w(px(2.))
                        .h_full()
                        .rounded(px(1.))
                        .bg(ink.muted.opacity(0.6))
                        .group_hover("agent-change", |style| style.bg(ink.text)),
                )
                .tooltip(tip(told))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.turn_part(at, window, cx);
                }));
            let old = is_open.then(|| self.old_lines(part, code, top, area, cx));
            let is_lit = drawn.lit == Some(at) && code.history.open.is_none();
            let buttons = is_lit.then(|| {
                let top = (top - PRESSED_HEIGHT).max(px(0.));
                self.part_buttons(at, part.can_undo, drawn.parts.len(), cx)
                    .top(top)
            });
            Some(div().children(old.flatten()).child(mark).children(buttons))
        });
        let whole = div().relative().w(area.size.width).h(area.size.height);
        Some(whole.overflow_hidden().children(marks.collect::<Vec<_>>()))
    }

    fn old_lines(
        &self,
        part: &Part,
        code: &Code,
        top: Pixels,
        area: Bounds<Pixels>,
        cx: &App,
    ) -> Option<Div> {
        let editor = code.editor.read(cx);
        let height = editor.line_height()?;
        let left = editor.input_bounds().origin.x - area.origin.x + editor.text_origin_offset()?;
        let scrolled = editor.scroll_offset().x;
        let more = part.old.len() - part.rows().min(part.old.len());
        let shown = part.old.iter().take(part.rows() - usize::from(more > 0));
        let lines = shown.map(|line| {
            let line = line
                .trim_end()
                .replace('\t', &" ".repeat(code.indent.width));
            div()
                .relative()
                .left(scrolled)
                .h(height)
                .whitespace_nowrap()
                .child(line)
        });
        Some(
            v_flex()
                .absolute()
                .top(top)
                .left(left)
                .right_0()
                .overflow_hidden()
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(px(self.settings(cx).text_size))
                .line_height(height)
                .text_color(ink(cx).muted)
                .children(lines)
                .when(more > 0, |this| {
                    this.child(div().h(height).child(format!("{} more lines", more + 1)))
                }),
        )
    }

    fn part_buttons(&self, at: usize, can_undo: bool, count: usize, cx: &Context<Self>) -> Div {
        let ink = ink(cx);
        let step = |id: &'static str, glyph, told: &'static str, forward: bool| {
            tool(id, glyph, told).on_click(cx.listener(move |this, _, window, cx| {
                this.step_to_change(forward, window, cx);
            }))
        };
        let decide = |id: &'static str, label: &'static str, keeps: bool| {
            small_button(id, label)
                .ghost()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.settle_parts(at..at + 1, keeps, window, cx);
                }))
        };
        h_flex()
            .absolute()
            .right(px(16.))
            .h(PRESSED_HEIGHT)
            .px_0p5()
            .rounded(corner(6.))
            .border_1()
            .border_color(ink.outline)
            .bg(ink.overlay)
            .text_size(px(12.))
            .on_mouse_move(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(count > 1, |this| {
                let place = format!("{} of {count}", at + 1);
                this.child(div().px_1p5().text_color(ink.muted).child(place))
                    .child(step(
                        "previous-part",
                        IconName::ArrowUp,
                        "Previous change",
                        false,
                    ))
                    .child(step("next-part", IconName::ArrowDown, "Next change", true))
            })
            .when(can_undo, |this| {
                this.child(decide("undo-part", "Undo", false))
            })
            .child(decide("keep-part", "Keep", true))
    }

    pub(super) fn changes_drawn(
        &self,
        code: &Code,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if code.review.drawn.borrow().parts.is_empty() {
            return None;
        }
        let this = cx.entity();
        let marks = canvas(
            move |bounds, window, cx| {
                let marks = this.update(cx, |this, cx| this.change_marks(bounds, cx));
                let mut marks = marks?.into_any_element();
                marks.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
                Some(marks)
            },
            |_, marks, window, cx| {
                if let Some(mut marks) = marks {
                    marks.paint(window, cx);
                }
            },
        );
        Some(marks.absolute().inset_0())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::edits::{Did, Edit, swapped};
    use std::prelude::v1::test;

    #[test]
    fn a_change_a_session_shares_with_its_copy_is_kept_in_both() {
        let path = PathBuf::from("gate.txt");
        let (first, now) = ("gate\nhinge\npost\n", "gate\noiled hinge\nred post\n");
        let look = |did| {
            let mut record = Record::default();
            record.edits.push(Edit {
                at_ms: 1,
                path: path.clone(),
                did,
            });
            review::look_at(Agent::Claude, &record, &Kept::default(), &path, now, false).unwrap()
        };
        let whole = look(Did::Changed(swapped(first, now)));
        let half = look(Did::Changed(swapped("gate\noiled hinge\npost\n", now)));
        let found = [("gate", &whole), ("copy", &whole), ("other", &half)];
        let found = found.map(|(id, reviewed)| (id.to_owned(), reviewed.clone()));
        let parts = parts_of(found.into(), None, now);
        let sessions = parts
            .iter()
            .map(|part| part.found.iter().map(|(id, _)| &**id));
        let sessions = sessions.map(Iterator::collect::<Vec<_>>);
        assert_eq!(sessions.collect::<Vec<_>>(), [["gate", "copy"]]);
    }

    #[test]
    fn a_change_that_is_partly_committed_has_no_undo() {
        let at = |base: Option<&str>, old: &str, now: &str| {
            let path = PathBuf::from("gate.txt");
            let mut record = Record::default();
            record.edits.push(Edit {
                at_ms: 1,
                path: path.clone(),
                did: Did::Changed(swapped(old, now)),
            });
            let looked =
                review::look_at(Agent::Claude, &record, &Kept::default(), &path, now, true);
            let parts = parts_of(vec![("gate".to_owned(), looked.unwrap())], base, now);
            let places = parts
                .iter()
                .map(|part| (part.at.start, part.at.end, part.can_undo));
            places.collect::<Vec<_>>()
        };
        let old = "gate\nhinge\npost\nlast\n";
        let now = "gate\noiled hinge\nred post\nlast\n";
        for base in [None, Some(old)] {
            assert_eq!(at(base, old, now), [(1, 3, true)]);
        }
        assert!(at(Some(now), old, now).is_empty());
        let half = "gate\noiled hinge\npost\nlast\n";
        assert_eq!(at(Some(half), old, now), [(1, 3, false)]);

        let gone = "gate\nlast\n";
        assert_eq!(at(Some(old), old, gone), [(1, 1, true)]);
        assert_eq!(at(Some("gate\npost\nlast\n"), old, gone), [(1, 1, false)]);

        let twice = "gate\nhinge\nhinge\nlast\n";
        assert_eq!(at(Some(twice), twice, gone), [(1, 1, true)]);
        assert_eq!(
            at(Some("gate\nhinge\nlast\n"), twice, gone),
            [(1, 1, false)]
        );
        let (beside_mine, mine) = ("gate\nhinge\nplum\nlast\n", "gate\nplum\nlast\n");
        assert_eq!(at(Some(gone), beside_mine, mine), [(1, 1, false)]);

        for (before_mine, can_undo) in [
            ("gate\nplum\nlast\n", true),
            ("gate\nplum\npost\nlast\n", false),
        ] {
            assert_eq!(at(Some(before_mine), old, now), [(1, 3, can_undo)]);
        }
    }
}
