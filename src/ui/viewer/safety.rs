use super::format::{Encoding, Shape};
use crate::files;
use crate::mailbox::locked;
use crate::system::folded;
use gpui_kit::{App, AppContext as _};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::UNIX_EPOCH;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stamp {
    length: u64,
    modified: u64,
}

impl Stamp {
    pub fn at(path: &Path) -> Option<Self> {
        fs::metadata(path).ok().as_ref().map(Self::of)
    }

    pub fn of(metadata: &fs::Metadata) -> Self {
        Self {
            length: metadata.len(),
            modified: metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |since| since.as_nanos() as u64),
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct Draft {
    path: PathBuf,
    pub text: String,
    encoding: String,
    windows_lines: bool,
    #[serde(default)]
    pub chosen: bool,
    stamp: Stamp,
}

impl Draft {
    pub fn new(path: &Path, text: String, shape: Shape, chosen: bool, stamp: Stamp) -> Self {
        Self {
            path: path.to_owned(),
            text,
            encoding: shape.encoding.name().to_owned(),
            windows_lines: shape.windows_lines,
            chosen,
            stamp,
        }
    }

    pub fn differs_from(&self, other: &Self) -> bool {
        self.text != other.text || self.shape() != other.shape() || self.chosen != other.chosen
    }

    pub fn shape(&self) -> Shape {
        Shape {
            encoding: Encoding::ALL
                .into_iter()
                .find(|encoding| encoding.name() == self.encoding)
                .unwrap_or(Encoding::Utf8),
            windows_lines: self.windows_lines,
        }
    }

    pub fn stamp(&self) -> Stamp {
        self.stamp
    }
}

#[derive(Default)]
struct Kept {
    turn: u64,
    own: bool,
}

#[derive(Clone)]
pub struct Drafts {
    pub file: PathBuf,
    kept: Arc<Mutex<Kept>>,
}

impl Drafts {
    pub fn new(data: &Path, path: &Path) -> Self {
        let name = files::hashed(folded(&path.to_string_lossy()));
        Self {
            file: data.join("drafts").join(format!("{name:016x}.json")),
            kept: Arc::default(),
        }
    }

    pub fn read(&self) -> Option<Draft> {
        let draft = files::json(&self.file)?;
        locked(&self.kept).own = true;
        Some(draft)
    }

    fn next(&self) -> u64 {
        let mut kept = locked(&self.kept);
        kept.turn += 1;
        kept.turn
    }

    fn store(&self, turn: u64, draft: Option<&Draft>) -> io::Result<()> {
        let mut kept = locked(&self.kept);
        if kept.turn != turn || (draft.is_none() && !kept.own) {
            return Ok(());
        }
        match draft {
            Some(draft) => {
                if let Some(folder) = self.file.parent() {
                    fs::create_dir_all(folder)?;
                }
                files::write(&self.file, &serde_json::to_vec(draft)?)?;
            }
            None => match fs::remove_file(&self.file) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            },
        }
        kept.own = draft.is_some();
        Ok(())
    }

    pub fn put(&self, draft: Option<Draft>, cx: &App) -> gpui_kit::Task<io::Result<()>> {
        let (drafts, turn) = (self.clone(), self.next());
        cx.background_spawn(async move { drafts.store(turn, draft.as_ref()) })
    }

    pub fn put_now(&self, draft: Option<&Draft>) -> io::Result<()> {
        self.store(self.next(), draft)
    }
}

pub type Disk = Arc<Mutex<Option<Stamp>>>;

static TURNS: Mutex<BTreeMap<String, Weak<Mutex<()>>>> = Mutex::new(BTreeMap::new());

fn turn(path: &Path) -> Arc<Mutex<()>> {
    let whole = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let mut turns = locked(&TURNS);
    turns.retain(|_, turn| turn.strong_count() > 0);
    let known = turns.entry(folded(&whole.to_string_lossy())).or_default();
    known.upgrade().unwrap_or_else(|| {
        let turn = Arc::default();
        *known = Arc::downgrade(&turn);
        turn
    })
}

pub fn save(
    disk: &Disk,
    path: &Path,
    bytes: &[u8],
    known: Stamp,
    is_over: Option<&Mutex<bool>>,
    after_own: bool,
    brings_back: bool,
) -> io::Result<Option<Stamp>> {
    let turn = turn(path);
    let _turn = locked(&turn);
    let mut last = locked(disk);
    let held = fs::read(path);
    let changed = match fs::metadata(path) {
        Ok(metadata) => {
            let found = Stamp::of(&metadata);
            let is_changed = found != known && !(after_own && *last == Some(found));
            if !is_changed && !brings_back && metadata.permissions().readonly() {
                return Err(io::Error::other("the file is read-only"));
            }
            is_changed
        }
        Err(error) => !brings_back && error.kind() == io::ErrorKind::NotFound,
    };
    if changed {
        return Ok(None);
    }
    let is_written = match (held, is_over) {
        (Err(error), None) if brings_back && error.kind() == io::ErrorKind::NotFound => {
            files::write(path, bytes).map(|()| true)
        }
        (held, None) => files::write_over(path, &held?, bytes),
        (held, Some(is_over)) => files::swap_when(path, Some(&held?), bytes, || {
            let is_over = locked(is_over);
            (!*is_over).then_some(is_over)
        }),
    };
    if !is_written? {
        return Ok(None);
    }
    let stamp = Stamp::of(&fs::metadata(path)?);
    *last = Some(stamp);
    Ok(Some(stamp))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;
    use std::thread;
    use std::time::{Duration, Instant};

    #[test]
    fn of_two_saves_at_once_the_second_sees_what_the_first_wrote() {
        let folder = std::env::temp_dir().join(format!("lattice-at-once-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("gate.rs");
        for _ in 0..40 {
            fs::write(&path, "one").unwrap();
            let known = Stamp::at(&path).unwrap();
            let start = Barrier::new(2);
            let texts = ["mine, longer", "yours"];
            let written = thread::scope(|scope| {
                texts
                    .map(|text| {
                        let (path, start) = (&path, &start);
                        scope.spawn(move || {
                            start.wait();
                            let disk = Disk::default();
                            save(&disk, path, text.as_bytes(), known, None, false, false)
                        })
                    })
                    .map(|save| save.join().unwrap().unwrap().is_some())
            });
            let left = fs::read_to_string(&path).unwrap();
            assert_eq!(written, texts.map(|text| text == left));
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_save_that_comes_too_late_leaves_the_file_as_it_is() {
        let folder = std::env::temp_dir().join(format!("lattice-late-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("gate.rs");
        for (theirs, gives_up, left) in [
            (None, false, "mine"),
            (None, true, "one"),
            (Some("theirs"), false, "theirs"),
        ] {
            fs::write(&path, "one").unwrap();
            let known = Stamp::at(&path).unwrap();
            let (disk, waiting) = (Disk::default(), Mutex::new(false));
            let saved = thread::scope(|scope| {
                let mut is_over = locked(&waiting);
                let save = scope
                    .spawn(|| save(&disk, &path, b"mine", known, Some(&waiting), false, false));
                let since = Instant::now();
                while fs::read_dir(&folder).unwrap().count() < 2 {
                    assert!(since.elapsed() < Duration::from_secs(10));
                    thread::sleep(Duration::from_millis(1));
                }
                if let Some(theirs) = theirs {
                    fs::write(&path, theirs).unwrap();
                }
                *is_over = gives_up;
                drop(is_over);
                save.join().unwrap().unwrap()
            });
            assert_eq!(fs::read_to_string(&path).unwrap(), left);
            assert_eq!(saved.is_some(), left == "mine");
            assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
