use crate::docks::{Area, End};
use crate::settings::{Accent, Appearance, Colour, OwnTheme, Settings, ThemeName};
use crate::{features, files, mods};
use gpui_kit::{Keystroke, OperatingSystem};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Component, Path};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Custom {
    pub off: BTreeSet<String>,
    #[serde(default = "mods_that_were_on")]
    pub built_in_mods: BTreeSet<String>,
    pub duet_apart: bool,
    pub rail: Vec<String>,
    pub shortcuts: BTreeMap<String, String>,
    pub mods: BTreeMap<String, String>,
    pub areas: BTreeMap<String, Area>,
    pub ends: BTreeMap<String, End>,
}

fn mods_that_were_on() -> BTreeSet<String> {
    ["slate", "strata"].map(str::to_owned).into()
}

impl Custom {
    pub fn before_mods() -> Self {
        Self {
            built_in_mods: mods_that_were_on(),
            ..Self::default()
        }
    }

    pub fn set_duet_apart(&mut self) -> bool {
        let joined = !self.duet_apart;
        if joined && self.on("slate") {
            self.switch("duet", true);
        }
        self.duet_apart = true;
        joined
    }

    pub fn on(&self, feature: &str) -> bool {
        !self.off.contains(feature)
            && (!features::is_mod(feature) || self.built_in_mods.contains(feature))
    }

    pub fn switch(&mut self, feature: &str, on: bool) {
        if on {
            self.off.remove(feature);
        }
        match (features::is_mod(feature), on) {
            (true, true) => self.built_in_mods.insert(feature.to_owned()),
            (true, false) => self.built_in_mods.remove(feature),
            (false, true) => false,
            (false, false) => self.off.insert(feature.to_owned()),
        };
    }

    pub fn area(&self, panel: &str) -> Area {
        self.areas
            .get(panel)
            .copied()
            .unwrap_or_else(|| Area::standard(panel))
    }
}

pub struct Shortcut {
    pub action: &'static str,
    pub label: &'static str,
    pub keys: &'static [&'static str],
}

const fn shortcut(
    action: &'static str,
    label: &'static str,
    keys: &'static [&'static str],
) -> Shortcut {
    Shortcut {
        action,
        label,
        keys,
    }
}

pub const SHORTCUTS: &[Shortcut] = &[
    shortcut(
        "lattice::Search",
        "Search everything",
        &["ctrl-k", "ctrl-shift-k"],
    ),
    shortcut("lattice::RunCommand", "Run a command", &["ctrl-shift-p"]),
    shortcut(
        "lattice::NewSession",
        "New tab",
        &["ctrl-n", "ctrl-shift-n"],
    ),
    shortcut(
        "lattice::AskAgent",
        "Ask an agent",
        &["ctrl-i", "ctrl-alt-i"],
    ),
    shortcut(
        "lattice::AddToMessage",
        "Add the open item or selection to your message",
        &["alt-k"],
    ),
    shortcut(
        "lattice::OpenSelected",
        "Open the selected text in the browser",
        &["ctrl-alt-g"],
    ),
    shortcut(
        "lattice::TurnSession",
        "Switch between the conversation and its terminal",
        &["ctrl-shift-i"],
    ),
    shortcut("lattice::ShowBoard", "Go to the board", &["ctrl-shift-d"]),
    shortcut("lattice::AskAside", "Ask a side question", &[]),
    shortcut("lattice::CallSession", "Call the agent or hang up", &[]),
    shortcut("lattice::CopySession", "Copy session", &[]),
    shortcut(
        "lattice::NewTerminal",
        "New terminal",
        &["ctrl-t", "ctrl-alt-t"],
    ),
    shortcut(
        "lattice::ReopenTab",
        "Reopen the last closed tab",
        &["ctrl-shift-t"],
    ),
    shortcut(
        "lattice::CloseTab",
        "Close the tab",
        &["ctrl-w", "ctrl-shift-w"],
    ),
    shortcut("lattice::RecentTab", "Last used tab", &["ctrl-tab"]),
    shortcut(
        "lattice::EarlierTab",
        "Cycle through recently used tabs",
        &["ctrl-shift-tab"],
    ),
    shortcut("lattice::NextTab", "Next tab", &["ctrl-pagedown"]),
    shortcut("lattice::PreviousTab", "Previous tab", &["ctrl-pageup"]),
    shortcut("lattice::GoBack", "Go back", &["alt-left"]),
    shortcut("lattice::GoForward", "Go forward", &["alt-right"]),
    shortcut(
        "lattice::TogglePanel",
        "Show or hide the left side",
        &["ctrl-b", "ctrl-shift-b"],
    ),
    shortcut(
        "lattice::ToggleNotes",
        "Show or hide notes",
        &["ctrl-j", "ctrl-shift-j"],
    ),
    shortcut(
        "lattice::SendToStrata",
        "Send the selection to Strata",
        &["ctrl-shift-y"],
    ),
    shortcut(
        "lattice::QuickOpen",
        "Open a file by name",
        &["ctrl-p", "ctrl-alt-p"],
    ),
    shortcut("lattice::SearchFiles", "Search in files", &["ctrl-shift-f"]),
    shortcut("lattice::NextResult", "Next search result", &["f4"]),
    shortcut(
        "lattice::PreviousResult",
        "Previous search result",
        &["shift-f4"],
    ),
    shortcut("lattice::ShowSessions", "Show sessions", &["ctrl-shift-s"]),
    shortcut("lattice::ShowFiles", "Show files", &["ctrl-shift-e"]),
    shortcut("lattice::ShowGit", "Show Git", &["ctrl-shift-g"]),
    shortcut("lattice::ShowScripts", "Show scripts", &["ctrl-shift-r"]),
    shortcut("lattice::Save", "Save the open file", &["ctrl-s"]),
    shortcut("lattice::SaveAll", "Save all files", &["ctrl-alt-s"]),
    shortcut(
        "lattice::SplitRight",
        "Split right, or down in a tall window",
        &["ctrl-\\", "ctrl-alt-\\"],
    ),
    shortcut(
        "lattice::SplitDown",
        "Split down, or right in a tall window",
        &["ctrl-|", "ctrl-shift-\\"],
    ),
    shortcut(
        "lattice::FocusLeft",
        "Go to the pane on the left",
        &["ctrl-alt-left"],
    ),
    shortcut(
        "lattice::FocusRight",
        "Go to the pane on the right",
        &["ctrl-alt-right"],
    ),
    shortcut("lattice::FocusUp", "Go to the pane above", &["ctrl-alt-up"]),
    shortcut(
        "lattice::FocusDown",
        "Go to the pane below",
        &["ctrl-alt-down"],
    ),
    shortcut("lattice::MoveAcross", "Move the tab to the other side", &[]),
    shortcut("lattice::EvenPanes", "Equalise panes", &[]),
    shortcut("lattice::PinTab", "Pin or unpin the tab", &[]),
    shortcut("lattice::DuplicateTab", "Duplicate the tab", &[]),
    shortcut("lattice::NewTabGroup", "New tab group", &[]),
    shortcut(
        "lattice::SideBySide",
        "Show the tab group side by side",
        &[],
    ),
    shortcut("lattice::Ungroup", "Ungroup the tabs", &[]),
    shortcut("lattice::CloseOthers", "Close other tabs", &[]),
    shortcut("lattice::CloseRight", "Close tabs to the right", &[]),
    shortcut("lattice::CloseAll", "Close every tab in the pane", &[]),
    shortcut("lattice::ShowGroups", "Show groups", &["ctrl-shift-u"]),
    shortcut("lattice::NewGroup", "New group", &[]),
    shortcut("lattice::GroupOpenTabs", "Group the open tabs", &[]),
    shortcut("lattice::ShowTable", "Round table", &[]),
    shortcut("lattice::ShowOverview", "Overview", &[]),
    shortcut("lattice::ShowUsage", "Usage", &[]),
    shortcut("lattice::ShowStrata", "Open Strata", &[]),
    shortcut("lattice::NewNote", "New note", &[]),
    shortcut("lattice::NewWebTab", "New web tab", &[]),
    shortcut("lattice::SavePage", "Bookmark the page", &["ctrl-d"]),
    shortcut(
        "lattice::ToggleBookmarks",
        "Show or hide the bookmark bar",
        &["ctrl-alt-d"],
    ),
    shortcut(
        "lattice::ZoomIn",
        "Zoom in",
        &["ctrl-=", "ctrl-+", "ctrl-shift-="],
    ),
    shortcut("lattice::ZoomOut", "Zoom out", &["ctrl--"]),
    shortcut("lattice::ZoomReset", "Normal size", &["ctrl-0"]),
    shortcut("lattice::ShowPreferences", "Settings", &[]),
    shortcut("lattice::ShowCustomise", "Customise", &[]),
    shortcut("lattice::SetUpAgents", "Set up your agents", &[]),
    shortcut("lattice::TakeTour", "Take the tour", &[]),
    shortcut(
        "lattice::SwitchWorkspace",
        "Switch or arrange workspaces",
        &["ctrl-alt-l"],
    ),
    shortcut("lattice::NewWorkspace", "Open a workspace", &["ctrl-alt-n"]),
    shortcut(
        "lattice::NewWindow",
        "Open a workspace in a new window",
        &["ctrl-alt-shift-n"],
    ),
    shortcut(
        "lattice::MoveWorkspaceOut",
        "Move the workspace to its own window",
        &["ctrl-alt-m"],
    ),
    shortcut(
        "lattice::MoveTabOut",
        "Move the tab to its own window",
        &["ctrl-alt-shift-m"],
    ),
    shortcut("lattice::NewScratch", "New scratch workspace", &[]),
    shortcut(
        "lattice::QuitLattice",
        "Quit and restore all windows next time",
        &[],
    ),
    shortcut(
        "lattice::ShowEverything",
        "Show sessions from this workspace or all workspaces",
        &[],
    ),
    shortcut(
        "lattice::NextWorkspace",
        "Next workspace",
        &["ctrl-alt-pagedown"],
    ),
    shortcut(
        "lattice::PreviousWorkspace",
        "Previous workspace",
        &["ctrl-alt-pageup"],
    ),
    shortcut(
        "lattice::CloseWorkspace",
        "Close workspace",
        &["ctrl-alt-w"],
    ),
    shortcut("lattice::RenameWorkspace", "Rename workspace", &[]),
    shortcut(
        "lattice::AddWorkspaceFolder",
        "Add a folder to the workspace",
        &[],
    ),
    shortcut(
        "lattice::ToggleRight",
        "Show or hide the right side",
        &["ctrl-alt-b"],
    ),
    shortcut(
        "lattice::ToggleBottom",
        "Show or hide the bottom area",
        &["ctrl-`"],
    ),
    shortcut(
        "lattice::NewBottomTerminal",
        "New terminal at the bottom",
        &["ctrl-shift-`", "ctrl-~"],
    ),
    shortcut("lattice::ResetLayout", "Reset the layout", &[]),
];

pub const FILE_SHORTCUTS: &[Shortcut] = &[
    shortcut("editor::Find", "Find in the file", &["ctrl-f"]),
    shortcut("editor::Replace", "Replace in the file", &["ctrl-h"]),
    shortcut("editor::FindNext", "Next match", &["f3"]),
    shortcut("editor::FindPrevious", "Previous match", &["shift-f3"]),
    shortcut("editor::GoToLine", "Go to line", &["ctrl-g"]),
    shortcut("editor::ToggleWordWrap", "Word wrap", &["alt-z"]),
    shortcut(
        "editor::TogglePreview",
        "Preview or source",
        &["ctrl-shift-v"],
    ),
    shortcut("editor::NextChange", "Next change", &["alt-f5"]),
    shortcut(
        "editor::PreviousChange",
        "Previous change",
        &["shift-alt-f5"],
    ),
    shortcut(
        "editor::NextAgentChange",
        "Next change by an agent",
        &["alt-j"],
    ),
    shortcut(
        "editor::PreviousAgentChange",
        "Previous change by an agent",
        &["shift-alt-j"],
    ),
    shortcut(
        "editor::KeepAgentChange",
        "Keep the agent's change here",
        &["alt-enter"],
    ),
    shortcut(
        "editor::UndoAgentChange",
        "Undo the agent's change here",
        &["shift-alt-enter"],
    ),
    shortcut(
        "editor::WriteNote",
        "Write a note to the agent",
        &["shift-alt-k"],
    ),
    shortcut(
        "editor::CompareWithCommit",
        "Compare with the last commit",
        &[],
    ),
    shortcut("editor::FormatJson", "Format file", &["shift-alt-f"]),
    shortcut("lattice::Definition", "Go to definition", &["f12"]),
    shortcut("lattice::PeekDefinition", "Peek definition", &["alt-f12"]),
    shortcut("lattice::TypeDefinition", "Go to type definition", &[]),
    shortcut(
        "lattice::Implementation",
        "Go to implementation",
        &["ctrl-f12"],
    ),
    shortcut("lattice::References", "Find references", &["shift-f12"]),
    shortcut("lattice::PeekReferences", "Peek references", &[]),
    shortcut("lattice::Rename", "Rename symbol", &["f2"]),
    shortcut("lattice::QuickFix", "Quick fix", &["ctrl-."]),
    shortcut(
        "lattice::OrganiseImports",
        "Organise imports",
        &["shift-alt-o"],
    ),
    shortcut("lattice::Suggest", "Suggestions", &["ctrl-space"]),
    shortcut("lattice::NextProblem", "Next problem", &["f8"]),
    shortcut(
        "lattice::PreviousProblem",
        "Previous problem",
        &["shift-f8"],
    ),
    shortcut("lattice::Problems", "Show problems", &["ctrl-shift-m"]),
    shortcut(
        "lattice::FileSymbols",
        "Go to symbol in file",
        &["ctrl-shift-o"],
    ),
    shortcut(
        "lattice::ProjectSymbols",
        "Go to symbol in project",
        &["ctrl-alt-o"],
    ),
];

pub const EDITOR_SHORTCUTS: &[Shortcut] = &[
    shortcut(
        "editor::SelectNextMatch",
        "Select the next match",
        &["ctrl-d"],
    ),
    shortcut(
        "editor::SelectAllMatches",
        "Select every match",
        &["ctrl-shift-l"],
    ),
    shortcut(
        "input::AddCursorAbove",
        "Add a cursor above",
        &["ctrl-alt-shift-up"],
    ),
    shortcut(
        "input::AddCursorBelow",
        "Add a cursor below",
        &["ctrl-alt-shift-down"],
    ),
    shortcut("editor::MoveLineUp", "Move the line up", &["alt-up"]),
    shortcut("editor::MoveLineDown", "Move the line down", &["alt-down"]),
    shortcut("editor::CopyLineUp", "Copy the line up", &["shift-alt-up"]),
    shortcut(
        "editor::CopyLineDown",
        "Copy the line down",
        &["shift-alt-down"],
    ),
    shortcut("editor::DeleteLine", "Delete the line", &["ctrl-shift-k"]),
    shortcut(
        "editor::InsertLineBelow",
        "Insert a line below",
        &["ctrl-enter"],
    ),
    shortcut(
        "editor::InsertLineAbove",
        "Insert a line above",
        &["ctrl-shift-enter"],
    ),
    shortcut("editor::ToggleComment", "Comment or uncomment", &["ctrl-/"]),
    shortcut("editor::SelectLine", "Select the line", &["ctrl-l"]),
    shortcut(
        "editor::SelectMore",
        "Expand selection",
        &["shift-alt-right"],
    ),
    shortcut(
        "editor::SelectLess",
        "Shrink selection",
        &["shift-alt-left"],
    ),
    shortcut("editor::JoinLines", "Join lines", &[]),
    shortcut("editor::JumpToBracket", "Jump to the bracket", &["ctrl-m"]),
    shortcut("editor::Fold", "Fold", &["ctrl-shift-[", "ctrl-{"]),
    shortcut("editor::Unfold", "Unfold", &["ctrl-shift-]", "ctrl-}"]),
    shortcut("editor::FoldAll", "Fold all", &["ctrl-alt-["]),
    shortcut("editor::UnfoldAll", "Unfold all", &["ctrl-alt-]"]),
    shortcut("input::Redo", "Redo", &["ctrl-shift-z"]),
];

pub const TERMINAL_SHORTCUTS: &[Shortcut] = &[
    shortcut(
        "terminal::Find",
        "Find in a terminal, conversation or page",
        &["ctrl-f"],
    ),
    shortcut(
        "terminal::PreviousCommand",
        "Previous command or message from you",
        &["ctrl-up"],
    ),
    shortcut(
        "terminal::NextCommand",
        "Next command or message from you",
        &["ctrl-down"],
    ),
    shortcut(
        "terminal::CopyOutput",
        "Copy the output of the last command",
        &[],
    ),
    shortcut("terminal::RunAgain", "Run the last command again", &[]),
    shortcut(
        "terminal::ShowProblems",
        "Show problems in terminal output",
        &["ctrl-shift-m"],
    ),
    shortcut(
        "terminal::SelectAll",
        "Select everything in the terminal",
        &["ctrl-shift-a"],
    ),
    shortcut("terminal::Clear", "Clear the terminal", &["ctrl-shift-l"]),
];

pub const FIXED: [&str; 9] = [
    "ctrl-1", "ctrl-2", "ctrl-3", "ctrl-4", "ctrl-5", "ctrl-6", "ctrl-7", "ctrl-8", "ctrl-9",
];

pub const WORKSPACES: [&str; 9] = [
    "ctrl-alt-1",
    "ctrl-alt-2",
    "ctrl-alt-3",
    "ctrl-alt-4",
    "ctrl-alt-5",
    "ctrl-alt-6",
    "ctrl-alt-7",
    "ctrl-alt-8",
    "ctrl-alt-9",
];

pub const GROUPS: [&str; 9] = [
    "ctrl-shift-1",
    "ctrl-shift-2",
    "ctrl-shift-3",
    "ctrl-shift-4",
    "ctrl-shift-5",
    "ctrl-shift-6",
    "ctrl-shift-7",
    "ctrl-shift-8",
    "ctrl-shift-9",
];

pub fn keys_of(shortcut: &Shortcut, custom: &Custom) -> Vec<String> {
    match custom.shortcuts.get(shortcut.action) {
        Some(keys) => Some(keys.clone())
            .filter(|keys| !keys.is_empty())
            .into_iter()
            .collect(),
        None => shortcut.keys.iter().map(|&keys| keys.to_owned()).collect(),
    }
}

pub fn keystroke(keys: &str) -> Option<Keystroke> {
    Keystroke::parse_with_os(keys, OperatingSystem::Windows).ok()
}

pub fn can_be_bound(pressed: &Keystroke) -> bool {
    let function = pressed
        .key
        .strip_prefix('f')
        .is_some_and(|number| number.parse::<u8>().is_ok());
    pressed.modifiers.control || pressed.modifiers.alt || function
}

pub fn valid_keys(keys: &str) -> bool {
    keys.split_whitespace().count() == 1 && keystroke(keys).is_some_and(|keys| can_be_bound(&keys))
}

pub fn reaches_the_terminal(keys: &str) -> bool {
    matches!(keys, "f4" | "shift-f4" | "alt-left" | "alt-right")
        || keys.strip_prefix("ctrl-").is_some_and(|key| {
            key.len() == 1 && key.chars().all(|c| c.is_ascii_alphabetic() || c == '\\')
        })
}

pub fn clashes(bound: &[(String, String)]) -> BTreeMap<String, Vec<String>> {
    let mut by_keys = BTreeMap::<String, Vec<String>>::new();
    for (name, keys) in bound {
        by_keys.entry(keys.clone()).or_default().push(name.clone());
    }
    by_keys.retain(|_, names| names.len() > 1);
    by_keys
}

pub fn in_order<'a>(standard: &[&'a str], saved: &[String]) -> Vec<&'a str> {
    let mut order = saved
        .iter()
        .filter_map(|key| standard.iter().copied().find(|known| known == key))
        .collect::<Vec<_>>();
    for (at, key) in standard.iter().enumerate() {
        if !order.contains(key) {
            let after = standard[..at]
                .iter()
                .rev()
                .find_map(|before| order.iter().position(|known| known == before));
            order.insert(after.map_or(0, |at| at + 1), key);
        }
    }
    order
}

pub fn moved(order: &[&str], key: &str, onto: &str) -> Vec<String> {
    let mut next = order.iter().map(|&key| key.to_owned()).collect::<Vec<_>>();
    let place = |wanted: &str| order.iter().position(|&key| key == wanted);
    if let (Some(from), Some(to)) = (place(key), place(onto)) {
        let taken = next.remove(from);
        next.insert(to, taken);
    }
    next
}

pub fn dropped(order: &[&str], key: &str, onto: Option<&str>) -> Vec<String> {
    match onto {
        Some(onto) => moved(order, key, onto),
        None => order
            .iter()
            .filter(|&&known| known != key)
            .chain([&key])
            .map(|&key| key.to_owned())
            .collect(),
    }
}

pub fn landing<'a>(order: &[&'a str], key: &str, onto: &str, after: bool) -> Option<&'a str> {
    let place = |wanted: &str| order.iter().position(|&known| known == wanted);
    let (from, to) = (place(key)?, place(onto)?);
    order
        .get(match (from < to, after) {
            (true, false) => to - 1,
            (false, true) if from != to => to + 1,
            _ => to,
        })
        .copied()
}

pub fn arranged<'a>(mut ids: Vec<&'a str>, saved: &[String]) -> Vec<&'a str> {
    let places = saved
        .iter()
        .enumerate()
        .map(|(at, id)| (id.as_str(), at))
        .collect::<HashMap<_, _>>();
    ids.sort_by_key(|id| places.get(id).copied());
    ids
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Bundle {
    pub lattice_customisation: u32,
    pub custom: Custom,
    pub appearance: Appearance,
    #[serde(default)]
    pub theme: ThemeName,
    #[serde(default)]
    pub own_theme: OwnTheme,
    #[serde(default)]
    pub accent: Accent,
    #[serde(default)]
    pub your_messages: Option<Colour>,
    #[serde(default)]
    pub your_words: Option<Colour>,
    pub terminal_font_size: f32,
    pub mods: BTreeMap<String, BTreeMap<String, String>>,
}

pub fn bundle(settings: &Settings, folder: &Path) -> Result<Bundle, String> {
    let mut found = BTreeMap::new();
    for entry in files::entries(folder) {
        if !entry.path().is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let files = mods::files(&entry.path())
            .map_err(|problem| format!("{name}: {problem}"))?
            .into_iter()
            .map(|(file, bytes)| {
                String::from_utf8(bytes)
                    .map(|text| (file.clone(), text))
                    .map_err(|_| format!("{name}/{file} is not a text file and cannot be exported"))
            })
            .collect::<Result<_, _>>()?;
        found.insert(name, files);
    }
    Ok(Bundle {
        lattice_customisation: 1,
        custom: settings.custom.clone(),
        appearance: settings.appearance,
        theme: settings.theme,
        own_theme: settings.own_theme,
        accent: settings.accent,
        your_messages: settings.your_messages,
        your_words: settings.your_words,
        terminal_font_size: settings.terminal_font_size,
        mods: found,
    })
}

pub fn restore(bundle: &Bundle, settings: &mut Settings, folder: &Path) -> Result<(), String> {
    for (name, files) in &bundle.mods {
        let target = folder.join(name);
        let written = (|| {
            if target.exists() {
                fs::remove_dir_all(&target)?;
            }
            for (file, text) in files {
                let path = target.join(file);
                fs::create_dir_all(path.parent().unwrap_or(&target))?;
                fs::write(path, text)?;
            }
            Ok::<_, std::io::Error>(())
        })();
        written.map_err(|error| format!("{name}: {error}"))?;
    }
    let mut agreed = std::mem::take(&mut settings.custom.mods);
    agreed.retain(|name, _| !bundle.mods.contains_key(name));
    settings.custom = Custom {
        mods: agreed,
        ..bundle.custom.clone()
    };
    settings.appearance = bundle.appearance;
    settings.theme = bundle.theme;
    settings.own_theme = bundle.own_theme;
    settings.accent = bundle.accent;
    settings.your_messages = bundle.your_messages;
    settings.your_words = bundle.your_words;
    settings.terminal_font_size = bundle.terminal_font_size.clamp(8., 28.);
    Ok(())
}

pub fn is_plain_name(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!(parts.next(), Some(Component::Normal(_)))
        && parts.next().is_none()
        && !name.ends_with(['.', ' '])
        && !name.contains([':', '\\'])
}

pub fn read_bundle(text: &str) -> Result<Bundle, String> {
    let bundle = serde_json::from_str::<Bundle>(text)
        .map_err(|error| format!("Not a Lattice customisation file: {error}"))?;
    if bundle.lattice_customisation != 1 {
        return Err("Requires a newer version of Lattice".to_owned());
    }
    for (name, files) in &bundle.mods {
        let inside = |file: &str| file.split('/').all(is_plain_name);
        if !is_plain_name(name) || !files.keys().all(|file| inside(file)) {
            return Err(format!(
                "The mod \"{name}\" includes a path outside its folder"
            ));
        }
    }
    Ok(bundle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_shortcuts_do_not_clash_and_a_changed_one_replaces_every_key() {
        let mut custom = Custom::default();
        let bound = |custom: &Custom| {
            SHORTCUTS
                .iter()
                .flat_map(|s| {
                    keys_of(s, custom)
                        .into_iter()
                        .map(|keys| (s.label.to_owned(), keys))
                })
                .collect::<Vec<_>>()
        };
        assert!(clashes(&bound(&custom)).is_empty());
        custom
            .shortcuts
            .insert("lattice::ShowGit".to_owned(), "ctrl-k".to_owned());
        assert_eq!(
            clashes(&bound(&custom))["ctrl-k"],
            ["Search everything", "Show Git"]
        );
        custom
            .shortcuts
            .insert("lattice::Search".to_owned(), String::new());
        assert!(clashes(&bound(&custom)).is_empty());
        assert!(reaches_the_terminal("ctrl-k"));
        assert!(valid_keys("ctrl-shift-u") && valid_keys("alt-f4") && valid_keys("f5"));
        assert!(!valid_keys("u") && !valid_keys("shift-u") && !valid_keys("ctrl-a ctrl-b"));
        for keys in ["ctrl-shift-k", "ctrl-tab", "ctrl-1", "alt-k", "f5"] {
            assert!(!reaches_the_terminal(keys), "{keys}");
        }
    }

    #[test]
    fn going_back_and_forward_leaves_its_keys_to_a_terminal() {
        for action in ["lattice::GoBack", "lattice::GoForward"] {
            let shortcut = SHORTCUTS.iter().find(|known| known.action == action);
            let keys = keys_of(shortcut.unwrap(), &Custom::default());
            assert!(keys.iter().all(|keys| reaches_the_terminal(keys)));
        }
    }

    #[test]
    fn a_saved_order_is_kept_and_new_entries_find_their_place() {
        let standard = ["sessions", "files", "git", "services"];
        let saved = ["git", "gone", "sessions", "services"].map(str::to_owned);
        assert_eq!(
            in_order(&standard, &saved),
            ["git", "sessions", "files", "services"]
        );
        assert_eq!(in_order(&standard, &[]), standard);
        assert_eq!(
            moved(&standard, "services", "files"),
            ["sessions", "services", "files", "git"]
        );
        assert_eq!(
            moved(&standard, "sessions", "git"),
            ["files", "git", "sessions", "services"]
        );
    }

    #[test]
    fn a_dropped_entry_takes_the_place_it_was_dropped_on_and_new_ones_come_first() {
        let order = ["a", "b", "c"];
        assert_eq!(dropped(&order, "a", Some("c")), ["b", "c", "a"]);
        assert_eq!(dropped(&order, "c", Some("a")), ["c", "a", "b"]);
        assert_eq!(dropped(&order, "a", None), ["b", "c", "a"]);
        assert_eq!(landing(&order, "a", "c", true), Some("c"));
        assert_eq!(landing(&order, "a", "c", false), Some("b"));
        assert_eq!(landing(&order, "c", "a", false), Some("a"));
        assert_eq!(landing(&order, "c", "a", true), Some("b"));
        assert_eq!(landing(&order, "a", "gone", true), None);
        let saved = ["c", "gone", "a"].map(str::to_owned);
        assert_eq!(
            arranged(vec!["a", "b", "c", "d"], &saved),
            ["b", "d", "c", "a"]
        );
    }

    #[test]
    fn an_exported_file_brings_everything_back_with_its_mods_turned_off() {
        let folder = std::env::temp_dir().join(format!("lattice-bundle-{}", std::process::id()));
        let (from, to) = (folder.join("from"), folder.join("to"));
        fs::create_dir_all(from.join("docs")).unwrap();
        fs::write(from.join("docs").join("mod.json"), r#"{"name": "Docs"}"#).unwrap();
        let mut settings = Settings {
            appearance: Appearance::Light,
            theme: ThemeName::Moss,
            your_messages: Some(Colour(0x2F_5FA8)),
            ..Settings::default()
        };
        settings.custom.off.insert("git".to_owned());
        settings
            .custom
            .mods
            .insert("docs".to_owned(), "agreed".to_owned());
        let text = serde_json::to_string(&bundle(&settings, &from).unwrap()).unwrap();
        let mut other = Settings::default();
        other
            .custom
            .mods
            .insert("mine".to_owned(), "kept".to_owned());
        other
            .custom
            .mods
            .insert("docs".to_owned(), "old".to_owned());
        restore(&read_bundle(&text).unwrap(), &mut other, &to).unwrap();
        assert_eq!(other.appearance, Appearance::Light);
        assert_eq!(other.theme, ThemeName::Moss);
        assert_eq!(other.your_messages, Some(Colour(0x2F_5FA8)));
        assert!(!other.custom.on("git"));
        assert_eq!(
            other.custom.mods,
            [("mine".to_owned(), "kept".to_owned())].into()
        );
        assert_eq!(
            fs::read_to_string(to.join("docs").join("mod.json")).unwrap(),
            r#"{"name": "Docs"}"#
        );
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_imported_file_cannot_write_outside_its_mod() {
        let bundle = |name: &str, file: &str| {
            serde_json::to_string(&Bundle {
                lattice_customisation: 1,
                custom: Custom::default(),
                appearance: Default::default(),
                theme: Default::default(),
                own_theme: Default::default(),
                accent: Default::default(),
                your_messages: None,
                your_words: None,
                terminal_font_size: 13.,
                mods: [(name.to_owned(), [(file.to_owned(), String::new())].into())].into(),
            })
            .unwrap()
        };
        assert!(read_bundle(&bundle("docs", "mod.json")).is_ok());
        assert!(read_bundle(&bundle("docs", "scripts/list.ps1")).is_ok());
        for (name, file) in [
            ("..", "mod.json"),
            (r"a\b", "mod.json"),
            ("docs", "../x"),
            ("docs", r"C:\x"),
            ("docs", "/x"),
            ("docs", "a/..."),
        ] {
            assert!(read_bundle(&bundle(name, file)).is_err(), "{name} {file}");
        }
        assert!(read_bundle("{}").is_err());
    }
}
