use crate::agents::{Agent, launch};
use crate::terminal::Launch;
use std::path::Path;

pub fn command(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude if cfg!(windows) => "irm https://claude.ai/install.ps1 | iex",
        Agent::Claude => "curl -fsSL https://claude.ai/install.sh | bash",
        Agent::Codex if cfg!(windows) => "irm https://chatgpt.com/codex/install.ps1 | iex",
        Agent::Codex => "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
        Agent::Antigravity if cfg!(windows) => {
            "irm https://antigravity.google/cli/install.ps1 | iex"
        }
        Agent::Antigravity => "curl -fsSL https://antigravity.google/cli/install.sh | bash",
    }
}

pub fn maker(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "Anthropic",
        Agent::Codex => "OpenAI",
        Agent::Antigravity => "Google",
    }
}

pub fn installer(agent: Agent, home: &Path) -> Launch {
    let (program, args): (_, &[&str]) = if cfg!(windows) {
        (
            "powershell.exe",
            &["-NoLogo", "-NoProfile", "-ExecutionPolicy", "ByPass", "-c"],
        )
    } else {
        ("bash", &["-c"])
    };
    Launch {
        program: program.to_owned(),
        args: args
            .iter()
            .chain([&command(agent)])
            .map(|&arg| arg.to_owned())
            .collect(),
        cwd: Some(home.to_owned()),
        image_paste: b"\x16",
        ..Launch::default()
    }
}

pub fn sign_in(agent: Agent, home: &Path) -> Result<Launch, String> {
    let args: &[&str] = match agent {
        Agent::Claude => &["auth", "login"],
        Agent::Codex | Agent::Antigravity => &["login"],
    };
    let args = args.iter().map(|&arg| arg.to_owned()).collect();
    launch::call(agent, args, Some(home.to_owned()), home)
}

pub fn is_signed_out(agent: Agent, home: &Path) -> bool {
    let args: &[&str] = match agent {
        Agent::Claude => &["auth", "status"],
        Agent::Codex => &["login", "status"],
        Agent::Antigravity => &["login", "--status"],
    };
    let args = args.iter().map(|&arg| arg.to_owned()).collect();
    launch::run(agent, args, None, home).is_ok_and(|(status, _)| status.code() == Some(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_runs_is_the_command_that_was_shown() {
        let home = Path::new("home");
        for agent in Agent::ALL {
            let launch = installer(agent, home);
            assert_eq!(launch.args.last().unwrap(), command(agent));
            assert_eq!(launch.cwd.as_deref(), Some(home));
            assert!(command(agent).contains("https://"));
        }
    }
}
