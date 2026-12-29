use super::outside::Outside;
use super::pipe::Pipe;
use super::start::{Place, outlives};
use super::terminal::{Kept, Order};
use super::wire::{
    Attach, Goodbye, Hello, MOST_ASKED, MOST_NOTED, PROTOCOL, Return, Start, Welcome, ask, put,
    taken, tell,
};
use crate::mailbox::locked;
use crate::system;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub const ALONE_FOR: Duration = Duration::from_secs(30);
const PATIENCE: Duration = Duration::from_secs(1);
const GREETS_WITHIN: Duration = Duration::from_secs(5);
const ENDS_WITHIN: Duration = Duration::from_secs(8);
const HELLO_SIZE: usize = 4096;
const SETTLES: Duration = Duration::from_secs(2);
const LOOKS_AGAIN: Duration = Duration::from_millis(500);

struct Life {
    connected: HashMap<u64, Arc<Pipe>>,
    lattice: HashSet<u64>,
    owner: Option<u64>,
    pid: Option<u32>,
    program: Option<PathBuf>,
    said_goodbye: bool,
    since: Instant,
    closes: bool,
}

#[derive(Debug, PartialEq)]
pub enum Next {
    Waits(Option<Duration>),
    BringsBack,
    Ends,
}

pub struct Left {
    pub alone: Duration,
    pub is_open: bool,
    pub is_needed: bool,
    pub holds: bool,
    pub has_crashed: bool,
    pub can_bring_back: bool,
}

pub struct Server {
    terminals: Mutex<HashMap<String, Arc<Kept>>>,
    life: Mutex<Life>,
    changed: Condvar,
    is_closing: AtomicBool,
    next: AtomicU64,
    token: String,
    pub level: u32,
    pub data: PathBuf,
}

pub fn ends(alone: Duration, waits: Duration, holds: bool, is_test_copy: bool) -> bool {
    alone >= waits && (is_test_copy || !holds)
}

impl Left {
    pub fn next(&self, waits: Duration, is_test_copy: bool) -> Next {
        let is_alone = if self.holds {
            !self.is_open
        } else {
            !self.is_needed
        };
        let (then, limit) = if is_alone && ends(waits, waits, self.holds, is_test_copy) {
            (Next::Ends, waits)
        } else if is_alone && self.can_bring_back {
            let settles = if self.has_crashed { SETTLES } else { waits };
            (Next::BringsBack, waits.min(settles))
        } else {
            return Next::Waits(None);
        };
        match limit.saturating_sub(self.alone) {
            Duration::ZERO => then,
            left => Next::Waits(Some(left)),
        }
    }
}

pub fn run(place: &Place, waits: Duration, outside: Option<&dyn Outside>) -> io::Result<()> {
    let Some(_held) = place.hold()? else {
        return Ok(());
    };
    let mut random = [0; 40];
    system::random(&mut random)?;
    let hex = random.map(|byte| format!("{byte:02x}")).concat();
    let (name, token) = hex.split_at(16);
    let name = format!(r"\\.\pipe\lattice-keeper-{name}");
    let waiting = Pipe::listen(&name, true)?;
    let server = Arc::new(Server {
        terminals: Mutex::default(),
        life: Mutex::new(Life {
            connected: HashMap::new(),
            lattice: HashSet::new(),
            owner: None,
            pid: None,
            program: None,
            said_goodbye: false,
            since: Instant::now(),
            closes: false,
        }),
        changed: Condvar::new(),
        is_closing: AtomicBool::new(false),
        next: AtomicU64::new(1),
        token: token.to_owned(),
        level: place.level,
        data: place.data.clone(),
    });
    let (accepting, known) = (server.clone(), name.clone());
    std::thread::Builder::new()
        .name("connections".to_owned())
        .spawn(move || accepting.accept(waiting, &known))?;
    let written = place.file().with_extension("new");
    std::fs::write(
        &written,
        format!("{name}\n{token}\n{}\n", std::process::id()),
    )?;
    std::fs::rename(written, place.file())?;
    server.wait_until_unneeded(waits, outside);
    std::fs::remove_file(place.file()).ok();
    server.end();
    Pipe::connect(&name, PATIENCE).ok();
    Ok(())
}

fn hand_over(kept: &Arc<Kept>, me: u64, pipe: &Arc<Pipe>) -> io::Result<()> {
    let (kept, pipe) = (kept.clone(), pipe.clone());
    std::thread::Builder::new()
        .name("reader".to_owned())
        .spawn(move || kept.hand_over(me, &pipe))
        .map(drop)
}

impl Server {
    fn accept(self: &Arc<Self>, mut waiting: Pipe, name: &str) {
        loop {
            let accepted = waiting.accept();
            if self.is_closing.load(Ordering::SeqCst) {
                return;
            }
            let next = loop {
                match Pipe::listen(name, false) {
                    Ok(next) => break next,
                    Err(_) => std::thread::sleep(PATIENCE),
                }
            };
            let pipe = Arc::new(std::mem::replace(&mut waiting, next));
            if accepted.is_ok() {
                let server = self.clone();
                std::thread::spawn(move || server.serve(&pipe));
            }
        }
    }

    fn serve(self: &Arc<Self>, pipe: &Arc<Pipe>) -> io::Result<()> {
        let (kind, body) = pipe.receive(Some(GREETS_WITHIN), HELLO_SIZE)?;
        let hello = taken::<Hello>(&body)?;
        if kind != ask::HELLO || hello.token != self.token {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let me = self.next.fetch_add(1, Ordering::SeqCst);
        locked(&self.life).connected.insert(me, pipe.clone());
        self.changed.notify_all();
        let welcome = Welcome {
            protocol: hello.protocol.min(PROTOCOL),
            level: self.level,
            pid: std::process::id(),
            outlives: outlives(),
        };
        let mut attached = None;
        let parted = pipe
            .send(tell::WELCOME, &put(&welcome)?, PATIENCE)
            .and_then(|()| self.listen(me, pipe, &mut attached));
        if let Some((kept, _)) = attached {
            kept.leave(me);
        }
        let mut life = locked(&self.life);
        life.connected.remove(&me);
        life.owner.take_if(|owner| *owner == me);
        if life.lattice.remove(&me) {
            life.since = Instant::now();
        }
        drop(life);
        self.changed.notify_all();
        parted
    }

    fn listen(
        self: &Arc<Self>,
        me: u64,
        pipe: &Arc<Pipe>,
        attached: &mut Option<(Arc<Kept>, bool)>,
    ) -> io::Result<()> {
        loop {
            let (kind, body) = pipe.receive(None, MOST_ASKED)?;
            if let Some((kept, is_loaded)) = attached {
                match kind {
                    ask::LOAD if !*is_loaded => {
                        hand_over(kept, me, pipe)?;
                        *is_loaded = true;
                    }
                    ask::LOAD => {}
                    ask::INPUT | ask::CLEAR if !*is_loaded => {}
                    ask::PING if !*is_loaded => pipe.send(tell::PONG, &[], PATIENCE)?,
                    _ => self.order(kept, kind, body)?,
                }
                continue;
            }
            let (kind, told) = match kind {
                ask::LIST => {
                    let terminals = locked(&self.terminals);
                    let listed = terminals.values().map(|kept| kept.listed());
                    (tell::LISTED, put(&listed.collect::<Vec<_>>())?)
                }
                ask::START => match self.start(taken(&body)?) {
                    Ok(()) => (tell::STARTED, Vec::new()),
                    Err(problem) => (tell::REFUSED, problem.to_string().into_bytes()),
                },
                ask::ATTACH => {
                    let id = taken::<Attach>(&body)?.id;
                    let kept = locked(&self.terminals).get(&id).cloned();
                    if let Some(kept) = kept {
                        let is_loaded = !kept.is_withheld();
                        if is_loaded {
                            hand_over(&kept, me, pipe)?;
                        } else {
                            pipe.send(tell::WITHHELD, &[], PATIENCE)?;
                        }
                        *attached = Some((kept, is_loaded));
                        continue;
                    }
                    (tell::UNKNOWN, Vec::new())
                }
                ask::GOODBYE => {
                    if taken::<Goodbye>(&body)?.closes {
                        self.close();
                    } else {
                        locked(&self.life).said_goodbye = true;
                    }
                    (tell::DONE, Vec::new())
                }
                ask::RETURN => {
                    self.meet(me, taken(&body)?);
                    (tell::DONE, Vec::new())
                }
                ask::PING => (tell::PONG, Vec::new()),
                _ => return Err(io::ErrorKind::InvalidData.into()),
            };
            pipe.send(kind, &told, PATIENCE)?;
        }
    }

    fn meet(&self, me: u64, asked: Return) {
        let mut life = locked(&self.life);
        let has_crashed = !life.said_goodbye;
        let is_new = life.pid.replace(asked.pid) != Some(asked.pid);
        life.said_goodbye &= !is_new;
        life.lattice.insert(me);
        life.owner = asked.is_needed.then_some(me);
        life.program = asked.program;
        life.since = Instant::now();
        drop(life);
        self.changed.notify_all();
        if is_new {
            for kept in locked(&self.terminals).values() {
                kept.lattice_left(has_crashed);
            }
        }
    }

    pub fn close(&self) {
        self.is_closing.store(true, Ordering::SeqCst);
        locked(&self.life).closes = true;
        self.changed.notify_all();
    }

    fn start(self: &Arc<Self>, start: Start) -> io::Result<()> {
        let mut terminals = locked(&self.terminals);
        if self.is_closing.load(Ordering::SeqCst) || terminals.contains_key(&start.id) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let id = start.id.clone();
        let server = Arc::downgrade(self);
        let kept = Kept::open(start, move |id| {
            if let Some(server) = server.upgrade() {
                locked(&server.terminals).remove(id);
                drop(locked(&server.life));
                server.changed.notify_all();
            }
        })?;
        terminals.insert(id, kept);
        Ok(())
    }

    fn order(&self, kept: &Arc<Kept>, kind: u8, body: Vec<u8>) -> io::Result<()> {
        match kind {
            ask::INPUT => kept.order(Order::Input(body)),
            ask::SIZE => kept.resize(taken(&body)?),
            ask::LOOK => kept.look(taken(&body)?),
            ask::NOTE if body.len() <= MOST_NOTED => {
                kept.note(String::from_utf8_lossy(&body).into_owned());
            }
            ask::CLEAR => kept.clear(body == [1]),
            ask::SEEN => kept.seen(),
            ask::LOADED => kept.loaded(),
            ask::PING => kept.answer(tell::PONG),
            ask::END => {
                if kept.dismiss() {
                    locked(&self.terminals).retain(|_, known| !Arc::ptr_eq(known, kept));
                }
            }
            _ => return Err(io::ErrorKind::InvalidData.into()),
        }
        Ok(())
    }

    fn holds(&self) -> bool {
        locked(&self.terminals).values().any(|kept| kept.holds())
    }

    fn wait_until_unneeded(&self, waits: Duration, outside: Option<&dyn Outside>) {
        let mut life = locked(&self.life);
        while !life.closes {
            let left = Left {
                alone: life.since.elapsed(),
                is_open: !life.lattice.is_empty(),
                is_needed: life.owner.is_some(),
                holds: self.holds(),
                has_crashed: !life.said_goodbye,
                can_bring_back: life.program.is_some(),
            };
            life = match (left.next(waits, outside.is_none()), outside) {
                (Next::Ends, _) => break,
                (Next::BringsBack, Some(outside)) => {
                    let program = life.program.clone().unwrap_or_default();
                    drop(life);
                    self.bring_back(&program, waits, outside);
                    locked(&self.life)
                }
                (Next::Waits(Some(limit)), _) => {
                    let waited = self.changed.wait_timeout(life, limit);
                    waited.unwrap_or_else(PoisonError::into_inner).0
                }
                _ => {
                    let waited = self.changed.wait(life);
                    waited.unwrap_or_else(PoisonError::into_inner)
                }
            };
        }
        self.is_closing.store(true, Ordering::SeqCst);
    }

    pub fn is_settled(&self) -> bool {
        let life = locked(&self.life);
        life.closes || !life.lattice.is_empty() || !self.holds()
    }

    pub fn settles_within(&self, limit: Duration) -> bool {
        let started = Instant::now();
        while !self.is_settled() && started.elapsed() < limit {
            let left = limit.saturating_sub(started.elapsed()).min(LOOKS_AGAIN);
            drop(self.changed.wait_timeout(locked(&self.life), left));
        }
        self.is_settled()
    }

    fn end(&self) {
        let terminals = std::mem::take(&mut *locked(&self.terminals));
        for kept in terminals.values() {
            kept.dismiss();
        }
        let started = Instant::now();
        while started.elapsed() < ENDS_WITHIN && terminals.values().any(|kept| !kept.is_over()) {
            std::thread::sleep(Duration::from_millis(10));
        }
        for pipe in locked(&self.life).connected.values() {
            pipe.cut();
        }
    }
}
