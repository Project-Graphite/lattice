mod marks;

use super::asker::About;
use super::desk::{Desk, DeskEvent};
use super::drag::Dragged;
use super::groups::add_menu;
use super::kinds::{file_icon, folder_icon};
use super::parts::{
    HubExt, Pressed, afterwards, chevron, entry, grows, spawn_then, spawn_then_in, tip,
};
use super::{Hub, HubEvent, Open, empty, heading, panel_header, row, tool};
use crate::files::ops::{self, Done};
use crate::files::{self, Item, clipboard};
use crate::groups::Member;
use crate::system::{BIN, CHOOSE_FOLDER, REVEAL};
use crate::theme::ink;
use crate::ui::scroll::Scrolls;
use crate::{watch, wsl};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::{ElementExt, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use marks::{Mark, Marks};
use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

const ROW: Pixels = px(26.);
const PAGE: isize = 12;
const TYPING: Duration = Duration::from_secs(1);
const BETWEEN_REFRESHES: Duration = Duration::from_secs(1);
const BETWEEN_LOOKS: Duration = Duration::from_secs(2);
const BETWEEN_MARKS: Duration = Duration::from_secs(4);
const UNFOLDED_KEPT: usize = 400;
const CLOSE_VISIT: &str = "Close folder";

struct Line {
    item: Item,
    depth: usize,
    root: bool,
    note: Option<String>,
    is_apart: bool,
}

struct Naming {
    folder: PathBuf,
    renaming: Option<PathBuf>,
    directory: bool,
    input: Entity<InputState>,
    _subscription: Subscription,
}

pub struct Explorer {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    focus: FocusHandle,
    roots: Vec<PathBuf>,
    hubs: Vec<PathBuf>,
    visit: Option<PathBuf>,
    open: HashSet<PathBuf>,
    listed: HashMap<PathBuf, Result<Vec<Item>, String>>,
    lines: Vec<Line>,
    scroll: UniformListScrollHandle,
    list_at: Rc<Cell<Point<Pixels>>>,
    selected: Option<PathBuf>,
    picked: BTreeSet<PathBuf>,
    anchor: Option<PathBuf>,
    reveal: Option<PathBuf>,
    naming: Option<Naming>,
    done: Option<(Done, SystemTime)>,
    cut: Vec<PathBuf>,
    dragging: Option<PathBuf>,
    typed: Option<(String, Instant)>,
    marks: Marks,
    watching: Option<Vec<Task<()>>>,
    marks_again: bool,
    _marking: Option<Task<()>>,
    _visiting: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

pub enum ExplorerEvent {
    Menu(Point<Pixels>, Entity<PopupMenu>),
    Find(String),
    Keep(PathBuf),
}

impl EventEmitter<ExplorerEvent> for Explorer {}

impl Focusable for Explorer {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn list(folder: &Path) -> io::Result<Vec<Item>> {
    let mut items = files::list(folder)?;
    for item in items.iter_mut().filter(|item| item.folder && !item.quiet) {
        while let Some(only) = files::only_folder(&item.path) {
            item.name = format!("{}/{}", item.name, files::name(&only));
            item.path = only;
        }
    }
    Ok(items)
}

fn member(item: &Item) -> Member {
    let path = item.path.clone();
    if item.folder {
        Member::Folder { path }
    } else {
        Member::File { path }
    }
}

fn folder_of(item: &Item) -> Option<PathBuf> {
    if item.folder {
        Some(item.path.clone())
    } else {
        item.path.parent().map(Path::to_owned)
    }
}

fn stamp(folder: &Path) -> (Option<u64>, Option<SystemTime>) {
    let generation = wsl::generation(folder);
    let written = || folder.metadata().and_then(|about| about.modified()).ok();
    (generation, generation.is_none().then(written).flatten())
}

impl Explorer {
    pub fn new(desk: Entity<Desk>, cx: &mut Context<Self>) -> Self {
        let hub = desk.read(cx).hub.clone();
        let mut this = Self {
            _subscriptions: [
                cx.subscribe(&hub, |this, _, event, cx| {
                    if matches!(event, HubEvent::Customised) {
                        this.show_roots(cx);
                    }
                }),
                cx.subscribe(&desk, |this, _, event, cx| {
                    if matches!(event, DeskEvent::FolderChanged) {
                        this.show_roots(cx);
                    }
                }),
            ],
            open: hub.read(cx).state.unfolded.iter().cloned().collect(),
            hub,
            desk,
            focus: cx.focus_handle(),
            roots: Vec::new(),
            hubs: Vec::new(),
            visit: None,
            listed: HashMap::new(),
            lines: Vec::new(),
            scroll: UniformListScrollHandle::new(),
            list_at: Rc::default(),
            selected: None,
            picked: BTreeSet::new(),
            anchor: None,
            reveal: None,
            naming: None,
            done: None,
            cut: Vec::new(),
            dragging: None,
            typed: None,
            marks: Marks::default(),
            watching: None,
            marks_again: false,
            _marking: None,
            _visiting: None,
        };
        this.show_roots(cx);
        this
    }

    fn show_roots(&mut self, cx: &mut Context<Self>) {
        let roots = self.desk.read(cx).roots(cx);
        if !roots.is_empty() && roots == self.roots {
            return;
        }
        self.roots = roots;
        self.hubs.clear();
        for hub in self.roots.iter().flat_map(|root| files::hubs(root)) {
            if !self.hubs.contains(&hub) {
                self.hubs.push(hub);
            }
        }
        self.open.extend(self.roots.iter().cloned());
        self.visit = self.visit.take().filter(|visit| !self.is_own(visit));
        self.marks = Marks::default();
        self.watch_anew(cx);
        self.refresh(cx);
    }

    fn tops(&self) -> impl Iterator<Item = &PathBuf> {
        self.visit.iter().chain(&self.roots).chain(&self.hubs)
    }

    fn is_own(&self, path: &Path) -> bool {
        let mut own = self.roots.iter().chain(&self.hubs);
        own.any(|root| path.starts_with(root))
    }

    fn unfolded(&self) -> Vec<PathBuf> {
        self.open
            .iter()
            .filter(|folder| self.tops().any(|top| folder.starts_with(top)))
            .cloned()
            .collect()
    }

    fn set_open(&mut self, folders: Vec<PathBuf>, open: bool, cx: &mut Context<Self>) {
        for folder in &folders {
            if open {
                self.open.insert(folder.clone());
            } else {
                self.open.remove(folder);
            }
        }
        let hub = self.hub.clone();
        hub.update(cx, |hub, cx| {
            let kept = &mut hub.state.unfolded;
            let changed = folders
                .into_iter()
                .filter(|folder| kept.contains(folder) != open && (!open || self.is_own(folder)))
                .collect::<Vec<_>>();
            if changed.is_empty() {
                return;
            }
            if open {
                kept.extend(changed);
                kept.drain(..kept.len().saturating_sub(UNFOLDED_KEPT));
            } else {
                kept.retain(|folder| !changed.contains(folder));
            }
            hub.save_state(cx);
        });
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.read(self.unfolded(), cx);
    }

    pub fn set_watching(&mut self, watching: bool, cx: &mut Context<Self>) {
        if watching == self.watching.is_some() {
            return;
        }
        self.watching = watching.then(|| {
            let visit = self.visit.iter().map(|_| self.watch_visit(cx));
            let visit = visit.collect::<Vec<_>>();
            self.roots
                .iter()
                .map(|root| {
                    let watch = watch::folder(root);
                    cx.spawn(async move |this, cx| {
                        loop {
                            watch.changes.receive().await;
                            if this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                                break;
                            }
                            cx.background_executor().timer(BETWEEN_REFRESHES).await;
                        }
                    })
                })
                .chain(visit)
                .collect()
        });
    }

    fn watch_anew(&mut self, cx: &mut Context<Self>) {
        if self.watching.take().is_some() {
            self.set_watching(true, cx);
        }
    }

    fn visited(&self) -> Vec<PathBuf> {
        let mut folders = self.unfolded();
        folders.retain(|folder| {
            let mut visit = self.visit.iter();
            visit.any(|visit| folder.starts_with(visit)) && !self.is_own(folder)
        });
        folders
    }

    fn watch_visit(&self, cx: &Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            let mut seen = HashMap::new();
            while let Ok(folders) = this.read_with(cx, |this, _| this.visited()) {
                let looking = cx.background_spawn(async move {
                    let stamps = folders.into_iter().map(|folder| {
                        let stamp = stamp(&folder);
                        (folder, stamp)
                    });
                    stamps.collect::<HashMap<_, _>>()
                });
                let now = looking.await;
                let has_changed = now
                    .iter()
                    .any(|(folder, stamp)| seen.get(folder).is_some_and(|known| known != stamp));
                if has_changed {
                    this.update(cx, |this, cx| this.refresh(cx)).ok();
                }
                seen = now;
                cx.background_executor().timer(BETWEEN_LOOKS).await;
            }
        })
    }

    fn read(&mut self, folders: Vec<PathBuf>, cx: &mut Context<Self>) {
        let reading = async move {
            folders
                .into_iter()
                .map(|folder| {
                    let items = list(&folder).map_err(|error| error.to_string());
                    (folder, items)
                })
                .collect::<Vec<_>>()
        };
        spawn_then(cx, reading, |this, found, cx| {
            let gone = found
                .iter()
                .filter(|(folder, items)| items.is_err() && !this.roots.contains(folder))
                .map(|(folder, _)| folder.clone())
                .collect();
            let mut missing = found.iter().filter_map(|(folder, items)| {
                let error = items.as_ref().err()?;
                (Some(folder) == this.visit.as_ref()).then(|| error.clone())
            });
            let missing = missing.next();
            this.set_open(gone, false, cx);
            this.listed.extend(found);
            if let Some((error, visit)) = missing.zip(this.visit.clone()) {
                let name = files::name(&visit);
                this.hub.fail(format!("Cannot open {name}: {error}"), cx);
                this.leave(cx);
            }
            this.arrange(cx);
        })
        .detach();
        self.mark(cx);
        self.arrange(cx);
    }

    fn mark(&mut self, cx: &mut Context<Self>) {
        if !self.hub.read(cx).on("git") {
            self.marks = Marks::default();
            return;
        }
        if self._marking.is_some() {
            self.marks_again = true;
            return;
        }
        let mut folders = self.unfolded();
        folders.retain(|folder| self.is_own(folder));
        let reading = cx.background_spawn(async move { Marks::read(&folders) });
        self._marking = Some(cx.spawn(async move |this, cx| {
            let marks = reading.await;
            this.update(cx, |this, cx| {
                this.marks = marks;
                cx.notify();
            })
            .ok();
            cx.background_executor().timer(BETWEEN_MARKS).await;
            this.update(cx, |this, cx| {
                this._marking = None;
                if std::mem::take(&mut this.marks_again) {
                    this.mark(cx);
                }
            })
            .ok();
        }));
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let mut lines = Vec::new();
        let own = [&self.hubs[..], &self.roots].concat();
        let visit = self.visit.iter();
        for (root, note) in visit
            .map(|visit| (visit, Some("Outside the workspace".to_owned())))
            .chain(
                self.hubs
                    .iter()
                    .map(|hub| (hub, hub.parent().map(files::name))),
            )
            .chain(self.roots.iter().map(|folder| (folder, None)))
        {
            let is_visit = Some(root) == self.visit.as_ref();
            lines.push(Line {
                item: Item {
                    path: root.clone(),
                    name: files::name(root),
                    folder: true,
                    quiet: false,
                },
                depth: 0,
                root: true,
                note,
                is_apart: self.visit.is_some() && own.first() == Some(root),
            });
            self.add(root, 1, if is_visit { &own } else { &[] }, &mut lines);
        }
        self.lines = lines;
        if let Some(at) = self.reveal.as_ref().and_then(|path| self.line_of(path)) {
            self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
            self.reveal = None;
        }
        cx.notify();
    }

    fn add(&self, folder: &Path, depth: usize, elsewhere: &[PathBuf], lines: &mut Vec<Line>) {
        if !self.open.contains(folder) {
            return;
        }
        if let Some(naming) = &self.naming
            && naming.renaming.is_none()
            && naming.folder == folder
        {
            lines.push(Line {
                item: Item {
                    path: folder.join(""),
                    name: String::new(),
                    folder: naming.directory,
                    quiet: false,
                },
                depth,
                root: false,
                note: None,
                is_apart: false,
            });
        }
        for item in self
            .listed
            .get(folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|item| !elsewhere.contains(&item.path))
            .filter(|item| {
                !self
                    .hubs
                    .iter()
                    .any(|hub| hub.parent() == Some(folder) && item.path.starts_with(hub))
            })
        {
            lines.push(Line {
                item: item.clone(),
                depth,
                root: false,
                note: None,
                is_apart: false,
            });
            if item.folder {
                self.add(&item.path, depth + 1, elsewhere, lines);
            }
        }
    }

    pub fn follow(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.hub.read(cx).state.reveal_off || self.picked.contains(path) {
            return;
        }
        self.show(path, cx);
    }

    pub fn go_to(&mut self, path: &Path, cx: &mut Context<Self>) {
        self._visiting = None;
        if self.is_own(path) {
            return self.show(path, cx);
        }
        let path = path.to_owned();
        let looking = async move {
            let folder = if path.is_file() {
                path.parent()
            } else {
                path.is_dir().then_some(path.as_path())
            };
            let folder = folder.map(Path::to_owned);
            (path, folder)
        };
        self._visiting = Some(spawn_then(cx, looking, |this, (path, folder), cx| {
            let Some(folder) = folder else {
                let gone = format!("{} does not exist", path.display());
                return this.hub.fail(gone, cx);
            };
            let is_inside = this
                .visit
                .as_ref()
                .is_some_and(|visit| path.starts_with(visit) && path != *visit);
            if is_inside {
                this.show(&path, cx);
            } else {
                this.visit(folder, &path, cx);
            }
        }));
    }

    fn visit(&mut self, folder: PathBuf, path: &Path, cx: &mut Context<Self>) {
        self.visit = Some(folder.clone());
        self.open.insert(folder);
        self.watch_anew(cx);
        self.show(path, cx);
        self.refresh(cx);
    }

    #[cfg(test)]
    pub fn listing(&self) -> Vec<String> {
        let lines = self.lines.iter();
        let shown = lines.map(|line| match Some(&line.item.path) == self.visit.as_ref() {
            true => format!("*{}", line.item.name),
            false => " ".repeat(line.depth) + &line.item.name,
        });
        shown.collect()
    }

    pub fn go_up(&mut self, cx: &mut Context<Self>) {
        let above = self.visit.as_ref().and_then(|visit| visit.parent());
        if let Some(above) = above.map(Path::to_owned) {
            self.visit(above.clone(), &above, cx);
        }
    }

    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.visit = None;
        self._visiting = None;
        self.picked = std::mem::take(&mut self.picked)
            .into_iter()
            .filter(|path| self.is_own(path))
            .collect();
        self.selected = self.selected.take().filter(|path| self.is_own(path));
        self.anchor = self.selected.clone();
        self.naming = self
            .naming
            .take()
            .filter(|naming| self.is_own(&naming.folder));
        self.watch_anew(cx);
        self.arrange(cx);
    }

    pub fn show(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.pick(path.to_owned());
        let Some(top) = self
            .tops()
            .filter(|root| path.starts_with(root))
            .max_by_key(|root| root.as_os_str().len())
        else {
            cx.notify();
            return;
        };
        let above = path
            .ancestors()
            .skip(1)
            .take_while(|folder| folder.starts_with(top))
            .map(Path::to_owned)
            .collect::<Vec<_>>();
        let unread = above
            .iter()
            .filter(|folder| !self.open.contains(*folder) || !self.listed.contains_key(*folder))
            .cloned()
            .collect::<Vec<_>>();
        self.set_open(above, true, cx);
        self.reveal = Some(path.to_owned());
        if unread.is_empty() {
            self.arrange(cx);
        } else {
            self.read(unread, cx);
        }
    }

    fn pick(&mut self, path: PathBuf) {
        self.picked = BTreeSet::from([path.clone()]);
        self.anchor = Some(path.clone());
        self.selected = Some(path);
    }

    fn cursor(&self) -> Option<usize> {
        self.line_of(self.selected.as_ref()?)
    }

    fn line_of(&self, path: &Path) -> Option<usize> {
        self.lines.iter().position(|line| line.item.path == path)
    }

    fn extend(&mut self, to: usize) {
        let anchor = self
            .anchor
            .as_ref()
            .and_then(|anchor| self.line_of(anchor))
            .unwrap_or(to);
        self.picked = self.lines[anchor.min(to)..=anchor.max(to)]
            .iter()
            .map(|line| line.item.path.clone())
            .collect();
        self.selected = Some(self.lines[to].item.path.clone());
    }

    fn toggle(&mut self, path: PathBuf) {
        if !self.picked.remove(&path) {
            self.picked.insert(path.clone());
        }
        self.anchor = Some(path.clone());
        self.selected = Some(path);
    }

    fn move_to(&mut self, to: isize, extend: bool, cx: &mut Context<Self>) {
        if self.lines.is_empty() {
            return;
        }
        let to = to.clamp(0, self.lines.len() as isize - 1) as usize;
        if extend {
            self.extend(to);
        } else {
            self.pick(self.lines[to].item.path.clone());
        }
        self.scroll.scroll_to_item(to, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn targets(&self) -> Vec<PathBuf> {
        let chosen = self
            .lines
            .iter()
            .filter(|line| !line.root && self.picked.contains(&line.item.path))
            .map(|line| line.item.path.clone())
            .collect::<Vec<_>>();
        chosen
            .iter()
            .filter(|path| {
                !chosen
                    .iter()
                    .any(|other| other != *path && path.starts_with(other))
            })
            .cloned()
            .collect()
    }

    pub fn here(&self) -> Option<PathBuf> {
        match self.cursor() {
            Some(at) => folder_of(&self.lines[at].item),
            None => self.roots.first().or(self.visit.as_ref()).cloned(),
        }
    }

    fn unfold(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let open = !self.open.contains(&path);
        self.set_open(vec![path.clone()], open, cx);
        if open {
            self.read(vec![path], cx);
        } else {
            self.arrange(cx);
        }
    }

    fn open_file(&mut self, path: PathBuf, keep: bool, cx: &mut Context<Self>) {
        let open = if keep {
            Open::Kept(Box::new(Open::File(path)))
        } else {
            Open::File(path)
        };
        self.hub.open(open, cx);
    }

    fn press(
        &mut self,
        index: usize,
        keys: Modifiers,
        keep: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(line) = self.lines.get(index) else {
            return;
        };
        let (path, folder) = (line.item.path.clone(), line.item.folder);
        window.focus(&self.focus, cx);
        if keys.shift {
            self.extend(index);
        } else if keys.control {
            self.toggle(path);
        } else {
            self.pick(path.clone());
            if folder {
                self.unfold(path, cx);
            } else {
                self.open_file(path, keep, cx);
                if !keep {
                    cx.defer_in(window, |this, window, cx| window.focus(&this.focus, cx));
                }
            }
        }
        cx.notify();
    }

    pub fn name(
        &mut self,
        renaming: Option<PathBuf>,
        directory: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = match &renaming {
            Some(path) => path.parent().map(Path::to_owned),
            None => self.here(),
        };
        let Some(folder) = folder else {
            return;
        };
        let name = renaming.as_deref().map(files::name).unwrap_or_default();
        let stem = files::stem_end(&name, directory);
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.set_selected_range(0..stem, cx);
        });
        let subscription =
            cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    window.focus(&this.focus, cx);
                    this.named(cx);
                }
                InputEvent::Blur => this.named(cx),
                _ => {}
            });
        if renaming.is_none() && !self.open.contains(&folder) {
            self.unfold(folder.clone(), cx);
        }
        self.naming = Some(Naming {
            folder,
            renaming,
            directory,
            input,
            _subscription: subscription,
        });
        self.arrange(cx);
        if let Some(at) = self.lines.iter().position(|line| line.item.name.is_empty()) {
            self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        }
    }

    fn named(&mut self, cx: &mut Context<Self>) {
        let Some(naming) = self.naming.take() else {
            return;
        };
        let typed = naming.input.read(cx).value().trim().to_owned();
        self.arrange(cx);
        let unchanged = naming
            .renaming
            .as_deref()
            .is_some_and(|path| files::name(path) == typed);
        if typed.is_empty() || unchanged {
            return;
        }
        let new_file = naming.renaming.is_none() && !naming.directory;
        self.act(
            new_file,
            move || {
                let done = match &naming.renaming {
                    Some(from) => {
                        ops::rename(from, &typed).map(|to| Done::Moved(vec![(from.clone(), to)]))
                    }
                    None => ops::create(&naming.folder, &typed, naming.directory)
                        .map(|made| Done::Made(vec![made])),
                };
                match done {
                    Ok(done) => (done, None),
                    Err(problem) => (Done::Made(Vec::new()), Some(problem)),
                }
            },
            cx,
        );
    }

    fn act(
        &mut self,
        open: bool,
        job: impl FnOnce() -> (Done, Option<String>) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let working = async move { (job(), SystemTime::now()) };
        spawn_then(cx, working, move |this, ((done, problem), when), cx| {
            let first = match &done {
                Done::Made(paths) => paths.first().cloned(),
                Done::Moved(pairs) => {
                    if !pairs.is_empty() {
                        this.tell(HubEvent::FilesMoved(pairs.clone()), cx);
                    }
                    this.keep_open(pairs, cx);
                    pairs.first().map(|(_, to)| to.clone())
                }
                Done::Deleted(paths) => {
                    this.tell(HubEvent::FilesRemoved(paths.clone()), cx);
                    paths
                        .first()
                        .and_then(|path| path.parent())
                        .map(Path::to_owned)
                }
            };
            if !done.is_empty() {
                this.done = Some((done, when));
            }
            if let Some(problem) = problem {
                this.hub.fail(problem, cx);
            }
            if let Some(first) = first {
                this.show(&first, cx);
                if open && first.is_file() {
                    this.open_file(first, true, cx);
                }
            }
            this.refresh(cx);
        })
        .detach();
    }

    fn tell(&self, event: HubEvent, cx: &mut Context<Self>) {
        self.hub.update(cx, |_, cx| cx.emit(event));
    }

    fn keep_open(&mut self, moved: &[(PathBuf, PathBuf)], cx: &mut Context<Self>) {
        let inside = moved
            .iter()
            .flat_map(|(from, to)| {
                self.open
                    .iter()
                    .filter_map(move |folder| Some(to.join(folder.strip_prefix(from).ok()?)))
            })
            .collect();
        self.set_open(inside, true, cx);
    }

    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.tops().cloned().collect::<Vec<_>>();
        let Some((done, when)) = self.done.take_if(|(done, _)| done.is_inside(&shown)) else {
            return;
        };
        let Done::Made(made) = &done else {
            self.take_back(done, when, cx);
            return;
        };
        let title = match made.as_slice() {
            [one] => format!("Undo creation of {}?", files::name(one)),
            many => format!("Undo creation of {} items?", many.len()),
        };
        let made = made.clone();
        let looking = async move { made.iter().any(|path| ops::edited_since(path, when)) };
        spawn_then_in(window, cx, looking, move |this, edited, window, cx| {
            if !edited {
                this.take_back(done, when, cx);
                return;
            }
            this.done = Some((done.clone(), when));
            this.confirm(
                title,
                format!("Also moves any later changes to the {BIN}."),
                format!("Move to {BIN}"),
                move |this, cx| {
                    this.done = None;
                    this.take_back(done.clone(), when, cx);
                },
                window,
                cx,
            );
        })
        .detach();
    }

    fn take_back(&mut self, done: Done, when: SystemTime, cx: &mut Context<Self>) {
        let undoing = async move {
            let (back, left, problem) = match &done {
                Done::Moved(pairs) => {
                    let (left, problem) = ops::move_back(pairs);
                    let (left, back) = pairs.split_at(left);
                    (back.to_vec(), left.to_vec(), problem)
                }
                _ => (Vec::new(), Vec::new(), ops::undo(&done).err()),
            };
            (done, problem, back, left)
        };
        spawn_then(cx, undoing, move |this, (done, problem, back, left), cx| {
            if !back.is_empty() {
                let back = back.into_iter().map(|(from, to)| (to, from));
                let back = back.collect::<Vec<_>>();
                this.keep_open(&back, cx);
                this.tell(HubEvent::FilesMoved(back), cx);
            }
            if !left.is_empty() && this.done.is_none() {
                this.done = Some((Done::Moved(left), when));
            }
            if let Some(problem) = problem {
                this.hub.fail(problem, cx);
            } else {
                if let Done::Made(paths) = done {
                    this.tell(HubEvent::FilesRemoved(paths), cx);
                }
                this.hub.say("Undone", cx);
            }
            this.refresh(cx);
        })
        .detach();
    }

    fn clip(&mut self, cut: bool, cx: &mut Context<Self>) {
        let targets = self.targets();
        if targets.is_empty() {
            return;
        }
        match clipboard::write(&targets, cut) {
            Ok(()) => self.cut = if cut { targets } else { Vec::new() },
            Err(problem) => self.hub.fail(problem, cx),
        }
        cx.notify();
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let (Some(folder), Some((sources, cut))) = (self.here(), clipboard::read()) else {
            return;
        };
        self.cut.clear();
        self.act(
            false,
            move || {
                if !cut {
                    return ops::copy_into(&sources, &folder);
                }
                let moved = ops::move_into(&sources, &folder);
                if moved.1.is_none() && clipboard::read() == Some((sources, true)) {
                    clipboard::clear();
                }
                moved
            },
            cx,
        );
    }

    fn duplicate(&mut self, cx: &mut Context<Self>) {
        let targets = self.targets();
        self.act(
            false,
            move || {
                let mut all = Vec::new();
                for target in targets {
                    let folder = target.parent().unwrap_or(&target).to_owned();
                    let (done, problem) = ops::copy_into(std::slice::from_ref(&target), &folder);
                    if let Done::Made(made) = done {
                        all.extend(made);
                    }
                    if problem.is_some() {
                        return (Done::Made(all), problem);
                    }
                }
                (Done::Made(all), None)
            },
            cx,
        );
    }

    fn confirm(
        &self,
        title: String,
        detail: impl Into<SharedString>,
        ok: impl Into<SharedString>,
        run: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        let run = Rc::new(run);
        let (detail, ok) = (detail.into(), ok.into());
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (this, run) = (this.clone(), run.clone());
            dialog
                .title(title.clone())
                .description(detail.clone())
                .ok_text(ok.clone())
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    this.update(cx, |this, cx| {
                        window.focus(&this.focus, cx);
                        run(this, cx);
                    });
                    true
                })
        });
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let targets = self.targets();
        let title = match targets.as_slice() {
            [] => return,
            [one] => format!("Delete {}?", files::name(one)),
            many => format!("Delete {} items?", many.len()),
        };
        self.confirm(
            title,
            format!("Moved items go to the {BIN}. Press Ctrl+Z here to restore them."),
            format!("Move to {BIN}"),
            move |this, cx| {
                let targets = targets.clone();
                this.act(false, move || ops::delete(targets), cx);
            },
            window,
            cx,
        );
    }

    fn dropped(
        &mut self,
        dragged: &Dragged,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.dragging.take().filter(|path| {
            matches!(&dragged.member, Some(Member::File { path: held } | Member::Folder { path: held }) if held == path)
        }) else {
            return;
        };
        let mut sources = if self.picked.contains(&path) {
            self.targets()
        } else {
            vec![path]
        };
        sources.retain(|source| source.parent() != Some(&folder) && *source != folder);
        if window.modifiers().control && !sources.is_empty() {
            self.copy_in(sources, folder, cx);
            return;
        }
        let title = match sources.as_slice() {
            [] => return,
            [_] => format!("Move {} into {}?", dragged.title, files::name(&folder)),
            many => format!("Move {} items into {}?", many.len(), files::name(&folder)),
        };
        self.confirm(
            title,
            "Press Ctrl+Z here to undo the move.",
            "Move",
            move |this, cx| {
                let (sources, folder) = (sources.clone(), folder.clone());
                this.act(false, move || ops::move_into(&sources, &folder), cx);
            },
            window,
            cx,
        );
    }

    fn copy_in(&mut self, sources: Vec<PathBuf>, folder: PathBuf, cx: &mut Context<Self>) {
        self.act(false, move || ops::copy_into(&sources, &folder), cx);
    }

    fn relative(&self, path: &Path) -> String {
        self.roots
            .iter()
            .chain(&self.visit)
            .find_map(|root| path.strip_prefix(root).ok())
            .unwrap_or(path)
            .display()
            .to_string()
    }

    fn copy_paths(&mut self, relative: bool, cx: &mut Context<Self>) {
        let text = self
            .lines
            .iter()
            .filter(|line| self.picked.contains(&line.item.path))
            .map(|line| match relative {
                true => self.relative(&line.item.path),
                false => line.item.path.display().to_string(),
            })
            .collect::<Vec<_>>()
            .join("\n");
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    fn find_in(&mut self, cx: &mut Context<Self>) {
        if let Some(folder) = self.here().filter(|folder| self.is_own(folder)) {
            let inside = self.relative(&folder).replace('\\', "/");
            let include = if self.roots.contains(&folder) {
                String::new()
            } else {
                format!("./{inside}")
            };
            cx.emit(ExplorerEvent::Find(include));
        }
    }

    fn collapse(&mut self, cx: &mut Context<Self>) {
        self.set_open(self.unfolded(), false, cx);
        self.open
            .extend(self.roots.iter().chain(&self.visit).cloned());
        self.arrange(cx);
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let pressed = &event.keystroke;
        let held = pressed.modifiers;
        if self.naming.is_some() {
            return;
        }
        let at = self.cursor().map_or(-1, |at| at as isize);
        let current = self.cursor().map(|at| {
            let line = &self.lines[at];
            (line.item.path.clone(), line.item.folder, line.depth)
        });
        match (pressed.key.as_str(), held.control, held.alt, held.shift) {
            ("up", false, false, extend) => self.move_to(at - 1, extend, cx),
            ("down", false, false, extend) => self.move_to(at + 1, extend, cx),
            ("pageup", false, false, extend) => self.move_to(at - PAGE, extend, cx),
            ("pagedown", false, false, extend) => self.move_to(at + PAGE, extend, cx),
            ("home", false, false, extend) => self.move_to(0, extend, cx),
            ("end", false, false, extend) => self.move_to(isize::MAX, extend, cx),
            ("right", false, false, false) => match current {
                Some((path, true, _)) if !self.open.contains(&path) => self.unfold(path, cx),
                Some((_, true, _)) => self.move_to(at + 1, false, cx),
                _ => {}
            },
            ("left", false, false, false) => match current {
                Some((path, true, _)) if self.open.contains(&path) => self.unfold(path, cx),
                Some((_, _, depth)) => {
                    let parent = self.lines[..at as usize]
                        .iter()
                        .rposition(|line| line.depth < depth);
                    if let Some(parent) = parent {
                        self.move_to(parent as isize, false, cx);
                    }
                }
                None => {}
            },
            ("enter", false, false, false) => match current {
                Some((path, true, _)) => self.unfold(path, cx),
                Some((path, false, _)) => self.open_file(path, true, cx),
                None => {}
            },
            ("space", false, false, false) => {
                if let Some((path, false, _)) = current {
                    self.open_file(path, false, cx);
                    cx.defer_in(window, |this, window, cx| window.focus(&this.focus, cx));
                }
            }
            ("f2", false, false, false) => {
                if let Some((path, folder, _)) = current
                    && self.targets().contains(&path)
                {
                    self.name(Some(path), folder, window, cx);
                }
            }
            ("delete", false, false, _) => self.delete(window, cx),
            ("escape", false, false, false) => {
                self.cut.clear();
                if let Some(path) = self.selected.clone() {
                    self.pick(path);
                }
                cx.notify();
            }
            ("c", true, false, false) => self.clip(false, cx),
            ("x", true, false, false) => self.clip(true, cx),
            ("v", true, false, false) => self.paste(cx),
            ("z", true, false, false) => self.undo(window, cx),
            ("a", true, false, false) => {
                self.picked = self
                    .lines
                    .iter()
                    .map(|line| line.item.path.clone())
                    .collect();
                cx.notify();
            }
            ("menu", false, false, false) | ("f10", false, false, true) => {
                if let Some(at) = self.cursor() {
                    let (item, root) = (self.lines[at].item.clone(), self.lines[at].root);
                    let scrolled = self.scroll.0.borrow().base_handle.offset().y;
                    let place =
                        self.list_at.get() + point(px(24.), ROW * (at + 1) as f32 + scrolled);
                    let menu = self.menu(&item, root, window, cx);
                    cx.emit(ExplorerEvent::Menu(place, menu));
                }
            }
            ("c", false, true, true) => self.copy_paths(false, cx),
            ("c", true, true, true) => self.copy_paths(true, cx),
            ("r", false, true, true) => {
                if let Some((path, ..)) = current {
                    cx.reveal_path(&path);
                }
            }
            ("f", false, true, true) => self.find_in(cx),
            _ => {
                let Some(letter) = pressed
                    .key_char
                    .as_deref()
                    .filter(|_| !held.control && !held.alt && !held.platform)
                else {
                    return;
                };
                self.jump(letter, cx);
            }
        }
        cx.stop_propagation();
    }

    fn jump(&mut self, letter: &str, cx: &mut Context<Self>) {
        let mut typed = self
            .typed
            .take()
            .filter(|(_, when)| when.elapsed() < TYPING)
            .map(|(typed, _)| typed)
            .unwrap_or_default();
        typed.push_str(&letter.to_lowercase());
        let from = self
            .cursor()
            .map_or(0, |at| at + usize::from(typed.chars().count() == 1));
        let found = (0..self.lines.len())
            .map(|step| (from + step) % self.lines.len())
            .find(|&at| self.lines[at].item.name.to_lowercase().starts_with(&typed));
        self.typed = Some((typed, Instant::now()));
        if let Some(at) = found {
            self.move_to(at as isize, false, cx);
        }
    }

    fn menu(
        &mut self,
        item: &Item,
        root: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        if !self.picked.contains(&item.path) {
            self.pick(item.path.clone());
            cx.notify();
        }
        let this = cx.entity();
        let hub = self.hub.clone();
        let (path, folder) = (item.path.clone(), item.folder);
        let place = folder_of(item).unwrap_or_default();
        let targets = self.targets();
        let member = member(item);
        let versioned = self.hub.read(cx).on("git") && !folder;
        let is_own = self.is_own(&path);
        let visited = self.visit.clone().filter(|visit| *visit == path);
        let pair = <[_; 2]>::try_from(targets.clone())
            .ok()
            .filter(|pair| pair.iter().all(|path| path.is_file()));
        let targets = if targets.is_empty() {
            vec![path.clone()]
        } else {
            targets
        };
        PopupMenu::build(window, cx, move |menu, window, cx| {
            let open = |label: &'static str, glyph: IconName, open: Open| {
                entry(&this, label, glyph, move |this, _, cx| {
                    this.hub.open(open.clone(), cx);
                })
            };
            let menu = grows(menu.min_w(px(220.)), window)
                .when_some(visited, |menu, visit| {
                    menu.when(visit.parent().is_some(), |menu| {
                        menu.item(entry(&this, "Go up", IconName::ArrowUp, |this, _, cx| {
                            this.go_up(cx)
                        }))
                    })
                    .item(entry(
                        &this,
                        "Add to workspace",
                        IconName::FolderPlus,
                        move |_, _, cx| cx.emit(ExplorerEvent::Keep(visit.clone())),
                    ))
                    .item(entry(&this, CLOSE_VISIT, IconName::Close, |this, _, cx| {
                        this.leave(cx)
                    }))
                    .separator()
                })
                .item(open(
                    "Ask an agent",
                    IconName::BotMessageSquare,
                    Open::About(About::files(&targets)),
                ))
                .item(open(
                    "Add to the message",
                    IconName::Paperclip,
                    Open::AddToMessage(targets),
                ))
                .separator()
                .item(afterwards(
                    &this,
                    "New file",
                    IconName::FilePlus,
                    |this, window, cx| this.name(None, false, window, cx),
                ))
                .item(afterwards(
                    &this,
                    "New folder",
                    IconName::FolderPlus,
                    |this, window, cx| this.name(None, true, window, cx),
                ))
                .separator();
            let menu = add_menu(menu, &hub, vec![member], window, cx);
            let (reveal, opened) = (path.clone(), path.clone());
            let menu = menu
                .item(open(
                    "Terminal here",
                    IconName::SquareTerminal,
                    Open::Shell(Some(place.clone())),
                ))
                .when(folder, |menu| {
                    let project = place.clone();
                    menu.item(entry(
                        &hub,
                        "Work in folder",
                        IconName::FolderOpen,
                        move |hub, _, cx| hub.set_folder(project.clone(), cx),
                    ))
                    .item(open(
                        "Open as a workspace",
                        IconName::AppWindow,
                        Open::Workspace(place),
                    ))
                    .when(is_own, |menu| {
                        menu.item(entry(
                            &this,
                            "Find in folder",
                            IconName::Search,
                            |this, _, cx| this.find_in(cx),
                        ))
                    })
                })
                .separator()
                .when_some(pair, |menu, [left, right]| {
                    let compare = Open::Compare {
                        left: Some(left),
                        right,
                    };
                    menu.item(open("Compare the two files", IconName::Columns2, compare))
                })
                .when(!folder, |menu| {
                    let history = Open::History {
                        path: path.clone(),
                        lines: None,
                    };
                    menu.item(open("File history", IconName::RotateCcwClock, history))
                })
                .when(versioned, |menu| {
                    let compare = Open::Compare {
                        left: None,
                        right: path.clone(),
                    };
                    menu.item(open(
                        "Compare with the last commit",
                        IconName::GitCommitHorizontal,
                        compare,
                    ))
                })
                .when(!folder, |menu| {
                    menu.item(entry(
                        &this,
                        "Open in default app",
                        IconName::ExternalLink,
                        move |_, _, cx| cx.open_with_system(&opened),
                    ))
                })
                .item(entry(&this, REVEAL, IconName::Folder, move |_, _, cx| {
                    cx.reveal_path(&reveal)
                }))
                .separator()
                .when(!root, |menu| {
                    menu.item(entry(
                        &this,
                        "Cut",
                        IconName::ArrowUpFromLine,
                        |this, _, cx| this.clip(true, cx),
                    ))
                    .item(entry(
                        &this,
                        "Copy",
                        IconName::Copy,
                        |this, _, cx| this.clip(false, cx),
                    ))
                })
                .item(entry(
                    &this,
                    "Paste",
                    IconName::ArrowDownToLine,
                    |this, _, cx| this.paste(cx),
                ))
                .when(!root, |menu| {
                    menu.item(entry(&this, "Duplicate", IconName::Plus, |this, _, cx| {
                        this.duplicate(cx)
                    }))
                })
                .separator()
                .item(entry(&this, "Copy path", IconName::Copy, |this, _, cx| {
                    this.copy_paths(false, cx)
                }))
                .item(entry(
                    &this,
                    "Copy relative path",
                    IconName::Copy,
                    |this, _, cx| this.copy_paths(true, cx),
                ));
            menu.when(!root, |menu| {
                menu.separator()
                    .item(afterwards(
                        &this,
                        "Rename",
                        IconName::SquarePen,
                        move |this, window, cx| {
                            this.name(Some(path.clone()), folder, window, cx);
                        },
                    ))
                    .item(afterwards(&this, "Delete", IconName::Trash, Self::delete).danger())
            })
        })
    }

    fn line(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(line) = self.lines.get(index) else {
            return div().into_any_element();
        };
        let ink = ink(cx);
        let open = self.open.contains(&line.item.path);
        let naming = self.naming.as_ref().filter(|naming| {
            line.item.name.is_empty() || naming.renaming.as_ref() == Some(&line.item.path)
        });
        let named = if line.item.name.is_empty() {
            Path::new("")
        } else {
            line.item.path.as_path()
        };
        let glyph = if line.item.folder {
            folder_icon(named, open)
        } else {
            file_icon(named)
        };
        let mark = self.marks.of(&line.item.path);
        let is_dimmed = line.item.quiet || matches!(mark, Some(Mark::Ignored));
        let shade = mark.map(|mark| match mark {
            Mark::Conflict => (ink.danger, "!"),
            Mark::Changed => (ink.warning, "M"),
            Mark::New => (ink.positive, "U"),
            Mark::Ignored => (ink.faint, ""),
        });
        let row = row(index, self.picked.contains(&line.item.path), cx)
            .named(line.item.name.clone())
            .h(ROW)
            .pl(px(8. + 14. * line.depth as f32))
            .gap_1p5()
            .cursor_pointer()
            .text_size(px(13.))
            .when(line.is_apart, |this| {
                this.border_t_1().border_color(ink.outline_strong)
            })
            .when(line.item.quiet, |this| this.text_color(ink.faint))
            .when(self.cut.contains(&line.item.path), |this| this.opacity(0.5))
            .child(
                div()
                    .w(px(12.))
                    .flex_shrink_0()
                    .when(line.item.folder, |this| {
                        this.child(
                            chevron(line.item.path.to_string_lossy().into_owned(), open, 12.)
                                .text_color(ink.muted),
                        )
                    }),
            )
            .child(
                glyph
                    .mark(14., Some(if line.root { ink.text } else { ink.muted }))
                    .dimmed(is_dimmed),
            );
        if let Some(naming) = naming {
            return row
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&naming.input).xsmall()),
                )
                .into_any_element();
        }
        let item = line.item.clone();
        let root = line.root;
        let into = folder_of(&item).unwrap_or_default();
        let dropped = into.clone();
        let dragged = Dragged::opening(
            if item.folder {
                Open::Shell(Some(item.path.clone()))
            } else {
                Open::File(item.path.clone())
            },
            item.name.clone(),
        )
        .holding(Some(member(&item)));
        let held = item.path.clone();
        let menued = item.clone();
        let explorer = cx.entity();
        let is_visit = Some(&item.path) == self.visit.as_ref();
        row.when(is_visit, |row| {
            row.tooltip(tip(item.path.display().to_string()))
        })
        .child(
            div()
                .min_w_0()
                .truncate()
                .when(line.root, |this| this.font_weight(FontWeight::MEDIUM))
                .when_some(shade, |this, (color, _)| this.text_color(color))
                .child(item.name.clone()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(11.5))
                .text_color(ink.muted)
                .children(line.note.clone()),
        )
        .children(shade.map(|(color, letter)| {
            div()
                .flex_shrink_0()
                .text_size(px(11.))
                .text_color(color)
                .child(letter)
        }))
        .children(is_visit.then(|| {
            tool("leave-visit", IconName::Close, CLOSE_VISIT).on_click(cx.listener(
                |this, _, _, cx| {
                    cx.stop_propagation();
                    this.leave(cx);
                },
            ))
        }))
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            let keep = event.click_count() > 1;
            this.press(index, event.modifiers(), keep, window, cx);
        }))
        .when(!item.folder, |this| {
            this.on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, window, cx| {
                    this.press(index, Modifiers::default(), true, window, cx);
                }),
            )
        })
        .when(!root, |row| {
            row.on_drag(dragged, move |dragged, at, window, cx| {
                explorer.update(cx, |this, _| this.dragging = Some(held.clone()));
                dragged.preview(at, window, cx)
            })
        })
        .drag_over::<Dragged>(move |style, _, _, _| style.bg(ink.overlay))
        .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(ink.overlay))
        .on_drop(cx.listener(move |this, dragged: &Dragged, window, cx| {
            this.dropped(dragged, into.clone(), window, cx);
        }))
        .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
            this.copy_in(paths.paths().to_vec(), dropped.clone(), cx);
        }))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                let menu = this.menu(&menued, root, window, cx);
                cx.emit(ExplorerEvent::Menu(event.position, menu));
            }),
        )
        .into_any_element()
    }
}

impl Render for Explorer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let failed = match &self.roots[..] {
            [folder] if self.visit.is_none() => self
                .listed
                .get(folder)
                .and_then(|listed| listed.as_ref().err().cloned()),
            _ => None,
        };
        let reveals = !self.hub.read(cx).state.reveal_off;
        v_flex()
            .size_full()
            .key_context("Explorer")
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.naming.is_some() && event.keystroke.key == "escape" {
                    this.naming = None;
                    window.focus(&this.focus, cx);
                    this.arrange(cx);
                    cx.stop_propagation();
                }
            }))
            .on_key_down(cx.listener(Self::key))
            .child(panel_header(
                "Files",
                h_flex()
                    .child(tool("new-file", IconName::FilePlus, "New file").on_click(
                        cx.listener(|this, _, window, cx| this.name(None, false, window, cx)),
                    ))
                    .child(
                        tool("new-folder", IconName::FolderPlus, "New folder").on_click(
                            cx.listener(|this, _, window, cx| this.name(None, true, window, cx)),
                        ),
                    )
                    .child(
                        tool(
                            "collapse-files",
                            IconName::ListChevronsDownUp,
                            "Collapse all",
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.collapse(cx))),
                    )
                    .child(
                        tool(
                            "follow-file",
                            if reveals {
                                IconName::Locate
                            } else {
                                IconName::LocateOff
                            },
                            if reveals {
                                "Stop following the open file"
                            } else {
                                "Follow the open file"
                            },
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.hub.update(cx, |hub, cx| {
                                hub.state.reveal_off = reveals;
                                hub.save_state(cx);
                            });
                            cx.notify();
                        })),
                    )
                    .child(
                        tool("refresh-files", IconName::RefreshCw, "Refresh")
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    )
                    .child(
                        tool("choose-folder", IconName::FolderOpen, CHOOSE_FOLDER).on_click(
                            cx.listener(|_, _, window, cx| {
                                window
                                    .dispatch_action(Box::new(super::workspace::ChooseFolder), cx);
                            }),
                        ),
                    ),
                cx,
            ))
            .map(
                |this| match (self.roots.first().or(self.visit.as_ref()), failed) {
                    (None, _) => this.child(empty(
                        IconName::FolderOpen,
                        "No folder yet",
                        "Choose a folder to see its files.",
                        None,
                        cx,
                    )),
                    (_, Some(error)) => this.child(div().p_3().child(heading(error, cx))),
                    (Some(root), None) => {
                        let (dropped, copied) = (root.clone(), root.clone());
                        this.child(
                            v_flex()
                                .flex_1()
                                .min_h_0()
                                .on_prepaint({
                                    let list_at = self.list_at.clone();
                                    move |bounds, _, _| list_at.set(bounds.origin)
                                })
                                .child(
                                    uniform_list(
                                        "files",
                                        self.lines.len(),
                                        cx.processor(|this, range: Range<usize>, _, cx| {
                                            range.map(|index| this.line(index, cx)).collect()
                                        }),
                                    )
                                    .flex_1()
                                    .pb_2()
                                    .scrolls_by(&self.scroll),
                                )
                                .on_drop(cx.listener(move |this, dragged: &Dragged, window, cx| {
                                    this.dropped(dragged, dropped.clone(), window, cx);
                                }))
                                .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                                    this.copy_in(paths.paths().to_vec(), copied.clone(), cx);
                                })),
                        )
                    }
                },
            )
    }
}
