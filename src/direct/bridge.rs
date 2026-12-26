use super::claude::{Told, asked, fill, reply};
use super::{Answer, Command, Connection, Event, Until, text};
use crate::base64;
use crate::files;
use crate::mailbox::{Mailbox, locked};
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
use std::sync::{Arc, Mutex, Once};
use std::thread;
use std::time::Duration;

pub const ARG: &str = "--bridge";
const ANSWERED_WITHIN: Duration = Duration::from_secs(590);
const SAVED_WITHIN: Duration = Duration::from_secs(2);

struct Asking {
    at: Value,
    is_of_turn: bool,
    is_form: bool,
    answers: Sender<Answer>,
}

struct Call {
    stream: Stream,
    said: String,
    key: String,
}

#[derive(Default)]
struct Session {
    key: String,
    is_taken: bool,
    told: Told,
    hears: Option<Arc<Call>>,
    in_front: bool,
    takes_forms: bool,
    is_unsaved: bool,
    beside: Option<String>,
    stops: bool,
    name: Option<String>,
    looks: bool,
}

struct Shared {
    address: String,
    told: Mailbox<Event>,
    is_closed: AtomicBool,
    session: Mutex<Session>,
    asked: Mutex<HashMap<String, Asking>>,
}

pub fn open(data: &Path) -> io::Result<(String, Connection)> {
    static SWEPT: Once = Once::new();
    SWEPT.call_once(|| {
        for left in files::with_ending(data, "sock") {
            let _ = fs::remove_file(left);
        }
    });
    fs::create_dir_all(data)?;
    let mut random = [0; 4];
    system::random(&mut random)?;
    let name = format!("{:08x}.sock", u32::from_ne_bytes(random));
    let address = data.join(name).to_string_lossy().into_owned();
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
                thread::spawn(move || shared.serve(stream));
            }
            let _ = fs::remove_file(&serving.address);
        })?;
    let told = shared.told.clone();
    Ok((
        address,
        Connection::new(told, move |command| shared.obey(command)),
    ))
}

impl Call {
    fn answer(&self, told: &Value) -> io::Result<()> {
        let told = told.to_string();
        let proof = proof(&self.key, &[&self.said, &told]);
        let answer = json!({"said": told, "proof": proof}).to_string();
        send(&self.stream, "HTTP/1.1 200 OK", &answer)
    }
}

impl Session {
    fn say(&mut self) -> io::Result<()> {
        self.hears.take().map_or(Ok(()), |call| {
            let stops = std::mem::take(&mut self.stops);
            let mut told = json!({"front": self.in_front, "stop": stops});
            if let Some(beside) = &self.beside {
                told["beside"] = json!(beside);
            }
            if self.is_unsaved {
                told["unsaved"] = true.into();
            }
            if let Some(name) = self.name.take() {
                told["name"] = name.into();
            }
            if std::mem::take(&mut self.looks) {
                told["look"] = true.into();
            }
            call.answer(&told)
        })
    }
}

impl Shared {
    fn meet(&self, stream: Stream) -> io::Result<Call> {
        let sent = serde_json::from_str::<Value>(&body(&stream)?)?;
        let said = text(&sent["said"]);
        let mut session = locked(&self.session);
        let key = match &sent["key"] {
            Value::String(key) if !session.is_taken => key.clone(),
            _ => session.key.clone(),
        };
        if key.is_empty() || sent["proof"] != proof(&key, &[&said]) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        session.key = key.clone();
        session.is_taken = true;
        Ok(Call { stream, said, key })
    }

    fn serve(&self, stream: Stream) -> io::Result<()> {
        let call = Arc::new(self.meet(stream)?);
        let said = serde_json::from_str::<Value>(&call.said)?;
        match said["role"].as_str() {
            Some("tell") => {
                self.hear(&said["list"]);
                call.answer(&json!({}))
            }
            Some("hear") => self.hold(&call, &said),
            Some("ask") => call.answer(&self.wait(&said)),
            Some("save") => {
                let (until, saved) = Until::new();
                let is_over = until.is_over.clone();
                self.told.send(Event::Saves {
                    path: said["path"].as_str().map(str::to_owned),
                    until,
                });
                let _ = saved.recv_timeout(SAVED_WITHIN);
                *locked(&is_over) = true;
                call.answer(&json!({}))
            }
            Some("unask") => {
                locked(&self.asked).retain(|_, asking| asking.at != said["at"]);
                call.answer(&json!({}))
            }
            _ => {
                self.lose();
                call.answer(&json!({}))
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

    fn hold(&self, call: &Arc<Call>, known: &Value) -> io::Result<()> {
        {
            let mut session = locked(&self.session);
            session.hears = Some(call.clone());
            let waits = session.stops || session.looks || session.name.is_some();
            if waits
                || session.in_front != (known["front"] == true)
                || session.is_unsaved != (known["unsaved"] == true)
                || session.beside.as_deref() != known["beside"].as_str()
            {
                return session.say();
            }
        }
        call.stream.set_read_timeout(Some(ANSWERED_WITHIN))?;
        let left = (&call.stream).read(&mut [0]);
        let mut session = locked(&self.session);
        let is_held = session
            .hears
            .as_ref()
            .is_some_and(|held| Arc::ptr_eq(held, call));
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
        session.is_taken = false;
        session.told = Told::default();
        session.stops = false;
        session.name = None;
        session.looks = false;
        (session.in_front, session.takes_forms, session.is_unsaved) = (false, false, false);
        if let Some(call) = session.hears.take() {
            let _ = call.stream.shutdown(Shutdown::Both);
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
        let is_form = first["form"].is_object();
        {
            let mut waiting = locked(&self.asked);
            let session = locked(&self.session);
            if !(session.in_front || is_form && session.takes_forms) {
                return json!({});
            }
            waiting.insert(
                key.clone(),
                Asking {
                    at: first["at"].clone(),
                    is_of_turn: first["agent"].is_null(),
                    is_form,
                    answers,
                },
            );
        }
        self.told.send(Event::Asks(asked));
        let answer =
            answer
                .recv_timeout(ANSWERED_WITHIN)
                .map_or(json!({}), |answer| match &first["form"] {
                    Value::Null => reply(answer),
                    form => fill(form, answer),
                });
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
                    waiting.retain(|_, asking| asking.is_form && session.takes_forms);
                }
            }
            Command::FrontForForms(on) => {
                let mut waiting = locked(&self.asked);
                let mut session = locked(&self.session);
                session.takes_forms = on;
                if !on && !session.in_front {
                    waiting.clear();
                }
            }
            Command::Unsaved(is_unsaved) => {
                let mut session = locked(&self.session);
                if session.is_unsaved != is_unsaved {
                    session.is_unsaved = is_unsaved;
                    let _ = session.say();
                }
            }
            Command::Beside(beside) => {
                let mut session = locked(&self.session);
                session.beside = beside;
                let _ = session.say();
            }
            Command::Stop => {
                let mut session = locked(&self.session);
                session.stops = true;
                let _ = session.say();
            }
            Command::Name(name) => {
                let mut session = locked(&self.session);
                session.name = Some(name);
                let _ = session.say();
            }
            Command::Look => {
                let mut session = locked(&self.session);
                session.looks = true;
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

fn proof(key: &str, said: &[&str]) -> String {
    let words = [&[key], said, &[key]].concat().join("\n");
    base64::encode(&system::sha256(words.as_bytes()))
}

fn send(mut to: &Stream, first: &str, said: &str) -> io::Result<()> {
    let length = said.len();
    to.write_all(
        format!("{first}\r\nConnection: close\r\nContent-Length: {length}\r\n\r\n{said}")
            .as_bytes(),
    )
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

    fn signed(key: &str, said: &Value) -> String {
        let said = said.to_string();
        json!({"proof": proof(key, &[&said]), "said": said, "key": key}).to_string()
    }

    #[test]
    fn a_session_tells_hears_and_asks_through_one_address() {
        let data = std::env::temp_dir().join(format!("lattice-bridge-{}", std::process::id()));
        let (address, connection) = open(&data).unwrap();
        assert_eq!(
            proof("plum", &[r#"{"role":"leave"}"#, "{}"]),
            "kb/IZX7VpVdKSru9VTiW/BeIR1Bq9i9eALBuTQZM5AU="
        );
        let mut heard = Heard(&connection, VecDeque::new());
        let say_as = |key: &'static str, said: Value| -> JoinHandle<Value> {
            let address = address.clone();
            thread::spawn(move || {
                let answer = post(&address, &signed(key, &said)).unwrap_or_default();
                let answer = serde_json::from_str::<Value>(&answer).unwrap_or_default();
                let told = answer["said"].as_str().unwrap_or("null");
                if told != "null" {
                    assert_eq!(answer["proof"], proof(key, &[&said.to_string(), told]));
                }
                serde_json::from_str(told).unwrap()
            })
        };
        let say = |said: Value| say_as("plum", said);
        let said = |answer: JoinHandle<Value>| answer.join().unwrap();
        let hears = |front: bool| say(json!({"role": "hear", "front": front}));
        let told = say(json!({"role": "tell", "list": [{"k": "turn"}]}));
        assert_eq!(said(told), json!({}));
        assert_eq!(heard.next(), Event::Began);
        let saves = say(json!({"role": "save", "path": "gate.rs"}));
        let Event::Saves { path, until } = heard.next() else {
            panic!("it did not ask to save");
        };
        assert_eq!(path.as_deref(), Some("gate.rs"));
        assert!(!saves.is_finished());
        drop(until);
        assert_eq!(said(saves), json!({}));
        let saves = say(json!({"role": "save", "path": "gate.rs"}));
        let Event::Saves { until, .. } = heard.next() else {
            panic!("it did not ask to save");
        };
        assert!(!*locked(&until.is_over));
        assert_eq!(said(saves), json!({}));
        assert!(*locked(&until.is_over));
        let question = json!({"role": "ask", "tool": "Bash", "input": {"command": "ls"}});
        assert_eq!(said(say(question.clone())), json!({}));
        let hearing = hears(false);
        connection.tell(Command::Front(true));
        assert_eq!(said(hearing), json!({"front": true, "stop": false}));
        connection.tell(Command::Stop);
        assert_eq!(said(hears(true)), json!({"front": true, "stop": true}));
        connection.tell(Command::Name("The garden gate".to_owned()));
        assert_eq!(
            said(hears(true)),
            json!({"front": true, "stop": false, "name": "The garden gate"})
        );
        connection.tell(Command::Look);
        let looks = json!({"front": true, "stop": false, "look": true});
        assert_eq!(said(hears(true)), looks);
        let hearing = hears(true);
        connection.tell(Command::Unsaved(true));
        let unsaved = json!({"front": true, "stop": false, "unsaved": true});
        assert_eq!(said(hearing), unsaved);
        connection.tell(Command::Unsaved(false));
        let open = |beside: Option<&str>| {
            connection.tell(Command::Beside(beside.map(str::to_owned)));
        };
        let told = json!({"front": true, "stop": false, "beside": "gate.rs"});
        let hearing = hears(true);
        open(Some("gate.rs"));
        assert_eq!(said(hearing), told);
        assert_eq!(said(hears(true)), told);
        let knows = json!({"role": "hear", "front": true, "beside": "gate.rs"});
        let hearing = say(knows);
        open(None);
        assert_eq!(said(hearing), json!({"front": true, "stop": false}));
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
        connection.tell(Command::Front(true));
        let asks = say(json!({"role": "ask", "at": "7", "agent": "h", "tool": "Bash"}));
        let Event::Asks(asked) = heard.next() else {
            panic!("a helper did not ask");
        };
        assert_eq!(said(say(json!({"role": "unask", "at": "7"}))), json!({}));
        assert_eq!(said(asks), json!({}));
        assert_eq!(heard.next(), Event::Settled(asked.key));
        connection.tell(Command::Front(false));
        let form = json!({"role": "ask", "form": {"mode": "form", "serverName": "orchard",
            "message": "Which tree?", "requestedSchema": {"properties": {"tree": {}}}}});
        assert_eq!(said(say(form.clone())), json!({}));
        connection.tell(Command::FrontForForms(true));
        let asks = say(form);
        let Event::Asks(asked) = heard.next() else {
            panic!("a server did not ask");
        };
        connection.tell(Command::Answer {
            key: asked.key.clone(),
            answer: Answer::Deny {
                message: None,
                stop: false,
            },
        });
        assert_eq!(said(asks), json!({"action": "decline"}));
        assert_eq!(heard.next(), Event::Settled(asked.key));
        connection.tell(Command::FrontForForms(false));
        let turn = json!({"role": "tell", "list": [{"k": "turn"}]});
        assert_eq!(said(say_as("another", turn.clone())), Value::Null);
        let leaves = socket::connect(&address).unwrap();
        let hear = signed("plum", &json!({"role": "hear", "front": false}));
        send(&leaves, "POST / HTTP/1.1", &hear).unwrap();
        thread::sleep(Duration::from_millis(50));
        drop(leaves);
        assert_eq!(heard.next(), Event::Gone(None));
        let mut returns = serde_json::from_str::<Value>(&signed("plum", &turn)).unwrap();
        returns["key"].take();
        assert!(!post(&address, &returns.to_string()).unwrap().is_empty());
        assert_eq!(heard.next(), Event::Began);
        connection.tell(Command::End);
        let since = Instant::now();
        while socket::connect(&address).is_ok() || Path::new(&address).exists() {
            assert!(since.elapsed() < Duration::from_secs(10));
        }
        fs::remove_dir_all(data).unwrap();
    }
}
