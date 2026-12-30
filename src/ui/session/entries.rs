use super::SessionTab;
use super::code::Shape;
use super::diagram::MERMAID;
use super::finding::Search;
use super::offering::{COPY_MESSAGE, SAVE_ANSWER};
use crate::agents::conversation::{Conversation, State};
use crate::agents::edits::Kind;
use crate::agents::steps::{Change, Ending, Picture, Step};
use crate::agents::transcript::Entry;
use crate::files;
use crate::live::Activity;
use crate::system::local_time;
use crate::theme::{Ink, corner, ink, mono};
use crate::ui::kinds::file_icon;
use crate::ui::links::on_link;
use crate::ui::parts::{HubExt, Pressed, after, chevron, one_line, plural, tip};
use crate::ui::request_body::{CODE_LINE, small};
use crate::ui::resuming::is_ours;
use crate::ui::scripts::lasted;
use crate::ui::usage::date;
use crate::ui::viewer::media::linked;
use crate::ui::{Open, icon, motion, now_ms, tool};
use crate::worktime::local_day;
use gpui_kit::assets::IconName;
use gpui_kit::base::text::{TextView as YourText, TextViewMotion};
use gpui_kit::component::button::Button;
use gpui_kit::component::diff::{Diff, DiffFile, DiffState};
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use std::{fs, io};

const TALLEST: Pixels = px(420.);
const ALMOST_AT_END: Pixels = px(120.);
const TALLEST_PICTURE: f32 = 360.;
const LINES_SHOWN: usize = 24;
const LINES_RUNNING: usize = 8;
const WORTH_TELLING: u64 = 2_000;
pub(super) const ARRIVING: usize = 6;

struct Folded<'a> {
    glyph: IconName,
    label: &'static str,
    first: String,
    text: &'a str,
}

fn printed_in(data: &Path) -> PathBuf {
    data.join("printed")
}

pub fn forget_printed(data: &Path) {
    files::forget_older(&printed_in(data), Duration::from_secs(7 * 24 * 60 * 60));
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    Entry(usize),
    Steps(usize, usize),
}

impl Row {
    fn is_in_place_of(&self, was: &Self) -> bool {
        match (was, self) {
            (Self::Steps(was, _), Self::Steps(is, _)) => was == is,
            _ => was == self,
        }
    }
}

pub fn rows(entries: &[Entry], opened: &HashSet<usize>) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut from = 0;
    while from < entries.len() {
        let steps = entries[from..]
            .iter()
            .take_while(|entry| entry.is_work())
            .count();
        let to = from + steps.max(1);
        if steps == 0 {
            rows.push(Row::Entry(from));
        } else {
            rows.push(Row::Steps(from, to));
            if (from..to).any(|at| opened.contains(&at)) {
                rows.extend((from..to).map(Row::Entry));
            }
        }
        from = to;
    }
    rows
}

fn keys(entries: &[Entry], within: &str) -> Vec<String> {
    let (mut turn, mut nth) = (0, 0);
    let keys = entries.iter().map(|entry| {
        match entry {
            Entry::Step(step) if !step.id.is_empty() => return step.id.clone(),
            Entry::User(_) => (turn, nth) = (turn + 1, 0),
            _ => nth += 1,
        }
        format!("{within}#{turn}.{nth}")
    });
    keys.collect()
}

impl SessionTab {
    fn on_cards(&self, index: usize, cx: &Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let cards = self.cards_of(index, cx);
        let board = self.board.as_ref().map(|board| board.read(cx));
        let marks = cards.iter().enumerate().map(|(nth, card)| {
            let (tab, shown) = (cx.weak_entity(), card.clone());
            let place = board.and_then(|board| board.place_of(card));
            let mark = h_flex()
                .id(("on-card", index * 100 + nth))
                .min_w_0()
                .gap_1()
                .child(icon(IconName::StickyNote, 12.))
                .child(div().min_w_0().truncate().child(card.name.clone()));
            match place {
                Some(place) => mark
                    .pressable(format!("On the board: {place}"), ink)
                    .tooltip(tip(place))
                    .cursor_pointer()
                    .hover(|style| style.text_color(ink.text))
                    .on_click(move |_, window, cx| Self::show_card(&tab, &shown, window, cx)),
                None => mark.tooltip(tip("Removed from board")),
            }
        });
        (!cards.is_empty()).then(|| {
            h_flex()
                .absolute()
                .top(px(3.))
                .left_4()
                .max_w(relative(0.6))
                .gap_3()
                .text_size(px(12.))
                .text_color(ink.muted)
                .children(marks)
        })
    }
}

fn at_work(entries: &[Entry]) -> Option<&Entry> {
    let is_unfinished =
        |entry: &&Entry| matches!(entry, Entry::Step(step) if step.outcome.is_none());
    entries.iter().rfind(is_unfinished).or(entries.last())
}

pub fn image_of(picture: &Picture) -> Image {
    let format = match picture.as_slice() {
        [0xFF, 0xD8, ..] => ImageFormat::Jpeg,
        [b'G', b'I', b'F', ..] => ImageFormat::Gif,
        [b'R', b'I', b'F', b'F', ..] => ImageFormat::Webp,
        _ => ImageFormat::Png,
    };
    Image::from_bytes(format, picture.to_vec())
}

pub(super) fn called(step: &Step) -> String {
    if step.name.contains([':', ' ']) || step.name.contains(char::is_uppercase) {
        return step.name.clone();
    }
    let mut letters = step.name.chars();
    let first = letters.next().map(|first| first.to_ascii_uppercase());
    let words = first.into_iter().chain(letters).collect::<String>();
    words.replace('_', " ")
}

fn steps_of(entries: &[Entry]) -> impl Iterator<Item = &Step> {
    entries.iter().filter_map(|entry| match entry {
        Entry::Step(step) => Some(&**step),
        _ => None,
    })
}

pub fn used(entries: &[Entry]) -> String {
    let mut tools = Vec::<(String, usize)>::new();
    for name in steps_of(entries).map(called) {
        match tools.iter_mut().find(|(known, _)| *known == name) {
            Some((_, times)) => *times += 1,
            None => tools.push((name, 1)),
        }
    }
    tools
        .into_iter()
        .map(|(name, times)| match times {
            1 => name,
            _ => format!("{name} ×{times}"),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn first_words(text: &str) -> String {
    let first = text.lines().find(|line| !line.trim().is_empty());
    first.unwrap_or_default().trim_matches('*').to_owned()
}

fn took(entries: &[Entry]) -> Option<u64> {
    let started = steps_of(entries).find_map(|step| step.at_ms)?;
    let ended = steps_of(entries)
        .filter_map(|step| step.outcome.as_ref()?.at_ms)
        .max()?;
    Some(ended.saturating_sub(started))
}

fn worth_telling(took: Option<u64>) -> Option<String> {
    took.filter(|took| *took >= WORTH_TELLING)
        .map(|took| lasted(Duration::from_millis(took)))
}

pub(super) fn glyph(step: &Step) -> IconName {
    let name = step.name.to_lowercase();
    if !step.changes.is_empty() || name == "write" {
        return IconName::FilePen;
    }
    if name == "task" {
        return IconName::Bot;
    }
    let glyphs: [(&[&str], _); 9] = [
        (&["edit", "write_file"], IconName::FilePen),
        (&[": "], IconName::Plug),
        (&["web", "url", "browser"], IconName::Globe),
        (
            &["todo", "taskcreate", "taskupdate", "tasklist", "plan"],
            IconName::ListTodo,
        ),
        (&["image", "picture"], IconName::Image),
        (&["agent"], IconName::Bot),
        (&["bash", "shell", "command"], IconName::SquareTerminal),
        (
            &["grep", "glob", "search", "find", "list"],
            IconName::Search,
        ),
        (&["read", "view"], IconName::FileText),
    ];
    let known = glyphs
        .into_iter()
        .find(|(parts, _)| parts.iter().any(|part| name.contains(part)));
    known.map_or(IconName::Wrench, |(_, glyph)| glyph)
}

fn patch(change: &Change) -> (String, usize) {
    let name = files::name(Path::new(&change.path));
    let mut text = format!("diff --git a/{name} b/{name}\n--- a/{name}\n+++ b/{name}\n");
    let (mut moved, mut lines) = (0isize, 0);
    for part in &change.parts {
        let count = |but: Kind| part.lines.iter().filter(|line| line.kind != but).count();
        let (old, new) = (count(Kind::Added), count(Kind::Removed));
        let at = |start: isize, count: usize| start.max(0) + isize::from(count > 0);
        text.push_str(&format!(
            "@@ -{},{old} +{},{new} @@\n",
            at(part.at as isize - moved, old),
            at(part.at as isize, new),
        ));
        for line in &part.lines {
            text.push(match line.kind {
                Kind::Added => '+',
                Kind::Removed => '-',
                _ => ' ',
            });
            text.push_str(&line.text);
            text.push('\n');
        }
        moved += new as isize - old as isize;
        lines += part.lines.len() + 1;
    }
    (text, lines)
}

pub(super) fn last_lines(text: &str, most: usize) -> String {
    let lines = text.lines().collect::<Vec<_>>();
    lines[lines.len().saturating_sub(most)..].join("\n")
}

pub(super) fn copies_code(code: String) -> Button {
    tool("copy-code", IconName::Copy, "Copy code").on_click(move |_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
    })
}

fn lines_around(text: &str, line: usize) -> String {
    let first = line.saturating_sub(LINES_SHOWN / 2);
    let lines = text.lines().skip(first).take(LINES_SHOWN);
    lines.collect::<Vec<_>>().join("\n")
}

pub fn plus_minus(added: usize, removed: usize, ink: &Ink) -> Div {
    h_flex()
        .gap_1()
        .when(added > 0, |this| {
            this.child(div().text_color(ink.positive).child(format!("+{added}")))
        })
        .when(removed > 0, |this| {
            this.child(div().text_color(ink.danger).child(format!("−{removed}")))
        })
}

fn said_at(at_ms: u64, now: u64) -> String {
    let (time, day) = (local_time(at_ms), local_day(at_ms));
    match day == local_day(now) {
        true => time,
        false => format!("{}, {time}", date(day)),
    }
}

type Shown = Vec<(Entity<DiffState>, usize)>;

#[derive(Default)]
pub struct Unfolded {
    pub(super) turned: HashMap<String, bool>,
    pub(super) shapes: HashMap<String, HashSet<Shape>>,
    pub(super) names: RefCell<HashMap<String, (String, Option<String>)>>,
    whole: HashSet<String>,
    diffs: RefCell<HashMap<String, Shown>>,
    pictures: RefCell<HashMap<usize, (Picture, Arc<Image>)>>,
}

impl Unfolded {
    pub fn clear(&mut self) {
        *self = Self {
            turned: std::mem::take(&mut self.turned),
            shapes: std::mem::take(&mut self.shapes),
            whole: std::mem::take(&mut self.whole),
            ..Self::default()
        };
    }

    pub(super) fn known_pictures(&self) -> HashSet<u64> {
        let pictures = self.pictures.borrow();
        pictures.values().map(|(_, image)| image.id()).collect()
    }

    fn picture(&self, picture: &Picture) -> Arc<Image> {
        self.pictures
            .borrow_mut()
            .entry(Arc::as_ptr(picture) as usize)
            .or_insert_with(|| {
                let image = Arc::new(image_of(picture));
                (picture.clone(), image)
            })
            .1
            .clone()
    }
}

impl SessionTab {
    pub(super) fn said(&self) -> &Conversation {
        self.helper_said()
            .or(self.part.as_ref())
            .unwrap_or(&self.conversation)
    }

    fn key(&self, index: usize) -> String {
        self.keys[index].clone()
    }

    pub(super) fn is_at_work(&self, index: usize) -> bool {
        self.is_going_on() && self.said().entries[index..].iter().all(Entry::is_work)
    }

    pub(super) fn is_unfolded(&self, key: &str) -> bool {
        self.unfolded.turned.get(key) == Some(&true)
    }

    fn is_open(&self, index: usize, step: &Step) -> bool {
        let turned = self.unfolded.turned.get(&self.key(index));
        turned.copied().unwrap_or(step.stands_alone())
    }

    fn are_opened(&self, from: usize, to: usize) -> bool {
        let mut keys = self.keys[from..to].iter();
        keys.any(|key| self.opened.contains(key))
    }

    pub(super) fn forget_unnamed(&mut self) {
        let is_named = |key: &String| !key.contains('#');
        self.opened.retain(is_named);
        self.unfolded.turned.retain(|key, _| is_named(key));
    }

    pub(super) fn follow_new_names(&mut self) {
        for (live, saved) in self.conversation.renamed() {
            if self.opened.remove(live) {
                self.opened.insert(saved.clone());
            }
            if let Some(turned) = self.unfolded.turned.remove(live) {
                self.unfolded.turned.insert(saved.clone(), turned);
            }
        }
    }

    pub(super) fn notice_arrivals(&mut self, cx: &App) {
        let entries = self.conversation.entries.len();
        let known = self.seen.replace(entries).unwrap_or(entries);
        let is_shown = self.part.is_none() && self.helper_said().is_none();
        if is_shown && entries.saturating_sub(known) <= ARRIVING {
            let now = cx.background_executor().now();
            self.arrived.add(known..entries, now);
        }
    }

    pub(super) fn arrange(&mut self) {
        self.keys = keys(&self.said().entries, &self.place_read());
        let keys = self.keys.iter().enumerate();
        let opened = keys.filter(|(_, key)| self.opened.contains(*key));
        let opened = opened.map(|(at, _)| at).collect();
        let mut rows = rows(&self.said().entries, &opened);
        self.keep_blocked_in_view(&mut rows);
        let before = self
            .rows
            .iter()
            .zip(&rows)
            .take_while(|(was, is)| is.is_in_place_of(was))
            .count();
        let after = self.rows[before..]
            .iter()
            .rev()
            .zip(rows[before..].iter().rev())
            .take_while(|(was, is)| was == is)
            .count();
        self.list
            .splice(before..self.rows.len() - after, rows.len() - after - before);
        self.rows = rows;
    }

    pub(super) fn way_down(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let below =
            self.list.max_offset_for_scrollbar() + self.list.scroll_px_offset_for_scrollbar();
        let is_away =
            self.part.is_none() && !self.list.is_following_tail() && below.y > ALMOST_AT_END;
        let show_latest = cx.listener(|this, _, _, cx| this.show_latest(cx));
        let pill = || {
            h_flex()
                .id("down")
                .pressable("Latest messages", ink)
                .h(px(32.))
                .px_3()
                .gap_1p5()
                .rounded_full()
                .border_1()
                .border_color(ink.outline_strong)
                .bg(ink.overlay)
                .shadow_md()
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(ink.text)
                .hover(|style| style.bg(ink.raised))
                .child(icon(IconName::ArrowDown, 13.))
                .child(if self.is_going_on() {
                    "Follow along"
                } else {
                    "Latest"
                })
                .on_click(show_latest)
        };
        let pill = motion::while_here("way-down", is_away, pill, window, cx)?;
        Some(
            h_flex()
                .absolute()
                .bottom_3()
                .left_0()
                .right_0()
                .justify_center()
                .child(pill),
        )
    }

    pub(super) fn measure_from(&mut self, index: usize) {
        let from = self.rows.partition_point(|row| match row {
            Row::Entry(at) => *at < index,
            Row::Steps(_, to) => *to <= index,
        });
        self.list.remeasure_items(from..self.rows.len());
    }

    pub(super) fn unfold(&mut self, index: usize) {
        self.unfolded.turned.insert(self.key(index), true);
    }

    pub(super) fn row(&self, at: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (index, row) = match self.rows.get(at) {
            Some(&Row::Entry(index)) => {
                let offers = cx.listener(move |this, event: &MouseUpEvent, window, cx| {
                    this.offer_message(index, event.position, window, cx);
                });
                let entry = self.entry(index, at, window, cx);
                (index, entry.on_mouse_up(MouseButton::Right, offers))
            }
            Some(&Row::Steps(from, to)) => (from, self.steps(from, to, cx)),
            None => return div().into_any_element(),
        };
        let row = row.children(self.what_it_changed(at, window, cx));
        let is_said = matches!(self.said().entries.get(index), Some(Entry::User(_)));
        match is_said {
            true => self.arrived.show_sent(index, row, window, cx),
            false => self.arrived.show(index, row, window, cx),
        }
        .into_any_element()
    }

    fn wide(&self) -> Div {
        let (size, spacing) = self.look;
        div()
            .w_full()
            .px_4()
            .text_size(px(size))
            .line_height(relative(spacing))
    }

    pub(super) fn small(&self) -> Pixels {
        small(self.look.0)
    }

    fn steps(&self, from: usize, to: usize, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let open = self.are_opened(from, to);
        let entries = &self.said().entries[from..to];
        let (mut count, mut failed, mut refused, mut added, mut removed) = (0, 0, 0, 0, 0);
        for step in steps_of(entries) {
            let (more, less) = step.lines();
            count += 1;
            failed += usize::from(self.ending_of(step) == Some(Ending::Failed));
            refused += usize::from(self.ending_of(step) == Some(Ending::Refused));
            added += more;
            removed += less;
        }
        let working = to == self.said().entries.len() && self.is_at_work(from);
        let steps = match count {
            0 if working => "Thinking".to_owned(),
            0 => "Thoughts".to_owned(),
            _ => plural(count, "step"),
        };
        self.wide().py_1().child(
            h_flex()
                .id(("steps", from))
                .pressable(steps.clone(), ink)
                .aria_expanded(open)
                .min_h(px(32.))
                .px_3()
                .gap_2()
                .rounded(corner(8.))
                .bg(ink.surface)
                .cursor_pointer()
                .text_size(self.small())
                .text_color(ink.muted)
                .hover(|style| style.text_color(ink.text).bg(ink.raised))
                .child(chevron("opened", open, 14.))
                .child(div().flex_shrink_0().child(steps))
                .child(one_line(match at_work(entries) {
                    Some(entry) if working => self.does(entry),
                    _ => used(entries),
                }))
                .children(
                    [(failed, "failed"), (refused, "not allowed")]
                        .into_iter()
                        .filter(|(steps, _)| *steps > 0)
                        .map(|(steps, how)| {
                            div()
                                .flex_shrink_0()
                                .text_color(ink.danger)
                                .child(format!("{steps} {how}"))
                        }),
                )
                .child(plus_minus(added, removed, ink).flex_shrink_0())
                .children(
                    worth_telling(took(entries))
                        .filter(|_| !working)
                        .map(|took| div().flex_shrink_0().child(took)),
                )
                .when(working && !self.needs_you(cx), |this| {
                    this.child(motion::working(ink.muted))
                })
                .on_click(cx.listener(move |this, _, _, cx| this.turn_steps(from, to, cx))),
        )
    }

    fn needs_you(&self, cx: &App) -> bool {
        self.standing(cx).doing.activity() == Activity::NeedsYou
    }

    fn does(&self, entry: &Entry) -> String {
        match entry {
            Entry::Step(step) => format!("{} {}", called(step), self.detail(step)),
            Entry::Note(text) | Entry::Thought(text) => first_words(text),
            _ => String::new(),
        }
    }

    pub(super) fn turn_steps(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let keys = self.keys[from..to].to_vec();
        let is_open = self.are_opened(from, to);
        if is_open {
            self.opened.retain(|key| !keys.contains(key));
        } else {
            self.opened.extend(keys);
        }
        self.list.pause_following_tail();
        self.arrange();
        let is_only = !is_open && to - from == 1;
        if is_only
            && !self.unfolded.turned.contains_key(&self.key(from))
            && let Some(at) = self.rows.iter().position(|&row| row == Row::Entry(from))
        {
            self.turn_step(from, at, true, cx);
        }
        cx.notify();
    }

    fn entry(&self, index: usize, at: usize, window: &Window, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let branches = self.branches(index, cx);
        let sought = self
            .search
            .as_ref()
            .and_then(Search::spot)
            .is_some_and(|spot| self.is_at(index, spot));
        let state = self.said().state(index);
        let wide = self.wide().when(sought, |this| {
            this.rounded(corner(8.)).bg(ink.selection.opacity(0.6))
        });
        let draws = state != Some(State::Open)
            && matches!(self.said().entries.get(index), Some(Entry::Reply(text)) if text.contains(MERMAID));
        let markdown = |text: &String| {
            let (hub, folder) = (self.hub.clone(), self.cwd.clone());
            let key = self.key(index);
            TextView::markdown(("entry", index), text.clone())
                .image_source(|link| linked(link, None))
                .style(TextViewStyle::default().code_block(self.code_style(&key)))
                .selectable(true)
                .stream_fade(state == Some(State::Open) && self.is_going_on())
                .code_block_actions(self.code_tools(key, at, draws, cx))
                .when(draws, |view| {
                    view.markdown_extensions(self.drawn_blocks(at, cx))
                })
                .on_link_click(on_link(hub, folder))
        };
        let is_reached = self.reached == Some(index);
        let time = self.said().at_ms(index);
        let settled = |text: &String| match state {
            Some(State::Open) => text.clone(),
            _ => self.with_links(self.key(index), text, cx),
        };
        let this = cx.weak_entity();
        let copy = |text: &String, saves: bool| {
            let (text, this) = (text.clone(), this.clone());
            h_flex()
                .absolute()
                .right_4()
                .text_size(px(12.))
                .text_color(ink.muted)
                .map(|this| {
                    if is_reached {
                        return this.track_focus(&self.tools);
                    }
                    this.invisible()
                        .group_hover("said", |style| style.visible())
                })
                .children(time.map(|at_ms| div().pr_2().child(said_at(at_ms, now_ms()))))
                .children(branches)
                .child(
                    tool(("copy", index), IconName::Copy, COPY_MESSAGE).on_click(
                        move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                        },
                    ),
                )
                .when(saves, |buttons| {
                    buttons.child(tool(("save", index), IconName::Save, SAVE_ANSWER).on_click(
                        move |_, _, cx| {
                            this.update(cx, |this, cx| this.save_answer(index, cx)).ok();
                        },
                    ))
                })
        };
        let line = |words: String| {
            h_flex()
                .gap_3()
                .text_size(self.small())
                .text_color(ink.muted)
                .child(div().flex_1().h(px(1.)).bg(ink.outline))
                .child(words)
                .child(div().flex_1().h(px(1.)).bg(ink.outline))
        };
        match self.said().entries.get(index) {
            Some(Entry::User(text)) => {
                let is_sending = state == Some(State::Sending);
                wide.group("said")
                    .relative()
                    .pt_6()
                    .pb_2()
                    .when(is_ours(text), |this| {
                        this.child(line("Resumed after restart".to_owned())).child(
                            div()
                                .pt_3()
                                .pb_1()
                                .px_4()
                                .text_size(px(12.))
                                .text_color(ink.muted)
                                .child("Sent by Lattice after restart"),
                        )
                    })
                    .child(
                        div()
                            .px_4()
                            .py_3()
                            .rounded(corner(10.))
                            .border_1()
                            .border_color(ink.yours_edge)
                            .bg(ink.yours)
                            .child(
                                YourText::markdown(("entry", index), text.clone())
                                    .image_source(|link| linked(link, None))
                                    .style(ink.on_yours(&self.code_style(&self.key(index))))
                                    .selectable(true)
                                    .motion(TextViewMotion::default())
                                    .code_block_actions(self.code_tools(
                                        self.key(index),
                                        at,
                                        false,
                                        cx,
                                    ))
                                    .on_link_click(on_link(self.hub.clone(), self.cwd.clone())),
                            ),
                    )
                    .children(self.on_cards(index, cx))
                    .child(copy(text, false).top_0())
                    .when(is_sending, |this| {
                        this.child(
                            div()
                                .pt_1()
                                .text_right()
                                .text_size(px(13.))
                                .text_color(ink.muted)
                                .child("Sending"),
                        )
                    })
            }
            Some(Entry::Reply(text)) => wide
                .group("said")
                .relative()
                .py_3()
                .child(markdown(&settled(text)).text_color(ink.text))
                .when(state != Some(State::Open), |this| {
                    this.child(copy(text, true).top(px(-4.)))
                }),
            Some(Entry::Note(text)) => wide.py_1().child(
                div()
                    .group("said")
                    .pl_5()
                    .text_size(self.small())
                    .child(markdown(&settled(text)).text_color(ink.muted)),
            ),
            Some(Entry::Heard { from, text }) => wide.py_2().child(
                v_flex()
                    .group("said")
                    .relative()
                    .px_4()
                    .py_3()
                    .gap_1()
                    .rounded(corner(10.))
                    .border_1()
                    .border_color(ink.outline_strong)
                    .child(
                        h_flex()
                            .gap_2()
                            .text_size(self.small())
                            .text_color(ink.muted)
                            .child(icon(IconName::Bot, 14.))
                            .child(one_line(format!("From {from}"))),
                    )
                    .child(markdown(&settled(text)).text_color(ink.text))
                    .child(copy(text, false).top_2()),
            ),
            Some(Entry::Spoken { by_you, text }) => {
                let (who, color) = match by_you {
                    true => ("You", ink.text),
                    false => ("Claude", ink.muted),
                };
                wide.py_1().child(
                    h_flex()
                        .group("said")
                        .relative()
                        .items_start()
                        .gap_3()
                        .pl_3()
                        .border_l_2()
                        .border_color(ink.outline_strong)
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .w(px(76.))
                                .h(px(24.))
                                .gap_1p5()
                                .text_size(self.small())
                                .text_color(ink.muted)
                                .child(icon(IconName::Phone, 12.))
                                .child(one_line(who)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(markdown(&settled(text)).text_color(color)),
                        )
                        .child(copy(text, false).top_0()),
                )
            }
            Some(Entry::Thought(text)) => {
                let is_new = self.is_at_work(index) && index + 1 == self.said().entries.len();
                let shown = Folded {
                    glyph: IconName::Brain,
                    label: if is_new { "Thinking" } else { "Thought" },
                    first: first_words(text),
                    text,
                };
                self.folded(wide, index, at, shown, window, cx)
            }
            Some(Entry::Summary(text)) => {
                let shown = Folded {
                    glyph: IconName::ScrollText,
                    label: "Summary",
                    first: "Summary of earlier messages kept in context".to_owned(),
                    text,
                };
                self.folded(wide, index, at, shown, window, cx)
            }
            Some(Entry::Mark(text)) => wide.py_2().child(line(text.clone())),
            Some(Entry::Picture(picture)) => wide.py_1().child(self.shown(picture, cx)),
            Some(Entry::Step(step)) => match &step.findings {
                Some(findings) => {
                    let card = self.findings(&self.key(index), at, findings, cx);
                    wide.py_2().child(card)
                }
                None => match step.started() {
                    Some(started) => self.started_row(wide, index, started, self.detail(step), cx),
                    None => self.step_row(wide, index, at, step, window, cx),
                },
            },
            None => div(),
        }
    }

    fn folded(
        &self,
        wide: Div,
        index: usize,
        at: usize,
        shown: Folded,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let ink = ink(cx);
        let is_open = self.is_unfolded(&self.key(index));
        wide.child(
            h_flex()
                .id(("folded", index))
                .pressable(shown.label, ink)
                .aria_expanded(is_open)
                .min_h(px(28.))
                .pl_5()
                .gap_2()
                .cursor_pointer()
                .text_size(self.small())
                .text_color(ink.muted)
                .hover(|style| style.text_color(ink.text))
                .child(icon(shown.glyph, 14.))
                .child(div().flex_shrink_0().child(shown.label))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .when(!is_open, |this| this.child(shown.first)),
                )
                .on_click(
                    cx.listener(move |this, _, _, cx| this.turn_step(index, at, !is_open, cx)),
                ),
        )
        .when(is_open, |this| {
            let words = div()
                .ml(px(27.))
                .pl_3()
                .pb_2()
                .border_l_1()
                .border_color(ink.outline_strong)
                .text_size(self.small())
                .child(
                    TextView::markdown(("unfolded", index), shown.text.to_owned())
                        .image_source(|link| linked(link, None))
                        .selectable(true)
                        .on_link_click(on_link(self.hub.clone(), self.cwd.clone()))
                        .text_color(ink.muted),
                );
            this.child(self.unfolding.show(index, words, window, cx))
        })
    }

    fn result(&self, index: usize, step: &Step, cx: &App) -> Div {
        let ink = ink(cx);
        let this = h_flex().flex_shrink_0().gap_2().ml_auto();
        let Some(outcome) = &step.outcome else {
            return this.when(self.is_at_work(index) && !self.needs_you(cx), |this| {
                this.child("running").child(motion::working(ink.muted))
            });
        };
        if step.is_in_background() {
            return this.child(match (step.is_helper(), self.goes_on_behind(step, cx)) {
                (true, true) => "works in the background",
                (true, false) => "worked in the background",
                (false, true) => "runs in the background",
                (false, false) => "ran in the background",
            });
        }
        let (added, removed) = step.lines();
        let bad = |text: String| div().text_color(ink.danger).child(text);
        let ending = self.ending_of(step).unwrap_or(outcome.ending);
        this.map(|this| match (ending, outcome.code) {
            (Ending::Failed, Some(code)) => this.child(bad(format!("exit {code}"))),
            (Ending::Failed, None) => this.child(bad("failed".to_owned())),
            (Ending::Refused, _) => this.child(bad("not allowed".to_owned())),
            (Ending::Stopped, _) => this.child("stopped"),
            (Ending::Done, _) if added + removed > 0 => this.child(plus_minus(added, removed, ink)),
            (Ending::Done, _) => this.children(outcome.summary.clone().or_else(|| {
                let lines = outcome.output.lines().count() + outcome.left_out;
                (lines > 0).then(|| plural(lines, "line"))
            })),
        })
        .children(worth_telling(outcome.took_ms))
    }

    fn step_row(
        &self,
        wide: Div,
        index: usize,
        at: usize,
        step: &Step,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let ink = ink(cx);
        let is_open = self.is_open(index, step);
        let result = self.result(index, step, cx);
        let blocked = self.blocked(at, step, cx);
        let body = is_open.then(|| {
            let body = self.body(index, at, step, cx);
            self.unfolding.show(index, body, window, cx)
        });
        let file = match &step.changes[..] {
            [only] => Some(only.path.as_str()),
            [] if matches!(glyph(step), IconName::FileText | IconName::FilePen) => {
                step.detail.lines().next()
            }
            _ => None,
        };
        let mark = file.and_then(|file| file_icon(Path::new(file)).only_coloured(14.));
        wide.child(
            h_flex()
                .id(("tool", index))
                .group("step")
                .pressable(called(step), ink)
                .aria_expanded(is_open)
                .min_h(px(32.))
                .px_2()
                .ml_3()
                .gap_2()
                .rounded(corner(6.))
                .cursor_pointer()
                .text_size(self.small())
                .text_color(ink.muted)
                .hover(|style| style.text_color(ink.text).bg(ink.surface))
                .child(icon(glyph(step), 14.))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(ink.text)
                        .child(called(step)),
                )
                .children(mark)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(mono(cx))
                        .child(self.detail(step)),
                )
                .children(self.to_the_background(index, step, cx))
                .child(result)
                .child(chevron("opened", is_open, 13.))
                .on_click(
                    cx.listener(move |this, _, _, cx| this.turn_step(index, at, !is_open, cx)),
                ),
        )
        .children(blocked)
        .children(body)
    }

    fn detail(&self, step: &Step) -> String {
        let paths = step.changes.iter().map(|change| change.path.as_str());
        let lines = step.detail.lines().next();
        let lines = lines.filter(|_| step.changes.is_empty());
        let parts = paths.chain(lines).map(|part| self.beside(part));
        parts.collect::<Vec<_>>().join(", ")
    }

    pub(super) fn beside(&self, path: &str) -> String {
        self.cwd
            .as_deref()
            .and_then(|folder| Path::new(path).strip_prefix(folder).ok())
            .filter(|rest| !rest.as_os_str().is_empty())
            .map_or_else(|| path.to_owned(), |rest| rest.display().to_string())
    }

    fn turn_step(&mut self, index: usize, at: usize, open: bool, cx: &mut Context<Self>) {
        self.unfolded.turned.insert(self.key(index), open);
        if open {
            self.look_at_work(cx);
            let now = cx.background_executor().now();
            self.unfolding.add([index], now);
        }
        self.list.pause_following_tail();
        self.list.remeasure_items(at..at + 1);
        cx.notify();
    }

    fn diffs(&self, key: &str, step: &Step, cx: &mut App) -> Shown {
        let mut diffs = self.unfolded.diffs.borrow_mut();
        if let Some(known) = diffs.get(key) {
            return known.clone();
        }
        let shown = step
            .changes
            .iter()
            .map(|change| {
                let (text, lines) = patch(change);
                let files = DiffFile::parse(&text).unwrap_or_default();
                (cx.new(|cx| DiffState::new(files, cx)), lines)
            })
            .collect::<Vec<_>>();
        if step.outcome.is_some() {
            diffs.insert(key.to_owned(), shown.clone());
        }
        shown
    }

    fn body(&self, index: usize, at: usize, step: &Step, cx: &mut Context<Self>) -> Div {
        let (ink, small) = (ink(cx), self.small());
        let key = self.key(index);
        let diffs = self.diffs(&key, step, cx);

        let is_long = step.detail.lines().nth(1).is_some() || step.detail.chars().count() > 90;
        let (output, left_out) = match &step.outcome {
            None => (last_lines(&step.printed, LINES_RUNNING), 0),
            Some(_)
                if step.background().is_some() && !step.is_helper() && !step.printed.is_empty() =>
            {
                (step.printed.clone(), 0)
            }
            Some(outcome) => (outcome.output.clone(), outcome.left_out),
        };
        let lines = output.lines().count();
        let is_whole = self.unfolded.whole.contains(&key);
        let hidden = if is_whole {
            0
        } else {
            lines.saturating_sub(LINES_SHOWN)
        };
        let found = self.line_found(index, &output).filter(|_| hidden > 0);
        let printed = match found {
            Some(line) => lines_around(&output, line),
            None if hidden > 0 => last_lines(&output, LINES_SHOWN),
            None => output,
        };
        let more = |id: &'static str, name: &'static str, words: String| {
            div()
                .id((id, index))
                .pressable(name, ink)
                .text_size(small)
                .text_color(ink.muted)
                .cursor_pointer()
                .hover(|style| style.text_color(ink.text).underline())
                .child(words)
        };
        let show_all = (hidden > 0).then(|| {
            let key = key.clone();
            let words = match found {
                Some(_) => format!("Show all {}", plural(lines, "line")),
                None => format!("Show the {} above", plural(hidden, "line")),
            };
            more("whole", "Show all of it", words).on_click(cx.listener(move |this, _, _, cx| {
                this.unfolded.whole.insert(key.clone());
                this.list.pause_following_tail();
                this.list.remeasure_items(at..at + 1);
                cx.notify();
            }))
        });
        let whole = step.outcome.as_ref();
        let whole = whole.and_then(|outcome| outcome.whole.clone());
        let in_a_tab = whole.map(|whole| {
            let name = called(step).replace(|letter: char| !letter.is_alphanumeric(), "-");
            more(
                "tab",
                "Open all of it in a tab",
                "Open all of it in a tab".to_owned(),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_printed(name.clone(), whole.clone(), cx);
            }))
        });
        let has_more = show_all.is_some() || in_a_tab.is_some();
        let pictures = step
            .outcome
            .iter()
            .flat_map(|outcome| &outcome.pictures)
            .map(|picture| self.shown(picture, cx))
            .collect::<Vec<_>>();
        v_flex()
            .ml_3()
            .pl(px(30.))
            .pr_2()
            .pb_2()
            .gap_2()
            .when(is_long && diffs.is_empty(), |this| {
                this.child(written(("asked", index), &step.detail, small))
            })
            .children(
                diffs
                    .into_iter()
                    .zip(&step.changes)
                    .map(|((diff, lines), change)| {
                        let path = self.place_of(&change.path);
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .id(SharedString::from(format!("open-{key}-{}", change.path)))
                                    .pressable(format!("Open {}", change.path), ink)
                                    .text_size(small)
                                    .font_family(mono(cx))
                                    .text_color(ink.muted)
                                    .cursor_pointer()
                                    .hover(|style| style.text_color(ink.text).underline())
                                    .child(self.beside(&change.path))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.hub.open(Open::File(path.clone()), cx);
                                    })),
                            )
                            .when(lines > 0, |this| {
                                this.child(
                                    div()
                                        .h((small * CODE_LINE * lines as f32 + px(10.))
                                            .min(TALLEST))
                                        .rounded(corner(8.))
                                        .overflow_hidden()
                                        .border_1()
                                        .border_color(ink.outline_strong)
                                        .child(
                                            Diff::new(&diff).header_visible(false).text_size(small),
                                        ),
                                )
                            })
                            .when(change.left_out > 0, |this| {
                                this.child(
                                    div()
                                        .text_size(small)
                                        .text_color(ink.muted)
                                        .child(format!("{} more", plural(change.left_out, "line"))),
                                )
                            })
                    }),
            )
            .when(!printed.is_empty(), |this| {
                this.when(has_more, |this| {
                    this.child(h_flex().gap_4().children(show_all).children(in_a_tab))
                })
                .child(written(("printed", index), &printed, small))
            })
            .when(
                left_out == 0
                    && lines == 0
                    && !is_long
                    && step.outcome.is_some()
                    && step.changes.is_empty()
                    && pictures.is_empty(),
                |this| {
                    let silence = self.silence_of(step, cx);
                    this.children(silence.map(|silence| small_note(silence, small, ink)))
                },
            )
            .children(pictures)
    }

    fn shown(&self, picture: &Picture, cx: &Context<Self>) -> Div {
        let (image, picture) = (self.unfolded.picture(picture), picture.clone());
        h_flex().child(
            div()
                .id(("picture", Arc::as_ptr(&picture) as usize))
                .pressable("Open picture", ink(cx))
                .max_w_full()
                .cursor_pointer()
                .child(
                    img(image)
                        .max_w_full()
                        .max_h(px(TALLEST_PICTURE))
                        .object_fit(ObjectFit::ScaleDown)
                        .rounded(corner(8.)),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.enlarge(&picture, window, cx);
                })),
        )
    }

    fn open_printed(&self, name: String, whole: Arc<str>, cx: &mut Context<Self>) {
        let folder = printed_in(&self.hub.read(cx).paths.data);
        let writing = cx.background_spawn(async move {
            fs::create_dir_all(&folder)?;
            let path = folder.join(format!("{name}-{:x}.txt", files::hashed(&whole)));
            fs::write(&path, whole.as_bytes())?;
            io::Result::Ok(path)
        });
        after(writing, cx, |this, written, cx| match written {
            Ok(path) => this.hub.open(Open::File(path), cx),
            Err(problem) => this.hub.fail(problem.to_string(), cx),
        })
        .detach();
    }

    pub(super) fn place_of(&self, path: &str) -> PathBuf {
        self.cwd
            .as_deref()
            .map_or_else(|| PathBuf::from(path), |folder| folder.join(path))
    }
}

pub(super) fn small_note(text: &'static str, size: Pixels, ink: &Ink) -> Div {
    div().text_size(size).text_color(ink.muted).child(text)
}

pub(super) fn written(id: impl Into<ElementId>, text: &str, size: Pixels) -> Div {
    let longest = text
        .split(|letter| letter != '`')
        .map(str::len)
        .max()
        .unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    div().line_height(size * CODE_LINE).child(
        TextView::markdown(id, format!("{fence}\n{text}\n{fence}"))
            .style(TextViewStyle::default().code_block(StyleRefinement::default().text_size(size)))
            .selectable(true),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::steps::Outcome;
    use serde_json::json;
    use std::prelude::v1::test;

    fn step(name: &str, outcome: Option<Outcome>) -> Entry {
        let mut step = Step::new(name, name, &json!({}));
        step.at_ms = Some(1_000);
        step.outcome = outcome;
        Entry::Step(Box::new(step))
    }

    #[test]
    fn the_step_at_work_stays_in_sight_until_the_turn_ends() {
        let done = |at_ms| {
            Some(Outcome {
                at_ms: Some(at_ms),
                ..Outcome::default()
            })
        };
        let entries = [
            Entry::User("Go".to_owned()),
            step("Read", done(2_000)),
            step("Bash", None),
            step("Grep", None),
            step("Edit", done(5_000)),
        ];
        let folded = rows(&entries, &HashSet::new());
        assert_eq!(folded, [Row::Entry(0), Row::Steps(1, 5)]);
        assert_eq!(at_work(&entries), Some(&entries[3]));
        assert_eq!(at_work(&entries[..2]), Some(&entries[1]));
        assert_eq!(took(&entries), Some(4_000));
        assert_eq!(worth_telling(Some(1_999)), None);
    }

    #[test]
    fn a_long_output_shows_the_lines_around_what_was_found() {
        let text = (0..100).map(|line| format!("{line}\n")).collect::<String>();
        let shown = |line| {
            let shown = lines_around(&text, line);
            let mut lines = shown.lines().map(|line| line.parse::<usize>().unwrap());
            (lines.next().unwrap(), lines.next_back().unwrap())
        };
        assert_eq!((shown(3), shown(50)), ((0, 23), (38, 61)));
        assert_eq!(shown(99), (87, 99));
    }

    #[test]
    fn a_message_tells_its_time_and_on_another_day_its_date() {
        let (now, day) = (now_ms(), 24 * 60 * 60 * 1_000);
        assert_eq!(said_at(now, now), local_time(now));
        let before = said_at(now - 3 * day, now);
        assert!(before.ends_with(&format!(", {}", local_time(now - 3 * day))));
        assert!(before.starts_with(&date(local_day(now - 3 * day))));
    }

    #[test]
    fn a_review_and_a_picture_the_agent_made_stand_outside_the_steps() {
        let findings = json!({"findings":[{"file":"gate.rs","line":4,"summary":"It sticks","failure_scenario":"When it rains","outcome":"fixed"}]});
        let review = Step::new("r", "ReportFindings", &findings);
        assert_eq!(review.findings.as_ref().unwrap()[0].outcome, Some("Fixed"));
        let mut told = Step::new("r", "ReportFindings", &json!(null));
        assert!(told.findings.is_none());
        told.learn(review.clone());
        assert_eq!(told.findings, review.findings);
        let made = json!({"type":"imageGeneration","id":"i","status":"completed","result":"aGk="});
        let made = crate::agents::steps::codex_item(&made).unwrap();
        let entries = [
            step("Read", None),
            step("Grep", None),
            Entry::Step(Box::new(review)),
            Entry::Step(Box::new(made)),
        ];
        assert_eq!(
            rows(&entries, &HashSet::new()),
            [Row::Steps(0, 2), Row::Entry(2), Row::Entry(3)]
        );
    }

    #[test]
    fn a_change_becomes_a_patch_with_its_own_places() {
        let text = "@@ -3,2 +3,3 @@\n one\n-two\n+2\n+more\n@@ -10,1 +11,1 @@\n-old\n+new\n";
        let change = Change::new(
            "src/a.rs",
            crate::agents::edits::Did::Changed(crate::agents::edits::parts(text)),
        );
        let (patch, lines) = patch(&change);
        assert!(patch.starts_with("diff --git a/a.rs b/a.rs\n"));
        assert!(patch.ends_with(text));
        assert_eq!(lines, 8);
        assert_eq!(DiffFile::parse(&patch).unwrap()[0].additions(), 3);
        let made = Change::made("b.rs", "one\ntwo\n");
        assert!(super::patch(&made).0.contains("@@ -0,0 +1,2 @@\n+one\n"));
    }
}

#[cfg(test)]
mod folding {
    use super::*;
    use crate::agents::steps::Outcome;
    use crate::agents::transcript::Transcript;
    use crate::direct::Event;
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use serde_json::json;
    use std::prelude::v1::test;

    fn step(id: &str) -> Step {
        Step::new(id, "Bash", &json!({ "command": "ls" }))
    }

    fn text(at: &str, piece: &str) -> Event {
        Event::Text {
            at: at.to_owned(),
            piece: piece.to_owned(),
        }
    }

    fn saved(entries: Vec<Entry>, from_the_start: bool) -> std::io::Result<Transcript> {
        Ok(Transcript {
            places: (1..=entries.len() as u64).collect(),
            entries,
            from_the_start,
            ..Transcript::default()
        })
    }

    fn working(told: &mut Told) -> Wire {
        let wire = Wire::new(told, None);
        told.until(|cx| {
            wire.tab
                .read_with(cx, |tab, _| tab.said().entries.len() == 121)
        });
        wire.say(told, [Event::Ready, Event::Began]);
        wire
    }

    fn last_run(tab: &SessionTab) -> (usize, usize) {
        let mut runs = tab.rows.iter().filter_map(|row| match row {
            Row::Steps(from, to) => Some((*from, *to)),
            Row::Entry(_) => None,
        });
        runs.next_back().expect("a run of steps")
    }

    fn turn_last(told: &mut Told, wire: &Wire) {
        wire.tab.update(told.cx, |tab, cx| {
            let (from, to) = last_run(tab);
            tab.turn_steps(from, to, cx);
        });
        told.cx.run_until_parked();
    }

    fn below(told: &mut Told, wire: &Wire) -> usize {
        wire.tab.read_with(told.cx, |tab, _| {
            let (from, to) = last_run(tab);
            let rows = tab.rows.iter();
            rows.filter(|row| matches!(row, Row::Entry(at) if (from..to).contains(at)))
                .count()
        })
    }

    #[gpui_kit::test]
    fn a_click_folds_everything_while_the_agent_works(cx: &mut TestAppContext) {
        let mut told = Told::new("folds-all", cx);
        let wire = working(&mut told);
        wire.say(&mut told, [Event::Step(step("a"))]);
        assert_eq!(below(&mut told, &wire), 0);
        wire.say(&mut told, [text("t", "Next"), Event::Step(step("b"))]);
        assert_eq!(below(&mut told, &wire), 0);
        turn_last(&mut told, &wire);
        assert_eq!(below(&mut told, &wire), 3);
        turn_last(&mut told, &wire);
        assert_eq!(below(&mut told, &wire), 0);
        let mut failed = step("b");
        failed.end(Outcome {
            ending: Ending::Failed,
            ..Outcome::default()
        });
        let printed = Event::Printed {
            id: "a".to_owned(),
            piece: "one".to_owned(),
        };
        wire.say(&mut told, [printed, Event::Step(failed)]);
        assert_eq!(below(&mut told, &wire), 0);
        wire.tab.read_with(told.cx, |tab, _| {
            assert!(!tab.is_unfolded("a") && !tab.is_unfolded("b"));
        });
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn an_unfolded_line_stays_unfolded_while_it_grows_and_is_read_again(cx: &mut TestAppContext) {
        let mut told = Told::new("stays-unfolded", cx);
        let wire = working(&mut told);
        let thought = Event::Thought {
            at: "k".to_owned(),
            piece: "The hinge".to_owned(),
        };
        wire.say(&mut told, [thought]);
        turn_last(&mut told, &wire);
        assert_eq!(below(&mut told, &wire), 1);
        wire.say(&mut told, [Event::Step(step("a")), text("t", "Next")]);
        wire.say(&mut told, [Event::Step(step("b"))]);
        assert_eq!(below(&mut told, &wire), 4);

        let before = wire
            .tab
            .read_with(told.cx, |tab, _| tab.said().entries[..121].to_vec());
        let entries = || {
            let work = [
                Entry::Step(Box::new(step("a"))),
                Entry::Note("Next".to_owned()),
                Entry::Step(Box::new(step("b"))),
            ];
            before.iter().cloned().chain(work).collect()
        };
        let path = || PathBuf::from("gate.jsonl");
        wire.tab.update(told.cx, |tab, _| {
            tab.take(saved(entries(), true), path());
        });
        assert!(below(&mut told, &wire) > 2);
        turn_last(&mut told, &wire);
        assert_eq!(below(&mut told, &wire), 0);
        wire.tab.update(told.cx, |tab, _| {
            tab.take(saved(entries(), true), path());
        });
        assert_eq!(below(&mut told, &wire), 0);
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn a_step_whose_number_is_only_known_once_saved_stays_unfolded(cx: &mut TestAppContext) {
        let mut told = Told::new("numbered", cx);
        let wire = working(&mut told);
        wire.say(&mut told, [Event::Step(step("live"))]);
        turn_last(&mut told, &wire);
        wire.tab.update(told.cx, |tab, _| {
            assert!(tab.is_unfolded("live"));
            let entries = vec![
                Entry::User("Go".to_owned()),
                Entry::Step(Box::new(step("7"))),
            ];
            tab.take(saved(entries, false), PathBuf::from("gate.jsonl"));
            assert!(tab.is_unfolded("7"));
        });
        assert_eq!(below(&mut told, &wire), 1);
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn what_you_read_does_not_move_when_the_agent_does_more(cx: &mut TestAppContext) {
        let mut told = Told::new("does-not-move", cx);
        let wire = working(&mut told);
        let steps =
            |ids: std::ops::Range<usize>| ids.map(|id| Event::Step(step(&format!("s{id}"))));
        wire.say(&mut told, steps(0..60));
        turn_last(&mut told, &wire);
        let top = wire.tab.update(told.cx, |tab, cx| {
            let (from, _) = last_run(tab);
            let at = tab.rows.iter().position(|row| *row == Row::Entry(from + 9));
            tab.list.scroll_to(ListOffset {
                item_ix: at.unwrap(),
                offset_in_item: px(3.),
            });
            cx.notify();
            at.unwrap()
        });
        told.cx.run_until_parked();
        wire.say(&mut told, steps(60..63));
        wire.tab.read_with(told.cx, |tab, _| {
            let now = tab.list.logical_scroll_top();
            assert_eq!((now.item_ix, now.offset_in_item), (top, px(3.)));
        });
        drop(wire);
        told.end();
    }
}
