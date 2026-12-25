use crate::versions::program;
use crate::wsl;
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

pub const ARG: &str = "--status-line";
const GREEN: u8 = 32;
const YELLOW: u8 = 33;
const RED: u8 = 31;

pub fn line(told: &str) -> Option<String> {
    let told: Value = serde_json::from_str(told).ok()?;
    let limits = &told["rate_limits"];
    let parts = [
        ("context", &told["context_window"]),
        ("5 h", &limits["five_hour"]),
        ("7 d", &limits["seven_day"]),
    ];
    let used = parts.into_iter().filter_map(|(name, part)| {
        let used = part["used_percentage"].as_f64()?;
        let color = match used {
            85.0.. => RED,
            60.0.. => YELLOW,
            _ => GREEN,
        };
        Some(format!("{name} \x1b[{color}m{used:.0}%\x1b[0m"))
    });
    let model = told["model"]["display_name"].as_str().map(str::to_owned);
    Some(
        model
            .into_iter()
            .chain(used)
            .collect::<Vec<_>>()
            .join(" · "),
    )
}

fn has_its_own(folder: &Path) -> bool {
    ["settings.json", "settings.local.json"]
        .into_iter()
        .filter_map(|name| fs::read(folder.join(name)).ok())
        .filter_map(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .any(|settings| !settings["statusLine"].is_null())
}

pub fn args(cwd: Option<&Path>, config: &Path, given: &[String]) -> Option<[String; 2]> {
    let project = cwd.map(|cwd| cwd.join(".claude"));
    let taken = has_its_own(config)
        || project.is_some_and(|project| has_its_own(&project))
        || given.iter().any(|arg| arg.starts_with("--settings"));
    let program = program().ok().filter(|_| !taken)?;
    let program = if cwd.and_then(wsl::split).is_some() {
        wsl::inside(&program)
    } else {
        program.to_string_lossy().replace('\\', "/")
    };
    let program = if program.contains(' ') {
        format!("\"{program}\"")
    } else {
        program
    };
    let settings = json!({
        "statusLine": {"type": "command", "command": format!("{program} {ARG}")}
    });
    Some(["--settings".to_owned(), settings.to_string()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_shows_what_is_known_and_warns_as_it_fills() {
        let told = r#"{"model":{"id":"x","display_name":"Opus 5.6"},
            "context_window":{"used_percentage":12,"context_window_size":200000},
            "rate_limits":{"five_hour":{"used_percentage":61.4},"seven_day":{"used_percentage":85}}}"#;
        assert_eq!(
            line(told).unwrap(),
            "Opus 5.6 · context \x1b[32m12%\x1b[0m · 5 h \x1b[33m61%\x1b[0m · 7 d \x1b[31m85%\x1b[0m"
        );
        let fresh =
            r#"{"model":{"display_name":"Opus 5.6"},"context_window":{"used_percentage":null}}"#;
        assert_eq!(line(fresh).unwrap(), "Opus 5.6");
        assert_eq!(line("nothing"), None);
    }

    #[test]
    fn a_status_line_of_your_own_stays() {
        let folder = std::env::temp_dir().join(format!("lattice-status-{}", std::process::id()));
        let (config, project) = (folder.join("config"), folder.join("project"));
        fs::create_dir_all(&config).unwrap();
        fs::create_dir_all(project.join(".claude")).unwrap();
        let asked = |given: &[&str]| {
            let given = given
                .iter()
                .map(|arg| (*arg).to_owned())
                .collect::<Vec<_>>();
            args(Some(&project), &config, &given)
        };
        fs::write(config.join("settings.json"), r#"{"model":"opus"}"#).unwrap();
        let [flag, settings] = asked(&["--verbose"]).unwrap();
        assert_eq!(flag, "--settings");
        assert!(settings.contains(ARG) && !settings.contains(r"\\"));
        assert_eq!(asked(&["--settings", "{}"]), None);
        let own = project.join(".claude").join("settings.local.json");
        fs::write(
            &own,
            r#"{"statusLine":{"type":"command","command":"mine"}}"#,
        )
        .unwrap();
        assert_eq!(asked(&[]), None);
        fs::remove_file(own).unwrap();
        fs::write(config.join("settings.json"), r#"{"statusLine":{}}"#).unwrap();
        assert_eq!(asked(&[]), None);
        fs::remove_dir_all(folder).unwrap();
    }
}
