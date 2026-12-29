use super::client::{Keeper, Line, News};
use super::pipe::Pipe;
use super::serve::{ends, run};
use super::start::Place;
use super::wire::{
    Attach, Ended, Goodbye, Hello, Listed, Look, PROTOCOL, Screen, Size, Start, Welcome, ask, put,
    taken, tell,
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
use std::path::PathBuf;
use std::prelude::v1::test;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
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

fn begin(place: &Place, is_test_copy: bool) -> io::Result<()> {
    let data = place.file().parent().unwrap().to_owned();
    std::thread::spawn(move || run(&data, SOON, is_test_copy).unwrap());
    Ok(())
}

impl Home {
    pub fn new(name: &str) -> Self {
        let data = std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&data).ok();
        std::fs::create_dir_all(&data).unwrap();
        let keeper = Keeper::started_by(&data, |place| begin(place, false));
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

    fn open(&self, id: &str, start: Option<Start>) -> Seen {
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
            begin(&place, false)?;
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
}

struct Shown {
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
            News::Silent | News::Answers => {}
        }
    }

    fn text(&self) -> String {
        let last = Point::new(self.term.bottommost_line(), self.term.last_column());
        let first = Point::new(self.term.topmost_line(), Column(0));
        self.term.bounds_to_string(first, last)
    }

    fn has_prompt(&self) -> bool {
        self.text().trim_end().ends_with('>')
    }

    fn shows(&self, text: &str) -> bool {
        self.text().contains(text)
    }
}

struct Seen {
    line: Line,
    seen: Arc<Mutex<Shown>>,
}

impl Seen {
    fn until(&self, what: &str, ready: impl Fn(&Shown) -> bool) {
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
    home.keeper = Keeper::started_by(&home.data, |place| begin(place, true));
    let first = home.open("one", Some(typing("one")));
    first.until("the shell", |shown| shown.shows(">"));
    let pid = first.pid();
    first.line.let_go();
    home.keeper.goodbye(false);
    home.until("the end", |home| !home.keeper.is_there());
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
    let listed = br#"[{"id":"a","pid":7,"ended":null,"note":"{}","later":1}]"#;
    assert_eq!(taken::<Vec<Listed>>(listed).unwrap()[0].id, "a");
    assert_eq!(taken::<Attach>(br#"{"id":"a","later":1}"#).unwrap().id, "a");
    assert!(
        taken::<Goodbye>(br#"{"closes":true,"later":1}"#)
            .unwrap()
            .closes
    );
}
