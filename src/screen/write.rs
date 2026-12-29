use super::noted::Noted;
use alacritty_terminal::Term;
use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::{Cursor, Dimensions, Grid, Row};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::{Cell, CellExtra, Flags, Hyperlink};
use alacritty_terminal::vte::ansi::{
    CharsetIndex, Color, CursorShape, NamedColor, StandardCharset,
};
use std::io::Write;
use std::mem;

const WIDE: char = '\u{3000}';
const LOOKS: Flags = Flags::INVERSE
    .union(Flags::BOLD_ITALIC)
    .union(Flags::ALL_UNDERLINES)
    .union(Flags::DIM)
    .union(Flags::HIDDEN)
    .union(Flags::STRIKEOUT);

macro_rules! put {
    ($to:expr, $($what:tt)*) => { write!($to.text, $($what)*).unwrap() };
}

#[derive(Clone, PartialEq)]
struct Pen {
    fg: Color,
    bg: Color,
    flags: Flags,
    underline: Option<Color>,
    link: Option<Hyperlink>,
}

impl Pen {
    fn of(cell: &Cell) -> Self {
        Self {
            fg: cell.fg,
            bg: cell.bg,
            flags: cell.flags & LOOKS,
            underline: cell.underline_color(),
            link: cell.hyperlink(),
        }
    }

    fn plain() -> Self {
        Self::of(&Cell::default())
    }
}

fn role(cell: &Cell) -> Flags {
    cell.flags - LOOKS
}

fn marks(cell: &Cell) -> &[char] {
    cell.zerowidth().unwrap_or_default()
}

fn is_blank_but_for(cell: &Cell, flags: Flags) -> bool {
    cell.c == ' '
        && (cell.flags - flags).is_empty()
        && cell.fg == Color::Named(NamedColor::Foreground)
        && cell.bg == Color::Named(NamedColor::Background)
        && cell
            .extra
            .as_deref()
            .is_none_or(|extra| *extra == CellExtra::default())
}

fn is_blank(cell: &Cell) -> bool {
    is_blank_but_for(cell, Flags::empty())
}

fn is_pair(wide: &Cell, spacer: &Cell) -> bool {
    wide.flags.contains(Flags::WIDE_CHAR)
        && spacer.flags.contains(Flags::WIDE_CHAR_SPACER)
        && matches!(spacer.c, ' ' | '\t')
        && marks(spacer).is_empty()
        && Pen::of(wide) == Pen::of(spacer)
}

fn is_plain(row: &Row<Cell>) -> bool {
    let last = row.len() - 1;
    let mut at = 0;
    while at <= last {
        let cell = &row[Column(at)];
        let role = role(cell);
        if role.is_empty() {
            at += 1;
        } else if role == Flags::WIDE_CHAR && at < last {
            let spacer = &row[Column(at + 1)];
            let more = self::role(spacer) - Flags::WIDE_CHAR_SPACER;
            let wraps = more == Flags::WRAPLINE && at + 1 == last;
            if !is_pair(cell, spacer) || !(more.is_empty() || wraps) {
                return false;
            }
            at += 2;
        } else {
            let leads = Flags::LEADING_WIDE_CHAR_SPACER | Flags::WRAPLINE;
            return at == last
                && (role == Flags::WRAPLINE
                    || role == leads && cell.c == ' ' && marks(cell).is_empty());
        }
    }
    true
}

fn leads(row: &Row<Cell>) -> bool {
    row[Column(row.len() - 1)]
        .flags
        .contains(Flags::LEADING_WIDE_CHAR_SPACER)
}

fn flows_into(row: &Row<Cell>, next: &Row<Cell>) -> bool {
    let first = &next[Column(0)];
    let follows = first.c != '\t'
        && first.bg == Color::Named(NamedColor::Background)
        && !self::leads(next)
        && is_plain(next);
    follows
        && (!self::leads(row)
            || first.flags.contains(Flags::WIDE_CHAR)
                && Pen::of(first) == Pen::of(&row[Column(row.len() - 1)]))
}

struct Writer {
    text: Vec<u8>,
    pen: Pen,
    lines: usize,
    last: usize,
    flows: bool,
}

impl Writer {
    fn go(&mut self, line: usize, column: usize) {
        put!(self, "\x1b[{};{}H", line + 1, column + 1);
    }

    fn color(&mut self, color: Color, base: u16) {
        match color {
            Color::Named(name) if (name as u16) < 8 => put!(self, ";{}", base + name as u16),
            Color::Named(name) if (name as u16) < 16 => {
                put!(self, ";{}", base + 52 + name as u16);
            }
            Color::Named(_) => {}
            Color::Indexed(index) => put!(self, ";{};5;{index}", base + 8),
            Color::Spec(rgb) => put!(self, ";{};2;{};{};{}", base + 8, rgb.r, rgb.g, rgb.b),
        }
    }

    fn take(&mut self, pen: Pen) {
        if pen == self.pen {
            return;
        }
        if pen.link != self.pen.link {
            match &pen.link {
                Some(link) => put!(self, "\x1b]8;id={};{}\x1b\\", link.id(), link.uri()),
                None => put!(self, "\x1b]8;;\x1b\\"),
            }
        }
        put!(self, "\x1b[0");
        for (flag, code) in [
            (Flags::BOLD, "1"),
            (Flags::DIM, "2"),
            (Flags::ITALIC, "3"),
            (Flags::UNDERLINE, "4"),
            (Flags::DOUBLE_UNDERLINE, "4:2"),
            (Flags::UNDERCURL, "4:3"),
            (Flags::DOTTED_UNDERLINE, "4:4"),
            (Flags::DASHED_UNDERLINE, "4:5"),
            (Flags::INVERSE, "7"),
            (Flags::HIDDEN, "8"),
            (Flags::STRIKEOUT, "9"),
        ] {
            if pen.flags.contains(flag) {
                put!(self, ";{code}");
            }
        }
        self.color(pen.fg, 30);
        self.color(pen.bg, 40);
        if let Some(underline) = pen.underline {
            self.color(underline, 50);
        }
        put!(self, "m");
        self.pen = pen;
    }

    fn plain(&mut self) {
        self.take(Pen::plain());
    }

    fn cell(&mut self, cell: &Cell, line: usize, column: usize) {
        self.take(Pen::of(cell));
        put!(self, "{}", if cell.c == '\t' { ' ' } else { cell.c });
        for mark in marks(cell) {
            put!(self, "{mark}");
        }
        if cell.c == '\t' {
            self.tab(line, column);
        }
    }

    fn tab(&mut self, line: usize, column: usize) {
        self.go(line, column);
        put!(self, "\t");
        self.go(line, (column + 1).min(self.last));
    }

    fn wait(&mut self, line: usize) {
        self.go(line, self.last);
        self.wait_here();
    }

    fn wait_here(&mut self) {
        put!(self, "\x1b[?7l{WIDE}\x1b[?7h");
    }

    fn unscrolled(&mut self, line: usize, act: impl FnOnce(&mut Self)) {
        let is_bottom = line + 1 == self.lines;
        if is_bottom {
            put!(self, "\x1b[{};{}r", self.lines + 1, self.lines + 2);
        }
        act(self);
        if is_bottom {
            put!(self, "\x1b[1;{}r", self.lines + 1);
        }
    }

    fn wrap(&mut self, line: usize) {
        self.unscrolled(line, |this| {
            this.wait(line);
            put!(this, "\t");
        });
    }

    fn lead(&mut self, cell: &Cell, line: usize) {
        self.unscrolled(line, |this| {
            this.go(line, this.last);
            this.take(Pen::of(cell));
            put!(this, "{WIDE}");
        });
        self.plain();
        self.go((line + 1).min(self.lines - 1), 0);
        put!(self, "\x1b[2X");
    }

    fn row(&mut self, row: &Row<Cell>, line: usize, next: Option<&Row<Cell>>) -> bool {
        let flows = mem::take(&mut self.flows);
        if !is_plain(row) {
            self.odd_row(row, line);
            return false;
        }
        let end = &row[Column(self.last)];
        let leads = leads(row);
        if leads && next.is_none() {
            self.lead(end, line);
            self.go(line, 0);
        }
        let filled = (0..self.last + usize::from(!leads))
            .rposition(|at| !is_blank_but_for(&row[Column(at)], Flags::WRAPLINE))
            .map_or(usize::from(flows), |at| at + 1);
        let mut skipped = 0;
        for at in 0..filled {
            let cell = &row[Column(at)];
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            if is_blank(cell) && !(flows && at == 0) {
                skipped += 1;
                continue;
            }
            if skipped > 0 {
                put!(self, "\x1b[{skipped}C");
                skipped = 0;
            }
            self.cell(cell, line, at);
            if cell.flags.contains(Flags::WIDE_CHAR) && row[Column(at + 1)].c == '\t' {
                self.tab(line, at + 1);
            }
        }
        if !end.flags.contains(Flags::WRAPLINE) {
            return false;
        }
        let Some(next) = next else {
            if !leads {
                self.plain();
                self.wrap(line);
            }
            return false;
        };
        self.flows = flows_into(row, next);
        if leads {
            self.go(line, self.last);
            if !self.flows {
                self.take(Pen::of(end));
                put!(self, "{WIDE}");
                self.plain();
                put!(self, "\r\x1b[2K");
            }
            return true;
        }
        self.plain();
        if filled <= self.last {
            self.go(line, self.last);
            put!(self, " ");
        } else if end.c == '\t' {
            self.wait(line);
        }
        if !self.flows {
            put!(self, "\t");
        }
        true
    }

    fn shifted_row(&mut self, row: &Row<Cell>, line: usize) {
        let first = &row[Column(0)];
        let end = &row[Column(self.last)];
        let by = 1 + usize::from(first.flags.contains(Flags::WIDE_CHAR));
        let mut cells = row[Column(by)..].to_vec();
        cells[self.last - by].flags.remove(Flags::WRAPLINE);
        let mut spacer = Cell {
            c: ' ',
            flags: end.flags & LOOKS | Flags::WIDE_CHAR_SPACER,
            extra: None,
            ..*end
        };
        spacer.set_underline_color(end.underline_color());
        spacer.set_hyperlink(end.hyperlink());
        cells.push(spacer);
        cells.resize(self.last + 1, Cell::default());
        self.row(&Row::from_vec(cells, self.last + 1), line, None);
        self.plain();
        self.go(line, 0);
        put!(self, "\x1b[{by}@");
        if !is_blank(first) {
            self.go(line, 0);
            self.cell(first, line, 0);
            self.plain();
        }
        if end.flags.contains(Flags::WRAPLINE) {
            self.wrap(line);
        }
    }

    fn odd_row(&mut self, row: &Row<Cell>, line: usize) {
        if row[Column(self.last)].flags.contains(Flags::WIDE_CHAR) && self.last > 1 {
            return self.shifted_row(row, line);
        }
        let mut at = 0;
        while at <= self.last {
            let cell = &row[Column(at)];
            if is_blank(cell) {
                at += 1;
            } else if cell
                .flags
                .intersects(Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER)
            {
                at += self.odd_wide(row, line, at);
            } else {
                self.odd_narrow(row, line, at);
                at += 1;
            }
        }
        self.go(line, 0);
    }

    fn pull(&mut self, line: usize, at: usize, from: usize) {
        if at < from {
            self.plain();
            self.go(line, at);
            put!(self, "\x1b[{}P", from - at);
        }
    }

    fn odd_wide(&mut self, row: &Row<Cell>, line: usize, at: usize) -> usize {
        let cell = &row[Column(at)];
        let is_wide = cell.flags.contains(Flags::WIDE_CHAR);
        let wraps = cell.flags.contains(Flags::WRAPLINE);
        let pair = self.last - 1;
        self.go(line, pair);
        if is_wide {
            self.cell(cell, line, pair);
        } else {
            self.take(Pen::of(cell));
            put!(self, "{WIDE}");
        }
        if at == self.last {
            self.plain();
            self.go(line, pair);
            put!(self, "{}", if is_wide { "\x1b[1@" } else { "\x1b[1X" });
            if wraps {
                self.wrap(line);
            }
            let before = &row[Column(pair)];
            if pair > 0 && is_pair(&row[Column(pair - 1)], before) {
                self.go(line, pair - 1);
                self.cell(&row[Column(pair - 1)], line, pair - 1);
            } else if !is_blank(before) {
                self.go(line, pair);
                self.cell(before, line, pair);
            }
            return 1;
        }
        let next = &row[Column(at + 1)];
        let next_wraps = next.flags.contains(Flags::WRAPLINE);
        let is_whole = is_pair(cell, next)
            && !wraps
            && (role(next) - Flags::WIDE_CHAR_SPACER - Flags::WRAPLINE).is_empty()
            && (!next_wraps || at == pair);
        if is_whole {
            if next.c == '\t' {
                self.tab(line, self.last);
            }
            self.pull(line, at, pair);
            if next_wraps {
                self.plain();
                self.wrap(line);
            }
            return 2;
        }
        if wraps {
            self.plain();
            if is_wide {
                self.go(line, pair);
                put!(self, "\x1b[1@");
            }
            self.wrap(line);
            self.pull(line, at, self.last);
        } else if is_wide {
            self.plain();
            self.go(line, self.last);
            put!(self, "\x1b[1X");
            self.pull(line, at, pair);
        } else {
            if cell.c == '\t' {
                self.tab(line, self.last);
            }
            self.pull(line, at, self.last);
        }
        1
    }

    fn odd_narrow(&mut self, row: &Row<Cell>, line: usize, at: usize) {
        let cell = &row[Column(at)];
        if !cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
            self.go(line, self.last);
            self.cell(cell, line, self.last);
            if cell.flags.contains(Flags::WRAPLINE) {
                self.plain();
                self.wrap(line);
            }
            return self.pull(line, at, self.last);
        }
        let early = &row[..Column(at.min(2))];
        let loses = line + 1 == self.lines && early.iter().any(|cell| !is_blank(cell));
        if loses {
            let ends_wide = early.last().unwrap().flags.contains(Flags::WIDE_CHAR);
            self.plain();
            self.go(line, 0);
            put!(self, "\x1b[{}X", early.len() + usize::from(ends_wide));
        }
        self.lead(cell, line);
        if cell.c == '\t' {
            self.tab(line, self.last);
        }
        self.pull(line, at, self.last);
        if loses {
            let is_alone =
                |cell: &&Cell| role(cell) == Flags::WIDE_CHAR_SPACER && !is_pair(&early[0], cell);
            if let Some(spacer) = early.get(1).filter(is_alone) {
                self.go(line, 0);
                self.take(Pen::of(spacer));
                put!(self, "{WIDE}");
            }
            for (column, cell) in early.iter().enumerate() {
                if role(cell).is_empty() || role(cell) == Flags::WIDE_CHAR {
                    self.plain();
                    self.go(line, column);
                    put!(self, "\x1b[1X");
                    self.cell(cell, line, column);
                }
            }
        }
    }

    fn grid(&mut self, grid: &Grid<Cell>) {
        let bottom = grid.bottommost_line();
        for (at, line) in (grid.topmost_line().0..=bottom.0).map(Line).enumerate() {
            let place = at.min(self.lines - 1);
            let next = (line < bottom).then(|| &grid[line + 1]);
            if !self.row(&grid[line], place, next) && next.is_some() {
                self.plain();
                put!(self, "\r\n");
            }
        }
        self.plain();
    }

    fn charsets(&mut self, cursor: &Cursor<Cell>) {
        for (index, code) in [
            (CharsetIndex::G0, '('),
            (CharsetIndex::G1, ')'),
            (CharsetIndex::G2, '*'),
            (CharsetIndex::G3, '+'),
        ] {
            let kind = match cursor.charsets[index] {
                StandardCharset::Ascii => 'B',
                StandardCharset::SpecialCharacterAndLineDrawing => '0',
            };
            put!(self, "\x1b{code}{kind}");
        }
    }

    fn cursor(
        &mut self,
        cursor: &Cursor<Cell>,
        row: Option<&Row<Cell>>,
        tabs: &[bool],
        above: usize,
    ) {
        let line = cursor.point.line.0 as usize - above;
        let Column(column) = cursor.point.column;
        let is_filled = cursor.input_needs_wrap
            && column == self.last
            && row.is_some_and(|row| self.fill_last(row, line));
        if !cursor.input_needs_wrap {
            self.go(line, column);
        } else if !is_filled {
            for at in column..self.last {
                self.go(line, at);
                put!(self, "\x1bH");
            }
            self.wait(line);
            for at in (column..self.last).rev() {
                put!(self, "\x1b[Z");
                if !tabs[at] {
                    put!(self, "\x1b[g");
                }
            }
        }
        self.charsets(cursor);
        self.take(Pen::of(&cursor.template));
    }

    fn fill_last(&mut self, row: &Row<Cell>, line: usize) -> bool {
        let end = &row[Column(self.last)];
        let before = &row[Column(self.last - 1)];
        let (cell, at) = if role(end) == Flags::WIDE_CHAR_SPACER && self.last > 2 {
            (before, self.last - 1)
        } else {
            (end, self.last)
        };
        let fits = end.c != '\t'
            && (role(end).is_empty() || role(cell) == Flags::WIDE_CHAR && is_pair(cell, end));
        if fits {
            put!(self, "\x1b(B");
            self.go(line, at);
            self.cell(cell, line, at);
        }
        fits
    }

    fn say(&mut self, last: char, grid: &Grid<Cell>) {
        self.plain();
        for line in 0..self.lines {
            let mut blanks = 0;
            for at in 0..=self.last {
                let cell = &grid[Line(line as i32)][Column(at)];
                blanks = if is_blank(cell) { blanks + 1 } else { 0 };
                if blanks == 3 {
                    self.go(line, at - 1);
                    put!(self, "{last}");
                    self.go(line, at - 2);
                    put!(self, "\x1b[3X");
                    return;
                }
                let is_last = marks(cell).last().unwrap_or(&cell.c) == &last;
                if is_last && role(cell).is_empty() && cell.c != '\t' {
                    self.go(line, at);
                    self.cell(cell, line, at);
                    self.plain();
                    return;
                }
            }
        }
    }
}

pub fn with_main<L: EventListener, R>(
    term: &mut Term<L>,
    look: impl FnOnce(&Grid<Cell>) -> R,
) -> R {
    if !term.mode().contains(TermMode::ALT_SCREEN) {
        return look(term.grid());
    }
    let alternate = term.grid().clone();
    term.swap_alt();
    let seen = look(term.grid());
    term.swap_alt();
    *term.grid_mut() = alternate;
    seen
}

pub fn saved_away<L: EventListener>(term: &mut Term<L>) -> Cursor<Cell> {
    let main = term.grid().saved_cursor.clone();
    term.swap_alt();
    let saved = term.grid().saved_cursor.clone();
    term.swap_alt();
    term.grid_mut().saved_cursor = main;
    saved
}

pub fn text<L: EventListener>(noted: &mut Noted<L>) -> Vec<u8> {
    let Noted { term, notes, .. } = noted;
    let mut to = Writer {
        text: Vec::with_capacity(64 * 1024),
        pen: Pen::plain(),
        lines: term.screen_lines(),
        last: term.columns() - 1,
        flows: false,
    };
    put!(to, "\x1bc\x1b[22t\x1b[23t");
    put!(
        to,
        "\x1b]104\x1b\\\x1b]110\x1b\\\x1b]111\x1b\\\x1b]112\x1b\\"
    );
    for index in 0..=NamedColor::Cursor as usize {
        if let Some(rgb) = term.colors()[index] {
            match index {
                0..=255 => put!(to, "\x1b]4;{index}"),
                _ => put!(to, "\x1b]{}", index - 246),
            }
            put!(to, ";rgb:{:02x}/{:02x}/{:02x}\x1b\\", rgb.r, rgb.g, rgb.b);
        }
    }
    let mode = *term.mode();
    let is_alternate = mode.contains(TermMode::ALT_SCREEN);
    if !is_alternate {
        let away = saved_away(term);
        if away != Cursor::default() {
            put!(to, "\x1b[?1049h");
            to.cursor(&away, None, &notes.tabs, 0);
            put!(to, "\x1b7\x1b[?1049l");
            to.pen = Pen::plain();
        }
    }
    with_main(term, |main| {
        to.grid(main);
        if is_alternate {
            let cursor = &main.cursor;
            to.cursor(cursor, Some(&main[cursor.point.line]), &notes.tabs, 0);
        }
    });
    let grid = term.grid();
    if is_alternate {
        put!(to, "\x1b[?1049h\x1b(B\x1b)B\x1b*B\x1b+B");
        to.plain();
        put!(to, "\x1b[2J");
        to.go(0, 0);
        to.grid(grid);
    }
    for title in &notes.titles {
        if let Some(title) = title {
            put!(to, "\x1b]2;{title}\x1b\\");
        }
        put!(to, "\x1b[22t");
    }
    if let Some(title) = &notes.title {
        put!(to, "\x1b]2;{title}\x1b\\");
    }
    if let Some((top, bottom)) = notes.region {
        put!(to, "\x1b[{top};{}r", bottom.unwrap_or(0));
    }
    let saved = &grid.saved_cursor;
    to.cursor(saved, Some(&grid[saved.point.line]), &notes.tabs, 0);
    put!(to, "\x1b7\x1b(B\x1b)B\x1b*B\x1b+B");
    to.plain();
    put!(to, "\x1b[3g");
    for (at, _) in notes.tabs.iter().enumerate().filter(|(_, stops)| **stops) {
        to.go(0, at);
        put!(to, "\x1bH");
    }
    if let Some(last) = notes.last {
        to.say(last, grid);
    }
    let cursor = &grid.cursor;
    let line = cursor.point.line.0 as usize;
    let mut inside = 0..to.lines;
    if mode.contains(TermMode::ORIGIN) {
        put!(to, "\x1b[?6h");
        if let Some((top, bottom)) = notes.region {
            inside = (top - 1).min(to.lines)..bottom.unwrap_or(to.lines).min(to.lines);
        }
    }
    if inside.contains(&line) {
        let row = &grid[cursor.point.line];
        to.cursor(cursor, Some(row), &notes.tabs, inside.start);
    } else {
        put!(to, "\x1b8");
        to.pen = Pen::of(&saved.template);
        if cursor != saved {
            for _ in cursor.point.line.0..saved.point.line.0 {
                put!(to, "\x1bM");
            }
            for _ in saved.point.line.0..cursor.point.line.0 {
                put!(to, "\n");
            }
            put!(to, "\r");
            if cursor.point.column > 0 {
                put!(to, "\x1b[{}C", cursor.point.column);
            }
            if cursor.input_needs_wrap && cursor.point.column == to.last {
                to.wait_here();
            }
            to.charsets(cursor);
            to.take(Pen::of(&cursor.template));
        }
    }
    for (flag, code) in [
        (TermMode::APP_CURSOR, "?1"),
        (TermMode::MOUSE_REPORT_CLICK, "?1000"),
        (TermMode::MOUSE_DRAG, "?1002"),
        (TermMode::MOUSE_MOTION, "?1003"),
        (TermMode::FOCUS_IN_OUT, "?1004"),
        (TermMode::UTF8_MOUSE, "?1005"),
        (TermMode::SGR_MOUSE, "?1006"),
        (TermMode::BRACKETED_PASTE, "?2004"),
        (TermMode::INSERT, "4"),
        (TermMode::LINE_FEED_NEW_LINE, "20"),
        (TermMode::SHOW_CURSOR, "?25"),
        (TermMode::LINE_WRAP, "?7"),
        (TermMode::ALTERNATE_SCROLL, "?1007"),
        (TermMode::URGENCY_HINTS, "?1042"),
    ] {
        if mode.contains(flag) != TermMode::default().contains(flag) {
            put!(
                to,
                "\x1b[{code}{}",
                if mode.contains(flag) { 'h' } else { 'l' }
            );
        }
    }
    if mode.contains(TermMode::APP_KEYPAD) {
        put!(to, "\x1b=");
    }
    if let Some(style) = notes.style {
        let shape = match style.shape {
            CursorShape::Underline => 4,
            CursorShape::Beam => 6,
            _ => 2,
        };
        put!(to, "\x1b[{} q", shape - u8::from(style.blinking));
    }
    if notes.charset == CharsetIndex::G1 {
        put!(to, "\x0e");
    }
    to.text
}
