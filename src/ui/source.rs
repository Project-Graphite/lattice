mod combining;
mod graph;
pub mod manage;
mod nearby;
mod picker;
mod pulls;
mod writing;

use super::desk::{Desk, DeskEvent};
use super::kinds::file_icon;
use super::parts::{
    HubExt, Pressed, chevron, confirm, follow_width, one_line, quiet, spawn_then, spawn_then_in,
    tinted, tip,
};
use super::{Hub, HubEvent, Open, empty, heading, icon, panel_header, row, tool};
use crate::git::{self, Change, FileChange, Repository, graph::Row};
use crate::system::BIN;
use crate::theme::{corner, ink, mono};
use crate::ui::parts::{grows, small_button};
use crate::ui::scroll::Scrolls;
use crate::watch::{self, Watch};
use crate::wsl;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::{Disableable, ElementExt, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::Cell;
use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use writing::Writer;

const ROW: Pixels = px(26.);
const BROAD: Pixels = px(680.);
const EVERY: Duration = Duration::from_secs(5);
const AT_LATEST: Duration = Duration::from_secs(60);
const DETACHED: &str = "(detached)";

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Section {
    Staged,
    Changes,
    Pull,
    Stashes,
    Worktrees,
    Open,
    Commits,
}

impl Section {
    fn name(self) -> &'static str {
        match self {
            Self::Staged => "Staged",
            Self::Changes => "Changes",
            Self::Pull => "Pull request",
            Self::Open => "Open pull requests",
            Self::Stashes => "Stashes",
            Self::Worktrees => "Worktrees",
            Self::Commits => "Recent commits",
        }
    }
}

#[derive(Clone, PartialEq)]
enum Line {
    Header(Section, usize),
    File(FileChange, bool),
    Stash(usize),
    Worktree(usize),
    Commit(usize),
    Pull,
    Review,
    Check(usize),
    NewPull,
    PullNote,
    Listed(usize),
}

pub struct SourcePanel {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    window: AnyWindowHandle,
    folder: Option<PathBuf>,
    own: Option<PathBuf>,
    nearby: nearby::Nearby,
    root: Option<PathBuf>,
    repository: Option<Repository>,
    problem: Option<String>,
    message: Entity<TextareaState>,
    known_message: SharedString,
    writer: Entity<Writer>,
    lines: Vec<Line>,
    graph: Vec<Row>,
    lanes: usize,
    folded: HashSet<Section>,
    selected: Option<usize>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    list_at: Rc<Cell<Point<Pixels>>>,
    is_broad: Rc<Cell<bool>>,
    under_branch: Rc<Cell<Point<Pixels>>>,
    pulls: pulls::Pulls,
    busy: Option<&'static str>,
    is_hidden: bool,
    again: bool,
    fetched: Option<(PathBuf, Instant)>,
    _reading: Option<Task<()>>,
    _working: Option<Task<()>>,
    _watching: Option<Task<()>>,
    _subscriptions: [Subscription; 3],
}

pub enum SourceEvent {
    Menu(Point<Pixels>, Entity<PopupMenu>),
}

fn has_moved(
    root: Option<&Path>,
    folders: &[PathBuf],
    watches: &mut Vec<(PathBuf, Watch)>,
) -> bool {
    let root = root.filter(|root| wsl::split(root).is_none());
    let git = root.map(git::combine::folders);
    let folders = folders.iter().chain(git.iter().flatten());
    let mut outer = Vec::<&PathBuf>::new();
    for folder in folders.clone() {
        let is_inside = |other: &PathBuf| folder != other && folder.starts_with(other);
        if !folders.clone().any(is_inside) && !outer.contains(&folder) {
            outer.push(folder);
        }
    }
    watches.retain(|(folder, _)| outer.contains(&folder));
    let mut moved = git.as_ref().is_some_and(Vec::is_empty);
    for (_, watch) in &*watches {
        moved |= watch.has_changed();
    }
    for folder in outer {
        if watches.iter().all(|(known, _)| known != folder) {
            moved = true;
            watches.push((folder.clone(), watch::folder(folder)));
        }
    }
    moved
}

impl EventEmitter<SourceEvent> for SourcePanel {}

impl SourcePanel {
    pub fn new(desk: Entity<Desk>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = desk.read(cx).hub.clone();
        let message = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Commit message (Ctrl+Enter commits)")
                .auto_grow(2, 8)
        });
        let mut this = Self {
            _subscriptions: [
                cx.subscribe_in(&message, window, |this, _, event, window, cx| match event {
                    InputEvent::PressEnter {
                        secondary: true, ..
                    } => this.commit(window, cx),
                    InputEvent::Change => this.keep_message(cx),
                    InputEvent::Blur => this.follow_message(window, cx),
                    _ => {}
                }),
                cx.subscribe_in(&hub, window, |this, _, event, window, cx| match event {
                    HubEvent::Customised => this.show_folder(window, cx),
                    HubEvent::Staged => this.refresh(cx),
                    HubEvent::MessageKept(root) if this.root.as_ref() == Some(root) => {
                        this.follow_message(window, cx);
                    }
                    _ => {}
                }),
                cx.subscribe_in(&desk, window, |this, _, event, window, cx| {
                    if matches!(event, DeskEvent::FolderChanged) {
                        this.show_folder(window, cx);
                    }
                }),
            ],
            writer: cx.new(|_| Writer::new(hub.clone())),
            hub,
            desk,
            window: window.window_handle(),
            folder: None,
            own: None,
            nearby: nearby::Nearby::default(),
            root: None,
            repository: None,
            problem: None,
            message,
            known_message: SharedString::default(),
            lines: Vec::new(),
            graph: Vec::new(),
            lanes: 0,
            folded: HashSet::new(),
            selected: None,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            list_at: Rc::default(),
            is_broad: Rc::default(),
            under_branch: Rc::default(),
            pulls: pulls::Pulls::default(),
            busy: None,
            is_hidden: false,
            again: false,
            fetched: None,
            _reading: None,
            _working: None,
            _watching: None,
        };
        this.show_folder(window, cx);
        this
    }

    fn show_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let folder = self.desk.read(cx).folder.clone();
        let folder = folder.filter(|_| hub.on("git"));
        let own = folder.as_deref().and_then(git::root);
        let moved = own.is_none() && folder != self.folder;
        self.folder = folder;
        if moved || own != self.own {
            self.own = own.clone();
            self.nearby = nearby::Nearby::default();
            self.show(own, window, cx);
        }
        if self._watching.is_some() {
            self.look_again(cx);
        }
    }

    fn keep_message(&mut self, cx: &mut Context<Self>) {
        self.known_message = self.message.read(cx).value();
        if let Some(root) = &self.root {
            let typed = &self.known_message;
            self.hub
                .update(cx, |hub, cx| hub.keep_commit_message(root, typed, cx));
        }
    }

    fn put_message(&mut self, text: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.known_message = text.clone();
        self.message
            .update(cx, |state, cx| state.set_value(text, window, cx));
    }

    fn kept_message(&self, cx: &App) -> SharedString {
        let messages = &self.hub.read(cx).state.commit_messages;
        let kept = self.root.as_ref().and_then(|root| messages.get(root));
        kept.cloned().unwrap_or_default().into()
    }

    fn follow_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let message = self.message.read(cx);
        let is_typed_in = window.is_window_active() && message.focus_handle(cx).is_focused(window);
        let kept = self.kept_message(cx);
        if !is_typed_in && message.value() == self.known_message && kept != self.known_message {
            self.put_message(kept, window, cx);
        }
    }

    fn show(&mut self, root: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        self.writer.update(cx, |writer, _| writer.stop());
        if self.message.read(cx).value() != self.known_message {
            self.keep_message(cx);
        }
        self.root = root;
        self.put_message(self.kept_message(cx), window, cx);
        self.repository = None;
        self.selected = None;
        self.again = false;
        self._reading = None;
        self.pulls = pulls::Pulls::default();
        self.lines.clear();
        self.refresh(cx);
    }

    pub fn set_watching(&mut self, watching: bool, cx: &mut Context<Self>) {
        if watching == self._watching.is_some() {
            return;
        }
        self._watching = watching.then(|| {
            cx.spawn(async move |this, cx| {
                let mut watches = Vec::new();
                let mut moved = None::<Instant>;
                let (mut is_unread, mut is_unseen) = (true, true);
                while let Ok((root, folders)) = this.update(cx, |this, cx| {
                    let mut folders = this.desk.read(cx).here();
                    folders.extend(this.folder.iter().chain(&this.root).cloned());
                    (this.root.clone(), folders)
                }) {
                    let looking = cx.background_spawn(async move {
                        let has_moved = has_moved(root.as_deref(), &folders, &mut watches);
                        (watches, has_moved)
                    });
                    let has_moved;
                    (watches, has_moved) = looking.await;
                    this.update(cx, |this, cx| {
                        if has_moved || moved.is_none_or(|at| at.elapsed() >= AT_LATEST) {
                            moved = Some(Instant::now());
                            (is_unread, is_unseen) = (true, true);
                        }
                        is_unseen = is_unseen && !this.look_around(cx);
                        if is_unread && this._reading.is_none() {
                            is_unread = false;
                            this.refresh(cx);
                        }
                        this.fetch_by_itself(cx);
                    })
                    .ok();
                    cx.background_executor().timer(EVERY).await;
                }
            })
        });
    }

    pub fn hide(&mut self, is_hidden: bool, cx: &mut Context<Self>) {
        let was_hidden = std::mem::replace(&mut self.is_hidden, is_hidden);
        if was_hidden && !is_hidden && self._watching.is_none() {
            self.refresh(cx);
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            cx.notify();
            return;
        };
        if self.root != self.own {
            self.look_around(cx);
        }
        if self._reading.is_some() {
            self.again = true;
            return;
        }
        let known = self.repository.clone().filter(|_| self.is_hidden);
        let is_brief = known.is_some();
        let reading = async move {
            match known {
                Some(known) => git::status(&root).map(|status| Repository { status, ..known }),
                None => git::repository(&root),
            }
        };
        self._reading = Some(spawn_then(cx, reading, move |this, found, cx| {
            this._reading = None;
            match found {
                Ok(repository) => {
                    if this.problem.take().is_some() {
                        cx.notify();
                    }
                    if this.repository.as_ref() != Some(&repository) {
                        this.arrange(&repository);
                        this.repository = Some(repository);
                        cx.notify();
                    }
                    if this._watching.is_some() {
                        this.read_pulls(false, cx);
                    }
                }
                Err(problem) => {
                    this.problem = Some(problem);
                    cx.notify();
                }
            }
            if std::mem::take(&mut this.again) || is_brief && !this.is_hidden {
                this.refresh(cx);
            }
        }));
    }

    fn arrange(&mut self, repository: &Repository) {
        let chosen = self.selected.and_then(|at| self.lines.get(at).cloned());
        self.lines.clear();
        self.graph = git::graph::rows(
            repository
                .commits
                .iter()
                .map(|commit| (commit.hash.as_str(), commit.parents.as_slice())),
        );
        self.lanes = self.graph.iter().map(Row::width).max().unwrap_or_default();
        let status = &repository.status;
        for (files, section) in [
            (&status.staged, Section::Staged),
            (&status.unstaged, Section::Changes),
        ] {
            let staged = section == Section::Staged;
            if !files.is_empty() {
                self.lines.push(Line::Header(section, files.len()));
                if !self.folded.contains(&section) {
                    self.lines
                        .extend(files.iter().map(|file| Line::File(file.clone(), staged)));
                }
            }
        }
        let [current, open] = self.pull_lines(repository);
        self.section(Section::Pull, current);
        let worktrees = if repository.commits.is_empty() {
            0
        } else {
            repository.worktrees.len()
        };
        let lines = |count, make: fn(usize) -> Line| (0..count).map(make).collect();
        self.section(
            Section::Stashes,
            lines(repository.stashes.len(), Line::Stash),
        );
        self.section(Section::Worktrees, lines(worktrees, Line::Worktree));
        self.section(Section::Open, open);
        self.section(
            Section::Commits,
            lines(repository.commits.len(), Line::Commit),
        );
        self.selected = chosen.and_then(|chosen| self.lines.iter().position(|l| *l == chosen));
    }

    fn section(&mut self, section: Section, lines: Vec<Line>) {
        if lines.is_empty() {
            return;
        }
        let count = match section {
            Section::Pull | Section::Open => self.pull_count(section, &lines),
            _ => lines.len(),
        };
        self.lines.push(Line::Header(section, count));
        if !self.folded.contains(&section) {
            self.lines.extend(lines);
        }
    }

    fn fold(&mut self, section: Section, cx: &mut Context<Self>) {
        if !self.folded.remove(&section) {
            self.folded.insert(section);
        }
        if let Some(repository) = self.repository.clone() {
            self.arrange(&repository);
        }
        cx.notify();
    }

    fn work(
        &mut self,
        doing: &'static str,
        done: &'static str,
        job: impl FnOnce(PathBuf) -> Result<(), String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if let Some(root) = self.root.clone() {
            self.work_at(root, doing, done, job, cx);
        }
    }

    fn attempt<T: Send + 'static>(
        &mut self,
        root: PathBuf,
        doing: &'static str,
        job: impl FnOnce(PathBuf) -> Result<T, String> + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(doing);
        cx.notify();
        let at = root.clone();
        let working = async move { job(root) };
        self._working = Some(spawn_then_in(
            window,
            cx,
            working,
            move |this, result, window, cx| {
                this.busy = None;
                match result {
                    Ok(done) => then(this, done, window, cx),
                    Err(error) => this.hub.fail(error, cx),
                }
                this.read_again(&at, cx);
                cx.notify();
            },
        ));
    }

    fn work_at(
        &mut self,
        root: PathBuf,
        doing: &'static str,
        done: &'static str,
        job: impl FnOnce(PathBuf) -> Result<(), String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(doing);
        cx.notify();
        let at = root.clone();
        let working = async move { job(root) };
        self._working = Some(spawn_then(cx, working, move |this, result, cx| {
            this.busy = None;
            match result {
                Ok(()) if done.is_empty() => {}
                Ok(()) => this.hub.say(done, cx),
                Err(error) => this.hub.fail(error, cx),
            }
            this.read_again(&at, cx);
            cx.notify();
        }));
    }

    fn stage(&mut self, files: Vec<FileChange>, staged: bool, cx: &mut Context<Self>) {
        self.work(
            "Staging",
            "",
            move |root| {
                if staged {
                    git::unstage_files(&root, &files)
                } else {
                    git::stage_files(&root, &files)
                }
            },
            cx,
        );
    }

    fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let message = self.message.read(cx).value().trim().to_owned();
        let (Some(root), Some(repository)) = (self.root.clone(), &self.repository) else {
            return;
        };
        let status = &repository.status;
        if message.is_empty() || status.staged.is_empty() && status.unstaged.is_empty() {
            return;
        }
        let all = status.staged.is_empty().then(|| status.unstaged.clone());
        self.record(
            root,
            message,
            ("Committing", "Committed"),
            move |root, message| {
                if let Some(files) = all {
                    git::stage_files(root, &files)?;
                }
                git::commit(root, message)
            },
            window,
            cx,
        );
    }

    fn write_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let message = self.message.clone();
        let started = message.read(cx).value();
        self.writer.update(cx, |writer, cx| {
            writer.write(
                move || git::brief::commit(&root, &started),
                move |text, window, cx| {
                    message.update(cx, |state, cx| {
                        state.set_disabled(false, cx);
                        state.replace_all(text.to_owned(), window, cx);
                        state.focus(window, cx);
                    });
                },
                window,
                cx,
            );
        });
    }

    fn branch_menu(&self, window: &mut Window, cx: &mut Context<Self>) -> Entity<PopupMenu> {
        let this = cx.entity();
        let repository = self.repository.clone().unwrap_or_default();
        PopupMenu::build(window, cx, move |menu, window, cx| {
            let current = repository.status.branch;
            let others = repository
                .branches
                .iter()
                .filter(|branch| **branch != current)
                .cloned()
                .collect::<Vec<_>>();
            let named = repository.branches.contains(&current);
            let menu = repository.branches.into_iter().take(40).fold(
                grows(menu.min_w(px(220.)), window),
                |menu, branch| {
                    let checked = branch == current;
                    let switch = manage::act_on(
                        &this,
                        branch.clone(),
                        ("Switching branch", "Switched branch"),
                        git::switch,
                        branch,
                    );
                    menu.item(switch.checked(checked))
                },
            );
            let menu = menu
                .separator()
                .item(manage::entry(
                    &this,
                    "Find a local or remote branch…",
                    |this, window, cx| this.switch_branch(window, cx),
                ))
                .item(manage::entry(&this, "New branch…", |this, window, cx| {
                    this.new_branch(None, window, cx)
                }));
            let menu = if named {
                let current = current.clone();
                menu.item(manage::entry(
                    &this,
                    "Rename branch…",
                    move |this, window, cx| this.rename_branch(current.clone(), window, cx),
                ))
            } else {
                menu
            };
            if others.is_empty() {
                return menu;
            }
            let this = this.clone();
            menu.submenu("Delete a branch", window, cx, move |menu, window, _| {
                others
                    .iter()
                    .take(40)
                    .fold(grows(menu, window), |menu, branch| {
                        let branch = branch.clone();
                        menu.item(manage::entry(
                            &this,
                            branch.clone(),
                            move |this, window, cx| {
                                this.delete_branch(branch.clone(), window, cx);
                            },
                        ))
                    })
            })
        })
    }

    fn confirm_discard(&self, file: FileChange, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let partly_staged = self.repository.as_ref().is_some_and(|repository| {
            let mut staged = repository.status.staged.iter();
            staged.any(|staged| staged.path == file.path)
        });
        let (title, told) = if file.change == Change::Untracked {
            (
                "Delete new file?",
                format!("{} goes to the {BIN}.", file.path),
            )
        } else {
            let state = if partly_staged {
                "the staged version"
            } else {
                "the last committed version"
            };
            (
                "Discard change?",
                format!("Restore {} to {state}? This cannot be undone.", file.path),
            )
        };
        confirm(
            &cx.entity(),
            title,
            told,
            "OK",
            move |this, _, cx| {
                let file = file.clone();
                this.work_at(
                    root.clone(),
                    "Discarding",
                    "Change discarded",
                    move |root| git::discard(&root, &file),
                    cx,
                );
            },
            window,
            cx,
        );
    }

    fn activate(&mut self, line: Line, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(root), Some(repository)) = (self.root.clone(), &self.repository) else {
            return;
        };
        let open = match line {
            Line::Header(section, _) => return self.fold(section, cx),
            Line::Pull
            | Line::Review
            | Line::Check(_)
            | Line::NewPull
            | Line::PullNote
            | Line::Listed(_) => return self.activate_pull(&line, window, cx),
            Line::File(file, staged) => Some(Open::Diff { root, file, staged }),
            Line::Stash(at) => repository.stashes.get(at).map(|stash| Open::Stash {
                root,
                hash: stash.hash.clone(),
                message: stash.message.clone(),
            }),
            Line::Worktree(at) => repository
                .worktrees
                .get(at)
                .map(|worktree| Open::Workspace(worktree.path.clone())),
            Line::Commit(at) => repository.commits.get(at).map(|commit| Open::Commit {
                root,
                hash: commit.hash.clone(),
                subject: commit.subject.clone(),
            }),
        };
        if let Some(open) = open {
            self.hub.open(open, cx);
        }
    }

    fn pick(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(index);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn context(
        &mut self,
        index: usize,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pick(index, window, cx);
        if let Some(menu) = self.row_menu(index, window, cx) {
            cx.emit(SourceEvent::Menu(at, menu));
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let menu = keystroke.key == "menu" || keystroke.key == "f10" && keystroke.modifiers.shift;
        if !menu && keystroke.modifiers.modified() {
            return;
        }
        let last = self.lines.len().saturating_sub(1);
        let chosen = self.selected;
        match keystroke.key.as_str() {
            "up" => self.selected = Some(chosen.map_or(last, |at| at.saturating_sub(1))),
            "down" => self.selected = Some(chosen.map_or(0, |at| (at + 1).min(last))),
            "home" => self.selected = Some(0),
            "end" => self.selected = Some(last),
            "escape" if chosen.is_some() => self.selected = None,
            "enter" => {
                if let Some(line) = chosen.and_then(|at| self.lines.get(at).cloned()) {
                    self.activate(line, window, cx);
                }
            }
            _ if menu => {
                let Some(index) = chosen else {
                    return;
                };
                let scrolled = self.scroll.0.borrow().base_handle.offset().y;
                let at = self.list_at.get() + point(px(24.), ROW * (index + 1) as f32 + scrolled);
                self.context(index, at, window, cx);
            }
            _ => return,
        }
        if let Some(at) = self.selected {
            self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn pressed(
        index: usize,
        line: Line,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _, window, cx| {
            this.pick(index, window, cx);
            this.activate(line.clone(), window, cx);
        })
    }

    fn line(&self, index: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ink = ink(cx);
        let selected = self.selected == Some(index);
        let asked = cx.listener(move |this: &mut Self, event: &MouseDownEvent, window, cx| {
            this.context(index, event.position, window, cx);
        });
        let line = self.lines.get(index)?.clone();
        let clicked = Self::pressed(index, line.clone(), cx);
        let shown = match line {
            Line::Pull
            | Line::Review
            | Line::Check(_)
            | Line::NewPull
            | Line::PullNote
            | Line::Listed(_) => return Some(self.pull_line(index, line, cx)),
            Line::Header(section, count) => {
                let folded = self.folded.contains(&section);
                row(("section", index), selected, cx)
                    .named(section.name())
                    .aria_expanded(!folded)
                    .h(ROW)
                    .gap_1p5()
                    .cursor_pointer()
                    .child(chevron(section.name(), !folded, 12.).text_color(ink.muted))
                    .child(heading(section.name(), cx))
                    .child(quiet(11.5, count.to_string(), cx).flex_1())
                    .children(self.header_tool(section, cx))
            }
            Line::File(file, staged) => {
                let (name, folder) = match file.path.rsplit_once('/') {
                    Some((folder, name)) => (name.to_owned(), folder.to_owned()),
                    None => (file.path.clone(), String::new()),
                };
                let color = match file.change {
                    Change::Added | Change::Untracked => ink.positive,
                    Change::Deleted | Change::Conflicted => ink.danger,
                    Change::Modified | Change::Renamed => ink.warning,
                };
                let dropped = file.clone();
                row(("change", index), selected, cx)
                    .named(file.path.clone())
                    .on_mouse_down(MouseButton::Right, asked)
                    .group("change")
                    .h(ROW)
                    .cursor_pointer()
                    .text_size(px(13.))
                    .child(
                        tinted(12., color, file.change.letter())
                            .w(px(12.))
                            .flex_shrink_0()
                            .font_family(mono(cx)),
                    )
                    .children(file_icon(Path::new(&file.path)).only_coloured(14.))
                    .child(div().flex_shrink_0().max_w(px(200.)).truncate().child(name))
                    .child(quiet(11.5, folder, cx).flex_1().min_w_0().truncate())
                    .child(
                        h_flex()
                            .invisible()
                            .group_hover("change", |style| style.visible())
                            .when(!staged, |this| {
                                this.child(
                                    tool(("discard", index), IconName::Undo2, "Discard change")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.confirm_discard(dropped.clone(), window, cx);
                                        })),
                                )
                            })
                            .child(
                                tool(
                                    ("stage", index),
                                    if staged {
                                        IconName::Minus
                                    } else {
                                        IconName::Plus
                                    },
                                    if staged { "Unstage" } else { "Stage" },
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.stage(vec![file.clone()], staged, cx);
                                    },
                                )),
                            ),
                    )
            }
            Line::Stash(at) => {
                let stash = self.repository.as_ref()?.stashes.get(at)?;
                row(("stash", index), selected, cx)
                    .named(stash.message.clone())
                    .h(ROW)
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .on_mouse_down(MouseButton::Right, asked)
                    .child(icon(IconName::Archive, 13.).text_color(ink.muted))
                    .child(one_line(stash.message.clone()))
                    .child(quiet(11.5, stash.when.clone(), cx).flex_shrink_0())
            }
            Line::Worktree(at) => {
                let worktree = self.repository.as_ref()?.worktrees.get(at)?;
                let here = self.root.as_ref() == Some(&worktree.path);
                row(("worktree", index), selected, cx)
                    .named(crate::files::name(&worktree.path))
                    .h(ROW)
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .on_mouse_down(MouseButton::Right, asked)
                    .child(icon(IconName::FolderGit2, 13.).text_color(if here {
                        ink.text
                    } else {
                        ink.muted
                    }))
                    .child(
                        div()
                            .flex_shrink_0()
                            .max_w(px(160.))
                            .truncate()
                            .child(crate::files::name(&worktree.path)),
                    )
                    .child(
                        quiet(
                            11.5,
                            worktree.branch.clone().unwrap_or("detached".to_owned()),
                            cx,
                        )
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                    )
                    .when(here, |this| this.child(quiet(11.5, "here".to_owned(), cx)))
            }
            Line::Commit(at) => {
                let commit = self.repository.as_ref()?.commits.get(at)?;
                row(("commit", index), selected, cx)
                    .named(commit.subject.clone())
                    .h(ROW)
                    .gap_1p5()
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .on_mouse_down(MouseButton::Right, asked)
                    .children(
                        self.graph
                            .get(at)
                            .map(|row| graph::graph(row.clone(), self.lanes, commit.is_head(), cx)),
                    )
                    .child(
                        quiet(11.5, commit.hash.clone(), cx)
                            .flex_shrink_0()
                            .font_family(mono(cx)),
                    )
                    .children(names(&commit.refs, cx))
                    .child(one_line(commit.subject.clone()))
                    .tooltip(tip(format!(
                        "{}\n{}, {}{}",
                        commit.subject,
                        commit.author,
                        commit.when,
                        commit
                            .refs
                            .iter()
                            .map(|name| format!("\n{name}"))
                            .collect::<String>()
                    )))
            }
        };
        Some(shown.on_click(clicked).into_any_element())
    }

    fn trouble(&self, cx: &App) -> Option<Div> {
        let problem = self.problem.clone()?;
        Some(div().p_3().child(heading(problem, cx)))
    }

    fn top(&self, repository: &Repository, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let status = &repository.status;
        let changes = status.staged.len() + status.unstaged.len();
        let writing = self.writer.read(cx).is_writing();
        let ready = !writing && !self.message.read(cx).value().trim().is_empty() && changes > 0;
        let this = cx.entity();
        let push_status = status.clone();
        v_flex()
            .px_3()
            .pb_3()
            .gap_2()
            .border_b_1()
            .border_color(ink.outline)
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        h_flex()
                            .id("branch")
                            .pressable(format!("Branch {}", status.branch), ink)
                            .flex_1()
                            .min_w_0()
                            .h(px(26.))
                            .px_2()
                            .gap_1p5()
                            .rounded(corner(6.))
                            .bg(ink.raised)
                            .cursor_pointer()
                            .hover(|style| style.bg(ink.overlay))
                            .text_size(px(12.5))
                            .child(icon(IconName::GitBranch, 13.))
                            .child(one_line(if status.branch == DETACHED {
                                repository
                                    .commits
                                    .iter()
                                    .find(|commit| commit.is_head())
                                    .map_or_else(
                                        || "Detached".to_owned(),
                                        |commit| format!("Detached at {}", commit.hash),
                                    )
                            } else {
                                status.branch.clone()
                            }))
                            .child(icon(IconName::ChevronDown, 12.).text_color(ink.muted))
                            .on_click(cx.listener(|this, _, window, cx| {
                                let menu = this.branch_menu(window, cx);
                                cx.emit(SourceEvent::Menu(this.under_branch.get(), menu));
                            }))
                            .on_prepaint({
                                let under_branch = self.under_branch.clone();
                                move |bounds, _, _| {
                                    under_branch.set(bounds.bottom_left() + point(px(0.), px(4.)));
                                }
                            }),
                    )
                    .child(
                        Button::new("pull")
                            .ghost()
                            .xsmall()
                            .icon(icon(IconName::ArrowDownToLine, 14.))
                            .when(status.behind > 0, |this| {
                                this.label(status.behind.to_string())
                            })
                            .tooltip("Pull")
                            .disabled(self.busy.is_some() || status.upstream.is_none())
                            .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                                if this.both_sides().is_some() {
                                    let menu = this.pull_menu_for_both(window, cx);
                                    cx.emit(SourceEvent::Menu(event.position(), menu));
                                } else {
                                    this.work("Pulling", "Pulled", |root| git::pull(&root), cx);
                                }
                            })),
                    )
                    .child(
                        Button::new("push")
                            .ghost()
                            .xsmall()
                            .icon(icon(IconName::ArrowUpFromLine, 14.))
                            .when(status.ahead > 0, |this| {
                                this.label(status.ahead.to_string())
                            })
                            .tooltip("Push")
                            .disabled(self.busy.is_some() || status.branch == DETACHED)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let status = push_status.clone();
                                this.work(
                                    "Pushing",
                                    "Pushed",
                                    move |root| git::push(&root, &status),
                                    cx,
                                );
                            })),
                    ),
            )
            .children(
                repository
                    .underway
                    .map(|underway| self.waiting(underway, repository, cx)),
            )
            .child(
                Textarea::new(&self.message)
                    .text_size(px(13.))
                    .disabled(writing),
            )
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        Button::new("commit")
                            .primary()
                            .small()
                            .flex_1()
                            .label(match self.busy {
                                _ if writing => "Writing the message".to_owned(),
                                Some(doing) => doing.to_owned(),
                                None if status.staged.is_empty() && changes > 0 => {
                                    "Commit all changes".to_owned()
                                }
                                None => "Commit".to_owned(),
                            })
                            .loading(self.busy.is_some() || writing)
                            .disabled(!ready)
                            .on_click(cx.listener(|this, _, window, cx| this.commit(window, cx))),
                    )
                    .children(writing::button(
                        &self.writer,
                        "Let an agent write the message",
                        changes > 0,
                        move |window, cx| {
                            this.update(cx, |this, cx| this.write_message(window, cx));
                        },
                        cx,
                    ))
                    .child(
                        tool(
                            "more-git",
                            IconName::Ellipsis,
                            "Amend, undo, stash, review, merge and rebase",
                        )
                        .on_click(cx.listener(
                            |this, event: &ClickEvent, window, cx| {
                                let menu = this.more_menu(window, cx);
                                cx.emit(SourceEvent::Menu(event.position(), menu));
                            },
                        )),
                    ),
            )
    }
}

fn names(refs: &[String], cx: &App) -> Vec<Div> {
    let ink = ink(cx);
    refs.iter()
        .filter(|name| !name.ends_with("/HEAD"))
        .map(|name| {
            let (current, name) = match name.strip_prefix("HEAD -> ") {
                Some(name) => (true, name),
                None => (name == "HEAD", name.as_str()),
            };
            let tag = name.strip_prefix("tag: ");
            div()
                .flex_shrink(1.)
                .min_w(px(28.))
                .max_w(px(96.))
                .px_1()
                .rounded(corner(4.))
                .border_1()
                .border_color(if current {
                    ink.muted
                } else {
                    ink.outline_strong
                })
                .truncate()
                .text_size(px(11.))
                .text_color(if current { ink.text } else { ink.muted })
                .when(tag.is_some(), |this| this.bg(ink.raised))
                .child(tag.unwrap_or(name).to_owned())
        })
        .take(2)
        .collect()
}

impl Render for SourcePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let repository = self.repository.clone();
        let has_columns = self.is_broad.get() && self.hub.read(cx).is_tall(window);
        follow_width(v_flex().size_full(), BROAD, &self.is_broad, cx)
            .child(panel_header(
                "Git",
                h_flex().child(
                    tool("fetch", IconName::RefreshCw, "Fetch and refresh").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.read_pulls(true, cx);
                            this.work("Fetching", "Fetched", |root| git::fetch(&root), cx);
                        },
                    )),
                ),
                cx,
            ))
            .children(self.repositories(cx))
            .map(|this| match (repository, &self.root) {
                (_, None) if self.folder.is_some() && !self.has_looked() => this,
                (_, None) if self.nearby.held_back.is_some() => this.child(empty(
                    IconName::ShieldAlert,
                    "Repository can start programs",
                    "Git settings here can run programs. Trust only if you know the source. Code help may also start automatically.",
                    Some(
                        small_button("trust-repository", "Trust")
                            .outline()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(root) = this.nearby.held_back.clone() {
                                    this.hub.change_settings(
                                        |settings| {
                                            settings.language.trusted.insert(root, true);
                                        },
                                        cx,
                                    );
                                }
                            }))
                            .into_any_element(),
                    ),
                    cx,
                )),
                (_, None) => this.child(empty(
                    IconName::GitBranch,
                    "Not a Git repository",
                    "Folder is not in a Git repository and contains none.",
                    None,
                    cx,
                )),
                (Some(repository), _) => {
                    let top = v_flex()
                        .child(self.top(&repository, cx))
                        .children(self.trouble(cx));
                    this.child(
                        div()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            .map(|this| match has_columns {
                                true => this.child(
                                    top.w(px(380.))
                                        .flex_shrink_0()
                                        .border_r_1()
                                        .border_color(ink(cx).outline),
                                ),
                                false => this.flex_col().child(top),
                            })
                            .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .key_context("GitList")
                            .track_focus(&self.focus)
                            .on_key_down(cx.listener(Self::key))
                            .on_prepaint({
                                let list_at = self.list_at.clone();
                                move |bounds, _, _| list_at.set(bounds.origin)
                            })
                            .child(
                                uniform_list(
                                    "changes",
                                    self.lines.len(),
                                    cx.processor(|this, range: Range<usize>, _, cx| {
                                        range
                                            .map(|index| {
                                                this.line(index, cx)
                                                    .unwrap_or_else(|| div().into_any_element())
                                            })
                                            .collect()
                                    }),
                                )
                                .size_full()
                                .py_1()
                                .scrolls_by(&self.scroll),
                            ),
                    ))
                }
                (None, _) => this.children(self.trouble(cx)),
            })
    }
}
