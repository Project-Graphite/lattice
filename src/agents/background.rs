use super::options::Picks;
use super::{Agent, accounts, launch, text};
use crate::live::{self, Activity};
use crate::mailbox::Mailbox;
use crate::settings::Settings;
use crate::standing::Doing;
use crate::system::{Quietly, is_running};
use crate::terminal::Launch;
use crate::trusting;
use crate::{files, wsl};
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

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
            "failed" | "crashed" => Self::Failed,
            "stopped" => Self::Stopped,
            _ if running => Self::Working,
            _ => Self::Stopped,
        }
    }

    pub fn activity(self) -> Activity {
        self.doing().activity()
    }

    pub fn doing(self) -> Doing {
        match self {
            Self::Working => Doing::Working,
            Self::Blocked => Doing::NeedsYou,
            Self::Done => Doing::Finished,
            Self::Failed => Doing::Failed(None),
            Self::Stopped => Doing::Ended,
        }
    }

    pub fn label(self) -> String {
        self.doing().short()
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

impl Job {
    pub fn end(&mut self) {
        self.running = false;
        if self.state == State::Working {
            self.state = State::Stopped;
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    state: String,
    session_id: String,
    resume_session_id: Option<String>,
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
#[serde(rename_all = "camelCase")]
struct Worker {
    pid: u32,
    proc_start: Option<String>,
}

pub fn read(home: &Path) -> Vec<Job> {
    let mut jobs = Vec::<Job>::new();
    for account in accounts::claude(home) {
        let own = account.name.is_some().then_some(&account.folder);
        let found = read_folder(&account.folder, own, None);
        for job in found {
            if jobs.iter().all(|known| known.id != job.id) {
                jobs.push(job);
            }
        }
    }
    sort(&mut jobs);
    jobs
}

pub fn read_in_wsl(distro: &str, home: &Path) -> Vec<Job> {
    let mut jobs = read_folder(&home.join(".claude"), None, Some(distro));
    sort(&mut jobs);
    jobs
}

pub fn sort(jobs: &mut [Job]) {
    jobs.sort_by(|a, b| {
        b.updated_ms
            .cmp(&a.updated_ms)
            .then_with(|| a.id.cmp(&b.id))
    });
}

fn read_folder(folder: &Path, account: Option<&PathBuf>, distro: Option<&str>) -> Vec<Job> {
    let roster: Roster =
        files::json(&folder.join("daemon").join("roster.json")).unwrap_or_default();
    files::entries(&folder.join("jobs"))
        .filter_map(|entry| {
            let id = entry.file_name().into_string().ok()?;
            let running = roster.workers.get(&id).is_some_and(|worker| match distro {
                Some(distro) => wsl::is_running(distro, worker.pid, worker.proc_start.as_deref()),
                None => {
                    is_running(worker.pid)
                        && live::is_the_one(worker.pid, worker.proc_start.as_deref())
                }
            });
            let bytes = fs::read(entry.path().join("state.json")).ok()?;
            job(id, &bytes, running, account.cloned(), distro)
        })
        .collect()
}

fn job(
    id: String,
    bytes: &[u8],
    running: bool,
    account: Option<PathBuf>,
    distro: Option<&str>,
) -> Option<Job> {
    let mut saved = serde_json::from_slice::<Saved>(bytes).ok()?;
    if let Some(distro) = distro {
        saved.cwd = wsl::unc(distro, &saved.cwd.to_string_lossy());
        saved.link_scan_path = saved
            .link_scan_path
            .map(|path| wsl::unc(distro, &path.to_string_lossy()));
    }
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
        session_id: saved.resume_session_id.unwrap_or(saved.session_id),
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
    pub picks: Picks,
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
    let mut command = if wsl::split(cwd).is_some() {
        let launch = launch::call(Agent::Claude, args.to_vec(), Some(cwd.to_owned()), home)?;
        let mut command = Command::new(launch.program);
        command.args(launch.args);
        command
    } else {
        let program = launch::binary(Agent::Claude, home)
            .ok_or("Claude Code not found. Check your installation")?;
        let mut command = Command::new(program);
        command
            .args(args)
            .current_dir(if cwd.is_dir() { cwd } else { home })
            .envs(environment(account));
        command
    };
    let output = command
        .quietly()
        .output()
        .map_err(|error| format!("Couldn't start Claude Code: {error}"))?;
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

pub(super) fn plain(said: &str) -> String {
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

pub fn start(home: &Path, start: &Start, settings: &Settings) -> Result<Option<Job>, String> {
    let mut args = start.args();
    let own = settings.agent_args.get(Agent::Claude.key());
    args.extend(
        start
            .picks
            .over(Agent::Claude, own.map_or(&[], Vec::as_slice)),
    );
    let account = start.account.as_deref();
    let cwd = trusting::in_claude(start.cwd.clone(), account, settings.trust_folders, home);
    let said = run(home, &cwd, account, &args)?;
    let id = started(&said).ok_or_else(|| said.clone())?;
    let jobs = match wsl::split(&start.cwd).and_then(|(distro, _)| wsl::home_of(&distro)) {
        Some((distro, home)) => read_in_wsl(&distro, &home),
        None => read(home),
    };
    Ok(jobs.into_iter().find(|job| job.id == id))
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
    called("attach", home, job)
}

pub fn logs(home: &Path, job: &Job) -> Result<Launch, String> {
    called("logs", home, job)
}

fn called(what: &str, home: &Path, job: &Job) -> Result<Launch, String> {
    let mut launch = launch::call(
        Agent::Claude,
        vec![what.to_owned(), job.id.clone()],
        Some(job.cwd.clone()).filter(|cwd| wsl::is_dir(cwd)),
        home,
    )?;
    launch.env = environment(job.account.as_deref());
    Ok(launch)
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
        assert_eq!(read("done", true).state.label(), "Finished");
        assert!(job("x".to_owned(), b"{}", true, None, None).is_none());
    }

    #[test]
    fn a_job_that_was_cleared_is_known_by_the_session_it_went_on_in() {
        let read = |more: &str| {
            let saved =
                format!(r#"{{"state":"working","sessionId":"before","cwd":"/work"{more}}}"#);
            job("a".to_owned(), saved.as_bytes(), true, None, None).unwrap()
        };
        assert_eq!(read("").session_id, "before");
        assert_eq!(read(r#","resumeSessionId":"after""#).session_id, "after");
    }

    #[test]
    fn a_job_whose_worker_is_gone_does_not_run_in_another_program() {
        let folder = std::env::temp_dir().join(format!("lattice-worker-{}", std::process::id()));
        for path in ["daemon", "jobs/a"] {
            fs::create_dir_all(folder.join(path)).unwrap();
        }
        let state = r#"{"state":"working","sessionId":"a","cwd":"/work"}"#;
        fs::write(folder.join("jobs/a/state.json"), state).unwrap();
        let own = std::process::id();
        let runs = |started: &str| {
            let roster =
                format!(r#"{{"workers":{{"a":{{"pid":{own},"procStart":"{started}"}}}}}}"#);
            fs::write(folder.join("daemon/roster.json"), roster).unwrap();
            read_folder(&folder, None, None)[0].running
        };
        assert!(runs(&crate::system::created(own).unwrap().to_string()));
        assert!(!runs("1"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_job_ends_with_the_system_it_ran_in() {
        let ended = |state: &str| {
            let saved = format!(r#"{{"state":"{state}","sessionId":"a","cwd":"/work"}}"#);
            let mut job = job("a".to_owned(), saved.as_bytes(), true, None, None).unwrap();
            job.end();
            (job.state, job.running)
        };
        assert_eq!(ended("working"), (State::Stopped, false));
        assert_eq!(ended("done"), (State::Done, false));
    }

    #[cfg(windows)]
    #[test]
    fn a_job_inside_wsl_is_found_through_its_share_and_opened_there() {
        let saved = br#"{"state":"working","sessionId":"0a1b2c3d-1","cwd":"/home/me/my app","linkScanPath":"/home/me/.claude/projects/p/a.jsonl"}"#;
        let job = job("0a1b2c3d".to_owned(), saved, false, None, Some("Ubuntu")).unwrap();
        assert_eq!(job.cwd, Path::new(r"\\wsl.localhost\Ubuntu\home\me\my app"));
        assert_eq!(
            job.transcript.as_deref(),
            Some(Path::new(
                r"\\wsl.localhost\Ubuntu\home\me\.claude\projects\p\a.jsonl"
            ))
        );
        let launch = attach(Path::new(r"C:\Users\me"), &job).unwrap();
        assert_eq!(launch.program, "wsl.exe");
        assert_eq!(
            launch.args[..4],
            ["-d", "Ubuntu", "--cd", "/home/me/my app"]
        );
        assert!(
            launch
                .args
                .ends_with(&["claude", "attach", "0a1b2c3d"].map(str::to_owned))
        );
        assert_eq!(launch.cwd, None);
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
