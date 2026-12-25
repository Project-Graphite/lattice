use super::claude::{Told, asked, reply};
use super::{Answer, Command, Connection, Event};
use crate::mailbox::Mailbox;
use crate::socket::{self, Listener, Stream};
use crate::system;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};
use std::thread;
use std::time::Duration;

pub const ARG: &str = "--bridge";
const ANSWERED_WITHIN: Duration = Duration::from_secs(590);

struct Asking {
    is_of_turn: bool,
    answers: Sender<Answer>,
}

#[derive(Default)]
struct Session {
    taken_by: Option<Value>,
    told: Told,
    hears: Option<Arc<Stream>>,
    in_front: bool,
    stops: bool,
}

struct Shared {
    address: String,
    told: Mailbox<Event>,
    is_closed: AtomicBool,
    session: Mutex<Session>,
    asked: Mutex<HashMap<String, Asking>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn open(data: &Path) -> io::Result<(String, Connection)> {
    static SWEPT: Once = Once::new();
    let folder = data.join("bridge");
    SWEPT.call_once(|| {
        let _ = fs::remove_dir_all(&folder);
    });
    fs::create_dir_all(&folder)?;
    let mut random = [0; 8];
    system::random(&mut random)?;
    let name = random.map(|byte| format!("{byte:02x}")).concat();
    let address = folder.join(name).to_string_lossy().into_owned();
    let mut listener = Listener::new(&address)?;
    let shared = Arc::new(Shared {
        address: address.clone(),
        told: Mailbox::new(),
        is_closed: AtomicBool::new(false),
        session: Mutex::default(),
        asked: Mutex::default(),
    });
    let serving = shared.clone();
    thread::Builder::new()
        .name("bridge".to_owned())
        .spawn(move || {
            while let Ok(stream) = listener.accept()
                && !serving.is_closed.load(Ordering::SeqCst)
            {
                let shared = serving.clone();
                thread::spawn(move || shared.serve(&Arc::new(stream)));
            }
            let _ = fs::remove_file(&serving.address);
        })?;
    let told = shared.told.clone();
    Ok((
        address,
        Connection::new(told, move |command| shared.obey(command)),
    ))
}

impl Session {
    fn say(&mut self) -> io::Result<()> {
        self.hears.take().map_or(Ok(()), |stream| {
            let stops = std::mem::take(&mut self.stops);
            answer(&stream, &json!({"front": self.in_front, "stop": stops}))
        })
    }
}

impl Shared {
    fn serve(&self, stream: &Arc<Stream>) -> io::Result<()> {
        let said = serde_json::from_str::<Value>(&body(stream)?)?;
        let me = &said["me"];
        if locked(&self.session)
            .taken_by
            .get_or_insert_with(|| me.clone())
            != me
        {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        match said["role"].as_str() {
            Some("tell") => {
                self.hear(&said["list"]);
                answer(stream, &json!({}))
            }
            Some("hear") => self.hold(stream, said["front"] == true),
            Some("ask") => answer(stream, &self.wait(&said)),
            _ => {
                self.lose();
                answer(stream, &json!({}))
            }
        }
    }

    fn hear(&self, said: &Value) {
        let said = said.as_array().into_iter().flatten();
        let events = {
            let told = &mut locked(&self.session).told;
            said.flat_map(|said| told.hear(said)).collect::<Vec<_>>()
        };
        for event in events {
            if matches!(event, Event::Over(_)) {
                locked(&self.asked).retain(|_, asking| !asking.is_of_turn);
            }
            self.told.send(event);
        }
    }

    fn hold(&self, stream: &Arc<Stream>, known: bool) -> io::Result<()> {
        {
            let mut session = locked(&self.session);
            session.hears = Some(stream.clone());
            if session.stops || session.in_front != known {
                return session.say();
            }
        }
        stream.set_read_timeout(Some(ANSWERED_WITHIN))?;
        let left = (&**stream).read(&mut [0]);
        let mut session = locked(&self.session);
        let is_held = session
            .hears
            .as_ref()
            .is_some_and(|held| Arc::ptr_eq(held, stream));
        match left {
            _ if !is_held => Ok(()),
            Err(problem)
                if matches!(
                    problem.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                session.say()
            }
            _ => {
                drop(session);
                self.lose();
                Ok(())
            }
        }
    }

    fn release(&self) {
        locked(&self.asked).clear();
        let mut session = locked(&self.session);
        session.taken_by = None;
        session.told = Told::default();
        session.stops = false;
        if let Some(stream) = session.hears.take() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    fn lose(&self) {
        self.release();
        self.told.send(Event::Gone(None));
    }

    fn wait(&self, first: &Value) -> Value {
        let (answers, answer) = channel();
        let asked = asked(first);
        let key = asked.key.clone();
        {
            let mut waiting = locked(&self.asked);
            if !locked(&self.session).in_front {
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

    fn obey(&self, command: Command) {
        match command {
            Command::Front(on) => {
                let mut waiting = locked(&self.asked);
                let mut session = locked(&self.session);
                if session.in_front != on {
                    session.in_front = on;
                    let _ = session.say();
                }
                if !on {
                    waiting.clear();
                }
            }
            Command::Stop => {
                let mut session = locked(&self.session);
                session.stops = true;
                let _ = session.say();
            }
            Command::Answer { key, answer } => {
                if let Some(asking) = locked(&self.asked).remove(&key) {
                    let _ = asking.answers.send(answer);
                }
            }
            Command::End => {
                self.is_closed.store(true, Ordering::SeqCst);
                self.release();
                let _ = socket::connect(&self.address);
            }
            _ => {}
        }
    }
}

fn send(mut to: &Stream, first: &str, said: &str) -> io::Result<()> {
    let length = said.len();
    to.write_all(
        format!("{first}\r\nConnection: close\r\nContent-Length: {length}\r\n\r\n{said}")
            .as_bytes(),
    )
}

fn answer(to: &Stream, said: &Value) -> io::Result<()> {
    send(to, "HTTP/1.1 200 OK", &said.to_string())
}

fn body(from: &Stream) -> io::Result<String> {
    let mut from = BufReader::new(from);
    let mut length = 0;
    loop {
        let mut line = String::new();
        if from.read_line(&mut line)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        match line.split_once(':') {
            Some((name, value)) if name.eq_ignore_ascii_case("content-length") => {
                length = value.trim().parse().map_err(io::Error::other)?;
            }
            None if line.trim().is_empty() => break,
            _ => {}
        }
    }
    let mut body = vec![0; length];
    from.read_exact(&mut body)?;
    String::from_utf8(body).map_err(io::Error::other)
}

fn post(address: &str, said: &str) -> io::Result<String> {
    let lattice = socket::connect(address)?;
    send(&lattice, "POST / HTTP/1.1", said)?;
    body(&lattice)
}

pub fn help(address: &str) -> io::Result<()> {
    for line in io::stdin().lines() {
        let (line, address) = (line?, address.to_owned());
        thread::spawn(move || {
            let (number, said) = line.split_once(' ')?;
            let answer = post(&address, said).unwrap_or_default();
            writeln!(io::stdout(), "{number} {answer}").ok()
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};
    use std::thread::JoinHandle;
    use std::time::Instant;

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

    #[test]
    fn a_session_tells_hears_and_asks_through_one_address() {
        let data = std::env::temp_dir().join(format!("lattice-bridge-{}", std::process::id()));
        let (address, connection) = open(&data).unwrap();
        let mut heard = Heard(&connection, VecDeque::new());
        let say = |said: Value| -> JoinHandle<Value> {
            let address = address.clone();
            thread::spawn(move || {
                let answer = post(&address, &said.to_string()).unwrap_or_default();
                serde_json::from_str(&answer).unwrap_or_default()
            })
        };
        let said = |answer: JoinHandle<Value>| answer.join().unwrap();
        let hears = |front: bool| say(json!({"role": "hear", "front": front}));
        let told = say(json!({"role": "tell", "list": [{"k": "turn"}]}));
        assert_eq!(said(told), json!({}));
        assert_eq!(heard.next(), Event::Began);
        let question = json!({"role": "ask", "tool": "Bash", "input": {"command": "ls"}});
        assert_eq!(said(say(question.clone())), json!({}));
        let hearing = hears(false);
        connection.tell(Command::Front(true));
        assert_eq!(said(hearing), json!({"front": true, "stop": false}));
        connection.tell(Command::Stop);
        assert_eq!(said(hears(true)), json!({"front": true, "stop": true}));
        let ask = |heard: &mut Heard| {
            let asks = say(question.clone());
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
        assert_eq!(said(asks), json!({"decision": "allow"}));
        assert_eq!(heard.next(), Event::Settled(key));
        let (asks, key) = ask(&mut heard);
        connection.tell(Command::Front(false));
        assert_eq!(said(asks), json!({}));
        assert_eq!(heard.next(), Event::Settled(key));
        let stranger = say(json!({"me": "another", "role": "tell", "list": [{"k": "turn"}]}));
        assert_eq!(said(stranger), Value::Null);
        let leaves = socket::connect(&address).unwrap();
        send(
            &leaves,
            "POST / HTTP/1.1",
            r#"{"role":"hear","front":false}"#,
        )
        .unwrap();
        thread::sleep(Duration::from_millis(50));
        drop(leaves);
        assert_eq!(heard.next(), Event::Gone(None));
        connection.tell(Command::End);
        let since = Instant::now();
        while socket::connect(&address).is_ok() || Path::new(&address).exists() {
            assert!(since.elapsed() < Duration::from_secs(10));
        }
        fs::remove_dir_all(data).unwrap();
    }
}
