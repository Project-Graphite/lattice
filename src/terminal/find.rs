use super::{Terminal, links, shell_name};
use crate::ui::find_box::{CLEAR, FindBox, Placed, does, tally};
use crate::wsl;
use alacritty_terminal::Term;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Direction, Line, Point as GridPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};
use alacritty_terminal::vte::ansi::{ClearMode, Handler};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const MOST: usize = 10_000;
const COMMANDS_KEPT: usize = 200;
const SETTLES: Duration = Duration::from_millis(200);
const RESTS: u32 = 10;

actions!(
    terminal,
    [
        Find,
        PreviousCommand,
        NextCommand,
        CopyOutput,
        RunAgain,
        ShowProblems,
        SelectAll,
        Clear
    ]
);

type Flag = fn(&mut With) -> &mut bool;

#[derive(Clone, Copy, Default)]
struct With {
    case: bool,
    word: bool,
    regex: bool,
}

impl With {
    fn pattern(self, query: &str) -> String {
        let plain = if self.regex {
            query.to_owned()
        } else {
            regex::escape(query)
        };
        let case = if self.case { "(?-i)" } else { "" };
        if self.word {
            format!(r"{case}(?-u:\b)(?:{plain})(?-u:\b)")
        } else {
            format!("{case}{plain}")
        }
    }
}

pub(super) struct Finder {
    query: Entity<InputState>,
    with: With,
    valid: bool,
    matches: VecDeque<Match>,
    at: usize,
    placed: Placed,
    is_unseen: bool,
    below: Pixels,
    history: usize,
    took: Duration,
    again: Option<Task<()>>,
    _typed: Subscription,
}

impl Finder {
    pub fn shown(&self, history: usize, lines: std::ops::Range<i32>) -> Vec<(bool, Match)> {
        let moved = history as i32 - self.history as i32;
        self.matches
            .iter()
            .enumerate()
            .map(|(at, found)| (at == self.at, shifted(found, moved)))
            .skip_while(|(_, found)| found.end().line.0 < lines.start)
            .take_while(|(_, found)| found.start().line.0 < lines.end)
            .collect()
    }
}

fn shifted(found: &Match, by: i32) -> Match {
    let up = |point: &GridPoint| GridPoint::new(point.line - by, point.column);
    up(found.start())..=up(found.end())
}

fn starts<T>(term: &Term<T>, line: Line) -> bool {
    line == term.topmost_line()
        || !term.grid()[line - 1_i32][term.last_column()]
            .flags
            .contains(Flags::WRAPLINE)
}

fn begins_with<T>(term: &Term<T>, line: Line, written: &str) -> bool {
    let from = GridPoint::new(line, Column(0));
    term.bounds_to_string(from, term.line_search_right(from))
        .starts_with(written)
}

impl Terminal {
    pub fn palette_commands(&self) -> Vec<(IconName, &'static str, Box<dyn Action>)> {
        let mut commands: Vec<(IconName, &str, Box<dyn Action>)> = vec![
            (IconName::Search, "Find in the terminal", Box::new(Find)),
            (
                IconName::ArrowUp,
                "Previous command",
                Box::new(PreviousCommand),
            ),
            (IconName::ArrowDown, "Next command", Box::new(NextCommand)),
            (
                IconName::Copy,
                "Select everything in the terminal",
                Box::new(SelectAll),
            ),
            (IconName::Eraser, "Clear the terminal", Box::new(Clear)),
            (
                IconName::TriangleAlert,
                "Show problems in terminal output",
                Box::new(ShowProblems),
            ),
        ];
        if self.tags.last().is_some() {
            commands.push((
                IconName::Copy,
                "Copy the output of the last command",
                Box::new(CopyOutput),
            ));
            commands.push((
                IconName::Play,
                "Run the last command again",
                Box::new(RunAgain),
            ));
        }
        commands
    }

    pub(super) fn in_full_screen(&self) -> bool {
        self.mode().contains(TermMode::ALT_SCREEN)
    }

    fn before_the_cursor(&self) -> Option<String> {
        let term = self.term.lock();
        let cursor = term.grid().cursor.point;
        if cursor.column.0 == 0 {
            return None;
        }
        let from = term.line_search_left(cursor);
        let until = GridPoint::new(cursor.line, cursor.column - 1);
        Some(term.bounds_to_string(from, until).trim_end().to_owned())
    }

    pub fn folder(&self) -> Option<PathBuf> {
        let term = self.term.lock();
        let reported = self.tags.is_tagged(&term, term.grid().cursor.point.line);
        drop(term);
        self.before_the_cursor()
            .filter(|_| !reported)
            .and_then(|written| links::prompt(&written))
            .or_else(|| self.tags.folder().or(self.folder.as_ref()).cloned())
            .filter(|folder| wsl::is_dir(folder))
    }

    pub fn so_far(&self) -> String {
        let term = self.term.lock();
        let last = self.tags.last();
        let last = last.filter(|last| self.tags.latest(&term) == Some(*last));
        let command = last.and_then(|last| {
            let code = self.tags.ended(last)?.code;
            let command = self.tags.command(&term, last)?;
            Some(format!("Last command, ended with code {code}: {command}\n"))
        });
        drop(term);
        let folder = self.folder();
        let folder = folder.map(|folder| format!("Folder: {}\n", self.seen(&folder)));
        let printed = self.printed(usize::MAX);
        let from = printed.ceil_char_boundary(printed.len().saturating_sub(8_000));
        [folder, command].into_iter().flatten().collect::<String>() + "\n" + &printed[from..]
    }

    pub(super) fn select_all(&mut self, cx: &mut Context<Self>) {
        let mut term = self.term.lock();
        let first = GridPoint::new(term.topmost_line(), Column(0));
        let last = (first.line.0..=term.bottommost_line().0)
            .rev()
            .map(Line)
            .find(|&line| !term.grid()[line].is_clear())
            .unwrap_or(first.line);
        let mut all = Selection::new(SelectionType::Simple, first, Side::Left);
        all.update(GridPoint::new(last, term.last_column()), Side::Right);
        term.selection = Some(all);
        drop(term);
        cx.notify();
    }

    pub(super) fn clear(&mut self, cx: &mut Context<Self>) {
        let redraws = self.exit_code.is_none()
            && !self.is_busy()
            && matches!(
                shell_name(&self.launch.program).as_deref(),
                Some("powershell" | "pwsh" | "bash" | "zsh" | "fish")
            );
        if let Some(kept) = &self.kept {
            kept.clear(redraws);
            if redraws {
                self.write(b"\x0c".as_slice());
            }
            return;
        }
        let mut term = self.term.lock();
        term.clear_screen(ClearMode::Saved);
        if redraws {
            term.grid_mut().reset_region(..);
        }
        term.selection = None;
        drop(term);
        if redraws {
            self.write(b"\x0c".as_slice());
        }
        cx.notify();
    }

    pub(super) fn note_command(&mut self) {
        let Some(written) = self.before_the_cursor() else {
            return;
        };
        self.folder = links::prompt(&written).or(self.folder.take());
        self.commands.retain(|known| *known != written);
        if !written.is_empty() {
            self.commands.push_back(written);
        }
        if self.commands.len() > COMMANDS_KEPT {
            self.commands.pop_front();
        }
    }

    pub(super) fn go_to_command(&mut self, older: bool, cx: &mut Context<Self>) {
        let mut term = self.term.lock();
        let offset = term.grid().display_offset() as i32;
        let is_command = |line: &i32| {
            if self.tags.is_tagged(&term, Line(*line)) {
                return self.tags.starts(&term, Line(*line));
            }
            starts(&term, Line(*line))
                && self
                    .commands
                    .iter()
                    .any(|command| begins_with(&term, Line(*line), command))
        };
        let found = if older {
            (term.topmost_line().0..-offset).rev().find(is_command)
        } else {
            (1 - offset..=term.bottommost_line().0).find(is_command)
        };
        let scroll = match found {
            Some(line) if line <= 0 => Scroll::Delta(-line - offset),
            None if older => return,
            _ => Scroll::Bottom,
        };
        term.scroll_display(scroll);
        drop(term);
        cx.notify();
    }

    pub(super) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self
            .selection()
            .filter(|text| !text.trim().is_empty() && !text.contains('\n'));
        if self.finder.is_none() {
            let query = cx.new(|cx| InputState::new(window, cx).placeholder("Find"));
            let typed = cx.subscribe_in(&query, window, |this, _, event, _, cx| match event {
                InputEvent::Change => {
                    this.find_again(cx);
                    this.go_to_lowest(cx);
                }
                InputEvent::PressEnter { shift, .. } => this.step(!shift, cx),
                _ => {}
            });
            self.finder = Some(Finder {
                query,
                with: With::default(),
                valid: true,
                matches: VecDeque::new(),
                at: 0,
                placed: Placed::default(),
                is_unseen: false,
                below: px(0.),
                history: 0,
                took: Duration::ZERO,
                again: None,
                _typed: typed,
            });
        }
        if let Some(finder) = &self.finder {
            finder.query.update(cx, |query, cx| {
                if let Some(selected) = selected {
                    query.set_value(selected, window, cx);
                }
                query.focus(window, cx);
            });
            window.dispatch_action(Box::new(gpui_kit::component::input::SelectAll), cx);
        }
        self.find_again(cx);
        self.go_to_lowest(cx);
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finder = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn settle_in(&mut self) {
        self.finder = None;
        self.problems = None;
    }

    pub(super) fn find_again(&mut self, cx: &mut Context<Self>) {
        let Some(finder) = &mut self.finder else {
            return;
        };
        let started = Instant::now();
        let query = finder.query.read(cx).value();
        let wanted = RegexSearch::new(&finder.with.pattern(&query));
        let term = self.term.lock();
        let from = GridPoint::new(term.topmost_line(), Column(0));
        let until = GridPoint::new(term.bottommost_line(), term.last_column());
        finder.valid = wanted.is_ok();
        finder.matches.clear();
        if let Ok(mut wanted) = wanted
            && !query.is_empty()
        {
            for found in RegexIter::new(from, until, Direction::Right, &term, &mut wanted) {
                if finder.matches.len() == MOST {
                    finder.matches.pop_front();
                }
                finder.matches.push_back(found);
            }
        }
        finder.history = term.history_size();
        finder.took = started.elapsed();
        finder.at = finder.at.min(finder.matches.len().saturating_sub(1));
        finder.again = None;
        cx.notify();
    }

    pub(super) fn find_in_new_output(&mut self, cx: &mut Context<Self>) {
        if let Some(finder) = &mut self.finder
            && finder.again.is_none()
        {
            let rest = SETTLES.max(finder.took * RESTS);
            finder.again = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(rest).await;
                this.update(cx, |this, cx| this.find_again(cx)).ok();
            }));
        }
    }

    fn go_to_lowest(&mut self, cx: &mut Context<Self>) {
        if let Some(finder) = &self.finder {
            let term = self.term.lock();
            let below = term.screen_lines() as i32 - term.grid().display_offset() as i32;
            let at = finder
                .matches
                .iter()
                .rposition(|found| found.start().line.0 < below)
                .unwrap_or(0);
            drop(term);
            self.go_to_match(at, cx);
        }
    }

    fn step(&mut self, older: bool, cx: &mut Context<Self>) {
        self.find_again(cx);
        if let Some(finder) = &self.finder
            && !finder.matches.is_empty()
        {
            let count = finder.matches.len();
            let by = if older { count - 1 } else { 1 };
            self.go_to_match((finder.at + by) % count, cx);
        }
    }

    fn go_to_match(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some(finder) = &mut self.finder
            && let Some(found) = finder.matches.get(at)
        {
            finder.at = at;
            finder.is_unseen = true;
            self.term.lock().scroll_to_point(*found.start());
        }
        cx.notify();
    }

    fn come_clear(&mut self, cx: &mut Context<Self>) {
        let Some(finder) = &mut self.finder else {
            return;
        };
        finder.is_unseen = false;
        let mut over = finder.placed.get();
        over.origin.y -= finder.below;
        let mut term = self.term.lock();
        let offset = term.grid().display_offset() as i32;
        let cell = self.size.cell;
        let hidden = finder.matches.get(finder.at).and_then(|found| {
            let moved = shifted(found, term.history_size() as i32 - finder.history as i32);
            let (start, end) = (moved.start(), moved.end());
            let is_one_row = start.line == end.line;
            let from = if is_one_row { start.column.0 } else { 0 };
            let until = if is_one_row {
                end.column.0 + 1
            } else {
                self.size.columns
            };
            let place = |column: usize, line: i32| {
                self.bounds.origin
                    + point(
                        cell.width * column as f32,
                        cell.height * (line + offset) as f32,
                    )
            };
            let shown =
                Bounds::from_corners(place(from, start.line.0), place(until, end.line.0 + 1));
            shown.intersects(&over).then_some(shown)
        });
        let below = hidden.map_or(px(0.), |found| {
            let rows = ((over.bottom() - found.top()) / cell.height).ceil() as i32;
            let up = rows.min(term.history_size() as i32 - offset);
            term.scroll_display(Scroll::Delta(up));
            if up == rows {
                px(0.)
            } else {
                found.bottom() + cell.height * up as f32 + CLEAR - over.top()
            }
        });
        drop(term);
        if hidden.is_some() || below != finder.below {
            finder.below = below;
            cx.notify();
        }
    }

    pub(super) fn find_bar(&self, cx: &mut Context<Self>) -> Option<FindBox> {
        let finder = self.finder.as_ref()?;
        let told = if !finder.valid {
            "Invalid pattern".to_owned()
        } else if finder.query.read(cx).value().is_empty() {
            String::new()
        } else {
            tally(finder.at, finder.matches.len(), MOST)
        };
        let switches: [(_, _, Flag); 3] = [
            (IconName::CaseSensitive, "Match case", |with| &mut with.case),
            (IconName::WholeWord, "Whole word", |with| &mut with.word),
            (IconName::Regex, "Regular expression", |with| {
                &mut with.regex
            }),
        ];
        let (this, placed, is_unseen) = (cx.weak_entity(), finder.placed.clone(), finder.is_unseen);
        let shown = FindBox::new(&finder.query, does(cx, Self::close_find))
            .below(finder.below)
            .told(told, !finder.valid)
            .steps(
                ["Previous match. Enter", "Next match. Shift+Enter"],
                !finder.matches.is_empty(),
                does(cx, |this, _, cx| this.step(true, cx)),
                does(cx, |this, _, cx| this.step(false, cx)),
            )
            .placed(move |bounds, cx| {
                let has_moved = placed.replace(bounds) != bounds;
                if is_unseen || has_moved {
                    let this = this.clone();
                    cx.defer(move |cx| {
                        this.update(cx, Self::come_clear).ok();
                    });
                }
            });
        Some(
            switches
                .into_iter()
                .fold(shown, |shown, (glyph, tip, flag)| {
                    let on = *flag(&mut finder.with.clone());
                    shown.switch(
                        glyph,
                        tip,
                        on,
                        does(cx, move |this, _, cx| {
                            if let Some(finder) = &mut this.finder {
                                let flag = flag(&mut finder.with);
                                *flag = !*flag;
                            }
                            this.find_again(cx);
                            this.go_to_lowest(cx);
                        }),
                    )
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use gpui_kit::component::Root;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::prelude::v1::test;

    fn printed(cx: &mut TestAppContext) -> (Entity<Terminal>, VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(Default::default(), cx);
        });
        let mut terminal = None;
        let (_, window) = cx.add_window_view(|window, cx| {
            let view = Terminal::replay((60, 20), &Settings::default(), cx);
            terminal = Some(view.clone());
            Root::new(view, window, cx)
        });
        let terminal = terminal.unwrap();
        window.run_until_parked();
        terminal.update(window, |terminal, cx| {
            for part in 0..3 {
                terminal.feed(format!("C:\\made-up>run {part}\r\n").as_bytes(), cx);
                for line in 0..100 {
                    terminal.feed(format!("Line {line} of part {part}\r\n").as_bytes(), cx);
                }
            }
        });
        (terminal, window.clone())
    }

    fn search(terminal: &Entity<Terminal>, text: &str, window: &mut VisualTestContext) {
        terminal.update_in(window, |terminal, window, cx| {
            terminal.open_find(window, cx);
            let query = terminal.finder.as_ref().unwrap().query.clone();
            query.update(cx, |query, cx| query.set_value(text, window, cx));
            terminal.find_again(cx);
            terminal.go_to_lowest(cx);
        });
        window.run_until_parked();
    }

    fn found(terminal: &Entity<Terminal>, window: &VisualTestContext) -> (usize, usize, String) {
        terminal.read_with(window, |terminal, _| {
            let finder = terminal.finder.as_ref().unwrap();
            let term = terminal.term.lock();
            let line = finder.matches.get(finder.at).map(|found| {
                let start = GridPoint::new(found.start().line, Column(0));
                term.bounds_to_string(start, term.line_search_right(start))
            });
            (finder.at, finder.matches.len(), line.unwrap_or_default())
        })
    }

    #[gpui_kit::test]
    fn a_search_starts_at_the_newest_match_and_steps_up_through_older_ones(
        cx: &mut TestAppContext,
    ) {
        let (terminal, mut window) = printed(cx);
        search(&terminal, "line 42 of", &mut window);
        assert_eq!(
            found(&terminal, &window),
            (2, 3, "Line 42 of part 2".to_owned())
        );
        for (older, part) in [(true, 1), (true, 0), (true, 2), (false, 0)] {
            terminal.update(&mut window, |terminal, cx| terminal.step(older, cx));
            assert_eq!(
                found(&terminal, &window),
                (part, 3, format!("Line 42 of part {part}"))
            );
        }
        terminal.read_with(&window, |terminal, _| {
            assert!(terminal.term.lock().grid().display_offset() > 200);
        });
        search(&terminal, "LINE", &mut window);
        assert_eq!(found(&terminal, &window).1, 0);
        search(&terminal, "a.c", &mut window);
        assert_eq!(found(&terminal, &window).1, 0);
        window.simulate_keystrokes("escape");
        terminal.read_with(&window, |terminal, _| assert!(terminal.finder.is_none()));
    }

    #[gpui_kit::test]
    fn a_search_can_match_case_whole_words_and_patterns(cx: &mut TestAppContext) {
        let (terminal, mut window) = printed(cx);
        terminal.update(&mut window, |terminal, cx| {
            terminal.feed(b"one part, party, apart, Part 7\r\n", cx);
        });
        for (text, case, word, regex, wanted) in [
            ("part 1", false, false, false, 100),
            ("part 7", false, false, false, 1),
            ("part 7", true, false, false, 0),
            ("part", false, true, false, 302),
            ("part", true, true, false, 301),
            ("part", false, false, false, 304),
            (r"line \d of part [02]", false, false, true, 20),
            (r"(", false, false, true, 0),
        ] {
            search(&terminal, text, &mut window);
            terminal.update(&mut window, |terminal, cx| {
                terminal.finder.as_mut().unwrap().with = With { case, word, regex };
                terminal.find_again(cx);
                let finder = terminal.finder.as_ref().unwrap();
                assert_eq!(finder.matches.len(), wanted, "{text}");
                assert_eq!(finder.valid, text != "(");
            });
        }
    }

    #[gpui_kit::test]
    fn a_long_output_keeps_its_newest_matches(cx: &mut TestAppContext) {
        let (terminal, mut window) = printed(cx);
        terminal.update(&mut window, |terminal, cx| {
            terminal.feed("a a a a a a\r\n".repeat(MOST / 5).as_bytes(), cx);
            terminal.feed(b"the last a", cx);
        });
        search(&terminal, "a", &mut window);
        assert_eq!(
            found(&terminal, &window),
            (MOST - 1, MOST, "the last a".to_owned())
        );
    }

    #[gpui_kit::test]
    fn everything_printed_can_be_selected_and_cleared(cx: &mut TestAppContext) {
        let (terminal, mut window) = printed(cx);
        terminal.update(&mut window, |terminal, cx| {
            terminal.feed(b"\r\n\r\n", cx);
            terminal.select_all(cx);
            let all = terminal.selection().unwrap();
            assert!(all.starts_with("C:\\made-up>run 0\n") && all.ends_with("of part 2"));
            assert_eq!(all.lines().count(), 303);
            terminal.clear(cx);
            let term = terminal.term.lock();
            assert!(term.history_size() == 0 && term.selection.is_none());
        });
    }

    #[gpui_kit::test]
    fn the_folder_follows_the_prompt(cx: &mut TestAppContext) {
        let (terminal, mut window) = printed(cx);
        let folder = std::env::temp_dir();
        let prompt = format!("PS {}> ", folder.display());
        terminal.update(&mut window, |terminal, cx| {
            assert_eq!(terminal.folder(), None);
            terminal.feed(prompt.as_bytes(), cx);
            assert_eq!(terminal.folder().as_ref(), Some(&folder));
            terminal.feed(b"cargo build", cx);
            terminal.note_command();
            terminal.feed(b"\r\n  Compiling", cx);
            assert_eq!(terminal.folder().as_ref(), Some(&folder));
            terminal.feed(b"\r\nPS C:\\made-up> ", cx);
            assert_eq!(terminal.folder(), None);
        });
    }

    #[gpui_kit::test]
    fn marks_stay_on_their_text_while_new_output_arrives(cx: &mut TestAppContext) {
        let (terminal, mut window) = printed(cx);
        search(&terminal, "Line 99 of part 2", &mut window);
        terminal.update(&mut window, |terminal, cx| {
            terminal.feed(b"\r\n\r\n\r\n\r\n\r\n", cx);
            let term = terminal.term.lock();
            let finder = terminal.finder.as_ref().unwrap();
            let lines = -(term.history_size() as i32)..term.screen_lines() as i32;
            let shown = finder.shown(term.history_size(), lines);
            let text = term.bounds_to_string(*shown[0].1.start(), *shown[0].1.end());
            assert_eq!(text, "Line 99 of part 2");
        });
    }

    #[gpui_kit::test]
    fn commands_are_stepped_through_in_the_output(cx: &mut TestAppContext) {
        let (terminal, mut window) = printed(cx);
        let top = |terminal: &Terminal| {
            let term = terminal.term.lock();
            let start = GridPoint::new(Line(-(term.grid().display_offset() as i32)), Column(0));
            term.bounds_to_string(start, term.line_search_right(start))
        };
        terminal.update(&mut window, |terminal, cx| {
            terminal.feed(b"C:\\made-up>run", cx);
            terminal.note_command();
            for part in [2, 1, 0, 0] {
                terminal.go_to_command(true, cx);
                assert_eq!(top(terminal), format!("C:\\made-up>run {part}"));
            }
            for part in [1, 2] {
                terminal.go_to_command(false, cx);
                assert_eq!(top(terminal), format!("C:\\made-up>run {part}"));
            }
            terminal.go_to_command(false, cx);
            assert_eq!(terminal.term.lock().grid().display_offset(), 0);
        });
    }

    #[gpui_kit::test]
    fn a_match_behind_the_find_box_comes_out_from_under_it(cx: &mut TestAppContext) {
        let (terminal, mut window) = printed(cx);
        let width = window.update(|window, _| window.viewport_size().width);
        let cell = terminal.read_with(&window, |terminal, _| terminal.size.cell);
        let far = " ".repeat((width / cell.width) as usize - 20);
        terminal.update(&mut window, |terminal, cx| {
            terminal.feed(b"\x1b[H\x1b[2J\x1b[3J", cx);
            terminal.replay.as_mut().unwrap().columns = 400;
            terminal.feed(format!("{far}plum\r\n").as_bytes(), cx);
        });
        window.run_until_parked();
        let shown = |window: &VisualTestContext| {
            terminal.read_with(window, |terminal, _| {
                let finder = terminal.finder.as_ref().unwrap();
                let term = terminal.term.lock();
                let line = finder.matches[finder.at].start().line.0;
                let row = line + term.grid().display_offset() as i32;
                let top = terminal.bounds.top() + cell.height * row as f32;
                (top, top + cell.height, finder.placed.get())
            })
        };
        search(&terminal, "plum", &mut window);
        window.run_until_parked();
        let (_, bottom, over) = shown(&window);
        assert!(
            over.top() >= bottom,
            "{over:?} covers what ends at {bottom:?}"
        );
        terminal.update(&mut window, |terminal, cx| {
            terminal.feed(format!("\r\n{far}plum\r\n").repeat(100).as_bytes(), cx);
            terminal.find_again(cx);
        });
        for _ in 0..60 {
            terminal.update(&mut window, |terminal, cx| terminal.step(true, cx));
            window.run_until_parked();
            let (top, bottom, over) = shown(&window);
            assert!(
                top >= over.bottom() || bottom <= over.top(),
                "{top:?} {over:?}"
            );
        }
    }
}
