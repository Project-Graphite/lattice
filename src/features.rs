use crate::agents::Agent;
use gpui_kit::assets::IconName;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Check {
    Agent(Agent),
    Git,
    DevSuite,
    Strata,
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
    pub actions: &'static [&'static str],
}

const fn sessions(agent: Agent, id: &'static str, name: &'static str, icon: IconName) -> Feature {
    Feature {
        id,
        name,
        about: "Its sessions in the list, in search, in usage and as a choice for new tabs.",
        icon,
        needs: "The agent installed on this PC",
        check: Check::Agent(agent),
        actions: &[],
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
        about: "Browse, search and edit the files of the folder you work in.",
        icon: IconName::FolderTree,
        needs: "Nothing",
        check: Check::Nothing,
        actions: &["lattice::ShowFiles", "lattice::Save"],
    },
    Feature {
        id: "git",
        name: "Git",
        about: "Changes, commits, branches and diffs of the current folder.",
        icon: IconName::GitBranch,
        needs: "Git on this PC",
        check: Check::Git,
        actions: &["lattice::ShowGit"],
    },
    Feature {
        id: "devsuite",
        name: "Dev suite",
        about: "Start, stop and follow the services of a local dev suite.",
        icon: IconName::ServerCog,
        needs: "A folder with dev.ps1 and a console",
        check: Check::DevSuite,
        actions: &["lattice::ShowServices"],
    },
    Feature {
        id: "web",
        name: "Web tabs",
        about: "Web pages inside Lattice. When off, links open in your browser.",
        icon: IconName::Globe,
        needs: "The WebView2 runtime of Windows",
        check: Check::Nothing,
        actions: &["lattice::NewWebTab"],
    },
    Feature {
        id: "strata",
        name: "Strata and notes",
        about: "Strata in its own tab, with quick notes and to-dos in a side panel.",
        icon: IconName::NotebookPen,
        needs: "A Strata account",
        check: Check::Strata,
        actions: &[
            "lattice::ShowStrata",
            "lattice::ToggleNotes",
            "lattice::NewNote",
        ],
    },
    Feature {
        id: "usage",
        name: "Usage and limits",
        about: "Tokens per day and model, and how much of each plan limit is left.",
        icon: IconName::ChartColumn,
        needs: "Nothing",
        check: Check::Nothing,
        actions: &["lattice::ShowUsage"],
    },
    Feature {
        id: "beacon",
        name: "Beacon",
        about: "Answer requests, get alerts, and keep the floating pill and tray icon.",
        icon: IconName::Orbit,
        needs: "Agents connected in Settings",
        check: Check::Beacon,
        actions: &[],
    },
    Feature {
        id: "slate",
        name: "Slate",
        about: "A local pipe that lets the Slate tablet app see and open sessions.",
        icon: IconName::Tablet,
        needs: "The Slate app",
        check: Check::Nothing,
        actions: &[],
    },
];

pub fn of_action(action: &str) -> Option<&'static str> {
    FEATURES
        .iter()
        .find(|feature| feature.actions.contains(&action))
        .map(|feature| feature.id)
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
