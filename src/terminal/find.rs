use super::{Terminal, links, shell_name};
use crate::theme::ink;
use crate::ui::tool;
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
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::{Selectable, Sizable, h_flex};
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
                "Go to the command above",
                Box::new(PreviousCommand),
            ),
            (
                IconName::ArrowDown,
                "Go to the command below",
                Box::new(NextCommand),
            ),
            (
                IconName::Copy,
                "Select everything in the terminal",
                Box::new(SelectAll),
            ),
            (IconName::Eraser, "Clear the terminal", Box::new(Clear)),
            (
                IconName::TriangleAlert,
                "Show the problems in the output",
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
        let printed = self.last_lines(usize::MAX);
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
            self.term.lock().scroll_to_point(*found.start());
        }
        cx.notify();
    }

    pub(super) fn find_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let finder = self.finder.as_ref()?;
        let count = finder.matches.len();
        let switches: [(_, _, _, Flag); 3] = [
            (
                "terminal-case",
                IconName::CaseSensitive,
                "Match case",
                |with| &mut with.case,
            ),
            ("terminal-word", IconName::WholeWord, "Whole word", |with| {
                &mut with.word
            }),
            (
                "terminal-regex",
                IconName::Regex,
                "Regular expression",
                |with| &mut with.regex,
            ),
        ];
        Some(
            h_flex()
                .absolute()
                .top_2()
                .right_4()
                .p_1()
                .gap_1()
                .rounded(px(8.))
                .border_1()
                .border_color(ink.outline_strong)
                .bg(ink.surface)
                .shadow_md()
                .text_size(px(12.))
                .on_action(cx.listener(|this, _: &Escape, window, cx| this.close_find(window, cx)))
                .child(div().w(px(200.)).child(Input::new(&finder.query).xsmall()))
                .children(switches.map(|(id, glyph, tip, flag)| {
                    let on = *flag(&mut finder.with.clone());
                    tool(id, glyph, tip).selected(on).on_click(cx.listener(
                        move |this, _, _, cx| {
                            if let Some(finder) = &mut this.finder {
                                let flag = flag(&mut finder.with);
                                *flag = !*flag;
                            }
                            this.find_again(cx);
                            this.go_to_lowest(cx);
                        },
                    ))
                }))
                .child(
                    div()
                        .min_w(px(76.))
                        .px_1()
                        .text_color(ink.muted)
                        .child(match count {
                            0 if !finder.valid => "Not valid".to_owned(),
                            0 => "No matches".to_owned(),
                            MOST => format!("{} of {count}+", finder.at + 1),
                            _ => format!("{} of {count}", finder.at + 1),
                        }),
                )
                .child(
                    tool("older-match", IconName::ArrowUp, "Match above (Enter)")
                        .on_click(cx.listener(|this, _, _, cx| this.step(true, cx))),
                )
                .child(
                    tool(
                        "newer-match",
                        IconName::ArrowDown,
                        "Match below (Shift+Enter)",
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.step(false, cx))),
                )
                .child(
                    tool("close-find", IconName::Close, "Close")
                        .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
                ),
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
}
