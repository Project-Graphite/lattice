mod tabs;

use super::changes::{ChangesTab, What};
use super::explorer::{Explorer, ExplorerEvent};
use super::home::Home;
use super::launcher::Launcher;
use super::motion::{fade, glide, rise, slide_in, working};
use super::notes::{Here, NotesPanel};
use super::notifier::{Notifier, NotifierEvent};
use super::palette::{Act, Choice, Glyph, Kind, Mode, Palette, PaletteEvent};
use super::preferences::Preferences;
use super::service_log::ServiceLog;
use super::services::ServicesPanel;
use super::session::{SessionEvent, SessionTab};
use super::sessions::{SessionsEvent, SessionsPanel};
use super::source::{SourceEvent, SourcePanel};
use super::suite::SuitePage;
use super::usage::UsageTab;
use super::viewer::{FileEvent, FileTab};
use super::web::{self, WebEvent, WebTab};
use super::{Hub, HubEvent, Open, agent_icon, icon, meter, state_mark};
use crate::agents::Agent;
use crate::beacon::Source;
use crate::devsuite::ServiceState;
use crate::files;
use crate::frame::Frame;
use crate::git;
use crate::live::Activity;
use crate::settings::{SavedTab, WindowPlace};
use crate::theme::{self, ink};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Duration;

const MESSAGE_FOR: Duration = Duration::from_secs(7);
const CLOSED_KEPT: usize = 20;
const BOTH_PANELS_FIT: Pixels = px(1_024.);
const SHIFT: f32 = 18.;
const RAIL_BUTTON: f32 = 34.;
const RAIL_STEP: f32 = 38.;
const RAIL_EDGE: f32 = 8.;

actions!(
    lattice,
    [
        Search,
        SwitchFolder,
        ChooseFolder,
        NewSession,
        NewTerminal,
        NewNote,
        NewWebTab,
        CloseTab,
        ReopenTab,
        NextTab,
        PreviousTab,
        ShowOverview,
        ShowSessions,
        ShowFiles,
        ShowGit,
        ShowServices,
        ShowUsage,
        ShowPreferences,
        ShowStrata,
        TogglePanel,
        ToggleNotes,
        SendToStrata,
        Save,
    ]
);

#[derive(Clone, PartialEq, Action)]
#[action(namespace = lattice, no_json)]
pub struct GoToTab(usize);

pub fn bind_keys(cx: &mut App) {
    const ANY: Option<&str> = Some("Workspace");
    const NOT_TERMINAL: Option<&str> = Some("Workspace && !Terminal");
    cx.bind_keys([
        KeyBinding::new("ctrl-k", Search, NOT_TERMINAL),
        KeyBinding::new("ctrl-shift-k", Search, ANY),
        KeyBinding::new("ctrl-shift-p", Search, ANY),
        KeyBinding::new("ctrl-n", NewSession, NOT_TERMINAL),
        KeyBinding::new("ctrl-shift-n", NewSession, ANY),
        KeyBinding::new("ctrl-t", NewTerminal, NOT_TERMINAL),
        KeyBinding::new("ctrl-alt-t", NewTerminal, ANY),
        KeyBinding::new("ctrl-shift-t", ReopenTab, ANY),
        KeyBinding::new("ctrl-w", CloseTab, NOT_TERMINAL),
        KeyBinding::new("ctrl-shift-w", CloseTab, ANY),
        KeyBinding::new("ctrl-tab", NextTab, ANY),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, ANY),
        KeyBinding::new("ctrl-b", TogglePanel, NOT_TERMINAL),
        KeyBinding::new("ctrl-shift-b", TogglePanel, ANY),
        KeyBinding::new("ctrl-j", ToggleNotes, NOT_TERMINAL),
        KeyBinding::new("ctrl-shift-j", ToggleNotes, ANY),
        KeyBinding::new("ctrl-shift-y", SendToStrata, ANY),
        KeyBinding::new("ctrl-shift-s", ShowSessions, ANY),
        KeyBinding::new("ctrl-shift-e", ShowFiles, ANY),
        KeyBinding::new("ctrl-shift-g", ShowGit, ANY),
        KeyBinding::new("ctrl-shift-d", ShowServices, ANY),
        KeyBinding::new("ctrl-s", Save, NOT_TERMINAL),
    ]);
    cx.bind_keys(
        [
            "ctrl-1", "ctrl-2", "ctrl-3", "ctrl-4", "ctrl-5", "ctrl-6", "ctrl-7", "ctrl-8",
            "ctrl-9",
        ]
        .into_iter()
        .zip(1..)
        .map(|(keys, at)| KeyBinding::new(keys, GoToTab(at), ANY)),
    );
}

fn bring_forward(window: &Window, cx: &App) {
    if let Some(frame) = Frame::of(window) {
        cx.spawn(async move |_| frame.bring_forward()).detach();
    }
}

fn commands() -> Vec<(IconName, &'static str, Box<dyn Action>)> {
    vec![
        (IconName::Plus, "New tab", Box::new(NewSession)),
        (
            IconName::SquareTerminal,
            "New terminal",
            Box::new(NewTerminal),
        ),
        (IconName::Globe, "New web tab", Box::new(NewWebTab)),
        (IconName::SquarePen, "New note", Box::new(NewNote)),
        (IconName::House, "Overview", Box::new(ShowOverview)),
        (IconName::Layers, "Open Strata", Box::new(ShowStrata)),
        (
            IconName::NotebookPen,
            "Send selection to Strata",
            Box::new(SendToStrata),
        ),
        (IconName::ChartColumn, "Usage", Box::new(ShowUsage)),
        (IconName::Settings, "Settings", Box::new(ShowPreferences)),
        (
            IconName::FolderOpen,
            "Change folder",
            Box::new(SwitchFolder),
        ),
        (
            IconName::MessageSquareText,
            "Show sessions",
            Box::new(ShowSessions),
        ),
        (IconName::FolderTree, "Show files", Box::new(ShowFiles)),
        (IconName::GitBranch, "Show Git", Box::new(ShowGit)),
        (
            IconName::ServerCog,
            "Show dev suite",
            Box::new(ShowServices),
        ),
        (
            IconName::NotebookPen,
            "Show or hide notes",
            Box::new(ToggleNotes),
        ),
        (
            IconName::PanelLeft,
            "Show or hide the side panel",
            Box::new(TogglePanel),
        ),
        (
            IconName::Undo2,
            "Reopen the last closed tab",
            Box::new(ReopenTab),
        ),
    ]
}

#[derive(Clone, Copy, PartialEq)]
enum Panel {
    Sessions,
    Files,
    Git,
    Services,
}

impl Panel {
    const ALL: [(Self, &'static str); 4] = [
        (Self::Sessions, "sessions"),
        (Self::Files, "files"),
        (Self::Git, "git"),
        (Self::Services, "services"),
    ];

    fn key(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(panel, _)| *panel == self)
            .map_or("sessions", |(_, key)| key)
    }

    fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|(_, known)| *known == key)
            .map(|(panel, _)| *panel)
    }
}

#[derive(Clone)]
enum View {
    Session(Entity<SessionTab>),
    File(Entity<FileTab>),
    Web(Entity<WebTab>),
    Strata(Entity<WebTab>),
    Changes(Entity<ChangesTab>),
    Log(Entity<ServiceLog>),
    Usage(Entity<UsageTab>),
    Preferences(Entity<Preferences>),
    Suite(Entity<SuitePage>),
}

impl View {
    fn element(&self) -> AnyElement {
        match self {
            Self::Session(view) => view.clone().into_any_element(),
            Self::File(view) => view.clone().into_any_element(),
            Self::Web(view) | Self::Strata(view) => view.clone().into_any_element(),
            Self::Changes(view) => view.clone().into_any_element(),
            Self::Log(view) => view.clone().into_any_element(),
            Self::Usage(view) => view.clone().into_any_element(),
            Self::Preferences(view) => view.clone().into_any_element(),
            Self::Suite(view) => view.clone().into_any_element(),
        }
    }

    fn glyph(&self, cx: &App) -> Glyph {
        Glyph::Named(match self {
            Self::Session(view) => match view.read(cx).agent {
                Some(agent) => return Glyph::Agent(agent),
                None => IconName::SquareTerminal,
            },
            Self::File(_) => IconName::File,
            Self::Web(_) => IconName::Globe,
            Self::Strata(_) => IconName::Layers,
            Self::Changes(_) => IconName::GitCommitHorizontal,
            Self::Log(_) => IconName::ScrollText,
            Self::Usage(_) => IconName::ChartColumn,
            Self::Preferences(_) => IconName::Settings,
            Self::Suite(_) => IconName::ServerCog,
        })
    }

    fn icon(&self, cx: &App) -> AnyElement {
        if let Self::Web(view) = self
            && let Some(picture) = view.read(cx).icon(cx)
        {
            return img(picture).size(px(13.)).into_any_element();
        }
        self.glyph(cx).icon(13.).into_any_element()
    }

    fn here(&self, cx: &App) -> Option<Here> {
        match self {
            Self::Session(view) => {
                let session = view.read(cx);
                Some(Here {
                    key: format!("session:{}", session.id.as_ref()?),
                    what: "session",
                    name: session.title(cx),
                })
            }
            Self::File(view) => {
                let path = &view.read(cx).path;
                Some(Here {
                    key: format!("file:{}", path.display()),
                    what: "file",
                    name: files::name(path),
                })
            }
            _ => None,
        }
    }

    fn selection(&self, cx: &App) -> Option<String> {
        match self {
            Self::Session(view) => view.read(cx).terminal.as_ref()?.read(cx).selection(),
            Self::File(view) => view.read(cx).selection(cx),
            _ => None,
        }
        .filter(|text| !text.trim().is_empty())
    }

    fn place(&self, hub: &Hub, cx: &App) -> String {
        match self {
            Self::Session(view) => view
                .read(cx)
                .cwd
                .as_deref()
                .map(|cwd| hub.short(cwd))
                .unwrap_or_default(),
            Self::File(view) => hub.beside(&view.read(cx).path),
            Self::Web(view) => view.read(cx).url.clone(),
            _ => String::new(),
        }
    }

    fn title(&self, cx: &App) -> String {
        match self {
            Self::Session(view) => view.read(cx).title(cx),
            Self::File(view) => files::name(&view.read(cx).path),
            Self::Web(view) => view.read(cx).title(),
            Self::Strata(_) => "Strata".to_owned(),
            Self::Changes(view) => view.read(cx).title(),
            Self::Log(view) => view.read(cx).name.clone(),
            Self::Usage(_) => "Usage".to_owned(),
            Self::Preferences(_) => "Settings".to_owned(),
            Self::Suite(_) => "Dev suite".to_owned(),
        }
    }

    fn saved(&self, cx: &App) -> Option<SavedTab> {
        match self {
            Self::Session(view) => {
                let view = view.read(cx);
                match (&view.id, view.agent) {
                    (Some(id), _) => Some(SavedTab::Session { id: id.clone() }),
                    (None, None) => Some(SavedTab::Shell {
                        cwd: view.cwd.clone(),
                    }),
                    (None, Some(_)) => None,
                }
            }
            Self::File(view) => Some(SavedTab::File {
                path: view.read(cx).path.clone(),
            }),
            Self::Web(view) => {
                let view = view.read(cx);
                (!view.private).then(|| SavedTab::Web {
                    url: view.url.clone(),
                })
            }
            Self::Strata(_) => Some(SavedTab::Strata),
            Self::Usage(_) => Some(SavedTab::Usage),
            Self::Suite(_) => Some(SavedTab::Suite),
            Self::Changes(_) | Self::Log(_) | Self::Preferences(_) => None,
        }
    }

    fn show(&self, shown: bool, window: &mut Window, cx: &mut App) {
        match self {
            Self::Session(view) => view.update(cx, |view, cx| {
                if view.shown != shown {
                    view.show(shown, window, cx);
                }
            }),
            Self::Web(view) | Self::Strata(view) => {
                view.update(cx, |view, cx| view.show(shown, window, cx));
            }
            Self::File(view) => view.update(cx, |view, cx| view.show(shown, window, cx)),
            Self::Log(view) => view.update(cx, |view, cx| view.show(shown, cx)),
            Self::Suite(view) => view.update(cx, |view, cx| view.show(shown, cx)),
            Self::Changes(_) | Self::Usage(_) | Self::Preferences(_) => {}
        }
    }
}

struct Tab {
    id: u64,
    view: View,
    _subscription: Option<Subscription>,
}

pub struct Workspace {
    hub: Entity<Hub>,
    focus: FocusHandle,
    home: Entity<Home>,
    sessions: Entity<SessionsPanel>,
    explorer: Entity<Explorer>,
    source: Entity<SourcePanel>,
    services: Entity<ServicesPanel>,
    notes: Entity<NotesPanel>,
    notifier: Entity<Notifier>,
    tabs: Vec<Tab>,
    active: Option<u64>,
    next_id: u64,
    closed: Vec<SavedTab>,
    panel: Option<Panel>,
    last_panel: Panel,
    notes_open: bool,
    palette: Option<(AnyView, Subscription)>,
    menu: Option<(Point<Pixels>, Entity<PopupMenu>, Subscription)>,
    message: Option<(SharedString, bool)>,
    messages: usize,
    covered: bool,
    working: BTreeSet<String>,
    asked: usize,
    leaving: bool,
    held: Option<u64>,
    strip_width: Pixels,
    enters_from: f32,
    _message: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let services = cx.new(|cx| ServicesPanel::new(hub.clone(), cx));
        let sessions = cx.new(|cx| SessionsPanel::new(hub.clone(), window, cx));
        let explorer = cx.new(|cx| Explorer::new(hub.clone(), cx));
        let source = cx.new(|cx| SourcePanel::new(hub.clone(), window, cx));
        let notes = cx.new(|cx| NotesPanel::new(hub.clone(), window, cx));
        let home = cx.new(|cx| Home::new(hub.clone(), services.clone(), window, cx));
        let notifier = cx.new(|cx| Notifier::new(hub.clone(), cx));
        let state = hub.read(cx).state.clone();
        let panel = state.panel.as_deref().and_then(Panel::from_key);
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| this.may_leave(window, cx))
                .unwrap_or(true)
        });
        let subscriptions = vec![
            cx.subscribe_in(&hub, window, |this, _, event, window, cx| match event {
                HubEvent::Open(open) => this.open(open.clone(), window, cx),
                HubEvent::Raise => bring_forward(window, cx),
                HubEvent::Said(text, failed) => this.say(text.clone(), *failed, cx),
                HubEvent::SettingsChanged => this.restyle(cx),
                HubEvent::FolderChanged => cx.notify(),
            }),
            cx.observe_in(&hub, window, |this, _, window, cx| this.follow(window, cx)),
            cx.observe(&source, |_, _, cx| cx.notify()),
            cx.observe(&services, |_, _, cx| cx.notify()),
            cx.subscribe_in(&sessions, window, |this, _, event, window, cx| {
                let SessionsEvent::Menu(at, menu) = event;
                this.show_menu(*at, menu.clone(), window, cx);
            }),
            cx.subscribe_in(&explorer, window, |this, _, event, window, cx| {
                let ExplorerEvent::Menu(at, menu) = event;
                this.show_menu(*at, menu.clone(), window, cx);
            }),
            cx.subscribe_in(&source, window, |this, _, event, window, cx| {
                let SourceEvent::Menu(at, menu) = event;
                this.show_menu(*at, menu.clone(), window, cx);
            }),
            cx.subscribe_in(&notifier, window, |this, _, event, window, cx| {
                bring_forward(window, cx);
                match event {
                    NotifierEvent::Open(Some(id)) => {
                        this.open(Open::Session(id.clone()), window, cx);
                    }
                    NotifierEvent::Open(None) => {}
                    NotifierEvent::Quit => {
                        if this.nothing_is_lost(window, cx) {
                            window.remove_window();
                        }
                    }
                }
            }),
            cx.observe_window_activation(window, |this, window, cx| this.woke(window, cx)),
            cx.observe_window_appearance(window, |this, window, cx| {
                theme::system_changed(window.appearance(), cx);
                this.restyle(cx);
            }),
        ];
        let mut this = Self {
            focus: cx.focus_handle(),
            home,
            sessions,
            explorer,
            source,
            services,
            notes,
            notifier,
            tabs: Vec::new(),
            active: None,
            next_id: 0,
            closed: Vec::new(),
            panel,
            last_panel: panel.unwrap_or(Panel::Sessions),
            notes_open: state.notes_open,
            palette: None,
            menu: None,
            message: None,
            messages: 0,
            covered: false,
            working: BTreeSet::new(),
            asked: 0,
            leaving: false,
            held: None,
            strip_width: Pixels::ZERO,
            enters_from: 0.,
            _message: None,
            _subscriptions: subscriptions,
            hub,
        };
        for saved in state.tabs {
            this.restore(saved, window, cx);
        }
        this.active = state
            .active_tab
            .checked_sub(1)
            .and_then(|at| this.tabs.get(at))
            .map(|tab| tab.id);
        cx.defer_in(window, |this, window, cx| {
            this.settle(window, cx);
            this.focus_active(window, cx);
        });
        this
    }

    fn restore(&mut self, saved: SavedTab, window: &mut Window, cx: &mut Context<Self>) -> u64 {
        let hub = self.hub.clone();
        match saved {
            SavedTab::Session { id } => {
                let view = cx.new(|cx| SessionTab::past(hub, id, window, cx));
                self.add_session(view, window, cx)
            }
            SavedTab::Shell { cwd } => {
                let view = cx.new(|cx| SessionTab::shell(hub, cwd, window, cx));
                self.add_session(view, window, cx)
            }
            SavedTab::File { path } => self.add_file(path, window, cx),
            SavedTab::Web { url } => self.add_web(url, false, false, window, cx),
            SavedTab::Strata => {
                let url = self.hub.read(cx).settings.strata_url.clone();
                self.add_web(url, true, false, window, cx)
            }
            SavedTab::Usage => {
                let view = cx.new(|cx| UsageTab::new(hub, cx));
                self.add(View::Usage(view), None)
            }
            SavedTab::Suite => self.add_suite(cx),
        }
    }

    fn add_suite(&mut self, cx: &mut Context<Self>) -> u64 {
        let (hub, services) = (self.hub.clone(), self.services.clone());
        let view = cx.new(|cx| SuitePage::new(hub, services, cx));
        self.add(View::Suite(view), None)
    }

    fn add(&mut self, view: View, subscription: Option<Subscription>) -> u64 {
        self.next_id += 1;
        let at = self
            .active_index()
            .map_or(self.tabs.len(), |active| active + 1);
        self.tabs.insert(
            at,
            Tab {
                id: self.next_id,
                view,
                _subscription: subscription,
            },
        );
        self.next_id
    }

    fn add_session(
        &mut self,
        view: Entity<SessionTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        let subscription = cx.subscribe_in(&view, window, |this, view, event, window, cx| {
            match event {
                SessionEvent::Changed => this.remember(cx),
                SessionEvent::Finished => {
                    let id = this.tabs.iter().find_map(|tab| match &tab.view {
                        View::Session(known) if known == view => Some(tab.id),
                        _ => None,
                    });
                    if let Some(id) = id {
                        this.drop_tab(id, window, cx);
                    }
                }
            }
            cx.notify();
        });
        self.add(View::Session(view), Some(subscription))
    }

    fn add_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> u64 {
        let hub = self.hub.clone();
        let view = cx.new(|cx| FileTab::new(hub, path, window, cx));
        let subscription = cx.subscribe(&view, |this, _, FileEvent::Changed, cx| {
            this.source.update(cx, |source, cx| source.refresh(cx));
            cx.notify();
        });
        self.add(View::File(view), Some(subscription))
    }

    fn add_web(
        &mut self,
        url: String,
        strata: bool,
        private: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        let hub = self.hub.clone();
        let view = cx.new(|cx| WebTab::new(hub, url, private, window, cx));
        let subscription =
            cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
                WebEvent::Changed => cx.notify(),
                WebEvent::Key(key) => this.press(key, window, cx),
            });
        self.add(
            if strata {
                View::Strata(view)
            } else {
                View::Web(view)
            },
            Some(subscription),
        )
    }

    fn press(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        match key {
            "palette" => self.show_palette(Mode::Everything, window, cx),
            "web" => self.open_home_page(window, cx),
            "close" => self.close_active(window, cx),
            "next" => self.step(1, window, cx),
            "previous" => self.step(-1, window, cx),
            "panel" => self.toggle_panel(window, cx),
            "notes" => self.toggle_notes(window, cx),
            _ => {
                if let Some(at) = key.strip_prefix("tab").and_then(|at| at.parse().ok()) {
                    self.go_to(at, window, cx);
                }
            }
        }
    }

    fn open(&mut self, open: Open, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.hub.clone();
        let id = match open {
            Open::Session(id) => self.session_tab(id, window, cx),
            Open::Resume(id) => {
                let tab = self.session_tab(id, window, cx);
                if let Some(View::Session(view)) = self.view(tab) {
                    view.update(cx, |view, cx| view.resume(window, cx));
                }
                tab
            }
            Open::NewSession {
                agent,
                cwd,
                account,
            } => {
                let view = cx.new(|cx| SessionTab::start(hub, agent, cwd, account, window, cx));
                self.add_session(view, window, cx)
            }
            Open::Shell(cwd) => {
                let cwd = cwd.or_else(|| self.hub.read(cx).state.folder.clone());
                let view = cx.new(|cx| SessionTab::shell(hub, cwd, window, cx));
                self.add_session(view, window, cx)
            }
            Open::File(path) if path.extension().is_some_and(|end| end == "pdf") => {
                let path = path.display().to_string().replace('\\', "/");
                let url = format!("file:///{}", path.replace('%', "%25").replace('#', "%23"));
                self.add_web(url, false, false, window, cx)
            }
            Open::File(path) => self
                .find(|view| matches!(view, View::File(tab) if tab.read(cx).path == path))
                .unwrap_or_else(|| self.add_file(path, window, cx)),
            Open::Web(url) => self.add_web(url, false, false, window, cx),
            Open::Tab { url, private } => self.add_web(url, false, private, window, cx),
            Open::Strata(page) => self.strata_tab(page, window, cx),
            Open::StrataPage(page) => self.strata_tab(&page, window, cx),
            Open::Usage => self
                .find(|view| matches!(view, View::Usage(_)))
                .unwrap_or_else(|| {
                    let view = cx.new(|cx| UsageTab::new(hub, cx));
                    self.add(View::Usage(view), None)
                }),
            Open::Preferences => self
                .find(|view| matches!(view, View::Preferences(_)))
                .unwrap_or_else(|| {
                    let notes = self.notes.clone();
                    let view = cx.new(|cx| Preferences::new(hub, notes, window, cx));
                    self.add(View::Preferences(view), None)
                }),
            Open::Diff { root, file, staged } => {
                self.changes_tab(root, What::File { file, staged }, cx)
            }
            Open::Commit {
                root,
                hash,
                subject,
            } => self.changes_tab(root, What::Commit { hash, subject }, cx),
            Open::Suite => self
                .find(|view| matches!(view, View::Suite(_)))
                .unwrap_or_else(|| self.add_suite(cx)),
            Open::ServiceLog(name) => self
                .find(|view| matches!(view, View::Log(tab) if tab.read(cx).name == name))
                .unwrap_or_else(|| {
                    let services = self.services.clone();
                    let view = cx.new(|cx| ServiceLog::new(hub, services, name, cx));
                    self.add(View::Log(view), None)
                }),
        };
        self.activate(Some(id), window, cx);
    }

    fn find(&self, wanted: impl Fn(&View) -> bool) -> Option<u64> {
        self.tabs
            .iter()
            .find(|tab| wanted(&tab.view))
            .map(|tab| tab.id)
    }

    fn view(&self, id: u64) -> Option<View> {
        self.tabs
            .iter()
            .find(|tab| tab.id == id)
            .map(|tab| tab.view.clone())
    }

    fn session_tab(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) -> u64 {
        self.find(
            |view| matches!(view, View::Session(tab) if tab.read(cx).id.as_ref() == Some(&id)),
        )
        .unwrap_or_else(|| self.restore(SavedTab::Session { id }, window, cx))
    }

    fn strata_tab(&mut self, page: &str, window: &mut Window, cx: &mut Context<Self>) -> u64 {
        let url = format!("{}{page}", self.hub.read(cx).settings.strata_url);
        match self.find(|view| matches!(view, View::Strata(_))) {
            Some(id) => {
                if let Some(View::Strata(view)) = self.view(id).filter(|_| page != "/") {
                    view.update(cx, |view, cx| view.go(url, window, cx));
                }
                id
            }
            None => self.add_web(url, true, false, window, cx),
        }
    }

    fn changes_tab(&mut self, root: PathBuf, what: What, cx: &mut Context<Self>) -> u64 {
        let known = self.find(|view| matches!(view, View::Changes(_)));
        if let Some(id) = known
            && let Some(View::Changes(view)) = self.view(id)
            && view.read(cx).what == what
            && view.read(cx).root == root
        {
            view.update(cx, |view, cx| view.refresh(cx));
            return id;
        }
        let hub = self.hub.clone();
        let view = View::Changes(cx.new(|cx| ChangesTab::new(hub, root, what, cx)));
        match self.tabs.iter_mut().find(|tab| Some(tab.id) == known) {
            Some(tab) => {
                tab.view = view;
                tab.id
            }
            None => self.add(view, None),
        }
    }

    fn active_index(&self) -> Option<usize> {
        self.active
            .and_then(|active| self.tabs.iter().position(|tab| tab.id == active))
    }

    fn activate(&mut self, id: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.active_index();
        self.active = id;
        self.enters_from = if self.active_index() < before {
            -SHIFT
        } else {
            SHIFT
        };
        self.settle(window, cx);
        if let Some(at) = self.active_index() {
            match &self.tabs[at].view {
                View::Session(view) => {
                    let (id, cwd) = (view.read(cx).id.clone(), view.read(cx).cwd.clone());
                    self.sessions.update(cx, |sessions, cx| {
                        sessions.selected = id;
                        cx.notify();
                    });
                    if let Some(cwd) = cwd.filter(|cwd| cwd.is_dir()) {
                        let folder = git::root(&cwd).unwrap_or(cwd);
                        self.hub.update(cx, |hub, cx| hub.set_folder(folder, cx));
                    }
                }
                View::File(view) => {
                    let path = view.read(cx).path.clone();
                    self.explorer.update(cx, |explorer, cx| {
                        explorer.selected = Some(path);
                        cx.notify();
                    });
                }
                _ => {}
            }
        }
        self.focus_active(window, cx);
        self.remember(cx);
        cx.notify();
    }

    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.covered =
            self.palette.is_some() || self.menu.is_some() || window.has_active_dialog(cx);
        for tab in &self.tabs {
            let web = matches!(tab.view, View::Web(_) | View::Strata(_));
            let shown = Some(tab.id) == self.active && !(web && self.covered);
            tab.view.show(shown, window, cx);
        }
        self.watch(window, cx);
    }

    fn watch(&mut self, window: &Window, cx: &mut Context<Self>) {
        let awake = window.is_window_active();
        self.services.update(cx, |services, cx| {
            services.set_watching(
                awake
                    && (self.panel == Some(Panel::Services)
                        || self.active.is_none()
                        || matches!(
                            self.active.and_then(|id| self.view(id)),
                            Some(View::Suite(_))
                        )),
                cx,
            );
        });
        self.source.update(cx, |source, cx| {
            source.set_watching(awake && self.panel == Some(Panel::Git), cx);
        });
    }

    fn focus_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if let Some(View::Session(view)) = self.active.and_then(|id| self.view(id)) {
            view.update(cx, |view, cx| view.focus(window, cx));
        }
    }

    fn close_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.active {
            self.close(id, window, cx);
        }
    }

    fn close(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.view(id) else {
            return;
        };
        let reason = match &view {
            View::Session(view) if view.read(cx).is_busy(cx) => {
                Some(if view.read(cx).agent.is_some() {
                    "The agent is still working. Closing stops it, and you can continue the session later."
                } else {
                    "Something is still running in this terminal. Closing stops it."
                })
            }
            View::Suite(view) if view.read(cx).is_busy(cx) => {
                Some("A dev suite command is still running here. Closing stops it.")
            }
            View::File(view) if view.read(cx).unsaved => {
                Some("This file has changes you have not saved. Closing loses them.")
            }
            _ => None,
        };
        let Some(reason) = reason else {
            self.drop_tab(id, window, cx);
            return;
        };
        let this = cx.entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let this = this.clone();
            dialog
                .title("Close this tab?")
                .description(reason)
                .ok_text("Close it")
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    this.update(cx, |this, cx| this.drop_tab(id, window, cx));
                    true
                })
        });
        cx.notify();
    }

    fn drop_tab(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        let tab = self.tabs.remove(at);
        tab.view.show(false, window, cx);
        self.closed.extend(tab.view.saved(cx));
        if self.closed.len() > CLOSED_KEPT {
            self.closed.remove(0);
        }
        if let View::Session(view) = &tab.view
            && let Some(id) = view.read(cx).id.clone()
        {
            self.hub.update(cx, |hub, _| hub.claimed.remove(&id));
        }
        let next = if self.active == Some(id) {
            self.tabs
                .get(at)
                .or_else(|| self.tabs.get(at.checked_sub(1)?))
                .map(|tab| tab.id)
        } else {
            self.active
        };
        self.activate(next, window, cx);
    }

    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.tabs.len() as isize + 1;
        let at = self.active_index().map_or(0, |at| at as isize + 1);
        self.go_to((at + by).rem_euclid(count) as usize, window, cx);
    }

    fn go_to(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        match at.checked_sub(1) {
            None => self.activate(None, window, cx),
            Some(at) => {
                if let Some(id) = self.tabs.get(at).map(|tab| tab.id) {
                    self.activate(Some(id), window, cx);
                }
            }
        }
    }

    fn remember(&mut self, cx: &mut Context<Self>) {
        let mut active = 0;
        let mut tabs = Vec::new();
        for tab in &self.tabs {
            if let Some(saved) = tab.view.saved(cx) {
                tabs.push(saved);
                if Some(tab.id) == self.active {
                    active = tabs.len();
                }
            }
        }
        let panel = self.panel.map(|panel| panel.key().to_owned());
        let notes_open = self.notes_open;
        let here = self
            .active
            .and_then(|id| self.view(id))
            .and_then(|view| view.here(cx));
        self.notes.update(cx, |notes, cx| notes.set_tab(here, cx));
        self.hub.update(cx, |hub, cx| {
            let state = &mut hub.state;
            if (
                &state.tabs,
                state.active_tab,
                &state.panel,
                state.notes_open,
            ) != (&tabs, active, &panel, notes_open)
            {
                state.tabs = tabs;
                state.active_tab = active;
                state.panel = panel;
                state.notes_open = notes_open;
                hub.save_state(cx);
            }
        });
    }

    fn may_leave(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let maximized = window.is_maximized();
        let bounds = window.window_bounds().get_bounds();
        self.hub.update(cx, |hub, cx| {
            hub.state.window = Some(WindowPlace {
                x: bounds.origin.x.into(),
                y: bounds.origin.y.into(),
                width: bounds.size.width.into(),
                height: bounds.size.height.into(),
                maximized,
            });
            hub.save_state(cx);
        });
        if self.hub.read(cx).settings.keep_running {
            if let Some(frame) = Frame::of(window) {
                cx.spawn(async move |_, _| frame.hide()).detach();
            }
            return false;
        }
        self.nothing_is_lost(window, cx)
    }

    fn nothing_is_lost(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (mut busy, mut unsaved) = (0, 0);
        for tab in &self.tabs {
            match &tab.view {
                View::Session(view) if view.read(cx).is_busy(cx) => busy += 1,
                View::File(view) if view.read(cx).unsaved => unsaved += 1,
                _ => {}
            }
        }
        if self.leaving || busy + unsaved == 0 {
            return true;
        }
        let this = cx.entity();
        let reason = [
            (busy > 0).then(|| format!("{busy} terminals or sessions are still running and stop.")),
            (unsaved > 0).then(|| format!("{unsaved} files have unsaved changes and lose them.")),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let this = this.clone();
            dialog
                .title("Close Lattice?")
                .description(reason.clone())
                .ok_text("Close it")
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    this.update(cx, |this, _| this.leaving = true);
                    window.remove_window();
                    true
                })
        });
        cx.notify();
        false
    }

    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let live = &self.hub.read(cx).live;
        let asked = live.requests.len();
        let working = live
            .sessions
            .iter()
            .filter(|session| session.activity == Activity::Working)
            .map(|session| session.id.clone())
            .collect::<BTreeSet<_>>();
        if asked > self.asked && !window.is_window_active() {
            window.request_attention();
        }
        self.asked = asked;
        if working != self.working {
            self.working = working;
            self.source.update(cx, |source, cx| source.refresh(cx));
        }
        self.services.update(cx, |services, cx| services.find(cx));
        cx.notify();
    }

    fn woke(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let awake = window.is_window_active();
        self.hub.update(cx, |hub, _| {
            hub.watcher.set_active(awake);
            if awake {
                hub.indexer.refresh();
            }
        });
        self.notifier
            .update(cx, |notifier, cx| notifier.set_in_front(awake, cx));
        if awake {
            self.source.update(cx, |source, cx| source.refresh(cx));
            if self.panel == Some(Panel::Files) {
                self.explorer
                    .update(cx, |explorer, cx| explorer.refresh(cx));
            }
            if self.notes_open {
                self.notes.update(cx, |notes, cx| notes.refresh(cx));
            }
            if let Some(view @ View::File(_)) = self.active.and_then(|id| self.view(id)) {
                view.show(true, window, cx);
            }
        }
        self.watch(window, cx);
    }

    fn restyle(&mut self, cx: &mut Context<Self>) {
        let size = self.hub.read(cx).settings.terminal_font_size;
        for tab in &self.tabs {
            match &tab.view {
                View::Session(view) => {
                    if let Some(terminal) = view.read(cx).terminal.clone() {
                        terminal.update(cx, |terminal, cx| terminal.set_font_size(size, cx));
                    }
                }
                View::Web(view) | View::Strata(view) => {
                    view.update(cx, |view, cx| view.restyle(cx));
                }
                _ => {}
            }
        }
        cx.notify();
    }

    fn say(&mut self, text: SharedString, failed: bool, cx: &mut Context<Self>) {
        self.message = Some((text, failed));
        self.messages += 1;
        self._message = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(MESSAGE_FOR * if failed { 2 } else { 1 })
                .await;
            this.update(cx, |this, cx| {
                this.message = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn show_menu(
        &mut self,
        at: Point<Pixels>,
        menu: Entity<PopupMenu>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&menu.focus_handle(cx), cx);
        let subscription =
            cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, window, cx| {
                this.menu = None;
                this.settle(window, cx);
                this.focus_active(window, cx);
                cx.notify();
            });
        self.menu = Some((at, menu, subscription));
        self.settle(window, cx);
        cx.notify();
    }

    fn show_palette(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.hide_palette(window, cx);
            return;
        }
        let choices = match mode {
            Mode::Everything => self.choices(cx),
            Mode::Folders => Vec::new(),
        };
        let open_files = self
            .tabs
            .iter()
            .filter_map(|tab| match &tab.view {
                View::File(view) => Some(view.read(cx).path.clone()),
                _ => None,
            })
            .collect();
        let hub = self.hub.clone();
        let palette = cx.new(|cx| Palette::new(hub, mode, choices, open_files, window, cx));
        self.raise(palette, false, window, cx);
    }

    fn show_launcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.hide_palette(window, cx);
            return;
        }
        let hub = self.hub.clone();
        let launcher = cx.new(|cx| Launcher::new(hub, window, cx));
        self.raise(launcher, true, window, cx);
    }

    fn choices(&self, cx: &App) -> Vec<Choice> {
        let hub = self.hub.read(cx);
        let tabs = self
            .tabs
            .iter()
            .filter(|tab| Some(tab.id) != self.active)
            .map(|tab| Choice {
                kind: Kind::Tab,
                glyph: tab.view.glyph(cx),
                text: tab.view.title(cx),
                detail: tab.view.place(hub, cx),
                when: String::new(),
                act: Act::Tab(tab.id),
            });
        let actions = commands().into_iter().map(|(glyph, text, action)| Choice {
            kind: Kind::Action,
            glyph: Glyph::Named(glyph),
            text: text.to_owned(),
            detail: String::new(),
            when: String::new(),
            act: Act::Dispatch(action),
        });
        tabs.chain(actions).collect()
    }

    fn raise<V: Render + EventEmitter<PaletteEvent>>(
        &mut self,
        view: Entity<V>,
        launching: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let subscription = cx.subscribe_in(&view, window, move |this, _, event, window, cx| {
            if this.palette.is_none() {
                return;
            }
            this.hide_palette(window, cx);
            if let PaletteEvent::Chosen(act) = event {
                match act.clone() {
                    Act::Dispatch(action) => window.dispatch_action(action, cx),
                    Act::Open(open) => this.open(open, window, cx),
                    Act::Tab(id) => this.activate(Some(id), window, cx),
                    Act::Folder(folder) => {
                        this.hub.update(cx, |hub, cx| hub.set_folder(folder, cx))
                    }
                    Act::ChooseFolder => this.choose_folder(launching, window, cx),
                }
            }
        });
        self.palette = Some((view.into(), subscription));
        self.settle(window, cx);
        cx.notify();
    }

    fn hide_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        self.settle(window, cx);
        self.focus_active(window, cx);
        cx.notify();
    }

    fn choose_folder(&mut self, launching: bool, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Work here".into()),
        });
        let hub = self.hub.clone();
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(folders))) = chosen.await
                && let Some(folder) = folders.into_iter().next()
            {
                hub.update(cx, |hub, cx| {
                    hub.change_settings(
                        |settings| {
                            if !settings.folders.contains(&folder) {
                                settings.folders.push(folder.clone());
                            }
                        },
                        cx,
                    );
                    hub.set_folder(folder, cx);
                });
                if launching {
                    this.update_in(cx, |this, window, cx| this.show_launcher(window, cx))
                        .ok();
                }
            }
        })
        .detach();
    }

    fn show_panel(&mut self, panel: Option<Panel>, window: &mut Window, cx: &mut Context<Self>) {
        self.panel = panel;
        if let Some(panel) = panel {
            self.last_panel = panel;
            self.notes_open &= window.viewport_size().width >= BOTH_PANELS_FIT;
        }
        if panel == Some(Panel::Files) {
            self.explorer
                .update(cx, |explorer, cx| explorer.refresh(cx));
        }
        self.watch(window, cx);
        self.remember(cx);
        cx.notify();
    }

    fn toggle_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = self.panel.is_none().then_some(self.last_panel);
        self.show_panel(panel, window, cx);
    }

    fn notes_shown(&self, window: &Window) -> bool {
        self.notes_open && (self.panel.is_none() || window.viewport_size().width >= BOTH_PANELS_FIT)
    }

    fn toggle_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.notes_open = !self.notes_shown(window);
        if self.notes_open {
            if window.viewport_size().width < BOTH_PANELS_FIT {
                self.show_panel(None, window, cx);
            }
            self.notes.update(cx, |notes, cx| notes.refresh(cx));
        } else {
            self.focus_active(window, cx);
        }
        self.remember(cx);
        cx.notify();
    }

    fn send_to_strata(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.active.and_then(|id| self.view(id)) else {
            return;
        };
        let Some(text) = view.selection(cx) else {
            self.hub
                .update(cx, |hub, cx| hub.say("Select some text first", cx));
            return;
        };
        let from = view
            .here(cx)
            .map_or_else(|| view.title(cx), |here| here.name);
        if !self.notes_shown(window) {
            self.toggle_notes(window, cx);
        }
        self.notes.update(cx, |notes, cx| {
            notes.write(&format!("{}\n\nFrom {from}", text.trim_end()), window, cx)
        });
    }

    fn open_home_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = &self.hub.read(cx).settings;
        let url = if settings.start_page {
            web::START.to_owned()
        } else {
            settings.home_page.clone()
        };
        self.open(
            Open::Tab {
                url,
                private: false,
            },
            window,
            cx,
        );
        if let Some(View::Web(view)) = self.active.and_then(|id| self.view(id)) {
            view.update(cx, |view, cx| view.ask(window, cx));
        }
    }

    fn rail(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let waiting = self
            .hub
            .read(cx)
            .live
            .sessions
            .iter()
            .any(|session| session.activity == Activity::NeedsYou);
        let crashed = self
            .services
            .read(cx)
            .suite
            .services
            .iter()
            .any(|service| service.state == ServiceState::Crashed);
        let is = |wanted: fn(&View) -> bool| {
            self.active
                .and_then(|id| self.view(id))
                .is_some_and(|view| wanted(&view))
        };
        let button = |id: &'static str,
                      glyph: IconName,
                      tip: &'static str,
                      on: bool,
                      badge: Option<Hsla>| {
            div()
                .id(id)
                .relative()
                .size(px(RAIL_BUTTON))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .cursor_pointer()
                .text_color(if on { ink.text } else { ink.muted })
                .hover(|style| {
                    let style = style.text_color(ink.text);
                    if on { style } else { style.bg(ink.raised) }
                })
                .child(icon(glyph, 17.))
                .children(badge.map(|color| {
                    div()
                        .absolute()
                        .top(px(6.))
                        .right(px(6.))
                        .size(px(7.))
                        .rounded_full()
                        .border_1()
                        .border_color(ink.surface)
                        .bg(color)
                }))
                .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
        };
        let panel = |id, glyph, tip, panel: Panel, badge, cx: &mut Context<Self>| {
            button(id, glyph, tip, self.panel == Some(panel), badge).on_click(cx.listener(
                move |this, _, window, cx| {
                    let next = (this.panel != Some(panel)).then_some(panel);
                    this.show_panel(next, window, cx);
                },
            ))
        };
        let slot = |place: Div| {
            place
                .absolute()
                .left_0()
                .w_full()
                .h(px(RAIL_BUTTON))
                .child(
                    div()
                        .absolute()
                        .left(px(4.5))
                        .size(px(RAIL_BUTTON))
                        .rounded(px(8.))
                        .bg(ink.overlay),
                )
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(9.))
                        .w(px(3.))
                        .h(px(16.))
                        .rounded_r(px(2.))
                        .bg(ink.text),
                )
        };
        let open_panel = self
            .panel
            .and_then(|open| Panel::ALL.iter().position(|(panel, _)| *panel == open));
        let open_view = self.active.and_then(|id| self.view(id)).and_then(|view| {
            Some(match view {
                View::Web(_) => 4,
                View::Strata(_) => 3,
                View::Usage(_) => 1,
                View::Preferences(_) => 0,
                _ => return None,
            })
        });
        let panel_mark = open_panel.map(|at| {
            slot(div().top(glide(
                "rail-panel",
                RAIL_EDGE + at as f32 * RAIL_STEP,
                true,
                window,
                cx,
            )))
        });
        let view_mark = open_view.map(|from_end| {
            slot(div().bottom(glide(
                "rail-view",
                RAIL_EDGE + from_end as f32 * RAIL_STEP,
                true,
                window,
                cx,
            )))
        });
        let notes_mark = self
            .notes_shown(window)
            .then(|| slot(div().bottom(px(RAIL_EDGE + 2. * RAIL_STEP))));
        v_flex()
            .relative()
            .w(px(44.))
            .h_full()
            .flex_shrink_0()
            .items_center()
            .py_2()
            .gap_1()
            .bg(ink.surface)
            .border_r_1()
            .border_color(ink.outline)
            .children(panel_mark.map(|mark| fade("panel-mark", mark)))
            .children(view_mark.map(|mark| fade("view-mark", mark)))
            .children(notes_mark.map(|mark| fade("notes-mark", mark)))
            .child(panel(
                "rail-sessions",
                IconName::MessageSquareText,
                "Sessions",
                Panel::Sessions,
                waiting.then_some(ink.warning),
                cx,
            ))
            .child(panel(
                "rail-files",
                IconName::FolderTree,
                "Files",
                Panel::Files,
                None,
                cx,
            ))
            .child(panel(
                "rail-git",
                IconName::GitBranch,
                "Git",
                Panel::Git,
                None,
                cx,
            ))
            .child(panel(
                "rail-services",
                IconName::ServerCog,
                "Dev suite",
                Panel::Services,
                crashed.then_some(ink.danger),
                cx,
            ))
            .child(div().flex_1())
            .child(
                button(
                    "rail-web",
                    IconName::Globe,
                    "New web tab",
                    is(|view| matches!(view, View::Web(_))),
                    None,
                )
                .on_click(cx.listener(|this, _, window, cx| this.open_home_page(window, cx))),
            )
            .child(
                button(
                    "rail-strata",
                    IconName::Layers,
                    "Strata",
                    is(|view| matches!(view, View::Strata(_))),
                    None,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open(Open::Strata("/"), window, cx);
                })),
            )
            .child(
                button(
                    "rail-notes",
                    IconName::NotebookPen,
                    "Notes",
                    self.notes_shown(window),
                    None,
                )
                .on_click(cx.listener(|this, _, window, cx| this.toggle_notes(window, cx))),
            )
            .child(
                button(
                    "rail-usage",
                    IconName::ChartColumn,
                    "Usage",
                    is(|view| matches!(view, View::Usage(_))),
                    None,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open(Open::Usage, window, cx);
                })),
            )
            .child(
                button(
                    "rail-settings",
                    IconName::Settings,
                    "Settings",
                    is(|view| matches!(view, View::Preferences(_))),
                    None,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open(Open::Preferences, window, cx);
                })),
            )
    }

    fn status_bar(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let item = |id: &'static str| {
            h_flex()
                .id(id)
                .h_full()
                .px_2()
                .gap_1p5()
                .flex_shrink_0()
                .cursor_pointer()
                .hover(|style| style.bg(ink.overlay).text_color(ink.text))
        };
        let folder = hub.state.folder.as_deref().map(files::name);
        let repository = self.source.read(cx).repository.as_ref();
        let suite = &self.services.read(cx).suite;
        let up = suite
            .services
            .iter()
            .filter(|service| service.state.is_up())
            .count();
        let count = |wanted: Activity| {
            hub.live
                .sessions
                .iter()
                .filter(|session| session.activity == wanted)
                .count()
        };
        let (waiting, working_now) = (count(Activity::NeedsYou), count(Activity::Working));
        let now = super::now_ms();
        let limits = hub.limits();
        let tightest = Agent::ALL.map(|agent| {
            limits
                .iter()
                .filter(|limits| limits.agent == agent && limits.account.is_none())
                .flat_map(|limits| &limits.windows)
                .map(|window| (window.used_at(now), window.label()))
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(used, label)| (agent, used, label))
        });
        let beacon = hub.live.source != Source::Files;
        h_flex()
            .h(px(26.))
            .flex_shrink_0()
            .bg(ink.surface)
            .border_t_1()
            .border_color(ink.outline)
            .text_size(px(11.5))
            .text_color(ink.muted)
            .child(
                item("status-folder")
                    .child(icon(IconName::Folder, 12.))
                    .child(folder.unwrap_or_else(|| "Choose a folder".to_owned()))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.show_palette(Mode::Folders, window, cx);
                    })),
            )
            .children(repository.map(|repository| {
                let status = &repository.status;
                let changes = status.staged.len() + status.unstaged.len();
                item("status-branch")
                    .child(icon(IconName::GitBranch, 12.))
                    .child(
                        div()
                            .max_w(px(220.))
                            .truncate()
                            .child(status.branch.clone()),
                    )
                    .when(changes > 0, |this| this.child(format!("{changes} changed")))
                    .when(status.ahead > 0, |this| {
                        this.child(format!("↑{}", status.ahead))
                    })
                    .when(status.behind > 0, |this| {
                        this.child(format!("↓{}", status.behind))
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.show_panel(Some(Panel::Git), window, cx);
                    }))
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px_3()
                    .truncate()
                    .text_center()
                    .children(self.message.clone().map(|(text, failed)| {
                        fade(
                            ("message", self.messages),
                            div()
                                .truncate()
                                .text_color(if failed { ink.danger } else { ink.text })
                                .child(text),
                        )
                    })),
            )
            .when(waiting + working_now > 0, |this| {
                this.child(
                    item("status-live")
                        .when(waiting > 0, |this| {
                            this.child(state_mark(Activity::NeedsYou, cx))
                                .child(div().text_color(ink.text).child(if waiting == 1 {
                                    "1 needs you".to_owned()
                                } else {
                                    format!("{waiting} need you")
                                }))
                        })
                        .when(working_now > 0, |this| {
                            this.child(working(ink.muted, cx))
                                .child(format!("{working_now} working"))
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.activate(None, window, cx);
                        })),
                )
            })
            .when(!suite.services.is_empty(), |this| {
                this.child(
                    item("status-services")
                        .child(icon(IconName::ServerCog, 12.))
                        .child(format!("{up}/{}", suite.services.len()))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.show_panel(Some(Panel::Services), window, cx);
                        })),
                )
            })
            .children(tightest.into_iter().flatten().map(|(agent, used, label)| {
                item(agent.key())
                    .child(agent_icon(Some(agent), 12.))
                    .child(meter(used, cx).w(px(34.)))
                    .child(format!("{used:.0}%"))
                    .tooltip(move |window, cx| {
                        Tooltip::new(format!("{} plan, {}", agent.name(), label.to_lowercase()))
                            .build(window, cx)
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open(Open::Usage, window, cx);
                    }))
            }))
            .child(
                item("status-beacon")
                    .cursor_default()
                    .child(icon(
                        if beacon { IconName::Orbit } else { IconName::Unplug },
                        12.,
                    ))
                    .tooltip(move |window, cx| {
                        Tooltip::new(if beacon {
                            "Connected to Beacon"
                        } else {
                            "Beacon is not running, so only Claude Code sessions show live and requests cannot be answered here"
                        })
                        .build(window, cx)
                    }),
            )
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let covered = self.palette.is_some() || self.menu.is_some() || window.has_active_dialog(cx);
        if covered != self.covered {
            cx.defer_in(window, |this, window, cx| this.settle(window, cx));
        }
        let content = match self.active.and_then(|id| self.view(id)) {
            Some(view @ (View::Web(_) | View::Strata(_))) => view.element(),
            Some(view) => slide_in(
                ("view", self.active.unwrap_or_default()),
                self.enters_from,
                div().size_full().child(view.element()),
            )
            .into_any_element(),
            None => self.home.clone().into_any_element(),
        };
        let shown_panel = self.panel.unwrap_or(self.last_panel);
        let panel = match shown_panel {
            Panel::Sessions => self.sessions.clone().into_any_element(),
            Panel::Files => self.explorer.clone().into_any_element(),
            Panel::Git => self.source.clone().into_any_element(),
            Panel::Services => self.services.clone().into_any_element(),
        };
        v_flex()
            .key_context("Workspace")
            .track_focus(&self.focus)
            .size_full()
            .bg(ink.background)
            .text_color(ink.text)
            .font_family(theme::FONT)
            .text_size(px(13.))
            .on_action(cx.listener(|this, _: &Search, window, cx| {
                this.show_palette(Mode::Everything, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchFolder, window, cx| {
                this.show_palette(Mode::Folders, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NewSession, window, cx| {
                this.show_launcher(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ChooseFolder, window, cx| {
                this.choose_folder(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NewTerminal, window, cx| {
                this.open(Open::Shell(None), window, cx);
            }))
            .on_action(cx.listener(|this, _: &NewWebTab, window, cx| {
                this.open_home_page(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SendToStrata, window, cx| {
                this.send_to_strata(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NewNote, window, cx| {
                if !this.notes_shown(window) {
                    this.toggle_notes(window, cx);
                }
                this.notes
                    .update(cx, |notes, cx| notes.write("", window, cx));
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                this.close_active(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ReopenTab, window, cx| {
                if let Some(saved) = this.closed.pop() {
                    let id = this.restore(saved, window, cx);
                    this.activate(Some(id), window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| this.step(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| {
                this.step(-1, window, cx);
            }))
            .on_action(cx.listener(|this, go: &GoToTab, window, cx| {
                this.go_to(go.0, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowOverview, window, cx| {
                this.activate(None, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowSessions, window, cx| {
                this.show_panel(Some(Panel::Sessions), window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowFiles, window, cx| {
                this.show_panel(Some(Panel::Files), window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowGit, window, cx| {
                this.show_panel(Some(Panel::Git), window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowServices, window, cx| {
                this.show_panel(Some(Panel::Services), window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowUsage, window, cx| {
                this.open(Open::Usage, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowPreferences, window, cx| {
                this.open(Open::Preferences, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowStrata, window, cx| {
                this.open(Open::Strata("/"), window, cx);
            }))
            .on_action(cx.listener(|this, _: &TogglePanel, window, cx| {
                this.toggle_panel(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleNotes, window, cx| {
                this.toggle_notes(window, cx);
            }))
            .on_action(cx.listener(|this, _: &Save, _, cx| {
                if let Some(View::File(view)) = this.active.and_then(|id| this.view(id)) {
                    view.update(cx, |view, cx| view.save(cx));
                }
            }))
            .child(self.title_bar(window, cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(self.rail(window, cx))
                    .child(
                        div().flex_1().min_w_0().child(
                            h_resizable("body")
                                .child(
                                    resizable_panel()
                                        .size(px(300.))
                                        .size_range(px(220.)..px(560.))
                                        .fixed()
                                        .visible(self.panel.is_some())
                                        .child(
                                            div()
                                                .size_full()
                                                .overflow_hidden()
                                                .bg(ink.surface)
                                                .child(slide_in(
                                                    shown_panel.key(),
                                                    -SHIFT,
                                                    div().size_full().child(panel),
                                                )),
                                        ),
                                )
                                .child(
                                    resizable_panel()
                                        .size_range(px(360.)..Pixels::MAX)
                                        .child(div().size_full().overflow_hidden().child(content)),
                                )
                                .child(
                                    resizable_panel()
                                        .size(px(320.))
                                        .size_range(px(240.)..px(640.))
                                        .fixed()
                                        .visible(self.notes_shown(window))
                                        .child(
                                            div()
                                                .size_full()
                                                .overflow_hidden()
                                                .bg(ink.surface)
                                                .child(slide_in(
                                                    "notes",
                                                    SHIFT,
                                                    div().size_full().child(self.notes.clone()),
                                                )),
                                        ),
                                ),
                        ),
                    ),
            )
            .child(self.status_bar(cx))
            .children(self.menu.as_ref().map(|(at, menu, _)| {
                deferred(
                    anchored()
                        .position(*at)
                        .snap_to_window_with_margin(px(8.))
                        .child(menu.clone()),
                )
                .with_priority(2)
            }))
            .children(self.palette.as_ref().map(|(palette, _)| {
                deferred(fade(
                    "palette-in",
                    div()
                        .id("palette-shade")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .flex()
                        .justify_center()
                        .items_start()
                        .pt(px(90.))
                        .bg(ink.background.opacity(0.45))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| this.hide_palette(window, cx)),
                        )
                        .child(rise(
                            "palette-rise",
                            0,
                            div()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .child(palette.clone()),
                        )),
                ))
                .with_priority(1)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Settings, State};
    use crate::ui::Paths;
    use gpui_kit::TestAppContext;
    use gpui_kit::component::Root;
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn the_window_draws_with_any_number_of_tabs_and_every_overlay(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let folder = std::env::temp_dir().join(format!("lattice-window-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(Default::default(), cx);
            bind_keys(cx);
        });
        for (count, width) in [(0, 1_360.), (3, 760.), (14, 1_360.), (40, 760.)] {
            let tabs = (0..count)
                .map(|at| {
                    let path = folder.join(format!("{at}.md"));
                    std::fs::write(&path, "# Title").unwrap();
                    SavedTab::File { path }
                })
                .collect();
            let paths = Paths {
                home: folder.clone(),
                beacon: folder.join("beacon"),
                data: folder.clone(),
                settings: folder.join("settings.json"),
                state: folder.join("state.json"),
            };
            let state = State {
                tabs,
                active_tab: count,
                folder: Some(folder.clone()),
                ..State::default()
            };
            let mut workspace = None;
            let (_, cx) = cx.add_window_view(|window, cx| {
                let hub = cx.new(|cx| Hub::new(paths, Settings::default(), state, cx));
                let view = cx.new(|cx| Workspace::new(hub, window, cx));
                workspace = Some(view.clone());
                Root::new(view, window, cx)
            });
            let workspace = workspace.unwrap();
            cx.simulate_resize(size(px(width), px(800.)));
            workspace.read_with(cx, |this, _| assert_eq!(this.tabs.len(), count));
            for keys in [
                "ctrl-shift-s",
                "ctrl-shift-e",
                "ctrl-shift-g",
                "ctrl-shift-d",
                "ctrl-shift-j",
            ] {
                cx.simulate_keystrokes(keys);
            }
            for keys in ["ctrl-shift-n", "ctrl-shift-k"] {
                cx.simulate_keystrokes(keys);
                workspace.read_with(cx, |this, _| assert!(this.palette.is_some(), "{keys}"));
                cx.simulate_keystrokes("down right escape");
                workspace.read_with(cx, |this, _| assert!(this.palette.is_none(), "{keys}"));
            }
            drop(workspace);
            cx.update(|window, _| window.remove_window());
            cx.run_until_parked();
        }
        let started = std::time::Instant::now();
        while std::fs::remove_dir_all(&folder).is_err() {
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
