use super::{Agent, text};
use beacon_core::AccountUsage;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

const WEEK_MINUTES: u64 = 7 * 24 * 60;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub minutes: u64,
    pub used_percent: f64,
    pub resets_ms: Option<u64>,
}

impl Window {
    pub fn label(&self) -> String {
        match self.minutes {
            WEEK_MINUTES => "Week".to_owned(),
            minutes if minutes % 1_440 == 0 => format!("{} days", minutes / 1_440),
            minutes if minutes % 60 == 0 => format!("{} hours", minutes / 60),
            minutes => format!("{minutes} minutes"),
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
            })
        })
        .collect::<Vec<_>>();
    (!windows.is_empty()).then_some(Limits {
        agent: Agent::Claude,
        account,
        at_ms: cached["fetchedAtMs"].as_u64()?,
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
}
