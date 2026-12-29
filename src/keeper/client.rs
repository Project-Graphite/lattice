use super::pipe::{Pipe, frame};
use super::start::{HELPER, Place};
use super::wire::{
    Attach, Ended, Goodbye, Hello, Listed, Look, MOST_AT_ONCE, MOST_NOTED, PROTOCOL, Return,
    Screen, Size, Start, Welcome, ask, put, taken, tell,
};
use crate::mailbox::locked;
use crate::system;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub const ANSWERS_WITHIN: Duration = Duration::from_secs(3);
const TRIES_AGAIN: Duration = Duration::from_millis(500);
const LOOKS_AGAIN: Duration = Duration::from_millis(5);
const GOES_WITHIN: Duration = Duration::from_secs(1);
const STOPS_WITHIN: Duration = Duration::from_secs(10);
const MOST_TOLD: usize = 64 << 20;

static PIDS: Mutex<BTreeSet<u32>> = Mutex::new(BTreeSet::new());

pub fn pids() -> BTreeSet<u32> {
    locked(&PIDS).clone()
}

pub enum News {
    Screen(Screen, Vec<u8>),
    Output(Vec<u8>),
    Shown,
    Size(Size),
    Ended(Ended),
    Silent,
    Answers,
    Withheld,
    NotStarted,
    Gone,
}

struct Home {
    pipe: Pipe,
    welcome: Welcome,
    is_needed: Option<bool>,
}

struct Inner {
    place: Place,
    start: fn(&Place) -> io::Result<()>,
    only_looks: bool,
    started: Mutex<Option<Instant>>,
    homes: Mutex<BTreeMap<u32, Home>>,
    outlives: AtomicBool,
}

#[derive(Clone)]
pub struct Keeper(Arc<Inner>);

fn asked(pipe: &Pipe, kind: u8, body: &[u8], limit: Duration) -> io::Result<Vec<u8>> {
    pipe.send(kind, body, limit)?;
    Ok(pipe.receive(Some(limit), MOST_TOLD)?.1)
}

fn greet(place: &Place) -> io::Result<(Pipe, Welcome)> {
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
    let told = asked(&pipe, ask::HELLO, &put(&hello)?, ANSWERS_WITHIN)?;
    let welcome = taken::<Welcome>(&told)?;
    Ok((pipe, welcome))
}

impl Keeper {
    pub fn here(data: &Path) -> Option<Self> {
        Some(Self::started_by(data, |place| place.start(HELPER)))
    }

    pub fn started_by(data: &Path, start: fn(&Place) -> io::Result<()>) -> Self {
        Self::with(Place::new(data), start, false)
    }

    pub fn looking(data: &Path) -> Self {
        let never = |_: &Place| Err(io::ErrorKind::Unsupported.into());
        Self::with(Place::new(data), never, true)
    }

    pub fn with(place: Place, start: fn(&Place) -> io::Result<()>, only_looks: bool) -> Self {
        Self(Arc::new(Inner {
            place,
            start,
            only_looks,
            started: Mutex::default(),
            homes: Mutex::default(),
            outlives: AtomicBool::new(false),
        }))
    }

    fn places(&self) -> Vec<Place> {
        let mut places = Place::all_held(&self.0.place.data);
        places.retain(Place::is_ours);
        places
    }

    fn reach(&self) -> io::Result<Pipe> {
        let asked = Instant::now();
        loop {
            let problem = if self.0.place.is_held() {
                match self.connect(&self.0.place) {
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

    fn connect(&self, place: &Place) -> io::Result<Pipe> {
        let (pipe, welcome) = greet(place)?;
        if self.0.only_looks {
            return Ok(pipe);
        }
        locked(&PIDS).insert(welcome.pid);
        let mut homes = locked(&self.0.homes);
        let known = homes.get(&place.level);
        if known.is_none_or(|home| home.welcome.pid != welcome.pid) {
            let (pipe, welcome) = greet(place)?;
            let home = Home {
                pipe,
                welcome,
                is_needed: None,
            };
            homes.insert(place.level, home);
            self.choose(&mut homes);
        }
        Ok(pipe)
    }

    fn choose(&self, homes: &mut BTreeMap<u32, Home>) {
        let held = self.places();
        homes.retain(|level, _| held.iter().any(|place| place.level == *level));
        let outlives = homes.values().all(|home| home.welcome.outlives);
        let outlives = outlives && !homes.is_empty();
        self.0.outlives.store(outlives, Ordering::Relaxed);
        let own = self.0.place.level;
        let newest = homes.last_key_value().map(|(level, _)| *level);
        let owner = homes.contains_key(&own).then_some(own).or(newest);
        homes.retain(|level, home| {
            let is_needed = Some(*level) == owner;
            if home.is_needed.replace(is_needed) == Some(is_needed) {
                return true;
            }
            let told = put(&Return {
                pid: std::process::id(),
                program: crate::versions::program().ok(),
                is_needed,
            });
            told.is_ok_and(|told| asked(&home.pipe, ask::RETURN, &told, GOES_WITHIN).is_ok())
        });
    }

    fn choose_again(&self) {
        self.choose(&mut locked(&self.0.homes));
    }

    pub fn is_there(&self) -> bool {
        !self.places().is_empty()
    }

    pub fn outlives(&self) -> bool {
        self.0.outlives.load(Ordering::Relaxed)
    }

    fn list_at(&self, place: &Place) -> io::Result<Vec<Listed>> {
        let pipe = self.connect(place)?;
        taken(&asked(&pipe, ask::LIST, &[], ANSWERS_WITHIN)?)
    }

    pub fn list(&self) -> io::Result<Vec<Listed>> {
        let places = self.places().into_iter();
        let listed = places.map(|place| self.list_at(&place));
        Ok(listed.collect::<io::Result<Vec<_>>>()?.concat())
    }

    pub fn looks(&self) -> Vec<impl FnOnce() -> Vec<Listed> + Send + use<>> {
        let looks = self.places().into_iter().map(|place| {
            let keeper = self.clone();
            move || loop {
                match keeper.list_at(&place) {
                    Ok(listed) => return listed,
                    Err(_) if place.is_held() => std::thread::sleep(TRIES_AGAIN),
                    Err(_) => return Vec::new(),
                }
            }
        });
        looks.collect()
    }

    pub fn holds_above(&self, level: u32) -> bool {
        let holds = |place: &Place| {
            let listed = self.list_at(place);
            listed.is_ok_and(|listed| listed.iter().any(|kept| kept.is_held))
        };
        self.places()
            .iter()
            .any(|place| place.level > level && holds(place))
    }

    fn place_of(&self, id: &str) -> io::Result<Option<Place>> {
        let places = self.places();
        if places.len() < 2 {
            return Ok(places.into_iter().next());
        }
        let mut problem = None;
        for place in places {
            match self.list_at(&place) {
                Ok(listed) if listed.iter().any(|kept| kept.id == id) => return Ok(Some(place)),
                Ok(_) => {}
                Err(silent) => problem = Some(silent),
            }
        }
        problem.map_or(Ok(None), Err)
    }

    pub fn unreachable(&self) -> Vec<u32> {
        let places = Place::all_held(&self.0.place.data).into_iter();
        let others = places.filter(|place| !place.is_ours());
        others.filter_map(|place| place.pid().ok()).collect()
    }

    pub fn count(&self) -> usize {
        let places = Place::all_held(&self.0.place.data).into_iter();
        let count = |place: Place| {
            let listed = Some(&place).filter(|place| place.is_ours());
            match listed.map(|place| self.list_at(place)) {
                Some(Ok(listed)) => listed.iter().filter(|kept| kept.ended.is_none()).count(),
                _ => place.pid().map_or(0, programs_of),
            }
        };
        places.map(count).sum()
    }

    pub fn goodbye(&self, closes: bool) {
        for place in self.places() {
            if self.say_goodbye(&place, closes).is_err() && closes {
                place.end().ok();
            }
        }
    }

    fn say_goodbye(&self, place: &Place, closes: bool) -> io::Result<()> {
        let home = locked(&self.0.homes).remove(&place.level);
        let pipe = match home {
            Some(home) => home.pipe,
            None => greet(place)?.0,
        };
        asked(&pipe, ask::GOODBYE, &put(&Goodbye { closes })?, GOES_WITHIN).map(drop)
    }

    pub fn end_it(&self) -> io::Result<()> {
        let mut silent = self.places();
        silent.retain(|place| self.list_at(place).is_err());
        silent.iter().try_for_each(Place::end)
    }

    pub fn stop_all(&self) -> io::Result<()> {
        self.goodbye(true);
        let asked = Instant::now();
        while self.is_there() && asked.elapsed() < STOPS_WITHIN {
            std::thread::sleep(LOOKS_AGAIN);
        }
        for place in Place::all_held(&self.0.place.data) {
            place.end()?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn open(
        &self,
        id: String,
        start: Option<Start>,
        hears: impl Fn(News) + Send + Sync + 'static,
    ) -> Line {
        self.open_after(|| {}, id, start, hears)
    }

    pub fn open_after(
        &self,
        first: impl FnOnce() + Send + 'static,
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
        std::thread::spawn(move || {
            first();
            reading.follow(start);
        });
        Line(shared)
    }
}

fn programs_of(keeper: u32) -> usize {
    let lineages = system::lineages(|name| {
        !["conhost.exe", "openconsole.exe"].contains(&name.to_lowercase().as_str())
    });
    let is_below = |lineage: &&Vec<_>| lineage.get(1).is_some_and(|(pid, _)| *pid == keeper);
    lineages.iter().filter(is_below).count()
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

    pub fn load(&self) {
        self.ask(ask::LOAD, Vec::new());
    }

    pub fn loaded(&self) {
        self.ask(ask::LOADED, Vec::new());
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
            self.keeper.choose_again();
            return (self.hears)(news);
        }
    }

    fn attend(&self, start: &mut Option<Start>) -> Lost {
        if start.is_some() {
            return match self.keeper.reach() {
                Ok(pipe) => self.exchange_over(pipe, start),
                Err(_) => Lost::Start,
            };
        }
        let reached = match self.keeper.place_of(&self.id) {
            Ok(None) => return Lost::Terminal,
            Ok(Some(place)) => self.keeper.connect(&place),
            Err(problem) => Err(problem),
        };
        match reached {
            Ok(pipe) => self.exchange_over(pipe, start),
            Err(problem) => {
                if problem.kind() == io::ErrorKind::TimedOut {
                    self.fall_silent();
                }
                Lost::Connection
            }
        }
    }

    fn exchange_over(&self, pipe: Pipe, start: &mut Option<Start>) -> Lost {
        let pipe = Arc::new(pipe);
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
            let asks = locked(&self.asks);
            if asks.queue.iter().any(|(kind, _)| *kind == ask::END) {
                return Ok(Lost::Start);
            }
            if let Some(size) = asks.size {
                start.size = size;
            }
            drop(asks);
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
                tell::WITHHELD => Some(News::Withheld),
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
