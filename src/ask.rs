use crate::agents::{Agent, launch};
use crate::files;
use crate::system::Quietly;
use crate::versions::PROGRAM;
use beacon_core::now_ms;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
const MOD_BRIEF: &str = include_str!("../assets/briefs/mod.md");
const APP_BRIEF: &str = include_str!("../assets/briefs/app.md");
const FORMAT: &str = include_str!("../docs/mods.md");
const BRANCH: &str = "custom-";
const LONGEST_ARGUMENT: usize = 8_000;
const BRIEFS_KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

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

pub fn forget_briefs(data: &Path) {
    files::forget_older(&data.join("briefs"), BRIEFS_KEPT);
}

pub fn save(data: &Path, name: &str, brief: &str) -> Result<PathBuf, String> {
    forget_briefs(data);
    let folder = data.join("briefs");
    let file = folder.join(name);
    fs::create_dir_all(&folder)
        .and_then(|()| fs::write(&file, brief))
        .map_err(|error| format!("The brief could not be written: {error}"))?;
    Ok(file)
}

pub fn prompt(data: &Path, brief: &str) -> Result<String, String> {
    let file = save(data, &format!("{}.md", now_ms()), brief)?;
    Ok(format!(
        "Read the file {} and do what it says.",
        file.display()
    ))
}

fn fits_a_command(program: &Path, text: &str) -> bool {
    let script = program.extension().is_some_and(|end| end == "cmd");
    text.len() < LONGEST_ARGUMENT
        && !text.starts_with('-')
        && !(script && text.contains(['\n', '"', '%', '&', '|', '<', '>', '^', '!']))
}

pub fn for_agent(agent: Agent, home: &Path, data: &Path, text: &str) -> Result<String, String> {
    match launch::binary(agent, home) {
        Some(program) if !fits_a_command(&program, text) => prompt(data, text),
        _ => Ok(text.to_owned()),
    }
}

pub fn is_source(folder: &Path) -> bool {
    fs::read_to_string(folder.join("Cargo.toml"))
        .is_ok_and(|manifest| manifest.lines().any(|line| line == r#"name = "lattice""#))
}

pub fn built(source: &Path) -> PathBuf {
    source.join("target").join("release").join(PROGRAM)
}

fn git(folder: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .quietly()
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
            return Err(format!("{} isn't a source checkout", folder.display()));
        }
        fs::create_dir_all(folder).map_err(|error| error.to_string())?;
        git(folder, &["clone", "--quiet", repository, "."])?;
    }
    if !is_source(folder) {
        return Err(format!(
            "{} doesn't contain the Lattice source code",
            folder.display()
        ));
    }
    if !git(folder, &["branch", "--show-current"])?.starts_with(BRANCH) {
        let branch = format!("{BRANCH}{}", now_ms() / 1_000);
        git(folder, &["switch", "--quiet", "-c", &branch])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_text_a_command_line_can_carry_goes_on_one() {
        let (program, script) = (Path::new("claude.exe"), Path::new("codex.cmd"));
        assert!(fits_a_command(program, "Fix \"this\".\n\nIt is in a.rs."));
        assert!(!fits_a_command(script, "Fix this.\n\nIt is in a.rs."));
        assert!(!fits_a_command(script, "a & b"));
        assert!(fits_a_command(script, "Fix this"));
        assert!(!fits_a_command(program, "--help"));
        assert!(!fits_a_command(program, &"a".repeat(LONGEST_ARGUMENT)));
    }

    #[test]
    fn a_new_brief_clears_those_older_than_a_week() {
        let data = std::env::temp_dir().join(format!("lattice-briefs-{}", std::process::id()));
        prompt(&data, "Paint the gate").unwrap();
        let brief = files::entries(&data.join("briefs")).next().unwrap().path();
        let old = data.join("briefs").join("1.md");
        for (file, days) in [(&old, 8), (&brief, 6)] {
            let written = std::time::SystemTime::now() - Duration::from_secs(days * 24 * 60 * 60);
            let file = fs::File::create(file).unwrap();
            file.set_modified(written).unwrap();
        }
        prompt(&data, "Oil the hinge").unwrap();
        assert!(!old.exists() && brief.exists());
        fs::remove_dir_all(data).unwrap();
    }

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
        while fs::remove_dir_all(&folder).is_err() {
            assert!(started.elapsed().as_secs() < 5);
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}
