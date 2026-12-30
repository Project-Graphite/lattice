use super::{Agent, accounts, launch, limits, text};
use crate::git;
use crate::settings::Settings;
use crate::wsl;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::Path;

const ENTRY_INDENT: usize = 6;
const SHORT: [(&str, &str); 4] = [
    ("-m", "--model"),
    ("-s", "--sandbox"),
    ("-a", "--ask-for-approval"),
    ("--yolo", "--dangerously-bypass-approvals-and-sandbox"),
];
const UNCHECKED: [&str; 4] = [
    "--dangerously-skip-permissions",
    "--dangerously-bypass-approvals-and-sandbox",
    "bypassPermissions",
    "danger-full-access",
];

const SETS_MORE: [&str; 6] = [
    "-c",
    "--config",
    "-p",
    "--profile",
    "--settings",
    "--full-auto",
];

const CODEX_KEYS: [&str; 5] = [
    "model",
    "model_reasoning_effort",
    "model_reasoning_summary",
    "model_verbosity",
    "service_tier",
];
const NARROWED_KEYS: [&str; 4] = [
    "approval_policy",
    "default_permissions",
    "sandbox_mode",
    "sandbox_workspace_write",
];

pub struct Mode {
    pub key: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    flags: &'static [(&'static str, &'static str)],
}

const CLAUDE: [Mode; 6] = [
    Mode {
        key: "manual",
        name: "Ask first",
        about: "Asks before it edits a file or runs a command",
        flags: &[("--permission-mode", "manual")],
    },
    Mode {
        key: "acceptEdits",
        name: "Accept edits",
        about: "Edits files without asking. Asks before running commands",
        flags: &[("--permission-mode", "acceptEdits")],
    },
    Mode {
        key: "plan",
        name: "Plan",
        about: "Plans changes and waits for approval before making them",
        flags: &[("--permission-mode", "plan")],
    },
    Mode {
        key: "auto",
        name: "Auto",
        about: "Automatically checks each action for safety without asking you",
        flags: &[("--permission-mode", "auto")],
    },
    Mode {
        key: "dontAsk",
        name: "Never ask",
        about: "Blocks actions your rules don't explicitly allow",
        flags: &[("--permission-mode", "dontAsk")],
    },
    Mode {
        key: "skip",
        name: "Skip all checks",
        about: "Runs every edit and command without asking",
        flags: &[("--dangerously-skip-permissions", "")],
    },
];

const CODEX: [Mode; 4] = [
    Mode {
        key: "read-only",
        name: "Read only",
        about: "Reads files and asks before making changes",
        flags: &[
            ("--sandbox", "read-only"),
            ("--ask-for-approval", "on-request"),
        ],
    },
    Mode {
        key: "workspace-write",
        name: "Edit this folder",
        about: "Edits files and runs commands here. Asks before going beyond this folder",
        flags: &[
            ("--sandbox", "workspace-write"),
            ("--ask-for-approval", "on-request"),
        ],
    },
    Mode {
        key: "approve-for-me",
        name: "Auto",
        about: "Edits this folder. Requests for wider access are reviewed automatically",
        flags: &[("--approve-for-me", "")],
    },
    Mode {
        key: "skip",
        name: "Skip all checks",
        about: "Runs every command without asking and without a sandbox",
        flags: &[("--dangerously-bypass-approvals-and-sandbox", "")],
    },
];

const ANTIGRAVITY: [Mode; 5] = [
    Mode {
        key: "default",
        name: "Ask first",
        about: "Asks before it edits a file or runs a command",
        flags: &[("--mode", "default")],
    },
    Mode {
        key: "accept-edits",
        name: "Accept edits",
        about: "Edits files without asking",
        flags: &[("--mode", "accept-edits")],
    },
    Mode {
        key: "plan",
        name: "Plan",
        about: "Plans changes and waits for approval before making them",
        flags: &[("--mode", "plan")],
    },
    Mode {
        key: "auto",
        name: "Auto",
        about: "Automatically checks each command for safety without asking you",
        flags: &[("--mode", "auto")],
    },
    Mode {
        key: "skip",
        name: "Skip all checks",
        about: "Runs every tool without asking",
        flags: &[("--dangerously-skip-permissions", "")],
    },
];

pub fn modes(agent: Agent) -> &'static [Mode] {
    match agent {
        Agent::Claude => &CLAUDE,
        Agent::Codex => &CODEX,
        Agent::Antigravity => &ANTIGRAVITY,
    }
}

pub fn mode_of(agent: Agent, args: &[String]) -> Option<String> {
    let is_given = |(flag, value): &(&str, &str)| {
        args.iter().enumerate().any(|(at, arg)| {
            let (name, joined) = match arg.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (arg.as_str(), None),
            };
            let given = joined.or_else(|| args.get(at + 1).map(String::as_str));
            long(name) == *flag && (value.is_empty() || given == Some(*value))
        })
    };
    let mut modes = modes(agent).iter().rev();
    let mode = modes.find(|mode| mode.flags.iter().all(is_given))?;
    Some(mode.key.to_owned())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Reach {
    Plans,
    Asks,
    Edits,
    Decides,
    Everything,
}

fn reach(mode: &str) -> Option<Reach> {
    Some(match mode {
        "plan" => Reach::Plans,
        "manual" | "default" | "dontAsk" | "read-only" => Reach::Asks,
        "acceptEdits" | "accept-edits" | "workspace-write" => Reach::Edits,
        "auto" | "approve-for-me" => Reach::Decides,
        "skip" => Reach::Everything,
        _ => return None,
    })
}

fn own_reach(agent: Agent, folder: &Path, home: &Path) -> Option<Reach> {
    let read = |file: &Path| fs::read_to_string(file).ok();
    let root = git::place(folder).unwrap_or_else(|| folder.to_owned());
    let near = folder.ancestors().take_while(|at| at.starts_with(&root));
    match agent {
        Agent::Claude => near
            .flat_map(|at| {
                let at = at.join(".claude");
                [at.join("settings.json"), at.join("settings.local.json")]
            })
            .chain([accounts::claude_home(home).join("settings.json")])
            .filter_map(|file| serde_json::from_str::<Value>(&read(&file)?).ok())
            .filter_map(|said| Some(reach(said["permissions"]["defaultMode"].as_str()?)))
            .try_fold(Reach::Asks, |most, own| Some(most.max(own?))),
        Agent::Codex => {
            let near = near.map(|at| at.join(".codex"));
            let said = near.chain([accounts::codex_home(home)]);
            let said = said.filter_map(|at| read(&at.join("config.toml")));
            let said = said.collect::<String>();
            let says = |word: &str| said.contains(word);
            if ["danger", "profile", "permissions"].into_iter().any(says) {
                None
            } else if says("approval") {
                Some(Reach::Decides)
            } else {
                Some(Reach::Edits)
            }
        }
        Agent::Antigravity => None,
    }
}

fn narrowed(agent: Agent) -> &'static [&'static str] {
    match agent {
        Agent::Claude => &[
            "--add-dir",
            "--agent",
            "--agents",
            "--allow-dangerously-skip-permissions",
            "--disallowed-tools",
            "--disallowedTools",
            "--ide",
            "--verbose",
        ],
        Agent::Codex => &[
            "--add-dir",
            "--no-alt-screen",
            "--no-daemon",
            "--strict-config",
        ],
        Agent::Antigravity => &["--sandbox"],
    }
}

fn gives_more(agent: Agent, args: &[String]) -> Result<bool, String> {
    let mut gives_more = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let (name, joined) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(name, value)| (name, Some(value)));
        let name = long(name);
        if agent == Agent::Codex && matches!(name, "-c" | "--config") {
            let set = joined.or_else(|| args.next().map(String::as_str));
            let key = set.unwrap_or_default().split('=').next();
            let key = key.unwrap_or_default().trim();
            if CODEX_KEYS.contains(&key) {
                continue;
            }
            if !NARROWED_KEYS.contains(&key.split('.').next().unwrap_or(key)) {
                return Err(format!("{name} {key}"));
            }
        } else if !name.starts_with('-')
            || ["--model", "--effort"].contains(&name)
            || sets_mode(agent, name)
        {
            continue;
        } else if !narrowed(agent).contains(&name) {
            return Err(name.to_owned());
        }
        gives_more = true;
    }
    Ok(gives_more)
}

fn sets_mode(agent: Agent, name: &str) -> bool {
    let mut flags = modes(agent).iter().flat_map(|mode| mode.flags);
    flags.any(|(flag, _)| *flag == name)
}

fn usual_reach(agent: Agent, args: &[String], folder: &Path, home: &Path) -> Reach {
    let sets_it = |arg: &String| {
        let name = long(arg.split('=').next().unwrap_or(arg));
        SETS_MORE.contains(&name) || sets_mode(agent, name)
    };
    let usual = match mode_of(agent, args) {
        Some(mode) => reach(&mode),
        None if args.iter().any(sets_it) || wsl::split(folder).is_some() => None,
        None => own_reach(agent, folder, home),
    };
    usual.unwrap_or(Reach::Everything)
}

pub struct Caller<'a> {
    pub agent: Option<Agent>,
    pub mode: Option<&'a str>,
    pub is_inside: bool,
}

impl Caller<'_> {
    pub fn holds(
        &self,
        agent: Agent,
        args: &[String],
        folder: &Path,
        home: &Path,
    ) -> Result<Option<&'static str>, String> {
        let may = self.mode.and_then(reach).unwrap_or(Reach::Asks);
        if may == Reach::Everything {
            return Ok(None);
        }
        let lowest = match agent {
            Agent::Codex => "read-only",
            _ if may == Reach::Plans => "plan",
            Agent::Claude => "manual",
            Agent::Antigravity => "default",
        };
        let gives_more = self.agent != Some(agent)
            && gives_more(agent, args).map_err(|arg| {
                format!(
                    "{} cannot be started from here. Lattice's settings start it with {arg}, which may let it do more than you, and {} does not take that away",
                    agent.name(),
                    mode_name(agent, lowest).unwrap_or(lowest)
                )
            })?;
        let is_free =
            self.is_inside && !gives_more && usual_reach(agent, args, folder, home) <= may;
        Ok((!is_free).then_some(lowest))
    }
}

fn mode(agent: Agent, key: &str) -> Option<&'static Mode> {
    modes(agent).iter().find(|mode| mode.key == key)
}

pub fn mode_name(agent: Agent, key: &str) -> Option<&'static str> {
    Some(mode(agent, key)?.name)
}

fn is_unchecked(arg: &str) -> bool {
    UNCHECKED.contains(&long(arg.rsplit('=').next().unwrap_or(arg)))
}

fn long(flag: &str) -> &str {
    SHORT
        .iter()
        .find(|(short, _)| *short == flag)
        .map_or(flag, |(_, long)| long)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    Model,
    Permissions,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub key: String,
    pub name: String,
    pub about: String,
    pub unchecked: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Picks {
    pub model: Option<String>,
    pub permissions: Option<String>,
}

impl Picks {
    fn mode(&self, agent: Agent) -> Option<&'static Mode> {
        mode(agent, self.permissions.as_deref()?)
    }

    pub fn shown(&self, agent: Agent, own: &[String]) -> (String, bool) {
        match self.mode(agent) {
            Some(mode) => (
                mode.name.to_owned(),
                mode.flags.iter().any(|(flag, _)| is_unchecked(flag)),
            ),
            None if own.iter().any(|arg| is_unchecked(arg)) => {
                ("Default, skips all checks".to_owned(), true)
            }
            None => ("Default".to_owned(), false),
        }
    }

    pub fn kept(&self, agent: Agent) -> Self {
        Self {
            model: self.model.clone(),
            permissions: self
                .permissions
                .clone()
                .filter(|_| !self.shown(agent, &[]).1),
        }
    }

    pub fn over(&self, agent: Agent, own: &[String]) -> Vec<String> {
        let mut replaced = Vec::new();
        let mut added = Vec::new();
        if let Some(model) = &self.model {
            replaced.push(("--model", true));
            added.extend(["--model", model]);
        }
        if self.permissions.is_some() {
            replaced.extend(
                modes(agent)
                    .iter()
                    .flat_map(|mode| mode.flags)
                    .map(|(flag, value)| (*flag, !value.is_empty())),
            );
        }
        if let Some(mode) = self.mode(agent) {
            added.extend(
                mode.flags
                    .iter()
                    .flat_map(|(flag, value)| [*flag, *value])
                    .filter(|arg| !arg.is_empty()),
            );
        }
        let mut args = Vec::new();
        let mut own = own.iter();
        while let Some(arg) = own.next() {
            let (flag, joined) = arg
                .split_once('=')
                .map_or((arg.as_str(), false), |(flag, _)| (flag, true));
            match replaced.iter().find(|(known, _)| *known == long(flag)) {
                Some((_, true)) if !joined => drop(own.next()),
                Some(_) => {}
                None => args.push(arg.clone()),
            }
        }
        args.extend(added.into_iter().map(str::to_owned));
        args
    }

    pub fn settings(&self, agent: Agent, settings: &Settings) -> Settings {
        let mut settings = settings.clone();
        let own = settings
            .agent_args
            .entry(agent.key().to_owned())
            .or_default();
        *own = self.over(agent, own);
        settings
    }
}

fn section<'a>(help: &'a str, flag: &str) -> Option<&'a str> {
    let named = |line: &'a str| {
        let entry = line.trim_start();
        (line.len() - entry.len() <= ENTRY_INDENT).then(|| {
            entry
                .split(|letter: char| letter.is_whitespace() || letter == ',')
                .filter(|word| !word.is_empty())
                .take_while(|word| word.starts_with('-') && word.len() > 1)
                .collect::<Vec<_>>()
        })
    };
    let mut start = None;
    let mut at = 0;
    for line in help.split_inclusive('\n') {
        let names = named(line).unwrap_or_default();
        match start {
            None if names.contains(&flag) => start = Some(at),
            Some(start) if !names.is_empty() => return Some(&help[start..at]),
            _ => {}
        }
        at += line.len();
    }
    start.map(|start| &help[start..])
}

fn permissions(agent: Agent, help: &str) -> Vec<Choice> {
    let known = |(flag, value): &(&str, &str)| {
        section(help, flag).is_some_and(|text| {
            value.is_empty()
                || text
                    .split(|letter: char| !letter.is_alphanumeric() && letter != '-')
                    .any(|word| word == *value)
        })
    };
    modes(agent)
        .iter()
        .filter(|mode| mode.flags.iter().all(known))
        .map(|mode| Choice {
            key: mode.key.to_owned(),
            name: mode.name.to_owned(),
            about: mode.about.to_owned(),
            unchecked: mode.flags.iter().any(|(flag, _)| is_unchecked(flag)),
        })
        .collect()
}

fn models(agent: Agent, said: &str) -> Vec<Choice> {
    let model = |key: &str, name: &str, about: &str| Choice {
        key: key.to_owned(),
        name: name.to_owned(),
        about: about.to_owned(),
        unchecked: false,
    };
    match agent {
        Agent::Claude => {
            let quoted = Regex::new("'([a-z0-9.-]+)'").expect("the pattern is right");
            quoted
                .captures_iter(section(said, "--model").unwrap_or_default())
                .map(|found| {
                    let name = found[1][..1].to_uppercase() + &found[1][1..];
                    model(&found[1], &name, "Latest")
                })
                .collect()
        }
        Agent::Codex => serde_json::from_str::<Value>(said)
            .ok()
            .and_then(|catalogue| catalogue["models"].as_array().cloned())
            .into_iter()
            .flatten()
            .filter(|known| known["visibility"] == "list")
            .filter_map(|known| {
                let key = known["slug"].as_str()?;
                Some(model(
                    key,
                    known["display_name"].as_str().unwrap_or(key),
                    text::of(&known["description"]),
                ))
            })
            .collect(),
        Agent::Antigravity => said
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .map(|(key, name)| model(key, name.trim(), key))
            .collect(),
    }
}

pub fn offered(
    agent: Agent,
    what: What,
    folder: &Path,
    home: &Path,
) -> Result<Vec<Choice>, String> {
    let owned = |args: &[&str]| args.iter().map(|&arg| arg.to_owned()).collect();
    let cwd = Some(folder.to_owned());
    let choices = match (what, agent) {
        (What::Model, Agent::Codex | Agent::Antigravity) => {
            let args = owned(match agent {
                Agent::Codex => &["debug", "models"],
                _ => &["models"],
            });
            let launch = launch::call(agent, args, cwd, home)?;
            let said = limits::said(Path::new(&launch.program), &launch.args, home);
            models(agent, &String::from_utf8_lossy(&said.unwrap_or_default()))
        }
        _ => {
            let (_, help) = launch::run(agent, owned(&["--help"]), cwd, home)?;
            match what {
                What::Model => models(agent, &help),
                What::Permissions => permissions(agent, &help),
            }
        }
    };
    if choices.is_empty() {
        return Err(format!("Couldn't load options from {}", agent.name()));
    }
    Ok(choices)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const CLAUDE_HELP: &str = "Options:
  --dangerously-skip-permissions        Bypass all permission checks.
  --model <model>                       Model for the current session. Use an
                                        alias for the latest model (e.g.
                                        'fable', 'opus', or 'sonnet') or a
                                        model's full name.
  -n, --name <name>                     Set a 'display' name for this session
  --permission-mode <mode>              Permission mode to use for the session
                                        (choices: \"acceptEdits\", \"auto\",
                                        \"bypassPermissions\", \"plan\")
  --permission-prompts <target>         Who answers, \"manual\" or not
";

    const CODEX_HELP: &str = "Options:
  -m, --model <MODEL>
          Model the agent should use

  -s, --sandbox <SANDBOX_MODE>
          Select the sandbox policy

          [possible values: read-only, workspace-write, danger-full-access]

  -a, --ask-for-approval <APPROVAL_POLICY>
          Possible values:
          - on-request: The model decides when to ask
          - never:      Never ask

      --dangerously-bypass-approvals-and-sandbox
          Skip all confirmation prompts
";

    fn keys(choices: &[Choice]) -> Vec<&str> {
        choices.iter().map(|choice| choice.key.as_str()).collect()
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|&arg| arg.to_owned()).collect()
    }

    fn picks(model: Option<&str>, permissions: Option<&str>) -> Picks {
        Picks {
            model: model.map(str::to_owned),
            permissions: permissions.map(str::to_owned),
        }
    }

    #[test]
    fn only_what_the_installed_program_names_is_offered() {
        let claude = permissions(Agent::Claude, CLAUDE_HELP);
        assert_eq!(keys(&claude), ["acceptEdits", "plan", "auto", "skip"]);
        let codex = permissions(Agent::Codex, CODEX_HELP);
        assert_eq!(keys(&codex), ["read-only", "workspace-write", "skip"]);
        for choices in [&claude, &codex] {
            let unchecked = choices.iter().filter(|choice| choice.unchecked);
            assert_eq!(
                unchecked.map(|choice| &choice.key).collect::<Vec<_>>(),
                ["skip"]
            );
        }
        let antigravity = "  --mode      Set the mode (accept-edits, plan)\n  --model     Model";
        assert_eq!(
            keys(&permissions(Agent::Antigravity, antigravity)),
            ["accept-edits", "plan"]
        );
        assert_eq!(permissions(Agent::Claude, "").len(), 0);
    }

    #[test]
    fn models_come_from_each_agents_own_list() {
        assert_eq!(
            keys(&models(Agent::Claude, CLAUDE_HELP)),
            ["fable", "opus", "sonnet"]
        );
        let catalogue = json!({ "models": [
            { "slug": "gpt-6.3-astra", "display_name": "GPT-6.3-Astra", "visibility": "list" },
            { "slug": "codex-auto-review", "visibility": "hide" },
        ] });
        let codex = models(Agent::Codex, &catalogue.to_string());
        assert_eq!(
            (keys(&codex), codex[0].name.as_str()),
            (vec!["gpt-6.3-astra"], "GPT-6.3-Astra")
        );
        let said = "Fetching available models...\ngemini-4-neon-high\tGemini Neon (High)\r\n";
        let antigravity = models(Agent::Antigravity, said);
        assert_eq!(antigravity[0].key, "gemini-4-neon-high");
        assert_eq!(antigravity[0].name, "Gemini Neon (High)");
        assert_eq!(models(Agent::Codex, "not signed in").len(), 0);
    }

    #[test]
    fn a_pick_replaces_the_same_option_in_the_settings() {
        let own = args(&[
            "--verbose",
            "--model",
            "opus",
            "--dangerously-skip-permissions",
        ]);
        assert_eq!(picks(None, None).over(Agent::Claude, &own), own);
        assert_eq!(
            picks(Some("sonnet"), None).over(Agent::Claude, &own),
            [
                "--verbose",
                "--dangerously-skip-permissions",
                "--model",
                "sonnet"
            ]
        );
        assert_eq!(
            picks(None, Some("plan")).over(Agent::Claude, &own),
            ["--verbose", "--model", "opus", "--permission-mode", "plan"]
        );
        let own = args(&[
            "-m",
            "gpt-6-sol",
            "--sandbox=danger-full-access",
            "-a",
            "never",
            "--search",
        ]);
        assert_eq!(
            picks(Some("gpt-6.3-astra"), Some("read-only")).over(Agent::Codex, &own),
            [
                "--search",
                "--model",
                "gpt-6.3-astra",
                "--sandbox",
                "read-only",
                "--ask-for-approval",
                "on-request"
            ]
        );
        assert_eq!(
            picks(None, Some("skip")).over(Agent::Codex, &args(&["--yolo"])),
            ["--dangerously-bypass-approvals-and-sandbox"]
        );
        let of_its_own = picks(None, Some("custom")).over(Agent::Codex, &own);
        assert_eq!(of_its_own, ["-m", "gpt-6-sol", "--search"]);
    }

    #[test]
    fn a_mode_is_known_from_what_a_terminal_was_started_with() {
        let mode = |agent, given: &[&str]| mode_of(agent, &args(given));
        assert_eq!(
            mode(
                Agent::Codex,
                &[
                    "resume",
                    "a",
                    "-s",
                    "read-only",
                    "--ask-for-approval=on-request"
                ]
            ),
            Some("read-only".to_owned())
        );
        assert_eq!(mode(Agent::Codex, &["-s", "read-only"]), None);
        assert_eq!(mode(Agent::Codex, &["--yolo"]), Some("skip".to_owned()));
        assert_eq!(
            mode(
                Agent::Antigravity,
                &["--mode", "plan", "--dangerously-skip-permissions"]
            ),
            Some("skip".to_owned())
        );
        assert_eq!(mode(Agent::Antigravity, &["--model", "plan"]), None);
    }

    #[test]
    fn skipping_the_checks_is_always_marked_and_never_kept() {
        let skip = picks(Some("opus"), Some("skip"));
        for agent in Agent::ALL {
            assert_eq!(skip.shown(agent, &[]), ("Skip all checks".to_owned(), true));
            assert_eq!(skip.kept(agent), picks(Some("opus"), None));
        }
        let plan = picks(None, Some("plan"));
        assert_eq!(plan.kept(Agent::Claude), plan);
        let none = Picks::default();
        assert!(!none.shown(Agent::Claude, &args(&["--verbose"])).1);
        for (agent, own) in [
            (Agent::Claude, "--permission-mode=bypassPermissions"),
            (Agent::Claude, "bypassPermissions"),
            (Agent::Codex, "--yolo"),
            (Agent::Antigravity, "--dangerously-skip-permissions"),
        ] {
            assert!(none.shown(agent, &args(&[own])).1, "{own}");
            assert!(!plan.shown(Agent::Claude, &args(&[own])).1);
        }
    }

    #[test]
    fn nobody_starts_a_session_that_may_do_more_than_they_may() {
        let home = std::env::temp_dir().join(format!("lattice-held-{}", std::process::id()));
        let folder = home.join("gate");
        for at in [
            home.join(".claude"),
            home.join(".codex"),
            folder.join(".claude"),
        ] {
            fs::create_dir_all(at).unwrap();
        }
        let own = [
            (".claude/settings.json", ""),
            (
                ".claude/settings.json",
                r#"{"permissions":{"defaultMode":"bypassPermissions"}}"#,
            ),
            (
                ".claude/settings.json",
                r#"{"permissions":{"defaultMode":"plan"}}"#,
            ),
            (
                "gate/.claude/settings.json",
                r#"{"permissions":{"defaultMode":"acceptEdits"}}"#,
            ),
            (".codex/config.toml", "sandbox_mode = 'danger-full-access'"),
            (".codex/config.toml", "approval_policy = \"never\""),
        ];
        let most = |agent, file: &str, said: &str| match (agent, file, said) {
            (Agent::Claude, ".claude/settings.json", said) if said.contains("bypass") => {
                Reach::Everything
            }
            (Agent::Claude, "gate/.claude/settings.json", _) => Reach::Edits,
            (Agent::Codex, ".codex/config.toml", said) if said.contains("danger") => {
                Reach::Everything
            }
            (Agent::Codex, ".codex/config.toml", _) => Reach::Decides,
            (Agent::Codex, ..) => Reach::Edits,
            _ => Reach::Asks,
        };
        let callers = Agent::ALL.into_iter().flat_map(|agent| {
            let known = modes(agent).iter().map(|mode| Some(mode.key));
            known
                .chain([None, Some("custom")])
                .flat_map(move |mode| [true, false].map(|is_inside| (mode, agent, is_inside)))
        });
        let callers = callers.collect::<Vec<_>>();
        for (file, said) in own {
            fs::write(home.join(file), said).unwrap();
            for agent in Agent::ALL {
                let given = modes(agent).iter().map(|mode| {
                    let flags = mode.flags.iter().flat_map(|(flag, value)| [*flag, *value]);
                    let flags = flags.filter(|arg| !arg.is_empty()).map(str::to_owned);
                    (flags.collect::<Vec<_>>(), reach(mode.key).unwrap())
                });
                let odd = match agent {
                    Agent::Claude => ["--permission-mode=bypassPermissions", "--settings=gate"],
                    Agent::Codex => ["--sandbox=danger-full-access", "--config=gate"],
                    Agent::Antigravity => ["--mode=gate", "--mode"],
                };
                let odd = odd.map(|arg| (vec![arg.to_owned()], Reach::Everything));
                let given = given
                    .chain(odd)
                    .chain([(Vec::new(), most(agent, file, said))]);
                for (args, usual) in given {
                    for &(mode, own, is_inside) in &callers {
                        let may = mode.and_then(reach).unwrap_or(Reach::Asks);
                        let least = if agent == Agent::Codex {
                            Reach::Asks
                        } else {
                            Reach::Plans
                        };
                        let caller = Caller {
                            agent: Some(own),
                            mode,
                            is_inside,
                        };
                        let about = format!(
                            "{own:?} {mode:?} {is_inside} {agent:?} {args:?} {file} {said}"
                        );
                        let Ok(held) = caller.holds(agent, &args, &folder, &home) else {
                            assert!(own != agent && may < Reach::Everything, "{about}");
                            continue;
                        };
                        let gets = held.map_or(usual, |mode| reach(mode).unwrap());
                        assert!(gets <= may.max(least), "{about}");
                        let is_needed = !is_inside || usual > may || agent == Agent::Antigravity;
                        assert!(held.is_none() || is_needed, "{about}");
                        assert!(
                            is_inside || held.is_some() || may == Reach::Everything,
                            "{about}"
                        );
                        assert!(may < Reach::Everything || held.is_none(), "{about}");
                    }
                }
            }
            fs::remove_file(home.join(file)).unwrap();
        }
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn what_another_agent_is_given_never_goes_past_the_one_that_asks() {
        let folder = std::env::temp_dir();
        let home = folder.join("lattice-no-home");
        let held = |own: Agent, agent: Agent, mode: &str, given: &[&str]| {
            let caller = Caller {
                agent: Some(own),
                mode: Some(mode),
                is_inside: true,
            };
            caller.holds(agent, &args(given), &folder, &home)
        };
        for (agent, usual, more) in [
            (
                Agent::Claude,
                &["--permission-mode", "acceptEdits"][..],
                &[
                    (&["--model", "plum", "--effort=high"][..], Some(false)),
                    (&["--add-dir", "../shed", "../barn"], Some(true)),
                    (&["--add-dir=../shed"], Some(true)),
                    (&["--verbose"], Some(true)),
                    (&["--allowedTools", "Bash"], None),
                    (&["--allowed-tools=Bash"], None),
                    (&["--settings", "{}"], None),
                    (&["--mcp-config", "gate.json"], None),
                    (&["--plum"], None),
                ][..],
            ),
            (
                Agent::Codex,
                &["-s", "workspace-write", "-a", "on-request"],
                &[
                    (
                        &["-m", "plum", "-c", "model_reasoning_effort=high"],
                        Some(false),
                    ),
                    (&["--add-dir", "../shed"], Some(true)),
                    (&["-c", "sandbox_mode=danger-full-access"], Some(true)),
                    (
                        &["--config=sandbox_workspace_write.writable_roots=['/']"],
                        Some(true),
                    ),
                    (&["-c", "approvals_reviewer=auto_review"], None),
                    (&["-c", "mcp_servers.gate.command=plum"], None),
                    (&["-csandbox_mode=danger-full-access"], None),
                    (&["-c"], None),
                    (&["-p", "gate"], None),
                    (&["--cd", "../shed"], None),
                    (&["--search"], None),
                ],
            ),
            (
                Agent::Antigravity,
                &["--mode", "accept-edits"],
                &[
                    (&["--model=plum"], Some(false)),
                    (&["--sandbox"], Some(true)),
                    (&["--add-dir", "../shed"], None),
                    (&["-c"], None),
                ],
            ),
        ] {
            for (given, expected) in more {
                let all = [usual, given].concat();
                for own in Agent::ALL {
                    let about = format!("{own:?} {agent:?} {given:?}");
                    let is_held = held(own, agent, "acceptEdits", &all).map(|held| held.is_some());
                    if own == agent {
                        assert_eq!(is_held, Ok(false), "{about}");
                    } else {
                        assert_eq!(is_held.ok(), *expected, "{about}");
                    }
                    assert_eq!(held(own, agent, "skip", &all), Ok(None), "{about}");
                }
            }
        }
        let refused = held(
            Agent::Codex,
            Agent::Claude,
            "read-only",
            &["--allowedTools=Bash(oil)"],
        );
        let refused = refused.unwrap_err();
        assert!(
            refused.contains("--allowedTools,") && refused.contains("Ask first"),
            "{refused}"
        );
    }
}
