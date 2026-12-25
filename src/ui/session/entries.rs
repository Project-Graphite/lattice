use super::SessionTab;
use super::finding::Search;
use crate::agents::conversation::{Conversation, State};
use crate::agents::edits::Kind;
use crate::agents::steps::{Change, Ending, Picture, Step};
use crate::agents::transcript::Entry;
use crate::files;
use crate::theme::{Ink, MONO_FONT, ink};
use crate::ui::links::open_link;
use crate::ui::request_body::{CODE_LINE, small};
use crate::ui::scripts::lasted;
use crate::ui::{Open, icon, motion, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::diff::{Diff, DiffFile, DiffState};
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const TALLEST: Pixels = px(420.);
const TALLEST_PICTURE: f32 = 360.;
const LINES_SHOWN: usize = 24;
const LINES_RUNNING: usize = 8;
const WORTH_TELLING: u64 = 2_000;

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

fn called(step: &Step) -> String {
    if step.name.contains([':', ' ']) || step.name.contains(char::is_uppercase) {
        return step.name.clone();
    }
    let mut letters = step.name.chars();
    let first = letters.next().map(|first| first.to_ascii_uppercase());
    let words = first.into_iter().chain(letters).collect::<String>();
    words.replace('_', " ")
}

pub fn used(steps: &[Entry]) -> String {
    let mut tools = Vec::<(String, usize)>::new();
    for step in steps {
        if let Entry::Step(step) = step {
            let name = called(step);
            match tools.iter_mut().find(|(known, _)| *known == name) {
                Some((_, times)) => *times += 1,
                None => tools.push((name, 1)),
            }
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

fn counted(steps: usize) -> String {
    match steps {
        0 => "Thinking".to_owned(),
        1 => "1 step".to_owned(),
        _ => format!("{steps} steps"),
    }
}

fn took(steps: &[Entry]) -> Option<u64> {
    let known = || {
        steps.iter().filter_map(|entry| match entry {
            Entry::Step(step) => Some(step),
            _ => None,
        })
    };
    let started = known().find_map(|step| step.at_ms)?;
    let ended = known()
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
    let is = |parts: &[&str]| parts.iter().any(|part| name.contains(part));
    if !step.changes.is_empty() || is(&["edit", "write_file"]) || name == "write" {
        IconName::FilePen
    } else if name.contains(": ") {
        IconName::Plug
    } else if is(&["web", "url", "browser"]) {
        IconName::Globe
    } else if is(&["todo", "taskcreate", "taskupdate", "tasklist", "plan"]) {
        IconName::ListTodo
    } else if is(&["image", "picture"]) {
        IconName::Image
    } else if is(&["agent"]) || name == "task" {
        IconName::Bot
    } else if is(&["bash", "shell", "command"]) {
        IconName::SquareTerminal
    } else if is(&["grep", "glob", "search", "find", "list"]) {
        IconName::Search
    } else if is(&["read", "view"]) {
        IconName::FileText
    } else {
        IconName::Wrench
    }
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

fn counted_lines(lines: usize) -> String {
    match lines {
        1 => "1 line".to_owned(),
        _ => format!("{lines} lines"),
    }
}

fn plus_minus(added: usize, removed: usize, ink: &Ink) -> Div {
    h_flex()
        .gap_1()
        .when(added > 0, |this| {
            this.child(div().text_color(ink.positive).child(format!("+{added}")))
        })
        .when(removed > 0, |this| {
            this.child(div().text_color(ink.danger).child(format!("−{removed}")))
        })
}

#[derive(Default)]
pub struct Unfolded {
    turned: HashMap<String, bool>,
    whole: HashSet<String>,
    diffs: HashMap<String, Vec<(Entity<DiffState>, usize)>>,
    pictures: HashMap<usize, (Picture, Arc<Image>)>,
}

impl Unfolded {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    fn picture(&mut self, picture: &Picture) -> Arc<Image> {
        self.pictures
            .entry(Arc::as_ptr(picture) as usize)
            .or_insert_with(|| {
                let format = match picture.as_slice() {
                    [0xFF, 0xD8, ..] => ImageFormat::Jpeg,
                    [b'G', b'I', b'F', ..] => ImageFormat::Gif,
                    [b'R', b'I', b'F', b'F', ..] => ImageFormat::Webp,
                    _ => ImageFormat::Png,
                };
                let image = Arc::new(Image::from_bytes(format, picture.to_vec()));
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

    pub(super) fn way_down(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        if self.part.is_some()
            || self.list.is_following_tail()
            || self.list.is_scrolled_to_end() == Some(true)
        {
            return None;
        }
        Some(
            h_flex()
                .absolute()
                .bottom_3()
                .left_0()
                .right_0()
                .justify_center()
                .child(
                    h_flex()
                        .id("down")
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
                        .on_click(cx.listener(|this, _, _, cx| this.show_latest(cx))),
                ),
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

    pub(super) fn row(&mut self, at: usize, cx: &mut Context<Self>) -> AnyElement {
        let row = match self.rows.get(at) {
            Some(&Row::Entry(index)) => self.entry(index, at, cx),
            Some(&Row::Steps(from, to)) => self.steps(from, to, cx),
            None => return div().into_any_element(),
        };
        h_flex()
            .w_full()
            .justify_center()
            .child(row)
            .into_any_element()
    }

    fn wide(&self) -> Div {
        let (size, spacing) = self.look;
        div()
            .w_full()
            .max_w(px(size * 54.))
            .px_4()
            .text_size(px(size))
            .line_height(relative(spacing))
    }

    pub(super) fn small(&self) -> Pixels {
        small(self.look.0)
    }

    fn steps(&self, from: usize, to: usize, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let open = self.opened.contains(&from);
        let entries = &self.said().entries[from..to];
        let steps = entries.iter().filter_map(|entry| match entry {
            Entry::Step(step) => Some(step),
            _ => None,
        });
        let (mut count, mut failed, mut refused, mut added, mut removed) = (0, 0, 0, 0, 0);
        for step in steps {
            let (more, less) = step.lines();
            count += 1;
            failed += usize::from(step.ending() == Some(Ending::Failed));
            refused += usize::from(step.ending() == Some(Ending::Refused));
            added += more;
            removed += less;
        }
        let working = to == self.said().entries.len() && self.is_at_work(from);
        self.wide()
            .py_1()
            .child(
                h_flex()
                    .id(("steps", from))
                    .min_h(px(32.))
                    .px_3()
                    .gap_2()
                    .rounded(px(8.))
                    .bg(ink.surface)
                    .cursor_pointer()
                    .text_size(self.small())
                    .text_color(ink.muted)
                    .hover(|style| style.text_color(ink.text).bg(ink.raised))
                    .child(icon(
                        if open {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        },
                        14.,
                    ))
                    .child(div().flex_shrink_0().child(counted(count)))
                    .child(div().flex_1().min_w_0().truncate().child(used(entries)))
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
            .into_any_element()
    }

    fn entry(&mut self, index: usize, at: usize, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let sought = self
            .search
            .as_ref()
            .and_then(Search::place)
            .is_some_and(|place| self.is_at(index, place));
        let state = self.said().state(index);
        let wide = self.wide().when(sought, |this| {
            this.rounded(px(8.)).bg(ink.selection.opacity(0.6))
        });
        let markdown = |text: String| {
            let (hub, folder) = (self.hub.clone(), self.cwd.clone());
            let code = StyleRefinement::default().text_size(self.small());
            TextView::markdown(("entry", index), text)
                .style(TextViewStyle::default().code_block(code))
                .selectable(true)
                .stream_fade(state == Some(State::Open) && self.is_working)
                .on_link_click(move |link, _, _, cx| {
                    let open = open_link(link, folder.as_deref());
                    hub.update(cx, |hub, cx| hub.open(open, cx));
                })
        };
        let copy = |text: String| {
            div()
                .absolute()
                .top_1()
                .right_1()
                .invisible()
                .group_hover("said", |style| style.visible())
                .child(
                    tool(("copy", index), IconName::Copy, "Copy this message").on_click(
                        move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                        },
                    ),
                )
        };
        match self.said().entries.get(index).cloned() {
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
                            .rounded(px(10.))
                            .bg(ink.yours)
                            .when(is_sending, |this| this.opacity(0.7))
                            .child(
                                markdown(text.clone())
                                    .stream_fade(false)
                                    .text_color(ink.yours_text)
                                    .style(TextViewStyle::default().inline_code(HighlightStyle {
                                        background_color: Some(black().opacity(0.3)),
                                        ..Default::default()
                                    })),
                            )
                            .child(copy(text)),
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
                    .into_any_element()
            }
            Some(Entry::Reply(text)) => wide
                .py_3()
                .child(
                    div()
                        .group("said")
                        .relative()
                        .child(markdown(text.clone()).text_color(ink.text))
                        .when(state != Some(State::Open), |this| this.child(copy(text))),
                )
                .into_any_element(),
            Some(Entry::Note(text)) => wide
                .py_1()
                .child(
                    div()
                        .pl_5()
                        .text_size(self.small())
                        .child(markdown(text).text_color(ink.muted)),
                )
                .into_any_element(),
            Some(Entry::Thought(text)) => self.thought(wide, index, at, text, cx),
            Some(Entry::Mark(text)) => wide
                .py_2()
                .child(
                    h_flex()
                        .gap_3()
                        .text_size(self.small())
                        .text_color(ink.muted)
                        .child(div().flex_1().h(px(1.)).bg(ink.outline))
                        .child(text)
                        .child(div().flex_1().h(px(1.)).bg(ink.outline)),
                )
                .into_any_element(),
            Some(Entry::Picture(picture)) => {
                let picture = self.unfolded.picture(&picture);
                wide.py_1().child(shown(picture)).into_any_element()
            }
            Some(Entry::Step(step)) => self.step_row(wide, index, at, &step, cx),
            None => div().into_any_element(),
        }
    }

    fn thought(
        &self,
        wide: Div,
        index: usize,
        at: usize,
        text: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = ink(cx);
        let key = self.key(index);
        let is_open = self.unfolded.turned.get(&key) == Some(&true);
        let is_new = self.is_at_work(index) && index + 1 == self.said().entries.len();
        let first = text.lines().find(|line| !line.trim().is_empty());
        let first = first.unwrap_or_default().trim_matches('*').to_owned();
        wide.child(
            h_flex()
                .id(("thought", index))
                .min_h(px(28.))
                .pl_5()
                .gap_2()
                .cursor_pointer()
                .text_size(self.small())
                .text_color(ink.muted)
                .hover(|style| style.text_color(ink.text))
                .child(icon(IconName::Brain, 14.))
                .child(
                    div()
                        .flex_shrink_0()
                        .child(if is_new { "Thinking" } else { "Thought" }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .when(!is_open, |this| this.child(first)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.unfolded.turned.insert(key.clone(), !is_open);
                    this.list.pause_following_tail();
                    this.list.remeasure_items(at..at + 1);
                    cx.notify();
                })),
        )
        .when(is_open, |this| {
            this.child(
                div()
                    .ml(px(27.))
                    .pl_3()
                    .pb_2()
                    .border_l_1()
                    .border_color(ink.outline_strong)
                    .text_size(self.small())
                    .child(
                        TextView::markdown(("thinking", index), text)
                            .selectable(true)
                            .text_color(ink.muted),
                    ),
            )
        })
        .into_any_element()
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
                (lines > 0).then(|| counted_lines(lines))
            })),
        })
        .children(worth_telling(outcome.took_ms))
    }

    fn step_row(
        &mut self,
        wide: Div,
        index: usize,
        at: usize,
        step: &Step,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
        let body = is_open.then(|| self.body(index, at, step, cx));
        wide.child(
            h_flex()
                .id(("tool", index))
                .min_h(px(32.))
                .px_2()
                .ml_3()
                .gap_2()
                .rounded(px(6.))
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
                        .font_family(MONO_FONT)
                        .child(detail),
                )
                .child(result)
                .child(icon(
                    if is_open {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    },
                    13.,
                ))
                .on_click(
                    cx.listener(move |this, _, _, cx| this.turn_step(index, at, !is_open, cx)),
                ),
        )
        .children(body)
        .into_any_element()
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
        self.list.pause_following_tail();
        self.list.remeasure_items(at..at + 1);
        cx.notify();
    }

    fn diffs(&mut self, key: &str, step: &Step, cx: &mut App) -> Vec<(Entity<DiffState>, usize)> {
        if let Some(known) = self.unfolded.diffs.get(key) {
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
            self.unfolded.diffs.insert(key.to_owned(), shown.clone());
        }
        shown
    }

    fn body(&mut self, index: usize, at: usize, step: &Step, cx: &mut Context<Self>) -> Div {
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
                                    .text_size(small)
                                    .font_family(MONO_FONT)
                                    .text_color(ink.muted)
                                    .cursor_pointer()
                                    .hover(|style| style.text_color(ink.text).underline())
                                    .child(self.beside(&change.path))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let open = Open::File(path.clone());
                                        this.hub.update(cx, |hub, cx| hub.open(open, cx));
                                    })),
                            )
                            .when(lines > 0, |this| {
                                this.child(
                                    div()
                                        .h((small * CODE_LINE * lines as f32 + px(10.))
                                            .min(TALLEST))
                                        .rounded(px(8.))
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
                                        .child(format!("{} more", counted_lines(change.left_out))),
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
                            .text_size(small)
                            .text_color(ink.muted)
                            .cursor_pointer()
                            .hover(|style| style.text_color(ink.text).underline())
                            .child(format!("Show the {} above", counted_lines(hidden)))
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
                left_out == 0 && lines == 0 && !is_long && step.outcome.is_some(),
                |this| {
                    this.when(step.changes.is_empty() && pictures.is_empty(), |this| {
                        this.child(
                            div()
                                .text_size(small)
                                .text_color(ink.muted)
                                .child("It printed nothing"),
                        )
                    })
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
        .rounded(px(8.))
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
