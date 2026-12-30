#[cfg_attr(target_os = "linux", path = "linux/clipboard.rs")]
pub mod clipboard;
#[cfg_attr(target_os = "linux", path = "linux/disk.rs")]
mod disk;
pub mod ops;
mod write;

use crate::{system, wsl};
use serde::de::DeserializeOwned;
use std::fs::{self, DirEntry};
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher, Hash};
use std::io;
use std::path::{Component, MAIN_SEPARATOR, Path, PathBuf};
use std::time::{Duration, SystemTime};
pub use write::{discard, swap, swap_when, swap_whole, write, write_over};

const HUBS: [&str; 2] = [".agents", ".archive"];
pub const MARKS: [&str; 4] = [".hg", ".svn", "node_modules", "target"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub folder: bool,
    pub quiet: bool,
}

pub fn json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

pub fn hashed(of: impl Hash) -> u64 {
    BuildHasherDefault::<DefaultHasher>::new().hash_one(of)
}

pub fn real(path: &Path) -> PathBuf {
    path.ancestors()
        .find_map(|known| {
            let rest = path.strip_prefix(known).ok()?;
            Some(fs::canonicalize(known).ok()?.join(rest))
        })
        .unwrap_or_else(|| path.to_owned())
}

pub fn is_inside(path: &Path, folder: &Path) -> bool {
    match (wsl::split(path), wsl::split(folder)) {
        (None, None) => fs::canonicalize(path)
            .ok()
            .zip(fs::canonicalize(folder).ok())
            .is_some_and(|(path, folder)| path.starts_with(folder)),
        (Some((distro, inside)), Some((own, folder))) => {
            distro.eq_ignore_ascii_case(&own) && inside == folder
        }
        _ => false,
    }
}

pub fn entries(folder: &Path) -> impl Iterator<Item = DirEntry> + use<> {
    fs::read_dir(folder).into_iter().flatten().flatten()
}

pub fn with_ending(folder: &Path, ending: &str) -> Vec<PathBuf> {
    let mut files = entries(folder)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|end| end == ending))
        .collect::<Vec<_>>();
    files.sort();
    files
}

pub fn forget_older(folder: &Path, kept: Duration) {
    for old in entries(folder) {
        let written = old.metadata().and_then(|about| about.modified());
        let age = written.map(|written| SystemTime::now().duration_since(written));
        if matches!(age, Ok(Ok(age)) if age > kept) {
            let _ = fs::remove_file(old.path());
        }
    }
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
    items.sort_by_cached_key(|item| (!item.folder, counted(&item.name), item.name.clone()));
    Ok(items)
}

fn counted(name: &str) -> String {
    let letters = name.to_lowercase().chars().collect::<Vec<_>>();
    letters
        .chunk_by(|one, next| one.is_ascii_digit() == next.is_ascii_digit())
        .flat_map(|run| {
            let zeros = run.iter().take_while(|&&letter| letter == '0').count();
            let length = run[0]
                .is_ascii_digit()
                .then(|| char::from_u32('0' as u32 + (run.len() - zeros) as u32))
                .flatten();
            let skipped = if length.is_some() { zeros } else { 0 };
            length.into_iter().chain(run[skipped..].iter().copied())
        })
        .collect()
}

pub fn stem_end(name: &str, folder: bool) -> usize {
    name.rfind('.')
        .filter(|&at| at > 0 && !folder)
        .unwrap_or(name.len())
}

pub fn only_folder(folder: &Path) -> Option<PathBuf> {
    let mut entries = entries(folder);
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
        for entry in entries(ancestor) {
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

pub fn resolved(path: &Path) -> PathBuf {
    let mut resolved = PathBuf::new();
    for part in path.components() {
        if part == Component::ParentDir {
            resolved.pop();
        } else {
            resolved.push(part);
        }
    }
    resolved
}

pub fn places(name: &str, folder: Option<&Path>) -> Vec<PathBuf> {
    let in_home = name.strip_prefix('~').and_then(|rest| {
        let home = match folder.and_then(wsl::split) {
            Some((distro, _)) => wsl::home_of(&distro)?.1,
            None => system::home()?,
        };
        let is_inside = rest.is_empty() || rest.starts_with(['/', '\\']);
        is_inside.then(|| home.join(rest.trim_start_matches(['/', '\\'])))
    });
    let rest = name.strip_prefix("/mnt/").or(name.strip_prefix('/'));
    let on_a_drive = rest.filter(|_| cfg!(windows)).and_then(wsl::on_a_drive);
    let beside = folder.map_or_else(|| PathBuf::from(name), |folder| folder.join(name));
    [Some(beside), in_home, on_a_drive]
        .into_iter()
        .flatten()
        .filter(|path| !name.is_empty() && path.is_absolute())
        .map(|path| resolved(&path))
        .collect()
}

pub fn as_on_disk(path: PathBuf) -> PathBuf {
    let real = fs::canonicalize(&path).unwrap_or_default();
    let real = real.to_string_lossy();
    let real = real.strip_prefix(r"\\?\").unwrap_or(&real);
    if real.to_lowercase() == path.to_string_lossy().to_lowercase() {
        PathBuf::from(real)
    } else {
        path
    }
}

pub fn name(path: &Path) -> String {
    wsl::title(path).unwrap_or_else(|| {
        path.file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned()
    })
}

#[cfg(all(test, unix))]
pub fn install_program(path: &Path, text: &str) {
    let source = path.with_extension("source");
    fs::write(&source, text).unwrap();
    let mut install = std::process::Command::new("install");
    let install = install.arg("-m755").arg(&source).arg(path);
    assert!(install.status().unwrap().success());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(to: &Path, at: &Path) {
        #[cfg(windows)]
        {
            use crate::system::Quietly;
            let mut command = std::process::Command::new("cmd.exe");
            command.args(["/c", "mklink", "/J"]).arg(at).arg(to);
            assert!(command.quietly().output().unwrap().status.success());
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, at).unwrap();
    }

    #[test]
    fn a_folder_is_inside_only_where_it_really_is() {
        let root = std::env::temp_dir().join(format!("lattice-inside-{}", std::process::id()));
        for folder in ["own/sub", "own-more", "beside"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        link(&root.join("beside"), &root.join("own").join("leads-out"));
        link(&root.join("own"), &root.join("beside").join("leads-in"));
        for own in [root.join("own"), root.join("beside/leads-in")] {
            for (path, expected) in [
                ("own", true),
                ("own/sub", true),
                ("own/sub/..", true),
                ("own/../own/sub", true),
                ("beside/leads-in/sub", true),
                ("OWN/Sub", cfg!(windows)),
                ("own-more", false),
                ("beside", false),
                ("own/../beside", false),
                ("own/leads-out", false),
                ("own/gone", false),
                ("", false),
            ] {
                assert_eq!(is_inside(&root.join(path), &own), expected, "{path}");
            }
        }
        for link in ["own/leads-out", "beside/leads-in"].map(|link| root.join(link)) {
            fs::remove_dir(&link)
                .or_else(|_| fs::remove_file(&link))
                .unwrap();
        }
        fs::remove_dir_all(&root).unwrap();
        if cfg!(windows) {
            let own = Path::new(r"\\wsl.localhost\Ubuntu\home\me");
            for (path, expected) in [
                (r"\\wsl.localhost\Ubuntu\home\me", true),
                (r"\\wsl$\ubuntu\home\me", true),
                (r"\\wsl.localhost\Ubuntu\home\Me", false),
                (r"\\wsl.localhost\Ubuntu\home\me\sub", false),
                (r"\\wsl.localhost\Debian\home\me", false),
                (r"C:\Windows", false),
            ] {
                assert_eq!(is_inside(Path::new(path), own), expected, "{path}");
            }
        }
    }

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
    fn numbers_in_names_are_counted() {
        let mut names = [
            "file10.txt",
            "File2.txt",
            "file.txt",
            "file1.txt",
            "a10b2",
            "a2b10",
            "a2b9",
            "007",
            "8",
        ];
        names.sort_by_cached_key(|name| counted(name));
        assert_eq!(
            names,
            [
                "007",
                "8",
                "a2b9",
                "a2b10",
                "a10b2",
                "file.txt",
                "file1.txt",
                "File2.txt",
                "file10.txt",
            ]
        );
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
