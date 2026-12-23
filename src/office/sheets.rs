mod looks;
mod marks;

use super::color::Theme;
use super::numbers;
use super::package::{Links, Package, linked};
use super::shapes::{Art, pixels};
use super::slides;
use super::xml::{
    self, Node, attr, escape, escaped, find, inner_text, is_on, kid, kids, link, name, numeric,
    parse,
};
use looks::Looks;
use marks::Marks;
use std::cell::Cell as Count;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

const NARROWEST: usize = 26;
const SHORTEST: usize = 40;
const WIDEST: usize = 1_024;
const SIDE: f32 = 48.;
const HEAD: f32 = 23.;
const FOUND: usize = 2_000;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Number(f64),
    Text,
    Flag,
}

struct Cell {
    text: String,
    formula: Option<String>,
    raw: Option<String>,
    look: usize,
    kind: Kind,
    color: Option<&'static str>,
}

#[derive(Default)]
struct Sheet {
    name: String,
    hidden: bool,
    rows: BTreeMap<usize, BTreeMap<usize, Cell>>,
    widths: Vec<f32>,
    heights: HashMap<usize, f32>,
    row_looks: HashMap<usize, usize>,
    column_looks: Vec<usize>,
    height: f32,
    count: usize,
    joined: HashMap<(usize, usize), (usize, usize)>,
    covered: HashMap<(usize, usize), (usize, usize)>,
    frozen: (usize, usize),
    lined: bool,
    art: String,
    notes: HashMap<(usize, usize), String>,
    links: HashMap<(usize, usize), String>,
    marks: Marks,
}

pub struct Book {
    sheets: Vec<Sheet>,
    looks: Looks,
    shown: usize,
}

pub fn place(reference: &str) -> Option<(usize, usize)> {
    let reference = reference.trim_start_matches('$');
    let split = reference.find(|c: char| !c.is_ascii_alphabetic())?;
    let column = reference[..split]
        .bytes()
        .fold(0usize, |column, letter| {
            column * 26 + usize::from(letter.to_ascii_uppercase() - b'A') + 1
        })
        .checked_sub(1)?;
    let row = reference[split..]
        .trim_start_matches('$')
        .parse::<usize>()
        .ok()?;
    (column < 16_384).then_some((row.checked_sub(1)?, column))
}

pub fn area(reference: &str) -> Option<[usize; 4]> {
    let (from, to) = reference.split_once(':').unwrap_or((reference, reference));
    let (from, to) = (place(from)?, place(to)?);
    Some([
        from.0.min(to.0),
        from.1.min(to.1),
        from.0.max(to.0),
        from.1.max(to.1),
    ])
}

pub fn letters(mut column: usize) -> String {
    let mut name = Vec::new();
    loop {
        name.push(b'A' + (column % 26) as u8);
        if column < 26 {
            break;
        }
        column = column / 26 - 1;
    }
    name.reverse();
    String::from_utf8(name).unwrap_or_default()
}

fn moved(formula: &str, down: i64, across: i64) -> String {
    let mut out = String::with_capacity(formula.len());
    let mut quote = None;
    let mut rest = formula;
    while let Some(c) = rest.chars().next() {
        if quote == Some(c) {
            quote = None;
        } else if quote.is_none() && (c == '"' || c == '\'') {
            quote = Some(c);
        }
        let fresh = !out.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.');
        if quote.is_none() && fresh && (c == '$' || c.is_ascii_alphabetic()) {
            let word = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '$' || c == '_' || c == '.'))
                .unwrap_or(rest.len());
            let (reference, after) = rest.split_at(word);
            let letters_from = usize::from(reference.starts_with('$'));
            let letters_to = reference[letters_from..]
                .find(|c: char| !c.is_ascii_alphabetic())
                .map_or(reference.len(), |at| at + letters_from);
            let fixed_row = reference[letters_to..].starts_with('$');
            let digits = &reference[letters_to + usize::from(fixed_row)..];
            let whole = !digits.is_empty()
                && digits.bytes().all(|digit| digit.is_ascii_digit())
                && (1..=3).contains(&(letters_to - letters_from))
                && !after.starts_with('(');
            if whole && let Some((row, column)) = place(reference) {
                let row = if fixed_row {
                    row as i64
                } else {
                    row as i64 + down
                };
                let column = if letters_from == 1 {
                    column as i64
                } else {
                    column as i64 + across
                };
                write!(
                    out,
                    "{}{}{}{}",
                    if letters_from == 1 { "$" } else { "" },
                    letters(column.max(0) as usize),
                    if fixed_row { "$" } else { "" },
                    row.max(0) + 1
                )
                .ok();
            } else {
                out.push_str(reference);
            }
            rest = after;
            continue;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

fn string(node: Node) -> String {
    kids(node)
        .into_iter()
        .map(|part| match name(part) {
            "t" => inner_text(part),
            "r" => kid(part, "t").map(inner_text).unwrap_or_default(),
            _ => String::new(),
        })
        .collect()
}

impl Book {
    pub fn read(package: &Package, main: &str) -> Option<Self> {
        let links = package.links(main);
        let text = package.text(main)?;
        let document = parse(&text)?;
        let root = document.root_element();
        let theme = Theme::read(package, linked(&links, "theme"));
        let since_1904 = kid(root, "workbookPr")
            .and_then(|set| attr(set, "date1904"))
            .is_some_and(|on| is_on(Some(on)));
        let strings = linked(&links, "sharedStrings")
            .and_then(|part| package.text(part))
            .and_then(|text| {
                Some(
                    kids(parse(&text)?.root_element())
                        .into_iter()
                        .map(string)
                        .collect::<Vec<_>>(),
                )
            })
            .unwrap_or_default();
        let looks = Looks::read(
            linked(&links, "styles")
                .and_then(|part| package.text(part))
                .as_deref(),
            &theme,
        );
        let sheets = kid(root, "sheets")
            .map(kids)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|sheet| {
                let part = &links.get(link(sheet, "id")?)?.target;
                let mut read = Sheet::read(package, part, &strings, &looks, &theme, since_1904)
                    .unwrap_or_default();
                read.name = attr(sheet, "name").unwrap_or("Sheet").to_owned();
                read.hidden = attr(sheet, "state").is_some_and(|state| state != "visible");
                Some(read)
            })
            .collect::<Vec<_>>();
        let shown = find(root, "workbookView")
            .and_then(|view| numeric::<usize>(view, "activeTab"))
            .filter(|at| sheets.get(*at).is_some_and(|sheet| !sheet.hidden))
            .or_else(|| sheets.iter().position(|sheet| !sheet.hidden))
            .unwrap_or(0);
        (!sheets.is_empty()).then_some(Self {
            sheets,
            looks,
            shown,
        })
    }

    pub fn count(&self) -> usize {
        self.sheets.len()
    }

    pub fn page(&self) -> String {
        let mut out = format!(
            r#"<style>{}</style><div class="book"><div class="bar"><b id="at"></b><span id="said"></span></div><div class="view" id="view"></div><nav>"#,
            self.looks.css
        );
        for (at, sheet) in self.sheets.iter().enumerate() {
            write!(
                out,
                r#"<button data-n="{at}" class="{}{}">{}</button>"#,
                if at == self.shown { "on" } else { "" },
                if sheet.hidden { " tucked" } else { "" },
                escaped(&sheet.name)
            )
            .ok();
        }
        out + "</nav></div>"
    }

    pub fn sheet(&self, at: usize) -> Option<String> {
        self.sheets.get(at).map(|sheet| sheet.page(&self.looks))
    }

    pub fn rows(&self, at: usize, part: usize) -> Option<String> {
        let sheet = self.sheets.get(at)?;
        let from = sheet.frozen.0 + part * sheet.each();
        let to = (from + sheet.each()).min(sheet.count);
        (from < to).then(|| sheet.table(from, to, &self.looks))
    }

    pub fn cell(&self, at: usize, row: usize, column: usize) -> Option<String> {
        let sheet = self.sheets.get(at)?;
        let cell = sheet.rows.get(&row)?.get(&column)?;
        Some(match (&cell.formula, &cell.raw) {
            (Some(formula), _) => format!("={formula}"),
            (None, Some(raw)) => raw.clone(),
            _ => cell.text.clone(),
        })
    }

    pub fn find(&self, wanted: &str) -> String {
        let wanted = wanted.to_lowercase();
        let mut found = Vec::new();
        for (at, sheet) in self.sheets.iter().enumerate() {
            for (row, cells) in &sheet.rows {
                for (column, cell) in cells {
                    if cell.text.to_lowercase().contains(&wanted) {
                        found.push(format!("{at},{row},{column}"));
                        if found.len() == FOUND {
                            return found.join(" ");
                        }
                    }
                }
            }
        }
        found.join(" ")
    }
}

impl Sheet {
    fn read(
        package: &Package,
        part: &str,
        strings: &[String],
        looks: &Looks,
        theme: &Theme,
        since_1904: bool,
    ) -> Option<Self> {
        let text = package.text(part)?;
        let document = parse(&text)?;
        let root = document.root_element();
        let links = package.links(part);
        let format = kid(root, "sheetFormatPr");
        let usual = format
            .and_then(|format| numeric::<f32>(format, "defaultColWidth"))
            .map_or(64., wide);
        let mut sheet = Self {
            height: format
                .and_then(|format| numeric::<f32>(format, "defaultRowHeight"))
                .map_or(20., |points| (points * 96. / 72.).round()),
            lined: true,
            ..Self::default()
        };
        if let Some(view) = kid(root, "sheetViews").and_then(|views| kid(views, "sheetView")) {
            sheet.lined = attr(view, "showGridLines").is_none_or(|on| is_on(Some(on)));
            if let Some(pane) = kid(view, "pane").filter(|pane| {
                attr(*pane, "state").is_some_and(|state| state.starts_with("frozen"))
            }) {
                let split = |which| {
                    numeric::<f32>(pane, which).map_or(0, |count| count.clamp(0., 60.) as usize)
                };
                sheet.frozen = (split("ySplit"), split("xSplit"));
            }
        }
        let mut last = (0, 0);
        let mut shared = HashMap::<&str, (String, usize, usize)>::new();
        let mut next_row = 0;
        for row in kid(root, "sheetData").map(kids).unwrap_or_default() {
            let at = numeric::<usize>(row, "r")
                .and_then(|row| row.checked_sub(1))
                .unwrap_or(next_row);
            next_row = at + 1;
            if attr(row, "hidden").is_some_and(|on| is_on(Some(on))) {
                sheet.heights.insert(at, 0.);
            } else if let Some(points) = numeric::<f32>(row, "ht") {
                sheet.heights.insert(at, (points * 96. / 72.).round());
            }
            if attr(row, "customFormat").is_some_and(|on| is_on(Some(on)))
                && let Some(look) = numeric::<usize>(row, "s")
            {
                sheet.row_looks.insert(at, look);
            }
            let mut next = 0;
            let mut cells = BTreeMap::new();
            for node in kids(row) {
                let column = attr(node, "r")
                    .and_then(place)
                    .map_or(next, |(_, column)| column);
                next = column + 1;
                if column >= WIDEST {
                    break;
                }
                let look = numeric::<usize>(node, "s").unwrap_or(0);
                let value = kid(node, "v").map(inner_text);
                let formula = kid(node, "f").and_then(|formula| {
                    let own = inner_text(formula);
                    let key = attr(formula, "si").filter(|_| attr(formula, "t") == Some("shared"));
                    match key {
                        Some(key) if own.is_empty() => {
                            let (text, row, from) = shared.get(key)?;
                            Some(moved(
                                text,
                                at as i64 - *row as i64,
                                column as i64 - *from as i64,
                            ))
                        }
                        Some(key) => {
                            shared.insert(key, (own.clone(), at, column));
                            Some(own)
                        }
                        None => (!own.is_empty()).then_some(own),
                    }
                });
                let code = looks.format(look);
                let mut cell = Cell {
                    text: String::new(),
                    formula,
                    raw: None,
                    look,
                    kind: Kind::Text,
                    color: None,
                };
                match (attr(node, "t"), value) {
                    (Some("s"), Some(at)) => {
                        cell.text = at
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .and_then(|at| strings.get(at))
                            .map(|text| numbers::worded(text, code))
                            .unwrap_or_default();
                    }
                    (Some("inlineStr"), _) => {
                        cell.text = kid(node, "is").map(string).unwrap_or_default();
                    }
                    (Some("b"), Some(value)) => {
                        cell.kind = Kind::Flag;
                        cell.text = if value.trim() == "1" { "TRUE" } else { "FALSE" }.to_owned();
                    }
                    (Some("e"), Some(value)) => {
                        cell.kind = Kind::Flag;
                        cell.text = value;
                    }
                    (Some("str" | "d"), Some(value)) => cell.text = value,
                    (_, Some(value)) => match value.trim().parse::<f64>() {
                        Ok(number) => {
                            let shown = numbers::shown(number, code, since_1904);
                            cell.kind = Kind::Number(number);
                            cell.color = shown.color;
                            if !numbers::is_date(code) {
                                cell.raw = Some(numbers::general(number));
                            }
                            cell.text = shown.text;
                        }
                        Err(_) => cell.text = value,
                    },
                    _ => {}
                }
                if cell.text.is_empty() && cell.formula.is_none() && looks.is_plain(look) {
                    continue;
                }
                if !cell.text.is_empty() || !looks.is_plain(look) {
                    last = (last.0.max(at), last.1.max(column));
                }
                cells.insert(column, cell);
            }
            if !cells.is_empty() {
                sheet.rows.insert(at, cells);
            }
        }
        for joined in kid(root, "mergeCells").map(kids).unwrap_or_default() {
            let Some([top, left, bottom, right]) = attr(joined, "ref").and_then(area) else {
                continue;
            };
            let (bottom, right) = (bottom.min(last.0.max(top + 500)), right.min(WIDEST));
            sheet.joined.insert((top, left), (bottom, right));
            last = (last.0.max(top), last.1.max(right));
            for row in top..=bottom {
                for column in left..=right {
                    sheet.covered.insert((row, column), (top, left));
                }
            }
        }
        let columns = (last.1 + 3).clamp(NARROWEST, WIDEST);
        sheet.count = (last.0 + 6).max(SHORTEST).max(sheet.frozen.0 + 1);
        sheet.widths = vec![usual; columns];
        sheet.column_looks = vec![0; columns];
        for set in kid(root, "cols").map(kids).unwrap_or_default() {
            let (Some(from), Some(to)) =
                (numeric::<usize>(set, "min"), numeric::<usize>(set, "max"))
            else {
                continue;
            };
            for column in from.max(1) - 1..to.min(columns) {
                sheet.widths[column] = if attr(set, "hidden").is_some_and(|on| is_on(Some(on))) {
                    0.
                } else {
                    numeric::<f32>(set, "width").map_or(usual, wide)
                };
                sheet.column_looks[column] = numeric(set, "style").unwrap_or(0);
            }
        }
        for (row, cells) in &sheet.rows {
            if sheet.heights.contains_key(row) {
                continue;
            }
            let high = cells
                .iter()
                .filter(|(column, _)| !sheet.covered.contains_key(&(*row, **column)))
                .map(|(column, cell)| looks.high(cell.look, &cell.text, sheet.widths[*column]))
                .fold(0., f32::max)
                .round();
            if high > sheet.height {
                sheet.heights.insert(*row, high);
            }
        }
        sheet.frozen.1 = sheet.frozen.1.min(columns);
        for node in kid(root, "hyperlinks").map(kids).unwrap_or_default() {
            if let Some([row, column, ..]) = attr(node, "ref").and_then(area)
                && let Some(address) = link(node, "id")
                    .and_then(|id| links.get(id))
                    .filter(|link| link.outside)
                    .and_then(|link| xml::safe_link(&link.target))
            {
                sheet.links.insert((row, column), address.to_owned());
            }
        }
        sheet.read_notes(package, &links);
        sheet.marks = Marks::read(root, &sheet.rows, package, &links, looks, theme);
        sheet.draw(root, package, &links, theme);
        Some(sheet)
    }

    fn read_notes(&mut self, package: &Package, links: &Links) {
        let Some(text) = linked(links, "comments").and_then(|part| package.text(part)) else {
            return;
        };
        let Some(document) = parse(&text) else {
            return;
        };
        for note in kid(document.root_element(), "commentList")
            .map(kids)
            .unwrap_or_default()
        {
            if let (Some(at), Some(text)) = (attr(note, "ref").and_then(place), kid(note, "text")) {
                self.notes.insert(at, string(text));
            }
        }
    }

    fn draw(&mut self, root: Node, package: &Package, links: &Links, theme: &Theme) {
        let Some(part) = kid(root, "drawing")
            .and_then(|drawing| links.get(link(drawing, "id")?))
            .map(|link| link.target.clone())
        else {
            return;
        };
        let Some(text) = package.text(&part) else {
            return;
        };
        let Some(document) = parse(&text) else {
            return;
        };
        let links = package.links(&part);
        let ids = Count::new(1_000_000);
        for anchor in kids(document.root_element()) {
            let corner = |which: &str| {
                let at = kid(anchor, which)?;
                let far = |which: &str| inner_text(kid(at, which)?).trim().parse::<f32>().ok();
                Some((
                    self.left(far("col")? as usize) + pixels(far("colOff").unwrap_or_default()),
                    self.top(far("row")? as usize) + pixels(far("rowOff").unwrap_or_default()),
                ))
            };
            let from = corner("from")
                .or_else(|| {
                    let at = kid(anchor, "pos")?;
                    Some((pixels(numeric(at, "x")?), pixels(numeric(at, "y")?)))
                })
                .unwrap_or_default();
            let size = corner("to")
                .map(|to| (to.0 - from.0, to.1 - from.1))
                .or_else(|| {
                    let size = kid(anchor, "ext")?;
                    Some((pixels(numeric(size, "cx")?), pixels(numeric(size, "cy")?)))
                })
                .unwrap_or((400., 300.));
            let size = (size.0.max(1.), size.1.max(1.));
            let nodes = kids(anchor)
                .into_iter()
                .filter(|node| {
                    matches!(
                        name(*node),
                        "sp" | "pic" | "graphicFrame" | "grpSp" | "cxnSp"
                    )
                })
                .collect::<Vec<_>>();
            let art = Art {
                package,
                theme,
                links: &links,
                ids: &ids,
            };
            let drawn = slides::drawing(art, nodes, size);
            write!(
                self.art,
                r#"<div class="s piece" style="left:{:.0}px;top:{:.0}px;width:{:.0}px;height:{:.0}px">{drawn}</div>"#,
                from.0 + SIDE,
                from.1 + HEAD,
                size.0,
                size.1
            )
            .ok();
        }
    }

    fn left(&self, column: usize) -> f32 {
        self.widths[..column.min(self.widths.len())].iter().sum()
    }

    fn high(&self, row: usize) -> f32 {
        self.heights.get(&row).copied().unwrap_or(self.height)
    }

    fn top(&self, row: usize) -> f32 {
        let changed = self
            .heights
            .iter()
            .filter(|(at, _)| **at < row)
            .map(|(_, height)| height - self.height)
            .sum::<f32>();
        row as f32 * self.height + changed
    }

    fn each(&self) -> usize {
        (6_000 / self.widths.len().max(1)).clamp(20, 150)
    }

    fn page(&self, looks: &Looks) -> String {
        let each = self.each();
        let mut out = format!(
            r#"<div class="cells{}" style="width:{:.0}px"><div class="head"><table>{}<tr class="names"><th class="corner"></th>"#,
            if self.lined { " lined" } else { "" },
            self.left(self.widths.len()) + SIDE,
            self.columns()
        );
        for column in 0..self.widths.len() {
            write!(
                out,
                r#"<th{}>{}</th>"#,
                self.held(column, "th"),
                letters(column)
            )
            .ok();
        }
        out.push_str("</tr></table>");
        if self.frozen.0 > 0 {
            out.push_str(&self.table(0, self.frozen.0, looks));
        }
        out.push_str("</div>");
        let mut from = self.frozen.0;
        let mut part = 0;
        while from < self.count {
            let to = (from + each).min(self.count);
            write!(
                out,
                r#"<div class="part" data-p="{part}" data-from="{from}" style="height:{:.0}px"></div>"#,
                self.top(to) - self.top(from)
            )
            .ok();
            from = to;
            part += 1;
        }
        write!(out, "{}</div>", self.art).ok();
        out
    }

    fn columns(&self) -> String {
        let mut out = format!(r#"<colgroup><col style="width:{SIDE}px">"#);
        for width in &self.widths {
            write!(out, r#"<col style="width:{width:.0}px">"#).ok();
        }
        out + "</colgroup>"
    }

    fn held(&self, column: usize, tag: &str) -> String {
        if column < self.frozen.1 {
            format!(
                r#" class="held{}" style="left:{:.0}px""#,
                if tag == "th" { " top" } else { "" },
                self.left(column) + SIDE
            )
        } else {
            String::new()
        }
    }

    fn table(&self, from: usize, to: usize, looks: &Looks) -> String {
        let mut out = format!("<table>{}", self.columns());
        for row in from..to {
            let height = self.high(row);
            if height <= 0. {
                continue;
            }
            write!(
                out,
                r#"<tr style="height:{height:.0}px"><th>{}</th>"#,
                row + 1
            )
            .ok();
            let cells = self.rows.get(&row);
            for column in 0..self.widths.len() {
                let corner = self.covered.get(&(row, column)).copied();
                let mut spans = String::new();
                let mut source = (row, column);
                let mut wide = self.widths[column];
                if let Some(start) = corner {
                    let (bottom, right) = self.joined[&start];
                    let first = row == start.0.max(from) && column == start.1;
                    if !first {
                        continue;
                    }
                    source = start;
                    let rows = (row..=bottom.min(to - 1))
                        .filter(|row| self.high(*row) > 0.)
                        .count();
                    let right = right.min(self.widths.len() - 1);
                    wide = self.left(right + 1) - self.left(column);
                    if rows > 1 {
                        write!(spans, r#" rowspan="{rows}""#).ok();
                    }
                    if right > column {
                        write!(spans, r#" colspan="{}""#, right - column + 1).ok();
                    }
                }
                let cell = if source.0 == row {
                    cells.and_then(|cells| cells.get(&source.1))
                } else {
                    None
                };
                let look = cell
                    .map(|cell| cell.look)
                    .or_else(|| self.row_looks.get(&row).copied())
                    .unwrap_or(self.column_looks[column]);
                let mut classes = String::new();
                if !looks.is_plain(look) {
                    write!(classes, "x{look} ").ok();
                }
                let mut css = String::new();
                if column < self.frozen.1 {
                    classes.push_str("held ");
                    write!(css, "left:{:.0}px;", self.left(column) + SIDE).ok();
                }
                if let Some(marked) = self.marks.css(row, column) {
                    css.push_str(marked);
                }
                let Some(cell) = cell.filter(|cell| !cell.text.is_empty()) else {
                    write!(
                        out,
                        r#"<td{spans}{}{}></td>"#,
                        class(&classes),
                        styled(&css)
                    )
                    .ok();
                    continue;
                };
                match cell.kind {
                    Kind::Number(_) => classes.push_str("r "),
                    Kind::Flag => classes.push_str("m "),
                    Kind::Text => {}
                }
                if let Some(color) = cell.color {
                    write!(css, "color:{color};").ok();
                }
                let note = self.notes.get(&source);
                if note.is_some() {
                    classes.push_str("noted ");
                }
                let mut inside = String::new();
                if looks.wraps(look) || cell.text.contains('\n') {
                    write!(
                        inside,
                        r#"<div class="w" style="max-height:{height:.0}px">"#
                    )
                    .ok();
                } else if cell.kind == Kind::Text
                    && corner.is_none()
                    && looks.spills(look)
                    && cell.text.chars().count() as f32 * 7. > wide
                {
                    let mut room = wide;
                    for next in column + 1..self.widths.len() {
                        let taken = cells
                            .and_then(|cells| cells.get(&next))
                            .is_some_and(|cell| !cell.text.is_empty())
                            || self.covered.contains_key(&(row, next));
                        if taken {
                            break;
                        }
                        room += self.widths[next];
                    }
                    if room > wide {
                        classes.push_str("o ");
                        write!(inside, r#"<div style="width:{:.0}px">"#, room - 6.).ok();
                    }
                }
                write!(out, r#"<td{spans}{}{}"#, class(&classes), styled(&css)).ok();
                if let Some(note) = note {
                    write!(out, r#" title="{}""#, escaped(note)).ok();
                }
                out.push('>');
                let closes = !inside.is_empty();
                out.push_str(&inside);
                let address = self.links.get(&source);
                if let Some(address) = address {
                    write!(out, r#"<a href="{}">"#, escaped(address)).ok();
                }
                escape(&cell.text, &mut out);
                if address.is_some() {
                    out.push_str("</a>");
                }
                if closes {
                    out.push_str("</div>");
                }
                out.push_str("</td>");
            }
            out.push_str("</tr>");
        }
        out + "</table>"
    }
}

fn wide(letters: f32) -> f32 {
    ((256. * letters + 18.) / 256. * 7.).floor().max(0.)
}

fn class(classes: &str) -> String {
    if classes.is_empty() {
        String::new()
    } else {
        format!(r#" class="{}""#, classes.trim_end())
    }
}

fn styled(css: &str) -> String {
    if css.is_empty() {
        String::new()
    } else {
        format!(r#" style="{css}""#)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::office::package::tests::packed;

    #[test]
    fn references_are_read_and_written() {
        assert_eq!(place("A1"), Some((0, 0)));
        assert_eq!(place("$AB$12"), Some((11, 27)));
        assert_eq!(area("C3:B1"), Some([0, 1, 2, 2]));
        assert_eq!(
            [letters(0), letters(25), letters(26), letters(702)],
            ["A", "Z", "AA", "AAA"]
        );
    }

    #[test]
    fn a_shared_formula_moves_with_its_cell() {
        assert_eq!(
            moved("SUM(A1:$B2)*C$3&\"A1\"&LOG10(D4)", 2, 1),
            "SUM(B3:$B4)*D$3&\"A1\"&LOG10(E6)"
        );
        assert_eq!(moved("'A1 sheet'!A1", 1, 0), "'A1 sheet'!A2");
    }

    #[test]
    fn a_sheet_shows_its_values_formats_and_formulas() {
        let package = Package::read(packed(&[
            (
                "xl/workbook.xml",
                r#"<workbook xmlns:r="http://x/relationships"><sheets><sheet name="Plan &amp; cost" r:id="r1"/></sheets></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<R><Relationship Id="r1" Type="x/worksheet" Target="worksheets/sheet1.xml"/>
                   <Relationship Id="r2" Type="x/sharedStrings" Target="sharedStrings.xml"/>
                   <Relationship Id="r3" Type="x/styles" Target="styles.xml"/></R>"#,
            ),
            (
                "xl/sharedStrings.xml",
                "<sst><si><t>Total</t></si><si><r><t>Very </t></r><r><t>rich</t></r></si></sst>",
            ),
            (
                "xl/styles.xml",
                r#"<styleSheet><fonts><font/><font><b/></font></fonts><fills><fill/></fills><borders><border/></borders>
                   <cellXfs><xf/><xf numFmtId="4" fontId="1"/><xf numFmtId="14"/></cellXfs></styleSheet>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                r#"<worksheet><sheetData>
                   <row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" s="1"><f>A2*2</f><v>1234.5</v></c></row>
                   <row r="2"><c r="A2" t="s"><v>1</v></c><c r="B2" s="2"><v>46379</v></c></row>
                   </sheetData><mergeCells><mergeCell ref="A3:B4"/></mergeCells></worksheet>"#,
            ),
        ]))
        .unwrap();
        let book = Book::read(&package, "xl/workbook.xml").unwrap();
        assert!(book.page().contains("Plan &amp; cost"));
        let rows = book.rows(0, 0).unwrap();
        for wanted in [
            ">Total<",
            ">1,234.50<",
            ">Very rich<",
            ">23/12/2026<",
            r#"rowspan="2" colspan="2""#,
        ] {
            assert!(rows.contains(wanted), "{wanted}");
        }
        assert_eq!(book.cell(0, 0, 1).unwrap(), "=A2*2");
        assert_eq!(book.find("RICH"), "0,1,0");
    }
}
