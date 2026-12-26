pub use graphite_usage_limits::iso_ms;
use regex::Regex;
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

pub fn titled(texts: [&str; 2]) -> String {
    texts
        .into_iter()
        .find_map(title)
        .unwrap_or_else(|| "Untitled session".to_owned())
}

pub fn spoken(text: &str) -> Option<String> {
    static MARKS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?s)<open_file>.*?</open_file>\s*|</?pasted_content\b[^>]*>\r?\n?").unwrap()
    });
    let text = between(text, "<USER_REQUEST>", "</USER_REQUEST>").unwrap_or(text);
    let is_pasted = text.contains("<pasted_content");
    let text = MARKS.replace_all(text, "");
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
