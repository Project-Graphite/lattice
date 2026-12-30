use super::Page;
use crate::theme;
use gpui_kit::{App, Global};
use std::sync::LazyLock;

struct Known {
    page: Page,
    section: &'static str,
    name: &'static str,
    words: String,
    key: Option<&'static str>,
}

impl Known {
    fn is_here(&self, off: &[&str]) -> bool {
        let feature = match (self.section, self.name) {
            (_, "Open with Lattice") => return cfg!(windows),
            (
                _,
                "Notification position"
                | "Notification screen"
                | "Minimum display time"
                | "Over full-screen games and videos"
                | "Extensions"
                | "Show page sound as Lattice in Sonar",
            ) if !cfg!(windows) => {
                return false;
            }
            ("Beacon" | "Notifications" | "Floating pill" | "Away alerts", _)
            | (
                _,
                "Start Lattice"
                | "When I close Lattice"
                | "GitHub Copilot"
                | "Connection"
                | "Another Claude folder",
            ) => "beacon",
            (_, "Status line") => "claude",
            ("Browser", _) => "web",
            ("Strata", _) => "strata",
            _ => return true,
        };
        !off.contains(&feature)
    }
}

const SETTINGS: &[(Page, &str, &[&str])] = &[
    (
        Page::General,
        "Starting and closing",
        &[
            "Start Lattice: startup sign in login launch boot close unused",
            "When I close Lattice: tray background keep running quit exit",
            "Open with Lattice: windows explorer right click context menu files folders",
        ],
    ),
    (
        Page::General,
        "Terminal",
        &["Shell: program powershell bash command prompt"],
    ),
    (
        Page::General,
        "Settings file",
        &[
            "Settings file: json config advanced more every option",
            "Reuse preview tabs: tabs open files diffs sessions share: reuse_preview_tabs",
            "Playwright in Lattice: browser agent automation test pages tabs: playwright_in_tabs",
            "Lines kept: terminal scrollback history memory: terminal_history",
            "Indent guides: editor indentation vertical lines: editor.indent_guides",
            "Sticky headers: editor scroll function class name stays top: editor.sticky_headers",
            "Line numbers: editor gutter: editor.line_numbers",
            "Close brackets and quotes: editor auto closing pairs typing: editor.auto_close",
            "Save before Claude reads: editor autosave unsaved file agent: editor.save_before_claude",
            "Coloured brackets: editor bracket pair colors rainbow: editor.brackets",
            "Without the app: beacon inside lattice closed: beacon_inside",
            "Call it stalled after: beacon minutes stuck quiet: stall_minutes in Beacon's config.json",
            "Clear finished after: beacon minutes remove done sessions: clear_finished_minutes in Beacon's config.json",
        ],
    ),
    (
        Page::Look,
        "Themes",
        &["Themes: colours colors dark light eyes comfort oled"],
    ),
    (
        Page::Look,
        "Colours",
        &[
            "Appearance: dark light colours colors mode",
            "Custom theme: colours colors background accent own make",
            "Accent: colour color highlight buttons links tint frost sage steel iris rose clay amber",
            "Your messages: colour color band background conversation sent chat bubble",
            "Message text: colour color words conversation sent chat",
        ],
    ),
    (
        Page::Look,
        "Window",
        &[
            "Corners: round rounded sharp square radius",
            "Side bar icons: material lucide google symbols rail set style",
            "File icons: material colour color folders explorer tabs vscode set style",
            "Spacing: compact density tight space rows",
            "Window layout: tall wide portrait landscape vertical upright narrow orientation monitor",
            "Zoom: size scale bigger smaller interface",
            "Companions: company pets bears dogs cats foxes rabbits bunnies penguins characters walking animals strip fun",
        ],
    ),
    (
        Page::Look,
        "Motion",
        &[
            "Animations: movement animate reduce off calm lively speed smooth",
            "Activity indicator: while agent works spinner loading busy mark dots",
        ],
    ),
    (
        Page::Text,
        "Terminal text",
        &[
            "Text size: font bigger smaller zoom",
            "Line spacing: row line height apart gap reading",
            "Cursor: caret block bar underline shape",
        ],
    ),
    (
        Page::Text,
        "Conversation text",
        &[
            "Message text size: font text bigger smaller reading",
            "Message line spacing: line height spacing apart reading",
        ],
    ),
    (
        Page::Text,
        "Code",
        &[
            "Font size: editor files font bigger smaller zoom",
            "Code font: typeface monospace letters family editor cascadia consolas jetbrains",
        ],
    ),
    (
        Page::Editor,
        "Text in files",
        &[
            "Word wrap: long lines soft wrapping",
            "Whitespace: spaces tabs dots invisible characters",
            "Who changed the line: git blame author commit",
            "Minimap: overview scroll small",
            "Inlay hints: types names code parameters language server",
            "Code lens: references uses count language server",
        ],
    ),
    (
        Page::Editor,
        "Saving",
        &[
            "Autosave: save files automatic by hand after a pause leaving",
            "Format on save: formatter tidy language server",
            "Organise imports on save: sort unused language server",
        ],
    ),
    (
        Page::Agents,
        "Your agents",
        &[
            "Claude Code: set up install sign in connect first start",
            "Codex: set up install sign in connect first start",
            "Antigravity: set up install sign in connect first start",
            "GitHub Copilot: connect disconnect repair hooks",
            "Connection: connect disconnect repair trust connected beacon claude codex antigravity",
            "Another Claude folder: account config directory add",
            "Extra arguments: command line flags claude codex antigravity",
            "MCP servers: agent setup tools connect sign in claude codex antigravity",
            "Plugins: agent setup extensions marketplace install claude codex antigravity",
            "Skills: agent setup commands claude codex antigravity",
            "Hooks: agent setup run scripts by itself trust claude codex antigravity",
            "Permissions: agent setup rules allow ask deny approval claude codex antigravity",
            "Instructions: agent setup memory claude.md agents.md gemini.md rules claude codex antigravity",
            "Output style: agent setup answers tone claude codex",
            "Sandbox: agent setup commands isolated network claude codex antigravity",
            "Account: agent setup sign in sign out login logout claude codex antigravity",
        ],
    ),
    (
        Page::Agents,
        "Conversations",
        &[
            "New sessions open in: default view terminal conversation first chat start show",
            "Live conversations: live view connect stream words approve requests direct connection",
            "Tell the agent which file is open: selection lines editor context beside send along",
            "Ctrl+Enter sends a message: enter key new line return shift submit keyboard",
        ],
    ),
    (
        Page::Agents,
        "Sessions",
        &[
            "Status line: claude terminal model context limits percent",
            "Trust folders automatically: workspace ask again question external imports hooks allow always claude codex antigravity",
            "Started elsewhere: open tab automatically session vs code terminal",
            "Closing its tab: close tab keep running stop agent ask",
            "Put idle sessions to sleep: sleep wake memory hour claude end program",
            "Keep the PC awake: sleep standby power computer working",
        ],
    ),
    (
        Page::Agents,
        "Beacon",
        &[
            "Beacon status: where engine runs running",
            "Headless sessions: beacon hold requests answer unattended without a window",
        ],
    ),
    (
        Page::Alerts,
        "Notifications",
        &[
            "Notify me: notifications sound finishes needs me",
            "From other workspaces: notifications pill needs me all none",
            "When Lattice is closed: notifications background tray start automatically sign in",
            "Notification screen: notifications cards monitor display which follow window",
            "Notification position: notifications cards place location corner screen top bottom left right",
            "Minimum display time: notifications cards stay seconds time long",
            "Over full-screen games and videos: notifications cards gaming film",
        ],
    ),
    (
        Page::Alerts,
        "Floating pill",
        &[
            "Show floating pill: opens size overlay",
            "Pill position: pill place location corner screen top bottom left right notification",
            "Pill size: pill small medium large",
            "Compact: pill small count one line panel",
            "Open pill: pill click hover point",
            "Global shortcut: shortcut everywhere hotkey keys keyboard",
            "Pill look: pill solid no background transparent edge tab strip",
            "Opacity while idle: pill transparent faded see through",
            "When an agent needs me: pill colour pulse name label attention",
            "Repeat the pulse: pill attention again remind",
            "Show the name for: pill label seconds",
            "Keep open while agents work: pill panel pin stay",
            "Show at the screen edge on hover: pill hidden reveal",
            "Pill over full-screen apps: pill games videos",
            "Screens for the pill: pill monitor display",
        ],
    ),
    (
        Page::Alerts,
        "Away alerts",
        &[
            "When I am away: phone push notifications alerts beacon",
            "Service: phone away ntfy webhook address beacon",
            "Access token: phone away ntfy webhook password beacon",
            "Mark as away after: phone idle minutes test beacon",
        ],
    ),
    (
        Page::Workspaces,
        "Workspaces",
        &[
            "Isolate workspaces: keep apart separate projects sessions agents together",
            "Top bar: strip tabs layouts bar hidden switcher",
            "Groups: share all",
            "Recent alerts: share all notifications",
            "Folder lists: share all projects",
            "Tabs and sessions in search: share all find",
            "Round table: share all agents",
        ],
    ),
    (
        Page::Workspaces,
        "Folders",
        &["Folders: projects list add remove first"],
    ),
    (
        Page::Web,
        "Browser",
        &[
            "Open links in: web edge chrome firefox default",
            "New web tab shows: start page home page",
            "Home page: address start web browser tabs",
            "Bookmark bar: favourites favorites show hide web tabs",
            "Bookmarks: favourites favorites import bring in edge chrome brave firefox undo",
            "Suggest addresses from: bookmarks history profile privacy",
            "Extensions: add-ons plugins ad blocker edge chrome web tabs",
            "Show page sound as Lattice in Sonar: steelseries audio volume mixer name music video",
        ],
    ),
    (
        Page::Web,
        "Strata",
        &[
            "Address: server url notes",
            "Notes: account connect disconnect sign out",
        ],
    ),
    (
        Page::About,
        "About",
        &[
            "Version: update check install",
            "Check automatically: automatic updates check github",
            "Licence: license third-party notices privacy source code open",
        ],
    ),
    (
        Page::About,
        "Changelog",
        &["Release notes: changelog what's new versions history changes fixed older"],
    ),
    (
        Page::Customise,
        "Customise",
        &[
            "Customise Lattice: look features integrations shortcuts keys keyboard side bar rail icons hide move mods",
        ],
    ),
];

static KNOWN: LazyLock<Vec<Known>> = LazyLock::new(|| {
    SETTINGS
        .iter()
        .flat_map(|&(page, section, settings)| {
            settings.iter().map(move |setting| {
                let mut parts = setting.split(": ");
                let name = parts.next().unwrap_or_default();
                let mut words = parts.next().unwrap_or_default().to_owned();
                if name == "Themes" {
                    words.extend(theme::described().map(|theme| format!(" {theme}")));
                }
                Known {
                    page,
                    section,
                    name,
                    words,
                    key: parts.next(),
                }
            })
        })
        .collect()
});

struct Wanted(Option<Vec<&'static Known>>);

impl Global for Wanted {}

pub(super) fn has_settings(page: Page, off: &[&str]) -> bool {
    KNOWN
        .iter()
        .any(|known| known.page == page && known.is_here(off))
}

fn matching(typed: &str) -> Option<Vec<&'static Known>> {
    let typed = typed.to_lowercase();
    let words = typed.split_whitespace().collect::<Vec<_>>();
    (!words.is_empty()).then(|| {
        KNOWN
            .iter()
            .filter(|known| {
                let (page, _) = known.page.shown();
                let about = format!("{page} {} {} {}", known.section, known.name, known.words)
                    .to_lowercase();
                words.iter().all(|word| about.contains(word))
            })
            .collect()
    })
}

pub(super) fn look_for(typed: &str, off: &[&str], cx: &mut App) -> Option<Vec<Page>> {
    let mut found = matching(typed);
    if let Some(found) = &mut found {
        found.retain(|known| known.is_here(off));
    }
    let pages = found
        .as_ref()
        .map(|found| found.iter().map(|known| known.page).collect());
    cx.set_global(Wanted(found));
    pages
}

pub fn show_everything(cx: &mut App) {
    cx.set_global(Wanted(None));
}

fn is_wanted(is_it: impl Fn(&Known) -> bool, cx: &App) -> bool {
    match cx.try_global::<Wanted>() {
        Some(Wanted(Some(found))) => {
            found.iter().any(|known| is_it(known)) || !KNOWN.iter().any(is_it)
        }
        _ => true,
    }
}

pub fn searching(cx: &App) -> bool {
    matches!(cx.try_global(), Some(Wanted(Some(_))))
}

pub fn is_in_the_file(name: &str) -> bool {
    KNOWN
        .iter()
        .any(|known| known.name == name && known.key.is_some())
}

pub fn found_in_the_file(cx: &App) -> Vec<(&'static str, &'static str)> {
    match cx.try_global() {
        Some(Wanted(Some(found))) => found
            .iter()
            .filter_map(|known| Some((known.name, known.key?)))
            .collect(),
        _ => Vec::new(),
    }
}

pub fn section(title: &str, cx: &App) -> bool {
    is_wanted(|known| known.section == title, cx)
}

pub fn setting(name: &str, cx: &App) -> bool {
    is_wanted(|known| known.name == name, cx)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::agents::Agent;
    use crate::settings::{EditorSettings, Settings};
    use crate::setup::Kind;

    pub fn search(typed: &str, cx: &mut App) {
        look_for(typed, &[], cx);
    }

    const PAGES: [&str; 9] = [
        include_str!("../preferences.rs"),
        include_str!("look.rs"),
        include_str!("text.rs"),
        include_str!("../beacon_settings.rs"),
        include_str!("../alert_settings.rs"),
        include_str!("../browser_settings.rs"),
        include_str!("../updater.rs"),
        include_str!("../setup.rs"),
        include_str!("../setup/connection.rs"),
    ];

    fn named_after(start: &str) -> Vec<&'static str> {
        PAGES
            .iter()
            .flat_map(|page| page.split(start).skip(1))
            .filter_map(|rest| rest.split('"').next())
            .collect()
    }

    #[test]
    fn every_setting_can_be_found() {
        for name in named_after(" setting(\"")
            .into_iter()
            .chain(named_after("(setting(\""))
            .chain(EditorSettings::FLAGS.map(|(name, _)| name))
            .chain(Agent::ALL.map(Agent::name))
            .chain(Kind::ALL.map(Kind::name))
        {
            assert!(
                KNOWN.iter().any(|known| known.name == name),
                "a search in Settings does not know {name}"
            );
        }
        for title in named_after("settings_section(\"") {
            assert!(
                KNOWN.iter().any(|known| known.section == title),
                "a search in Settings does not know the section {title}"
            );
        }
    }

    #[test]
    fn the_guide_to_the_settings_file_names_every_setting() {
        let guide = include_str!("../../../docs/settings.md");
        let described = |key: &str| guide.contains(&format!("| `{key}` |"));
        let settings = serde_json::to_value(Settings::default()).unwrap();
        for (name, value) in settings.as_object().unwrap() {
            let inner = value.as_object().filter(|_| {
                ["editor", "language", "custom", "workspaces", "discord"].contains(&name.as_str())
            });
            let keys = match inner {
                Some(inner) => inner.keys().map(|key| format!("{name}.{key}")).collect(),
                None => vec![name.clone()],
            };
            for key in keys {
                assert!(described(&key), "docs/settings.md does not describe {key}");
            }
        }
        for key in KNOWN.iter().filter_map(|known| known.key) {
            let key = key.split(' ').next().unwrap();
            assert!(described(key), "docs/settings.md does not describe {key}");
        }
    }

    #[test]
    fn a_page_goes_when_everything_on_it_is_turned_off() {
        assert!(has_settings(Page::Alerts, &["web", "strata"]));
        assert!(!has_settings(Page::Alerts, &["beacon"]));
        assert!(has_settings(Page::Web, &["web"]));
        assert!(!has_settings(Page::Web, &["web", "strata"]));
        assert!(has_settings(Page::Agents, &["beacon"]));
        let here = |typed| {
            matching(typed)
                .unwrap()
                .iter()
                .any(|known| known.is_here(&["beacon"]))
        };
        assert!(here("word wrap") && !here("startup") && !here("phone"));
    }

    #[test]
    fn words_match_names_pages_and_what_people_call_them() {
        let names = |typed| {
            matching(typed)
                .unwrap()
                .iter()
                .map(|known| known.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names("WRAP"), ["Word wrap"]);
        assert_eq!(names("blame"), ["Who changed the line"]);
        assert_eq!(names("scrollback"), ["Lines kept"]);
        assert_eq!(names("terminal font"), ["Text size"]);
        assert_eq!(names("editor format save"), ["Format on save"]);
        assert!(names("nothing like it").is_empty());
        assert!(matching("  ").is_none());
    }
}
