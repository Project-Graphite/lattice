use super::noted::{Noted, Notes};
use super::write::{saved_away, with_main};
use super::{Screen, resize};
use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Cursor, Dimensions, Grid};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Cell;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::term::{Config, TermMode};
use alacritty_terminal::vte::ansi::{CursorShape, CursorStyle, Processor};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

const HISTORY: usize = 500;

#[derive(Clone, Debug)]
enum Piece {
    Output(Vec<u8>),
    Size(usize, usize),
}

#[derive(Clone, Default)]
struct Heard(Rc<RefCell<Vec<String>>>);

impl EventListener for Heard {
    fn send_event(&self, event: Event) {
        self.0.borrow_mut().push(format!("{event:?}"));
    }
}

fn config(history: usize) -> Config {
    Config {
        scrolling_history: history,
        ..Config::default()
    }
}

struct Window {
    noted: Noted<Heard>,
    parser: Processor,
    heard: Heard,
}

impl Window {
    fn new((columns, lines): (usize, usize), history: usize) -> Self {
        let heard = Heard::default();
        let size = TermSize::new(columns, lines);
        Self {
            noted: Noted::new(&size, config(history), heard.clone()),
            parser: Processor::new(),
            heard,
        }
    }

    fn read(&mut self, whole: &[u8]) {
        self.parser.advance(&mut self.noted, whole);
    }

    fn show_held(&mut self) {
        self.parser.stop_sync(&mut self.noted);
    }
}

fn screen((columns, lines): (usize, usize), history: usize) -> Screen<Heard> {
    Screen::new(
        &TermSize::new(columns, lines),
        config(history),
        Heard::default(),
    )
}

fn window_of(screen: &mut Screen<Heard>, history: usize) -> Window {
    let term = screen.term();
    let mut window = Window::new((term.columns(), term.screen_lines()), history);
    window.read(&screen.snapshot());
    window
}

fn play(screen: &mut Screen<Heard>, window: Option<&mut Window>, piece: &Piece) {
    match piece {
        Piece::Output(bytes) => {
            let whole = screen.feed(bytes);
            if let Some(window) = window {
                window.read(&whole);
            }
        }
        Piece::Size(columns, lines) => {
            let size = || TermSize::new(*columns, *lines);
            screen.resize(size());
            if let Some(window) = window {
                let term = &window.noted.term;
                if (term.columns(), term.screen_lines()) != (*columns, *lines) {
                    window.show_held();
                    window.noted.resize(size());
                }
            }
        }
    }
}

#[derive(Default)]
struct Links(HashMap<String, String>, HashMap<String, String>);

impl Links {
    fn are_same(&mut self, one: &str, other: &str) -> bool {
        if ![one, other].iter().all(|id| id.ends_with("_alacritty")) {
            return one == other;
        }
        let there = self.0.entry(one.to_owned()).or_insert(other.to_owned());
        let back = self.1.entry(other.to_owned()).or_insert(one.to_owned());
        there == other && back == one
    }

    fn cells(&mut self, one: &Cell, other: &Cell) -> bool {
        if one.extra.is_none() && other.extra.is_none() {
            return one == other;
        }
        let looks = |cell: &Cell| (cell.c, cell.fg, cell.bg, cell.flags);
        if looks(one) != looks(other) {
            return false;
        }
        let more = |cell: &Cell| {
            let marks = cell.zerowidth().unwrap_or_default().to_vec();
            let uri = cell.hyperlink().map(|link| link.uri().to_owned());
            (marks, cell.underline_color(), uri)
        };
        more(one) == more(other)
            && one
                .hyperlink()
                .zip(other.hyperlink())
                .is_none_or(|(one, other)| self.are_same(one.id(), other.id()))
    }

    fn cursors(&mut self, name: &str, one: &Cursor<Cell>, other: &Cursor<Cell>) -> Compared {
        let place = |cursor: &Cursor<Cell>| (cursor.point, cursor.input_needs_wrap);
        if place(one) == place(other)
            && one.charsets == other.charsets
            && self.cells(&one.template, &other.template)
        {
            return Ok(());
        }
        Err(format!("{name}: {one:?} / {other:?}"))
    }

    fn grids(&mut self, name: &str, one: &Grid<Cell>, other: &Grid<Cell>) -> Compared {
        let size = |grid: &Grid<Cell>| (grid.columns(), grid.screen_lines(), grid.total_lines());
        same(name, size(one), size(other))?;
        for line in one.topmost_line().0..=one.bottommost_line().0 {
            let (one, other) = (&one[Line(line)], &other[Line(line)]);
            for (at, (one, other)) in one[..].iter().zip(&other[..]).enumerate() {
                if !self.cells(one, other) {
                    return Err(format!("{name} {line},{at}: {one:?} / {other:?}"));
                }
            }
        }
        self.cursors(&format!("{name} cursor"), &one.cursor, &other.cursor)?;
        self.cursors(
            &format!("{name} saved"),
            &one.saved_cursor,
            &other.saved_cursor,
        )
    }
}

type Compared = Result<(), String>;

fn same<T: PartialEq + std::fmt::Debug>(name: &str, one: T, other: T) -> Compared {
    if one == other {
        return Ok(());
    }
    Err(format!("{name}: {one:?} / {other:?}"))
}

fn compare(screen: &mut Screen<Heard>, window: &mut Window) -> Compared {
    screen.show_held();
    window.show_held();
    let (one, other) = (&mut screen.noted, &mut window.noted);
    let mode = *one.term.mode();
    same("mode", mode, *other.term.mode())?;
    let lines = one.term.screen_lines();
    let notes = |notes: &Notes| {
        let (top, bottom) = notes.region.unwrap_or((1, None));
        let bottom = bottom.unwrap_or(lines).min(lines);
        Notes {
            region: Some((top.min(lines + 1), Some(bottom))),
            last: None,
            ..notes.clone()
        }
    };
    same("notes", notes(&one.notes), notes(&other.notes))?;
    let colors = |noted: &Noted<Heard>| {
        (0..259)
            .map(|at| noted.term.colors()[at])
            .collect::<Vec<_>>()
    };
    same("colors", colors(one), colors(other))?;
    let mut links = Links::default();
    links.grids("screen", one.term.grid(), other.term.grid())?;
    if mode.contains(TermMode::ALT_SCREEN) {
        with_main(&mut one.term, |one| {
            with_main(&mut other.term, |other| links.grids("main", one, other))
        })
    } else {
        let (one, other) = (saved_away(&mut one.term), saved_away(&mut other.term));
        links.cursors("alternate saved", &one, &other)
    }
}

fn text(text: &str) -> Piece {
    Piece::Output(text.as_bytes().to_vec())
}

fn probe(screen: &mut Screen<Heard>, window: &mut Window) -> Compared {
    let knows_last = screen.noted.notes.last == window.noted.notes.last;
    let (columns, lines) = (screen.term().columns(), screen.term().screen_lines());
    let narrow = Piece::Size((columns * 2 / 3).max(2), (lines / 2).max(1));
    let first = if knows_last {
        "\x1b[3b.\x1b8"
    } else {
        ".\x1b8"
    };
    for (number, pieces) in [
        vec![text(first), text("Xy\x0eqqq\x0fqqq\tT\tU\r\n")],
        vec![text("Z\n\n\n\x1bM\x1bM\x1b[2L\x1b[P\x1b[@end\r\nend\r\n")],
        vec![text(
            "\x1b[?1049lmain\x1b8Q\x1b[?1049h\x1b8away\x1b[23tn\x1b[23t",
        )],
        vec![
            narrow,
            text("narrow\r\nmore text that goes on and on"),
            Piece::Size(columns + 17, lines + 5),
            text("wide\x1b[?1049l\r\nback"),
        ],
    ]
    .iter()
    .enumerate()
    {
        for piece in pieces {
            play(screen, Some(window), piece);
        }
        compare(screen, window).map_err(|why| format!("probe {number}, {why}"))?;
    }
    Ok(())
}

fn try_cut(
    size: (usize, usize),
    history: usize,
    before: &[Piece],
    change: Option<Piece>,
    after: &[Piece],
) -> Compared {
    let mut screen = screen(size, history);
    for piece in before {
        play(&mut screen, None, piece);
    }
    let mut window = window_of(&mut screen, history);
    compare(&mut screen, &mut window).map_err(|why| format!("at once, {why}"))?;
    for piece in change.iter().chain(after) {
        play(&mut screen, Some(&mut window), piece);
    }
    compare(&mut screen, &mut window).map_err(|why| format!("later, {why}"))?;
    probe(&mut screen, &mut window)
}

fn recording(bytes: &[u8]) -> ((usize, usize), Vec<Piece>) {
    let mut pieces = Vec::new();
    let mut left = bytes;
    while let Some((&kind, more)) = left.split_first() {
        let (length, more) = more.split_first_chunk().unwrap();
        let (body, more) = more.split_at(u32::from_le_bytes(*length) as usize);
        left = more;
        let number = |at| u16::from_le_bytes([body[at], body[at + 1]]).into();
        pieces.push(match kind {
            b'O' => Piece::Output(body.to_vec()),
            _ => Piece::Size(number(0), number(2)),
        });
    }
    match pieces.remove(0) {
        Piece::Size(columns, lines) => ((columns, lines), pieces),
        Piece::Output(_) => panic!("a recording starts with its size"),
    }
}

fn cut_at_difficult_places(bytes: &[u8]) {
    let (size, pieces) = recording(bytes);
    let mut screen = screen(size, HISTORY);
    let mut window = window_of(&mut screen, HISTORY);
    let mut easy = 0;
    for piece in &pieces {
        let steps = match piece {
            Piece::Output(bytes) => bytes
                .iter()
                .map(|&byte| Piece::Output(vec![byte]))
                .collect(),
            Piece::Size(..) => vec![piece.clone()],
        };
        for step in steps {
            let is_text = matches!(&step, Piece::Output(byte) if byte[0] >= b' ')
                && screen.rest().first() != Some(&0x1b);
            let mut next = screen.term().grid().cursor.point;
            next.column += 1;
            play(&mut screen, Some(&mut window), &step);
            if !screen.rest().is_empty() {
                continue;
            }
            let cursor = &screen.term().grid().cursor;
            let is_easy = is_text && cursor.point == next && !cursor.input_needs_wrap;
            easy = if is_easy { easy + 1 } else { 0 };
            if easy % 16 < 2 {
                compare(&mut screen, &mut window).unwrap();
                window = window_of(&mut screen, HISTORY);
                compare(&mut screen, &mut window).unwrap();
            }
        }
    }
}

fn cut_and_go_on(bytes: &[u8], cuts: usize) {
    let (size, pieces) = recording(bytes);
    let total = pieces.iter().map(length).sum::<usize>();
    for cut in 0..cuts {
        let mut place = total * cut / cuts + cut % 7;
        let mut at = 0;
        while place >= length(&pieces[at]) {
            place -= length(&pieces[at]);
            at += 1;
        }
        let (mut before, mut after) = (pieces[..at].to_vec(), pieces[at..].to_vec());
        if let Piece::Output(bytes) = &mut after[0] {
            let later = bytes.split_off(place);
            before.push(Piece::Output(std::mem::replace(bytes, later)));
        }
        let change = (cut % 2 == 1).then_some(Piece::Size(40 + cut * 13 % 90, 5 + cut * 7 % 40));
        if let Err(why) = try_cut(size, HISTORY, &before, change, &after) {
            panic!("cut {cut} of {cuts}: {why}");
        }
    }
}

fn length(piece: &Piece) -> usize {
    match piece {
        Piece::Output(bytes) => bytes.len(),
        Piece::Size(..) => 0,
    }
}

macro_rules! recordings {
    ($($name:ident: $file:literal;)*) => {
        $(mod $name {
            const RECORDED: &[u8] = include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/recordings/",
                $file,
                ".rec"
            ));

            #[test]
            fn is_the_same_at_every_difficult_place() {
                super::cut_at_difficult_places(RECORDED);
            }

            #[test]
            fn is_the_same_at_the_end() {
                super::cut_and_go_on(RECORDED, 24);
            }
        })*
    };
}

recordings! {
    claude: "claude";
    codex: "codex";
    less: "less";
    powershell: "powershell";
    vim: "vim";
}

const MADE_UP: &[(&str, &str)] = &[
    (
        "looks",
        "\x1b[1;2;3;4;7;8;9;31;42mab\x1b[0;4:2;58;5;9mc\x1b[4:3;58:2::1:2:3md\x1b[4:4me\x1b[4:5;95;103mf\
         \x1b[38;5;200;48;2;9;8;7mg\x1b[59;24mh",
    ),
    (
        "cleared with a colour",
        "one\x1b[44m\x1b[K\r\ntwo\x1b[2J\x1b[Hthree\x1b[41m\x1b[3X\r\n\n\n\n\n\n\n\x1b[L\x1b[2S\x1b[42m\x1b[3P",
    ),
    (
        "wrapped",
        "words that go on over the edge of a line and  \x1b[7mover  it\x1b[0m again                      x\r\n\
         twelve chars\x1b[45m that wrap in colour, twice at the least",
    ),
    ("waits at the end", "\r\n12345678901234567890\x1b7\r\n"),
    (
        "waits after a wide one",
        "\u{4e16}\u{754c}\u{4e16}\u{754c}\u{4e16}\u{754c}\u{4e16}\u{754c}\u{4e16}\u{754c}\x1b[3b",
    ),
    ("waits after a mark", "1234567890123456789e\u{301}\x1b[K"),
    (
        "wide at the edge",
        "1234567890123456789\u{4e16}\u{754c}\r\n\x1b[31m123456789012345678\u{4e16}\x1b[mx",
    ),
    (
        "broken wide ones",
        "\u{4e16}\u{754c}\u{4e16}\x1b[2G\x1b[P\x1b[4G\x1b[@\x1b[6Gx\r\n1234567890123456\u{4e16}\u{754c}\x1b[3G\x1b[@\r\n\
         1234567890123456789\u{4e16}\x1b[A\x1b[5G\x1b[2P",
    ),
    (
        "a lone half at the edge",
        "\x1b[18G\u{4e16}\x1b[18G\x1b[X\x1b[@\u{4e16}",
    ),
    (
        "no width",
        "e\u{301}a\u{308}\u{323}\u{1f468}\u{200d}\u{1f4bb}\u{2764}\u{fe0f}\r\n\u{301}x",
    ),
    (
        "tabs",
        "\ta\tb\x1b[5G\x1bH\x1b[9G\x1b[g\r\tc\td\x1b[3g\x1b[13G\x1bH\r\te\t\t\tf",
    ),
    (
        "saved cursors",
        "a\x1b[31m\x1b7\x1b[5;5Hb\x1b[?1049hc\x1b[44m\x1b[3;3H\x1b7\x1b[Hd\x1b[?1049le\x1b8f\x1b[?1049h\x1b8g",
    ),
    (
        "both screens",
        "one\r\ntwo\r\n\n\n\n\n\nthree\x1b[?1049h\x1b[42m\x1b[2J\x1b[4;4Hfull 12345678901234567890\x1b[K",
    ),
    (
        "region",
        "\x1b[2;4r\x1b[4;1Ha\r\nb\r\nc\x1b[?6h\x1b[2;2Hd\x1b7\r\n\n\ne\x1bM\x1bM\x1bM",
    ),
    (
        "outside its region",
        "\x1b[H\x1b7\x1b[3;5r\x1b[?6h\x1b8top\n",
    ),
    (
        "waits outside its region",
        "\x1b[3;5r\x1b[?6h\x1b812345678901234567890",
    ),
    (
        "character sets",
        "\x1b(0lqk\x1b(Bx\x1b)0\x0elqqqk\x1b7\x0fq\x1b*0\x1b+0\x0eqqq\x1b8x",
    ),
    (
        "modes",
        "\x1b[?1h\x1b[?1000h\x1b[?1002h\x1b[?1006h\x1b[?1004h\x1b[?2004h\x1b=\x1b[4h\x1b[20h\x1b[?25l\x1b[?7l\
         \x1b[?1007l\x1b[?1042l\x1b[?1003h\x1b[?1005h\x1b[Hab\x1b[Hc\x1b[?9001h",
    ),
    (
        "titles",
        "\x1b[22t\x1b]0;one\x07\x1b[22;0t\x1b]2;two; three\x1b\\\x1b[22t\x1b]2;\x07\x1b[23t\x1b[23t",
    ),
    (
        "colours",
        "\x1b]4;1;#102030;200;rgb:ff/00/80\x07\x1b]10;#ffffff;#000000;#ff0000\x1b\\\x1b[31mx\x1b]104;1\x07\x1b]110\x07",
    ),
    (
        "cursor",
        "\x1b[1 q\x1b[4 q\x1b[5 q\x1b[0 q\x1b[?12h\x1b]50;CursorShape=1\x07\x1b[?12l\x1b[?12$p",
    ),
    (
        "links",
        "\x1b]8;;https://a.example/;b\x07one\x1b[1m two\x1b]8;id=x;file:///c:/y\x1b\\three over the edge\x1b]8;;\x07\
         \x1b]8;;lattice:1;1;C%3A%5C;;\x07PS>\x1b]8;;lattice:1\x07ls\x1b]8;;\x07\r\n",
    ),
    (
        "a held picture",
        "a\x1b[?2026h\x1b[31mb\r\nc\x1b[?2026h\x1b[2Jd\x1b[?2026le\x1b[?25;2026hf",
    ),
    (
        "odd codes",
        "a\x1b[3\r1mb\x1b[12\x18c\x1bP1;2|device \x07 string\x1b\\d\x1b_application\x1b\\e\x1bPq\x1b[32mf\x1b[1;2:3;<m\
         g\x1b]0;cut\x18h\x1b[!p\x1b#3i\x1b\x1b[33mj\x1b]2;x\x1b[34mk\x7f\u{85}",
    ),
    (
        "repeats",
        "ab\x1b[3b\u{4e16}\x1b[2b\x1b(0q\x1b[2b\x1b[2J\x1b[H\x1b[2b",
    ),
    (
        "pattern and reset",
        "\x1b#8\x1b[?3h\x1b#8\x1b[31mx\x1bcy\x1b[3J\x1b[1J",
    ),
];

const CHANGES: [Option<Piece>; 4] = [
    Some(Piece::Size(9, 3)),
    Some(Piece::Size(33, 9)),
    Some(Piece::Size(20, 2)),
    Some(Piece::Size(2, 1)),
];

#[test]
fn made_up_output_is_the_same_wherever_it_is_cut() {
    for (name, bytes) in MADE_UP.iter().map(|(name, text)| (name, text.as_bytes())) {
        for cut in 0..=bytes.len() {
            for change in [None, CHANGES[cut % 4].clone()] {
                let [before, after] = [&bytes[..cut], &bytes[cut..]]
                    .map(|part| vec![Piece::Output(part.to_vec()), text("\r\nmore\r\n\n\n")]);
                if let Err(why) = try_cut((20, 6), 9, &before[..1], change.clone(), &after) {
                    panic!("{name}, cut at {cut}, then {change:?}: {why}");
                }
            }
        }
    }
}

#[test]
fn broken_characters_are_the_same_wherever_they_are_cut() {
    let bytes = b"a\xe2\x94\xc3\x28\xf0\x9f\x98\x80\xff\xe2\x94\x1b[31mb\xf0\x9f\xe2\x94\x80\xc2\x9b1mc\xf0\xf0\x9fd";
    let mut plain = Window::new((20, 6), 9);
    plain.read(bytes);
    for cut in 0..=bytes.len() {
        let mut screen = screen((20, 6), 9);
        play(&mut screen, None, &Piece::Output(bytes[..cut].to_vec()));
        let mut window = window_of(&mut screen, 9);
        for byte in &bytes[cut..] {
            play(&mut screen, Some(&mut window), &Piece::Output(vec![*byte]));
        }
        compare(&mut screen, &mut window).unwrap();
        assert!(screen.rest().is_empty());
        let whole = plain.noted.term.grid();
        let row = |grid: &Grid<Cell>| {
            (0..20)
                .map(|at| grid[Line(0)][Column(at)].c)
                .collect::<String>()
        };
        assert_eq!(row(screen.term().grid()), row(whole));
    }
}

#[test]
fn only_whole_pieces_are_passed_on() {
    let mut screen = screen((20, 6), 9);
    let mut passed = |bytes: &str| String::from_utf8(screen.feed(bytes.as_bytes()).into()).unwrap();
    assert_eq!(passed("one\x1b[3"), "one");
    assert_eq!(passed("1"), "");
    assert_eq!(passed("mtwo\x1b]2;ti"), "\x1b[31mtwo");
    assert_eq!(passed("tle\x1b"), "");
    assert_eq!(passed("\\three"), "\x1b]2;title\x1b\\three");
    assert_eq!(passed("\x1bP1q a long picture"), "");
    assert_eq!(passed(" that goes on"), "");
    assert_eq!(passed("\x1b\\four"), "\x1bP1q\x1b\\four");
    assert!(screen.rest().is_empty());
}

#[test]
fn a_window_in_use_takes_a_snapshot() {
    for (_, now) in MADE_UP {
        for (_, was) in MADE_UP {
            let mut screen = screen((20, 6), 9);
            play(&mut screen, None, &text(now));
            let mut window = Window::new((24, 5), 9);
            window.read(b"\x1b[43m\x1b[2J\x1b[?1049h\x1b[2J");
            window.read(was.as_bytes());
            window.show_held();
            resize(&mut window.noted.term, TermSize::new(20, 6));
            window.noted.notes = Notes::default();
            window.parser = Processor::new();
            window.read(&screen.snapshot());
            compare(&mut screen, &mut window).unwrap();
            probe(&mut screen, &mut window).unwrap();
        }
    }
}

#[test]
fn a_snapshot_asks_nothing_and_tells_the_title() {
    for (name, output) in MADE_UP {
        let mut screen = screen((20, 6), 9);
        play(&mut screen, None, &text(output));
        let window = window_of(&mut screen, 9);
        let heard = window.heard.0.borrow();
        let is_harmless = |event: &&String| {
            [
                "Title",
                "ResetTitle",
                "CursorBlinkingChange",
                "MouseCursorDirty",
            ]
            .iter()
            .any(|name| event.starts_with(name))
        };
        assert_eq!(
            heard.iter().find(|event| !is_harmless(event)),
            None,
            "{name}"
        );
        let told = heard.iter().rfind(|event| event.contains("Title")).unwrap();
        let title = screen.noted.notes.title.as_ref();
        assert_eq!(
            told,
            &title.map_or("ResetTitle".to_owned(), |title| format!("Title({title})"))
        );
    }
}

#[test]
fn held_output_shows_on_time_or_when_asked() {
    let mut screen = screen((20, 6), 9);
    assert_eq!(screen.holds_until(), None);
    screen.feed(b"a\x1b[?2026hb");
    assert!(screen.holds_until().is_some());
    assert_eq!(screen.term().grid()[Line(0)][Column(1)].c, ' ');
    screen.show_held();
    assert_eq!(screen.holds_until(), None);
    assert_eq!(screen.term().grid()[Line(0)][Column(1)].c, 'b');
}

#[test]
fn changed_settings_are_kept() {
    let mut screen = screen((20, 3), 9);
    screen.feed("line\r\n".repeat(20).as_bytes());
    let changed = Config {
        default_cursor_style: CursorStyle {
            shape: CursorShape::Beam,
            blinking: false,
        },
        ..config(4)
    };
    screen.configure(changed.clone());
    screen.feed(b"\x1b[?12h");
    let mut window = Window::new((20, 3), 9);
    window.noted.configure(changed);
    window.read(&screen.snapshot());
    compare(&mut screen, &mut window).unwrap();
    assert_eq!(screen.term().grid().total_lines(), 7);
    assert_eq!(window.noted.term.cursor_style().shape, CursorShape::Beam);
}

struct Random(u64);

impl Random {
    fn below(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as usize % most
    }

    fn piece(&mut self, columns: usize, lines: usize) -> Piece {
        let mut n = |most| self.below(most);
        let one_of = |all: &str, at: usize| {
            let all = all.split(' ').collect::<Vec<_>>();
            all[at % all.len()].to_owned()
        };
        text(&match n(40) {
            0..=3 => one_of(
                "ls agent x 0123456789 gr\u{fc}n \u{2500}\u{2502} \u{4e16}",
                n(7),
            ),
            4 => " ".repeat(1 + n(columns)),
            5 => "a long line that wraps ".repeat(1 + n(4)),
            6 => "\u{4e16}\u{754c}".repeat(1 + n(columns)),
            7 => one_of(
                "e\u{301} \u{1f44d} \u{1f468}\u{200d}\u{1f4bb} a\u{308}\u{323}",
                n(4),
            ),
            8..=10 => "\r\n".to_owned(),
            11 => one_of(
                "\r \x08 \t \x0b \x1bM \x1bE \x1bH \x1b[g \x1b[3g \x1b[Z \x1b[I",
                n(11),
            ),
            12 | 13 => format!("\x1b[{};{}H", 1 + n(lines + 1), 1 + n(columns + 1)),
            14 => format!("\x1b[{}{}", 1 + n(5), one_of("A B C D E F G d", n(8))),
            15..=17 => format!(
                "\x1b[{}m",
                one_of(
                    "0 1 2 3 4 7 8 9 22 24 27 31 39 44 49 97 100 4:3 58;5;9 59 38;5;77 48;2;1;2;3",
                    n(22)
                )
            ),
            18 | 19 => format!("\x1b[{}{}", n(4), one_of("J K", n(2))),
            20..=22 => format!("\x1b[{}{}", 1 + n(5), one_of("@ P X L M S T", n(7))),
            23 => one_of(
                "\x1b]8;;https://a.example\x07 \x1b]8;id=q;b:\x07 \x1b]8;;\x07",
                n(3),
            ),
            24 | 25 => one_of("\x1b[?1049h \x1b[?1049l", n(2)),
            26 | 27 => one_of("\x1b7 \x1b8", n(2)),
            28 => format!("\x1b[{};{}r", n(lines + 2), n(lines + 2)),
            29 => one_of(
                "\x1b[?6h \x1b[?6l \x1b[?7l \x1b[?7h \x1b[4h \x1b[4l \x1b[20h \x1b[?25l",
                n(8),
            ),
            30 => one_of("\x1b(0qx \x1b(Bqx \x1b)0 \x0eqx \x0fqx", n(5)),
            31 => one_of("\x1b]2;a\x07 \x1b]2;b\x07 \x1b[22t \x1b[23t", n(4)),
            32 => one_of(
                "\x1b]4;7;#1080ff\x07 \x1b]11;#102030\x07 \x1b]104\x07 \x1b]111\x07",
                n(4),
            ),
            33 => one_of("\x1b[?2026h \x1b[?2026l", n(2)),
            34 => format!("\x1b[1;{columns}H\u{4e16}"),
            35 => format!("\x1b[{lines};{columns}Hab"),
            36 => one_of("\x1b#8 \x1bc \x1b[?3h \x1b[?12h", n(4)),
            _ => return Piece::Size(2 + n(40), 1 + n(16)),
        })
    }
}

fn random_programs(seed: u64, count: usize) -> Vec<String> {
    let mut random = Random(seed);
    let mut wrong = Vec::new();
    for _ in 0..count {
        let size = (2 + random.below(40), 1 + random.below(14));
        let (mut columns, mut lines) = size;
        let pieces = (0..5 + random.below(60))
            .map(|_| {
                let piece = random.piece(columns, lines);
                if let Piece::Size(new_columns, new_lines) = piece {
                    (columns, lines) = (new_columns, new_lines);
                }
                piece
            })
            .collect::<Vec<_>>();
        let (before, after) = pieces.split_at(random.below(pieces.len()));
        let history = [0, 7, 40][random.below(3)];
        if let Err(why) = try_cut(size, history, before, None, after) {
            wrong.push(format!("{size:?} {history} {before:?} | {after:?}: {why}"));
        }
    }
    wrong
}

#[test]
fn random_programs_are_the_same_wherever_they_are_cut() {
    assert_eq!(random_programs(20_261_229, 2_000), Vec::<String>::new());
}
