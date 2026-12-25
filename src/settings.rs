use crate::agents::limits::Window;
use crate::agents::options::Picks;
use crate::agents::review::Kept;
use crate::browsers::LinksIn;
use crate::custom::Custom;
use crate::debug::Breakpoint;
use crate::docks::Docks;
use crate::groups::Groups;
use crate::panes::Tree;
use serde::de::{DeserializeOwned, IntoDeserializer};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeName {
    Graphite,
    #[default]
    SoftGraphite,
    Fog,
    Lamplight,
    Moss,
    Dusk,
    Workbench,
    Patrol,
}

impl ThemeName {
    pub const ALL: [Self; 8] = [
        Self::Graphite,
        Self::SoftGraphite,
        Self::Fog,
        Self::Lamplight,
        Self::Moss,
        Self::Dusk,
        Self::Workbench,
        Self::Patrol,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShowPill {
    #[default]
    WhileWorking,
    WhenNeeded,
    Always,
    Never,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PillSize {
    Small,
    #[default]
    Medium,
    Large,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PillPlace {
    #[default]
    WhereDragged,
    TopLeft,
    Top,
    TopRight,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl PillPlace {
    pub const ON_SCREEN: [(&str, Self); 6] = [
        ("Top left", Self::TopLeft),
        ("Top", Self::Top),
        ("Top right", Self::TopRight),
        ("Bottom left", Self::BottomLeft),
        ("Bottom", Self::Bottom),
        ("Bottom right", Self::BottomRight),
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PillOpens {
    #[default]
    #[serde(alias = "while_working")]
    OnClick,
    OnHover,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Companions {
    #[default]
    Nobody,
    Characters,
    Bears,
    Pups,
    Cats,
    Mixed,
}

impl Companions {
    pub const CHOICES: [(&str, Self); 6] = [
        ("Nobody", Self::Nobody),
        ("The agents", Self::Characters),
        ("Bears", Self::Bears),
        ("Pups", Self::Pups),
        ("Cats", Self::Cats),
        ("All pets", Self::Mixed),
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertsFrom {
    #[default]
    NeedsYou,
    OnScreen,
    Everywhere,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TopStrip {
    #[default]
    Layouts,
    Workspaces,
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shared {
    Groups,
    RecentAlerts,
    Folders,
    Search,
    Table,
}

impl Shared {
    pub const ALL: [(&str, Self); 5] = [
        ("Groups", Self::Groups),
        ("Recent alerts", Self::RecentAlerts),
        ("Folder lists", Self::Folders),
        ("Tabs and sessions in search", Self::Search),
        ("Round table", Self::Table),
    ];

    pub fn feature(self) -> Option<&'static str> {
        match self {
            Self::Groups => Some("groups"),
            Self::RecentAlerts => Some("beacon"),
            Self::Table => Some("table"),
            Self::Folders | Self::Search => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceSettings {
    pub keep_apart: bool,
    #[serde(deserialize_with = "without_dev_suite")]
    pub shared: BTreeSet<Shared>,
    pub alerts: AlertsFrom,
    pub strip: TopStrip,
}

fn without_dev_suite<'de, D: Deserializer<'de>>(saved: D) -> Result<BTreeSet<Shared>, D::Error> {
    let mut parts = Vec::<String>::deserialize(saved)?;
    parts.retain(|part| part != "dev_suite");
    BTreeSet::deserialize(parts.into_deserializer())
}

impl Default for WorkspaceSettings {
    fn default() -> Self {
        Self {
            keep_apart: true,
            shared: BTreeSet::new(),
            alerts: AlertsFrom::NeedsYou,
            strip: TopStrip::Layouts,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Autosave {
    #[default]
    Off,
    AfterPause,
    OnLeave,
}

impl Autosave {
    pub const CHOICES: [(&str, Self); 3] = [
        ("Save by hand", Self::Off),
        ("Save after a pause", Self::AfterPause),
        ("Save when leaving the tab", Self::OnLeave),
    ];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiscordSettings {
    pub agents: bool,
    pub models: bool,
    pub title: bool,
    pub folder: bool,
    pub branch: bool,
    pub tokens: bool,
    pub time: bool,
    pub pictures: bool,
    pub link: bool,
    pub only_at_work: bool,
}

impl Default for DiscordSettings {
    fn default() -> Self {
        Self {
            agents: true,
            models: false,
            title: false,
            folder: false,
            branch: false,
            tokens: false,
            time: true,
            pictures: true,
            link: true,
            only_at_work: false,
        }
    }
}

type DiscordFlag = fn(&mut DiscordSettings) -> &mut bool;

impl DiscordSettings {
    pub const FLAGS: [(&str, DiscordFlag); 10] = [
        ("Which agents", |discord| &mut discord.agents),
        ("Models", |discord| &mut discord.models),
        ("Tokens today", |discord| &mut discord.tokens),
        ("Time", |discord| &mut discord.time),
        ("Pictures", |discord| &mut discord.pictures),
        ("Link to Lattice", |discord| &mut discord.link),
        ("Folder", |discord| &mut discord.folder),
        ("Branch", |discord| &mut discord.branch),
        ("Session title", |discord| &mut discord.title),
        ("Only while agents are at work", |discord| {
            &mut discord.only_at_work
        }),
    ];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSettings {
    pub text_size: f32,
    pub word_wrap: bool,
    pub whitespace: bool,
    pub indent_guides: bool,
    pub sticky_headers: bool,
    pub line_numbers: bool,
    pub auto_close: bool,
    pub autosave: Autosave,
    pub blame: bool,
    pub brackets: bool,
    pub minimap: bool,
}

type EditorFlag = fn(&mut EditorSettings) -> &mut bool;

impl EditorSettings {
    pub const FLAGS: [(&str, EditorFlag); 9] = [
        ("Word wrap", |editor| &mut editor.word_wrap),
        ("Whitespace", |editor| &mut editor.whitespace),
        ("Indent guides", |editor| &mut editor.indent_guides),
        ("Sticky headers", |editor| &mut editor.sticky_headers),
        ("Line numbers", |editor| &mut editor.line_numbers),
        ("Close brackets and quotes", |editor| &mut editor.auto_close),
        ("Coloured brackets", |editor| &mut editor.brackets),
        ("Who changed the line", |editor| &mut editor.blame),
        ("Minimap", |editor| &mut editor.minimap),
    ];

    pub fn text_size_by(&mut self, step: f32) {
        self.text_size = (self.text_size + step).clamp(8., 32.);
    }
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            text_size: 13.,
            word_wrap: false,
            whitespace: false,
            indent_guides: true,
            sticky_headers: true,
            line_numbers: true,
            auto_close: true,
            autosave: Autosave::Off,
            blame: false,
            brackets: true,
            minimap: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub appearance: Appearance,
    pub theme: ThemeName,
    pub terminal_font_size: f32,
    pub terminal_line_spacing: f32,
    pub terminal_history: usize,
    pub conversation_first: bool,
    pub live_view: bool,
    pub conversation_text_size: f32,
    pub conversation_line_spacing: f32,
    pub shell: Option<String>,
    pub folders: Vec<PathBuf>,
    pub home_page: String,
    pub strata_url: String,
    pub agent_args: BTreeMap<String, Vec<String>>,
    pub status_line: bool,
    pub open_started: bool,
    pub keep_closed: bool,
    pub companions: Companions,
    pub beacon_inside: bool,
    pub notify_needs_you: bool,
    pub notify_finished: bool,
    pub sounds: bool,
    pub pill: ShowPill,
    pub pill_size: PillSize,
    pub pill_opens: PillOpens,
    pub pill_place: PillPlace,
    pub shortcut: Option<String>,
    pub keep_running: bool,
    pub reuse_preview_tabs: bool,
    #[serde(default = "Custom::before_mods")]
    pub custom: Custom,
    pub links_in: LinksIn,
    pub suggest_from: BTreeSet<PathBuf>,
    pub start_page: bool,
    pub check_updates: bool,
    pub fetch_by_itself: bool,
    pub zoom: u32,
    pub workspaces: WorkspaceSettings,
    pub editor: EditorSettings,
    pub language: crate::lsp::Config,
    pub debug: crate::debug::Config,
    pub discord: DiscordSettings,
}

const ZOOMS: [u32; 11] = [50, 60, 70, 80, 90, 100, 110, 125, 150, 175, 200];

fn spaced(now: f32, step: i32, most: f32) -> f32 {
    (now * 10. + step as f32).round().clamp(10., most * 10.) / 10.
}

impl Settings {
    pub fn terminal_lines_by(&mut self, step: i32) {
        self.terminal_line_spacing = spaced(self.terminal_line_spacing, step, 1.6);
    }

    pub fn conversation_lines_by(&mut self, step: i32) {
        self.conversation_line_spacing = spaced(self.conversation_line_spacing, step, 2.4);
    }

    pub fn conversation_text_by(&mut self, step: i32) {
        self.conversation_text_size = (self.conversation_text_size + step as f32).clamp(10., 32.);
    }

    pub fn zoom_by(&mut self, step: i32) {
        self.zoom = match step {
            0 => Some(100),
            1.. => ZOOMS.into_iter().find(|zoom| *zoom > self.zoom),
            _ => ZOOMS.into_iter().rev().find(|zoom| *zoom < self.zoom),
        }
        .unwrap_or(self.zoom);
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            appearance: Appearance::System,
            theme: ThemeName::SoftGraphite,
            terminal_font_size: 13.,
            terminal_line_spacing: 1.,
            terminal_history: 5_000,
            conversation_first: false,
            live_view: true,
            conversation_text_size: 14.,
            conversation_line_spacing: 1.6,
            shell: None,
            folders: Vec::new(),
            home_page: "https://www.google.com".to_owned(),
            strata_url: "https://strata.project-graphite.com".to_owned(),
            agent_args: BTreeMap::new(),
            status_line: false,
            open_started: false,
            keep_closed: false,
            companions: Companions::Nobody,
            beacon_inside: true,
            notify_needs_you: true,
            notify_finished: false,
            sounds: false,
            pill: ShowPill::WhileWorking,
            pill_size: PillSize::Medium,
            pill_opens: PillOpens::OnClick,
            pill_place: PillPlace::WhereDragged,
            shortcut: Some("ctrl-alt-space".to_owned()),
            keep_running: false,
            reuse_preview_tabs: true,
            custom: Custom::default(),
            links_in: LinksIn::Lattice,
            suggest_from: BTreeSet::new(),
            start_page: true,
            check_updates: true,
            fetch_by_itself: false,
            zoom: 100,
            workspaces: WorkspaceSettings::default(),
            editor: EditorSettings::default(),
            language: Default::default(),
            debug: Default::default(),
            discord: DiscordSettings::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SavedTab {
    Session {
        id: String,
    },
    Shell {
        cwd: Option<PathBuf>,
    },
    File {
        path: PathBuf,
    },
    Web {
        url: String,
    },
    Strata,
    Usage,
    Table,
    Settings,
    Customise,
    History {
        path: PathBuf,
        lines: Option<(usize, usize)>,
    },
    Commit {
        root: PathBuf,
        hash: String,
        subject: String,
    },
    Compare {
        left: Option<PathBuf>,
        right: PathBuf,
    },
    #[serde(other)]
    Unknown,
}

impl From<SavedTab> for crate::ui::Open {
    fn from(saved: SavedTab) -> Self {
        match saved {
            SavedTab::Session { id } => Self::Session(id),
            SavedTab::Shell { cwd } => Self::Shell(cwd),
            SavedTab::File { path } => Self::File(path),
            SavedTab::Web { url } => Self::Web(url),
            SavedTab::Strata => Self::Strata("/"),
            SavedTab::Usage => Self::Usage,
            SavedTab::Table => Self::Table,
            SavedTab::Settings => Self::Preferences,
            SavedTab::Customise => Self::Customise,
            SavedTab::History { path, lines } => Self::History { path, lines },
            SavedTab::Commit {
                root,
                hash,
                subject,
            } => Self::Commit {
                root,
                hash,
                subject,
            },
            SavedTab::Compare { left, right } => Self::Compare { left, right },
            SavedTab::Unknown => unreachable!(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedPane {
    pub tabs: Vec<SavedTab>,
    pub active: usize,
    pub preview: Vec<usize>,
    pub pinned: Vec<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowPlace {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
    pub screen: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub window: Option<WindowPlace>,
    pub folder: Option<PathBuf>,
    pub pinned: BTreeSet<String>,
    pub archived: BTreeSet<String>,
    pub deleted: BTreeSet<String>,
    pub seen_jobs: BTreeMap<String, u64>,
    pub pill: Option<(f32, f32)>,
    pub panes: Option<Tree<SavedPane>>,
    pub focused_pane: usize,
    pub folders_used: Vec<PathBuf>,
    pub unfolded: Vec<PathBuf>,
    pub last_started: Option<String>,
    pub in_windows_terminal: bool,
    pub groups: Groups,
    pub source: Option<PathBuf>,
    pub update_put_off: Option<String>,
    pub workspace: Option<u64>,
    pub docks: Option<Docks>,
    pub bottom: SavedPane,
    pub pinned_order: Vec<String>,
    pub session_order: Vec<String>,
    pub own_order: bool,
    pub recent_files: Vec<PathBuf>,
    pub recent_commands: Vec<String>,
    pub reveal_off: bool,
    pub antigravity_limits: Option<(u64, Vec<Window>)>,
    pub kept: BTreeMap<String, Kept>,
    pub split_diffs: bool,
    pub prompt_picks: BTreeMap<String, Picks>,
    pub breakpoints: BTreeMap<PathBuf, Vec<Breakpoint>>,
    pub debugged: BTreeMap<PathBuf, Option<String>>,
    pub drafts: BTreeMap<String, String>,
}

pub fn load<T: DeserializeOwned + Default>(path: &Path) -> io::Result<T> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: {error}", path.display()),
            )
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(error),
    }
}

const KEPT: &str = "json.kept";
const ORIGINAL: &str = "json.original";

pub fn keep(path: &Path, original: bool) -> io::Result<()> {
    if !path.is_file() {
        return Ok(());
    }
    fs::copy(path, path.with_extension(KEPT))?;
    if original {
        fs::copy(path, path.with_extension(ORIGINAL))?;
    }
    Ok(())
}

pub fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let aside = path.with_extension("json.bad");
    fs::rename(path, &aside)?;
    Ok(aside)
}

pub fn open<T: DeserializeOwned + Default>(path: &Path, returned: bool) -> io::Result<T> {
    let error = match load(path) {
        Err(error) if returned && error.kind() == io::ErrorKind::InvalidData => error,
        loaded => return loaded,
    };
    for copy in [KEPT, ORIGINAL].map(|ending| path.with_extension(ending)) {
        if copy.is_file()
            && let Ok(found) = load(&copy)
        {
            set_aside(path)?;
            fs::copy(copy, path)?;
            return Ok(found);
        }
    }
    Err(error)
}

pub fn begin(path: &Path, state: &Path, returned: bool) -> io::Result<Settings> {
    let mut settings = open::<Settings>(path, returned)?;
    let is_new = !path.exists();
    if is_new && state.exists() {
        settings.custom = Custom::before_mods();
    }
    if settings.custom.set_duet_apart() || is_new {
        save(path, &settings)?;
    }
    Ok(settings)
}

pub fn save<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let next = path.with_extension("json.next");
    fs::write(&next, serde_json::to_vec_pretty(value)?)?;
    fs::rename(next, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_copies_come_back_only_after_a_return_to_a_version_that_cannot_read_the_file() {
        let folder = std::env::temp_dir().join(format!("lattice-copies-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("state.json");
        let read = |returned| open::<State>(&path, returned).map(|state| state.focused_pane);
        fs::write(&path, r#"{"focused_pane": 1}"#).unwrap();
        keep(&path, true).unwrap();
        fs::write(&path, r#"{"focused_pane": 2}"#).unwrap();
        keep(&path, false).unwrap();
        assert_eq!(read(true).unwrap(), 2);
        fs::write(&path, "unreadable").unwrap();
        assert_eq!(read(false).unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(read(true).unwrap(), 2);
        assert_eq!(read(false).unwrap(), 2);
        fs::write(path.with_extension(KEPT), "unreadable").unwrap();
        fs::write(&path, "unreadable").unwrap();
        assert_eq!(read(true).unwrap(), 1);
        fs::remove_file(path.with_extension(KEPT)).unwrap();
        fs::remove_file(path.with_extension(ORIGINAL)).unwrap();
        fs::write(&path, "unreadable").unwrap();
        assert!(read(true).is_err());
        assert!(set_aside(&path).unwrap().is_file() && !path.exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn mods_start_off_on_a_new_install_and_an_existing_one_keeps_what_it_had() {
        let folder = std::env::temp_dir().join(format!("lattice-first-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (path, state) = (folder.join("settings.json"), folder.join("state.json"));
        let on = || {
            let custom = begin(&path, &state, false).unwrap().custom;
            ["slate", "strata", "beacon", "git"].map(|feature| custom.on(feature))
        };
        assert_eq!(on(), [false, false, true, true]);
        fs::write(&state, "{}").unwrap();
        assert_eq!(on(), [false, false, true, true]);
        fs::remove_file(&path).unwrap();
        assert_eq!(on(), [true; 4]);
        assert_eq!(on(), [true; 4]);
        fs::write(&path, r#"{"custom": {"off": ["strata", "git"]}}"#).unwrap();
        assert_eq!(on(), [true, false, true, false]);
        fs::write(&path, r#"{"zoom": 110}"#).unwrap();
        assert_eq!(on(), [true; 4]);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn duet_keeps_what_slate_had_when_they_shared_a_switch_and_is_then_its_own() {
        let folder = std::env::temp_dir().join(format!("lattice-apart-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (path, state) = (folder.join("settings.json"), folder.join("state.json"));
        let on = || {
            let custom = begin(&path, &state, false).unwrap().custom;
            ["slate", "duet"].map(|feature| custom.on(feature))
        };
        assert_eq!(on(), [false; 2]);
        fs::write(&path, r#"{"custom": {"built_in_mods": ["strata"]}}"#).unwrap();
        assert_eq!(on(), [false; 2]);
        fs::write(&path, r#"{"custom": {"built_in_mods": ["slate"]}}"#).unwrap();
        assert_eq!(on(), [true; 2]);
        let mut settings = load::<Settings>(&path).unwrap();
        settings.custom.switch("duet", false);
        save(&path, &settings).unwrap();
        assert_eq!(on(), [true, false]);
        fs::write(&path, r#"{"zoom": 110}"#).unwrap();
        assert_eq!(on(), [true; 2]);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_pill_saved_to_open_while_agents_work_opens_on_a_click() {
        let saved = serde_json::from_str::<Settings>(r#"{"pill_opens": "while_working"}"#);
        assert_eq!(saved.unwrap().pill_opens, PillOpens::OnClick);
    }

    #[test]
    fn what_the_dev_suite_saved_is_left_out_and_a_mistake_is_still_named() {
        let read = |shared: &str| {
            let text = format!(r#"{{"dev_suite": "suite", "workspaces": {{"shared": {shared}}}}}"#);
            serde_json::from_str::<Settings>(&text).map(|settings| settings.workspaces.shared)
        };
        assert_eq!(
            read(r#"["dev_suite", "groups"]"#).unwrap(),
            [Shared::Groups].into()
        );
        assert!(read(r#"["grops"]"#).is_err());
    }

    #[test]
    fn settings_survive_a_save_and_a_missing_file_gives_defaults() {
        let folder = std::env::temp_dir().join(format!("lattice-settings-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("settings.json");
        assert_eq!(load::<Settings>(&path).unwrap(), Settings::default());
        let changed = Settings {
            appearance: Appearance::Light,
            theme: ThemeName::Lamplight,
            folders: vec![PathBuf::from(r"C:\work")],
            ..Settings::default()
        };
        save(&path, &changed).unwrap();
        assert_eq!(load::<Settings>(&path).unwrap(), changed);
        fs::write(&path, "{ not json").unwrap();
        assert!(load::<Settings>(&path).is_err());
        fs::remove_dir_all(folder).unwrap();
    }
}
