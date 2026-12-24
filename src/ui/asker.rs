use super::desk::Desk;
use super::kinds::file_icon;
use super::list::counted_problems;
use super::palette::{Act, PaletteEvent};
use super::session::PROMPT;
use super::{Hub, Open, icon};
use crate::agents::Agent;
use crate::agents::background::Start;
use crate::agents::options::{self, Choice, Picks, What};
use crate::ask;
use crate::files;
use crate::finder;
use crate::live::InBeacon;
use crate::theme::{DISPLAY_FONT, ink};
use crate::wsl;
use beacon_core::prompts::PromptPath;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{
    IndentInline, Input, InputEvent, InputState, MoveDown, MoveUp, OutdentInline, Textarea,
    TextareaState,
};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{MAIN_SEPARATOR_STR, Path, PathBuf};
use std::sync::Arc;

const WIDTH: f32 = 620.;
const ROW: f32 = 32.;
const MOST_ROWS: usize = 7;
pub const LINES_SENT: usize = 120;
const PROBLEMS_SENT: usize = 40;
const LISTED: usize = 50;
const READY: [(&str, &str); 4] = [
    ("Explain", "Explain this."),
    ("Fix", "Fix this."),
    ("Improve", "Improve this without changing what it does."),
    ("Test", "Write a test for this."),
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    pub label: String,
    pub text: String,
    pub folder: Option<PathBuf>,
}

impl About {
    pub fn text(from: &str, text: &str) -> Self {
        Self {
            label: format!("Text from {from}"),
            text: format!("This is about this text from {from}:\n\n{}", text.trim()),
            folder: None,
        }
    }

    pub fn file(path: &Path, lines: Option<(usize, usize)>) -> Self {
        let place = match lines {
            Some((first, last)) if first == last => format!(", line {first}"),
            Some((first, last)) => format!(", lines {first} to {last}"),
            None => String::new(),
        };
        Self {
            label: format!("{}{place}", files::name(path)),
            text: format!("This is about {}{place}.", wsl::shown(path)),
            folder: None,
        }
    }

    pub fn files(paths: &[PathBuf]) -> Self {
        if let [path] = paths {
            return Self::file(path, None);
        }
        Self::list(
            format!("{} files and folders", paths.len()),
            "This is about these files and folders:",
            paths.iter().map(|path| wsl::shown(path)),
        )
    }

    pub fn list(label: String, about: &str, items: impl Iterator<Item = String>) -> Self {
        let items = items.map(|item| format!("- {item}")).collect::<Vec<_>>();
        Self {
            label,
            text: format!("{about}\n\n{}", items.join("\n")),
            folder: None,
        }
    }

    pub fn problems(mut items: Vec<String>, folder: Option<PathBuf>) -> Self {
        items.truncate(PROBLEMS_SENT);
        Self {
            folder,
            ..Self::list(
                counted_problems(items.len()),
                "These problems were found:",
                items.into_iter(),
            )
        }
    }

    pub fn failure(
        title: &str,
        command: &str,
        code: i32,
        printed: &str,
        folder: Option<PathBuf>,
    ) -> Self {
        Self {
            label: format!("{title} failed"),
            text: format!(
                "This is about a command that failed with code {code}: {command}\n\nThe end of what it printed:\n\n{printed}"
            ),
            folder,
        }
    }

    pub fn selected(path: &Path, text: &str, range: Range<usize>, unsaved: bool) -> Self {
        let Some(chosen) = text
            .get(range.clone())
            .filter(|text| !text.trim().is_empty())
        else {
            return Self::file(path, None);
        };
        let first = text[..range.start].matches('\n').count() + 1;
        let last = first + chosen.trim_end_matches('\n').matches('\n').count();
        let mut about = Self::file(path, Some((first, last)));
        if unsaved {
            about.text += &format!(" The file on disk is older. The lines read:\n\n{chosen}");
        }
        about
    }
}

#[derive(Clone)]
pub enum To {
    New(Agent),
    Listening(Box<InBeacon>, PromptPath),
    Tab(u64),
}

#[derive(Clone)]
pub struct Target {
    pub to: To,
    pub agent: Agent,
    pub name: String,
    pub detail: String,
    pub cwd: Option<PathBuf>,
}

#[derive(Default)]
struct Offered(HashMap<(Agent, What, Option<String>), Vec<Choice>>);

impl Global for Offered {}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Listing {
    Files,
    Options(What),
}

#[derive(Debug, PartialEq)]
struct Item {
    glyph: IconName,
    text: String,
    detail: String,
    unchecked: bool,
    value: String,
}

struct List {
    of: Listing,
    items: Vec<Item>,
    at: usize,
    note: String,
    scroll: ScrollHandle,
    _finding: Option<Task<()>>,
}

impl List {
    fn new(of: Listing, note: String) -> Self {
        Self {
            of,
            items: Vec::new(),
            at: 0,
            note,
            scroll: ScrollHandle::new(),
            _finding: None,
        }
    }
}

struct Tree {
    root: PathBuf,
    files: Vec<String>,
    folders: Vec<String>,
}

impl Tree {
    fn read(root: PathBuf) -> Self {
        let files = finder::files(&root);
        Self {
            folders: finder::folders(&files),
            files,
            root,
        }
    }
}

fn mention(text: &str, cursor: usize) -> Option<Range<usize>> {
    let start = text[..cursor]
        .rfind(char::is_whitespace)
        .map_or(0, |at| text.ceil_char_boundary(at + 1));
    text[start..cursor]
        .starts_with('@')
        .then_some(start..cursor)
}

fn named(path: &str) -> String {
    if path.contains(char::is_whitespace) {
        format!("@\"{path}\" ")
    } else {
        format!("@{path} ")
    }
}

fn found(trees: &[Tree], query: &str, recent: &[PathBuf]) -> Vec<Item> {
    let lists = trees
        .iter()
        .flat_map(|tree| [tree.files.as_slice(), tree.folders.as_slice()])
        .collect::<Vec<_>>();
    let recent = recent
        .iter()
        .filter_map(|path| {
            trees
                .iter()
                .enumerate()
                .find_map(|(at, tree)| Some((at * 2, finder::relative(&tree.root, path)?)))
        })
        .collect::<Vec<_>>();
    finder::rank(&lists, query, &recent, LISTED)
        .into_iter()
        .map(|found| {
            let (tree, folder) = (&trees[found.root / 2], found.root % 2 == 1);
            let (above, name) = found.path.rsplit_once('/').unwrap_or(("", found.path));
            let here = found.root < 2;
            let path = if here {
                found.path.to_owned()
            } else {
                wsl::shown(&tree.root.join(found.path.replace('/', MAIN_SEPARATOR_STR)))
            };
            let end = if folder { "/" } else { "" };
            Item {
                glyph: if folder {
                    IconName::Folder
                } else {
                    file_icon(name)
                },
                text: name.to_owned(),
                detail: if here {
                    above.to_owned()
                } else {
                    format!("{}  {above}", files::name(&tree.root))
                },
                unchecked: false,
                value: named(&format!("{path}{end}")),
            }
        })
        .collect()
}

pub struct Asker {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    about: About,
    input: Entity<TextareaState>,
    targets: Vec<Target>,
    chosen: usize,
    background: bool,
    worktree: bool,
    account: Option<PathBuf>,
    name: Entity<InputState>,
    list: Option<List>,
    trees: Option<Arc<Vec<Tree>>>,
    picks: HashMap<Agent, Picks>,
    _reading: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<PaletteEvent> for Asker {}

impl Asker {
    pub fn new(
        desk: Entity<Desk>,
        about: About,
        running: Vec<Target>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .submit_on_enter(true)
                .placeholder("What should the agent do?")
        });
        input.update(cx, |state, cx| state.focus(window, cx));
        let subscription =
            cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => this.enter(window, cx),
                InputEvent::Blur => this.left(window, cx),
                InputEvent::Change => this.typed(cx),
                _ => {}
            });
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Name it (optional)"));
        let naming = cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.enter(window, cx),
            InputEvent::Blur => this.left(window, cx),
            _ => {}
        });
        let hub = desk.read(cx).hub.clone();
        let known = hub.read(cx);
        let targets = known
            .agents()
            .map(|agent| Target {
                to: To::New(agent),
                agent,
                name: format!("New {} session", agent.name()),
                detail: String::new(),
                cwd: None,
            })
            .chain(running)
            .take(MOST_ROWS)
            .collect::<Vec<_>>();
        let last = known.state.last_started.as_deref();
        let picks = Agent::ALL
            .into_iter()
            .filter_map(|agent| Some((agent, known.state.prompt_picks.get(agent.key())?.clone())))
            .collect();
        Self {
            chosen: targets
                .iter()
                .position(|target| Some(target.agent.key()) == last)
                .unwrap_or(0),
            hub,
            desk,
            about,
            input,
            targets,
            background: false,
            worktree: false,
            account: None,
            name,
            list: None,
            trees: None,
            picks,
            _reading: None,
            _subscriptions: [subscription, naming],
        }
    }

    pub fn in_background(
        &mut self,
        name: Option<String>,
        account: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(name) = name {
            self.name
                .update(cx, |input, cx| input.set_value(name, window, cx));
        }
        self.account = account;
        self.background = true;
        self.chosen = self
            .targets
            .iter()
            .position(|target| matches!(target.to, To::New(Agent::Claude)))
            .unwrap_or(self.chosen);
        cx.notify();
    }

    fn left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let inside = self.input.read(cx).focus_handle(cx).is_focused(window)
            || self.name.read(cx).focus_handle(cx).is_focused(window);
        if !inside {
            cx.emit(PaletteEvent::Closed);
        }
    }

    fn starts(&self) -> Option<Agent> {
        match self.targets.get(self.chosen)?.to {
            To::New(agent) => Some(agent),
            _ => None,
        }
    }

    fn folder(&self, cx: &App) -> Option<PathBuf> {
        self.about
            .folder
            .clone()
            .or_else(|| self.desk.read(cx).folder.clone())
    }

    fn typed(&mut self, cx: &mut Context<Self>) {
        let input = self.input.read(cx);
        let text = input.value();
        match mention(&text, input.cursor()) {
            Some(range) => self.find(text[range.start + 1..range.end].to_owned(), cx),
            None => self.list = None,
        }
        cx.notify();
    }

    fn find(&mut self, query: String, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let Some(folder) = self.folder(cx).filter(|_| hub.on("files")) else {
            return;
        };
        if self
            .list
            .as_ref()
            .is_none_or(|list| list.of != Listing::Files)
        {
            self.list = Some(List::new(Listing::Files, "Reading the files".to_owned()));
        }
        let Some(trees) = self.trees.clone() else {
            if self._reading.is_none() {
                let others = self.desk.read(cx).here();
                let reading = cx.background_spawn(async move {
                    let others = others.into_iter().filter(|other| *other != folder);
                    let mut roots = others.collect::<Vec<_>>();
                    roots.insert(0, folder);
                    roots.into_iter().map(Tree::read).collect::<Vec<_>>()
                });
                self._reading = Some(cx.spawn(async move |this, cx| {
                    let trees = reading.await;
                    this.update(cx, |this, cx| {
                        this.trees = Some(Arc::new(trees));
                        this.typed(cx);
                    })
                    .ok();
                }));
            }
            return;
        };
        let recent = hub.state.recent_files.clone();
        let finding = cx.background_spawn(async move { found(&trees, &query, &recent) });
        let finding = cx.spawn(async move |this, cx| {
            let items = finding.await;
            this.update(cx, |this, cx| {
                this.fill(items, "No file or folder has that name", 0, cx);
            })
            .ok();
        });
        if let Some(list) = &mut self.list {
            list._finding = Some(finding);
        }
    }

    fn fill(&mut self, items: Vec<Item>, note: &str, at: usize, cx: &mut Context<Self>) {
        if let Some(list) = &mut self.list {
            list.items = items;
            list.note = note.to_owned();
            list.at = at;
            list.scroll.scroll_to_item(at);
            cx.notify();
        }
    }

    fn offer(&mut self, what: What, cx: &mut Context<Self>) {
        let Some(agent) = self.starts() else {
            return;
        };
        let of = Listing::Options(what);
        if self.list.take().is_some_and(|list| list.of == of) {
            return cx.notify();
        }
        self.list = Some(List::new(of, format!("Asking {}", agent.name())));
        let home = self.hub.read(cx).paths.home.clone();
        let folder = self.folder(cx).unwrap_or_else(|| home.clone());
        let key = (agent, what, wsl::split(&folder).map(|(distro, _)| distro));
        if let Some(known) = cx.default_global::<Offered>().0.get(&key).cloned() {
            return self.show(agent, what, known, cx);
        }
        let asking =
            cx.background_spawn(async move { options::offered(agent, what, &folder, &home) });
        let finding = cx.spawn(async move |this, cx| {
            let offered = asking.await;
            this.update(cx, |this, cx| match offered {
                Ok(choices) => {
                    let known = &mut cx.default_global::<Offered>().0;
                    known.insert(key, choices.clone());
                    this.show(agent, what, choices, cx);
                }
                Err(problem) => this.fill(Vec::new(), &problem, 0, cx),
            })
            .ok();
        });
        if let Some(list) = &mut self.list {
            list._finding = Some(finding);
        }
        cx.notify();
    }

    fn own(&self, agent: Agent, cx: &App) -> Vec<String> {
        let args = &self.hub.read(cx).settings.agent_args;
        args.get(agent.key()).cloned().unwrap_or_default()
    }

    fn show(&mut self, agent: Agent, what: What, choices: Vec<Choice>, cx: &mut Context<Self>) {
        let none = Picks::default();
        let (name, unchecked) = match what {
            What::Model => ("Default".to_owned(), false),
            What::Permissions => none.shown(agent, &self.own(agent, cx)),
        };
        let picks = self.picks.get(&agent).unwrap_or(&none);
        let picked = match what {
            What::Model => &picks.model,
            What::Permissions => &picks.permissions,
        };
        let at = choices
            .iter()
            .position(|choice| Some(&choice.key) == picked.as_ref())
            .map_or(0, |at| at + 1);
        let items = std::iter::once(Choice {
            key: String::new(),
            name,
            about: format!("As {} is set up", agent.name()),
            unchecked,
        })
        .chain(choices)
        .map(|choice| Item {
            glyph: match what {
                _ if choice.unchecked => IconName::ShieldAlert,
                What::Model => agent.icon(),
                What::Permissions => IconName::Shield,
            },
            text: choice.name,
            detail: choice.about,
            unchecked: choice.unchecked,
            value: choice.key,
        })
        .collect();
        self.fill(items, "", at, cx);
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) -> bool {
        let Some(list) = self.list.as_mut().filter(|list| !list.items.is_empty()) else {
            return false;
        };
        list.at = (list.at as isize + by).rem_euclid(list.items.len() as isize) as usize;
        list.scroll.scroll_to_item(list.at);
        cx.notify();
        true
    }

    fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut list) = self.list.take() else {
            return;
        };
        let value = list.items.swap_remove(list.at).value;
        match (list.of, self.starts()) {
            (Listing::Files, _) => self.input.update(cx, |input, cx| {
                if let Some(range) = mention(&input.value(), input.cursor()) {
                    input.set_selected_range(range, cx);
                    input.replace(value, window, cx);
                }
            }),
            (Listing::Options(what), Some(agent)) => {
                let picks = self.picks.entry(agent).or_default();
                *match what {
                    What::Model => &mut picks.model,
                    What::Permissions => &mut picks.permissions,
                } = Some(value).filter(|value| !value.is_empty());
            }
            _ => {}
        }
        cx.notify();
    }

    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.list {
            Some(list) if !list.items.is_empty() => self.choose(window, cx),
            Some(list) if list.of != Listing::Files => {}
            _ => self.send(cx),
        }
    }

    fn turn(&mut self, by: isize, cx: &mut Context<Self>) {
        self.list = None;
        if !self.targets.is_empty() {
            self.chosen =
                (self.chosen as isize + by).rem_euclid(self.targets.len() as isize) as usize;
            cx.notify();
        }
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let request = self.input.read(cx).value().trim().to_owned();
        let Some(target) = self.targets.get(self.chosen).cloned() else {
            return;
        };
        if request.is_empty() {
            return;
        }
        let folder = self.folder(cx).filter(|folder| {
            !matches!(target.to, To::New(_))
                && target.cwd.as_ref() != Some(folder)
                && request.split_whitespace().any(|word| word.starts_with('@'))
        });
        let places = folder
            .map(|folder| format!("The paths after @ are in {}.", wsl::shown(&folder)))
            .unwrap_or_default();
        let text = [request, places, self.about.text.clone()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        match target.to {
            To::New(agent) => self.start(agent, &text, cx),
            To::Tab(id) => cx.emit(PaletteEvent::Chosen(Act::Type(id, text))),
            To::Listening(session, path) => {
                let sending = self.hub.read(cx).message(&session, path, text, cx);
                self.hub.update(cx, |_, cx| {
                    cx.spawn(async move |hub, cx| {
                        let sent = sending.await;
                        hub.update(cx, |hub, cx| match sent {
                            Ok(_) => hub.say(format!("Sent to {}", target.name), cx),
                            Err(problem) => hub.fail(problem, cx),
                        })
                        .ok();
                    })
                    .detach();
                });
                cx.emit(PaletteEvent::Closed);
            }
        }
    }

    fn start(&mut self, agent: Agent, text: &str, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let cwd = self.folder(cx).unwrap_or_else(|| hub.paths.home.clone());
        let picks = self.picks.get(&agent).cloned().unwrap_or_default();
        let name = Some(self.name.read(cx).value().trim().to_owned())
            .filter(|name| !name.is_empty() && agent == Agent::Claude);
        let background = self.background && agent == Agent::Claude;
        let prompt = match wsl::split(&cwd) {
            Some(_) => Ok(text.to_owned()),
            None => ask::for_agent(agent, &hub.paths.home, &hub.paths.data, text),
        };
        match prompt {
            Ok(prompt) => {
                self.hub.update(cx, |hub, cx| {
                    hub.state.last_started = Some(agent.key().to_owned());
                    let kept = picks.kept(agent);
                    hub.state.prompt_picks.insert(agent.key().to_owned(), kept);
                    hub.save_state(cx);
                });
                if background {
                    let start = Start {
                        prompt,
                        cwd,
                        name,
                        worktree: self.worktree,
                        account: self.account.clone(),
                        picks,
                        ..Start::default()
                    };
                    let desk = self.desk.clone();
                    self.hub
                        .update(cx, |hub, cx| hub.start_in_background(start, desk, cx));
                    return cx.emit(PaletteEvent::Closed);
                }
                self.hub.update(cx, |hub, _| hub.naming = name);
                cx.emit(PaletteEvent::Chosen(Act::Open(Open::Ask {
                    agent,
                    cwd,
                    prompt,
                    picks,
                })));
            }
            Err(problem) => self.hub.update(cx, |hub, cx| hub.fail(problem, cx)),
        }
    }

    fn ready(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        h_flex()
            .gap_1p5()
            .children(READY.into_iter().map(|(label, text)| {
                div()
                    .id(label)
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .border_color(ink.outline)
                    .cursor_pointer()
                    .text_size(px(12.))
                    .text_color(ink.muted)
                    .hover(|style| style.bg(ink.raised).text_color(ink.text))
                    .child(label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.input
                            .update(cx, |input, cx| input.set_value(text, window, cx));
                        this.send(cx);
                    }))
            }))
    }

    fn options(&self, agent: Agent, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let picks = self.picks.get(&agent).cloned().unwrap_or_default();
        let (permissions, unchecked) = picks.shown(agent, &self.own(agent, cx));
        let model = picks.model.unwrap_or_else(|| "Default".to_owned());
        let open = self.list.as_ref().map(|list| list.of);
        let pick = |id, label, value: String, unchecked: bool, keys, what: What| {
            pill(id, open == Some(Listing::Options(what)), cx)
                .min_w_0()
                .child(label)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(if unchecked { ink.danger } else { ink.text })
                        .child(value),
                )
                .child(icon(IconName::ChevronDown, 12.))
                .tooltip(move |window, cx| Tooltip::new(keys).build(window, cx))
        };
        let models = pick("model", "Model", model, false, "Alt+M", What::Model);
        let modes = pick(
            "permissions",
            "Permissions",
            permissions,
            unchecked,
            "Alt+P",
            What::Permissions,
        );
        h_flex()
            .gap_1p5()
            .child(models.on_click(cx.listener(|this, _, _, cx| this.offer(What::Model, cx))))
            .child(modes.on_click(cx.listener(|this, _, _, cx| this.offer(What::Permissions, cx))))
    }

    fn listed(&self, list: &List, cx: &mut Context<Self>) -> Stateful<Div> {
        let ink = ink(cx);
        v_flex()
            .id("list")
            .max_h(px(ROW * MOST_ROWS as f32))
            .overflow_y_scroll()
            .track_scroll(&list.scroll)
            .when(list.items.is_empty(), |this| {
                this.child(
                    h_flex()
                        .h(px(ROW))
                        .px_3()
                        .text_size(px(12.5))
                        .text_color(ink.muted)
                        .child(list.note.clone()),
                )
            })
            .children(list.items.iter().enumerate().map(|(at, item)| {
                let picked = at == list.at;
                let colour = match (item.unchecked, picked) {
                    (true, _) => ink.danger,
                    (false, true) => ink.text,
                    (false, false) => ink.muted,
                };
                h_flex()
                    .id(("item", at))
                    .h(px(ROW))
                    .flex_shrink_0()
                    .px_3()
                    .gap_2p5()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .text_size(px(13.))
                    .text_color(colour)
                    .when(picked, |this| this.bg(ink.overlay))
                    .hover(|style| style.bg(ink.raised))
                    .child(icon(item.glyph, 14.))
                    .child(div().flex_shrink_0().child(item.text.clone()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(ink.faint)
                            .child(item.detail.clone()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(list) = &mut this.list {
                            list.at = at;
                        }
                        this.choose(window, cx);
                    }))
            }))
    }

    fn claude(&self, cx: &mut Context<Self>) -> Div {
        let toggle = |id: &'static str, label: &'static str, on: bool| {
            pill(id, on, cx)
                .child(icon(if on { IconName::Check } else { IconName::Plus }, 12.))
                .child(label)
        };
        h_flex()
            .gap_1p5()
            .child(
                toggle("background", "Run in the background", self.background).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.background = !this.background;
                        cx.notify();
                    }),
                ),
            )
            .when(self.background, |this| {
                this.child(
                    toggle("worktree", "In its own worktree", self.worktree).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.worktree = !this.worktree;
                            cx.notify();
                        },
                    )),
                )
            })
            .child(div().flex_1().child(Input::new(&self.name).small()))
    }

    fn row(&self, at: usize, target: &Target, cx: &mut Context<Self>) -> Stateful<Div> {
        let ink = ink(cx);
        let picked = at == self.chosen;
        h_flex()
            .id(("target", at))
            .h(px(ROW))
            .px_3()
            .gap_2p5()
            .rounded(px(7.))
            .cursor_pointer()
            .text_size(px(13.))
            .text_color(if picked { ink.text } else { ink.muted })
            .when(picked, |this| this.bg(ink.overlay))
            .hover(|style| style.text_color(ink.text))
            .child(icon(target.agent.icon(), 14.))
            .child(div().min_w_0().truncate().child(target.name.clone()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(ink.faint)
                    .child(target.detail.clone()),
            )
            .when(picked, |this| this.child(icon(IconName::Check, 14.)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.chosen = at;
                cx.notify();
            }))
    }
}

fn pill(id: &'static str, on: bool, cx: &App) -> Stateful<Div> {
    let ink = ink(cx);
    h_flex()
        .id(id)
        .h(px(28.))
        .px_2p5()
        .gap_1p5()
        .rounded(px(7.))
        .border_1()
        .border_color(ink.outline)
        .cursor_pointer()
        .text_size(px(12.))
        .text_color(if on { ink.text } else { ink.muted })
        .when(on, |this| this.bg(ink.overlay))
        .hover(|style| style.text_color(ink.text))
}

impl Render for Asker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let targets = self.targets.clone();
        let starts = self.starts();
        v_flex()
            .key_context(PROMPT)
            .w(px(WIDTH))
            .p_4()
            .gap_3()
            .bg(cx.theme().popover)
            .border_1()
            .border_color(ink.outline_strong)
            .rounded(px(14.))
            .shadow_lg()
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                match &this.list {
                    Some(list) if !list.items.is_empty() => this.choose(window, cx),
                    _ => this.turn(1, cx),
                }
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &OutdentInline, _, cx| {
                this.turn(-1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                if this.step(-1, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                if this.step(1, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "escape" if this.list.take().is_some() => cx.notify(),
                    "escape" => cx.emit(PaletteEvent::Closed),
                    "m" if event.keystroke.modifiers == Modifiers::alt() => {
                        this.offer(What::Model, cx);
                    }
                    "p" if event.keystroke.modifiers == Modifiers::alt() => {
                        this.offer(What::Permissions, cx);
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .font_family(DISPLAY_FONT)
                            .font_semibold()
                            .text_size(px(15.))
                            .child("Ask an agent"),
                    )
                    .when(!self.about.label.is_empty(), |this| {
                        this.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .px_2()
                                .py_0p5()
                                .rounded(px(6.))
                                .bg(ink.raised)
                                .text_size(px(12.))
                                .text_color(ink.muted)
                                .child(self.about.label.clone()),
                        )
                    }),
            )
            .child(Textarea::new(&self.input))
            .when(!self.about.text.is_empty(), |this| {
                this.child(self.ready(cx))
            })
            .map(|this| match &self.list {
                Some(list) => this.child(self.listed(list, cx)),
                None => this.child(
                    v_flex().children(
                        targets
                            .iter()
                            .enumerate()
                            .map(|(at, target)| self.row(at, target, cx)),
                    ),
                ),
            })
            .children(starts.map(|agent| self.options(agent, cx)))
            .when(starts == Some(Agent::Claude), |this| {
                this.child(self.claude(cx))
            })
            .child(
                div()
                    .pt_3()
                    .border_t_1()
                    .border_color(ink.outline)
                    .text_size(px(11.5))
                    .text_color(ink.muted)
                    .child(match &self.list {
                        Some(list) if !list.items.is_empty() || list.of != Listing::Files => {
                            "Up and Down move    Enter picks    Esc goes back"
                        }
                        _ => "Tab changes who    @ names a file    Enter sends    Shift+Enter adds a line",
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Settings, State};
    use crate::theme;
    use crate::ui::{Paths, bind_keys};
    use gpui_kit::component::Root;
    use gpui_kit::component::input::Enter;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::cell::RefCell;
    use std::fs;
    use std::prelude::v1::test;
    use std::rc::Rc;
    use std::thread;
    use std::time::{Duration, Instant};

    #[track_caller]
    fn until(cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) {
        let started = Instant::now();
        loop {
            cx.run_until_parked();
            if done(cx) {
                return;
            }
            assert!(started.elapsed() < Duration::from_secs(20), "timed out");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[gpui_kit::test]
    fn files_and_options_are_picked_from_the_keyboard(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let folder = std::env::temp_dir().join(format!("lattice-asker-{}", std::process::id()));
        fs::create_dir_all(folder.join("src")).unwrap();
        fs::write(folder.join("src").join("forecast.rs"), "").unwrap();
        let choice = |key: &str, unchecked| Choice {
            key: key.to_owned(),
            name: key.to_owned(),
            about: String::new(),
            unchecked,
        };
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(Default::default(), cx);
            bind_keys(cx);
            let offered = &mut cx.default_global::<Offered>().0;
            offered.insert(
                (Agent::Claude, What::Model, None),
                vec![choice("opus", false)],
            );
            offered.insert(
                (Agent::Claude, What::Permissions, None),
                vec![choice("plan", false), choice("skip", true)],
            );
        });
        let paths = Paths {
            home: folder.clone(),
            beacon: folder.join("beacon"),
            data: folder.join("data"),
            settings: folder.join("settings.json"),
            state: folder.join("state.json"),
        };
        let settings = Settings {
            strata_url: "none".to_owned(),
            ..Settings::default()
        };
        let hub = cx.update(|cx| {
            cx.new(|cx| Hub::new(paths, settings, State::default(), false, false, cx))
        });
        hub.update(cx, |hub, _| hub.installed = vec![Agent::Claude]);
        let mut asker = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let desk = cx.new(|_| Desk::new(hub.clone()));
            let about = About {
                folder: Some(folder.clone()),
                ..About::default()
            };
            let view = cx.new(|cx| Asker::new(desk, about, Vec::new(), window, cx));
            asker = Some(view.clone());
            Root::new(view, window, cx)
        });
        let asker = asker.unwrap();
        let sent = Rc::new(RefCell::new(None));
        let heard = cx.update(|_, cx| {
            let sent = sent.clone();
            cx.subscribe(&asker, move |_, event: &PaletteEvent, _| {
                if let PaletteEvent::Chosen(Act::Open(open)) = event {
                    *sent.borrow_mut() = Some(open.clone());
                }
            })
        });
        let listed = |cx: &mut VisualTestContext| {
            asker.read_with(cx, |asker, _| {
                let list = asker.list.as_ref();
                list.map_or(0, |list| list.items.len())
            })
        };
        let text = |cx: &mut VisualTestContext| {
            asker.read_with(cx, |asker, cx| asker.input.read(cx).value().to_string())
        };

        let enter = Enter {
            secondary: false,
            shift: false,
        };

        cx.simulate_input("Read @fore");
        until(cx, |cx| listed(cx) == 1);
        cx.dispatch_action(enter.clone());
        assert_eq!(text(cx), "Read @src/forecast.rs ");
        cx.simulate_input("in @sr");
        until(cx, |cx| listed(cx) == 2);
        cx.simulate_keystrokes("escape");
        assert_eq!(listed(cx), 0);
        cx.simulate_input("c");
        until(cx, |cx| listed(cx) == 2);
        cx.simulate_keystrokes("tab");
        assert_eq!(text(cx), "Read @src/forecast.rs in @src/ ");

        cx.simulate_keystrokes("alt-m down");
        cx.dispatch_action(enter.clone());
        cx.simulate_keystrokes("alt-p down down");
        cx.dispatch_action(enter.clone());
        assert_eq!(listed(cx), 0);
        assert!(sent.borrow().is_none());
        cx.dispatch_action(enter);
        let picks = Picks {
            model: Some("opus".to_owned()),
            permissions: Some("skip".to_owned()),
        };
        assert!(matches!(
            sent.take(),
            Some(Open::Ask { prompt, picks: sent, .. })
                if prompt == "Read @src/forecast.rs in @src/" && sent == picks
        ));
        hub.read_with(cx, |hub, _| {
            let kept = &hub.state.prompt_picks["claude"];
            assert_eq!((&kept.model, &kept.permissions), (&picks.model, &None));
        });

        drop((asker, hub, heard));
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
        let started = Instant::now();
        while fs::remove_dir_all(&folder).is_err() {
            assert!(started.elapsed() < Duration::from_secs(10));
            thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn only_a_word_that_starts_with_an_at_sign_names_a_file() {
        let at = |text: &str| mention(text, text.len()).map(|range| text[range].to_owned());
        assert_eq!(at("Read @src/ma").as_deref(), Some("@src/ma"));
        assert_eq!(at("Read\n@").as_deref(), Some("@"));
        assert_eq!(at("é\u{a0}@é").as_deref(), Some("@é"));
        for other in ["", "Read ", "mail me@home", "@src/main.rs "] {
            assert_eq!(at(other), None, "{other}");
        }
        assert_eq!(mention("@src then", 2), Some(0..2));
    }

    #[test]
    fn a_file_outside_the_folder_is_named_in_full() {
        let tree = |root: &str, files: &[&str]| {
            let files = files.iter().map(|&file| file.to_owned());
            let files = files.collect::<Vec<_>>();
            Tree {
                root: PathBuf::from(root),
                folders: finder::folders(&files),
                files,
            }
        };
        let trees = [
            tree("orchard", &["src/my notes.md", "src/main.rs"]),
            tree("tidepool", &["chart/main.ts"]),
        ];
        let values = |query: &str| {
            let found = found(&trees, query, &[]);
            found.into_iter().map(|item| item.value).collect::<Vec<_>>()
        };
        let outside = Path::new("tidepool").join("chart").join("main.ts");
        assert_eq!(
            values("main"),
            [
                "@src/main.rs ".to_owned(),
                format!("@{} ", outside.display())
            ]
        );
        assert_eq!(values("notes"), ["@\"src/my notes.md\" "]);
        assert_eq!(values("sr")[0], "@src/ ");
    }

    #[test]
    fn what_a_question_is_about_reads_as_a_sentence() {
        let path = Path::new("C:/work/orchard/src/forecast.rs");
        assert_eq!(
            About::file(path, Some((4, 9))).text,
            "This is about C:/work/orchard/src/forecast.rs, lines 4 to 9."
        );
        assert_eq!(About::file(path, Some((4, 4))).label, "forecast.rs, line 4");
        assert_eq!(About::file(path, None).label, "forecast.rs");
        assert_eq!(
            About::files(&[PathBuf::from("a.rs"), PathBuf::from("b")]).text,
            "This is about these files and folders:\n\n- a.rs\n- b"
        );
    }

    #[test]
    fn selected_text_is_named_by_its_lines_and_quoted_only_when_unsaved() {
        let (path, text) = (Path::new("a.rs"), "one\ntwo\nthree\nfour\n");
        let about = |range, unsaved| About::selected(path, text, range, unsaved);
        assert_eq!(about(4..14, false).label, "a.rs, lines 2 to 3");
        assert_eq!(about(5..6, false).text, "This is about a.rs, line 2.");
        assert_eq!(about(3..4, false).label, "a.rs");
        assert!(about(4..7, true).text.ends_with("read:\n\ntwo"));
    }
}
