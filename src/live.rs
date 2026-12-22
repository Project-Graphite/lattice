use crate::agents::Agent;
use crate::agents::limits::{self, Limits};
use crate::mailbox::Mailbox;
use beacon_core::session::display_title;
use beacon_core::{
    ControlClient, PendingDecision, PermissionKind, Provider, Reply, Request, Session,
    SessionState, Snapshot, home_dir,
};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, Thread};
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

const RETRY: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Activity {
    NeedsYou,
    Failed,
    Stalled,
    Working,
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
            Self::Finished => "Finished",
            Self::Idle => "Idle",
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
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Live {
    pub beacon: bool,
    pub sessions: Vec<LiveSession>,
    pub requests: Vec<PendingDecision>,
    pub limits: Option<Limits>,
}

pub struct Watcher {
    thread: Thread,
    active: Arc<AtomicBool>,
}

impl Watcher {
    pub fn start(home: PathBuf) -> (Self, Mailbox<Live>) {
        let updates = Mailbox::new();
        let outbox = updates.clone();
        let active = Arc::new(AtomicBool::new(true));
        let watching = active.clone();
        let handle = thread::Builder::new()
            .name("live".to_owned())
            .spawn(move || {
                let mut last = Live::default();
                loop {
                    if let Ok(replies) = connect().and_then(ControlClient::subscribe) {
                        for snapshot in replies.map_while(Result::ok).filter_map(|r| r.snapshot) {
                            publish(from_beacon(snapshot), &mut last, &outbox);
                        }
                    }
                    if watching.load(Ordering::Relaxed) {
                        publish(without_beacon(&home), &mut last, &outbox);
                    }
                    thread::park_timeout(RETRY);
                }
            })
            .expect("the live thread starts");
        (
            Self {
                thread: handle.thread().clone(),
                active,
            },
            updates,
        )
    }

    pub fn set_active(&self, active: bool) {
        if !self.active.swap(active, Ordering::Relaxed) && active {
            self.thread.unpark();
        }
    }
}

fn publish(next: Live, last: &mut Live, outbox: &Mailbox<Live>) {
    if next != *last {
        outbox.replace(next.clone());
        *last = next;
    }
}

fn connect() -> std::io::Result<ControlClient> {
    ControlClient::connect(
        &home_dir().ok_or_else(|| std::io::Error::other("there is no Beacon folder"))?,
    )
}

pub fn ask(request: &Request) -> Result<Reply, String> {
    let reply = connect()
        .and_then(|mut client| client.request(request))
        .map_err(|error| format!("Beacon did not answer: {error}"))?;
    if reply.ok {
        Ok(reply)
    } else {
        Err(reply
            .error
            .unwrap_or_else(|| "Beacon refused the request".to_owned()))
    }
}

fn from_beacon(snapshot: Snapshot) -> Live {
    let mut sessions = snapshot
        .sessions
        .iter()
        .filter(|session| session.state != SessionState::Ended)
        .map(live_session)
        .collect::<Vec<_>>();
    sort(&mut sessions);
    Live {
        beacon: true,
        sessions,
        limits: snapshot
            .account_usage
            .as_ref()
            .and_then(limits::from_beacon),
        requests: snapshot.pending,
    }
}

fn live_session(session: &Session) -> LiveSession {
    let activity = match session.state {
        state if state.needs_input() => Activity::NeedsYou,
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
        title: display_title(session),
        cwd: session.cwd.as_ref().map(PathBuf::from),
        branch: session.branch.clone(),
        doing: doing.map(|doing| doing.split_whitespace().collect::<Vec<_>>().join(" ")),
        model: session.model.clone(),
        account: session
            .account
            .clone()
            .filter(|account| !account.eq_ignore_ascii_case("default")),
        since_ms: session
            .turn_started_ms
            .filter(|_| !resting)
            .unwrap_or(session.last_event_ms),
        context_tokens: session.usage.as_ref().map(|usage| usage.context_tokens),
        tasks: (session.tasks_completed, session.tasks_created),
        headless: session.unattended(),
    }
}

fn sort(sessions: &mut [LiveSession]) {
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
    session_id: String,
    cwd: Option<String>,
    entrypoint: Option<String>,
    name: Option<String>,
    status: Option<String>,
    #[serde(default)]
    status_updated_at: u64,
}

fn without_beacon(home: &Path) -> Live {
    let mut sessions = fs::read_dir(home.join(r".claude\sessions"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|end| end == "json"))
        .filter_map(|path| serde_json::from_slice::<Running>(&fs::read(path).ok()?).ok())
        .filter(|running| is_running(running.pid))
        .map(|running| LiveSession {
            activity: match running.status.as_deref() {
                Some("busy") => Activity::Working,
                Some("waiting") => Activity::NeedsYou,
                _ => Activity::Idle,
            },
            agent: Some(Agent::Claude),
            title: running
                .name
                .unwrap_or_else(|| running.session_id.chars().take(8).collect()),
            id: running.session_id,
            cwd: running.cwd.map(PathBuf::from),
            branch: None,
            doing: None,
            model: None,
            account: None,
            since_ms: running.status_updated_at,
            context_tokens: None,
            tasks: (0, 0),
            headless: running
                .entrypoint
                .is_some_and(|entry| entry.starts_with("sdk")),
        })
        .collect::<Vec<_>>();
    sort(&mut sessions);
    Live {
        beacon: false,
        sessions,
        limits: None,
        requests: Vec::new(),
    }
}

fn is_running(pid: u32) -> bool {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return false;
        }
        let mut code = 0;
        let read = GetExitCodeProcess(process, &mut code) != 0;
        CloseHandle(process);
        read && code == STILL_ACTIVE as u32
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub text: String,
    pub options: Vec<(String, String)>,
    pub several: bool,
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
                .map(|option| (text(&option["label"]), text(&option["description"])))
                .collect(),
            several: entry["multiSelect"] == true,
        })
        .collect()
}

pub fn answers(questions: &[Question], picked: &[Vec<String>]) -> Option<Map<String, Value>> {
    questions
        .iter()
        .zip(picked)
        .map(|(question, picked)| {
            (!picked.is_empty()).then(|| (question.text.clone(), Value::from(picked.join(", "))))
        })
        .collect::<Option<Map<_, _>>>()
        .filter(|answers| !answers.is_empty() && picked.len() == questions.len())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        }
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
    fn this_process_is_running_and_an_impossible_one_is_not() {
        assert!(is_running(std::process::id()));
        assert!(!is_running(u32::MAX - 1));
    }
}
