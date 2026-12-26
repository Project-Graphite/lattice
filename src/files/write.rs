use super::disk::{links, replace};
use crate::system;
use std::fs;
use std::io::{self, Write as _};
use std::path::Path;

pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    if links(&target) > 1 {
        return fs::write(target, bytes);
    }
    let mut random = [0; 8];
    system::random(&mut random)?;
    let mut name = target.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{:016x}.lattice-save", u64::from_ne_bytes(random)));
    let temporary = target.with_file_name(name);
    let mut file = fs::File::create_new(&temporary)?;
    if let Err(problem) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        fs::remove_file(&temporary).ok();
        return Err(problem);
    }
    drop(file);
    match replace(&target, &temporary) {
        Err(_) if !target.exists() => fs::rename(&temporary, &target).map_err(|problem| {
            let kept = temporary.display();
            io::Error::other(format!("{problem}. The new version is in {kept}"))
        }),
        Err(problem) => {
            fs::remove_file(&temporary).ok();
            Err(problem)
        }
        Ok(()) => Ok(()),
    }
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
        let other = folder.join("a.txt.lattice-save");
        fs::write(&other, b"plums").unwrap();
        write(&file, b"four").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"four");
        assert_eq!(fs::read(&other).unwrap(), b"plums");
        fs::hard_link(&file, &linked).unwrap();
        write(&file, b"three").unwrap();
        assert_eq!(fs::read(&linked).unwrap(), b"three");
        fs::remove_dir_all(folder).unwrap();
    }
}
