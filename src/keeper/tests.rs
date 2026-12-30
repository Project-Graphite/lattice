use super::client::{Keeper, Line, News};
use super::outside::{Choice, Outside, Question};
use super::pipe::Pipe;
use super::proof::Held;
use super::serve::{ALONE_FOR, Left, Next, ends, run};
use super::start::Place;
use super::wire::{
    Attach, Ended, Goodbye, Hello, LEVEL, Listed, Look, MOST_AT_ONCE, PROTOCOL, Return, Screen,
    Size, Start, Welcome, ask, put, taken, tell,
};
use crate::mailbox::locked;
use crate::screen::resize;
use crate::system::is_running;
use crate::terminal::config;
use alacritty_terminal::Term;
use alacritty_terminal::event::VoidListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Point};
use alacritty_terminal::vte::ansi::Processor;
use std::io;
use std::path::{Path, PathBuf};
use std::prelude::v1::test;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SIZE: Size = Size {
    columns: 80,
    lines: 24,
    cell_width: 8,
    cell_height: 16,
};
pub const SOON: Duration = Duration::from_millis(300);
const LIMIT: Duration = Duration::from_secs(20);

pub struct Home {
    pub data: PathBuf,
    pub keeper: Keeper,
}

#[derive(Default)]
struct Around {
    data: PathBuf,
    is_ending: AtomicBool,
    is_open: AtomicBool,
    started: Mutex<Vec<PathBuf>>,
    asked: Mutex<Vec<Question>>,
    choice: Mutex<Option<Choice>>,
}

impl Outside for Arc<Around> {
    fn is_ending(&self) -> bool {
        self.is_ending.load(SeqCst)
    }

    fn is_open(&self) -> bool {
        self.is_open.load(SeqCst)
    }

    fn start(&self, program: &Path) -> io::Result<()> {
        locked(&self.started).push(program.to_owned());
        Ok(())
    }

    fn another_brings_back(&self, level: u32) -> bool {
        Keeper::looking(&self.data).holds_above(level)
    }

    fn count(&self) -> usize {
        3
    }

    fn stop_all(&self) {}

    fn ask(&self, question: Question, _: &dyn Fn() -> bool) -> Option<Choice> {
        locked(&self.asked).push(question);
        locked(&self.choice).take()
    }
}

fn begin(place: &Place, waits: Duration, outside: Option<Arc<Around>>) -> io::Result<()> {
    let place = place.clone();
    std::thread::spawn(move || {
        let outside = outside.as_ref().map(|outside| outside as &dyn Outside);
        run(&place, waits, outside).unwrap();
    });
    Ok(())
}

fn quiet() -> Option<Arc<Around>> {
    let quiet = Around {
        is_ending: true.into(),
        ..Around::default()
    };
    Some(quiet.into())
}

fn begin_quietly(place: &Place) -> io::Result<()> {
    begin(place, SOON, quiet())
}

fn begin_patiently(place: &Place) -> io::Result<()> {
    begin(place, LIMIT, quiet())
}

impl Home {
    pub fn new(name: &str) -> Self {
        Self::started_by(name, begin_quietly)
    }

    pub fn patient(name: &str) -> Self {
        Self::started_by(name, begin_patiently)
    }

    fn started_by(name: &str, start: fn(&Place) -> io::Result<()>) -> Self {
        let data = std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&data).ok();
        std::fs::create_dir_all(&data).unwrap();
        let keeper = Keeper::started_by(&data, start);
        Self { data, keeper }
    }

    pub fn until(&self, what: &str, ready: impl Fn(&Self) -> bool) {
        let started = Instant::now();
        while !ready(self) {
            assert!(started.elapsed() < LIMIT, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn hang(&self) -> impl Sized {
        Place::new(&self.data).hold().unwrap().unwrap()
    }

    pub fn leave(self) {
        self.keeper.goodbye(true);
        self.until("the keeper's end", |home| !home.keeper.is_there());
        self.until("an empty folder", |home| {
            std::fs::remove_dir_all(&home.data).is_ok()
        });
    }

    pub fn open(&self, id: &str, start: Option<Start>) -> Seen {
        let seen = Arc::new(Mutex::new(Shown::new()));
        let told = seen.clone();
        let line = self.keeper.open(id.to_owned(), start, move |news| {
            locked(&told).hear(news);
        });
        Seen { line, seen }
    }

    fn greeted(&self, token: Option<&str>) -> io::Result<Pipe> {
        let place = Place::new(&self.data);
        if !place.is_held() {
            begin_quietly(&place)?;
        }
        self.until("a keeper", |_| place.file().is_file());
        let known = std::fs::read_to_string(place.file())?;
        let mut lines = known.lines();
        let pipe = Pipe::connect(lines.next().unwrap(), SOON)?;
        let hello = Hello {
            protocol: PROTOCOL,
            token: token.or(lines.next()).unwrap().to_owned(),
        };
        pipe.send(ask::HELLO, &put(&hello)?, SOON)?;
        let (kind, _) = pipe.receive(Some(LIMIT), 4096)?;
        assert_eq!(kind, tell::WELCOME);
        Ok(pipe)
    }

    fn newer(&self) -> Place {
        let mut newer = Place::new(&self.data);
        newer.level += 1;
        newer
    }

    fn around(&self, place: &Place) -> Arc<Around> {
        let around = Arc::new(Around {
            data: self.data.clone(),
            ..Around::default()
        });
        begin(place, SOON, Some(around.clone())).unwrap();
        self.until("a keeper", |_| place.file().is_file());
        around
    }

    fn arrives(&self, pid: u32, program: Option<&str>) -> Pipe {
        let pipe = self.greeted(None).unwrap();
        let told = put(&Return {
            pid,
            program: program.map(PathBuf::from),
            is_needed: program.is_some(),
        });
        let told = told.unwrap();
        pipe.send(ask::RETURN, &told, LIMIT).unwrap();
        assert_eq!(pipe.receive(Some(LIMIT), 4096).unwrap().0, tell::DONE);
        pipe
    }

    pub fn begins(&self, start: &Start) {
        let pipe = self.greeted(None).unwrap();
        pipe.send(ask::START, &put(start).unwrap(), LIMIT).unwrap();
        assert_eq!(pipe.receive(Some(LIMIT), 4096).unwrap().0, tell::STARTED);
    }

    fn attaches(&self, id: &str) -> (Pipe, u8) {
        let pipe = self.greeted(None).unwrap();
        let id = id.to_owned();
        pipe.send(ask::ATTACH, &put(&Attach { id }).unwrap(), LIMIT)
            .unwrap();
        let (kind, _) = pipe.receive(Some(LIMIT), MOST_AT_ONCE).unwrap();
        (pipe, kind)
    }

    pub fn crashes_while_loading(&self, id: &str, pid: u32) {
        let _lattice = self.arrives(pid, Some("lattice"));
        assert_eq!(self.attaches(id).1, tell::SCREEN);
    }
}

pub struct Shown {
    term: Term<VoidListener>,
    parser: Processor,
    screen: Option<Screen>,
    screens: usize,
    ended: Option<Ended>,
    is_gone: bool,
    is_refused: bool,
}

impl Shown {
    fn new() -> Self {
        Self {
            term: Term::new(config(10_000, Default::default()), &SIZE, VoidListener),
            parser: Processor::new(),
            screen: None,
            screens: 0,
            ended: None,
            is_gone: false,
            is_refused: false,
        }
    }

    fn hear(&mut self, news: News) {
        match news {
            News::Screen(head, text) => {
                resize(&mut self.term, head.size);
                self.parser = Processor::new();
                self.parser.advance(&mut self.term, &text);
                self.ended.clone_from(&head.ended);
                self.screen = Some(head);
                self.screens += 1;
            }
            News::Output(bytes) => self.parser.advance(&mut self.term, &bytes),
            News::Shown => self.parser.stop_sync(&mut self.term),
            News::Size(size) => {
                self.parser.stop_sync(&mut self.term);
                resize(&mut self.term, size);
            }
            News::Ended(ended) => self.ended = Some(ended),
            News::Gone => self.is_gone = true,
            News::NotStarted => self.is_refused = true,
            News::Silent | News::Answers | News::Withheld => {}
        }
    }

    fn text(&self) -> String {
        let last = Point::new(self.term.bottommost_line(), self.term.last_column());
        let first = Point::new(self.term.topmost_line(), Column(0));
        self.term.bounds_to_string(first, last)
    }

    pub fn has_prompt(&self) -> bool {
        self.text().trim_end().ends_with('>')
    }

    fn shows(&self, text: &str) -> bool {
        self.text().contains(text)
    }
}

pub struct Seen {
    pub line: Line,
    seen: Arc<Mutex<Shown>>,
}

impl Seen {
    pub fn until(&self, what: &str, ready: impl Fn(&Shown) -> bool) {
        let started = Instant::now();
        while !ready(&locked(&self.seen)) {
            assert!(
                started.elapsed() < LIMIT,
                "{what}: {}",
                locked(&self.seen).text()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn text(&self) -> String {
        locked(&self.seen).text()
    }

    fn pid(&self) -> u32 {
        locked(&self.seen).screen.as_ref().unwrap().pid
    }
}

fn start(id: &str, args: &[&str]) -> Start {
    Start {
        id: id.to_owned(),
        program: "cmd.exe".to_owned(),
        args: args.iter().map(|&arg| arg.to_owned()).collect(),
        cwd: Some(std::env::temp_dir()),
        env: std::env::vars().collect(),
        size: SIZE,
        look: Look {
            history: 10_000,
            ..Look::default()
        },
        note: String::new(),
    }
}

pub fn typing(id: &str) -> Start {
    start(id, &["/q", "/k", "prompt $G"])
}

#[test]
fn a_terminal_goes_on_without_its_window_and_comes_back_with_the_same_screen() {
    let home = Home::new("keeper-returns");
    let first = home.open("one", Some(typing("one")));
    first.line.input(b"echo fir^st\r");
    first.until("the answer", |shown| shown.shows("first"));
    first.line.input(b"echo ha^lf");
    first.until("the half line", |shown| shown.shows("ha^lf"));
    let (text, pid) = (first.text(), first.pid());
    first.line.let_go();
    home.keeper.goodbye(false);
    std::thread::sleep(2 * SOON);
    let second = home.open("one", None);
    second.until("the screen", |shown| shown.screens == 1);
    assert_eq!(second.text(), text);
    assert_eq!(second.pid(), pid);
    second.line.input(b"\r");
    second.until("the rest of the line", |shown| {
        shown.text().lines().any(|line| line == "half")
    });
    home.leave();
    assert!(!is_running(pid));
}

#[test]
fn a_new_size_reaches_the_window_at_the_same_place_in_the_output() {
    let home = Home::new("keeper-sizes");
    let first = home.open("one", Some(typing("one")));
    first.until("the shell", |shown| shown.shows(">"));
    first.line.input(
        b"for /l %i in (1,1,400) do @echo %i a line that is longer than forty columns are\r",
    );
    for columns in [40, 61, 100, 37, 80, 52] {
        first.line.resize(Size { columns, ..SIZE });
        std::thread::sleep(Duration::from_millis(15));
    }
    first.line.input(b"echo do^ne\r");
    first.until("the end and the next prompt", |shown| {
        shown.shows("done") && shown.has_prompt() && shown.term.columns() == 52
    });
    let text = first.text();
    first.line.let_go();
    let second = home.open("one", None);
    second.until("the screen", |shown| shown.screens == 1);
    assert_eq!(second.text(), text);
    home.leave();
}

#[test]
fn a_reader_that_stops_or_is_slow_loses_nothing_and_holds_nobody_up() {
    let home = Home::new("keeper-readers");
    let line = "0123456789".repeat(7) + "\r\n";
    std::fs::write(home.data.join("long.txt"), line.repeat(20_000)).unwrap();
    let long = Start {
        cwd: Some(home.data.clone()),
        ..start("one", &["/q", "/k", "type long.txt & echo fini^shed"])
    };
    let pipe = home.greeted(None).unwrap();
    pipe.send(ask::START, &put(&long).unwrap(), LIMIT).unwrap();
    assert_eq!(pipe.receive(Some(LIMIT), 4096).unwrap().0, tell::STARTED);
    let id = "one".to_owned();
    pipe.send(ask::ATTACH, &put(&Attach { id }).unwrap(), LIMIT)
        .unwrap();
    let other = home.open("two", Some(typing("two")));
    other.line.input(b"echo oth^er\r");
    other.until("the other terminal", |shown| shown.shows("other"));
    let seen = Arc::new(Mutex::new(Shown::new()));
    let told = seen.clone();
    let waits = AtomicUsize::new(100);
    let line = home.keeper.open("one".to_owned(), None, move |news| {
        if waits
            .try_update(SeqCst, SeqCst, |left| left.checked_sub(1))
            .is_ok()
        {
            std::thread::sleep(Duration::from_millis(5));
        }
        locked(&told).hear(news);
    });
    let slow = Seen { line, seen };
    slow.until("the last line and the next prompt", |shown| {
        shown.shows("finished") && shown.has_prompt()
    });
    let text = slow.text();
    slow.line.let_go();
    let again = home.open("one", None);
    again.until("the screen", |shown| shown.screens == 1);
    assert_eq!(again.text(), text);
    drop(pipe);
    home.leave();
}

#[test]
fn a_program_that_ends_at_once_still_shows_what_it_wrote() {
    let home = Home::new("keeper-quick");
    let quick = home.open("one", Some(start("one", &["/c", "echo quick& exit 3"])));
    quick.until("the end", |shown| shown.ended.is_some());
    assert!(locked(&quick.seen).shows("quick"));
    assert_eq!(locked(&quick.seen).ended.as_ref().unwrap().code, 3);
    quick.line.seen();
    quick.line.end();
    home.keeper.goodbye(false);
    home.until("a keeper that ends by itself", |home| {
        !home.keeper.is_there()
    });
    assert!(!Place::new(&home.data).file().exists());
    home.leave();
}

#[test]
fn a_finished_terminal_still_follows_its_window() {
    let home = Home::new("keeper-ended-size");
    let first = home.open("one", Some(start("one", &["/c", "echo a line of apples"])));
    first.until("the end", |shown| shown.ended.is_some());
    first.line.resize(Size {
        columns: 40,
        ..SIZE
    });
    first.until("the new size", |shown| shown.term.columns() == 40);
    first.line.let_go();
    let second = home.open("one", None);
    second.until("the screen", |shown| shown.screens == 1);
    let shown = locked(&second.seen);
    assert!(shown.term.columns() == 40 && shown.shows("a line of apples"));
    drop(shown);
    home.leave();
}

#[test]
fn a_terminal_that_is_stopped_or_closed_before_its_start_never_starts() {
    let home = Home::new("keeper-never-starts");
    for ends in [Line::stop, Line::end] {
        let (go, waits) = channel();
        let seen = Arc::new(Mutex::new(Shown::new()));
        let told = seen.clone();
        let line = home.keeper.open_after(
            move || waits.recv().unwrap(),
            "one".to_owned(),
            Some(typing("one")),
            move |news| locked(&told).hear(news),
        );
        let seen = Seen { line, seen };
        ends(&seen.line);
        go.send(()).unwrap();
        seen.until("an answer", |shown| {
            shown.is_refused || shown.screen.is_some()
        });
        assert!(locked(&seen.seen).is_refused);
        assert!(home.keeper.list().unwrap().is_empty());
    }
    home.leave();
}

#[test]
fn a_tab_that_closes_ends_its_program_though_the_connection_breaks() {
    let home = Home::new("keeper-closes");
    for at in 0..12 {
        let id = format!("one-{at}");
        let seen = home.open(&id, Some(typing(&id)));
        seen.until("the shell", |shown| shown.has_prompt());
        if at % 2 == 0 {
            seen.line.again();
        }
        seen.line.end();
    }
    home.until("the end of all", |home| {
        home.keeper.list().unwrap().is_empty()
    });
    home.leave();
}

#[test]
fn a_program_that_ended_without_a_window_waits_until_its_end_was_seen() {
    let home = Home::new("keeper-ended-away");
    let args = ["/q", "/c", "echo ready& pause>nul& echo bye& exit 5"];
    let first = home.open("one", Some(start("one", &args)));
    first.until("the program", |shown| shown.shows("ready"));
    first.line.let_go();
    let pipe = home.greeted(None).unwrap();
    let id = "one".to_owned();
    pipe.send(ask::ATTACH, &put(&Attach { id }).unwrap(), LIMIT)
        .unwrap();
    pipe.send(ask::INPUT, b"x", LIMIT).unwrap();
    drop(pipe);
    home.until("the program's end", |home| {
        home.keeper.list().unwrap()[0].ended.is_some()
    });
    std::thread::sleep(2 * SOON);
    assert!(home.keeper.is_there());
    let second = home.open("one", None);
    second.until("the screen", |shown| shown.screens == 1);
    assert!(locked(&second.seen).shows("bye"));
    assert_eq!(locked(&second.seen).ended.as_ref().unwrap().code, 5);
    second.line.seen();
    second.line.end();
    home.keeper.goodbye(false);
    home.until("a keeper that ends by itself", |home| {
        !home.keeper.is_there()
    });
    home.leave();
}

#[test]
fn a_known_id_is_never_started_twice_and_an_unknown_one_is_gone() {
    let home = Home::new("keeper-ids");
    let first = home.open("one", Some(typing("one")));
    first.until("the shell", |shown| shown.shows(">"));
    let twice = home.open("one", Some(typing("one")));
    twice.until("the refusal", |shown| shown.is_refused);
    let unknown = home.open("two", None);
    unknown.until("the loss", |shown| shown.is_gone);
    assert_eq!(home.keeper.list().unwrap().len(), 1);
    first.line.end();
    home.until("the closed terminal's end", |home| {
        home.keeper.list().unwrap().is_empty()
    });
    home.leave();
}

#[test]
fn only_the_token_opens_a_keeper() {
    let home = Home::new("keeper-token");
    let first = home.open("one", Some(typing("one")));
    first.until("the shell", |shown| shown.shows(">"));
    assert!(home.greeted(Some("0")).is_err());
    assert!(home.greeted(None).is_ok());
    home.leave();
}

#[test]
fn a_test_copys_keeper_ends_after_its_lattice_even_with_a_terminal() {
    let mut home = Home::new("keeper-test-copy");
    home.keeper = Keeper::started_by(&home.data, |place| begin(place, SOON, None));
    let first = home.open("one", Some(typing("one")));
    first.until("the shell", |shown| shown.shows(">"));
    let pid = first.pid();
    first.line.let_go();
    home.keeper.goodbye(false);
    let known = Keeper::looking(&home.data);
    home.until("the end though someone looks", |home| {
        known.count();
        !home.keeper.is_there()
    });
    assert!(!is_running(pid));
    home.leave();
}

#[test]
fn a_keeper_ends_when_nothing_needs_it() {
    let waits = Duration::from_secs(30);
    let early = Duration::from_secs(29);
    assert!(ends(waits, waits, false, false));
    assert!(!ends(early, waits, false, false));
    assert!(!ends(10 * waits, waits, true, false));
    assert!(ends(waits, waits, true, true));
    assert!(!ends(early, waits, true, true));
}

#[test]
fn a_lattice_that_is_gone_comes_back_after_a_crash_and_is_waited_for_after_a_goodbye() {
    let waits = ALONE_FOR;
    let left = |alone, has_crashed| Left {
        alone: Duration::from_secs(alone),
        is_open: false,
        is_needed: false,
        holds: true,
        has_crashed,
        can_bring_back: true,
    };
    let more = |seconds| Next::Waits(Some(Duration::from_secs(seconds)));
    assert_eq!(left(0, true).next(waits, false), more(2));
    assert_eq!(left(2, true).next(waits, false), Next::BringsBack);
    assert_eq!(left(2, false).next(waits, false), more(28));
    assert_eq!(left(30, false).next(waits, false), Next::BringsBack);
    assert_eq!(left(2, true).next(waits, true), more(28));
    assert_eq!(left(30, true).next(waits, true), Next::Ends);
    let not_its_own = Left {
        can_bring_back: false,
        ..left(90, true)
    };
    assert_eq!(not_its_own.next(waits, false), Next::Waits(None));
    let is_back = Left {
        is_open: true,
        ..left(90, true)
    };
    assert_eq!(is_back.next(waits, false), Next::Waits(None));
    let spare = Left {
        is_open: true,
        holds: false,
        ..left(30, false)
    };
    assert_eq!(spare.next(waits, false), Next::Ends);
}

#[test]
fn a_crashed_lattice_is_started_once_and_then_only_when_asked_to() {
    let home = Home::new("keeper-brings-back");
    let around = home.around(&Place::new(&home.data));
    let starts = |count: usize| {
        home.until("a start", |_| locked(&around.started).len() == count);
    };
    let first = home.arrives(1, Some("lattice"));
    home.begins(&typing("one"));
    drop(first);
    starts(1);
    assert_eq!(locked(&around.started)[0], Path::new("lattice"));
    let second = home.arrives(2, Some("lattice"));
    std::thread::sleep(3 * SOON);
    let asked = locked(&around.asked).len();
    drop(second);
    home.until("the question", |_| locked(&around.asked).len() > asked);
    assert_eq!(locked(&around.asked)[asked], Question::Closed(3));
    assert_eq!(locked(&around.started).len(), 1);
    *locked(&around.choice) = Some(Choice::Goes);
    starts(2);
    *locked(&around.choice) = Some(Choice::Stops);
    home.until("the end", |home| !home.keeper.is_there());
    assert_eq!(locked(&around.started).len(), 2);
    home.leave();
}

#[test]
fn a_lattice_that_shows_nothing_of_a_keeper_is_told_apart_from_none() {
    let home = Home::new("keeper-not-shown");
    let around = home.around(&Place::new(&home.data));
    around.is_open.store(true, SeqCst);
    let first = home.arrives(1, Some("lattice"));
    home.begins(&typing("one"));
    drop(first);
    home.until("the question", |_| !locked(&around.asked).is_empty());
    assert_eq!(locked(&around.asked)[..], [Question::NotShown(3)]);
    std::thread::sleep(4 * SOON);
    assert_eq!(locked(&around.asked).len(), 1);
    assert!(locked(&around.started).is_empty());
    *locked(&around.choice) = Some(Choice::Stops);
    around.is_open.store(false, SeqCst);
    home.until("the end", |home| !home.keeper.is_there());
    home.leave();
}

#[test]
fn a_keeper_starts_nothing_while_windows_ends_or_when_another_one_does_it() {
    for (name, is_ending, program) in [
        ("keeper-windows-ends", true, Some("lattice")),
        ("keeper-not-the-owner", false, None),
    ] {
        let home = Home::new(name);
        let around = home.around(&Place::new(&home.data));
        around.is_ending.store(is_ending, SeqCst);
        let first = home.arrives(1, program);
        home.begins(&typing("one"));
        drop(first);
        std::thread::sleep(6 * SOON);
        assert!(locked(&around.started).is_empty() && locked(&around.asked).is_empty());
        assert!(home.keeper.is_there());
        home.leave();
    }
}

#[test]
fn a_screen_two_crashes_happened_on_waits_until_it_is_asked_for() {
    let home = Home::new("keeper-withholds");
    home.begins(&typing("one"));
    home.crashes_while_loading("one", 1);
    let restarting = home.arrives(2, Some("lattice"));
    assert_eq!(home.attaches("one").1, tell::SCREEN);
    let told = put(&Goodbye { closes: false }).unwrap();
    restarting.send(ask::GOODBYE, &told, LIMIT).unwrap();
    assert_eq!(restarting.receive(Some(LIMIT), 4096).unwrap().0, tell::DONE);
    drop(restarting);
    home.crashes_while_loading("one", 3);
    let _fourth = home.arrives(4, Some("lattice"));
    let (pipe, kind) = home.attaches("one");
    assert_eq!(kind, tell::WITHHELD);
    pipe.send(ask::LOAD, &[], LIMIT).unwrap();
    let screen = pipe.receive(Some(LIMIT), MOST_AT_ONCE).unwrap();
    assert_eq!(screen.0, tell::SCREEN);
    pipe.send(ask::LOADED, &[], LIMIT).unwrap();
    pipe.send(ask::PING, &[], LIMIT).unwrap();
    while pipe.receive(Some(LIMIT), MOST_AT_ONCE).unwrap().0 != tell::PONG {}
    let _fifth = home.arrives(5, Some("lattice"));
    assert_eq!(home.attaches("one").1, tell::SCREEN);
    home.leave();
}

#[test]
fn a_keeper_of_another_level_is_used_for_what_it_holds_and_ends_with_it() {
    let home = Home::new("keeper-levels");
    let newer = home.newer();
    begin_quietly(&newer).unwrap();
    home.until("the newer keeper", |_| newer.file().is_file());
    let of_newer = Keeper::with(newer.clone(), begin_quietly, false);
    let old = of_newer.open("old".to_owned(), Some(typing("old")), |_| {});
    home.until("its terminal", |_| {
        of_newer.list().is_ok_and(|listed| listed.len() == 1)
    });
    old.let_go();
    drop(of_newer);
    let kept = home.open("old", None);
    kept.until("the old terminal", |shown| shown.has_prompt());
    let fresh = home.open("new", Some(typing("new")));
    fresh.until("the new terminal", |shown| shown.has_prompt());
    let known = Keeper::looking(&home.data);
    assert_eq!((known.count(), home.keeper.list().unwrap().len()), (2, 2));
    assert!(Place::new(&home.data).is_held() && newer.is_held());
    let unknown = home.open("none", None);
    unknown.until("the loss", |shown| shown.is_gone);
    kept.line.end();
    home.until("the end of the newer keeper", |_| !newer.is_held());
    fresh.line.input(b"echo st^ill\r");
    fresh.until("the other terminal", |shown| shown.shows("still"));
    known.stop_all().unwrap();
    assert!(!home.keeper.is_there());
    home.leave();
}

#[test]
fn the_newest_keeper_that_still_holds_a_terminal_brings_lattice_back() {
    for newer_is_empty in [false, true] {
        let home = Home::new("keeper-duty");
        let newer = home.newer();
        let older = home.around(&Place::new(&home.data));
        home.begins(&typing("old"));
        let newest = home.around(&newer);
        let lattice = Keeper::with(newer, begin_quietly, false);
        let fresh = lattice.open("new".to_owned(), Some(typing("new")), |_| {});
        let holds = |count: usize| {
            home.until("the terminals", |_| {
                lattice.list().is_ok_and(|listed| listed.len() == count)
            });
        };
        holds(2);
        if newer_is_empty {
            fresh.end();
            holds(1);
        }
        fresh.let_go();
        drop((fresh, lattice));
        let (brings, leaves) = if newer_is_empty {
            (older, newest)
        } else {
            (newest, older)
        };
        home.until("the start", |_| !locked(&brings.started).is_empty());
        std::thread::sleep(4 * SOON);
        assert_eq!(locked(&brings.started).len(), 1);
        assert!(locked(&leaves.started).is_empty() && locked(&leaves.asked).is_empty());
        home.leave();
    }
}

#[test]
fn a_silent_keeper_hides_no_terminal_of_another_and_still_proves_nothing() {
    let home = Home::new("keeper-half-silent");
    home.begins(&typing("one"));
    let newer = home.newer();
    let silent = newer.hold().unwrap().unwrap();
    std::fs::write(newer.file(), "name\ntoken\n7\n").unwrap();
    let mut looks = home.keeper.looks();
    assert_eq!(looks.len(), 2);
    let waiting = std::thread::spawn(looks.remove(1));
    assert_eq!(looks.remove(0)()[0].id, "one");
    assert!(matches!(home.keeper.held(), Held::NoAnswer));
    assert!(!waiting.is_finished());
    drop(silent);
    assert!(waiting.join().unwrap().is_empty());
    home.leave();
}

#[test]
fn a_withheld_terminal_takes_no_input_and_is_loaded_once() {
    let home = Home::new("keeper-loads-once");
    home.begins(&typing("one"));
    home.crashes_while_loading("one", 1);
    home.crashes_while_loading("one", 2);
    let _lattice = home.arrives(3, Some("lattice"));
    let (pipe, kind) = home.attaches("one");
    assert_eq!(kind, tell::WITHHELD);
    pipe.send(ask::INPUT, b"echo un^seen\r", LIMIT).unwrap();
    pipe.send(ask::PING, &[], LIMIT).unwrap();
    let answer = pipe.receive(Some(LIMIT), MOST_AT_ONCE).unwrap();
    assert_eq!(answer.0, tell::PONG);
    for _ in 0..2 {
        pipe.send(ask::LOAD, &[], LIMIT).unwrap();
    }
    pipe.send(ask::LOADED, &[], LIMIT).unwrap();
    let mut screens = 0;
    while let Ok((kind, _)) = pipe.receive(Some(SOON), MOST_AT_ONCE) {
        screens += usize::from(kind == tell::SCREEN);
    }
    assert_eq!(screens, 1);
    drop(pipe);
    let back = home.open("one", None);
    back.line.input(b"echo ear^ly\r");
    back.until("what was typed early", |shown| shown.shows("early"));
    assert_eq!(back.text().matches("early").count(), 1);
    assert!(!back.text().contains("un^seen"));
    home.leave();
}

#[test]
fn a_keeper_with_other_rights_is_named_but_never_used() {
    let home = Home::new("keeper-rights");
    let places = [true, false].map(|is_elevated| Place::at(&home.data, LEVEL, is_elevated));
    let other = places.iter().find(|place| !place.is_ours()).unwrap();
    let _held = other.hold().unwrap().unwrap();
    std::fs::write(other.file(), "name\ntoken\n7\n").unwrap();
    assert_eq!(home.keeper.unreachable(), [7]);
    assert!(!home.keeper.is_there() && home.keeper.list().unwrap().is_empty());
    home.leave();
}

#[test]
fn the_question_says_how_many_sessions_are_still_running() {
    let (title, text, buttons) = Question::Closed(3).words();
    assert_eq!(title, "Lattice closed.");
    assert_eq!(text, "3 sessions are still running.");
    assert_eq!(buttons, ["Open Lattice", "Stop sessions"]);
    assert_eq!(Question::Closed(1).words().1, "1 session is still running.");
    assert_eq!(Question::NotShown(1).words().2[0], "Keep running");
}

#[test]
fn two_data_folders_never_share_a_keeper() {
    let [one, same, two] = [
        r"C:\data\lattice",
        r"c:\Data\Lattice\",
        r"C:\data\lattice-rig",
    ]
    .map(|data| Place::new(data.as_ref()));
    assert_eq!(one.lock(), same.lock());
    assert_ne!(one.lock(), two.lock());
    assert_ne!(one.file(), two.file());
}

#[test]
fn the_first_protocols_messages_are_read_for_ever() {
    let hello = taken::<Hello>(br#"{"protocol":1,"token":"a","later":true}"#).unwrap();
    assert_eq!((hello.protocol, hello.token.as_str()), (1, "a"));
    let welcome = br#"{"protocol":1,"level":1,"pid":7,"outlives":true,"later":[]}"#;
    assert_eq!(taken::<Welcome>(welcome).unwrap().pid, 7);
    let start = br#"{"id":"a","program":"cmd.exe","args":["/k"],"cwd":"C:\\","env":[["A","b"]],
        "size":{"columns":80,"lines":24,"cell_width":8,"cell_height":16},
        "look":{"history":10,"cursor":"block","colors":[[1,2,3]]},"note":"{}","later":1}"#;
    let start = taken::<Start>(start).unwrap();
    assert_eq!((start.size, start.look.colors), (SIZE, vec![(1, 2, 3)]));
    let screen = br#"{"size":{"columns":80,"lines":24,"cell_width":8,"cell_height":16},"place":9,
        "pid":7,"ran_ms":5,"ended":{"code":3,"ran_ms":4},"note":"","length":2,"later":1}"#;
    let ended = Ended { code: 3, ran_ms: 4 };
    assert_eq!(taken::<Screen>(screen).unwrap().ended, Some(ended));
    let back = taken::<Return>(br#"{"pid":7,"program":"C:\\\\a.exe","later":1}"#).unwrap();
    assert_eq!(back.program, Some(PathBuf::from(r"C:\a.exe")));
    assert_eq!(taken::<Return>(br#"{"pid":7}"#).unwrap().program, None);
    let listed = br#"[{"id":"a","pid":7,"ended":null,"note":"{}","later":1}]"#;
    assert_eq!(taken::<Vec<Listed>>(listed).unwrap()[0].id, "a");
    let needed = taken::<Return>(br#"{"pid":7,"is_needed":true}"#).unwrap();
    let held = br#"[{"id":"a","pid":7,"ended":null,"note":"","is_held":true}]"#;
    assert!(needed.is_needed && taken::<Vec<Listed>>(held).unwrap()[0].is_held);
    assert_eq!(taken::<Attach>(br#"{"id":"a","later":1}"#).unwrap().id, "a");
    assert!(
        taken::<Goodbye>(br#"{"closes":true,"later":1}"#)
            .unwrap()
            .closes
    );
}
