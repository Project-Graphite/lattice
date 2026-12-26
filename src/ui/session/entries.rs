use super::SessionTab;
use super::finding::Search;
use crate::agents::conversation::{Conversation, State};
use crate::agents::edits::Kind;
use crate::agents::steps::{Change, Ending, Picture, Step};
use crate::agents::transcript::Entry;
use crate::files;
use crate::theme::{Ink, corner, ink, mono};
use crate::ui::links::open_link;
use crate::ui::parts::{HubExt, Pressed, chevron, one_line, plural};
use crate::ui::request_body::{CODE_LINE, small};
use crate::ui::scripts::lasted;
use crate::ui::viewer::media::linked;
use crate::ui::{Open, icon, motion, tool};
use gpui_kit::assets::IconName;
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

const TALLEST: Pixels = px(420.);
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    Entry(usize),
    Steps(usize, usize),
}

pub fn rows(entries: &[Entry], opened: &HashSet<usize>, working: bool) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut from = 0;
    while from < entries.len() {
        let steps = entries[from..]
            .iter()
            .take_while(|entry| entry.is_work())
            .count();
        let to = from + steps.max(1);
        if steps < 2 {
            rows.push(Row::Entry(from));
        } else {
            rows.push(Row::Steps(from, to));
            if opened.contains(&from) {
                rows.extend((from..to).map(Row::Entry));
            } else if to == entries.len() {
                let latest = (from..to).rfind(|&at| matches!(entries[at], Entry::Note(_)));
                let shown = (from..to).filter(|&at| {
                    Some(at) == latest || working && (at + 1 == to || is_unfinished(&entries[at]))
                });
                rows.extend(shown.map(Row::Entry));
            }
        }
        from = to;
    }
    rows
}

fn is_unfinished(entry: &Entry) -> bool {
    matches!(entry, Entry::Step(step) if step.outcome.is_none())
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

fn called(step: &Step) -> String {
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

fn glyph(step: &Step) -> IconName {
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

fn last_lines(text: &str, most: usize) -> String {
    let lines = text.lines().collect::<Vec<_>>();
    lines[lines.len().saturating_sub(most)..].join("\n")
}

pub(super) fn copies_code(code: String) -> Button {
    tool("copy-code", IconName::Copy, "Copy this code").on_click(move |_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
    })
}

pub(super) fn plus_minus(added: usize, removed: usize, ink: &Ink) -> Div {
    h_flex()
        .gap_1()
        .when(added > 0, |this| {
            this.child(div().text_color(ink.positive).child(format!("+{added}")))
        })
        .when(removed > 0, |this| {
            this.child(div().text_color(ink.danger).child(format!("−{removed}")))
        })
}

type Shown = Vec<(Entity<DiffState>, usize)>;

#[derive(Default)]
pub struct Unfolded {
    turned: HashMap<String, bool>,
    whole: HashSet<String>,
    diffs: RefCell<HashMap<String, Shown>>,
    pictures: RefCell<HashMap<usize, (Picture, Arc<Image>)>>,
}

impl Unfolded {
    pub fn clear(&mut self) {
        *self = Self::default();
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
        self.part.as_ref().unwrap_or(&self.conversation)
    }

    fn key(&self, index: usize) -> String {
        match &self.said().entries[index] {
            Entry::Step(step) if !step.id.is_empty() => step.id.clone(),
            _ => format!("#{index}"),
        }
    }

    fn is_at_work(&self, index: usize) -> bool {
        self.is_working
            && self.part.is_none()
            && self.said().entries[index..].iter().all(Entry::is_work)
    }

    fn is_open(&self, index: usize, step: &Step) -> bool {
        let turned = self.unfolded.turned.get(&self.key(index));
        turned.copied().unwrap_or_else(|| {
            self.is_at_work(index)
                && match &step.outcome {
                    None => !step.printed.is_empty(),
                    Some(outcome) => {
                        outcome.ending == Ending::Failed && index + 1 == self.said().entries.len()
                    }
                }
        })
    }

    pub(super) fn notice_arrivals(&mut self, cx: &App) {
        let entries = self.conversation.entries.len();
        let known = self.seen.replace(entries).unwrap_or(entries);
        if self.part.is_none() && entries.saturating_sub(known) <= ARRIVING {
            let now = cx.background_executor().now();
            self.arrived.add(known..entries, now);
        }
    }

    pub(super) fn arrange(&mut self) {
        let rows = rows(
            &self.said().entries,
            &self.opened,
            self.is_working && self.part.is_none(),
        );
        let before = self
            .rows
            .iter()
            .zip(&rows)
            .take_while(|(was, is)| was == is)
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
        let is_away = self.part.is_none()
            && !self.list.is_following_tail()
            && self.list.is_scrolled_to_end() != Some(true);
        let show_latest = cx.listener(|this, _, _, cx| this.show_latest(cx));
        let pill = || {
            h_flex()
                .id("down")
                .pressable("Go to the latest", ink)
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
                .child(if self.is_working {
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

    pub(super) fn is_at(&self, index: usize, place: u64) -> bool {
        self.said().place(index) == Some(place)
            && !matches!(self.said().entries[index], Entry::Step(_))
    }

    pub(super) fn row(&self, at: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (index, row) = match self.rows.get(at) {
            Some(&Row::Entry(index)) => (index, self.entry(index, at, window, cx)),
            Some(&Row::Steps(from, to)) => (from, self.steps(from, to, cx)),
            None => return div().into_any_element(),
        };
        self.arrived.show(index, row, window, cx).into_any_element()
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
        let open = self.opened.contains(&from);
        let entries = &self.said().entries[from..to];
        let (mut count, mut failed, mut refused, mut added, mut removed) = (0, 0, 0, 0, 0);
        for step in steps_of(entries) {
            let (more, less) = step.lines();
            count += 1;
            failed += usize::from(step.ending() == Some(Ending::Failed));
            refused += usize::from(step.ending() == Some(Ending::Refused));
            added += more;
            removed += less;
        }
        let working = to == self.said().entries.len() && self.is_at_work(from);
        let steps = match count {
            0 => "Thinking".to_owned(),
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
                .child(one_line(used(entries)))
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
                .when(working, |this| this.child(motion::working(ink.muted, cx)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.opened.remove(&from) {
                        this.opened.insert(from);
                    }
                    this.list.pause_following_tail();
                    this.arrange();
                    cx.notify();
                })),
        )
    }

    fn entry(&self, index: usize, at: usize, window: &Window, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let sought = self
            .search
            .as_ref()
            .and_then(Search::place)
            .is_some_and(|place| self.is_at(index, place));
        let state = self.said().state(index);
        let wide = self.wide().when(sought, |this| {
            this.rounded(corner(8.)).bg(ink.selection.opacity(0.6))
        });
        let markdown = |text: &String| {
            let (hub, folder) = (self.hub.clone(), self.cwd.clone());
            let code = StyleRefinement::default().text_size(self.small());
            TextView::markdown(("entry", index), text.clone())
                .image_source(|link| linked(link, None))
                .style(TextViewStyle::default().code_block(code))
                .selectable(true)
                .stream_fade(state == Some(State::Open) && self.is_working)
                .code_block_actions(|block, _, _| copies_code(block.code().to_string()))
                .on_link_click(move |link, _, _, cx| {
                    let open = open_link(link, folder.as_deref());
                    hub.open(open, cx);
                })
        };
        let branches = self.branches(index, cx);
        let is_reached = self.reached == Some(index);
        let this = cx.weak_entity();
        let copy = |text: &String, saves: bool| {
            let (text, saved, this) = (text.clone(), text.clone(), this.clone());
            h_flex()
                .absolute()
                .top_1()
                .right_1()
                .map(|this| {
                    if is_reached {
                        return this.track_focus(&self.tools);
                    }
                    this.invisible()
                        .group_hover("said", |style| style.visible())
                })
                .rounded(corner(6.))
                .bg(ink.raised)
                .children(branches)
                .child(
                    tool(("copy", index), IconName::Copy, "Copy this message").on_click(
                        move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                        },
                    ),
                )
                .when(saves, |buttons| {
                    buttons.child(
                        tool(
                            ("save", index),
                            IconName::Save,
                            "Save this answer as Markdown",
                        )
                        .on_click(move |_, _, cx| {
                            this.update(cx, |this, cx| {
                                let (title, text) = (this.title(cx), saved.clone());
                                this.hub.update(cx, |hub, cx| {
                                    hub.save_markdown(&title, move || Ok(text), cx);
                                });
                            })
                            .ok();
                        }),
                    )
                })
        };
        match self.said().entries.get(index) {
            Some(Entry::User(text)) => {
                let is_sending = state == Some(State::Sending);
                wide.pt_6()
                    .pb_2()
                    .child(
                        div()
                            .group("said")
                            .relative()
                            .px_4()
                            .py_3()
                            .rounded(corner(10.))
                            .bg(ink.yours)
                            .when(is_sending, |this| this.opacity(0.7))
                            .child(
                                markdown(text)
                                    .stream_fade(false)
                                    .text_color(ink.yours_text)
                                    .style(TextViewStyle::default().inline_code(HighlightStyle {
                                        background_color: Some(ink.yours_text.opacity(0.14)),
                                        ..Default::default()
                                    })),
                            )
                            .child(copy(text, false)),
                    )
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
            Some(Entry::Reply(text)) => wide.py_3().child(
                div()
                    .group("said")
                    .relative()
                    .child(markdown(text).text_color(ink.text))
                    .when(state != Some(State::Open), |this| {
                        this.child(copy(text, true))
                    }),
            ),
            Some(Entry::Note(text)) => wide.py_1().child(
                div()
                    .pl_5()
                    .text_size(self.small())
                    .child(markdown(text).text_color(ink.muted)),
            ),
            Some(Entry::Thought(text)) => {
                let is_new = self.is_at_work(index) && index + 1 == self.said().entries.len();
                let first = text.lines().find(|line| !line.trim().is_empty());
                let shown = Folded {
                    glyph: IconName::Brain,
                    label: if is_new { "Thinking" } else { "Thought" },
                    first: first.unwrap_or_default().trim_matches('*').to_owned(),
                    text,
                };
                self.folded(wide, index, at, shown, window, cx)
            }
            Some(Entry::Summary(text)) => {
                let shown = Folded {
                    glyph: IconName::ScrollText,
                    label: "Summary",
                    first: "What the agent still knows of what was said before".to_owned(),
                    text,
                };
                self.folded(wide, index, at, shown, window, cx)
            }
            Some(Entry::Mark(text)) => wide.py_2().child(
                h_flex()
                    .gap_3()
                    .text_size(self.small())
                    .text_color(ink.muted)
                    .child(div().flex_1().h(px(1.)).bg(ink.outline))
                    .child(text.clone())
                    .child(div().flex_1().h(px(1.)).bg(ink.outline)),
            ),
            Some(Entry::Picture(picture)) => {
                wide.py_1().child(shown(self.unfolded.picture(picture)))
            }
            Some(Entry::Step(step)) => self.step_row(wide, index, at, step, window, cx),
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
        let is_open = self.unfolded.turned.get(&self.key(index)) == Some(&true);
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
                        .text_color(ink.muted),
                );
            this.child(self.unfolding.show(index, words, window, cx))
        })
    }

    fn result(&self, index: usize, step: &Step, cx: &App) -> Div {
        let ink = ink(cx);
        let this = h_flex().flex_shrink_0().gap_2().ml_auto();
        let Some(outcome) = &step.outcome else {
            return this.when(self.is_at_work(index), |this| {
                this.child("running").child(motion::working(ink.muted, cx))
            });
        };
        let (added, removed) = step.lines();
        let bad = |text: String| div().text_color(ink.danger).child(text);
        this.map(|this| match (outcome.ending, outcome.code) {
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
        let paths = step
            .changes
            .iter()
            .map(|change| self.beside(&change.path))
            .collect::<Vec<_>>();
        let detail = if paths.is_empty() {
            step.detail
                .lines()
                .next()
                .map(|line| self.beside(line))
                .unwrap_or_default()
        } else {
            paths.join(", ")
        };
        let result = self.result(index, step, cx);
        let body = is_open.then(|| {
            let body = self.body(index, at, step, cx);
            self.unfolding.show(index, body, window, cx)
        });
        wide.child(
            h_flex()
                .id(("tool", index))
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
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(mono(cx))
                        .child(detail),
                )
                .child(result)
                .child(chevron("opened", is_open, 13.))
                .on_click(
                    cx.listener(move |this, _, _, cx| this.turn_step(index, at, !is_open, cx)),
                ),
        )
        .children(body)
    }

    fn beside(&self, path: &str) -> String {
        self.cwd
            .as_deref()
            .and_then(|folder| Path::new(path).strip_prefix(folder).ok())
            .filter(|rest| !rest.as_os_str().is_empty())
            .map_or_else(|| path.to_owned(), |rest| rest.display().to_string())
    }

    fn turn_step(&mut self, index: usize, at: usize, open: bool, cx: &mut Context<Self>) {
        self.unfolded.turned.insert(self.key(index), open);
        if open {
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
            Some(outcome) => (outcome.output.clone(), outcome.left_out),
        };
        let lines = output.lines().count();
        let is_whole = self.unfolded.whole.contains(&key);
        let hidden = if is_whole {
            0
        } else {
            lines.saturating_sub(LINES_SHOWN)
        };
        let printed = if hidden > 0 {
            last_lines(&output, LINES_SHOWN)
        } else {
            output
        };
        let pictures = step
            .outcome
            .iter()
            .flat_map(|outcome| &outcome.pictures)
            .map(|picture| self.unfolded.picture(picture))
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
                this.when(hidden > 0, |this| {
                    let key = key.clone();
                    this.child(
                        div()
                            .id(("whole", index))
                            .pressable("Show all of it", ink)
                            .text_size(small)
                            .text_color(ink.muted)
                            .cursor_pointer()
                            .hover(|style| style.text_color(ink.text).underline())
                            .child(format!("Show the {} above", plural(hidden, "line")))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.unfolded.whole.insert(key.clone());
                                this.list.pause_following_tail();
                                this.list.remeasure_items(at..at + 1);
                                cx.notify();
                            })),
                    )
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
                    this.child(
                        div()
                            .text_size(small)
                            .text_color(ink.muted)
                            .child("It printed nothing"),
                    )
                },
            )
            .children(pictures.into_iter().map(shown))
    }

    fn place_of(&self, path: &str) -> PathBuf {
        self.cwd
            .as_deref()
            .map_or_else(|| PathBuf::from(path), |folder| folder.join(path))
    }
}

fn written(id: impl Into<ElementId>, text: &str, size: Pixels) -> Div {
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

fn shown(picture: Arc<Image>) -> Img {
    img(picture)
        .max_w_full()
        .max_h(px(TALLEST_PICTURE))
        .object_fit(ObjectFit::ScaleDown)
        .rounded(corner(8.))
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
        let folded = |working| rows(&entries, &HashSet::new(), working);
        assert_eq!(folded(false), [Row::Entry(0), Row::Steps(1, 5)]);
        assert_eq!(
            folded(true)[2..],
            [Row::Entry(2), Row::Entry(3), Row::Entry(4)]
        );
        assert_eq!(took(&entries), Some(4_000));
        assert_eq!(worth_telling(Some(1_999)), None);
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
