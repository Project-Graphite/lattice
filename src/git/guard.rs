use super::combine;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock};

static TRUSTED: RwLock<BTreeMap<PathBuf, bool>> = RwLock::new(BTreeMap::new());
const STARTS_PROGRAMS: [(&str, &[&str]); 10] = [
    (
        "core",
        &["alternaterefscommand", "askpass", "gitproxy", "sshcommand"],
    ),
    ("credential", &["helper"]),
    ("diff", &["external", "command", "textconv"]),
    ("filter", &["clean", "smudge", "process"]),
    ("gpg", &["program"]),
    ("include", &["path"]),
    ("includeif", &["path"]),
    ("merge", &["driver"]),
    ("protocol", &["allow"]),
    ("remote", &["uploadpack", "receivepack", "vcs"]),
];
const LARGE_FILES: [&str; 3] = [
    "git-lfs clean -- %f",
    "git-lfs smudge -- %f",
    "git-lfs filter-process",
];

pub fn trust(folders: &BTreeMap<PathBuf, bool>) {
    let mut trusted = TRUSTED.write().unwrap_or_else(PoisonError::into_inner);
    trusted.clone_from(folders);
}

pub fn is_held_back(root: &Path) -> bool {
    waits(
        root,
        &TRUSTED.read().unwrap_or_else(PoisonError::into_inner),
    )
}

fn waits(root: &Path, trusted: &BTreeMap<PathBuf, bool>) -> bool {
    let answer = root.ancestors().find_map(|at| trusted.get(at));
    answer != Some(&true) && combine::folder(root).is_some_and(|git| names_programs(&git))
}

fn names_programs(git: &Path) -> bool {
    let shared = fs::read_to_string(git.join("commondir"))
        .ok()
        .map(|told| git.join(told.trim()));
    let places = shared.iter().map(PathBuf::as_path).chain([git]);
    places
        .flat_map(|folder| ["config", "config.worktree"].map(|name| folder.join(name)))
        .filter_map(|config| fs::read(config).ok())
        .any(|config| starts_programs(&String::from_utf8_lossy(&config)))
        || inner(&shared.as_deref().unwrap_or(git).join("modules"))
}

fn inner(modules: &Path) -> bool {
    let folders = fs::read_dir(modules).into_iter().flatten().flatten();
    folders.map(|entry| entry.path()).any(|folder| {
        if folder.join("HEAD").exists() {
            names_programs(&folder)
        } else {
            inner(&folder)
        }
    })
}

fn header_end(line: &str) -> Option<usize> {
    let (mut quoted, mut escaped) = (false, false);
    line.char_indices().find_map(|(at, letter)| {
        match letter {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => quoted = !quoted,
            ']' if !quoted => return Some(at),
            _ => {}
        }
        None
    })
}

fn starts_programs(config: &str) -> bool {
    let mut names: &[&str] = &[];
    for line in config.trim_start_matches('\u{feff}').lines() {
        let mut line = line.trim();
        while line.starts_with('[')
            && let Some(end) = header_end(line)
        {
            let section = line[1..end].split(['"', '.', ' ', '\t']).next();
            let section = section.unwrap_or_default().to_lowercase();
            let known = STARTS_PROGRAMS.iter().find(|(name, _)| *name == section);
            names = known.map_or(&[], |(_, names)| names);
            line = line[end + 1..].trim_start();
        }
        let (name, value) = line.split_once('=').unwrap_or((line, ""));
        if names.contains(&name.trim().to_lowercase().as_str())
            && !LARGE_FILES.contains(&value.trim())
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_that_start_programs_are_found_however_they_are_written() {
        for config in [
            "[filter \"a\"]\n\tclean = run this",
            "[Filter \"a]b\"] Process=run this",
            "[core]\n\tbare = false\n[diff.words]\ntextconv = run this",
            "[include]\n\tpath = ../elsewhere",
            "[core]\n\taskPass = run this",
            "[filter \"lfs\"]\n\tclean = git-lfs clean -- %f; run this",
        ] {
            assert!(starts_programs(config), "{config}");
        }
        for config in [
            "[core]\n\tfilemode = false\n\thookspath = .husky\n[remote \"origin\"]\n\turl = https://example.invalid/clean",
            "[filter \"lfs\"]\n\tclean = git-lfs clean -- %f\n\tprocess = git-lfs filter-process\n\trequired = true",
            "[branch \"process\"]\n\tremote = origin",
        ] {
            assert!(!starts_programs(config), "{config}");
        }
    }

    #[test]
    fn a_repository_with_such_settings_waits_until_its_folder_is_trusted() {
        let root = std::env::temp_dir().join(format!("lattice-guard-{}", std::process::id()));
        let inside = root.join("one").join("src");
        fs::create_dir_all(&inside).unwrap();
        super::super::run(&root.join("one"), &["init", "-q"]).unwrap();
        assert_eq!(super::super::root(&inside), Some(root.join("one")));
        super::super::run(&root.join("one"), &["config", "filter.a.clean", "echo"]).unwrap();
        assert_eq!(super::super::root(&inside), None);
        assert_eq!(super::super::held_back(&inside), Some(root.join("one")));
        assert!(super::super::repositories(std::slice::from_ref(&root)).is_empty());
        assert!(!waits(
            &root.join("one"),
            &BTreeMap::from([(root.clone(), true)])
        ));
        fs::remove_dir_all(root).unwrap();
    }
}
