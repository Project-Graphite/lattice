use super::disk::{keep_writers_out, links, recycle, replace};
use super::ops::told;
use crate::system;
use std::fs;
use std::io::{self, ErrorKind, Read as _, Seek as _, Write as _};
use std::path::{Path, PathBuf};
use std::slice;

fn beside(target: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let mut random = [0; 8];
    system::random(&mut random)?;
    let name = format!(".{:016x}.lattice-save", u64::from_ne_bytes(random));
    let temporary = target.with_file_name(name);
    let mut file = fs::File::create_new(&temporary)?;
    if let Err(problem) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        fs::remove_file(&temporary).ok();
        return Err(problem);
    }
    Ok(temporary)
}

fn holds(path: &Path, bytes: &[u8]) -> io::Result<bool> {
    match fs::read(path) {
        Err(problem) if problem.kind() == ErrorKind::NotFound => Ok(false),
        held => Ok(held? == bytes),
    }
}

pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_when(path, bytes, || Ok(true)).map(drop)
}

pub fn write_over(path: &Path, from: &[u8], to: &[u8]) -> io::Result<bool> {
    write_when(path, to, || holds(path, from))
}

fn write_when(
    path: &Path,
    bytes: &[u8],
    still_fits: impl FnOnce() -> io::Result<bool>,
) -> io::Result<bool> {
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let temporary = beside(&target, bytes)?;
    let fits = still_fits();
    if !matches!(fits, Ok(true)) {
        fs::remove_file(&temporary).ok();
        return fits;
    }
    let kept = |problem: io::Error| {
        let kept = temporary.display();
        io::Error::other(format!("{problem}. The new version is in {kept}"))
    };
    let written = if links(&target) > 1 {
        match fs::File::create(&target) {
            Ok(mut shared) => {
                let filled = shared.write_all(bytes).and_then(|()| shared.sync_all());
                Ok(filled.map_err(kept)?)
            }
            Err(problem) => Err(problem),
        }
    } else {
        match replace(&target, &temporary) {
            Err(_) if !target.exists() => {
                let renamed = fs::rename(&temporary, &target);
                return renamed.map(|()| true).map_err(kept);
            }
            replaced => replaced,
        }
    };
    fs::remove_file(&temporary).ok();
    written.map(|()| true)
}

fn holding(
    path: &Path,
    bytes: &[u8],
    options: &mut fs::OpenOptions,
) -> io::Result<Option<fs::File>> {
    let mut file = match options.open(path) {
        Err(problem)
            if matches!(
                problem.kind(),
                ErrorKind::NotFound | ErrorKind::AlreadyExists
            ) =>
        {
            return Ok(None);
        }
        opened => opened?,
    };
    let mut held = Vec::new();
    file.read_to_end(&mut held)?;
    Ok((held == bytes).then_some(file))
}

fn fill(file: &mut fs::File, bytes: &[u8]) -> io::Result<()> {
    file.rewind()?;
    file.write_all(bytes)?;
    file.set_len(bytes.len() as u64)?;
    file.sync_all()
}

pub fn swap(path: &Path, from: Option<&[u8]>, to: &[u8]) -> io::Result<bool> {
    swap_when(path, from, to, || Some(()))
}

pub fn swap_when<T>(
    path: &Path,
    from: Option<&[u8]>,
    to: &[u8],
    ready: impl FnOnce() -> Option<T>,
) -> io::Result<bool> {
    let temporary = beside(path, to)?;
    let swapped = ready().map_or(Ok(false), |_held| put(path, from, to));
    fs::remove_file(&temporary).ok();
    swapped
}

pub fn swap_whole(path: &Path, from: &[u8], to: &[u8]) -> io::Result<bool> {
    let temporary = beside(path, to)?;
    let swap = || {
        fs::set_permissions(&temporary, fs::metadata(path)?.permissions())?;
        if !holds(path, from)? {
            return Ok(false);
        }
        fs::rename(&temporary, path).map(|()| true)
    };
    let swapped = swap();
    if !matches!(swapped, Ok(true)) {
        fs::remove_file(&temporary).ok();
    }
    swapped
}

fn put(path: &Path, from: Option<&[u8]>, to: &[u8]) -> io::Result<bool> {
    let mut options = fs::File::options();
    options.read(true).write(true).create_new(from.is_none());
    keep_writers_out(&mut options, false);
    let Some(mut file) = holding(path, from.unwrap_or_default(), &mut options)? else {
        return Ok(false);
    };
    let Err(problem) = fill(&mut file, to) else {
        return Ok(true);
    };
    if let Some(from) = from {
        fill(&mut file, from)?;
    } else {
        drop(file);
        fs::remove_file(path)?;
    }
    Err(problem)
}

pub fn discard(path: &Path, from: &[u8]) -> Result<bool, String> {
    let mut options = fs::File::options();
    options.read(true);
    keep_writers_out(&mut options, true);
    let held = holding(path, from, &mut options).map_err(|error| told(path, error))?;
    let Some(held) = held else {
        return Ok(false);
    };
    let recycled = recycle(slice::from_ref(&path.to_owned()));
    drop(held);
    if path.exists() {
        recycled?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_replaces_the_whole_file_and_keeps_links_together() {
        let folder = std::env::temp_dir().join(format!("lattice-save-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (file, linked) = (folder.join("a.txt"), folder.join("b.txt"));
        let long = folder.join("a".repeat(240));
        write(&long, b"plum").unwrap();
        assert_eq!(fs::read(&long).unwrap(), b"plum");
        fs::remove_file(long).unwrap();
        write(&file, b"one").unwrap();
        write(&file, b"two").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"two");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        let other = folder.join("a.txt.lattice-save");
        fs::write(&other, b"plums").unwrap();
        write(&file, b"four").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"four");
        assert_eq!(fs::read(&other).unwrap(), b"plums");
        fs::hard_link(&file, &linked).unwrap();
        write(&file, b"three").unwrap();
        assert_eq!(fs::read(&linked).unwrap(), b"three");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let mut only_read = fs::File::options();
            let held = only_read.read(true).share_mode(1).open(&linked).unwrap();
            assert!(write(&file, b"five").is_err());
            drop(held);
            assert_eq!(fs::read(&linked).unwrap(), b"three");
            assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_a_file_that_still_holds_what_is_expected_is_swapped_or_discarded() {
        let folder = std::env::temp_dir().join(format!("lattice-swap-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (file, linked) = (folder.join("a.txt"), folder.join("b.txt"));
        assert!(!swap(&file, Some(b"plum"), b"pear").unwrap() && !file.exists());
        assert!(swap(&file, None, b"plums and pears").unwrap());
        assert!(!swap(&file, None, b"pear").unwrap());
        assert!(!swap(&file, Some(b"plum"), b"pear").unwrap());
        assert!(!discard(&file, b"plum").unwrap());
        assert_eq!(fs::read(&file).unwrap(), b"plums and pears");
        fs::hard_link(&file, &linked).unwrap();
        assert!(swap(&file, Some(b"plums and pears"), b"pear").unwrap());
        assert_eq!(fs::read(&linked).unwrap(), b"pear");
        #[cfg(windows)]
        {
            let writes = fs::File::options().append(true).open(&file).unwrap();
            assert!(swap(&file, Some(b"pear"), b"plum").is_err());
            assert!(discard(&file, b"pear").is_err());
            drop(writes);
            assert_eq!(fs::read(&file).unwrap(), b"pear");
        }
        assert!(discard(&file, b"pear").unwrap() && !file.exists());
        assert!(!discard(&file, b"pear").unwrap());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_file_is_only_written_over_while_it_holds_what_is_expected() {
        let folder = std::env::temp_dir().join(format!("lattice-over-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (file, linked) = (folder.join("a.txt"), folder.join("b.txt"));
        assert!(!write_over(&file, b"plum", b"pear").unwrap() && !file.exists());
        fs::write(&file, "theirs").unwrap();
        for is_linked in [false, true] {
            if is_linked {
                fs::hard_link(&file, &linked).unwrap();
            }
            assert!(!write_over(&file, b"plum", b"pear").unwrap());
            assert_eq!(fs::read(&file).unwrap(), b"theirs");
            assert!(write_over(&file, b"theirs", b"pear").unwrap());
            assert!(write_over(&file, b"pear", b"theirs").unwrap());
        }
        assert_eq!(fs::read(&linked).unwrap(), b"theirs");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
        fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn nothing_that_is_saved_meanwhile_is_lost_to_a_swap() {
        let folder = std::env::temp_dir().join(format!("lattice-race-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("a.txt");
        fs::write(&file, "0").unwrap();
        let counts = || {
            let mut counted = 0_u32;
            while counted < 10 {
                let Ok(held) = fs::read_to_string(&file) else {
                    continue;
                };
                let next = held.parse::<u32>().unwrap_or_default() + 1;
                let next = next.to_string();
                counted += u32::from(matches!(
                    swap(&file, Some(held.as_bytes()), next.as_bytes()),
                    Ok(true)
                ));
            }
        };
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(counts);
            }
        });
        assert_eq!(fs::read_to_string(&file).unwrap(), "40");
        fs::remove_dir_all(folder).unwrap();
    }
}
