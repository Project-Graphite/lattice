use crate::agents::{Agent, launch};
use crate::lsp::process::start_tree;
use crate::terminal::Launch;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SignIn {
    In,
    Out,
    Silent,
}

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

pub fn look(agent: Agent, program: &Path, home: &Path) -> SignIn {
    let mut command = Command::new(program);
    command.current_dir(home).args(match agent {
        Agent::Claude => ["auth", "status"],
        Agent::Codex => ["login", "status"],
        Agent::Antigravity => ["login", "--status"],
    });
    answer(&mut command, PATIENCE)
}

fn answer(command: &mut Command, patience: Duration) -> SignIn {
    let quiet = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let Ok((mut child, tree)) = start_tree(quiet) else {
        return SignIn::Silent;
    };
    let (ends, ended) = channel();
    thread::spawn(move || ends.send(child.wait()));
    match ended.recv_timeout(patience) {
        Err(_) => {
            tree.end();
            SignIn::Silent
        }
        Ok(Ok(status)) if status.code() == Some(1) => SignIn::Out,
        Ok(_) => SignIn::In,
    }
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

    fn shell(line: &str) -> Command {
        let (program, flag) = if cfg!(windows) {
            ("cmd.exe", "/c")
        } else {
            ("sh", "-c")
        };
        let mut command = Command::new(program);
        command.args([flag, line]);
        command
    }

    #[test]
    fn an_agent_says_whether_it_is_signed_in() {
        for (line, wanted) in [
            ("exit 0", SignIn::In),
            ("exit 1", SignIn::Out),
            ("exit 2", SignIn::In),
        ] {
            assert_eq!(answer(&mut shell(line), PATIENCE), wanted, "{line}");
        }
        let mut missing = Command::new("no-such-agent-anywhere");
        assert_eq!(answer(&mut missing, PATIENCE), SignIn::Silent);
    }

    #[test]
    fn an_agent_that_never_answers_is_ended_with_what_it_started() {
        let name = format!("lattice-silent-{}", std::process::id());
        let late = std::env::temp_dir().join(name);
        let wait = if cfg!(windows) {
            "ping -n 5 127.0.0.1 >nul"
        } else {
            "sleep 4"
        };
        let mut silent = shell(&format!("{wait} && echo late>{}", late.display()));
        let started = std::time::Instant::now();
        assert_eq!(
            answer(&mut silent, Duration::from_millis(400)),
            SignIn::Silent
        );
        assert!(started.elapsed() < Duration::from_secs(3));
        thread::sleep(Duration::from_secs(6));
        assert!(!late.exists());
    }
}
