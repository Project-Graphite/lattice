use super::links::lines_above;
use super::{Launch, shell_name, text_of};
use crate::office::decoded;
use crate::wsl;
use alacritty_terminal::Term;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::Hyperlink;
use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::path::PathBuf;
use std::time::Duration;

pub const NAME: &str = "LATTICE_TAG";
const SCHEME: &str = "lattice:";

#[derive(Clone, Debug, PartialEq)]
pub struct Ended {
    pub code: i32,
    pub took: Option<Duration>,
    pub command: String,
}

struct Prompt {
    number: u32,
    folder: String,
    ended: Option<Ended>,
    adds_lines: bool,
}

#[derive(Default)]
pub struct Tags {
    tag: Option<String>,
    distro: Option<String>,
    newest: u32,
    ended: HashMap<u32, Ended>,
    folder: Option<PathBuf>,
    pub adds_lines: bool,
}

pub fn unique() -> String {
    format!("{SCHEME}{:016x}", RandomState::new().hash_one(0))
}

pub fn is_tag(link: &Hyperlink) -> bool {
    link.uri().starts_with(SCHEME)
}

fn read(fields: &str) -> Option<Prompt> {
    let mut fields = fields.split(';');
    Some(Prompt {
        number: fields.next()?.parse().ok()?,
        folder: decoded(fields.next()?),
        ended: {
            let [code, took, command] = [(); 3].map(|()| fields.next().unwrap_or_default());
            code.parse().ok().map(|code| Ended {
                code,
                took: took.parse().ok().map(Duration::from_millis),
                command: decoded(command),
            })
        },
        adds_lines: fields.next() == Some("lines"),
    })
}

impl Tags {
    pub fn new(launch: &Launch) -> Self {
        Self {
            tag: launch.env.get(NAME).cloned(),
            distro: launch
                .args
                .get(1)
                .filter(|_| shell_name(&launch.program).as_deref() == Some("wsl"))
                .cloned(),
            ..Self::default()
        }
    }

    pub fn folder(&self) -> Option<&PathBuf> {
        self.folder.as_ref()
    }

    pub fn ended(&self, number: u32) -> Option<&Ended> {
        self.ended.get(&number)
    }

    pub fn recent(&self, most: usize) -> Vec<u32> {
        let mut known = self.ended.keys().copied().collect::<Vec<_>>();
        known.sort_unstable();
        known.split_off(known.len().saturating_sub(most))
    }

    pub fn last(&self) -> Option<u32> {
        self.ended.keys().max().copied()
    }

    fn at<T, R>(&self, term: &Term<T>, line: Line, look: impl Fn(&str) -> Option<R>) -> Option<R> {
        let tag = self.tag.as_deref()?;
        let row = &term.grid()[line];
        (0..term.columns())
            .filter_map(|column| row[Column(column)].hyperlink())
            .find_map(|link| look(link.uri().strip_prefix(tag)?))
    }

    pub fn is_tagged<T>(&self, term: &Term<T>, line: Line) -> bool {
        self.at(term, line, |_| Some(())).is_some()
    }

    pub fn number<T>(&self, term: &Term<T>, line: Line) -> Option<u32> {
        self.at(term, line, |rest| {
            rest.strip_prefix(';')?.split(';').next()?.parse().ok()
        })
    }

    fn prompt<T>(&self, term: &Term<T>, line: Line) -> Option<Prompt> {
        self.at(term, line, |rest| read(rest.strip_prefix(';')?))
    }

    fn outside(&self, folder: &str) -> PathBuf {
        match &self.distro {
            Some(distro) => wsl::unc(distro, folder),
            None => PathBuf::from(folder).components().collect(),
        }
    }

    pub fn notice<T>(&mut self, term: &Term<T>) {
        if self.tag.is_none() {
            return;
        }
        let known = self.newest;
        let mut above = None;
        for line in (term.topmost_line().0..=term.bottommost_line().0).rev() {
            if line < 0 && above.is_none_or(|number| number <= known + 1) {
                break;
            }
            let Some(prompt) = self.prompt(term, Line(line)) else {
                continue;
            };
            if above.is_none() {
                self.newest = prompt.number;
                self.folder = Some(self.outside(&prompt.folder));
                self.adds_lines = prompt.adds_lines;
            }
            above = Some(prompt.number);
            if let Some(ended) = prompt.ended {
                self.ended.insert(prompt.number - 1, ended);
            }
            if prompt.number <= known {
                break;
            }
        }
    }

    pub fn folder_above<T>(&self, term: &Term<T>, line: Line) -> Option<PathBuf> {
        lines_above(term, line)
            .find_map(|line| self.prompt(term, line))
            .map(|prompt| self.outside(&prompt.folder))
    }

    pub fn shown<T>(&self, term: &Term<T>) -> Vec<(usize, u32)> {
        if self.newest == 0 {
            return Vec::new();
        }
        let first = -(term.grid().display_offset() as i32);
        let mut above = (first > term.topmost_line().0)
            .then(|| self.number(term, Line(first - 1)))
            .flatten();
        (0..term.screen_lines())
            .filter_map(|row| {
                let number = self.number(term, Line(first + row as i32));
                let starts = number.filter(|_| number != above);
                above = number;
                starts
                    .filter(|number| self.ended.contains_key(number))
                    .map(|number| (row, number))
            })
            .collect()
    }

    pub fn starts<T>(&self, term: &Term<T>, line: Line) -> bool {
        self.number(term, line).is_some_and(|number| {
            (self.ended.contains_key(&number) || number == self.newest)
                && (line == term.topmost_line() || self.number(term, line - 1_i32) != Some(number))
        })
    }

    fn lines<T>(&self, term: &Term<T>, number: u32) -> Option<(i32, i32, i32)> {
        let end = term.bottommost_line().0 + 1;
        let at = |line: &i32| self.number(term, Line(*line));
        let prompt = (term.topmost_line().0..end).find(|line| at(line) == Some(number))?;
        let next = (prompt..end)
            .find(|line| at(line).is_some_and(|other| other > number))
            .unwrap_or(end);
        let typed = (prompt..next).rfind(|&line| {
            let end = Point::new(Line(line + 1), Column(0));
            let mut cells = self.cells(term, Line(line), end);
            at(&line).is_some() || cells.any(|at| term.grid()[at].c != ' ')
        })?;
        Some((prompt, typed, next))
    }

    pub fn latest<T>(&self, term: &Term<T>) -> Option<u32> {
        let at = term.grid().cursor.point.line.0;
        let typed = self.lines(term, self.newest).map(|(_, typed, _)| typed);
        let running = self.newest > 0 && typed.is_none_or(|typed| at > typed);
        running.then_some(self.newest).or_else(|| self.last())
    }

    pub fn folder_of<T>(&self, term: &Term<T>, number: u32) -> Option<PathBuf> {
        self.folder_above(term, Line(self.lines(term, number)?.0))
    }

    pub fn output<T>(&self, term: &Term<T>, number: u32) -> Option<String> {
        self.output_end(term, number, i32::MAX)
    }

    pub fn output_end<T>(&self, term: &Term<T>, number: u32, rows: i32) -> Option<String> {
        let (_, typed, next) = self.lines(term, number)?;
        let from = (typed + 1).max(next.saturating_sub(rows));
        let text = (typed + 1 < next).then(|| text_of(term, Line(from), Line(next - 1)));
        Some(text.unwrap_or_default().trim_end().to_owned())
    }

    fn cells<T>(&self, term: &Term<T>, from: Line, until: Point) -> impl Iterator<Item = Point> {
        let last = term.columns() - 1;
        (from.0..=until.line.0)
            .flat_map(move |line| {
                (0..=last).map(move |column| Point::new(Line(line), Column(column)))
            })
            .filter(move |at| {
                let link = (*at < until).then(|| term.grid()[*at].hyperlink());
                link.flatten()
                    .is_some_and(|link| Some(link.uri()) == self.tag.as_deref())
            })
    }

    pub fn draft<T>(&self, term: &Term<T>) -> Option<Point> {
        let (prompt, ..) = self
            .lines(term, self.newest)
            .filter(|_| self.is_tagged(term, term.grid().cursor.point.line))?;
        let end = Point::new(term.bottommost_line() + 1_i32, Column(0));
        self.cells(term, Line(prompt), end).next()
    }

    fn typed<T>(&self, term: &Term<T>, from: Line, until: Point) -> Option<String> {
        let mut cells = self.cells(term, from, until);
        let first = cells.next()?;
        let text = term.bounds_to_string(first, cells.last().unwrap_or(first));
        Some(text.trim().to_owned()).filter(|text| !text.is_empty())
    }

    pub fn is_waiting<T>(&self, term: &Term<T>) -> bool {
        let cursor = term.grid().cursor.point;
        self.is_tagged(term, cursor.line)
            && self
                .lines(term, self.newest)
                .is_some_and(|(prompt, ..)| self.typed(term, Line(prompt), cursor).is_none())
    }

    pub fn command<T>(&self, term: &Term<T>, number: u32) -> Option<String> {
        if let Some(ended) = self.ended.get(&number)
            && !ended.command.is_empty()
        {
            return Some(ended.command.clone());
        }
        let (_, typed, _) = self.lines(term, number)?;
        let from = term
            .line_search_left(Point::new(Line(typed), Column(0)))
            .line;
        self.number(term, from)?;
        self.typed(term, from, Point::new(Line(typed + 1), Column(0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use crate::terminal::{Terminal, links};
    use gpui_kit::{Entity, TestAppContext};
    use std::prelude::v1::test;

    fn prompt(number: u32, folder: &str, ended: &str) -> String {
        format!("\x1b]8;;lattice:1;{number};{folder};{ended}\x07{folder}>\x1b]8;;lattice:1\x07")
    }

    fn ran(command: &str, printed: &str) -> String {
        format!("{command}\x1b]8;;\x07\r\n{printed}")
    }

    fn shown(printed: &[String], cx: &mut TestAppContext) -> Entity<Terminal> {
        let terminal = cx.update(|cx| Terminal::replay((60, 6), &Settings::default(), cx));
        terminal.update(cx, |terminal, _| {
            terminal.tags.tag = Some("lattice:1".to_owned());
        });
        feed(&terminal, &printed.concat(), cx);
        terminal
    }

    fn feed(terminal: &Entity<Terminal>, printed: &str, cx: &mut TestAppContext) {
        terminal.update(cx, |terminal, cx| {
            terminal.feed(printed.as_bytes(), cx);
            terminal.tags.notice(&terminal.term.lock());
        });
    }

    #[gpui_kit::test]
    fn a_command_is_known_by_what_the_next_prompt_says(cx: &mut TestAppContext) {
        let terminal = shown(
            &[
                prompt(1, "/one", ";;"),
                ran("cargo test", "first\r\nsecond\r\n"),
                prompt(2, "/one", "101;2300;cargo%20test"),
                ran("", ""),
                prompt(3, "/one", ";;"),
                ran("cd /two", ""),
                prompt(4, "/two", "0;5;"),
            ],
            cx,
        );
        terminal.read_with(cx, |terminal, _| {
            let (tags, term) = (&terminal.tags, terminal.term.lock());
            assert_eq!(
                tags.ended(1),
                Some(&Ended {
                    code: 101,
                    took: Some(Duration::from_millis(2300)),
                    command: "cargo test".to_owned(),
                })
            );
            assert_eq!(tags.ended(2), None);
            assert_eq!(tags.last(), Some(3));
            assert_eq!(tags.output(&term, 1).as_deref(), Some("first\nsecond"));
            assert_eq!(tags.output(&term, 3).as_deref(), Some(""));
            assert_eq!(tags.command(&term, 1).as_deref(), Some("cargo test"));
            assert_eq!(tags.command(&term, 3).as_deref(), Some("cd /two"));
            assert_eq!(tags.shown(&term), [(0, 1), (4, 3)]);
            assert_eq!(tags.folder(), Some(&PathBuf::from("/two")));
            assert_eq!(
                tags.folder_above(&term, Line(2)),
                Some(PathBuf::from("/one"))
            );
        });
    }

    #[gpui_kit::test]
    fn what_was_printed_is_told_with_the_last_command(cx: &mut TestAppContext) {
        let printed = [
            prompt(1, "/one", ";;"),
            ran("oil hinge", "No oil left\r\n"),
            prompt(2, "/one", "3;900;oil%20hinge"),
        ];
        let terminal = shown(&printed, cx);
        let so_far = |cx: &mut TestAppContext| terminal.read_with(cx, |one, _| one.so_far());
        assert_eq!(
            so_far(cx),
            "Last command, ended with code 3: oil hinge\n\n/one>oil hinge\nNo oil left\n/one>"
        );
        feed(&terminal, &ran("", &"éé line\r\n".repeat(9_000)), cx);
        let so_far = so_far(cx);
        assert!(
            so_far.len() < 9_000 && so_far.ends_with("line"),
            "{}",
            so_far.len()
        );
    }

    #[gpui_kit::test]
    fn what_is_typed_but_not_sent_is_not_told(cx: &mut TestAppContext) {
        let printed = [
            prompt(1, "/one", ";;"),
            ran("ls", "gate\r\n"),
            prompt(2, "/one", "0;5;ls"),
        ];
        let terminal = shown(&printed, cx);
        let told = |cx: &mut TestAppContext| {
            terminal.read_with(cx, |terminal, _| {
                [Some(terminal.so_far()), terminal.what_ran(9, 80)]
            })
        };
        let before = told(cx);
        feed(&terminal, &format!("rm {}", "gate ".repeat(20)), cx);
        assert_eq!(told(cx), before);
        feed(&terminal, &ran("", "gone"), cx);
        let after = told(cx).map(Option::unwrap);
        assert!(
            after
                .iter()
                .all(|told| told.contains("rm gate") && told.ends_with("gone"))
        );
    }

    #[gpui_kit::test]
    fn what_ran_is_told_with_how_it_went(cx: &mut TestAppContext) {
        let terminal = shown(
            &[
                prompt(1, "/one", ";;"),
                ran("ls", ""),
                prompt(2, "/one", "0;5;ls"),
                ran("cargo test", "first\r\nsecond\r\n"),
                prompt(3, "/one", "101;2300;cargo%20test"),
            ],
            cx,
        );
        let told = |most, lines, cx: &TestAppContext| {
            terminal.read_with(cx, |terminal, _| terminal.what_ran(most, lines).unwrap())
        };
        let failed = "$ cargo test\nFailed with code 101 after 2s\n";
        assert_eq!(told(1, 1, cx), format!("{failed}second"));
        assert_eq!(
            told(9, 80, cx),
            format!("$ ls\nFinished\n\n\n{failed}first\nsecond")
        );
        feed(&terminal, &ran("npm start", "ready"), cx);
        assert_eq!(
            told(1, 80, cx),
            format!("{failed}first\nsecond\n\n$ npm start\nStill running\nready")
        );
    }

    #[gpui_kit::test]
    fn what_was_printed_over_a_cleared_draft_is_told(cx: &mut TestAppContext) {
        let cleared = "\x1b[2;1H     \x1b[1;6H";
        let printed = [prompt(1, "/one", ";;"), cleared.to_owned(), ran("ls", "")];
        let terminal = shown(&printed, cx);
        let told = |cx: &TestAppContext| {
            terminal.read_with(cx, |terminal, _| terminal.what_ran(1, 80).unwrap())
        };
        assert_eq!(told(cx), "$ ls\nStill running\n");
        feed(&terminal, "fig\r\n", cx);
        feed(&terminal, &prompt(2, "/one", "0;5;ls"), cx);
        assert_eq!(told(cx), "$ ls\nFinished\nfig");
        feed(&terminal, &ran("", ""), cx);
        feed(&terminal, &prompt(3, "/one\r\n", ";;"), cx);
        assert_eq!(told(cx), "$ ls\nFinished\nfig");
    }

    #[gpui_kit::test]
    fn commands_that_scrolled_away_at_once_are_still_known(cx: &mut TestAppContext) {
        let lines = "line\r\n".repeat(40);
        let printed = (1..=5).flat_map(|number| {
            let ended = if number == 1 { ";;" } else { "7;1;" };
            [prompt(number, "/one", ended), ran("run", &lines)]
        });
        let terminal = shown(&printed.collect::<Vec<_>>(), cx);
        feed(&terminal, &prompt(6, "/one", "0;1;"), cx);
        terminal.update(cx, |terminal, cx| {
            let codes = (1..=6).map(|number| terminal.tags.ended(number).map(|ended| ended.code));
            assert_eq!(
                codes.collect::<Vec<_>>(),
                [Some(7), Some(7), Some(7), Some(7), Some(0), None]
            );
            for wanted in [5, 4, 3] {
                terminal.go_to_command(true, cx);
                assert_eq!(terminal.tags.shown(&terminal.term.lock()), [(0, wanted)]);
            }
            terminal.go_to_command(false, cx);
            assert_eq!(terminal.tags.shown(&terminal.term.lock()), [(0, 4)]);
        });
    }

    #[gpui_kit::test]
    fn a_shell_waits_only_at_an_empty_prompt(cx: &mut TestAppContext) {
        let terminal = shown(&[prompt(1, "/one", ";;")], cx);
        for (printed, waits) in [
            ("", true),
            ("sleep", false),
            ("\x1b]8;;\x07\r\n", false),
            ("still going", false),
            ("\r\n", false),
            (&prompt(2, "/one", "0;900;sleep"), true),
        ] {
            feed(&terminal, printed, cx);
            terminal.read_with(cx, |terminal, _| {
                let term = terminal.term.lock();
                assert_eq!(terminal.tags.is_waiting(&term), waits, "{printed:?}");
            });
        }
    }

    #[gpui_kit::test]
    fn a_program_cannot_mark_commands_and_tags_are_not_links(cx: &mut TestAppContext) {
        let forged = prompt(9, "/elsewhere", "0;1;rm").replace("lattice:1", "lattice:2");
        let terminal = shown(
            &[
                prompt(1, "/one", ";;"),
                ran("curl http://localhost:1", ""),
                forged,
            ],
            cx,
        );
        terminal.read_with(cx, |terminal, _| {
            let term = terminal.term.lock();
            assert_eq!(terminal.tags.last(), None);
            assert_eq!(terminal.tags.folder(), Some(&PathBuf::from("/one")));
            let link = |column| links::link_at(&term, Point::new(Line(0), Column(column)));
            assert_eq!(link(1), None);
            assert_eq!(link(12).unwrap().2, "http://localhost:1");
        });
    }
}
