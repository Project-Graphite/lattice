use super::Shown;
use super::media::Picture;
use crate::ui::{Hub, Open};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::EditorState;
use gpui_kit::component::table::{Column, ColumnSort, DataTable, TableDelegate, TableState};
use gpui_kit::component::text::{TextView, TextViewState};
use gpui_kit::*;
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq)]
pub enum Rich {
    Markdown,
    Drawing,
    Table(char),
    Notebook,
}

impl Rich {
    pub fn of(path: &Path) -> Option<Self> {
        Some(match super::extension(path).as_str() {
            "md" | "markdown" | "mdx" => Self::Markdown,
            "svg" => Self::Drawing,
            "csv" => Self::Table(','),
            "tsv" => Self::Table('\t'),
            "ipynb" => Self::Notebook,
            _ => return None,
        })
    }

    pub fn views(self) -> &'static [(Shown, &'static str, IconName)] {
        const SOURCE: (Shown, &str, IconName) = (Shown::Source, "Source", IconName::Code);
        const PREVIEW: (Shown, &str, IconName) = (Shown::Preview, "Preview", IconName::Eye);
        match self {
            Self::Markdown => &[
                SOURCE,
                PREVIEW,
                (Shown::Both, "Side by side", IconName::Columns2),
            ],
            Self::Drawing => &[SOURCE, (Shown::Preview, "Picture", IconName::Image)],
            Self::Table(_) => &[SOURCE, (Shown::Preview, "Table", IconName::Table)],
            Self::Notebook => &[SOURCE, PREVIEW],
        }
    }
}

pub enum Preview {
    Text {
        state: Entity<TextViewState>,
        hub: Entity<Hub>,
        folder: PathBuf,
        notebook: bool,
    },
    Drawing(Entity<Picture>),
    Table(Entity<TableState<Sheet>>, char),
}

impl Preview {
    pub fn new(
        rich: Rich,
        hub: Entity<Hub>,
        path: &Path,
        editor: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let value = editor.read(cx).value();
        let text = |notebook: bool, cx: &mut App| {
            let shown = if notebook {
                readable(&value)
            } else {
                value.to_string()
            };
            Self::Text {
                state: cx.new(|cx| TextViewState::markdown(&shown, cx)),
                hub: hub.clone(),
                folder: path.parent().map(Path::to_owned).unwrap_or_default(),
                notebook,
            }
        };
        match rich {
            Rich::Markdown => text(false, cx),
            Rich::Notebook => text(true, cx),
            Rich::Drawing => Self::Drawing(cx.new(|_| Picture::drawing(&value))),
            Rich::Table(separator) => {
                let sheet = Sheet::read(&value, separator);
                Self::Table(cx.new(|cx| TableState::new(sheet, window, cx)), separator)
            }
        }
    }

    pub fn update(&self, value: &str, cx: &mut App) {
        match self {
            Self::Text {
                state, notebook, ..
            } => {
                let shown = if *notebook {
                    readable(value)
                } else {
                    value.to_owned()
                };
                state.update(cx, |state, cx| state.set_text(&shown, cx));
            }
            Self::Drawing(picture) => {
                picture.update(cx, |picture, cx| picture.redraw(value, cx));
            }
            Self::Table(table, separator) => {
                let sheet = Sheet::read(value, *separator);
                table.update(cx, |table, cx| {
                    *table.delegate_mut() = sheet;
                    table.refresh(cx);
                });
            }
        }
    }

    pub fn scroll_to(&self, part: f32, cx: &App) {
        if let Self::Text { state, .. } = self {
            let list = state.read(cx).list_state();
            let items = list.item_count();
            list.scroll_to(ListOffset {
                item_ix: ((items as f32 * part) as usize).min(items.saturating_sub(1)),
                offset_in_item: px(0.),
            });
        }
    }

    pub fn element(&self) -> AnyElement {
        match self {
            Self::Text {
                state, hub, folder, ..
            } => {
                let (hub, folder, images) = (hub.clone(), folder.clone(), folder.clone());
                div()
                    .id("preview")
                    .size_full()
                    .child(
                        TextView::new(state)
                            .image_source(move |link| {
                                if link.starts_with("data:") {
                                    super::media::inline_picture(link)
                                } else if link.contains("://") {
                                    link.clone().into()
                                } else {
                                    images.join(link.as_ref()).into()
                                }
                            })
                            .selectable(true)
                            .scrollable(true)
                            .on_link_click(move |link, _, _, cx| {
                                let (name, part) = link.split_once('#').unwrap_or((link, ""));
                                let beside = folder.join(name);
                                let line = part
                                    .strip_prefix('L')
                                    .and_then(|line| line.split('-').next()?.parse().ok());
                                let open = if link.contains("://") || !beside.is_file() {
                                    Open::Web(link.to_string())
                                } else if let Some(line) = line {
                                    Open::FileAt {
                                        path: beside,
                                        line,
                                        column: 1,
                                    }
                                } else {
                                    Open::File(beside)
                                };
                                hub.update(cx, |hub, cx| hub.open(open, cx));
                            })
                            .px_8()
                            .py_4(),
                    )
                    .into_any_element()
            }
            Self::Drawing(picture) => picture.clone().into_any_element(),
            Self::Table(table, _) => DataTable::new(table).into_any_element(),
        }
    }
}

pub struct Sheet {
    names: Vec<SharedString>,
    rows: Vec<Vec<SharedString>>,
    order: Vec<usize>,
}

fn records(text: &str, separator: char) -> Vec<Vec<SharedString>> {
    let (mut records, mut record, mut field) = (Vec::new(), Vec::new(), String::new());
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' if quoted => quoted = false,
            '"' if field.is_empty() => quoted = true,
            c if c == separator && !quoted => record.push(std::mem::take(&mut field).into()),
            '\n' if !quoted => {
                record.push(std::mem::take(&mut field).into());
                records.push(std::mem::take(&mut record));
            }
            '\r' if !quoted => {}
            c => field.push(c),
        }
    }
    if !field.is_empty() || !record.is_empty() {
        record.push(field.into());
        records.push(record);
    }
    records
}

impl Sheet {
    fn read(text: &str, separator: char) -> Self {
        let mut rows = records(text, separator);
        let names = if rows.is_empty() {
            Vec::new()
        } else {
            rows.remove(0)
        };
        Self {
            order: (0..rows.len()).collect(),
            names,
            rows,
        }
    }

    fn cell(&self, row: usize, column: usize) -> &str {
        self.rows[row].get(column).map_or("", |cell| cell.as_ref())
    }

    fn sort(&mut self, column: usize, sort: ColumnSort) {
        let mut order: Vec<usize> = (0..self.rows.len()).collect();
        if sort != ColumnSort::Default {
            order.sort_by(|&a, &b| {
                let (a, b) = (self.cell(a, column), self.cell(b, column));
                let ordered = match (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
                    (Ok(a), Ok(b)) => a.total_cmp(&b),
                    _ => a.to_lowercase().cmp(&b.to_lowercase()),
                };
                if sort == ColumnSort::Descending {
                    ordered.reverse()
                } else {
                    ordered
                }
            });
        }
        self.order = order;
    }
}

impl TableDelegate for Sheet {
    fn columns_count(&self, _: &App) -> usize {
        self.names.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.order.len()
    }

    fn column(&self, column: usize, _: &App) -> Column {
        let longest = self
            .rows
            .iter()
            .take(200)
            .filter_map(|row| row.get(column))
            .chain(self.names.get(column))
            .map(|cell| cell.chars().count())
            .max()
            .unwrap_or_default();
        Column::new(column.to_string(), self.names[column].clone())
            .width(px((longest as f32 * 8. + 32.).clamp(64., 320.)))
            .resizable(true)
            .sortable()
    }

    fn perform_sort(
        &mut self,
        column: usize,
        sort: ColumnSort,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        self.sort(column, sort);
        cx.notify();
    }

    fn render_td(
        &mut self,
        row: usize,
        column: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div().truncate().child(SharedString::from(
            self.cell(self.order[row], column).to_owned(),
        ))
    }
}

fn joined(value: &Value) -> String {
    match value {
        Value::Array(parts) => parts.iter().filter_map(Value::as_str).collect(),
        value => value.as_str().unwrap_or_default().to_owned(),
    }
}

fn without_colors(text: &str) -> String {
    let mut plain = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            plain.push(c);
        }
    }
    plain
}

fn fenced(language: &str, text: &str) -> String {
    let mut fence = "```".to_owned();
    while text.contains(&fence) {
        fence.push('`');
    }
    format!("{fence}{language}\n{}\n{fence}\n\n", text.trim_end())
}

fn readable(notebook: &str) -> String {
    let Ok(notebook) = serde_json::from_str::<Value>(notebook) else {
        return "This notebook could not be read. See its source.".to_owned();
    };
    let language = notebook["metadata"]["language_info"]["name"]
        .as_str()
        .unwrap_or("python");
    let mut page = String::new();
    for cell in notebook["cells"].as_array().into_iter().flatten() {
        let source = joined(&cell["source"]);
        match cell["cell_type"].as_str() {
            Some("markdown") => page.push_str(&format!("{source}\n\n")),
            Some("code") => page.push_str(&fenced(language, &source)),
            _ => page.push_str(&fenced("", &source)),
        }
        for output in cell["outputs"].as_array().into_iter().flatten() {
            let data = &output["data"];
            if let Some(picture) = data["image/png"].as_str() {
                let picture: String = picture.split_whitespace().collect();
                page.push_str(&format!("![output](data:image/png;base64,{picture})\n\n"));
                continue;
            }
            let said = if let Some(trace) = output["traceback"].as_array() {
                trace
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("\n")
            } else if data.is_object() {
                joined(&data["text/plain"])
            } else {
                joined(&output["text"])
            };
            if !said.is_empty() {
                page.push_str(&fenced("text", &without_colors(&said)));
            }
        }
    }
    page
}

pub fn format_json(text: &str, unit: &str) -> Option<String> {
    serde_json::from_str::<serde::de::IgnoredAny>(text).ok()?;
    let mut pretty = String::new();
    let mut depth = 0;
    let mut chars = text.chars().filter({
        let (mut string, mut escaped) = (false, false);
        move |&c| {
            let keep = string || !c.is_whitespace();
            if string {
                if !escaped && c == '"' {
                    string = false;
                }
                escaped = !escaped && c == '\\';
            } else {
                string = c == '"';
            }
            keep
        }
    });
    let (mut string, mut escaped) = (false, false);
    let mut next = chars.next();
    while let Some(c) = next {
        next = chars.next();
        if string {
            pretty.push(c);
            string = escaped || c != '"';
            escaped = !escaped && c == '\\';
            continue;
        }
        let line = |pretty: &mut String, depth: usize| {
            pretty.push('\n');
            pretty.push_str(&unit.repeat(depth));
        };
        match c {
            '{' | '[' => {
                pretty.push(c);
                if let Some(close @ ('}' | ']')) = next {
                    pretty.push(close);
                    next = chars.next();
                } else {
                    depth += 1;
                    line(&mut pretty, depth);
                }
            }
            '}' | ']' => {
                depth -= 1;
                line(&mut pretty, depth);
                pretty.push(c);
            }
            ',' => {
                pretty.push(c);
                line(&mut pretty, depth);
            }
            ':' => pretty.push_str(": "),
            c => {
                pretty.push(c);
                string = c == '"';
            }
        }
    }
    if text.ends_with('\n') {
        pretty.push('\n');
    }
    Some(pretty)
}

#[cfg(test)]
mod tests {
    use super::{ColumnSort, Sheet, format_json, readable, records};

    #[test]
    fn quoted_cells_keep_their_commas_and_lines() {
        let rows = records("a,b\n\"x, y\",\"say \"\"hi\"\"\nagain\"\n1,", ',');
        assert_eq!(rows[1], ["x, y", "say \"hi\"\nagain"]);
        assert_eq!(rows[2], ["1", ""]);
    }

    #[test]
    fn numbers_sort_by_value() {
        let mut sheet = Sheet::read("n\n10\n9\n100\n", ',');
        sheet.sort(0, ColumnSort::Ascending);
        assert_eq!(sheet.order, [1, 0, 2]);
        sheet.sort(0, ColumnSort::Default);
        assert_eq!(sheet.order, [0, 1, 2]);
    }

    #[test]
    fn json_is_laid_out_without_moving_its_keys() {
        assert_eq!(
            format_json("{\"b\":[1,2],\"a\":{},\"s\":\"{ , \\\" }\"}\n", "  ").unwrap(),
            "{\n  \"b\": [\n    1,\n    2\n  ],\n  \"a\": {},\n  \"s\": \"{ , \\\" }\"\n}\n"
        );
        assert!(format_json("{", "  ").is_none());
    }

    #[test]
    fn a_notebook_reads_as_cells_with_their_outputs() {
        let page = readable(
            r##"{"cells":[{"cell_type":"markdown","source":["# Title"]},
                {"cell_type":"code","source":["print(1)\n"],
                 "outputs":[{"output_type":"stream","text":["1\n"]}]}]}"##,
        );
        assert!(page.starts_with("# Title\n\n```python\nprint(1)\n```"));
        assert!(page.contains("```text\n1\n```"));
    }
}
