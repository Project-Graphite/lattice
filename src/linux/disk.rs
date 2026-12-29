use super::ops::{is_there, relocate, taken, told};
use crate::lsp::text;
use crate::system;
use std::ffi::{CString, OsString};
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, symlink};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn same(one: &Path, other: &Path) -> bool {
    one == other
}

pub fn shift(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}

pub fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    if fs::symlink_metadata(from)?.is_symlink() {
        symlink(fs::read_link(from)?, to)
    } else {
        fs::copy(from, to).map(drop)
    }
}

pub fn replace(old: &Path, new: &Path) -> io::Result<()> {
    fs::set_permissions(new, fs::metadata(old)?.permissions())?;
    fs::rename(new, old)
}

pub fn keep_writers_out(_: &mut fs::OpenOptions, _: bool) {}

pub fn links(path: &Path) -> u32 {
    fs::metadata(path).map_or(0, |file| file.nlink() as u32)
}

fn mount(path: &Path) -> Option<(u32, u32, u64)> {
    path.ancestors().find_map(|known| {
        let name = CString::new(known.as_os_str().as_bytes()).ok()?;
        let mut found = unsafe { std::mem::zeroed::<libc::statx>() };
        let failed = unsafe {
            libc::statx(
                libc::AT_FDCWD,
                name.as_ptr(),
                libc::AT_SYMLINK_NOFOLLOW,
                libc::STATX_MNT_ID,
                &mut found,
            )
        };
        (failed == 0).then_some((found.stx_dev_major, found.stx_dev_minor, found.stx_mnt_id))
    })
}

fn bin_for(path: &Path) -> Option<PathBuf> {
    let folder = path.parent()?;
    let own = system::data("Trash")?.with_file_name("Trash");
    let here = mount(folder)?;
    if mount(&own) == Some(here) {
        return Some(own);
    }
    let top = folder
        .ancestors()
        .take_while(|above| mount(above) == Some(here))
        .last()?;
    Some(top.join(format!(".Trash-{}", unsafe { libc::getuid() })))
}

fn throw_away(path: &Path) -> io::Result<()> {
    let folder = fs::canonicalize(path.parent().unwrap_or(path))?;
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("The whole disk cannot go to the trash"))?;
    let path = folder.join(name);
    let bin = bin_for(&path).ok_or_else(|| io::Error::other("No trash folder"))?;
    let (files, notes) = (bin.join("files"), bin.join("info"));
    for folder in [&files, &notes] {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)?;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let time = system::local(now.as_secs() as i64);
    let note = format!(
        "[Trash Info]\nPath={}\nDeletionDate={:04}-{:02}-{:02}T{:02}:{:02}:{:02}\n",
        text::uri(&path).trim_start_matches("file://"),
        time.tm_year + 1900,
        time.tm_mon + 1,
        time.tm_mday,
        time.tm_hour,
        time.tm_min,
        time.tm_sec
    );
    let mut kept = name.to_owned();
    kept.push(format!(".{}", now.as_nanos()));
    let mut described = kept.clone();
    described.push(".trashinfo");
    let described = notes.join(described);
    fs::write(&described, note)?;
    fs::rename(&path, files.join(kept)).inspect_err(|_| {
        fs::remove_file(&described).ok();
    })
}

pub fn recycle(paths: &[PathBuf]) -> Result<(), String> {
    paths
        .iter()
        .try_for_each(|path| throw_away(path).map_err(|error| told(path, error)))
}

fn described(note: &Path) -> Option<(String, PathBuf)> {
    let text = fs::read_to_string(note).ok()?;
    let value = |name: &str| text.lines().find_map(|line| line.strip_prefix(name));
    let path = text::path(&format!("file://{}", value("Path=")?))?;
    Some((value("DeletionDate=")?.to_owned(), path))
}

pub fn restore(path: &Path) -> Result<(), String> {
    if is_there(path) {
        return Err(taken(path));
    }
    let gone = || format!("{} is not in the trash", super::name(path));
    let real = path
        .ancestors()
        .skip(1)
        .find_map(|known| {
            let rest = path.strip_prefix(known).ok()?;
            Some(fs::canonicalize(known).ok()?.join(rest))
        })
        .ok_or_else(gone)?;
    let bin = bin_for(&real).ok_or_else(gone)?;
    let (.., note) = fs::read_dir(bin.join("info"))
        .map_err(|error| told(path, error))?
        .flatten()
        .map(|entry| entry.path())
        .filter_map(|note| {
            let (when, original) = described(&note)?;
            let made = fs::metadata(&note).ok()?.modified().ok()?;
            (original == real).then_some((when, made, note))
        })
        .max()
        .ok_or_else(gone)?;
    let kept = note.file_stem().map(OsString::from).unwrap_or_default();
    fs::create_dir_all(path.parent().unwrap_or(path))
        .and_then(|()| relocate(&bin.join("files").join(kept), path))
        .and_then(|()| fs::remove_file(&note))
        .map_err(|error| told(path, error))
}
