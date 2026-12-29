use super::pipe::Pipe;
use super::start::{Place, outlives};
use super::terminal::{Kept, Order};
use super::wire::{
    Attach, Goodbye, Hello, LEVEL, MOST_ASKED, MOST_NOTED, PROTOCOL, Start, Welcome, ask, put,
    taken, tell,
};
use crate::mailbox::locked;
use crate::system;
use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub const ALONE_FOR: Duration = Duration::from_secs(30);
const PATIENCE: Duration = Duration::from_secs(1);
const GREETS_WITHIN: Duration = Duration::from_secs(5);
const ENDS_WITHIN: Duration = Duration::from_secs(8);
const HELLO_SIZE: usize = 4096;

struct Life {
    connected: HashMap<u64, Arc<Pipe>>,
    since: Instant,
    closes: bool,
}

struct Server {
    terminals: Mutex<HashMap<String, Arc<Kept>>>,
    life: Mutex<Life>,
    changed: Condvar,
    is_closing: AtomicBool,
    next: AtomicU64,
    token: String,
}

pub fn ends(alone: Duration, waits: Duration, holds: bool, is_test_copy: bool) -> bool {
    alone >= waits && (is_test_copy || !holds)
}

pub fn run(data: &Path, waits: Duration, is_test_copy: bool) -> io::Result<()> {
    let place = Place::new(data);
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
            since: Instant::now(),
            closes: false,
        }),
        changed: Condvar::new(),
        is_closing: AtomicBool::new(false),
        next: AtomicU64::new(1),
        token: token.to_owned(),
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
    server.wait_until_unneeded(waits, is_test_copy);
    std::fs::remove_file(place.file()).ok();
    server.end();
    Pipe::connect(&name, PATIENCE).ok();
    Ok(())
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
            level: LEVEL,
            pid: std::process::id(),
            outlives: outlives(),
        };
        let mut attached = None;
        let parted = pipe
            .send(tell::WELCOME, &put(&welcome)?, PATIENCE)
            .and_then(|()| self.listen(me, pipe, &mut attached));
        if let Some(kept) = attached {
            kept.leave(me);
        }
        let mut life = locked(&self.life);
        life.connected.remove(&me);
        life.since = Instant::now();
        drop(life);
        self.changed.notify_all();
        parted
    }

    fn listen(
        self: &Arc<Self>,
        me: u64,
        pipe: &Arc<Pipe>,
        attached: &mut Option<Arc<Kept>>,
    ) -> io::Result<()> {
        loop {
            let (kind, body) = pipe.receive(None, MOST_ASKED)?;
            if let Some(kept) = attached {
                self.order(kept, kind, body)?;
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
                        *attached = Some(kept.clone());
                        let pipe = pipe.clone();
                        std::thread::Builder::new()
                            .name("reader".to_owned())
                            .spawn(move || kept.hand_over(me, &pipe))?;
                        continue;
                    }
                    (tell::UNKNOWN, Vec::new())
                }
                ask::GOODBYE => {
                    if taken::<Goodbye>(&body)?.closes {
                        self.is_closing.store(true, Ordering::SeqCst);
                        locked(&self.life).closes = true;
                        self.changed.notify_all();
                    }
                    (tell::DONE, Vec::new())
                }
                ask::PING => (tell::PONG, Vec::new()),
                _ => return Err(io::ErrorKind::InvalidData.into()),
            };
            pipe.send(kind, &told, PATIENCE)?;
        }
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
            ask::SIZE => kept.order(Order::Size(taken(&body)?)),
            ask::LOOK => kept.look(taken(&body)?),
            ask::NOTE if body.len() <= MOST_NOTED => {
                kept.note(String::from_utf8_lossy(&body).into_owned());
            }
            ask::CLEAR => kept.clear(body == [1]),
            ask::SEEN => kept.seen(),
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

    fn wait_until_unneeded(&self, waits: Duration, is_test_copy: bool) {
        let mut life = locked(&self.life);
        while !life.closes {
            let alone = life.since.elapsed();
            let is_alone = life.connected.is_empty();
            if is_alone && ends(alone, waits, self.holds(), is_test_copy) {
                break;
            }
            life = if is_alone && alone < waits {
                let waited = self.changed.wait_timeout(life, waits - alone);
                waited.unwrap_or_else(PoisonError::into_inner).0
            } else {
                let waited = self.changed.wait(life);
                waited.unwrap_or_else(PoisonError::into_inner)
            };
        }
        self.is_closing.store(true, Ordering::SeqCst);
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
