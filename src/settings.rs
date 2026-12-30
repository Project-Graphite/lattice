use crate::agents::back::Copied;
use crate::agents::limits::Window;
use crate::agents::options::Picks;
use crate::agents::review::Kept;
use crate::browsers::LinksIn;
use crate::custom::Custom;
use crate::docks::Docks;
use crate::files;
use crate::groups::Groups;
use crate::keeper::Program;
use crate::panes::Tree;
use crate::scripts::Script;
use crate::shared_mods::KeptText;
use crate::tall::WindowLayout;
use crate::terminal::{Back, TabNote};
use crate::unfinished::{Note, Unfinished};
use serde::de::{DeserializeOwned, IntoDeserializer};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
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

macro_rules! themes {
    ($($(#[$mark:meta])? $theme:ident $file:literal)+) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum ThemeName {
            $($(#[$mark])? $theme,)+
            Own,
        }

        impl ThemeName {
            pub const ALL: [Self; Self::Own as usize + 1] = [$(Self::$theme,)+ Self::Own];

            pub fn file(self) -> &'static str {
                match self {
                    $(Self::$theme => include_str!(concat!("../assets/themes/", $file)),)+
                    Self::Own => Self::Graphite.file(),
                }
            }
        }
    };
}

themes! {
    Graphite "graphite.json"
    #[default]
    SoftGraphite "soft_graphite.json"
    Black "black.json"
    Fog "fog.json"
    Workbench "workbench.json"
    Lamplight "lamplight.json"
    Moss "moss.json"
    Dusk "dusk.json"
    Patrol "patrol.json"
    Paper "paper.json"
    VoidCyan "void_cyan.json"
    Ember "ember.json"
    Reef "reef.json"
    Arcade "arcade.json"
    Lime "lime.json"
    Catppuccin "catppuccin.json"
    Gruvbox "gruvbox.json"
    Nord "nord.json"
    TokyoNight "tokyo_night.json"
    HighContrast "high_contrast.json"
    Signal "signal.json"
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Colour(pub u32);

impl Colour {
    pub fn read(hex: &str) -> Option<Self> {
        let digits = hex.strip_prefix('#').filter(|digits| digits.len() == 6)?;
        u32::from_str_radix(digits, 16).ok().map(Self)
    }
}

impl TryFrom<String> for Colour {
    type Error = String;

    fn try_from(hex: String) -> Result<Self, String> {
        Self::read(&hex).ok_or_else(|| format!("{hex} isn't a valid hex colour. Try #48605A"))
    }
}

impl From<Colour> for String {
    fn from(colour: Colour) -> Self {
        format!("#{:06X}", colour.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnSide {
    pub background: Colour,
    pub accent: Colour,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OwnTheme {
    pub dark: OwnSide,
    pub light: OwnSide,
}

impl Default for OwnTheme {
    fn default() -> Self {
        Self {
            dark: OwnSide {
                background: Colour(0x11_161D),
                accent: Colour(0x7F_B4D8),
            },
            light: OwnSide {
                background: Colour(0xF2_F5F8),
                accent: Colour(0x2A_5C80),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    #[default]
    OfTheTheme,
    Graphite,
    Frost,
    Sage,
    Steel,
    Iris,
    Rose,
    Clay,
    Amber,
}

type Shades = [u32; 4];

impl Accent {
    pub const CHOICES: [(&str, Self); 9] = [
        ("Theme default", Self::OfTheTheme),
        ("Graphite", Self::Graphite),
        ("Frost", Self::Frost),
        ("Sage", Self::Sage),
        ("Steel", Self::Steel),
        ("Iris", Self::Iris),
        ("Rose", Self::Rose),
        ("Clay", Self::Clay),
        ("Amber", Self::Amber),
    ];

    pub fn shades(self) -> Option<(Shades, Shades)> {
        Some(match self {
            Self::OfTheTheme => return None,
            Self::Graphite => (
                [0xCE_CED3, 0xE2_E2E5, 0xAC_ACB5, 0x64_646A],
                [0x15_1518, 0x2A_2A30, 0x4A_4A55, 0xB2_B2B9],
            ),
            Self::Frost => (
                [0x77_C0CC, 0x96_CED7, 0x50_A7B5, 0x4C_6B6F],
                [0x24_5C65, 0x1F_4E56, 0x29_6871, 0x98_B9BE],
            ),
            Self::Sage => (
                [0x85_C1A5, 0xA1_D0BA, 0x61_AA88, 0x51_6B5E],
                [0x2D_5D47, 0x27_503D, 0x33_6950, 0x9D_BAAB],
            ),
            Self::Steel => (
                [0x92_B7E5, 0xAB_C8EB, 0x71_9ED7, 0x50_6682],
                [0x29_568C, 0x23_4979, 0x2E_609E, 0xA0_B5D0],
            ),
            Self::Iris => (
                [0xBE_ABEA, 0xCD_BEEF, 0xA6_8FDD, 0x6D_5C95],
                [0x60_37BF, 0x52_2FA4, 0x6B_44C9, 0xB7_AFCF],
            ),
            Self::Rose => (
                [0xE1_A5B3, 0xE8_BAC4, 0xD1_8798, 0x86_5863],
                [0x96_2F47, 0x80_283D, 0xA9_3450, 0xCF_AAB2],
            ),
            Self::Clay => (
                [0xE0_A893, 0xE7_BCAC, 0xCF_8C71, 0x80_5E50],
                [0x85_4127, 0x72_3821, 0x96_4A2B, 0xCF_AC9E],
            ),
            Self::Amber => (
                [0xD7_AE69, 0xE0_C18C, 0xC3_9341, 0x73_6346],
                [0x6C_501F, 0x5D_441B, 0x7A_5A23, 0xC2_B194],
            ),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corners {
    Sharp,
    #[default]
    Usual,
    Round,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Icons {
    #[default]
    Lucide,
    Material,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileIcons {
    #[default]
    Usual,
    Material,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Motion {
    Off,
    Calm,
    #[default]
    Usual,
    Lively,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkingMark {
    #[default]
    Lap,
    Sweep,
    Breath,
    Bars,
}

impl WorkingMark {
    pub const CHOICES: [(&str, Self); 4] = [
        ("Lap", Self::Lap),
        ("Sweep", Self::Sweep),
        ("Breath", Self::Breath),
        ("Bars", Self::Bars),
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalCursor {
    #[default]
    Block,
    Bar,
    Underline,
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
pub enum PillLook {
    #[default]
    Solid,
    Clear,
    Edge,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PillSignal {
    Colour,
    Pulse,
    #[default]
    Label,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    Left,
    Top,
    Right,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PillAnchor {
    pub x: f32,
    pub y: f32,
    pub right: bool,
    pub bottom: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PillTab {
    pub edge: Edge,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PillSpot {
    pub anchor: Option<PillAnchor>,
    pub tab: Option<PillTab>,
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
    Foxes,
    Bunnies,
    Penguins,
    Mixed,
}

impl Companions {
    pub const CHOICES: [(&str, Self); 9] = [
        ("None", Self::Nobody),
        ("Agents", Self::Characters),
        ("Bears", Self::Bears),
        ("Pups", Self::Pups),
        ("Cats", Self::Cats),
        ("Foxes", Self::Foxes),
        ("Bunnies", Self::Bunnies),
        ("Penguins", Self::Penguins),
        ("All pets", Self::Mixed),
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TablePlace {
    #[default]
    Plain,
    Library,
    Garden,
    Space,
}

impl TablePlace {
    pub const CHOICES: [(&str, Self); 4] = [
        ("Plain", Self::Plain),
        ("Library", Self::Library),
        ("Garden", Self::Garden),
        ("Space", Self::Space),
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TableToy {
    #[default]
    PaperBall,
    PaperPlane,
    RubberBall,
    Balloon,
}

impl TableToy {
    pub const CHOICES: [(&str, Self); 4] = [
        ("Paper ball", Self::PaperBall),
        ("Paper plane", Self::PaperPlane),
        ("Rubber ball", Self::RubberBall),
        ("Balloon", Self::Balloon),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BookmarkBar {
    Always,
    StartPage,
    Never,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Autosave {
    Off,
    #[default]
    AfterPause,
    OnLeave,
}

impl Autosave {
    pub const CHOICES: [(&str, Self); 3] = [
        ("Manual save", Self::Off),
        ("Save after a pause", Self::AfterPause),
        ("Save when leaving the tab", Self::OnLeave),
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SleepAfter {
    Never,
    HalfHour,
    #[default]
    Hour,
    ThreeHours,
}

impl SleepAfter {
    pub const CHOICES: [(&str, Self); 4] = [
        ("Never", Self::Never),
        ("After 30 minutes", Self::HalfHour),
        ("After 1 hour", Self::Hour),
        ("After 3 hours", Self::ThreeHours),
    ];

    pub fn ms(self) -> Option<u64> {
        let minutes = match self {
            Self::Never => return None,
            Self::HalfHour => 30,
            Self::Hour => 60,
            Self::ThreeHours => 180,
        };
        Some(minutes * 60_000)
    }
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
        ("Active agents", |discord| &mut discord.agents),
        ("Models", |discord| &mut discord.models),
        ("Tokens used today", |discord| &mut discord.tokens),
        ("Elapsed time", |discord| &mut discord.time),
        ("Images", |discord| &mut discord.pictures),
        ("Link to Lattice", |discord| &mut discord.link),
        ("Folder", |discord| &mut discord.folder),
        ("Branch", |discord| &mut discord.branch),
        ("Session title", |discord| &mut discord.title),
        ("Only while agents are working", |discord| {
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
    pub autosave_moved: bool,
    pub save_before_claude: bool,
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
            autosave: Autosave::AfterPause,
            autosave_moved: false,
            save_before_claude: true,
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
    pub own_theme: OwnTheme,
    pub accent: Accent,
    pub your_messages: Option<Colour>,
    pub your_words: Option<Colour>,
    pub corners: Corners,
    pub icons: Icons,
    pub file_icons: FileIcons,
    pub compact: bool,
    pub layout: WindowLayout,
    pub code_font: Option<String>,
    pub motion: Motion,
    pub working_mark: WorkingMark,
    pub terminal_cursor: TerminalCursor,
    pub terminal_font_size: f32,
    pub terminal_line_spacing: f32,
    pub terminal_history: usize,
    pub conversation_first: bool,
    pub live_view: bool,
    pub tell_open_file: bool,
    pub ctrl_enter_sends: bool,
    pub conversation_text_size: f32,
    pub conversation_line_spacing: f32,
    pub shell: Option<String>,
    pub folders: Vec<PathBuf>,
    pub home_page: String,
    pub strata_url: String,
    pub agent_args: BTreeMap<String, Vec<String>>,
    pub status_line: bool,
    pub trust_folders: bool,
    pub open_started: bool,
    pub keep_closed: bool,
    pub sleep_after: SleepAfter,
    pub keep_awake: bool,
    pub companions: Companions,
    pub table_place: TablePlace,
    pub table_toy: TableToy,
    pub beacon_inside: bool,
    pub notify_needs_you: bool,
    pub notify_finished: bool,
    pub sounds: bool,
    pub pill: ShowPill,
    pub pill_size: PillSize,
    pub pill_compact: bool,
    pub pill_opens: PillOpens,
    pub pill_place: PillPlace,
    pub pill_look: PillLook,
    pub pill_opacity: u32,
    pub pill_signal: PillSignal,
    pub pill_repeat_seconds: u64,
    pub pill_label_seconds: u64,
    pub pill_stays_open: bool,
    pub pill_reveals: bool,
    pub pill_over_games: bool,
    pub pill_avoids: BTreeSet<String>,
    pub shortcut: Option<String>,
    pub keep_running: bool,
    pub reuse_preview_tabs: bool,
    pub playwright_in_tabs: bool,
    #[serde(default = "Custom::before_mods")]
    pub custom: Custom,
    pub links_in: LinksIn,
    pub suggest_from: BTreeSet<PathBuf>,
    pub extensions: BTreeSet<PathBuf>,
    pub start_page: bool,
    pub bookmark_bar: Option<BookmarkBar>,
    pub pages_in_sonar: bool,
    pub check_updates: bool,
    pub fetch_by_itself: bool,
    pub zoom: u32,
    pub workspaces: WorkspaceSettings,
    pub editor: EditorSettings,
    pub language: crate::lsp::Config,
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

#[cfg(test)]
impl Settings {
    pub fn saved_by_hand() -> Self {
        let mut settings = Self::default();
        settings.editor.autosave = Autosave::Off;
        settings
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            appearance: Appearance::System,
            theme: ThemeName::SoftGraphite,
            own_theme: OwnTheme::default(),
            accent: Accent::OfTheTheme,
            your_messages: None,
            your_words: None,
            corners: Corners::Usual,
            icons: Icons::Lucide,
            file_icons: FileIcons::Usual,
            compact: false,
            layout: WindowLayout::Automatic,
            code_font: None,
            motion: Motion::Usual,
            working_mark: WorkingMark::Lap,
            terminal_cursor: TerminalCursor::Block,
            terminal_font_size: 13.,
            terminal_line_spacing: 1.,
            terminal_history: 5_000,
            conversation_first: false,
            live_view: true,
            tell_open_file: true,
            ctrl_enter_sends: false,
            conversation_text_size: 14.,
            conversation_line_spacing: 1.6,
            shell: None,
            folders: Vec::new(),
            home_page: "https://www.google.com".to_owned(),
            strata_url: "https://strata.project-graphite.com".to_owned(),
            agent_args: BTreeMap::new(),
            status_line: false,
            trust_folders: false,
            open_started: false,
            keep_closed: false,
            sleep_after: SleepAfter::Hour,
            keep_awake: false,
            companions: Companions::Nobody,
            table_place: TablePlace::Plain,
            table_toy: TableToy::PaperBall,
            beacon_inside: true,
            notify_needs_you: true,
            notify_finished: false,
            sounds: false,
            pill: ShowPill::WhileWorking,
            pill_size: PillSize::Medium,
            pill_compact: false,
            pill_opens: PillOpens::OnClick,
            pill_place: PillPlace::WhereDragged,
            pill_look: PillLook::Solid,
            pill_opacity: 60,
            pill_signal: PillSignal::Label,
            pill_repeat_seconds: 60,
            pill_label_seconds: 4,
            pill_stays_open: false,
            pill_reveals: false,
            pill_over_games: false,
            pill_avoids: BTreeSet::new(),
            shortcut: Some("ctrl-alt-space".to_owned()),
            keep_running: false,
            reuse_preview_tabs: true,
            playwright_in_tabs: true,
            custom: Custom::default(),
            links_in: LinksIn::Lattice,
            suggest_from: BTreeSet::new(),
            extensions: BTreeSet::new(),
            start_page: true,
            bookmark_bar: None,
            pages_in_sonar: false,
            check_updates: true,
            fetch_by_itself: false,
            zoom: 100,
            workspaces: WorkspaceSettings::default(),
            editor: EditorSettings::default(),
            language: Default::default(),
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kept: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        number: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        opener: Option<String>,
    },
    Script {
        script: Box<Script>,
        kept: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        number: Option<u64>,
    },
    Agent {
        kept: String,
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
    SharedPage {
        key: String,
    },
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
            SavedTab::Shell {
                cwd, kept: None, ..
            } => Self::Shell(cwd),
            SavedTab::Shell {
                cwd,
                kept: Some(id),
                number,
                opener,
            } => Self::Back(Box::new(Back {
                id,
                cwd,
                tab: TabNote {
                    number,
                    opener,
                    ..TabNote::default()
                },
                ..Back::default()
            })),
            SavedTab::Agent { kept } => Self::Back(Box::new(Back {
                id: kept,
                ..Back::default()
            })),
            SavedTab::Script {
                script,
                kept,
                number,
            } => Self::Back(Box::new(Back {
                id: kept,
                script: Some(*script),
                tab: TabNote {
                    number,
                    ..TabNote::default()
                },
                ..Back::default()
            })),
            SavedTab::File { path } => Self::File(path),
            SavedTab::Web { url } => Self::Web(url),
            SavedTab::Strata => Self::Strata("/"),
            SavedTab::Usage => Self::Usage,
            SavedTab::Table => Self::Table,
            SavedTab::SharedPage { key } => Self::SharedPage(key.into()),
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
    pub groups: Vec<TabGroup<usize>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TabGroup<L> {
    #[serde(skip)]
    pub id: u64,
    pub tabs: Vec<L>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub colour: Accent,
    #[serde(default)]
    pub folded: bool,
    #[serde(default)]
    pub side: Option<Tree<L>>,
}

impl<L> TabGroup<L> {
    pub fn keep<M>(&self, map: impl Fn(&L) -> Option<M>) -> Option<TabGroup<M>> {
        let tabs = self.tabs.iter().filter_map(&map).collect::<Vec<_>>();
        let side = self.side.as_ref();
        let side = side.and_then(|side| side.filter_map(&mut |tab| map(tab)));
        (!tabs.is_empty()).then(|| TabGroup {
            id: self.id,
            tabs,
            name: self.name.clone(),
            colour: self.colour,
            folded: self.folded,
            side: side.filter(|side| matches!(side, Tree::Split { .. })),
        })
    }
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Named {
    pub name: String,
    pub theirs: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Begun {
    pub by: Option<String>,
    pub number: Option<u64>,
    pub is_unwritten: bool,
    pub others: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Interrupted {
    pub worked: Option<bool>,
    pub times: u8,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub speed: Option<String>,
    pub mode: Option<String>,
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
    pub pill_spots: BTreeMap<String, PillSpot>,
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
    pub hides_jobs: bool,
    pub recent_files: Vec<PathBuf>,
    pub recent_commands: Vec<String>,
    pub reveal_off: bool,
    pub antigravity_limits: Option<(u64, Vec<Window>)>,
    pub kept: BTreeMap<String, Kept>,
    pub split_diffs: bool,
    pub finds_in_steps: bool,
    pub board_width: Option<f32>,
    pub board_height: Option<f32>,
    pub hides_table_board: bool,
    pub prompt_picks: BTreeMap<String, Picks>,
    pub drafts: BTreeMap<String, String>,
    pub draft_pictures: BTreeMap<String, Vec<PathBuf>>,
    pub commit_messages: BTreeMap<PathBuf, String>,
    pub unfinished: Vec<Unfinished>,
    pub notes: Vec<Note>,
    pub names: BTreeMap<String, Named>,
    pub unread: BTreeSet<String>,
    pub copies: BTreeMap<String, Copied>,
    pub begun: BTreeMap<String, Begun>,
    pub last_begun: u64,
    pub at_work: BTreeSet<String>,
    pub interrupted: BTreeMap<String, Interrupted>,
    pub running: BTreeMap<String, Program>,
    pub unsent: BTreeMap<String, String>,
    pub hidden_notices: BTreeSet<String>,
    pub mod_texts: Vec<KeptText>,
    pub left_unconnected: BTreeSet<String>,
    pub welcomed: Option<bool>,
    pub toured: Option<bool>,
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
pub const BAD: &str = "json.bad";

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
    let aside = path.with_extension(BAD);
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
    settings.editor.autosave_moved |= is_new;
    if settings.custom.set_duet_apart() || is_new {
        save(path, &settings)?;
    }
    if let Err(error) = settle_autosave(path, &mut settings, true) {
        eprintln!("Autosave stays as it was: {error}");
    }
    Ok(settings)
}

pub fn settle_autosave(path: &Path, settings: &mut Settings, moves: bool) -> io::Result<()> {
    if settings.editor.autosave_moved {
        return Ok(());
    }
    let autosave = match settings.editor.autosave {
        Autosave::Off if moves => Autosave::AfterPause,
        chosen => chosen,
    };
    let read = fs::read(path)?;
    let mut written = serde_json::from_slice::<Value>(&read)?;
    let editor = written
        .as_object_mut()
        .map(|all| all.entry("editor").or_insert_with(|| json!({})))
        .and_then(Value::as_object_mut)
        .ok_or(io::ErrorKind::InvalidData)?;
    editor.insert("autosave".to_owned(), serde_json::to_value(autosave)?);
    editor.insert("autosave_moved".to_owned(), true.into());
    if files::write_over(path, &read, &serde_json::to_vec_pretty(&written)?)? {
        settings.editor.autosave = autosave;
        settings.editor.autosave_moved = true;
    }
    Ok(())
}

pub fn begin_without(path: &Path, state: &Path) -> io::Result<(Settings, &'static str)> {
    if let Ok(settings) = begin(path, state, true) {
        return Ok((settings, "the last saved backup of your settings"));
    }
    set_aside(path)?;
    Ok((begin(path, state, false)?, "the default settings"))
}

pub fn save<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    files::write(path, &serde_json::to_vec_pretty(value)?)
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
    fn a_mistake_in_the_settings_is_set_aside_and_lattice_starts_with_others() {
        let folder = std::env::temp_dir().join(format!("lattice-mistake-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (path, state) = (folder.join("settings.json"), folder.join("state.json"));
        let mistaken = "{\n  \"zoom\": 110\n  \"pill\": true\n}";
        for (kept, zoom) in [(None, Settings::default().zoom), (Some(120), 120)] {
            if let Some(zoom) = kept {
                let copy = format!(r#"{{"zoom": {zoom}}}"#);
                fs::write(path.with_extension(KEPT), copy).unwrap();
            }
            fs::write(&path, mistaken).unwrap();
            let error = begin(&path, &state, false).unwrap_err().to_string();
            assert!(error.contains("settings.json") && error.contains("line 3"));
            assert_eq!(begin_without(&path, &state).unwrap().0.zoom, zoom);
            let aside = fs::read_to_string(path.with_extension(BAD)).unwrap();
            assert_eq!(aside, mistaken);
            assert_eq!(begin(&path, &state, false).unwrap().zoom, zoom);
        }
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
    fn autosave_is_turned_on_once_for_each_settings_file() {
        let folder = std::env::temp_dir().join(format!("lattice-autosave-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (path, state) = (folder.join("settings.json"), folder.join("state.json"));
        let starts = || begin(&path, &state, false).unwrap().editor.autosave;
        let written = |settings: &str| fs::write(&path, settings).unwrap();
        assert_eq!(starts(), Autosave::AfterPause);
        assert!(load::<Settings>(&path).unwrap().editor.autosave_moved);
        let usual = Settings::default();
        for old in [
            json!({}),
            json!({"zoom": 110}),
            json!({"editor": {}}),
            json!({"editor": {"autosave": "off"}}),
            json!({"editor": {"autosave": "after_pause"}}),
            json!({"editor": {"autosave": "on_leave"}}),
            serde_json::to_value(&usual).unwrap(),
        ] {
            let leaves = old["editor"]["autosave"] == "on_leave";
            for choice in Autosave::CHOICES.map(|(_, choice)| choice) {
                written(&old.to_string());
                let first = [Autosave::AfterPause, Autosave::OnLeave][usize::from(leaves)];
                assert_eq!([starts(), starts()], [first; 2], "{old}");
                let mut settings = load::<Settings>(&path).unwrap();
                settings.editor.autosave = choice;
                save(&path, &settings).unwrap();
                assert_eq!([starts(), starts()], [choice; 2], "{old}");
            }
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn turning_autosave_on_changes_nothing_else_in_the_settings_file() {
        let folder = std::env::temp_dir().join(format!("lattice-by-hand-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (path, state) = (folder.join("settings.json"), folder.join("state.json"));
        let by_hand = r#"{"plum": [1], "custom": {"duet_apart": true}, "editor": {"pear": 2, "autosave": "off"}}"#;
        fs::write(&path, by_hand).unwrap();
        assert!(begin(&path, &state, false).unwrap().editor.autosave_moved);
        let after = r#"{"plum":[1],"custom":{"duet_apart":true},"editor":{"pear":2,"autosave":"after_pause","autosave_moved":true}}"#;
        let read = || fs::read_to_string(&path).unwrap();
        let written = serde_json::from_str::<Value>(&read()).unwrap();
        assert_eq!(written.to_string(), after);

        let newer = r#"{"editor": {"autosave": "off", "autosave_moved": true}, "custom": {"duet_apart": true}, "newer": {}}"#;
        fs::write(&path, newer).unwrap();
        assert_eq!(
            begin(&path, &state, false).unwrap().editor.autosave,
            Autosave::Off
        );
        assert_eq!(read(), newer);

        for unreadable in [
            r#"{"editor": {"autosave": "off""#,
            r#"{"editor": {"autosave": "later"}}"#,
        ] {
            fs::write(&path, unreadable).unwrap();
            assert!(begin(&path, &state, false).is_err());
            assert_eq!(read(), unreadable);
            let (settings, _) = begin_without(&path, &state).unwrap();
            assert_eq!(settings.editor.autosave, Autosave::AfterPause);
            assert_eq!(
                fs::read_to_string(path.with_extension(BAD)).unwrap(),
                unreadable
            );
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn settings_that_cannot_be_written_keep_their_autosave_and_lattice_starts() {
        let folder = std::env::temp_dir().join(format!("lattice-locked-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("settings.json");
        let old = r#"{"custom": {"duet_apart": true}, "editor": {"autosave": "off"}}"#;
        fs::write(&path, old).unwrap();
        let mut read_only = fs::metadata(&path).unwrap().permissions();
        let usual = read_only.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&path, read_only).unwrap();
        let settings = begin(&path, &folder.join("state.json"), false).unwrap();
        fs::set_permissions(&path, usual).unwrap();
        let is_moved = settings.editor.autosave_moved;
        assert_eq!(is_moved, settings.editor.autosave == Autosave::AfterPause);
        assert_eq!(is_moved, fs::read_to_string(&path).unwrap() != old);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn pages_keep_their_own_sound_until_somebody_turns_it_on() {
        let folder = std::env::temp_dir().join(format!("lattice-sonar-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (path, state) = (folder.join("settings.json"), folder.join("state.json"));
        assert!(!begin(&path, &state, false).unwrap().pages_in_sonar);
        fs::write(&path, r#"{"zoom": 110, "start_page": false}"#).unwrap();
        let mut settings = begin(&path, &state, false).unwrap();
        assert_eq!((settings.zoom, settings.start_page), (110, false));
        assert!(!settings.pages_in_sonar);
        settings.pages_in_sonar = true;
        save(&path, &settings).unwrap();
        assert!(begin(&path, &state, false).unwrap().pages_in_sonar);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_pill_saved_to_open_while_agents_work_opens_on_a_click() {
        let saved = serde_json::from_str::<Settings>(r#"{"pill_opens": "while_working"}"#);
        assert_eq!(saved.unwrap().pill_opens, PillOpens::OnClick);
    }

    #[test]
    fn pill_choices_of_an_older_version_keep_working() {
        let older = r#"{"pill": "when_needed", "pill_size": "large", "pill_opens": "on_hover",
            "pill_place": "top_right"}"#;
        let saved = serde_json::from_str::<Settings>(older).unwrap();
        assert_eq!(
            saved,
            Settings {
                pill: ShowPill::WhenNeeded,
                pill_size: PillSize::Large,
                pill_opens: PillOpens::OnHover,
                pill_place: PillPlace::TopRight,
                custom: saved.custom.clone(),
                ..Settings::default()
            }
        );
        assert!(!saved.pill_compact);
        let state = serde_json::from_str::<State>(r#"{"pill": [1400.0, 900.0]}"#).unwrap();
        assert_eq!(state.pill, Some((1_400., 900.)));
        assert!(state.pill_spots.is_empty());
    }

    #[test]
    fn settings_from_before_the_file_icons_keep_the_usual_ones() {
        let older = r#"{"icons": "material", "zoom": 110}"#;
        let mut saved = serde_json::from_str::<Settings>(older).unwrap();
        assert_eq!(saved.file_icons, FileIcons::Usual);
        assert_eq!((saved.icons, saved.zoom), (Icons::Material, 110));
        saved.file_icons = FileIcons::Material;
        let written = serde_json::to_string(&saved).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&written).unwrap(), saved);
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

    #[test]
    fn a_look_has_the_names_the_docs_give_it_and_starts_as_the_usual_one() {
        let docs = include_str!("../docs/settings.md");
        let documented = |key: &str, usual: &str, others: &[String]| {
            let row = docs
                .lines()
                .find(|line| line.starts_with(&format!("| `{key}` | `{usual}` |")))
                .unwrap_or_else(|| panic!("{key} is not {usual} in the docs"));
            others
                .iter()
                .for_each(|name| assert!(row.contains(&format!("`{name}`")), "{key} {name}"));
        };
        fn names<T: Serialize>(choices: impl IntoIterator<Item = T>) -> Vec<String> {
            let name = |choice| serde_json::to_string(&choice).unwrap();
            choices.into_iter().map(name).collect()
        }
        let usual = serde_json::to_value(Settings::default()).unwrap();
        let motions = [Motion::Off, Motion::Calm, Motion::Usual, Motion::Lively];
        let cursors = [
            TerminalCursor::Block,
            TerminalCursor::Bar,
            TerminalCursor::Underline,
        ];
        for (key, all) in [
            ("accent", names(Accent::CHOICES.map(|(_, accent)| accent))),
            (
                "corners",
                names([Corners::Sharp, Corners::Usual, Corners::Round]),
            ),
            ("icons", names([Icons::Lucide, Icons::Material])),
            ("file_icons", names([FileIcons::Usual, FileIcons::Material])),
            ("compact", Vec::new()),
            (
                "companions",
                names(Companions::CHOICES.map(|(_, company)| company)),
            ),
            (
                "table_place",
                names(TablePlace::CHOICES.map(|(_, place)| place)),
            ),
            ("table_toy", names(TableToy::CHOICES.map(|(_, toy)| toy))),
            ("motion", names(motions)),
            (
                "working_mark",
                names(WorkingMark::CHOICES.map(|(_, mark)| mark)),
            ),
            ("code_font", Vec::new()),
            ("terminal_cursor", names(cursors)),
            (
                "sleep_after",
                names(SleepAfter::CHOICES.map(|(_, after)| after)),
            ),
        ] {
            documented(key, &usual[key].to_string(), &all);
        }
    }
}
