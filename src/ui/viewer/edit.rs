use crate::lsp::text::alike;
use std::ops::Range;

pub type Selections = Vec<(Range<usize>, bool)>;

#[derive(Debug, PartialEq)]
pub struct Change {
    pub range: Range<usize>,
    pub text: String,
    pub selections: Selections,
}

#[derive(Clone, Copy)]
pub enum Comment {
    Line(&'static str),
    Block(&'static str, &'static str),
}

pub fn comment(language: &str) -> Option<Comment> {
    Some(match language {
        "rust" | "javascript" | "typescript" | "tsx" | "c" | "cpp" | "csharp" | "java"
        | "kotlin" | "go" | "php" => Comment::Line("//"),
        "python" | "bash" | "ruby" | "toml" | "yaml" | "make" | "cmake" | "powershell"
        | "dockerfile" => Comment::Line("#"),
        "lua" => Comment::Line("--"),
        "ini" => Comment::Line(";"),
        "css" => Comment::Block("/*", "*/"),
        "html" | "markdown" => Comment::Block("<!--", "-->"),
        _ => return None,
    })
}

#[derive(Clone, Copy)]
struct Spot {
    row: usize,
    column: usize,
}

struct Page {
    lines: Vec<String>,
    spots: Vec<(Spot, Spot, bool)>,
}

impl Page {
    fn read(text: &str, selections: &Selections) -> Self {
        let lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
        let spot = |offset: usize| {
            let before = &text[..offset];
            Spot {
                row: before.matches('\n').count(),
                column: offset - before.rfind('\n').map_or(0, |at| at + 1),
            }
        };
        let spots = selections
            .iter()
            .map(|(range, reversed)| (spot(range.start), spot(range.end), *reversed))
            .collect();
        Self { lines, spots }
    }

    fn blocks(&self) -> Vec<Range<usize>> {
        let mut blocks: Vec<Range<usize>> = self
            .spots
            .iter()
            .map(|(start, end, _)| {
                let ends_before = end.row > start.row && end.column == 0;
                start.row..end.row + usize::from(!ends_before)
            })
            .collect();
        blocks.sort_by_key(|block| block.start);
        let mut merged: Vec<Range<usize>> = Vec::new();
        for block in blocks {
            match merged.last_mut() {
                Some(last) if block.start <= last.end => last.end = last.end.max(block.end),
                _ => merged.push(block),
            }
        }
        merged
    }

    fn shift(&mut self, rows: impl Fn(usize) -> bool, by: isize) {
        for (start, end, _) in &mut self.spots {
            if rows(start.row) {
                start.row = start.row.saturating_add_signed(by);
                end.row = end.row.saturating_add_signed(by);
            }
        }
    }

    fn finish(self, old: &str) -> Option<Change> {
        let new = self.lines.join("\n");
        let mut starts = vec![0];
        for line in &self.lines {
            starts.push(starts[starts.len() - 1] + line.len() + 1);
        }
        let offset = |spot: Spot| {
            let row = spot.row.min(self.lines.len() - 1);
            let mut column = spot.column.min(self.lines[row].len());
            while !self.lines[row].is_char_boundary(column) {
                column -= 1;
            }
            starts[row] + column
        };
        let selections = self
            .spots
            .iter()
            .map(|&(start, end, reversed)| (offset(start)..offset(end), reversed))
            .collect();
        difference(old, &new, selections)
    }
}

pub fn difference(old: &str, new: &str, selections: Selections) -> Option<Change> {
    if old == new {
        return None;
    }
    let mut head = alike(old.bytes(), new.bytes());
    while !old.is_char_boundary(head) || !new.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = alike(old[head..].bytes().rev(), new[head..].bytes().rev());
    while !old.is_char_boundary(old.len() - tail) || !new.is_char_boundary(new.len() - tail) {
        tail -= 1;
    }
    Some(Change {
        range: head..old.len() - tail,
        text: new[head..new.len() - tail].to_owned(),
        selections,
    })
}

pub fn move_lines(text: &str, selections: &Selections, down: bool) -> Option<Change> {
    let mut page = Page::read(text, selections);
    let mut blocks = page.blocks();
    let last = page.lines.len() - usize::from(text.ends_with('\n'));
    if blocks
        .iter()
        .any(|b| if down { b.end >= last } else { b.start == 0 })
    {
        return None;
    }
    if down {
        blocks.reverse();
    }
    for block in blocks {
        if down {
            page.lines[block.start..=block.end].rotate_right(1);
            page.shift(|row| block.contains(&row), 1);
        } else {
            page.lines[block.start - 1..block.end].rotate_left(1);
            page.shift(|row| block.contains(&row), -1);
        }
    }
    page.finish(text)
}

pub fn copy_lines(text: &str, selections: &Selections, down: bool) -> Option<Change> {
    let mut page = Page::read(text, selections);
    let mut added = 0;
    for block in page.blocks() {
        let block = block.start + added..block.end + added;
        let copy = page.lines[block.clone()].to_vec();
        let length = copy.len();
        page.lines.splice(block.end..block.end, copy);
        page.shift(|row| row >= block.end, length as isize);
        if down {
            page.shift(|row| block.contains(&row), length as isize);
        }
        added += length;
    }
    page.finish(text)
}

pub fn delete_lines(text: &str, selections: &Selections) -> Option<Change> {
    let mut page = Page::read(text, selections);
    for block in page.blocks().into_iter().rev() {
        let length = block.len();
        page.lines.drain(block.clone());
        for (start, stop, _) in &mut page.spots {
            if block.contains(&start.row) {
                start.row = block.start;
                *stop = *start;
            } else if start.row >= block.end {
                start.row -= length;
                stop.row -= length;
            }
        }
    }
    if page.lines.is_empty() {
        page.lines.push(String::new());
    }
    page.finish(text)
}

fn indent_of(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

pub fn insert_line(text: &str, selections: &Selections, below: bool) -> Option<Change> {
    let mut page = Page::read(text, selections);
    let mut rows: Vec<usize> = page.spots.iter().map(|(start, _, _)| start.row).collect();
    rows.sort_unstable();
    rows.dedup();
    let mut spots = Vec::new();
    for (added, row) in rows.into_iter().enumerate() {
        let row = row + added;
        let indent = indent_of(&page.lines[row]).to_owned();
        let at = row + usize::from(below);
        let spot = Spot {
            row: at,
            column: indent.len(),
        };
        page.lines.insert(at, indent);
        spots.push((spot, spot, false));
    }
    page.spots = spots;
    page.finish(text)
}

pub fn toggle_comment(text: &str, selections: &Selections, style: Comment) -> Option<Change> {
    let mut page = Page::read(text, selections);
    let blocks = page.blocks();
    let filled = |page: &Page, block: &Range<usize>| -> Vec<usize> {
        block
            .clone()
            .filter(|&row| !page.lines[row].trim().is_empty())
            .collect()
    };
    let rows: Vec<usize> = blocks.iter().flat_map(|b| filled(&page, b)).collect();
    if rows.is_empty() {
        return None;
    }
    let mut edits = Vec::<(usize, usize, usize, String)>::new();
    match style {
        Comment::Line(mark) => {
            let all = rows
                .iter()
                .all(|&row| page.lines[row].trim_start().starts_with(mark));
            let shallowest = rows
                .iter()
                .map(|&row| indent_of(&page.lines[row]).len())
                .min()?;
            for &row in &rows {
                let line = &page.lines[row];
                if all {
                    let at = indent_of(line).len();
                    let space = usize::from(line[at + mark.len()..].starts_with(' '));
                    edits.push((row, at, mark.len() + space, String::new()));
                } else {
                    edits.push((row, shallowest, 0, format!("{mark} ")));
                }
            }
        }
        Comment::Block(open, close) => {
            for block in &blocks {
                let inside = filled(&page, block);
                let (Some(&first), Some(&last)) = (inside.first(), inside.last()) else {
                    continue;
                };
                let start = indent_of(&page.lines[first]).len();
                let end = page.lines[last].trim_end().len();
                let is_one = first == last;
                if page.lines[first][start..].starts_with(open)
                    && page.lines[last][..end].ends_with(close)
                    && (!is_one || end - start >= open.len() + close.len())
                {
                    let inner = start + open.len();
                    let before = usize::from(page.lines[last][..end - close.len()].ends_with(' '));
                    let at = end - close.len() - before;
                    let has_more = !is_one || at > inner;
                    let after =
                        usize::from(has_more && page.lines[first][inner..].starts_with(' '));
                    edits.push((last, at, close.len() + before, String::new()));
                    edits.push((first, start, open.len() + after, String::new()));
                } else {
                    edits.push((last, end, 0, format!(" {close}")));
                    edits.push((first, start, 0, format!("{open} ")));
                }
            }
        }
    }
    for (row, at, removed, added) in edits {
        page.lines[row].replace_range(at..at + removed, &added);
        for (start, end, _) in &mut page.spots {
            for spot in [start, end] {
                if spot.row == row && spot.column >= at {
                    spot.column = spot.column.saturating_sub(removed).max(at) + added.len();
                }
            }
        }
    }
    page.finish(text)
}

pub fn surround(text: &str, selections: &Selections, open: char) -> Option<Change> {
    let close = match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '"' | '\'' | '`' => open,
        _ => return None,
    };
    if selections.iter().any(|(range, _)| range.is_empty()) {
        return None;
    }
    let (open, close) = (open.to_string(), close.to_string());
    replaced(text, selections, &open, str::to_owned, &close)
}

fn replaced(
    text: &str,
    selections: &Selections,
    before: &str,
    make: impl Fn(&str) -> String,
    after: &str,
) -> Option<Change> {
    let mut order: Vec<usize> = (0..selections.len()).collect();
    order.sort_by_key(|&at| selections[at].0.start);
    let mut new = String::new();
    let mut placed = selections.clone();
    let mut copied = 0;
    for at in order {
        let range = selections[at].0.clone();
        new.push_str(&text[copied..range.start]);
        new.push_str(before);
        let start = new.len();
        new.push_str(&make(&text[range.clone()]));
        placed[at].0 = start..new.len();
        new.push_str(after);
        copied = range.end;
    }
    new.push_str(&text[copied..]);
    difference(text, &new, placed)
}

pub fn change_case(
    text: &str,
    selections: &Selections,
    make: fn(&str) -> String,
) -> Option<Change> {
    let mut parts = Selections::new();
    let mut cursors = Vec::new();
    for (range, reversed) in selections {
        let part = if range.is_empty() {
            word_at(text, range.start)
        } else {
            Some(range.clone())
        };
        if let Some(part) = part
            && parts
                .iter()
                .all(|(taken, _)| part.end <= taken.start || part.start >= taken.end)
        {
            parts.push((part, *reversed));
            cursors.push(range.is_empty());
        }
    }
    let mut change = replaced(text, &parts, "", make, "")?;
    for ((range, _), cursor) in change.selections.iter_mut().zip(cursors) {
        if cursor {
            range.start = range.end;
        }
    }
    Some(change)
}

pub fn sort_lines(text: &str, selections: &Selections, backwards: bool) -> Option<Change> {
    let mut page = Page::read(text, selections);
    for block in page.blocks() {
        let lines = &mut page.lines[block];
        lines.sort_by_cached_key(|line| (line.to_lowercase(), line.clone()));
        if backwards {
            lines.reverse();
        }
    }
    page.finish(text)
}

pub fn join_lines(text: &str, selections: &Selections) -> Option<Change> {
    let mut page = Page::read(text, selections);
    for block in page.blocks().into_iter().rev() {
        let end = block.end.max(block.start + 2).min(page.lines.len());
        let mut joined = String::new();
        let mut places = Vec::new();
        for line in page.lines.drain(block.start..end) {
            let cut = if places.is_empty() {
                0
            } else {
                indent_of(&line).len()
            };
            let part = line[cut..].trim_end();
            if !joined.is_empty() && !part.is_empty() {
                joined.push(' ');
            }
            places.push((joined.len(), cut));
            joined.push_str(part);
        }
        page.lines.insert(block.start, joined);
        for (start, stop, _) in &mut page.spots {
            for spot in [start, stop] {
                if spot.row >= end {
                    spot.row -= end - block.start - 1;
                } else if spot.row >= block.start {
                    let (at, cut) = places[spot.row - block.start];
                    spot.row = block.start;
                    spot.column = at + spot.column.saturating_sub(cut);
                }
            }
        }
    }
    page.finish(text)
}

pub fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

pub fn word_at(text: &str, offset: usize) -> Option<Range<usize>> {
    let start = text[..offset]
        .char_indices()
        .rev()
        .take_while(|&(_, c)| is_word(c))
        .last()
        .map_or(offset, |(at, _)| at);
    let end = offset
        + text[offset..]
            .find(|c| !is_word(c))
            .unwrap_or(text.len() - offset);
    (start < end).then_some(start..end)
}

pub fn whole(text: &str, range: &Range<usize>) -> bool {
    let word = |c: Option<char>| c.is_some_and(is_word);
    let before = text[..range.start].chars().next_back();
    let after = text[range.end..].chars().next();
    let first = text[range.clone()].chars().next();
    let last = text[range.clone()].chars().next_back();
    !(word(before) && word(first)) && !(word(last) && word(after))
}

pub fn next_occurrence(text: &str, selections: &Selections) -> Option<Range<usize>> {
    next_where(text, selections, |_| true)
}

pub fn next_word(text: &str, selections: &Selections) -> Option<Range<usize>> {
    next_where(text, selections, |range| whole(text, range))
}

fn next_where(
    text: &str,
    selections: &Selections,
    fits: impl Fn(&Range<usize>) -> bool,
) -> Option<Range<usize>> {
    let (active, _) = selections.first()?;
    if active.is_empty() {
        return word_at(text, active.start);
    }
    let wanted = &text[active.clone()];
    let from = selections.iter().map(|(range, _)| range.end).max()?;
    let free = |range: &Range<usize>| {
        selections
            .iter()
            .all(|(taken, _)| range.end <= taken.start || range.start >= taken.end)
    };
    text[from..]
        .match_indices(wanted)
        .map(|(at, _)| from + at)
        .chain(text.match_indices(wanted).map(|(at, _)| at))
        .map(|at| at..at + wanted.len())
        .find(|range| free(range) && fits(range))
}

pub fn all_occurrences(text: &str, selections: &Selections) -> Selections {
    let Some((active, _)) = selections.first() else {
        return Vec::new();
    };
    let words = active.is_empty();
    let wanted = if words {
        word_at(text, active.start)
    } else {
        Some(active.clone())
    };
    let Some(wanted) = wanted else {
        return Vec::new();
    };
    let mut found: Selections = text
        .match_indices(&text[wanted.clone()])
        .map(|(at, part)| at..at + part.len())
        .filter(|range| !words || whole(text, range))
        .map(|range| (range, false))
        .collect();
    if let Some(here) = found.iter().position(|(range, _)| *range == wanted) {
        found.swap(0, here);
    }
    found
}

pub fn matching_bracket(text: &str, offset: usize) -> Option<(usize, usize)> {
    const REACH: usize = 200_000;
    let bytes = text.as_bytes();
    let bracket = |at: usize| {
        let (other, forward) = match bytes.get(at)? {
            b'(' => (b')', true),
            b'[' => (b']', true),
            b'{' => (b'}', true),
            b')' => (b'(', false),
            b']' => (b'[', false),
            b'}' => (b'{', false),
            _ => return None,
        };
        Some((at, bytes[at], other, forward))
    };
    let (at, own, other, forward) = bracket(offset).or_else(|| bracket(offset.checked_sub(1)?))?;
    let mut depth = 0usize;
    let mut closes = |index: usize| {
        if bytes[index] == own {
            depth += 1;
        } else if bytes[index] == other {
            depth -= 1;
        }
        depth == 0
    };
    let found = if forward {
        (at..bytes.len().min(at + REACH)).find(|&index| closes(index))
    } else {
        (at.saturating_sub(REACH)..=at)
            .rev()
            .find(|&index| closes(index))
    };
    found.map(|partner| (at, partner))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marked(marked: &str) -> (String, Selections) {
        let mut text = String::new();
        let mut selections = Vec::new();
        let mut open = None;
        for c in marked.chars() {
            match c {
                '|' => selections.push((text.len()..text.len(), false)),
                '<' => open = Some(text.len()),
                '>' => selections.push((open.take().unwrap()..text.len(), false)),
                c => text.push(c),
            }
        }
        (text, selections)
    }

    fn shown(before: &str, change: impl Fn(&str, &Selections) -> Option<Change>) -> String {
        let (mut text, selections) = marked(before);
        let Some(change) = change(&text, &selections) else {
            return "unchanged".to_owned();
        };
        text.replace_range(change.range, &change.text);
        let mut ordered = change.selections;
        ordered.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
        for (range, _) in ordered {
            if range.is_empty() {
                text.insert(range.start, '|');
            } else {
                text.insert(range.end, '>');
                text.insert(range.start, '<');
            }
        }
        text
    }

    #[test]
    fn lines_move_copy_and_go() {
        let down = |text: &str, at: &Selections| move_lines(text, at, true);
        let up = |text: &str, at: &Selections| move_lines(text, at, false);
        assert_eq!(shown("a|\nb\nc\n", down), "b\na|\nc\n");
        assert_eq!(shown("a\nb\nc|\n", down), "unchanged");
        assert_eq!(shown("a\nb|\nc\n", up), "b|\na\nc\n");
        assert_eq!(
            shown("x|\ny\n", |t, at| copy_lines(t, at, true)),
            "x\nx|\ny\n"
        );
        assert_eq!(
            shown("x|\ny\n", |t, at| copy_lines(t, at, false)),
            "x|\nx\ny\n"
        );
        assert_eq!(shown("a\nb|b\nc", delete_lines), "a\nc|");
        assert_eq!(shown("é|", delete_lines), "|");
        assert_eq!(
            shown("  a|\nb", |t, at| insert_line(t, at, true)),
            "  a\n  |\nb"
        );
        assert_eq!(shown("  a|", |t, at| insert_line(t, at, false)), "  |\n  a");
    }

    #[test]
    fn lines_are_sorted_and_joined_and_words_change_case() {
        let sorted = |text: &str| shown(text, |t, at| sort_lines(t, at, false));
        assert_eq!(sorted("x\n<b\nC\na>\n"), "x\n<a\nb\nC>\n");
        assert_eq!(
            shown("<a\nc\nb>", |t, at| sort_lines(t, at, true)),
            "<c\nb\na>"
        );
        assert_eq!(sorted("b|\na"), "unchanged");
        assert_eq!(shown("a|(\n    b,\n)\n", join_lines), "a|( b,\n)\n");
        assert_eq!(
            shown("<one\n  two\n\n  three>\nx\nfour|\nfive", join_lines),
            "<one two three>\nx\nfour| five"
        );
        assert_eq!(shown("a|", join_lines), "unchanged");
        let upper = |t: &str, at: &Selections| change_case(t, at, str::to_uppercase);
        assert_eq!(shown("one tw|o <th>ree", upper), "one TWO| <TH>ree");
        assert_eq!(shown("o|n|e", upper), "ONE|");
        assert_eq!(shown("  |  ", upper), "unchanged");
    }

    #[test]
    fn comments_toggle_for_line_and_block_languages() {
        let line = |t: &str, at: &Selections| toggle_comment(t, at, Comment::Line("//"));
        assert_eq!(
            shown("<fn a() {\n    b();\n}>", line),
            "// <fn a() {\n//     b();\n// }>"
        );
        assert_eq!(shown("    // b|();", line), "    b|();");
        let block = |t: &str, at: &Selections| toggle_comment(t, at, Comment::Block("/*", "*/"));
        assert_eq!(shown("a {|}", block), "/* a {|} */");
        assert_eq!(shown("/* a {|} */", block), "a {|}");
        assert_eq!(shown("/* |*/", block), "|");
        assert_eq!(shown("/*|*/", block), "|");
        assert_eq!(shown("|/*/", block), "/* |/*/ */");
        assert_eq!(shown("</*\n*/>", block), "<\n>");
    }

    #[test]
    fn a_selection_is_surrounded_and_matches_are_picked_up() {
        assert_eq!(
            shown("<a> + <b>", |t, at| surround(t, at, '(')),
            "(<a>) + (<b>)"
        );
        assert_eq!(shown("a|", |t, at| surround(t, at, '(')), "unchanged");
        let (text, mut at) = marked("fo|o fo foo");
        assert_eq!(next_occurrence(&text, &at), Some(0..3));
        at = vec![(0..3, false)];
        assert_eq!(next_occurrence(&text, &at), Some(7..10));
        assert_eq!(all_occurrences(&text, &at).len(), 2);
        let (text, at) = marked("i|d width id");
        assert_eq!(all_occurrences(&text, &at).len(), 2);
        assert_eq!(next_word(&text, &vec![(0..2, false)]), Some(9..11));
        assert_eq!(next_occurrence(&text, &vec![(0..2, false)]), Some(4..6));
        assert_eq!(matching_bracket("a(b[c](d))", 1), Some((1, 9)));
        assert_eq!(matching_bracket("a(b[c](d))", 10), Some((9, 1)));
        assert_eq!(matching_bracket("(", 0), None);
    }
}
