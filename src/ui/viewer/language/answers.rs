use super::pool::same;
use crate::lsp::text;
use crate::ui::viewer::format::Shape;
use lsp_types::{
    CompletionItem, CompletionTextEdit, Documentation, InsertTextFormat, Position, Range,
    SemanticToken, TextEdit,
};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const LISTED: usize = 500;

#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub path: PathBuf,
    pub line: u32,
    pub column: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub spot: Spot,
    pub end: Position,
    pub preview: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Symbol {
    pub name: String,
    pub depth: usize,
    pub lines: (u32, u32),
    pub spot: Spot,
}

fn position(value: &Value) -> Position {
    let number = |field: &str| value[field].as_u64().unwrap_or_default() as u32;
    Position::new(number("line"), number("character"))
}

pub fn range(value: &Value) -> Range {
    Range::new(position(&value["start"]), position(&value["end"]))
}

#[derive(Clone, Default)]
pub struct Texts(pub HashMap<PathBuf, Arc<str>>);

impl Texts {
    pub fn with(path: &Path, text: &str) -> Self {
        Self(HashMap::from([(path.to_owned(), text.into())]))
    }

    fn get(&mut self, path: &Path) -> &str {
        self.0.entry(path.to_owned()).or_insert_with(|| {
            fs::read(path)
                .ok()
                .and_then(|bytes| Shape::read(&bytes))
                .map(|(text, _)| text)
                .unwrap_or_default()
                .into()
        })
    }

    pub fn agree(&self, path: &Path, text: &str) -> bool {
        self.0
            .iter()
            .filter(|(known, _)| same(known, path))
            .all(|(_, known)| **known == *text)
    }

    pub fn place(&mut self, path: PathBuf, range: Range) -> Place {
        let text = self.get(&path);
        let start = text::offset(text, range.start);
        let from = text::chars_position(text, start);
        let preview = text[..start].rfind('\n').map_or(0, |at| at + 1);
        Place {
            preview: text[preview..]
                .lines()
                .next()
                .unwrap_or_default()
                .trim()
                .to_owned(),
            end: text::chars_position(text, text::offset(text, range.end)),
            spot: Spot {
                path,
                line: from.line + 1,
                column: from.character + 1,
            },
        }
    }
}

pub fn places(result: &Value, texts: &mut Texts) -> Vec<Place> {
    let list = match result {
        Value::Array(list) => list.as_slice(),
        Value::Null => &[],
        one => std::slice::from_ref(one),
    };
    list.iter()
        .take(LISTED)
        .filter_map(|location| {
            let uri = location["targetUri"]
                .as_str()
                .or_else(|| location["uri"].as_str())?;
            let found = location
                .get("targetSelectionRange")
                .unwrap_or(&location["range"]);
            Some(texts.place(text::path(uri)?, range(found)))
        })
        .collect()
}

pub fn symbols(result: &Value, path: &Path, texts: &mut Texts) -> Vec<Symbol> {
    fn walk(list: &Value, depth: usize, path: &Path, texts: &mut Texts, found: &mut Vec<Symbol>) {
        for symbol in list.as_array().into_iter().flatten() {
            let location = &symbol["location"];
            let target = location["uri"]
                .as_str()
                .and_then(text::path)
                .unwrap_or_else(|| path.to_owned());
            let whole = symbol.get("range").unwrap_or(&location["range"]);
            let named = symbol.get("selectionRange").unwrap_or(whole);
            let whole = range(whole);
            found.push(Symbol {
                name: symbol["name"].as_str().unwrap_or_default().to_owned(),
                depth,
                lines: (whole.start.line + 1, whole.end.line + 1),
                spot: texts.place(target, range(named)).spot,
            });
            walk(&symbol["children"], depth + 1, path, texts, found);
        }
    }
    let mut found = Vec::new();
    walk(result, 0, path, texts, &mut found);
    found
}

pub fn snippet(snippet: &str) -> (String, Option<std::ops::Range<usize>>) {
    fn read(
        rest: &mut std::iter::Peekable<std::str::Chars>,
        closing: bool,
        made: &mut String,
        stops: &mut Vec<(u32, std::ops::Range<usize>)>,
    ) {
        while let Some(letter) = rest.next() {
            match letter {
                '\\' => made.extend(rest.next()),
                '}' if closing => return,
                '$' => {
                    let braced = rest.next_if_eq(&'{').is_some();
                    let mut number = String::new();
                    while let Some(digit) = rest.next_if(char::is_ascii_digit) {
                        number.push(digit);
                    }
                    if number.is_empty() {
                        while rest
                            .next_if(|letter| letter.is_alphanumeric() || *letter == '_')
                            .is_some()
                        {}
                    }
                    let start = made.len();
                    if braced {
                        match rest.next() {
                            Some(':') => read(rest, true, made, stops),
                            Some('|') => {
                                let choices = std::iter::from_fn(|| rest.next_if(|l| *l != '|'))
                                    .collect::<String>();
                                made.push_str(choices.split(',').next().unwrap_or_default());
                                rest.next();
                                rest.next();
                            }
                            _ => {}
                        }
                    }
                    if let Ok(number) = number.parse() {
                        stops.push((number, start..made.len()));
                    }
                }
                letter => made.push(letter),
            }
        }
    }
    let (mut made, mut stops) = (String::new(), Vec::new());
    read(
        &mut snippet.chars().peekable(),
        false,
        &mut made,
        &mut stops,
    );
    let first = stops
        .into_iter()
        .min_by_key(|(number, _)| if *number == 0 { u32::MAX } else { *number });
    (made, first.map(|(_, range)| range))
}

fn rank(item: &CompletionItem, typed: &str) -> Option<u8> {
    let name = item.filter_text.as_deref().unwrap_or(&item.label);
    if name.starts_with(typed) {
        return Some(0);
    }
    let lower = typed.to_lowercase();
    let name = name.to_lowercase();
    if name.starts_with(&lower) {
        return Some(1);
    }
    let mut left = name.chars();
    lower
        .chars()
        .all(|wanted| left.any(|letter| letter == wanted))
        .then_some(2)
}

pub fn narrow(items: &mut Vec<(usize, CompletionItem)>, typed: &str, most: usize) {
    let mut ranked = std::mem::take(items)
        .into_iter()
        .filter_map(|(link, item)| Some((rank(&item, typed)?, link, item)))
        .collect::<Vec<_>>();
    ranked.sort_by(|(a, _, one), (b, _, two)| {
        let order = |item: &CompletionItem| {
            (
                item.sort_text.clone().unwrap_or_else(|| item.label.clone()),
                item.label.clone(),
            )
        };
        a.cmp(b).then_with(|| order(one).cmp(&order(two)))
    });
    ranked.truncate(most);
    *items = ranked
        .into_iter()
        .map(|(_, link, item)| (link, item))
        .collect();
}

pub struct Stop {
    pub inserted: String,
    pub select: std::ops::Range<usize>,
}

pub fn for_the_editor(
    mut item: CompletionItem,
    text: &str,
    offset: usize,
    word: usize,
) -> (CompletionItem, Option<Stop>) {
    let chars = |range: Range| text::chars_range(text, range);
    let (new_text, range) = match item.text_edit.take() {
        Some(CompletionTextEdit::Edit(edit)) => (edit.new_text, chars(edit.range)),
        Some(CompletionTextEdit::InsertAndReplace(edit)) => (edit.new_text, chars(edit.insert)),
        None => (
            item.insert_text
                .take()
                .unwrap_or_else(|| item.label.clone()),
            Range::new(
                text::chars_position(text, word),
                text::chars_position(text, offset),
            ),
        ),
    };
    let (new_text, stop) = if item.insert_text_format == Some(InsertTextFormat::SNIPPET) {
        let (plain, select) = snippet(&new_text);
        let stop = select
            .filter(|select| select.start < plain.len())
            .map(|select| Stop {
                inserted: plain.clone(),
                select,
            });
        (plain, stop)
    } else {
        (new_text, None)
    };
    item.text_edit = Some(CompletionTextEdit::Edit(TextEdit::new(range, new_text)));
    for edit in item.additional_text_edits.iter_mut().flatten() {
        edit.range = chars(edit.range);
    }
    let described = item
        .label_details
        .as_ref()
        .and_then(|details| details.description.clone());
    item.detail = item.detail.take().or(described).map(|detail| {
        let line = detail.lines().next().unwrap_or_default();
        match line.char_indices().nth(40) {
            Some((at, _)) => format!("{}…", &line[..at]),
            None => line.to_owned(),
        }
    });
    if let Some(Documentation::String(text)) = &item.documentation
        && text.is_empty()
    {
        item.documentation = None;
    }
    (item, stop)
}

fn theme_name(kind: &str) -> &str {
    match kind {
        "class" | "interface" | "struct" | "typeParameter" | "typeAlias" | "builtinType"
        | "union" | "trait" => "type",
        "method" | "macro" => "function",
        "enumMember" => "variant",
        "parameter" => "variable",
        "modifier" | "selfTypeKeyword" => "keyword",
        "selfKeyword" => "variable.special",
        "regexp" => "string.regex",
        "escapeSequence" => "string.escape",
        "decorator" | "annotation" | "derive" | "builtinAttribute" => "attribute",
        "lifetime" => "label",
        "event" => "property",
        other => other,
    }
}

pub fn legend(capabilities: &Value) -> Vec<String> {
    capabilities["semanticTokensProvider"]["legend"]["tokenTypes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|kind| theme_name(kind.as_str().unwrap_or_default()).to_owned())
        .collect()
}

pub fn tokens(result: &Value, text: &str) -> Vec<SemanticToken> {
    let data = result["data"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|number| number.as_u64().unwrap_or_default() as u32)
        .collect::<Vec<_>>();
    let mut lines = text.split('\n');
    let mut current = lines.next().unwrap_or_default();
    let (mut line, mut start, mut before_line, mut before_start) = (0u32, 0u32, 0u32, 0u32);
    let letters = |line: &str, units: u32| {
        let mut seen = 0;
        line.chars()
            .take_while(|letter| {
                seen += letter.len_utf16() as u32;
                seen <= units
            })
            .count() as u32
    };
    data.as_chunks::<5>()
        .0
        .iter()
        .map(|token| {
            if token[0] > 0 {
                line += token[0];
                start = token[1];
                current = lines.nth(token[0] as usize - 1).unwrap_or_default();
            } else {
                start += token[1];
            }
            let column = letters(current, start);
            let made = SemanticToken {
                delta_line: line - before_line,
                delta_start: if line == before_line {
                    column - before_start
                } else {
                    column
                },
                length: letters(current, start + token[2]) - column,
                token_type: token[3],
                token_modifiers_bitset: token[4],
            };
            (before_line, before_start) = (line, column);
            made
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item(label: &str) -> (usize, CompletionItem) {
        (
            0,
            CompletionItem {
                label: label.to_owned(),
                ..Default::default()
            },
        )
    }

    #[test]
    fn a_snippet_becomes_plain_text_with_its_first_stop_selected() {
        assert_eq!(
            snippet("fn ${1:name}($2) {$0}"),
            ("fn name() {}".to_owned(), Some(3..7))
        );
        assert_eq!(snippet("push($0)"), ("push()".to_owned(), Some(5..5)));
        assert_eq!(
            snippet(r"cost \$ ${1|a,b|} ${TM_FILENAME:x}"),
            ("cost $ a x".to_owned(), Some(7..8))
        );
        assert_eq!(snippet("plain"), ("plain".to_owned(), None));
    }

    #[test]
    fn suggestions_are_narrowed_by_what_was_typed() {
        let mut items = ["map_err", "Map", "is_empty", "into_map", "max"]
            .map(item)
            .to_vec();
        narrow(&mut items, "map", 3);
        let labels = items
            .iter()
            .map(|(_, item)| item.label.as_str())
            .collect::<Vec<_>>();
        assert_eq!(labels, ["map_err", "Map", "into_map"]);
    }

    #[test]
    fn places_and_tokens_are_counted_in_letters() {
        let path = Path::new(r"C:\made\a.rs");
        let text = "let a = 1;\n  😀 name\n";
        let found = places(
            &json!([{ "uri": "file:///C:/made/a.rs",
                "range": { "start": { "line": 1, "character": 5 }, "end": { "line": 1, "character": 9 } } }]),
            &mut Texts::with(path, text),
        );
        assert_eq!(found[0].spot.line, 2);
        assert_eq!(found[0].spot.column, 5);
        assert_eq!(found[0].preview, "😀 name");
        let tokens = tokens(&json!({ "data": [1, 5, 4, 0, 0] }), text);
        assert_eq!(
            (
                tokens[0].delta_line,
                tokens[0].delta_start,
                tokens[0].length
            ),
            (1, 4, 4)
        );
    }
}
