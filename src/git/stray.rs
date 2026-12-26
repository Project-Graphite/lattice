use super::{combine, manage, place, root, run};
use crate::files;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub enum Stray {
    Branch {
        root: PathBuf,
        branch: String,
        now: Option<String>,
    },
    Worktree {
        main: PathBuf,
        folder: PathBuf,
        branch: String,
        has_branch: bool,
    },
}

pub fn head(folder: &Path) -> Option<String> {
    let git = combine::folder(&place(folder)?)?;
    fs::read_to_string(git.join("HEAD")).ok()
}

pub fn find(folder: &Path, branch: &str) -> Option<Stray> {
    if !folder.is_dir() {
        return missing(folder, branch);
    }
    let root = root(folder)?;
    let mut between = folder.ancestors().take_while(|at| *at != root);
    if between.any(|at| at.ends_with(".claude/worktrees") || at.ends_with(".worktrees")) {
        return None;
    }
    let head = head(&root)?;
    let now = head.trim().strip_prefix("ref: refs/heads/");
    (now != Some(branch) && knows(&root, branch, true)).then(|| Stray::Branch {
        root,
        branch: branch.to_owned(),
        now: now.map(str::to_owned),
    })
}

fn knows(root: &Path, branch: &str, also_remote: bool) -> bool {
    let (here, there) = (
        format!("refs/heads/{branch}"),
        format!("refs/remotes/*/{branch}"),
    );
    let mut args = vec!["for-each-ref", "--format=%(refname)", &here];
    args.extend(also_remote.then_some(there.as_str()));
    run(root, &args).is_ok_and(|found| {
        found.lines().any(|name| {
            let remote = name.strip_prefix("refs/remotes/");
            let remote = remote.and_then(|name| name.split_once('/'));
            name == here || remote.is_some_and(|(_, name)| name == branch)
        })
    })
}

fn main_of(folder: &Path) -> Option<PathBuf> {
    if folder.join(".git").is_dir() {
        return Some(folder.to_owned());
    }
    let own = files::resolved(&combine::folder(folder)?);
    let shared = own.parent().filter(|at| at.ends_with(".git/worktrees"))?;
    shared.ancestors().nth(2).map(Path::to_owned)
}

fn is_listed(main: &Path, folder: &Path) -> bool {
    let own = files::real(&folder.join(".git"));
    files::entries(&main.join(".git").join("worktrees"))
        .filter_map(|entry| fs::read_to_string(entry.path().join("gitdir")).ok())
        .any(|told| files::real(Path::new(told.trim())) == own)
}

pub fn missing(folder: &Path, branch: &str) -> Option<Stray> {
    let gone = folder.ancestors().take_while(|folder| !folder.exists());
    gone.filter_map(|folder| {
        let beside = folder.parent()?;
        let of_claude = beside.ends_with(".claude/worktrees");
        let of_claude = of_claude.then(|| beside.ancestors().nth(2)).flatten();
        let mut mains = of_claude
            .map(Path::to_owned)
            .into_iter()
            .chain(files::entries(beside).filter_map(|entry| main_of(&entry.path())))
            .filter(|main| root(main).as_ref() == Some(main))
            .collect::<Vec<_>>();
        mains.sort();
        mains.dedup();
        mains.into_iter().find_map(|main| {
            let is_known = of_claude == Some(main.as_path()) || is_listed(&main, folder);
            if !is_known && manage::worktree_folder(&main, branch) != folder {
                return None;
            }
            let has_branch = knows(&main, branch, false);
            (is_known || has_branch).then(|| Stray::Worktree {
                main,
                folder: folder.to_owned(),
                branch: branch.to_owned(),
                has_branch,
            })
        })
    })
    .next()
}

impl Stray {
    pub fn put_right(&self) -> Result<(), String> {
        match self {
            Self::Branch { root, branch, .. } => super::switch(root, branch),
            Self::Worktree {
                main,
                folder,
                branch,
                ..
            } => {
                if !knows(main, branch, false) {
                    return Err(format!("The branch {branch} no longer exists"));
                }
                if !folder.exists() && is_listed(main, folder) {
                    manage::remove_worktree(main, folder, false)?;
                }
                manage::add_worktree(main, branch, folder)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::repository_with;
    use std::prelude::v1::test;

    #[test]
    fn a_folder_that_moved_to_another_branch_can_be_put_back() {
        let root = files::resolved(&repository_with("stray", &[("gate.rs", "one\n")]));
        fs::create_dir(root.join("hinges")).unwrap();
        run(&root, &["branch", "feat/gate"]).unwrap();
        let inside = root.join("hinges");
        assert_eq!(find(&inside, "main"), None);
        assert_eq!(find(&inside, "feat/gone"), None);
        assert_eq!(find(&inside, "feat"), None);
        let left = root.join(".claude").join("worktrees").join("left");
        fs::create_dir_all(&left).unwrap();
        assert_eq!(find(&left, "feat/gate"), None);
        let stray = find(&inside, "feat/gate").unwrap();
        assert_eq!(
            stray,
            Stray::Branch {
                root: root.clone(),
                branch: "feat/gate".to_owned(),
                now: Some("main".to_owned()),
            }
        );
        run(&root, &["switch", "-q", "--detach"]).unwrap();
        let Some(Stray::Branch { now: None, .. }) = find(&inside, "feat/gate") else {
            panic!("a folder on no branch is another place too");
        };
        stray.put_right().unwrap();
        assert_eq!(head(&inside).unwrap(), "ref: refs/heads/feat/gate\n");
        assert_eq!(find(&inside, "feat/gate"), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_worktree_that_is_gone_is_made_again_from_its_branch() {
        let garden = files::resolved(&repository_with("strays", &[("garden.md", "one\n")]));
        let around = garden.join("around");
        fs::create_dir(&around).unwrap();
        fs::rename(
            repository_with("strayed", &[("gate.rs", "one\n")]),
            around.join("orchard"),
        )
        .unwrap();
        let main = around.join("orchard");
        let of_claude = main.join(".claude").join("worktrees").join("late-frost");
        let elsewhere = around.join("beside");
        for (folder, branch) in [
            (&manage::worktree_folder(&main, "feat/gate"), "feat/gate"),
            (&of_claude, "worktree-late-frost"),
            (&elsewhere, "pears"),
        ] {
            manage::add_worktree(&main, branch, folder).unwrap();
            fs::write(folder.join("gate.rs"), "two\n").unwrap();
            run(folder, &["commit", "-qam", "second"]).unwrap();
            assert_eq!(find(folder, branch), None);
            if branch == "pears" {
                fs::remove_dir_all(folder).unwrap();
            } else {
                manage::remove_worktree(&main, folder, true).unwrap();
            }
            let stray = find(&folder.join("hinges"), branch).unwrap();
            assert_eq!(
                stray,
                Stray::Worktree {
                    main: main.clone(),
                    folder: folder.clone(),
                    branch: branch.to_owned(),
                    has_branch: true,
                }
            );
            stray.put_right().unwrap();
            let text = fs::read_to_string(folder.join("gate.rs")).unwrap();
            assert_eq!(text, "two\n");
        }

        manage::remove_worktree(&main, &of_claude, true).unwrap();
        let stray = find(&of_claude, "worktree-late-frost").unwrap();
        run(&main, &["branch", "-D", "worktree-late-frost"]).unwrap();
        assert!(stray.put_right().is_err());
        assert!(!of_claude.exists() && !knows(&main, "worktree-late-frost", false));
        let Some(Stray::Worktree { has_branch, .. }) = find(&of_claude, "worktree-late-frost")
        else {
            panic!("the folder says that it was a worktree of Claude Code");
        };
        assert!(!has_branch);
        assert_eq!(find(&around.join("never"), "main"), None);
        fs::remove_dir_all(garden).unwrap();
    }
}
