use super::index::{Usage, UsageEntry};
use super::limits::{Limits, Window};
use super::{Agent, Origin, SessionRecord, text};
use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;
use std::path::{Path, PathBuf};

pub fn sessions(home: &Path) -> rusqlite::Result<Vec<SessionRecord>> {
    let database = home.join("state_5.sqlite");
    if !database.is_file() {
        return Ok(Vec::new());
    }
    let connection = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut statement = connection.prepare(
        "SELECT id, rollout_path, updated_at, source, cwd, title, git_branch, archived, model, \
         first_user_message FROM threads",
    )?;
    statement
        .query_map([], |row| {
            let source: String = row.get(3)?;
            let title: String = row.get(5)?;
            let first: String = row.get(9)?;
            let cwd: String = row.get(4)?;
            Ok(SessionRecord {
                id: row.get(0)?,
                agent: Agent::Codex,
                title: text::title(&title)
                    .or_else(|| text::title(&first))
                    .unwrap_or_else(|| "Untitled session".to_owned()),
                cwd: Some(PathBuf::from(cwd.trim_start_matches(r"\\?\"))),
                branch: row.get(6)?,
                model: row.get(8)?,
                updated_ms: row.get::<_, u64>(2)? * 1_000,
                origin: match source.as_str() {
                    "vscode" => Origin::Editor,
                    "cli" => Origin::Terminal,
                    _ => Origin::Headless,
                },
                archived: row.get(7)?,
                transcript: PathBuf::from(row.get::<_, String>(1)?),
            })
        })?
        .collect()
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
    rate_limits: Option<RateLimits>,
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

#[derive(Deserialize)]
struct RateLimits {
    primary: Option<RateWindow>,
    secondary: Option<RateWindow>,
}

#[derive(Deserialize)]
struct RateWindow {
    used_percent: f64,
    window_minutes: Option<u64>,
    resets_at: Option<u64>,
}

pub fn read_line(line: &str, limits: &mut Option<Limits>) -> Option<UsageEntry> {
    let usage = line.contains(r#""type":"token_usage_record""#);
    if !usage && !line.contains(r#""rate_limits":{"#) {
        return None;
    }
    let line: Line = serde_json::from_str(line).ok()?;
    let at_ms = text::iso_ms(&line.timestamp)?;
    if !usage {
        let found = line.payload.rate_limits?;
        let windows = [found.primary, found.secondary]
            .into_iter()
            .flatten()
            .map(|window| Window {
                minutes: window.window_minutes.unwrap_or_default(),
                used_percent: window.used_percent,
                resets_ms: window.resets_at.map(|seconds| seconds * 1_000),
                scope: None,
            })
            .collect::<Vec<_>>();
        if !windows.is_empty() && limits.as_ref().is_none_or(|known| known.at_ms <= at_ms) {
            *limits = Some(Limits {
                account: None,
                agent: Agent::Codex,
                at_ms,
                windows,
            });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_tokens_are_not_counted_twice() {
        let entry = read_line(
            r#"{"timestamp":"1970-01-02T00:00:00Z","type":"token_usage_record","payload":{"response_id":"r1","model":"gpt-6.3-astra","usage":{"input_tokens":100,"cached_input_tokens":60,"cache_write_input_tokens":0,"output_tokens":9}}}"#,
            &mut None,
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
    fn the_newest_limits_are_kept() {
        let line = |day: u8, percent: u8| {
            format!(
                r#"{{"timestamp":"2026-12-{day}T00:00:00Z","type":"event_msg","payload":{{"type":"token_count","rate_limits":{{"primary":{{"used_percent":{percent},"window_minutes":300,"resets_at":5}},"secondary":null}}}}}}"#
            )
        };
        let mut limits = None;
        read_line(&line(20, 30), &mut limits);
        read_line(&line(10, 90), &mut limits);
        let limits = limits.unwrap();
        assert_eq!(limits.windows[0].used_percent, 30.);
        assert_eq!(limits.windows[0].resets_ms, Some(5_000));
    }
}
