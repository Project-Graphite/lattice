use super::claude::{Told, asked, reply};
use super::{Answer, Command, Connection, Event};
use crate::mailbox::Mailbox;
use crate::pipe::{self, Listener, Pipe};
use crate::system;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

pub const ARG: &str = "--bridge";
const CONNECTS_WITHIN: Duration = Duration::from_secs(3);
const ANSWERED_WITHIN: Duration = Duration::from_secs(590);

struct Asking {
    is_of_turn: bool,
    answers: Sender<Answer>,
}

struct Shared {
    address: String,
    told: Mailbox<Event>,
    is_taken: AtomicBool,
    is_closed: AtomicBool,
    in_front: AtomicBool,
    hears: Mutex<Option<Sender<Value>>>,
    asked: Mutex<HashMap<String, Asking>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn open(data: &Path) -> io::Result<(String, Connection)> {
    let mut random = [0; 16];
    system::random(&mut random)?;
    let address = pipe::of_session(data, &random.map(|byte| format!("{byte:02x}")).concat());
    let mut listener = Listener::new(&address)?;
    let shared = Arc::new(Shared {
        address: address.clone(),
        told: Mailbox::new(),
        is_taken: AtomicBool::new(false),
        is_closed: AtomicBool::new(false),
        in_front: AtomicBool::new(false),
        hears: Mutex::default(),
        asked: Mutex::default(),
    });
    let serving = shared.clone();
    thread::Builder::new()
        .name("bridge".to_owned())
        .spawn(move || {
            while let Ok(pipe) = listener.accept()
                && !serving.is_closed.load(Ordering::SeqCst)
            {
                let shared = serving.clone();
                thread::spawn(move || shared.serve(pipe));
            }
            if cfg!(unix) {
                let _ = std::fs::remove_file(&serving.address);
            }
        })?;
    let told = shared.told.clone();
    Ok((
        address,
        Connection::new(told, move |command| shared.obey(command)),
    ))
}

impl Shared {
    fn serve(&self, pipe: Pipe) -> io::Result<()> {
        let mut lines = BufReader::new(&pipe);
        let mut first = String::new();
        lines.read_line(&mut first)?;
        let first = serde_json::from_str::<Value>(&first)?;
        match first["role"].as_str() {
            Some("tell") if !self.is_taken.swap(true, Ordering::SeqCst) => {
                let mut told = Told::default();
                for line in lines.lines().map_while(Result::ok) {
                    if let Ok(said) = serde_json::from_str(&line) {
                        for event in told.hear(&said) {
                            if matches!(event, Event::Over(_)) {
                                locked(&self.asked).retain(|_, asking| !asking.is_of_turn);
                            }
                            self.told.send(event);
                        }
                    }
                }
                locked(&self.asked).clear();
                *locked(&self.hears) = None;
                self.is_taken.store(false, Ordering::SeqCst);
                self.told.send(Event::Gone(None));
            }
            Some("hear") => {
                drop(lines);
                let (says, said) = channel();
                {
                    let mut hears = locked(&self.hears);
                    if hears.is_some() {
                        return Ok(());
                    }
                    let is_in_front = self.in_front.load(Ordering::SeqCst);
                    let _ = says.send(json!({"k": "front", "on": is_in_front}));
                    *hears = Some(says);
                }
                for said in said {
                    (&pipe).write_all(format!("{said}\n").as_bytes())?;
                }
            }
            Some("ask") => {
                let answer = self.wait(&first);
                (&pipe).write_all(format!("{answer}\n").as_bytes())?;
                pipe::finish(&pipe)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn wait(&self, first: &Value) -> Value {
        let (answers, answer) = channel();
        let asked = asked(first);
        let key = asked.key.clone();
        {
            let mut waiting = locked(&self.asked);
            if !self.in_front.load(Ordering::SeqCst) {
                return json!({});
            }
            waiting.insert(
                key.clone(),
                Asking {
                    is_of_turn: first["agent"].is_null(),
                    answers,
                },
            );
        }
        self.told.send(Event::Asks(asked));
        let answer = answer
            .recv_timeout(ANSWERED_WITHIN)
            .map_or(json!({}), reply);
        locked(&self.asked).remove(&key);
        self.told.send(Event::Settled(key));
        answer
    }

    fn say(&self, said: Value) {
        if let Some(hears) = &*locked(&self.hears) {
            let _ = hears.send(said);
        }
    }

    fn obey(&self, command: Command) {
        match command {
            Command::Front(on) => {
                let mut waiting = locked(&self.asked);
                if self.in_front.swap(on, Ordering::SeqCst) != on {
                    self.say(json!({"k": "front", "on": on}));
                }
                if !on {
                    waiting.clear();
                }
            }
            Command::Stop => self.say(json!({"k": "stop"})),
            Command::Answer { key, answer } => {
                if let Some(asking) = locked(&self.asked).remove(&key) {
                    let _ = asking.answers.send(answer);
                }
            }
            Command::End => {
                self.is_closed.store(true, Ordering::SeqCst);
                locked(&self.asked).clear();
                *locked(&self.hears) = None;
                let _ = pipe::connect(&self.address);
            }
            _ => {}
        }
    }
}

fn connect(address: &str) -> io::Result<Pipe> {
    let since = Instant::now();
    loop {
        match pipe::connect(address) {
            Err(_) if since.elapsed() < CONNECTS_WITHIN => {
                thread::sleep(Duration::from_millis(10));
            }
            connected => return connected,
        }
    }
}

pub fn help() -> io::Result<()> {
    let mut told = BufReader::new(io::stdin());
    let mut first = String::new();
    told.read_line(&mut first)?;
    let said = serde_json::from_str::<Value>(&first)?;
    let address = said["address"].as_str().unwrap_or_default();
    let mut pipe = connect(address)?;
    pipe.write_all(first.as_bytes())?;
    if said["role"] == "ask" {
        io::copy(&mut pipe, &mut io::stdout())?;
        return Ok(());
    }
    let mut hears = connect(address)?;
    hears.write_all(b"{\"role\":\"hear\"}\n")?;
    thread::spawn(move || {
        let _ = io::copy(&mut hears, &mut io::stdout());
        std::process::exit(0);
    });
    io::copy(&mut told, &mut pipe).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    struct Heard<'a>(&'a Connection, VecDeque<Event>);

    impl Heard<'_> {
        fn next(&mut self) -> Event {
            let since = Instant::now();
            loop {
                if let Some(event) = self.1.pop_front() {
                    return event;
                }
                let mut cx = Context::from_waker(Waker::noop());
                match pin!(self.0.told.receive()).poll(&mut cx) {
                    Poll::Ready(events) => self.1.extend(events),
                    Poll::Pending => {
                        assert!(since.elapsed() < Duration::from_secs(10), "nothing came");
                        thread::sleep(Duration::from_millis(5));
                    }
                }
            }
        }
    }

    fn line(pipe: &Pipe) -> Value {
        let mut line = String::new();
        BufReader::new(pipe).read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or_default()
    }

    #[test]
    fn a_session_tells_hears_and_asks_through_one_address() {
        let data = std::env::temp_dir();
        let (address, connection) = open(&data).unwrap();
        let mut heard = Heard(&connection, VecDeque::new());
        let join = |first: &str| {
            let mut pipe = connect(&address).unwrap();
            pipe.write_all(format!("{first}\n").as_bytes()).unwrap();
            pipe
        };
        let mut tells = join(r#"{"role":"tell"}"#);
        tells.write_all(b"{\"k\":\"turn\"}\n").unwrap();
        assert_eq!(heard.next(), Event::Began);
        let hears = join(r#"{"role":"hear"}"#);
        assert_eq!(line(&hears), json!({"k": "front", "on": false}));
        let question = r#"{"role":"ask","tool":"Bash","input":{"command":"ls"}}"#;
        assert_eq!(line(&join(question)), json!({}));
        connection.tell(Command::Front(true));
        assert_eq!(line(&hears), json!({"k": "front", "on": true}));
        let ask = |heard: &mut Heard| {
            let asks = join(question);
            let Event::Asks(asked) = heard.next() else {
                panic!("it did not ask");
            };
            assert_eq!(asked.tool, "Bash");
            (asks, asked.key)
        };
        let (asks, key) = ask(&mut heard);
        connection.tell(Command::Answer {
            key: key.clone(),
            answer: Answer::Allow,
        });
        assert_eq!(line(&asks), json!({"decision": "allow"}));
        assert_eq!(heard.next(), Event::Settled(key));
        let (asks, key) = ask(&mut heard);
        connection.tell(Command::Front(false));
        assert_eq!(line(&asks), json!({}));
        assert_eq!(heard.next(), Event::Settled(key));
        drop(tells);
        assert_eq!(heard.next(), Event::Gone(None));
        connection.tell(Command::End);
        let since = Instant::now();
        while pipe::connect(&address).is_ok() {
            assert!(since.elapsed() < Duration::from_secs(10));
        }
    }
}
