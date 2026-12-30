use super::desk::Desk;
use super::find_box::Placed;
use super::handover::hand_over;
use super::parts::{HubExt, Pressed, after, button, quiet, spawn_then, tip};

use super::list::counted_problems;
use super::palette::{Act, Glyph, PaletteEvent};
use super::picker::{self, Files, Found, Item, List, MOST_ROWS, NO_FILE, ROW, Spot, mention, shut};
use super::saying::as_a_prompt;
use super::session::PROMPT;
use super::workspace::SetUpAgents;
use super::{Hub, Open, icon};
use crate::agents::background::Start;
use crate::agents::options::{Choice, Picks, What};
use crate::agents::{Agent, SessionRecord};
use crate::ask;
use crate::files;

use crate::live::InBeacon;
use crate::theme::{DISPLAY_FONT, corner, ink};
use crate::unfinished::Place;
use crate::wsl;
use beacon_core::prompts::PromptPath;
use gpui_kit::assets::IconName;
use gpui_kit::base::Placement;
use gpui_kit::component::input::{
    Enter, IndentInline, Input, InputEvent, InputState, MoveDown, MoveUp, OutdentInline, Textarea,
    TextareaState,
};
use gpui_kit::component::{ActiveTheme, ElementExt, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

const WIDTH: f32 = 620.;

pub const LINES_SENT: usize = 120;
const PROBLEMS_SENT: usize = 40;
const ABOUT: &str = "This is about";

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
    pub request: String,
    pub folder: Option<PathBuf>,
    pub file: Option<PathBuf>,
}

impl About {
    pub fn text(from: &str, text: &str) -> Self {
        Self {
            label: format!("Text from {from}"),
            text: format!("This is about this text from {from}:\n\n{}", text.trim()),
            ..Self::default()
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
            text: format!("{ABOUT} {}{place}.", wsl::shown(path)),
            file: Some(path.to_owned()),
            ..Self::default()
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
            ..Self::default()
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
            ..Self::default()
        }
    }

    pub fn conflicts(path: &Path, root: &Path) -> Self {
        let about = Self::file(path, None);
        Self {
            text: format!("{} Git left conflicts in it.", about.text),
            request: "Solve the conflicts in this file. Keep what both sides wanted, and ask me where that is not possible.".to_owned(),
            folder: Some(root.to_owned()),
            ..about
        }
    }

    pub fn review(label: String, what: &str, root: &Path) -> Self {
        Self {
            label,
            text: format!("{what} The repository is {}.", wsl::shown(root)),
            request: "Review this. Look for bugs, for cases it misses and for code that is hard to follow. Name the file and line of each finding, the worst first, and change nothing.".to_owned(),
            folder: Some(root.to_owned()),
            ..Self::default()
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
        Self::lines(path, (first, last), unsaved.then_some(chosen))
    }

    pub fn lines(path: &Path, lines: (usize, usize), unsaved: Option<&str>) -> Self {
        let mut about = Self::file(path, Some(lines));
        if let Some(chosen) = unsaved {
            about.text += &format!(" The file on disk is older. The lines read:\n\n{chosen}");
        }
        about
    }

    pub fn beside(&self) -> String {
        let what = self.text.strip_prefix(ABOUT).unwrap_or(&self.text);
        format!("<open_file>\nOpen beside this conversation:{what}\n</open_file>")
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

#[derive(Clone, Copy, Debug, PartialEq)]
enum Listing {
    Files,
    Options(What),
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
    list: Option<List<Listing>>,
    gone: Option<List<Listing>>,
    places: [Placed; 3],
    files: Entity<Files>,
    picks: HashMap<Agent, Picks>,
    continues: Option<SessionRecord>,
    handing: Option<Task<()>>,
    _subscriptions: [Subscription; 3],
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
        let needs_ctrl = desk.read(cx).hub.read(cx).settings.ctrl_enter_sends;
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .submit_on_enter(!needs_ctrl)
                .placeholder("What should the agent do?")
        });
        input.update(cx, |state, cx| state.focus(window, cx));
        let subscription =
            cx.subscribe_in(
                &input,
                window,
                move |this, _, event, window, cx| match event {
                    InputEvent::PressEnter {
                        secondary,
                        shift: false,
                    } if *secondary || !needs_ctrl => this.enter(cx),
                    InputEvent::Blur => this.left(window, cx),
                    InputEvent::Change => this.typed(cx),
                    _ => {}
                },
            );
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Name (optional)"));
        let naming = cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.enter(cx),
            InputEvent::Blur => this.left(window, cx),
            _ => {}
        });
        let files = cx.new(|_| Files::default());
        let finding = cx.subscribe(&files, |this, _, Found(items), cx| {
            if let Some(list) = this.list.as_mut().filter(|list| list.of == Listing::Files) {
                list.fill(items.clone(), NO_FILE, 0);
                cx.notify();
            }
        });
        let hub = desk.read(cx).hub.clone();
        let known = hub.read(cx);
        let targets = known
            .agents()
            .map(|agent| Target {
                to: To::New(agent),
                agent,
                name: agent.unnamed(),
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
        let this = Self {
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
            gone: None,
            places: Default::default(),
            files,
            picks,
            continues: None,
            handing: None,
            _subscriptions: [subscription, naming, finding],
        };
        this.begin(window, cx);
        this
    }

    fn place(&self, cx: &App) -> Place {
        match &self.about.file {
            Some(path) if self.about.request.is_empty() => Place::File { path: path.clone() },
            _ => Place::Question {
                folder: self.folder(cx),
                about: format!(
                    "{}\n{}\n{:x}",
                    self.about.label,
                    self.about.request,
                    files::hashed(&self.about.text)
                ),
            },
        }
    }

    fn begin(&self, window: &mut Window, cx: &mut Context<Self>) {
        let kept = self.hub.read(cx).unfinished(&self.place(cx));
        let text = kept.unwrap_or(&self.about.request).to_owned();
        self.input.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.replace(text, window, cx);
        });
    }

    fn request(&self, cx: &App) -> String {
        self.input.read(cx).value().trim().to_owned()
    }

    fn sent_in(&self, text: &str, cx: &App) -> Option<(Place, String)> {
        let request = self.request(cx);
        text.starts_with(&request)
            .then(|| (self.place(cx), request))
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

    pub fn write(&self, words: &str, window: &mut Window, cx: &mut Context<Self>) {
        let written = self.request(cx);
        if written.contains(words.trim()) {
            return;
        }
        let between = if written.is_empty() { "" } else { "\n\n" };
        self.input.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.replace(format!("{written}{between}{words}"), window, cx);
        });
    }

    #[cfg(test)]
    pub fn written(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    pub fn continues(
        &mut self,
        session: SessionRecord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.about.request = "Continue this work.".to_owned();
        self.begin(window, cx);
        self.targets
            .sort_by_key(|target| target.agent == session.agent);
        self.chosen = 0;
        self.continues = Some(session);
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
        let place = self.place(cx);
        let input = self.input.read(cx);
        let text = input.value();
        let kept = if text == self.about.request {
            ""
        } else {
            text.as_ref()
        };
        self.hub
            .update(cx, |hub, cx| hub.keep_unfinished(place, kept, cx));
        let input = self.input.read(cx);
        match mention(&text, input.cursor()) {
            Some(range) => self.find(text[range.start + 1..range.end].to_owned(), cx),
            None => {
                self.shut();
            }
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
        let recent = hub.state.recent_files.clone();
        let desk = self.desk.clone();
        let others = desk.read(cx).here();
        self.files.update(cx, |files, cx| {
            let roots = || {
                let others = others.into_iter().filter(|other| *other != folder);
                std::iter::once(folder.clone()).chain(others).collect()
            };
            files.find(query, roots, recent, cx);
        });
    }

    fn offer(&mut self, what: What, cx: &mut Context<Self>) {
        let Some(agent) = self.starts() else {
            return;
        };
        let of = Listing::Options(what);
        if self.list.as_ref().is_some_and(|list| list.of == of) {
            self.shut();
            return cx.notify();
        }
        let home = self.hub.read(cx).paths.home.clone();
        let folder = self.folder(cx).unwrap_or_else(|| home.clone());
        self.list = Some(List::new(of, format!("Asking {}", agent.name())));
        let asking = match picker::offered(agent, what, folder, home, cx) {
            Ok(known) => return self.show(agent, what, known, cx),
            Err(asking) => asking,
        };
        let finding = after(asking, cx, move |this, offered, cx| {
            match (offered, &mut this.list) {
                (Ok(choices), _) => this.show(agent, what, choices, cx),
                (Err(problem), Some(list)) => list.fill(Vec::new(), &problem, 0),
                _ => {}
            }
            cx.notify();
        });
        if let Some(list) = &mut self.list {
            list.finding = Some(finding);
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
            about: format!("Use current {} settings", agent.name()),
            unchecked,
        })
        .chain(choices)
        .map(|choice| Item {
            glyph: Glyph::Named(match what {
                _ if choice.unchecked => IconName::ShieldAlert,
                What::Model => agent.icon(),
                What::Permissions => IconName::Shield,
            }),
            text: choice.name,
            detail: choice.about,
            unchecked: choice.unchecked,
            value: choice.key,
        })
        .collect();
        if let Some(list) = &mut self.list {
            list.fill(items, "", at);
            list.chosen = Some(at);
            cx.notify();
        }
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) -> bool {
        let stepped = self.list.as_mut().is_some_and(|list| list.step(by));
        if stepped {
            cx.notify();
        }
        stepped
    }

    fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = self.list.as_ref().and_then(|list| {
            let item = list.items.get(list.at)?;
            Some((list.of, item.value.clone()))
        });
        self.shut();
        let Some((of, value)) = picked else {
            return;
        };
        match (of, self.starts()) {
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

    fn enter(&mut self, cx: &mut Context<Self>) {
        if self
            .list
            .as_ref()
            .is_none_or(|list| list.of == Listing::Files)
        {
            self.send(cx);
        }
    }

    fn shut(&mut self) -> bool {
        shut(&mut self.list, &mut self.gone)
    }

    fn place_of(&self, of: Listing) -> &Placed {
        &self.places[match of {
            Listing::Files => 0,
            Listing::Options(What::Model) => 1,
            Listing::Options(What::Permissions) => 2,
        }]
    }

    fn click_past(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let own = self.list.as_ref().map(|list| self.place_of(list.of).get());
        if own.is_some_and(|own| !own.contains(&at)) && self.shut() {
            cx.notify();
        }
    }

    fn floating(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Deferred> {
        let of = self.list.as_ref().or(self.gone.as_ref())?.of;
        let place = self.place_of(of).get();
        let spot = match of {
            Listing::Files => Spot::along(0, place, Placement::Bottom, window),
            Listing::Options(what) => {
                Spot::at_button(1 + what as usize, place, Placement::Bottom, 560., window)
            }
        };
        let (chooses, leaves) = (cx.weak_entity(), cx.weak_entity());
        picker::floats(
            self.list.as_ref(),
            &mut self.gone,
            spot,
            move |at, window, cx| {
                chooses
                    .update(cx, |this, cx| {
                        if let Some(list) = &mut this.list {
                            list.at = at;
                            this.choose(window, cx);
                        }
                    })
                    .ok();
            },
            move |at, cx| {
                leaves.update(cx, |this, cx| this.click_past(at, cx)).ok();
            },
            window,
            cx,
        )
    }

    fn turn(&mut self, by: isize, cx: &mut Context<Self>) {
        self.shut();
        if !self.targets.is_empty() {
            self.chosen =
                (self.chosen as isize + by).rem_euclid(self.targets.len() as isize) as usize;
            cx.notify();
        }
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let request = self.request(cx);
        let Some(target) = self.targets.get(self.chosen).cloned() else {
            return;
        };
        if request.is_empty() || self.handing.is_some() {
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
        let text = [request.clone(), places, self.about.text.clone()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        match target.to {
            To::New(agent) => match self.continues.clone() {
                Some(session) => self.hand(agent, session, text, cx),
                None => self.start(agent, text, cx),
            },
            To::Tab(id) => {
                let place = self.place(cx);
                self.hub
                    .update(cx, |hub, cx| hub.used(&place, &request, cx));
                cx.emit(PaletteEvent::Chosen(Act::Type(id, text)));
            }
            To::Listening(session, path) => {
                let sending = self.hub.read(cx).message(&session, path, text, cx);
                let place = self.place(cx);
                self.hub.update(cx, |_, cx| {
                    after(sending, cx, move |hub, sent, cx| match sent {
                        Ok(_) => {
                            hub.used(&place, &request, cx);
                            hub.say(format!("Sent to {}", target.name), cx);
                        }
                        Err(problem) => hub.fail(problem, cx),
                    })
                    .detach();
                });
                cx.emit(PaletteEvent::Closed);
            }
        }
    }

    fn hand(&mut self, agent: Agent, session: SessionRecord, text: String, cx: &mut Context<Self>) {
        let data = self.hub.read(cx).paths.data.clone();
        let reader = self.folder(cx);
        let handing = async move { hand_over(&session, &data, reader.as_deref()) };
        self.handing = Some(spawn_then(cx, handing, move |this, told, cx| {
            this.handing = None;
            match told {
                Ok(told) => this.start(agent, format!("{text}\n\n{told}"), cx),
                Err(problem) => this.hub.fail(problem, cx),
            }
        }));
    }

    fn start(&mut self, agent: Agent, text: String, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let cwd = self.folder(cx).unwrap_or_else(|| hub.paths.home.clone());
        let picks = self.picks.get(&agent).cloned().unwrap_or_default();
        let name = Some(self.name.read(cx).value().trim().to_owned())
            .filter(|name| !name.is_empty() && agent == Agent::Claude);
        let background = self.background && agent == Agent::Claude;
        let sent = self.sent_in(&text, cx);
        let text = as_a_prompt(text);
        let prompt = match wsl::split(&cwd) {
            Some(_) => Ok(text),
            None => ask::for_agent(agent, &hub.paths.home, &hub.paths.data, &text),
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
                        .update(cx, |hub, cx| hub.start_in_background(start, desk, sent, cx));
                    return cx.emit(PaletteEvent::Closed);
                }
                self.hub.update(cx, |hub, cx| {
                    if let Some((place, request)) = sent {
                        hub.used(&place, &request, cx);
                    }
                    hub.naming = name;
                });
                cx.emit(PaletteEvent::Chosen(Act::Open(Open::Ask {
                    agent,
                    cwd,
                    prompt,
                    picks,
                })));
            }
            Err(problem) => self.hub.fail(problem, cx),
        }
    }

    fn ready(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        h_flex()
            .gap_1p5()
            .children(READY.into_iter().map(|(label, text)| {
                div()
                    .id(label)
                    .pressable(label, ink)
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
            let placed = self.place_of(Listing::Options(what)).clone();
            pill(id, open == Some(Listing::Options(what)), cx)
                .relative()
                .on_prepaint(move |place, _, _| placed.set(place))
                .pressable(format!("{label}: {value}"), ink)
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
                .tooltip(tip(keys))
                .on_click(cx.listener(move |this, _, _, cx| this.offer(what, cx)))
        };
        h_flex()
            .gap_1p5()
            .child(pick("model", "Model", model, false, "Alt+M", What::Model))
            .child(pick(
                "permissions",
                "Permissions",
                permissions,
                unchecked,
                "Alt+P",
                What::Permissions,
            ))
    }

    fn claude(&self, cx: &mut Context<Self>) -> Div {
        let toggle = |id: &'static str, label: &'static str, on: bool| {
            pill(id, on, cx)
                .pressable(label, ink(cx))
                .aria_selected(on)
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
                    toggle("worktree", "Separate worktree", self.worktree).on_click(cx.listener(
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
            .named(target.name.clone())
            .aria_selected(picked)
            .h(px(ROW))
            .px_3()
            .gap_2p5()
            .rounded(corner(7.))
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
        .rounded(corner(7.))
        .border_1()
        .border_color(ink.outline)
        .cursor_pointer()
        .text_size(px(12.))
        .text_color(if on { ink.text } else { ink.muted })
        .when(on, |this| this.bg(ink.overlay))
        .hover(|style| style.text_color(ink.text))
}

impl Render for Asker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let targets = self.targets.clone();
        let starts = self.starts();
        let floating = self.floating(window, cx);
        let written = self.place_of(Listing::Files).clone();
        v_flex()
            .key_context(PROMPT)
            .w(px(WIDTH))
            .p_4()
            .gap_3()
            .bg(cx.theme().popover)
            .border_1()
            .border_color(ink.outline_strong)
            .rounded(corner(14.))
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
            .capture_action(cx.listener(|this, enter: &Enter, window, cx| {
                let list = this.list.as_ref().filter(|_| !enter.shift);
                if list.is_some_and(|list| !list.items.is_empty()) {
                    this.choose(window, cx);
                    cx.stop_propagation();
                }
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
                    "escape" if this.shut() => cx.notify(),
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
                                .rounded(corner(6.))
                                .bg(ink.raised)
                                .text_size(px(12.))
                                .text_color(ink.muted)
                                .child(self.about.label.clone()),
                        )
                    }),
            )
            .child(
                div()
                    .relative()
                    .on_prepaint(move |place, _, _| written.set(place))
                    .child(Textarea::new(&self.input)),
            )
            .when(
                !self.about.text.is_empty() && self.about.request.is_empty(),
                |this| this.child(self.ready(cx)),
            )
            .map(|this| match targets.is_empty() {
                true => this.child(
                    h_flex()
                        .gap_3()
                        .child(quiet(13., "Install or turn on an agent to continue", cx))
                        .child(button("set-up-agents", "Set up your agents").on_click(
                            cx.listener(|_, _, _, cx| {
                                cx.emit(PaletteEvent::Chosen(Act::Dispatch(Box::new(
                                    SetUpAgents,
                                ))));
                            }),
                        )),
                ),
                false => this.child(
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
                            "↑ ↓ Navigate    Enter Select    Esc Back"
                        }
                        _ if self.desk.read(cx).hub.read(cx).settings.ctrl_enter_sends => {
                            "Tab Switch recipient    @ Name a file    Ctrl+Enter Send    Enter New line"
                        }
                        _ => "Tab Switch recipient    @ Name a file    Enter Send    Shift+Enter New line",
                    }),
            )
            .children(floating)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Settings, State};
    use crate::theme;
    use crate::ui::picker::Offered;
    use crate::ui::session::tests::Told;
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
        cx.update(|_, cx| {
            asker.update(cx, |asker, cx| {
                asker.start(Agent::Claude, "--help me".to_owned(), cx)
            });
        });
        assert!(matches!(sent.take(), Some(Open::Ask { prompt, .. }) if prompt == " --help me"));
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

    #[gpui_kit::test]
    fn a_request_that_is_ready_stands_in_the_box_to_be_changed_and_sent(cx: &mut TestAppContext) {
        let told = Told::new("ready", cx);
        let hub = told.hub.clone();
        let sent = Rc::new(RefCell::new(None));
        let (asker, heard) = told.cx.update(|window, cx| {
            hub.update(cx, |hub, _| hub.installed = vec![Agent::Codex]);
            let desk = cx.new(|_| Desk::new(hub.clone()));
            let about = About::conflicts(
                Path::new("C:/work/orchard/gate.md"),
                Path::new("C:/work/orchard"),
            );
            let asker = cx.new(|cx| Asker::new(desk, about, Vec::new(), window, cx));
            let sent = sent.clone();
            let heard = cx.subscribe(&asker, move |_, event: &PaletteEvent, _| {
                if let PaletteEvent::Chosen(Act::Open(open)) = event {
                    *sent.borrow_mut() = Some(open.clone());
                }
            });
            asker.update(cx, |asker, cx| {
                assert!(
                    asker
                        .input
                        .read(cx)
                        .value()
                        .starts_with("Solve the conflicts")
                );
                asker
                    .input
                    .update(cx, |input, cx| input.insert(" Go on.", window, cx));
                asker.send(cx);
            });
            (asker, heard)
        });
        assert!(matches!(
            sent.take(),
            Some(Open::Ask { agent: Agent::Codex, prompt, cwd, .. })
                if prompt.starts_with("Solve the conflicts")
                    && prompt.ends_with("possible. Go on.\n\nThis is about C:/work/orchard/gate.md. Git left conflicts in it.")
                    && cwd == Path::new("C:/work/orchard")
        ));
        drop((asker, heard, hub));
        told.end();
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

    #[gpui_kit::test]
    fn a_question_waits_for_the_same_file_until_it_is_sent(cx: &mut TestAppContext) {
        let mut told = Told::new("unasked", cx);
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, _| hub.installed = vec![Agent::Codex]);
        let (gate, root) = (
            Path::new("C:/work/orchard/gate.md"),
            Path::new("C:/work/orchard"),
        );
        let opened = |about: About, told: &mut Told| {
            let hub = hub.clone();
            told.cx.update(|window, cx| {
                let desk = cx.new(|_| Desk::new(hub));
                cx.new(|cx| Asker::new(desk, about, Vec::new(), window, cx))
            })
        };
        let written = |asker: &Entity<Asker>, told: &mut Told| {
            asker.read_with(told.cx, |asker, cx| asker.written(cx))
        };
        let first = opened(About::file(gate, Some((4, 9))), &mut told);
        told.show(&first);
        told.cx.simulate_input("Why so low?");
        told.cx.run_until_parked();
        let other = opened(
            About::file(Path::new("C:/work/orchard/post.md"), None),
            &mut told,
        );
        let solving = opened(About::conflicts(gate, root), &mut told);
        let several = |names: [&str; 2]| About::files(&names.map(|name| root.join(name)));
        let pair = opened(several(["gate.md", "post.md"]), &mut told);
        pair.update(told.cx, |asker, cx| {
            let place = asker.place(cx);
            asker.hub.update(cx, |hub, cx| {
                hub.keep_unfinished(place, "Are they alike?", cx)
            });
        });
        let same = opened(several(["gate.md", "post.md"]), &mut told);
        let unlike = opened(several(["gate.md", "wall.md"]), &mut told);
        assert_eq!(written(&same, &mut told), "Are they alike?");
        assert_eq!(written(&unlike, &mut told), "");
        hub.update(told.cx, |hub, cx| {
            hub.forget_unfinished(|place| matches!(place, Place::Question { .. }), cx)
        });
        let again = opened(About::file(gate, None), &mut told);
        assert_eq!(written(&other, &mut told), "");
        assert!(written(&solving, &mut told).starts_with("Solve the conflicts"));
        assert_eq!(written(&again, &mut told), "Why so low?");
        told.cx.update(|window, cx| {
            again.update(cx, |asker, cx| {
                asker.write("Paint it", window, cx);
                asker.write("Paint it", window, cx);
            });
        });
        told.cx.run_until_parked();
        assert_eq!(written(&again, &mut told), "Why so low?\n\nPaint it");
        again.update(told.cx, |asker, cx| asker.send(cx));
        told.cx.run_until_parked();
        let last = opened(About::file(gate, None), &mut told);
        assert_eq!(written(&last, &mut told), "");
        assert!(hub.read_with(told.cx, |hub, _| hub.state.unfinished.is_empty()));
        drop((first, other, solving, pair, same, unlike, again, last, hub));
        told.end();
    }
}
