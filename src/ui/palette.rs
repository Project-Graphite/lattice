use super::motion::glide;
use super::{Hub, Open, agent_icon, ago, icon};
use crate::agents::{Agent, Origin};
use crate::files;
use crate::theme::ink;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Icon, h_flex, kbd::Kbd, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::ops::Range;
use std::path::PathBuf;

const ROW: f32 = 36.;
const HEADING: f32 = 30.;
const TALLEST: f32 = 430.;
const AROUND: f32 = 190.;
const EDGE: f32 = 6.;
const EACH: usize = 6;
const ALONE: usize = 40;
const FILE_LIMIT: usize = 20_000;

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Everything,
    Folders,
    Open,
}

pub enum Act {
    Dispatch(Box<dyn Action>),
    Open(Open),
    Tab(u64),
    Folder(PathBuf),
    ChooseFolder,
    Type(u64, String),
}

impl Clone for Act {
    fn clone(&self) -> Self {
        match self {
            Self::Dispatch(action) => Self::Dispatch(action.boxed_clone()),
            Self::Open(open) => Self::Open(open.clone()),
            Self::Tab(id) => Self::Tab(*id),
            Self::Folder(folder) => Self::Folder(folder.clone()),
            Self::ChooseFolder => Self::ChooseFolder,
            Self::Type(id, text) => Self::Type(*id, text.clone()),
        }
    }
}

#[derive(Clone, Copy)]
pub enum Glyph {
    Named(IconName),
    Agent(Agent),
}

impl Glyph {
    pub fn icon(self, size: f32) -> Icon {
        match self {
            Self::Named(name) => icon(name, size),
            Self::Agent(agent) => agent_icon(Some(agent), size),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Tab,
    Group,
    Session,
    Action,
    File,
    Folder,
    Workspace,
    Closed,
}

impl Kind {
    const ALL: [Self; 8] = [
        Self::Tab,
        Self::Workspace,
        Self::Closed,
        Self::Group,
        Self::Session,
        Self::Action,
        Self::File,
        Self::Folder,
    ];

    fn heading(self) -> &'static str {
        match self {
            Self::Tab => "Open tabs",
            Self::Group => "Groups",
            Self::Session => "Sessions",
            Self::Action => "Actions",
            Self::File => "Files in this folder",
            Self::Folder => "Folders",
            Self::Workspace => "Workspaces",
            Self::Closed => "Closed recently",
        }
    }

    fn enter(self) -> &'static str {
        match self {
            Self::Tab => "goes to the tab",
            Self::Group => "opens all",
            Self::Session => "opens the session",
            Self::Action => "does it",
            Self::File => "opens the file",
            Self::Folder => "makes it the current folder",
            Self::Workspace => "goes to the workspace",
            Self::Closed => "opens it with its tabs",
        }
    }

    fn before_typing(self) -> usize {
        match self {
            Self::Tab | Self::Session => 5,
            Self::Group | Self::Workspace | Self::Closed => 9,
            Self::Action => ALONE,
            Self::File | Self::Folder => 0,
        }
    }
}

#[derive(Clone)]
pub struct Choice {
    pub kind: Kind,
    pub glyph: Glyph,
    pub text: String,
    pub detail: String,
    pub when: String,
    pub act: Act,
}

pub struct Palette {
    hub: Entity<Hub>,
    mode: Mode,
    input: Entity<InputState>,
    choices: Vec<Choice>,
    open_files: Vec<PathBuf>,
    headings: Vec<(Kind, f32)>,
    shown: Vec<(usize, f32)>,
    height: f32,
    selected: usize,
    scroll: ScrollHandle,
    _reading: Option<Task<()>>,
    _subscription: Subscription,
}

pub enum PaletteEvent {
    Chosen(Act),
    Closed,
}

impl EventEmitter<PaletteEvent> for Palette {}

impl Palette {
    pub fn new(
        hub: Entity<Hub>,
        mode: Mode,
        choices: Vec<Choice>,
        open_files: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(match mode {
                Mode::Everything => "Find a tab, session, file or action",
                Mode::Folders => "Find a folder to work in",
                Mode::Open => "Open a folder as a workspace",
            })
        });
        input.update(cx, |state, cx| state.focus(window, cx));
        let mut this = Self {
            _subscription: cx.subscribe(&input, |this, _, event, cx| match event {
                InputEvent::Change => {
                    this.selected = 0;
                    this.scroll.set_offset(Point::default());
                    this.search(cx);
                }
                InputEvent::PressEnter {
                    secondary: true, ..
                } if this
                    .picked()
                    .is_some_and(|choice| matches!(choice.act, Act::Folder(_))) =>
                {
                    if let Some(Act::Folder(folder)) = this.picked().map(|choice| &choice.act) {
                        let open = Act::Open(Open::Workspace(folder.clone()));
                        cx.emit(PaletteEvent::Chosen(open));
                    }
                }
                InputEvent::PressEnter { .. } => this.choose(this.selected, cx),
                InputEvent::Blur => cx.emit(PaletteEvent::Closed),
                InputEvent::Focus => {}
            }),
            hub,
            mode,
            input,
            choices,
            open_files,
            headings: Vec::new(),
            shown: Vec::new(),
            height: 0.,
            selected: 0,
            scroll: ScrollHandle::new(),
            _reading: None,
        };
        this.collect(cx);
        this.search(cx);
        this
    }

    fn collect(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        if self.mode == Mode::Everything && hub.on("groups") {
            self.choices
                .extend(hub.state.groups.all().iter().map(|group| {
                    Choice {
                        kind: Kind::Group,
                        glyph: Glyph::Named(group.mark.icon()),
                        text: group.name.clone(),
                        detail: group
                            .members
                            .iter()
                            .map(|member| hub.member_title(member))
                            .collect::<Vec<_>>()
                            .join(", "),
                        when: hub.group_state(group, cx).1,
                        act: Act::Open(Open::Group {
                            id: group.id,
                            split: false,
                        }),
                    }
                }));
            let sessions = hub
                .index
                .sessions
                .iter()
                .filter(|session| session.origin != Origin::Headless);
            self.choices.extend(sessions.map(|session| Choice {
                kind: Kind::Session,
                glyph: Glyph::Agent(session.agent),
                text: session.title.clone(),
                detail: session.cwd.as_deref().map(files::name).unwrap_or_default(),
                when: ago(session.updated_ms),
                act: Act::Open(Open::Session(session.id.clone())),
            }));
        }
        let opening = self.mode == Mode::Open;
        self.choices
            .extend(hub.folders().into_iter().map(|folder| Choice {
                kind: Kind::Folder,
                glyph: Glyph::Named(IconName::Folder),
                text: files::name(&folder),
                detail: hub.beside(&folder),
                when: String::new(),
                act: if opening {
                    Act::Open(Open::Workspace(folder))
                } else {
                    Act::Folder(folder)
                },
            }));
        if self.mode != Mode::Everything {
            self.choices.push(Choice {
                kind: Kind::Folder,
                glyph: Glyph::Named(IconName::FolderPlus),
                text: "Choose another folder…".to_owned(),
                detail: String::new(),
                when: String::new(),
                act: if opening {
                    Act::Dispatch(Box::new(super::workspace::ChooseWorkspaceFolder))
                } else {
                    Act::ChooseFolder
                },
            });
        } else if let Some(folder) = hub.state.folder.clone().filter(|_| hub.on("files")) {
            self.read_files(folder, cx);
        }
    }

    fn read_files(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        let open_files = std::mem::take(&mut self.open_files);
        let reading = cx.background_spawn(async move {
            let mut found = Vec::new();
            let mut waiting = std::collections::VecDeque::from([folder.clone()]);
            while let Some(next) = waiting.pop_front() {
                for item in files::list(&next).unwrap_or_default() {
                    if item.folder {
                        if !item.quiet {
                            waiting.push_back(item.path);
                        }
                    } else if let Ok(inside) = item.path.strip_prefix(&folder)
                        && !open_files.contains(&item.path)
                    {
                        found.push(Choice {
                            kind: Kind::File,
                            glyph: Glyph::Named(IconName::File),
                            detail: inside
                                .parent()
                                .map(|parent| parent.display().to_string())
                                .unwrap_or_default(),
                            text: item.name,
                            when: String::new(),
                            act: Act::Open(Open::File(item.path)),
                        });
                    }
                }
                if found.len() >= FILE_LIMIT {
                    break;
                }
            }
            found
        });
        self._reading = Some(cx.spawn(async move |this, cx| {
            let found = reading.await;
            this.update(cx, |this, cx| {
                this.choices.extend(found);
                this.search(cx);
            })
            .ok();
        }));
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).value().to_lowercase();
        self.headings.clear();
        self.shown.clear();
        let mut y = EDGE;
        for (kind, found) in arrange(&self.choices, &query, self.mode) {
            if self.mode != Mode::Folders {
                self.headings.push((kind, y));
                y += HEADING;
            }
            for index in found {
                self.shown.push((index, y));
                y += ROW;
            }
        }
        self.height = y + EDGE;
        self.selected = self.selected.min(self.shown.len().saturating_sub(1));
        cx.notify();
    }

    fn picked(&self) -> Option<&Choice> {
        let (index, _) = self.shown.get(self.selected)?;
        self.choices.get(*index)
    }

    fn choose(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some((index, _)) = self.shown.get(at) {
            cx.emit(PaletteEvent::Chosen(self.choices[*index].act.clone()));
        }
    }

    fn room(&self, window: &Window) -> f32 {
        self.height
            .min(TALLEST)
            .min(f32::from(window.viewport_size().height) - AROUND)
    }

    fn step(&mut self, by: isize, window: &Window, cx: &mut Context<Self>) {
        if self.shown.is_empty() {
            return;
        }
        self.selected =
            (self.selected as isize + by).rem_euclid(self.shown.len() as isize) as usize;
        let y = self.shown[self.selected].1;
        let above = if self.selected == 0 { y } else { HEADING };
        let hidden = -f32::from(self.scroll.offset().y);
        let room = self.room(window);
        let next = hidden.clamp((y + ROW + EDGE - room).max(0.), (y - above).max(0.));
        self.scroll.set_offset(point(px(0.), px(-next)));
        cx.notify();
    }

    fn row(&self, at: usize, query: &str, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let (index, y) = self.shown[at];
        let choice = &self.choices[index];
        let keys = match &choice.act {
            Act::Dispatch(action) => {
                Kbd::binding_for_action(action.as_ref(), Some("Workspace"), window)
            }
            _ => None,
        };
        let strong = HighlightStyle {
            font_weight: Some(FontWeight::BOLD),
            ..HighlightStyle::default()
        };
        h_flex()
            .id(at)
            .absolute()
            .top(px(y))
            .left(px(8.))
            .right(px(8.))
            .h(px(ROW))
            .px_2()
            .gap_2p5()
            .cursor_pointer()
            .text_size(px(13.))
            .child(choice.glyph.icon(14.).text_color(ink.muted))
            .child(
                div().max_w(relative(0.72)).truncate().child(
                    StyledText::new(choice.text.clone()).with_highlights(
                        matched(query, &choice.text)
                            .into_iter()
                            .map(|range| (range, strong)),
                    ),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(ink.muted)
                    .child(choice.detail.clone()),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(ink.muted)
                    .child(choice.when.clone()),
            )
            .children(keys)
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.selected != at {
                    this.selected = at;
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    window.prevent_default();
                    this.choose(at, cx);
                }),
            )
            .into_any_element()
    }
}

fn arrange(choices: &[Choice], query: &str, mode: Mode) -> Vec<(Kind, Vec<usize>)> {
    let typed = !query.trim().is_empty();
    let exact = |choice: &Choice| {
        let (text, detail) = (choice.text.to_lowercase(), choice.detail.to_lowercase());
        query
            .split_whitespace()
            .all(|word| text.contains(word) || detail.contains(word))
    };
    let only_exact = choices.iter().any(exact);
    let mut groups = Kind::ALL
        .into_iter()
        .filter_map(|kind| {
            let mut found = choices
                .iter()
                .enumerate()
                .filter(|(_, choice)| choice.kind == kind && (!only_exact || exact(choice)))
                .filter_map(|(index, choice)| {
                    Some((score(query, &choice.text, &choice.detail)?, index))
                })
                .collect::<Vec<_>>();
            found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            let quality = match found.first()?.0 / query.split_whitespace().count().max(1) as i32 {
                101.. => 2,
                51.. => 1,
                _ => 0,
            };
            let found = found.into_iter().map(|(_, index)| index);
            Some((quality, kind, found.collect::<Vec<_>>()))
        })
        .collect::<Vec<_>>();
    groups.sort_by_key(|(quality, ..)| std::cmp::Reverse(*quality));
    let alone = groups.len() == 1;
    groups
        .into_iter()
        .map(|(_, kind, mut found)| {
            found.truncate(match mode {
                Mode::Folders | Mode::Open => ALONE,
                Mode::Everything if !typed => kind.before_typing(),
                Mode::Everything if alone => ALONE,
                Mode::Everything => EACH,
            });
            (kind, found)
        })
        .filter(|(_, found)| !found.is_empty())
        .collect()
}

fn matched(query: &str, text: &str) -> Vec<Range<usize>> {
    let lower = text.to_lowercase();
    if lower.len() != text.len() {
        return Vec::new();
    }
    let mut ranges = query
        .split_whitespace()
        .filter_map(|word| lower.find(word).map(|at| at..at + word.len()))
        .collect::<Vec<_>>();
    ranges.sort_by_key(|range| range.start);
    ranges.dedup_by(|next, last| {
        let joined = next.start <= last.end;
        if joined {
            last.end = last.end.max(next.end);
        }
        joined
    });
    ranges
}

fn score(query: &str, text: &str, detail: &str) -> Option<i32> {
    query
        .split_whitespace()
        .map(|word| {
            word_score(word, text).or_else(|| word_score(word, detail).map(|score| score / 3))
        })
        .sum()
}

fn word_score(word: &str, text: &str) -> Option<i32> {
    let lower = text.to_lowercase();
    if let Some(at) = lower.find(word) {
        let starts = at == 0
            || lower[..at]
                .chars()
                .next_back()
                .is_some_and(|before| !before.is_alphanumeric());
        return Some(100 + if starts { 40 } else { 0 } - (lower.len() as i32 / 8).min(30));
    }
    let mut letters = lower.char_indices();
    let mut gaps = 0;
    let mut last = None;
    for wanted in word.chars() {
        let (at, _) = letters.find(|(_, letter)| *letter == wanted)?;
        gaps += last.map_or(0, |last: usize| (at - last) as i32 - 1);
        last = Some(at);
    }
    (gaps <= word.len() as i32 * 4).then_some(50 - gaps.min(45))
}

impl Render for Palette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let query = self.input.read(cx).value().to_lowercase();
        let picked = self.shown.get(self.selected).copied();
        let rows = (0..self.shown.len())
            .map(|at| self.row(at, &query, window, cx))
            .collect::<Vec<_>>();
        v_flex()
            .w(px(640.))
            .bg(cx.theme().popover)
            .border_1()
            .border_color(ink.outline_strong)
            .rounded(px(12.))
            .shadow_lg()
            .overflow_hidden()
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "up" => this.step(-1, window, cx),
                    "down" => this.step(1, window, cx),
                    "pageup" => this.step(-8, window, cx),
                    "pagedown" => this.step(8, window, cx),
                    "escape" => cx.emit(PaletteEvent::Closed),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(
                div()
                    .px_2()
                    .py_2()
                    .border_b_1()
                    .border_color(ink.outline)
                    .child(
                        Input::new(&self.input)
                            .appearance(false)
                            .text_size(px(15.))
                            .prefix(icon(IconName::Search, 15.).text_color(ink.muted)),
                    ),
            )
            .map(|this| {
                let Some((index, y)) = picked else {
                    return this.child(
                        div()
                            .p_4()
                            .text_size(px(13.))
                            .text_color(ink.muted)
                            .child("Nothing matches"),
                    );
                };
                this.child(
                    div()
                        .id("choices")
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .h(glide("choices-height", self.room(window), true, window, cx))
                        .child(
                            div()
                                .relative()
                                .h(px(self.height))
                                .child(
                                    div()
                                        .absolute()
                                        .left(px(8.))
                                        .right(px(8.))
                                        .top(glide("picked", y, true, window, cx))
                                        .h(px(ROW))
                                        .rounded(px(7.))
                                        .bg(ink.overlay),
                                )
                                .children(self.headings.iter().map(|(kind, y)| {
                                    super::heading(kind.heading(), cx)
                                        .absolute()
                                        .top(px(y + 8.))
                                        .left(px(16.))
                                }))
                                .children(rows),
                        ),
                )
                .child(
                    h_flex()
                        .h(px(32.))
                        .px_4()
                        .justify_between()
                        .border_t_1()
                        .border_color(ink.outline)
                        .text_size(px(11.5))
                        .text_color(ink.muted)
                        .child(match (&self.choices[index].act, self.choices[index].kind) {
                            (Act::Folder(_), kind) => format!(
                                "Enter {}    Ctrl+Enter opens it as a workspace",
                                kind.enter()
                            ),
                            (Act::Open(Open::Workspace(_)), _) => {
                                "Enter opens it as a workspace".to_owned()
                            }
                            (_, kind) => format!("Enter {}", kind.enter()),
                        })
                        .child("Esc closes"),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn whole_words_beat_scattered_letters_and_the_folder_counts_less() {
        let exact = score("login", "Fix the login page", "").unwrap();
        let loose = score("fxlg", "Fix the login page", "").unwrap();
        let folder = score("login", "index.tsx", r"src\login").unwrap();
        assert!(exact > loose && exact > folder && folder > 0);
        assert!(score("login page", "Fix the login page", "").unwrap() > exact);
        assert_eq!(score("zebra", "Fix the login page", ""), None);
        assert_eq!(score("", "anything", ""), Some(0));
    }

    fn choice(kind: Kind, text: &str) -> Choice {
        Choice {
            kind,
            glyph: Glyph::Named(IconName::File),
            text: text.to_owned(),
            detail: String::new(),
            when: String::new(),
            act: Act::ChooseFolder,
        }
    }

    #[test]
    fn results_stay_in_groups_that_only_move_for_a_better_kind_of_match() {
        let choices = [
            choice(Kind::Tab, "a login form"),
            choice(Kind::Action, "Usage"),
            choice(Kind::File, "index of logins"),
            choice(Kind::Folder, "elsewhere"),
        ];
        assert_eq!(
            arrange(&choices, "", Mode::Everything),
            [(Kind::Tab, vec![0]), (Kind::Action, vec![1])]
        );
        let found = arrange(&choices, "login", Mode::Everything);
        assert_eq!(found, [(Kind::Tab, vec![0]), (Kind::File, vec![2])]);
        let found = arrange(&choices, "in", Mode::Everything);
        assert_eq!(found, [(Kind::File, vec![2]), (Kind::Tab, vec![0])]);
        let found = arrange(&choices, "usage", Mode::Everything);
        assert_eq!(found, [(Kind::Action, vec![1])]);
        assert_eq!(
            arrange(&choices[3..], "", Mode::Folders),
            [(Kind::Folder, vec![0])]
        );
    }

    #[test]
    fn matched_letters_are_marked_once() {
        assert_eq!(
            matched("log login fix", "Fix the Login page"),
            [0..3, 8..13]
        );
        assert_eq!(matched("page fix", "Fix the login page"), [0..3, 14..18]);
        assert!(matched("", "anything").is_empty());
        assert!(matched("i", "İstanbul").is_empty());
    }
}
