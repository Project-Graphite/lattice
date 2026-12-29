use super::index::{Usage, UsageEntry};
use super::{Agent, Origin, SessionRecord, Tally, text};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Head {
    pub title: Option<String>,
    pub named: bool,
    #[serde(default)]
    pub own_title: Option<String>,
    #[serde(skip)]
    pub lacks_own_title: bool,
    #[serde(skip)]
    pub lacks_starter: bool,
    pub prompt: Option<String>,
    pub cwd: Option<String>,
    pub branch: Option<String>,
    pub model: Option<String>,
    pub entrypoint: Option<String>,
    pub tally: Tally,
}

impl Head {
    pub fn is_outdated(&self) -> bool {
        self.lacks_own_title || self.lacks_starter
    }

    pub fn is_headless(&self) -> bool {
        let entrypoint = self.entrypoint.as_ref();
        entrypoint.is_some_and(|entry| entry.starts_with("sdk"))
    }
}

#[derive(Deserialize)]
struct Origins {
    id: String,
    via: String,
    started: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    #[serde(rename = "type")]
    kind: String,
    timestamp: Option<String>,
    cwd: Option<String>,
    git_branch: Option<String>,
    entrypoint: Option<String>,
    effort: Option<String>,
    is_meta: Option<bool>,
    is_compact_summary: Option<bool>,
    is_sidechain: Option<bool>,
    spoken_on_call: Option<Value>,
    compact_metadata: Option<Compacted>,
    total_lines_added: Option<u64>,
    total_lines_removed: Option<u64>,
    #[serde(rename = "totalCostUSD")]
    total_cost: Option<f64>,
    pr_number: Option<u64>,
    pr_url: Option<String>,
    ai_title: Option<String>,
    custom_title: Option<String>,
    session_id: Option<String>,
    #[serde(default)]
    sessions: Vec<Origins>,
    message: Option<Message>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Compacted {
    post_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    model: Option<String>,
    usage: Option<Tokens>,
    content: Option<Value>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Tokens {
    input_tokens: u64,
    output_tokens: u64,
    cache_creation_input_tokens: u64,
    cache_read_input_tokens: u64,
}

pub fn read_line(line: &str, head: &mut Head) -> Option<UsageEntry> {
    let assistant = line.contains(r#""type":"assistant""#);
    let wanted = assistant
        || line.contains(r#""type":"ai-title""#)
        || line.contains(r#""type":"custom-title""#)
        || line.contains(r#""subtype":"compact_boundary""#)
        || line.contains(r#""type":"cost-state""#)
        || line.contains(r#""type":"pr-link""#)
        || line.contains(r#""type":"derived-from""#)
        || (head.prompt.is_none() && line.contains(r#""type":"user""#));
    if !wanted {
        return None;
    }
    let line: Line = serde_json::from_str(line).ok()?;
    if head.tally.started_ms.is_none() {
        head.tally.started_ms = line.timestamp.as_deref().and_then(text::iso_ms);
    }
    match line.kind.as_str() {
        "ai-title" => {
            head.own_title = line.ai_title.or(head.own_title.take());
            if !head.named {
                head.title.clone_from(&head.own_title);
            }
        }
        "custom-title" => {
            if !head.named {
                head.own_title = head.own_title.take().or(head.title.take());
            }
            head.named = true;
            head.title = line.custom_title;
        }
        "cost-state" => {
            head.tally.lines = line.total_lines_added.zip(line.total_lines_removed);
            head.tally.cost = line.total_cost;
        }
        "pr-link" => {
            head.tally.pull_request = line.pr_number.zip(line.pr_url);
        }
        "derived-from" if head.tally.started_by.is_none() => {
            let own = line.session_id;
            let starter = line.sessions.into_iter().find(|from| {
                from.via == "subprocess"
                    && from.started.is_some()
                    && from.started == own
                    && from.started.as_ref() != Some(&from.id)
            });
            head.tally.started_by = starter.map(|from| from.id);
        }
        "user" | "assistant" => {
            head.cwd = line.cwd.or(head.cwd.take());
            head.branch = line.git_branch.or(head.branch.take());
            head.entrypoint = line.entrypoint.or(head.entrypoint.take());
            if line.is_sidechain != Some(true) {
                head.tally.effort = line.effort.or(head.tally.effort.take());
            }
        }
        "system" => {
            head.tally.tokens = line
                .compact_metadata
                .and_then(|compacted| compacted.post_tokens)
                .or(head.tally.tokens);
        }
        _ => {}
    }
    let message = line.message?;
    if line.kind == "user" {
        if line.is_meta != Some(true)
            && line.is_compact_summary != Some(true)
            && line.spoken_on_call.is_none()
        {
            head.prompt = message.content.as_ref().and_then(first_text);
        }
        return None;
    }
    let model = message.model.filter(|model| !model.starts_with('<'))?;
    head.model = Some(model.clone());
    let tokens = message.usage?;
    let held =
        tokens.input_tokens + tokens.cache_read_input_tokens + tokens.cache_creation_input_tokens;
    if held > 0 && line.is_sidechain != Some(true) {
        head.tally.tokens = Some(held);
    }
    Some(UsageEntry {
        id: message.id?,
        at_ms: text::iso_ms(&line.timestamp?)?,
        model,
        usage: Usage {
            input: tokens.input_tokens,
            output: tokens.output_tokens,
            cache_read: tokens.cache_read_input_tokens,
            cache_write: tokens.cache_creation_input_tokens,
        },
    })
}

fn first_text(content: &Value) -> Option<String> {
    match content {
        Value::String(text) => text::title(text),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| block["text"].as_str())
            .find_map(text::title),
        _ => None,
    }
}

pub fn record(path: &Path, updated_ms: u64, head: &Head) -> Option<SessionRecord> {
    let cwd = head.cwd.as_ref()?;
    let titled = |title: &Option<String>| {
        let title = title.as_ref().or(head.prompt.as_ref());
        title.map_or_else(|| text::UNTITLED.to_owned(), String::clone)
    };
    Some(SessionRecord {
        id: path.file_stem()?.to_str()?.to_owned(),
        agent: Agent::Claude,
        title: titled(&head.title),
        cwd: Some(PathBuf::from(cwd)),
        branch: head
            .branch
            .clone()
            .filter(|branch| !branch.is_empty() && branch != "HEAD"),
        model: head.model.clone(),
        updated_ms,
        origin: match head.entrypoint.as_deref() {
            Some("claude-vscode") => Origin::Editor,
            Some("claude-desktop") => Origin::App,
            _ if head.is_headless() => Origin::Headless,
            _ => Origin::Terminal,
        },
        archived: false,
        transcript: path.to_owned(),
        tally: Tally {
            own_title: head.named.then(|| titled(&head.own_title)),
            ..head.tally.clone()
        },
    })
}

const LARGE: u64 = 1_000_000;
const SMALL: u64 = 200_000;
const AUTOMATIC: u64 = 400_000;

fn model_window(model: &str, tokens: u64) -> Option<(u64, bool)> {
    let mut parts = model.strip_prefix("claude-")?.split(['-', '[']);
    let family = parts.next()?;
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts
        .next()
        .filter(|part| part.len() < 8)
        .and_then(|part| part.parse::<u32>().ok())
        .unwrap_or(0);
    let native = match family {
        "fable" | "mythos" => true,
        "sonnet" => major >= 5,
        "opus" => (major, minor) >= (4, 7),
        "haiku" => (major, minor) >= (5, 5),
        _ => return None,
    };
    if native {
        Some((LARGE, true))
    } else if model.ends_with("[1m]") || tokens > SMALL {
        Some((LARGE, false))
    } else {
        (family == "haiku" || (major, minor) < (4, 6)).then_some((SMALL, false))
    }
}

pub fn window(model: &str, tokens: u64, settings: &Value) -> Option<u64> {
    let (mut full, native) = model_window(model, tokens)?;
    let env = |name: &str| settings["env"][name].as_str();
    if env("CLAUDE_CODE_DISABLE_1M_CONTEXT") == Some("1") {
        full = full.min(SMALL);
    }
    let chosen = env("CLAUDE_CODE_AUTO_COMPACT_WINDOW")
        .and_then(|value| value.parse().ok())
        .or_else(|| {
            [&settings["modelSettings"][model], settings]
                .map(|set| &set["autoCompactWindow"])
                .into_iter()
                .find(|set| !set.is_null())?
                .as_u64()
        });
    let compacts = chosen
        .unwrap_or(if native { AUTOMATIC } else { full })
        .min(full);
    Some(if tokens > compacts { full } else { compacts })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_described_by_its_own_lines() {
        let mut head = Head::default();
        for line in [
            r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"noise"},"cwd":"C:\\work"}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"Fix the login page"}]},"cwd":"C:\\work","gitBranch":"main","entrypoint":"cli"}"#,
            r#"{"type":"ai-title","aiTitle":"Repair login"}"#,
        ] {
            assert_eq!(read_line(line, &mut head), None);
        }
        let entry = read_line(
            r#"{"type":"assistant","timestamp":"1970-01-02T00:00:00Z","message":{"id":"m1","model":"claude-opus-5-6","usage":{"input_tokens":2,"output_tokens":7,"cache_read_input_tokens":5,"cache_creation_input_tokens":3},"content":[]}}"#,
            &mut head,
        )
        .unwrap();
        assert_eq!(entry.usage.output, 7);
        assert_eq!(entry.at_ms, 86_400_000);
        let record = record(Path::new("C:/p/abc.jsonl"), 9, &head).unwrap();
        assert_eq!(
            (record.id.as_str(), record.title.as_str(), record.origin),
            ("abc", "Repair login", Origin::Terminal)
        );
        assert_eq!(head.prompt.as_deref(), Some("Fix the login page"));
    }

    #[test]
    fn a_job_names_the_session_that_started_it_and_nothing_else_does() {
        let starter = |sessions: &str| {
            let mut head = Head::default();
            let line = format!(
                r#"{{"type":"derived-from","v":1,"sessionId":"job","sessions":[{sessions}]}}"#
            );
            read_line(&line, &mut head);
            read_line(
                r#"{"type":"derived-from","v":1,"sessionId":"job","sessions":[{"type":"claude_code_session","id":"job","via":"compact"}]}"#,
                &mut head,
            );
            head.tally.started_by
        };
        let subprocess =
            r#"{"type":"claude_code_session","id":"lead","via":"subprocess","started":"job"}"#;
        let compact = r#"{"type":"claude_code_session","id":"job","via":"compact"}"#;
        assert_eq!(starter(subprocess).as_deref(), Some("lead"));
        let both = format!("{compact},{subprocess}");
        assert_eq!(starter(&both).as_deref(), Some("lead"));
        for other in [
            compact,
            r#"{"type":"claude_code_session","id":"job","via":"resume"}"#,
            r#"{"type":"claude_code_session","id":"lead","via":"fork"}"#,
            r#"{"type":"claude_code_session","id":"lead","via":"subprocess","started":"another"}"#,
            r#"{"type":"claude_code_session","id":"job","via":"subprocess","started":"job"}"#,
            r#"{"type":"claude_code_session","id":"lead","via":"subprocess"}"#,
        ] {
            assert_eq!(starter(other), None, "{other}");
        }
    }

    #[test]
    fn a_session_is_not_named_after_words_said_on_a_call() {
        let mut head = Head::default();
        for line in [
            r#"{"type":"user","spokenOnCall":{"lineUuids":["l1"]},"message":{"content":"Um, hello"}}"#,
            r#"{"type":"user","message":{"content":"Mend the gate"}}"#,
        ] {
            read_line(line, &mut head);
        }
        assert_eq!(head.prompt.as_deref(), Some("Mend the gate"));
    }

    #[test]
    fn the_context_is_the_last_reply_of_the_session_itself() {
        let mut head = Head::default();
        let reply = |id: &str, side: bool, input: u64| {
            format!(
                r#"{{"type":"assistant","isSidechain":{side},"timestamp":"1970-01-02T00:00:00Z","message":{{"id":"{id}","model":"claude-opus-5-6","usage":{{"input_tokens":{input},"cache_read_input_tokens":5,"cache_creation_input_tokens":3}}}}}}"#
            )
        };
        read_line(&reply("a", false, 100), &mut head);
        read_line(&reply("b", true, 900), &mut head);
        assert_eq!(head.tally.tokens, Some(108));
        read_line(
            r#"{"type":"system","subtype":"compact_boundary","compactMetadata":{"preTokens":90000,"postTokens":40}}"#,
            &mut head,
        );
        assert_eq!(head.tally.tokens, Some(40));
    }

    #[test]
    fn changed_lines_and_the_pull_request_are_the_last_ones_written() {
        let mut head = Head::default();
        for line in [
            r#"{"type":"cost-state","totalLinesAdded":3,"totalLinesRemoved":1}"#,
            r#"{"type":"cost-state","totalLinesAdded":12,"totalLinesRemoved":4,"totalCostUSD":0.42}"#,
            r#"{"type":"pr-link","prNumber":7,"prUrl":"https://example.com/pull/7"}"#,
        ] {
            read_line(line, &mut head);
        }
        assert_eq!(head.tally.lines, Some((12, 4)));
        assert_eq!(head.tally.cost, Some(0.42));
        assert_eq!(
            head.tally.pull_request,
            Some((7, "https://example.com/pull/7".to_owned()))
        );
    }

    #[test]
    fn a_session_knows_when_it_started_and_how_hard_it_thinks() {
        let mut head = Head::default();
        for line in [
            r#"{"type":"user","timestamp":"1970-01-02T00:00:00Z","message":{"role":"user","content":"Go"}}"#,
            r#"{"type":"assistant","timestamp":"1970-01-03T00:00:00Z","effort":"high","message":{"id":"a","model":"claude-opus-5-6"}}"#,
            r#"{"type":"assistant","isSidechain":true,"timestamp":"1970-01-03T00:00:00Z","effort":"low","message":{"id":"b","model":"claude-opus-5-6"}}"#,
        ] {
            read_line(line, &mut head);
        }
        assert_eq!(head.tally.started_ms, Some(86_400_000));
        assert_eq!(head.tally.effort.as_deref(), Some("high"));
    }

    #[test]
    fn the_window_is_where_claude_code_summarises() {
        let none = Value::Null;
        let of = |model, tokens| window(model, tokens, &none);
        assert_eq!(of("claude-opus-5-6", 10), Some(400_000));
        assert_eq!(of("claude-opus-5-6", 500_000), Some(1_000_000));
        assert_eq!(of("claude-haiku-4-5-20251001", 10), Some(200_000));
        assert_eq!(of("claude-sonnet-4-5-20250929[1m]", 10), Some(1_000_000));
        assert_eq!(of("claude-opus-4-6", 10), None);
        assert_eq!(of("claude-opus-4-6", 250_000), Some(1_000_000));
        assert_eq!(of("some-other-model", 10), None);
        let set = serde_json::json!({
            "autoCompactWindow": 300_000,
            "modelSettings": {"claude-fable-5-2": {"autoCompactWindow": 1_000_000}}
        });
        assert_eq!(window("claude-fable-5-2", 10, &set), Some(1_000_000));
        assert_eq!(window("claude-opus-5-6", 10, &set), Some(300_000));
    }

    #[test]
    fn a_name_the_user_chose_wins_over_later_generated_titles() {
        let mut head = Head::default();
        read_line(r#"{"type":"custom-title","customTitle":"Mine"}"#, &mut head);
        read_line(r#"{"type":"ai-title","aiTitle":"Generated"}"#, &mut head);
        assert_eq!(head.title.as_deref(), Some("Mine"));
        head.cwd = Some(r"C:\orchard".to_owned());
        let named = record(Path::new("a.jsonl"), 1, &head).unwrap();
        assert_eq!(named.title, "Mine");
        assert_eq!(named.tally.own_title.as_deref(), Some("Generated"));

        head.named = false;
        (head.title, head.own_title) = (Some("Generated earlier".to_owned()), None);
        read_line(r#"{"type":"custom-title","customTitle":"Mine"}"#, &mut head);
        let named = record(Path::new("a.jsonl"), 1, &head).unwrap();
        let own = named.tally.own_title;
        assert_eq!(own.as_deref(), Some("Generated earlier"));
    }
}
