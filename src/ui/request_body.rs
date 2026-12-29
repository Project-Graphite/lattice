use super::ago;
use crate::files;
use crate::risk::SCRIPTS;
use crate::theme::{corner, ink, mono};
use crate::ui::scroll::Scrolls;
use beacon_core::{PendingDecision, redact, redact_json};
use gpui_kit::component::diff::{Diff, DiffFile, DiffState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;
use serde_json::{Value, json};
use std::path::Path;

pub const CODE_LINE: f32 = 1.6;
const TALLEST: Pixels = px(260.);

pub fn small(text: f32) -> Pixels {
    px((text - 1.).max(13.))
}
const LARGEST_COMPARE: usize = 1_000_000;
const EXPIRY_SHOWN_MS: u64 = 15 * 60_000;
const CODE: [char; 8] = ['`', '(', ';', '|', '&', '<', '>', '\n'];

pub enum Body {
    Command {
        about: Option<String>,
        text: String,
        also: Vec<(String, String)>,
        outside: bool,
    },
    Change {
        path: String,
        note: Option<String>,
        lines: usize,
        diff: Entity<DiffState>,
    },
    Fields {
        heading: Option<String>,
        fields: Vec<(String, String)>,
    },
}

pub fn has_secrets(request: &PendingDecision) -> bool {
    let asked = json!([request.tool_input, request.plan]);
    hide_in("", &asked) != asked
}

fn hide(text: &str) -> String {
    let redacted = redact(text);
    let mut pieces = redacted.split("***").peekable();
    let mut shown = pieces.next().unwrap_or_default().to_owned();
    let mut rest = &text[shown.len()..];
    while let Some(piece) = pieces.next() {
        let at = match pieces.peek() {
            Some(_) => rest.find(piece).unwrap_or_default(),
            None => rest.len() - piece.len(),
        };
        let hidden = &rest[..at];
        shown.push_str(if hidden.contains(CODE) { hidden } else { "***" });
        shown.push_str(piece);
        rest = &rest[at + piece.len()..];
    }
    shown
}

fn hide_in(name: &str, value: &Value) -> Value {
    let redacted = redact_json(name, value);
    match value {
        _ if redacted == "***" => redacted,
        Value::String(text) if SCRIPTS.contains(&name) => Value::from(hide(text)),
        Value::Array(items) => items.iter().map(|item| hide_in(name, item)).collect(),
        Value::Object(fields) => fields
            .iter()
            .map(|(name, field)| (name.clone(), hide_in(name, field)))
            .collect(),
        _ => redacted,
    }
}

pub fn facts(request: &PendingDecision, home: &Path, now: u64) -> Vec<String> {
    let left = request.expires_ms.saturating_sub(now);
    [
        request
            .cwd
            .as_deref()
            .map(|cwd| files::short(Path::new(cwd), home)),
        request
            .permission_mode
            .as_deref()
            .filter(|mode| *mode != "default")
            .map(|mode| match mode {
                "plan" => "plan mode".to_owned(),
                "acceptEdits" => "accepts edits".to_owned(),
                "bypassPermissions" => "skips permissions".to_owned(),
                other => other.to_owned(),
            }),
        request.agent_id.as_ref().map(|_| {
            request
                .agent_type
                .as_ref()
                .map_or("from a subagent".to_owned(), |kind| {
                    format!("from the {kind} subagent")
                })
        }),
        (now.saturating_sub(request.created_ms) >= 60_000)
            .then(|| format!("asked {} ago", ago(request.created_ms))),
        (request.expires_ms > 0 && left < EXPIRY_SHOWN_MS)
            .then(|| format!("expires in {}m", left.div_ceil(60_000).max(1))),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn compare<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<(char, &'a str)> {
    let start = old
        .iter()
        .zip(new)
        .take_while(|(old, new)| old == new)
        .count();
    let end = old[start..]
        .iter()
        .rev()
        .zip(new[start..].iter().rev())
        .take_while(|(old, new)| old == new)
        .count();
    let (removed, added) = (&old[start..old.len() - end], &new[start..new.len() - end]);
    let same = |lines: &[&'a str]| lines.iter().map(|line| (' ', *line)).collect::<Vec<_>>();
    let mut found = same(&old[..start]);
    let columns = added.len() + 1;
    if (removed.len() + 1) * columns > LARGEST_COMPARE {
        found.extend(removed.iter().map(|line| ('-', *line)));
        found.extend(added.iter().map(|line| ('+', *line)));
    } else {
        let mut common = vec![0u32; (removed.len() + 1) * columns];
        for row in (0..removed.len()).rev() {
            for column in (0..added.len()).rev() {
                common[row * columns + column] = if removed[row] == added[column] {
                    common[(row + 1) * columns + column + 1] + 1
                } else {
                    common[(row + 1) * columns + column].max(common[row * columns + column + 1])
                };
            }
        }
        let (mut row, mut column) = (0, 0);
        while row < removed.len() || column < added.len() {
            if row < removed.len() && column < added.len() && removed[row] == added[column] {
                found.push((' ', removed[row]));
                row += 1;
                column += 1;
            } else if column == added.len()
                || row < removed.len()
                    && common[(row + 1) * columns + column] >= common[row * columns + column + 1]
            {
                found.push(('-', removed[row]));
                row += 1;
            } else {
                found.push(('+', added[column]));
                column += 1;
            }
        }
    }
    found.extend(same(&old[old.len() - end..]));
    found
}

fn patch(name: &str, old: &str, new: &str) -> (String, usize) {
    let (old, new) = (
        old.lines().collect::<Vec<_>>(),
        new.lines().collect::<Vec<_>>(),
    );
    let lines = compare(&old, &new);
    let from = |lines: &[&str]| format!("{},{}", usize::from(!lines.is_empty()), lines.len());
    let text = lines
        .iter()
        .map(|(mark, line)| format!("{mark}{line}\n"))
        .collect::<String>();
    (
        format!(
            "diff --git a/{name} b/{name}\n--- a/{name}\n+++ b/{name}\n@@ -{} +{} @@\n{text}",
            from(&old),
            from(&new)
        ),
        lines.len(),
    )
}

fn beside(path: &str, folder: Option<&str>) -> String {
    folder
        .and_then(|folder| Path::new(path).strip_prefix(folder).ok())
        .map_or_else(|| path.to_owned(), |rest| rest.display().to_string())
}

impl Body {
    pub fn of(request: &PendingDecision, masked: bool, cx: &mut App) -> Self {
        let input = &request.tool_input;
        let shown = if masked {
            hide_in("", input)
        } else {
            input.clone()
        };
        let field = |name: &str| shown[name].as_str().map(str::to_owned);
        let change = match (request.tool_name.as_str(), field("file_path")) {
            ("Edit", Some(path)) => Some((
                path,
                field("old_string").unwrap_or_default(),
                field("new_string").unwrap_or_default(),
                (input["replace_all"] == true).then(|| "Replaces every match".to_owned()),
            )),
            ("Write", Some(path)) => Some((
                path,
                String::new(),
                field("content").unwrap_or_default(),
                None,
            )),
            _ => None,
        };
        if let Some((path, old, new, note)) = change {
            let (patch, lines) = patch(&files::name(Path::new(&path)), &old, &new);
            if let Ok(files) = DiffFile::parse(&patch) {
                return Self::Change {
                    path: beside(&path, request.cwd.as_deref()),
                    note,
                    lines,
                    diff: cx.new(|cx| DiffState::new(files, cx)),
                };
            }
        }
        if let (true, Some(text)) = (
            matches!(request.tool_name.as_str(), "Bash" | "PowerShell"),
            field("command"),
        ) {
            return Self::Command {
                about: field("description"),
                text,
                also: fields(
                    &shown,
                    &[
                        "command",
                        "description",
                        "timeout",
                        "dangerouslyDisableSandbox",
                    ],
                ),
                outside: input["dangerouslyDisableSandbox"] == true,
            };
        }
        Self::Fields {
            heading: request
                .tool_name
                .strip_prefix("mcp__")
                .and_then(|name| name.split_once("__"))
                .map(|(server, tool)| format!("{tool} on {server}")),
            fields: fields(&shown, &[]),
        }
    }

    pub fn show(&self, size: Pixels, cx: &App) -> Div {
        let ink = ink(cx);
        let mono = || div().font_family(mono(cx)).text_size(size);
        let block = |id: &'static str| {
            div()
                .id(id)
                .max_h(TALLEST)
                .scrolls()
                .p_2()
                .pr_3()
                .rounded(corner(6.))
                .bg(ink.raised)
        };
        let quiet = |text: String| div().text_size(size).text_color(ink.muted).child(text);
        let listed = |fields: &[(String, String)]| {
            v_flex()
                .gap_1p5()
                .children(fields.iter().map(|(name, value)| {
                    h_flex()
                        .items_start()
                        .gap_3()
                        .child(quiet(name.clone()).w(px(124.)).flex_shrink_0().truncate())
                        .child(mono().flex_1().min_w_0().child(value.clone()))
                }))
        };
        match self {
            Self::Command {
                about,
                text,
                also,
                outside,
            } => v_flex()
                .gap_1p5()
                .children(about.clone().map(quiet))
                .child(
                    block("command").child(
                        v_flex()
                            .gap_1p5()
                            .child(mono().child(text.clone()))
                            .child(listed(also)),
                    ),
                )
                .children(outside.then(|| {
                    div()
                        .text_size(size)
                        .text_color(ink.danger)
                        .child("Asks to run outside the sandbox")
                })),
            Self::Change {
                path,
                note,
                lines,
                diff,
            } => v_flex()
                .gap_1p5()
                .child(mono().child(path.clone()))
                .children(note.clone().map(quiet))
                .child(
                    div()
                        .h((size * CODE_LINE * (lines + 1) as f32 + px(8.)).min(TALLEST))
                        .rounded(corner(6.))
                        .overflow_hidden()
                        .border_1()
                        .border_color(ink.outline_strong)
                        .child(
                            Diff::new(diff)
                                .header_visible(false)
                                .line_number(false)
                                .text_size(size),
                        ),
                ),
            Self::Fields { heading, fields } => v_flex()
                .gap_1p5()
                .children(heading.clone().map(|heading| mono().child(heading)))
                .children((!fields.is_empty()).then(|| block("fields").child(listed(fields)))),
        }
    }
}

fn written(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

fn fields(input: &Value, said: &[&str]) -> Vec<(String, String)> {
    match input {
        Value::Object(fields) => fields
            .iter()
            .filter(|(name, _)| !said.contains(&name.as_str()))
            .map(|(name, value)| (name.clone(), written(value)))
            .collect(),
        Value::Null => Vec::new(),
        other => vec![("input".to_owned(), written(other))],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::requests::tests::request;
    use std::path::MAIN_SEPARATOR;
    use std::prelude::v1::test;

    #[test]
    fn an_edit_becomes_a_patch_that_keeps_the_lines_around_it() {
        let (text, lines) = patch("a.rs", "one\ntwo\nthree\nfour", "one\n2\nthree\nfour\nfive");
        assert_eq!(lines, 6);
        assert!(text.ends_with("@@ -1,4 +1,5 @@\n one\n-two\n+2\n three\n four\n+five\n"));
        let file = &DiffFile::parse(&text).unwrap()[0];
        assert_eq!((file.additions(), file.deletions()), (2, 1));
        let (new, _) = patch("a.rs", "", "one\ntwo");
        assert!(new.contains("@@ -0,0 +1,2 @@\n+one\n+two\n"));
        assert_eq!(DiffFile::parse(&new).unwrap()[0].additions(), 2);
    }

    #[test]
    fn a_secret_is_hidden_and_what_runs_is_not() {
        for (command, shown) in [
            ("API_KEY=plum npm test", "API_KEY=*** npm test"),
            ("API_KEY=$PLUM npm test", "API_KEY=*** npm test"),
            (
                r#"API_KEY="$(node gate.js)" npm test"#,
                r#"API_KEY="$(node gate.js)" npm test"#,
            ),
            (
                "A_TOKEN=plum B_TOKEN=x;node gate.js C_TOKEN=pear",
                "A_TOKEN=*** B_TOKEN=x;node gate.js C_TOKEN=***",
            ),
            (
                "echo authorization: plum && node gate.js",
                "echo authorization: plum && node gate.js",
            ),
        ] {
            assert_eq!(hide(command), shown);
        }
        let ran = "API_KEY=`node gate.js` npm test";
        let key = "-----BEGIN PRIVATE KEY-----\nplum\n-----END PRIVATE KEY-----";
        let input = json!({
            "command": ran,
            "steps": [{ "script": ran }, { "key": "plum\npear" }],
            "content": format!("{key}\npassword=plum;gate=open"),
        });
        assert_eq!(
            hide_in("", &input),
            json!({
                "command": ran,
                "steps": [{ "script": ran }, { "key": "***" }],
                "content": "-----BEGIN PRIVATE KEY-----***\npassword=***",
            })
        );
    }

    #[test]
    fn what_a_request_is_about_is_said_in_plain_words() {
        let mut asked = request("Bash", json!({ "command": "TOKEN=abc run" }));
        asked.cwd = Some("C:/Users/me/work/app".to_owned());
        asked.permission_mode = Some("acceptEdits".to_owned());
        asked.agent_id = Some("7".to_owned());
        asked.agent_type = Some("Explore".to_owned());
        asked.expires_ms = 4 * 60_000;
        assert_eq!(
            facts(&asked, Path::new("C:/Users/me"), 1_000),
            [
                format!("~{MAIN_SEPARATOR}work/app").as_str(),
                "accepts edits",
                "from the Explore subagent",
                "expires in 4m"
            ]
        );
        assert!(has_secrets(&asked));
        assert!(!has_secrets(&request("Bash", json!({ "command": "ls" }))));
        assert_eq!(beside("C:/work/src/a.rs", Some("C:/work")), "src/a.rs");
        assert_eq!(beside(r"D:\a.rs", Some("C:/work")), r"D:\a.rs");
    }
}
