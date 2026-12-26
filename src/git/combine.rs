use super::{command, run};
use crate::files;
use std::path::{Path, PathBuf};
use std::{fs, io};

const OVERLAP: &str =
    "Some changes overlap. Open the files marked !, choose what to keep, then press Continue";

const OWN_OVERLAP: &str = "It worked, but changes you had not committed overlap with it. Open the files marked ! and choose what to keep. A stash holds your changes too";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Underway {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

impl Underway {
    pub fn name(self) -> &'static str {
        match self {
            Self::Merge => "Merge",
            Self::Rebase => "Rebase",
            Self::CherryPick => "Cherry-pick",
            Self::Revert => "Revert",
        }
    }

    fn command(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Rebase => "rebase",
            Self::CherryPick => "cherry-pick",
            Self::Revert => "revert",
        }
    }
}

pub fn folder(root: &Path) -> Option<PathBuf> {
    let git = root.join(".git");
    if git.is_dir() {
        return Some(git);
    }
    let told = fs::read_to_string(git).ok()?;
    Some(root.join(told.strip_prefix("gitdir:")?.trim()))
}

pub fn folders(root: &Path) -> Vec<PathBuf> {
    let own = folder(root);
    let shared = own.as_ref().and_then(|own| {
        let told = fs::read_to_string(own.join("commondir")).ok()?;
        Some(own.join(told.trim()))
    });
    let known = own.into_iter().chain(shared);
    known
        .map(|folder| files::resolved(&folder))
        .filter(|folder| folder.is_dir())
        .collect()
}

pub fn underway(root: &Path) -> Option<Underway> {
    let folder = folder(root)?;
    [
        ("rebase-merge", Underway::Rebase),
        ("rebase-apply", Underway::Rebase),
        ("MERGE_HEAD", Underway::Merge),
        ("CHERRY_PICK_HEAD", Underway::CherryPick),
        ("REVERT_HEAD", Underway::Revert),
    ]
    .into_iter()
    .find(|(name, _)| folder.join(name).exists())
    .map(|(_, underway)| underway)
}

fn combine(root: &Path, args: &[&str]) -> Result<(), String> {
    let done = run(root, args).map(drop);
    match run(root, &["ls-files", "--unmerged"]) {
        Ok(left) if !left.is_empty() => Err(match done {
            Ok(()) => OWN_OVERLAP,
            Err(_) => OVERLAP,
        }
        .to_owned()),
        _ => done,
    }
}

pub fn merge(root: &Path, branch: &str) -> Result<(), String> {
    combine(root, &["merge", "--no-edit", "--autostash", branch])
}

pub fn rebase(root: &Path, onto: &str) -> Result<(), String> {
    combine(root, &["rebase", "--autostash", onto])
}

pub fn revert(root: &Path, hash: &str) -> Result<(), String> {
    combine(root, &["revert", "--no-edit", hash])
}

pub fn pull(root: &Path, rebase: bool) -> Result<(), String> {
    let how = if rebase { "--rebase" } else { "--no-rebase" };
    combine(root, &["pull", how, "--no-edit", "--autostash"])
}

pub fn go_on(root: &Path, underway: Underway) -> Result<(), String> {
    combine(root, &[underway.command(), "--continue"])
}

pub fn abort(root: &Path, underway: Underway) -> Result<(), String> {
    run(root, &[underway.command(), "--abort"]).map(drop)
}

pub fn push_over(root: &Path) -> Result<(), String> {
    run(root, &["push", "--force-with-lease", "--force-if-includes"]).map(drop)
}

pub fn remote_branches(root: &Path) -> Result<Vec<String>, String> {
    let listed = run(
        root,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname)",
            "refs/remotes",
        ],
    )?;
    Ok(listed
        .lines()
        .filter_map(|name| name.strip_prefix("refs/remotes/"))
        .filter(|name| !name.ends_with("/HEAD"))
        .map(str::to_owned)
        .collect())
}

pub fn switch_to_remote(root: &Path, branch: &str) -> Result<(), String> {
    run(root, &["switch", "--track", branch]).map(drop)
}

pub fn fetch_quietly(root: &Path) -> bool {
    command(root)
        .args(["-c", "credential.interactive=false"])
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(["fetch", "--prune", "--quiet"])
        .env("GCM_INTERACTIVE", "never")
        .env("SSH_ASKPASS_REQUIRE", "never")
        .output()
        .is_ok_and(|done| done.status.success())
}

pub fn ignore(root: &Path, path: &str) -> Result<(), String> {
    let list = root.join(".gitignore");
    let mut text = match fs::read_to_string(&list) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("{}: {error}", list.display())),
    };
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    if !text.is_empty() && !text.ends_with('\n') {
        text.push_str(end);
    }
    text.push('/');
    for letter in path.chars() {
        if "\\*?[ ".contains(letter) {
            text.push('\\');
        }
        text.push(letter);
    }
    text.push_str(end);
    crate::files::write(&list, text.as_bytes())
        .map_err(|error| format!("{}: {error}", list.display()))
}

#[cfg(test)]
mod tests {
    use super::super::tests::repository_with;
    use super::super::{self as git, Change};
    use super::*;

    fn commit(root: &Path, name: &str, text: &str) {
        fs::write(root.join(name), text).unwrap();
        run(root, &["add", "-A"]).unwrap();
        git::commit(root, text.trim()).unwrap();
    }

    fn subjects(root: &Path) -> Vec<String> {
        let read = git::repository(root).unwrap();
        read.commits.into_iter().map(|one| one.subject).collect()
    }

    #[test]
    fn a_branch_is_merged_and_a_conflict_waits_until_it_is_solved_or_given_up() {
        let root = repository_with("combine", &[("a.txt", "one\n")]);
        git::manage::create_branch(&root, "side", None).unwrap();
        commit(&root, "b.txt", "beside\n");
        git::switch(&root, "main").unwrap();
        commit(&root, "c.txt", "own\n");
        merge(&root, "side").unwrap();
        assert!(root.join("b.txt").exists());

        git::switch(&root, "side").unwrap();
        commit(&root, "a.txt", "side\n");
        git::switch(&root, "main").unwrap();
        commit(&root, "a.txt", "main\n");
        assert_eq!(merge(&root, "side").unwrap_err(), OVERLAP);
        assert_eq!(underway(&root), Some(Underway::Merge));
        abort(&root, Underway::Merge).unwrap();
        assert_eq!(underway(&root), None);
        assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "main\n");

        assert_eq!(rebase(&root, "side").unwrap_err(), OVERLAP);
        assert_eq!(underway(&root), Some(Underway::Rebase));
        assert_eq!(go_on(&root, Underway::Rebase).unwrap_err(), OVERLAP);
        let fight = git::status(&root).unwrap().unstaged;
        assert_eq!(fight[0].change, Change::Conflicted);
        fs::write(root.join("a.txt"), "both\n").unwrap();
        git::stage_files(&root, &fight).unwrap();
        go_on(&root, Underway::Rebase).unwrap();
        assert_eq!(underway(&root), None);
        assert_eq!(subjects(&root)[0], "main");

        revert(&root, "HEAD").unwrap();
        assert_eq!(subjects(&root)[0], "Revert \"main\"");
        assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "side\n");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn own_changes_that_overlap_with_what_came_in_are_told_and_kept() {
        let root = repository_with("combine-own", &[("a.txt", "one\n")]);
        git::manage::create_branch(&root, "side", None).unwrap();
        commit(&root, "a.txt", "side\n");
        git::switch(&root, "main").unwrap();
        fs::write(root.join("a.txt"), "mine\n").unwrap();
        assert_eq!(merge(&root, "side").unwrap_err(), OWN_OVERLAP);
        let read = git::repository(&root).unwrap();
        assert_eq!(read.commits[0].subject, "side");
        assert_eq!(read.status.unstaged[0].change, Change::Conflicted);
        assert_eq!(read.stashes.len(), 1);
        assert!(git::stage_files(&root, &read.status.unstaged).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn commits_on_both_sides_are_combined_and_a_remote_branch_is_checked_out() {
        let origin = repository_with("both-origin", &[("a.txt", "one\n")]);
        let root = origin.with_file_name(format!("lattice-both-clone-{}", std::process::id()));
        let address = origin.to_string_lossy().into_owned();
        let place = root.to_string_lossy().into_owned();
        run(
            &origin,
            &["clone", "-q", "-c", "core.autocrlf=false", &address, &place],
        )
        .unwrap();
        for args in [
            ["config", "user.name", "Test"],
            ["config", "user.email", "test@example.com"],
        ] {
            run(&root, &args).unwrap();
        }
        git::manage::create_branch(&origin, "topic/new", None).unwrap();
        git::switch(&origin, "main").unwrap();
        commit(&origin, "theirs.txt", "theirs\n");
        commit(&root, "mine.txt", "mine\n");
        assert!(git::pull(&root).unwrap_err().contains("press Pull again"));
        fs::write(root.join("a.txt"), "not committed\n").unwrap();
        pull(&root, true).unwrap();
        assert_eq!(subjects(&root)[..2], ["mine", "theirs"]);
        assert_eq!(
            fs::read_to_string(root.join("a.txt")).unwrap(),
            "not committed\n"
        );
        assert!(fetch_quietly(&root));
        assert_eq!(
            remote_branches(&root).unwrap().len(),
            2,
            "origin/HEAD is not a branch"
        );
        switch_to_remote(&root, "origin/topic/new").unwrap();
        let status = git::status(&root).unwrap();
        assert_eq!(status.branch, "topic/new");
        assert_eq!(status.upstream.as_deref(), Some("origin/topic/new"));
        fs::remove_dir_all(origin).unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_ignored_file_leaves_the_list_whatever_its_name_is() {
        let root = repository_with("ignored", &[(".gitignore", "target")]);
        for name in ["a [1].txt", "a 1.txt", "b.txt"] {
            fs::write(root.join(name), "").unwrap();
        }
        ignore(&root, "a [1].txt").unwrap();
        let read = git::status(&root).unwrap().unstaged;
        let names = read.iter().map(|file| file.path.as_str());
        assert_eq!(
            names.collect::<Vec<_>>(),
            [".gitignore", "a 1.txt", "b.txt"]
        );
        fs::remove_dir_all(root).unwrap();
    }
}
