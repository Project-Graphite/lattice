use super::{run, status};
use crate::wsl;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stash {
    pub hash: String,
    pub message: String,
    pub when: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub locked: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Removal {
    Done,
    WouldLose(usize),
    WouldLeave(usize),
}

fn name_checked(root: &Path, name: &str) -> Result<(), String> {
    run(root, &["check-ref-format", "--branch", name])
        .map(drop)
        .map_err(|_| format!("{name} is not a name Git accepts for a branch"))
}

pub fn create_branch(root: &Path, name: &str, from: Option<&str>) -> Result<(), String> {
    name_checked(root, name)?;
    let mut args = vec!["switch", "-c", name];
    args.extend(from);
    run(root, &args).map(drop)
}

pub fn rename_branch(root: &Path, from: &str, to: &str) -> Result<(), String> {
    name_checked(root, to)?;
    run(root, &["branch", "-m", from, to]).map(drop)
}

pub fn delete_branch(root: &Path, name: &str, lose: bool) -> Result<Removal, String> {
    if !lose {
        let branch = format!("refs/heads/{name}");
        let alone = run(root, &["rev-list", "--count", &branch, "--not", "HEAD"])?;
        let alone = alone.trim().parse().map_err(|_| "Git did not count")?;
        if alone > 0 {
            return Ok(Removal::WouldLose(alone));
        }
    }
    run(root, &["branch", "-D", name]).map(|_| Removal::Done)
}

pub fn stashes(root: &Path) -> Result<Vec<Stash>, String> {
    let listed = run(root, &["stash", "list", "--format=%H%x1f%gs%x1f%cr"])?;
    Ok(listed
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\u{1f}').map(str::to_owned);
            Some(Stash {
                hash: fields.next()?,
                message: fields.next()?,
                when: fields.next()?,
            })
        })
        .collect())
}

pub fn stash(root: &Path, message: &str) -> Result<(), String> {
    let mut args = vec!["stash", "push", "--include-untracked"];
    if !message.is_empty() {
        args.extend(["-m", message]);
    }
    run(root, &args).map(drop)
}

fn stash_name(root: &Path, hash: &str) -> Result<String, String> {
    stashes(root)?
        .iter()
        .position(|stash| stash.hash == hash)
        .map(|at| format!("stash@{{{at}}}"))
        .ok_or_else(|| "That stash is gone".to_owned())
}

pub fn apply_stash(root: &Path, hash: &str) -> Result<(), String> {
    run(root, &["stash", "apply", &stash_name(root, hash)?]).map(drop)
}

pub fn pop_stash(root: &Path, hash: &str) -> Result<(), String> {
    run(root, &["stash", "pop", &stash_name(root, hash)?]).map(drop)
}

pub fn drop_stash(root: &Path, hash: &str) -> Result<(), String> {
    run(root, &["stash", "drop", &stash_name(root, hash)?]).map(drop)
}

pub fn stash_diff(root: &Path, hash: &str) -> Result<String, String> {
    run(
        root,
        &[
            "stash",
            "show",
            "-p",
            "--include-untracked",
            "--no-ext-diff",
            hash,
        ],
    )
}

pub fn worktrees(root: &Path) -> Result<Vec<Worktree>, String> {
    let mut found = run(root, &["worktree", "list", "--porcelain", "-z"])
        .map(|listed| parse_worktrees(&listed))?;
    if let Some((distro, _)) = wsl::split(root) {
        for worktree in &mut found {
            worktree.path = wsl::unc(&distro, &worktree.path.to_string_lossy());
        }
    }
    Ok(found)
}

pub fn told(folder: &Path) -> Result<String, String> {
    match wsl::split(folder) {
        Some((_, inside)) => Ok(inside),
        None => folder
            .to_str()
            .map(str::to_owned)
            .ok_or_else(|| "That folder name cannot be used".to_owned()),
    }
}

fn parse_worktrees(listed: &str) -> Vec<Worktree> {
    let mut found: Vec<Worktree> = Vec::new();
    for field in listed.split('\0') {
        let (name, value) = field.split_once(' ').unwrap_or((field, ""));
        if name == "worktree" {
            found.push(Worktree {
                path: PathBuf::from(value.replace('/', std::path::MAIN_SEPARATOR_STR)),
                ..Worktree::default()
            });
            continue;
        }
        let Some(last) = found.last_mut() else {
            continue;
        };
        match name {
            "branch" => {
                last.branch = Some(value.trim_start_matches("refs/heads/").to_owned());
            }
            "locked" => last.locked = true,
            _ => {}
        }
    }
    found
}

pub fn worktree_folder(main: &Path, branch: &str) -> PathBuf {
    let repository = main.file_name().unwrap_or_default().to_string_lossy();
    main.with_file_name(format!("{repository}-{}", branch.replace(['/', '\\'], "-")))
}

pub fn add_worktree(root: &Path, branch: &str, folder: &Path) -> Result<(), String> {
    name_checked(root, branch)?;
    let folder = &told(folder)?;
    let known = format!("refs/heads/{branch}");
    if run(root, &["rev-parse", "-q", "--verify", &known]).is_ok() {
        run(root, &["worktree", "add", "--", folder, branch]).map(drop)
    } else {
        run(root, &["worktree", "add", "-b", branch, "--", folder]).map(drop)
    }
}

pub fn remove_worktree(root: &Path, folder: &Path, lose: bool) -> Result<Removal, String> {
    if !lose && folder.exists() {
        let found = status(folder)?;
        let mut changed = found
            .staged
            .iter()
            .chain(&found.unstaged)
            .map(|file| &file.path)
            .collect::<Vec<_>>();
        changed.sort();
        changed.dedup();
        if !changed.is_empty() {
            return Ok(Removal::WouldLose(changed.len()));
        }
        let mut alone = vec!["rev-list", "--count", "HEAD", "--not"];
        alone.extend(["--branches", "--remotes", "--tags"]);
        let alone = run(folder, &alone)?;
        let alone = alone.trim().parse().map_err(|_| "Git did not count")?;
        if alone > 0 {
            return Ok(Removal::WouldLeave(alone));
        }
    }
    let folder = &told(folder)?;
    let mut args = vec!["worktree", "remove"];
    if lose {
        args.push("--force");
    }
    args.extend(["--", folder]);
    run(root, &args).map(|_| Removal::Done)
}

pub fn amend(root: &Path, message: &str) -> Result<(), String> {
    if message.is_empty() {
        run(root, &["commit", "--amend", "--no-edit"]).map(drop)
    } else {
        run(root, &["commit", "--amend", "-m", message]).map(drop)
    }
}

pub fn undo_last_commit(root: &Path) -> Result<(), String> {
    let commit = run(root, &["cat-file", "commit", "HEAD"])?;
    let parents = commit
        .lines()
        .take_while(|line| !line.is_empty())
        .filter(|line| line.starts_with("parent "))
        .count();
    match parents {
        0 if run(root, &["symbolic-ref", "-q", "HEAD"]).is_ok() => {
            run(root, &["update-ref", "-d", "HEAD"]).map(drop)
        }
        0 => Err("The first commit can only be undone on a branch".to_owned()),
        1 if run(root, &["rev-parse", "-q", "--verify", "HEAD^"]).is_ok() => {
            run(root, &["reset", "--soft", "HEAD^"]).map(drop)
        }
        1 => Err(
            "The commit before this one is not in this shallow clone, so there is nothing to go back to"
                .to_owned(),
        ),
        _ => Err("The last commit is a merge, which cannot be undone here".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn repository(name: &str) -> (PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
        let root = base.join("my repo");
        fs::create_dir_all(&root).unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["config", "user.name", "Test"],
            &["config", "user.email", "test@example.invalid"],
            &["config", "core.autocrlf", "false"],
        ] {
            run(&root, args).unwrap();
        }
        (base, root)
    }

    fn commit(root: &Path, name: &str, text: &str) {
        fs::write(root.join(name), text).unwrap();
        run(root, &["add", "-A"]).unwrap();
        run(root, &["commit", "-qm", text]).unwrap();
    }

    #[test]
    fn a_branch_with_work_of_its_own_is_only_deleted_when_told_to_lose_it() {
        let (base, root) = repository("branches");
        commit(&root, "a.txt", "first");
        create_branch(&root, "topic/ünicode", None).unwrap();
        commit(&root, "b.txt", "only here");
        run(&root, &["switch", "-q", "main"]).unwrap();
        assert_eq!(
            delete_branch(&root, "topic/ünicode", false),
            Ok(Removal::WouldLose(1))
        );
        rename_branch(&root, "topic/ünicode", "kept").unwrap();
        assert_eq!(delete_branch(&root, "kept", true), Ok(Removal::Done));
        create_branch(&root, "merged", None).unwrap();
        run(&root, &["switch", "-q", "main"]).unwrap();
        assert_eq!(delete_branch(&root, "merged", false), Ok(Removal::Done));
        assert!(create_branch(&root, "-D", None).is_err());
        assert!(delete_branch(&root, "main", false).is_err());
        fs::remove_dir_all(base).ok();
    }

    #[test]
    fn a_stash_is_named_kept_shown_and_put_back() {
        let (base, root) = repository("stash");
        commit(&root, "a.txt", "one\n");
        fs::write(root.join("a.txt"), "two\n").unwrap();
        fs::write(root.join("new file.txt"), "new\n").unwrap();
        stash(&root, "half done").unwrap();
        let kept = stashes(&root).unwrap();
        assert!(kept[0].message.ends_with("half done"));
        assert!(status(&root).unwrap().unstaged.is_empty());
        let shown = stash_diff(&root, &kept[0].hash).unwrap();
        assert!(shown.contains("+two") && shown.contains("new file.txt"));
        apply_stash(&root, &kept[0].hash).unwrap();
        assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "two\n");
        drop_stash(&root, &kept[0].hash).unwrap();
        assert!(stashes(&root).unwrap().is_empty());
        assert!(pop_stash(&root, &kept[0].hash).is_err());
        fs::remove_dir_all(base).ok();
    }

    #[test]
    fn a_worktree_with_changes_is_only_removed_when_told_to_lose_them() {
        let (base, root) = repository("worktree");
        commit(&root, "a.txt", "one\n");
        let folder = worktree_folder(&root, "agent/fix it");
        assert!(add_worktree(&root, "agent/fix it", &folder).is_err());
        let folder = worktree_folder(&root, "agent/fix");
        assert_eq!(folder, base.join("my repo-agent-fix"));
        add_worktree(&root, "agent/fix", &folder).unwrap();
        let listed = worktrees(&root).unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[1].branch.as_deref(), Some("agent/fix"));
        fs::write(folder.join("unsaved work.txt"), "x").unwrap();
        assert_eq!(
            remove_worktree(&root, &folder, false),
            Ok(Removal::WouldLose(1))
        );
        assert!(folder.join("unsaved work.txt").exists());
        assert_eq!(remove_worktree(&root, &folder, true), Ok(Removal::Done));
        assert!(!folder.exists());
        fs::remove_dir_all(base).ok();
    }

    #[test]
    fn commits_that_no_branch_has_are_told_before_their_worktree_goes() {
        let (base, root) = repository("detached");
        commit(&root, "a.txt", "one");
        let folder = worktree_folder(&root, "agent");
        add_worktree(&root, "agent", &folder).unwrap();
        run(&folder, &["switch", "-q", "--detach"]).unwrap();
        commit(&folder, "b.txt", "only here");
        assert_eq!(
            remove_worktree(&root, &folder, false),
            Ok(Removal::WouldLeave(1))
        );
        run(&folder, &["branch", "kept"]).unwrap();
        assert_eq!(remove_worktree(&root, &folder, false), Ok(Removal::Done));
        fs::remove_dir_all(base).ok();
    }

    #[test]
    fn undoing_never_empties_a_branch_whose_history_is_elsewhere() {
        let (base, root) = repository("shallow");
        commit(&root, "a.txt", "one");
        commit(&root, "b.txt", "two");
        let tip = |root: &Path| run(root, &["rev-parse", "HEAD"]).unwrap();
        let address = format!("file://{}", root.to_string_lossy().replace('\\', "/"));
        run(&base, &["clone", "-q", "--depth", "1", &address, "shallow"]).unwrap();
        let shallow = base.join("shallow");
        let before = tip(&shallow);
        assert!(undo_last_commit(&shallow).unwrap_err().contains("shallow"));
        assert_eq!(tip(&shallow), before);

        create_branch(&root, "side", Some("HEAD^")).unwrap();
        commit(&root, "c.txt", "three");
        run(&root, &["merge", "-q", "--no-edit", "main"]).unwrap();
        let merged = tip(&root);
        assert!(undo_last_commit(&root).unwrap_err().contains("merge"));
        assert_eq!(tip(&root), merged);

        run(&root, &["switch", "-q", "--detach", "main^"]).unwrap();
        assert!(undo_last_commit(&root).is_err());
        assert_eq!(tip(&root), run(&root, &["rev-parse", "main^"]).unwrap());
        fs::remove_dir_all(base).ok();
    }

    #[test]
    fn the_last_commit_can_be_amended_or_undone_and_keeps_its_changes() {
        let (base, root) = repository("undo");
        commit(&root, "a.txt", "one");
        commit(&root, "b.txt", "two");
        amend(&root, "second").unwrap();
        let log = || run(&root, &["log", "--format=%s"]).unwrap();
        assert_eq!(log(), "second\none\n");
        undo_last_commit(&root).unwrap();
        assert_eq!(log(), "one\n");
        assert_eq!(status(&root).unwrap().staged[0].path, "b.txt");
        undo_last_commit(&root).unwrap();
        assert!(run(&root, &["rev-parse", "-q", "--verify", "HEAD"]).is_err());
        assert_eq!(status(&root).unwrap().staged.len(), 2);
        fs::remove_dir_all(base).ok();
    }
}
