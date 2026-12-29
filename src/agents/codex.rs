use super::index::{Usage, UsageEntry};
use super::limits::Limits;
use super::{Agent, Origin, SessionRecord, Tally, read_only, text};
use crate::wsl;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const DATABASE: &str = "state_5.sqlite";
const LONG: &str = r"\\?\";
const TAIL_BYTES: u64 = 1024 * 1024;

#[derive(Deserialize)]
struct Named {
    id: String,
    thread_name: String,
}

fn names(home: &Path) -> HashMap<String, String> {
    fs::read_to_string(home.join("session_index.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Named>(line).ok())
        .map(|named| (named.id, named.thread_name))
        .collect()
}

pub fn sessions(home: &Path) -> rusqlite::Result<Vec<SessionRecord>> {
    let database = home.join(DATABASE);
    if !database.is_file() {
        return Ok(Vec::new());
    }
    let mut names = names(home);
    let connection = read_only(&database)?;
    let has_names = connection.prepare("SELECT name FROM threads").is_ok();
    let name = if has_names { "name" } else { "NULL" };
    let mut statement = connection.prepare(&format!(
        "SELECT id, rollout_path, updated_at, source, cwd, title, git_branch, archived, model, \
         first_user_message, {name} FROM threads"
    ))?;
    statement
        .query_map([], |row| {
            let id: String = row.get(0)?;
            let source: String = row.get(3)?;
            let title: String = row.get(5)?;
            let first: String = row.get(9)?;
            let name: Option<String> = row.get(10)?;
            let title = names
                .remove(&id)
                .or(name)
                .unwrap_or_else(|| text::titled(Agent::Codex, [&title, &first]));
            let own_title = Some(text::titled(Agent::Codex, [&first])).filter(|own| *own != title);
            let path = |at: usize| -> rusqlite::Result<PathBuf> {
                let path: String = row.get(at)?;
                Ok(path.trim_start_matches(LONG).into())
            };
            Ok(SessionRecord {
                id,
                agent: Agent::Codex,
                title,
                cwd: Some(path(4)?),
                branch: row.get(6)?,
                model: row.get(8)?,
                updated_ms: row.get::<_, u64>(2)? * 1_000,
                origin: match source.as_str() {
                    "vscode" => Origin::Editor,
                    "cli" => Origin::Terminal,
                    _ => Origin::Headless,
                },
                archived: row.get(7)?,
                transcript: path(1)?,
                tally: Tally {
                    own_title,
                    ..Tally::default()
                },
            })
        })?
        .collect()
}

pub fn saved(beside: &Path, id: &str) -> io::Result<PathBuf> {
    let database = beside
        .ancestors()
        .map(|folder| folder.join(DATABASE))
        .find(|database| database.is_file())
        .ok_or(io::ErrorKind::NotFound)?;
    let path = read_only(&database)
        .and_then(|connection| {
            let of = "SELECT rollout_path FROM threads WHERE id = ?1";
            connection.query_row(of, [id], |row| row.get::<_, String>(0))
        })
        .map_err(io::Error::other)?;
    let path = path.trim_start_matches(LONG);
    Ok(wsl::split(beside).map_or_else(|| path.into(), |(distro, _)| wsl::unc(&distro, path)))
}

#[derive(Deserialize)]
struct Line {
    timestamp: String,
    payload: Payload,
}

#[derive(Deserialize)]
struct Payload {
    response_id: Option<String>,
    model: Option<String>,
    usage: Option<Tokens>,
    rate_limits: Option<Value>,
    info: Option<Info>,
    model_context_window: Option<u64>,
    effort: Option<String>,
    approval_policy: Option<Value>,
    #[serde(default)]
    sandbox_policy: Value,
    #[serde(default)]
    approvals_reviewer: Value,
    #[serde(default)]
    thread_settings: Value,
    parent_thread_id: Option<String>,
}

fn mode(asks: &Value, sandbox: &str, reviewer: &Value) -> String {
    let is_reviewed = reviewer == "auto_review";
    let mode = match sandbox {
        "read-only" if asks == "on-request" && !is_reviewed => "read-only",
        "workspace-write" if asks == "on-request" && is_reviewed => "approve-for-me",
        "workspace-write" if asks == "on-request" => "workspace-write",
        "danger-full-access" if asks == "never" => "skip",
        _ => "custom",
    };
    mode.to_owned()
}

impl Payload {
    fn mode(&self) -> Option<String> {
        let set = &self.thread_settings;
        if set.is_null() {
            let sandbox = self.sandbox_policy["type"].as_str()?;
            return Some(mode(
                self.approval_policy.as_ref()?,
                sandbox,
                &self.approvals_reviewer,
            ));
        }
        let sandbox = match set["active_permission_profile"]["id"].as_str() {
            Some(":read-only") => "read-only",
            Some(":workspace") => "workspace-write",
            Some(":danger-full-access") => "danger-full-access",
            Some(own) => own,
            None if set["permission_profile"]["type"] == "disabled" => "danger-full-access",
            None => {
                let allowed = set["permission_profile"]["file_system"]["entries"].as_array()?;
                if allowed.iter().any(|entry| entry["access"] == "write") {
                    "workspace-write"
                } else {
                    "read-only"
                }
            }
        };
        Some(mode(
            &set["approval_policy"],
            sandbox,
            &set["approvals_reviewer"],
        ))
    }
}

#[derive(Deserialize)]
struct Info {
    last_token_usage: Option<Held>,
    model_context_window: Option<u64>,
}

#[derive(Deserialize)]
struct Held {
    total_tokens: u64,
}

#[derive(Deserialize)]
struct Tokens {
    input_tokens: u64,
    #[serde(default)]
    cached_input_tokens: u64,
    #[serde(default)]
    cache_write_input_tokens: u64,
    output_tokens: u64,
}

pub fn read_line(line: &str, limits: &mut Option<Limits>, tally: &mut Tally) -> Option<UsageEntry> {
    let usage = line.contains(r#""type":"token_usage_record""#);
    if !usage
        && tally.started_ms.is_some()
        && !line.contains(r#""type":"turn_context""#)
        && !line.contains(r#""type":"thread_settings_applied""#)
        && !line.contains(r#""rate_limits":{"#)
        && !line.contains(r#""model_context_window":"#)
    {
        return None;
    }
    let line: Line = serde_json::from_str(line).ok()?;
    let at_ms = text::iso_ms(&line.timestamp)?;
    if tally.started_ms.is_none() {
        tally.started_by.clone_from(&line.payload.parent_thread_id);
        tally.started_ms = Some(at_ms);
    }
    if !usage {
        let set = &line.payload.thread_settings;
        if set.is_object() {
            tally.set_ms = Some(at_ms);
        }
        let effort = set["reasoning_effort"].as_str().map(str::to_owned);
        let model = set["model"].as_str().map(str::to_owned);
        tally.mode = line.payload.mode().or(tally.mode.take());
        tally.model = line.payload.model.or(model).or(tally.model.take());
        tally.effort = line.payload.effort.or(effort).or(tally.effort.take());
        let info = line.payload.info;
        tally.window = info
            .as_ref()
            .and_then(|info| info.model_context_window)
            .or(line.payload.model_context_window)
            .or(tally.window);
        tally.tokens = info
            .and_then(|info| info.last_token_usage)
            .map(|held| held.total_tokens)
            .or(tally.tokens);
        let windows = graphite_usage_limits::codex(&line.payload.rate_limits?);
        if !windows.is_empty() && limits.as_ref().is_none_or(|known| known.at_ms <= at_ms) {
            *limits = Some(Limits::of(Agent::Codex, at_ms, windows));
        }
        return None;
    }
    let tokens = line.payload.usage?;
    Some(UsageEntry {
        id: line.payload.response_id?,
        at_ms,
        model: line.payload.model?,
        usage: Usage {
            input: tokens
                .input_tokens
                .saturating_sub(tokens.cached_input_tokens + tokens.cache_write_input_tokens),
            output: tokens.output_tokens,
            cache_read: tokens.cached_input_tokens,
            cache_write: tokens.cache_write_input_tokens,
        },
    })
}

pub fn set_ms(transcript: &Path) -> Option<u64> {
    let mut file = File::open(transcript).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL_BYTES)))
        .ok()?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail).ok()?;
    let mut tally = Tally::default();
    for line in String::from_utf8_lossy(&tail).lines() {
        read_line(line, &mut None, &mut tally);
    }
    tally.set_ms
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    #[test]
    fn a_long_path_is_the_same_file_as_a_short_one() {
        let home = std::env::temp_dir().join(format!("lattice-codex-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let database = Connection::open(home.join("state_5.sqlite")).unwrap();
        database
            .execute_batch(
                r"CREATE TABLE threads (id, rollout_path, updated_at, source, cwd, title,
                      git_branch, archived, model, first_user_message);
                  INSERT INTO threads VALUES ('a', '\\?\C:\orchard\a.jsonl', 1, 'cli',
                      '\\?\C:\orchard', 'Mend the gate', NULL, 0, NULL, 'Mend the gate');",
            )
            .unwrap();
        drop(database);
        let sessions = sessions(&home).unwrap();
        assert_eq!(sessions[0].transcript, Path::new(r"C:\orchard\a.jsonl"));
        assert_eq!(sessions[0].cwd.as_deref(), Some(Path::new(r"C:\orchard")));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_last_name_codex_was_given_is_the_title_also_after_the_session_goes_on() {
        let home = std::env::temp_dir().join(format!("lattice-codex-names-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        Connection::open(home.join("state_5.sqlite"))
            .unwrap()
            .execute_batch(
                "CREATE TABLE threads (id, rollout_path, updated_at, source, cwd, title,
                      git_branch, archived, model, first_user_message);
                  INSERT INTO threads VALUES ('a', 'a.jsonl', 2, 'cli', 'orchard',
                      'Mend the gate', NULL, 0, NULL, 'Mend the gate');
                  INSERT INTO threads VALUES ('b', 'b.jsonl', 1, 'cli', 'orchard',
                      'Oil the hinge', NULL, 1, NULL, 'Oil the hinge');",
            )
            .unwrap();
        let named = |name: &str| format!("{{\"id\":\"a\",\"thread_name\":\"{name}\"}}\n");
        fs::write(
            home.join("session_index.jsonl"),
            named("The gate") + &named("The garden gate"),
        )
        .unwrap();
        let known = sessions(&home).unwrap();
        let titles = known
            .iter()
            .map(|known| (known.title.as_str(), known.tally.own_title.as_deref()))
            .collect::<Vec<_>>();
        assert_eq!(
            titles,
            [
                ("The garden gate", Some("Mend the gate")),
                ("Oil the hinge", None)
            ]
        );
        assert!(!known[0].archived && known[1].archived);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_name_you_gave_is_the_title() {
        let home = std::env::temp_dir().join(format!("lattice-codex-name-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let database = Connection::open(home.join(DATABASE)).unwrap();
        database
            .execute_batch(
                r"CREATE TABLE threads (id, rollout_path, updated_at, source, cwd, title,
                      git_branch, archived, model, first_user_message, name);
                  INSERT INTO threads VALUES
                      ('a', 'a.jsonl', 1, 'cli', 'orchard', 'Mend it', NULL, 0, NULL, 'Mend it',
                          'The gate'),
                      ('b', 'b.jsonl', 1, 'cli', 'orchard', 'Mend it', NULL, 0, NULL, 'Mend it',
                          NULL);",
            )
            .unwrap();
        drop(database);
        let titles = sessions(&home).unwrap().into_iter();
        let titles = titles.map(|session| session.title).collect::<Vec<_>>();
        assert_eq!(titles, ["The gate", "Mend it"]);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn cached_tokens_are_not_counted_twice() {
        let entry = read_line(
            r#"{"timestamp":"1970-01-02T00:00:00Z","type":"token_usage_record","payload":{"response_id":"r1","model":"gpt-6.3-astra","usage":{"input_tokens":100,"cached_input_tokens":60,"cache_write_input_tokens":0,"output_tokens":9}}}"#,
            &mut None,
            &mut Tally::default(),
        )
        .unwrap();
        assert_eq!(
            entry.usage,
            Usage {
                input: 40,
                output: 9,
                cache_read: 60,
                cache_write: 0
            }
        );
    }

    #[test]
    fn codex_says_how_full_it_is_and_how_large_the_window_is() {
        let mut tally = Tally::default();
        read_line(
            r#"{"timestamp":"1970-01-02T00:00:00Z","type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"total_tokens":1200},"model_context_window":258400},"rate_limits":null}}"#,
            &mut None,
            &mut tally,
        );
        assert_eq!((tally.tokens, tally.window), (Some(1200), Some(258_400)));
    }

    #[test]
    fn codex_says_what_it_may_do_without_asking() {
        let mut tally = Tally::default();
        for (sandbox, asks, reviewer, mode) in [
            ("read-only", "on-request", "user", "read-only"),
            ("workspace-write", "on-request", "user", "workspace-write"),
            (
                "workspace-write",
                "on-request",
                "auto_review",
                "approve-for-me",
            ),
            ("danger-full-access", "never", "user", "skip"),
            ("workspace-write", "never", "user", "custom"),
        ] {
            let line = format!(
                r#"{{"timestamp":"1970-01-03T00:00:00Z","type":"turn_context","payload":{{"approval_policy":"{asks}","sandbox_policy":{{"type":"{sandbox}"}},"approvals_reviewer":"{reviewer}"}}}}"#
            );
            read_line(&line, &mut None, &mut tally);
            assert_eq!(tally.mode.as_deref(), Some(mode));
        }
    }

    #[test]
    fn codex_says_at_once_what_you_changed_in_its_terminal() {
        let mut tally = Tally {
            started_ms: Some(1),
            mode: Some("skip".to_owned()),
            ..Tally::default()
        };
        let mut set = |asks: &str, profile: &str| {
            let line = format!(
                r#"{{"timestamp":"1970-01-03T00:00:00Z","type":"event_msg","payload":{{"type":"thread_settings_applied","thread_settings":{{"approval_policy":"{asks}","approvals_reviewer":"user",{profile},"reasoning_effort":"low"}}}}}}"#
            );
            read_line(&line, &mut None, &mut tally);
            tally.mode.clone().unwrap()
        };
        let managed = r#""permission_profile":{"type":"managed"}"#;
        let active = |id: &str| format!(r#"{managed},"active_permission_profile":{{"id":"{id}"}}"#);
        assert_eq!(set("on-request", managed), "skip");
        let of = |access: &str| {
            let entries = format!(r#""entries":[{{"access":"read"}},{{"access":"{access}"}}]"#);
            format!(r#""permission_profile":{{"type":"managed","file_system":{{{entries}}}}}"#)
        };
        assert_eq!(set("on-request", &of("read")), "read-only");
        assert_eq!(set("on-request", &of("write")), "workspace-write");
        assert_eq!(set("on-request", &active(":read-only")), "read-only");
        assert_eq!(set("on-request", &active(":workspace")), "workspace-write");
        assert_eq!(set("on-request", &active("mine")), "custom");
        assert_eq!(
            set("never", r#""permission_profile":{"type":"disabled"}"#),
            "skip"
        );
        assert_eq!(tally.set_ms, Some(2 * 86_400_000));
        assert_eq!(tally.effort.as_deref(), Some("low"));
    }

    #[test]
    fn codex_says_when_it_started_and_how_hard_it_thinks() {
        let mut tally = Tally::default();
        for line in [
            r#"{"timestamp":"1970-01-02T00:00:00Z","type":"session_meta","payload":{"id":"a"}}"#,
            r#"{"timestamp":"1970-01-03T00:00:00Z","type":"turn_context","payload":{"effort":"medium"}}"#,
            r#"{"timestamp":"1970-01-03T00:00:00Z","type":"event_msg","payload":{"type":"agent_message"}}"#,
        ] {
            assert_eq!(read_line(line, &mut None, &mut tally), None);
        }
        assert_eq!(tally.started_ms, Some(86_400_000));
        assert_eq!(tally.effort.as_deref(), Some("medium"));
    }

    #[test]
    fn only_the_first_line_names_the_session_a_helper_belongs_to() {
        let line = |parent: &str| {
            format!(
                r#"{{"timestamp":"1970-01-02T00:00:00Z","type":"session_meta","payload":{{"id":"helper"{parent},"model_context_window":9}}}}"#
            )
        };
        let mut tally = Tally::default();
        read_line(
            &line(r#","parent_thread_id":"lead""#),
            &mut None,
            &mut tally,
        );
        read_line(
            &line(r#","parent_thread_id":"other""#),
            &mut None,
            &mut tally,
        );
        assert_eq!(tally.started_by.as_deref(), Some("lead"));
        let mut tally = Tally::default();
        read_line(&line(""), &mut None, &mut tally);
        read_line(
            &line(r#","parent_thread_id":"other""#),
            &mut None,
            &mut tally,
        );
        assert_eq!(tally.started_by, None);
    }

    #[test]
    fn the_newest_limits_are_kept() {
        let line = |day: u8, percent: u8| {
            format!(
                r#"{{"timestamp":"2026-12-{day}T00:00:00Z","type":"event_msg","payload":{{"type":"token_count","rate_limits":{{"primary":{{"used_percent":{percent},"window_minutes":300,"resets_at":5}},"secondary":null}}}}}}"#
            )
        };
        let mut limits = None;
        read_line(&line(20, 30), &mut limits, &mut Tally::default());
        read_line(&line(10, 90), &mut limits, &mut Tally::default());
        let limits = limits.unwrap();
        assert_eq!(limits.windows[0].used_percent, 30.);
        assert_eq!(limits.windows[0].resets_ms, Some(5_000));
    }
}
