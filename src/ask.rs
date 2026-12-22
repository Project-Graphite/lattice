use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
const MOD_BRIEF: &str = include_str!("../assets/briefs/mod.md");
const APP_BRIEF: &str = include_str!("../assets/briefs/app.md");
const FORMAT: &str = include_str!("../docs/mods.md");
const BRANCH: &str = "custom-";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    Decide,
    Mod,
    App,
}

pub fn mod_brief(level: Level, request: &str, mods: &Path, lattice: &Path) -> String {
    let otherwise = match level {
        Level::Decide => {
            "Tell them it needs a change to the app itself, and that they can choose \"The app itself\" in Customise > Ask an agent and send the same request."
        }
        _ => "Tell them why, and what a mod could do instead.",
    };
    MOD_BRIEF
        .replace("{mods}", &mods.display().to_string())
        .replace("{lattice}", &lattice.display().to_string())
        .replace("{otherwise}", otherwise)
        .replace("{format}", FORMAT)
        .replace("{request}", &quoted(request))
}

pub fn app_brief(request: &str, source: &Path) -> String {
    APP_BRIEF
        .replace("{source}", &source.display().to_string())
        .replace("{request}", &quoted(request))
}

fn quoted(request: &str) -> String {
    request.trim().lines().collect::<Vec<_>>().join("\n> ")
}

pub fn prompt(data: &Path, brief: &str) -> Result<String, String> {
    let folder = data.join("briefs");
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let file = folder.join(format!("{now}.md"));
    fs::create_dir_all(&folder)
        .and_then(|()| fs::write(&file, brief))
        .map_err(|error| format!("The brief could not be written: {error}"))?;
    Ok(format!(
        "Read the file {} and do what it says.",
        file.display()
    ))
}

pub fn is_source(folder: &Path) -> bool {
    fs::read_to_string(folder.join("Cargo.toml"))
        .is_ok_and(|manifest| manifest.lines().any(|line| line == r#"name = "lattice""#))
}

pub fn built(source: &Path) -> PathBuf {
    source.join(r"target\release\lattice.exe")
}

fn git(folder: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("Git did not start: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        Err(format!(
            "Git: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

pub fn prepare_source(folder: &Path, repository: &str) -> Result<(), String> {
    if !folder.join(".git").exists() {
        if fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some()) {
            return Err(format!("{} is not a copy of the source", folder.display()));
        }
        fs::create_dir_all(folder).map_err(|error| error.to_string())?;
        git(folder, &["clone", "--quiet", repository, "."])?;
    }
    if !is_source(folder) {
        return Err(format!(
            "{} does not hold Lattice's source",
            folder.display()
        ));
    }
    if !git(folder, &["branch", "--show-current"])?.starts_with(BRANCH) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        git(
            folder,
            &["switch", "--quiet", "-c", &format!("{BRANCH}{now}")],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_brief_carries_the_request_the_folders_and_the_format() {
        let brief = mod_brief(
            Level::Mod,
            "a button\nfor my docs",
            Path::new(r"C:\data\mods"),
            Path::new(r"C:\app\lattice.exe"),
        );
        assert!(brief.contains("> a button\n> for my docs"));
        assert!(
            brief.contains(r#"& "C:\app\lattice.exe" --check-mod "C:\data\mods\<your folder>""#)
        );
        assert!(brief.contains("# Lattice mods"));
        assert!(!brief.contains("{request}") && !brief.contains("{otherwise}"));
        let brief = app_brief("split screen", Path::new(r"C:\src\lattice"));
        assert!(brief.contains("> split screen"));
        assert!(brief.contains(r"C:\src\lattice\target\release\lattice.exe"));
        assert!(brief.contains("No comments in code"));
    }

    #[test]
    fn the_source_is_copied_once_onto_a_branch_of_its_own() {
        let folder = std::env::temp_dir().join(format!("lattice-ask-{}", std::process::id()));
        let origin = folder.join("origin");
        fs::create_dir_all(&origin).unwrap();
        fs::write(origin.join("Cargo.toml"), "[package]\nname = \"lattice\"\n").unwrap();
        git(&origin, &["init", "--quiet"]).unwrap();
        git(&origin, &["add", "."]).unwrap();
        git(
            &origin,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.com",
                "commit",
                "--quiet",
                "-m",
                "start",
            ],
        )
        .unwrap();
        let copy = folder.join("source");
        prepare_source(&copy, &origin.display().to_string()).unwrap();
        let branch = git(&copy, &["branch", "--show-current"]).unwrap();
        assert!(branch.starts_with(BRANCH));
        prepare_source(&copy, "unused").unwrap();
        assert_eq!(git(&copy, &["branch", "--show-current"]).unwrap(), branch);
        assert!(prepare_source(&folder, "unused").is_err());
        let started = std::time::Instant::now();
        while fs::remove_dir_all(&folder).is_err() && started.elapsed().as_secs() < 5 {
            for entry in walk(&folder) {
                let mut rights = fs::metadata(&entry).unwrap().permissions();
                rights.set_readonly(false);
                fs::set_permissions(entry, rights).unwrap();
            }
        }
    }

    fn walk(folder: &Path) -> Vec<PathBuf> {
        fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .flat_map(|entry| {
                if entry.path().is_dir() {
                    walk(&entry.path())
                } else {
                    vec![entry.path()]
                }
            })
            .collect()
    }
}
