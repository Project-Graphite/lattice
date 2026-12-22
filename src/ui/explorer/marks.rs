use crate::git::{self, Change};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mark {
    Ignored,
    New,
    Changed,
    Conflict,
}

#[derive(Default)]
pub struct Marks {
    own: HashMap<PathBuf, Mark>,
    ignored: HashSet<PathBuf>,
}

impl Marks {
    pub fn read(folders: &[PathBuf]) -> Self {
        let mut marks = Self::default();
        let repositories = folders
            .iter()
            .filter_map(|folder| git::root(folder))
            .collect::<BTreeSet<_>>();
        for repository in repositories {
            let Ok(status) = git::status_with_ignored(&repository) else {
                continue;
            };
            marks
                .ignored
                .extend(status.ignored.iter().map(|path| repository.join(path)));
            for file in status.staged.iter().chain(&status.unstaged) {
                let mark = match file.change {
                    Change::Conflicted => Mark::Conflict,
                    Change::Untracked | Change::Added => Mark::New,
                    _ => Mark::Changed,
                };
                marks.add(&repository, &repository.join(&file.path), mark, file.change);
            }
        }
        marks
    }

    fn add(&mut self, repository: &Path, path: &Path, mark: Mark, change: Change) {
        let above = match change {
            Change::Deleted => Mark::Changed,
            _ => mark,
        };
        for (at, known) in path
            .ancestors()
            .take_while(|&known| known != repository)
            .enumerate()
        {
            let mark = if at == 0 { mark } else { above };
            let kept = self.own.entry(known.to_owned()).or_insert(mark);
            *kept = mark.max(*kept);
        }
    }

    pub fn of(&self, path: &Path) -> Option<Mark> {
        self.own.get(path).copied().or_else(|| {
            path.ancestors()
                .any(|known| self.ignored.contains(known))
                .then_some(Mark::Ignored)
        })
    }
}
