use super::{Agent, launch, text};
use crate::lsp::process;
use crate::wsl;
use beacon_core::AccountUsage;
pub use graphite_usage_limits::Window;
use serde_json::Value;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

const WEEK_MINUTES: u64 = 7 * 24 * 60;
const PATIENCE: Duration = Duration::from_secs(30);
const QUESTION: &str =
    r#"{"type":"control_request","request_id":"usage","request":{"subtype":"get_usage"}}"#;

#[derive(Clone, Debug, PartialEq)]
pub struct Spend {
    pub used: f64,
    pub limit: Option<f64>,
    pub used_percent: f64,
    pub currency: String,
}

impl Spend {
    fn read(spend: &Value) -> Option<Self> {
        let money = |amount: &Value| {
            let digits = amount["exponent"].as_i64().unwrap_or(2) as i32;
            Some(amount["amount_minor"].as_f64()? / 10_f64.powi(digits))
        };
        let used = money(&spend["used"])?;
        (spend["enabled"] == true || used > 0.).then(|| Self {
            used,
            limit: money(&spend["limit"]),
            used_percent: spend["percent"].as_f64().unwrap_or_default(),
            currency: spend["used"]["currency"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        })
    }

    pub fn said(&self) -> String {
        let money = |amount: f64| match self.currency.as_str() {
            "USD" => format!("${amount:.2}"),
            currency => format!("{amount:.2} {currency}"),
        };
        match self.limit {
            Some(limit) => format!("{} of {}", money(self.used), money(limit)),
            None => money(self.used),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Limits {
    pub agent: Agent,
    pub account: Option<String>,
    pub owner: Option<String>,
    pub at_ms: u64,
    pub windows: Vec<Window>,
    pub spend: Option<Spend>,
}

impl Limits {
    pub fn used_at(&self, now_ms: u64) -> Vec<(String, f64)> {
        let spend = self.spend.iter();
        self.windows
            .iter()
            .map(|window| (window.label(), window.used_at(now_ms)))
            .chain(spend.map(|spend| ("Extra usage".to_owned(), spend.used_percent)))
            .collect()
    }
}

pub fn one_for_each_plan(found: impl IntoIterator<Item = Limits>) -> Vec<Limits> {
    let mut plans = Vec::<Limits>::new();
    for limits in found {
        let same = plans.iter_mut().find(|known| {
            known.agent == limits.agent
                && (known.account == limits.account
                    || known.owner.is_some() && known.owner == limits.owner)
        });
        match same {
            Some(known) if known.at_ms >= limits.at_ms => {}
            Some(known) => {
                *known = Limits {
                    account: known.account.take(),
                    ..limits
                };
            }
            None => plans.push(limits),
        }
    }
    plans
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
        owner: None,
        spend: None,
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

pub fn claude_in_wsl(distro: &str, home: &Path) -> Option<Limits> {
    let config = fs::read(home.join(".claude.json")).ok()?;
    read_claude(
        Some(distro.to_owned()),
        &serde_json::from_slice(&config).ok()?,
    )
}

pub fn ask_claude(distro: Option<String>, home: &Path, now_ms: u64) -> Option<Limits> {
    let args = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--no-session-persistence",
        "--strict-mcp-config",
        "--settings",
        r#"{"disableAllHooks":true}"#,
    ];
    let own = match &distro {
        Some(distro) => wsl::home_of(distro)?.1,
        None => home.to_owned(),
    };
    let args = args.map(str::to_owned).to_vec();
    let launch = launch::call(Agent::Claude, args, Some(own.clone()), home).ok()?;
    let said = answer(Path::new(&launch.program), &launch.args, home, QUESTION)?;
    let config = fs::read(own.join(".claude.json"))
        .ok()
        .and_then(|config| serde_json::from_slice::<Value>(&config).ok())
        .unwrap_or_default();
    read_usage(distro, &config, &answered(&said)?, now_ms)
}

fn answered(said: &[u8]) -> Option<Value> {
    said.split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .find(|line| line["type"] == "control_response")
        .map(|mut line| line["response"]["response"]["rate_limits"].take())
}

fn read_claude(account: Option<String>, config: &Value) -> Option<Limits> {
    let cached = &config["cachedUsageUtilization"];
    let at_ms = cached["fetchedAtMs"].as_u64()?;
    read_usage(account, config, &cached["utilization"], at_ms)
}

fn read_usage(
    account: Option<String>,
    config: &Value,
    usage: &Value,
    at_ms: u64,
) -> Option<Limits> {
    let windows = graphite_usage_limits::claude(usage);
    (!windows.is_empty()).then_some(Limits {
        agent: Agent::Claude,
        account,
        owner: config["oauthAccount"]["accountUuid"]
            .as_str()
            .map(str::to_owned),
        at_ms,
        windows,
        spend: Spend::read(&usage["spend"]),
    })
}

pub fn antigravity(home: &Path, now_ms: u64) -> Option<Limits> {
    let args = ["usage", "--output-format", "json"].map(str::to_owned);
    let program = launch::binary(Agent::Antigravity, home)?;
    let text = said(&program, &args, home)?;
    read_antigravity(&serde_json::from_slice(&text).ok()?, now_ms)
}

pub(super) fn said(program: &Path, args: &[String], folder: &Path) -> Option<Vec<u8>> {
    answer(program, args, folder, "")
}

fn answer(program: &Path, args: &[String], folder: &Path, question: &str) -> Option<Vec<u8>> {
    let (running, mut input, mut output) = process::start(program, args, folder).ok()?;
    input.write_all(question.as_bytes()).ok()?;
    drop(input);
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
    let mut windows = graphite_usage_limits::antigravity(reply);
    windows.sort_by_key(|window| window.minutes);
    (!windows.is_empty()).then_some(Limits {
        agent: Agent::Antigravity,
        account: None,
        owner: None,
        at_ms: now_ms,
        windows,
        spend: None,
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
    fn claude_answers_with_its_limits_after_what_its_hooks_say() {
        let reply = json!({"type": "control_response", "response": {"response": {"rate_limits": {
            "five_hour": {"utilization": 12, "resets_at": null},
            "spend": {"enabled": true, "percent": 25,
                "used": {"amount_minor": 1250, "currency": "USD", "exponent": 2},
                "limit": {"amount_minor": 5000, "currency": "USD", "exponent": 2}}
        }}}});
        let said = format!("{}\n{reply}\n", json!({"type": "system"}));
        let config = json!({"oauthAccount": {"accountUuid": "me"}});
        let limits = answered(said.as_bytes())
            .and_then(|usage| read_usage(None, &config, &usage, 9))
            .unwrap();
        assert_eq!((limits.at_ms, limits.owner.as_deref()), (9, Some("me")));
        assert_eq!(
            limits.used_at(0),
            [("5 hours".to_owned(), 12.), ("Extra usage".to_owned(), 25.)]
        );
        assert_eq!(limits.spend.unwrap().said(), "$12.50 of $50.00");
        let unused = json!({"enabled": false, "percent": 0, "limit": null,
            "used": {"amount_minor": 0, "currency": "USD", "exponent": 2}});
        assert_eq!(Spend::read(&unused), None);
        assert_eq!(answered(b"Not logged in"), None);
    }

    #[test]
    fn a_plan_used_in_two_places_is_shown_once_with_its_latest_numbers() {
        let limits = |account: Option<&str>, owner: Option<&str>, at_ms| Limits {
            agent: Agent::Claude,
            account: account.map(str::to_owned),
            owner: owner.map(str::to_owned),
            at_ms,
            windows: Vec::new(),
            spend: None,
        };
        let shown = |found: Vec<Limits>| {
            one_for_each_plan(found)
                .into_iter()
                .map(|limits| (limits.account, limits.at_ms))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            shown(vec![
                limits(None, Some("me"), 5),
                limits(Some("Ubuntu"), Some("me"), 9),
                limits(Some("Debian"), Some("work"), 3),
                limits(Some("Debian"), Some("work"), 2),
            ]),
            [(None, 9), (Some("Debian".to_owned()), 3)]
        );
        assert_eq!(
            shown(vec![limits(None, None, 5), limits(Some("Ubuntu"), None, 6)]),
            [(None, 5), (Some("Ubuntu".to_owned()), 6)]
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
