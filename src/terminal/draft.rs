use super::Terminal;
use alacritty_terminal::Term;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::vte::ansi::{Color, NamedColor};
use gpui_kit::{ClipboardItem, Context, Keystroke};
use std::ops::Range;

const INDENT: usize = 2;
const BLOCKS: [&str; 3] = ["[Pasted ", "[Image #", "[...Truncated "];

#[derive(Clone, Debug, PartialEq)]
struct Letter {
    row: i32,
    columns: Range<usize>,
    text: String,
}

impl Letter {
    fn is_blank(&self) -> bool {
        self.text.chars().all(char::is_whitespace)
    }

    fn in_a_word(&self) -> Option<bool> {
        let first = self.text.chars().next().filter(|_| !self.is_blank())?;
        Some(first.is_alphanumeric() || first == '_')
    }
}

fn width<'a>(letters: impl Iterator<Item = &'a Letter>) -> usize {
    letters
        .take_while(|letter| !letter.is_blank())
        .map(|letter| letter.columns.len())
        .sum()
}

fn join_blocks(letters: &mut Vec<Letter>) {
    for at in 0.. {
        let Some(first) = letters.get(at) else {
            break;
        };
        if first.text != "[" {
            continue;
        }
        let rest = &letters[at..];
        let Some(end) = rest.iter().position(|letter| letter.text == "]") else {
            break;
        };
        let text = rest[..=end].iter().map(|letter| letter.text.as_str());
        let text = text.collect::<String>();
        if BLOCKS.iter().any(|block| text.starts_with(block)) {
            let block = Letter {
                row: first.row,
                columns: first.columns.start..rest[end].columns.end,
                text,
            };
            letters.splice(at..=at + end, [block]);
        }
    }
}

fn over_a_word<'a>(letters: impl Iterator<Item = &'a Letter>) -> usize {
    let mut kinds = letters.map(Letter::in_a_word).peekable();
    let mut passed = 0;
    while kinds.next_if_eq(&None).is_some() {
        passed += 1;
    }
    let word = kinds.peek().copied().flatten();
    while word.is_some() && kinds.next_if_eq(&word).is_some() {
        passed += 1;
    }
    passed
}

struct Draft {
    top: i32,
    letters: Vec<Letter>,
    cursor: usize,
    opens_blocks: bool,
}

impl Draft {
    fn read<T>(term: &Term<T>) -> Option<Self> {
        if term.columns() < 2 * INDENT {
            return None;
        }
        let grid = term.grid();
        let cursor = grid.cursor.point;
        let first = |line: i32| grid[Line(line)][Column(0)].c;
        let blank = |line: i32, columns: Range<usize>| {
            columns
                .into_iter()
                .all(|column| grid[Line(line)][Column(column)].c.is_whitespace())
        };
        let top = (0..=cursor.line.0)
            .rev()
            .find(|&line| !blank(line, 0..INDENT))?;
        let ruled = matches!(first(top), '❯' | '>' | '!') && top > 0 && first(top - 1) == '─';
        if cursor.column.0 < INDENT || !blank(top, 1..INDENT) || !(ruled || first(top) == '›') {
            return None;
        }
        let bottom = (cursor.line.0 + 1..term.screen_lines() as i32)
            .take_while(|&line| {
                blank(line, 0..INDENT) && (ruled || !blank(line, INDENT..term.columns()))
            })
            .last()
            .unwrap_or(cursor.line.0);

        let mut draft = Self {
            top,
            letters: Vec::new(),
            cursor: 0,
            opens_blocks: first(top) == '>',
        };
        let hints = grid[Line(top)][Column(INDENT)..Column(INDENT + 2)].iter();
        let waits = cursor.line.0 == top && cursor.column.0 == INDENT;
        let written = grid[Line(top)][Column(0)].fg;
        let is_faint = |cell: &Cell| {
            let is_grey = match cell.fg {
                Color::Spec(ink) => ink.r == ink.g && ink.g == ink.b,
                ink => ink == Color::Named(NamedColor::BrightBlack),
            };
            cell.flags.contains(Flags::DIM) || is_grey && cell.fg != written
        };
        if waits && hints.into_iter().any(is_faint) {
            return Some(draft);
        }
        let mut above: Vec<Letter> = Vec::new();
        for line in top..=bottom {
            let mut row = (INDENT..term.columns())
                .map(|column| (column, &grid[Line(line)][Column(column)]))
                .filter(|(_, cell)| !cell.flags.contains(Flags::WIDE_CHAR_SPACER))
                .map(|(column, cell)| Letter {
                    row: line - top,
                    columns: column..column + 1 + cell.flags.contains(Flags::WIDE_CHAR) as usize,
                    text: [cell.c]
                        .iter()
                        .chain(cell.zerowidth().into_iter().flatten())
                        .collect(),
                })
                .collect::<Vec<_>>();
            let here = line == cursor.line.0;
            let kept = if here { cursor.column.0 } else { INDENT };
            while row
                .pop_if(|last| last.columns.start >= kept && last.is_blank())
                .is_some()
            {}
            join_blocks(&mut row);
            if line > top {
                let end = above.last().map_or(INDENT, |last| last.columns.end);
                let (long, room) = (end - INDENT, term.columns() - 2 * INDENT);
                let (last, next) = (width(above.iter().rev()), width(row.iter()));
                let cut = last > 0 && next > 0 && long >= room && last + next > long;
                if !cut {
                    let wrapped = next > 0 && long + 1 + next > room;
                    draft.letters.push(Letter {
                        row: line - top - 1,
                        columns: end..end + 1,
                        text: if wrapped { " " } else { "\n" }.to_owned(),
                    });
                }
            }
            if here {
                let column = cursor.column.0;
                if row
                    .iter()
                    .any(|letter| (letter.columns.start + 1..letter.columns.end).contains(&column))
                {
                    return None;
                }
                let before = row.iter().filter(|letter| letter.columns.end <= column);
                draft.cursor = draft.letters.len() + before.count();
            }
            draft.letters.extend_from_slice(&row);
            above = row;
        }
        Some(draft)
    }

    fn walked(&self, to: usize) -> String {
        let steps = |letters: &[Letter]| -> usize {
            letters
                .iter()
                .map(|letter| match letter.columns.len() {
                    long @ 3.. if self.opens_blocks => long,
                    _ => 1,
                })
                .sum()
        };
        if to < self.cursor {
            "\x1b[D".repeat(steps(&self.letters[to..self.cursor]))
        } else {
            "\x1b[C".repeat(steps(&self.letters[self.cursor..to]))
        }
    }

    fn erased(&self, from: usize, to: usize) -> String {
        let (start, end) = (from.min(to), from.max(to));
        let lines = self.letters.last().map_or(0, |last| last.row as usize + 1);
        let (before, after) = ("\x15".repeat(2 * lines), "\x0b".repeat(2 * lines));
        match (start == 0, end == self.letters.len()) {
            _ if start == end => String::new(),
            (true, true) => after + &before,
            (true, _) if end == self.cursor => before,
            (_, true) if start == self.cursor => after,
            _ => self.walked(end) + &"\x7f".repeat(end - start),
        }
    }
}

pub(super) struct Chosen {
    letters: Vec<Letter>,
    from: usize,
    to: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Unsent {
    pub text: String,
    pub is_plain: bool,
}

impl Terminal {
    fn chosen<T>(&self, term: &Term<T>) -> Option<(Draft, usize, usize)> {
        let chosen = self.chosen.as_ref().filter(|now| now.from != now.to)?;
        let draft = Draft::read(term).filter(|draft| draft.letters == chosen.letters)?;
        Some((draft, chosen.from, chosen.to))
    }

    pub(super) fn chosen_cells<T>(&self, term: &Term<T>) -> Vec<(Line, Range<usize>)> {
        let mut cells: Vec<(Line, Range<usize>)> = Vec::new();
        let Some((draft, from, to)) = self.chosen(term) else {
            return cells;
        };
        for letter in &draft.letters[from.min(to)..from.max(to)] {
            let line = Line(draft.top + letter.row);
            match cells.last_mut() {
                Some((last, columns)) if *last == line => columns.end = letter.columns.end,
                _ => cells.push((line, letter.columns.clone())),
            }
        }
        cells
    }

    pub fn has_prompt(&self) -> bool {
        Draft::read(&self.term.lock()).is_some()
    }

    pub fn unsent(&self) -> Option<Unsent> {
        let draft = Draft::read(&self.term.lock())?;
        let letters = draft.letters.iter().map(|letter| letter.text.as_str());
        let text = letters.collect::<String>();
        (!text.trim().is_empty()).then(|| Unsent {
            is_plain: !BLOCKS.iter().any(|block| text.contains(block)),
            text,
        })
    }

    pub fn take_unsent(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let unsent = self.unsent().filter(|unsent| unsent.is_plain)?;
        let draft = Draft::read(&self.term.lock())?;
        self.type_text(draft.erased(0, draft.letters.len()).into_bytes(), cx);
        Some(unsent.text)
    }

    pub(super) fn erase_chosen(&mut self) -> String {
        let erased = self
            .chosen(&self.term.lock())
            .map(|(draft, from, to)| draft.erased(from, to));
        self.chosen = None;
        erased.unwrap_or_default()
    }

    pub(super) fn edit_chosen(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(typed) = self.choose(keystroke, cx) else {
            return false;
        };
        if !typed.is_empty() {
            self.drafted = false;
            self.type_text(typed.into_bytes(), cx);
        }
        cx.notify();
        true
    }

    fn choose(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> Option<String> {
        let modifiers = keystroke.modifiers;
        if modifiers.alt || modifiers.platform {
            return None;
        }
        let keys = (modifiers.control, modifiers.shift, keystroke.key.as_str());
        if let (true, false, "a") | (true, true, "left" | "right" | "up" | "down") = keys {
            let draft = Draft::read(&self.term.lock()).filter(|draft| !draft.letters.is_empty())?;
            let all = draft.letters.len();
            let (from, to) = self
                .chosen
                .as_ref()
                .filter(|now| now.letters == draft.letters)
                .map_or((draft.cursor, draft.cursor), |now| (now.from, now.to));
            let (from, to) = match keys.2 {
                "a" => (0, all),
                "up" => (from, 0),
                "down" => (from, all),
                "left" => (from, to - over_a_word(draft.letters[..to].iter().rev())),
                _ => (from, to + over_a_word(draft.letters[to..].iter())),
            };
            self.term.lock().selection = None;
            self.chosen = Some(Chosen {
                letters: draft.letters,
                from,
                to,
            });
            return Some(String::new());
        }
        let (draft, from, to) = self.chosen(&self.term.lock())?;
        let (start, end) = (from.min(to), from.max(to));
        let typed = match keys {
            (false, false, "left") => draft.walked(start),
            (false, false, "right") => draft.walked(end),
            (false, false, "escape") => String::new(),
            (_, _, "backspace" | "delete") => draft.erased(from, to),
            (true, _, "c") | (true, false, "x") => {
                let text = draft.letters[start..end].iter();
                let text = text.map(|letter| letter.text.as_str()).collect();
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                if keys.2 == "x" {
                    draft.erased(from, to)
                } else {
                    String::new()
                }
            }
            _ => return None,
        };
        self.chosen = None;
        Some(typed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use gpui_kit::{Entity, EntityInputHandler, KeyDownEvent, TestAppContext, Window};

    const RULE: &str = "────────────────────────────────────────────────────────────";

    fn shown(screen: &str, cursor: (usize, usize), cx: &mut TestAppContext) -> Entity<Terminal> {
        cx.update(|cx| {
            let terminal = Terminal::replay((120, 32), &Settings::default(), cx);
            let (row, column) = cursor;
            let screen = screen.replace('\n', "\r\n");
            let bytes = format!("{screen}\x1b[{};{}H", row + 1, column + 1);
            terminal.update(cx, |terminal, cx| terminal.feed(bytes.as_bytes(), cx));
            terminal
        })
    }

    fn press(
        terminal: &Entity<Terminal>,
        keys: &'static str,
        cx: &mut TestAppContext,
    ) -> Option<String> {
        terminal.update(cx, |terminal, cx| {
            keys.split(' ')
                .map(|key| terminal.choose(&Keystroke::parse(key).unwrap(), cx))
                .last()
                .flatten()
        })
    }

    fn cells(terminal: &Entity<Terminal>, cx: &mut TestAppContext) -> Vec<(i32, Range<usize>)> {
        terminal.read_with(cx, |terminal, _| {
            let cells = terminal.chosen_cells(&terminal.term.lock());
            cells
                .into_iter()
                .map(|(line, columns)| (line.0, columns))
                .collect()
        })
    }

    #[gpui_kit::test]
    fn a_draft_is_chosen_whole_or_by_word_and_replaced(cx: &mut TestAppContext) {
        let screen = format!("{RULE}\n❯\u{a0}mend the garden gate\n{RULE}\n  auto mode on");
        let terminal = shown(&screen, (1, 22), cx);
        assert_eq!(press(&terminal, "ctrl-a", cx).as_deref(), Some(""));
        assert_eq!(cells(&terminal, cx), [(1, 2..22)]);
        let erased = press(&terminal, "backspace", cx);
        assert_eq!(erased.as_deref(), Some("\x0b\x0b\x15\x15"));
        assert!(cells(&terminal, cx).is_empty());
        assert_eq!(press(&terminal, "backspace", cx), None);

        press(&terminal, "ctrl-shift-left ctrl-shift-left", cx);
        assert_eq!(cells(&terminal, cx), [(1, 11..22)]);
        press(&terminal, "ctrl-shift-right", cx);
        assert_eq!(cells(&terminal, cx), [(1, 17..22)]);
        let erased = terminal.update(cx, |terminal, _| terminal.erase_chosen());
        assert_eq!(erased, "\x7f".repeat(5));

        let middle = shown(&screen, (1, 17), cx);
        press(&middle, "ctrl-shift-up", cx);
        assert_eq!(press(&middle, "delete", cx).as_deref(), Some("\x15\x15"));
        press(&terminal, "ctrl-shift-left", cx);
        let walked = press(&terminal, "left", cx);
        assert_eq!(walked, Some("\x1b[D".repeat(4)));
        press(&terminal, "ctrl-a", cx);
        assert_eq!(press(&terminal, "escape", cx).as_deref(), Some(""));
        assert_eq!(press(&terminal, "escape", cx), None);

        press(&terminal, "ctrl-shift-left ctrl-x", cx);
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(copied.as_deref(), Some("gate"));
    }

    #[gpui_kit::test]
    fn a_choice_crosses_lines_and_counts_every_step(cx: &mut TestAppContext) {
        let long = "p".repeat(112);
        let screen = format!(
            "{RULE}\n> oil the hinge\n\n  see {long}\n  pppppppp and [Image #1] go\n{RULE}"
        );
        let terminal = shown(&screen, (4, 28), cx);
        press(&terminal, "ctrl-shift-up ctrl-c", cx);
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        let whole = format!("oil the hinge\n\nsee {long}pppppppp and [Image #1] go");
        assert_eq!(copied, Some(whole));
        press(&terminal, "ctrl-shift-left ctrl-shift-left", cx);
        let walked = press(&terminal, "left", cx);
        assert_eq!(walked, Some("\x1b[D".repeat("[Image #1] go".len())));
        press(&terminal, "ctrl-shift-left ctrl-shift-left", cx);
        assert_eq!(press(&terminal, "delete", cx), Some("\x7f".repeat(4)));

        let screen = screen.replace("> ", "❯ ");
        let terminal = shown(&screen, (3, 2), cx);
        press(&terminal, "ctrl-shift-left", cx);
        assert_eq!(cells(&terminal, cx), [(1, 10..16), (2, 2..3)]);
        assert_eq!(press(&terminal, "delete", cx), Some("\x7f".repeat(7)));
        press(&terminal, "ctrl-shift-down", cx);
        assert_eq!(press(&terminal, "delete", cx), Some("\x0b".repeat(8)));
        press(
            &terminal,
            "ctrl-shift-right ctrl-shift-right ctrl-shift-right ctrl-shift-right",
            cx,
        );
        let picture = "\x1b[C".repeat(3 + 1 + 120 + 1 + 3 + 1 + 1);
        assert_eq!(press(&terminal, "right", cx), Some(picture));
    }

    #[gpui_kit::test]
    fn only_the_prompt_of_an_agent_has_a_draft(cx: &mut TestAppContext) {
        let codex = shown("one\n\n› mend\n  the gate\n\n  model", (3, 6), cx);
        press(&codex, "ctrl-a", cx);
        assert_eq!(cells(&codex, cx), [(2, 2..7), (3, 2..10)]);

        for (screen, cursor) in [
            ("PS C:\\work> dir", (0, 15)),
            ("❯ cargo test", (0, 12)),
            ("> 1 + 1", (0, 7)),
            (
                &format!("{RULE}\n  Trust this folder?\n\n❯ No, exit"),
                (3, 1),
            ),
        ] {
            let terminal = shown(screen, cursor, cx);
            assert_eq!(press(&terminal, "ctrl-a", cx), None, "{screen}");
            assert_eq!(press(&terminal, "ctrl-shift-left", cx), None, "{screen}");
        }
        for hint in [
            "\x1b[2mTry \"fix the gate\"",
            "\x1b[7mT\x1b[0m\x1b[2mry \"fix the gate\"",
            "\x1b[38;2;95;95;95mTry \"fix the gate\"",
            "\x1b[90mTry \"fix the gate\"",
        ] {
            let empty = format!("{RULE}\n❯ {hint}\x1b[0m\n{RULE}");
            let empty = shown(&empty, (1, 2), cx);
            assert_eq!(press(&empty, "ctrl-a", cx), None);
            assert!(empty.read_with(cx, |empty, _| empty.has_prompt()
                && empty.unsent().is_none()));
        }
    }

    #[gpui_kit::test]
    fn an_erased_draft_is_not_sent_with_enter(cx: &mut TestAppContext) {
        let empty = format!("{RULE}\n❯ \n{RULE}");
        let begun = format!("{RULE}\n❯ men\n{RULE}");
        for (screen, cursor, keys, is_sent) in [
            (empty.as_str(), (1, 2), "enter", true),
            (&empty, (1, 2), "backspace enter", false),
            (&begun, (1, 5), "backspace enter", true),
            (&begun, (1, 5), "ctrl-a backspace", false),
            ("Name: men", (0, 9), "backspace enter", true),
        ] {
            let terminal = shown(screen, cursor, cx);
            let window = cx.add_empty_window();
            window.update(|window, cx| {
                terminal.update(cx, |terminal, cx| {
                    (terminal.exit_code, terminal.drafted) = (None, true);
                    for key in keys.split(' ') {
                        let event = KeyDownEvent {
                            keystroke: Keystroke::parse(key).unwrap(),
                            is_held: false,
                            prefer_character_input: false,
                        };
                        terminal.key_down(&event, window, cx);
                    }
                    assert_eq!(terminal.sent, is_sent, "{screen} {keys}");
                });
            });
        }
    }

    #[gpui_kit::test]
    fn an_unsent_draft_can_be_brought_along_when_it_is_only_text(cx: &mut TestAppContext) {
        let unsent = |screen: &str, cursor, cx: &mut TestAppContext| {
            let terminal = shown(&format!("{RULE}\n❯ {screen}\n{RULE}"), cursor, cx);
            terminal.update(cx, |terminal, cx| {
                (terminal.unsent().unwrap(), terminal.take_unsent(cx))
            })
        };
        let (draft, taken) = unsent("oil the hinge\n  and the gate", (2, 14), cx);
        assert_eq!(draft.text, "oil the hinge\nand the gate");
        assert_eq!(taken, Some(draft.text));
        let (draft, taken) = unsent("see [Image #1] here", (1, 21), cx);
        assert!(!draft.is_plain);
        assert_eq!(taken, None);
        let question = shown("  Allow this?\n\n❯ 1. Yes\n  2. No", (2, 3), cx);
        assert!(question.read_with(cx, |question, _| !question.has_prompt()));
    }

    #[gpui_kit::test]
    fn only_what_the_person_typed_or_pasted_counts_as_written(cx: &mut TestAppContext) {
        type Does = fn(&mut Terminal, &mut Window, &mut Context<Terminal>);
        let types: Does = |terminal, window, cx| {
            terminal.replace_text_in_range(None, "men", window, cx);
        };
        let pastes: Does = |terminal, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string("men".to_owned()));
            terminal.paste(cx);
        };
        let is_filled: Does = |terminal, _, cx| terminal.paste_text("men", cx);
        let is_sent: Does = |terminal, _, _| terminal.send();
        let filled = format!("{RULE}\n❯ men\n{RULE}");
        let empty = format!("{RULE}\n❯ \n{RULE}");
        let asks = "  Allow this?\n\n❯ 1. Yes\n  2. No";
        for (screen, cursor, does, times) in [
            (filled.as_str(), (1, 5), &[types][..], 1),
            (&filled, (1, 5), &[pastes], 1),
            (&filled, (1, 5), &[], 0),
            (&filled, (1, 5), &[is_filled], 0),
            (&filled, (1, 5), &[types, is_sent], 0),
            (&empty, (1, 2), &[], 0),
            (&empty, (1, 2), &[types], 0),
            (&empty, (1, 2), &[is_filled, is_sent], 0),
            (asks, (2, 3), &[types], 0),
        ] {
            let terminal = shown(screen, cursor, cx);
            let heard = std::rc::Rc::new(std::cell::Cell::new(0));
            let window = cx.add_empty_window();
            window.update(|window, cx| {
                let count = heard.clone();
                cx.subscribe(&terminal, move |_, event, _| {
                    if matches!(event, crate::terminal::TerminalEvent::Written) {
                        count.set(count.get() + 1);
                    }
                })
                .detach();
                terminal.update(cx, |terminal, cx| {
                    terminal.exit_code = None;
                    for step in does {
                        step(terminal, window, cx);
                    }
                    for _ in 0..2 {
                        let event = KeyDownEvent {
                            keystroke: Keystroke::parse("enter").unwrap(),
                            is_held: false,
                            prefer_character_input: false,
                        };
                        terminal.key_down(&event, window, cx);
                    }
                });
            });
            window.run_until_parked();
            assert_eq!(heard.get(), times, "{screen} {}", does.len());
        }
    }
}
