use super::index::{Usage, UsageEntry};
use super::{Agent, Origin, SessionRecord, text};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Head {
    pub title: Option<String>,
    pub named: bool,
    pub prompt: Option<String>,
    pub cwd: Option<String>,
    pub branch: Option<String>,
    pub model: Option<String>,
    pub entrypoint: Option<String>,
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
    is_meta: Option<bool>,
    ai_title: Option<String>,
    custom_title: Option<String>,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    model: Option<String>,
    usage: Option<Tokens>,
    content: Option<Value>,
}

#[derive(Deserialize)]
struct Tokens {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
    #[serde(default)]
    cache_creation_input_tokens: u64,
    #[serde(default)]
    cache_read_input_tokens: u64,
}

pub fn read_line(line: &str, head: &mut Head) -> Option<UsageEntry> {
    let assistant = line.contains(r#""type":"assistant""#);
    let wanted = assistant
        || line.contains(r#""type":"ai-title""#)
        || line.contains(r#""type":"custom-title""#)
        || (head.prompt.is_none() && line.contains(r#""type":"user""#));
    if !wanted {
        return None;
    }
    let line: Line = serde_json::from_str(line).ok()?;
    match line.kind.as_str() {
        "ai-title" if !head.named => head.title = line.ai_title.or(head.title.take()),
        "custom-title" => {
            head.named = true;
            head.title = line.custom_title;
        }
        "user" | "assistant" => {
            head.cwd = line.cwd.or(head.cwd.take());
            head.branch = line.git_branch.or(head.branch.take());
            head.entrypoint = line.entrypoint.or(head.entrypoint.take());
        }
        _ => {}
    }
    let message = line.message?;
    if line.kind == "user" {
        if line.is_meta != Some(true) {
            head.prompt = message.content.as_ref().and_then(first_text);
        }
        return None;
    }
    let model = message.model.filter(|model| !model.starts_with('<'))?;
    head.model = Some(model.clone());
    let tokens = message.usage?;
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
    Some(SessionRecord {
        id: path.file_stem()?.to_str()?.to_owned(),
        agent: Agent::Claude,
        title: head
            .title
            .clone()
            .or_else(|| head.prompt.clone())
            .unwrap_or_else(|| "Untitled session".to_owned()),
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
            Some(entry) if entry.starts_with("sdk") => Origin::Headless,
            _ => Origin::Terminal,
        },
        archived: false,
        transcript: path.to_owned(),
    })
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
        let record = record(Path::new(r"C:\p\abc.jsonl"), 9, &head).unwrap();
        assert_eq!(
            (record.id.as_str(), record.title.as_str(), record.origin),
            ("abc", "Repair login", Origin::Terminal)
        );
        assert_eq!(head.prompt.as_deref(), Some("Fix the login page"));
    }

    #[test]
    fn a_name_the_user_chose_wins_over_later_generated_titles() {
        let mut head = Head::default();
        read_line(r#"{"type":"custom-title","customTitle":"Mine"}"#, &mut head);
        read_line(r#"{"type":"ai-title","aiTitle":"Generated"}"#, &mut head);
        assert_eq!(head.title.as_deref(), Some("Mine"));
    }
}
