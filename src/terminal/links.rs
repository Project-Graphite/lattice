use alacritty_terminal::Term;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Point};

const SCHEMES: [&str; 3] = ["https://", "http://", "file://"];

pub fn link_at<T>(term: &Term<T>, point: Point) -> Option<(Point, Point, String)> {
    let row = &term.grid()[point.line];
    if let Some(link) = row[point.column].hyperlink() {
        let same = |column: usize| {
            row[Column(column)]
                .hyperlink()
                .is_some_and(|other| other.uri() == link.uri())
        };
        let start = (0..=point.column.0).rev().take_while(|&c| same(c)).last()?;
        let end = (point.column.0..term.columns())
            .take_while(|&c| same(c))
            .last()?;
        return Some((
            Point::new(point.line, Column(start)),
            Point::new(point.line, Column(end)),
            link.uri().to_owned(),
        ));
    }
    let text = (0..term.columns())
        .map(|column| row[Column(column)].c)
        .collect::<Vec<_>>();
    url_around(&text, point.column.0).map(|(start, end)| {
        (
            Point::new(point.line, Column(start)),
            Point::new(point.line, Column(end)),
            text[start..=end].iter().collect(),
        )
    })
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
