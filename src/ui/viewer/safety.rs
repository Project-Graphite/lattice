use super::format::{Encoding, Shape};
use gpui_kit::{App, AppContext as _};
use serde::{Deserialize, Serialize};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Write as _};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::UNIX_EPOCH;
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle, ReplaceFileW,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stamp {
    length: u64,
    modified: u64,
}

impl Stamp {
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
    stamp: Stamp,
}

impl Draft {
    pub fn new(path: &Path, text: String, shape: Shape, stamp: Stamp) -> Self {
        Self {
            path: path.to_owned(),
            text,
            encoding: shape.encoding.name().to_owned(),
            windows_lines: shape.windows_lines,
            stamp,
        }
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

#[derive(Clone)]
pub struct Drafts {
    file: PathBuf,
    latest: Arc<Mutex<u64>>,
}

impl Drafts {
    pub fn new(data: &Path, path: &Path) -> Self {
        let mut hasher = DefaultHasher::new();
        path.to_string_lossy().to_lowercase().hash(&mut hasher);
        Self {
            file: data
                .join("drafts")
                .join(format!("{:016x}.json", hasher.finish())),
            latest: Arc::default(),
        }
    }

    pub fn read(&self) -> Option<Draft> {
        serde_json::from_slice(&fs::read(&self.file).ok()?).ok()
    }

    fn next(&self) -> u64 {
        let mut latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
        *latest += 1;
        *latest
    }

    fn store(&self, turn: u64, draft: Option<&Draft>) -> io::Result<()> {
        let latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
        if *latest != turn {
            return Ok(());
        }
        match draft {
            Some(draft) => {
                if let Some(folder) = self.file.parent() {
                    fs::create_dir_all(folder)?;
                }
                write(&self.file, &serde_json::to_vec(draft)?)
            }
            None => match fs::remove_file(&self.file) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            },
        }
    }

    pub fn put(&self, draft: Option<Draft>, cx: &App) -> gpui_kit::Task<io::Result<()>> {
        let (drafts, turn) = (self.clone(), self.next());
        cx.background_spawn(async move { drafts.store(turn, draft.as_ref()) })
    }

    pub fn put_now(&self, draft: Option<&Draft>) -> io::Result<()> {
        self.store(self.next(), draft)
    }
}

fn links(path: &Path) -> u32 {
    let Ok(file) = fs::File::open(path) else {
        return 0;
    };
    let mut information = BY_HANDLE_FILE_INFORMATION::default();
    let read = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut information) };
    if read == 0 {
        0
    } else {
        information.nNumberOfLinks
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
    write(path, bytes)?;
    let stamp = Stamp::of(&fs::metadata(path)?);
    *last = Some(stamp);
    Ok(Some(stamp))
}

pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    if links(&target) > 1 {
        return fs::write(target, bytes);
    }
    let mut name = target.file_name().unwrap_or_default().to_owned();
    name.push(".lattice-save");
    let temporary = target.with_file_name(name);
    let written = fs::File::create(&temporary)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| {
            if !target.exists() {
                return fs::rename(&temporary, &target);
            }
            let wide = |path: &Path| {
                path.as_os_str()
                    .encode_wide()
                    .chain([0])
                    .collect::<Vec<u16>>()
            };
            let (old, new) = (wide(&target), wide(&temporary));
            let replaced = unsafe {
                ReplaceFileW(
                    old.as_ptr(),
                    new.as_ptr(),
                    std::ptr::null(),
                    0,
                    std::ptr::null(),
                    std::ptr::null(),
                )
            };
            if replaced == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
    if written.is_err() {
        fs::remove_file(&temporary).ok();
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_replaces_the_whole_file_and_keeps_links_together() {
        let folder = std::env::temp_dir().join(format!("lattice-save-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (file, linked) = (folder.join("a.txt"), folder.join("b.txt"));
        write(&file, b"one").unwrap();
        write(&file, b"two").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"two");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::hard_link(&file, &linked).unwrap();
        write(&file, b"three").unwrap();
        assert_eq!(fs::read(&linked).unwrap(), b"three");
        fs::remove_dir_all(folder).unwrap();
    }
}
