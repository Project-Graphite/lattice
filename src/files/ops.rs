use crate::custom::is_plain_name;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf, Prefix};
use windows_sys::Win32::Foundation::ERROR_NOT_SAME_DEVICE;
use windows_sys::Win32::Storage::FileSystem::{CopyFileW, GetLongPathNameW, MoveFileExW};
use windows_sys::Win32::UI::Shell::{
    FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING,
    SHFILEOPSTRUCTW, SHFileOperationW,
};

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
}

pub fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn wide_of_any_length(path: &Path) -> io::Result<Vec<u16>> {
    let full = std::path::absolute(path)?;
    let on_drive = matches!(
        full.components().next(),
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_))
    );
    let mut name = OsString::from(if on_drive { r"\\?\" } else { "" });
    name.push(full);
    Ok(wide(Path::new(&name)))
}

fn told(path: &Path, error: io::Error) -> String {
    format!("{}: {error}", super::name(path))
}

fn taken(path: &Path) -> String {
    format!("{} already exists here", super::name(path))
}

fn same(one: &Path, other: &Path) -> bool {
    one.to_string_lossy().to_lowercase() == other.to_string_lossy().to_lowercase()
}

fn succeeded(result: i32) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn parts(typed: &str) -> Result<PathBuf, String> {
    let parts = typed
        .trim_end_matches(['/', '\\'])
        .split(['/', '\\'])
        .collect::<Vec<_>>();
    if parts.iter().all(|part| is_plain_name(part)) {
        Ok(parts.iter().collect())
    } else {
        Err(format!("\"{typed}\" cannot be used as a name"))
    }
}

pub fn create(folder: &Path, typed: &str, as_folder: bool) -> Result<PathBuf, String> {
    let as_folder = as_folder || typed.ends_with(['/', '\\']);
    let target = folder.join(parts(typed)?);
    if target.exists() {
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

fn relocate(from: &Path, to: &Path) -> io::Result<()> {
    let (source, target) = (wide_of_any_length(from)?, wide_of_any_length(to)?);
    match succeeded(unsafe { MoveFileExW(source.as_ptr(), target.as_ptr(), 0) }) {
        Err(error) if error.raw_os_error() == Some(ERROR_NOT_SAME_DEVICE as i32) => {
            copy(from, to)?;
            recycle(&[from.to_owned()]).map_err(io::Error::other)
        }
        moved => moved,
    }
}

pub fn rename(path: &Path, typed: &str) -> Result<PathBuf, String> {
    let parent = path.parent().unwrap_or(path);
    let target = parent.join(parts(typed)?);
    if !same(path, &target) {
        if target.exists() {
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
        let (source, target) = (wide_of_any_length(from)?, wide_of_any_length(to)?);
        succeeded(unsafe { CopyFileW(source.as_ptr(), target.as_ptr(), 1) })
    }
}

pub fn free_name(folder: &Path, source: &Path) -> PathBuf {
    let name = super::name(source);
    let (stem, end) = name.split_at(super::stem_end(&name, source.is_dir()));
    let mut path = folder.join(&name);
    let mut at = 1;
    while path.exists() {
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
        if let Err(error) = copy(source, &target) {
            return (Done::Made(made), Some(told(source, error)));
        }
        made.push(target);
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
        } else if target.exists() {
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

pub fn recycle(paths: &[PathBuf]) -> Result<(), String> {
    let mut from = paths.iter().flat_map(|path| wide(path)).collect::<Vec<_>>();
    from.push(0);
    let mut operation = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        fFlags: (FOF_ALLOWUNDO
            | FOF_NOCONFIRMATION
            | FOF_NOERRORUI
            | FOF_SILENT
            | FOF_WANTNUKEWARNING) as u16,
        ..unsafe { std::mem::zeroed() }
    };
    let code = unsafe { SHFileOperationW(&mut operation) };
    if code != 0 || paths.iter().any(|path| path.exists()) {
        return Err("Windows could not move everything to the recycle bin".to_owned());
    }
    Ok(())
}

fn long(path: &Path) -> PathBuf {
    path.ancestors()
        .find_map(|known| {
            let mut full = [0; 1_024];
            let length = unsafe {
                GetLongPathNameW(wide(known).as_ptr(), full.as_mut_ptr(), full.len() as u32)
            } as usize;
            let full = (1..full.len())
                .contains(&length)
                .then(|| PathBuf::from(OsString::from_wide(&full[..length])))?;
            Some(full.join(path.strip_prefix(known).ok()?))
        })
        .unwrap_or_else(|| path.to_owned())
}

fn binned(info: &[u8]) -> Option<(u64, String)> {
    let number = |at: usize| Some(u64::from_le_bytes(info.get(at..at + 8)?.try_into().ok()?));
    if number(0)? != 2 {
        return None;
    }
    let length = u32::from_le_bytes(info.get(24..28)?.try_into().ok()?) as usize;
    let name = info
        .get(28..28 + length * 2)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .take_while(|&unit| unit != 0)
        .collect::<Vec<_>>();
    let name = String::from_utf16_lossy(&name);
    let plain = name.strip_prefix(r"\\?\").unwrap_or(&name);
    Some((number(16)?, plain.to_owned()))
}

fn restore(path: &Path) -> Result<(), String> {
    if path.exists() {
        return Err(taken(path));
    }
    let drive = path.ancestors().last().unwrap_or(path);
    let wanted = long(path);
    let info = fs::read_dir(drive.join("$Recycle.Bin"))
        .map_err(|error| told(path, error))?
        .flatten()
        .filter_map(|owner| fs::read_dir(owner.path()).ok())
        .flat_map(|files| files.flatten())
        .filter(|file| file.file_name().to_string_lossy().starts_with("$I"))
        .filter_map(|file| {
            let (when, original) = binned(&fs::read(file.path()).ok()?)?;
            same(Path::new(&original), &wanted).then(|| (when, file.path()))
        })
        .max_by_key(|(when, _)| *when)
        .map(|(_, info)| info)
        .ok_or_else(|| format!("{} is not in the recycle bin", super::name(path)))?;
    let content = info.with_file_name(super::name(&info).replacen("$I", "$R", 1));
    fs::create_dir_all(path.parent().unwrap_or(drive))
        .and_then(|()| relocate(&content, path))
        .and_then(|()| fs::remove_file(&info))
        .map_err(|error| told(path, error))
}

pub fn undo(done: &Done) -> Result<(), String> {
    match done {
        Done::Made(paths) => {
            let there = paths
                .iter()
                .filter(|path| path.exists())
                .cloned()
                .collect::<Vec<_>>();
            if there.is_empty() {
                Ok(())
            } else {
                recycle(&there)
            }
        }
        Done::Moved(pairs) => pairs.iter().rev().try_for_each(|(from, to)| {
            if from.exists() && !same(from, to) {
                return Err(taken(from));
            }
            relocate(to, from).map_err(|error| told(to, error))
        }),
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
        assert_eq!(file, root.join(r"a\b\c.rs"));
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
        fs::create_dir_all(root.join(r"from\inner")).unwrap();
        fs::create_dir_all(root.join("to")).unwrap();
        fs::write(root.join(r"from\inner\a.txt"), "one").unwrap();
        fs::write(root.join(r"from\b.txt"), "two").unwrap();
        fs::write(root.join(r"to\b.txt"), "mine").unwrap();
        let sources = [root.join(r"from\b.txt"), root.join(r"from\inner")];
        let (done, problem) = move_into(&sources, &root.join("to"));
        assert_eq!(done, Done::Moved(Vec::new()));
        assert!(problem.unwrap().contains("already exists"));
        let (first, problem) = copy_into(&sources, &root.join("to"));
        assert_eq!(problem, None);
        assert_eq!(
            first,
            Done::Made(vec![root.join(r"to\b copy.txt"), root.join(r"to\inner")])
        );
        assert_eq!(
            free_name(&root.join("to"), &sources[0]),
            root.join(r"to\b copy 2.txt")
        );
        assert_eq!(fs::read_to_string(root.join(r"to\b.txt")).unwrap(), "mine");
        assert!(
            copy_into(&[root.join("from")], &root.join(r"from\inner"))
                .1
                .is_some()
        );
        let (moved, problem) = move_into(&[root.join(r"from\inner")], &root);
        assert_eq!(problem, None);
        assert!(root.join(r"inner\a.txt").is_file());
        undo(&moved).unwrap();
        assert!(root.join(r"from\inner\a.txt").is_file() && !root.join("inner").exists());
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
