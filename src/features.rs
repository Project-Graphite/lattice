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
    pub once_open: &'static str,
    pub is_mod: bool,
    pub actions: &'static [&'static str],
}

const PLAIN: Feature = Feature {
    id: "",
    name: "",
    about: "",
    icon: IconName::Boxes,
    needs: "Nothing",
    check: Check::Nothing,
    get: None,
    once_open: "",
    is_mod: false,
    actions: &[],
};

const fn sessions(agent: Agent, id: &'static str, name: &'static str, icon: IconName) -> Feature {
    Feature {
        id,
        name,
        about: "Show sessions in the list, search and usage. Start new sessions in tabs.",
        icon,
        needs: "Agent installed on this PC",
        check: Check::Agent(agent),
        ..PLAIN
    }
}

pub const FEATURES: &[Feature] = &[
    sessions(Agent::Claude, "claude", "Claude Code", IconName::Asterisk),
    sessions(Agent::Codex, "codex", "Codex", IconName::Hexagon),
    sessions(
        Agent::Antigravity,
        "antigravity",
        "Antigravity",
        IconName::Orbit,
    ),
    Feature {
        id: "files",
        name: "Files",
        about: "Browse, search and edit files in the current folder.",
        icon: IconName::FolderTree,
        actions: &[
            "lattice::ShowFiles",
            "lattice::Save",
            "lattice::QuickOpen",
            "lattice::SearchFiles",
            "lattice::NextResult",
            "lattice::PreviousResult",
        ],
        ..PLAIN
    },
    Feature {
        id: "git",
        name: "Git",
        about: "Changes, commits, branches and diffs of the current folder.",
        icon: IconName::GitBranch,
        needs: "Git on this PC",
        check: Check::Git,
        get: Some(system::GET_GIT),
        actions: &["lattice::ShowGit"],
        ..PLAIN
    },
    Feature {
        id: "scripts",
        name: "Scripts",
        about: "Run scripts and tests in the current folder. Ask an agent about failures.",
        icon: IconName::Play,
        actions: &["lattice::ShowScripts"],
        ..PLAIN
    },
    Feature {
        id: "panes",
        name: "Split panes",
        about: "Drag tabs to the edges of the window to see several at once.",
        icon: IconName::Columns2,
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
        ..PLAIN
    },
    Feature {
        id: "tab-groups",
        name: "Tab groups",
        about: "Group tabs under a name and colour, fold them into one, or show them side by side.",
        icon: IconName::Group,
        actions: &[
            "lattice::NewTabGroup",
            "lattice::SideBySide",
            "lattice::Ungroup",
        ],
        ..PLAIN
    },
    Feature {
        id: "groups",
        name: "Groups",
        about: "Group sessions, terminals, files and pages to open them together.",
        icon: IconName::Boxes,
        actions: &[
            "lattice::ShowGroups",
            "lattice::NewGroup",
            "lattice::GroupOpenTabs",
            "lattice::ImportGroups",
        ],
        ..PLAIN
    },
    Feature {
        id: "table",
        name: "Round table",
        about: "See which agents are working, need you or are resting.",
        icon: IconName::Users,
        actions: &["lattice::ShowTable"],
        ..PLAIN
    },
    Feature {
        id: "web",
        name: "Web tabs",
        about: "Web pages inside Lattice. When off, links open in your browser.",
        icon: IconName::Globe,
        needs: system::WEB_ENGINE,
        actions: &[
            "lattice::NewWebTab",
            "lattice::SavePage",
            "lattice::ToggleBookmarks",
        ],
        ..PLAIN
    },
    Feature {
        id: "strata",
        name: "Strata and notes",
        about: "Strata in its own tab, with quick notes and to-dos in a side panel.",
        icon: IconName::NotebookPen,
        needs: "A Strata account, and an access token for the notes",
        check: Check::Strata,
        is_mod: true,
        actions: &[
            "lattice::ShowStrata",
            "lattice::ToggleNotes",
            "lattice::NewNote",
            "lattice::SendToStrata",
        ],
        ..PLAIN
    },
    Feature {
        id: "usage",
        name: "Usage and limits",
        about: "See token usage by day and model and check your remaining plan limits.",
        icon: IconName::ChartColumn,
        actions: &["lattice::ShowUsage"],
        ..PLAIN
    },
    Feature {
        id: "beacon",
        name: "Beacon",
        about: "Answer requests, get alerts, and keep the floating pill and tray icon.",
        icon: IconName::RadioTower,
        needs: "Agents connected in Settings",
        check: Check::Beacon,
        ..PLAIN
    },
    Feature {
        id: "slate",
        name: "Slate",
        about: "See your sessions, usage and limits on a tablet, and open, continue or start a session from there.",
        icon: IconName::Tablet,
        needs: "Slate open on this PC, with its Lattice mod on",
        check: Check::Slate,
        get: Some("https://github.com/Project-Graphite/slate/releases/latest"),
        once_open: "Your tablet shows nothing from Lattice right now. Put a Lattice widget on its page, with the Lattice mod on in Slate.",
        is_mod: true,
        ..PLAIN
    },
    Feature {
        id: "duet",
        name: "Duet",
        about: "Start, continue, message and stop your sessions from your phone.",
        icon: IconName::Smartphone,
        needs: "Duet open on this PC, with its Agents mod on",
        check: Check::Duet,
        get: Some("https://github.com/Project-Graphite/duet/releases/latest"),
        once_open: "Your phone shows no agents right now. Open Agents on it, with the Agents mod on in Duet.",
        is_mod: true,
        ..PLAIN
    },
    Feature {
        id: "discord",
        name: "Discord",
        about: "Show Lattice and agent activity on your Discord profile. You choose what others see.",
        icon: IconName::Gamepad2,
        needs: "Discord on this PC",
        check: Check::Discord,
        is_mod: true,
        ..PLAIN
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
