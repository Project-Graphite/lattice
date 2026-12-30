use crate::{git, wsl};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const KEPT_FOR_MS: u64 = 30 * 24 * 60 * 60 * 1000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Place {
    PullTitle {
        root: PathBuf,
        branch: String,
    },
    PullBody {
        root: PathBuf,
        branch: String,
    },
    File {
        path: PathBuf,
    },
    Question {
        folder: Option<PathBuf>,
        about: String,
    },
    ModSetting {
        owner: String,
        key: String,
        was: String,
    },
    Request,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Unfinished {
    pub place: Place,
    pub text: String,
    pub at_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum On {
    Lines {
        path: PathBuf,
        lines: (usize, usize),
        of: Option<String>,
    },
    Plan {
        plan: u64,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub on: On,
    pub quote: String,
    pub words: String,
    pub is_unfinished: bool,
    pub at_ms: u64,
}

fn is_missing(path: &Path) -> bool {
    wsl::split(path).is_none() && matches!(path.try_exists(), Ok(false))
}

pub fn is_deleted(path: &Path) -> bool {
    is_missing(path) && path.parent().is_some_and(Path::is_dir)
}

fn is_old(at_ms: u64, now: u64) -> bool {
    at_ms + KEPT_FOR_MS < now
}

fn has_lost(root: &Path, branch: &str) -> bool {
    let named = ["for-each-ref", "--format=%(refname:short)", "refs/heads"];
    wsl::split(root).is_none()
        && root.is_dir()
        && git::run(root, &named).is_ok_and(|names| !names.lines().any(|name| name == branch))
}

impl Unfinished {
    pub fn is_gone(&self, now: u64) -> bool {
        let is_old = is_old(self.at_ms, now);
        match &self.place {
            Place::PullTitle { root, branch } | Place::PullBody { root, branch } => {
                is_deleted(root) || is_old && is_missing(root) || has_lost(root, branch)
            }
            Place::File { path } => is_old && is_missing(path),
            Place::Question { folder, .. } => is_old || folder.as_deref().is_some_and(is_deleted),
            Place::ModSetting { .. } => is_old,
            Place::Request => false,
            Place::Unknown => true,
        }
    }
}

impl Note {
    pub fn is_gone(&self, now: u64) -> bool {
        let is_old = is_old(self.at_ms, now);
        match &self.on {
            On::Lines { path, .. } => is_old && is_missing(path),
            On::Plan { .. } => is_old,
            On::Unknown => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::repository_with;
    use std::fs;

    #[test]
    fn a_draft_goes_once_its_place_is_gone() {
        let (now, old) = (KEPT_FOR_MS * 2, KEPT_FOR_MS / 2);
        let root = repository_with("drafts-gone", &[("gate.rs", "hinge\n")]);
        let branch = git::run(&root, &["branch", "--show-current"]).unwrap();
        let branch = branch.trim().to_owned();
        let pull = |root: &Path, branch: &str| Place::PullBody {
            root: root.to_owned(),
            branch: branch.to_owned(),
        };
        let question = |folder: Option<&Path>| Place::Question {
            folder: folder.map(Path::to_owned),
            about: "Changes".to_owned(),
        };
        let file = |name: &str| Place::File {
            path: root.join(name),
        };
        let (deleted, unplugged) = (root.join("away"), root.join("away").join("orchard"));
        let setting = Place::ModSetting {
            owner: "shop/dice".to_owned(),
            key: "sides".to_owned(),
            was: "6".to_owned(),
        };
        for (place, goes, goes_when_old) in [
            (pull(&root, &branch), false, false),
            (pull(&root, "merged"), true, true),
            (pull(&deleted, &branch), true, true),
            (pull(&unplugged, &branch), false, true),
            (file("gate.rs"), false, false),
            (file("fence.rs"), false, true),
            (question(Some(&root)), false, true),
            (question(Some(&deleted)), true, true),
            (question(None), false, true),
            (setting, false, true),
            (Place::Request, false, false),
        ] {
            let gone = |at_ms| {
                let text = "Oil it".to_owned();
                let place = place.clone();
                Unfinished { place, text, at_ms }.is_gone(now)
            };
            assert_eq!([gone(now), gone(old)], [goes, goes_when_old], "{place:?}");
        }
        for (on, goes_when_old) in [
            (("gate.rs", None), false),
            (("fence.rs", None), true),
            (("", Some(7)), true),
        ] {
            let on = match on.1 {
                Some(plan) => On::Plan { plan },
                None => On::Lines {
                    path: root.join(on.0),
                    lines: (1, 1),
                    of: None,
                },
            };
            let gone = |at_ms| {
                Note {
                    on: on.clone(),
                    quote: "hinge".to_owned(),
                    words: "Oil it".to_owned(),
                    is_unfinished: true,
                    at_ms,
                }
                .is_gone(now)
            };
            assert_eq!([gone(now), gone(old)], [false, goes_when_old], "{on:?}");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn places_of_a_newer_version_do_not_stop_the_others_from_being_read() {
        let kept = r#"[{"place": {"kind": "request"}, "text": "a", "at_ms": 1},
            {"place": {"kind": "newer", "more": 1}, "text": "b", "at_ms": 1}]"#;
        let kept = serde_json::from_str::<Vec<Unfinished>>(kept).unwrap();
        let places = kept.into_iter().map(|kept| kept.place);
        assert_eq!(places.collect::<Vec<_>>(), [Place::Request, Place::Unknown]);
    }
}
