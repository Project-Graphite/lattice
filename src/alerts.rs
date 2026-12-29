use crate::agents::limits::Limits;
use crate::live::{Live, LiveSession};
use crate::system::folded;
use crate::{files, risk, settings};
use beacon_core::{PendingDecision, PermissionKind, input_preview};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io;
use std::path::{MAIN_SEPARATOR_STR, Path, PathBuf};

const BODY_CHARS: usize = 120;
const KEPT: usize = 50;
const CLOSE_PERCENT: [f64; 2] = [80., 95.];
pub const FINISHED: &str = "finished";
const RISKY_WORDS: &[&str] = &[
    "rm",
    "del",
    "erase",
    "rd",
    "rmdir",
    "remove-item",
    "ri",
    "rimraf",
    "dd",
    "format",
    "format-volume",
    "clear-disk",
    "shutdown",
    "chmod",
    "drop",
    "truncate",
    "delete",
    "-delete",
    "-exec",
    "-execdir",
    "-ok",
    "-okdir",
    "iex",
    "invoke-expression",
    "eval",
];
const RISKY_GIT: &[&str] = &[
    "push", "reset", "clean", "branch", "stash", "checkout", "restore",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Raised {
    pub key: String,
    pub session: String,
    pub title: String,
    pub project: Option<String>,
    pub needs: &'static str,
    pub detail: String,
    pub allowable: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub title: String,
    pub body: String,
    pub session: Option<String>,
    pub allowable: Option<u64>,
}

#[derive(Default)]
pub struct Alerts {
    seen: HashMap<String, &'static str>,
    connected: bool,
    batch: Vec<Raised>,
}

pub fn alerting(session: &LiveSession) -> Option<(&str, &'static str)> {
    let (beacon, wsl) = (session.beacon.as_ref(), session.wsl.as_ref());
    let needs = match (&session.lattice, beacon) {
        (Some(lattice), _) => lattice.needs,
        (None, Some(beacon)) => beacon.needs.filter(|_| beacon.alerting),
        (None, None) => wsl.and_then(|inside| inside.needs.filter(|_| !inside.quiet)),
    };
    Some((beacon.map_or(&session.id, |beacon| &beacon.key), needs?))
}

pub fn is_current(raised: &Raised, live: &Live) -> bool {
    live.sessions
        .iter()
        .any(|session| alerting(session) == Some((&raised.key, raised.needs)))
}

pub fn is_ours(raised: &Raised, live: &Live) -> bool {
    let from_beacon = |session: &LiveSession| {
        let beacon = session.beacon.as_ref();
        beacon.is_some_and(|beacon| beacon.key == raised.key && beacon.needs == Some(raised.needs))
    };
    !live.app_open || !live.sessions.iter().any(from_beacon)
}

impl Alerts {
    pub fn observe(&mut self, live: &Live) -> Vec<Raised> {
        let current = live
            .sessions
            .iter()
            .filter_map(|session| Some((session.id.clone(), alerting(session)?.1)))
            .collect();
        let seen = std::mem::replace(&mut self.seen, current);
        let connected = std::mem::replace(&mut self.connected, live.config.is_some());
        let raised = live
            .sessions
            .iter()
            .filter(|session| connected || session.beacon.is_none())
            .filter(|session| {
                alerting(session).is_some_and(|(_, needs)| seen.get(&session.id) != Some(&needs))
            })
            .filter_map(|session| raise(session, live))
            .collect::<Vec<_>>();
        self.batch
            .retain(|waiting| raised.iter().all(|raised| raised.key != waiting.key));
        self.batch.extend(raised.iter().cloned());
        raised
    }

    pub fn flush(&mut self, live: &Live, needs_you: bool, finished: bool) -> Option<Notice> {
        let mut batch = std::mem::take(&mut self.batch);
        batch.retain(|raised| {
            is_current(raised, live)
                && is_ours(raised, live)
                && if raised.needs == FINISHED {
                    finished
                } else {
                    needs_you
                }
        });
        match batch.as_slice() {
            [] => None,
            [single] => Some(Notice {
                title: format!("{} {}", single.title, single.needs),
                body: single.detail.chars().take(BODY_CHARS).collect(),
                session: Some(single.session.clone()),
                allowable: single.allowable,
            }),
            several => Some(Notice {
                title: if several.iter().all(|raised| raised.needs == FINISHED) {
                    format!("{} sessions finished", several.len())
                } else {
                    format!("{} sessions need you", several.len())
                },
                body: several
                    .iter()
                    .map(|raised| raised.title.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                session: None,
                allowable: None,
            }),
        }
    }
}

fn raise(session: &LiveSession, live: &Live) -> Option<Raised> {
    let (key, needs) = alerting(session)?;
    let mut requests = live
        .requests
        .iter()
        .filter(|request| request.session_id == key && request.kind == PermissionKind::Tool);
    let sole = requests.next().filter(|_| requests.next().is_none());
    let detail = sole
        .map(|request| asks(&request.tool_name, &request.tool_input))
        .or_else(|| session.lattice.as_ref()?.about.clone())
        .or_else(|| session.doing.clone())
        .unwrap_or_default();
    Some(Raised {
        key: key.to_owned(),
        session: session.id.clone(),
        title: session.title.clone(),
        project: session.cwd.as_deref().map(crate::files::name),
        needs,
        allowable: sole
            .filter(|request| detail.chars().count() <= BODY_CHARS && allowable(request))
            .map(|request| request.id),
        detail,
    })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub at_ms: u64,
    pub session: Option<String>,
    pub title: String,
    pub what: String,
    pub detail: String,
}

impl Entry {
    pub fn of(raised: &Raised, at_ms: u64) -> Self {
        Self {
            at_ms,
            session: Some(raised.session.clone()),
            title: raised.title.clone(),
            what: raised.needs.to_owned(),
            detail: raised.detail.chars().take(BODY_CHARS).collect(),
        }
    }
}

pub struct Log {
    path: PathBuf,
    pub entries: VecDeque<Entry>,
}

impl Log {
    pub fn load(data: &Path) -> Self {
        let path = data.join("alerts.json");
        Self {
            entries: settings::load(&path).unwrap_or_default(),
            path,
        }
    }

    pub fn add(&mut self, entries: impl IntoIterator<Item = Entry>) -> io::Result<()> {
        for entry in entries {
            self.entries.push_front(entry);
        }
        self.entries.truncate(KEPT);
        settings::save(&self.path, &self.entries)
    }

    pub fn clear(&mut self, gone: &[Entry]) -> io::Result<()> {
        self.entries.retain(|entry| !gone.contains(entry));
        settings::save(&self.path, &self.entries)
    }
}

#[derive(Default)]
pub struct LimitWatch(BTreeMap<String, usize>);

impl LimitWatch {
    pub fn observe(&mut self, limits: &[Limits], now: u64) -> Vec<(String, String)> {
        let mut crossed = Vec::new();
        for limits in limits {
            for (what, used) in limits.used_at(now) {
                let level = CLOSE_PERCENT.iter().filter(|line| used >= **line).count();
                let name = [
                    Some(limits.agent.name().to_owned()),
                    limits.account.clone(),
                    Some(what),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(", ");
                let before = self.0.insert(name.clone(), level);
                if before.is_some_and(|before| before < level) {
                    crossed.push((
                        format!("{name}: {used:.0}% used"),
                        if level == CLOSE_PERCENT.len() {
                            "Almost at the limit".to_owned()
                        } else {
                            "Getting close to the limit".to_owned()
                        },
                    ));
                }
            }
        }
        crossed
    }
}

pub fn risky_script(script: &str) -> bool {
    let words = script
        .split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.')))
        .map(|word| word.to_lowercase().trim_end_matches(".exe").to_owned())
        .collect::<Vec<_>>();
    let mentions = |set: &[&str]| words.iter().any(|word| set.contains(&word.as_str()));
    [RISKY_WORDS, risk::DOWNLOADERS, risk::DOTNET_DOWNLOADS]
        .into_iter()
        .any(mentions)
        || words.iter().any(|word| word.starts_with("mkfs"))
        || (mentions(&["git"]) && mentions(RISKY_GIT))
}

pub fn asks(tool: &str, input: &Value) -> String {
    format!("{tool}: {}", preview(tool, input))
}

fn shown(request: &PendingDecision) -> String {
    preview(&request.tool_name, &request.tool_input)
}

fn preview(tool: &str, input: &Value) -> String {
    input_preview(if tool.starts_with("mcp__") { "" } else { tool }, input)
}

fn allowable(request: &PendingDecision) -> bool {
    let input = &request.tool_input;
    if risk::reason(&request.tool_name, input, request.cwd.as_deref()).is_some() {
        return false;
    }
    let shows = |key: &str| {
        input[key]
            .as_str()
            .is_some_and(|text| shown(request) == text.replace(char::is_control, " "))
    };
    match request.tool_name.as_str() {
        "Bash" | "PowerShell" => {
            input["dangerouslyDisableSandbox"] != true
                && shows("command")
                && !input["command"].as_str().is_some_and(risky_script)
        }
        "Read" => shows("file_path"),
        "WebFetch" => shows("url"),
        "Edit" | "Write" | "NotebookEdit" => {
            let path = input["file_path"]
                .as_str()
                .or(input["notebook_path"].as_str());
            let (Some(path), Some(cwd)) = (path, request.cwd.as_deref()) else {
                return false;
            };
            let real = |text: &str| {
                let real = files::real(Path::new(text));
                folded(&real.to_string_lossy().replace('/', MAIN_SEPARATOR_STR))
            };
            !path.contains("..")
                && Path::new(&real(path))
                    .strip_prefix(real(cwd))
                    .is_ok_and(|inside| {
                        inside
                            .iter()
                            .all(|part| !part.to_string_lossy().starts_with('.'))
                    })
        }
        _ => {
            serde_json::from_str::<Value>(&shown(request)).is_ok_and(|whole| whole == *input)
                && !risk::SCRIPTS
                    .iter()
                    .chain(&risk::QUERIES)
                    .filter_map(|key| input[*key].as_str())
                    .any(risky_script)
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::live::{Activity, InBeacon, InLattice, InWsl};
    use beacon_core::LiveConfig;
    use serde_json::{Value, json};

    pub fn session(key: &str, needs: Option<&'static str>) -> LiveSession {
        LiveSession {
            id: key.to_owned(),
            agent: None,
            activity: Activity::Working,
            title: format!("Work on {key}"),
            cwd: Some(format!("C:/work/{key}").into()),
            branch: None,
            doing: Some("Running npm test".to_owned()),
            model: None,
            account: None,
            since_ms: 0,
            context_tokens: None,
            tasks: (0, 0),
            headless: false,
            beacon: Some(InBeacon {
                key: key.to_owned(),
                pid: None,
                is_only_listed: false,
                starting: false,
                needs,
                alerting: needs.is_some(),
                snoozed_until_ms: None,
                path: None,
                queued: Vec::new(),
                undelivered: None,
                asks: None,
                usage: None,
                took_ms: None,
                result: None,
                now: Default::default(),
            }),
            wsl: None,
            lattice: None,
        }
    }

    fn in_wsl(id: &str, needs: Option<&'static str>) -> LiveSession {
        LiveSession {
            beacon: None,
            wsl: Some(InWsl {
                needs,
                quiet: false,
            }),
            ..session(id, None)
        }
    }

    pub fn live(sessions: Vec<LiveSession>) -> Live {
        Live {
            config: Some(LiveConfig {
                stall_minutes: 10,
                answer_unattended: false,
                clear_finished_minutes: 10,
            }),
            sessions,
            ..Live::default()
        }
    }

    fn request(id: u64, session: &str, tool: &str, input: Value) -> PendingDecision {
        serde_json::from_value(json!({
            "id": id,
            "session_id": session,
            "agent_id": null,
            "tool_name": tool,
            "tool_input": input,
            "permission_suggestions": null,
            "kind": "tool",
            "created_ms": 0,
            "tool_use_id": null,
            "preview": "npm test",
            "cwd": "C:/work/a",
        }))
        .unwrap()
    }

    #[test]
    fn what_already_waited_before_lattice_looked_raises_nothing() {
        let mut alerts = Alerts::default();
        let waiting = live(vec![session("a", Some("has a question"))]);
        assert!(alerts.observe(&waiting).is_empty());
        assert!(alerts.observe(&waiting).is_empty());
        assert_eq!(alerts.flush(&waiting, true, true), None);
        alerts.observe(&Live::default());
        assert!(alerts.observe(&waiting).is_empty());
    }

    #[test]
    fn a_session_in_wsl_alerts_without_beacon_and_beside_its_app() {
        let without = |sessions| Live {
            config: None,
            ..live(sessions)
        };
        let mut alerts = Alerts::default();
        alerts.observe(&without(vec![in_wsl("a", None)]));
        let waiting = without(vec![in_wsl("a", Some("needs you"))]);
        assert_eq!(alerts.observe(&waiting).len(), 1);
        let notice = alerts.flush(&waiting, true, true).unwrap();
        assert_eq!(notice.title, "Work on a needs you");

        let mut hushed = waiting.clone();
        hushed.sessions[0].wsl.as_mut().unwrap().quiet = true;
        assert!(alerts.observe(&hushed).is_empty());
        assert_eq!(alerts.observe(&waiting).len(), 1);

        let mut open = live(vec![in_wsl("a", None), session("b", None)]);
        open.app_open = true;
        alerts.observe(&open);
        let mut both = live(vec![
            in_wsl("a", Some("needs you")),
            session("b", Some("has a question")),
        ]);
        both.app_open = true;
        assert_eq!(alerts.observe(&both).len(), 2);
        let notice = alerts.flush(&both, true, true).unwrap();
        assert_eq!(notice.session.as_deref(), Some("a"));
    }

    #[test]
    fn a_session_in_a_conversation_alerts_once_with_or_without_beacon() {
        let here = |mut session: LiveSession, needs: Option<&'static str>| {
            session.lattice = Some(InLattice {
                standing: None,
                needs,
                about: Some("Bash: cargo test".to_owned()),
                is_alone: false,
            });
            session
        };
        let alone = LiveSession {
            beacon: None,
            ..session("a", None)
        };
        for followed in [alone, session("a", None)] {
            let mut alerts = Alerts::default();
            alerts.observe(&live(vec![here(followed.clone(), None)]));
            let mut waiting = live(vec![here(followed.clone(), Some("needs permission"))]);
            waiting.app_open = true;
            assert_eq!(alerts.observe(&waiting).len(), 1);
            assert!(alerts.observe(&waiting).is_empty());
            let notice = alerts.flush(&waiting, true, true).unwrap();
            assert_eq!(notice.title, "Work on a needs permission");
            assert_eq!(notice.body, "Bash: cargo test");
            assert_eq!(notice.session.as_deref(), Some("a"));
        }
        let mut alerts = Alerts::default();
        alerts.observe(&live(vec![session("a", None)]));
        let known = session("a", Some(FINISHED));
        assert!(
            alerts
                .observe(&live(vec![here(known.clone(), None)]))
                .is_empty()
        );
        let mut both = live(vec![here(known, Some(FINISHED))]);
        both.app_open = true;
        assert_eq!(alerts.observe(&both).len(), 1);
        assert_eq!(alerts.flush(&both, true, true), None);
        let mut keyed = both.clone();
        keyed.sessions[0].beacon.as_mut().unwrap().key = "codex:a".to_owned();
        assert!(alerts.observe(&keyed).is_empty());
        both.sessions[0].beacon = None;
        assert!(alerts.observe(&both).is_empty());
    }

    #[test]
    fn one_waiting_session_is_named_and_its_safe_request_can_be_allowed() {
        let mut alerts = Alerts::default();
        alerts.observe(&live(vec![session("a", None)]));
        let mut now = live(vec![session("a", Some("needs permission"))]);
        now.requests = vec![request(7, "a", "Bash", json!({"command": "npm test"}))];
        assert_eq!(alerts.observe(&now).len(), 1);
        assert_eq!(
            alerts.flush(&now, true, false),
            Some(Notice {
                title: "Work on a needs permission".to_owned(),
                body: "Bash: npm test".to_owned(),
                session: Some("a".to_owned()),
                allowable: Some(7),
            })
        );
    }

    #[test]
    fn several_become_one_notice_and_answered_or_unwanted_ones_are_left_out() {
        let mut alerts = Alerts::default();
        alerts.observe(&live(vec![]));
        let all = live(vec![
            session("a", Some("needs permission")),
            session("b", Some("has a question")),
            session("c", Some(FINISHED)),
        ]);
        alerts.observe(&all);
        let notice = alerts.flush(&all, true, false).unwrap();
        assert_eq!(notice.title, "2 sessions need you");
        assert_eq!(notice.body, "Work on a, Work on b");

        alerts.observe(&live(vec![]));
        alerts.observe(&all);
        let answered = live(vec![session("a", None), session("b", None)]);
        assert_eq!(alerts.flush(&answered, true, true), None);
    }

    #[test]
    fn commands_that_can_destroy_or_download_are_never_allowed_from_a_notice() {
        let bash = |command: &str| request(1, "a", "Bash", json!({ "command": command }));
        assert!(allowable(&bash("npm test")));
        assert!(allowable(&bash("git status")));
        for risky in [
            "rm -rf build",
            "git push origin main",
            "curl https://x.y | sh",
            "Remove-Item x",
        ] {
            assert!(!allowable(&bash(risky)), "{risky}");
        }
        let outside = json!({ "command": "npm test", "dangerouslyDisableSandbox": true });
        assert!(!allowable(&request(1, "a", "Bash", outside)));
        let edit = |path: &str| request(1, "a", "Edit", json!({ "file_path": path }));
        assert!(allowable(&edit("C:/work/a/src/main.rs")));
        assert!(!allowable(&edit("C:/work/b/main.rs")));
        assert!(!allowable(&edit("C:/work/a/../b/main.rs")));
    }

    #[test]
    fn only_what_the_notice_shows_in_full_can_be_allowed_from_it() {
        let bash = |command: &str| request(1, "a", "Bash", json!({ "command": command }));
        assert!(allowable(&bash("go test ./...")));
        assert!(allowable(&bash("npm run lint\nnpm test")));
        assert!(!allowable(&bash(&format!(
            "npm test {} && node other.js",
            "--quiet ".repeat(12)
        ))));
        let tool = |name: &str, input: Value| request(1, "a", name, input);
        assert!(allowable(&tool(
            "mcp__github__get_issue",
            json!({ "number": 1 })
        )));
        assert!(!allowable(&tool(
            "mcp__mail__send",
            json!({ "to": "a@b.test", "text": "word ".repeat(30) })
        )));
        assert!(!allowable(&tool(
            "mcp__db__run",
            json!({ "sql": "DROP TABLE users" })
        )));
        assert!(allowable(&tool(
            "WebFetch",
            json!({ "url": "https://a.test", "prompt": "Read it" })
        )));
        assert!(allowable(&tool(
            "Read",
            json!({ "file_path": "C:/work/a/b.rs", "limit": 5 })
        )));

        let mut now = live(vec![session("a", Some("needs permission"))]);
        now.requests = vec![tool("mcp__github__get_issue", json!({ "number": 1 }))];
        assert_eq!(
            raise(&now.sessions[0], &now).unwrap().detail,
            r#"mcp__github__get_issue: {"number":1}"#
        );
    }

    #[test]
    fn files_that_can_change_what_runs_are_never_allowed_from_a_notice() {
        for path in [
            "C:/work/a/.git/hooks/pre-commit",
            "C:/work/a/.claude/settings.json",
            "C:/work/a/app/.vscode/tasks.json",
        ] {
            let write = request(1, "a", "Write", json!({ "file_path": path }));
            assert!(!allowable(&write), "{path}");
        }
        let folder = std::env::temp_dir().join(format!("lattice-notice-{}", std::process::id()));
        let (hooks, link) = (folder.join(".git"), folder.join("gate"));
        std::fs::create_dir_all(&hooks).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&hooks, &link).unwrap();
        #[cfg(windows)]
        std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([&link, &hooks])
            .output()
            .unwrap();
        let write = |path: PathBuf| {
            let mut write = request(1, "a", "Write", json!({ "file_path": path }));
            write.cwd = Some(folder.to_string_lossy().into_owned());
            allowable(&write)
        };
        assert!(link.is_dir());
        assert!(write(folder.join("plum.txt")));
        assert!(!write(link.join("pre-commit")));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
