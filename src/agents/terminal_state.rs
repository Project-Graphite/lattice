use crate::files::forget_older;
use crate::live::Activity;
use crate::terminal::Launch;
use crate::versions::program;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub const ARG: &str = "--terminal-state";
const FILE: &str = "LATTICE_STATE";
const USUAL: &str = "default";
const KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Clone, Debug, PartialEq)]
pub struct Told {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: String,
    pub activity: Option<Activity>,
}

pub fn keep(told: &str) -> Option<()> {
    let told: Value = serde_json::from_str(told).ok()?;
    let kept = json!({
        "model": told["model"]["id"],
        "effort": told["model"]["effort"],
        "mode": told["cycle_mode"],
        "state": told["agent_state"],
        "asks": told["tool_confirmation_pending"],
    });
    fs::write(std::env::var_os(FILE)?, kept.to_string()).ok()
}

pub fn read(file: &Path) -> Option<Told> {
    let told: Value = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
    let text = |name: &str| told[name].as_str().map(str::to_owned);
    Some(Told {
        model: text("model"),
        effort: text("effort"),
        mode: text("mode").unwrap_or_else(|| USUAL.to_owned()),
        activity: match told["state"].as_str() {
            _ if told["asks"] == true => Some(Activity::NeedsYou),
            Some("working" | "tool_use") => Some(Activity::Working),
            Some("idle") => Some(Activity::Idle),
            _ => None,
        },
    })
}

fn has_its_own(home: &Path) -> bool {
    fs::read(home.join(".gemini/antigravity-cli/settings.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .is_some_and(|settings| !settings["statusLine"].is_null())
}

pub fn equip(launch: &mut Launch, data: &Path, home: &Path, is_live: bool) -> Option<PathBuf> {
    static STARTED: AtomicU64 = AtomicU64::new(0);
    let mut settings = json!({});
    let usual = launch
        .args
        .windows(2)
        .position(|pair| pair == ["--mode", USUAL]);
    if let Some(at) = usual {
        launch.args.drain(at..at + 2);
        settings["agentMode"] = "".into();
    }
    if launch.args.iter().any(|arg| arg.starts_with("--settings")) {
        return None;
    }
    let folder = data.join("antigravity");
    let file = (is_live && launch.program != "wsl.exe" && !has_its_own(home))
        .then(|| {
            fs::create_dir_all(&folder).ok()?;
            forget_older(&folder, KEPT);
            let program = program().ok()?.to_string_lossy().into_owned();
            let program = if program.contains(' ') {
                format!("\"{program}\"")
            } else {
                program
            };
            settings["statusLine"] = json!({
                "type": "command",
                "command": format!("{program} {ARG}"),
                "stack_with_default": true,
            });
            let started = STARTED.fetch_add(1, Ordering::Relaxed);
            let file = folder.join(format!("{}-{started}.json", std::process::id()));
            let _ = fs::remove_file(&file);
            let told = file.to_string_lossy().into_owned();
            launch.env.insert(FILE.to_owned(), told);
            Some(file)
        })
        .flatten();
    if settings != json!({}) {
        let settings = ["--settings".to_owned(), settings.to_string()];
        launch.args.extend(settings);
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn launch(args: &[&str]) -> Launch {
        Launch {
            program: "agy".to_owned(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            cwd: None,
            env: HashMap::new(),
            image_paste: b"",
        }
    }

    #[test]
    fn a_terminal_tells_its_model_and_its_mode_unless_you_have_a_status_line() {
        let folder = std::env::temp_dir().join(format!("lattice-told-{}", std::process::id()));
        let own = folder.join(".gemini/antigravity-cli/settings.json");
        fs::create_dir_all(own.parent().unwrap()).unwrap();
        let mut started = launch(&["--conversation", "abc", "--mode", "default"]);
        let file = equip(&mut started, &folder, &folder, true).unwrap();
        assert_eq!(started.args[..3], ["--conversation", "abc", "--settings"]);
        let given: Value = serde_json::from_str(&started.args[3]).unwrap();
        assert_eq!(given["agentMode"], "");
        assert!(
            given["statusLine"]["command"]
                .as_str()
                .unwrap()
                .contains(ARG)
        );
        assert_eq!(started.env[FILE], file.to_string_lossy());
        assert_eq!(read(&file), None);

        let mut started = launch(&["--mode", "plan", "--settings", "{}"]);
        assert_eq!(equip(&mut started, &folder, &folder, true), None);
        assert_eq!(started.args.len(), 4);

        fs::write(
            &own,
            r#"{"statusLine":{"type":"command","command":"mine"}}"#,
        )
        .unwrap();
        let mut started = launch(&["--mode", "default"]);
        assert_eq!(equip(&mut started, &folder, &folder, true), None);
        assert_eq!(started.args, ["--settings", r#"{"agentMode":""}"#]);
        assert!(started.env.is_empty());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_the_terminal_told_is_read_back() {
        let file = std::env::temp_dir().join(format!("lattice-read-{}.json", std::process::id()));
        let told = |kept: Value| {
            fs::write(&file, kept.to_string()).unwrap();
            read(&file).unwrap()
        };
        let idle =
            told(json!({"model": "neon-low", "effort": "low", "mode": null, "state": "idle"}));
        assert_eq!(idle.model.as_deref(), Some("neon-low"));
        assert_eq!(
            (idle.mode.as_str(), idle.activity),
            ("default", Some(Activity::Idle))
        );
        let asks = told(json!({"mode": "plan", "state": "working", "asks": true}));
        assert_eq!(
            (asks.mode.as_str(), asks.activity),
            ("plan", Some(Activity::NeedsYou))
        );
        assert_eq!(told(json!({"state": "reviewing"})).activity, None);
        fs::remove_file(file).unwrap();
    }
}
