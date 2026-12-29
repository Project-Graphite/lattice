pub use super::disk::recycle;
use super::disk::{copy_file, restore, same, shift};
use crate::custom::is_plain_name;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq)]
pub enum Done {
    Made(Vec<PathBuf>),
    Moved(Vec<(PathBuf, PathBuf)>),
    Deleted(Vec<PathBuf>),
}

impl Done {
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Made(paths) | Self::Deleted(paths) => paths.is_empty(),
            Self::Moved(pairs) => pairs.is_empty(),
        }
    }

    pub fn is_inside(&self, folders: &[PathBuf]) -> bool {
        let inside = |path: &PathBuf| folders.iter().any(|folder| path.starts_with(folder));
        match self {
            Self::Made(paths) | Self::Deleted(paths) => paths.iter().all(inside),
            Self::Moved(pairs) => pairs.iter().all(|(_, to)| inside(to)),
        }
    }
}

pub fn edited_since(path: &Path, when: SystemTime) -> bool {
    fs::symlink_metadata(path).is_ok_and(|about| {
        about.modified().is_ok_and(|edited| edited > when)
            || about.is_dir() && super::entries(path).any(|entry| edited_since(&entry.path(), when))
    })
}

pub fn is_there(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

pub fn told(path: &Path, error: io::Error) -> String {
    format!("{}: {error}", super::name(path))
}

pub fn taken(path: &Path) -> String {
    format!("{} already exists here", super::name(path))
}

fn parts(typed: &str) -> Result<PathBuf, String> {
    let parts = typed
        .trim_end_matches(['/', '\\'])
        .split(['/', '\\'])
        .collect::<Vec<_>>();
    if parts.iter().all(|part| is_plain_name(part)) {
        Ok(parts.iter().collect())
    } else {
        Err(format!("Invalid name: \"{typed}\""))
    }
}

pub fn create(folder: &Path, typed: &str, as_folder: bool) -> Result<PathBuf, String> {
    let as_folder = as_folder || typed.ends_with(['/', '\\']);
    let target = folder.join(parts(typed)?);
    if is_there(&target) {
        return Err(taken(&target));
    }
    let made = if as_folder {
        fs::create_dir_all(&target)
    } else {
        fs::create_dir_all(target.parent().unwrap_or(folder))
            .and_then(|()| fs::File::create_new(&target).map(drop))
    };
    made.map_err(|error| told(&target, error))?;
    Ok(target)
}

pub fn relocate(from: &Path, to: &Path) -> io::Result<()> {
    match shift(from, to) {
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => carry(from, to),
        moved => moved,
    }
}

fn carry(from: &Path, to: &Path) -> io::Result<()> {
    copy(from, to)?;
    recycle(&[from.to_owned()]).map_err(io::Error::other)
}

pub fn delete(mut paths: Vec<PathBuf>) -> (Done, Option<String>) {
    let problem = recycle(&paths).err();
    paths.retain(|path| !is_there(path));
    (Done::Deleted(paths), problem)
}

pub fn rename(path: &Path, typed: &str) -> Result<PathBuf, String> {
    let parent = path.parent().unwrap_or(path);
    let target = parent.join(parts(typed)?);
    if !same(path, &target) {
        if is_there(&target) {
            return Err(taken(&target));
        }
        if target.starts_with(path) {
            return Err("A folder cannot go inside itself".to_owned());
        }
    }
    fs::create_dir_all(target.parent().unwrap_or(parent))
        .and_then(|()| relocate(path, &target))
        .map_err(|error| told(path, error))?;
    Ok(target)
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if fs::symlink_metadata(from)?.is_dir() {
        fs::create_dir(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        copy_file(from, to)
    }
}

pub fn free_name(folder: &Path, source: &Path) -> PathBuf {
    let name = super::name(source);
    let (stem, end) = name.split_at(super::stem_end(&name, source.is_dir()));
    let mut path = folder.join(&name);
    let mut at = 1;
    while is_there(&path) {
        path = folder.join(match at {
            1 => format!("{stem} copy{end}"),
            _ => format!("{stem} copy {at}{end}"),
        });
        at += 1;
    }
    path
}

pub fn copy_into(sources: &[PathBuf], folder: &Path) -> (Done, Option<String>) {
    let mut made = Vec::new();
    for source in sources {
        if folder.starts_with(source) {
            return (
                Done::Made(made),
                Some("A folder cannot go inside itself".to_owned()),
            );
        }
        let target = free_name(folder, source);
        let copied = copy(source, &target);
        if is_there(&target) {
            made.push(target);
        }
        if let Err(error) = copied {
            return (Done::Made(made), Some(told(source, error)));
        }
    }
    (Done::Made(made), None)
}

pub fn move_into(sources: &[PathBuf], folder: &Path) -> (Done, Option<String>) {
    let mut moved = Vec::new();
    for source in sources {
        if source.parent() == Some(folder) {
            continue;
        }
        let target = folder.join(super::name(source));
        let problem = if folder.starts_with(source) {
            Some("A folder cannot go inside itself".to_owned())
        } else if is_there(&target) {
            Some(taken(&target))
        } else {
            relocate(source, &target)
                .err()
                .map(|error| told(source, error))
        };
        if problem.is_some() {
            return (Done::Moved(moved), problem);
        }
        moved.push((source.clone(), target));
    }
    (Done::Moved(moved), None)
}

pub fn move_back(pairs: &[(PathBuf, PathBuf)]) -> (usize, Option<String>) {
    for (at, (from, to)) in pairs.iter().enumerate().rev() {
        let problem = if is_there(from) && !same(from, to) {
            Some(taken(from))
        } else {
            relocate(to, from).err().map(|error| told(to, error))
        };
        if problem.is_some() {
            return (at + 1, problem);
        }
    }
    (0, None)
}

pub fn undo(done: &Done) -> Result<(), String> {
    match done {
        Done::Made(paths) => {
            let there = paths
                .iter()
                .filter(|path| is_there(path))
                .cloned()
                .collect::<Vec<_>>();
            if there.is_empty() {
                Ok(())
            } else {
                recycle(&there)
            }
        }
        Done::Moved(pairs) => move_back(pairs).1.map_or(Ok(()), Err),
        Done::Deleted(paths) => paths.iter().try_for_each(|path| restore(path)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("lattice-ops-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn new_files_and_names_are_made_without_overwriting() {
        let root = scratch("new");
        let file = create(&root, "a/b/c.rs", false).unwrap();
        assert_eq!(file, root.join("a").join("b").join("c.rs"));
        assert!(file.is_file());
        assert!(create(&root, "d/", false).unwrap().is_dir());
        fs::write(&file, "kept").unwrap();
        assert!(create(&root, "a/b/c.rs", false).is_err());
        for bad in ["", "..", "a/../b", r"C:\x", "x:y", "trail.", "a//b"] {
            assert!(create(&root, bad, false).is_err(), "{bad}");
        }
        fs::write(root.join("other.txt"), "other").unwrap();
        assert!(rename(&root.join("other.txt"), "a/b/c.rs").is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "kept");
        let renamed = rename(&file, "C.rs").unwrap();
        assert_eq!(super::super::name(&renamed), "C.rs");
        assert!(rename(&root.join("a"), "a/b/a").is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn copies_get_a_free_name_and_moves_refuse_to_overwrite() {
        let root = scratch("copy");
        fs::create_dir_all(root.join("from").join("inner")).unwrap();
        fs::create_dir_all(root.join("to")).unwrap();
        fs::write(root.join("from").join("inner").join("a.txt"), "one").unwrap();
        fs::write(root.join("from").join("b.txt"), "two").unwrap();
        fs::write(root.join("to").join("b.txt"), "mine").unwrap();
        let sources = [
            root.join("from").join("b.txt"),
            root.join("from").join("inner"),
        ];
        let (done, problem) = move_into(&sources, &root.join("to"));
        assert_eq!(done, Done::Moved(Vec::new()));
        assert!(problem.unwrap().contains("already exists"));
        let (first, problem) = copy_into(&sources, &root.join("to"));
        assert_eq!(problem, None);
        assert_eq!(
            first,
            Done::Made(vec![
                root.join("to").join("b copy.txt"),
                root.join("to").join("inner")
            ])
        );
        assert_eq!(
            free_name(&root.join("to"), &sources[0]),
            root.join("to").join("b copy 2.txt")
        );
        assert_eq!(
            fs::read_to_string(root.join("to").join("b.txt")).unwrap(),
            "mine"
        );
        assert!(
            copy_into(&[root.join("from")], &root.join("from").join("inner"))
                .1
                .is_some()
        );
        let (moved, problem) = move_into(&[root.join("from").join("inner")], &root);
        assert_eq!(problem, None);
        assert!(root.join("inner").join("a.txt").is_file());
        undo(&moved).unwrap();
        assert!(
            root.join("from").join("inner").join("a.txt").is_file() && !root.join("inner").exists()
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn what_an_undo_that_stopped_already_put_back_is_known() {
        let root = scratch("partly");
        let to = root.join("to");
        fs::create_dir_all(&to).unwrap();
        let sources = ["a.txt", "b.txt", "c.txt"].map(|name| root.join(name));
        for source in &sources {
            fs::write(source, "mine").unwrap();
        }
        let (moved, problem) = move_into(&sources, &to);
        assert_eq!(problem, None);
        let Done::Moved(pairs) = moved else {
            unreachable!();
        };
        let aside = root.join("aside.txt");
        fs::rename(&pairs[1].1, &aside).unwrap();
        fs::write(&sources[1], "someone else").unwrap();
        let (left, problem) = move_back(&pairs);
        assert_eq!((left, problem), (2, Some(taken(&sources[1]))));
        assert_eq!(fs::read_to_string(&sources[2]).unwrap(), "mine");
        assert!(!sources[0].exists());
        fs::rename(&aside, &pairs[1].1).unwrap();
        fs::remove_file(&sources[1]).unwrap();
        assert_eq!(move_back(&pairs[..left]), (0, None));
        assert!(sources.iter().all(|source| source.is_file()));
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_that_leads_nowhere_keeps_its_place() {
        let root = scratch("nowhere");
        let (link, other) = (root.join("a.txt"), root.join("b.txt"));
        std::os::unix::fs::symlink("gone", &link).unwrap();
        fs::write(&other, "other").unwrap();
        fs::create_dir_all(root.join("in")).unwrap();
        fs::write(root.join("in").join("a.txt"), "inner").unwrap();
        assert!(create(&root, "a.txt", false).is_err());
        assert!(rename(&other, "a.txt").is_err());
        assert_eq!(free_name(&root, &link), root.join("a copy.txt"));
        assert!(
            move_into(&[root.join("in").join("a.txt")], &root)
                .1
                .is_some()
        );
        let moved = (link.clone(), root.join("in").join("a.txt"));
        assert!(undo(&Done::Moved(vec![moved])).is_err());
        assert!(restore(&link).unwrap_err().contains("already exists"));
        assert_eq!(fs::read_link(&link).unwrap(), Path::new("gone"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn what_goes_to_another_drive_arrives_whole_and_the_old_one_goes_to_the_bin() {
        let root = scratch("drive");
        let (from, to) = (root.join("garden"), root.join("moved"));
        fs::create_dir_all(from.join("beds")).unwrap();
        fs::write(from.join("beds").join("plums.txt"), "ripe").unwrap();
        carry(&from, &to).unwrap();
        let plums = |folder: &Path| fs::read_to_string(folder.join("beds").join("plums.txt"));
        assert_eq!(plums(&to).unwrap(), "ripe");
        assert!(!from.exists());
        restore(&from).unwrap();
        assert_eq!(plums(&from).unwrap(), "ripe");
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_copy_or_delete_that_stops_halfway_can_be_undone() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = scratch("halfway");
        let garden = root.join("garden");
        fs::create_dir_all(&garden).unwrap();
        for name in ["a.txt", "b.txt"] {
            fs::write(garden.join(name), name).unwrap();
        }
        fs::write(root.join("loose.txt"), "loose").unwrap();
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(garden.join("b.txt"))
            .unwrap();
        let (copied, problem) = copy_into(std::slice::from_ref(&garden), &root);
        assert!(problem.is_some());
        assert_eq!(copied, Done::Made(vec![root.join("garden copy")]));
        undo(&copied).unwrap();
        assert!(!root.join("garden copy").exists());
        let (deleted, problem) = delete(vec![root.join("loose.txt"), garden.join("b.txt")]);
        assert!(problem.is_some());
        assert_eq!(deleted, Done::Deleted(vec![root.join("loose.txt")]));
        drop(held);
        undo(&deleted).unwrap();
        assert_eq!(fs::read_to_string(root.join("loose.txt")).unwrap(), "loose");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn paths_over_the_old_windows_limit_are_moved_and_copied() {
        let root = scratch("long");
        let deep = root.join("a folder with a long name ".repeat(9).trim());
        fs::create_dir_all(&deep).unwrap();
        fs::write(root.join("a.txt"), "far").unwrap();
        let (moved, problem) = move_into(&[root.join("a.txt")], &deep);
        assert_eq!(problem, None);
        assert!(deep.join("a.txt").as_os_str().len() > 260);
        let (_, problem) = copy_into(&[deep.join("a.txt")], &deep);
        assert_eq!(problem, None);
        assert_eq!(fs::read_to_string(deep.join("a copy.txt")).unwrap(), "far");
        undo(&moved).unwrap();
        assert!(root.join("a.txt").is_file() && !deep.join("a.txt").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_deleted_folder_comes_back_from_the_recycle_bin() {
        let root = scratch("bin");
        let folder = root.join("gone");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("a.txt"), "back").unwrap();
        recycle(std::slice::from_ref(&folder)).unwrap();
        assert!(!folder.exists());
        undo(&Done::Deleted(vec![folder.clone()])).unwrap();
        assert_eq!(fs::read_to_string(folder.join("a.txt")).unwrap(), "back");
        assert!(undo(&Done::Deleted(vec![root.join("never")])).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
