use alacritty_terminal::Term;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::Flags;

const SCHEMES: [&str; 3] = ["https://", "http://", "file://"];

pub fn link_at<T>(term: &Term<T>, point: Point) -> Option<(Point, Point, String)> {
    let grid = term.grid();
    let lines = term.line_search_left(point).line.0..=term.line_search_right(point).line.0;
    let cells = lines
        .flat_map(|line| {
            (0..term.columns()).map(move |column| Point::new(Line(line), Column(column)))
        })
        .filter(|&at| {
            !grid[at]
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        })
        .collect::<Vec<_>>();
    let here = cells.iter().rposition(|&at| at <= point)?;
    if let Some(link) = grid[cells[here]].hyperlink() {
        let same = |at: &&Point| {
            grid[**at]
                .hyperlink()
                .is_some_and(|other| other.uri() == link.uri())
        };
        return Some((
            *cells[..=here].iter().rev().take_while(same).last()?,
            *cells[here..].iter().take_while(same).last()?,
            link.uri().to_owned(),
        ));
    }
    let text = cells.iter().map(|&at| grid[at].c).collect::<Vec<_>>();
    url_around(&text, here)
        .map(|(start, end)| (cells[start], cells[end], text[start..=end].iter().collect()))
}

fn url_around(text: &[char], column: usize) -> Option<(usize, usize)> {
    let breaks = |c: char| c.is_whitespace() || "\"'<>`|│".contains(c);
    if breaks(*text.get(column)?) {
        return None;
    }
    let left = text[..column]
        .iter()
        .rposition(|&c| breaks(c))
        .map_or(0, |at| at + 1);
    let right = text[column..]
        .iter()
        .position(|&c| breaks(c))
        .map_or(text.len(), |at| column + at);
    let start = (left..=column).find(|&at| {
        SCHEMES.iter().any(|scheme| {
            text[at..right]
                .iter()
                .copied()
                .take(scheme.len())
                .eq(scheme.chars())
        })
    })?;
    let mut end = right - 1;
    while ".,;:!?)]}".contains(text[end]) {
        if text[end] == ')' && text[start..end].contains(&'(') {
            break;
        }
        end -= 1;
    }
    (column <= end).then_some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str, column: usize) -> Option<String> {
        let text = text.chars().collect::<Vec<_>>();
        url_around(&text, column).map(|(start, end)| text[start..=end].iter().collect())
    }

    #[test]
    fn urls_are_found_without_the_punctuation_around_them() {
        assert_eq!(
            found("see (https://example.com/a), ok", 12).as_deref(),
            Some("https://example.com/a")
        );
        assert_eq!(
            found("http://localhost:3000.", 3).as_deref(),
            Some("http://localhost:3000")
        );
        assert_eq!(found("see https://example.com", 1), None);
        assert_eq!(found("plain words", 2), None);
    }
}
