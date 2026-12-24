use crate::settings::{Shared, WorkspaceSettings};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scope {
    pub space: u64,
    pub parent: Option<u64>,
    pub name: String,
    pub folders: Vec<PathBuf>,
    pub own: Vec<String>,
    pub open: Vec<String>,
    pub everything: Option<bool>,
    pub closed: bool,
}

impl Scope {
    fn root(&self, scopes: &[Self]) -> u64 {
        self.parent
            .filter(|parent| scopes.iter().any(|scope| scope.space == *parent))
            .unwrap_or(self.space)
    }

    fn leads(&self, scopes: &[Self]) -> bool {
        self.root(scopes) == self.space
    }

    fn depth(&self, cwd: &Path) -> Option<usize> {
        self.folders
            .iter()
            .filter(|folder| cwd.starts_with(folder))
            .map(|folder| folder.components().count())
            .max()
    }
}

pub fn holding(scopes: &[Scope], folder: &Path) -> Vec<u64> {
    let among = |closed: bool| {
        let inside = scopes
            .iter()
            .filter(|scope| scope.closed == closed && scope.leads(scopes))
            .filter_map(|scope| Some((scope.depth(folder)?, scope.space)))
            .collect::<Vec<_>>();
        let deepest = inside.iter().map(|(depth, _)| *depth).max();
        inside
            .into_iter()
            .filter(|(depth, _)| Some(*depth) == deepest)
            .map(|(_, space)| space)
            .collect::<Vec<_>>()
    };
    let open = among(false);
    if open.is_empty() { among(true) } else { open }
}

pub fn homes(scopes: &[Scope], id: &str, cwd: Option<&Path>) -> Vec<u64> {
    let holds = |ids: &[String]| ids.iter().any(|known| known == id);
    if let Some(scope) = scopes.iter().find(|scope| holds(&scope.own)) {
        return vec![scope.root(scopes)];
    }
    let homes = cwd.map(|cwd| holding(scopes, cwd)).unwrap_or_default();
    if homes.is_empty() {
        let open = scopes.iter().find(|scope| holds(&scope.open));
        return open.map(|scope| scope.root(scopes)).into_iter().collect();
    }
    homes
}

pub fn lead(scopes: &[Scope], space: u64) -> u64 {
    scopes
        .iter()
        .find(|scope| scope.space == space)
        .map_or(space, |scope| scope.root(scopes))
}

#[derive(Clone, Copy)]
pub struct Sight<'a> {
    pub scopes: &'a [Scope],
    pub space: u64,
    pub rules: &'a WorkspaceSettings,
    pub part: Option<Shared>,
}

impl<'a> Sight<'a> {
    pub fn of(self, part: Shared) -> Self {
        Self {
            part: Some(part),
            ..self
        }
    }

    pub fn shares(&self, part: Shared) -> bool {
        self.rules.shared.contains(&part)
    }

    pub fn root(&self) -> Option<&'a Scope> {
        let root = lead(self.scopes, self.space);
        self.scopes.iter().find(|scope| scope.space == root)
    }

    pub fn knows(&self, space: u64) -> bool {
        self.scopes.iter().any(|scope| scope.space == space)
    }

    pub fn is_alone(&self) -> bool {
        self.scopes
            .iter()
            .filter(|scope| scope.leads(self.scopes))
            .filter(|scope| !scope.closed || !scope.folders.is_empty())
            .count()
            < 2
    }

    pub fn everything(&self) -> bool {
        self.part.is_some_and(|part| self.shares(part))
            || self.root().is_none_or(|root| {
                root.everything
                    .unwrap_or_else(|| !self.rules.keep_apart || self.is_alone())
            })
    }

    pub fn has(&self, id: &str, cwd: Option<&Path>) -> bool {
        self.everything()
            || self.belongs(id, cwd)
            || (self.rules.show_unclaimed && homes(self.scopes, id, cwd).is_empty())
    }

    pub fn belongs(&self, id: &str, cwd: Option<&Path>) -> bool {
        self.root()
            .is_some_and(|root| homes(self.scopes, id, cwd).contains(&root.space))
    }

    pub fn calls(&self, id: &str, cwd: Option<&Path>) -> bool {
        self.has(id, cwd) || homes(self.scopes, id, cwd).is_empty()
    }

    pub fn holds(&self, folder: &Path) -> bool {
        let homes = holding(self.scopes, folder);
        !self.rules.keep_apart
            || self.shares(Shared::Folders)
            || homes.is_empty()
            || homes.contains(&lead(self.scopes, self.space))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::LazyLock;

    static USUAL: LazyLock<WorkspaceSettings> = LazyLock::new(WorkspaceSettings::default);

    fn sight(scopes: &[Scope], space: u64) -> Sight<'_> {
        Sight {
            scopes,
            space,
            rules: &USUAL,
            part: None,
        }
    }

    fn scope(space: u64, folders: &[&str]) -> Scope {
        Scope {
            space,
            folders: folders.iter().map(PathBuf::from).collect(),
            ..Scope::default()
        }
    }

    fn listed(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|&id| id.to_owned()).collect()
    }

    #[test]
    fn a_session_belongs_where_it_was_started_then_to_its_folder_then_where_it_is_open() {
        let mut scopes = vec![
            scope(1, &["C:/work/orchard"]),
            scope(2, &["C:/work/tidepool"]),
            scope(3, &["C:/work/tidepool/server"]),
        ];
        let home = |scopes: &[Scope], id: &str, cwd: &str| homes(scopes, id, Some(Path::new(cwd)));
        assert_eq!(home(&scopes, "a", "C:/work/orchard/app"), [1]);
        let console = if cfg!(windows) {
            "c:/work/tidepool/console"
        } else {
            "C:/work/tidepool/console"
        };
        assert_eq!(home(&scopes, "a", console), [2]);
        assert_eq!(home(&scopes, "a", "C:/work/tidepool/server/src"), [3]);
        assert!(home(&scopes, "a", "C:/work/orchard-old").is_empty());
        assert!(homes(&scopes, "a", None).is_empty());
        scopes[0].own = listed(&["a"]);
        scopes[1].open = listed(&["b"]);
        assert_eq!(home(&scopes, "a", "C:/work/tidepool/server"), [1]);
        assert_eq!(home(&scopes, "b", "D:/elsewhere"), [2]);
        assert_eq!(home(&scopes, "b", "C:/work/orchard"), [1]);
        scopes[2].folders = scopes[1].folders.clone();
        assert_eq!(home(&scopes, "c", "C:/work/tidepool"), [2, 3]);
    }

    #[test]
    fn one_workspace_shows_everything_and_several_show_only_their_own() {
        let mut scopes = vec![scope(1, &["C:/one"])];
        let look = |scopes: &[Scope], space: u64, cwd: &str| {
            let sight = sight(scopes, space);
            let cwd = Some(Path::new(cwd));
            (sight.has("a", cwd), sight.calls("a", cwd))
        };
        assert_eq!(look(&scopes, 1, "C:/two"), (true, true));
        let mut layout = scope(2, &["C:/one"]);
        layout.parent = Some(1);
        scopes.push(layout);
        assert_eq!(look(&scopes, 2, "C:/two"), (true, true));
        scopes.push(scope(3, &["C:/two"]));
        for space in [1, 2] {
            assert_eq!(look(&scopes, space, "C:/one/app"), (true, true));
            assert_eq!(look(&scopes, space, "C:/two"), (false, false));
            assert_eq!(look(&scopes, space, "D:/three"), (false, true));
        }
        assert_eq!(look(&scopes, 3, "C:/two"), (true, true));
        scopes[0].everything = Some(true);
        assert_eq!(look(&scopes, 2, "C:/two"), (true, true));
        assert_eq!(look(&scopes, 3, "C:/one"), (false, false));
        scopes.truncate(1);
        scopes[0].everything = Some(false);
        assert_eq!(look(&scopes, 1, "C:/two"), (false, true));
    }

    #[test]
    fn the_rules_decide_what_a_workspace_shares() {
        let scopes = [scope(1, &["C:/one"]), scope(2, &["C:/two"])];
        let look = |rules: &WorkspaceSettings, part: Option<Shared>| {
            let sight = Sight {
                rules,
                part,
                ..sight(&scopes, 1)
            };
            ["C:/two", "D:/three"].map(|cwd| sight.has("a", Some(Path::new(cwd))))
        };
        assert_eq!(look(&USUAL, None), [false, false]);
        let mut rules = WorkspaceSettings {
            show_unclaimed: true,
            ..USUAL.clone()
        };
        assert_eq!(look(&rules, None), [false, true]);
        rules.shared.insert(Shared::Groups);
        assert_eq!(look(&rules, Some(Shared::Groups)), [true, true]);
        assert_eq!(look(&rules, Some(Shared::Table)), [false, true]);
        let holds = |rules: &WorkspaceSettings| {
            let sight = Sight {
                rules,
                ..sight(&scopes, 1)
            };
            sight.holds(Path::new("C:/two"))
        };
        assert!(!holds(&rules));
        rules.shared.insert(Shared::Folders);
        assert!(holds(&rules));
        let together = WorkspaceSettings {
            keep_apart: false,
            ..USUAL.clone()
        };
        assert_eq!(look(&together, None), [true, true]);
        assert!(holds(&together));
    }

    #[test]
    fn a_closed_workspace_keeps_what_no_open_one_holds() {
        let mut scopes = vec![scope(1, &["C:/one"]), scope(2, &["C:/two"])];
        scopes[1].closed = true;
        let home = |scopes: &[Scope], id: &str, cwd: &str| homes(scopes, id, Some(Path::new(cwd)));
        assert_eq!(home(&scopes, "a", "C:/two/app"), [2]);
        let sight = sight(&scopes, 1);
        let seen = |cwd: &str| {
            let cwd = Some(Path::new(cwd));
            (sight.has("a", cwd), sight.calls("a", cwd))
        };
        assert_eq!(seen("C:/one/app"), (true, true));
        assert_eq!(seen("C:/two/app"), (false, false));
        assert_eq!(seen("D:/three"), (false, true));
        assert!(
            ["C:/one/app", "D:/three"]
                .map(Path::new)
                .iter()
                .all(|at| sight.holds(at))
        );
        assert!(!sight.holds(Path::new("C:/two/app")));
        scopes[1].folders = vec![PathBuf::from("C:/one/app")];
        assert_eq!(home(&scopes, "a", "C:/one/app"), [1]);
        scopes[1].own = listed(&["a"]);
        assert_eq!(home(&scopes, "a", "C:/one/app"), [2]);
        assert_eq!(home(&scopes, "b", "C:/one/app"), [1]);
    }
}
