use super::Page;
use gpui_kit::{App, Global};

struct Known {
    page: Page,
    section: &'static str,
    name: &'static str,
    words: &'static str,
    key: Option<&'static str>,
}

const fn known(
    page: Page,
    section: &'static str,
    name: &'static str,
    words: &'static str,
) -> Known {
    Known {
        page,
        section,
        name,
        words,
        key: None,
    }
}

const fn filed(name: &'static str, words: &'static str, key: &'static str) -> Known {
    Known {
        key: Some(key),
        ..known(Page::General, FILE, name, words)
    }
}

const ALERTS: &str = "Alerts and the pill";
const FILE: &str = "Settings file";
const SHARED: &str = "Shown from every workspace";

const KNOWN: &[Known] = &[
    known(
        Page::General,
        "Look",
        "Appearance",
        "theme dark light colours mode",
    ),
    known(
        Page::General,
        "Look",
        "Zoom",
        "size scale bigger smaller interface",
    ),
    known(
        Page::General,
        "Terminal",
        "Program",
        "shell powershell bash command prompt",
    ),
    known(
        Page::General,
        "Terminal",
        "Text size",
        "font bigger smaller zoom",
    ),
    known(
        Page::General,
        "Windows Explorer",
        "Open with Lattice",
        "right click context menu files folders",
    ),
    known(
        Page::General,
        FILE,
        FILE,
        "json config advanced more every option",
    ),
    filed(
        "Reuse preview tabs",
        "tabs open files diffs links share",
        "reuse_preview_tabs",
    ),
    filed(
        "Lines kept",
        "terminal scrollback history memory",
        "terminal_history",
    ),
    filed(
        "Closed workspaces kept",
        "reopen recent remember how many",
        "workspaces.closed_kept",
    ),
    filed(
        "Indent guides",
        "editor indentation vertical lines",
        "editor.indent_guides",
    ),
    filed(
        "Sticky headers",
        "editor scroll function class name stays top",
        "editor.sticky_headers",
    ),
    filed("Line numbers", "editor gutter", "editor.line_numbers"),
    filed(
        "Close brackets and quotes",
        "editor auto closing pairs typing",
        "editor.auto_close",
    ),
    filed(
        "Coloured brackets",
        "editor bracket pair colors rainbow",
        "editor.brackets",
    ),
    filed(
        "Without the app",
        "beacon inside lattice closed",
        "beacon_inside",
    ),
    filed(
        "Call it stalled after",
        "beacon minutes stuck quiet",
        "stall_minutes in Beacon's config.json",
    ),
    filed(
        "Clear finished after",
        "beacon minutes remove done sessions",
        "clear_finished_minutes in Beacon's config.json",
    ),
    filed(
        "Name the project on Discord",
        "mod profile activity presence folder privacy",
        "discord_project",
    ),
    filed(
        "While one waits, tell me",
        "alerts remind again repeat minutes notifications",
        "remind_minutes",
    ),
    filed(
        "While nothing needs me",
        "alerts pill transparent opacity solid idle",
        "pill_idle_percent",
    ),
    filed(
        "Close it when unused for",
        "alerts start quit exit minutes idle",
        "quit_unused_minutes",
    ),
    known(
        Page::Editor,
        "Text in files",
        "Size of the text",
        "font bigger smaller zoom",
    ),
    known(
        Page::Editor,
        "Text in files",
        "Word wrap",
        "long lines soft wrapping",
    ),
    known(
        Page::Editor,
        "Text in files",
        "Whitespace",
        "spaces tabs dots invisible characters",
    ),
    known(
        Page::Editor,
        "Text in files",
        "Who changed the line",
        "git blame author commit",
    ),
    known(
        Page::Editor,
        "Text in files",
        "Minimap",
        "overview scroll small",
    ),
    known(
        Page::Editor,
        "Saving",
        "Save files",
        "autosave automatic by hand after a pause leaving",
    ),
    known(
        Page::Editor,
        "Saving",
        "Format on save",
        "formatter tidy language server",
    ),
    known(
        Page::Editor,
        "Saving",
        "Organise imports on save",
        "sort unused language server",
    ),
    known(
        Page::Editor,
        "Code help",
        "Types and names in the code",
        "inlay hints parameters language server",
    ),
    known(
        Page::Editor,
        "Code help",
        "Code lens",
        "references uses count language server",
    ),
    known(
        Page::Agents,
        "Agents",
        "Claude Code",
        "arguments command line flags",
    ),
    known(
        Page::Agents,
        "Agents",
        "Codex",
        "arguments command line flags",
    ),
    known(
        Page::Agents,
        "Agents",
        "Antigravity",
        "arguments command line flags",
    ),
    known(
        Page::Beacon,
        "Beacon",
        "Beacon runs",
        "where engine status running",
    ),
    known(
        Page::Beacon,
        "Beacon",
        "Connected agents",
        "connect disconnect repair hooks claude codex antigravity copilot",
    ),
    known(
        Page::Beacon,
        "Beacon",
        "Another Claude folder",
        "account config directory add",
    ),
    known(
        Page::Beacon,
        "Beacon",
        "Headless sessions",
        "hold requests answer unattended",
    ),
    known(
        Page::Beacon,
        "Beacon",
        "When I am away",
        "phone push notifications alerts",
    ),
    known(
        Page::Beacon,
        "Beacon",
        "Send it through",
        "phone away ntfy webhook address",
    ),
    known(
        Page::Beacon,
        "Beacon",
        "Access token",
        "phone away ntfy webhook password",
    ),
    known(
        Page::Beacon,
        "Beacon",
        "Away means idle for",
        "phone minutes test",
    ),
    known(
        Page::Alerts,
        ALERTS,
        "Notify me",
        "notifications sound finishes needs me",
    ),
    known(
        Page::Alerts,
        ALERTS,
        "Show the pill",
        "opens size transparent opacity overlay",
    ),
    known(Page::Alerts, ALERTS, "It opens", "pill click hover point"),
    known(Page::Alerts, ALERTS, "Its size", "pill small medium large"),
    known(
        Page::Alerts,
        ALERTS,
        "Its place",
        "pill position location corner screen top bottom left right notification",
    ),
    known(
        Page::Alerts,
        ALERTS,
        "Shortcut everywhere",
        "global hotkey keys keyboard",
    ),
    known(
        Page::Alerts,
        ALERTS,
        "Start Lattice",
        "startup sign in login launch boot close unused",
    ),
    known(
        Page::Alerts,
        ALERTS,
        "When I close Lattice",
        "tray background keep running quit exit",
    ),
    known(
        Page::Browser,
        "Browser",
        "Open links in",
        "web edge chrome firefox default",
    ),
    known(
        Page::Browser,
        "Browser",
        "New web tab shows",
        "start page home page",
    ),
    known(
        Page::Browser,
        "Browser",
        "Suggest addresses from",
        "bookmarks history profile privacy",
    ),
    known(
        Page::Browser,
        "Web tabs",
        "Home page",
        "address start web browser",
    ),
    known(Page::Strata, "Strata", "Address", "server url notes"),
    known(
        Page::Strata,
        "Strata",
        "Notes",
        "account connect disconnect sign out",
    ),
    known(
        Page::Workspaces,
        "Workspaces",
        "Keep them apart",
        "separate projects isolate sessions agents together",
    ),
    known(
        Page::Workspaces,
        "Workspaces",
        "Closed ones keep their sessions",
        "history hide separate",
    ),
    known(
        Page::Workspaces,
        "Workspaces",
        "Show sessions of no workspace",
        "history other folders unclaimed",
    ),
    known(
        Page::Workspaces,
        "Workspaces",
        "Strip at the top",
        "tabs layouts bar hidden switcher",
    ),
    known(
        Page::Workspaces,
        "Workspaces",
        "Alerts from the others",
        "notifications pill needs me",
    ),
    known(
        Page::Workspaces,
        "Workspaces",
        "Dot when another needs me",
        "mark status bar amber waiting",
    ),
    known(Page::Workspaces, SHARED, "Groups", "share all"),
    known(
        Page::Workspaces,
        SHARED,
        "Recent alerts",
        "share all notifications",
    ),
    known(
        Page::Workspaces,
        SHARED,
        "Folder lists",
        "share all projects",
    ),
    known(
        Page::Workspaces,
        SHARED,
        "Tabs and sessions in search",
        "share all find",
    ),
    known(
        Page::Workspaces,
        SHARED,
        "Round table",
        "share all agents councils",
    ),
    known(Page::Workspaces, SHARED, "Dev suite", "share all services"),
    known(
        Page::Folders,
        "Folders",
        "Folders",
        "projects list add remove first",
    ),
    known(
        Page::Customise,
        "Customise",
        "Customise Lattice",
        "features integrations shortcuts keys keyboard rail mods",
    ),
    known(Page::About, "About", "Version", "update look install"),
    known(
        Page::About,
        "About",
        "Look by itself",
        "automatic updates check github",
    ),
    known(
        Page::About,
        "About",
        "Licence",
        "license third-party notices privacy source code open",
    ),
];

struct Wanted(Option<Vec<&'static Known>>);

impl Global for Wanted {}

fn matching(typed: &str) -> Option<Vec<&'static Known>> {
    let typed = typed.to_lowercase();
    let words = typed.split_whitespace().collect::<Vec<_>>();
    (!words.is_empty()).then(|| {
        KNOWN
            .iter()
            .filter(|known| cfg!(windows) || known.section != "Windows Explorer")
            .filter(|known| {
                let (page, _) = known.page.shown();
                let about = format!("{page} {} {} {}", known.section, known.name, known.words)
                    .to_lowercase();
                words.iter().all(|word| about.contains(word))
            })
            .collect()
    })
}

pub(super) fn look_for(typed: &str, cx: &mut App) -> Option<Vec<Page>> {
    let found = matching(typed);
    let pages = found
        .as_ref()
        .map(|found| found.iter().map(|known| known.page).collect());
    cx.set_global(Wanted(found));
    pages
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
mod tests {
    use super::*;
    use crate::agents::Agent;
    use crate::settings::{EditorSettings, Settings};

    const PAGES: [&str; 5] = [
        include_str!("../preferences.rs"),
        include_str!("../beacon_settings.rs"),
        include_str!("../alert_settings.rs"),
        include_str!("../browser_settings.rs"),
        include_str!("../updater.rs"),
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
                ["editor", "language", "debug", "custom", "workspaces"].contains(&name.as_str())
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
