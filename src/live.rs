use crate::agents::accounts;
use crate::agents::limits::{self, Limits};
use crate::agents::transcript::{self, Entry};
use crate::agents::{Agent, Left};
use crate::alerts::FINISHED;
use crate::beacon::{Host, Source};
use crate::mailbox::Mailbox;
use crate::standing::{Doing, Standing};
use crate::system::{self, is_running};
use crate::{files, wsl};
use beacon_core::prompts::{PromptPath, PromptStatus, prompt_path};
use beacon_core::session::display_title;
use beacon_core::{
    ControlClient, LiveConfig, Notice, PendingDecision, PermissionKind, Provider, Session,
    SessionState, SessionUsage, Snapshot, UsageStatus,
};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, Thread};
use std::time::Duration;

const RETRY: Duration = Duration::from_secs(5);
const HAND_OVER: Duration = Duration::from_millis(300);
const LAST_BYTES: u64 = 256 * 1024;
const LAST_CHARS: usize = 200;
const TELLING: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Activity {
    NeedsYou,
    Failed,
    Stalled,
    Working,
    Waiting,
    Finished,
    Idle,
}

impl Activity {
    pub fn label(self) -> &'static str {
        match self {
            Self::NeedsYou => "Needs you",
            Self::Failed => "Failed",
            Self::Stalled => "Stalled",
            Self::Working => "Working",
            Self::Waiting => "Waiting",
            Self::Finished => "Finished",
            Self::Idle => "Idle",
        }
    }

    pub fn goes_on(self) -> bool {
        matches!(self, Self::Working | Self::Waiting)
    }

    pub fn told_outside(self) -> &'static str {
        match self {
            Self::Waiting => Self::Working.label(),
            activity => activity.label(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LiveSession {
    pub id: String,
    pub agent: Option<Agent>,
    pub activity: Activity,
    pub title: String,
    pub cwd: Option<PathBuf>,
    pub branch: Option<String>,
    pub doing: Option<String>,
    pub model: Option<String>,
    pub account: Option<String>,
    pub since_ms: u64,
    pub context_tokens: Option<u64>,
    pub tasks: (u32, u32),
    pub headless: bool,
    pub beacon: Option<InBeacon>,
    pub wsl: Option<InWsl>,
    pub lattice: Option<InLattice>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InLattice {
    pub standing: Option<Standing>,
    pub needs: Option<&'static str>,
    pub about: Option<String>,
    pub is_alone: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct InWsl {
    pub needs: Option<&'static str>,
    pub quiet: bool,
}

impl LiveSession {
    pub fn show_in(&mut self, front: &str, quiet: bool) {
        let shown = self.title.chars().count() >= TELLING && front.contains(&self.title);
        if shown && self.activity == Activity::Finished {
            self.activity = Activity::Idle;
        }
        if let Some(inside) = &mut self.wsl {
            inside.quiet = quiet || shown;
        }
    }

    pub fn pid(&self) -> Option<u32> {
        self.beacon.as_ref()?.pid
    }

    pub fn is_told_by_beacon(&self) -> bool {
        let beacon = self.beacon.as_ref();
        beacon.is_some_and(|beacon| !beacon.is_only_listed)
    }

    pub fn turn(&self) -> Activity {
        if self.beacon.as_ref().is_some_and(|beacon| beacon.starting) {
            Activity::Idle
        } else {
            self.activity
        }
    }

    pub fn shown(&self) -> Activity {
        self.standing().doing.activity()
    }

    pub fn standing(&self) -> Standing {
        let beacon = self.beacon.as_ref();
        let told = [
            self.lattice
                .as_ref()
                .and_then(|here| here.standing.as_ref()),
            beacon.and_then(|beacon| beacon.now.standing.as_ref()),
        ];
        let mut told = told.into_iter().flatten();
        let known = told.find(|standing| standing.doing.is_of(self.activity));
        known
            .cloned()
            .unwrap_or_else(|| Standing::new(self.activity, self.since_ms))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct InBeacon {
    pub key: String,
    pub pid: Option<u32>,
    pub is_only_listed: bool,
    pub starting: bool,
    pub needs: Option<&'static str>,
    pub alerting: bool,
    pub snoozed_until_ms: Option<u64>,
    pub path: Option<PromptPath>,
    pub queued: Vec<(u64, String)>,
    pub undelivered: Option<String>,
    pub asks: Option<String>,
    pub usage: Option<SessionUsage>,
    pub took_ms: Option<u64>,
    pub result: Option<String>,
    pub now: Now,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Now {
    pub attention: bool,
    pub in_view: bool,
    pub task: Option<String>,
    pub step: Option<String>,
    pub command: Option<String>,
    pub mode: Option<String>,
    pub helpers: u32,
    pub background: u32,
    pub compacting: bool,
    pub standing: Option<Standing>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Live {
    pub source: Source,
    pub app_open: bool,
    pub problem: Option<String>,
    pub config: Option<LiveConfig>,
    pub sessions: Vec<LiveSession>,
    pub hidden: Vec<LiveSession>,
    pub ended: usize,
    pub quiet_until_ms: Option<u64>,
    pub notices: Vec<Notice>,
    pub requests: Vec<PendingDecision>,
    pub limits: Option<Limits>,
}

impl Live {
    pub fn alerts(&self) -> bool {
        let is_told = |session: &LiveSession| session.wsl.is_some() || session.lattice.is_some();
        self.config.is_some() || self.sessions.iter().any(is_told)
    }

    pub fn asking(&self, key: &str) -> Option<&LiveSession> {
        self.sessions.iter().chain(&self.hidden).find(|session| {
            session
                .beacon
                .as_ref()
                .is_some_and(|beacon| beacon.key == key)
        })
    }
}

pub struct Watcher {
    thread: Thread,
    active: Arc<AtomicBool>,
    followed: Arc<AtomicBool>,
}

impl Watcher {
    pub fn start(
        home: PathBuf,
        beacon: PathBuf,
        host: Arc<Host>,
        left: Left,
    ) -> (Self, Mailbox<Live>) {
        let updates = Mailbox::new();
        let outbox = updates.clone();
        let active = Arc::new(AtomicBool::new(true));
        let watching = active.clone();
        let followed = Arc::<AtomicBool>::default();
        let following = followed.clone();
        let handle = thread::Builder::new()
            .name("live".to_owned())
            .spawn(move || {
                let mut last = Live::default();
                let mut lost = false;
                loop {
                    let problem = host.start().err();
                    if host.listens()
                        && let Ok(replies) =
                            ControlClient::connect(&beacon).and_then(ControlClient::subscribe)
                    {
                        let source = host.source();
                        let own_name = accounts::claude_own_name(&home);
                        let mut notices = Vec::new();
                        for reply in replies.map_while(Result::ok).take_while(|_| host.listens()) {
                            notices.extend(reply.notices);
                            if let Some(snapshot) = reply.snapshot {
                                let next = Live {
                                    notices: notices.clone(),
                                    ..from_beacon(snapshot, source, own_name.as_deref(), &home)
                                };
                                publish(next, &mut last, &outbox);
                            }
                        }
                        host.stopped();
                        lost = true;
                        thread::park_timeout(HAND_OVER);
                        continue;
                    }
                    if watching.load(Ordering::Relaxed)
                        || following.load(Ordering::Relaxed)
                        || std::mem::take(&mut lost)
                    {
                        let next = if left.out(Agent::Claude) {
                            Live::default()
                        } else {
                            without_beacon(&home, problem)
                        };
                        publish(next, &mut last, &outbox);
                    }
                    thread::park_timeout(RETRY);
                }
            })
            .expect("the live thread starts");
        (
            Self {
                thread: handle.thread().clone(),
                active,
                followed,
            },
            updates,
        )
    }

    pub fn set_active(&self, active: bool) {
        if !self.active.swap(active, Ordering::Relaxed) && active {
            self.wake();
        }
    }

    pub fn follow(&self, followed: bool) {
        if !self.followed.swap(followed, Ordering::Relaxed) && followed {
            self.wake();
        }
    }

    pub fn wake(&self) {
        self.thread.unpark();
    }
}

fn publish(next: Live, last: &mut Live, outbox: &Mailbox<Live>) {
    if next != *last {
        outbox.replace(next.clone());
        *last = next;
    }
}

fn has_moved_on(session: &Session, running: &[&Session], home: &Path) -> bool {
    let Some(pid) = session.claude_pid else {
        return false;
    };
    let mut beside = running
        .iter()
        .filter(|other| other.claude_pid == Some(pid) && other.session_id != session.session_id)
        .peekable();
    beside.peek().is_some()
        && session_of(home, pid).is_some_and(|now| beside.any(|other| other.session_id == now))
}

fn from_beacon(snapshot: Snapshot, source: Source, own_name: Option<&str>, home: &Path) -> Live {
    let running = snapshot.sessions.iter();
    let running = running.filter(|session| session.state != SessionState::Ended);
    let running = running.collect::<Vec<_>>();
    let [sessions, hidden] = [false, true].map(|dismissed| {
        let mut sessions = running
            .iter()
            .filter(|session| {
                session.dismissed == dismissed && !has_moved_on(session, &running, home)
            })
            .map(|session| {
                let mut live = live_session(session, own_name);
                live.headless |= session.limited
                    && session
                        .claude_pid
                        .and_then(|pid| its_file(home, pid))
                        .is_some_and(|running| running.is_headless());
                let mut asked = snapshot
                    .pending
                    .iter()
                    .filter(|request| request.session_id == session.session_id);
                if let (Some(only), None) = (asked.next(), asked.next())
                    && only.kind == PermissionKind::Tool
                    && let Some(standing) = live
                        .beacon
                        .as_mut()
                        .and_then(|beacon| beacon.now.standing.as_mut())
                        .filter(|standing| matches!(standing.doing, Doing::Permission(_)))
                {
                    standing.doing = Doing::permission(&only.tool_name, &only.tool_input);
                }
                live
            })
            .collect::<Vec<_>>();
        sort(&mut sessions);
        sessions
    });
    Live {
        source,
        app_open: system::beacon_is_open(),
        problem: None,
        config: Some(snapshot.config),
        sessions,
        hidden,
        ended: snapshot.ended_count,
        quiet_until_ms: snapshot.snoozed_until_ms,
        notices: Vec::new(),
        limits: snapshot
            .account_usage
            .as_ref()
            .and_then(limits::from_beacon),
        requests: snapshot.pending,
    }
}

fn waits(session: &Session) -> bool {
    let ended = session.turn_ended_ms;
    session.overlays.background_tasks > 0
        && session.step_current.is_none()
        && (session.state == SessionState::Stalled
            || session.state == SessionState::Working
                && ended.is_some_and(|ended| session.last_event_ms <= ended))
}

fn standing(session: &Session, activity: Activity) -> Standing {
    let overlays = &session.overlays;
    let doing = match session.state {
        _ if activity == Activity::Waiting => {
            if overlays.subagents == overlays.background_tasks {
                Doing::ForAgents(vec![String::new(); overlays.subagents as usize])
            } else {
                Doing::Waiting
            }
        }
        SessionState::NeedsPermission => Doing::Permission(String::new()),
        SessionState::NeedsAnswer | SessionState::NeedsMcpInput => Doing::Question,
        SessionState::NeedsPlanApproval => Doing::Plan,
        SessionState::Starting => Doing::Starting,
        SessionState::Working if overlays.compacting => Doing::Summarising,
        SessionState::Working => session
            .step_current
            .as_ref()
            .map_or(Doing::Working, |step| {
                let command = session.command_current.as_deref();
                Doing::of_step(step.kind, &step.label, command, overlays.subagents)
            }),
        SessionState::Idle if session.activity.as_deref() == Some("Turn interrupted") => {
            Doing::Stopped
        }
        SessionState::Idle if session.turn_ended_ms.is_some() => Doing::Finished,
        _ => activity.into(),
    };
    Standing {
        since_ms: match (&doing, activity) {
            (_, Activity::Stalled) => session.last_event_ms,
            (Doing::Working, _) => session.turn_started_ms.unwrap_or(session.last_event_ms),
            (Doing::Finished | Doing::Stopped | Doing::Failed(_), _) | (_, Activity::Waiting) => {
                session.turn_ended_ms.unwrap_or(session.last_event_ms)
            }
            _ => 0,
        },
        took_ms: session
            .turn_ended_ms
            .zip(session.turn_started_ms)
            .map(|(ended, started)| ended.saturating_sub(started)),
        doing,
    }
}

fn title(session: &Session) -> String {
    let title = display_title(session);
    let is_listed = session.listed_name.as_deref().map(str::trim) == Some(&title);
    let is_named = [&session.title, &session.ai_title, &session.last_prompt]
        .into_iter()
        .flatten()
        .any(|name| !name.trim().is_empty());
    match Agent::from_provider(session.provider) {
        Some(agent) if !is_named && !is_listed => agent.unnamed(),
        _ => title,
    }
}

pub fn live_session(session: &Session, own_name: Option<&str>) -> LiveSession {
    let activity = match session.state {
        state if state.needs_input() => Activity::NeedsYou,
        _ if waits(session) => Activity::Waiting,
        SessionState::Error => Activity::Failed,
        SessionState::Stalled => Activity::Stalled,
        SessionState::Starting | SessionState::Working => Activity::Working,
        SessionState::Done => Activity::Finished,
        _ => Activity::Idle,
    };
    let resting = matches!(activity, Activity::Finished | Activity::Idle);
    let (step, said) = (&session.activity, &session.last_message_preview);
    let doing = if resting {
        said.as_ref().or(step.as_ref())
    } else {
        step.as_ref()
            .or(session.last_error.as_ref())
            .or(said.as_ref())
    };
    LiveSession {
        id: match session.provider {
            Provider::Claude => session.session_id.clone(),
            _ => session
                .session_id
                .rsplit(':')
                .next()
                .unwrap_or(&session.session_id)
                .to_owned(),
        },
        agent: Agent::from_provider(session.provider),
        activity,
        title: title(session),
        cwd: session.cwd.as_ref().map(PathBuf::from),
        branch: session.branch.clone(),
        doing: doing.map(|doing| doing.split_whitespace().collect::<Vec<_>>().join(" ")),
        model: session.model.clone(),
        account: session
            .account
            .clone()
            .filter(|account| !account.eq_ignore_ascii_case("default"))
            .filter(|account| own_name != Some(account)),
        since_ms: session
            .turn_started_ms
            .filter(|_| !resting)
            .unwrap_or(session.last_event_ms),
        context_tokens: session.usage.as_ref().map(|usage| usage.context_tokens),
        tasks: (session.tasks_completed, session.tasks_created),
        headless: session.unattended(),
        beacon: Some(InBeacon {
            key: session.session_id.clone(),
            pid: session.claude_pid,
            is_only_listed: session.limited,
            starting: session.state == SessionState::Starting,
            needs: needs(session.state).filter(|_| activity != Activity::Waiting),
            alerting: session.alerting,
            snoozed_until_ms: session.snoozed_until_ms,
            path: prompt_path(session),
            queued: session
                .prompts
                .iter()
                .filter(|prompt| prompt.status == PromptStatus::Queued)
                .map(|prompt| (prompt.id, prompt.preview.clone()))
                .collect(),
            undelivered: session
                .prompts
                .last()
                .filter(|prompt| prompt.status == PromptStatus::Failed)
                .and_then(|prompt| prompt.reason.clone()),
            asks: session
                .mcp_request
                .as_ref()
                .map(|asked| format!("{}: {}", asked.server, asked.message)),
            usage: session
                .usage
                .clone()
                .filter(|usage| usage.status == UsageStatus::Ok),
            took_ms: standing(session, activity).took_ms,
            result: said.as_deref().and_then(first_line),
            now: Now {
                attention: session.attention,
                in_view: session.in_view,
                task: session.task_current.clone(),
                step: session.step_current.as_ref().map(|step| step.label.clone()),
                command: session.command_current.clone(),
                mode: session
                    .permission_mode
                    .clone()
                    .filter(|mode| mode != "default"),
                helpers: session.overlays.subagents,
                background: session.overlays.background_tasks,
                compacting: session.overlays.compacting,
                standing: Some(standing(session, activity)),
            },
        }),
        wsl: None,
        lattice: None,
    }
}

fn needs(state: SessionState) -> Option<&'static str> {
    match state {
        SessionState::NeedsPermission => Some("needs permission"),
        SessionState::NeedsAnswer => Some("has a question"),
        SessionState::NeedsPlanApproval => Some("wants plan approval"),
        SessionState::NeedsMcpInput => Some("needs input"),
        SessionState::Error => Some("hit an API error"),
        SessionState::Stalled => Some("isn't responding"),
        SessionState::Done => Some("finished"),
        _ => None,
    }
}

pub fn sort(sessions: &mut [LiveSession]) {
    sessions.sort_by(|a, b| {
        a.activity
            .cmp(&b.activity)
            .then_with(|| b.since_ms.cmp(&a.since_ms))
            .then_with(|| a.id.cmp(&b.id))
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Running {
    pid: u32,
    proc_start: Option<String>,
    session_id: String,
    cwd: Option<String>,
    entrypoint: Option<String>,
    name: Option<String>,
    status: Option<String>,
    #[serde(default)]
    status_updated_at: u64,
}

impl Running {
    fn is_headless(&self) -> bool {
        let entry = self.entrypoint.as_ref();
        entry.is_some_and(|entry| entry.starts_with("sdk"))
    }

    fn is_the_one(&self) -> bool {
        is_the_one(self.pid, self.proc_start.as_deref())
    }
}

pub fn is_the_one(pid: u32, started: Option<&str>) -> bool {
    let known = started.zip(system::created(pid));
    known.is_none_or(|(started, created)| started == created.to_string())
}

fn without_beacon(home: &Path, problem: Option<String>) -> Live {
    let mut sessions = running(home).map(from_its_file).collect::<Vec<_>>();
    sort(&mut sessions);
    Live {
        problem,
        sessions,
        ..Live::default()
    }
}

fn from_its_file(running: Running) -> LiveSession {
    LiveSession {
        headless: running.is_headless(),
        activity: match running.status.as_deref() {
            Some("busy") => Activity::Working,
            Some("waiting") => Activity::NeedsYou,
            Some("shell") => Activity::Waiting,
            _ => Activity::Idle,
        },
        agent: Some(Agent::Claude),
        title: running.name.unwrap_or_else(|| Agent::Claude.unnamed()),
        id: running.session_id,
        cwd: running.cwd.map(PathBuf::from),
        branch: None,
        doing: None,
        model: None,
        account: None,
        since_ms: running.status_updated_at,
        context_tokens: None,
        tasks: (0, 0),
        beacon: None,
        wsl: None,
        lattice: None,
    }
}

pub fn in_wsl(distro: &str, home: &Path) -> Vec<LiveSession> {
    let mut sessions = recorded(home)
        .filter(|running| wsl::is_running(distro, running.pid, running.proc_start.as_deref()))
        .map(|running| {
            let session = from_its_file(running);
            LiveSession {
                cwd: session
                    .cwd
                    .map(|cwd| wsl::unc(distro, &cwd.to_string_lossy())),
                wsl: Some(InWsl::default()),
                ..session
            }
        })
        .collect::<Vec<_>>();
    sort(&mut sessions);
    sessions
}

pub fn last_words(home: &Path, id: &str, activity: Activity) -> Option<String> {
    let name = format!("{id}.jsonl");
    let path = accounts::claude_places(home, "projects")
        .iter()
        .flat_map(|projects| files::entries(projects))
        .map(|folder| folder.path().join(&name))
        .find(|path| path.is_file())?;
    let from = fs::metadata(&path).ok()?.len().saturating_sub(LAST_BYTES);
    let told = transcript::read(Agent::Claude, &path, from.max(1)).ok()?;
    last_of(told.entries, activity)
}

fn plain(text: &str) -> String {
    text.replace("**", "").replace('`', "")
}

pub fn first_line(text: &str) -> Option<String> {
    let text = plain(text);
    let mut lines = text.lines().map(|line| line.trim_matches(['#', ' ']));
    let first = lines.find(|line| !line.is_empty())?;
    Some(first.chars().take(LAST_CHARS).collect())
}

fn last_of(entries: Vec<Entry>, activity: Activity) -> Option<String> {
    let asks = activity == Activity::NeedsYou;
    let last = entries.into_iter().rev().find_map(|entry| match entry {
        Entry::Step(step) if asks => Some(step.line()),
        Entry::Reply(text) | Entry::Note(text) if !asks => Some(plain(&text)),
        _ => None,
    })?;
    let words = last.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(words.chars().take(LAST_CHARS).collect())
}

pub fn follow_in_wsl(
    before: &[LiveSession],
    now: &[LiveSession],
    baseline: bool,
) -> Vec<LiveSession> {
    now.iter()
        .cloned()
        .map(|mut session| {
            let old = before.iter().find(|old| old.id == session.id);
            let finished = session.activity == Activity::Idle
                && old.is_some_and(|old| match old.activity {
                    Activity::Working | Activity::Waiting => true,
                    Activity::Finished => old.since_ms == session.since_ms,
                    _ => false,
                });
            if finished {
                session.activity = Activity::Finished;
            }
            let needs = match session.activity {
                Activity::NeedsYou => Some("needs you"),
                Activity::Finished => Some(FINISHED),
                _ => None,
            };
            session.wsl = Some(InWsl {
                needs: needs.filter(|_| !baseline),
                quiet: false,
            });
            session
        })
        .collect()
}

pub fn claude_pids(home: &Path) -> Vec<u32> {
    running(home).map(|running| running.pid).collect()
}

fn its_file(home: &Path, pid: u32) -> Option<Running> {
    accounts::claude_places(home, "sessions")
        .iter()
        .filter_map(|sessions| files::json::<Running>(&sessions.join(format!("{pid}.json"))))
        .filter(Running::is_the_one)
        .max_by_key(|running| running.status_updated_at)
}

pub fn runner_of(home: &Path, id: &str) -> Option<(u32, Option<String>)> {
    let running = running(home).find(|running| running.session_id == id)?;
    Some((running.pid, running.entrypoint))
}

pub fn is_open(home: &Path, id: &str, pid: Option<u32>) -> bool {
    pid.is_some_and(is_running) || runner_of(home, id).is_some()
}

pub fn session_of(home: &Path, pid: u32) -> Option<String> {
    its_file(home, pid).map(|running| running.session_id)
}

fn running(home: &Path) -> impl Iterator<Item = Running> {
    recorded(home).filter(|running| is_running(running.pid) && running.is_the_one())
}

fn recorded(home: &Path) -> impl Iterator<Item = Running> {
    accounts::claude_places(home, "sessions")
        .into_iter()
        .flat_map(|sessions| files::with_ending(&sessions, "json"))
        .filter_map(|path| files::json(&path))
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Question {
    pub text: String,
    pub options: Vec<[String; 3]>,
    pub several: bool,
    pub is_optional: bool,
    pub is_fixed: bool,
    pub default: Vec<String>,
}

pub fn questions(request: &PendingDecision) -> Vec<Question> {
    if request.kind != PermissionKind::Question {
        return Vec::new();
    }
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    request.tool_input["questions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["question"].is_string())
        .map(|entry| Question {
            text: text(&entry["question"]),
            options: entry["options"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|option| option["label"].is_string())
                .map(|option| ["label", "description", "preview"].map(|part| text(&option[part])))
                .collect(),
            several: entry["multiSelect"] == true,
            is_optional: entry["optional"] == true,
            is_fixed: entry["fixed"] == true,
            default: entry["default"]
                .as_array()
                .into_iter()
                .flatten()
                .map(text)
                .collect(),
        })
        .collect()
}

pub fn answers(questions: &[Question], picked: &[Vec<String>]) -> Option<Map<String, Value>> {
    questions
        .iter()
        .zip(picked)
        .filter(|(question, picked)| !question.is_optional || !picked.is_empty())
        .map(|(question, picked)| {
            (!picked.is_empty()).then(|| (question.text.clone(), Value::from(picked.join(", "))))
        })
        .collect::<Option<Map<_, _>>>()
        .filter(|answers| {
            let can_be_empty = questions.iter().any(|question| question.is_optional);
            (can_be_empty || !answers.is_empty()) && picked.len() == questions.len()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::steps::Step;
    use beacon_core::progress::{CurrentStep, StepKind};
    use serde_json::json;

    fn session(id: &str, activity: Activity, since_ms: u64) -> LiveSession {
        LiveSession {
            id: id.to_owned(),
            agent: None,
            activity,
            title: String::new(),
            cwd: None,
            branch: None,
            doing: None,
            model: None,
            account: None,
            since_ms,
            context_tokens: None,
            tasks: (0, 0),
            headless: false,
            beacon: None,
            wsl: None,
            lattice: None,
        }
    }

    fn recorded_in(home: &Path, pid: u32, told: Value) {
        let sessions = home.join(".claude").join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        std::fs::create_dir_all(home.join(".claude").join("projects")).unwrap();
        let mut told = told;
        told["pid"] = pid.into();
        std::fs::write(sessions.join(format!("{pid}.json")), told.to_string()).unwrap();
    }

    fn told_by_beacon(sessions: Vec<Session>, home: &Path) -> Vec<(String, bool)> {
        let snapshot = Snapshot {
            sessions,
            ended_count: 0,
            pending: Vec::new(),
            resolved: Vec::new(),
            snoozed_until_ms: None,
            account_usage: None,
            config: LiveConfig {
                stall_minutes: 10,
                answer_unattended: false,
                clear_finished_minutes: 10,
            },
        };
        let live = from_beacon(snapshot, Source::default(), None, home);
        let mut told = live
            .sessions
            .into_iter()
            .map(|session| (session.id, session.headless))
            .collect::<Vec<_>>();
        told.sort();
        told
    }

    #[test]
    fn a_program_that_went_on_in_another_session_is_one_agent() {
        let home = std::env::temp_dir().join(format!("lattice-one-agent-{}", std::process::id()));
        recorded_in(&home, 7, json!({ "sessionId": "after" }));
        recorded_in(&home, 8, json!({ "sessionId": "beside" }));
        let running = |id: &str, pid| {
            let mut session = Session::new(id, 1);
            session.state = SessionState::Working;
            session.claude_pid = Some(pid);
            session
        };
        let one = |id: &str| (id.to_owned(), false);
        assert_eq!(
            told_by_beacon(
                vec![
                    running("before", 7),
                    running("after", 7),
                    running("beside", 8)
                ],
                &home
            ),
            [one("after"), one("beside")]
        );
        assert_eq!(
            told_by_beacon(vec![running("before", 7)], &home),
            [one("before")]
        );
        assert_eq!(
            told_by_beacon(vec![running("one", 9), running("two", 9)], &home),
            [one("one"), one("two")]
        );
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_side_question_that_beacon_found_listed_is_no_agent_of_its_own() {
        let home = std::env::temp_dir().join(format!("lattice-aside-{}", std::process::id()));
        recorded_in(
            &home,
            7,
            json!({ "sessionId": "aside", "entrypoint": "sdk-cli" }),
        );
        recorded_in(
            &home,
            8,
            json!({ "sessionId": "gate", "entrypoint": "cli" }),
        );
        let listed = |id: &str, pid| {
            let mut session = Session::new(id, 1);
            (session.limited, session.claude_pid) = (true, Some(pid));
            session
        };
        assert_eq!(
            told_by_beacon(vec![listed("aside", 7), listed("gate", 8)], &home),
            [("aside".to_owned(), true), ("gate".to_owned(), false)]
        );
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_program_that_is_gone_leaves_no_session_when_another_takes_its_number() {
        let home = std::env::temp_dir().join(format!("lattice-ghost-{}", std::process::id()));
        let own = std::process::id();
        let listed = |started: Option<String>| {
            recorded_in(
                &home,
                own,
                json!({ "sessionId": "gate", "procStart": started }),
            );
            let live = without_beacon(&home, None);
            (live.sessions.len(), session_of(&home, own))
        };
        let gate = Some("gate".to_owned());
        let started = system::created(own).map(|created| created.to_string());
        assert_eq!(listed(started), (1, gate.clone()));
        assert_eq!(listed(None), (1, gate));
        assert_eq!(listed(Some("1".to_owned())), (0, None));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_session_nobody_named_is_called_new_and_not_by_its_folder() {
        let mut session = Session::new("a", 1);
        session.cwd = Some("C:/work/orchard".to_owned());
        let told = |session: &Session| live_session(session, None).title;
        assert_eq!(told(&session), "New Claude Code session");
        session.last_prompt = Some("Prune the trees".to_owned());
        assert_eq!(told(&session), "Prune the trees");
        session.title = Some("Pruning".to_owned());
        assert_eq!(told(&session), "Pruning");
    }

    #[test]
    fn a_session_that_waits_for_its_background_work_is_not_stalled() {
        let told = |background_tasks| {
            let mut session = Session::new("a", 1);
            session.state = SessionState::Stalled;
            session.overlays.background_tasks = background_tasks;
            let live = live_session(&session, None);
            (live.activity, live.beacon.unwrap().needs)
        };
        assert_eq!(told(2), (Activity::Waiting, None));
        assert_eq!(told(0), (Activity::Stalled, Some("isn't responding")));
    }

    #[test]
    fn what_beacon_tells_becomes_the_words_of_a_session() {
        let told = |change: fn(&mut Session)| {
            let mut session = Session::new("a", 1_000);
            session.state = SessionState::Working;
            change(&mut session);
            let standing = live_session(&session, None).standing();
            (
                standing.doing.activity(),
                standing.line(session.last_event_ms).text(),
            )
        };
        assert_eq!(told(|_| {}), (Activity::Working, "Working".to_owned()));
        assert_eq!(
            told(|session| session.state = SessionState::Starting).1,
            "Starting"
        );
        assert_eq!(
            told(|session| session.overlays.compacting = true).1,
            "Summarising the conversation"
        );
        assert_eq!(
            told(|session| {
                session.step_current = Some(CurrentStep {
                    kind: StepKind::Read,
                    label: "Reading src/gate.rs".to_owned(),
                });
            })
            .1,
            "Reading gate.rs"
        );
        for (state, words) in [
            (SessionState::NeedsPermission, "Waiting for your permission"),
            (SessionState::NeedsAnswer, "Waiting for your answer"),
            (SessionState::NeedsPlanApproval, "Plan ready to approve"),
        ] {
            let mut session = Session::new("a", 1_000);
            session.state = state;
            let standing = live_session(&session, None).standing();
            assert_eq!(standing.line(1_000).text(), words);
            assert_eq!(standing.doing.activity(), Activity::NeedsYou);
        }

        let mut session = Session::new("a", 1_000);
        session.state = SessionState::Working;
        session.step_current = Some(CurrentStep {
            kind: StepKind::Agent,
            label: "Subagent".to_owned(),
        });
        session.overlays.subagents = 2;
        let live = live_session(&session, None);
        assert_eq!(live.activity, Activity::Working);
        assert_eq!(live.standing().line(1_000).text(), "Waiting for 2 agents");
        session.turn_started_ms = Some(1_000);
        let first_seen = live_session(&session, None).standing();
        assert_eq!(first_seen.line(69_000).text(), "Waiting for 2 agents");

        session.turn_ended_ms = Some(9_000);
        session.last_event_ms = 9_000;
        session.step_current = None;
        session.overlays.background_tasks = 2;
        let live = live_session(&session, None);
        assert_eq!(live.activity, Activity::Waiting);
        assert_eq!(live.activity.told_outside(), "Working");
        assert_eq!(live.beacon.as_ref().unwrap().needs, None);
        assert_eq!(
            live.standing().line(69_000).text(),
            "Waiting for 2 agents · 1m"
        );

        session.overlays = Default::default();
        session.state = SessionState::Idle;
        let words = |session: &Session| live_session(session, None).standing().line(9_000).text();
        assert_eq!(words(&session), "Finished · 8s");
        session.activity = Some("Turn interrupted".to_owned());
        assert_eq!(words(&session), "Stopped by you · 8s");
        session.state = SessionState::Stalled;
        assert_eq!(
            live_session(&session, None).standing().line(369_000).text(),
            "No response for 6m"
        );
        session.state = SessionState::Error;
        assert_eq!(words(&session), "Failed · 8s");
    }

    #[test]
    fn a_session_in_wsl_finishes_once_and_only_after_it_worked() {
        let at = |activity, since_ms| vec![session("a", activity, since_ms)];
        let told = |sessions: &[LiveSession]| {
            let session = &sessions[0];
            (session.activity, session.wsl.as_ref().unwrap().needs)
        };
        let first = follow_in_wsl(&[], &at(Activity::NeedsYou, 1), true);
        assert_eq!(told(&first), (Activity::NeedsYou, None));
        let asks = follow_in_wsl(&[], &at(Activity::NeedsYou, 1), false);
        assert_eq!(told(&asks), (Activity::NeedsYou, Some("needs you")));
        let refused = follow_in_wsl(&asks, &at(Activity::Idle, 2), false);
        assert_eq!(told(&refused), (Activity::Idle, None));

        let works = follow_in_wsl(&refused, &at(Activity::Working, 3), false);
        let mut done = follow_in_wsl(&works, &at(Activity::Idle, 4), false);
        assert_eq!(told(&done), (Activity::Finished, Some(FINISHED)));
        done = follow_in_wsl(&done, &at(Activity::Idle, 4), false);
        assert_eq!(told(&done), (Activity::Finished, Some(FINISHED)));
        done[0].activity = Activity::Idle;
        let seen = follow_in_wsl(&done, &at(Activity::Idle, 4), false);
        assert_eq!(told(&seen), (Activity::Idle, None));
    }

    #[test]
    fn a_session_on_screen_in_its_own_window_is_seen_and_stays_quiet() {
        let shown = |title: &str, front: &str, activity| {
            let mut session = LiveSession {
                title: title.to_owned(),
                wsl: Some(InWsl::default()),
                ..session("a", activity, 1)
            };
            session.show_in(front, false);
            (session.activity, session.wsl.unwrap().quiet)
        };
        let front = "✳ Repair login";
        assert_eq!(
            shown("Repair login", front, Activity::Finished),
            (Activity::Idle, true)
        );
        assert_eq!(
            shown("Repair login", front, Activity::NeedsYou),
            (Activity::NeedsYou, true)
        );
        assert_eq!(
            shown("Other work", front, Activity::Finished),
            (Activity::Finished, false)
        );
        assert_eq!(
            shown("log", front, Activity::Finished),
            (Activity::Finished, false)
        );
    }

    #[test]
    fn the_last_words_are_the_reply_or_what_is_asked_for() {
        let entries = vec![
            Entry::Reply("**Done.**\nThe `gate` opens again.".to_owned()),
            Entry::Step(Box::new(Step::new("", "Bash", &"npm test".into()))),
        ];
        let last = |activity| last_of(entries.clone(), activity).unwrap();
        assert_eq!(last(Activity::Idle), "Done. The gate opens again.");
        assert_eq!(last(Activity::NeedsYou), "Bash: npm test");
        let result = first_line("\n## **Done**\nThe `gate` opens again.");
        assert_eq!(result.as_deref(), Some("Done"));
    }

    #[test]
    fn a_program_is_known_in_the_account_that_ran_it_last() {
        let home = std::env::temp_dir().join(format!("lattice-ran-it-{}", std::process::id()));
        for (folder, pid, id, at) in [
            (".claude", 7, "before", 1),
            (".claude-profiles/Spare", 7, "now", 2),
            (".claude-profiles/Spare", 8, "spare", 1),
        ] {
            let sessions = home.join(folder).join("sessions");
            std::fs::create_dir_all(home.join(folder).join("projects")).unwrap();
            std::fs::create_dir_all(&sessions).unwrap();
            let text = format!(r#"{{"pid":{pid},"sessionId":"{id}","statusUpdatedAt":{at}}}"#);
            std::fs::write(sessions.join(format!("{pid}.json")), text).unwrap();
        }
        assert_eq!(session_of(&home, 7).as_deref(), Some("now"));
        assert_eq!(session_of(&home, 8).as_deref(), Some("spare"));
        assert_eq!(session_of(&home, 9), None);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn sessions_waiting_for_the_user_come_first() {
        let mut sessions = vec![
            session("idle", Activity::Idle, 9),
            session("old", Activity::Working, 1),
            session("new", Activity::Working, 5),
            session("ask", Activity::NeedsYou, 0),
        ];
        sort(&mut sessions);
        let order = sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>();
        assert_eq!(order, ["ask", "new", "old", "idle"]);
    }

    #[test]
    fn answers_need_a_choice_for_every_question() {
        let questions = ["Colour?", "Size?"].map(|text| Question {
            text: text.to_owned(),
            options: Vec::new(),
            several: true,
            ..Question::default()
        });
        let picks = |picks: &[&[&str]]| {
            picks
                .iter()
                .map(|labels| labels.iter().map(|&label| label.to_owned()).collect())
                .collect::<Vec<Vec<String>>>()
        };
        assert_eq!(answers(&questions, &picks(&[&["Red"], &[]])), None);
        let answers = answers(&questions, &picks(&[&["Red", "Blue"], &["L"]])).unwrap();
        assert_eq!(answers["Colour?"], "Red, Blue");
        assert_eq!(answers["Size?"], "L");
    }

    #[test]
    fn an_optional_question_can_stay_open() {
        let question = |text: &str, is_optional| Question {
            text: text.to_owned(),
            is_optional,
            ..Question::default()
        };
        let red = vec!["Red".to_owned()];
        let questions = [question("Colour?", false), question("Size?", true)];
        assert!(answers(&questions, &[Vec::new(), Vec::new()]).is_none());
        let given = answers(&questions, &[red, Vec::new()]).unwrap();
        assert_eq!(Value::Object(given), json!({"Colour?": "Red"}));
        assert!(answers(&questions[1..], &[Vec::new()]).unwrap().is_empty());
    }

    #[test]
    fn a_question_brings_the_preview_of_each_choice() {
        let request = serde_json::from_value::<PendingDecision>(json!({
            "id": 1, "session_id": "a", "agent_id": null, "tool_name": "AskUserQuestion",
            "tool_input": { "questions": [{ "question": "Which gate?", "options": [
                { "label": "Wide", "description": "For carts", "preview": "|    |\n|    |" },
                { "label": "Narrow" },
            ] }] },
            "permission_suggestions": null, "kind": "question", "created_ms": 0,
            "tool_use_id": null,
        }));
        assert_eq!(
            questions(&request.unwrap())[0].options,
            [["Wide", "For carts", "|    |\n|    |"], ["Narrow", "", ""]]
        );
    }

    #[test]
    fn this_process_is_running_and_an_impossible_one_is_not() {
        assert!(is_running(std::process::id()));
        assert!(!is_running(u32::MAX - 1));
    }
}
