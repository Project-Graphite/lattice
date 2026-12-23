use super::asker::About;
use super::desk::{Desk, DeskEvent};
use super::kinds::file_icon;
use super::{Hub, Open, empty, icon, panel_header, row, tool};
use crate::files;
use crate::search::{self, CAP, Change, Found, Query, Stop, With};
use crate::theme::ink;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ElementExt, Selectable, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const ASKED_ABOUT: usize = 40;
const ROW: Pixels = px(26.);
const PAGE: isize = 12;
const PAUSE: Duration = Duration::from_millis(150);
const WIDE: Pixels = px(600.);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    All,
    File(usize),
    Hit(usize, usize),
}

#[derive(Clone, Copy, PartialEq)]
enum Row {
    File(usize),
    Hit(usize, usize),
}

#[derive(Clone, Copy)]
enum Toggle {
    Case,
    Word,
    Regex,
}

pub struct SearchPanel {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    focus: FocusHandle,
    list: FocusHandle,
    text: Entity<InputState>,
    replacement: Entity<InputState>,
    include: Entity<InputState>,
    exclude: Entity<InputState>,
    case: bool,
    word: bool,
    regex: bool,
    replacing: bool,
    filtering: bool,
    found: Option<Arc<Found>>,
    query: Query,
    problem: Option<String>,
    searching: bool,
    folded: HashSet<usize>,
    rows: Vec<Row>,
    selected: usize,
    current: Option<(usize, usize)>,
    scroll: UniformListScrollHandle,
    stop: Stop,
    undo: Vec<Change>,
    wide: bool,
    _running: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

pub enum SearchEvent {
    Replace(Target),
    Written,
}

impl EventEmitter<SearchEvent> for SearchPanel {}

impl Focusable for SearchPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SearchPanel {
    pub fn new(desk: Entity<Desk>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut field = |placeholder: &'static str, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
        };
        let text = field("Search", cx);
        let replacement = field("Replace with", cx);
        let include = field("Files to include, such as *.ts or src", cx);
        let exclude = field("Files to leave out", cx);
        let mut subscriptions = vec![cx.subscribe(&desk, |this, _, event, cx| {
            if matches!(event, DeskEvent::FolderChanged) {
                this.undo.clear();
                this.search(Duration::ZERO, cx);
            }
        })];
        for input in [&text, &include, &exclude] {
            subscriptions.push(cx.subscribe(input, |this, _, event, cx| match event {
                InputEvent::Change => this.search(PAUSE, cx),
                InputEvent::PressEnter { .. } => this.search(Duration::ZERO, cx),
                _ => {}
            }));
        }
        subscriptions.push(cx.subscribe(&replacement, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        }));
        Self {
            hub: desk.read(cx).hub.clone(),
            desk,
            focus: cx.focus_handle(),
            list: cx.focus_handle(),
            text,
            replacement,
            include,
            exclude,
            case: false,
            word: false,
            regex: false,
            replacing: false,
            filtering: false,
            found: None,
            query: Query::default(),
            problem: None,
            searching: false,
            folded: HashSet::new(),
            rows: Vec::new(),
            selected: 0,
            current: None,
            scroll: UniformListScrollHandle::new(),
            stop: Stop::default(),
            undo: Vec::new(),
            wide: false,
            _running: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn start(&mut self, text: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.text.update(cx, |input, cx| {
            input.focus(window, cx);
            if let Some(text) = text {
                input.set_value(text, window, cx);
                input.select_all(window, cx);
            }
        });
        self.search(Duration::ZERO, cx);
    }

    pub fn find_in(&mut self, include: String, window: &mut Window, cx: &mut Context<Self>) {
        self.filtering = true;
        self.include
            .update(cx, |input, cx| input.set_value(include, window, cx));
        self.start(None, window, cx);
    }

    #[cfg(test)]
    pub fn count(&self) -> Option<usize> {
        self.found
            .as_ref()
            .filter(|_| !self.searching)
            .map(|found| found.count)
    }

    #[cfg(test)]
    pub fn replace_with(
        &mut self,
        text: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replacing = true;
        self.replacement
            .update(cx, |input, cx| input.set_value(text, window, cx));
    }

    fn asked(&self, cx: &App) -> Query {
        let value = |input: &Entity<InputState>| input.read(cx).value().to_string();
        Query {
            text: value(&self.text),
            case: self.case,
            word: self.word,
            regex: self.regex,
            include: value(&self.include),
            exclude: value(&self.exclude),
        }
    }

    fn search(&mut self, after: Duration, cx: &mut Context<Self>) {
        let query = self.asked(cx);
        let roots = self.desk.read(cx).roots(cx);
        self.stop.stop();
        self.stop = Stop::default();
        self.problem = None;
        self.searching = !query.text.is_empty() && !roots.is_empty();
        if !self.searching {
            self.found = None;
            self._running = None;
            self.arrange(cx);
            return;
        }
        let stop = self.stop.clone();
        self._running = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            let asked = query.clone();
            let result = cx
                .background_spawn(async move { search::run(&roots, &asked, &stop) })
                .await;
            this.update(cx, |this, cx| {
                this.searching = false;
                this.query = query;
                this.folded.clear();
                this.current = None;
                this.selected = 0;
                match result {
                    Ok(found) => this.found = Some(Arc::new(found)),
                    Err(problem) => {
                        this.found = None;
                        this.problem = Some(problem);
                    }
                }
                this.arrange(cx);
            })
            .ok();
        }));
        cx.notify();
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        self.rows.clear();
        for (at, file) in self.found.iter().flat_map(|found| &found.files).enumerate() {
            self.rows.push(Row::File(at));
            if !self.folded.contains(&at) {
                self.rows
                    .extend((0..file.hits.len()).map(|hit| Row::Hit(at, hit)));
            }
        }
        self.selected = self.selected.min(self.rows.len().saturating_sub(1));
        cx.notify();
    }

    fn fold(&mut self, file: usize, cx: &mut Context<Self>) {
        if !self.folded.remove(&file) {
            self.folded.insert(file);
        }
        self.arrange(cx);
    }

    fn select(&mut self, row: usize, cx: &mut Context<Self>) {
        self.selected = row;
        if let Some(Row::Hit(file, hit)) = self.rows.get(row) {
            self.current = Some((*file, *hit));
        }
        self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn open(&mut self, file: usize, hit: usize, keep: bool, cx: &mut Context<Self>) {
        let Some(found) = self.found.as_ref().and_then(|found| found.files.get(file)) else {
            return;
        };
        let Some(hit) = found.hits.get(hit) else {
            return;
        };
        let open = Open::FileAt {
            path: found.path.clone(),
            line: hit.line,
            column: hit.column,
        };
        let open = if keep {
            Open::Kept(Box::new(open))
        } else {
            open
        };
        self.hub.update(cx, |hub, cx| hub.open(open, cx));
    }

    pub fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let hits = self
            .found
            .iter()
            .flat_map(|found| found.files.iter().enumerate())
            .flat_map(|(file, found)| (0..found.hits.len()).map(move |hit| (file, hit)))
            .collect::<Vec<_>>();
        if hits.is_empty() {
            return;
        }
        let at = self
            .current
            .and_then(|current| hits.iter().position(|&hit| hit == current));
        let next = match at {
            Some(at) => (at as isize + by).rem_euclid(hits.len() as isize) as usize,
            None if by > 0 => 0,
            None => hits.len() - 1,
        };
        let (file, hit) = hits[next];
        if self.folded.remove(&file) {
            self.arrange(cx);
        }
        if let Some(row) = self.rows.iter().position(|&row| row == Row::Hit(file, hit)) {
            self.select(row, cx);
        }
        self.open(file, hit, false, cx);
    }

    fn press(&mut self, row: usize, keep: bool, cx: &mut Context<Self>) {
        self.select(row, cx);
        match self.rows.get(row) {
            Some(&Row::File(file)) => self.fold(file, cx),
            Some(&Row::Hit(file, hit)) => self.open(file, hit, keep, cx),
            None => {}
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let pressed = &event.keystroke;
        if pressed.modifiers.modified() {
            return;
        }
        let at = self.selected as isize;
        let last = self.rows.len().saturating_sub(1) as isize;
        let go = |to: isize| to.clamp(0, last) as usize;
        match (pressed.key.as_str(), self.rows.get(self.selected).copied()) {
            ("up", _) if at == 0 => {
                self.text.update(cx, |input, cx| input.focus(window, cx));
            }
            ("up", _) => self.select(go(at - 1), cx),
            ("down", _) => self.select(go(at + 1), cx),
            ("pageup", _) => self.select(go(at - PAGE), cx),
            ("pagedown", _) => self.select(go(at + PAGE), cx),
            ("home", _) => self.select(0, cx),
            ("end", _) => self.select(go(last), cx),
            ("left", Some(Row::File(file))) if !self.folded.contains(&file) => self.fold(file, cx),
            ("right", Some(Row::File(file))) if self.folded.contains(&file) => self.fold(file, cx),
            ("left", Some(Row::Hit(file, _))) => {
                if let Some(row) = self.rows.iter().position(|&row| row == Row::File(file)) {
                    self.select(row, cx);
                }
            }
            ("enter", Some(_)) => self.press(self.selected, true, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    pub fn replace(&mut self, target: Target, unsaved: HashSet<PathBuf>, cx: &mut Context<Self>) {
        let Some(found) = self.found.clone() else {
            return;
        };
        let typed = self.replacement.read(cx).value().to_string();
        let with = match With::new(&self.query, &typed) {
            Ok(with) => with,
            Err(problem) => return self.hub.update(cx, |hub, cx| hub.fail(problem, cx)),
        };
        let working = cx.background_spawn(async move {
            let (mut changes, mut problems, mut count) = (Vec::new(), Vec::new(), 0);
            for (at, file) in found.files.iter().enumerate() {
                let only = match target {
                    Target::All => None,
                    Target::File(wanted) if wanted == at => None,
                    Target::Hit(wanted, hit) if wanted == at => Some(hit),
                    _ => continue,
                };
                let written = if unsaved.contains(&file.path) {
                    Err(format!("{} has changes you have not saved", file.name))
                } else {
                    search::replace(file, only, &with, found.started)
                };
                match written {
                    Ok(change) => {
                        count += only.map_or(file.hits.len(), |_| 1);
                        changes.push(change);
                    }
                    Err(problem) => problems.push(problem),
                }
            }
            (changes, problems, count)
        });
        cx.spawn(async move |this, cx| {
            let (changes, problems, count) = working.await;
            this.update(cx, |this, cx| {
                let files = changes.len();
                if files > 0 {
                    this.undo = changes;
                    cx.emit(SearchEvent::Written);
                }
                this.hub.update(cx, |hub, cx| {
                    if !problems.is_empty() {
                        hub.fail(problems.join(". "), cx);
                    } else {
                        hub.say(format!("Replaced {count} in {files} files"), cx);
                    }
                });
                this.search(Duration::ZERO, cx);
            })
            .ok();
        })
        .detach();
    }

    pub fn undo(&mut self, cx: &mut Context<Self>) {
        let changes = std::mem::take(&mut self.undo);
        let working = cx.background_spawn(async move { search::undo(&changes) });
        cx.spawn(async move |this, cx| {
            let result = working.await;
            this.update(cx, |this, cx| {
                cx.emit(SearchEvent::Written);
                this.hub.update(cx, |hub, cx| match result {
                    Ok(()) => hub.say("Replace undone", cx),
                    Err(problem) => hub.fail(problem, cx),
                });
                this.search(Duration::ZERO, cx);
            })
            .ok();
        })
        .detach();
    }

    fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(found) = &self.found else {
            return;
        };
        if found.count == 0 {
            return;
        }
        let title = format!(
            "Replace {} results in {} files?",
            found.count,
            found.files.len()
        );
        let detail = if found.more {
            "Only the results listed here are replaced, and there are more. Undo replace brings the files back."
        } else {
            "Undo replace brings the files back."
        };
        let this = cx.entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let this = this.clone();
            dialog
                .title(title.clone())
                .description(detail)
                .ok_text("Replace all")
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    this.update(cx, |_, cx| cx.emit(SearchEvent::Replace(Target::All)));
                    true
                })
        });
    }

    fn toggle(
        &self,
        toggle: Toggle,
        id: &'static str,
        glyph: IconName,
        tip: &'static str,
        on: bool,
        cx: &mut Context<Self>,
    ) -> Button {
        tool(id, glyph, tip)
            .selected(on)
            .on_click(cx.listener(move |this, _, _, cx| {
                let flag = match toggle {
                    Toggle::Case => &mut this.case,
                    Toggle::Word => &mut this.word,
                    Toggle::Regex => &mut this.regex,
                };
                *flag = !*flag;
                this.search(Duration::ZERO, cx);
            }))
    }

    fn form(&self, cx: &mut Context<Self>) -> Div {
        let toggles = h_flex()
            .child(self.toggle(
                Toggle::Case,
                "match-case",
                IconName::CaseSensitive,
                "Match case",
                self.case,
                cx,
            ))
            .child(self.toggle(
                Toggle::Word,
                "whole-word",
                IconName::WholeWord,
                "Whole word",
                self.word,
                cx,
            ))
            .child(self.toggle(
                Toggle::Regex,
                "regex",
                IconName::Regex,
                "Regular expression",
                self.regex,
                cx,
            ));
        v_flex()
            .px_2()
            .pb_2()
            .gap_1p5()
            .child(
                div()
                    .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        if event.keystroke.key == "down" && !this.rows.is_empty() {
                            window.focus(&this.list, cx);
                            this.select(this.selected, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(Input::new(&self.text).small().suffix(toggles)),
            )
            .when(self.replacing, |this| {
                this.child(
                    h_flex()
                        .gap_1()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(&self.replacement).small()),
                        )
                        .child(
                            tool("replace-all", IconName::ReplaceAll, "Replace all").on_click(
                                cx.listener(|this, _, window, cx| this.replace_all(window, cx)),
                            ),
                        ),
                )
            })
            .when(self.filtering, |this| {
                this.child(Input::new(&self.include).small())
                    .child(Input::new(&self.exclude).small())
            })
    }

    fn about(&self) -> Option<About> {
        let found = self.found.as_ref().filter(|found| found.count > 0)?;
        Some(About::list(
            self.summary(),
            &format!("This is about where “{}” was found:", self.query.text),
            found.files.iter().take(ASKED_ABOUT).map(|file| {
                let lines = file
                    .hits
                    .iter()
                    .take(ASKED_ABOUT)
                    .map(|hit| hit.line.to_string())
                    .collect::<Vec<_>>();
                format!("{}: line {}", file.path.display(), lines.join(", "))
            }),
        ))
    }

    fn summary(&self) -> String {
        let count = |count: usize, one: &str| match count {
            1 => format!("1 {one}"),
            _ => format!("{count} {one}s"),
        };
        match (&self.problem, &self.found) {
            (Some(problem), _) => problem.clone(),
            _ if self.searching => "Searching…".to_owned(),
            (None, Some(found)) if found.count == 0 => "No results".to_owned(),
            (None, Some(found)) if found.more => {
                format!("The first {CAP} results. Narrow the search to see the rest.")
            }
            (None, Some(found)) => format!(
                "{} in {}",
                count(found.count, "result"),
                count(found.files.len(), "file")
            ),
            (None, None) => String::new(),
        }
    }

    fn line(&self, at: usize, cx: &mut Context<Self>) -> AnyElement {
        let (Some(found), Some(&shown)) = (&self.found, self.rows.get(at)) else {
            return div().into_any_element();
        };
        let ink = ink(cx);
        let base = row(at, at == self.selected, cx)
            .group("result")
            .h(ROW)
            .gap_1p5()
            .cursor_pointer()
            .text_size(px(12.5))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                window.focus(&this.list, cx);
                this.press(at, event.click_count() > 1, cx);
            }));
        let replace = |target: Target, tip: &'static str, cx: &mut Context<Self>| {
            div()
                .flex_shrink_0()
                .invisible()
                .group_hover("result", |style| style.visible())
                .child(
                    tool("replace-one", IconName::Replace, tip).on_click(cx.listener(
                        move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(SearchEvent::Replace(target));
                        },
                    )),
                )
        };
        match shown {
            Row::File(file) => {
                let known = &found.files[file];
                let name = files::name(&known.path);
                let folder = known
                    .name
                    .rsplit_once('/')
                    .map_or("", |(folder, _)| folder)
                    .to_owned();
                base.pl_2()
                    .pr_2()
                    .child(
                        icon(
                            if self.folded.contains(&file) {
                                IconName::ChevronRight
                            } else {
                                IconName::ChevronDown
                            },
                            12.,
                        )
                        .text_color(ink.muted),
                    )
                    .child(icon(file_icon(&name), 14.).text_color(ink.muted))
                    .child(div().flex_shrink_0().child(name))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(ink.muted)
                            .child(folder),
                    )
                    .when(self.replacing, |this| {
                        this.child(replace(Target::File(file), "Replace all in this file", cx))
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .px_1p5()
                            .rounded_full()
                            .bg(ink.raised)
                            .text_size(px(11.))
                            .text_color(ink.muted)
                            .child(known.hits.len().to_string()),
                    )
                    .into_any_element()
            }
            Row::Hit(file, hit) => {
                let [before, matched, after] = &found.files[file].hits[hit].preview;
                let put = self.replacing.then(|| {
                    let typed = self.replacement.read(cx).value().to_string();
                    With::new(&self.query, &typed)
                        .ok()
                        .and_then(|with| with.put(matched, &(0..matched.len())))
                        .unwrap_or(typed)
                });
                let marked = before.len()..before.len() + matched.len();
                let mut text = format!("{before}{matched}");
                let mut highlights: Vec<(Range<usize>, HighlightStyle)> = vec![(
                    marked,
                    HighlightStyle {
                        font_weight: Some(FontWeight::BOLD),
                        background_color: Some(match put {
                            Some(_) => ink.danger.opacity(0.18),
                            None => ink.text.opacity(0.12),
                        }),
                        strikethrough: put.as_ref().map(|_| StrikethroughStyle {
                            thickness: px(1.),
                            color: None,
                        }),
                        ..HighlightStyle::default()
                    },
                )];
                if let Some(put) = &put {
                    let from = text.len();
                    text.push_str(put);
                    highlights.push((
                        from..text.len(),
                        HighlightStyle {
                            background_color: Some(ink.positive.opacity(0.2)),
                            ..HighlightStyle::default()
                        },
                    ));
                }
                text.push_str(after);
                base.pl(px(34.))
                    .pr_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(StyledText::new(text).with_highlights(highlights)),
                    )
                    .when(self.replacing, |this| {
                        this.child(replace(Target::Hit(file, hit), "Replace this one", cx))
                    })
                    .into_any_element()
            }
        }
    }
}

impl Render for SearchPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let this = cx.entity();
        let header = panel_header(
            "Search",
            h_flex()
                .when_some(self.about(), |tools, about| {
                    tools.child(
                        tool(
                            "ask",
                            IconName::BotMessageSquare,
                            "Ask an agent about these",
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.hub.update(cx, |hub, cx| {
                                hub.open(Open::About(about.clone()), cx);
                            });
                        })),
                    )
                })
                .when(!self.undo.is_empty(), |tools| {
                    tools.child(
                        tool("undo-replace", IconName::Undo2, "Undo replace")
                            .on_click(cx.listener(|this, _, _, cx| this.undo(cx))),
                    )
                })
                .child(
                    tool("show-replace", IconName::Replace, "Replace")
                        .selected(self.replacing)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.replacing = !this.replacing;
                            cx.notify();
                        })),
                )
                .child(
                    tool(
                        "show-filters",
                        IconName::Ellipsis,
                        "Choose which files to search",
                    )
                    .selected(self.filtering)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.filtering = !this.filtering;
                        cx.notify();
                    })),
                )
                .child(
                    tool("search-again", IconName::RefreshCw, "Search again")
                        .on_click(cx.listener(|this, _, _, cx| this.search(Duration::ZERO, cx))),
                ),
            cx,
        );
        let results = v_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .track_focus(&self.list)
            .on_key_down(cx.listener(Self::key))
            .child(
                div()
                    .px_3()
                    .pb_1()
                    .text_size(px(11.5))
                    .text_color(if self.problem.is_some() {
                        ink.danger
                    } else {
                        ink.muted
                    })
                    .child(self.summary()),
            )
            .child(
                uniform_list(
                    "results",
                    self.rows.len(),
                    cx.processor(|this, range: Range<usize>, _, cx| {
                        range.map(|at| this.line(at, cx)).collect()
                    }),
                )
                .track_scroll(&self.scroll)
                .flex_1()
                .pb_2(),
            );
        let body = if self.desk.read(cx).roots(cx).is_empty() {
            empty(
                IconName::Search,
                "No folder yet",
                "Choose a folder to search its files.",
                None,
                cx,
            )
        } else if self.wide {
            h_flex()
                .flex_1()
                .min_h_0()
                .items_stretch()
                .child(self.form(cx).w(px(300.)).flex_shrink_0())
                .child(results)
        } else {
            v_flex()
                .flex_1()
                .min_h_0()
                .child(self.form(cx))
                .child(results)
        };
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .key_context("Search")
            .on_prepaint(move |bounds, _, cx| {
                let wide = bounds.size.width >= WIDE;
                if this.read(cx).wide != wide {
                    let this = this.clone();
                    cx.defer(move |cx| {
                        this.update(cx, |this, cx| {
                            this.wide = wide;
                            cx.notify();
                        });
                    });
                }
            })
            .child(header)
            .child(body)
    }
}
