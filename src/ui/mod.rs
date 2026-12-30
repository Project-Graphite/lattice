mod alert_settings;
pub mod asker;
mod asleep;
mod at_work;
pub mod autoscroll;
mod background;
mod beacon_settings;
mod begun;
mod bring_in;
mod browser_links;
mod browser_settings;
pub mod buttons;
pub mod cast;
mod changelog;
mod changes;
mod companions;
mod composer;
mod connect;
mod context;
pub mod controls;
mod copies;
mod customise;
mod customised;
mod deleting;
mod desk;
mod dialogs;
mod drag;
mod drives;
mod explorer;
mod export;
mod file_history;
mod filing;
pub mod find_box;
pub mod floating;
mod gathered;
mod groups;
mod handover;
mod home;
mod keeping;
mod kinds;
mod launcher;
mod linked;
mod links;
mod missing;
mod mod_panel;
mod motion;
mod naming;
mod near_limit;
mod nearby;
mod notes;
mod notifier;
mod palette;
mod parts;
mod picker;
mod pill;
mod plan;
mod play;
mod playwright;
mod preferences;
mod remarks;
mod request_body;
mod requests;
mod restarting;
mod resuming;
mod saying;
pub mod scripts;
pub mod scroll;
mod search_panel;
mod session;
mod session_details;
mod sessions;
mod setup;
mod shared_icons;
mod shared_mods;
mod shared_page;
mod shared_panel;
mod snapshot;
mod source;
mod standing;
mod table;
mod toss;
mod unfinished;
mod updater;
mod usage;
mod viewer;
mod web;
mod web_state;
mod welcome;
mod windows;
mod work;
mod workspace;

use crate::wsl;
pub use preferences::split as arguments;
pub use scripts::lasted;
use standing::{Standings, state_mark};
pub use viewer::language::list;
pub use windows::options as window_options;
pub use workspace::Workspace;

use crate::agents::background::Job;
use crate::agents::edits::Record;
use crate::agents::limits::{self, Limits};
use crate::agents::options::Picks;
use crate::agents::proposal;
use crate::agents::review::Kept;
use crate::agents::{Agent, FOLDERS_KEPT, Index, Indexer, Left, SessionRecord, launch};
use crate::alerts::{Entry, Log};
use crate::autostart::{self, Start};
use crate::beacon::{self, Host};
use crate::board;
use crate::custom::Custom;
use crate::direct::{Status, Until};
use crate::discord::Discord;
use crate::git::{self, FileChange};
use crate::groups::Member;
use crate::handed::Handed;
use crate::installing::SignIn;
use crate::keeper::Keeper;
use crate::live::{self, Activity, InBeacon, Live, LiveSession, Watcher};
use crate::mods::Mod;
use crate::remote::{Ask, Remote};
use crate::scopes::{Scope, Sight};
use crate::scripts::Script;
use crate::settings::{self, Autosave, Settings, Shared, State, TabGroup};
use crate::setup::{Kind, Place};
use crate::shared_mods::Brought;
use crate::system;
use crate::terminal::{Back, Launch, Terminal, TerminalEvent};
use crate::theme::{self, DISPLAY_FONT, corner, ink};
use crate::ui::buttons::{Button, ButtonVariants};
use beacon_core::history::HistoryEntry;
use beacon_core::prompts::{self, PromptPath};
use beacon_core::{Decision, PendingDecision, PermissionKind, Request, redact};
use changes::Proposal;
use composer::Act;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use parts::{Pressed, after, on_mail};
use plan::Plan;
use preferences::wanted;
use remarks::Remark;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io;
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{SystemTime, UNIX_EPOCH};
use viewer::safety::Stamp;

const FILES_KEPT: usize = 50;
const COMMANDS_KEPT: usize = 20;
const DRAFT_RESTS: std::time::Duration = std::time::Duration::from_secs(1);

pub fn bind_keys(cx: &mut App) {
    workspace::bind_keys(cx);
    session::bind_keys(cx);
    welcome::bind_keys(cx);
    pill::bind_keys(cx);
    scroll::bind_keys(cx);
}

#[derive(Clone)]
pub struct Paths {
    pub home: PathBuf,
    pub beacon: PathBuf,
    pub data: PathBuf,
    pub settings: PathBuf,
    pub state: PathBuf,
}

impl Paths {
    pub fn index(&self) -> PathBuf {
        self.data.join("index.db")
    }
}

#[derive(Clone)]
pub enum Open {
    Session(String),
    Resume(String),
    Act(String, Act),
    Aside(String),
    Message {
        session: String,
        query: String,
        place: u64,
    },
    NewSession {
        agent: Agent,
        cwd: PathBuf,
        account: Option<PathBuf>,
    },
    Shell(Option<PathBuf>),
    Back(Box<Back>),
    File(PathBuf),
    Web(String),
    Tab {
        url: String,
        private: bool,
    },
    Strata(&'static str),
    StrataPage(String),
    Usage,
    Table,
    Preferences,
    Setup {
        place: Place,
        kind: Kind,
        session: Option<String>,
    },
    Changelog(String),
    Customise,
    Folder,
    Page(String),
    SharedPage(SharedString),
    Sheet {
        key: SharedString,
        with: Option<Value>,
    },
    Run {
        title: String,
        launch: Launch,
    },
    Ask {
        agent: Agent,
        cwd: PathBuf,
        prompt: String,
        picks: Picks,
    },
    Diff {
        root: PathBuf,
        file: FileChange,
        staged: bool,
    },
    Commit {
        root: PathBuf,
        hash: String,
        subject: String,
    },
    Stash {
        root: PathBuf,
        hash: String,
        message: String,
    },
    Review {
        root: PathBuf,
        id: String,
        answer: Option<u64>,
    },
    Kept(Box<Open>),
    Member(Member),
    Group(u64),
    GroupHere {
        id: u64,
        split: bool,
    },
    Workspace(PathBuf),
    About(asker::About),
    AddToMessage(Vec<PathBuf>),
    Remark {
        remark: Entity<Remark>,
        session: Option<String>,
    },
    HandOver(String),
    Script(Box<Script>),
    Place(PathBuf),
    Handed(Handed),
    FileAt {
        path: PathBuf,
        line: u32,
        column: u32,
    },
    Compare {
        left: Option<PathBuf>,
        right: PathBuf,
    },
    Proposal {
        root: PathBuf,
        proposal: WeakEntity<Proposal>,
    },
    Plan(WeakEntity<Plan>),
    History {
        path: PathBuf,
        lines: Option<(usize, usize)>,
    },
    Restore {
        path: PathBuf,
        text: String,
    },
    Closed {
        tabs: Vec<(u64, Open)>,
        group: TabGroup<u64>,
        whole: bool,
    },
}

impl Open {
    pub fn from_terminal(event: &TerminalEvent) -> Option<Self> {
        Some(match event.clone() {
            TerminalEvent::OpenUrl(url) => Self::Web(url),
            TerminalEvent::OpenFile(path, Some((line, column))) => {
                Self::FileAt { path, line, column }
            }
            TerminalEvent::OpenFile(path, None) => Self::File(path),
            TerminalEvent::Asked(about) => Self::About(about),
            _ => return None,
        })
    }
}

pub enum HubEvent {
    Open(Open),
    OpenQuietly(Open),
    Started(String),
    Raise,
    Said(SharedString, bool),
    Typed(String, saying::Message),
    Deliver(String, saying::Message),
    Interrupt(String),
    Named(String, String),
    Wake(String),
    Folder(PathBuf),
    Save(PathBuf, Until),
    SettingsChanged,
    Undoable(SharedString),
    BroughtIn(SharedString),
    FilesMoved(Vec<(PathBuf, PathBuf)>),
    FilesRemoved(Vec<PathBuf>),
    SessionDeleted(String),
    Customised,
    Staged,
    Reviewed(String),
    MessageKept(PathBuf),
    NotesKept,
    PagesKept,
    Restart,
    Close,
}

pub struct Hub {
    pub paths: Paths,
    pub settings: Settings,
    settings_read: Option<Stamp>,
    settings_mistaken: bool,
    pub state: State,
    pub index: Index,
    pub live: Live,
    standings: Entity<Standings>,
    _settles: Option<Task<()>>,
    pub jobs: Vec<Job>,
    in_wsl: Option<wsl::Agents>,
    pub naming: Option<String>,
    to_codex: naming::ToCodex,
    pub indexer: Indexer,
    pub watcher: Watcher,
    remote: Option<Remote>,
    discord: Option<(Discord, Task<()>)>,
    pub on_discord: bool,
    is_awake: bool,
    cut_short: BTreeSet<String>,
    let_go: HashSet<String>,
    settings_of: HashMap<String, Status>,
    resuming: resuming::Resuming,
    unsaved: HashSet<EntityId>,
    opened_ms: u64,
    programs: [Option<PathBuf>; 3],
    installed: Vec<Agent>,
    pub signed: [Option<SignIn>; 3],
    asking: [Option<Task<()>>; 3],
    pub host: Arc<Host>,
    pub claimed: HashSet<String>,
    pub keeper: Option<Keeper>,
    pub awaits_keeper: bool,
    pub behind: HashMap<String, Back>,
    pub kept: HashSet<String>,
    pub terminals: HashMap<String, WeakEntity<Terminal>>,
    pub tabs: HashMap<String, WeakEntity<session::SessionTab>>,
    pub on_table: HashMap<String, board::Kept>,
    unnamed: HashMap<String, WeakEntity<session::SessionTab>>,
    pub talks: HashMap<String, WeakEntity<session::SessionTab>>,
    pub call: Option<WeakEntity<session::SessionTab>>,
    asleep: HashMap<String, u64>,
    pub without_tab: HashMap<String, Entity<session::SessionTab>>,
    held: HashMap<String, saying::Queue>,
    links: HashMap<String, linked::Linked>,
    pub reviews: HashMap<String, WeakEntity<changes::ChangesTab>>,
    records: HashMap<String, Weak<Mutex<Record>>>,
    proposals: HashMap<u64, WeakEntity<Proposal>>,
    plans: HashMap<u64, WeakEntity<Plan>>,
    pub first_words: HashMap<String, String>,
    pub background: bool,
    pub log: Log,
    pub history: Vec<HistoryEntry>,
    asked_for_limits_ms: u64,
    asked_claude_ms: u64,
    claude_limits: Vec<Limits>,
    _asking_claude: Option<Task<()>>,
    _keeping_drafts: Option<Task<()>>,
    notes: Vec<unfinished::KeptNote>,
    _looking_again: Option<Task<()>>,
    repairing: Option<Task<()>>,
    met: HashSet<String>,
    pub starts: Start,
    pub shortcut_paused: bool,
    pub shortcut_problem: Option<String>,
    pub grouping: groups::Grouping,
    pub plain: bool,
    pub mods: Vec<Mod>,
    pub shared: Entity<shared_mods::SharedMods>,
    pub connect: Entity<connect::Connect>,
    brought: Vec<Brought>,
    gathered: Vec<gathered::Gathered>,
    called: gathered::Called,
    pub update: updater::Update,
    restarting: restarting::Restarting,
    left: Left,
    _asks: Option<Task<()>>,
    _mods_watch: Option<Task<()>>,
    _mods_loading: Option<Task<()>>,
    _handed: Option<Task<()>>,
    _quit: Subscription,
    _tasks: [Task<()>; 2],
    pub screens: windows::Screens,
    pub scopes: Vec<Scope>,
    pub runs: HashMap<String, scripts::Run>,
    playwright: playwright::Playwright,
    _closing: Subscription,
    pub language: Option<Entity<viewer::language::pool::Pool>>,
}

impl EventEmitter<HubEvent> for Hub {}

impl Hub {
    pub fn new(
        paths: Paths,
        settings: Settings,
        mut state: State,
        background: bool,
        plain: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        git::guard::trust(&settings.language.trusted);
        state.folder = state.folder.filter(|folder| wsl::is_dir(folder));
        let is_first = state.panes.is_none().then_some(false);
        state.welcomed = state.welcomed.or(is_first);
        state.toured = state.toured.or(is_first);
        for (id, unsent) in mem::take(&mut state.unsent) {
            let draft = state.drafts.remove(&id).map(|draft| format!("\n\n{draft}"));
            state.drafts.insert(id, unsent + &draft.unwrap_or_default());
        }
        let custom = if plain {
            Custom::default()
        } else {
            settings.custom.clone()
        };
        let left = Left::default();
        left.set(|agent| !custom.on(agent.key()));
        let (indexer, indexed) = Indexer::start(paths.home.clone(), paths.index(), left.clone());
        let host = Host::new(
            paths.beacon.clone(),
            settings.beacon_inside && custom.on("beacon"),
        );
        host.listen(custom.on("beacon"));
        let (watcher, watched) = Watcher::start(
            paths.home.clone(),
            paths.beacon.clone(),
            host.clone(),
            left.clone(),
        );
        indexer.refresh();
        let (hub, texts) = (cx.weak_entity(), state.mod_texts.clone());
        let (own, beacon) = (paths.home.clone(), paths.beacon.clone());
        let programs = launch::programs(&own);
        let on_table = board::table::all(&paths.data);
        let mut this = Self {
            log: Log::load(&paths.data),
            runs: HashMap::new(),
            playwright: playwright::Playwright::default(),
            history: Vec::new(),
            asked_for_limits_ms: 0,
            asked_claude_ms: 0,
            claude_limits: Vec::new(),
            _asking_claude: None,
            _keeping_drafts: None,
            notes: Vec::new(),
            _looking_again: None,
            repairing: None,
            met: HashSet::new(),
            starts: autostart::now(&paths.beacon),
            background,
            shortcut_paused: false,
            shortcut_problem: None,
            installed: launch::installed(&programs),
            programs,
            signed: [None; 3],
            asking: [const { None }; 3],
            settings_read: Stamp::at(&paths.settings),
            settings_mistaken: false,
            paths,
            settings,
            cut_short: mem::take(&mut state.at_work),
            let_go: HashSet::new(),
            settings_of: HashMap::new(),
            resuming: Default::default(),
            state,
            index: Index::default(),
            live: Live::default(),
            standings: cx.new(|_| Standings::default()),
            _settles: None,
            jobs: Vec::new(),
            in_wsl: None,
            naming: None,
            to_codex: naming::ToCodex::default(),
            indexer,
            watcher,
            remote: None,
            discord: None,
            on_discord: false,
            is_awake: false,
            unsaved: HashSet::new(),
            opened_ms: now_ms(),
            plain,
            mods: Vec::new(),
            connect: cx.new(|cx| connect::Connect::new(hub.clone(), own, beacon, cx)),
            shared: cx.new(|cx| shared_mods::SharedMods::new(hub, texts, cx)),
            brought: Vec::new(),
            gathered: Vec::new(),
            called: Default::default(),
            update: Default::default(),
            restarting: Default::default(),
            left,
            _asks: None,
            _mods_watch: None,
            _mods_loading: None,
            _handed: None,
            _quit: cx.on_app_quit({
                let host = host.clone();
                move |this, cx| {
                    host.want(false);
                    if this._keeping_drafts.take().is_some() {
                        this.save_state(cx);
                    }
                    async {}
                }
            }),
            host,
            claimed: HashSet::new(),
            keeper: None,
            awaits_keeper: false,
            behind: HashMap::new(),
            kept: HashSet::new(),
            terminals: HashMap::new(),
            unnamed: HashMap::new(),
            tabs: HashMap::new(),
            on_table,
            talks: HashMap::new(),
            asleep: HashMap::new(),
            call: None,
            without_tab: HashMap::new(),
            held: HashMap::new(),
            links: HashMap::new(),
            reviews: HashMap::new(),
            records: HashMap::new(),
            proposals: HashMap::new(),
            plans: HashMap::new(),
            first_words: HashMap::new(),
            screens: Default::default(),
            scopes: Vec::new(),
            _closing: windows::follow_closing(cx),
            language: None,
            grouping: Default::default(),
            _tasks: [
                on_mail(indexed, cx, |this, mut updates, cx| {
                    this.index = updates.pop_back().unwrap_or_default();
                    this.leave_out_deleted();
                    this.keep_names(cx);
                    this.leave_archive_to_codex(cx);
                    this.know_copies();
                    this.remember_jobs();
                    if let Some(problem) = this.index.problem.clone() {
                        this.fail(format!("Session history: {problem}"), cx);
                    }
                    this.publish(cx);
                    this.show_on_discord(cx);
                    cx.notify();
                    this.meet_linked(cx);
                    this.meet_started(cx);
                    this.begin_resuming(cx);
                }),
                on_mail(watched, cx, |this, mut updates, cx| {
                    let mut next = updates.pop_back().unwrap_or_default();
                    let inside = this.live.sessions.iter();
                    let inside = inside.filter(|session| session.wsl.is_some());
                    next.sessions.extend(inside.cloned());
                    this.hear(next, cx);
                }),
            ],
        };
        this.pipe(cx);
        this.show_on_discord(cx);
        this.watch_mods(cx);
        this.watch_releases(cx);
        this.watch_for_rest(cx);
        this.follow_jobs(cx);
        this.follow_wsl(cx);
        this.bring_notes(cx);
        this.clear_gone(cx);
        let data = this.paths.data.clone();
        cx.background_spawn(async move {
            composer::forget_pictures(&data);
            session::forget_printed(&data);
            crate::ask::forget_briefs(&data);
        })
        .detach();
        this
    }

    fn hear(&mut self, mut next: Live, cx: &mut Context<Self>) {
        self.keep_what_is_on(&mut next);
        self.unnamed.retain(|_, tab| {
            tab.upgrade()
                .is_some_and(|tab| tab.read(cx).is_still_unnamed(cx))
        });
        let mut known = HashSet::new();
        next.sessions.retain(|session| {
            !self.unnamed.contains_key(&session.id) && known.insert(session.id.clone())
        });
        let mut inside = next.sessions.iter_mut().filter(|s| s.wsl.is_some());
        if let Some(first) = inside.next() {
            let front = system::front_title();
            for session in std::iter::once(first).chain(inside) {
                session.show_in(&front, next.quiet_until_ms.is_some());
            }
        }
        self.leave_out_sleepers(&mut next);
        self.leave_out_what_went_on(&mut next, cx);
        self.show_links(&mut next);
        self.show_names(&mut next);
        live::sort(&mut next.sessions);
        let turns = |live: &Live| {
            live.sessions
                .iter()
                .map(|s| (s.id.clone(), s.activity == Activity::Working))
                .collect::<std::collections::BTreeSet<_>>()
        };
        if turns(&next) != turns(&self.live) {
            self.indexer.refresh();
        }
        self.note_let_go(&next, cx);
        self.live = next;
        self.follow_standings(cx);
        self.without_tab
            .retain(|_, view| view.read(cx).is_running(cx));
        self.follow_called(cx);
        self.follow_resumed(cx);
        self.note_work(cx);
        self.type_held(cx);
        self.publish(cx);
        self.show_on_discord(cx);
        cx.notify();
    }

    fn meet_started(&mut self, cx: &mut Context<Self>) {
        let hub = cx.entity();
        cx.defer(move |cx| {
            hub.update(cx, |this, cx| {
                let started = this
                    .live
                    .sessions
                    .iter()
                    .filter(|session| !session.headless && !this.met.contains(&session.id))
                    .filter_map(|session| this.session(&session.id))
                    .filter(|record| record.tally.started_ms > Some(this.opened_ms))
                    .map(|record| record.id.clone())
                    .collect::<Vec<_>>();
                for id in started {
                    let known = this.claimed.contains(&id) || this.job(&id).is_some();
                    if this.settings.open_started && !known {
                        cx.emit(HubEvent::Started(id.clone()));
                    }
                    this.met.insert(id);
                }
            });
        });
    }

    pub fn choose_start(&mut self, start: Start, cx: &mut Context<Self>) {
        if let Err(problem) = autostart::set(&self.paths.beacon, start) {
            self.fail(problem, cx);
        }
        self.starts = autostart::now(&self.paths.beacon);
        cx.notify();
    }

    fn hear_from_wsl(&mut self, agents: wsl::Agents, cx: &mut Context<Self>) {
        let baseline = self.in_wsl.is_none();
        let mut inside = live::follow_in_wsl(&self.live.sessions, &agents.sessions, baseline);
        for session in &mut inside {
            if let Some(record) = self.session(&session.id) {
                session.title.clone_from(&record.title);
            }
        }
        let mut next = self.live.clone();
        next.sessions.retain(|session| session.wsl.is_none());
        next.sessions.extend(inside);
        self.in_wsl = Some(agents);
        let outside = |job: &Job| wsl::split(&job.cwd).is_none();
        self.use_jobs(
            self.jobs
                .iter()
                .filter(|job| outside(job))
                .cloned()
                .collect(),
        );
        self.hear(next, cx);
    }

    fn follow_wsl(&mut self, cx: &mut Context<Self>) {
        let wsl::Watched { changes, agents } = wsl::watch(self.paths.data.join("wsl"));
        on_mail(agents, cx, |this, mut agents, cx| {
            this.hear_from_wsl(agents.pop_back().unwrap_or_default(), cx);
        })
        .detach();
        on_mail(changes, cx, |this, _, cx| {
            this.indexer.refresh_in_wsl();
            cx.notify();
        })
        .detach();
    }

    pub fn publish(&self, cx: &App) {
        if let Some(remote) = self.remote.as_ref().filter(|remote| remote.watched()) {
            remote.publish(&self.snapshot(cx));
        }
    }

    fn answer(&mut self, ask: Ask, cx: &mut Context<Self>) -> Result<(), String> {
        let (ask, text, quiet, later) = match ask {
            Ask::With {
                ask,
                text,
                quiet,
                held,
            } => (*ask, text, quiet, held),
            ask => (ask, None, false, Default::default()),
        };
        let open = match ask {
            Ask::Look => {
                self.publish(cx);
                cx.notify();
                return Ok(());
            }
            Ask::Say { id, text, held } => {
                if self.say_to(&id, text, cx)? {
                    let _ = held.set(());
                }
                return Ok(());
            }
            Ask::Interrupt { id } => return self.interrupt(&id, cx),
            Ask::With { .. } => return Err("unknown request".to_owned()),
            Ask::Open { id, resume } => {
                if self.session(&id).is_none() && self.live_session(&id).is_none() {
                    return Err("Session not found".to_owned());
                }
                if let Some(text) = text
                    && self.continue_with(&id, text, cx)?
                {
                    let _ = later.set(());
                }
                if resume {
                    Open::Resume(id)
                } else {
                    Open::Session(id)
                }
            }
            Ask::Start { agent, folder } => match text {
                Some(text) => {
                    self.can_be_told(agent, Some(&folder))?;
                    Open::Ask {
                        agent,
                        cwd: folder,
                        prompt: saying::as_a_prompt(text),
                        picks: Default::default(),
                    }
                }
                None => Open::NewSession {
                    agent,
                    cwd: folder,
                    account: None,
                },
            },
        };
        if quiet {
            cx.emit(HubEvent::OpenQuietly(open));
        } else {
            cx.emit(HubEvent::Raise);
            self.open(open, cx);
        }
        Ok(())
    }

    pub fn open(&mut self, open: Open, cx: &mut Context<Self>) {
        match open {
            Open::Web(url) if crate::browsers::is_web(&url) => {
                match crate::strata::path_in(&url, &self.settings.strata_url)
                    .filter(|_| self.on("strata"))
                {
                    Some(page) => cx.emit(HubEvent::Open(Open::StrataPage(page.to_owned()))),
                    None => {
                        let links = self.settings.links_in.clone();
                        self.open_in(&links, &url, cx);
                    }
                }
            }
            Open::Web(url) => self.open_outside(&url, cx),
            open => cx.emit(HubEvent::Open(open)),
        }
    }

    pub fn say(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        cx.emit(HubEvent::Said(text.into(), false));
    }

    pub fn fail(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        cx.emit(HubEvent::Said(text.into(), true));
    }

    pub fn tell_beacon(&mut self, request: Request, cx: &mut Context<Self>) {
        let home = self.paths.beacon.clone();
        self.in_background(move || beacon::ask(&home, &request).map(drop), cx);
    }

    pub fn saw(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(job) = self.job(id)
            && self.job_activity(job) == Activity::Finished
        {
            let seen = (id.to_owned(), job.updated_ms);
            self.state.seen_jobs.extend([seen]);
            self.save_state(cx);
            cx.notify();
        }
        self.saw_link(id);
        let live = &mut self.live;
        let mut sessions = live.sessions.iter_mut().chain(&mut live.hidden);
        let session = sessions.find(|session| session.id == id);
        let Some(session) = session.filter(|session| session.activity == Activity::Finished) else {
            return;
        };
        let beacon = session.beacon.as_ref().map(|beacon| beacon.key.clone());
        if beacon.is_none() && session.wsl.is_none() && session.lattice.is_none() {
            return;
        }
        session.activity = Activity::Idle;
        if let Some(here) = &mut session.lattice {
            here.needs = None;
        }
        if let Some(inside) = &mut session.wsl {
            inside.needs = None;
        }
        if let Some(session_id) = beacon {
            self.tell_beacon(Request::Acknowledge { session_id }, cx);
        }
        cx.notify();
    }

    pub fn is_asking_claude(&self) -> bool {
        self._asking_claude.is_some()
    }

    pub fn ask_claude(&mut self, older_than_ms: u64, cx: &mut Context<Self>) {
        let now = now_ms();
        if cfg!(test)
            || self.is_asking_claude()
            || now.saturating_sub(self.asked_claude_ms) < older_than_ms
            || !self.on("usage")
            || !self.on(Agent::Claude.key())
        {
            return;
        }
        let known = self.index.limits.iter().chain(&self.claude_limits);
        let known = known.chain(&self.live.limits).collect::<Vec<_>>();
        let places = [None]
            .into_iter()
            .chain(
                wsl::distros()
                    .into_iter()
                    .filter(|distro| distro.running)
                    .map(|distro| Some(distro.name)),
            )
            .filter(|place| {
                self.index.sessions.iter().any(|session| {
                    let inside = wsl::split(&session.transcript).map(|(name, _)| name);
                    session.agent == Agent::Claude && inside == *place
                })
            })
            .filter(|place| {
                !known.iter().any(|limits| {
                    limits.agent == Agent::Claude
                        && limits.account == *place
                        && now.saturating_sub(limits.at_ms) < older_than_ms
                })
            })
            .collect::<Vec<_>>();
        if places.is_empty() {
            return;
        }
        self.asked_claude_ms = now;
        let home = self.paths.home.clone();
        let asking = cx.background_spawn(async move {
            std::thread::scope(|scope| {
                places
                    .into_iter()
                    .map(|place| scope.spawn(|| limits::ask_claude(place, &home, now_ms())))
                    .collect::<Vec<_>>()
                    .into_iter()
                    .filter_map(|asked| asked.join().ok()?)
                    .collect::<Vec<_>>()
            })
        });
        self._asking_claude = Some(after(asking, cx, move |this, answers, cx| {
            this._asking_claude = None;
            if answers.is_empty() && older_than_ms == 0 {
                this.fail("Claude Code didn't report your remaining plan limits", cx);
            }
            this.claude_limits
                .retain(|old| answers.iter().all(|new| new.account != old.account));
            this.claude_limits.extend(answers);
            cx.notify();
        }));
        cx.notify();
    }

    pub fn ask_for_limits(&mut self, older_than_ms: u64, cx: &mut Context<Self>) {
        self.ask_claude(older_than_ms, cx);
        let now = now_ms();
        let known = self.state.antigravity_limits.as_ref();
        let last = known.map_or(0, |(at, _)| *at).max(self.asked_for_limits_ms);
        let used = |session: &SessionRecord| session.agent == Agent::Antigravity;
        if now.saturating_sub(last) < older_than_ms
            || !self.on("usage")
            || !self.on(Agent::Antigravity.key())
            || !self.index.sessions.iter().any(used)
        {
            return;
        }
        self.asked_for_limits_ms = now;
        let home = self.paths.home.clone();
        let asking = cx.background_spawn(async move { limits::antigravity(&home, now_ms()) });
        after(asking, cx, |this, limits, cx| {
            if let Some(limits) = limits {
                this.state.antigravity_limits = Some((limits.at_ms, limits.windows));
                this.save_state(cx);
                cx.notify();
            }
        })
        .detach();
    }

    pub fn read_history(&mut self, cx: &mut Context<Self>) {
        let home = self.paths.beacon.clone();
        let reading = cx.background_spawn(async move {
            beacon::ask(&home, &Request::History { limit: usize::MAX })
        });
        after(reading, cx, |this, read, cx| {
            if let Some(history) = read.ok().and_then(|reply| reply.history)
                && history != this.history
            {
                this.history = history;
                cx.notify();
            }
        })
        .detach();
    }

    pub fn keep_alerts(&mut self, entries: Vec<Entry>, cx: &mut Context<Self>) {
        if !entries.is_empty() {
            let kept = self.log.add(entries);
            self.told(kept, cx);
        }
    }

    pub fn alerts(&self, sight: Sight) -> Vec<Entry> {
        let sight = sight.of(Shared::RecentAlerts);
        let calls = |entry: &&Entry| {
            let session = entry.session.as_deref();
            session.is_none_or(|id| sight.calls(id, self.cwd_of(id)))
        };
        self.log.entries.iter().filter(calls).cloned().collect()
    }

    pub fn clear_alerts(&mut self, gone: &[Entry], cx: &mut Context<Self>) {
        let cleared = self.log.clear(gone);
        self.told(cleared, cx);
    }

    fn told(&mut self, saved: io::Result<()>, cx: &mut Context<Self>) {
        if let Err(error) = saved {
            self.fail(format!("Couldn't save recent alerts: {error}"), cx);
        }
        cx.notify();
    }

    pub fn show_window(&mut self, session: String, cx: &mut Context<Self>) {
        let home = self.paths.beacon.clone();
        self.in_background(move || beacon::show_window(&home, &session, None), cx);
    }

    pub fn message(
        &self,
        session: &InBeacon,
        path: PromptPath,
        text: String,
        cx: &App,
    ) -> Task<Result<Option<&'static str>, String>> {
        let (home, key) = (self.paths.beacon.clone(), session.key.clone());
        if path == PromptPath::CopyAndJump {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        }
        cx.background_spawn(async move {
            prompts::check_text(&text)?;
            match path {
                PromptPath::AtTurnEnd | PromptPath::Wake => beacon::ask(
                    &home,
                    &Request::QueuePrompt {
                        session_id: key,
                        text,
                    },
                )
                .map(|_| None),
                PromptPath::Prefill => beacon::show_window(&home, &key, Some(&text)).map(|()| None),
                PromptPath::CopyAndJump => beacon::show_window(&home, &key, None)
                    .map(|()| Some("Copied. Paste it in the session's window")),
            }
        })
    }

    pub fn in_background(
        &mut self,
        work: impl FnOnce() -> Result<(), String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let working = cx.background_spawn(async move { work() });
        after(working, cx, |this, worked, cx| {
            if let Err(problem) = worked {
                this.fail(problem, cx);
            }
        })
        .detach();
    }

    pub fn save_state(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = settings::save(&self.paths.state, &self.state) {
            self.fail(format!("Couldn't save window state: {error}"), cx);
        }
    }

    fn note_unsaved(&mut self, file: EntityId, is_unsaved: bool, cx: &mut Context<Self>) {
        let had_some = !self.unsaved.is_empty();
        if is_unsaved {
            self.unsaved.insert(file);
        } else {
            self.unsaved.remove(&file);
        }
        if had_some == self.unsaved.is_empty() {
            cx.notify();
        }
    }

    fn has_unsaved_files(&self) -> bool {
        self.settings.editor.save_before_claude && !self.unsaved.is_empty()
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        self.screens.leaving = true;
        if self._keeping_drafts.take().is_some() {
            self.save_state(cx);
        }
    }

    fn keep_draft(&mut self, id: &str, text: String, cx: &mut Context<Self>) {
        let known = self.state.drafts.get(id).map_or("", String::as_str);
        if known == text {
            return;
        }
        if text.trim().is_empty() {
            self.state.drafts.remove(id);
        } else {
            self.state.drafts.insert(id.to_owned(), text);
        }
        self.drafts_changed(cx);
    }

    fn keep_draft_pictures(&mut self, id: &str, pictures: Vec<PathBuf>, cx: &mut Context<Self>) {
        let known = self.state.draft_pictures.get(id);
        if known.map_or(&[][..], Vec::as_slice) == pictures {
            return;
        }
        if pictures.is_empty() {
            self.state.draft_pictures.remove(id);
        } else {
            self.state.draft_pictures.insert(id.to_owned(), pictures);
        }
        self.drafts_changed(cx);
    }

    fn keep_commit_message(&mut self, root: &Path, text: &str, cx: &mut Context<Self>) {
        let messages = &mut self.state.commit_messages;
        let known = messages.get(root).map_or("", String::as_str);
        if known == text {
            return;
        }
        if text.trim().is_empty() {
            messages.remove(root);
        } else {
            messages.insert(root.to_owned(), text.to_owned());
        }
        self.drafts_changed(cx);
        cx.emit(HubEvent::MessageKept(root.to_owned()));
    }

    fn carry_out(
        &mut self,
        done: &'static str,
        working: Task<Result<(), String>>,
        used: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        then: impl FnOnce(bool, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        after(working, cx, move |this, worked, cx| {
            let is_done = worked.is_ok();
            match worked {
                Ok(()) => {
                    used(this, cx);
                    this.say(done, cx);
                }
                Err(problem) => this.fail(problem, cx),
            }
            cx.defer(move |cx| then(is_done, cx));
        })
        .detach();
    }

    fn drafts_changed(&mut self, cx: &mut Context<Self>) {
        self.keep_held();
        if self.screens.leaving {
            return self.save_state(cx);
        }
        let rests = cx.background_executor().timer(DRAFT_RESTS);
        self._keeping_drafts = Some(after(rests, cx, |this, (), cx| this.save_state(cx)));
    }

    pub fn change_settings(&mut self, change: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        self.reread_settings(cx);
        if self.settings_mistaken {
            match settings::set_aside(&self.paths.settings) {
                Ok(aside) => self.say(
                    format!("Invalid settings file moved to {}", aside.display()),
                    cx,
                ),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    return self.fail(
                        format!("Settings unchanged. Couldn't keep old settings file: {error}"),
                        cx,
                    );
                }
            }
            self.settings_mistaken = false;
        }
        let mut next = self.settings.clone();
        change(&mut next);
        next.editor.autosave_moved = true;
        if let Err(error) = settings::save(&self.paths.settings, &next) {
            self.fail(format!("Couldn't save settings: {error}"), cx);
        }
        self.settings_read = Stamp::at(&self.paths.settings);
        self.use_settings(next, cx);
    }

    pub fn reread_settings(&mut self, cx: &mut Context<Self>) {
        let found = Stamp::at(&self.paths.settings);
        if found.is_none() || found == self.settings_read {
            return;
        }
        self.settings_read = found;
        let read = settings::load::<Settings>(&self.paths.settings).map(|mut next| {
            let editor = &next.editor;
            if editor.autosave == Autosave::Off && !editor.autosave_moved {
                match settings::settle_autosave(&self.paths.settings, &mut next, false) {
                    Ok(()) => self.settings_read = Stamp::at(&self.paths.settings),
                    Err(error) => eprintln!("Settings file left as it is: {error}"),
                }
            }
            next
        });
        self.settings_mistaken = read.is_err();
        match read {
            Ok(next) if next != self.settings => self.use_settings(next, cx),
            Ok(_) => {}
            Err(error) => self.fail(
                format!("Settings unchanged. Fix the error in the settings file: {error}"),
                cx,
            ),
        }
    }

    pub fn open_settings_file(&mut self, cx: &mut Context<Self>) {
        self.reread_settings(cx);
        if !self.settings_mistaken {
            self.change_settings(|_| {}, cx);
        }
        self.open(Open::File(self.paths.settings.clone()), cx);
    }

    fn use_settings(&mut self, next: Settings, cx: &mut Context<Self>) {
        let chosen = (next.theme, next.appearance);
        if chosen != (self.settings.theme, self.settings.appearance) {
            theme::set(chosen, cx);
        }
        self.settings = next;
        git::guard::trust(&self.settings.language.trusted);
        self.gather_scopes(cx);
        self.apply_custom(cx);
        self.note_work(cx);
        cx.emit(HubEvent::SettingsChanged);
        cx.emit(HubEvent::Customised);
        cx.notify();
    }

    pub fn used_file(&mut self, path: &Path, cx: &mut Context<Self>) {
        let used = &mut self.state.recent_files;
        if used.first().is_none_or(|first| first != path) {
            used.retain(|known| known != path);
            used.insert(0, path.to_owned());
            used.truncate(FILES_KEPT);
            self.save_state(cx);
        }
    }

    pub fn used_command(&mut self, name: String, cx: &mut Context<Self>) {
        let used = &mut self.state.recent_commands;
        used.retain(|known| *known != name);
        used.insert(0, name);
        used.truncate(COMMANDS_KEPT);
        self.save_state(cx);
    }

    pub fn used_folder(&mut self, folder: &Path, cx: &mut Context<Self>) {
        let used = &mut self.state.folders_used;
        if used.first().is_none_or(|first| first != folder) {
            used.retain(|known| known != folder);
            used.insert(0, folder.to_owned());
            used.truncate(FOLDERS_KEPT);
            self.save_state(cx);
        }
    }

    pub fn set_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        cx.emit(HubEvent::Folder(folder));
    }

    pub fn session(&self, id: &str) -> Option<&SessionRecord> {
        self.index.sessions.iter().find(|session| session.id == id)
    }

    pub fn live_session(&self, id: &str) -> Option<&LiveSession> {
        self.live.sessions.iter().find(|session| session.id == id)
    }

    pub fn cwd_of(&self, id: &str) -> Option<&Path> {
        self.session(id)
            .and_then(|session| session.cwd.as_deref())
            .or_else(|| {
                let live = self.live.sessions.iter().chain(&self.live.hidden);
                live.filter(|session| session.id == id)
                    .find_map(|session| session.cwd.as_deref())
            })
            .or_else(|| self.job(id).map(|job| job.cwd.as_path()))
    }

    pub fn limits(&self) -> Vec<Limits> {
        if !self.on("usage") {
            return Vec::new();
        }
        let asked = self.claude_limits.iter();
        let asked = asked.filter(|_| self.on(Agent::Claude.key()));
        let mut limits = limits::one_for_each_plan(self.index.limits.iter().chain(asked).cloned());
        if let Some(fresh) = &self.live.limits {
            match limits
                .iter_mut()
                .find(|known| known.agent == fresh.agent && known.account.is_none())
            {
                Some(known) if known.at_ms >= fresh.at_ms => {}
                Some(known) => {
                    let of_one_model = known
                        .windows
                        .iter()
                        .filter(|window| window.scope.is_some())
                        .cloned()
                        .collect::<Vec<_>>();
                    let (owner, spend) = (known.owner.take(), known.spend.take());
                    *known = Limits {
                        owner,
                        spend,
                        ..fresh.clone()
                    };
                    known.windows.extend(of_one_model);
                }
                None => limits.insert(0, fresh.clone()),
            }
        }
        if let Some((at_ms, windows)) = &self.state.antigravity_limits
            && self.on(Agent::Antigravity.key())
        {
            limits.push(Limits {
                agent: Agent::Antigravity,
                account: None,
                owner: None,
                at_ms: *at_ms,
                windows: windows.clone(),
                spend: None,
            });
        }
        limits
    }

    pub fn folders(&self) -> Vec<PathBuf> {
        let shares = wsl::folders();
        let mut folders = Vec::new();
        let mut add = |folder: &PathBuf, most: usize| {
            if folders.len() < most && !folders.contains(folder) {
                folders.push(folder.clone());
            }
        };
        let used = self.state.folders_used.iter();
        let used = used.filter(|folder| wsl::is_dir(folder));
        for folder in used.chain(&self.state.folder).chain(&self.settings.folders) {
            add(folder, usize::MAX);
        }
        for folder in &self.index.folders {
            add(folder, FOLDERS_KEPT.saturating_sub(shares.len()));
        }
        for share in &shares {
            add(share, usize::MAX);
        }
        folders
    }

    pub fn short(&self, path: &Path) -> String {
        crate::files::short(path, &self.paths.home)
    }

    pub fn beside(&self, path: &Path) -> String {
        path.parent()
            .map(|parent| self.short(parent))
            .unwrap_or_default()
    }

    pub fn sessions_at_hand(&self) -> Vec<&SessionRecord> {
        let read = self.reviews.iter().filter(|(_, tab)| tab.is_upgradable());
        let open = self.tabs.iter().chain(&self.talks);
        let open = open.filter(|(_, tab)| tab.is_upgradable());
        let live = self.live.sessions.iter().map(|live| &live.id);
        let ids = read
            .map(|(id, _)| id)
            .chain(open.map(|(id, _)| id))
            .chain(live)
            .collect::<HashSet<_>>();
        let sessions = self.index.sessions.iter();
        sessions
            .filter(|session| ids.contains(&session.id))
            .collect()
    }

    pub fn record_of(&mut self, id: &str) -> Arc<Mutex<Record>> {
        self.records.retain(|_, record| record.strong_count() > 0);
        let held = self.records.get(id).and_then(Weak::upgrade);
        held.unwrap_or_else(|| {
            let record = Arc::default();
            self.records.insert(id.to_owned(), Arc::downgrade(&record));
            record
        })
    }

    pub fn proposal_of(
        &mut self,
        request: &PendingDecision,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Proposal>> {
        self.proposals
            .retain(|_, proposal| proposal.upgrade().is_some());
        if let Some(known) = self.proposals.get(&request.id) {
            return known.upgrade();
        }
        let call = (request.tool_name.as_str(), &request.tool_input);
        let changes = proposal::claude(call.0, call.1);
        if changes.is_empty() {
            return None;
        }
        let folder = request.cwd.as_deref().map(PathBuf::from);
        let made = cx.new(|_| Proposal::new(Agent::Claude, call, changes, folder));
        self.proposals.insert(request.id, made.downgrade());
        Some(made)
    }

    pub fn proposed_plan(
        &mut self,
        request: &PendingDecision,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Plan>> {
        self.plans.retain(|_, plan| plan.upgrade().is_some());
        if request.kind != PermissionKind::Plan {
            return None;
        }
        if let Some(known) = self.plans.get(&request.id) {
            return known.upgrade();
        }
        let text = redact(request.plan.as_deref().unwrap_or_default());
        let folder = request.cwd.as_deref().map(PathBuf::from);
        let made = cx.new(|_| Plan::asked(text, Agent::Claude, folder));
        self.plans.insert(request.id, made.downgrade());
        Some(made)
    }

    pub fn allowing(&self, request: u64, cx: &mut Context<Self>) -> Result<Decision, &'static str> {
        let known = self.proposals.get(&request).and_then(WeakEntity::upgrade);
        known.map_or(Ok(Decision::Allow), |proposal| {
            proposal.update(cx, Proposal::allowed)
        })
    }

    pub fn changed_files_of(&mut self, id: &str, problem: Option<String>, cx: &mut Context<Self>) {
        if let Some(problem) = problem {
            self.fail(problem, cx);
        }
        cx.emit(HubEvent::Reviewed(id.to_owned()));
    }

    pub fn keep_changes(&mut self, id: &str, keep: impl FnOnce(&mut Kept), cx: &mut Context<Self>) {
        let mut kept = std::mem::take(&mut self.state.kept);
        keep(kept.entry(id.to_owned()).or_default());
        kept.retain(|id, _| self.session(id).is_some());
        self.state.kept = kept;
        self.save_state(cx);
        cx.emit(HubEvent::Reviewed(id.to_owned()));
    }

    pub fn toggle_pinned(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.state.pinned.remove(id) {
            self.state.pinned.insert(id.to_owned());
        }
        self.save_state(cx);
        cx.notify();
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn ago(then_ms: u64) -> String {
    let seconds = now_ms().saturating_sub(then_ms) / 1_000;
    match seconds {
        0..60 => "now".to_owned(),
        60..3_600 => format!("{}m", seconds / 60),
        3_600..86_400 => format!("{}h", seconds / 3_600),
        86_400..2_592_000 => format!("{}d", seconds / 86_400),
        2_592_000..31_536_000 => format!("{}mo", seconds / 2_592_000),
        _ => format!("{}y", seconds / 31_536_000),
    }
}

pub fn until(then_ms: u64) -> String {
    let minutes = then_ms.saturating_sub(now_ms()) / 60_000;
    match minutes {
        0..60 => format!("{minutes}m"),
        60..1_440 => format!("{}h {}m", minutes / 60, minutes % 60),
        _ => format!("{}d {}h", minutes / 1_440, minutes % 1_440 / 60),
    }
}

pub fn tokens(count: u64) -> String {
    match count {
        0..1_000 => count.to_string(),
        1_000..1_000_000 => format!("{:.1}K", count as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1}M", count as f64 / 1e6),
        _ => format!("{:.2}B", count as f64 / 1e9),
    }
}

pub fn icon(name: IconName, size: f32) -> Icon {
    Icon::new(name).size(px(size)).flex_shrink_0()
}

pub fn agent_icon(agent: Option<Agent>, size: f32) -> Icon {
    icon(agent.map_or(IconName::Bot, Agent::icon), size)
}

pub fn tool(id: impl Into<ElementId>, name: IconName, tip: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .xsmall()
        .icon(icon(name, 14.))
        .tooltip(tip)
        .accessibility_label(tip)
}

pub fn segments<T: Copy + PartialEq + 'static>(
    options: &[(&'static str, T)],
    now: T,
    cx: &App,
    pick: impl Fn(T, &mut App) + Clone + 'static,
) -> Div {
    let ink = ink(cx);
    let Some((first, _)) = options.first() else {
        return div();
    };
    div().child(
        div().id(*first).child(Segments {
            chosen: options.iter().position(|(_, option)| *option == now),
            options: options
                .iter()
                .map(|&(label, option)| {
                    let (on, pick) = (option == now, pick.clone());
                    div()
                        .id(label)
                        .pressable(label, ink)
                        .role(Role::RadioButton)
                        .aria_selected(on)
                        .h(px(26.))
                        .px_3()
                        .flex()
                        .items_center()
                        .rounded(corner(6.))
                        .text_size(px(12.5))
                        .text_color(if on { ink.text } else { ink.muted })
                        .child(label)
                        .on_click(move |_, _, cx| pick(option, cx))
                })
                .collect(),
        }),
    )
}

#[derive(IntoElement)]
struct Segments {
    chosen: Option<usize>,
    options: Vec<Stateful<Div>>,
}

impl RenderOnce for Segments {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ink = ink(cx);
        let places = window.use_keyed_state("places", cx, |_, _| Vec::<(Pixels, Pixels)>::new());
        let chosen = self.chosen;
        let place = chosen.and_then(|at| places.read(cx).get(at).copied());
        let thumb = place.map(|(left, width)| {
            div()
                .absolute()
                .top(px(2.))
                .bottom(px(2.))
                .left(motion::glide("thumb-x", left.into(), true, window, cx))
                .w(motion::glide("thumb-w", width.into(), true, window, cx))
                .rounded(corner(6.))
                .bg(ink.outline_strong)
        });
        h_flex()
            .relative()
            .p(px(2.))
            .rounded(corner(8.))
            .bg(ink.raised)
            .children(thumb)
            .child(
                h_flex()
                    .gap(px(2.))
                    .children(self.options.into_iter().enumerate().map(|(at, option)| {
                        option.when(place.is_none() && chosen == Some(at), |option| {
                            option.bg(ink.outline_strong)
                        })
                    }))
                    .on_children_prepainted(move |options, _, cx| {
                        let Some(first) = options.first() else {
                            return;
                        };
                        let start = first.left() - px(2.);
                        let now = options
                            .iter()
                            .map(|option| (option.left() - start, option.size.width))
                            .collect::<Vec<_>>();
                        if *places.read(cx) != now {
                            places.update(cx, |places, cx| {
                                *places = now;
                                cx.notify();
                            });
                        }
                    }),
            )
    }
}

#[derive(IntoElement)]
pub struct Setting {
    name: &'static str,
    about: Option<SharedString>,
    is_below: bool,
    controls: Div,
}

impl Setting {
    pub fn about(mut self, about: impl Into<SharedString>) -> Self {
        self.about = Some(about.into());
        self
    }

    pub fn below(mut self) -> Self {
        self.is_below = true;
        self
    }
}

impl ParentElement for Setting {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.controls.extend(elements);
    }
}

impl RenderOnce for Setting {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let wanted = wanted::setting(self.name, cx);
        settings_row(cx)
            .id(self.name)
            .child(
                v_flex()
                    .flex_1()
                    .min_w(px(200.))
                    .gap_0p5()
                    .child(self.name)
                    .children(
                        self.about
                            .filter(|about| !about.is_empty())
                            .map(|about| parts::quiet(12., about, cx)),
                    ),
            )
            .child(if self.is_below {
                self.controls.w_full()
            } else {
                self.controls.max_w_full()
            })
            .when(!wanted, |row| row.hidden())
    }
}

pub fn setting(name: &'static str) -> Setting {
    Setting {
        name,
        about: None,
        is_below: false,
        controls: h_flex().gap_3(),
    }
}

pub fn settings_row(cx: &App) -> Div {
    h_flex()
        .flex_wrap()
        .min_h(px(46.))
        .py(px(7.))
        .gap_x_6()
        .gap_y_2()
        .border_t_1()
        .border_color(ink(cx).outline)
        .text_size(px(13.))
}

pub fn settings_section(title: &'static str, cx: &App) -> Div {
    v_flex()
        .debug_selector(|| title.to_owned())
        .when(!wanted::section(title, cx), |section| section.hidden())
        .child(div().pb_2().text_size(px(14.)).font_semibold().child(title))
}

pub fn heading(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(px(11.5))
        .font_semibold()
        .text_color(ink(cx).muted)
        .child(text.into())
}

pub fn panel_header(title: impl Into<SharedString>, tools: impl IntoElement, _: &App) -> Div {
    h_flex()
        .h(px(40.))
        .flex_shrink_0()
        .pl_3()
        .pr_2()
        .justify_between()
        .child(
            div()
                .font_family(DISPLAY_FONT)
                .text_size(px(14.))
                .font_semibold()
                .child(title.into()),
        )
        .child(tools)
}

pub fn empty(
    name: IconName,
    title: impl Into<SharedString>,
    text: impl Into<SharedString>,
    action: Option<AnyElement>,
    cx: &App,
) -> Div {
    let ink = ink(cx);
    v_flex()
        .size_full()
        .p_6()
        .gap_2()
        .items_center()
        .justify_center()
        .text_center()
        .child(icon(name, 22.).text_color(ink.muted))
        .child(div().font_semibold().text_size(px(13.)).child(title.into()))
        .child(
            div()
                .max_w(px(320.))
                .text_size(px(12.))
                .text_color(ink.muted)
                .child(text.into()),
        )
        .when_some(action, |this, action| {
            this.child(div().pt_2().child(action))
        })
}

pub fn meter(used_percent: f64, cx: &App) -> Div {
    let ink = ink(cx);
    let share = (used_percent / 100.).clamp(0., 1.) as f32;
    div()
        .h(px(4.))
        .rounded_full()
        .bg(ink.outline_strong)
        .child(motion::filling(
            div().h_full().rounded_full().bg(match share {
                0.9.. => ink.danger,
                0.75.. => ink.warning,
                _ => ink.text,
            }),
            share,
        ))
}

pub fn row(id: impl Into<ElementId>, selected: bool, cx: &App) -> Stateful<Div> {
    let ink = ink(cx);
    h_flex()
        .id(id)
        .relative()
        .w_full()
        .px_3()
        .gap_2()
        .when(selected, |this| {
            this.bg(ink.soft).child(
                div()
                    .absolute()
                    .left_0()
                    .top_1()
                    .bottom_1()
                    .w(px(3.))
                    .rounded_r(px(2.))
                    .bg(ink.mark),
            )
        })
        .when(!selected, |this| this.hover(|style| style.bg(ink.raised)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn counts_and_times_read_naturally() {
        assert_eq!(tokens(950), "950");
        assert_eq!(tokens(12_340), "12.3K");
        assert_eq!(tokens(4_560_000), "4.6M");
        assert_eq!(tokens(7_890_000_000), "7.89B");
        assert_eq!(ago(now_ms()), "now");
        assert_eq!(ago(now_ms() - 7_200_000), "2h");
        assert_eq!(until(now_ms() + 90 * 60_000 + 500), "1h 30m");
    }
}
