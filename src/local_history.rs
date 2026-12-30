use crate::files;
use crate::git;
use crate::mailbox::locked;
use crate::office::ending;
use crate::system::folded;
use beacon_core::now_ms;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

pub const PER_FILE: usize = 50;
pub const DAYS: u64 = 30;
pub const LARGEST: u64 = 1024 * 1024;
const IN_ALL: u64 = 100 * 1024 * 1024;
const SWEEP_AFTER: u64 = 10 * 1024 * 1024;
const KEPT_FOR_MS: u64 = DAYS * 24 * 60 * 60 * 1000;
const GROWS_WITHIN_MS: u64 = 10_000;
const AUTOSAVES_EVERY_MS: u64 = 5 * 60 * 1000;
const ASKED_AGAIN: Duration = Duration::from_secs(60);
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
const SECRET_STARTS: [&str; 5] = [".env.", "id_rsa", "id_ed25519", "id_ecdsa", "secrets."];
const SECRET_ENDS: [&str; 10] = [
    "pem", "key", "pfx", "p12", "ppk", "jks", "keystore", "kdbx", "env", "tfvars",
];
const SECRET_FOLDERS: [&str; 4] = [".ssh", ".gnupg", ".aws", ".git"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    Opened,
    Saved,
    Autosaved,
    Outside,
    Replaced,
}

impl Why {
    const ALL: [Self; 5] = [
        Self::Opened,
        Self::Saved,
        Self::Autosaved,
        Self::Outside,
        Self::Replaced,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Opened => "opened",
            Self::Saved => "saved",
            Self::Autosaved => "autosaved",
            Self::Outside => "outside",
            Self::Replaced => "replaced",
        }
    }

    pub fn told(self) -> &'static str {
        match self {
            Self::Opened => "When opened",
            Self::Saved => "Saved in Lattice",
            Self::Autosaved => "Autosaved",
            Self::Outside => "Changed outside Lattice",
            Self::Replaced => "Before a multi-file edit",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    pub at_ms: u64,
    pub why: Why,
    pub file: PathBuf,
}

fn store(data: &Path) -> PathBuf {
    data.join("history")
}

fn folder(data: &Path, path: &Path) -> PathBuf {
    let name = files::hashed(folded(&path.to_string_lossy()));
    store(data).join(format!("{name:016x}"))
}

pub fn secret_name(path: &Path) -> bool {
    let name = files::name(path).to_lowercase();
    SECRET_NAMES.contains(&name.as_str())
        || SECRET_ENDS.contains(&ending(path).as_str())
        || SECRET_STARTS.iter().any(|start| name.starts_with(start))
        || path.components().any(|part| {
            matches!(part, Component::Normal(part)
                if SECRET_FOLDERS.contains(&part.to_string_lossy().to_lowercase().as_str()))
        })
}

fn holds_a_key(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes);
    text.contains("-----BEGIN ") && text.contains("PRIVATE KEY-----")
}

struct Asked {
    path: PathBuf,
    at: Instant,
    rules: Option<SystemTime>,
    is_ignored: bool,
}

fn ignored(path: &Path, why: Why) -> bool {
    static ASKED: Mutex<Vec<Asked>> = Mutex::new(Vec::new());
    let Some(parent) = path.parent() else {
        return false;
    };
    let Some(repository) = git::place(parent) else {
        return false;
    };
    let shared = git::combine::folders(&repository).into_iter();
    let rules = path
        .ancestors()
        .skip(1)
        .map(|folder| folder.join(".gitignore"))
        .chain(shared.map(|folder| folder.join("info").join("exclude")))
        .filter_map(|rules| fs::metadata(rules).and_then(|rules| rules.modified()).ok())
        .max();
    let mut asked = locked(&ASKED);
    asked.retain(|known| {
        known.at.elapsed() < ASKED_AGAIN
            && (known.path != path || why == Why::Outside && known.rules == rules)
    });
    if let Some(known) = asked.iter().find(|known| known.path == path) {
        return known.is_ignored;
    }
    drop(asked);
    let is_ignored = git::command(parent)
        .args(["check-ignore", "-q", "--"])
        .arg(files::name(path))
        .status()
        .map_or(true, |status| status.code() != Some(1));
    locked(&ASKED).push(Asked {
        path: path.to_owned(),
        at: Instant::now(),
        rules,
        is_ignored,
    });
    is_ignored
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
        || path.starts_with(store(data))
        || path.starts_with(data.join("drafts"))
        || ignored(path, why)
    {
        return Ok(());
    }
    add(data, path, bytes, why, now_ms())
}

fn add(data: &Path, path: &Path, bytes: &[u8], why: Why, now: u64) -> io::Result<()> {
    static ADDED: Mutex<Option<u64>> = Mutex::new(None);
    let mut added = locked(&ADDED);
    let folder = folder(data, path);
    let newest = read(&folder).into_iter().next();
    let before = newest.as_ref().map(|newest| contents(&newest.file));
    let before = before.transpose()?;
    if before.as_deref() == Some(bytes) {
        return Ok(());
    }
    let outgrown = newest.clone().filter(|newest| match [newest.why, why] {
        [Why::Outside, Why::Outside] => {
            now < newest.at_ms + GROWS_WITHIN_MS
                && before.is_some_and(|before| bytes.starts_with(&before))
        }
        [Why::Autosaved, Why::Autosaved] => {
            now / AUTOSAVES_EVERY_MS == newest.at_ms / AUTOSAVES_EVERY_MS
        }
        _ => false,
    });
    fs::create_dir_all(&folder)?;
    let at = newest.map_or(now, |newest| now.max(newest.at_ms + 1));
    let mut packed = GzEncoder::new(Vec::new(), Compression::default());
    packed.write_all(bytes)?;
    let packed = packed.finish()?;
    files::write(&folder.join(format!("{at}.{}", why.name())), &packed)?;
    if let Some(outgrown) = outgrown {
        fs::remove_file(outgrown.file)?;
    }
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
    fn a_file_that_grows_steadily_has_one_copy_until_it_is_rewritten() {
        let root = scratch("grows");
        let (data, log) = (root.join("data"), root.join("plums.log"));
        let now = now_ms() - 100_000;
        add(&data, &log, b"", Why::Opened, now - 1).unwrap();
        let plums = "plum\n".repeat(60);
        for at in 1..=60 {
            let bytes = &plums.as_bytes()[..at * 5];
            add(&data, &log, bytes, Why::Outside, now + at as u64 * 1_000).unwrap();
        }
        add(&data, &log, b"pear\n", Why::Outside, now + 61_000).unwrap();
        add(&data, &log, b"pear\npear\n", Why::Outside, now + 90_000).unwrap();
        let kept = versions(&data, &log);
        let kept = kept.iter().map(|version| contents(&version.file).unwrap());
        assert_eq!(
            kept.collect::<Vec<_>>(),
            [&b"pear\npear\n"[..], b"pear\n", plums.as_bytes(), b""]
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn autosaves_leave_one_copy_for_every_few_minutes_and_other_copies_alone() {
        let root = scratch("autosaves");
        let (data, file) = (root.join("data"), root.join("plums.txt"));
        let start = now_ms() / AUTOSAVES_EVERY_MS * AUTOSAVES_EVERY_MS - 40 * AUTOSAVES_EVERY_MS;
        add(&data, &file, b"opened", Why::Opened, start).unwrap();
        for at in 1..40 * 12_u64 {
            let at_ms = start + at * AUTOSAVES_EVERY_MS / 12;
            let why = if at % 145 == 0 {
                Why::Saved
            } else {
                Why::Autosaved
            };
            add(&data, &file, at.to_string().as_bytes(), why, at_ms).unwrap();
        }
        let kept = versions(&data, &file);
        let texts = |why| {
            let kept = kept.iter().filter(move |version| version.why == why);
            kept.map(|version| String::from_utf8(contents(&version.file).unwrap()).unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(texts(Why::Opened), ["opened"]);
        assert_eq!(texts(Why::Saved), ["435", "290", "145"]);
        let autosaved = texts(Why::Autosaved);
        assert_eq!(autosaved[0], "479");
        assert_eq!(autosaved.len(), 43);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn git_is_asked_once_a_minute_or_when_its_rules_change() {
        let root = scratch("asked-once");
        let (data, log) = (root.join("data"), root.join("gate.log"));
        git::run(&root, &["init", "-q"]).unwrap();
        keep_bytes(&data, &log, b"open", Why::Outside).unwrap();
        let everywhere = root.join("everywhere");
        fs::write(&everywhere, "gate.log\n").unwrap();
        let everywhere = everywhere.to_string_lossy();
        git::run(&root, &["config", "core.excludesFile", &everywhere]).unwrap();
        keep_bytes(&data, &log, b"shut", Why::Outside).unwrap();
        assert_eq!(versions(&data, &log).len(), 2);
        for rules in [".git/info/exclude", ".gitignore"] {
            fs::write(root.join(rules), "gate.log\n").unwrap();
            for why in [Why::Outside, Why::Saved] {
                keep_bytes(&data, &log, b"ajar", why).unwrap();
                assert_eq!(versions(&data, &log).len(), 2);
            }
        }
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
        git::run(&root, &["config", "filter.a.clean", "echo"]).unwrap();
        assert!(git::held_back(&root).is_some());
        keep_bytes(&data, &root.join("built.txt"), b"text", Why::Saved).unwrap();
        assert!(versions(&data, &root.join("built.txt")).is_empty());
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
