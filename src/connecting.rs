use crate::agents::{self, accounts as folders};
use crate::{files, setup};
use beacon_cli::doctor::{self, HooksState, HooksStatus};
use beacon_cli::integrations::Integration;
use beacon_cli::settings::HELPER_FILE_NAME;
use beacon_cli::{accounts, installer};
use beacon_core::Provider;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub enum Who {
    Claude(String),
    Other(Provider),
}

impl Who {
    pub fn agent(&self) -> Option<agents::Agent> {
        match self {
            Self::Claude(_) => Some(agents::Agent::Claude),
            Self::Other(Provider::Codex) => Some(agents::Agent::Codex),
            Self::Other(Provider::Antigravity) => Some(agents::Agent::Antigravity),
            Self::Other(_) => None,
        }
    }

    pub fn key(&self) -> String {
        match self {
            Self::Claude(account) => format!("claude:{account}"),
            Self::Other(provider) => provider.key().to_owned(),
        }
    }

    pub fn change(&self, connect: bool, apply: bool, home: &Path) -> Result<String, String> {
        match self {
            Self::Claude(account) => {
                let paths = accounts::claude_paths(None, Some(account))?;
                if connect {
                    installer::install(&paths, apply)
                } else {
                    installer::uninstall(&paths, apply)
                }
            }
            Self::Other(provider) => {
                let mut report = Integration::resolve(*provider)?.change(connect, apply)?;
                if *provider == Provider::Codex && connect {
                    if apply {
                        trust(home).map_err(|problem| {
                            format!("Connected, but Codex doesn't trust the hooks yet: {problem}")
                        })?;
                    } else {
                        let config = folders::codex_home(home).join("config.toml");
                        report.push_str(&format!(
                            "Settings: {}\nCodex is told to trust these hooks.\n",
                            config.display()
                        ));
                    }
                }
                Ok(report)
            }
        }
    }
}

fn trust(home: &Path) -> Result<(), String> {
    let beacon = beacon_core::home_dir().ok_or("Beacon has no folder")?;
    let own = beacon.join("bin").join(Provider::Codex.key());
    setup::trust_in_codex(home, &own.join(HELPER_FILE_NAME))
}

fn names_as_trusted(config: &str, hooks: &Path) -> bool {
    let plain = |text: &str| text.replace(r"\\", r"\").to_lowercase();
    plain(config).contains(&format!("{}:", plain(&hooks.to_string_lossy())))
}

pub struct Agent {
    pub who: Who,
    pub name: String,
    pub status: HooksStatus,
    pub is_trusted: bool,
    pub added: Option<PathBuf>,
}

impl Agent {
    pub fn turns_hooks_off(&self) -> bool {
        self.status
            .problems
            .iter()
            .any(|problem| problem.starts_with("disableAllHooks"))
    }

    pub fn can_connect(&self) -> bool {
        match self.status.state {
            HooksState::Installed => !self.is_trusted,
            _ => !self.turns_hooks_off(),
        }
    }
}

pub fn agents(beacon: &Path, home: &Path) -> Vec<Agent> {
    let claude = accounts::views(beacon_core::accounts::list(beacon))
        .into_iter()
        .filter(|view| view.shared_with.is_none())
        .filter_map(|view| {
            let name = view.account.name;
            let folder = view.account.custom.then_some(view.account.config_dir);
            let paths = accounts::claude_paths(None, Some(&name)).ok()?;
            Some(Agent {
                name: if name.eq_ignore_ascii_case("default") {
                    "Claude Code".to_owned()
                } else {
                    format!("Claude Code, {name}")
                },
                status: doctor::hooks_status(&paths),
                is_trusted: true,
                added: folder,
                who: Who::Claude(name),
            })
        });
    let others = [
        (Provider::Codex, "Codex"),
        (Provider::Antigravity, "Antigravity"),
        (Provider::Copilot, "GitHub Copilot"),
    ]
    .into_iter()
    .filter_map(|(provider, name)| {
        let status = Integration::resolve(provider).ok()?.status();
        let config = folders::codex_home(home).join("config.toml");
        Some(Agent {
            who: Who::Other(provider),
            name: name.to_owned(),
            is_trusted: provider != Provider::Codex
                || fs::read_to_string(config)
                    .is_ok_and(|config| names_as_trusted(&config, &status.settings_path)),
            status,
            added: None,
        })
    });
    claude.chain(others).collect()
}

pub fn plan_text(report: &str) -> String {
    report
        .lines()
        .filter(|line| !line.starts_with("Nothing was changed."))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn files_changed(agent: &Agent) -> String {
    let file = files::name(&agent.status.settings_path);
    if agent.who == Who::Other(Provider::Codex) {
        format!("{file} and config.toml")
    } else {
        file
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(state: HooksState, problem: Option<&str>, is_trusted: bool) -> Agent {
        Agent {
            who: Who::Other(Provider::Codex),
            name: "Codex".to_owned(),
            status: HooksStatus {
                state,
                settings_path: PathBuf::from("hooks.json"),
                problems: problem.map(str::to_owned).into_iter().collect(),
                warnings: Vec::new(),
            },
            is_trusted,
            added: None,
        }
    }

    #[test]
    fn only_what_one_click_can_connect_is_offered() {
        let can = |state, problem, trusted| agent(state, problem, trusted).can_connect();
        assert!(can(HooksState::NotInstalled, None, true));
        assert!(can(HooksState::Installed, None, false));
        assert!(!can(HooksState::Installed, None, true));
        assert!(can(HooksState::NeedsRepair, Some("out of date"), true));
        for state in [HooksState::NotInstalled, HooksState::NeedsRepair] {
            assert!(!can(state, Some("disableAllHooks is on"), true));
        }
    }

    #[test]
    fn codex_trusts_the_hooks_of_a_file_its_config_names() {
        let hooks = Path::new(r"C:\Users\Me\.codex\hooks.json");
        let literal = r"[hooks.state.'C:\Users\me\.codex\hooks.json:stop:0:0']";
        let escaped = r#"[hooks.state."C:\\Users\\Me\\.codex\\hooks.json:stop:0:0"]"#;
        assert!(names_as_trusted(literal, hooks));
        assert!(names_as_trusted(escaped, hooks));
        assert!(!names_as_trusted("[hooks.state]", hooks));
    }
}
