mod noted;
mod rest;
#[cfg(test)]
mod tests;
mod write;

use alacritty_terminal::Term;
use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::{Dimensions, Grid};
use alacritty_terminal::index::Line;
use alacritty_terminal::term::cell::Cell;
use alacritty_terminal::term::{Config, TermMode};
use alacritty_terminal::vte::ansi::Processor;
use noted::Noted;
use rest::Rest;
use std::borrow::Cow;
use std::time::Instant;

pub struct Screen<L: EventListener> {
    noted: Noted<L>,
    parser: Processor,
    rest: Rest,
}

impl<L: EventListener> Screen<L> {
    pub fn new(size: &impl Dimensions, config: Config, listener: L) -> Self {
        Self {
            noted: Noted::new(size, config, listener),
            parser: Processor::new(),
            rest: Rest::default(),
        }
    }

    #[cfg(test)]
    pub fn term(&self) -> &Term<L> {
        &self.noted.term
    }

    pub fn feed<'a>(&mut self, bytes: &'a [u8]) -> Cow<'a, [u8]> {
        let whole = self.rest.whole(bytes);
        self.parser.advance(&mut self.noted, &whole);
        whole
    }

    pub fn holds_until(&self) -> Option<Instant> {
        self.parser.sync_timeout().sync_timeout()
    }

    pub fn show_held(&mut self) {
        if self.holds_until().is_some() {
            self.parser.stop_sync(&mut self.noted);
        }
    }

    pub fn resize(&mut self, size: impl Dimensions) {
        let term = &self.noted.term;
        if (term.columns(), term.screen_lines()) != (size.columns(), size.screen_lines()) {
            self.show_held();
            self.noted.resize(size);
        }
    }

    pub fn configure(&mut self, config: Config) {
        self.noted.configure(config);
    }

    pub fn rest(&self) -> &[u8] {
        self.rest.held()
    }

    pub fn snapshot(&mut self) -> Vec<u8> {
        self.show_held();
        write::text(&mut self.noted)
    }
}

pub fn resize<L: EventListener>(term: &mut Term<L>, size: impl Dimensions) {
    let columns = term.columns();
    term.resize(size);
    if term.columns() == columns {
        return;
    }
    let selection = term.selection.take();
    mark_as_written(term.grid_mut());
    if term.mode().contains(TermMode::ALT_SCREEN) {
        let alternate = term.grid().clone();
        term.swap_alt();
        mark_as_written(term.grid_mut());
        term.swap_alt();
        *term.grid_mut() = alternate;
    } else {
        let saved = term.grid().saved_cursor.clone();
        term.swap_alt();
        mark_as_written(term.grid_mut());
        term.swap_alt();
        term.grid_mut().saved_cursor = saved;
    }
    term.selection = selection;
}

fn mark_as_written(grid: &mut Grid<Cell>) {
    for line in grid.topmost_line().0..=grid.bottommost_line().0 {
        let _ = &mut grid[Line(line)][..];
    }
}
