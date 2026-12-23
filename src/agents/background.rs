use super::{Agent, launch, limits, text};
use crate::live::{Activity, is_running};
use crate::mailbox::Mailbox;
use crate::settings::Settings;
use crate::terminal::Launch;
use crate::wsl;
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, UNIX_EPOCH};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

const LOOK_EVERY: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Working,
    Blocked,
    Done,
    Failed,
    Stopped,
}

impl State {
    fn read(state: &str, running: bool) -> Self {
        match state {
            "blocked" => Self::Blocked,
            "done" => Self::Done,
            "failed" => Self::Failed,
            "stopped" => Self::Stopped,
            _ if running => Self::Working,
            _ => Self::Stopped,
        }
    }

    pub fn activity(self) -> Activity {
        match self {
            Self::Working => Activity::Working,
            Self::Blocked => Activity::NeedsYou,
            Self::Done => Activity::Finished,
            Self::Failed => Activity::Failed,
            Self::Stopped => Activity::Idle,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Working => "Working",
            Self::Blocked => "Needs you",
            Self::Done => "Done",
            Self::Failed => "Failed",
            Self::Stopped => "Stopped",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub id: String,
    pub session_id: String,
    pub name: String,
    pub cwd: PathBuf,
    pub state: State,
    pub detail: Option<String>,
    pub running: bool,
    pub updated_ms: u64,
    pub written_ms: u64,
    pub transcript: Option<PathBuf>,
    pub account: Option<PathBuf>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    state: String,
    session_id: String,
    cwd: PathBuf,
    name: Option<String>,
    intent: Option<String>,
    detail: Option<String>,
    updated_at: Option<String>,
    link_scan_path: Option<PathBuf>,
}

#[derive(Deserialize, Default)]
struct Roster {
    #[serde(default)]
    workers: HashMap<String, Worker>,
}

#[derive(Deserialize)]
struct Worker {
    pid: u32,
}

fn folders(home: &Path) -> Vec<(PathBuf, Option<PathBuf>)> {
    limits::claude_accounts(home)
        .into_iter()
        .filter_map(|account| match account.name {
            None => Some((home.join(".claude"), None)),
            Some(_) => {
                let folder = account.config.parent()?.to_owned();
                Some((folder.clone(), Some(folder)))
            }
        })
        .collect()
}

pub fn read(home: &Path) -> Vec<Job> {
    let mut jobs = Vec::<Job>::new();
    for (folder, account) in folders(home) {
        let roster = fs::read(folder.join(r"daemon\roster.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Roster>(&bytes).ok())
            .unwrap_or_default();
        for entry in fs::read_dir(folder.join("jobs"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let Ok(id) = entry.file_name().into_string() else {
                continue;
            };
            if jobs.iter().any(|job| job.id == id) {
                continue;
            }
            let running = roster
                .workers
                .get(&id)
                .is_some_and(|worker| is_running(worker.pid));
            if let Some(job) = fs::read(entry.path().join("state.json"))
                .ok()
                .and_then(|bytes| job(id, &bytes, running, account.clone()))
            {
                jobs.push(job);
            }
        }
    }
    jobs.sort_by(|a, b| {
        b.updated_ms
            .cmp(&a.updated_ms)
            .then_with(|| a.id.cmp(&b.id))
    });
    jobs
}

fn job(id: String, bytes: &[u8], running: bool, account: Option<PathBuf>) -> Option<Job> {
    let saved = serde_json::from_slice::<Saved>(bytes).ok()?;
    let state = State::read(&saved.state, running);
    let written_ms = saved
        .link_scan_path
        .as_ref()
        .filter(|_| state == State::Working)
        .and_then(|path| fs::metadata(path).ok()?.modified().ok())
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |time| time.as_millis() as u64);
    Some(Job {
        name: saved
            .name
            .or_else(|| saved.intent.as_deref().and_then(text::title))
            .unwrap_or_else(|| id.clone()),
        id,
        session_id: saved.session_id,
        cwd: saved.cwd,
        state,
        detail: saved.detail.filter(|detail| !detail.is_empty()),
        running,
        updated_ms: saved
            .updated_at
            .as_deref()
            .and_then(text::iso_ms)
            .unwrap_or_default(),
        written_ms,
        transcript: saved.link_scan_path,
        account,
    })
}

pub fn same_states(before: &[Job], after: &[Job]) -> bool {
    let state = |job: &Job| (job.session_id.clone(), job.state, job.running);
    before.len() == after.len()
        && after
            .iter()
            .all(|job| before.iter().any(|old| state(old) == state(job)))
}

pub fn watch(home: PathBuf) -> Mailbox<Vec<Job>> {
    let updates = Mailbox::new();
    let outbox = updates.clone();
    let watching = thread::Builder::new()
        .name("background".to_owned())
        .spawn(move || {
            let mut last = Vec::new();
            loop {
                let next = read(&home);
                if next != last {
                    outbox.replace(next.clone());
                    last = next;
                }
                thread::sleep(LOOK_EVERY);
            }
        });
    if let Err(error) = watching {
        eprintln!("Background sessions are not watched: {error}");
    }
    updates
}

#[derive(Clone, Debug, Default)]
pub struct Start {
    pub prompt: String,
    pub cwd: PathBuf,
    pub name: Option<String>,
    pub worktree: bool,
    pub resume: Option<String>,
    pub account: Option<PathBuf>,
}

impl Start {
    fn args(&self) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(id) = &self.resume {
            args.extend(["--resume".to_owned(), id.clone()]);
        }
        args.push("--bg".to_owned());
        if !self.prompt.is_empty() {
            args.push(self.prompt.clone());
        }
        if let Some(name) = &self.name {
            args.extend(["--name".to_owned(), name.clone()]);
        }
        if self.worktree {
            args.push("--worktree".to_owned());
        }
        args
    }
}

fn environment(account: Option<&Path>) -> HashMap<String, String> {
    account
        .map(|folder| {
            (
                "CLAUDE_CONFIG_DIR".to_owned(),
                folder.to_string_lossy().into_owned(),
            )
        })
        .into_iter()
        .collect()
}

fn run(home: &Path, cwd: &Path, account: Option<&Path>, args: &[String]) -> Result<String, String> {
    let program = launch::binary(Agent::Claude, home)
        .ok_or("Claude Code is not installed where Lattice looks for it")?;
    let cwd = if cwd.is_dir() { cwd } else { home };
    let output = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .envs(environment(account))
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("Claude Code could not start: {error}"))?;
    let said = plain(&format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    ));
    if output.status.success() {
        Ok(said)
    } else {
        Err(said)
    }
}

fn plain(said: &str) -> String {
    let mut plain = String::new();
    let mut characters = said.chars();
    while let Some(character) = characters.next() {
        if character == '\x1b' {
            characters.find(char::is_ascii_alphabetic);
        } else if character != '\r' {
            plain.push(character);
        }
    }
    plain.trim().to_owned()
}

fn started(said: &str) -> Option<&str> {
    said.lines()
        .find(|line| line.starts_with("backgrounded"))?
        .split_whitespace()
        .find(|word| word.len() >= 8 && word.chars().all(|c| c.is_ascii_hexdigit()))
}

pub fn start(home: &Path, start: &Start, settings: &Settings) -> Result<String, String> {
    if wsl::split(&start.cwd).is_some() {
        return Err("Background sessions cannot be started inside WSL yet".to_owned());
    }
    let mut args = start.args();
    args.extend(
        settings
            .agent_args
            .get(Agent::Claude.key())
            .into_iter()
            .flatten()
            .cloned(),
    );
    let said = run(home, &start.cwd, start.account.as_deref(), &args)?;
    let id = started(&said).ok_or_else(|| said.clone())?;
    Ok(read(home)
        .into_iter()
        .find(|job| job.id == id)
        .map_or_else(|| id.to_owned(), |job| job.session_id))
}

pub fn stop(home: &Path, job: &Job) -> Result<(), String> {
    let args = ["stop".to_owned(), job.id.clone()];
    run(home, &job.cwd, job.account.as_deref(), &args).map(drop)
}

#[derive(Debug, PartialEq)]
pub enum Removal {
    Removed,
    Refused {
        why: String,
        discard: Option<[String; 2]>,
    },
}

pub fn remove(home: &Path, job: &Job, discard: Option<&[String; 2]>) -> Removal {
    let args = ["rm".to_owned(), job.id.clone()]
        .into_iter()
        .chain(discard.into_iter().flatten().cloned())
        .collect::<Vec<_>>();
    let said = run(home, &job.cwd, job.account.as_deref(), &args);
    removal(said.unwrap_or_else(|said| said))
}

fn removal(said: String) -> Removal {
    if said.lines().any(|line| line.starts_with("removed")) {
        return Removal::Removed;
    }
    let mut words = said.split_whitespace();
    let flag = words.find(|word| matches!(*word, "--discard-unpushed" | "--force-remove-worktree"));
    let discard = flag
        .zip(words.next())
        .map(|(flag, value)| [flag.to_owned(), value.to_owned()]);
    Removal::Refused { why: said, discard }
}

pub fn attach(home: &Path, job: &Job) -> Result<Launch, String> {
    let program = launch::binary(Agent::Claude, home)
        .ok_or("Claude Code is not installed where Lattice looks for it")?;
    let script = program.extension().is_some_and(|end| end == "cmd");
    let program = program.to_string_lossy().into_owned();
    let mut args = vec!["attach".to_owned(), job.id.clone()];
    let program = if script {
        args.splice(0..0, ["/c".to_owned(), program]);
        "cmd.exe".to_owned()
    } else {
        program
    };
    Ok(Launch {
        program,
        args,
        cwd: Some(job.cwd.clone()).filter(|cwd| cwd.is_dir()),
        env: environment(job.account.as_deref()),
        image_paste: b"\x1bv",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_says_what_it_does_and_whether_it_still_runs() {
        let saved = |state: &str| {
            format!(
                r#"{{"state":"{state}","sessionId":"0a1b2c3d-1","cwd":"C:\\work","intent":"Fix the chart\nplease","detail":"","updatedAt":"1970-01-02T00:00:00Z"}}"#
            )
        };
        let read = |state: &str, running| {
            job(
                "0a1b2c3d".to_owned(),
                saved(state).as_bytes(),
                running,
                None,
            )
            .unwrap()
        };
        let working = read("working", true);
        assert_eq!(
            (working.name.as_str(), working.state, working.updated_ms),
            ("Fix the chart", State::Working, 86_400_000)
        );
        assert_eq!(working.detail, None);
        assert_eq!(read("working", false).state, State::Stopped);
        assert_eq!(read("blocked", false).state.activity(), Activity::NeedsYou);
        assert_eq!(read("done", true).state.label(), "Done");
        assert!(job("x".to_owned(), b"{}", true, None).is_none());
    }

    #[test]
    fn starting_puts_the_prompt_right_after_the_flag() {
        let start = Start {
            prompt: "Reply with OK".to_owned(),
            name: Some("probe".to_owned()),
            worktree: true,
            ..Start::default()
        };
        assert_eq!(
            start.args(),
            ["--bg", "Reply with OK", "--name", "probe", "--worktree"]
        );
        let resumed = Start {
            resume: Some("abc".to_owned()),
            ..Start::default()
        };
        assert_eq!(resumed.args(), ["--resume", "abc", "--bg"]);
        assert_eq!(
            started(&plain(
                "note: woke\n\x1b[32mbackgrounded\x1b[0m · 0919d576 · probe\r\n  claude agents"
            )),
            Some("0919d576")
        );
        assert_eq!(started("Workspace not trusted."), None);
    }

    #[test]
    fn a_refused_removal_is_only_forced_with_what_claude_code_offered() {
        assert_eq!(removal("removed 7c5dcf5d".to_owned()), Removal::Removed);
        let why = "kept 7c5dcf5d\n  push them and run 'claude rm 7c5dcf5d' again, or discard: claude rm 7c5dcf5d --discard-unpushed a1b2@9f";
        assert_eq!(
            removal(why.to_owned()),
            Removal::Refused {
                why: why.to_owned(),
                discard: Some(["--discard-unpushed".to_owned(), "a1b2@9f".to_owned()]),
            }
        );
        let kept = "kept 7c5dcf5d, it has uncommitted changes".to_owned();
        assert_eq!(
            removal(kept.clone()),
            Removal::Refused {
                why: kept,
                discard: None
            }
        );
    }
}
