use super::format::{Encoding, Shape};
use crate::files;
use crate::system::folded;
use gpui_kit::{App, AppContext as _};
use serde::{Deserialize, Serialize};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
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
        let mut hasher = DefaultHasher::new();
        folded(&path.to_string_lossy()).hash(&mut hasher);
        Self {
            file: data
                .join("drafts")
                .join(format!("{:016x}.json", hasher.finish())),
            kept: Arc::default(),
        }
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn read(&self) -> Option<Draft> {
        let draft = serde_json::from_slice(&fs::read(&self.file).ok()?).ok()?;
        self.kept().own = true;
        Some(draft)
    }

    fn next(&self) -> u64 {
        let mut kept = self.kept();
        kept.turn += 1;
        kept.turn
    }

    fn store(&self, turn: u64, draft: Option<&Draft>) -> io::Result<()> {
        let mut kept = self.kept();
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

pub fn save(
    disk: &Disk,
    path: &Path,
    bytes: &[u8],
    known: Stamp,
    after_own: bool,
) -> io::Result<Option<Stamp>> {
    let mut last = disk.lock().unwrap_or_else(PoisonError::into_inner);
    let changed = fs::metadata(path).is_ok_and(|metadata| {
        let found = Stamp::of(&metadata);
        found != known && !(after_own && *last == Some(found))
    });
    if changed {
        return Ok(None);
    }
    files::write(path, bytes)?;
    let stamp = Stamp::of(&fs::metadata(path)?);
    *last = Some(stamp);
    Ok(Some(stamp))
}
