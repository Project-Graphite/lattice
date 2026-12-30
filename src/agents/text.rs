use super::Agent;
pub use graphite_usage_limits::iso_ms;
use regex::{Captures, Regex};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::LazyLock;

const TITLE_CHARS: usize = 120;
const ADDED_BY_AGENTS: [&str; 8] = [
    "agent-",
    "bash-",
    "command-",
    "cross-session-",
    "local-command-",
    "system-",
    "task-",
    "user-prompt-",
];

#[derive(Clone, Debug, PartialEq)]
pub struct OnCard {
    pub name: String,
    pub at_ms: u64,
}

pub fn on_cards(said: &Value) -> Vec<OnCard> {
    static TAGS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"<board_comment on="([^"]*)" at="(\d+)">"#).unwrap());
    match said {
        Value::String(text) => TAGS
            .captures_iter(text)
            .filter_map(|tag| {
                Some(OnCard {
                    name: tag[1].to_owned(),
                    at_ms: tag[2].parse().ok()?,
                })
            })
            .collect(),
        Value::Array(parts) => parts.iter().flat_map(on_cards).collect(),
        Value::Object(parts) => parts.values().flat_map(on_cards).collect(),
        _ => Vec::new(),
    }
}

pub fn inert(text: &str) -> String {
    static TAGS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)<([\s/\\]*(?:board_comment|open_file|pasted_content|",
            r"system-reminder|user_request))"
        ))
        .unwrap()
    });
    TAGS.replace_all(text, "&lt;$1").into_owned()
}

pub fn of(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

pub fn each(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

pub fn at_ms(line: &Value) -> Option<u64> {
    ["timestamp", "created_at"]
        .iter()
        .find_map(|key| line[key].as_str())
        .and_then(iso_ms)
}

pub fn title(text: &str) -> Option<String> {
    let text = spoken(text)?;
    let line = text
        .lines()
        .map(|line| line.trim().trim_start_matches(['#', '>', '*', '-', ' ']))
        .find(|line| !line.is_empty())?;
    let mut title = line.chars().take(TITLE_CHARS).collect::<String>();
    if line.chars().nth(TITLE_CHARS).is_some() {
        title.push('…');
    }
    Some(title)
}

pub fn titled<const N: usize>(agent: Agent, texts: [&str; N]) -> String {
    texts
        .into_iter()
        .find_map(title)
        .unwrap_or_else(|| agent.unnamed())
}

pub fn spoken(text: &str) -> Option<String> {
    static MARKS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?s)<open_file>.*?</open_file>\s*|<board_comment\b.*?</board_comment>\s*|",
            r"<[/\\]?pasted_content\b[^>]*>\r?\n?|",
            r"(?m:^)<system-reminder>.*?</system-reminder>([^\n]*)\s*"
        ))
        .unwrap()
    });
    let text = between(text, "<USER_REQUEST>", "</USER_REQUEST>").unwrap_or(text);
    let is_pasted = text.contains("</pasted_content");
    let text = MARKS.replace_all(text, |found: &Captures| match found.get(1) {
        Some(rest) if !rest.as_str().trim().is_empty() => found[0].to_owned(),
        _ => String::new(),
    });
    let mut text = text.trim();
    while let Some(rest) = unwrapped(text) {
        text = rest;
    }
    (!text.is_empty()
        && (is_pasted || !text.starts_with("# AGENTS.md instructions"))
        && !text.starts_with("Caveat: The messages below"))
    .then(|| text.to_owned())
}

fn unwrapped(text: &str) -> Option<&str> {
    let name = text.strip_prefix('<')?.split(['>', ' ', '\n']).next()?;
    let is_added = name.contains('_')
        || name == "skill"
        || ADDED_BY_AGENTS.iter().any(|start| name.starts_with(start));
    let close = format!("</{name}>");
    let at = text.find(&close).filter(|_| is_added)?;
    Some(text[at + close.len()..].trim_start())
}

fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = text.find(open)? + open.len();
    let end = text[start..]
        .find(close)
        .map_or(text.len(), |at| start + at);
    Some(&text[start..end])
}

pub fn path_from_uri(uri: &str) -> Option<PathBuf> {
    let path = uri.strip_prefix(if cfg!(windows) { "file:///" } else { "file://" })?;
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.bytes();
    while let Some(byte) = rest.next() {
        if byte == b'%' {
            let digits = [rest.next()?, rest.next()?];
            bytes.push(u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()?);
        } else {
            bytes.push(byte);
        }
    }
    Some(PathBuf::from(
        String::from_utf8(bytes)
            .ok()?
            .replace('/', std::path::MAIN_SEPARATOR_STR),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_skip_the_wrappers_agents_put_around_what_was_typed() {
        assert_eq!(
            title("<USER_REQUEST>\nFix the build\n</USER_REQUEST>\n<ADDITIONAL>x").as_deref(),
            Some("Fix the build")
        );
        assert_eq!(
            title("<ide_opened_file>a.rs</ide_opened_file>\n# Tidy up").as_deref(),
            Some("Tidy up")
        );
        assert_eq!(title("# AGENTS.md instructions for C:\\work"), None);
        assert_eq!(title("<command-name>/clear</command-name>"), None);
    }

    #[test]
    fn pasted_words_and_typed_tags_are_kept() {
        let pasted = "Look here:\n\n<pasted_content id=\"4f\">\r\nOil the hinge\n</pasted_content id=\"4f\">\nThanks";
        assert_eq!(
            spoken(pasted).as_deref(),
            Some("Look here:\n\nOil the hinge\nThanks")
        );
        assert_eq!(
            spoken(
                "<\\pasted_content from=\"Notes\">\n# AGENTS.md instructions\n</pasted_content>"
            )
            .as_deref(),
            Some("# AGENTS.md instructions")
        );
        assert_eq!(
            spoken("<ide_selection>a</ide_selection>\n<div>x</div> is off").as_deref(),
            Some("<div>x</div> is off")
        );
        assert_eq!(
            spoken("<T> is not used").as_deref(),
            Some("<T> is not used")
        );
        assert_eq!(
            spoken("<task-notification>a</task-notification>\n<my-button>Save</my-button> is off")
                .as_deref(),
            Some("<my-button>Save</my-button> is off")
        );
    }

    #[test]
    fn what_only_the_agent_was_told_is_left_out_wherever_it_stands() {
        assert_eq!(
            spoken(
                "Mend the gate\n\n<system-reminder>\nIt is late\n</system-reminder>\nand oil it"
            )
            .as_deref(),
            Some("Mend the gate\n\nand oil it")
        );
        assert_eq!(
            spoken("<system-reminder>It is late</system-reminder>"),
            None
        );
        for typed in [
            "What does <system-reminder> do?",
            "Explain <system-reminder>example</system-reminder>",
            "Explain:\n<system-reminder>example</system-reminder> and why\nIn short",
        ] {
            assert_eq!(spoken(typed).as_deref(), Some(typed));
            let told = format!("{typed}\n<system-reminder>\nIt is late\n</system-reminder>\n");
            assert_eq!(spoken(&told).as_deref(), Some(typed));
        }
    }

    #[test]
    fn a_comment_on_a_card_is_read_without_what_tells_the_agent_which_card() {
        let tag = |name: &str, at: u64| {
            format!(
                "<board_comment on=\"{name}\" at=\"{at}\">\nOn the card \"{name}\":\n</board_comment>"
            )
        };
        let told = format!(
            "{}\n\nToo ripe\n\n{}\n\nSell",
            tag("Plums", 7),
            tag("Pears", 8)
        );
        assert_eq!(spoken(&told).as_deref(), Some("Too ripe\n\nSell"));
        let card = |name: &str, at_ms| OnCard {
            name: name.to_owned(),
            at_ms,
        };
        let line = serde_json::json!({"payload": {"content": [{"text": told}]}});
        assert_eq!(on_cards(&line), [card("Plums", 7), card("Pears", 8)]);
        assert_eq!(on_cards(&"<board_comment> is a tag".into()), []);
    }

    #[test]
    fn times_and_file_addresses_are_read() {
        assert_eq!(iso_ms("1970-01-02T00:00:00.5Z"), Some(86_400_500));
        assert_eq!(
            iso_ms("2026-12-22 12:46:39.8556614+00:00"),
            Some(1_797_943_599_855)
        );
        assert_eq!(iso_ms("2024-02-29T00:00:00Z"), Some(1_709_164_800_000));
        #[cfg(windows)]
        assert_eq!(
            path_from_uri("file:///c%3A/My%20Work/app"),
            Some(PathBuf::from(r"c:\My Work\app"))
        );
        #[cfg(unix)]
        assert_eq!(
            path_from_uri("file:///home/My%20Work/app"),
            Some(PathBuf::from("/home/My Work/app"))
        );
    }
}
