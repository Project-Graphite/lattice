use crate::system::{start_at_sign_in, starts_at_sign_in};
use crate::versions::{PROGRAM, is_installed, program};
use beacon_core::{AUTOSTART_FILE, BACKGROUND_ARG};
use std::fs;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Start {
    ByHand,
    AtSignIn,
    WithSession,
}

pub fn now(home: &Path) -> Start {
    if marked(home).is_some_and(|program| is_this(&program)) {
        Start::WithSession
    } else if starts_at_sign_in() {
        Start::AtSignIn
    } else {
        Start::ByHand
    }
}

pub fn set(home: &Path, start: Start) -> Result<(), String> {
    let program = program().map_err(|error| error.to_string())?;
    if !is_installed() {
        return Err("Only an installed Lattice can start by itself".to_owned());
    }
    mark(home, start == Start::WithSession, &program)?;
    start_at_sign_in((start == Start::AtSignIn).then_some((&program, BACKGROUND_ARG)))
        .map_err(|error| error.to_string())
}

fn marked(home: &Path) -> Option<String> {
    let program = fs::read_to_string(home.join(AUTOSTART_FILE)).ok()?;
    Some(program.trim().to_owned())
}

fn is_this(program: &str) -> bool {
    Path::new(program)
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(PROGRAM))
}

pub fn other(home: &Path) -> Option<String> {
    marked(home).filter(|program| !is_this(program) && Path::new(program).is_file())
}

pub fn forget(home: &Path) -> Result<(), String> {
    mark(home, false, Path::new(""))
}

fn mark(home: &Path, wanted: bool, program: &Path) -> Result<(), String> {
    let changed = match (wanted, other(home)) {
        (true, Some(_)) => {
            return Err(
                "The Beacon app already starts with your sessions. Turn that off in its settings first"
                    .to_owned(),
            );
        }
        (true, None) => fs::create_dir_all(home)
            .and_then(|()| fs::write(home.join(AUTOSTART_FILE), program.display().to_string())),
        (false, None) if marked(home).is_some() => fs::remove_file(home.join(AUTOSTART_FILE)),
        (false, _) => Ok(()),
    };
    changed.map_err(|error| format!("Could not change how Lattice starts: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starting_with_a_session_never_takes_the_place_of_another_program() {
        let home = std::env::temp_dir().join(format!("lattice-start-{}", std::process::id()));
        let lattice = home.join("Lattice").join(PROGRAM);
        mark(&home, true, &lattice).unwrap();
        assert_eq!(marked(&home).unwrap(), lattice.display().to_string());
        assert_eq!(now(&home), Start::WithSession);
        mark(&home, false, &lattice).unwrap();
        assert_eq!(marked(&home), None);

        let beacon = home.join("beacon-app.exe");
        fs::write(&beacon, "").unwrap();
        fs::write(home.join(AUTOSTART_FILE), beacon.display().to_string()).unwrap();
        assert!(mark(&home, true, &lattice).is_err());
        mark(&home, false, &lattice).unwrap();
        assert_eq!(marked(&home).unwrap(), beacon.display().to_string());
        fs::remove_file(&beacon).unwrap();
        mark(&home, true, &lattice).unwrap();
        assert_eq!(marked(&home).unwrap(), lattice.display().to_string());
        fs::remove_dir_all(home).unwrap();
    }
}
