use crate::finder::split_position;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::{Path, PathBuf, absolute};
use std::{fs, io};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Handed {
    pub path: PathBuf,
    pub folder: bool,
    pub position: Option<(u32, u32)>,
    #[serde(default)]
    pub session: Option<String>,
}

pub const SESSION: &str = "--session=";

pub fn folder(data: &Path) -> PathBuf {
    data.join("handed")
}

fn spelled(path: &Path) -> PathBuf {
    let full = absolute(path).unwrap_or_else(|_| path.to_owned());
    let Ok(real) = fs::canonicalize(&full) else {
        return full;
    };
    if cfg!(unix) {
        return real;
    }
    let mut parts = full.iter().collect::<Vec<_>>();
    for (typed, real) in parts.iter_mut().rev().zip(real.iter().rev()) {
        if !typed.eq_ignore_ascii_case(real) {
            break;
        }
        *typed = real;
    }
    parts.iter().collect()
}

pub fn named(args: &[OsString], folder: &Path) -> Vec<Handed> {
    args.iter()
        .filter_map(|arg| {
            let typed = arg.to_string_lossy();
            if let Some(id) = typed.strip_prefix(SESSION) {
                return Some(Handed {
                    path: PathBuf::new(),
                    folder: false,
                    position: None,
                    session: Some(id.to_owned()),
                });
            }
            if typed.starts_with("--") {
                return None;
            }
            let whole = folder.join(arg);
            let (path, position) = match split_position(&typed) {
                (name, position @ Some(_)) if !whole.exists() => (folder.join(name), position),
                _ => (whole, None),
            };
            Some(Handed {
                folder: path.is_dir(),
                path: spelled(&path),
                position,
                session: None,
            })
        })
        .collect()
}

pub fn leave(handed: &[Handed], data: &Path) -> io::Result<()> {
    let folder = folder(data);
    fs::create_dir_all(&folder)?;
    let note = folder.join(format!(
        "{}-{}.part",
        crate::ui::now_ms(),
        std::process::id()
    ));
    fs::write(&note, serde_json::to_vec(handed)?)?;
    fs::rename(&note, note.with_extension("json"))
}

pub fn take(data: &Path) -> Vec<Handed> {
    let mut notes = fs::read_dir(folder(data))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "json"))
        .collect::<Vec<_>>();
    notes.sort();
    notes
        .iter()
        .filter_map(|note| {
            let read = fs::read(note).ok()?;
            fs::remove_file(note).ok()?;
            serde_json::from_slice::<Vec<Handed>>(&read).ok()
        })
        .flatten()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_named_on_the_command_line_reach_the_open_window_in_order() {
        let data = std::env::temp_dir().join(format!("lattice-handed-{}", std::process::id()));
        fs::create_dir_all(data.join("Src")).unwrap();
        fs::write(data.join("Src").join("Main.rs"), "").unwrap();
        let named = |args: &[&str]| {
            named(
                &args.iter().map(OsString::from).collect::<Vec<_>>(),
                &spelled(&data),
            )
        };
        let root = spelled(&data);
        let main = |position| Handed {
            path: root.join("Src").join("Main.rs"),
            folder: false,
            position,
            session: None,
        };
        assert_eq!(
            named(&["--plain", "Src/Main.rs:12:4", "Src/../Src/Main.rs", "."]),
            [
                main(Some((12, 4))),
                main(None),
                Handed {
                    path: root.clone(),
                    folder: true,
                    position: None,
                    session: None,
                },
            ]
        );
        #[cfg(windows)]
        assert_eq!(named(&["SRC/MAIN.RS:7"]), [main(Some((7, 1)))]);
        assert_eq!(named(&["new.md"])[0].path, root.join("new.md"));
        assert_eq!(named(&["--session=abc"])[0].session.as_deref(), Some("abc"));

        leave(&named(&["Src/Main.rs:3"]), &data).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
        leave(&named(&["Src"]), &data).unwrap();
        fs::write(folder(&data).join("0.part"), "[").unwrap();
        let taken = take(&data);
        assert_eq!(taken[0], main(Some((3, 1))));
        assert!(taken[1].folder && taken.len() == 2);
        assert_eq!(take(&data), []);
        fs::remove_dir_all(&data).unwrap();
    }
}
