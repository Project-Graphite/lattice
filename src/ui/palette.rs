use super::desk::Desk;
use super::kinds::{FileIcon, file_icon, folder_icon};
use super::motion::glide;
use super::parts::{quiet, spawn_then};
use super::viewer::GoToLine;
use super::viewer::language::{FileSymbols, ProjectSymbols};
use super::{Hub, Open, agent_icon, ago, icon};
use crate::agents::background::Start;
use crate::agents::{Agent, Origin};
use crate::files;
use crate::finder::{self, Cache, Matcher};
use crate::settings::Shared;
use crate::system::CHOOSE_FOLDER;
use crate::theme::{corner, ink};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, h_flex, kbd::Kbd, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const ROW: f32 = 36.;
const HEADING: f32 = 30.;
const TALLEST: f32 = 430.;
const TALLEST_UPRIGHT: f32 = 760.;
const AROUND: f32 = 190.;
const PINNED: f32 = ROW + 2. * EDGE;
const EDGE: f32 = 6.;
const EACH: usize = 6;
const ALONE: usize = 40;
const FILES_SHOWN: usize = 100;

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Everything,
    Folders,
    Open,
    Files,
    Commands,
}

pub enum Act {
    Dispatch(Box<dyn Action>),
    Open(Open),
    Tab(u64),
    Folder(PathBuf),
    ChooseFolder,
    Type(u64, String),
    Background(Start),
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
            Self::Background(start) => Self::Background(start.clone()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Glyph {
    Named(IconName),
    Agent(Agent),
    File(FileIcon),
}

impl From<IconName> for Glyph {
    fn from(name: IconName) -> Self {
        Self::Named(name)
    }
}

impl Glyph {
    pub fn mark(self, size: f32, colour: Option<Hsla>) -> AnyElement {
        let icon = match self {
            Self::Named(name) => icon(name, size),
            Self::Agent(agent) => agent_icon(Some(agent), size),
            Self::File(file) => return file.mark(size, colour).into_any_element(),
        };
        icon.when_some(colour, |this, colour| this.text_color(colour))
            .into_any_element()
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
    Beside,
    Closed,
}

impl Kind {
    const ALL: [Self; 9] = [
        Self::Tab,
        Self::Workspace,
        Self::Beside,
        Self::Closed,
        Self::Group,
        Self::Session,
        Self::Action,
        Self::File,
        Self::Folder,
    ];

    fn about(self) -> (&'static str, &'static str, usize) {
        match self {
            Self::Tab => ("Open tabs", "goes to the tab", 5),
            Self::Group => ("Groups", "opens all", 9),
            Self::Session => ("Sessions", "opens the session", 5),
            Self::Action => ("Actions", "runs the action", ALONE),
            Self::File => ("Files in folder", "opens the file", 0),
            Self::Folder => ("Folders", "sets the current folder", 0),
            Self::Workspace => ("Layouts", "goes to the layout", 9),
            Self::Beside => ("Other workspaces", "goes to the workspace", 0),
            Self::Closed => ("Closed recently", "reopens the workspace with its tabs", 9),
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
    desk: Entity<Desk>,
    mode: Mode,
    input: Entity<InputState>,
    choices: Vec<Choice>,
    pinned: Option<Choice>,
    open_files: Vec<PathBuf>,
    current: Option<PathBuf>,
    behind: Option<FocusHandle>,
    headings: Vec<(Kind, f32)>,
    shown: Vec<(usize, f32)>,
    height: f32,
    selected: usize,
    scroll: ScrollHandle,
    ranking: Option<Task<()>>,
    entered: bool,
    _subscription: Subscription,
}

pub enum PaletteEvent {
    Chosen(Act),
    Closed,
}

impl EventEmitter<PaletteEvent> for Palette {}

impl Palette {
    pub fn new(
        desk: Entity<Desk>,
        mode: Mode,
        choices: Vec<Choice>,
        open_files: Vec<PathBuf>,
        current: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(match mode {
                Mode::Everything => "Find a tab, session, file or action",
                Mode::Folders => "Find a folder to work in",
                Mode::Open => "Open a folder as a workspace",
                Mode::Files if current.is_some() => {
                    "Open a file by name. > runs a command, @ finds a symbol, : goes to a line"
                }
                Mode::Files => "Open a file by name, or > for commands",
                Mode::Commands => "Run a command",
            })
        });
        let behind = window.focused(cx);
        input.update(cx, |state, cx| state.focus(window, cx));
        let mut this = Self {
            _subscription: cx.subscribe(&input, |this, _, event, cx| match event {
                InputEvent::Change => {
                    if let Some(action) = this.leads_to(cx) {
                        cx.emit(PaletteEvent::Chosen(Act::Dispatch(action)));
                        return;
                    }
                    this.selected = 0;
                    this.scroll.set_offset(Point::default());
                    this.search(cx);
                    this.rank(cx);
                }
                InputEvent::PressEnter { secondary, .. } => {
                    match this.picked().map(|choice| &choice.act) {
                        Some(Act::Folder(folder)) if *secondary => {
                            let open = Act::Open(Open::Workspace(folder.clone()));
                            cx.emit(PaletteEvent::Chosen(open));
                        }
                        _ if this.ranking.is_some() => this.entered = true,
                        _ => this.choose(this.selected, cx),
                    }
                }
                InputEvent::Blur => cx.emit(PaletteEvent::Closed),
                InputEvent::Focus => {}
            }),
            hub: desk.read(cx).hub.clone(),
            desk,
            mode,
            input,
            choices,
            pinned: None,
            open_files,
            current,
            behind,
            headings: Vec::new(),
            shown: Vec::new(),
            height: 0.,
            selected: 0,
            scroll: ScrollHandle::new(),
            ranking: None,
            entered: false,
        };
        this.collect(cx);
        this.search(cx);
        this
    }

    fn leads_to(&self, cx: &App) -> Option<Box<dyn Action>> {
        if self.mode != Mode::Files || self.current.is_none() {
            return None;
        }
        match self.input.read(cx).value().as_ref() {
            "@" => Some(Box::new(FileSymbols)),
            "#" => Some(Box::new(ProjectSymbols)),
            ":" => Some(Box::new(GoToLine)),
            _ => None,
        }
    }

    fn collect(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let desk = self.desk.read(cx);
        let used = |choice: &Choice| {
            hub.state
                .recent_commands
                .iter()
                .position(|name| choice.kind == Kind::Action && *name == choice.text)
        };
        for choice in &mut self.choices {
            if used(choice).is_some() {
                choice.when = "recent".to_owned();
            }
        }
        self.choices
            .sort_by_key(|choice| used(choice).unwrap_or(usize::MAX));
        match self.mode {
            Mode::Commands => return,
            Mode::Files => return self.read_files(cx),
            _ => {}
        }
        if self.mode == Mode::Everything && hub.on("groups") {
            self.choices.extend(desk.groups(hub).map(|group| {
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
                    act: Act::Open(Open::Group(group.id)),
                }
            }));
            let sight = desk.sight(hub).of(Shared::Search);
            let sessions = hub
                .index
                .sessions
                .iter()
                .filter(|session| session.origin != Origin::Headless)
                .filter(|session| sight.has(&session.id, session.cwd.as_deref()));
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
        let folders = if opening {
            hub.folders()
        } else {
            desk.known_folders(cx)
        };
        self.choices
            .extend(folders.into_iter().map(|folder| Choice {
                kind: Kind::Folder,
                glyph: Glyph::File(folder_icon(&folder, false)),
                text: files::name(&folder),
                detail: hub.beside(&folder),
                when: String::new(),
                act: if opening {
                    Act::Open(Open::Workspace(folder))
                } else {
                    Act::Folder(folder)
                },
            }));
        if matches!(self.mode, Mode::Folders | Mode::Open) {
            self.pinned = Some(Choice {
                kind: Kind::Folder,
                glyph: Glyph::Named(IconName::FolderPlus),
                text: CHOOSE_FOLDER.to_owned(),
                detail: String::new(),
                when: String::new(),
                act: if opening {
                    Act::Dispatch(Box::new(super::workspace::ChooseWorkspaceFolder))
                } else {
                    Act::ChooseFolder
                },
            });
        } else {
            self.read_files(cx);
        }
    }

    fn read_files(&mut self, cx: &mut Context<Self>) {
        let roots = self.desk.read(cx).roots(cx);
        for root in roots {
            let listing = root.clone();
            let reading = cx.background_spawn(async move { finder::files(&listing) });
            cx.spawn(async move |this, cx| {
                let found = Arc::new(reading.await);
                cx.update(|cx| cx.default_global::<Cache>().0.insert(root, found));
                this.update(cx, |this, cx| this.rank(cx)).ok();
            })
            .detach();
        }
        self.rank(cx);
    }

    fn rank(&mut self, cx: &mut Context<Self>) {
        if matches!(self.mode, Mode::Folders | Mode::Open) {
            return;
        }
        let query = self.input.read(cx).value().to_string();
        let (name, position) = finder::split_position(&query);
        let commands = self.mode == Mode::Commands || query.starts_with('>');
        let name = name.to_owned();
        let hub = self.hub.read(cx);
        let cache = cx.try_global::<Cache>();
        let roots = self
            .desk
            .read(cx)
            .roots(cx)
            .into_iter()
            .filter_map(|root| {
                let files = cache?.0.get(&root)?.clone();
                Some((root, files))
            })
            .collect::<Vec<_>>();
        let mut used = hub.state.recent_files.iter().collect::<Vec<_>>();
        if name.is_empty()
            && used
                .first()
                .is_some_and(|&first| Some(first) == self.current.as_ref())
        {
            used.rotate_left(1);
        }
        let recent = used
            .into_iter()
            .filter_map(|path| {
                roots
                    .iter()
                    .enumerate()
                    .find_map(|(at, (root, _))| Some((at, finder::relative(root, path)?)))
            })
            .collect::<Vec<_>>();
        if commands || self.mode == Mode::Everything && name.is_empty() {
            self.ranking = None;
            self.list(Vec::new(), cx);
            return;
        }
        let limit = match self.mode {
            Mode::Files => FILES_SHOWN,
            _ => ALONE,
        };
        let skipped = match self.mode {
            Mode::Files => Vec::new(),
            _ => self.open_files.clone(),
        };
        let ranking = async move {
            let lists = roots
                .iter()
                .map(|(_, files)| files.as_slice())
                .collect::<Vec<_>>();
            finder::rank(&lists, &name, &recent, limit)
                .into_iter()
                .filter_map(|found| {
                    let root = &roots[found.root].0;
                    let path = root.join(found.path.replace('/', std::path::MAIN_SEPARATOR_STR));
                    if skipped.contains(&path) || !path.is_file() {
                        return None;
                    }
                    let (folder, name) = found.path.rsplit_once('/').unwrap_or(("", found.path));
                    let mut detail = folder.replace('/', std::path::MAIN_SEPARATOR_STR);
                    if roots.len() > 1 {
                        detail = format!("{}  {detail}", files::name(root));
                    }
                    let open = match position {
                        Some((line, column)) => Open::FileAt { path, line, column },
                        None => Open::File(path),
                    };
                    Some(Choice {
                        kind: Kind::File,
                        glyph: Glyph::File(file_icon(Path::new(found.path))),
                        text: name.to_owned(),
                        detail,
                        when: if found.recent { "recent" } else { "" }.to_owned(),
                        act: Act::Open(open),
                    })
                })
                .collect::<Vec<_>>()
        };
        self.ranking = Some(spawn_then(cx, ranking, |this, found, cx| {
            this.ranking = None;
            this.list(found, cx);
            if std::mem::take(&mut this.entered) {
                this.choose(this.selected, cx);
            }
        }));
    }

    fn list(&mut self, files: Vec<Choice>, cx: &mut Context<Self>) {
        self.choices.retain(|choice| choice.kind != Kind::File);
        self.choices.extend(files);
        self.search(cx);
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let typed = self.input.read(cx).value().to_lowercase();
        let query = match self.mode {
            Mode::Folders => typed.as_str(),
            _ => finder::split_position(&typed).0,
        };
        self.headings.clear();
        self.shown.clear();
        let mut y = EDGE;
        for (kind, found) in arrange(&self.choices, query, self.mode) {
            if matches!(self.mode, Mode::Everything | Mode::Open) {
                self.headings.push((kind, y));
                y += HEADING;
            }
            for index in found {
                self.shown.push((index, y));
                y += ROW;
            }
        }
        self.height = y + EDGE;
        self.selected = self.selected.min(self.count().saturating_sub(1));
        cx.notify();
    }

    fn count(&self) -> usize {
        self.shown.len() + usize::from(self.pinned.is_some())
    }

    fn choice(&self, at: usize) -> Option<&Choice> {
        match self.shown.get(at) {
            Some((index, _)) => self.choices.get(*index),
            None => self.pinned.as_ref().filter(|_| at == self.shown.len()),
        }
    }

    fn picked(&self) -> Option<&Choice> {
        self.choice(self.selected)
    }

    fn choose(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some(choice) = self.choice(at).cloned() {
            if choice.kind == Kind::Action {
                let name = choice.text.clone();
                self.hub.update(cx, |hub, cx| hub.used_command(name, cx));
            }
            cx.emit(PaletteEvent::Chosen(choice.act));
        }
    }

    fn room(&self, window: &Window, cx: &App) -> f32 {
        let pinned = self.pinned.as_ref().map_or(0., |_| PINNED);
        self.height
            .min(if self.hub.read(cx).is_tall(window) {
                TALLEST_UPRIGHT
            } else {
                TALLEST
            })
            .min(f32::from(window.viewport_size().height) - AROUND - pinned)
    }

    fn step(&mut self, by: isize, window: &Window, cx: &mut Context<Self>) {
        if self.count() == 0 {
            return;
        }
        self.selected = (self.selected as isize + by).rem_euclid(self.count() as isize) as usize;
        cx.notify();
        let Some(&(_, y)) = self.shown.get(self.selected) else {
            return;
        };
        let above = if self.selected == 0 { y } else { HEADING };
        let hidden = -f32::from(self.scroll.offset().y);
        let room = self.room(window, cx);
        let next = hidden.clamp((y + ROW + EDGE - room).max(0.), (y - above).max(0.));
        self.scroll.set_offset(point(px(0.), px(-next)));
    }

    fn row(
        &self,
        at: usize,
        choice: &Choice,
        query: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ink = ink(cx);
        let keys = match &choice.act {
            Act::Dispatch(action) => self
                .behind
                .as_ref()
                .and_then(|behind| Kbd::binding_for_action_in(action.as_ref(), behind, window))
                .or_else(|| Kbd::binding_for_action(action.as_ref(), Some("Workspace"), window)),
            _ => None,
        };
        let query = query.trim_start_matches('>');
        let found = match choice.kind {
            Kind::File => fuzzy(query, &choice.text),
            _ => matched(query, &choice.text),
        };
        let found = if found.is_empty() && choice.kind == Kind::Action {
            fuzzy(query, &choice.text)
        } else {
            found
        };
        let strong = HighlightStyle {
            font_weight: Some(FontWeight::BOLD),
            ..HighlightStyle::default()
        };
        h_flex()
            .id(at)
            .h(px(ROW))
            .px_2()
            .gap_2p5()
            .cursor_pointer()
            .text_size(px(13.))
            .child(choice.glyph.mark(14., Some(ink.muted)))
            .child(
                div().max_w(relative(0.72)).truncate().child(
                    StyledText::new(choice.text.clone())
                        .with_highlights(found.into_iter().map(|range| (range, strong))),
                ),
            )
            .child(
                quiet(12., choice.detail.clone(), cx)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .child(quiet(12., choice.when.clone(), cx))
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
    }
}

fn arrange(choices: &[Choice], query: &str, mode: Mode) -> Vec<(Kind, Vec<usize>)> {
    let commands = match mode {
        Mode::Commands => Some(query.trim_start_matches('>')),
        Mode::Files | Mode::Everything => query.strip_prefix('>'),
        Mode::Folders | Mode::Open => None,
    };
    if commands.is_some() || mode == Mode::Files {
        let (kind, query) = match commands {
            Some(rest) => (Kind::Action, rest.trim()),
            None => (Kind::File, ""),
        };
        let mut found = choices
            .iter()
            .enumerate()
            .filter(|(_, choice)| choice.kind == kind)
            .filter_map(|(index, choice)| Some((score(query, &choice.text, "")?, index)))
            .collect::<Vec<_>>();
        found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let found = found
            .into_iter()
            .map(|(_, index)| index)
            .collect::<Vec<_>>();
        return vec![(kind, found)];
    }
    let typed = !query.trim().is_empty();
    let exact = |choice: &Choice| {
        let (text, detail) = (choice.text.to_lowercase(), choice.detail.to_lowercase());
        query
            .split_whitespace()
            .all(|word| text.contains(word) || detail.contains(word))
    };
    let only_exact = choices.iter().any(exact);
    let exact_action = choices
        .iter()
        .any(|choice| choice.kind == Kind::Action && exact(choice));
    let mut groups = Kind::ALL
        .into_iter()
        .filter_map(|kind| {
            let only_exact = if kind == Kind::Action {
                exact_action
            } else {
                only_exact
            };
            let mut found = choices
                .iter()
                .enumerate()
                .filter(|(_, choice)| choice.kind == kind && (!only_exact || exact(choice)))
                .filter_map(|(index, choice)| {
                    let score = score(query, &choice.text, &choice.detail);
                    match kind {
                        Kind::File => Some((score.unwrap_or_default(), index)),
                        _ => Some((score?, index)),
                    }
                })
                .collect::<Vec<_>>();
            if kind != Kind::File {
                found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            }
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
            let (.., before_typing) = kind.about();
            found.truncate(match mode {
                Mode::Folders | Mode::Open => ALONE,
                Mode::Files | Mode::Commands => usize::MAX,
                Mode::Everything if !typed => before_typing,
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

fn fuzzy(query: &str, text: &str) -> Vec<Range<usize>> {
    let mut matcher = Matcher::default();
    let mut found = finder::words(query)
        .iter()
        .flat_map(|word| matcher.positions(word, text))
        .filter_map(|at| {
            let (start, letter) = text.char_indices().nth(at)?;
            Some(start..start + letter.len_utf8())
        })
        .collect::<Vec<_>>();
    found.sort_by_key(|range| range.start);
    found.dedup();
    found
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
    let mut starts = lower
        .split(|letter: char| !letter.is_alphanumeric())
        .filter_map(|part| part.chars().next());
    if word.chars().count() > 1
        && word
            .chars()
            .all(|wanted| starts.any(|first| first == wanted))
    {
        return Some(60);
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
        let typed = self.input.read(cx).value().to_lowercase();
        let query = finder::split_position(&typed).0;
        let rows = self
            .shown
            .iter()
            .enumerate()
            .map(|(at, &(index, y))| {
                self.row(at, &self.choices[index], query, window, cx)
                    .absolute()
                    .top(px(y))
                    .left(px(8.))
                    .right(px(8.))
            })
            .collect::<Vec<_>>();
        let last = self.shown.len();
        let is_pinned = self.selected == last;
        let pinned = self.pinned.as_ref().map(|choice| {
            div()
                .px(px(8.))
                .py(px(EDGE))
                .border_t_1()
                .border_color(ink.outline)
                .child(
                    self.row(last, choice, "", window, cx)
                        .rounded(corner(7.))
                        .when(is_pinned, |this| this.bg(ink.overlay)),
                )
        });
        v_flex()
            .w(px(640.))
            .bg(cx.theme().popover)
            .border_1()
            .border_color(ink.outline_strong)
            .rounded(corner(12.))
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
                if self.shown.is_empty() {
                    let words = if self.ranking.is_some() {
                        "Reading files…"
                    } else if typed.is_empty() && self.pinned.is_some() {
                        "No folders yet"
                    } else {
                        "Nothing matches"
                    };
                    return this.child(quiet(13., words, cx).p_4());
                }
                let picked = self.shown.get(self.selected).map(|(_, y)| *y);
                let room = self.room(window, cx);
                let more = self.height + f32::from(self.scroll.offset().y) - room > EDGE;
                let behind = cx.theme().popover;
                this.child(
                    div()
                        .relative()
                        .child(
                            div()
                                .id("choices")
                                .overflow_y_scroll()
                                .track_scroll(&self.scroll)
                                .h(glide("choices-height", room, true, window, cx))
                                .child(
                                    div()
                                        .relative()
                                        .h(px(self.height))
                                        .children(picked.map(|y| {
                                            div()
                                                .absolute()
                                                .left(px(8.))
                                                .right(px(8.))
                                                .top(glide("picked", y, true, window, cx))
                                                .h(px(ROW))
                                                .rounded(corner(7.))
                                                .bg(ink.overlay)
                                        }))
                                        .children(self.headings.iter().map(|(kind, y)| {
                                            super::heading(kind.about().0, cx)
                                                .absolute()
                                                .top(px(y + 8.))
                                                .left(px(16.))
                                        }))
                                        .children(rows),
                                ),
                        )
                        .when(more, |this| {
                            this.child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .right_0()
                                    .bottom_0()
                                    .h(px(ROW))
                                    .bg(linear_gradient(
                                        0.,
                                        linear_color_stop(behind, 0.),
                                        linear_color_stop(behind.opacity(0.), 1.),
                                    )),
                            )
                        }),
                )
            })
            .children(pinned)
            .children(self.picked().map(|choice| {
                let (_, enter, _) = choice.kind.about();
                h_flex()
                    .h(px(32.))
                    .px_4()
                    .justify_between()
                    .border_t_1()
                    .border_color(ink.outline)
                    .text_size(px(11.5))
                    .text_color(ink.muted)
                    .child(match &choice.act {
                        _ if is_pinned => "Enter opens the folder window".to_owned(),
                        Act::Folder(_) => {
                            format!("Enter {enter}    Ctrl+Enter opens it as a workspace")
                        }
                        Act::Open(Open::Workspace(_)) => "Enter opens it as a workspace".to_owned(),
                        _ => format!("Enter {enter}"),
                    })
                    .child("Esc closes")
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::session::tests::Told;
    use crate::ui::workspace::ChooseWorkspaceFolder;
    use gpui_kit::TestAppContext;
    use std::cell::Cell;
    use std::prelude::v1::test;
    use std::rc::Rc;

    fn with_folders(told: &mut Told, mode: Mode) -> (Entity<Palette>, Rc<Cell<usize>>) {
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, _| {
            let home = hub.paths.home.clone();
            let folders = (0..60).map(|at| home.join(format!("orchard-{at}")));
            hub.settings.folders = folders.collect();
        });
        let asked = Rc::new(Cell::new(0));
        let palette = told.cx.update(|window, cx| {
            let desk = cx.new(|_| Desk::new(hub));
            let palette =
                cx.new(|cx| Palette::new(desk, mode, Vec::new(), Vec::new(), None, window, cx));
            let asked = asked.clone();
            cx.subscribe(&palette, move |_, event, _| {
                let asks = match event {
                    PaletteEvent::Chosen(Act::ChooseFolder) => mode == Mode::Folders,
                    PaletteEvent::Chosen(Act::Dispatch(action)) => {
                        mode == Mode::Open && action.partial_eq(&ChooseWorkspaceFolder)
                    }
                    _ => false,
                };
                asked.set(asked.get() + usize::from(asks));
            })
            .detach();
            palette
        });
        told.show(&palette);
        (palette, asked)
    }

    fn is_on_the_pinned_row(told: &mut Told, palette: &Entity<Palette>) -> bool {
        palette.read_with(told.cx, |palette, _| {
            palette.selected == palette.shown.len() && palette.picked().is_some()
        })
    }

    fn click_the_pinned_row(told: &mut Told, palette: &Entity<Palette>) {
        let at = (0..100)
            .map(|step| point(px(200.), px(step as f32 * 8.)))
            .find(|&at| {
                palette.update(told.cx, |palette, _| palette.selected = usize::MAX);
                told.cx.simulate_mouse_move(at, None, Modifiers::none());
                is_on_the_pinned_row(told, palette)
            });
        told.cx
            .simulate_click(at.expect("the row is in view"), Modifiers::none());
    }

    #[gpui_kit::test]
    fn a_folder_of_the_pc_can_be_chosen_below_any_number_of_folders(cx: &mut TestAppContext) {
        let mut told = Told::new("pinned-folder", cx);
        for mode in [Mode::Folders, Mode::Open] {
            let (palette, asked) = with_folders(&mut told, mode);
            palette.read_with(told.cx, |palette, _| {
                assert_eq!((palette.shown.len(), palette.selected), (ALONE, 0));
            });
            click_the_pinned_row(&mut told, &palette);
            assert_eq!(asked.get(), 1);
            palette.update(told.cx, |palette, _| palette.selected = 0);
            told.cx.simulate_keystrokes("up");
            assert!(is_on_the_pinned_row(&mut told, &palette));
            told.cx.simulate_keystrokes("down");
            assert!(!is_on_the_pinned_row(&mut told, &palette));
            for _ in 0..ALONE {
                told.cx.simulate_keystrokes("down");
            }
            assert!(is_on_the_pinned_row(&mut told, &palette));
            told.cx.simulate_keystrokes("enter");
            assert_eq!(asked.get(), 2);
        }
        told.end();
    }

    #[gpui_kit::test]
    fn a_folder_of_the_pc_can_be_chosen_when_nothing_matches(cx: &mut TestAppContext) {
        let mut told = Told::new("pinned-unmatched", cx);
        for mode in [Mode::Folders, Mode::Open] {
            let (palette, asked) = with_folders(&mut told, mode);
            told.cx.simulate_input("zqxj");
            palette.read_with(told.cx, |palette, cx| {
                assert_eq!(palette.input.read(cx).value(), "zqxj");
                assert!(palette.shown.is_empty());
            });
            assert!(is_on_the_pinned_row(&mut told, &palette));
            told.cx.simulate_keystrokes("down enter");
            assert_eq!(asked.get(), 1);
            click_the_pinned_row(&mut told, &palette);
            assert_eq!(asked.get(), 2);
        }
        told.end();
    }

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

    #[test]
    fn commands_are_found_by_an_arrow_or_their_first_letters() {
        let choices = [
            choice(Kind::Session, "often opened"),
            choice(Kind::Action, "Open a file by name"),
            choice(Kind::Action, "Zoom out"),
        ];
        let commands = [(Kind::Action, vec![1])];
        for mode in [Mode::Everything, Mode::Files, Mode::Commands] {
            assert_eq!(arrange(&choices, ">file", mode), commands);
        }
        assert_eq!(arrange(&choices, "ofn", Mode::Commands), commands);
        assert_eq!(
            arrange(&choices, "", Mode::Commands),
            [(Kind::Action, vec![1, 2])]
        );
        let found = arrange(&choices, "oo", Mode::Everything);
        assert_eq!(found, [(Kind::Action, vec![2])]);
        let found = arrange(&choices, "of", Mode::Everything);
        assert_eq!(found, [(Kind::Session, vec![0]), (Kind::Action, vec![1])]);
    }
}
