use crate::files::{forget_older, write};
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
    let file = PathBuf::from(std::env::var_os(FILE)?);
    write(&file, kept.to_string().as_bytes()).ok()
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

fn take_settings(launch: &mut Launch) -> Option<(Value, bool)> {
    let is_named = |arg: &String| arg == "--settings" || arg.starts_with("--settings=");
    let Some(at) = launch.args.iter().position(is_named) else {
        return Some((json!({}), false));
    };
    let (given, end) = match launch.args[at].split_once('=') {
        Some((_, given)) => (given, at + 1),
        None => (launch.args.get(at + 1)?.as_str(), at + 2),
    };
    let is_file = !given.trim_start().starts_with('{');
    if is_file && launch.program == "wsl.exe" {
        return None;
    }
    let text = if is_file {
        fs::read_to_string(launch.cwd.clone().unwrap_or_default().join(given)).ok()?
    } else {
        given.to_owned()
    };
    let settings = serde_json::from_str(&text).ok().filter(Value::is_object)?;
    launch.args.drain(at..end);
    Some((settings, is_file))
}

pub fn equip(
    launch: &mut Launch,
    data: &Path,
    home: &Path,
    is_live: bool,
) -> Option<Option<PathBuf>> {
    static STARTED: AtomicU64 = AtomicU64::new(0);
    let mut equipped = launch.clone();
    let (mut settings, is_file) = take_settings(&mut equipped)?;
    let usual = equipped
        .args
        .windows(2)
        .position(|pair| pair == ["--mode", USUAL]);
    if usual.is_none() && !is_live {
        return Some(None);
    }
    if let Some(at) = usual {
        equipped.args.drain(at..at + 2);
        settings["agentMode"] = "".into();
    }
    let folder = data.join("antigravity");
    fs::create_dir_all(&folder).ok()?;
    forget_older(&folder, KEPT);
    let started = STARTED.fetch_add(1, Ordering::Relaxed);
    let name = format!("{}-{started}", std::process::id());
    let mut told = None;
    if is_live {
        settings["sharedServer"] = "off".into();
        let has_its_own = !settings["statusLine"].is_null() || has_its_own(home);
        if equipped.program != "wsl.exe" && !has_its_own {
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
            let file = folder.join(format!("{name}.json"));
            let _ = fs::remove_file(&file);
            let path = file.to_string_lossy().into_owned();
            equipped.env.insert(FILE.to_owned(), path);
            told = Some(file);
        }
    }
    let mut settings = settings.to_string();
    if is_file {
        let file = folder.join(format!("{name}-settings.json"));
        write(&file, settings.as_bytes()).ok()?;
        settings = file.to_string_lossy().into_owned();
    }
    equipped.args.extend(["--settings".to_owned(), settings]);
    *launch = equipped;
    Some(told)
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
        let file = equip(&mut started, &folder, &folder, true)
            .unwrap()
            .unwrap();
        assert_eq!(started.args[..3], ["--conversation", "abc", "--settings"]);
        let given: Value = serde_json::from_str(&started.args[3]).unwrap();
        assert_eq!(
            (&given["agentMode"], &given["sharedServer"]),
            (&json!(""), &json!("off"))
        );
        assert!(
            given["statusLine"]["command"]
                .as_str()
                .unwrap()
                .contains(ARG)
        );
        assert_eq!(started.env[FILE], file.to_string_lossy());
        assert_eq!(read(&file), None);

        let own_settings = r#"--settings={"theme":"light","statusLine":{"command":"mine"}}"#;
        let mut started = launch(&[own_settings, "--mode", "default"]);
        assert_eq!(equip(&mut started, &folder, &folder, true), Some(None));
        let given: Value = serde_json::from_str(&started.args[1]).unwrap();
        assert_eq!(
            (&given["theme"], &given["agentMode"]),
            (&json!("light"), &json!(""))
        );
        assert_eq!(given["statusLine"]["command"], "mine");
        let mut started = launch(&["--mode", "plan", "--settings", "{"]);
        assert_eq!(equip(&mut started, &folder, &folder, true), None);
        assert_eq!(started.args.len(), 4);

        fs::write(
            &own,
            r#"{"statusLine":{"type":"command","command":"mine"}}"#,
        )
        .unwrap();
        let mut started = launch(&["--mode", "default"]);
        assert_eq!(equip(&mut started, &folder, &folder, false), Some(None));
        assert_eq!(started.args, ["--settings", r#"{"agentMode":""}"#]);
        assert!(started.env.is_empty());

        let private = folder.join("private.json");
        fs::write(&private, r#"{"mcp":{"key":"made-up"}}"#).unwrap();
        let args = ["--settings".to_owned(), private.display().to_string()];
        let mut started = launch(&args.each_ref().map(String::as_str));
        started.program = "wsl.exe".to_owned();
        assert_eq!(equip(&mut started, &folder, &folder, true), None);
        started.program = "agy".to_owned();
        assert_eq!(equip(&mut started, &folder, &folder, false), Some(None));
        assert_eq!(started.args, args);
        assert_eq!(equip(&mut started, &folder, &folder, true), Some(None));
        assert!(!started.args[1].contains("made-up") && started.args[1] != args[1]);
        let given: Value = serde_json::from_slice(&fs::read(&started.args[1]).unwrap()).unwrap();
        assert_eq!(
            (&given["mcp"]["key"], &given["sharedServer"]),
            (&json!("made-up"), &json!("off"))
        );
        fs::remove_file(&private).unwrap();
        let mut started = launch(&args.each_ref().map(String::as_str));
        assert_eq!(equip(&mut started, &folder, &folder, true), None);
        assert_eq!(started.args, args);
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
