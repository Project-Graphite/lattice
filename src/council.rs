#[cfg_attr(target_os = "linux", path = "linux/council_process.rs")]
mod process;

use crate::agents::{Agent, Origin, SessionRecord, text};
use crate::live::{Activity, LiveSession};
use crate::system::folded;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{MAIN_SEPARATOR, MAIN_SEPARATOR_STR, Path, PathBuf};
use std::time::Duration;

const SCRIPT: &str = "Invoke-Agent.ps1";
const START_SLACK_MS: u64 = 5_000;
const HELPER_QUIET: Duration = Duration::from_secs(600);
const TAIL: u64 = 65_536;
const PAST_MS: u64 = 7 * 86_400_000;
const PAST_KEPT: usize = 6;
const BAR_MS: u64 = 86_400_000;
const BAR_KEPT: usize = 6;
const AWAKE_MS: u64 = 3 * 3_600_000;
const CALLERS: [(Agent, &str, &str); 3] = [
    (Agent::Claude, "CLAUDE_CODE_SESSION_ID", "claude"),
    (Agent::Codex, "CODEX_THREAD_ID", "codex"),
    (Agent::Antigravity, "ANTIGRAVITY_CONVERSATION_ID", "agy"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub pid: u32,
    pub agent: Agent,
    pub folder: Option<PathBuf>,
    pub model: Option<String>,
    pub account: Option<String>,
    pub brief: Option<PathBuf>,
    pub resumes: Option<String>,
    pub task: Option<String>,
    pub started_ms: u64,
    pub caller: Option<(Agent, String)>,
    pub session: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Helper {
    pub lead: String,
    pub agent: Agent,
    pub model: Option<String>,
    pub task: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scan {
    pub jobs: Vec<Job>,
    pub syncing: bool,
    pub syncers: HashSet<String>,
    pub helpers: Vec<Helper>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Thinking,
    Typing,
    Scribbling,
    Calling,
    Staring,
    Broken,
    LeaningBack,
    Dozing,
    Sipping,
}

impl Mood {
    pub fn of(activity: Activity, doing: Option<&str>) -> Self {
        match activity {
            Activity::NeedsYou => Self::Calling,
            Activity::Failed => Self::Broken,
            Activity::Stalled => Self::Staring,
            Activity::Finished => Self::LeaningBack,
            Activity::Idle => Self::Dozing,
            Activity::Working => match doing.and_then(|doing| doing.split(' ').next()) {
                Some("Editing") => Self::Scribbling,
                Some("Running") => Self::Typing,
                _ => Self::Thinking,
            },
        }
    }

    pub fn busy(self) -> bool {
        matches!(
            self,
            Self::Thinking | Self::Typing | Self::Scribbling | Self::Calling
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Seat {
    pub id: Option<String>,
    pub agent: Option<Agent>,
    pub model: Option<String>,
    pub title: String,
    pub doing: Option<String>,
    pub mood: Mood,
    pub account: Option<String>,
    pub folder: Option<PathBuf>,
    pub since_ms: u64,
    pub context_tokens: Option<u64>,
    pub helpers: Vec<Helper>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Council {
    pub head: Option<Seat>,
    pub guests: Vec<Seat>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub councils: Vec<Council>,
    pub book: Vec<Seat>,
    pub lounge: Vec<Seat>,
    pub bar: Vec<Seat>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Past {
    pub caller: SessionRecord,
    pub guests: Vec<SessionRecord>,
}

#[derive(Default)]
pub struct History {
    read: HashMap<PathBuf, Invited>,
}

#[derive(Default)]
struct Invited {
    updated_ms: u64,
    to: u64,
    ids: Vec<String>,
}

pub fn convening(live: &[LiveSession]) -> bool {
    live.iter().any(|session| {
        session.headless && session.activity == Activity::Working
            || session.activity == Activity::Working
                && session
                    .doing
                    .as_ref()
                    .is_some_and(|doing| doing.contains(SCRIPT))
    })
}

pub fn sharing(session: &LiveSession) -> bool {
    matches!(session.activity, Activity::Working | Activity::NeedsYou)
        && [Some(&session.title), session.doing.as_ref()]
            .into_iter()
            .flatten()
            .any(|text| text.to_ascii_lowercase().contains("dotagents"))
}

fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    for character in line.chars() {
        match quote {
            Some(open) if character == open => quote = None,
            None if character == '"' || character == '\'' => quote = Some(character),
            None if character.is_whitespace() => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            _ => word.push(character),
        }
    }
    words.push(word);
    words.retain(|word| !word.is_empty());
    words
}

fn job(command_line: &str, pid: u32, started_ms: u64) -> Option<Job> {
    let (_, arguments) = command_line.split_once(SCRIPT)?;
    let words = words(arguments.trim_start_matches(['"', '\'']));
    let value = |name: &str| {
        let at = words
            .iter()
            .position(|word| word.eq_ignore_ascii_case(name))?;
        words.get(at + 1).cloned()
    };
    Some(Job {
        pid,
        agent: Agent::from_key(&value("-Agent")?.to_ascii_lowercase())?,
        folder: value("-WorkingDirectory").map(PathBuf::from),
        model: value("-Model"),
        account: value("-Account"),
        brief: value("-PromptFile").map(PathBuf::from),
        resumes: value("-ResumeSessionId"),
        task: None,
        started_ms,
        caller: None,
        session: None,
    })
}

fn caller(environment: &[(String, String)], nearest: Option<Agent>) -> Option<(Agent, String)> {
    let known = |agent: Agent, name: &str| {
        environment
            .iter()
            .find(|(known, value)| known == name && !value.is_empty())
            .map(|(_, value)| (agent, value.clone()))
    };
    let mut found = CALLERS
        .iter()
        .filter_map(|&(agent, name, _)| known(agent, name));
    let first = found.next()?;
    Some(
        std::iter::once(first.clone())
            .chain(found)
            .find(|(agent, _)| Some(*agent) == nearest)
            .unwrap_or(first),
    )
}

fn nearest_agent(processes: &[process::Process], from: u32) -> Option<Agent> {
    let mut at = from;
    for _ in 0..12 {
        let parent = processes.iter().find(|known| known.pid == at)?.parent;
        let name = &processes.iter().find(|known| known.pid == parent)?.name;
        if let Some((agent, ..)) = CALLERS.iter().find(|(.., exe)| exe == name) {
            return Some(*agent);
        }
        at = parent;
    }
    None
}

fn claude_child(processes: &[process::Process], parent: u32, sessions: &Path) -> Option<String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Running {
        session_id: String,
    }
    let mut family = vec![parent];
    let mut next = 0;
    while let Some(&at) = family.get(next) {
        next += 1;
        for child in processes.iter().filter(|child| child.parent == at) {
            if family.contains(&child.pid) {
                continue;
            }
            if child.name == "claude"
                && let Ok(bytes) = fs::read(sessions.join(format!("{}.json", child.pid)))
                && let Ok(running) = serde_json::from_slice::<Running>(&bytes)
            {
                return Some(running.session_id);
            }
            family.push(child.pid);
        }
    }
    None
}

pub fn scan(home: &Path, leads: &[(String, PathBuf)]) -> Scan {
    let processes = process::all();
    let mut scan = Scan::default();
    for shell in processes
        .iter()
        .filter(|process| matches!(process.name.as_str(), "pwsh" | "powershell"))
    {
        let Some(details) = process::details(shell.pid) else {
            continue;
        };
        let lower = details.command_line.to_ascii_lowercase();
        let called = || caller(&details.environment, nearest_agent(&processes, shell.pid));
        if lower.contains("dotagents") && lower.contains("sync.ps1") {
            scan.syncing = true;
            scan.syncers.extend(called().map(|(_, id)| id));
        }
        if let Some(mut job) = job(&details.command_line, shell.pid, details.started_ms) {
            job.caller = called();
            job.task = job
                .brief
                .as_ref()
                .and_then(|brief| fs::read_to_string(brief).ok())
                .and_then(|brief| text::title(&brief));
            job.session = job.resumes.clone().or_else(|| {
                claude_child(
                    &processes,
                    shell.pid,
                    &home.join(".claude").join("sessions"),
                )
            });
            scan.jobs.push(job);
        }
    }
    scan.jobs.sort_by_key(|job| (job.started_ms, job.pid));
    for (lead, transcript) in leads {
        scan.helpers.extend(helpers(lead, transcript));
    }
    scan
}

fn helpers(lead: &str, transcript: &Path) -> Vec<Helper> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Meta {
        agent_type: Option<String>,
        description: Option<String>,
        model: Option<String>,
    }
    let mut found = fs::read_dir(transcript.with_extension("").join("subagents"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let quiet = entry.metadata().ok()?.modified().ok()?.elapsed().ok();
            (path.extension()? == "jsonl"
                && quiet.is_none_or(|quiet| quiet < HELPER_QUIET)
                && !ended(&path))
            .then_some(path)
        })
        .collect::<Vec<_>>();
    found.sort();
    found
        .into_iter()
        .filter_map(|path| {
            let meta = fs::read(path.with_extension("meta.json")).ok()?;
            let meta = serde_json::from_slice::<Meta>(&meta).ok()?;
            Some(Helper {
                lead: lead.to_owned(),
                agent: Agent::Claude,
                model: meta.model,
                task: meta
                    .description
                    .or(meta.agent_type)
                    .unwrap_or_else(|| "Helping".to_owned()),
            })
        })
        .collect()
}

fn ended(transcript: &Path) -> bool {
    let tail = || -> std::io::Result<Vec<u8>> {
        let mut file = File::open(transcript)?;
        let length = file.metadata()?.len();
        file.seek(SeekFrom::Start(length.saturating_sub(TAIL)))?;
        let mut tail = Vec::new();
        file.read_to_end(&mut tail)?;
        Ok(tail)
    };
    tail().is_ok_and(|tail| {
        String::from_utf8_lossy(&tail)
            .lines()
            .next_back()
            .is_some_and(|last| last.contains(r#""stop_reason":"end_turn""#))
    })
}

fn same_folder(a: &Path, b: &Path) -> bool {
    let plain = |path: &Path| {
        folded(
            path.to_string_lossy()
                .replace('/', MAIN_SEPARATOR_STR)
                .trim_end_matches(MAIN_SEPARATOR),
        )
    };
    plain(a) == plain(b)
}

fn seat(session: &LiveSession, record: Option<&SessionRecord>, helpers: &[Helper]) -> Seat {
    Seat {
        id: Some(session.id.clone()),
        agent: session.agent,
        model: session
            .model
            .clone()
            .or_else(|| record.and_then(|record| record.model.clone())),
        title: session.title.clone(),
        doing: session.doing.clone(),
        mood: Mood::of(session.activity, session.doing.as_deref()),
        account: session.account.clone(),
        folder: session.cwd.clone(),
        since_ms: session.since_ms,
        context_tokens: session.context_tokens,
        helpers: helpers
            .iter()
            .filter(|helper| helper.lead == session.id)
            .cloned()
            .collect(),
    }
}

fn kept(record: &SessionRecord, mood: Mood) -> Seat {
    Seat {
        id: Some(record.id.clone()),
        agent: Some(record.agent),
        model: record.model.clone(),
        title: record.title.clone(),
        doing: None,
        mood,
        account: None,
        folder: record.cwd.clone(),
        since_ms: record.updated_ms,
        context_tokens: None,
        helpers: Vec::new(),
    }
}

fn guest_session<'a>(
    job: &Job,
    live: &'a [LiveSession],
    taken: &HashSet<&str>,
) -> Option<&'a LiveSession> {
    let free = |session: &&LiveSession| {
        session.agent == Some(job.agent) && !taken.contains(session.id.as_str())
    };
    match &job.session {
        Some(id) => live.iter().filter(free).find(|session| session.id == *id),
        None => live
            .iter()
            .filter(free)
            .filter(|session| {
                session.headless
                    && session.since_ms + START_SLACK_MS >= job.started_ms
                    && session
                        .cwd
                        .as_deref()
                        .zip(job.folder.as_deref())
                        .is_some_and(|(a, b)| same_folder(a, b))
            })
            .min_by_key(|session| session.since_ms),
    }
}

fn guest_record<'a>(job: &Job, records: &'a [SessionRecord]) -> Option<&'a SessionRecord> {
    records.iter().find(|record| {
        record.agent == job.agent
            && match &job.session {
                Some(id) => record.id == *id,
                None => {
                    record.origin == Origin::Headless
                        && record.updated_ms >= job.started_ms
                        && record
                            .cwd
                            .as_deref()
                            .zip(job.folder.as_deref())
                            .is_some_and(|(a, b)| same_folder(a, b))
                }
            }
    })
}

pub fn scene(
    live: &[LiveSession],
    records: &[SessionRecord],
    archived: impl Fn(&SessionRecord) -> bool,
    scan: &Scan,
    now: u64,
) -> Scene {
    let record = |id: &str| records.iter().find(|record| record.id == id);
    let here = |session: &LiveSession| seat(session, record(&session.id), &scan.helpers);
    let mut taken = HashSet::new();
    let mut scene = Scene::default();
    let mut callers = Vec::<Option<&str>>::new();
    for job in &scan.jobs {
        let caller = job.caller.as_ref().map(|(_, id)| id.as_str());
        let at = match callers.iter().position(|known| *known == caller) {
            Some(at) => at,
            None => {
                let head = job.caller.as_ref().map(|(agent, id)| {
                    match live.iter().find(|session| session.id == *id) {
                        Some(session) => {
                            taken.insert(session.id.as_str());
                            here(session)
                        }
                        None => match record(id) {
                            Some(record) => kept(record, Mood::Thinking),
                            None => Seat {
                                id: None,
                                agent: Some(*agent),
                                model: None,
                                title: "Called this council".to_owned(),
                                doing: None,
                                mood: Mood::Thinking,
                                account: None,
                                folder: job.folder.clone(),
                                since_ms: job.started_ms,
                                context_tokens: None,
                                helpers: Vec::new(),
                            },
                        },
                    }
                });
                callers.push(caller);
                scene.councils.push(Council {
                    head,
                    guests: Vec::new(),
                });
                callers.len() - 1
            }
        };
        let mut guest = match guest_session(job, live, &taken) {
            Some(session) => {
                taken.insert(session.id.as_str());
                here(session)
            }
            None => {
                let record = guest_record(job, records);
                Seat {
                    id: record.map(|record| record.id.clone()),
                    agent: Some(job.agent),
                    model: record.and_then(|record| record.model.clone()),
                    title: record.map_or_else(
                        || format!("Asked {}", job.agent.name()),
                        |record| record.title.clone(),
                    ),
                    doing: None,
                    mood: Mood::Thinking,
                    account: None,
                    folder: job.folder.clone(),
                    since_ms: job.started_ms,
                    context_tokens: None,
                    helpers: Vec::new(),
                }
            }
        };
        if let Some(task) = &job.task {
            guest.title = task.clone();
        }
        guest.model = guest.model.or_else(|| job.model.clone());
        guest.account = guest.account.or_else(|| job.account.clone());
        scene.councils[at].guests.push(guest);
    }
    let shared = live
        .iter()
        .filter(|session| !taken.contains(session.id.as_str()))
        .filter(|session| sharing(session) || scan.syncers.contains(&session.id))
        .collect::<Vec<_>>();
    if scan.syncing || !shared.is_empty() {
        for agent in Agent::ALL {
            let mut family = shared
                .iter()
                .filter(|session| session.agent == Some(agent))
                .peekable();
            if family.peek().is_none() {
                scene.book.push(Seat {
                    id: None,
                    agent: Some(agent),
                    model: None,
                    title: agent.name().to_owned(),
                    doing: Some("Reads the same rules and skills".to_owned()),
                    mood: Mood::Sipping,
                    account: None,
                    folder: None,
                    since_ms: 0,
                    context_tokens: None,
                    helpers: Vec::new(),
                });
            }
            for session in family {
                taken.insert(session.id.as_str());
                scene.book.push(here(session));
            }
        }
    }
    scene.lounge = live
        .iter()
        .filter(|session| !taken.contains(session.id.as_str()))
        .map(here)
        .collect();
    scene.bar = records
        .iter()
        .filter(|record| {
            record.origin != Origin::Headless
                && !archived(record)
                && now.saturating_sub(record.updated_ms) < BAR_MS
                && !live.iter().any(|session| session.id == record.id)
                && !scan
                    .jobs
                    .iter()
                    .any(|job| job.caller.as_ref().is_some_and(|(_, id)| *id == record.id))
        })
        .take(BAR_KEPT)
        .map(|record| {
            let mood = if now.saturating_sub(record.updated_ms) < AWAKE_MS {
                Mood::Sipping
            } else {
                Mood::Dozing
            };
            kept(record, mood)
        })
        .collect();
    scene
}

fn invited(transcript: &str) -> Vec<String> {
    let mut found = Vec::<String>::new();
    for trailer in transcript.split("[agent=").skip(1) {
        let Some((agent, rest)) = trailer.split_once(" session=") else {
            continue;
        };
        if Agent::from_key(agent).is_none() {
            continue;
        }
        let id = rest
            .chars()
            .take_while(|c| c.is_ascii_hexdigit() || *c == '-')
            .collect::<String>();
        if id.len() == 36 && !found.contains(&id) {
            found.push(id);
        }
    }
    found
}

impl Invited {
    fn follow(&mut self, transcript: &Path) -> io::Result<()> {
        let mut file = File::open(transcript)?;
        if file.metadata()?.len() < self.to {
            self.to = 0;
            self.ids.clear();
        }
        file.seek(SeekFrom::Start(self.to))?;
        let mut lines = BufReader::new(file);
        let mut line = Vec::new();
        while lines.read_until(b'\n', &mut line)? > 0 && line.ends_with(b"\n") {
            self.to += line.len() as u64;
            for id in invited(&String::from_utf8_lossy(&line)) {
                if !self.ids.contains(&id) {
                    self.ids.push(id);
                }
            }
            line.clear();
        }
        Ok(())
    }
}

impl History {
    pub fn past(&mut self, records: &[SessionRecord], now: u64) -> Vec<Past> {
        let mut past = Vec::new();
        for caller in records.iter().filter(|record| {
            record.origin != Origin::Headless && now.saturating_sub(record.updated_ms) < PAST_MS
        }) {
            let read = self.read.entry(caller.transcript.clone()).or_default();
            if read.updated_ms != caller.updated_ms && read.follow(&caller.transcript).is_ok() {
                read.updated_ms = caller.updated_ms;
            }
            let guests = read
                .ids
                .iter()
                .filter_map(|id| {
                    records
                        .iter()
                        .find(|record| record.id == *id && record.origin == Origin::Headless)
                })
                .cloned()
                .collect::<Vec<_>>();
            if !guests.is_empty() {
                past.push(Past {
                    caller: caller.clone(),
                    guests,
                });
                if past.len() == PAST_KEPT {
                    break;
                }
            }
        }
        past
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 10 * 86_400_000;

    fn live(id: &str, agent: Agent, activity: Activity) -> LiveSession {
        LiveSession {
            id: id.to_owned(),
            agent: Some(agent),
            activity,
            title: id.to_owned(),
            cwd: Some(PathBuf::from(r"C:\work")),
            branch: None,
            doing: None,
            model: None,
            account: None,
            since_ms: NOW,
            context_tokens: None,
            tasks: (0, 0),
            headless: false,
            beacon: None,
        }
    }

    fn record(id: &str, origin: Origin, updated_ms: u64) -> SessionRecord {
        SessionRecord {
            id: id.to_owned(),
            agent: Agent::Claude,
            title: id.to_owned(),
            cwd: Some(PathBuf::from(r"C:\work")),
            branch: None,
            model: None,
            updated_ms,
            origin,
            archived: false,
            transcript: PathBuf::new(),
            tally: Default::default(),
        }
    }

    fn asked(agent: Agent, caller: &str) -> Job {
        let mut job = job(
            &format!(
                r#"pwsh -File Invoke-Agent.ps1 -Agent {} -WorkingDirectory C:\work"#,
                agent.key()
            ),
            1,
            NOW,
        )
        .unwrap();
        job.caller = Some((Agent::Claude, caller.to_owned()));
        job
    }

    #[test]
    fn a_delegated_job_is_read_from_its_command_line() {
        let found = job(
            r#""C:\Program Files\PowerShell\7\pwsh.exe" -NoProfile -File "C:\home\.agents\skills\delegate\Invoke-Agent.ps1" -Agent codex -PromptFile "C:\temp\the brief.md" -WorkingDirectory C:/work -AllowEdits -Model gpt-6"#,
            7,
            5,
        )
        .unwrap();
        assert_eq!(
            (found.agent, found.pid, found.model.as_deref()),
            (Agent::Codex, 7, Some("gpt-6"))
        );
        assert_eq!(found.brief, Some(PathBuf::from(r"C:\temp\the brief.md")));
        assert_eq!(found.folder, Some(PathBuf::from("C:/work")));
        let quoted = job(
            r#"pwsh -Command "& '.\Invoke-Agent.ps1' -Agent claude -Account Sam""#,
            1,
            0,
        )
        .unwrap();
        assert_eq!(quoted.account.as_deref(), Some("Sam"));
        assert_eq!(job("pwsh -NoProfile -File other.ps1", 1, 0), None);
    }

    #[test]
    fn the_caller_is_the_agent_nearest_the_job() {
        let environment = [
            ("CLAUDE_CODE_SESSION_ID".to_owned(), "outer".to_owned()),
            ("CODEX_THREAD_ID".to_owned(), "inner".to_owned()),
        ];
        assert_eq!(
            caller(&environment, Some(Agent::Codex)),
            Some((Agent::Codex, "inner".to_owned()))
        );
        assert_eq!(
            caller(&environment, None),
            Some((Agent::Claude, "outer".to_owned()))
        );
        assert_eq!(caller(&[], Some(Agent::Claude)), None);
    }

    #[test]
    fn the_caller_heads_the_table_and_the_invited_sit_around_it() {
        let mut review = live("review", Agent::Codex, Activity::Working);
        review.headless = true;
        let sessions = [
            live("lead", Agent::Claude, Activity::Working),
            review,
            live("other", Agent::Claude, Activity::Idle),
        ];
        let scan = Scan {
            jobs: vec![
                asked(Agent::Codex, "lead"),
                asked(Agent::Antigravity, "lead"),
            ],
            ..Scan::default()
        };
        let scene = scene(&sessions, &[], |_| false, &scan, NOW);
        assert_eq!(scene.councils.len(), 1);
        let council = &scene.councils[0];
        assert_eq!(council.head.as_ref().unwrap().id.as_deref(), Some("lead"));
        assert_eq!(
            council
                .guests
                .iter()
                .map(|seat| seat.id.as_deref())
                .collect::<Vec<_>>(),
            [Some("review"), None]
        );
        assert_eq!(scene.lounge.len(), 1);
        assert_eq!(scene.lounge[0].mood, Mood::Dozing);
    }

    #[test]
    fn using_the_shared_setup_puts_all_three_families_around_one_book() {
        let mut syncing = live("sync", Agent::Codex, Activity::Working);
        syncing.doing = Some(r"Running & C:\home\dotagents\sync.ps1".to_owned());
        let scene = scene(&[syncing], &[], |_| false, &Scan::default(), NOW);
        assert_eq!(
            scene
                .book
                .iter()
                .map(|seat| (seat.agent, seat.id.is_some()))
                .collect::<Vec<_>>(),
            [
                (Some(Agent::Claude), false),
                (Some(Agent::Codex), true),
                (Some(Agent::Antigravity), false)
            ]
        );
        assert!(scene.lounge.is_empty());
    }

    #[test]
    fn recent_sessions_wait_at_the_bar_and_older_ones_sleep() {
        let records = [
            record("fresh", Origin::Terminal, NOW - 1_000),
            record("old", Origin::Terminal, NOW - AWAKE_MS - 1),
            record("job", Origin::Headless, NOW),
            record("gone", Origin::Terminal, NOW - BAR_MS - 1),
        ];
        let scene = scene(&[], &records, |_| false, &Scan::default(), NOW);
        assert_eq!(
            scene.bar.iter().map(|seat| seat.mood).collect::<Vec<_>>(),
            [Mood::Sipping, Mood::Dozing]
        );
    }

    #[test]
    fn past_councils_come_from_the_answers_in_the_callers_transcript() {
        let id = "0198c1d2-1111-7000-8000-000000000001";
        assert_eq!(
            invited(&format!(
                r#"{{"content":"fine\n[agent=codex session={id}]\n[agent=$Agent session=$session] [agent=claude session={id} account=Sam]"}}"#
            )),
            [id]
        );
    }

    #[test]
    fn what_a_session_is_doing_sets_its_pose() {
        assert_eq!(
            Mood::of(Activity::Working, Some("Editing a.rs")),
            Mood::Scribbling
        );
        assert_eq!(
            Mood::of(Activity::Working, Some("Running npm test")),
            Mood::Typing
        );
        assert_eq!(Mood::of(Activity::Working, None), Mood::Thinking);
        assert_eq!(Mood::of(Activity::NeedsYou, None), Mood::Calling);
    }
}
