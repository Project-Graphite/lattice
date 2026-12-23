use super::Agent;
use crate::lsp::process::{self, Running};
use serde_json::Value;
use std::io::{Read, Write as _};
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

const CLAUDE: [&str; 9] = [
    "-p",
    "--safe-mode",
    "--tools",
    "",
    "--no-session-persistence",
    "--effort",
    "low",
    "--output-format",
    "json",
];
const CODEX: [&str; 26] = [
    "exec",
    "--ephemeral",
    "--ignore-user-config",
    "--ignore-rules",
    "--skip-git-repo-check",
    "--sandbox",
    "read-only",
    "--color",
    "never",
    "-c",
    "approval_policy=never",
    "-c",
    "model_reasoning_effort=low",
    "-c",
    "web_search=disabled",
    "-c",
    "project_doc_max_bytes=0",
    "--disable",
    "shell_tool",
    "--disable",
    "hooks",
    "--disable",
    "plugins",
    "--disable",
    "apps",
    "-",
];

#[derive(Default)]
struct Turn {
    running: Option<Running>,
    stopped: bool,
}

#[derive(Clone, Default)]
pub struct Asked(Arc<Mutex<Turn>>);

impl Asked {
    fn turn(&self) -> MutexGuard<'_, Turn> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn stop(&self) {
        let mut turn = self.turn();
        turn.stopped = true;
        turn.running.take();
    }
}

pub fn can_write(agent: Agent) -> bool {
    agent != Agent::Antigravity
}

pub fn answer(agent: Agent, program: &Path, prompt: &str, asked: &Asked) -> Result<String, String> {
    let args = match agent {
        Agent::Codex => CODEX.as_slice(),
        _ => &CLAUDE,
    }
    .iter()
    .map(|&arg| arg.to_owned())
    .collect::<Vec<_>>();
    let (mut running, mut input, output) =
        process::start_with(program, &args, &std::env::temp_dir(), Stdio::piped())
            .map_err(|error| format!("{} could not start: {error}", agent.name()))?;
    let errors = running.errors();
    {
        let mut turn = asked.turn();
        if turn.stopped {
            return Err("Stopped".to_owned());
        }
        turn.running = Some(running);
    }
    let (said, problems) = thread::scope(|scope| {
        scope.spawn(move || input.write_all(prompt.as_bytes()));
        let problems = scope.spawn(move || errors.map(all).unwrap_or_default());
        (all(output), problems.join().unwrap_or_default())
    });
    asked.turn().running.take();
    heard(agent, &said, &problems)
}

fn all(mut from: impl Read) -> String {
    let mut bytes = Vec::new();
    from.read_to_end(&mut bytes).ok();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn heard(agent: Agent, said: &str, problems: &str) -> Result<String, String> {
    let told = match agent {
        Agent::Claude => serde_json::from_str::<Value>(said).ok().and_then(|read| {
            Some((
                read["result"].as_str()?.to_owned(),
                read["is_error"] == true,
            ))
        }),
        _ => Some((said.to_owned(), false)),
    };
    let (text, failed) = told.unwrap_or_default();
    match (without_fence(&text), failed) {
        ("", _) => Err(problems
            .lines()
            .rev()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map_or_else(
                || format!("{} ended without an answer", agent.name()),
                |why| format!("{}: {why}", agent.name()),
            )),
        (why, true) => Err(format!("{}: {why}", agent.name())),
        (text, false) => Ok(text.to_owned()),
    }
}

fn without_fence(text: &str) -> &str {
    let text = text.trim();
    text.strip_prefix("```")
        .and_then(|inside| inside.strip_suffix("```"))
        .and_then(|inside| inside.split_once('\n'))
        .map_or(text, |(_, inside)| inside.trim())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    fn program(name: &str, windows: &str, linux: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(if cfg!(windows) { "agent.cmd" } else { "agent" });
        fs::write(&path, if cfg!(windows) { windows } else { linux }).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }

    #[test]
    fn what_an_agent_says_is_told_apart_from_why_it_failed() {
        let claude = |said: &str| heard(Agent::Claude, said, "first\nerror: unknown option\n\n");
        assert_eq!(
            claude(r#"{"is_error":false,"result":"```text\nfix: add up\n```"}"#),
            Ok("fix: add up".to_owned())
        );
        assert_eq!(
            claude(r#"{"is_error":true,"result":"Not logged in"}"#),
            Err("Claude Code: Not logged in".to_owned())
        );
        assert_eq!(
            claude(""),
            Err("Claude Code: error: unknown option".to_owned())
        );
        assert_eq!(
            heard(Agent::Codex, "feat: a `b`\n\nWhy.\n", "tokens used"),
            Ok("feat: a `b`\n\nWhy.".to_owned())
        );
        assert_eq!(
            heard(Agent::Codex, "\n", ""),
            Err("Codex ended without an answer".to_owned())
        );
    }

    #[test]
    fn a_long_question_reaches_the_agent_and_its_answer_comes_back() {
        let counts = program(
            "words-counts",
            "@echo off\r\nfindstr /r \"^last\"\r\n",
            "#!/bin/sh\ngrep '^last'\n",
        );
        let prompt = format!("{}\nlast line\n", "a line of the changes\n".repeat(20_000));
        assert_eq!(
            answer(Agent::Codex, &counts, &prompt, &Asked::default()),
            Ok("last line".to_owned())
        );
        fs::remove_dir_all(counts.parent().unwrap()).unwrap();
    }

    #[test]
    fn stopping_ends_the_agent_and_keeps_a_later_start_from_running() {
        let waits = program(
            "words-waits",
            "@ping -n 60 127.0.0.1 >nul\r\n",
            "#!/bin/sh\nsleep 60\n",
        );
        let asked = Asked::default();
        let started = Instant::now();
        thread::scope(|scope| {
            let working = scope.spawn(|| answer(Agent::Codex, &waits, "", &asked));
            while asked.turn().running.is_none() {
                assert!(started.elapsed() < Duration::from_secs(20));
                thread::sleep(Duration::from_millis(5));
            }
            asked.stop();
            assert!(working.join().unwrap().is_err());
        });
        assert_eq!(
            answer(Agent::Codex, &waits, "", &asked),
            Err("Stopped".to_owned())
        );
        assert!(started.elapsed() < Duration::from_secs(20));
        fs::remove_dir_all(waits.parent().unwrap()).unwrap();
    }
}
