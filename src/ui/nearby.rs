use super::picker::Item;
use super::saying::Piece;
use crate::agents::{Agent, accounts};
use crate::files;
use crate::terminal::Terminal;
use crate::wsl;
use gpui_kit::assets::IconName;
use gpui_kit::{App, WeakEntity};
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub enum What {
    Terminal(WeakEntity<Terminal>),
    Page(String),
    Session(String, Agent),
    Rules(PathBuf),
}

#[derive(Clone)]
pub struct Nearby {
    pub what: What,
    pub title: String,
    pub detail: String,
}

impl Nearby {
    fn kind(&self) -> (&'static str, IconName) {
        match &self.what {
            What::Terminal(_) => ("Terminal", IconName::SquareTerminal),
            What::Page(_) => ("Page", IconName::Globe),
            What::Session(_, agent) => ("Session", agent.icon()),
            What::Rules(_) => ("Rules", IconName::ScrollText),
        }
    }

    fn item(&self) -> Item {
        let (kind, glyph) = self.kind();
        Item {
            glyph: glyph.into(),
            text: self.title.clone(),
            detail: format!("{kind} · {}", self.detail),
            unchecked: false,
            value: String::new(),
        }
    }

    pub fn piece(&self, cx: &App) -> Option<Piece> {
        let What::Terminal(terminal) = &self.what else {
            return None;
        };
        Some(Piece {
            label: format!("Terminal: {}", self.title),
            text: terminal.upgrade()?.read(cx).so_far(),
            is_own: false,
        })
    }
}

pub fn rules(agent: Agent, folder: &Path, home: &Path) -> Vec<Nearby> {
    if wsl::asleep(folder) {
        return Vec::new();
    }
    let own = match agent {
        Agent::Claude => accounts::claude_home(home).join("CLAUDE.md"),
        Agent::Codex => accounts::codex_home(home).join("AGENTS.md"),
        Agent::Antigravity => home.join(".gemini").join("GEMINI.md"),
    };
    let own = wsl::split(folder).is_none().then_some(own);
    let above = folder.ancestors().skip(1);
    above
        .flat_map(|folder| ["AGENTS.md", "CLAUDE.md", "GEMINI.md"].map(|name| folder.join(name)))
        .chain(own)
        .filter(|path| path.is_file())
        .map(|path| Nearby {
            title: files::name(&path),
            detail: path.parent().map(wsl::shown).unwrap_or_default(),
            what: What::Rules(path),
        })
        .collect()
}

pub fn mixed(files: &[Item], around: &[Nearby], query: &str) -> Vec<(Item, Option<Nearby>)> {
    let query = query.to_lowercase();
    let mut kinds = Vec::new();
    let others = around.iter().filter(|near| {
        let kind = near.kind().0;
        let title = near.title.to_lowercase();
        let mut places = title.match_indices(&query);
        let is_meant = query.chars().count() >= 2
            && (places.any(|(at, _)| !title[..at].ends_with(char::is_alphanumeric))
                || kind.to_lowercase().starts_with(&query));
        let is_shown = is_meant && kinds.iter().filter(|known| **known == kind).count() < 3;
        kinds.extend(is_shown.then_some(kind));
        is_shown
    });
    let mut files = files.iter().map(|file| (file.clone(), None));
    let mut found = files.by_ref().take(3).collect::<Vec<_>>();
    found.extend(others.map(|near| (near.item(), Some(near.clone()))));
    found.extend(files);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::prelude::v1::test;

    #[test]
    fn files_come_first_and_the_rest_only_when_you_type_its_name() {
        let file = |name: &str| Item {
            glyph: IconName::File.into(),
            text: name.to_owned(),
            detail: String::new(),
            unchecked: false,
            value: format!("@{name} "),
        };
        let near = |what: What, title: &str, detail: &str| Nearby {
            what,
            title: title.to_owned(),
            detail: detail.to_owned(),
        };
        let around = [
            near(
                What::Terminal(WeakEntity::new_invalid()),
                "cargo",
                "~/orchard",
            ),
            near(
                What::Page("https://hinges.example".to_owned()),
                "Hinges",
                "https://hinges.example",
            ),
            near(
                What::Session("a".to_owned(), Agent::Codex),
                "Mend the gate",
                "Codex",
            ),
            near(
                What::Session("b".to_owned(), Agent::Claude),
                "Paint the gate",
                "Claude Code",
            ),
        ];
        let files = ["a.rs", "b.rs", "c.rs", "d.rs"].map(file);
        let found = |query: &str| {
            let found = mixed(&files, &around, query).into_iter();
            found.map(|(item, _)| item.text).collect::<Vec<_>>()
        };
        for nothing_meant in ["", "g", "src", "ate"] {
            assert_eq!(found(nothing_meant), ["a.rs", "b.rs", "c.rs", "d.rs"]);
        }
        assert_eq!(
            found("GATE"),
            [
                "a.rs",
                "b.rs",
                "c.rs",
                "Mend the gate",
                "Paint the gate",
                "d.rs"
            ]
        );
        assert_eq!(found("ses")[3..5], ["Mend the gate", "Paint the gate"]);
        assert_eq!(found("term")[3], "cargo");
        assert!(mixed(&files, &around, "hing")[3].1.is_some());
        let many = std::iter::repeat_n(around[1].clone(), 9).collect::<Vec<_>>();
        assert_eq!(mixed(&[], &many, "page").len(), 3);
    }

    #[test]
    fn the_rules_above_a_folder_and_the_agents_own_are_found() {
        let home = std::env::temp_dir().join(format!("lattice-rules-{}", std::process::id()));
        let folder = home.join("work").join("orchard");
        for (place, name) in [
            (home.join(".codex"), "AGENTS.md"),
            (home.join("work"), "AGENTS.md"),
            (home.join("work"), "GEMINI.md"),
            (folder.clone(), "AGENTS.md"),
        ] {
            fs::create_dir_all(&place).unwrap();
            fs::write(place.join(name), "Keep the gate shut").unwrap();
        }
        let found = |agent| {
            let found = rules(agent, &folder, &home).into_iter();
            let found = found.filter_map(|near| match near.what {
                What::Rules(path) => path.strip_prefix(&home).map(Path::to_owned).ok(),
                _ => None,
            });
            found.collect::<Vec<_>>()
        };
        let above = ["AGENTS.md", "GEMINI.md"].map(|name| Path::new("work").join(name));
        assert_eq!(found(Agent::Claude), above);
        assert_eq!(found(Agent::Codex)[2], Path::new(".codex/AGENTS.md"));
        fs::remove_dir_all(home).unwrap();
    }
}
