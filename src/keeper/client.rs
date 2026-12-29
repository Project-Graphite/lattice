use super::pipe::{Pipe, frame};
use super::start::{HELPER, Place};
use super::wire::{
    Attach, Ended, Goodbye, Hello, Listed, Look, MOST_AT_ONCE, MOST_NOTED, PROTOCOL, Screen, Size,
    Start, Welcome, ask, put, taken, tell,
};
use crate::mailbox::locked;
use crate::system;
use std::collections::VecDeque;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub const ANSWERS_WITHIN: Duration = Duration::from_secs(3);
const TRIES_AGAIN: Duration = Duration::from_millis(500);
const LOOKS_AGAIN: Duration = Duration::from_millis(5);
const GOES_WITHIN: Duration = Duration::from_secs(1);
const MOST_TOLD: usize = 64 << 20;

static PID: AtomicU32 = AtomicU32::new(0);

pub fn pid() -> Option<u32> {
    Some(PID.load(Ordering::Relaxed)).filter(|pid| *pid != 0)
}

pub enum News {
    Screen(Screen, Vec<u8>),
    Output(Vec<u8>),
    Shown,
    Size(Size),
    Ended(Ended),
    Silent,
    Answers,
    NotStarted,
    Gone,
}

struct Home {
    pipe: Pipe,
    welcome: Welcome,
}

struct Inner {
    place: Place,
    start: fn(&Place) -> io::Result<()>,
    started: Mutex<Option<Instant>>,
    home: Mutex<Option<Home>>,
}

#[derive(Clone)]
pub struct Keeper(Arc<Inner>);

fn greet(place: &Place) -> io::Result<Home> {
    let known = std::fs::read_to_string(place.file())?;
    let mut lines = known.lines();
    let (Some(name), Some(token)) = (lines.next(), lines.next()) else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    let pipe = Pipe::connect(name, GOES_WITHIN)?;
    let hello = Hello {
        protocol: PROTOCOL,
        token: token.to_owned(),
    };
    pipe.send(ask::HELLO, &put(&hello)?, ANSWERS_WITHIN)?;
    let (_, told) = pipe.receive(Some(ANSWERS_WITHIN), MOST_AT_ONCE)?;
    let welcome = taken::<Welcome>(&told)?;
    PID.store(welcome.pid, Ordering::Relaxed);
    Ok(Home { pipe, welcome })
}

impl Keeper {
    pub fn here(data: &Path) -> Option<Self> {
        Some(Self::started_by(data, |place| place.start(HELPER)))
    }

    pub fn started_by(data: &Path, start: fn(&Place) -> io::Result<()>) -> Self {
        Self(Arc::new(Inner {
            place: Place::new(data),
            start,
            started: Mutex::default(),
            home: Mutex::default(),
        }))
    }

    fn reach(&self) -> io::Result<Pipe> {
        let asked = Instant::now();
        loop {
            let problem = if self.is_there() {
                match self.connect() {
                    Ok(pipe) => return Ok(pipe),
                    Err(problem) => problem,
                }
            } else {
                let mut started = locked(&self.0.started);
                if started.is_none_or(|at| at.elapsed() > ANSWERS_WITHIN) {
                    (self.0.start)(&self.0.place)?;
                    *started = Some(Instant::now());
                }
                io::ErrorKind::NotFound.into()
            };
            if asked.elapsed() > ANSWERS_WITHIN {
                return Err(problem);
            }
            std::thread::sleep(LOOKS_AGAIN);
        }
    }

    fn connect(&self) -> io::Result<Pipe> {
        let greeted = greet(&self.0.place)?;
        let is_new = |home: &Home| home.welcome.pid != greeted.welcome.pid;
        if locked(&self.0.home).as_ref().is_none_or(is_new) {
            let home = greet(&self.0.place)?;
            *locked(&self.0.home) = Some(home);
        }
        Ok(greeted.pipe)
    }

    pub fn is_there(&self) -> bool {
        self.0.place.is_held()
    }

    pub fn outlives(&self) -> bool {
        let home = locked(&self.0.home);
        home.as_ref().is_some_and(|home| home.welcome.outlives)
    }

    pub fn list(&self) -> io::Result<Vec<Listed>> {
        if !self.is_there() {
            return Ok(Vec::new());
        }
        let pipe = self.connect()?;
        pipe.send(ask::LIST, &[], ANSWERS_WITHIN)?;
        taken(&pipe.receive(Some(ANSWERS_WITHIN), MOST_TOLD)?.1)
    }

    pub fn goodbye(&self, closes: bool) {
        if self.is_there() && self.say_goodbye(closes).is_err() && closes {
            self.end_it().ok();
        }
    }

    fn say_goodbye(&self, closes: bool) -> io::Result<()> {
        let home = locked(&self.0.home).take();
        let pipe = match home {
            Some(home) => home.pipe,
            None => greet(&self.0.place)?.pipe,
        };
        pipe.send(ask::GOODBYE, &put(&Goodbye { closes })?, GOES_WITHIN)?;
        pipe.receive(Some(GOES_WITHIN), MOST_AT_ONCE).map(drop)
    }

    pub fn end_it(&self) -> io::Result<()> {
        let known = std::fs::read_to_string(self.0.place.file())?;
        let pid = known.lines().nth(2).and_then(|pid| pid.parse().ok());
        let pid = pid.ok_or(io::ErrorKind::InvalidData)?;
        let is_keeper = self.is_there()
            && pid != std::process::id()
            && system::lineage(pid)
                .first()
                .is_some_and(|(_, name)| name.to_lowercase().starts_with("lattice"));
        if !is_keeper {
            return Err(io::ErrorKind::NotFound.into());
        }
        system::end_now(pid)
    }

    pub fn open(
        &self,
        id: String,
        start: Option<Start>,
        hears: impl Fn(News) + Send + Sync + 'static,
    ) -> Line {
        let shared = Arc::new(Shared {
            keeper: self.clone(),
            id,
            asks: Mutex::new(Asks {
                queue: VecDeque::new(),
                pipe: None,
                has_screen: false,
                is_closed: false,
                size: None,
                waits_since: None,
                is_silent: false,
            }),
            changed: Condvar::new(),
            hears: Box::new(hears),
        });
        let (writing, reading) = (shared.clone(), shared.clone());
        std::thread::spawn(move || writing.write());
        std::thread::spawn(move || reading.follow(start));
        Line(shared)
    }
}

struct Asks {
    queue: VecDeque<(u8, Vec<u8>)>,
    pipe: Option<Arc<Pipe>>,
    has_screen: bool,
    is_closed: bool,
    size: Option<Size>,
    waits_since: Option<Instant>,
    is_silent: bool,
}

impl Asks {
    fn put(&mut self, kind: u8, body: Vec<u8>) {
        self.queue.retain(|(known, _)| *known != kind);
        self.queue.push_back((kind, body));
    }

    fn next(&mut self) -> Option<(u8, Vec<u8>)> {
        match self.queue.front() {
            Some((ask::END, body)) => Some((ask::END, body.clone())),
            _ => self.queue.pop_front(),
        }
    }
}

struct Shared {
    keeper: Keeper,
    id: String,
    asks: Mutex<Asks>,
    changed: Condvar,
    hears: Box<dyn Fn(News) + Send + Sync>,
}

pub struct Line(Arc<Shared>);

impl Line {
    pub fn input(&self, bytes: &[u8]) {
        let mut asks = locked(&self.0.asks);
        for piece in bytes.chunks(MOST_AT_ONCE) {
            asks.queue.push_back((ask::INPUT, piece.to_vec()));
        }
        asks.queue.retain(|(kind, _)| *kind != ask::PING);
        asks.queue.push_back((ask::PING, Vec::new()));
        drop(asks);
        self.0.changed.notify_all();
    }

    fn ask(&self, kind: u8, body: Vec<u8>) {
        locked(&self.0.asks).put(kind, body);
        self.0.changed.notify_all();
    }

    pub fn resize(&self, size: Size) {
        let mut asks = locked(&self.0.asks);
        asks.size = Some(size);
        let has_screen = asks.has_screen;
        drop(asks);
        if has_screen && let Ok(body) = put(&size) {
            self.ask(ask::SIZE, body);
        }
    }

    pub fn look(&self, look: &Look) {
        if let Ok(body) = put(look) {
            self.ask(ask::LOOK, body);
        }
    }

    pub fn note(&self, note: String) {
        if note.len() <= MOST_NOTED {
            self.ask(ask::NOTE, note.into_bytes());
        }
    }

    pub fn clear(&self, whole: bool) {
        self.ask(ask::CLEAR, vec![whole.into()]);
    }

    pub fn seen(&self) {
        self.ask(ask::SEEN, Vec::new());
    }

    pub fn stop(&self) {
        self.ask(ask::END, Vec::new());
    }

    pub fn end(&self) {
        let mut asks = locked(&self.0.asks);
        asks.is_closed = true;
        asks.put(ask::END, Vec::new());
        drop(asks);
        self.0.changed.notify_all();
    }

    pub fn let_go(&self) {
        let mut asks = locked(&self.0.asks);
        asks.is_closed = true;
        asks.queue.clear();
        if let Some(pipe) = &asks.pipe {
            pipe.cut();
        }
        drop(asks);
        self.0.changed.notify_all();
    }

    pub fn again(&self) {
        if let Some(pipe) = &locked(&self.0.asks).pipe {
            pipe.cut();
        }
        self.0.changed.notify_all();
    }
}

enum Lost {
    Start,
    Terminal,
    Connection,
}

impl Shared {
    fn is_let_go(&self) -> bool {
        let asks = locked(&self.asks);
        asks.is_closed && asks.queue.is_empty()
    }

    fn fall_silent(&self) {
        let mut asks = locked(&self.asks);
        if !std::mem::replace(&mut asks.is_silent, true) {
            drop(asks);
            (self.hears)(News::Silent);
        }
    }

    fn write(&self) {
        let mut asks = locked(&self.asks);
        loop {
            if asks.is_closed && asks.queue.is_empty() {
                if let Some(pipe) = &asks.pipe {
                    pipe.cut();
                }
                return;
            }
            if let Some(pipe) = asks.pipe.clone()
                && let Some((kind, body)) = asks.next()
            {
                if kind == ask::PING {
                    asks.waits_since.get_or_insert_with(Instant::now);
                }
                drop(asks);
                let late = || self.fall_silent();
                let sent = pipe.put_slowly(&frame(kind, &body), ANSWERS_WITHIN, late);
                asks = locked(&self.asks);
                if sent.is_err() {
                    pipe.cut();
                    asks.pipe.take_if(|known| Arc::ptr_eq(known, &pipe));
                } else if kind == ask::END {
                    asks.queue.retain(|(kind, _)| *kind != ask::END);
                }
                continue;
            }
            let since = asks.waits_since.filter(|_| !asks.is_silent);
            asks = match since.map(|since| ANSWERS_WITHIN.saturating_sub(since.elapsed())) {
                Some(Duration::ZERO) => {
                    drop(asks);
                    self.fall_silent();
                    locked(&self.asks)
                }
                Some(left) => {
                    let waited = self.changed.wait_timeout(asks, left);
                    waited.unwrap_or_else(PoisonError::into_inner).0
                }
                None => {
                    let waited = self.changed.wait(asks);
                    waited.unwrap_or_else(PoisonError::into_inner)
                }
            };
        }
    }

    fn follow(&self, mut start: Option<Start>) {
        loop {
            let lost = self.attend(&mut start);
            {
                let mut asks = locked(&self.asks);
                asks.pipe = None;
                asks.has_screen = false;
                asks.waits_since = None;
            }
            if self.is_let_go() {
                return;
            }
            let news = match lost {
                Lost::Start => News::NotStarted,
                _ if !self.keeper.is_there() => News::Gone,
                Lost::Terminal => News::Gone,
                Lost::Connection => {
                    let asks = locked(&self.asks);
                    let waited = self.changed.wait_timeout(asks, TRIES_AGAIN);
                    drop(waited);
                    continue;
                }
            };
            locked(&self.asks).is_closed = true;
            locked(&self.asks).queue.clear();
            self.changed.notify_all();
            return (self.hears)(news);
        }
    }

    fn attend(&self, start: &mut Option<Start>) -> Lost {
        let reached = match start {
            Some(_) => self.keeper.reach(),
            None => self.keeper.connect(),
        };
        let pipe = match reached {
            Ok(pipe) => Arc::new(pipe),
            Err(_) if start.is_some() => return Lost::Start,
            Err(problem) => {
                if problem.kind() == io::ErrorKind::TimedOut {
                    self.fall_silent();
                }
                return Lost::Connection;
            }
        };
        self.exchange(&pipe, start).unwrap_or_else(|_| {
            pipe.cut();
            Lost::Connection
        })
    }

    fn exchange(&self, pipe: &Arc<Pipe>, start: &mut Option<Start>) -> io::Result<Lost> {
        if self.is_let_go() {
            return Ok(Lost::Connection);
        }
        if let Some(mut start) = start.take() {
            if let Some(size) = locked(&self.asks).size {
                start.size = size;
            }
            let Ok(body) = put(&start) else {
                return Ok(Lost::Start);
            };
            pipe.send(ask::START, &body, ANSWERS_WITHIN)?;
            let told = match pipe.receive(Some(ANSWERS_WITHIN), MOST_AT_ONCE) {
                Err(problem) if problem.kind() == io::ErrorKind::TimedOut => {
                    self.fall_silent();
                    pipe.receive(None, MOST_AT_ONCE)
                }
                told => told,
            };
            if told?.0 == tell::REFUSED {
                return Ok(Lost::Start);
            }
        }
        let id = self.id.clone();
        pipe.send(ask::ATTACH, &put(&Attach { id })?, ANSWERS_WITHIN)?;
        {
            let mut asks = locked(&self.asks);
            asks.pipe = Some(pipe.clone());
            asks.waits_since = Some(Instant::now());
        }
        self.changed.notify_all();
        let mut place = 0;
        loop {
            let (kind, mut body) = pipe.receive(None, MOST_TOLD)?;
            let news = match kind {
                tell::UNKNOWN => return Ok(Lost::Terminal),
                tell::SCREEN => {
                    let head = taken::<Screen>(&body)?;
                    let mut text = Vec::with_capacity(head.length.min(MOST_TOLD));
                    while text.len() < head.length {
                        text.extend(pipe.receive(None, MOST_TOLD)?.1);
                    }
                    place = head.place;
                    self.compare_size(head.size);
                    Some(News::Screen(head, text))
                }
                tell::OUTPUT if body.len() >= 8 => {
                    let output = body.split_off(8);
                    let at = body.try_into().map(u64::from_le_bytes);
                    if at != Ok(place) {
                        return Err(io::ErrorKind::InvalidData.into());
                    }
                    place += output.len() as u64;
                    Some(News::Output(output))
                }
                tell::SHOWN => Some(News::Shown),
                tell::SIZE => Some(News::Size(taken(&body)?)),
                tell::ENDED => Some(News::Ended(taken(&body)?)),
                _ => None,
            };
            let mut asks = locked(&self.asks);
            asks.waits_since = None;
            let answers = std::mem::take(&mut asks.is_silent);
            drop(asks);
            if answers {
                (self.hears)(News::Answers);
            }
            if let Some(news) = news {
                (self.hears)(news);
            }
        }
    }

    fn compare_size(&self, known: Size) {
        let mut asks = locked(&self.asks);
        asks.has_screen = true;
        if let Some(size) = asks.size.filter(|size| *size != known)
            && let Ok(body) = put(&size)
        {
            asks.queue.push_back((ask::SIZE, body));
        }
        drop(asks);
        self.changed.notify_all();
    }
}
