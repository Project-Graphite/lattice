use crate::agents::Agent;
use crate::system;
use gpui_kit::assets::IconName;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Check {
    Agent(Agent),
    Git,
    Strata,
    Slate,
    Duet,
    Discord,
    Beacon,
    Nothing,
}

pub struct Feature {
    pub id: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    pub icon: IconName,
    pub needs: &'static str,
    pub check: Check,
    pub get: Option<&'static str>,
    pub is_mod: bool,
    pub actions: &'static [&'static str],
}

const fn sessions(
    agent: Agent,
    id: &'static str,
    name: &'static str,
    icon: IconName,
    get: &'static str,
) -> Feature {
    Feature {
        id,
        name,
        about: "Its sessions in the list, in search, in usage and as a choice for new tabs.",
        icon,
        needs: "The agent installed on this PC",
        check: Check::Agent(agent),
        get: Some(get),
        is_mod: false,
        actions: &[],
    }
}

pub const FEATURES: &[Feature] = &[
    sessions(
        Agent::Claude,
        "claude",
        "Claude Code",
        IconName::Asterisk,
        "https://code.claude.com/docs/en/setup",
    ),
    sessions(
        Agent::Codex,
        "codex",
        "Codex",
        IconName::Hexagon,
        "https://developers.openai.com/codex/cli",
    ),
    sessions(
        Agent::Antigravity,
        "antigravity",
        "Antigravity",
        IconName::Orbit,
        "https://antigravity.google/download",
    ),
    Feature {
        id: "files",
        name: "Files",
        about: "Browse, search and edit the files of the folder you work in.",
        icon: IconName::FolderTree,
        needs: "Nothing",
        check: Check::Nothing,
        get: None,
        is_mod: false,
        actions: &[
            "lattice::ShowFiles",
            "lattice::Save",
            "lattice::QuickOpen",
            "lattice::SearchFiles",
            "lattice::NextResult",
            "lattice::PreviousResult",
        ],
    },
    Feature {
        id: "git",
        name: "Git",
        about: "Changes, commits, branches and diffs of the current folder.",
        icon: IconName::GitBranch,
        needs: "Git on this PC",
        check: Check::Git,
        get: Some(system::GET_GIT),
        is_mod: false,
        actions: &["lattice::ShowGit"],
    },
    Feature {
        id: "scripts",
        name: "Scripts",
        about: "Run the scripts and tests of the current folder, and ask an agent when one fails.",
        icon: IconName::Play,
        needs: "Nothing",
        check: Check::Nothing,
        get: None,
        is_mod: false,
        actions: &["lattice::ShowScripts"],
    },
    Feature {
        id: "debug",
        name: "Debugging",
        about: "Breakpoints, stepping, variables and a console, with the debuggers on this PC.",
        icon: IconName::Bug,
        needs: "A debugger for the language, such as debugpy",
        check: Check::Nothing,
        get: None,
        is_mod: false,
        actions: &[
            "lattice::ShowDebug",
            "lattice::DebugStart",
            "lattice::DebugFile",
            "lattice::DebugPause",
            "lattice::DebugRestart",
            "lattice::DebugStop",
            "lattice::StepOver",
            "lattice::StepInto",
            "lattice::StepOut",
            "editor::ToggleBreakpoint",
            "editor::BreakpointCondition",
        ],
    },
    Feature {
        id: "panes",
        name: "Split panes",
        about: "Drag tabs to the edges of the window to see several at once.",
        icon: IconName::Columns2,
        needs: "Nothing",
        check: Check::Nothing,
        get: None,
        is_mod: false,
        actions: &[
            "lattice::SplitRight",
            "lattice::SplitDown",
            "lattice::MoveAcross",
            "lattice::EvenPanes",
            "lattice::FocusLeft",
            "lattice::FocusRight",
            "lattice::FocusUp",
            "lattice::FocusDown",
        ],
    },
    Feature {
        id: "groups",
        name: "Groups",
        about: "Keep sessions, terminals, files and pages together and open them in one go.",
        icon: IconName::Boxes,
        needs: "Nothing",
        check: Check::Nothing,
        get: None,
        is_mod: false,
        actions: &[
            "lattice::ShowGroups",
            "lattice::NewGroup",
            "lattice::GroupOpenTabs",
            "lattice::ImportGroups",
        ],
    },
    Feature {
        id: "table",
        name: "Round table",
        about: "Your agents as characters, gathered when one delegates to others.",
        icon: IconName::Users,
        needs: "Nothing",
        check: Check::Nothing,
        get: None,
        is_mod: false,
        actions: &["lattice::ShowTable"],
    },
    Feature {
        id: "web",
        name: "Web tabs",
        about: "Web pages inside Lattice. When off, links open in your browser.",
        icon: IconName::Globe,
        needs: system::WEB_ENGINE,
        check: Check::Nothing,
        get: None,
        is_mod: false,
        actions: &["lattice::NewWebTab"],
    },
    Feature {
        id: "strata",
        name: "Strata and notes",
        about: "Strata in its own tab, with quick notes and to-dos in a side panel.",
        icon: IconName::NotebookPen,
        needs: "A Strata account, and an access token for the notes",
        check: Check::Strata,
        get: None,
        is_mod: true,
        actions: &[
            "lattice::ShowStrata",
            "lattice::ToggleNotes",
            "lattice::NewNote",
            "lattice::SendToStrata",
        ],
    },
    Feature {
        id: "usage",
        name: "Usage and limits",
        about: "Tokens per day and model, and how much of each plan limit is left.",
        icon: IconName::ChartColumn,
        needs: "Nothing",
        check: Check::Nothing,
        get: None,
        is_mod: false,
        actions: &["lattice::ShowUsage"],
    },
    Feature {
        id: "beacon",
        name: "Beacon",
        about: "Answer requests, get alerts, and keep the floating pill and tray icon.",
        icon: IconName::RadioTower,
        needs: "Agents connected in Settings",
        check: Check::Beacon,
        get: None,
        is_mod: false,
        actions: &[],
    },
    Feature {
        id: "slate",
        name: "Slate",
        about: "See your sessions, usage and limits on a tablet, and open, continue or start a session from there.",
        icon: IconName::Tablet,
        needs: "Slate on this PC with its Lattice mod switched on",
        check: Check::Slate,
        get: Some("https://github.com/Project-Graphite/slate/releases/latest"),
        is_mod: true,
        actions: &[],
    },
    Feature {
        id: "duet",
        name: "Duet",
        about: "Start, continue, message and stop your sessions from your phone.",
        icon: IconName::Smartphone,
        needs: "Duet on this PC with Agents on your phone switched on",
        check: Check::Duet,
        get: Some("https://github.com/Project-Graphite/duet/releases/latest"),
        is_mod: true,
        actions: &[],
    },
    Feature {
        id: "discord",
        name: "Discord",
        about: "Show on your Discord profile that you use Lattice and what your agents are doing. You choose what others see.",
        icon: IconName::Gamepad2,
        needs: "The Discord app on this PC",
        check: Check::Discord,
        get: None,
        is_mod: true,
        actions: &[],
    },
];

pub const CONNECTED: [&str; 2] = ["slate", "duet"];

pub fn of_action(action: &str) -> Option<&'static str> {
    FEATURES
        .iter()
        .find(|feature| feature.actions.contains(&action))
        .map(|feature| feature.id)
}

pub fn is_mod(id: &str) -> bool {
    FEATURES
        .iter()
        .any(|feature| feature.id == id && feature.is_mod)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_feature_has_its_own_name_and_every_agent_has_one() {
        let ids = FEATURES.iter().map(|f| f.id).collect::<BTreeSet<_>>();
        assert_eq!(ids.len(), FEATURES.len());
        for agent in Agent::ALL {
            let feature = FEATURES.iter().find(|f| f.id == agent.key()).unwrap();
            assert_eq!(feature.check, Check::Agent(agent));
            assert_eq!((feature.name, feature.icon), (agent.name(), agent.icon()));
        }
        assert_eq!(of_action("lattice::ShowGit"), Some("git"));
        assert_eq!(of_action("lattice::Search"), None);
    }
}
