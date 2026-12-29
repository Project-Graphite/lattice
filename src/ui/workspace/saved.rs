use crate::docks::Docks;
use crate::files;
use crate::groups::Member;
use crate::panes::Tree;
use crate::scopes::Scope;
use crate::settings::{Accent, SavedPane, SavedTab, WindowPlace};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedSpace {
    pub id: u64,
    pub name: Option<String>,
    pub colour: Option<Accent>,
    pub folders: Vec<PathBuf>,
    pub folder: Option<PathBuf>,
    pub panes: Option<Tree<SavedPane>>,
    pub focused_pane: usize,
    pub docks: Option<Docks>,
    pub bottom: SavedPane,
    pub arranged: bool,
    pub group: Option<u64>,
    pub members: Vec<Member>,
    pub parent: Option<u64>,
    pub own: Vec<String>,
    pub everything: Option<bool>,
    pub layouts: Vec<u64>,
}

impl SavedSpace {
    pub fn tabs(&self) -> impl Iterator<Item = &SavedTab> {
        let panes = self.panes.iter().flat_map(Tree::leaves);
        panes.chain([&self.bottom]).flat_map(|pane| &pane.tabs)
    }

    pub fn forget_session(&mut self, session: &str) {
        let panes = self.panes.iter_mut().flat_map(Tree::leaves_mut);
        for tab in panes
            .chain([&mut self.bottom])
            .flat_map(|pane| &mut pane.tabs)
        {
            if matches!(tab, SavedTab::Session { id } if id == session) {
                *tab = SavedTab::Unknown;
            }
        }
        self.members.retain(|member| !member.is_session(session));
        self.own.retain(|own| own != session);
    }

    pub fn scope(&self, closed: bool) -> Scope {
        Scope {
            space: self.id,
            parent: self.parent,
            name: name(self.name.as_deref(), &self.folders),
            colour: self.colour,
            folders: self.folders.clone(),
            own: self.own.clone(),
            open: Vec::new(),
            everything: self.everything,
            closed,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedWindow {
    pub place: Option<WindowPlace>,
    pub current: u64,
    pub open: Vec<SavedSpace>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spaces {
    pub current: u64,
    pub open: Vec<SavedSpace>,
    pub recent: Vec<SavedSpace>,
    pub beside: Vec<SavedWindow>,
    pub last: u64,
}

pub fn name(given: Option<&str>, folders: &[PathBuf]) -> String {
    given.map(str::to_owned).unwrap_or_else(|| {
        folders
            .first()
            .map_or_else(|| "Workspace".to_owned(), |folder| files::name(folder))
    })
}

pub fn home_of(folders: &[&[PathBuf]], shown: usize, cwd: &Path) -> Option<usize> {
    folders
        .iter()
        .enumerate()
        .filter_map(|(at, folders)| {
            let depth = folders
                .iter()
                .filter(|folder| cwd.starts_with(folder))
                .map(|folder| folder.components().count())
                .max()?;
            Some((depth, at == shown, at))
        })
        .max()
        .map(|(_, _, at)| at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_belongs_to_the_closest_workspace_and_to_the_shown_one_when_both_are() {
        let folders = ["C:/work", "C:/work/app", "C:/work/app"].map(|f| [PathBuf::from(f)]);
        let folders = folders.iter().map(|f| f.as_slice()).collect::<Vec<_>>();
        let home = |shown, cwd: &str| home_of(&folders, shown, Path::new(cwd));
        assert_eq!(home(0, "C:/work/app/src"), Some(2));
        assert_eq!(home(1, "C:/work/app/src"), Some(1));
        assert_eq!(home(1, "C:/work/other"), Some(0));
        assert_eq!(home(1, "D:/elsewhere"), None);
        assert_eq!(home(1, "C:/workshop"), None);
    }

    #[test]
    fn a_workspace_is_named_after_its_first_folder_until_it_is_renamed() {
        let folders = ["C:/work/app", "C:/work/api"].map(PathBuf::from);
        assert_eq!(name(None, &folders), "app");
        assert_eq!(name(Some("Release"), &folders), "Release");
        assert_eq!(name(None, &[]), "Workspace");
    }
}
