use super::tags::is_tag;
use crate::{files, wsl};
use alacritty_terminal::Term;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::Flags;
use regex::Regex;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const SCHEMES: [&str; 3] = ["https://", "http://", "file://"];
const PROMPT_LOOKED_FOR: usize = 2_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Name {
    start: usize,
    end: usize,
    path: String,
    position: Option<(u32, u32)>,
}

#[derive(Clone, PartialEq)]
pub struct Names {
    cells: Vec<Point>,
    names: Vec<Name>,
    folders: Vec<PathBuf>,
}

pub type FileLink = (Point, Point, PathBuf, Option<(u32, u32)>);

pub fn is_out_of_reach(path: &Path) -> bool {
    path.is_absolute() && (!wsl::is_on_this_pc(path) || wsl::asleep(path))
}

impl Names {
    pub fn file(&self) -> Option<FileLink> {
        self.names.iter().find_map(|name| {
            let written = PathBuf::from(&name.path);
            let path = if is_out_of_reach(&written) {
                written
            } else {
                let is_word = name.path.contains(char::is_alphanumeric);
                self.folders
                    .iter()
                    .flat_map(|folder| files::places(&name.path, Some(folder)))
                    .find(|path| path.is_file() || is_word && path.is_dir())?
            };
            Some((
                self.cells[name.start],
                self.cells[name.end],
                path,
                name.position,
            ))
        })
    }
}

pub fn names_at<T>(term: &Term<T>, point: Point, cwd: Option<&Path>) -> Option<Names> {
    let (cells, here) = cells_around(term, point)?;
    let text = cells
        .iter()
        .map(|&at| term.grid()[at].c)
        .collect::<Vec<_>>();
    let names = names_around(&text, here);
    (!names.is_empty()).then(|| Names {
        cells,
        names,
        folders: lines_above(term, point.line)
            .find_map(|line| {
                let row = &term.grid()[line];
                let text = (0..term.columns())
                    .map(|column| row[Column(column)].c)
                    .collect::<String>();
                prompt(&text)
            })
            .into_iter()
            .chain(cwd.map(Path::to_owned))
            .chain([PathBuf::new()])
            .collect(),
    })
}

pub fn prompt(text: &str) -> Option<PathBuf> {
    static PROMPT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:\([^)]+\) )?(?:PS )?((?:[A-Za-z]:|\\\\|/)\\?[^<>|]*)>").unwrap()
    });
    Some(PathBuf::from(PROMPT.captures(text)?.get(1)?.as_str()))
}

pub fn lines_above<T>(term: &Term<T>, line: Line) -> impl Iterator<Item = Line> {
    (term.topmost_line().0..=line.0)
        .rev()
        .take(PROMPT_LOOKED_FOR)
        .map(Line)
}

fn word(text: &[char], here: usize) -> Option<Range<usize>> {
    let breaks = |c: &char| c.is_whitespace() || "\0\"'<>`|│".contains(*c);
    if breaks(text.get(here)?) {
        return None;
    }
    let left = text[..here].iter().rposition(breaks);
    let right = text[here..].iter().position(breaks);
    Some(left.map_or(0, |at| at + 1)..right.map_or(text.len(), |at| here + at))
}

fn names_around(text: &[char], here: usize) -> Vec<Name> {
    static PLACED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(.+?)(?::(\d+)(?::(\d+))?|\((\d+)(?:,(\d+))?\))").unwrap());
    static PYTHON: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^, line (\d+)").unwrap());
    let number = |found: regex::Match| found.as_str().parse::<u32>().ok();
    let mut names = Vec::new();
    let quoted = text[..here]
        .iter()
        .rposition(|&c| c == '"')
        .zip(text[here..].iter().position(|&c| c == '"'));
    if let Some((open, close)) = quoted.filter(|&(open, close)| open + 1 < here + close) {
        let close = here + close;
        let after = text[close + 1..].iter().take(16).collect::<String>();
        names.push(Name {
            start: open + 1,
            end: close - 1,
            path: text[open + 1..close].iter().collect(),
            position: PYTHON
                .captures(&after)
                .and_then(|found| Some((number(found.get(1)?)?, 1))),
        });
    }
    let Some(word) = word(text, here) else {
        return names;
    };
    let start = (word.start..here)
        .find(|&at| !"([{".contains(text[at]))
        .unwrap_or(here);
    let word = text[start..word.end].iter().collect::<String>();
    let mut add = |path: &str, length: usize, position| {
        let whole = Name {
            start,
            end: start + length - 1,
            path: path.to_owned(),
            position,
        };
        if let Some(inside) = path.strip_prefix("a/").or(path.strip_prefix("b/")) {
            names.extend([
                whole.clone(),
                Name {
                    path: inside.to_owned(),
                    ..whole
                },
            ]);
        } else {
            names.push(whole);
        }
    };
    if let Some(found) = PLACED.captures(&word) {
        let group = |at: usize, other: usize| found.get(at).or(found.get(other)).and_then(number);
        if let Some(line) = group(2, 4) {
            add(
                &found[1],
                found[0].chars().count(),
                Some((line.max(1), group(3, 5).unwrap_or(1).max(1))),
            );
        }
    }
    let plain = word.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}']);
    if !plain.is_empty() {
        add(plain, plain.chars().count(), None);
    }
    names
}

fn cells_around<T>(term: &Term<T>, point: Point) -> Option<(Vec<Point>, usize)> {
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
    Some((cells, here))
}

pub fn link_at<T>(term: &Term<T>, point: Point) -> Option<(Point, Point, String)> {
    let grid = term.grid();
    let (cells, here) = cells_around(term, point)?;
    if let Some(link) = grid[cells[here]].hyperlink().filter(|link| !is_tag(link)) {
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
    let word = word(text, column)?;
    let start = (word.start..=column).find(|&at| {
        SCHEMES.iter().any(|scheme| {
            text[at..word.end]
                .iter()
                .copied()
                .take(scheme.len())
                .eq(scheme.chars())
        })
    })?;
    let mut end = word.end - 1;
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
    fn files_are_read_the_way_tools_write_them() {
        let read = |text: &str, wanted: &str| {
            let text = text.chars().collect::<Vec<_>>();
            let at = text.iter().position(|&c| c == '^').unwrap();
            let text = text.into_iter().filter(|&c| c != '^').collect::<Vec<_>>();
            let first = names_around(&text, at)
                .into_iter()
                .map(|name| {
                    let shown = text[name.start..=name.end].iter().collect::<String>();
                    (name.path, name.position, shown)
                })
                .find(|(path, ..)| path == wanted);
            let (_, position, shown) = first.unwrap_or_else(|| panic!("{wanted} is not found"));
            (position, shown)
        };
        for (text, path, position, shown) in [
            (
                "  --> src/ma^in.rs:12:4",
                "src/main.rs",
                Some((12, 4)),
                "src/main.rs:12:4",
            ),
            (
                "src/^a.ts(3,7): error TS1",
                "src/a.ts",
                Some((3, 7)),
                "src/a.ts(3,7)",
            ),
            (
                r"at f (C:\w\^b.js:10:5)",
                r"C:\w\b.js",
                Some((10, 5)),
                r"C:\w\b.js:10:5",
            ),
            (
                "src/li^b.rs:8:    let a",
                "src/lib.rs",
                Some((8, 1)),
                "src/lib.rs:8",
            ),
            ("see (Cargo.^toml).", "Cargo.toml", None, "Cargo.toml"),
            ("+++ b/src/^x.rs", "src/x.rs", None, "b/src/x.rs"),
            (
                "report(20^24).txt",
                "report(2024).txt",
                None,
                "report(2024).txt",
            ),
            (
                r#"  File "C:\my w^ork\t.py", line 9, in f"#,
                r"C:\my work\t.py",
                Some((9, 1)),
                r"C:\my work\t.py",
            ),
        ] {
            assert_eq!(read(text, path), (position, shown.to_owned()), "{text}");
        }
        assert_eq!(names_around(&['a', ' ', 'b'], 1), []);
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
