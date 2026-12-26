use super::disk::{links, replace};
use crate::system;
use std::fs;
use std::io::{self, Write as _};
use std::path::Path;

pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let mut random = [0; 8];
    system::random(&mut random)?;
    let name = format!(".{:016x}.lattice-save", u64::from_ne_bytes(random));
    let temporary = target.with_file_name(name);
    let mut file = fs::File::create_new(&temporary)?;
    if let Err(problem) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        fs::remove_file(&temporary).ok();
        return Err(problem);
    }
    drop(file);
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
            Err(_) if !target.exists() => return fs::rename(&temporary, &target).map_err(kept),
            replaced => replaced,
        }
    };
    fs::remove_file(&temporary).ok();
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
}
