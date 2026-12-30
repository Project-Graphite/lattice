use super::saved::Saved;
use super::steps::{self, Ending, Step};
use super::transcript::{self, Entry};
use super::{Agent, antigravity, read_only, text};
use crate::{files, wsl};
use rusqlite::{Connection, params};
use serde_json::Value;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const TAIL_BYTES: u64 = 64 * 1024;
const ID_LENGTH: usize = 36;
const OF_CODEX: &str = "WITH RECURSIVE helper(id) AS (\
     SELECT child_thread_id FROM thread_spawn_edges WHERE parent_thread_id = ?1 \
     UNION SELECT edge.child_thread_id FROM thread_spawn_edges edge \
     JOIN helper ON edge.parent_thread_id = helper.id) \
     SELECT threads.id, coalesce(agent_nickname, ''), coalesce(agent_role, ''), \
     first_user_message, rollout_path, coalesce(agent_path, '') FROM threads JOIN helper USING (id) \
     ORDER BY created_at, threads.id";
const OF_ANTIGRAVITY: &str = "WITH RECURSIVE helper(id) AS (\
     SELECT conversation_id FROM conversation_summaries WHERE parent_conversation_id = ?1 \
     UNION SELECT child.conversation_id FROM conversation_summaries child \
     JOIN helper ON child.parent_conversation_id = helper.id) \
     SELECT id, agent_name, title, preview, app_data_dir, killed = 0 AND (not_fully_idle = 1 OR \
     status IN ('CASCADE_RUN_STATUS_RUNNING', 'CASCADE_RUN_STATUS_BUSY', \
     'CASCADE_RUN_STATUS_CANCELING')), killed \
     FROM conversation_summaries JOIN helper ON id = conversation_id ORDER BY rowid";

#[derive(Clone, Debug, PartialEq)]
pub struct Helper {
    pub id: String,
    pub name: String,
    pub task: String,
    pub place: String,
    pub ended: Option<Ending>,
    pub doing: Option<Step>,
    pub transcript: PathBuf,
    pub size: u64,
    pub written_ms: u64,
}

#[derive(Clone, Debug)]
pub struct Parent {
    pub agent: Agent,
    pub id: String,
    pub transcript: PathBuf,
    pub runs_since: Option<u64>,
    pub tells_steps: bool,
}

impl Helper {
    pub fn called<'a>(helpers: &'a [Self], name: &str) -> Option<&'a Self> {
        let is_it = |helper: &&Self| {
            [&helper.id, &helper.place, &helper.task]
                .map(String::as_str)
                .contains(&name)
        };
        helpers.iter().rev().find(is_it).or_else(|| {
            let ending = format!("/{name}");
            let is_near = |helper: &&Self| helper.place.ends_with(&ending);
            let mut near = helpers.iter().filter(is_near);
            near.next().filter(|_| near.next().is_none())
        })
    }
}

fn written(path: &Path) -> Option<(u64, u64)> {
    let file = fs::metadata(path).ok()?;
    let since = file.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((file.len(), since.as_millis() as u64))
}

fn latest(agent: Agent, path: &Path) -> Option<Step> {
    let size = Saved::open(agent, path).ok()?.size().ok()?;
    let read = transcript::read(agent, path, size.saturating_sub(TAIL_BYTES)).ok()?;
    read.entries
        .into_iter()
        .rev()
        .find_map(|entry| match entry {
            Entry::Step(step) => Some(*step),
            _ => None,
        })
}

impl Parent {
    pub fn helpers(&self, known: &[Helper]) -> Vec<Helper> {
        let found = match self.agent {
            Agent::Claude => self.of_claude(),
            Agent::Codex => self.of_codex().unwrap_or_default(),
            Agent::Antigravity => self.of_antigravity().unwrap_or_default(),
        };
        let near = found
            .into_iter()
            .filter(|helper| wsl::is_near(&helper.transcript, &self.transcript));
        let told = near.map(|mut helper| {
            (helper.size, helper.written_ms) = written(&helper.transcript).unwrap_or_default();
            let same = known
                .iter()
                .find(|known| known.id == helper.id && known.size == helper.size);
            if self.agent == Agent::Codex {
                (helper.ended, helper.written_ms) = match same {
                    Some(same) => (same.ended, same.written_ms),
                    None => {
                        let (ended, last_ms) = codex_end(&helper.transcript);
                        (ended, last_ms.unwrap_or(helper.written_ms))
                    }
                };
            }
            if self
                .runs_since
                .is_none_or(|since| helper.written_ms < since)
            {
                helper.ended = helper.ended.or(Some(Ending::Stopped));
            }
            if helper.ended.is_none() && self.tells_steps {
                let known = same.and_then(|same| same.doing.clone());
                helper.doing = known.or_else(|| latest(self.agent, &helper.transcript));
            }
            helper
        });
        told.collect()
    }

    fn of_claude(&self) -> Vec<Helper> {
        let folder = self.transcript.with_extension("").join("subagents");
        let mut found = files::entries(&folder)
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let id = name.strip_prefix("agent-")?.strip_suffix(".meta.json")?;
                let about: Value = files::json(&entry.path())?;
                let started = entry.metadata().ok()?.created().ok();
                let helper = Helper {
                    name: text::of(&about["agentType"]).to_owned(),
                    task: text::of(&about["description"]).to_owned(),
                    place: String::new(),
                    ended: (about["finished"] == true).then_some(Ending::Done),
                    doing: None,
                    transcript: folder.join(format!("agent-{id}.jsonl")),
                    size: 0,
                    written_ms: 0,
                    id: id.to_owned(),
                };
                Some((started, helper))
            })
            .collect::<Vec<_>>();
        found.sort_by(|(one, a), (other, b)| one.cmp(other).then_with(|| a.id.cmp(&b.id)));
        found.into_iter().map(|(_, helper)| helper).collect()
    }

    fn open(&self, name: &str) -> rusqlite::Result<Connection> {
        let mut above = self.transcript.ancestors();
        let database = above.find_map(|folder| {
            let database = folder.join(name);
            database.is_file().then_some(database)
        });
        read_only(&database.unwrap_or_default())
    }

    fn of_codex(&self) -> rusqlite::Result<Vec<Helper>> {
        let distro = wsl::split(&self.transcript).map(|(distro, _)| distro);
        let connection = self.open("state_5.sqlite")?;
        let mut statement = connection.prepare(OF_CODEX)?;
        let helpers = statement.query_map(params![self.id], |row| {
            let (name, role): (String, String) = (row.get(1)?, row.get(2)?);
            let (task, path, place): (String, String, String) =
                (row.get(3)?, row.get(4)?, row.get(5)?);
            Ok(Helper {
                id: row.get(0)?,
                name: [name, role]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join(", "),
                task: text::title(&task).unwrap_or_else(|| steps::codex_task(&place)),
                place,
                ended: None,
                doing: None,
                transcript: match &distro {
                    Some(distro) => wsl::unc(distro, &path),
                    None => path.trim_start_matches(r"\\?\").into(),
                },
                size: 0,
                written_ms: 0,
            })
        })?;
        helpers.collect()
    }

    fn of_antigravity(&self) -> rusqlite::Result<Vec<Helper>> {
        let mut above = self.transcript.ancestors().skip(5);
        let own = above.next().map(files::name).unwrap_or_default();
        let home = above.next().unwrap_or(Path::new(""));
        let connection = self.open("conversation_summaries.db")?;
        let mut statement = connection.prepare(OF_ANTIGRAVITY)?;
        let helpers = statement.query_map(params![self.id], |row| {
            let (id, folder): (String, String) = (row.get(0)?, row.get(4)?);
            let (title, preview): (String, String) = (row.get(2)?, row.get(3)?);
            let (is_running, is_killed): (bool, bool) = (row.get(5)?, row.get(6)?);
            Ok(Helper {
                name: row.get(1)?,
                task: text::titled(Agent::Antigravity, [&title, &preview]),
                place: String::new(),
                ended: match (is_running, is_killed) {
                    (true, _) => None,
                    (_, true) => Some(Ending::Stopped),
                    _ => Some(Ending::Done),
                },
                doing: None,
                transcript: antigravity::transcript(
                    home,
                    if folder.is_empty() { &own } else { &folder },
                    &id,
                ),
                size: 0,
                written_ms: 0,
                id,
            })
        })?;
        helpers.collect()
    }
}

pub(super) fn transcripts_of_codex(transcript: &Path) -> Vec<PathBuf> {
    let name = transcript.file_stem().unwrap_or_default().to_string_lossy();
    let id = name.len().checked_sub(ID_LENGTH);
    let parent = Parent {
        agent: Agent::Codex,
        id: id.and_then(|at| name.get(at..)).unwrap_or(&name).to_owned(),
        transcript: transcript.to_owned(),
        runs_since: None,
        tells_steps: false,
    };
    let helpers = parent.of_codex().unwrap_or_default().into_iter();
    helpers
        .map(|helper| helper.transcript)
        .filter(|path| wsl::is_near(path, transcript) && Saved::open(Agent::Codex, path).is_ok())
        .collect()
}

fn tail(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL_BYTES)))?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail)?;
    Ok(tail)
}

fn codex_end(path: &Path) -> (Option<Ending>, Option<u64>) {
    let ends = [
        (r#""type":"task_started""#, None),
        (r#""type":"task_complete""#, Some(Ending::Done)),
        (r#""type":"turn_aborted""#, Some(Ending::Stopped)),
    ];
    let tail = tail(path).unwrap_or_default();
    let tail = String::from_utf8_lossy(&tail);
    let ending = tail.lines().rev().find_map(|line| {
        let mut ends = ends.iter();
        ends.find(|(mark, _)| line.contains(mark))
            .map(|(_, ending)| *ending)
    });
    let last_ms = tail.lines().rev().find_map(|line| {
        let line = serde_json::from_str::<Value>(line).ok()?;
        text::iso_ms(line["timestamp"].as_str()?)
    });
    (ending.flatten(), last_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn save(path: &Path, lines: &[Value]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let lines = lines.iter().map(|line| format!("{line}\n"));
        fs::write(path, lines.collect::<String>()).unwrap();
    }

    fn seen(helpers: &[Helper]) -> Vec<(&str, &str, Option<Ending>, Option<String>)> {
        let helpers = helpers.iter();
        helpers
            .map(|helper| {
                (
                    helper.name.as_str(),
                    helper.task.as_str(),
                    helper.ended,
                    helper.doing.as_ref().map(Step::line),
                )
            })
            .collect()
    }

    fn parent(agent: Agent, id: &str, transcript: PathBuf) -> Parent {
        Parent {
            agent,
            id: id.to_owned(),
            transcript,
            runs_since: Some(0),
            tells_steps: true,
        }
    }

    #[test]
    fn a_short_name_finds_a_helper_only_when_no_other_goes_by_it() {
        let helper = |id: &str, place: &str| Helper {
            id: id.to_owned(),
            name: String::new(),
            task: format!("Task {id}"),
            place: place.to_owned(),
            ended: None,
            doing: None,
            transcript: PathBuf::new(),
            size: 0,
            written_ms: 0,
        };
        let helpers = [
            helper("1", "/root/first/review"),
            helper("2", "/root/second/review"),
            helper("3", "/root/paint"),
            helper("4", ""),
        ];
        for (name, found) in [
            ("/root/first/review", Some("1")),
            ("second/review", Some("2")),
            ("review", None),
            ("eview", None),
            ("paint", Some("3")),
            ("Task 4", Some("4")),
            ("2", Some("2")),
            ("roof", None),
        ] {
            let called = Helper::called(&helpers, name);
            assert_eq!(called.map(|helper| helper.id.as_str()), found, "{name}");
        }
    }

    #[test]
    fn a_helper_of_claude_tells_its_task_and_its_latest_step() {
        let home = folder("claude-helpers");
        let parent = parent(Agent::Claude, "s1", home.join("s1.jsonl"));
        assert!(parent.helpers(&[]).is_empty());
        let helpers = home.join("s1").join("subagents");
        let calls = |command: &str| {
            json!({"type":"assistant","isSidechain":true,"message":{"content":[
                {"type":"tool_use","id":"t","name":"Bash","input":{"command":command}}]}})
        };
        for (id, about) in [
            (
                "a1",
                json!({"agentType":"Explore","description":"Find the hinges"}),
            ),
            (
                "a2",
                json!({"agentType":"Plan","description":"Plan the gate","finished":true}),
            ),
        ] {
            save(&helpers.join(format!("agent-{id}.meta.json")), &[about]);
            save(
                &helpers.join(format!("agent-{id}.jsonl")),
                &[calls("ls"), json!([])],
            );
        }
        let known = parent.helpers(&[]);
        assert_eq!(
            seen(&known),
            [
                (
                    "Explore",
                    "Find the hinges",
                    None,
                    Some("Bash: ls".to_owned())
                ),
                ("Plan", "Plan the gate", Some(Ending::Done), None),
            ]
        );
        assert_eq!(parent.helpers(&known), known);
        let ended = Parent {
            runs_since: None,
            ..parent
        };
        assert_eq!(ended.helpers(&known)[0].ended, Some(Ending::Stopped));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_helper_of_codex_is_found_through_its_parent() {
        let home = folder("codex-helpers");
        let sessions = home.join("sessions").join("2026");
        let event = |kind: &str| json!({"type":"event_msg","payload":{"type":kind}});
        let call = json!({"type":"response_item","payload":{"type":"function_call",
            "name":"shell","call_id":"c","arguments":"{\"cmd\":\"ls\"}"}});
        let connection = Connection::open(home.join("state_5.sqlite")).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE threads (id TEXT, rollout_path TEXT, created_at INTEGER, \
                 agent_nickname TEXT, agent_role TEXT, first_user_message TEXT, \
                 agent_path TEXT);\
                 CREATE TABLE thread_spawn_edges (parent_thread_id TEXT, \
                 child_thread_id TEXT, status TEXT);",
            )
            .unwrap();
        for (at, (id, parent, said, lines)) in [
            (
                "h1",
                "t1",
                "Oil the hinge",
                vec![event("task_started"), call.clone()],
            ),
            ("h2", "h1", "", vec![call, event("task_complete")]),
            ("h3", "t2", "", vec![event("task_started")]),
        ]
        .into_iter()
        .enumerate()
        {
            let path = sessions.join(format!("{id}.jsonl"));
            save(&path, &lines);
            connection
                .execute(
                    "INSERT INTO threads VALUES \
                     (?1, ?2, ?3, 'Ada', 'worker', ?4, '/root/find_the_hinges')",
                    params![id, path.to_string_lossy(), at, said],
                )
                .unwrap();
            connection
                .execute(
                    "INSERT INTO thread_spawn_edges VALUES (?1, ?2, 'open')",
                    params![parent, id],
                )
                .unwrap();
        }
        let parent = parent(Agent::Codex, "t1", sessions.join("t1.jsonl"));
        let known = parent.helpers(&[]);
        assert_eq!(
            seen(&known),
            [
                (
                    "Ada, worker",
                    "Oil the hinge",
                    None,
                    Some("shell: ls".to_owned())
                ),
                ("Ada, worker", "Find the hinges", Some(Ending::Done), None),
            ]
        );
        assert_eq!(parent.helpers(&known), known);
        if cfg!(windows) {
            for (id, far) in [
                ("h4", r"\\orchard\sessions\h4.jsonl"),
                ("h5", r"\\?\UNC\orchard\sessions\h5.jsonl"),
                ("h6", r"\\wsl.localhost\Ubuntu\home\h6.jsonl"),
            ] {
                let asked = "INSERT INTO threads VALUES (?1, ?2, 9, 'Ada', 'worker', '', '/root')";
                connection.execute(asked, [id, far]).unwrap();
                let asked = "INSERT INTO thread_spawn_edges VALUES ('t1', ?1, 'open')";
                connection.execute(asked, [id]).unwrap();
            }
            assert_eq!(parent.of_codex().unwrap().len(), 5);
            assert_eq!(parent.helpers(&known), known);
        }

        let path = sessions.join("h1.jsonl");
        let long_ago = fs::metadata(&path).unwrap().modified().unwrap();
        let more = [
            ("turn_aborted", Some(Ending::Stopped)),
            ("task_started", None),
        ];
        for (what, ended) in more {
            let line = json!({"timestamp": "2100-01-01T00:00:00Z", "payload": {"type": what}});
            let mut file = File::options().append(true).open(&path).unwrap();
            writeln!(file, "{line}").unwrap();
            file.set_modified(long_ago).unwrap();
            let parent = Parent {
                runs_since: Some(4_000_000_000_000),
                ..parent.clone()
            };
            assert_eq!(parent.helpers(&known)[0].ended, ended);
        }
        let printed = "x".repeat(TAIL_BYTES as usize);
        save(&path, &[event("task_started"), json!({"payload": printed})]);
        let parent = Parent {
            runs_since: Some(1),
            ..parent
        };
        assert_eq!(parent.helpers(&[])[0].ended, None);
        drop(connection);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_helper_of_antigravity_is_found_through_its_parent() {
        let home = folder("antigravity-helpers");
        let place = |id: &str| antigravity::transcript(&home, "antigravity-cli", id);
        fs::create_dir_all(home.join("antigravity-cli")).unwrap();
        let database = home
            .join("antigravity-cli")
            .join("conversation_summaries.db");
        let connection = Connection::open(database).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE conversation_summaries (conversation_id TEXT, agent_name TEXT, \
                 title TEXT, preview TEXT, app_data_dir TEXT, killed INTEGER, \
                 not_fully_idle INTEGER, status TEXT, parent_conversation_id TEXT);",
            )
            .unwrap();
        for (id, killed, status) in [
            ("h1", false, "CASCADE_RUN_STATUS_RUNNING"),
            ("h2", false, "CASCADE_RUN_STATUS_IDLE"),
            ("h3", true, "CASCADE_RUN_STATUS_RUNNING"),
        ] {
            save(
                &place(id),
                &[
                    json!({"type":"PLANNER_RESPONSE","step_index":1,"tool_calls":[
                    {"name":"run_command","args":{"CommandLine":"\"ls\""}}]}),
                ],
            );
            connection
                .execute(
                    "INSERT INTO conversation_summaries VALUES \
                     (?1, 'research', 'Find the hinges', '', '', ?2, 0, ?3, 'c1')",
                    params![id, killed, status],
                )
                .unwrap();
        }
        let parent = parent(Agent::Antigravity, "c1", place("c1"));
        let known = parent.helpers(&[]);
        assert_eq!(
            seen(&known),
            [
                (
                    "research",
                    "Find the hinges",
                    None,
                    Some("run_command: ls".to_owned())
                ),
                ("research", "Find the hinges", Some(Ending::Done), None),
                ("research", "Find the hinges", Some(Ending::Stopped), None),
            ]
        );
        assert_eq!(parent.helpers(&known), known);
        drop(connection);
        fs::remove_dir_all(home).unwrap();
    }
}
