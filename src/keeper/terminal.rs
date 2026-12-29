use super::pipe::{Pipe, frame};
use super::wire::{self, Ended, Listed, Look, MOST_AT_ONCE, Size, Start, tell};
use crate::mailbox::locked;
use crate::screen::Screen;
use crate::system::{end_if_it_stays, is_running};
use crate::terminal::config;
use alacritty_terminal::event::{Event, EventListener, OnResize};
use alacritty_terminal::tty::{
    self, ChildEvent, EventedPty, EventedReadWrite, Options, PTY_CHILD_EVENT_TOKEN, Pty, Shell,
};
use alacritty_terminal::vte::ansi::Rgb;
use polling::os::iocp::{CompletionPacket, PollerIocpExt};
use polling::{Event as PollEvent, Events, PollMode, Poller};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const MOST_QUEUED: usize = 1 << 20;
const PATIENCE: Duration = Duration::from_secs(1);
const LAST_WORDS: Duration = Duration::from_millis(100);
const LOOKS_AGAIN: Duration = Duration::from_millis(20);
const ENDS_WITHIN: Duration = Duration::from_secs(6);
const MOST_CRASHES: u32 = 2;

pub enum Order {
    Input(Vec<u8>),
    Size(Size),
    End,
}

#[derive(Clone, Default)]
struct Questions(Arc<Mutex<Vec<Event>>>);

impl EventListener for Questions {
    fn send_event(&self, event: Event) {
        if matches!(
            event,
            Event::PtyWrite(_) | Event::ColorRequest(..) | Event::TextAreaSizeRequest(_)
        ) {
            locked(&self.0).push(event);
        }
    }
}

struct State {
    screen: Screen<Questions>,
    size: Size,
    look: Look,
    place: u64,
    queue: VecDeque<Vec<u8>>,
    queued: usize,
    reader: Option<u64>,
    ended: Option<Ended>,
    is_over: bool,
    is_seen: bool,
    is_dismissed: bool,
    is_loading: bool,
    crashes: u32,
    note: String,
}

impl State {
    fn push(&mut self, kind: u8, body: &[u8]) {
        if self.reader.is_some() {
            let frame = frame(kind, body);
            self.queued += frame.len();
            self.queue.push_back(frame);
        }
    }

    fn take(&mut self, bytes: &[u8]) {
        let whole = self.screen.feed(bytes);
        if !whole.is_empty() {
            let mut told = self.place.to_le_bytes().to_vec();
            told.extend(&*whole);
            self.place += whole.len() as u64;
            self.push(tell::OUTPUT, &told);
        }
    }

    fn change(&mut self, size: Size) {
        self.size = size;
        self.screen.resize(size);
        if let Ok(told) = wire::put(&size) {
            self.push(tell::SIZE, &told);
        }
    }

    fn holds(&self) -> bool {
        self.ended.is_none() || !self.is_seen
    }

    fn is_full(&self) -> bool {
        self.queued > MOST_QUEUED
    }

    fn let_go(&mut self) {
        self.reader = None;
        self.queue.clear();
        self.queued = 0;
    }
}

pub struct Kept {
    id: String,
    state: Mutex<State>,
    changed: Condvar,
    orders: Sender<Order>,
    poller: Arc<Poller>,
    pid: u32,
    began: Instant,
}

impl Kept {
    pub fn open(start: Start, gone: impl FnOnce(&str) + Send + 'static) -> io::Result<Arc<Self>> {
        let poller = Arc::new(Poller::new()?);
        let pty = tty::new(
            &Options {
                shell: Some(Shell::new(start.program, start.args)),
                working_directory: start.cwd,
                drain_on_exit: true,
                env: start.env.into_iter().collect(),
                escape_args: true,
            },
            start.size.into(),
            0,
        )?;
        let questions = Questions::default();
        let (orders, given) = channel();
        let kept = Arc::new(Self {
            id: start.id,
            state: Mutex::new(State {
                screen: Screen::new(
                    &start.size,
                    config(start.look.history, start.look.cursor),
                    questions.clone(),
                ),
                size: start.size,
                look: start.look,
                place: 0,
                queue: VecDeque::new(),
                queued: 0,
                reader: None,
                ended: None,
                is_over: false,
                is_seen: false,
                is_dismissed: false,
                is_loading: false,
                crashes: 0,
                note: start.note,
            }),
            changed: Condvar::new(),
            orders,
            poller,
            pid: pty.child_watcher().pid().map_or(0, |pid| pid.get()),
            began: Instant::now(),
        });
        let followed = kept.clone();
        std::thread::Builder::new()
            .name("terminal".to_owned())
            .spawn(move || {
                followed.follow(pty, given, &questions);
                let is_dismissed = {
                    let mut state = followed.state();
                    state.is_over = true;
                    followed.changed.notify_all();
                    state.is_dismissed
                };
                if is_dismissed {
                    gone(&followed.id);
                }
            })?;
        Ok(kept)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        locked(&self.state)
    }

    pub fn order(&self, order: Order) {
        if self.orders.send(order).is_ok() {
            let _ = self.poller.notify();
        }
    }

    pub fn resize(&self, size: Size) {
        let mut state = self.state();
        if state.ended.is_none() {
            return self.order(Order::Size(size));
        }
        state.change(size);
        drop(state);
        self.changed.notify_all();
    }

    pub fn dismiss(&self) -> bool {
        let mut state = self.state();
        state.is_dismissed = true;
        if !state.is_over {
            drop(state);
            self.order(Order::End);
            return false;
        }
        true
    }

    pub fn is_over(&self) -> bool {
        self.state().is_over
    }

    pub fn holds(&self) -> bool {
        self.state().holds()
    }

    pub fn loaded(&self) {
        let mut state = self.state();
        (state.is_loading, state.crashes) = (false, 0);
    }

    pub fn lattice_left(&self, has_crashed: bool) {
        let mut state = self.state();
        if std::mem::take(&mut state.is_loading) && has_crashed {
            state.crashes += 1;
        }
    }

    pub fn is_withheld(&self) -> bool {
        self.state().crashes >= MOST_CRASHES
    }

    pub fn seen(&self) {
        self.state().is_seen = true;
    }

    pub fn note(&self, note: String) {
        self.state().note = note;
    }

    pub fn look(&self, look: Look) {
        let mut state = self.state();
        state.screen.configure(config(look.history, look.cursor));
        state.look = look;
    }

    pub fn answer(&self, kind: u8) {
        self.state().push(kind, &[]);
        self.changed.notify_all();
    }

    pub fn listed(&self) -> Listed {
        let state = self.state();
        Listed {
            id: self.id.clone(),
            pid: self.pid,
            ended: state.ended.clone(),
            note: state.note.clone(),
            is_held: state.holds(),
        }
    }

    fn ran_ms(&self) -> u64 {
        self.began.elapsed().as_millis() as u64
    }

    fn follow(&self, mut pty: Pty, orders: Receiver<Order>, questions: &Questions) {
        let code = self.run(&mut pty, &orders, questions).ok().flatten();
        let ended = Ended {
            code: code.unwrap_or(1),
            ran_ms: self.ran_ms(),
        };
        if code.is_none() {
            end_if_it_stays(self.pid);
        }
        let _ = pty.deregister(&self.poller);
        let closing = std::thread::spawn(move || drop(pty));
        let started = Instant::now();
        let closes = || !closing.is_finished() || code.is_none() && is_running(self.pid);
        while closes() && started.elapsed() < ENDS_WITHIN {
            std::thread::sleep(LOOKS_AGAIN);
        }
        let mut state = self.state();
        for order in orders.try_iter() {
            if let Order::Size(size) = order {
                state.change(size);
            }
        }
        if let Ok(told) = wire::put(&ended) {
            state.push(tell::ENDED, &told);
        }
        state.ended = Some(ended);
    }

    fn run(
        &self,
        pty: &mut Pty,
        orders: &Receiver<Order>,
        questions: &Questions,
    ) -> io::Result<Option<i32>> {
        let poller = &self.poller;
        let mut interest = PollEvent::readable(0);
        unsafe { pty.register(poller, interest, PollMode::Level) }?;
        poller.post(CompletionPacket::new(PollEvent::readable(
            PTY_CHILD_EVENT_TOKEN,
        )))?;
        let mut events = Events::new();
        let mut buffer = vec![0; 2 * MOST_AT_ONCE];
        let mut input = VecDeque::<Vec<u8>>::new();
        let mut left: Option<(i32, Instant)> = None;
        let mut has_read = false;
        loop {
            let held = self.state().screen.holds_until();
            let limit = if has_read {
                Some(Duration::ZERO)
            } else if left.is_some() {
                Some(LOOKS_AGAIN)
            } else {
                held.map(|until| until.saturating_duration_since(Instant::now()))
            };
            events.clear();
            poller.wait(&mut events, limit)?;

            if held.is_some_and(|until| Instant::now() >= until) {
                let mut state = self.state();
                state.screen.show_held();
                state.push(tell::SHOWN, &[]);
                self.changed.notify_all();
            }
            while let Ok(order) = orders.try_recv() {
                match order {
                    Order::Input(bytes) => input.push_back(bytes),
                    Order::Size(size) => {
                        self.state().change(size);
                        pty.on_resize(size.into());
                        self.changed.notify_all();
                    }
                    Order::End => return Ok(None),
                }
            }
            if left.is_none()
                && let Some(ChildEvent::Exited(status)) = pty.next_child_event()
            {
                let code = status.and_then(|status| status.code()).unwrap_or_default();
                left = Some((code, Instant::now()));
            }
            let is_full = self.state().is_full();
            let got = if is_full {
                0
            } else {
                pty.reader().read(&mut buffer).unwrap_or_default()
            };
            has_read = got > 0;
            if has_read {
                self.take(&buffer[..got]);
                if let Some((_, since)) = &mut left {
                    *since = Instant::now();
                }
            }
            self.reply(questions, &mut input);
            while let Some(bytes) = input.front_mut() {
                let sent = pty.writer().write(bytes).unwrap_or_default();
                bytes.drain(..sent);
                if !bytes.is_empty() {
                    break;
                }
                input.pop_front();
            }
            let wanted = PollEvent::new(0, !is_full, !input.is_empty());
            if (interest.readable, interest.writable) != (wanted.readable, wanted.writable) {
                interest = wanted;
                pty.reregister(poller, interest, PollMode::Level)?;
            }
            if let Some((code, since)) = left
                && !has_read
                && !is_full
                && since.elapsed() >= LAST_WORDS
            {
                return Ok(Some(code));
            }
        }
    }

    fn take(&self, bytes: &[u8]) {
        self.state().take(bytes);
        self.changed.notify_all();
    }

    pub fn clear(&self, whole: bool) {
        let mut state = self.state();
        if state.screen.rest().is_empty() {
            state.take(if whole { b"\x1b[2J\x1b[3J" } else { b"\x1b[3J" });
        }
        drop(state);
        self.changed.notify_all();
    }

    fn reply(&self, questions: &Questions, input: &mut VecDeque<Vec<u8>>) {
        for question in std::mem::take(&mut *locked(&questions.0)) {
            let state = self.state();
            input.push_back(match question {
                Event::PtyWrite(text) => text.into_bytes(),
                Event::ColorRequest(index, format) => {
                    let Some(&(r, g, b)) = state.look.colors.get(index) else {
                        continue;
                    };
                    format(Rgb { r, g, b }).into_bytes()
                }
                Event::TextAreaSizeRequest(format) => format(state.size.into()).into_bytes(),
                _ => continue,
            });
        }
    }

    pub fn hand_over(&self, me: u64, pipe: &Pipe) {
        let told = self.tell_all(me, pipe).map_err(|problem| problem.kind());
        self.leave(me);
        if let Err(io::ErrorKind::TimedOut | io::ErrorKind::ConnectionAborted) = told {
            pipe.cut();
        }
    }

    pub fn leave(&self, me: u64) {
        let mut state = self.state();
        if state.reader == Some(me) {
            state.let_go();
        }
        drop(state);
        self.changed.notify_all();
        let _ = self.poller.notify();
    }

    fn tell_all(&self, me: u64, pipe: &Pipe) -> io::Result<()> {
        let (head, text) = {
            let mut state = self.state();
            state.let_go();
            let text = state.screen.snapshot();
            (state.reader, state.is_loading) = (Some(me), true);
            let ran_ms = self.ran_ms();
            let head = wire::Screen {
                size: state.size,
                place: state.place,
                pid: self.pid,
                ran_ms: state.ended.as_ref().map_or(ran_ms, |ended| ended.ran_ms),
                ended: state.ended.clone(),
                note: state.note.clone(),
                length: text.len(),
            };
            (head, text)
        };
        self.changed.notify_all();
        let _ = self.poller.notify();
        pipe.send(tell::SCREEN, &wire::put(&head)?, PATIENCE)?;
        for part in text.chunks(MOST_AT_ONCE) {
            pipe.send(tell::PART, part, PATIENCE)?;
        }
        loop {
            let mut state = self
                .changed
                .wait_while(self.state(), |state| {
                    state.reader == Some(me) && state.queue.is_empty()
                })
                .unwrap_or_else(PoisonError::into_inner);
            if state.reader != Some(me) {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
            let Some(frame) = state.queue.pop_front() else {
                continue;
            };
            let was_full = state.is_full();
            state.queued -= frame.len();
            if was_full && !state.is_full() {
                let _ = self.poller.notify();
            }
            drop(state);
            pipe.put(&frame, PATIENCE)?;
        }
    }
}
