use crate::agents::text;
use crate::git::{self, manage};
use crate::mailbox::locked;
use crate::system::Quietly;
use crate::wsl;
use serde_json::Value;
use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(60);
const SIGNED_OUT: i32 = 4;
const NOT_IN_WSL: i32 = 127;
const LOG_LINES: usize = 150;
const LOG_BYTES: usize = 12 * 1024;
const OPEN_LISTED: &str = "30";
const PULL_FIELDS: &str =
    "number,title,state,isDraft,url,reviewDecision,statusCheckRollup,comments,reviews,headRefName";
const LISTED_FIELDS: &str = "number,title,headRefName,author,isDraft,url,isCrossRepository";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Failed,
    Running,
    Skipped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub outcome: Outcome,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pull {
    pub number: u64,
    pub title: String,
    pub state: &'static str,
    pub review: &'static str,
    pub comments: usize,
    pub url: String,
    pub checks: Vec<Check>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub number: u64,
    pub title: String,
    pub branch: String,
    pub author: String,
    pub draft: bool,
    pub forked: bool,
    pub url: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Board {
    pub current: Option<Pull>,
    pub open: Vec<Listed>,
}

pub type Read = Option<Result<Board, String>>;

pub fn program() -> PathBuf {
    "gh".into()
}

fn output(program: &Path, root: &Path, args: &[&str], input: &str) -> std::io::Result<Output> {
    let share = wsl::split(root);
    let mut command = match &share {
        Some((distro, inside)) => {
            let mut command = wsl::command(distro, inside);
            command
                .args(["bash", "-lc", r#"exec "$@""#, "bash"])
                .arg(program)
                .env(
                    "WSLENV",
                    "GH_PROMPT_DISABLED:GH_NO_UPDATE_NOTIFIER:NO_COLOR:GIT_TERMINAL_PROMPT",
                );
            command
        }
        None => {
            let mut command = Command::new(program);
            command.current_dir(root).quietly();
            command
        }
    };
    let mut child = command
        .args(args)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("NO_COLOR", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut pipe) = child.stdin.take() {
        pipe.write_all(input.as_bytes()).ok();
    }
    let output = child.wait_with_output()?;
    if share.is_some() && output.status.code() == Some(NOT_IN_WSL) {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    Ok(output)
}

fn said(output: &Output) -> String {
    match String::from_utf8_lossy(&output.stderr).trim() {
        "" => "gh failed".to_owned(),
        message => message.to_owned(),
    }
}

fn run(program: &Path, root: &Path, args: &[&str], input: &str) -> Result<String, String> {
    let output = output(program, root, args, input)
        .map_err(|error| format!("couldn't start gh: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(said(&output))
    }
}

fn asked(program: &Path, root: &Path, args: &[&str]) -> Option<Result<Value, String>> {
    let output = output(program, root, args, "").ok()?;
    if output.status.success() {
        return Some(
            serde_json::from_slice(&output.stdout).map_err(|error| format!("gh: {error}")),
        );
    }
    let told = said(&output);
    if output.status.code() == Some(SIGNED_OUT) || told.contains("known GitHub host") {
        return None;
    }
    if told.contains("no pull requests found") {
        return Some(Ok(Value::Null));
    }
    Some(Err(told))
}

fn text(value: &Value, key: &str) -> String {
    text::of(&value[key]).to_owned()
}

fn check(value: &Value) -> Check {
    let ran = value["name"].is_string();
    let outcome = match text::of(&value[if ran { "conclusion" } else { "state" }]) {
        "SUCCESS" => Outcome::Passed,
        "SKIPPED" | "NEUTRAL" => Outcome::Skipped,
        "" | "PENDING" | "EXPECTED" => Outcome::Running,
        _ => Outcome::Failed,
    };
    Check {
        name: text(value, if ran { "name" } else { "context" }),
        outcome,
        url: text(value, if ran { "detailsUrl" } else { "targetUrl" }),
    }
}

fn pull(value: &Value) -> Option<Pull> {
    let written = |key: &str| text::each(&value[key]);
    Some(Pull {
        number: value["number"].as_u64()?,
        title: text(value, "title"),
        state: match value["state"].as_str() {
            Some("MERGED") => "Merged",
            Some("CLOSED") => "Closed",
            _ if value["isDraft"] == true => "Draft",
            _ => "Open",
        },
        review: match value["reviewDecision"].as_str() {
            Some("APPROVED") => "Approved",
            Some("CHANGES_REQUESTED") => "Changes requested",
            Some("REVIEW_REQUIRED") => "Review required",
            _ => "No review yet",
        },
        comments: written("comments").count()
            + written("reviews")
                .filter(|review| !text(review, "body").is_empty())
                .count(),
        url: text(value, "url"),
        checks: written("statusCheckRollup").map(check).collect(),
    })
}

fn listed(value: &Value) -> Option<Listed> {
    Some(Listed {
        number: value["number"].as_u64()?,
        title: text(value, "title"),
        branch: text(value, "headRefName"),
        author: text(&value["author"], "login"),
        draft: value["isDraft"] == true,
        forked: value["isCrossRepository"] == true,
        url: text(value, "url"),
    })
}

fn board(program: &Path, root: &Path, branch: Option<&str>) -> Read {
    if git::run(root, &["remote"]).map_or(true, |remotes| remotes.trim().is_empty()) {
        return None;
    }
    let open = asked(
        program,
        root,
        &[
            "pr",
            "list",
            "--limit",
            OPEN_LISTED,
            "--json",
            LISTED_FIELDS,
        ],
    )?;
    let current = match branch {
        Some(_) => asked(program, root, &["pr", "view", "--json", PULL_FIELDS])?,
        None => Ok(Value::Null),
    };
    Some(open.and_then(|open| {
        Ok(Board {
            current: pull(&current?),
            open: text::each(&open).filter_map(listed).collect(),
        })
    }))
}

pub fn address(program: &Path, root: &Path, number: u64) -> Option<String> {
    let args = ["pr", "view", &number.to_string(), "--json", "url"];
    let read = asked(program, root, &args)?.ok()?;
    read["url"].as_str().map(str::to_owned)
}

pub fn checks(program: &Path, root: &Path, number: u64) -> Option<Vec<Check>> {
    let number = number.to_string();
    let args = ["pr", "view", &number, "--json", "statusCheckRollup"];
    let read = asked(program, root, &args)?.ok()?;
    Some(text::each(&read["statusCheckRollup"]).map(check).collect())
}

type Kept = HashMap<(PathBuf, Option<String>), (Instant, Read)>;

pub fn remembered(program: &Path, root: &Path, branch: Option<&str>, fresh: bool) -> Read {
    static KEPT: LazyLock<Mutex<Kept>> = LazyLock::new(Mutex::default);
    let key = (root.to_owned(), branch.map(str::to_owned));
    {
        let mut kept = locked(&KEPT);
        match kept.get_mut(&key) {
            Some((at, read)) if !fresh && at.elapsed() < EVERY => return read.clone(),
            Some((at, _)) => *at = Instant::now(),
            None => {
                kept.insert(key.clone(), (Instant::now(), None));
            }
        }
    }
    let read = board(program, root, branch);
    locked(&KEPT).insert(key, (Instant::now(), read.clone()));
    read
}

pub fn create(
    program: &Path,
    root: &Path,
    title: &str,
    body: &str,
    draft: bool,
) -> Result<(), String> {
    let status = git::status(root)?;
    if status.upstream.is_none() || status.ahead > 0 {
        return Err("Push the branch first".to_owned());
    }
    let mut args = vec!["pr", "create", "--title", title, "--body-file", "-"];
    if draft {
        args.push("--draft");
    }
    run(program, root, &args, body).map(drop)
}

fn job(url: &str) -> Option<&str> {
    let (_, job) = url.split_once("/actions/runs/")?.1.split_once("/job/")?;
    let digits = job.split(|c: char| !c.is_ascii_digit()).next()?;
    (!digits.is_empty()).then_some(digits)
}

fn tail(log: &str) -> &str {
    let mut from = log
        .trim_end()
        .rmatch_indices('\n')
        .nth(LOG_LINES - 1)
        .map_or(0, |(at, _)| at + 1)
        .max(log.len().saturating_sub(LOG_BYTES));
    while !log.is_char_boundary(from) {
        from += 1;
    }
    log[from..].trim_end()
}

pub fn failure(program: &Path, root: &Path, number: u64, check: &Check) -> Result<String, String> {
    let mut about = format!(
        "The check \"{}\" failed on pull request #{number}. {}",
        check.name, check.url
    );
    if let Some(job) = job(&check.url) {
        let log = run(
            program,
            root,
            &["run", "view", "--job", job, "--log-failed"],
            "",
        )?;
        about.push_str(&format!("\n\nThe end of its log:\n\n{}", tail(&log)));
    }
    Ok(about)
}

pub fn worktree(
    program: &Path,
    root: &Path,
    main: &Path,
    pull: &Listed,
) -> Result<PathBuf, String> {
    let branch = if pull.forked {
        format!("pr-{}", pull.number)
    } else {
        pull.branch.clone()
    };
    if let Some(there) = manage::worktrees(root)?
        .into_iter()
        .find(|worktree| worktree.branch.as_ref() == Some(&branch))
    {
        return Ok(there.path);
    }
    let folder = manage::worktree_folder(main, &branch);
    let place = manage::told(&folder)?;
    git::run(root, &["worktree", "add", "-q", "--detach", &place])?;
    let number = pull.number.to_string();
    let mut args = vec!["pr", "checkout", &number];
    if pull.forked {
        args.extend(["--branch", &branch]);
    }
    if let Err(error) = run(program, &folder, &args, "") {
        git::run(root, &["worktree", "remove", "--force", &place]).ok();
        return Err(error);
    }
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn repository(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("lattice-gh-{name}-{}", std::process::id()));
        let root = base.join("made up repo");
        fs::create_dir_all(&root).unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["config", "user.name", "Test"],
            &["config", "user.email", "test@example.invalid"],
            &["commit", "-q", "--allow-empty", "-m", "first"],
        ] {
            git::run(&root, args).unwrap();
        }
        let program = base.join(if cfg!(windows) { "gh.cmd" } else { "gh" });
        (base, root, program)
    }

    #[cfg(windows)]
    fn fake(program: &Path, lines: &[&str], _: &str) {
        fs::write(program, format!("@echo off\r\n{}\r\n", lines.join("\r\n"))).unwrap();
    }

    #[cfg(unix)]
    fn fake(program: &Path, _: &[&str], script: &str) {
        crate::files::install_program(
            program,
            &format!("#!/bin/sh\nhere=$(dirname \"$0\")\n{script}\n"),
        );
    }

    #[test]
    fn a_pull_request_has_an_address_when_it_can_be_found() {
        let (base, root, program) = repository("address");
        fs::write(base.join("view.json"), r#"{"url":"u7"}"#).unwrap();
        fake(
            &program,
            &["type \"%~dp0view.json\""],
            r#"cat "$here/view.json""#,
        );
        assert_eq!(address(&program, &root, 7).as_deref(), Some("u7"));
        fake(
            &program,
            &["echo no pull requests found 1>&2", "exit /b 1"],
            "echo no pull requests found >&2; exit 1",
        );
        assert_eq!(address(&program, &root, 7), None);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn the_pull_request_and_its_checks_are_read_at_most_once_a_minute() {
        let (base, root, program) = repository("read");
        fs::write(
            base.join("list.json"),
            r#"[{"number":8,"title":"Other","headRefName":"other","author":{"login":"robin"},"isDraft":true,"url":"u8","isCrossRepository":false}]"#,
        )
        .unwrap();
        fs::write(
            base.join("view.json"),
            r#"{"number":7,"title":"Frost","state":"OPEN","isDraft":false,"url":"u7","reviewDecision":"CHANGES_REQUESTED","comments":[{}],"reviews":[{"body":""},{"body":"no"}],"statusCheckRollup":[{"name":"build","conclusion":"FAILURE","detailsUrl":"https://example.invalid/o/r/actions/runs/1/job/22"},{"name":"test","conclusion":"","status":"IN_PROGRESS"},{"context":"lint","state":"SUCCESS"}]}"#,
        )
        .unwrap();
        fake(
            &program,
            &[
                "echo %1 %2>>\"%~dp0calls\"",
                "if \"%2\"==\"list\" type \"%~dp0list.json\"",
                "if \"%2\"==\"view\" type \"%~dp0view.json\"",
            ],
            r#"echo "$1 $2" >> "$here/calls"; cat "$here/$2.json""#,
        );
        assert_eq!(remembered(&program, &root, Some("main"), false), None);
        git::run(
            &root,
            &["remote", "add", "origin", "https://example.invalid/o/r"],
        )
        .unwrap();
        let board = remembered(&program, &root, Some("main"), true)
            .unwrap()
            .unwrap();
        let pull = board.current.unwrap();
        assert_eq!(
            (pull.number, pull.state, pull.review, pull.comments),
            (7, "Open", "Changes requested", 2)
        );
        assert_eq!(
            pull.checks.iter().map(|c| c.outcome).collect::<Vec<_>>(),
            [Outcome::Failed, Outcome::Running, Outcome::Passed]
        );
        assert_eq!(job(&pull.checks[0].url), Some("22"));
        assert_eq!((board.open[0].number, board.open[0].draft), (8, true));
        assert!(remembered(&program, &root, Some("main"), false).is_some());
        assert_eq!(
            fs::read_to_string(base.join("calls"))
                .unwrap()
                .lines()
                .count(),
            2
        );
        fs::remove_dir_all(base).ok();
    }

    #[test]
    fn nothing_is_shown_when_gh_is_missing_or_signed_out() {
        let (base, root, program) = repository("hidden");
        git::run(
            &root,
            &["remote", "add", "origin", "https://example.invalid/o/r"],
        )
        .unwrap();
        assert_eq!(
            board(&base.join("no such gh.exe"), &root, Some("main")),
            None
        );
        fake(&program, &["exit /b 4"], "exit 4");
        assert_eq!(board(&program, &root, Some("main")), None);
        fake(
            &program,
            &[
                "if \"%2\"==\"list\" echo []",
                "if \"%2\"==\"view\" echo no pull requests found for branch 1>&2",
                "if \"%2\"==\"view\" exit /b 1",
            ],
            r#"[ "$2" = list ] && echo '[]' && exit
            echo 'no pull requests found for branch' >&2; exit 1"#,
        );
        assert_eq!(
            board(&program, &root, Some("main")),
            Some(Ok(Board::default()))
        );
        fs::remove_dir_all(base).ok();
    }

    #[test]
    fn nothing_is_created_for_a_branch_that_was_not_pushed() {
        let (base, root, program) = repository("create");
        fake(
            &program,
            &["echo made>\"%~dp0made\""],
            r#"echo made > "$here/made""#,
        );
        assert_eq!(
            create(&program, &root, "Title", "Body", false),
            Err("Push the branch first".to_owned())
        );
        assert!(!base.join("made").exists());
        fs::remove_dir_all(base).ok();
    }

    #[test]
    fn a_pull_request_that_cannot_be_checked_out_leaves_no_folder() {
        let (base, root, program) = repository("worktree");
        let pull = Listed {
            number: 8,
            title: "Other".to_owned(),
            branch: "topic".to_owned(),
            author: String::new(),
            draft: false,
            forked: false,
            url: String::new(),
        };
        fake(
            &program,
            &["echo refused 1>&2", "exit /b 1"],
            "echo refused >&2; exit 1",
        );
        assert_eq!(
            worktree(&program, &root, &root, &pull),
            Err("refused".to_owned())
        );
        assert!(!manage::worktree_folder(&root, "topic").exists());
        fake(
            &program,
            &["git switch -q -c topic"],
            "git switch -q -c topic",
        );
        let folder = worktree(&program, &root, &root, &pull).unwrap();
        assert!(folder.is_dir());
        assert_eq!(
            worktree(&program, &root, &root, &pull).map(|f| f.is_dir()),
            Ok(true)
        );
        fs::remove_dir_all(base).ok();
    }

    #[test]
    fn only_the_end_of_a_long_log_is_kept() {
        let log = "é line\n".repeat(5000);
        assert!(tail(&log).lines().count() <= LOG_LINES);
        assert!(tail(&"é".repeat(LOG_BYTES)).len() <= LOG_BYTES);
        assert_eq!(tail("short\n"), "short");
    }
}
