use crate::files;
use std::env::consts::EXE_SUFFIX;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Install {
    pub exe: PathBuf,
}

pub static RESTART: AtomicBool = AtomicBool::new(false);

pub const PROGRAM: &str = if cfg!(windows) {
    "lattice.exe"
} else {
    "lattice"
};

pub fn program() -> io::Result<PathBuf> {
    static STARTED: OnceLock<PathBuf> = OnceLock::new();
    if let Some(program) = STARTED.get() {
        return Ok(program.clone());
    }
    let program = std::env::current_exe()?;
    Ok(STARTED.get_or_init(|| program).clone())
}

pub fn is_installed() -> bool {
    program().is_ok_and(|exe| !exe.components().any(|part| part.as_os_str() == "target"))
}

#[derive(Debug, PartialEq)]
pub enum Start {
    Settled,
    Trying,
    RolledBack,
}

impl Install {
    fn beside(&self, ending: &str) -> PathBuf {
        self.exe.with_extension(ending)
    }

    fn original(&self) -> PathBuf {
        self.beside(&format!("original{EXE_SUFFIX}"))
    }

    fn set_aside(&self) -> io::Result<PathBuf> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let aside = self.beside(&format!("previous-{now}{EXE_SUFFIX}"));
        fs::rename(&self.exe, &aside)?;
        Ok(aside)
    }

    pub fn ready(&self, from: &Path) -> io::Result<PathBuf> {
        let next = self.beside("next");
        fs::copy(from, &next)?;
        fs::File::options().write(true).open(&next)?.sync_all()?;
        Ok(next)
    }

    fn swap(&self, build: &Path) -> io::Result<PathBuf> {
        let next = self.ready(build)?;
        let aside = self.set_aside()?;
        if let Err(error) = fs::rename(next, &self.exe) {
            fs::rename(&aside, &self.exe)?;
            return Err(error);
        }
        Ok(aside)
    }

    fn roll_back(&self, build: &Path) -> io::Result<()> {
        self.swap(build)?;
        fs::write(self.beside("returned"), "")?;
        forget(&self.beside("custom"))?;
        self.confirm()
    }

    pub fn is_custom(&self) -> bool {
        fs::read_to_string(self.beside("custom"))
            .ok()
            .zip(fs::metadata(&self.exe).ok())
            .is_some_and(|(mark, exe)| mark == stamp(&exe))
    }

    pub fn has_original(&self) -> bool {
        self.original().is_file()
    }

    pub fn install(&self, build: &Path) -> io::Result<()> {
        if fs::canonicalize(build)? == fs::canonicalize(&self.exe)? {
            return Err(io::Error::other(
                "That build is the program that is running",
            ));
        }
        if !self.is_custom() {
            fs::rename(self.ready(&self.exe)?, self.original())?;
        }
        let aside = self.swap(build)?;
        fs::write(self.beside("custom"), stamp(&fs::metadata(&self.exe)?))?;
        self.try_out(&aside)
    }

    pub fn update(&self, put_new: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        let failed = |error: io::Error| format!("{}: {error}", self.exe.display());
        let aside = self.set_aside().map_err(failed)?;
        if let Err(problem) = put_new() {
            fs::rename(&aside, &self.exe).map_err(failed)?;
            return Err(problem);
        }
        forget(&self.original())
            .and_then(|()| forget(&self.beside("custom")))
            .and_then(|()| self.try_out(&aside))
            .map_err(failed)
    }

    fn try_out(&self, previous: &Path) -> io::Result<()> {
        forget(&self.beside("returned"))?;
        fs::write(
            self.beside("trial"),
            format!(
                "0\n{}",
                previous.file_name().unwrap_or_default().to_string_lossy()
            ),
        )
    }

    pub fn go_back(&self) -> io::Result<()> {
        if !self.has_original() {
            return Err(io::Error::other("The original was not kept"));
        }
        self.roll_back(&self.original())
    }

    pub fn returned(&self) -> bool {
        fs::remove_file(self.beside("returned")).is_ok()
    }

    pub fn start(&self) -> io::Result<Start> {
        let trial = match fs::read_to_string(self.beside("trial")) {
            Ok(trial) => trial,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.clear_old();
                return Ok(Start::Settled);
            }
            Err(error) => return Err(error),
        };
        let (tries, previous) = trial.split_once('\n').unwrap_or_default();
        if tries == "0" {
            fs::write(self.beside("trial"), format!("1\n{previous}"))?;
            return Ok(Start::Trying);
        }
        let previous = self.exe.with_file_name(previous);
        self.roll_back(&if previous.is_file() {
            previous
        } else {
            self.original()
        })?;
        Ok(Start::RolledBack)
    }

    pub fn confirm(&self) -> io::Result<()> {
        forget(&self.beside("trial"))
    }

    fn clear_old(&self) {
        let Some((folder, stem)) = self.exe.parent().zip(self.exe.file_stem()) else {
            return;
        };
        let previous = format!("{}.previous-", stem.to_string_lossy());
        let replaced = format!("{}.", files::name(&self.exe));
        for entry in files::entries(folder) {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(&previous) || name.starts_with(&replaced) && name.ends_with(".old")
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

fn stamp(exe: &fs::Metadata) -> String {
    let modified = exe
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .unwrap_or_default();
    format!("{} {}", exe.len(), modified.as_nanos())
}

fn forget(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed(name: &str) -> (PathBuf, Install, PathBuf) {
        let folder =
            std::env::temp_dir().join(format!("lattice-versions-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let install = Install {
            exe: folder.join("app.exe"),
        };
        fs::write(&install.exe, "official").unwrap();
        let build = folder.join("build.exe");
        fs::write(&build, "custom one").unwrap();
        (folder, install, build)
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn a_new_version_keeps_the_original_through_later_versions_and_goes_back() {
        let (folder, install, build) = installed("keep");
        assert!(!install.has_original() && !install.is_custom());
        install.install(&build).unwrap();
        assert_eq!(read(&install.exe), "custom one");
        assert_eq!(read(&install.original()), "official");
        assert!(install.is_custom());
        fs::write(&build, "custom number two").unwrap();
        install.install(&build).unwrap();
        assert_eq!(read(&install.exe), "custom number two");
        assert_eq!(read(&install.original()), "official");
        install.go_back().unwrap();
        assert_eq!(read(&install.exe), "official");
        assert_eq!(read(&install.original()), "official");
        let replaced = folder.join("app.exe.4120.old");
        fs::write(&replaced, "an older official").unwrap();
        assert_eq!(install.start().unwrap(), Start::Settled);
        assert!(!replaced.exists());
        assert_eq!(
            fs::read_dir(&folder)
                .unwrap()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().contains("previous"))
                .count(),
            0
        );
        fs::write(&install.exe, "a newer official").unwrap();
        install.install(&build).unwrap();
        assert_eq!(read(&install.original()), "a newer official");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_build_that_never_finished_starting_is_rolled_back() {
        let (folder, install, build) = installed("roll");
        install.install(&build).unwrap();
        assert_eq!(install.start().unwrap(), Start::Trying);
        assert_eq!(install.start().unwrap(), Start::RolledBack);
        assert_eq!(read(&install.exe), "official");
        assert_eq!(install.start().unwrap(), Start::Settled);
        install.install(&build).unwrap();
        assert_eq!(install.start().unwrap(), Start::Trying);
        install.confirm().unwrap();
        assert_eq!(install.start().unwrap(), Start::Settled);
        assert_eq!(read(&install.exe), "custom one");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn going_back_or_being_rolled_back_is_told_once() {
        let (folder, install, build) = installed("returned");
        install.install(&build).unwrap();
        assert!(!install.returned());
        install.go_back().unwrap();
        assert!(install.returned() && !install.returned());
        install.install(&build).unwrap();
        install.start().unwrap();
        assert_eq!(install.start().unwrap(), Start::RolledBack);
        assert!(install.returned());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_update_replaces_even_a_custom_version_and_is_undone_when_it_does_not_start() {
        let (folder, install, build) = installed("update");
        install.install(&build).unwrap();
        install.confirm().unwrap();
        let put = |text: &str| {
            assert!(!install.exe.exists());
            fs::write(&install.exe, text).map_err(|error| error.to_string())
        };
        install.update(|| put("release two")).unwrap();
        assert!(!install.is_custom() && !install.has_original());
        assert_eq!(install.start().unwrap(), Start::Trying);
        install.confirm().unwrap();
        assert_eq!(install.start().unwrap(), Start::Settled);
        install.update(|| put("release three")).unwrap();
        assert_eq!(install.start().unwrap(), Start::Trying);
        assert_eq!(install.start().unwrap(), Start::RolledBack);
        assert_eq!(read(&install.exe), "release two");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_failed_update_leaves_the_running_version() {
        let (folder, install, _) = installed("failed-update");
        for put_half in [false, true] {
            let problem = install.update(|| {
                if put_half {
                    fs::write(&install.exe, "half").unwrap();
                }
                Err("no".to_owned())
            });
            assert_eq!(problem, Err("no".to_owned()));
            assert_eq!(read(&install.exe), "official");
            assert_eq!(install.start().unwrap(), Start::Settled);
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_missing_build_or_the_running_program_changes_nothing() {
        let (folder, install, _) = installed("missing");
        assert!(install.install(&folder.join("none.exe")).is_err());
        assert!(install.install(&install.exe.clone()).is_err());
        assert!(install.go_back().is_err());
        assert_eq!(read(&install.exe), "official");
        fs::remove_dir_all(folder).unwrap();
    }
}
