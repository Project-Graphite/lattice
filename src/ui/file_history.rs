use super::asker::About;
use super::kinds::file_icon;
use super::parts::{HubExt, Pressed, after_in, one_line, spawn_then};
use super::viewer::{Shape, language_of as language};
use super::{Hub, Open, ago, empty, heading, icon, row, segments, tool};
use crate::files;
use crate::finder;
use crate::git::{self, history::Entry};
use crate::local_history::{self, Version};
use crate::theme::{ink, mono};
use crate::ui::scroll::Scrolls;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::diff::{Diff, DiffFile, DiffState};
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::{Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

const ROW: Pixels = px(44.);
const PAGE: usize = 50;
const COMPARED: usize = 2 * 1024 * 1024;
const TOLD: usize = 12 * 1024;

#[derive(Clone, PartialEq)]
enum Item {
    Commit(Entry),
    Copy(Version),
}

impl Item {
    fn at_ms(&self) -> u64 {
        match self {
            Self::Commit(entry) => entry.at_ms,
            Self::Copy(version) => version.at_ms,
        }
    }

    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Commit(one), Self::Commit(two)) => one.hash == two.hash,
            (Self::Copy(one), Self::Copy(two)) => one.file == two.file,
            _ => false,
        }
    }

    fn bytes(&self, root: Option<&Path>) -> Option<Vec<u8>> {
        match self {
            Self::Commit(entry) => git::history::content(root?, &entry.hash, &entry.path),
            Self::Copy(version) => local_history::contents(&version.file).ok(),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Change,
    Now,
    Whole,
}

#[derive(Default)]
struct Timeline {
    root: Option<PathBuf>,
    items: Vec<Item>,
    more: bool,
    problem: Option<String>,
}

struct Picked {
    patch: Result<String, &'static str>,
    text: Option<String>,
}

enum Body {
    Waiting,
    Diff(Entity<DiffState>),
    Text(Entity<EditorState>),
    Nothing(&'static str),
}

fn timeline(data: &Path, path: &Path, lines: Option<(usize, usize)>, limit: usize) -> Timeline {
    let mut found = Timeline {
        root: path.ancestors().skip(1).find_map(git::root),
        ..Timeline::default()
    };
    if let Some(root) = &found.root
        && let Some(inside) = finder::relative(root, path)
        && git::run(root, &["rev-parse", "-q", "--verify", "HEAD"]).is_ok()
    {
        let read = match lines {
            Some(lines) => git::history::of_lines(root, &inside, lines, limit + 1),
            None => git::history::of_file(root, &inside, limit + 1),
        };
        match read {
            Ok(mut entries) => {
                found.more = entries.len() > limit;
                entries.truncate(limit);
                found.items.extend(entries.into_iter().map(Item::Commit));
            }
            Err(problem) => found.problem = Some(problem),
        }
    }
    if lines.is_none() {
        let oldest = found.items.last().map(Item::at_ms).filter(|_| found.more);
        found.items.extend(
            local_history::versions(data, path)
                .into_iter()
                .filter(|version| oldest.is_none_or(|oldest| version.at_ms >= oldest))
                .map(Item::Copy),
        );
        found
            .items
            .sort_by_key(|item| std::cmp::Reverse(item.at_ms()));
    }
    found
}

pub fn when(at_ms: u64) -> String {
    match ago(at_ms).as_str() {
        "now" => "just now".to_owned(),
        past => format!("{past} ago"),
    }
}

fn decoded(bytes: &[u8]) -> Option<String> {
    Shape::read(bytes).map(|(text, _)| text)
}

fn patch(name: &str, old: &str, new: &str) -> Result<String, &'static str> {
    if old == new {
        return Err("Versions are identical");
    }
    let body = similar::TextDiff::from_lines(old, new)
        .unified_diff()
        .header(&format!("a/{name}"), &format!("b/{name}"))
        .to_string();
    Ok(format!("diff --git a/{name} b/{name}\n{body}"))
}

fn pick(root: Option<&Path>, path: &Path, item: &Item, older: Option<&Item>, look: Look) -> Picked {
    let name = files::name(path);
    let none = |why| Picked {
        patch: Err(why),
        text: None,
    };
    let Some(bytes) = item.bytes(root) else {
        return none("File unavailable in this version");
    };
    if bytes.len() > COMPARED {
        return none("Version too large to show");
    }
    let Some(text) = decoded(&bytes) else {
        return none("Version is not text");
    };
    let changed = |before: Option<Vec<u8>>| match before
        .map_or(Some(String::new()), |bytes| decoded(&bytes))
    {
        Some(before) => patch(&name, &before, &text),
        None => Err("Previous version is not text"),
    };
    let patch = match (look, item) {
        (Look::Whole, _) => Err(""),
        (Look::Change, Item::Commit(entry)) => match &entry.patch {
            Some(patch) => Ok(patch.clone()),
            None => changed(root.and_then(|root| {
                git::history::content(root, &format!("{}^", entry.hash), &entry.before)
            })),
        },
        (Look::Change, Item::Copy(_)) => changed(older.and_then(|older| older.bytes(root))),
        (Look::Now, _) => match fs::read(path) {
            Ok(now) if now.len() > COMPARED => Err("File now too large to compare"),
            Ok(now) => match decoded(&now) {
                Some(now) => patch(&name, &text, &now),
                None => Err("File is no longer text"),
            },
            Err(_) => patch(&name, &text, ""),
        },
    };
    Picked {
        patch,
        text: Some(text),
    }
}

pub struct HistoryTab {
    hub: Entity<Hub>,
    pub path: PathBuf,
    pub lines: Option<(usize, usize)>,
    timeline: Timeline,
    read: bool,
    limit: usize,
    chosen: usize,
    look: Look,
    body: Body,
    text: Option<String>,
    shown: bool,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    _reading: Option<Task<()>>,
    _picking: Option<Task<()>>,
    _subscription: Subscription,
}

impl Focusable for HistoryTab {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl HistoryTab {
    pub fn new(
        hub: Entity<Hub>,
        path: PathBuf,
        lines: Option<(usize, usize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            _subscription: cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() && this.shown {
                    this.refresh(window, cx);
                }
            }),
            hub,
            path,
            lines,
            timeline: Timeline::default(),
            read: false,
            limit: PAGE,
            chosen: 0,
            look: Look::Change,
            body: Body::Waiting,
            text: None,
            shown: false,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            _reading: None,
            _picking: None,
        };
        this.refresh(window, cx);
        this
    }

    pub fn title(&self) -> String {
        format!("History of {}", files::name(&self.path))
    }

    pub fn show(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        if shown && !self.shown && self.read {
            self.refresh(window, cx);
        }
        self.shown = shown;
    }

    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.hub.read(cx).paths.data.clone();
        let (path, lines, limit) = (self.path.clone(), self.lines, self.limit);
        let reading = cx.background_spawn(async move { timeline(&data, &path, lines, limit) });
        self._reading = Some(after_in(reading, window, cx, |this, found, window, cx| {
            let kept = this
                .chosen()
                .and_then(|chosen| found.items.iter().position(|item| item.same(chosen)));
            let again = kept.is_none() || this.look == Look::Now || !this.read;
            this.chosen = kept.unwrap_or(0);
            this.timeline = found;
            this.read = true;
            if again {
                this.open_chosen(window, cx);
            }
            cx.notify();
        }));
    }

    fn chosen(&self) -> Option<&Item> {
        self.timeline.items.get(self.chosen)
    }

    fn open_chosen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.text = None;
        let Some(item) = self.chosen().cloned() else {
            self.body = Body::Waiting;
            return;
        };
        let older = self.timeline.items.get(self.chosen + 1).cloned();
        let (root, path, look) = (self.timeline.root.clone(), self.path.clone(), self.look);
        let picking = cx.background_spawn(async move {
            let picked = pick(root.as_deref(), &path, &item, older.as_ref(), look);
            let files = picked.patch.and_then(|patch| {
                DiffFile::parse(&patch)
                    .ok()
                    .filter(|files| !files.is_empty())
                    .ok_or("No differences")
            });
            let language = language(&path, picked.text.as_deref().unwrap_or_default());
            (files, picked.text, language)
        });
        self._picking = Some(after_in(
            picking,
            window,
            cx,
            |this, (files, text, language), window, cx| {
                this.body = match (files, &text) {
                    (Ok(files), _) => Body::Diff(cx.new(|cx| DiffState::new(files, cx))),
                    (Err(""), Some(text)) => Body::Text(cx.new(|cx| {
                        EditorState::new(window, cx)
                            .language(language)
                            .default_value(text.clone())
                    })),
                    (Err(why), _) => Body::Nothing(why),
                };
                this.text = text;
                cx.notify();
            },
        ));
        cx.notify();
    }

    fn choose(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let at = at.min(self.timeline.items.len().saturating_sub(1));
        if at != self.chosen {
            self.chosen = at;
            self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
            self.open_chosen(window, cx);
        }
    }

    fn turn_to(&mut self, look: Look, window: &mut Window, cx: &mut Context<Self>) {
        if self.look != look {
            self.look = look;
            self.open_chosen(window, cx);
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        match event.keystroke.key.as_str() {
            "up" => self.choose(self.chosen.saturating_sub(1), window, cx),
            "down" => self.choose(self.chosen + 1, window, cx),
            "home" => self.choose(0, window, cx),
            "end" => self.choose(usize::MAX, window, cx),
            "enter" => self.turn_to(
                match self.look {
                    Look::Change => Look::Now,
                    Look::Now => Look::Whole,
                    Look::Whole => Look::Change,
                },
                window,
                cx,
            ),
            "escape" => self.open_file(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn open_file(&self, cx: &mut Context<Self>) {
        let open = Open::File(self.path.clone());
        self.hub.open(open, cx);
    }

    fn put_back(&self, cx: &mut Context<Self>) {
        let Some(text) = self.text.clone() else {
            return;
        };
        let (item, root) = (self.chosen().cloned(), self.timeline.root.clone());
        let path = self.path.clone();
        let restoring = async move {
            if !path.exists() {
                let bytes = item
                    .and_then(|item| item.bytes(root.as_deref()))
                    .ok_or("File unavailable in this version")?;
                files::swap(&path, None, &bytes)
                    .map_err(|error| format!("Couldn't restore version: {error}"))?;
            }
            Ok::<_, String>(path)
        };
        spawn_then(cx, restoring, |this, restored, cx| match restored {
            Ok(path) => this.hub.open(Open::Restore { path, text }, cx),
            Err(problem) => this.hub.fail(problem, cx),
        })
        .detach();
    }

    pub fn about(&self) -> About {
        let Some(item) = self.chosen() else {
            return About::file(&self.path, None);
        };
        let path = self.path.display();
        let name = files::name(&self.path);
        let lines = self.lines.map_or_else(String::new, |(first, last)| {
            format!(" I am looking at the history of lines {first} to {last}.")
        });
        let (label, text) = match item {
            Item::Commit(entry) => (
                format!("{name} at {}", entry.short),
                format!(
                    "This is about {path} as it was in commit {} (\"{}\" by {}). In that commit \
                     Git calls the file {}.{lines}",
                    entry.hash, entry.subject, entry.author, entry.path
                ),
            ),
            Item::Copy(version) => {
                let mut text = format!(
                    "This is about {path} and an earlier version of it, kept {} ({}).",
                    when(version.at_ms),
                    version.why.told().to_lowercase()
                );
                let now = fs::read(&self.path).ok().and_then(|now| decoded(&now));
                if let Some((then, now)) = self.text.as_deref().zip(now)
                    && let Ok(changes) = patch(&name, then, &now)
                {
                    text += &format!(
                        " From that version (-) to the file as it is now (+):\n\n{}",
                        &changes[..changes.floor_char_boundary(TOLD)]
                    );
                }
                (format!("{name}, {}", when(version.at_ms)), text)
            }
        };
        About {
            label,
            text,
            folder: self
                .timeline
                .root
                .clone()
                .or_else(|| self.path.parent().map(Path::to_path_buf)),
            ..About::default()
        }
    }

    fn line(&self, at: usize, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let Some(item) = self.timeline.items.get(at) else {
            return row("more-history", false, cx)
                .named("Show older commits")
                .h(ROW)
                .justify_center()
                .cursor_pointer()
                .text_size(px(12.5))
                .text_color(ink.muted)
                .child("Show older commits")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.limit += PAGE;
                    this.refresh(window, cx);
                }))
                .into_any_element();
        };
        let (glyph, told, who, counts) = match item {
            Item::Commit(entry) => (
                IconName::GitCommitHorizontal,
                entry.subject.clone(),
                format!("{}, {}", entry.author, when(entry.at_ms)),
                entry.added.zip(entry.removed),
            ),
            Item::Copy(version) => (
                IconName::RotateCcwClock,
                version.why.told().to_owned(),
                when(version.at_ms),
                None,
            ),
        };
        row(("version", at), at == self.chosen, cx)
            .named(told.clone())
            .h(ROW)
            .items_start()
            .pt(px(5.))
            .cursor_pointer()
            .child(icon(glyph, 13.).mt(px(2.)).text_color(ink.muted))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_size(px(12.5)).child(told))
                    .child(
                        h_flex()
                            .gap_2()
                            .text_size(px(11.5))
                            .text_color(ink.muted)
                            .child(one_line(who))
                            .when_some(counts, |this, (added, removed)| {
                                this.child(
                                    h_flex()
                                        .gap_1p5()
                                        .font_family(mono(cx))
                                        .text_size(px(11.))
                                        .child(
                                            div()
                                                .text_color(ink.positive)
                                                .child(format!("+{added}")),
                                        )
                                        .child(
                                            div()
                                                .text_color(ink.danger)
                                                .child(format!("-{removed}")),
                                        ),
                                )
                            }),
                    ),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.choose(at, window, cx);
            }))
            .into_any_element()
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let detail = match self.lines {
            Some((first, last)) if first == last => format!("History of line {first}"),
            Some((first, last)) => format!("History of lines {first} to {last}"),
            None => "File history".to_owned(),
        };
        h_flex()
            .h(px(38.))
            .flex_shrink_0()
            .px_3()
            .gap_2()
            .border_b_1()
            .border_color(ink.outline)
            .text_size(px(12.))
            .children(file_icon(&self.path).only_coloured(14.))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(ink.muted)
                    .child(self.hub.read(cx).short(&self.path)),
            )
            .child(div().flex_1().flex_shrink_0().child(detail))
            .child(
                tool("history-refresh", IconName::RefreshCw, "Refresh")
                    .on_click(cx.listener(|this, _, window, cx| this.refresh(window, cx))),
            )
            .child(
                tool("history-file", IconName::File, "Open the file")
                    .on_click(cx.listener(|this, _, _, cx| this.open_file(cx))),
            )
    }

    fn actions(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let (this, handle) = (cx.weak_entity(), window.window_handle());
        let missing = self.text.is_none();
        h_flex()
            .min_h(px(38.))
            .flex_shrink_0()
            .flex_wrap()
            .px_3()
            .py_1()
            .gap_2()
            .border_b_1()
            .border_color(ink.outline)
            .child(segments(
                &[
                    ("Change", Look::Change),
                    ("Compare with current", Look::Now),
                    ("Whole file", Look::Whole),
                ],
                self.look,
                cx,
                move |look, cx| {
                    let this = this.clone();
                    cx.defer(move |cx| {
                        handle
                            .update(cx, |_, window, cx| {
                                this.update(cx, |this, cx| this.turn_to(look, window, cx))
                                    .ok();
                            })
                            .ok();
                    });
                },
            ))
            .child(div().flex_1())
            .child(
                Button::new("put-back")
                    .xsmall()
                    .label("Restore version")
                    .disabled(missing)
                    .on_click(cx.listener(|this, _, _, cx| this.put_back(cx))),
            )
            .child(
                tool("history-copy", IconName::Copy, "Copy version")
                    .disabled(missing)
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(text) = this.text.clone() {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            this.hub.say("Version copied", cx);
                        }
                    })),
            )
            .child(
                tool("history-ask", IconName::BotMessageSquare, "Ask an agent").on_click(
                    cx.listener(|this, _, _, cx| {
                        let about = this.about();
                        this.hub.open(Open::About(about), cx);
                    }),
                ),
            )
    }
}

impl Render for HistoryTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let count = self.timeline.items.len() + usize::from(self.timeline.more);
        let base = v_flex()
            .key_context("FileHistory")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .child(self.header(cx));
        if !self.read {
            return base;
        }
        if count == 0 {
            let why = self
                .timeline
                .problem
                .clone()
                .unwrap_or_else(|| "No Git commits or local copies.".to_owned());
            return base.child(empty(
                IconName::RotateCcwClock,
                "No history yet",
                why,
                None,
                cx,
            ));
        }
        let body = match &self.body {
            Body::Waiting => div().into_any_element(),
            Body::Diff(diff) => Diff::new(diff).header_visible(false).into_any_element(),
            Body::Text(text) => Editor::new(text)
                .readonly(true)
                .appearance(false)
                .h_full()
                .text_size(px(self.hub.read(cx).settings.editor.text_size))
                .into_any_element(),
            Body::Nothing(why) => empty(IconName::File, *why, "", None, cx).into_any_element(),
        };
        base.child(
            h_flex()
                .flex_1()
                .min_h_0()
                .items_stretch()
                .child(
                    v_flex()
                        .w(px(290.))
                        .max_w(relative(0.45))
                        .flex_shrink_0()
                        .border_r_1()
                        .border_color(ink.outline)
                        .when_some(self.timeline.problem.clone(), |this, problem| {
                            this.child(div().p_3().child(heading(problem, cx)))
                        })
                        .child(
                            uniform_list(
                                "versions",
                                count,
                                cx.processor(|this, range: Range<usize>, _, cx| {
                                    range.map(|at| this.line(at, cx)).collect()
                                }),
                            )
                            .flex_1()
                            .py_1()
                            .scrolls_by(&self.scroll),
                        ),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(self.actions(window, cx))
                        .child(div().flex_1().min_h_0().child(body)),
                ),
        )
    }
}
