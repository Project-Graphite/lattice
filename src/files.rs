#[cfg_attr(target_os = "linux", path = "linux/clipboard.rs")]
pub mod clipboard;
#[cfg_attr(target_os = "linux", path = "linux/disk.rs")]
mod disk;
pub mod ops;
mod write;

use crate::wsl;
use std::fs;
use std::io;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};
pub use write::write;

const HUBS: [&str; 2] = [".agents", ".archive"];
pub const MARKS: [&str; 4] = [".hg", ".svn", "node_modules", "target"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub folder: bool,
    pub quiet: bool,
}

pub fn list(folder: &Path) -> io::Result<Vec<Item>> {
    let mut items = fs::read_dir(folder)?
        .flatten()
        .filter(|entry| entry.file_name() != ".git")
        .map(|entry| {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            Item {
                folder: entry
                    .file_type()
                    .is_ok_and(|kind| kind.is_dir() || (kind.is_symlink() && path.is_dir())),
                quiet: MARKS.contains(&name.as_str()),
                path,
                name,
            }
        })
        .collect::<Vec<_>>();
    items.sort_by_cached_key(|item| (!item.folder, item.name.to_lowercase()));
    Ok(items)
}

pub fn stem_end(name: &str, folder: bool) -> usize {
    name.rfind('.')
        .filter(|&at| at > 0 && !folder)
        .unwrap_or(name.len())
}

pub fn only_folder(folder: &Path) -> Option<PathBuf> {
    let mut entries = fs::read_dir(folder).ok()?.flatten();
    let only = entries.next()?;
    (entries.next().is_none() && only.file_type().is_ok_and(|kind| kind.is_dir()))
        .then(|| only.path())
}

pub fn hubs(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for ancestor in folder
        .ancestors()
        .filter(|folder| folder.parent().is_some())
    {
        for entry in fs::read_dir(ancestor).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if HUBS.contains(&name.as_str()) && entry.path().is_dir() {
                found.push(entry.path());
            }
        }
    }
    found.sort_by_key(|hub| {
        (
            std::cmp::Reverse(hub.components().count()),
            hub.file_name().map(|name| name.to_ascii_lowercase()),
        )
    });
    found
}

pub fn short(path: &Path, home: &Path) -> String {
    if let Some(label) = wsl::label(path) {
        return label;
    }
    path.strip_prefix(home).map_or_else(
        |_| {
            let mut text = path.display().to_string();
            if text.as_bytes().get(1) == Some(&b':') {
                text[..1].make_ascii_uppercase();
            }
            text
        },
        |rest| match rest.as_os_str().is_empty() {
            true => "~".to_owned(),
            false => format!("~{MAIN_SEPARATOR}{}", rest.display()),
        },
    )
}

pub fn name(path: &Path) -> String {
    wsl::title(path).unwrap_or_else(|| {
        path.file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hubs_are_found_up_the_tree_whatever_their_case() {
        let root = std::env::temp_dir().join(format!("lattice-files-{}", std::process::id()));
        let project = root.join("work").join("app");
        for folder in [
            "work/.agents",
            "work/.Archive",
            "work/app/.agents",
            "work/app/src",
        ] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        fs::write(project.join("a.txt"), "").unwrap();
        let hubs = hubs(&project)
            .into_iter()
            .filter_map(|hub| Some(hub.strip_prefix(&root).ok()?.to_owned()))
            .collect::<Vec<_>>();
        assert_eq!(
            hubs,
            ["work/app/.agents", "work/.agents", "work/.Archive"].map(PathBuf::from)
        );
        let names = list(&project)
            .unwrap()
            .into_iter()
            .map(|item| item.name)
            .collect::<Vec<_>>();
        assert_eq!(names, [".agents", "src", "a.txt"]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn paths_under_home_are_shortened() {
        let home = Path::new("C:/Users/me");
        assert_eq!(
            short(Path::new("C:/Users/me/code"), home),
            format!("~{MAIN_SEPARATOR}code")
        );
        assert_eq!(short(Path::new("C:/Users/me"), home), "~");
        assert_eq!(short(Path::new(r"D:\code"), home), r"D:\code");
    }
}
