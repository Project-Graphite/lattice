use crate::files;
use crate::git;
use crate::system::folded;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Read as _, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

pub const PER_FILE: usize = 50;
pub const DAYS: u64 = 30;
pub const LARGEST: u64 = 1024 * 1024;
const IN_ALL: u64 = 100 * 1024 * 1024;
const SWEEP_AFTER: u64 = 10 * 1024 * 1024;
const KEPT_FOR_MS: u64 = DAYS * 24 * 60 * 60 * 1000;
const SECRET_NAMES: [&str; 8] = [
    ".env",
    ".envrc",
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".git-credentials",
    "credentials",
    "credentials.json",
];
const SECRET_ENDS: [&str; 10] = [
    "pem", "key", "pfx", "p12", "ppk", "jks", "keystore", "kdbx", "env", "tfvars",
];
const SECRET_FOLDERS: [&str; 4] = [".ssh", ".gnupg", ".aws", ".git"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    Opened,
    Saved,
    Outside,
    Replaced,
}

impl Why {
    const ALL: [Self; 4] = [Self::Opened, Self::Saved, Self::Outside, Self::Replaced];

    fn name(self) -> &'static str {
        match self {
            Self::Opened => "opened",
            Self::Saved => "saved",
            Self::Outside => "outside",
            Self::Replaced => "replaced",
        }
    }

    pub fn told(self) -> &'static str {
        match self {
            Self::Opened => "As it was opened",
            Self::Saved => "Saved in Lattice",
            Self::Outside => "Changed outside Lattice",
            Self::Replaced => "Before a change in several files",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    pub at_ms: u64,
    pub why: Why,
    pub file: PathBuf,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn store(data: &Path) -> PathBuf {
    data.join("history")
}

fn folder(data: &Path, path: &Path) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    folded(&path.to_string_lossy()).hash(&mut hasher);
    store(data).join(format!("{:016x}", hasher.finish()))
}

fn secret_name(path: &Path) -> bool {
    let name = files::name(path).to_lowercase();
    let end = path
        .extension()
        .map(|end| end.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    SECRET_NAMES.contains(&name.as_str())
        || SECRET_ENDS.contains(&end.as_str())
        || name.starts_with(".env.")
        || name.starts_with("id_rsa")
        || name.starts_with("id_ed25519")
        || name.starts_with("id_ecdsa")
        || name.starts_with("secrets.")
        || path.components().any(|part| {
            matches!(part, Component::Normal(part)
                if SECRET_FOLDERS.contains(&part.to_string_lossy().to_lowercase().as_str()))
        })
}

fn holds_a_key(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes);
    text.contains("-----BEGIN ") && text.contains("PRIVATE KEY-----")
}

fn ignored(path: &Path) -> bool {
    let Some(parent) = path.parent().filter(|parent| git::root(parent).is_some()) else {
        return false;
    };
    git::command(parent)
        .args(["check-ignore", "-q", "--"])
        .arg(files::name(path))
        .status()
        .map_or(true, |status| status.code() != Some(1))
}

pub fn keep(data: &Path, path: &Path, why: Why) -> io::Result<()> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(LARGEST + 1)
        .read_to_end(&mut bytes)?;
    keep_bytes(data, path, &bytes, why)
}

pub fn keep_bytes(data: &Path, path: &Path, bytes: &[u8], why: Why) -> io::Result<()> {
    if bytes.len() as u64 > LARGEST
        || secret_name(path)
        || holds_a_key(bytes)
        || path.starts_with(data.join("history"))
        || path.starts_with(data.join("drafts"))
        || ignored(path)
    {
        return Ok(());
    }
    add(data, path, bytes, why, now_ms())
}

fn add(data: &Path, path: &Path, bytes: &[u8], why: Why, now: u64) -> io::Result<()> {
    static ADDED: Mutex<Option<u64>> = Mutex::new(None);
    let mut added = ADDED.lock().unwrap_or_else(PoisonError::into_inner);
    let folder = folder(data, path);
    let newest = read(&folder).into_iter().next();
    if let Some(newest) = &newest
        && contents(&newest.file)? == bytes
    {
        return Ok(());
    }
    fs::create_dir_all(&folder)?;
    let at = newest.map_or(now, |newest| now.max(newest.at_ms + 1));
    let mut packed = GzEncoder::new(Vec::new(), Compression::default());
    packed.write_all(bytes)?;
    let packed = packed.finish()?;
    files::write(&folder.join(format!("{at}.{}", why.name())), &packed)?;
    prune(&folder, now);
    let grown = added.map_or(SWEEP_AFTER, |added| added + packed.len() as u64);
    *added = Some(if grown >= SWEEP_AFTER {
        sweep(&store(data), now, IN_ALL);
        0
    } else {
        grown
    });
    Ok(())
}

pub fn contents(file: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    GzDecoder::new(fs::File::open(file)?).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn read(folder: &Path) -> Vec<Version> {
    let mut versions = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let file = entry.path();
            let (at, why) = entry
                .file_name()
                .to_str()?
                .split_once('.')
                .map(|(at, why)| {
                    Some((
                        at.parse().ok()?,
                        Why::ALL.into_iter().find(|known| known.name() == why)?,
                    ))
                })??;
            Some(Version {
                at_ms: at,
                why,
                file,
            })
        })
        .collect::<Vec<_>>();
    versions.sort_by_key(|version| std::cmp::Reverse(version.at_ms));
    versions
}

fn prune(folder: &Path, now: u64) {
    for (at, version) in read(folder).into_iter().enumerate() {
        if at >= PER_FILE || version.at_ms + KEPT_FOR_MS < now {
            fs::remove_file(version.file).ok();
        }
    }
}

fn sweep(store: &Path, now: u64, limit: u64) {
    let mut kept = Vec::new();
    for entry in fs::read_dir(store).into_iter().flatten().flatten() {
        prune(&entry.path(), now);
        kept.extend(read(&entry.path()));
        fs::remove_dir(entry.path()).ok();
    }
    kept.sort_by_key(|version| std::cmp::Reverse(version.at_ms));
    let mut size = 0;
    for version in kept {
        size += fs::metadata(&version.file).map_or(0, |metadata| metadata.len());
        if size > limit {
            fs::remove_file(&version.file).ok();
            if let Some(folder) = version.file.parent() {
                fs::remove_dir(folder).ok();
            }
        }
    }
}

pub fn versions(data: &Path, path: &Path) -> Vec<Version> {
    let now = now_ms();
    let mut versions = read(&folder(data, path));
    versions.retain(|version| version.at_ms + KEPT_FOR_MS >= now);
    versions
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn a_copy_is_kept_once_for_each_change_and_only_the_newest_fifty() {
        let root = scratch("versions");
        let (data, file) = (root.join("data"), root.join("é a.txt"));
        let now = now_ms();
        add(&data, &file, b"one", Why::Opened, now).unwrap();
        add(&data, &file, b"one", Why::Saved, now + 1).unwrap();
        assert_eq!(versions(&data, &file).len(), 1);
        for at in 0..60 {
            add(&data, &file, format!("{at}").as_bytes(), Why::Saved, now).unwrap();
        }
        let kept = versions(&data, &file);
        assert_eq!(kept.len(), PER_FILE);
        assert_eq!(contents(&kept[0].file).unwrap(), b"59");
        assert_eq!(kept[0].why, Why::Saved);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn old_copies_and_those_over_the_total_are_dropped() {
        let root = scratch("sweep");
        let (data, old, new) = (root.join("data"), root.join("old"), root.join("new"));
        let now = now_ms();
        add(&data, &old, b"12345", Why::Saved, now - KEPT_FOR_MS - 10).unwrap();
        add(&data, &new, b"abcde", Why::Saved, now - 5).unwrap();
        add(&data, &new, b"fghij", Why::Saved, now).unwrap();
        let newest = fs::metadata(&versions(&data, &new)[0].file).unwrap().len();
        sweep(&store(&data), now, newest);
        assert!(versions(&data, &old).is_empty());
        let kept = versions(&data, &new);
        assert_eq!(kept.len(), 1);
        assert_eq!(contents(&kept[0].file).unwrap(), b"fghij");
        assert_eq!(fs::read_dir(store(&data)).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn secrets_ignored_and_large_files_are_never_copied() {
        let root = scratch("secrets");
        let data = root.join("data");
        git::run(&root, &["init", "-q"]).unwrap();
        fs::write(root.join(".gitignore"), "built.txt\n").unwrap();
        let skipped = [
            ".env",
            ".env.local",
            "server.pem",
            "private.KEY",
            "id_rsa",
            "built.txt",
        ];
        for name in skipped {
            keep_bytes(&data, &root.join(name), b"text", Why::Saved).unwrap();
            assert!(versions(&data, &root.join(name)).is_empty(), "{name}");
        }
        let pasted = root.join("notes.txt");
        let key = b"-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n";
        keep_bytes(&data, &pasted, key, Why::Saved).unwrap();
        let large = vec![b'a'; LARGEST as usize + 1];
        keep_bytes(&data, &pasted, &large, Why::Saved).unwrap();
        assert!(versions(&data, &pasted).is_empty());
        fs::write(&pasted, "plain").unwrap();
        keep(&data, &pasted, Why::Outside).unwrap();
        assert_eq!(versions(&data, &pasted).len(), 1);
        fs::remove_dir_all(root).unwrap();
    }
}
