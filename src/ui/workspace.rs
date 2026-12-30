#[cfg(test)]
mod apart_tests;
mod asking;
pub mod beside;
#[cfg(test)]
mod bookmark_tests;
mod closed;
#[cfg(test)]
mod closing_tests;
pub mod crossing;
#[cfg(test)]
mod crossing_tests;
#[cfg(test)]
mod cursor_tests;
mod custom;
mod docking;
#[cfg(test)]
mod file_tests;
mod grouped;
mod layout;
mod layouts;
mod lending;
#[cfg(test)]
mod link_menu_tests;
pub mod linking;
mod looking;
pub mod packing;
#[cfg(test)]
mod restart_tests;
mod returning;
mod rules;
mod running;
pub mod saved;
mod serving;
#[cfg(test)]
mod session_tests;
mod spaces;
mod starting;
mod switcher;
#[cfg(test)]
mod tab_group_tests;
mod tab_groups;
mod tabs;
mod tour;
mod trail;
#[cfg(test)]
mod welcome_tests;

use super::parts::{HubExt, Pressed, plural};
use super::plan::PlanTab;
use crate::wsl;
use beside::{
    MoveTabInto, MoveTabOut, MoveWorkspaceOut, NewScratch, NewWindow, QuitLattice, ShowEverything,
    ShowWorkspace,
};
use crossing::Carried;
use custom::{RunMod, bind_shortcuts, saved_feature};
use layouts::NewLayout;
pub use layouts::SwitchWorkspace;
use linking::Destination;
use packing::{PackedPane, Parcel};
use saved::SavedSpace;
use spaces::Space;
pub use spaces::{
    AddWorkspaceFolder, ChooseWorkspaceFolder, CloseWorkspace, GoToWorkspace, NewWorkspace,
    NextWorkspace, PreviousWorkspace, RenameWorkspace, ReopenWorkspace,
};
pub use tabs::window_controls;

use super::changes::{ChangesTab, What, review};
use super::companions::{Company, are_out};
use super::customise::Customise;
use super::customised::ModPart;
use super::desk::{Desk, DeskEvent};
use super::dialogs;
use super::drag::{Dragged, Load};
use super::drives;
use super::explorer::{Explorer, ExplorerEvent};
use super::file_history::HistoryTab;
use super::floating::{GAP, Gone, coming, going, gone};
use super::groups::{GroupsEvent, GroupsPanel};
use super::home::Home;
use super::kinds::{file_icon, folder_icon};
use super::launcher::Launcher;
use super::mod_panel::ModPanel;
use super::motion::{Veil, fade, leave_over, leaving, rise, working};
use super::notes::{Here, NotesPanel};
use super::notifier::{Notifier, NotifierEvent};
use super::palette::{Act, Choice, Glyph, Kind, Mode, Palette, PaletteEvent};
use super::preferences::Preferences;
use super::restarting::{self, Restarting};
use super::scripts::ScriptsPanel;
use super::search_panel::{SearchEvent, SearchPanel};
use super::session::{SessionEvent, SessionTab};
use super::sessions::{SessionsEvent, SessionsPanel};
use super::shared_page::SharedPage;
use super::shared_panel::SharedPanel;
use super::source::{SourceEvent, SourcePanel};
use super::standing::Look;
use super::table::TableTab;
use super::updater;
use super::usage::UsageTab;
use super::viewer::{self, FileEvent, FileTab};
use super::web::{self, WebEvent, WebTab};
use super::welcome::{self, Welcome};
use super::windows::{self, Contents};
use super::{Hub, HubEvent, Open, agent_icon, icon, meter, state_mark};
use crate::TITLE;
use crate::agents::Agent;
use crate::away::is_away;
use crate::beacon::{self, Source};
use crate::custom::SHORTCUTS;
use crate::docks::{Area, Docks};
use crate::features;
use crate::files;
use crate::frame::{Frame, GRABBING};
use crate::git;
use crate::groups::Member;
use crate::handed::Handed;
use crate::live::Activity;
use crate::panes::{Rect, Side, Tree};
use crate::scopes::lead;
use crate::settings::{SavedPane, SavedTab, Shared, TabGroup, WindowPlace};
use crate::shared_mods::Part;
use crate::terminal::{Find, LIVES_ON};
use crate::theme::{self, ink};
use crate::versions::RESTART;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rules::{Plan, Seen, Sort, Spot, Subject, Wanted};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tab_groups::{DuplicateTab, Lifted, NewTabGroup, SideBySide, Ungroup};

const MESSAGE_FOR: Duration = Duration::from_secs(7);
const CLOSED_KEPT: usize = 20;
const USED_KEPT: usize = 50;
const SHIFT: f32 = 18.;
const RAIL_BUTTON: f32 = 34.;
const RAIL_STEP: f32 = 38.;
const RAIL_EDGE: f32 = 8.;
const SAVING_LOOKS: Duration = Duration::from_millis(50);
const NOTHING_TO_SAVE: &str = "Nothing to save";
const BOTTOM: u64 = 0;
static NEXT: AtomicU64 = AtomicU64::new(1);
const SETUP_WAITS: Duration = Duration::from_millis(1_500);
const LIMITS_EVERY_MS: u64 = 15 * 60_000;
const LIMITS_AT_WORK_MS: u64 = 5 * 60_000;

actions!(
    lattice,
    [
        Search,
        SwitchFolder,
        AskAgent,
        AddToMessage,
        OpenSelected,
        AskAside,
        CallSession,
        CopySession,
        TurnSession,
        ShowBoard,
        ChooseFolder,
        NewSession,
        NewTerminal,
        NewNote,
        NewWebTab,
        SavePage,
        ToggleBookmarks,
        CloseTab,
        ReopenTab,
        NextTab,
        PreviousTab,
        RecentTab,
        EarlierTab,
        GoBack,
        GoForward,
        RunCommand,
        ShowOverview,
        ShowSessions,
        ShowFiles,
        ShowGit,
        ShowScripts,
        ShowUsage,
        ShowTable,
        ShowPreferences,
        ShowStrata,
        ShowCustomise,
        SetUpAgents,
        TakeTour,
        TogglePanel,
        ToggleNotes,
        SendToStrata,
        Save,
        SaveAll,
        SplitRight,
        SplitDown,
        MoveAcross,
        PinTab,
        CloseOthers,
        CloseRight,
        CloseAll,
        EvenPanes,
        FocusLeft,
        FocusRight,
        FocusUp,
        FocusDown,
        ShowGroups,
        NewGroup,
        GroupOpenTabs,
        ImportGroups,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        ToggleRight,
        ToggleBottom,
        NewBottomTerminal,
        ResetLayout,
        QuickOpen,
        SearchFiles,
        NextResult,
        PreviousResult,
    ]
);

#[derive(Clone, PartialEq, Action)]
#[action(namespace = lattice, no_json)]
pub struct GoToTab(usize);

#[derive(Clone, PartialEq, Action)]
#[action(namespace = lattice, no_json)]
pub struct OpenGroup(pub usize);

#[derive(Clone, PartialEq, Action)]
#[action(namespace = lattice, no_json)]
pub struct SetUp(pub Agent);

pub fn bind_keys(cx: &mut App) {
    bind_shortcuts(&Default::default(), &[], cx);
}

fn number_above(noted: u64) {
    NEXT.fetch_max(noted + 1, Ordering::Relaxed);
}

fn fresh() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn bring_forward(window: &Window, cx: &App) {
    if let Some(frame) = Frame::of(window) {
        cx.spawn(async move |_| frame.bring_forward()).detach();
    }
}

fn step_aside(hides: bool, window: &Window, cx: &App) {
    let Some(frame) = Frame::of(window) else {
        return;
    };
    if hides {
        cx.spawn(async move |_| frame.hide()).detach();
    } else {
        window.minimize_window();
    }
}

const COMMANDS: [(IconName, &dyn Action); 77] = [
    (IconName::Plus, &NewSession),
    (IconName::SquareTerminal, &NewTerminal),
    (IconName::BotMessageSquare, &AskAgent),
    (IconName::Paperclip, &AddToMessage),
    (IconName::Globe, &OpenSelected),
    (IconName::Globe, &NewWebTab),
    (IconName::Star, &SavePage),
    (IconName::Bookmark, &ToggleBookmarks),
    (IconName::SquarePen, &NewNote),
    (IconName::House, &ShowOverview),
    (IconName::Layers, &ShowStrata),
    (IconName::NotebookPen, &SendToStrata),
    (IconName::ChartColumn, &ShowUsage),
    (IconName::Users, &ShowTable),
    (IconName::Settings, &ShowPreferences),
    (IconName::Blocks, &ShowCustomise),
    (IconName::Bot, &SetUpAgents),
    (IconName::Lightbulb, &TakeTour),
    (IconName::FileSearch, &QuickOpen),
    (IconName::Search, &SearchFiles),
    (IconName::ArrowDown, &NextResult),
    (IconName::ArrowUp, &PreviousResult),
    (IconName::FolderOpen, &SwitchFolder),
    (IconName::MessageSquareText, &ShowSessions),
    (IconName::FolderTree, &ShowFiles),
    (IconName::GitBranch, &ShowGit),
    (IconName::Play, &ShowScripts),
    (IconName::NotebookPen, &ToggleNotes),
    (IconName::PanelLeft, &TogglePanel),
    (IconName::Undo2, &ReopenTab),
    (IconName::Columns2, &SplitRight),
    (IconName::Rows2, &SplitDown),
    (IconName::ArrowRight, &MoveAcross),
    (IconName::Pin, &PinTab),
    (IconName::Copy, &DuplicateTab),
    (IconName::Group, &NewTabGroup),
    (IconName::Columns2, &SideBySide),
    (IconName::Ungroup, &Ungroup),
    (IconName::Close, &CloseTab),
    (IconName::Close, &CloseOthers),
    (IconName::Close, &CloseRight),
    (IconName::Close, &CloseAll),
    (IconName::ArrowRight, &NextTab),
    (IconName::ArrowLeft, &PreviousTab),
    (IconName::ArrowLeft, &GoBack),
    (IconName::ArrowRight, &GoForward),
    (IconName::Save, &Save),
    (IconName::SaveAll, &SaveAll),
    (IconName::Columns2, &EvenPanes),
    (IconName::ArrowLeft, &FocusLeft),
    (IconName::ArrowRight, &FocusRight),
    (IconName::ArrowUp, &FocusUp),
    (IconName::ArrowDown, &FocusDown),
    (IconName::Boxes, &ShowGroups),
    (IconName::Plus, &NewGroup),
    (IconName::LayoutGrid, &SwitchWorkspace),
    (IconName::AppWindow, &NewWorkspace),
    (IconName::ArrowRight, &NextWorkspace),
    (IconName::ArrowLeft, &PreviousWorkspace),
    (IconName::AppWindow, &NewWindow),
    (IconName::ExternalLink, &MoveWorkspaceOut),
    (IconName::ExternalLink, &MoveTabOut),
    (IconName::FlaskConical, &NewScratch),
    (IconName::ListFilter, &ShowEverything),
    (IconName::Close, &CloseWorkspace),
    (IconName::SquarePen, &RenameWorkspace),
    (IconName::FolderPlus, &AddWorkspaceFolder),
    (IconName::ListPlus, &GroupOpenTabs),
    (IconName::FolderInput, &ImportGroups),
    (IconName::ZoomIn, &ZoomIn),
    (IconName::ZoomOut, &ZoomOut),
    (IconName::Search, &ZoomReset),
    (IconName::PanelRight, &ToggleRight),
    (IconName::PanelBottom, &ToggleBottom),
    (IconName::SquareTerminal, &NewBottomTerminal),
    (IconName::Undo2, &ResetLayout),
    (IconName::Close, &QuitLattice),
];

fn label(command: &dyn Action) -> &'static str {
    match command.name() {
        "lattice::SwitchFolder" => "Change folder",
        "lattice::ImportGroups" => "Import VS Code session groups",
        "lattice::SplitRight" => "Split right",
        "lattice::SplitDown" => "Split down",
        name => SHORTCUTS
            .iter()
            .find(|shortcut| shortcut.action == name)
            .map(|shortcut| shortcut.label)
            .expect("a command is listed with its shortcut"),
    }
}

impl Choice {
    fn action(glyph: IconName, text: String, act: Act) -> Self {
        Self {
            kind: Kind::Action,
            glyph: Glyph::Named(glyph),
            text,
            detail: String::new(),
            when: String::new(),
            act,
        }
    }
}

type Deed = fn(&mut Workspace, &mut Window, &mut Context<Workspace>);
type DeedOn = fn(&mut Workspace, u64, &mut Window, &mut Context<Workspace>);

const DEEDS: [(&dyn Action, Deed); 60] = [
    (&NewSession, Workspace::show_launcher),
    (&NewWebTab, Workspace::open_home_page),
    (&SavePage, |this, window, cx| {
        if let Some(View::Web(view) | View::Strata(view)) = this.active_view() {
            view.update(cx, |view, cx| view.save_page(window, cx));
        }
    }),
    (&ToggleBookmarks, |this, window, cx| {
        if let Some(View::Web(view) | View::Strata(view)) = this.active_view() {
            view.update(cx, |view, cx| view.toggle_bar(cx));
            if !view.read(cx).is_typing(window, cx) {
                this.focus_active(window, cx);
            }
        }
    }),
    (&SetUpAgents, Workspace::set_up_agents),
    (&TakeTour, Workspace::take_tour),
    (&SendToStrata, Workspace::send_to_strata),
    (&CloseTab, Workspace::close_active),
    (&ReopenTab, Workspace::reopen_tab),
    (&DuplicateTab, |this, window, cx| {
        if let Some(id) = this.active() {
            this.duplicate(id, window, cx);
        }
    }),
    (&NewTabGroup, |this, window, cx| {
        if let Some(id) = this.active() {
            this.new_tab_group(this.picked_with(id), window, cx);
        }
    }),
    (&SideBySide, Workspace::side_by_side),
    (&Ungroup, |this, window, cx| {
        let group = this.active().and_then(|id| this.group_with(id));
        if let Some(id) = group.map(|group| group.id) {
            this.ungroup(id, window, cx);
        }
    }),
    (&QuickOpen, Workspace::quick_open),
    (&SearchFiles, Workspace::search_files),
    (&NewBottomTerminal, Workspace::new_bottom_terminal),
    (&ResetLayout, Workspace::reset_layout),
    (&ToggleNotes, Workspace::toggle_notes),
    (&GroupOpenTabs, Workspace::group_open_tabs),
    (&SwitchWorkspace, Workspace::show_layouts),
    (&ChooseWorkspaceFolder, Workspace::choose_workspace),
    (&NewScratch, Workspace::new_scratch),
    (&QuitLattice, Workspace::quit),
    (&EvenPanes, |this, _, cx| this.even_panes(cx)),
    (&ZoomIn, |this, _, cx| this.zoom(1, cx)),
    (&ZoomOut, |this, _, cx| this.zoom(-1, cx)),
    (&ZoomReset, |this, _, cx| this.zoom(0, cx)),
    (&NextTab, |this, window, cx| this.step(1, window, cx)),
    (&PreviousTab, |this, window, cx| this.step(-1, window, cx)),
    (&RecentTab, |this, window, cx| {
        this.step_recent(1, window, cx)
    }),
    (&EarlierTab, |this, window, cx| {
        this.step_recent(-1, window, cx)
    }),
    (&NextWorkspace, |this, window, cx| {
        this.step_space(1, window, cx)
    }),
    (&PreviousWorkspace, |this, window, cx| {
        this.step_space(-1, window, cx)
    }),
    (&GoBack, |this, window, cx| this.travel(false, window, cx)),
    (&GoForward, |this, window, cx| this.travel(true, window, cx)),
    (&SplitRight, |this, window, cx| {
        this.split(this.next_side(cx), window, cx)
    }),
    (&SplitDown, |this, window, cx| {
        this.split(this.next_side(cx).turned(), window, cx)
    }),
    (&ShowOverview, |this, window, cx| {
        this.activate(None, window, cx)
    }),
    (&ChooseFolder, |this, window, cx| {
        this.choose_folder(false, window, cx)
    }),
    (&AskAgent, |this, window, cx| {
        this.ask_about(this.about(cx), window, cx)
    }),
    (&AddToMessage, |this, window, cx| this.add_open(window, cx)),
    (&OpenSelected, |this, window, cx| {
        this.open_selected(window, cx)
    }),
    (&NewGroup, |this, window, cx| {
        this.new_group(Vec::new(), window, cx)
    }),
    (&ImportGroups, |this, _, cx| {
        this.hub.update(cx, |hub, cx| hub.import_groups(cx));
    }),
    (&NextResult, |this, _, cx| {
        this.search.update(cx, |search, cx| search.step(1, cx));
    }),
    (&PreviousResult, |this, _, cx| {
        this.search.update(cx, |search, cx| search.step(-1, cx));
    }),
    (&NewWindow, |this, window, cx| {
        this.show_palette(Mode::Open, window, cx);
        this.apart = this.palette.is_some();
    }),
    (&ShowEverything, |this, _, cx| {
        let hub = this.hub.read(cx);
        let everything = this.desk.read(cx).sight(hub).everything();
        this.show_everything(this.shown, !everything, cx);
    }),
    (&MoveTabOut, |this, window, cx| match this.active() {
        Some(id) => this.tear_off(Load::Tab(id), None, window, cx),
        None => this.say("No tab is open here".into(), false, cx),
    }),
    (&PinTab, |this, _, cx| {
        if let Some(id) = this.active() {
            this.pin(id, cx);
        }
    }),
    (&Save, |this, _, cx| {
        if let Some(View::File(view)) = this.active_view() {
            view.update(cx, |view, cx| view.save(cx));
        }
    }),
    (&SaveAll, |this, _, cx| this.save_all(cx)),
    (&TurnSession, |this, window, cx| {
        if let Some(View::Session(view)) = this.active_view() {
            view.update(cx, |view, cx| view.turn(window, cx));
        }
    }),
    (&ShowBoard, |this, window, cx| {
        if let Some(View::Session(view)) = this.active_view() {
            view.update(cx, |view, cx| view.go_to_board(window, cx));
        }
    }),
    (&AskAside, |this, window, cx| {
        if let Some(View::Session(view)) = this.active_view() {
            view.update(cx, |view, cx| view.begin_aside(window, cx));
        }
    }),
    (&CallSession, |this, window, cx| {
        if let Some(View::Session(view)) = this.active_view() {
            view.update(cx, |view, cx| view.call_or_hang_up(window, cx));
        }
    }),
    (&CopySession, |this, _, cx| {
        if let Some(View::Session(view)) = this.active_view()
            && let Some(id) = view.read(cx).id.clone()
        {
            this.hub.update(cx, |hub, cx| {
                if hub.can_copy(&id) {
                    hub.copy_session(&id, cx);
                }
            });
        }
    }),
    (&NewNote, |this, window, cx| {
        if !this.notes_shown(window, cx) {
            this.toggle_notes(window, cx);
        }
        this.notes
            .update(cx, |notes, cx| notes.write("", window, cx));
    }),
    (&ShowSessions, |this, window, cx| {
        this.show_panel(Panel::Sessions, window, cx);
        if this.shows(Panel::Sessions.key(), window, cx) {
            window.focus(&this.sessions.focus_handle(cx), cx);
        }
    }),
    (&ShowFiles, |this, window, cx| {
        this.show_panel(Panel::Files, window, cx);
        if this.shows(Panel::Files.key(), window, cx) {
            window.focus(&this.explorer.focus_handle(cx), cx);
        }
    }),
];

fn pdf(path: &Path) -> Option<String> {
    const PLAYED: [&str; 9] = [
        "pdf", "mp4", "webm", "ogg", "mp3", "wav", "m4a", "flac", "mov",
    ];
    let extension = path.extension()?.to_string_lossy().to_lowercase();
    PLAYED.contains(&extension.as_str()).then_some(())?;
    let path = path.display().to_string().replace('\\', "/");
    Some(format!(
        "file:///{}",
        path.replace('%', "%25").replace('#', "%23")
    ))
}

fn subject_of(open: &Open) -> (Subject, Sort) {
    let diff = |root: &Path, what| (Subject::Diff(root.to_owned(), what), Sort::Diff);
    match open {
        Open::Session(id) | Open::Aside(id) | Open::Message { session: id, .. } => {
            (Subject::Session(id.clone()), Sort::Conversation)
        }
        Open::Resume(id) | Open::Act(id, _) => (Subject::Session(id.clone()), Sort::Terminal),
        Open::NewSession { .. } | Open::Run { .. } | Open::Ask { .. } => {
            (Subject::Own, Sort::Terminal)
        }
        Open::Shell(cwd) => (Subject::Shell(cwd.clone()), Sort::Terminal),
        Open::Back(_) => (Subject::Own, Sort::Terminal),
        Open::File(path) | Open::FileAt { path, .. } => match pdf(path) {
            Some(url) => (Subject::Page(url), Sort::Web),
            None => (Subject::File(path.clone()), Sort::File),
        },
        Open::Compare { left, right } => diff(
            right.parent().unwrap_or(Path::new("")),
            What::Compare {
                left: left.clone(),
                right: right.clone(),
            },
        ),
        Open::Tab { private: true, .. } => (Subject::Own, Sort::Web),
        Open::Web(url) | Open::Tab { url, .. } => (Subject::Page(url.clone()), Sort::Web),
        Open::Strata(_) | Open::StrataPage(_) => (Subject::Strata, Sort::Strata),
        Open::Usage => (Subject::Usage, Sort::Usage),
        Open::Table => (Subject::Table, Sort::Table),
        Open::SharedPage(key) => (Subject::SharedPage(key.clone()), Sort::SharedPage),
        Open::Preferences | Open::Setup { .. } | Open::Changelog(_) => {
            (Subject::Settings, Sort::Settings)
        }
        Open::Customise => (Subject::Customise, Sort::Settings),
        Open::Diff { root, file, staged } => diff(
            root,
            What::File {
                file: file.clone(),
                staged: *staged,
            },
        ),
        Open::Commit {
            root,
            hash,
            subject,
        } => diff(
            root,
            What::Commit {
                hash: hash.clone(),
                subject: subject.clone(),
            },
        ),
        Open::Stash {
            root,
            hash,
            message,
        } => diff(
            root,
            What::Stash {
                hash: hash.clone(),
                message: message.clone(),
            },
        ),
        Open::Review { root, id, .. } => diff(root, What::Session(id.clone())),
        Open::Plan(plan) => (Subject::Plan(plan.clone()), Sort::Diff),
        Open::Proposal { root, proposal } => diff(root, What::Proposal(proposal.clone())),
        Open::History { path, lines } => (Subject::History(path.clone(), *lines), Sort::Diff),
        Open::Restore { .. }
        | Open::Closed { .. }
        | Open::Kept(_)
        | Open::Folder
        | Open::Page(_)
        | Open::Sheet { .. }
        | Open::Member(_)
        | Open::Group(_)
        | Open::GroupHere { .. }
        | Open::Workspace(_)
        | Open::Script(_)
        | Open::Place(_)
        | Open::Handed(_)
        | Open::HandOver(_)
        | Open::AddToMessage(_)
        | Open::Remark { .. }
        | Open::About(_) => {
            unreachable!()
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Panel {
    Sessions,
    Files,
    Git,
    Scripts,
    Groups,
    Mods,
    Notes,
    Search,
}

impl Panel {
    const ALL: [(Self, &'static str); 8] = [
        (Self::Sessions, "sessions"),
        (Self::Files, "files"),
        (Self::Git, "git"),
        (Self::Scripts, "scripts"),
        (Self::Groups, "groups"),
        (Self::Mods, "mods"),
        (Self::Notes, "notes"),
        (Self::Search, "search"),
    ];

    fn key(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(panel, _)| *panel == self)
            .map_or("sessions", |(_, key)| key)
    }

    fn of(key: &str) -> Option<Self> {
        Self::from_key(key).or_else(|| {
            let own = ModPart::read(key).is_some_and(|(_, part, _)| part == ModPart::Panel);
            let shared = Part::read(key).is_some_and(|(_, part, _)| part == Part::Widget);
            (own || shared).then_some(Self::Mods)
        })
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
    History(Entity<HistoryTab>),
    Plan(Entity<PlanTab>),
    Usage(Entity<UsageTab>),
    Table(Entity<TableTab>),
    SharedPage(Entity<SharedPage>),
    Preferences(Entity<Preferences>),
    Customise(Entity<Customise>),
}

impl View {
    fn element(&self) -> AnyElement {
        match self {
            Self::Session(view) => view.clone().into_any_element(),
            Self::File(view) => view.clone().into_any_element(),
            Self::Web(view) | Self::Strata(view) => view.clone().into_any_element(),
            Self::Changes(view) => view.clone().into_any_element(),
            Self::History(view) => view.clone().into_any_element(),
            Self::Plan(view) => view.clone().into_any_element(),
            Self::Usage(view) => view.clone().into_any_element(),
            Self::Table(view) => view.clone().into_any_element(),
            Self::SharedPage(view) => view.clone().into_any_element(),
            Self::Preferences(view) => view.clone().into_any_element(),
            Self::Customise(view) => view.clone().into_any_element(),
        }
    }

    fn glyph(&self, cx: &App) -> Glyph {
        Glyph::Named(match self {
            Self::Session(view) => match view.read(cx).agent {
                Some(agent) => return Glyph::Agent(agent),
                None => IconName::SquareTerminal,
            },
            Self::File(view) => return Glyph::File(file_icon(&view.read(cx).path)),
            Self::Web(_) => IconName::Globe,
            Self::Strata(_) => IconName::Layers,
            Self::Changes(_) => IconName::GitCommitHorizontal,
            Self::History(_) => IconName::RotateCcwClock,
            Self::Plan(_) => IconName::ListTodo,
            Self::Usage(_) => IconName::ChartColumn,
            Self::Table(_) => IconName::Users,
            Self::SharedPage(view) => view.read(cx).icon(cx),
            Self::Preferences(_) => IconName::Settings,
            Self::Customise(_) => IconName::Blocks,
        })
    }

    fn face(&self, hub: &Hub, cx: &App) -> Face {
        Face {
            glyph: self.glyph(cx),
            title: self.title(cx).into(),
            place: self.place(hub, cx).into(),
            member: self.member(hub, cx),
            session: self.session_id(cx).map(str::to_owned),
            activity: match self {
                Self::Session(view) => view.read(cx).stands(cx),
                _ => None,
            },
            look: match self {
                Self::Session(view) => view.read(cx).mark(cx),
                _ => None,
            },
            asleep: self.session_id(cx).is_some_and(|id| hub.is_asleep(id)),
            on_call: self.is_on_call(cx),
            has_picture: matches!(self, Self::Session(view) if view.read(cx).shows_a_picture()),
            unsaved: self.file(cx).is_some_and(|file| file.unsaved),
        }
    }

    fn watch(&self, id: u64, cx: &mut Context<Workspace>) -> Subscription {
        fn each<T: 'static>(
            view: &Entity<T>,
            id: u64,
            cx: &mut Context<Workspace>,
        ) -> Subscription {
            cx.observe(view, move |this, _, cx| this.look_at(id, cx))
        }
        match self {
            Self::Session(view) => each(view, id, cx),
            Self::File(view) => each(view, id, cx),
            Self::Web(view) | Self::Strata(view) => each(view, id, cx),
            Self::Changes(view) => each(view, id, cx),
            Self::History(view) => each(view, id, cx),
            Self::Plan(view) => each(view, id, cx),
            Self::Usage(view) => each(view, id, cx),
            Self::Table(view) => each(view, id, cx),
            Self::SharedPage(view) => each(view, id, cx),
            Self::Preferences(view) => each(view, id, cx),
            Self::Customise(view) => each(view, id, cx),
        }
    }

    fn session_id<'a>(&self, cx: &'a App) -> Option<&'a str> {
        match self {
            Self::Session(view) => view.read(cx).id.as_deref(),
            _ => None,
        }
    }

    fn is_on_call(&self, cx: &App) -> bool {
        matches!(self, Self::Session(view) if view.read(cx).is_on_call())
    }

    fn file<'a>(&self, cx: &'a App) -> Option<&'a FileTab> {
        match self {
            Self::File(view) => Some(view.read(cx)),
            _ => None,
        }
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

    fn is_page(&self, cx: &App) -> bool {
        match self {
            Self::Web(_) | Self::Strata(_) => true,
            Self::File(view) => view.read(cx).is_page(),
            _ => false,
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
            Self::History(view) => view.read(cx).title(),
            Self::Plan(view) => view.read(cx).title.clone(),
            Self::Usage(_) => "Usage".to_owned(),
            Self::Table(_) => "Round table".to_owned(),
            Self::SharedPage(view) => view.read(cx).title(cx),
            Self::Preferences(_) => "Settings".to_owned(),
            Self::Customise(_) => "Customise".to_owned(),
        }
    }

    fn saved(&self, cx: &App) -> Option<SavedTab> {
        match self {
            Self::Session(view) => {
                let view = view.read(cx);
                match (&view.id, view.agent) {
                    (Some(id), _) => Some(SavedTab::Session { id: id.clone() }),
                    (None, _) => view.saved_terminal(cx),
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
            Self::Table(_) => Some(SavedTab::Table),
            Self::SharedPage(view) => Some(SavedTab::SharedPage {
                key: view.read(cx).key.to_string(),
            }),
            Self::Preferences(_) => Some(SavedTab::Settings),
            Self::Customise(_) => Some(SavedTab::Customise),
            Self::Plan(_) => None,
            Self::History(view) => {
                let view = view.read(cx);
                Some(SavedTab::History {
                    path: view.path.clone(),
                    lines: view.lines,
                })
            }
            Self::Changes(view) => {
                let view = view.read(cx);
                match view.what.clone() {
                    What::Commit { hash, subject } => Some(SavedTab::Commit {
                        root: view.root.clone(),
                        hash,
                        subject,
                    }),
                    What::Compare { left, right } => Some(SavedTab::Compare { left, right }),
                    What::File { .. }
                    | What::Stash { .. }
                    | What::Session(_)
                    | What::Proposal(_) => None,
                }
            }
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
            Self::History(view) => view.update(cx, |view, cx| view.show(shown, window, cx)),
            Self::Table(view) => view.update(cx, |view, cx| view.show(shown, window, cx)),
            Self::Customise(view) => view.update(cx, |view, cx| view.show(shown, cx)),
            Self::SharedPage(view) => {
                let shown = shown && window.is_visible();
                view.update(cx, |view, cx| view.show(shown, cx));
            }
            Self::Changes(view) => {
                let shown = shown && window.is_visible();
                view.update(cx, |view, cx| view.show(shown, cx));
            }
            Self::Plan(_) | Self::Usage(_) | Self::Preferences(_) => {}
        }
    }

    fn subject(&self, cx: &App) -> Subject {
        match self {
            Self::Session(view) => {
                let session = view.read(cx);
                match &session.id {
                    Some(id) => Subject::Session(id.clone()),
                    None if session.untouched_shell(cx) => Subject::Shell(session.cwd.clone()),
                    None => Subject::Own,
                }
            }
            Self::File(view) => Subject::File(view.read(cx).path.clone()),
            Self::Web(view) => {
                let page = view.read(cx);
                if page.private || page.url == web::START {
                    Subject::Own
                } else {
                    Subject::Page(page.url.clone())
                }
            }
            Self::Strata(_) => Subject::Strata,
            Self::Changes(view) => {
                let view = view.read(cx);
                Subject::Diff(view.root.clone(), view.what.clone())
            }
            Self::History(view) => {
                let view = view.read(cx);
                Subject::History(view.path.clone(), view.lines)
            }
            Self::Plan(view) => Subject::Plan(view.read(cx).plan.clone()),
            Self::Usage(_) => Subject::Usage,
            Self::Table(_) => Subject::Table,
            Self::SharedPage(view) => Subject::SharedPage(view.read(cx).key.clone()),
            Self::Preferences(_) => Subject::Settings,
            Self::Customise(_) => Subject::Customise,
        }
    }

    fn sort(&self, cx: &App) -> Sort {
        match self {
            Self::Session(view) => {
                let session = view.read(cx);
                if session.agent.is_none() || session.terminal.is_some() {
                    Sort::Terminal
                } else {
                    Sort::Conversation
                }
            }
            Self::File(_) => Sort::File,
            Self::Web(_) => Sort::Web,
            Self::Strata(_) => Sort::Strata,
            Self::Changes(_) | Self::History(_) | Self::Plan(_) => Sort::Diff,
            Self::Usage(_) => Sort::Usage,
            Self::Table(_) => Sort::Table,
            Self::SharedPage(_) => Sort::SharedPage,
            Self::Preferences(_) | Self::Customise(_) => Sort::Settings,
        }
    }
}

struct Tab {
    id: u64,
    view: View,
    face: Face,
    preview: bool,
    pinned: bool,
    _subscriptions: (Option<Subscription>, Subscription),
}

impl Tab {
    fn icon(&self, cx: &App) -> AnyElement {
        if self.face.on_call {
            let color = ink(cx).positive;
            return icon(IconName::Phone, 13.)
                .text_color(color)
                .into_any_element();
        }
        if let View::Web(view) = &self.view
            && let Some(guest) = view.read(cx).guest()
        {
            return agent_icon(guest.agent, 13.).into_any_element();
        }
        if let View::Web(view) = &self.view
            && let Some(picture) = view.read(cx).icon(cx)
        {
            return img(picture).size(px(13.)).into_any_element();
        }
        self.face.glyph.mark(13., None)
    }
}

#[derive(PartialEq)]
struct Face {
    glyph: Glyph,
    title: SharedString,
    place: SharedString,
    member: Option<Member>,
    session: Option<String>,
    activity: Option<Activity>,
    look: Option<Look>,
    asleep: bool,
    on_call: bool,
    has_picture: bool,
    unsaved: bool,
}

#[derive(Clone, Default)]
struct Pane {
    id: u64,
    tabs: Vec<u64>,
    active: Option<u64>,
    used: Vec<Option<u64>>,
    groups: Vec<TabGroup<u64>>,
    enters_from: f32,
    drawn: f32,
    has_buttons: bool,
}

impl Pane {
    fn new(id: u64) -> Self {
        Self {
            id,
            ..Self::default()
        }
    }
}

struct Switching {
    pane: u64,
    order: Vec<Option<u64>>,
    at: usize,
}

pub struct Workspace {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    window: AnyWindowHandle,
    gone: bool,
    apart: bool,
    titled: String,
    focus: FocusHandle,
    home: Entity<Home>,
    sessions: Entity<SessionsPanel>,
    explorer: Entity<Explorer>,
    search: Entity<SearchPanel>,
    source: Entity<SourcePanel>,
    scripts: Entity<ScriptsPanel>,
    notes: Entity<NotesPanel>,
    mod_panels: BTreeMap<SharedString, Entity<ModPanel>>,
    shared_panels: BTreeMap<SharedString, Entity<SharedPanel>>,
    zoomed: u32,
    notifier: Entity<Notifier>,
    company: Entity<Company>,
    groups: Entity<GroupsPanel>,
    tabs: Vec<Tab>,
    panes: Tree<Pane>,
    focused: u64,
    visited: Vec<u64>,
    last_talk: Option<u64>,
    area: Rect,
    aim: Option<layout::Aim>,
    closed: Vec<Open>,
    closing_group: Option<u64>,
    bottom: Pane,
    docks: Docks,
    carrying: Option<docking::Carrying>,
    landing: Option<(SharedString, bool)>,
    bare: Option<Area>,
    palette: Option<(AnyView, Subscription)>,
    closing: Option<(AnyView, Task<()>)>,
    veil: Entity<Veil>,
    welcome: Option<Entity<Welcome>>,
    tour: Option<tour::Tour>,
    offers_tour: bool,
    searching: Option<Mode>,
    switching: Option<Switching>,
    trails: BTreeMap<u64, trail::Trail>,
    menu: Option<(Point<Pixels>, Entity<PopupMenu>, Subscription)>,
    menu_gone: Option<Gone<(Point<Pixels>, Entity<PopupMenu>)>>,
    tab_gone: Option<Gone<tabs::LastLook>>,
    message: Option<(SharedString, bool)>,
    messages: usize,
    undoable: bool,
    brought_in: bool,
    covered: bool,
    working: BTreeSet<String>,
    asked: usize,
    leaving: bool,
    held: Option<u64>,
    pulled_from: Option<Pane>,
    picked: Vec<u64>,
    into_group: Option<u64>,
    opener: Option<u64>,
    sending: Option<Destination>,
    _offering: Option<Subscription>,
    _greeting: Option<(Subscription, Task<()>)>,
    _message: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
    spaces: Vec<Space>,
    shown: usize,
}

impl Workspace {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let notifier = cx.new(|cx| {
            let mut notifier = Notifier::new(hub.clone(), cx);
            notifier.set_in_front(window.is_window_active(), cx);
            notifier
        });
        hub.update(cx, |hub, cx| hub.look_for_groups(cx));
        let state = hub.read(cx).state.clone();
        let mut this = Self::blank(hub, notifier, window, cx);
        let backs = this.meet_behind(window, cx);
        this.restore_spaces(&state, window, cx);
        if !this.hub.read(cx).background {
            this.open_waiting(cx);
        }
        this.hub.update(cx, |hub, cx| hub.follow_handed(cx));
        this.bring_back(backs, window, cx);
        if this.hub.read(cx).awaits_keeper {
            this.look_behind(window, cx);
        }
        this
    }

    pub fn beside(
        hub: Entity<Hub>,
        notifier: Entity<Notifier>,
        contents: Contents,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self::blank(hub, notifier, window, cx);
        for packed in contents.spaces {
            let space = this.build_space(packed, window, cx);
            this.spaces.push(space);
        }
        let shown = this.space_at(contents.current).unwrap_or_default();
        this.enter_space(shown, window, cx);
        this
    }

    fn welcome(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<Welcome> {
        if let Some(welcome) = &self.welcome {
            return welcome.clone();
        }
        let desk = self.desk.clone();
        let welcome = cx.new(|cx| Welcome::new(desk, cx));
        let closed = cx.subscribe_in(&welcome, window, |_, _, _: &welcome::Closed, window, cx| {
            cx.defer_in(window, Self::first_tour);
        });
        self._subscriptions.push(closed);
        self.welcome = Some(welcome.clone());
        welcome
    }

    pub fn greet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            for agent in Agent::ALL {
                hub.ask_sign_in(agent, cx);
            }
        });
        let hub = self.hub.read(cx);
        if hub.plain {
            return;
        }
        if hub.state.welcomed.unwrap_or(!hub.has_no_agent()) {
            self.offers_tour = true;
            return;
        }
        let welcome = self.welcome(window, cx);
        self._greeting = Some((
            cx.observe_in(&welcome, window, |this, _, window, cx| {
                this.meet(false, window, cx);
            }),
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(SETUP_WAITS).await;
                this.update_in(cx, |this, window, cx| this.meet(true, window, cx))
                    .ok();
            }),
        ));
        cx.defer_in(window, |this, window, cx| this.meet(false, window, cx));
    }

    fn meet(&mut self, is_late: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(welcome) = self.welcome.clone().filter(|_| self._greeting.is_some()) else {
            return;
        };
        match welcome.read(cx).has_everything(cx) {
            None if !is_late => return,
            Some(true) => welcome.update(cx, |welcome, cx| welcome.finish(cx)),
            _ => self.show_setup(window, cx),
        }
        self._greeting = None;
    }

    fn set_up_agents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let welcome = self.welcome(window, cx);
        welcome.update(cx, |welcome, cx| welcome.look(cx));
        self.show_setup(window, cx);
    }

    fn set_up(&mut self, agent: Agent, window: &mut Window, cx: &mut Context<Self>) {
        self.set_up_agents(window, cx);
        self.welcome(window, cx)
            .update(cx, |welcome, cx| welcome.set_up(agent, window, cx));
    }

    fn show_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.has_active_dialog(cx) {
            self.end_tour(window, cx);
            welcome::show(self.welcome(window, cx), window, cx);
        }
    }

    fn open_waiting(&self, cx: &mut Context<Self>) {
        let (hub, notifier) = (self.hub.clone(), self.notifier.clone());
        if hub.update(cx, |hub, _| {
            std::mem::replace(&mut hub.screens.reopened, true)
        }) {
            return;
        }
        cx.defer(move |cx| {
            for saved in hub.read(cx).screens.waiting.clone() {
                windows::open(hub.clone(), notifier.clone(), saved.into(), false, cx);
            }
        });
    }

    fn blank(
        hub: Entity<Hub>,
        notifier: Entity<Notifier>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let handle = window.window_handle();
        let desk = cx.new(|_| Desk::new(hub.clone()));
        let workspace = cx.weak_entity();
        hub.update(cx, |hub, _| {
            hub.show_screen(handle, workspace, desk.downgrade());
        });
        if let Some(frame) = Frame::of(window) {
            frame.mark();
        }
        let sessions = cx.new(|cx| SessionsPanel::new(desk.clone(), window, cx));
        let explorer = cx.new(|cx| Explorer::new(desk.clone(), cx));
        let search = cx.new(|cx| SearchPanel::new(desk.clone(), window, cx));
        let source = cx.new(|cx| SourcePanel::new(desk.clone(), window, cx));
        let scripts = cx.new(|cx| ScriptsPanel::new(desk.clone(), window, cx));
        let notes = cx.new(|cx| NotesPanel::new(desk.clone(), window, cx));
        let home = cx.new(|cx| Home::new(desk.clone(), window, cx));
        let company = cx.new(|cx| Company::new(desk.clone(), window, cx));
        let groups = cx.new(|cx| GroupsPanel::new(desk.clone(), cx));
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| this.may_leave(window, cx))
                .unwrap_or(true)
        });
        let subscriptions = vec![
            Self::escape_cancels_drags(cx),
            cx.subscribe_in(&hub, window, |this, _, event, window, cx| match event {
                HubEvent::SettingsChanged => {
                    this.restyle(cx);
                    this.tell_beside(cx);
                }
                HubEvent::Customised => this.customised(window, cx),
                HubEvent::FilesMoved(pairs) => this.files_moved(pairs, window, cx),
                HubEvent::FilesRemoved(paths) => this.files_removed(paths, window, cx),
                HubEvent::SessionDeleted(id) => this.session_deleted(id, window, cx),
                _ if !this.is_front(cx) => {}
                HubEvent::Open(open) => this.open(open.clone(), window, cx),
                HubEvent::OpenQuietly(open) => this.open_quietly(open.clone(), window, cx),
                HubEvent::Started(id) => this.open_behind(id.clone(), window, cx),
                HubEvent::Raise => bring_forward(window, cx),
                HubEvent::Said(text, failed) => this.say(text.clone(), *failed, cx),
                HubEvent::Folder(folder) => {
                    this.look_in(folder.clone(), window, cx, |this, folder, _, cx| {
                        this.desk
                            .update(cx, |desk, cx| desk.pick_folder(folder, cx));
                    });
                }
                HubEvent::Staged
                | HubEvent::Reviewed(_)
                | HubEvent::MessageKept(_)
                | HubEvent::NotesKept
                | HubEvent::PagesKept
                | HubEvent::Save(..)
                | HubEvent::Typed(..)
                | HubEvent::Deliver(..)
                | HubEvent::Interrupt(_)
                | HubEvent::Named(..)
                | HubEvent::Wake(_) => {}
                HubEvent::Undoable(text) => {
                    this.say(text.clone(), false, cx);
                    this.undoable = true;
                }
                HubEvent::BroughtIn(text) => {
                    this.say(text.clone(), false, cx);
                    this.brought_in = true;
                }
                HubEvent::Restart => {
                    if this.nothing_is_lost(true, window, cx) {
                        this.leave_all(cx);
                    }
                }
                HubEvent::Close => this.stop_and_close(window, cx),
            }),
            cx.observe_in(&hub, window, |this, _, window, cx| this.follow(window, cx)),
            cx.subscribe_in(&desk, window, |this, _, event, window, cx| match event {
                DeskEvent::FolderChanged => cx.notify(),
                DeskEvent::Started(space, session) => {
                    this.started_behind(*space, session.clone(), window, cx);
                }
                DeskEvent::Everything(everything) => {
                    let shown = this.shown;
                    this.show_everything(shown, *everything, cx);
                }
            }),
            cx.observe(&source, |_, _, cx| cx.notify()),
            cx.subscribe_in(&sessions, window, |this, _, event, window, cx| {
                let SessionsEvent::Menu(at, menu) = event;
                this.show_menu(*at, menu.clone(), window, cx);
            }),
            cx.subscribe_in(
                &explorer,
                window,
                |this, _, event, window, cx| match event {
                    ExplorerEvent::Menu(at, menu) => this.show_menu(*at, menu.clone(), window, cx),
                    ExplorerEvent::Keep(folder) => {
                        let current = this.desk.read(cx).folder.clone();
                        let space = &mut this.spaces[this.shown];
                        if space.folders.is_empty() {
                            space.folders.extend(current);
                        }
                        let id = space.id;
                        this.add_to_space(id, folder.clone(), cx);
                    }
                    ExplorerEvent::Find(include) => {
                        this.show_panel(Panel::Search, window, cx);
                        this.search.update(cx, |search, cx| {
                            search.find_in(include.clone(), window, cx);
                        });
                    }
                },
            ),
            cx.subscribe_in(&search, window, |this, _, event, window, cx| match event {
                SearchEvent::Replace(target) => {
                    let others = this.hub.read(cx).screens.beside(this.window);
                    let unsaved = others
                        .filter_map(|other| other.workspace.upgrade())
                        .flat_map(|other| other.read(cx).unsaved_files(cx).collect::<Vec<_>>())
                        .chain(this.unsaved_files(cx))
                        .map(|file| file.read(cx).path.clone())
                        .collect();
                    this.search
                        .update(cx, |search, cx| search.replace(*target, unsaved, cx));
                }
                SearchEvent::Written => {
                    this.reload_files(window, cx);
                    this.source.update(cx, |source, cx| source.refresh(cx));
                }
            }),
            cx.subscribe_in(&source, window, |this, _, event, window, cx| {
                let SourceEvent::Menu(at, menu) = event;
                this.show_menu(*at, menu.clone(), window, cx);
            }),
            cx.subscribe_in(&notifier, window, |this, _, event, window, cx| {
                if !this.is_front(cx) {
                    return;
                }
                let open = match event {
                    NotifierEvent::Open(id) => id.clone().map(Open::Session),
                    NotifierEvent::Quit => {
                        bring_forward(window, cx);
                        this.quit(window, cx);
                        return;
                    }
                    NotifierEvent::StopAndClose => return this.stop_and_close(window, cx),
                };
                let elsewhere = open.as_ref().and_then(|open| this.elsewhere(open, cx));
                if elsewhere.is_none() {
                    bring_forward(window, cx);
                }
                if let Some(open) = open {
                    this.open(open, window, cx);
                }
            }),
            cx.subscribe_in(&groups, window, |this, _, event, window, cx| {
                let GroupsEvent::Menu(at, menu) = event;
                this.show_menu(*at, menu.clone(), window, cx);
            }),
            cx.observe_window_activation(window, |this, window, cx| this.woke(window, cx)),
            cx.observe_window_visibility(window, |this, _, window, cx| {
                if window.is_visible() {
                    this.opened_again(window, cx);
                }
                this.watch_agents(window, cx);
                this.settle(window, cx);
            }),
            cx.observe_window_bounds(window, |this, window, cx| this.keep_zoom(window, cx)),
            cx.observe_window_appearance(window, |this, window, cx| {
                theme::system_changed(window.appearance(), cx);
                this.restyle(cx);
            }),
        ];
        cx.defer_in(window, |this, window, cx| {
            this.customised(window, cx);
            this.settle(window, cx);
            this.focus_active(window, cx);
        });
        let pane = fresh();
        Self {
            desk,
            window: handle,
            gone: false,
            apart: false,
            titled: String::new(),
            focus: cx.focus_handle(),
            home,
            sessions,
            explorer,
            search,
            source,
            scripts,
            notes,
            mod_panels: BTreeMap::new(),
            shared_panels: BTreeMap::new(),
            zoomed: 100,
            notifier,
            company,
            groups,
            tabs: Vec::new(),
            panes: Tree::Pane(Pane::new(pane)),
            focused: pane,
            visited: Vec::new(),
            last_talk: None,
            area: Rect::default(),
            aim: None,
            closed: Vec::new(),
            closing_group: None,
            bottom: Pane::new(BOTTOM),
            docks: Docks::default(),
            carrying: None,
            landing: None,
            bare: None,
            palette: None,
            closing: None,
            veil: cx.new(|cx| Veil::new(cx)),
            welcome: None,
            tour: None,
            offers_tour: false,
            searching: None,
            switching: None,
            trails: BTreeMap::new(),
            menu: None,
            menu_gone: None,
            tab_gone: None,
            message: None,
            messages: 0,
            undoable: false,
            brought_in: false,
            covered: false,
            working: BTreeSet::new(),
            asked: 0,
            leaving: false,
            held: None,
            pulled_from: None,
            picked: Vec::new(),
            into_group: None,
            opener: None,
            sending: None,
            _offering: None,
            _greeting: None,
            _message: None,
            _subscriptions: subscriptions,
            spaces: Vec::new(),
            shown: 0,
            hub,
        }
    }

    fn is_front(&self, cx: &App) -> bool {
        self.hub.read(cx).screens.is_front(self.window)
    }

    fn load(
        &mut self,
        packed: Tree<PackedPane>,
        focused: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut contents = Vec::new();
        self.panes = packed.map(&mut |pane| {
            contents.push(pane);
            Pane::new(fresh())
        });
        let ids = self.order();
        self.focused = ids.get(focused).copied().unwrap_or(ids[0]);
        for (pane, packed) in ids.into_iter().zip(contents) {
            let filled = !packed.tabs.is_empty();
            self.restore(pane, packed, 0, window, cx);
            if filled && self.pane(pane).tabs.is_empty() {
                self.prune(pane);
            }
        }
        self.normalize();
    }

    fn restore(
        &mut self,
        pane: u64,
        packed: PackedPane,
        first: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut placed = BTreeMap::new();
        for (at, parcel) in packed.tabs.into_iter().enumerate() {
            let mut known = None;
            let parcel = match parcel {
                Parcel::Saved(tab) => match self.comes_back(tab, cx) {
                    Some(tab) => Parcel::Saved(tab),
                    None => continue,
                },
                parcel => parcel,
            };
            let (view, subscription) = match parcel {
                Parcel::Saved(tab)
                    if saved_feature(&tab)
                        .is_some_and(|feature| !self.hub.read(cx).on(feature)) =>
                {
                    continue;
                }
                Parcel::Saved(tab) => self.make(tab.into(), window, cx),
                Parcel::Open(open) => self.make(open, window, cx),
                Parcel::File { path, drafted } => self.file_view(path, drafted, window, cx),
                Parcel::Session(tab, view) => {
                    known = Some(tab);
                    view.update(cx, |view, cx| view.settle_in(window, cx));
                    self.session_view(view, window, cx)
                }
            };
            let id = self.insert(pane, view, subscription, Some(first + at), cx);
            if let Some(known) = known {
                self.hub.update(cx, |hub, _| hub.tab_moved(known, id));
            }
            let tab = self.entry_mut(id);
            tab.preview = packed.preview.contains(&at);
            tab.pinned = packed.pinned.contains(&at);
            placed.insert(at, id);
            if packed.active == at + 1 {
                let pane = self.pane_mut(pane);
                pane.active = Some(id);
                pane.used.push(Some(id));
            }
        }
        if self.hub.read(cx).on("tab-groups") {
            let groups = packed.groups.iter();
            let groups = groups.filter_map(|group| group.keep(|at| placed.get(at).copied()));
            let pane = self.pane_mut(pane);
            pane.groups.extend(groups.map(|group| TabGroup {
                id: fresh(),
                ..group
            }));
            pane.gather();
            if let Some(active) = pane.active {
                pane.show(active);
            }
        }
    }

    fn make(
        &mut self,
        open: Open,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (View, Option<Subscription>) {
        let (hub, desk) = (self.hub.clone(), self.desk.clone());
        match open {
            Open::Session(id)
            | Open::Resume(id)
            | Open::Act(id, _)
            | Open::Aside(id)
            | Open::Message { session: id, .. } => {
                let kept = hub.update(cx, |hub, _| hub.without_tab.remove(&id));
                let view = match kept.filter(|view| view.read(cx).is_running(cx)) {
                    Some(view) => {
                        view.update(cx, |view, cx| view.settle_in(window, cx));
                        view
                    }
                    None => cx.new(|cx| SessionTab::past(hub, id, window, cx)),
                };
                self.session_view(view, window, cx)
            }
            Open::NewSession {
                agent,
                cwd,
                account,
            } => {
                let view = cx.new(|cx| SessionTab::start(hub, agent, cwd, account, window, cx));
                self.session_view(view, window, cx)
            }
            Open::Shell(cwd) => {
                let view = cx.new(|cx| SessionTab::shell(hub, cwd, window, cx));
                self.session_view(view, window, cx)
            }
            Open::Back(back) => {
                let noted = hub.update(cx, |hub, _| hub.behind.remove(&back.id));
                let back = noted.unwrap_or(*back);
                let view = cx.new(|cx| SessionTab::back(hub, back, window, cx));
                view.update(cx, |view, cx| view.begin(None, window, cx));
                self.session_view(view, window, cx)
            }
            Open::File(path) | Open::FileAt { path, .. } => match pdf(&path) {
                Some(url) => self.web_view(url, false, false, window, cx),
                None => self.file_view(path, true, window, cx),
            },
            Open::Web(url) => self.web_view(url, false, false, window, cx),
            Open::Tab { url, private } => self.web_view(url, false, private, window, cx),
            Open::Strata(page) => {
                let url = self.strata_url(page, cx);
                self.web_view(url, true, false, window, cx)
            }
            Open::StrataPage(page) => {
                let url = self.strata_url(&page, cx);
                self.web_view(url, true, false, window, cx)
            }
            Open::Usage => (View::Usage(cx.new(|cx| UsageTab::new(hub, cx))), None),
            Open::Plan(plan) => {
                let view = cx.new(|cx| PlanTab::new(hub, plan, cx));
                let judged = cx.subscribe_in(&view, window, |this, view, _, window, cx| {
                    let is_it = |shown: &View| matches!(shown, View::Plan(known) if known == view);
                    this.drop_view(is_it, window, cx);
                });
                (View::Plan(view), Some(judged))
            }
            Open::Table => {
                let view = cx.new(|cx| TableTab::new(desk, window, cx));
                (View::Table(view), None)
            }
            Open::SharedPage(key) => {
                let view = cx.new(|cx| SharedPage::new(hub, key, cx));
                (View::SharedPage(view), None)
            }
            Open::Preferences | Open::Setup { .. } | Open::Changelog(_) => {
                let notes = self.notes.clone();
                let view = cx.new(|cx| Preferences::new(hub, notes, window, cx));
                (View::Preferences(view), None)
            }
            Open::Customise => {
                let view = cx.new(|cx| Customise::new(hub, window, cx));
                (View::Customise(view), None)
            }
            Open::Run { title, launch } => {
                let view = cx.new(|cx| SessionTab::program(hub, title, launch, window, cx));
                self.session_view(view, window, cx)
            }
            Open::Ask {
                agent,
                cwd,
                prompt,
                picks,
            } => {
                let view = cx.new(|cx| {
                    SessionTab::start(hub, agent, cwd, None, window, cx).prompted(prompt, picks)
                });
                self.session_view(view, window, cx)
            }
            Open::Kept(open) => self.make(*open, window, cx),
            Open::History { path, lines } => {
                let view = cx.new(|cx| HistoryTab::new(hub, path, lines, window, cx));
                (View::History(view), None)
            }
            open => match subject_of(&open).0 {
                Subject::Diff(root, what) => {
                    let view = cx.new(|cx| ChangesTab::new(hub, root, what, cx));
                    let answered = cx.subscribe_in(&view, window, |this, view, _, window, cx| {
                        let is_it =
                            |shown: &View| matches!(shown, View::Changes(known) if known == view);
                        this.drop_view(is_it, window, cx);
                    });
                    (View::Changes(view), Some(answered))
                }
                _ => unreachable!(),
            },
        }
    }

    fn session_view(
        &mut self,
        view: Entity<SessionTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (View, Option<Subscription>) {
        let subscription = cx.subscribe_in(&view, window, |this, view, event, window, cx| {
            match event {
                SessionEvent::Changed => {
                    this.latch(cx);
                    this.remember(cx);
                    if this.sessions.read(cx).selected != view.read(cx).id
                        && matches!(this.active_view(), Some(View::Session(active)) if active == *view)
                    {
                        this.mark_session(cx);
                    }
                }
                SessionEvent::Insert(code) => {
                    let folder = view.read(cx).cwd.clone();
                    this.insert_code(code, folder, window, cx);
                }
                SessionEvent::Menu(at, menu) => this.show_menu(*at, menu.clone(), window, cx),
                SessionEvent::LooksAround => {
                    let around = this.around(view, cx);
                    view.update(cx, |view, cx| view.look_around(around, cx));
                }
                SessionEvent::Finished => {
                    let shows =
                        |tab: &Tab| matches!(&tab.view, View::Session(known) if known == view);
                    let id = this.tabs_where(shows).next();
                    if let Some(id) = id {
                        this.drop_tab(id, window, cx);
                    }
                }
            }
            cx.notify();
        });
        (View::Session(view), Some(subscription))
    }

    fn file_view(
        &mut self,
        path: PathBuf,
        drafted: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (View, Option<Subscription>) {
        let desk = self.desk.clone();
        let view = cx.new(|cx| FileTab::new(desk, path, drafted, window, cx));
        let subscription =
            cx.subscribe_in(&view, window, |this, view, event, window, cx| match event {
                FileEvent::Changed => {
                    this.latch(cx);
                    this.tell_beside(cx);
                    this.remember(cx);
                    this.source.update(cx, |source, cx| source.refresh(cx));
                    cx.notify();
                }
                FileEvent::Moved => {
                    this.note_visit(cx);
                    this.tell_beside(cx);
                }
                FileEvent::Key(key) => {
                    let shows = |tab: &Tab| matches!(&tab.view, View::File(known) if known == view);
                    this.press_in(shows, key, window, cx);
                }
                FileEvent::Link(open, to) => {
                    let shows = |tab: &Tab| matches!(&tab.view, View::File(known) if known == view);
                    this.send_from(shows, open, *to, window, cx);
                }
                FileEvent::Shown => {
                    this.settle(window, cx);
                    cx.notify();
                }
            });
        (View::File(view), Some(subscription))
    }

    fn web_view(
        &mut self,
        url: String,
        strata: bool,
        private: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (View, Option<Subscription>) {
        let hub = self.hub.clone();
        let view = cx.new(|cx| WebTab::new(hub, url, private, window, cx));
        let subscription =
            cx.subscribe_in(&view, window, |this, view, event, window, cx| match event {
                WebEvent::Changed => {
                    this.latch(cx);
                    this.remember(cx);
                    cx.notify();
                }
                WebEvent::Key(key) => {
                    let shows = |tab: &Tab| {
                        matches!(&tab.view, View::Web(known) | View::Strata(known) if known == view)
                    };
                    this.press_in(shows, key, window, cx);
                }
                WebEvent::Duplicate => {
                    let shows = |tab: &Tab| {
                        matches!(&tab.view, View::Web(known) | View::Strata(known) if known == view)
                    };
                    let tab = this.tabs_where(shows).next();
                    if let Some(tab) = tab {
                        this.duplicate(tab, window, cx);
                    }
                }
                WebEvent::Link(open, to) => {
                    let shows = |tab: &Tab| {
                        matches!(&tab.view, View::Web(known) | View::Strata(known) if known == view)
                    };
                    this.send_from(shows, open, *to, window, cx);
                }
                WebEvent::Offer(id, at) => {
                    let menu = match id {
                        Some(id) => this.mark_menu(view, *id, window, cx),
                        None => Some(view.update(cx, |view, cx| view.offer_bar(window, cx))),
                    };
                    if let Some(menu) = menu {
                        this.show_menu(*at, menu, window, cx);
                    }
                }
                WebEvent::Window(url) => {
                    let driven = view.read(cx).driven.as_ref();
                    if let Some(session) = driven.and_then(|driven| driven.session.upgrade()) {
                        let page = this.lend_page(&session, Some(url.clone()), window, cx);
                        page.detach();
                    }
                }
            });
        (
            if strata {
                View::Strata(view)
            } else {
                View::Web(view)
            },
            Some(subscription),
        )
    }

    fn strata_url(&self, page: &str, cx: &App) -> String {
        format!("{}{page}", self.hub.read(cx).settings.strata_url)
    }

    fn send_from(
        &mut self,
        shows: impl Fn(&Tab) -> bool,
        open: &Open,
        to: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = self.tabs_where(shows).next();
        if let Some(tab) = tab {
            self.come_to(tab, cx);
        }
        self.send_to(open.clone(), to, window, cx);
    }

    fn press_in(
        &mut self,
        shows: impl Fn(&Tab) -> bool,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = self.tabs_where(shows).next();
        if let Some(id) = tab {
            self.come_to(id, cx);
        }
        self.press(key, window, cx);
    }

    fn press(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        match key {
            "palette" => self.show_palette(Mode::Everything, window, cx),
            "commands" => self.show_palette(Mode::Commands, window, cx),
            "ask" => self.ask_about(self.about(cx), window, cx),
            "web" if self.hub.read(cx).on("web") => self.open_home_page(window, cx),
            "close" => self.close_active(window, cx),
            "next" => self.step(1, window, cx),
            "previous" => self.step(-1, window, cx),
            "recent" => self.step_recent(1, window, cx),
            "earlier" => self.step_recent(-1, window, cx),
            "released" => self.end_switching(cx),
            "panel" => self.toggle_area(Area::Left, window, cx),
            "rightside" => self.toggle_area(Area::Right, window, cx),
            "bottom" => self.toggle_area(Area::Bottom, window, cx),
            "newbottom" => self.new_bottom_terminal(window, cx),
            "notes" => self.toggle_notes(window, cx),
            "splitright" => self.split(self.next_side(cx), window, cx),
            "splitdown" => self.split(self.next_side(cx).turned(), window, cx),
            "focusleft" => self.focus_side(Side::Left, window, cx),
            "focusright" => self.focus_side(Side::Right, window, cx),
            "focusup" => self.focus_side(Side::Top, window, cx),
            "focusdown" => self.focus_side(Side::Bottom, window, cx),
            "newspace" => self.show_palette(Mode::Open, window, cx),
            "layouts" => self.show_layouts(window, cx),
            "nextspace" => self.step_space(1, window, cx),
            "previousspace" => self.step_space(-1, window, cx),
            "closespace" => window.dispatch_action(Box::new(CloseWorkspace), cx),
            "spaceout" => window.dispatch_action(Box::new(MoveWorkspaceOut), cx),
            "tabout" => window.dispatch_action(Box::new(MoveTabOut), cx),
            "star" => window.dispatch_action(Box::new(SavePage), cx),
            "bookmarks" => window.dispatch_action(Box::new(ToggleBookmarks), cx),
            "newwindow" => window.dispatch_action(Box::new(NewWindow), cx),
            _ => {
                if let Some(at) = key.strip_prefix("tab").and_then(|at| at.parse().ok()) {
                    self.go_to(at, window, cx);
                } else if let Some(at) = key.strip_prefix("space").and_then(|at| at.parse().ok()) {
                    window.dispatch_action(Box::new(GoToWorkspace(at)), cx);
                }
            }
        }
    }

    fn open(&mut self, open: Open, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(screen) = self.elsewhere(&open, cx) {
            screen.update(cx, move |other, window, cx| {
                bring_forward(window, cx);
                other.open(open, window, cx);
            });
            return;
        }
        self.open_here(open, window, cx);
    }

    fn open_quietly(&mut self, open: Open, window: &mut Window, cx: &mut Context<Self>) {
        match self.elsewhere(&open, cx) {
            Some(screen) => screen.update(cx, move |other, window, cx| {
                other.open_here(open, window, cx);
            }),
            None => self.open_here(open, window, cx),
        }
    }

    fn open_here(&mut self, open: Open, window: &mut Window, cx: &mut Context<Self>) {
        self.route(&open, window, cx);
        if let Some(id) = self.place(open, None, window, cx) {
            self.activate(Some(id), window, cx);
        }
    }

    fn place(
        &mut self,
        open: Open,
        target: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        if self.turned_off(&open, cx) {
            return None;
        }
        match open {
            Open::Folder => {
                self.show_panel(Panel::Files, window, cx);
                None
            }
            Open::Place(path) => {
                self.show_panel(Panel::Files, window, cx);
                self.explorer
                    .update(cx, |explorer, cx| explorer.go_to(&path, cx));
                None
            }
            Open::Handed(Handed { path, position, .. }) => {
                let open = match position {
                    Some((line, column)) => Open::FileAt { path, line, column },
                    None => Open::File(path),
                };
                Some(self.fetch(Open::Kept(Box::new(open)), target, window, cx))
            }
            Open::Page(url) => Some(self.page_tab(url, target, window, cx)),
            Open::Sheet { key, with } => {
                let page = self.tabs.iter().find_map(|tab| match &tab.view {
                    View::SharedPage(page) if page.read(cx).key == key => {
                        self.holder(tab.id).map(|_| (tab.id, page.clone()))
                    }
                    _ => None,
                });
                if let Some((id, page)) = page {
                    if let Some(with) = with {
                        page.update(cx, |page, cx| page.open(with, cx));
                    }
                    return Some(id);
                }
                self.show_key(&key, window, cx);
                if let Some(with) = with {
                    self.shared_panel(&key, cx)
                        .update(cx, |panel, cx| panel.open(with, cx));
                }
                None
            }
            Open::Member(member) => self.member_tab(member, target, window, cx),
            Open::Group(id) => {
                self.show_group(id, window, cx);
                None
            }
            Open::GroupHere { id, split } => {
                self.open_group(id, split, window, cx);
                None
            }
            Open::Workspace(folder) => {
                self.open_space(folder, window, cx);
                None
            }
            Open::About(about) => {
                self.ask_about(about, window, cx);
                None
            }
            Open::AddToMessage(paths) => {
                self.add_files(paths, window, cx);
                None
            }
            Open::Remark { remark, session } => {
                self.add_remark(remark, session.as_deref(), window, cx);
                None
            }
            Open::HandOver(id) => {
                self.hand_over(&id, window, cx);
                None
            }
            Open::Script(script) => {
                self.run_script(*script, window, cx);
                None
            }
            Open::Restore { path, text } => Some(self.restore_file(path, text, target, window, cx)),
            open => Some(self.fetch(open, target, window, cx)),
        }
    }

    fn fetch(
        &mut self,
        open: Open,
        mut target: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        let (mut open, mut keep) = match open {
            Open::Kept(open) => (*open, true),
            open => (open, target.is_some()),
        };
        if let Open::Shell(cwd @ None) = &mut open {
            *cwd = self.desk.read(cx).folder.clone();
        }
        keep |= matches!(
            open,
            Open::Resume(_)
                | Open::Act(..)
                | Open::NewSession { .. }
                | Open::Run { .. }
                | Open::Ask { .. }
                | Open::Web(_)
                | Open::Tab { .. }
        );
        if let Open::Session(id)
        | Open::Resume(id)
        | Open::Act(id, _)
        | Open::Aside(id)
        | Open::Message { session: id, .. } = &open
            && let Some(at) = self.parked_session(id, cx)
        {
            self.show_space(at, window, cx);
            target = None;
        }
        target = target.or_else(|| self.vacancy());
        let is_free = target.is_none();
        self.latch(cx);
        let (mut subject, sort) = subject_of(&open);
        if self.sending.is_some() && matches!(open, Open::Tab { .. }) {
            subject = Subject::Own;
        }
        let this = &*self;
        let seen = this
            .all_panes()
            .flat_map(|pane| pane.tabs.iter().map(move |&id| (pane.id, this.entry(id))))
            .map(|(pane, tab)| Seen {
                id: tab.id,
                pane,
                subject: tab.view.subject(cx),
                sort: tab.view.sort(cx),
                preview: tab.preview,
            })
            .collect::<Vec<_>>();
        let first = match sort {
            Sort::Terminal if matches!(open, Open::Shell(_)) => self.focused,
            _ => self.editor_pane(),
        };
        let spots = std::iter::once(first)
            .chain(self.visited.iter().rev().copied())
            .chain(self.order())
            .map(|pane| Spot {
                pane,
                active: self.pane(pane).active,
            })
            .collect::<Vec<_>>();
        let reuse = target.is_none() && self.hub.read(cx).settings.reuse_preview_tabs;
        let wanted = Wanted {
            subject,
            sort,
            keep,
        };
        let (id, known) = match rules::plan(&wanted, &seen, &spots, reuse) {
            Plan::Focus(id) => {
                if keep {
                    self.entry_mut(id).preview = false;
                }
                if is_free {
                    self.take_part(id, None, cx);
                }
                (id, true)
            }
            Plan::Add {
                pane,
                replace,
                preview,
            } => {
                let group = is_free.then(|| self.joins(pane, sort)).flatten();
                let at = replace.and_then(|replaced| {
                    let pane = self.pane(pane);
                    let is_beside = pane.group_of(replaced).map(|group| group.id) == group;
                    let mut tabs = pane.tabs.iter();
                    tabs.position(|&id| is_beside && id == replaced)
                });
                let (view, subscription) = self.make(open.clone(), window, cx);
                let id = self.insert(target.unwrap_or(pane), view, subscription, at, cx);
                self.entry_mut(id).preview = preview;
                if let Some(group) = group {
                    let known = self.pane_mut(pane);
                    let after = known
                        .active
                        .and_then(|active| known.tabs.iter().position(|&id| id == active));
                    known.join(id, group, at.or(after.map(|at| at + 1)));
                    self.take_part(id, replace, cx);
                }
                if let Some(replaced) = replace {
                    self.retire(replaced, window, cx);
                }
                (id, false)
            }
        };
        match (self.entry(id).view.clone(), open) {
            (View::Session(view), Open::Resume(_)) => {
                view.update(cx, |view, cx| view.resume(window, cx));
            }
            (View::Session(view), Open::Act(_, act)) => {
                view.update(cx, |view, cx| view.act(act, window, cx));
            }
            (
                View::Preferences(view),
                Open::Setup {
                    place,
                    kind,
                    session,
                },
            ) => {
                let wanted = (place, kind, session);
                view.update(cx, |view, cx| view.set_up(wanted, window, cx));
            }
            (View::Preferences(view), Open::Changelog(version)) => {
                view.update(cx, |view, cx| view.show_changelog(version, window, cx));
            }
            (View::Session(view), Open::Aside(_)) => view.update(cx, |_, cx| {
                cx.defer_in(window, |view, window, cx| view.begin_aside(window, cx));
            }),
            (View::Session(view), Open::Message { query, place, .. }) => {
                view.update(cx, |view, cx| view.look_for(query, place, window, cx));
            }
            (View::Strata(view), Open::Strata(page)) if known && page != "/" => {
                let url = self.strata_url(page, cx);
                view.update(cx, |view, cx| view.go(url, window, cx));
            }
            (View::Strata(view), Open::StrataPage(page)) if known && page != "/" => {
                let url = self.strata_url(&page, cx);
                view.update(cx, |view, cx| view.go(url, window, cx));
            }
            (View::Changes(view), Open::Review { answer, .. }) => {
                view.update(cx, |view, cx| view.review(answer, cx));
            }
            (View::Changes(view), _) if known => view.update(cx, |view, cx| view.refresh(cx)),
            (View::History(view), _) if known => {
                view.update(cx, |view, cx| view.refresh(window, cx));
            }
            (View::File(view), Open::FileAt { line, column, .. }) => {
                view.update(cx, |view, cx| view.go_to(line, column, window, cx));
                self.note_jump(id, cx);
            }
            _ => {}
        }
        id
    }

    fn restore_file(
        &mut self,
        path: PathBuf,
        text: String,
        target: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        let id = self.fetch(Open::Kept(Box::new(Open::File(path))), target, window, cx);
        if let Some(View::File(view)) = self.view(id) {
            view.update(cx, |view, cx| view.put_back(text, window, cx));
        }
        id
    }

    fn open_all(
        &mut self,
        tabs: Vec<Open>,
        split: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut opened = Vec::new();
        for open in tabs {
            let Some(id) = self.place(open, None, window, cx) else {
                continue;
            };
            let crowded = opened
                .iter()
                .any(|&other| self.holder(other) == self.holder(id));
            if split && crowded {
                self.spread(id, &opened, cx);
            }
            opened.push(id);
            self.activate(Some(id), window, cx);
        }
        if let Some(&first) = opened.first() {
            self.activate(Some(first), window, cx);
        }
    }

    fn latch(&mut self, cx: &mut Context<Self>) {
        let pinned = &self.hub.read(cx).state.pinned;
        let mut changed = false;
        for tab in self.tabs.iter_mut().filter(|tab| tab.preview) {
            let used = match &tab.view {
                View::Session(view) => {
                    let view = view.read(cx);
                    view.used(cx) || view.id.as_ref().is_some_and(|id| pinned.contains(id))
                }
                View::File(view) => view.read(cx).unsaved,
                View::Web(view) => view.read(cx).browsed,
                _ => false,
            };
            if used {
                tab.preview = false;
                changed = true;
            }
        }
        if changed {
            cx.notify();
        }
    }

    fn all_panes(&self) -> impl Iterator<Item = &Pane> {
        self.panes
            .leaves()
            .into_iter()
            .chain(std::iter::once(&self.bottom))
    }

    fn editor_pane(&self) -> u64 {
        if self.focused == BOTTOM {
            self.visited
                .last()
                .copied()
                .unwrap_or_else(|| self.order()[0])
        } else {
            self.focused
        }
    }

    fn entry(&self, id: u64) -> &Tab {
        self.tabs
            .iter()
            .find(|tab| tab.id == id)
            .expect("a pane lists only open tabs")
    }

    fn entry_mut(&mut self, id: u64) -> &mut Tab {
        self.tabs
            .iter_mut()
            .find(|tab| tab.id == id)
            .expect("a pane lists only open tabs")
    }

    fn tabs_where(&self, wanted: impl Fn(&Tab) -> bool) -> impl Iterator<Item = u64> {
        self.tabs
            .iter()
            .filter(move |tab| wanted(tab))
            .map(|tab| tab.id)
    }

    fn view(&self, id: u64) -> Option<View> {
        self.tabs
            .iter()
            .find(|tab| tab.id == id)
            .map(|tab| tab.view.clone())
    }

    fn order(&self) -> Vec<u64> {
        self.panes
            .leaves()
            .into_iter()
            .map(|pane| pane.id)
            .collect()
    }

    fn pane(&self, id: u64) -> &Pane {
        self.all_panes()
            .find(|pane| pane.id == id)
            .expect("only panes in the tree are named")
    }

    fn pane_mut(&mut self, id: u64) -> &mut Pane {
        self.panes
            .leaves_mut()
            .into_iter()
            .chain(std::iter::once(&mut self.bottom))
            .find(|pane| pane.id == id)
            .expect("only panes in the tree are named")
    }

    fn holder(&self, what: u64) -> Option<u64> {
        self.all_panes()
            .find(|pane| pane.holds(what))
            .map(|pane| pane.id)
    }

    fn active(&self) -> Option<u64> {
        self.pane(self.focused).active
    }

    fn active_view(&self) -> Option<View> {
        self.view(self.active()?)
    }

    fn active_file(&self, cx: &App) -> Option<PathBuf> {
        Some(self.active_view()?.file(cx)?.path.clone())
    }

    fn insert(
        &mut self,
        pane: u64,
        view: View,
        subscription: Option<Subscription>,
        at: Option<usize>,
        cx: &mut Context<Self>,
    ) -> u64 {
        let id = match &view {
            View::Session(view) => view.update(cx, |view, _| {
                let is_taken = |number| self.tabs.iter().any(|tab| tab.id == number);
                view.take_number(is_taken, fresh)
            }),
            _ => fresh(),
        };
        self.tabs.push(Tab {
            id,
            face: view.face(self.hub.read(cx), cx),
            preview: false,
            pinned: false,
            _subscriptions: (subscription, view.watch(id, cx)),
            view,
        });
        let group = self.into_group.take_if(|_| self.palette.is_none());
        let group = group.and_then(|group| Some((self.holder(group)?, group)));
        let pane = self.pane_mut(group.map_or(pane, |(pane, _)| pane));
        let after_active = pane
            .active
            .and_then(|active| pane.tabs.iter().position(|&id| id == active))
            .map_or(pane.tabs.len(), |active| active + 1);
        let at = at.unwrap_or(after_active).min(pane.tabs.len());
        pane.tabs.insert(at, id);
        pane.gather();
        if let Some((_, group)) = group {
            pane.join(id, group, None);
            pane.set_beside(id);
        }
        id
    }

    fn look_at(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
            let face = tab.view.face(self.hub.read(cx), cx);
            if tab.face != face {
                tab.face = face;
                cx.notify();
            }
        }
    }

    fn detach(&mut self, what: u64) -> Option<(u64, Lifted)> {
        let from = self.holder(what)?;
        Some((from, self.pane_mut(from).lift(what)))
    }

    fn retire(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> Option<View> {
        let at = self.tabs.iter().position(|tab| tab.id == id)?;
        self.detach(id);
        let tab = self.tabs.remove(at);
        tab.view.show(false, window, cx);
        Some(tab.view)
    }

    fn prune(&mut self, pane: u64) {
        if self.order().len() == 1 {
            return;
        }
        if let Some(panes) = self
            .panes
            .filter_map(&mut |known| (known.id != pane).then(|| known.clone()))
        {
            self.panes = panes;
        }
        self.visited.retain(|&known| known != pane);
        if self.focused == pane {
            self.focused = self
                .visited
                .last()
                .copied()
                .unwrap_or_else(|| self.order()[0]);
        }
    }

    fn normalize(&mut self) {
        for pane in self
            .panes
            .leaves_mut()
            .into_iter()
            .skip(1)
            .chain(std::iter::once(&mut self.bottom))
        {
            if pane.active.is_none() {
                let last = pane.unfolded().last().or(pane.tabs.last()).copied();
                if let Some(last) = last {
                    pane.show(last);
                }
            }
        }
    }

    fn tidy(&mut self, pane: u64) {
        if self.pane(pane).tabs.is_empty() {
            if pane == BOTTOM {
                self.focused = self.editor_pane();
                self.docks.bottom.open &= self.docks.bottom.shows.is_some();
            } else {
                self.prune(pane);
            }
        }
        self.normalize();
    }

    fn visit(&mut self, pane: u64) {
        self.focused = pane;
        if pane != BOTTOM {
            self.visited.retain(|&known| known != pane);
            self.visited.push(pane);
        }
    }

    fn focus_pane(&mut self, pane: u64, cx: &mut Context<Self>) {
        if self.focused != pane {
            self.visit(pane);
            self.moved_focus(cx);
        }
    }

    fn moved_focus(&mut self, cx: &mut Context<Self>) {
        self.tell_beside(cx);
        self.follow_focus(cx);
        self.arrived(cx);
        self.remember(cx);
        cx.notify();
    }

    fn see(&self, cx: &mut Context<Self>) {
        if let Some(id) = self.active().and_then(|id| self.session_in(id, cx))
            && cx.active_window() == Some(self.window)
        {
            self.hub.update(cx, |hub, cx| hub.saw(&id, cx));
        }
    }

    fn mark_session(&self, cx: &mut Context<Self>) {
        if let Some(View::Session(view)) = self.active_view() {
            let id = view.read(cx).id.clone();
            if let Some(id) = &id
                && cx.active_window() == Some(self.window)
            {
                self.hub.update(cx, |hub, cx| hub.came_to(id, cx));
            }
            self.sessions.update(cx, |sessions, cx| {
                sessions.follow(id, cx);
            });
        }
    }

    fn follow_focus(&mut self, cx: &mut Context<Self>) {
        self.mark_session(cx);
        match self.active_view() {
            Some(View::Session(view)) => {
                if view.read(cx).agent.is_some() {
                    self.last_talk = self.active();
                }
                let cwd = view.read(cx).cwd.clone();
                if let Some(cwd) = cwd.filter(|cwd| wsl::is_dir(cwd)) {
                    let folder = git::place(&cwd).unwrap_or(cwd);
                    if self.desk.read(cx).sight(self.hub.read(cx)).holds(&folder) {
                        self.desk.update(cx, |desk, cx| desk.set_folder(folder, cx));
                    }
                }
            }
            Some(View::File(view)) => {
                let path = view.read(cx).path.clone();
                self.hub.update(cx, |hub, cx| hub.used_file(&path, cx));
                self.explorer
                    .update(cx, |explorer, cx| explorer.follow(&path, cx));
            }
            _ => {}
        }
    }

    fn activate(&mut self, id: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        self.end_switching(cx);
        if let Some(at) = id.and_then(|id| self.space_of(id)) {
            self.show_space(at, window, cx);
        }
        let pane = match id {
            Some(id) => self.holder(id),
            None => self.order().first().copied(),
        };
        let Some(pane) = pane else {
            return;
        };
        let known = self.pane_mut(pane);
        let place = |tab: Option<u64>| tab.and_then(|id| known.tabs.iter().position(|&t| t == id));
        known.enters_from = if place(id) < place(known.active) {
            -SHIFT
        } else {
            SHIFT
        };
        known.come(id);
        self.picked.clear();
        self.visit(pane);
        if pane == BOTTOM {
            self.docks.bottom.open = true;
            self.docks.bottom.shows = None;
        }
        self.settle(window, cx);
        self.follow_focus(cx);
        self.focus_active(window, cx);
        self.remember(cx);
        cx.notify();
    }

    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.line_up();
        self.covered = self.covers(window, cx);
        let shown = self.shown_tabs(cx);
        for tab in &self.tabs {
            let is_covered = match &tab.view {
                View::File(view) => {
                    view.update(cx, |view, _| view.covered = self.covered);
                    false
                }
                view => self.covered && view.is_page(cx),
            };
            let shown = shown.contains(&tab.id) && !is_covered;
            tab.view.show(shown, window, cx);
        }
        let mut shown = self.tabs.iter().filter(|tab| shown.contains(&tab.id));
        let over_page = !self.covered && shown.any(|tab| tab.view.is_page(cx));
        self.company
            .update(cx, |company, cx| company.stand_over(over_page, cx));
        self.tell_beside(cx);
        self.arrived(cx);
        self.watch(window, cx);
    }

    fn is_resizing(cx: &App) -> bool {
        matches!(
            cx.active_drag_cursor_style(),
            Some(CursorStyle::ResizeColumn | CursorStyle::ResizeRow)
        )
    }

    fn covers(&self, window: &mut Window, cx: &mut App) -> bool {
        self.is_covered(window, cx)
            || self.tour.is_some()
            || (cx.has_active_drag() && !Self::is_resizing(cx))
    }

    fn is_covered(&self, window: &mut Window, cx: &mut App) -> bool {
        let mut shown = self.shown_tabs(cx).into_iter();
        let has_picture = shown.any(|id| {
            let tab = self.tabs.iter().find(|tab| tab.id == id);
            tab.is_some_and(|tab| tab.face.has_picture)
        });
        self.palette.is_some() || self.menu.is_some() || has_picture || window.has_active_dialog(cx)
    }

    fn watch_agents(&self, window: &Window, cx: &mut Context<Self>) {
        let screens = self.hub.read(cx).screens.all().iter();
        let others = screens.map(|screen| screen.window).collect::<Vec<_>>();
        let is_visible = window.is_visible()
            || others.into_iter().any(|other| {
                let is_visible = other.update(cx, |_, window, _| window.is_visible());
                is_visible.unwrap_or_default()
            });
        self.hub.read(cx).watcher.set_active(is_visible);
        wsl::set_away(!is_visible);
    }

    fn watch(&mut self, window: &Window, cx: &mut Context<Self>) {
        let is_visible = window.is_visible();
        let panels = self.shown_panels(window, cx);
        let shows = |panel: Panel| panels.iter().any(|key| key == panel.key());
        self.source.update(cx, |source, cx| {
            source.set_watching(is_visible && shows(Panel::Git), cx);
            source.hide(!shows(Panel::Git) || !is_visible, cx);
        });
        self.scripts.update(cx, |scripts, cx| {
            scripts.set_watching(is_visible && shows(Panel::Scripts), cx);
        });
        self.watch_mod_panels(&panels, is_visible, cx);
        self.explorer.update(cx, |explorer, cx| {
            explorer.set_watching(is_visible && shows(Panel::Files), cx);
        });
    }

    fn focus_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.active_view();
        match &view {
            Some(View::File(view)) if view.read(cx).is_page() => {
                return view.update(cx, |view, cx| view.focus(window, cx));
            }
            Some(view) if view.is_page(cx) => return window.focus(&self.focus, cx),
            _ => {}
        }
        self.release_pages(cx);
        let focus = match view {
            Some(View::Session(view)) => {
                return view.update(cx, |view, cx| view.focus(window, cx));
            }
            Some(View::File(view)) => {
                return view.update(cx, |view, cx| view.focus(window, cx));
            }
            Some(View::History(view)) => view.focus_handle(cx),
            Some(View::Preferences(view)) => view.focus_handle(cx),
            None if !self.is_vacant(self.focused) => self.home.focus_handle(cx),
            _ => self.focus.clone(),
        };
        window.focus(&focus, cx);
    }

    fn release_pages(&mut self, cx: &mut Context<Self>) {
        for tab in &self.tabs {
            match &tab.view {
                View::Web(view) | View::Strata(view) => {
                    view.update(cx, |view, cx| view.release(cx));
                }
                View::File(view) => view.read(cx).release(cx),
                _ => {}
            }
        }
    }

    fn close_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.active() {
            self.close(id, window, cx);
        } else if self.is_vacant(self.focused) {
            self.close_vacant(self.focused, window, cx);
        }
    }

    fn at_risk(&self, id: u64, cx: &App) -> Option<String> {
        match &self.entry(id).view {
            View::Session(view) => {
                let Some(stops) = view.read(cx).closing_stops(cx) else {
                    let lost = "Your notes in its message box are not sent. Closing loses them.";
                    return view.read(cx).loses_notes(cx).then(|| lost.to_owned());
                };
                let later = match view.read(cx).agent {
                    Some(_) => ", and you can continue the session later",
                    None => "",
                };
                Some(format!("{stops} Closing stops it{later}."))
            }
            View::Web(view) | View::Strata(view) if view.read(cx).is_downloading() => {
                Some("A download is still running here. Closing stops it.".to_owned())
            }
            View::File(view) if view.read(cx).loses_text(cx) => {
                Some("This file has changes you have not saved.".to_owned())
            }
            _ => None,
        }
    }

    fn close(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.holder(id).is_none() {
            return;
        }
        let risk = self.at_risk(id, cx);
        let kept = Some(id).filter(|&id| !self.entry(id).view.is_on_call(cx));
        match (risk, kept.and_then(|id| self.session_in(id, cx))) {
            (Some(_), Some(session)) if self.hub.read(cx).settings.keep_closed => {
                self.close_and_keep(id, session, window, cx);
            }
            (Some(_), Some(session)) => self.ask_to_keep(id, session, window, cx),
            (Some(reason), None) => self.ask_to_close(
                &[id],
                ("Close tab?", "Close it"),
                reason,
                move |this, window, cx| this.drop_tab(id, window, cx),
                window,
                cx,
            ),
            (None, _) => {
                if let View::Session(view) = &self.entry(id).view
                    && let Some(said) = view.read(cx).stays(cx)
                {
                    self.say(said.into(), false, cx);
                }
                self.drop_tab(id, window, cx);
            }
        }
    }

    fn unpinned_beside(&self, id: u64) -> Vec<u64> {
        self.holder(id)
            .map(|pane| self.pane(pane).tabs.iter())
            .unwrap_or_default()
            .copied()
            .filter(|&id| !self.entry(id).pinned)
            .collect()
    }

    fn close_others(&mut self, kept: u64, window: &mut Window, cx: &mut Context<Self>) {
        let mut others = self.unpinned_beside(kept);
        others.retain(|&id| id != kept);
        self.activate(Some(kept), window, cx);
        self.close_several(others, None, window, cx);
    }

    fn close_right(&mut self, of: u64, window: &mut Window, cx: &mut Context<Self>) {
        let mut right = self.unpinned_beside(of);
        let at = right.iter().position(|&id| id == of);
        right.drain(..at.map_or(0, |at| at + 1));
        if self.active().is_some_and(|id| right.contains(&id)) {
            self.activate(Some(of), window, cx);
        }
        self.close_several(right, None, window, cx);
    }

    fn close_all(&mut self, beside: u64, window: &mut Window, cx: &mut Context<Self>) {
        let mut all = self.unpinned_beside(beside);
        all.sort_by_key(|&id| Some(id) == self.active());
        self.close_several(all, None, window, cx);
    }

    fn close_several(
        &mut self,
        tabs: Vec<u64>,
        whole: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (risky, safe): (Vec<u64>, Vec<u64>) = tabs
            .into_iter()
            .partition(|&id| self.at_risk(id, cx).is_some());
        self.closing_group = whole;
        for id in safe {
            self.drop_tab(id, window, cx);
        }
        self.closing_group = None;
        if !risky.is_empty() {
            let reason = format!(
                "{} of these tabs still run or have unsaved changes. Closing stops what runs.",
                risky.len()
            );
            self.ask_to_close(
                &risky.clone(),
                ("Close them too?", "Close them"),
                reason,
                move |this, window, cx| {
                    this.closing_group = whole;
                    for &id in &risky {
                        this.drop_tab(id, window, cx);
                    }
                    this.closing_group = None;
                },
                window,
                cx,
            );
        }
    }

    fn confirm(
        &mut self,
        (title, does): (&'static str, &'static str),
        reason: String,
        then: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        let then = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| then(this, window, cx));
        };
        dialogs::confirm(title, reason, does, then, window, cx);
        cx.notify();
    }

    fn drop_view(
        &mut self,
        is_it: impl Fn(&View) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.tabs_where(|tab| is_it(&tab.view)).next();
        if let Some(id) = id {
            self.drop_tab(id, window, cx);
        }
    }

    pub fn drop_tab(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.holder(id) else {
            if let Some(at) = self.space_of(id) {
                self.within(at, |this| {
                    if let Some(pane) = this.holder(id) {
                        this.discard(id, pane, window, cx);
                    }
                });
                self.remember(cx);
                cx.notify();
            }
            return;
        };
        let was_active = self.focused == pane && self.active() == Some(id);
        if !self.discard(id, pane, window, cx) {
            return;
        }
        if was_active {
            self.activate(self.active(), window, cx);
        } else {
            self.settle(window, cx);
            self.remember(cx);
            cx.notify();
        }
    }

    fn discard(&mut self, id: u64, pane: u64, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let View::File(view) = &self.entry(id).view
            && !view.clone().update(cx, |view, cx| view.close(cx))
        {
            return false;
        }
        let group = self.pane(pane).group_of(id).cloned();
        self.tab_gone = self
            .last_look(id, pane, window)
            .and_then(|look| gone(look, |this| &mut this.tab_gone, cx));
        let Some(view) = self.retire(id, window, cx) else {
            return false;
        };
        if let Some(open) = view.reopens(id, cx) {
            self.note_closed(id, open, group);
        }
        if self.closed.len() > CLOSED_KEPT {
            self.closed.remove(0);
        }
        self.tidy(pane);
        cx.defer_in(window, Self::leave_empty);
        true
    }

    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let overview = (self.order()[0] == self.focused).then_some(None);
        let tabs = self.pane(self.focused).unfolded().into_iter().map(Some);
        let choices = overview.into_iter().chain(tabs).collect::<Vec<_>>();
        if choices.is_empty() {
            return;
        }
        let at = choices
            .iter()
            .position(|&choice| choice == self.active())
            .unwrap_or(0);
        let next = (at as isize + by).rem_euclid(choices.len() as isize);
        self.activate(choices[next as usize], window, cx);
    }

    fn step_recent(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Switching { pane, order, at } = self.switching.take().unwrap_or_else(|| {
            let pane = self.pane(self.focused);
            let overview = (self.order()[0] == pane.id).then_some(None);
            Switching {
                pane: pane.id,
                order: rules::by_last_use(&pane.used, pane.active, &pane.unfolded(), overview),
                at: 0,
            }
        });
        if order.is_empty() {
            return;
        }
        let at = (at as isize + by).rem_euclid(order.len() as isize) as usize;
        self.activate(order[at], window, cx);
        self.switching = Some(Switching { pane, order, at });
    }

    fn end_switching(&mut self, cx: &App) {
        let Some(Switching {
            pane,
            mut order,
            at,
        }) = self.switching.take()
        else {
            return;
        };
        if self.all_panes().any(|known| known.id == pane) {
            order[..=at].rotate_right(1);
            order.reverse();
            self.pane_mut(pane).used = order;
        }
        self.note_visit(cx);
    }

    fn go_to(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        match at.checked_sub(1) {
            None => self.activate(None, window, cx),
            Some(at) => {
                if let Some(&id) = self.pane(self.focused).unfolded().get(at) {
                    self.activate(Some(id), window, cx);
                }
            }
        }
    }

    pub fn remember(&mut self, cx: &mut Context<Self>) {
        if self.gone {
            return;
        }
        let SavedSpace {
            id,
            panes,
            focused_pane: focused,
            docks,
            bottom,
            ..
        } = self.remember_spaces(cx);
        let here = self.active_view().and_then(|view| view.here(cx));
        self.notes.update(cx, |notes, cx| notes.set_tab(here, cx));
        let folder = self.desk.read(cx).folder.clone();
        let window = self.window;
        self.hub.update(cx, |hub, cx| {
            if !hub.screens.is_first(window) {
                return;
            }
            let state = &mut hub.state;
            if (
                &state.folder,
                &state.panes,
                state.focused_pane,
                &state.docks,
                &state.bottom,
                state.workspace,
            ) != (&folder, &panes, focused, &docks, &bottom, Some(id))
            {
                state.workspace = Some(id);
                state.folder = folder;
                state.docks = docks;
                state.bottom = bottom;
                state.panes = panes;
                state.focused_pane = focused;
                hub.save_state(cx);
            }
        });
    }

    fn saved_pane(&self, pane: &Pane, cx: &App) -> SavedPane {
        let mut saved = SavedPane::default();
        let mut kept = Vec::new();
        for &id in &pane.tabs {
            let tab = self.entry(id);
            if let Some(known) = tab.view.saved(cx) {
                kept.push(id);
                saved.tabs.push(known);
                if pane.active == Some(id) {
                    saved.active = saved.tabs.len();
                }
                if tab.preview {
                    saved.preview.push(saved.tabs.len() - 1);
                }
                if tab.pinned {
                    saved.pinned.push(saved.tabs.len() - 1);
                }
            }
        }
        saved.groups = pane.groups_among(&kept);
        saved
    }

    fn place_of(&self, window: &Window, cx: &App) -> WindowPlace {
        let zoom = Frame::zoom_of(window);
        let bounds = window
            .window_bounds()
            .get_bounds()
            .map(|length| length * zoom);
        WindowPlace {
            x: bounds.origin.x.into(),
            y: bounds.origin.y.into(),
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
            maximized: window.is_maximized(),
            screen: window
                .display(cx)
                .and_then(|display| windows::screen_name(&*display)),
        }
    }

    fn keep_place(&self, window: &Window, cx: &mut Context<Self>) {
        let (place, window) = (self.place_of(window, cx), self.window);
        self.hub.update(cx, |hub, cx| {
            if hub.screens.leaving {
                return;
            }
            if hub.screens.is_first(window) {
                if hub.state.window.as_ref() != Some(&place) {
                    hub.state.window = Some(place);
                    hub.save_state(cx);
                }
            } else {
                hub.keep_window_place(window, place);
                hub.write_screens(cx);
            }
        });
    }

    fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.nothing_is_lost(false, window, cx) {
            self.leave_all(cx);
        }
    }

    fn leave_all(&mut self, cx: &mut Context<Self>) {
        LIVES_ON.store(RESTART.load(Ordering::Relaxed), Ordering::Relaxed);
        let is_out_of_sight = self.hub.read(cx).restarting.closes;
        let screens = self.hub.update(cx, |hub, _| {
            hub.without_tab.clear();
            hub.screens.all().to_vec()
        });
        for screen in screens.iter().filter(|_| !is_out_of_sight) {
            screen.update(cx, |this, window, cx| this.keep_place(window, cx));
        }
        let hub = self.hub.clone();
        cx.defer(move |cx| hub.update(cx, Hub::leave));
        for screen in &screens {
            screen.update(cx, |_, window, _| window.remove_window());
        }
    }

    fn may_leave(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.keep_place(window, cx);
        let hub = self.hub.read(cx);
        if hub.screens.beside(self.window).next().is_some() {
            return self.leave_window(window, cx);
        }
        if hub.settings.keep_running && hub.on("beacon") {
            self.end_call(cx);
            step_aside(true, window, cx);
            return false;
        }
        let leaves = self.nothing_is_lost(false, window, cx);
        self.hub.update(cx, |hub, _| hub.screens.leaving |= leaves);
        leaves
    }

    fn end_call(&self, cx: &mut Context<Self>) {
        if let Some(tab) = self.hub.read(cx).on_call(None, cx) {
            tab.update(cx, |tab, cx| tab.hang_up(cx));
        }
    }

    fn other_screens(&self, cx: &App) -> Vec<windows::Screen> {
        let screens = &self.hub.read(cx).screens;
        screens.beside(self.window).cloned().collect()
    }

    fn keep_running(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end_call(cx);
        self.hub.update(cx, |hub, cx| hub.close_when_idle(cx));
        let hides = self
            .notifier
            .update(cx, |notifier, cx| notifier.waits_in_tray(cx));
        for other in self.other_screens(cx) {
            other.update(cx, move |other, window, cx| {
                other.keep_place(window, cx);
                step_aside(hides, window, cx);
            });
        }
        cx.defer_in(window, move |this, window, cx| {
            this.keep_place(window, cx);
            step_aside(hides, window, cx);
        });
    }

    fn opened_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.hub.read(cx).restarting.closes {
            return;
        }
        self.hub.update(cx, |hub, cx| hub.stop_waiting(cx));
        let others = self.other_screens(cx);
        for other in &others {
            other.update(cx, |_, window, cx| bring_forward(window, cx));
        }
        if !others.is_empty() {
            cx.defer_in(window, |_, window, cx| bring_forward(window, cx));
        }
    }

    fn stop_and_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lost(cx).is_some() {
            bring_forward(window, cx);
            return self.quit(window, cx);
        }
        RESTART.store(false, Ordering::Relaxed);
        self.leave_all(cx);
    }

    fn at_work(&self, cx: &App) -> Restarting {
        let beside = self.other_screens(cx).into_iter();
        let beside = beside.filter_map(|other| other.workspace.upgrade());
        let tabs = beside
            .flat_map(|other| other.read(cx).sessions().collect::<Vec<_>>())
            .chain(self.sessions())
            .chain(self.hub.read(cx).without_tab.values().cloned());
        Restarting::closing(&tabs.collect::<Vec<_>>(), cx)
    }

    fn lost(&self, cx: &mut Context<Self>) -> Option<String> {
        let mut risks = self.risks(cx);
        risks.twice = self.open_twice(true, cx);
        for other in self.other_screens(cx) {
            if let Some(other) = other.workspace.upgrade() {
                risks = risks.and(other.update(cx, |other, cx| other.risks(cx)));
            }
        }
        risks.busy = 0;
        let is_updating = self.hub.read(cx).update.is_installing();
        let updating = is_updating.then(|| "An update is being put in place.".to_owned());
        let lost = risks.reason().into_iter().chain(updating);
        let lost = lost.collect::<Vec<_>>().join(" ");
        (!lost.is_empty()).then_some(lost)
    }

    fn unsaved_everywhere(&self, cx: &App) -> Vec<Entity<FileTab>> {
        let others = self.other_screens(cx).into_iter();
        let others = others.filter_map(|other| other.workspace.upgrade());
        others
            .flat_map(|other| other.read(cx).unsaved_files(cx).collect::<Vec<_>>())
            .chain(self.unsaved_files(cx))
            .collect()
    }

    fn save_all(&mut self, cx: &mut Context<Self>) {
        let files = self.unsaved_everywhere(cx);
        if files.is_empty() {
            return self.say(NOTHING_TO_SAVE.into(), false, cx);
        }
        let mut waiting = files
            .into_iter()
            .map(|file| {
                let before = file.read(cx).saves;
                file.update(cx, FileTab::save_quietly);
                (file.downgrade(), before)
            })
            .collect::<Vec<_>>();
        cx.spawn(async move |this, cx| {
            let (mut saved, mut left) = (0, Vec::new());
            loop {
                waiting.retain(|(file, before)| {
                    let Some(file) = file.upgrade() else {
                        return false;
                    };
                    file.read_with(cx, |file, _| {
                        if file.is_saving() {
                            return true;
                        }
                        match file.why_unsaved() {
                            Some(why) => left.push(format!("{} ({why})", files::name(&file.path))),
                            None => saved += usize::from(file.saves != *before),
                        }
                        false
                    })
                });
                if waiting.is_empty() {
                    break;
                }
                cx.background_executor().timer(SAVING_LOOKS).await;
            }
            this.update(cx, |this, cx| {
                let told = (saved > 0).then(|| format!("Saved {}", plural(saved, "file")));
                let has_left = !left.is_empty();
                let left = has_left.then(|| format!("Not saved: {}", left.join(", ")));
                let told = told.into_iter().chain(left).collect::<Vec<_>>();
                let told = match told.is_empty() {
                    true => NOTHING_TO_SAVE.into(),
                    false => told.join(". ").into(),
                };
                this.say(told, has_left, cx);
            })
            .ok();
        })
        .detach();
    }

    fn says_unsaved(&self, cx: &App) -> Option<String> {
        let files = self.unsaved_everywhere(cx).into_iter();
        let files = files.map(|file| file.read(cx).path.clone());
        let files = files.collect::<BTreeSet<_>>();
        let verb = if files.len() == 1 { "has" } else { "have" };
        let count = plural(files.len(), "file");
        (!files.is_empty())
            .then(|| format!("{count} {verb} unsaved edits, so Lattice won't close by itself."))
    }

    fn why_not(&self, restart: bool, cx: &mut Context<Self>) -> (bool, String) {
        let lost = self.lost(cx);
        let hub = self.hub.read(cx);
        let (still, call, unsaved) = if restart {
            (hub.restarting.stops(), None, None)
        } else {
            let still = self.at_work(cx).still();
            let call = hub.on_call(None, cx);
            let call = call.map(|_| "Your call will end.".to_owned());
            let unsaved = still.as_ref().and_then(|_| self.says_unsaved(cx));
            (still, call, unsaved)
        };
        let is_at_work = still.is_some();
        let reason = [still, call, unsaved, lost].into_iter().flatten();
        (is_at_work, reason.collect::<Vec<_>>().join(" "))
    }

    fn nothing_is_lost(
        &mut self,
        restart: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        RESTART.store(restart, Ordering::Relaxed);
        let (is_at_work, reason) = self.why_not(restart, cx);
        if self.leaving || reason.is_empty() {
            return true;
        }
        if !window.is_visible() {
            bring_forward(window, cx);
        }
        let leave = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            this.leaving = true;
            this.leave_all(cx);
        };
        if restart {
            let when_idle = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                this.hub.update(cx, |hub, cx| hub.restart_when_idle(cx));
            };
            restarting::ask(
                "Restart now?",
                reason,
                ("Restart now", Rc::new(leave)),
                ("Restart when idle", Rc::new(when_idle)),
                window,
                cx,
            );
        } else if is_at_work {
            restarting::ask(
                "Close Lattice?",
                reason,
                ("Stop and close", Rc::new(leave)),
                ("Keep running", Rc::new(Self::keep_running)),
                window,
                cx,
            );
        } else {
            self.confirm(("Close Lattice?", "Close it"), reason, leave, window, cx);
        }
        false
    }

    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for id in self.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>() {
            self.look_at(id, cx);
        }
        if self.hub.read(cx).restarting.closes {
            self.retitle(window, cx);
        }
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
        self.follow_groups(cx);
        if !is_away(Duration::from_secs(120)) {
            self.see(cx);
        }
        if self.desk.read(cx).folder.is_none()
            && self.spaces[self.shown].folders.is_empty()
            && let Some(folder) = self
                .desk
                .read(cx)
                .known_folders(cx)
                .into_iter()
                .find(|folder| wsl::split(folder).is_none())
        {
            self.desk.update(cx, |desk, cx| desk.set_folder(folder, cx));
        }
        if window.is_visible() {
            self.hub.update(cx, |hub, cx| {
                hub.ask_for_limits(LIMITS_EVERY_MS, cx);
                let mut live = hub.live.sessions.iter();
                if live.any(|session| session.activity.goes_on()) {
                    hub.ask_claude(LIMITS_AT_WORK_MS, cx);
                }
            });
        }
        cx.notify();
    }

    fn woke(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_place(window, cx);
        let awake = window.is_window_active();
        if awake {
            self.opened_again(window, cx);
            wsl::nudge();
        } else if crossing::began_in(self.window.window_id(), cx) {
            crossing::stop(window, cx);
            self.put_tab_back(cx);
        }
        self.notifier
            .update(cx, |notifier, cx| notifier.set_in_front(awake, cx));
        if awake {
            let handle = self.window;
            self.hub.update(cx, |hub, cx| {
                hub.came_forward(handle);
                hub.reread_settings(cx);
                hub.indexer.refresh();
                hub.look_for_groups(cx);
                hub.look_for_agents(cx);
                hub.reload_mods(cx);
            });
            self.see(cx);
            self.open_waiting(cx);
            self.source.update(cx, |source, cx| source.refresh(cx));
            let panels = self.shown_panels(window, cx);
            if panels.iter().any(|key| key == Panel::Files.key()) {
                self.explorer
                    .update(cx, |explorer, cx| explorer.refresh(cx));
            }
            if panels.iter().any(|key| key == Panel::Notes.key()) {
                self.notes.update(cx, |notes, cx| notes.refresh(cx));
            }
            self.reload_files(window, cx);
        }
        self.watch(window, cx);
    }

    fn reload_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for id in self.shown_tabs(cx) {
            if let Some(view @ View::File(_)) = self.view(id) {
                view.show(true, window, cx);
            }
        }
    }

    fn files_moved(
        &mut self,
        pairs: &[(PathBuf, PathBuf)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for tab in &self.tabs {
            if let View::File(view) = &tab.view {
                let path = &view.read(cx).path;
                let moved = pairs
                    .iter()
                    .find_map(|(from, to)| Some((to, path.strip_prefix(from).ok()?.to_owned())));
                if let Some((to, rest)) = moved {
                    let next = if rest.as_os_str().is_empty() {
                        to.clone()
                    } else {
                        to.join(rest)
                    };
                    view.update(cx, |view, cx| view.moved_to(next, window, cx));
                }
            }
        }
        self.source.update(cx, |source, cx| source.refresh(cx));
        self.tell_beside(cx);
        self.remember(cx);
        cx.notify();
    }

    fn files_removed(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let gone = self
            .tabs_where(|tab| {
                tab.view.file(cx).is_some_and(|file| {
                    !file.unsaved && paths.iter().any(|path| file.path.starts_with(path))
                })
            })
            .collect::<Vec<_>>();
        let explorer = self.explorer.focus_handle(cx);
        let focused = explorer.contains_focused(window, cx);
        for id in gone {
            self.drop_tab(id, window, cx);
        }
        if focused {
            window.focus(&explorer, cx);
        }
        self.source.update(cx, |source, cx| source.refresh(cx));
    }

    fn session_deleted(&mut self, deleted: &str, window: &mut Window, cx: &mut Context<Self>) {
        let gone = self
            .tabs_where(|tab| match &tab.view {
                View::Changes(view) => {
                    matches!(&view.read(cx).what, What::Session(id) if id == deleted)
                }
                view => view.session_id(cx) == Some(deleted),
            })
            .collect::<Vec<_>>();
        for id in gone {
            self.drop_tab(id, window, cx);
        }
        let stays = |open: &Open| !matches!(open, Open::Session(id) | Open::Review { id, .. } if id == deleted);
        for at in 0..self.spaces.len() {
            self.within(at, |this| {
                this.closed.retain_mut(|open| {
                    if let Open::Closed { tabs, .. } = open {
                        tabs.retain(|(_, open)| stays(open));
                        return !tabs.is_empty();
                    }
                    stays(open)
                });
            });
        }
    }

    fn quick_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.hub.read(cx).on("files") {
            self.show_palette(Mode::Files, window, cx);
        }
    }

    fn search_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self
            .active_view()
            .and_then(|view| view.selection(cx))
            .filter(|text| !text.contains('\n'));
        self.show_panel(Panel::Search, window, cx);
        if self.shows(Panel::Search.key(), window, cx) {
            self.search
                .update(cx, |search, cx| search.start(selected, window, cx));
        }
    }

    fn restyle(&mut self, cx: &mut Context<Self>) {
        let settings = self.hub.read(cx).settings.clone();
        for tab in &self.tabs {
            match &tab.view {
                View::Session(view) => {
                    if let Some(terminal) = view.read(cx).terminal.clone() {
                        terminal.update(cx, |terminal, cx| terminal.follow(&settings, cx));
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
        self.undoable = false;
        self.brought_in = false;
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
                if let Some((at, menu, _)) = this.menu.take() {
                    this.menu_gone = gone((at, menu), |this| &mut this.menu_gone, cx);
                }
                this.settle(window, cx);
                if this.palette.is_none() {
                    this.focus_active(window, cx);
                }
                cx.notify();
            });
        self.menu = Some((at, menu, subscription));
        self.menu_gone = None;
        self.settle(window, cx);
        cx.notify();
    }

    fn show_palette(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            let shown = self.searching;
            self.hide_palette(window, cx);
            if shown.is_none_or(|shown| shown == mode) {
                return;
            }
        }
        let choices = match mode {
            Mode::Everything | Mode::Files | Mode::Commands => self.choices(cx),
            Mode::Folders => Vec::new(),
            Mode::Open => self.closed_choices(cx),
        };
        let files = self.tabs.iter().filter_map(|tab| tab.view.file(cx));
        let open_files = files.map(|file| file.path.clone()).collect();
        let current = self.active_file(cx);
        let desk = self.desk.clone();
        let palette =
            cx.new(|cx| Palette::new(desk, mode, choices, open_files, current, window, cx));
        self.raise(palette, false, window, cx);
        self.searching = Some(mode);
        self.search_shared_mods(true, cx);
    }

    fn search_shared_mods(&self, is_open: bool, cx: &mut Context<Self>) {
        let shared = self.hub.read(cx).shared.clone();
        shared.update(cx, |shared, _| shared.search(is_open));
    }

    fn show_launcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.hide_palette(window, cx);
            return;
        }
        let desk = self.desk.clone();
        let launcher = cx.new(|cx| Launcher::new(desk, window, cx));
        self.raise(launcher, true, window, cx);
    }

    fn choices(&self, cx: &App) -> Vec<Choice> {
        let hub = self.hub.read(cx);
        let everywhere = self
            .desk
            .read(cx)
            .sight(hub)
            .of(Shared::Search)
            .everything();
        let mods = [
            ModPart::Command,
            ModPart::Panel,
            ModPart::Page,
            ModPart::Place,
        ]
        .into_iter()
        .flat_map(|part| self.offered(hub.mod_items(part), cx))
        .map(|item| {
            let now = hub.shared.read(cx).title_of(&item.key);
            let run = Act::Dispatch(Box::new(RunMod(item.key)));
            let title = now.unwrap_or_else(|| item.title.to_string());
            Choice::action(item.icon, title, run)
        });
        let tabs = self
            .tabs
            .iter()
            .filter(|tab| Some(tab.id) != self.active())
            .filter(|tab| {
                self.space_of(tab.id)
                    .is_some_and(|at| everywhere || self.is_here(at))
            })
            .map(|tab| Choice {
                kind: Kind::Tab,
                glyph: tab.view.glyph(cx),
                text: tab.view.title(cx),
                detail: tab.view.place(hub, cx),
                when: self
                    .space_of(tab.id)
                    .filter(|&at| at != self.shown)
                    .map(|at| self.spaces[at].name())
                    .unwrap_or_default(),
                act: Act::Tab(tab.id),
            });
        let spaces = self
            .spaces
            .iter()
            .enumerate()
            .filter(|&(at, _)| at != self.shown && (self.is_here(at) || self.lead_of(at) == at))
            .map(|(at, space)| Choice {
                kind: if self.is_here(at) {
                    Kind::Workspace
                } else {
                    Kind::Beside
                },
                glyph: Glyph::Named(IconName::AppWindow),
                text: space.name(),
                detail: space
                    .folders
                    .iter()
                    .map(|folder| hub.short(folder))
                    .collect::<Vec<_>>()
                    .join(", "),
                when: self
                    .space_activity(at, cx)
                    .filter(|_| self.is_here(at))
                    .map(|(_, text)| text)
                    .unwrap_or_default(),
                act: Act::Dispatch(Box::new(ShowWorkspace(space.id))),
            });
        let windows = self
            .other_windows(cx)
            .into_iter()
            .filter(|_| self.active().is_some())
            .map(|(name, screen)| {
                Choice::action(
                    IconName::AppWindow,
                    format!("Move the tab to {name}'s window"),
                    Act::Dispatch(Box::new(MoveTabInto(screen.window))),
                )
            });

        let in_front = match self.active_view() {
            Some(View::File(_)) => viewer::palette_commands(),
            Some(View::Session(view)) => {
                let view = view.read(cx);
                let turn: (IconName, _, Box<dyn Action>) = (
                    IconName::ScrollText,
                    "Switch between the conversation and its terminal",
                    Box::new(TurnSession),
                );
                let board: (IconName, _, Box<dyn Action>) = (
                    IconName::SquareKanban,
                    "Go to the board",
                    Box::new(ShowBoard),
                );
                let copy: (IconName, _, Box<dyn Action>) =
                    (IconName::GitFork, "Copy session", Box::new(CopySession));
                let aside: (IconName, _, Box<dyn Action>) = (
                    IconName::MessageCircleQuestionMark,
                    "Ask a side question",
                    Box::new(AskAside),
                );
                let call = view.offers_call(cx).map(|(label, glyph)| {
                    let act: Box<dyn Action> = Box::new(CallSession);
                    (glyph, label, act)
                });
                let can_copy = view.id.as_ref().is_some_and(|id| hub.can_copy(id));
                view.terminal
                    .iter()
                    .flat_map(|terminal| terminal.read(cx).palette_commands())
                    .chain(view.turns().then_some(turn))
                    .chain(view.has_board().then_some(board))
                    .chain(call)
                    .chain(can_copy.then_some(copy))
                    .chain(view.can_ask_aside(cx).then_some(aside))
                    .collect()
            }
            _ => Vec::new(),
        };
        let is_tall = self.is_tall(cx);
        let actions = COMMANDS.map(|(glyph, action)| {
            let does: &dyn Action = match action.name() {
                "lattice::SplitRight" if is_tall => &SplitDown,
                "lattice::SplitDown" if is_tall => &SplitRight,
                _ => action,
            };
            (glyph, label(action), does.boxed_clone())
        });
        let actions = in_front
            .into_iter()
            .chain(actions)
            .filter(|(_, _, action)| {
                features::of_action(action.name()).is_none_or(|feature| hub.on(feature))
                    && self.can_do(action.name(), cx)
            })
            .map(|(glyph, text, action)| {
                Choice::action(glyph, text.to_owned(), Act::Dispatch(action))
            });
        let scripts = self
            .scripts
            .read(cx)
            .sources
            .iter()
            .flat_map(|source| source.scripts.iter().map(move |script| (source, script)))
            .map(|(source, script)| Choice {
                detail: source.place.clone(),
                ..Choice::action(
                    IconName::Play,
                    format!("Run {}", script.name),
                    Act::Open(Open::Script(Box::new(script.clone()))),
                )
            });
        let front = self.active_view().and_then(|view| view.session_id(cx));
        let reviewing = front.map(|id| {
            Choice::action(
                IconName::GitCompare,
                "Review what this session changed".to_owned(),
                Act::Open(review(hub, id, None)),
            )
        });
        tabs.chain(spaces)
            .chain(reviewing)
            .chain(actions)
            .chain(windows)
            .chain(scripts)
            .chain(mods)
            .collect()
    }

    fn closed_choices(&self, cx: &App) -> Vec<Choice> {
        let hub = self.hub.read(cx);
        let here = lead(&hub.scopes, self.spaces[self.shown].id);
        hub.screens
            .recent
            .iter()
            .filter(|space| space.parent.is_none_or(|parent| parent == here))
            .map(|space| Choice {
                kind: Kind::Closed,
                glyph: Glyph::Named(IconName::AppWindow),
                text: saved::name(space.name.as_deref(), &space.folders),
                detail: space
                    .folders
                    .first()
                    .map(|folder| hub.short(folder))
                    .unwrap_or_default(),
                when: String::new(),
                act: Act::Dispatch(Box::new(ReopenWorkspace(space.id))),
            })
            .collect()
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
            let group = this.into_group;
            this.hide_palette(window, cx);
            if matches!(event, PaletteEvent::Closed) {
                this.apart = false;
            }
            if let PaletteEvent::Chosen(act) = event {
                this.into_group = group;
                match act.clone() {
                    Act::Dispatch(action) => window.dispatch_action(action, cx),
                    Act::Open(open) => this.open(open, window, cx),
                    Act::Tab(id) => this.activate(Some(id), window, cx),
                    Act::Folder(folder) => this.work_in(folder, window, cx),
                    Act::ChooseFolder => this.choose_folder(launching, window, cx),
                    Act::Background(start) => this.ask_in_background(start, window, cx),
                    Act::Type(id, text) => this.type_into(id, &text, window, cx),
                }
                cx.defer_in(window, |this, _, _| this.into_group = None);
            }
        });
        self.palette = Some((view.into(), subscription));
        self.closing = None;
        self.settle(window, cx);
        cx.notify();
    }

    fn hide_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((palette, _)) = self.palette.take()
            && !cx.reduce_motion()
        {
            let gone = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(leaving()).await;
                this.update(cx, |this, cx| {
                    this.closing = None;
                    cx.notify();
                })
                .ok();
            });
            self.closing = Some((palette, gone));
        }
        self.searching = None;
        self.into_group = None;
        self.search_shared_mods(false, cx);
        self.settle(window, cx);
        self.focus_active(window, cx);
        cx.notify();
    }

    fn choose_folder(&mut self, launching: bool, window: &mut Window, cx: &mut Context<Self>) {
        let group = self.into_group;
        self.pick_folder("Work here", window, cx, move |this, folder, window, cx| {
            this.keep_folder(folder.clone(), cx);
            if launching {
                this.look_in(folder, window, cx, move |this, folder, window, cx| {
                    this.desk
                        .update(cx, |desk, cx| desk.pick_folder(folder, cx));
                    this.show_launcher(window, cx);
                    this.into_group = group;
                });
            } else {
                this.work_in(folder, window, cx);
            }
        });
    }

    fn send_to_strata(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.active_view() else {
            return;
        };
        let Some(text) = view.selection(cx) else {
            self.hub.say("Select some text first", cx);
            return;
        };
        let from = view
            .here(cx)
            .map_or_else(|| view.title(cx), |here| here.name);
        if !self.notes_shown(window, cx) {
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
        let (view, subscription) = self.web_view(url, false, false, window, cx);
        let id = self.insert(self.editor_pane(), view, subscription, None, cx);
        self.activate(Some(id), window, cx);
        if let Some(View::Web(view)) = self.view(id) {
            view.update(cx, |view, cx| view.ask(window, cx));
        }
    }

    fn retitle(&mut self, window: &mut Window, cx: &App) {
        let title = self.window_title(cx);
        if self.titled != title {
            window.set_window_title(&title);
            self.titled = title;
        }
    }

    fn window_title(&self, cx: &App) -> String {
        let restarting = &self.hub.read(cx).restarting;
        if let Some(says) = restarting.says().filter(|_| restarting.closes) {
            return format!("{says} - {TITLE}");
        }
        let space = self.spaces[self.shown].name();
        let calling = match self.count(Activity::NeedsYou, cx) {
            0 => String::new(),
            calling => format!("({calling}) "),
        };
        match self.active_view() {
            Some(view @ View::Session(_)) => {
                format!("{calling}{} - {space} - {TITLE}", view.title(cx))
            }
            _ => format!("{calling}{space} - {TITLE}"),
        }
    }

    fn open_behind(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let here = self.desk.read(cx).sight(hub).has(&id, hub.cwd_of(&id));
        let open = Open::Kept(Box::new(Open::Session(id)));
        match self.elsewhere(&open, cx) {
            Some(screen) => screen.update(cx, move |other, window, cx| {
                other.place(open, None, window, cx);
            }),
            None if here => {
                self.place(open, None, window, cx);
            }
            None => {}
        }
        cx.notify();
    }

    fn status_bar(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let undo = self.undo_button(cx);
        let hub = self.hub.read(cx);
        let place = |id: &'static str, name: String| {
            h_flex()
                .id(id)
                .pressable(name, ink)
                .h_full()
                .px_2()
                .gap_1p5()
                .flex_shrink_0()
        };
        let item = |id: &'static str, name: String| {
            place(id, name).hover(|style| style.bg(ink.overlay).text_color(ink.text))
        };
        let desk = self.desk.read(cx);
        let folder = desk.folder.as_deref();
        let folder_mark = folder_icon(folder.unwrap_or(Path::new("")), false).mark(12., None);
        let folder = folder.map(files::name);
        let folder = folder.unwrap_or_else(|| "Choose a folder".to_owned());
        let status = self.source.read(cx).own();
        let compact = hub.look().compact == Some(true);
        let calling = !desk.sight(hub).everything()
            && hub
                .neighbours(desk.space)
                .iter()
                .any(|neighbour| neighbour.activity == Activity::NeedsYou);
        let [waiting, working_now, resting] =
            [Activity::NeedsYou, Activity::Working, Activity::Waiting]
                .map(|activity| self.count(activity, cx));
        let now = super::now_ms();
        let limits = hub.limits();
        let tightest = Agent::ALL.map(|agent| {
            limits
                .iter()
                .find(|limits| limits.agent == agent)?
                .used_at(now)
                .into_iter()
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(label, used)| (agent, used, label))
        });
        let beacon = hub.live.source != Source::Files;
        let zooming = |id, tip: &'static str, action: &'static dyn Action, by| {
            item(id, tip.to_owned())
                .px_1()
                .tooltip(move |window, cx| Tooltip::new(tip).action(action, None).build(window, cx))
                .on_click(cx.listener(move |this, _, _, cx| this.zoom(by, cx)))
        };
        h_flex()
            .h(px(if compact { 22. } else { 26. }))
            .flex_shrink_0()
            .bg(ink.surface)
            .border_t_1()
            .border_color(ink.outline)
            .text_size(px(11.5))
            .text_color(ink.muted)
            .when(!hub.hides("workspace-button"), |this| {
                let colour = self.colour_of(self.spaces[self.shown].id, cx);
                let words = colour.map_or(ink.text, theme::words_over);
                let name = self.spaces[self.lead_of(self.shown)].name();
                this.child(
                place("status-workspace", format!("Workspace {name}"))
                    .text_color(words)
                    .map(|this| match colour {
                        Some(colour) => this.bg(colour).hover(|style| style.bg(colour.opacity(0.85))),
                        None => this.hover(|style| style.bg(ink.overlay)),
                    })
                    .child(icon(IconName::AppWindow, 12.))
                    .child(
                        div()
                            .max_w(px(180.))
                            .truncate()
                            .child(name),
                    )
                    .when(calling, |this| {
                        this.child(state_mark(Activity::NeedsYou, cx))
                    })
                    .child(icon(IconName::ChevronUp, 11.).text_color(words.opacity(0.7)))
                    .tooltip(move |window, cx| {
                        Tooltip::new(if calling {
                            "An agent in another workspace needs you"
                        } else {
                            "Switch workspace"
                        })
                        .build(window, cx)
                    })
                    .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                        let menu = this.workspaces_menu(window, cx);
                        this.show_menu(event.position(), menu, window, cx);
                    })),
                )
            })
            .child(
                item("status-folder", folder.clone())
                    .child(folder_mark)
                    .child(folder)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.show_palette(Mode::Folders, window, cx);
                    })),
            )
            .children(status.map(|status| {
                let changes = status.staged.len() + status.unstaged.len();
                item("status-branch", format!("Branch {}", status.branch))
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
                        this.show_panel(Panel::Git, window, cx);
                    }))
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px_3()
                    .truncate()
                    .text_center()
                    .flex()
                    .justify_center()
                    .children(self.message.clone().map(|(text, failed)| {
                        fade(
                            ("message", self.messages),
                            div()
                                .truncate()
                                .text_color(if failed { ink.danger } else { ink.text })
                                .child(text),
                        )
                    }))
                    .children(undo),
            )
            .when(waiting + working_now + resting > 0, |this| {
                this.child(
                    item("status-live", "Agents at work".to_owned())
                        .when(working_now > 0, |this| {
                            this.child(working(ink.muted))
                                .child(format!("{working_now} working"))
                        })
                        .when(resting > 0, |this| {
                            this.child(state_mark(Activity::Waiting, cx))
                                .child(format!("{resting} waiting"))
                        })
                        .when(waiting > 0, |this| {
                            this.child(state_mark(Activity::NeedsYou, cx))
                                .child(div().text_color(ink.text).child(if waiting == 1 {
                                    "1 needs you".to_owned()
                                } else {
                                    format!("{waiting} need you")
                                }))
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.activate(None, window, cx);
                        })),
                )
            })
            .children(tightest.into_iter().flatten().map(|(agent, used, label)| {
                item(agent.key(), format!("{} plan, {used:.0}% used", agent.name()))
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
            .children(hub.what_waits().map(|label| {
                item("status-update", label.to_owned())
                    .text_color(ink.text)
                    .child(icon(IconName::ArrowDownToLine, 12.))
                    .child(label)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.hub.update(cx, |hub, cx| hub.show_update(cx));
                    }))
            }))
            .children(hub.on("beacon").then(|| {
                let home = hub.paths.beacon.clone();
                item("status-beacon", "Beacon".to_owned())
                    .cursor_default()
                    .child(icon(
                        if beacon { IconName::RadioTower } else { IconName::Unplug },
                        12.,
                    ))
                    .tooltip(move |window, cx| {
                        Tooltip::new(if beacon {
                            "Connected to Beacon"
                        } else if beacon::is_connected(&home) {
                            "Beacon is not running, so only Claude Code sessions show live and requests cannot be answered here"
                        } else {
                            "No agent is connected yet, so only Claude Code sessions show live. Connect one in Settings > Agents to answer its requests here"
                        })
                        .build(window, cx)
                    })
            }))
            .child(
                h_flex()
                    .h_full()
                    .flex_shrink_0()
                    .child(
                        zooming("zoom-out", "Zoom out", &ZoomOut, -1)
                            .child(icon(IconName::Minus, 11.)),
                    )
                    .child(
                        zooming("zoom-reset", "Normal size", &ZoomReset, 0)
                            .min_w(px(36.))
                            .justify_center()
                            .child(format!("{}%", hub.settings.zoom)),
                    )
                    .child(
                        zooming("zoom-in", "Zoom in", &ZoomIn, 1)
                            .child(icon(IconName::Plus, 11.)),
                    ),
            )
    }
}

impl Workspace {
    fn acts<T: Clone + 'static>(
        element: Div,
        action: &dyn Action,
        on: T,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) -> Div {
        let act = cx.listener(move |this, _: &dyn Action, window, cx| {
            act(this, on.clone(), window, cx);
        });
        element.on_boxed_action(action, act)
    }

    fn actions(cx: &mut Context<Self>) -> Div {
        let mut element = v_flex();
        for (action, deed) in DEEDS {
            element = Self::acts(element, action, deed, cx, |this, deed, window, cx| {
                deed(this, window, cx);
            });
        }
        for (action, mode) in [
            (&Search as &dyn Action, Mode::Everything),
            (&SwitchFolder, Mode::Folders),
            (&RunCommand, Mode::Commands),
            (&NewWorkspace, Mode::Open),
        ] {
            element = Self::acts(element, action, mode, cx, Self::show_palette);
        }
        for (action, open) in [
            (&NewTerminal as &dyn Action, Open::Shell(None)),
            (&ShowUsage, Open::Usage),
            (&ShowTable, Open::Table),
            (&ShowPreferences, Open::Preferences),
            (&ShowStrata, Open::Strata("/")),
            (&ShowCustomise, Open::Customise),
        ] {
            element = Self::acts(element, action, open, cx, Self::open);
        }
        for (action, panel) in [
            (&ShowGit as &dyn Action, Panel::Git),
            (&ShowScripts, Panel::Scripts),
            (&ShowGroups, Panel::Groups),
        ] {
            element = Self::acts(element, action, panel, cx, Self::show_panel);
        }
        for (action, area) in [
            (&TogglePanel as &dyn Action, Area::Left),
            (&ToggleRight, Area::Right),
            (&ToggleBottom, Area::Bottom),
        ] {
            element = Self::acts(element, action, area, cx, Self::toggle_area);
        }
        for (action, side) in [
            (&FocusLeft as &dyn Action, Side::Left),
            (&FocusRight, Side::Right),
            (&FocusUp, Side::Top),
            (&FocusDown, Side::Bottom),
        ] {
            element = Self::acts(element, action, side, cx, Self::focus_side);
        }
        for (action, act) in [
            (&MoveAcross as &dyn Action, Self::move_across as DeedOn),
            (&CloseRight, Self::close_right),
            (&CloseAll, Self::close_all),
            (&CloseOthers, Self::close_others),
        ] {
            element = Self::acts(element, action, act, cx, |this, act, window, cx| {
                if let Some(id) = this.active() {
                    act(this, id, window, cx);
                }
            });
        }
        for (action, act) in [
            (&CloseWorkspace as &dyn Action, Self::close_space as DeedOn),
            (&RenameWorkspace, Self::rename_space),
            (&AddWorkspaceFolder, Self::add_folder),
            (&MoveWorkspaceOut, Self::move_out),
        ] {
            element = Self::acts(element, action, act, cx, |this, act, window, cx| {
                act(this, this.spaces[this.shown].id, window, cx);
            });
        }
        element
            .on_action(cx.listener(|this, new: &NewLayout, window, cx| {
                this.new_layout(new.0, window, cx);
            }))
            .on_action(cx.listener(|this, go: &GoToWorkspace, window, cx| {
                if let Some(&at) = this.leads().get(go.0 - 1) {
                    this.show_workspace(this.spaces[at].id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, reopen: &ReopenWorkspace, window, cx| {
                this.reopen_space(reopen.0, window, cx);
            }))
            .on_action(cx.listener(|this, show: &ShowWorkspace, window, cx| {
                this.show_workspace(show.0, window, cx);
            }))
            .on_action(cx.listener(|this, into: &MoveTabInto, window, cx| {
                let target = this.hub.read(cx).screens.of(into.0).cloned();
                if let Some((id, target)) = this.active().zip(target) {
                    this.hand_tab(id, target, None, window, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &Find, window, cx| match this.active_view() {
                    Some(View::Web(view) | View::Strata(view)) => {
                        view.update(cx, |view, cx| view.open_find(window, cx));
                    }
                    _ => cx.propagate(),
                }),
            )
            .on_key_down(cx.listener(|this, event, _, cx| {
                if let Some(View::Web(view) | View::Strata(view)) = this.active_view() {
                    view.update(cx, |view, cx| view.reload_by_key(event, cx));
                }
            }))
            .on_action(cx.listener(|this, go: &GoToTab, window, cx| {
                this.go_to(go.0, window, cx);
            }))
            .on_action(cx.listener(|this, run: &RunMod, window, cx| {
                this.run_mod(&run.0, window, cx);
            }))
            .on_action(cx.listener(|this, open: &OpenGroup, window, cx| {
                this.open_group_at(open.0, window, cx);
            }))
            .on_action(cx.listener(|this, set_up: &SetUp, window, cx| {
                this.set_up(set_up.0, window, cx);
            }))
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn menu_at(at: Point<Pixels>, menu: impl IntoElement) -> Deferred {
    deferred(
        anchored()
            .position(at)
            .snap_to_window_with_margin(Edges {
                bottom: px(34.),
                ..Edges::all(px(8.))
            })
            .child(menu),
    )
    .with_priority(2)
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let shade = || {
            div()
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(90.))
                .bg(ink.background.opacity(0.45))
        };
        if self.covers(window, cx) != self.covered {
            cx.defer_in(window, Self::rearranged);
        }
        let held = cx.active_drag_cursor_style();
        if held.is_some_and(|held| held != GRABBING) && !Self::is_resizing(cx) {
            cx.set_active_drag_cursor_style(GRABBING, window);
        }
        if !cx.has_active_drag() {
            let held = self.held.take();
            if let Some((was, tab)) = self.pulled_from.take().zip(held) {
                self.let_go_beside(&was, tab);
            }
            self.aim = None;
            if self.carrying.take() == Some(docking::Carrying::Edge) {
                cx.defer_in(window, Self::rearranged);
            }
        }
        cx.defer_in(window, |this, window, cx| this.retitle(window, cx));
        self.suit_window(window, cx);
        self.offer_places(window, cx);
        let switcher = self.has_switcher(cx).then(|| self.switcher_row(window, cx));
        let body = self.docked(window, cx);
        let tour_ring = self.tour_ring(window, cx);
        let tour_card = self.tour_card(window, cx);
        let tour_offer = self.tour_offer(window, cx);
        let is_new = self.hub.read(cx).state.welcomed == Some(false);
        let update = updater::bar(&self.hub, cx).filter(|_| self.tour.is_none() && !is_new);
        Self::side_buttons(Self::actions(cx), cx)
            .key_context("Workspace")
            .track_focus(&self.focus)
            .size_full()
            .bg(ink.background)
            .text_color(ink.text)
            .font_family(theme::FONT)
            .text_size(px(13.))
            .on_drag_move(crossing::follows(self.hub.clone(), |dragged| {
                Carried::Tab(Box::new(dragged))
            }))
            .on_drag_move(crossing::follows(self.hub.clone(), Carried::Space))
            .on_mouse_up_out(
                MouseButton::Left,
                crossing::lets_go(self.hub.clone(), cx.entity()),
            )
            .on_drag_move(cx.listener(Self::carries_tab))
            .on_drag_move(cx.listener(Self::carries_panel))
            .on_modifiers_changed(cx.listener(|this, event: &ModifiersChangedEvent, _, cx| {
                if !event.modifiers.control {
                    this.end_switching(cx);
                }
            }))
            .children(switcher)
            .child(body)
            .when(are_out(&self.hub, &self.desk, cx), |this| {
                this.child(self.company.clone())
            })
            .children(drives::bars(&self.hub, cx))
            .children(tour_offer)
            .children(update)
            .when(!self.hub.read(cx).hides("status-bar"), |this| {
                this.child(self.status_bar(cx))
            })
            .children(tour_ring)
            .children(tour_card)
            .children(self.menu_gone.as_ref().map(|gone| {
                let (at, menu) = &gone.was;
                menu_at(*at, going(menu, -GAP))
            }))
            .children(
                self.menu
                    .as_ref()
                    .map(|(at, menu, _)| menu_at(*at, coming(menu, -GAP))),
            )
            .children(self.closing.as_ref().map(|(palette, _)| {
                deferred(leave_over("palette-out", shade().child(palette.clone()))).with_priority(1)
            }))
            .children(self.palette.as_ref().map(|(palette, _)| {
                deferred(fade(
                    "palette-in",
                    shade()
                        .id("palette-shade")
                        .occlude()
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
            .when(window.has_active_dialog(cx), |this| {
                this.child(deferred(div().absolute().inset_0().occlude()).with_priority(1))
            })
            .children(self.crossing(cx))
            .children(
                self.colour_of(self.spaces[self.shown].id, cx)
                    .map(|colour| {
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .h(px(2.))
                            .bg(colour)
                    }),
            )
            .child(self.veil.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::spaces::tests::pane;
    use super::*;
    use crate::settings::{Companions, Settings, State};
    use crate::ui::Paths;
    use crate::ui::saying::tests::live;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use gpui_kit::component::Root;
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn panes_split_move_close_and_come_back_after_a_restart(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let folder = std::env::temp_dir().join(format!("lattice-panes-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(Default::default(), cx);
            bind_keys(cx);
        });
        let file = |name: &str| {
            let path = folder.join(name);
            std::fs::write(&path, "# Title").unwrap();
            SavedTab::File { path }
        };
        let paths = Paths {
            home: folder.clone(),
            beacon: folder.join("beacon"),
            data: folder.clone(),
            settings: folder.join("settings.json"),
            state: folder.join("state.json"),
        };
        let state = State {
            panes: pane(vec![file("a.md"), file("b.md"), file("c.md")], 3),
            folder: Some(folder.clone()),
            ..State::default()
        };
        let open = |state: State, cx: &mut TestAppContext| {
            let mut workspace = None;
            let paths = paths.clone();
            let (_, window) = cx.add_window_view(|window, cx| {
                let hub = cx.new(|cx| {
                    Hub::new(
                        paths,
                        Settings {
                            strata_url: "none".to_owned(),
                            ..Settings::default()
                        },
                        state,
                        false,
                        false,
                        cx,
                    )
                });
                let view = cx.new(|cx| Workspace::new(hub, window, cx));
                workspace = Some(view.clone());
                Root::new(view, window, cx)
            });
            window.simulate_resize(size(px(1_600.), px(900.)));
            window.run_until_parked();
            (workspace.unwrap(), window.clone())
        };
        let shape = |this: &Workspace| {
            this.panes
                .leaves()
                .into_iter()
                .map(|pane| pane.tabs.len())
                .collect::<Vec<_>>()
        };
        let (workspace, mut window) = open(state, cx);
        workspace.read_with(&window, |this, _| assert_eq!(shape(this), [3]));
        let place = |this: &Workspace| {
            let pane = this.pane(this.focused);
            pane.tabs.iter().position(|&id| Some(id) == pane.active)
        };
        let release = |window: &mut VisualTestContext| {
            window.simulate_modifiers_change(Modifiers::none());
        };
        for (keys, wanted) in [
            ("ctrl-1", 0),
            ("ctrl-3", 2),
            ("ctrl-tab", 0),
            ("ctrl-tab", 2),
            ("ctrl-pageup", 1),
            ("ctrl-tab", 2),
            ("ctrl-tab ctrl-tab", 0),
            ("ctrl-tab", 2),
            ("ctrl-pagedown ctrl-pagedown", 0),
            ("ctrl-2", 1),
            ("ctrl-3", 2),
        ] {
            window.simulate_keystrokes(keys);
            release(&mut window);
            workspace.read_with(&window, |this, _| {
                assert_eq!(place(this), Some(wanted), "{keys}");
            });
        }
        window.simulate_keystrokes("ctrl-\\");
        workspace.read_with(&window, |this, _| {
            assert_eq!(shape(this), [2, 1]);
            assert_eq!(this.focused, this.order()[1]);
        });
        window.simulate_keystrokes("ctrl-alt-left");
        workspace.read_with(&window, |this, _| assert_eq!(this.focused, this.order()[0]));
        window.simulate_keystrokes("ctrl-shift-\\");
        workspace.read_with(&window, |this, _| assert_eq!(shape(this), [1, 1, 1]));
        let saved = workspace.update(&mut window, |this, cx| {
            this.remember(cx);
            this.hub.read(cx).state.clone()
        });
        drop(workspace);
        window.update(|window, _| window.remove_window());
        window.run_until_parked();
        let (workspace, mut window) = open(saved.clone(), cx);
        workspace.update(&mut window, |this, cx| {
            assert_eq!(shape(this), [1, 1, 1]);
            this.remember(cx);
            assert_eq!(this.hub.read(cx).state.panes, saved.panes);
        });
        for _ in 0..2 {
            window.simulate_keystrokes("ctrl-shift-w");
        }
        workspace.read_with(&window, |this, _| {
            assert_eq!(shape(this), [1]);
            assert_eq!(this.tabs.len(), 1);
        });
        drop(workspace);
        window.update(|window, _| window.remove_window());
        window.run_until_parked();
        let started = std::time::Instant::now();
        while std::fs::remove_dir_all(&folder).is_err() {
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[gpui_kit::test]
    fn a_companion_moves_without_the_window_being_drawn_again(cx: &mut TestAppContext) {
        let mut told = Told::new("companion-alone", cx);
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, _| {
            hub.settings.companions = Companions::Characters;
            hub.live.sessions = vec![live("pear", Activity::Working, 0)];
        });
        let workspace = told.cx.update(|window, cx| {
            let hub = hub.clone();
            cx.new(|cx| Workspace::new(hub, window, cx))
        });
        told.show(&workspace);
        let company = workspace.read_with(told.cx, |this, _| this.company.clone());
        let built = |notify: &dyn Fn(&mut App), told: &mut Told| {
            told.cx.update(|window, cx| {
                window.reset_layout_stats();
                notify(cx);
            });
            told.cx.run_until_parked();
            told.cx
                .update(|window, _| window.layout_stats().views_built)
        };
        let whole = built(&|cx| workspace.update(cx, |_, cx| cx.notify()), &mut told);
        let step = built(&|cx| company.update(cx, |_, cx| cx.notify()), &mut told);
        assert!(step > 0 && step < whole, "{step} of {whole}");
        drop((company, workspace, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn a_running_program_asks_before_closing_and_is_never_a_blank_terminal(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        let folder = std::env::temp_dir().join(format!("lattice-program-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(Default::default(), cx);
            bind_keys(cx);
        });
        let paths = Paths {
            home: folder.clone(),
            beacon: folder.join("beacon"),
            data: folder.clone(),
            settings: folder.join("settings.json"),
            state: folder.join("state.json"),
        };
        let mut workspace = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let hub = cx.new(|cx| {
                Hub::new(
                    paths,
                    Settings {
                        strata_url: "none".to_owned(),
                        ..Settings::default()
                    },
                    State::default(),
                    false,
                    false,
                    cx,
                )
            });
            let view = cx.new(|cx| Workspace::new(hub, window, cx));
            workspace = Some(view.clone());
            Root::new(view, window, cx)
        });
        let workspace = workspace.unwrap();
        cx.run_until_parked();
        workspace.update_in(cx, |this, window, cx| {
            let launch = crate::terminal::tests::waiting(&folder);
            this.open(
                Open::Run {
                    title: "Program".to_owned(),
                    launch,
                },
                window,
                cx,
            );
        });
        let started = std::time::Instant::now();
        while !folder.join("started").is_file() {
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(50));
        }
        workspace.update_in(cx, |this, window, cx| {
            let id = this.active().unwrap();
            assert!(this.at_risk(id, cx).is_some());
            assert!(matches!(this.entry(id).view.subject(cx), Subject::Own));
            this.drop_tab(id, window, cx);
        });
        drop(workspace);
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
        let started = std::time::Instant::now();
        while std::fs::remove_dir_all(&folder).is_err() {
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(50));
        }
    }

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
                panes: pane(tabs, count),
                folder: Some(folder.clone()),
                ..State::default()
            };
            let mut workspace = None;
            let (_, cx) = cx.add_window_view(|window, cx| {
                let hub = cx.new(|cx| {
                    Hub::new(
                        paths,
                        Settings {
                            strata_url: "none".to_owned(),
                            ..Settings::default()
                        },
                        state,
                        false,
                        false,
                        cx,
                    )
                });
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
                workspace.read_with(cx, |this, _| assert!(this.closing.is_some(), "{keys}"));
                cx.executor().advance_clock(leaving());
                cx.run_until_parked();
                workspace.read_with(cx, |this, _| assert!(this.closing.is_none(), "{keys}"));
            }
            for (keys, searching) in [
                ("ctrl-shift-k", Some(Mode::Everything)),
                ("ctrl-alt-p", Some(Mode::Files)),
                ("ctrl-shift-p", Some(Mode::Commands)),
                ("ctrl-shift-p", None),
            ] {
                cx.simulate_keystrokes(keys);
                workspace.read_with(cx, |this, _| {
                    assert!(this.searching == searching, "{keys}");
                    assert_eq!(this.palette.is_some(), searching.is_some(), "{keys}");
                });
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
