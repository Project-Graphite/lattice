use super::Terminal;
use crate::theme::ink;
use crate::ui::tool;
use alacritty_terminal::Term;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Direction, Line, Point as GridPoint};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::{Sizable, h_flex};
use gpui_kit::*;
use std::time::Duration;

const MOST: usize = 10_000;
const COMMANDS_KEPT: usize = 200;
const SETTLES: Duration = Duration::from_millis(200);

actions!(terminal, [Find, PreviousCommand, NextCommand]);

pub fn palette_commands() -> Vec<(IconName, &'static str, Box<dyn Action>)> {
    vec![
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
    ]
}

pub(super) struct Finder {
    query: Entity<InputState>,
    matches: Vec<Match>,
    at: usize,
    history: usize,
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
    pub(super) fn in_full_screen(&self) -> bool {
        self.mode().contains(TermMode::ALT_SCREEN)
    }

    pub(super) fn note_command(&mut self) {
        let term = self.term.lock();
        let cursor = term.grid().cursor.point;
        if cursor.column.0 == 0 {
            return;
        }
        let from = term.line_search_left(cursor);
        let until = GridPoint::new(cursor.line, cursor.column - 1);
        let written = term.bounds_to_string(from, until).trim_end().to_owned();
        drop(term);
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
                matches: Vec::new(),
                at: 0,
                history: 0,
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

    pub fn forget_find(&mut self) {
        self.finder = None;
    }

    fn find_again(&mut self, cx: &mut Context<Self>) {
        let Some(finder) = &mut self.finder else {
            return;
        };
        let query = finder.query.read(cx).value();
        let term = self.term.lock();
        let from = GridPoint::new(term.topmost_line(), Column(0));
        let until = GridPoint::new(term.bottommost_line(), term.last_column());
        finder.matches = if query.is_empty() {
            Vec::new()
        } else {
            RegexSearch::new(&regex::escape(&query)).map_or_else(
                |_| Vec::new(),
                |mut wanted| {
                    RegexIter::new(from, until, Direction::Right, &term, &mut wanted)
                        .take(MOST)
                        .collect()
                },
            )
        };
        finder.history = term.history_size();
        finder.at = finder.at.min(finder.matches.len().saturating_sub(1));
        finder.again = None;
        cx.notify();
    }

    pub(super) fn find_in_new_output(&mut self, cx: &mut Context<Self>) {
        if let Some(finder) = &mut self.finder
            && finder.again.is_none()
        {
            finder.again = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SETTLES).await;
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
                .child(
                    div()
                        .min_w(px(76.))
                        .px_1()
                        .text_color(ink.muted)
                        .child(match count {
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
            let view = Terminal::replay((60, 20), 13., cx);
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
