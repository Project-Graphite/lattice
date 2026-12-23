use super::{Agent, launch, text};
use crate::lsp::process;
use beacon_core::AccountUsage;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

const WEEK_MINUTES: u64 = 7 * 24 * 60;
const PATIENCE: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub minutes: u64,
    pub used_percent: f64,
    pub resets_ms: Option<u64>,
    #[serde(default)]
    pub scope: Option<String>,
}

impl Window {
    pub fn label(&self) -> String {
        let length = match self.minutes {
            WEEK_MINUTES => "Week".to_owned(),
            minutes if minutes % 1_440 == 0 => format!("{} days", minutes / 1_440),
            minutes if minutes % 60 == 0 => format!("{} hours", minutes / 60),
            minutes => format!("{minutes} minutes"),
        };
        match &self.scope {
            Some(scope) => format!("{length}, {scope}"),
            None => length,
        }
    }

    pub fn used_at(&self, now_ms: u64) -> f64 {
        if self.resets_ms.is_some_and(|resets| resets <= now_ms) {
            0.
        } else {
            self.used_percent
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Limits {
    pub agent: Agent,
    pub account: Option<String>,
    pub at_ms: u64,
    pub windows: Vec<Window>,
}

pub struct Account {
    pub name: Option<String>,
    pub config: PathBuf,
}

pub fn claude_accounts(home: &Path) -> Vec<Account> {
    let mut accounts = vec![Account {
        name: None,
        config: home.join(".claude.json"),
    }];
    let mut others = fs::read_dir(home.join(".claude-profiles"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let config = entry.path().join(".claude.json");
            config.is_file().then(|| Account {
                name: entry.file_name().into_string().ok(),
                config,
            })
        })
        .collect::<Vec<_>>();
    others.sort_by(|a, b| a.name.cmp(&b.name));
    accounts.extend(others);
    accounts
}

pub fn from_beacon(usage: &AccountUsage) -> Option<Limits> {
    let window = |minutes, percent: Option<f64>, resets: &Option<String>| {
        Some(Window {
            minutes,
            used_percent: percent?,
            resets_ms: resets.as_deref().and_then(text::iso_ms),
            scope: None,
        })
    };
    Some(Limits {
        agent: Agent::Claude,
        account: None,
        at_ms: usage.fetched_ms?,
        windows: [
            window(300, usage.five_hour_percent, &usage.five_hour_resets_at),
            window(
                WEEK_MINUTES,
                usage.seven_day_percent,
                &usage.seven_day_resets_at,
            ),
        ]
        .into_iter()
        .flatten()
        .collect(),
    })
}

pub fn claude(home: &Path) -> Vec<Limits> {
    claude_accounts(home)
        .into_iter()
        .filter_map(|account| {
            read_claude(
                account.name,
                &serde_json::from_slice(&fs::read(account.config).ok()?).ok()?,
            )
        })
        .collect()
}

fn read_claude(account: Option<String>, config: &Value) -> Option<Limits> {
    let cached = &config["cachedUsageUtilization"];
    let windows = [("five_hour", 300), ("seven_day", WEEK_MINUTES)]
        .into_iter()
        .filter_map(|(key, minutes)| {
            let window = &cached["utilization"][key];
            Some(Window {
                minutes,
                used_percent: window["utilization"].as_f64()?,
                resets_ms: window["resets_at"].as_str().and_then(text::iso_ms),
                scope: None,
            })
        })
        .chain(
            cached["utilization"]["limits"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|limit| limit["kind"] == "weekly_scoped")
                .filter_map(|limit| {
                    Some(Window {
                        minutes: WEEK_MINUTES,
                        used_percent: limit["percent"].as_f64()?,
                        resets_ms: limit["resets_at"].as_str().and_then(text::iso_ms),
                        scope: Some(limit["scope"]["model"]["display_name"].as_str()?.to_owned()),
                    })
                }),
        )
        .collect::<Vec<_>>();
    (!windows.is_empty()).then_some(Limits {
        agent: Agent::Claude,
        account,
        at_ms: cached["fetchedAtMs"].as_u64()?,
        windows,
    })
}

pub fn antigravity(home: &Path, now_ms: u64) -> Option<Limits> {
    let args = ["usage", "--output-format", "json"].map(str::to_owned);
    let program = launch::binary(Agent::Antigravity, home)?;
    let text = said(&program, &args, home)?;
    read_antigravity(&serde_json::from_slice(&text).ok()?, now_ms)
}

pub(super) fn said(program: &Path, args: &[String], folder: &Path) -> Option<Vec<u8>> {
    let (running, _, mut output) = process::start(program, args, folder).ok()?;
    let (said, heard) = mpsc::channel();
    thread::spawn(move || {
        let mut text = Vec::new();
        let _ = output.read_to_end(&mut text);
        let _ = said.send(text);
    });
    let text = heard.recv_timeout(PATIENCE);
    drop(running);
    text.ok()
}

fn read_antigravity(reply: &Value, now_ms: u64) -> Option<Limits> {
    let mut windows = Vec::new();
    for group in reply["command"]["data"]["groups"].as_array()? {
        let name = group["name"].as_str()?;
        let scope = name
            .to_lowercase()
            .strip_suffix(" models")
            .map_or(name, |short| &name[..short.len()]);
        windows.extend(group["buckets"].as_array()?.iter().filter_map(|bucket| {
            Some(Window {
                minutes: match bucket["window"].as_str()? {
                    "weekly" => WEEK_MINUTES,
                    window => window.strip_suffix('h')?.parse::<u64>().ok()? * 60,
                },
                used_percent: (1. - bucket["remaining_fraction"].as_f64()?) * 100.,
                resets_ms: bucket["reset_time"].as_str().and_then(text::iso_ms),
                scope: Some(scope.to_owned()),
            })
        }));
    }
    windows.sort_by_key(|window| window.minutes);
    (!windows.is_empty()).then_some(Limits {
        agent: Agent::Antigravity,
        account: None,
        at_ms: now_ms,
        windows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plan_limits_come_from_the_cached_utilization() {
        let limits = read_claude(
            Some("Work".to_owned()),
            &json!({"cachedUsageUtilization": {"fetchedAtMs": 5, "utilization": {
                "five_hour": {"utilization": 42, "resets_at": "1970-01-02T00:00:00Z"},
                "seven_day": {"utilization": 7.5, "resets_at": null}
            }}}),
        )
        .unwrap();
        assert_eq!(limits.windows[0].label(), "5 hours");
        assert_eq!(limits.windows[0].used_at(0), 42.);
        assert_eq!(limits.windows[0].used_at(86_400_000), 0.);
        assert_eq!(limits.windows[1].label(), "Week");
        assert_eq!(read_claude(None, &json!({})), None);
    }

    #[test]
    fn a_limit_of_one_model_is_named_after_it() {
        let limits = read_claude(
            None,
            &json!({"cachedUsageUtilization": {"fetchedAtMs": 5, "utilization": {
                "seven_day": {"utilization": 40, "resets_at": null},
                "limits": [
                    {"kind": "weekly_all", "percent": 40, "scope": null},
                    {"kind": "weekly_scoped", "percent": 29, "resets_at": "1970-01-02T00:00:00Z",
                     "scope": {"model": {"id": null, "display_name": "Fable"}}}
                ]
            }}}),
        )
        .unwrap();
        let shown = limits
            .windows
            .iter()
            .map(|window| (window.label(), window.used_at(0)))
            .collect::<Vec<_>>();
        assert_eq!(
            shown,
            [("Week".to_owned(), 40.), ("Week, Fable".to_owned(), 29.)]
        );
    }

    #[test]
    fn antigravity_says_what_remains_for_each_group_of_models() {
        let limits = read_antigravity(
            &json!({"command": {"data": {"groups": [
                {"name": "Gemini Models", "buckets": [
                    {"window": "weekly", "remaining_fraction": 0.75, "reset_time": "1970-01-02T00:00:00Z"},
                    {"window": "5h", "remaining_fraction": 1}
                ]},
                {"name": "Claude and GPT models", "buckets": [
                    {"window": "monthly", "remaining_fraction": 1},
                    {"window": "5h", "remaining_fraction": 0.5}
                ]}
            ]}}}),
            7,
        )
        .unwrap();
        let shown = limits
            .windows
            .iter()
            .map(|window| (window.label(), window.used_at(0)))
            .collect::<Vec<_>>();
        assert_eq!(
            shown,
            [
                ("5 hours, Gemini".to_owned(), 0.),
                ("5 hours, Claude and GPT".to_owned(), 50.),
                ("Week, Gemini".to_owned(), 25.)
            ]
        );
        assert_eq!(limits.windows[2].resets_ms, Some(86_400_000));
        assert_eq!(read_antigravity(&json!({"status": "ERROR"}), 7), None);
        let kept = r#"{"minutes":300,"used_percent":1.0,"resets_ms":null}"#;
        assert_eq!(
            serde_json::from_str::<Window>(kept).unwrap().label(),
            "5 hours"
        );
    }
}
