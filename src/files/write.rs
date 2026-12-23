use super::disk::{links, replace};
use std::fs;
use std::io::{self, Write as _};
use std::path::Path;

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
            replace(&target, &temporary)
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
