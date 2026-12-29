use super::claude::{Told, asked, fill, reply};
use super::{Answer, Command, Connection, Event, Until, text};
use crate::base64;
use crate::files;
use crate::mailbox::{Mailbox, locked};
use crate::socket::{self, Listener, Stream};
use crate::system;
use crate::terminal::LIVES_ON;
use crate::tools::surrounding;
use beacon_core::PermissionKind;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub const ARG: &str = "--bridge";
const ANSWERED_WITHIN: Duration = Duration::from_secs(590);
const SAVED_WITHIN: Duration = Duration::from_secs(2);
const NOTED_WITHIN: Duration = Duration::from_secs(5);
const ACCEPTS_AGAIN: Duration = Duration::from_millis(100);
const SEEN_WITHIN: Duration = Duration::from_secs(60);

struct Asking {
    at: Value,
    is_of_turn: bool,
    is_form: bool,
    waits_for_front: bool,
    is_behind: bool,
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
    ends: Vec<Value>,
    retries: Vec<Value>,
    comments: Vec<Value>,
}

struct Shared {
    address: String,
    told: Mailbox<Event>,
    is_closed: AtomicBool,
    notes_key: bool,
    session: Mutex<Session>,
    asked: Mutex<HashMap<String, Asking>>,
    sights: Mutex<HashMap<String, Sender<Value>>>,
}

pub fn sweep(data: &Path, noted: &[&str]) {
    for left in files::with_ending(data, "sock") {
        if !noted.iter().any(|known| Path::new(known) == left) {
            let _ = fs::remove_file(left);
        }
    }
}

pub fn open(data: &Path, notes_key: bool) -> io::Result<(String, Connection)> {
    fs::create_dir_all(data)?;
    let mut random = [0; 4];
    system::random(&mut random)?;
    let name = format!("{:08x}.sock", u32::from_ne_bytes(random));
    let address = data.join(name).to_string_lossy().into_owned();
    let connection = serve_at(&address, Session::default(), notes_key)?;
    Ok((address, connection))
}

pub fn reopen(address: &str, key: &str) -> io::Result<Connection> {
    let _ = fs::remove_file(address);
    let session = Session {
        key: key.to_owned(),
        is_taken: !key.is_empty(),
        ..Session::default()
    };
    serve_at(address, session, true)
}

fn serve_at(address: &str, session: Session, notes_key: bool) -> io::Result<Connection> {
    let mut listener = Listener::new(address)?;
    let shared = Arc::new(Shared {
        address: address.to_owned(),
        told: Mailbox::new(),
        is_closed: AtomicBool::new(false),
        notes_key,
        session: Mutex::new(session),
        asked: Mutex::default(),
        sights: Mutex::default(),
    });
    let serving = shared.clone();
    thread::Builder::new()
        .name("bridge".to_owned())
        .spawn(move || {
            loop {
                let stream = listener.accept();
                if serving.is_closed.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else {
                    thread::sleep(ACCEPTS_AGAIN);
                    continue;
                };
                let shared = serving.clone();
                thread::spawn(move || shared.serve(stream));
            }
            let _ = fs::remove_file(&serving.address);
        })?;
    let told = shared.told.clone();
    Ok(Connection::new(told, move |command| shared.obey(command)))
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
            for (name, ids) in [
                ("end", &mut self.ends),
                ("again", &mut self.retries),
                ("comments", &mut self.comments),
            ] {
                if !ids.is_empty() {
                    told[name] = std::mem::take(ids).into();
                }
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
        let known = |session: &Session| match &sent["key"] {
            Value::String(key) if !session.is_taken => (key.clone(), *key != session.key),
            _ => (session.key.clone(), false),
        };
        let (key, is_new) = known(&locked(&self.session));
        if key.is_empty()
            || sent["proof"] != proof(&key, &[&said])
            || is_new && self.notes_key && !self.is_noted(&key)
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut session = locked(&self.session);
        if known(&session).0 != key {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        session.key = key.clone();
        session.is_taken = true;
        Ok(Call { stream, said, key })
    }

    fn is_noted(&self, key: &str) -> bool {
        let (until, noted) = Until::new();
        self.told.send(Event::Meets {
            key: key.to_owned(),
            until,
        });
        noted.recv_timeout(NOTED_WITHIN).is_ok()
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
            Some("see") => call.answer(&self.see(&said)),
            Some("hold") => {
                self.stand_by(&said);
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
            let lists = [&session.ends, &session.retries, &session.comments];
            let has_ids = lists.into_iter().any(|ids| !ids.is_empty());
            let waits = session.stops || session.looks || session.name.is_some();
            if has_ids
                || waits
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
        session.ends.clear();
        session.retries.clear();
        session.comments.clear();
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
        let is_behind = asked.kind == PermissionKind::Plan;
        {
            let mut waiting = locked(&self.asked);
            let session = locked(&self.session);
            if !(is_behind || session.in_front || is_form && session.takes_forms) {
                return json!({});
            }
            waiting.insert(
                key.clone(),
                Asking {
                    at: first["at"].clone(),
                    is_of_turn: first["agent"].is_null(),
                    is_form,
                    waits_for_front: false,
                    is_behind,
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

    fn see(&self, said: &Value) -> Value {
        let (sees, seen) = channel();
        let key = text(&said["at"]);
        locked(&self.sights).insert(key.clone(), sees);
        self.told.send(match said["what"].as_str() {
            Some("board") => Event::Draws {
                key: key.clone(),
                said: said.clone(),
            },
            _ => Event::Sees {
                key: key.clone(),
                surrounding: surrounding(said),
            },
        });
        let seen = seen.recv_timeout(SEEN_WITHIN);
        locked(&self.sights).remove(&key);
        seen.unwrap_or_else(|_| json!({}))
    }

    fn stand_by(&self, said: &Value) {
        let (answers, over) = channel();
        let (at, waits_for_front) = (said["at"].to_string(), said["front"] == true);
        {
            let mut waiting = locked(&self.asked);
            if waits_for_front && locked(&self.session).in_front {
                return;
            }
            waiting.insert(
                at.clone(),
                Asking {
                    at: said["at"].clone(),
                    is_of_turn: said["agent"].is_null(),
                    is_form: false,
                    waits_for_front,
                    is_behind: false,
                    answers,
                },
            );
        }
        let _ = over.recv_timeout(ANSWERED_WITHIN);
        locked(&self.asked).remove(&at);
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
                waiting.retain(|_, asking| {
                    let stays = asking.is_behind || asking.is_form && session.takes_forms;
                    !asking.waits_for_front && (on || stays)
                });
            }
            Command::FrontForForms(on) => {
                let mut waiting = locked(&self.asked);
                let mut session = locked(&self.session);
                session.takes_forms = on;
                if !on && !session.in_front {
                    waiting.retain(|_, asking| !asking.is_form);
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
            Command::StopTask(id) => {
                let mut session = locked(&self.session);
                session.ends.push(id.into());
                let _ = session.say();
            }
            Command::Retry { id, words } => {
                let mut session = locked(&self.session);
                session.retries.push(json!({"id": id, "words": words}));
                let _ = session.say();
            }
            Command::Comment { id, text, about } => {
                let mut session = locked(&self.session);
                let comment = json!({"id": id, "text": text, "about": about});
                session.comments.push(comment);
                let _ = session.say();
            }
            Command::Seen { key, seen, picture } => {
                if let Some(sees) = locked(&self.sights).remove(&key) {
                    let _ = sees.send(json!({"seen": seen, "picture": picture}));
                }
            }
            Command::Answer { key, answer } => {
                if let Some(asking) = locked(&self.asked).remove(&key) {
                    let _ = asking.answers.send(answer);
                }
            }
            Command::End if LIVES_ON.load(Ordering::Relaxed) => {}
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

pub struct Caller {
    address: String,
    key: String,
}

impl Caller {
    pub fn new(address: &str) -> io::Result<Self> {
        let mut random = [0; 32];
        system::random(&mut random)?;
        Ok(Self {
            address: address.to_owned(),
            key: base64::encode(&random),
        })
    }

    pub fn say(&self, said: &Value) -> io::Result<Value> {
        let said = said.to_string();
        let sent = json!({"proof": proof(&self.key, &[&said]), "said": said, "key": self.key});
        let answer = serde_json::from_str::<Value>(&post(&self.address, &sent.to_string())?)?;
        let told = text(&answer["said"]);
        if answer["proof"] != proof(&self.key, &[&said, &told]) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(serde_json::from_str(&told)?)
    }
}

pub fn help(address: &str, is_once: bool) -> io::Result<()> {
    for line in io::stdin().lines() {
        let (line, address) = (line?, address.to_owned());
        let answering = thread::spawn(move || {
            let (number, said) = line.split_once(' ')?;
            let answer = post(&address, said).unwrap_or_default();
            writeln!(io::stdout(), "{number} {answer}").ok()
        });
        if is_once {
            answering.join().ok();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::Surrounding;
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
        let (address, connection) = open(&data, false).unwrap();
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
        connection.tell(Command::StopTask("b1".to_owned()));
        assert_eq!(
            said(hears(true)),
            json!({"front": true, "stop": false, "end": ["b1"]})
        );
        connection.tell(Command::Retry {
            id: "c1".to_owned(),
            words: "Once more".to_owned(),
        });
        assert_eq!(
            said(hears(true)),
            json!({"front": true, "stop": false, "again": [{"id": "c1", "words": "Once more"}]})
        );
        connection.tell(Command::Comment {
            id: "said-1".to_owned(),
            text: "ripe".to_owned(),
            about: Some("On Plums".to_owned()),
        });
        let comments = json!([{"id": "said-1", "text": "ripe", "about": "On Plums"}]);
        assert_eq!(
            said(hears(true)),
            json!({"front": true, "stop": false, "comments": comments})
        );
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
        let looks = say(json!({"role": "see", "at": "5", "what": "terminals", "commands": 2}));
        assert_eq!(
            heard.next(),
            Event::Sees {
                key: "5".to_owned(),
                surrounding: Surrounding::Terminals(2)
            }
        );
        connection.tell(Command::Seen {
            key: "5".to_owned(),
            seen: "$ npm test".to_owned(),
            picture: None,
        });
        assert_eq!(said(looks), json!({"seen": "$ npm test", "picture": null}));
        let reads = json!({"role": "see", "at": "9", "what": "board", "action": "read"});
        let draws = say(reads);
        let Event::Draws { key, said: asked } = heard.next() else {
            panic!("it did not ask for the board");
        };
        assert_eq!((key.as_str(), &asked["action"]), ("9", &json!("read")));
        connection.tell(Command::Seen {
            key,
            seen: "{}".to_owned(),
            picture: None,
        });
        assert_eq!(said(draws), json!({"seen": "{}", "picture": null}));
        connection.tell(Command::Front(false));
        let hold = |front: bool| say(json!({"role": "hold", "at": front, "front": front}));
        let (here, elsewhere) = (hold(true), hold(false));
        thread::sleep(Duration::from_millis(50));
        assert!(!here.is_finished() && !elsewhere.is_finished());
        for (at, held) in [(true, here), (false, elsewhere)] {
            assert_eq!(said(say(json!({"role": "unask", "at": at}))), json!({}));
            assert_eq!(said(held), json!({}));
        }
        let here = hold(true);
        thread::sleep(Duration::from_millis(50));
        connection.tell(Command::Front(true));
        assert_eq!(said(here), json!({}));
        assert_eq!(said(hold(true)), json!({}));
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
        let plan = json!({"role": "ask", "at": "8", "tool": "ExitPlanMode", "input": {}});
        let asks = say(plan);
        let Event::Asks(asked) = heard.next() else {
            panic!("a plan did not ask");
        };
        connection.tell(Command::Front(true));
        connection.tell(Command::Front(false));
        connection.tell(Command::Answer {
            key: asked.key.clone(),
            answer: Answer::Deny {
                message: Some("Paint it last".to_owned()),
                stop: false,
            },
        });
        assert_eq!(said(asks)["decision"], "deny");
        assert_eq!(heard.next(), Event::Settled(asked.key));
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

    #[test]
    fn a_session_is_met_once_its_key_is_noted_and_only_it_is_met_again() {
        let name = format!("lattice-bridge-again-{}", std::process::id());
        let data = std::env::temp_dir().join(name);
        let turn = json!({"role": "tell", "list": [{"k": "turn"}]});
        let (address, connection) = open(&data, true).unwrap();
        let mut heard = Heard(&connection, VecDeque::new());
        let meets = {
            let (address, turn) = (address.clone(), turn.clone());
            thread::spawn(move || post(&address, &signed("plum", &turn)))
        };
        let Event::Meets { key, until } = heard.next() else {
            panic!("the key was not told");
        };
        assert_eq!(key, "plum");
        thread::sleep(Duration::from_millis(50));
        assert!(!meets.is_finished());
        until.is_done();
        assert!(!meets.join().unwrap().unwrap().is_empty());
        assert_eq!(heard.next(), Event::Began);
        let (other, stale) = (data.join("other.sock"), data.join("stale.sock"));
        for left in [&other, &stale] {
            fs::write(left, "").unwrap();
        }
        sweep(&data, &[&address, &other.to_string_lossy()]);
        assert!(other.exists() && !stale.exists() && Path::new(&address).exists());
        connection.tell(Command::End);
        let since = Instant::now();
        while Path::new(&address).exists() {
            assert!(since.elapsed() < Duration::from_secs(10));
            thread::sleep(Duration::from_millis(5));
        }
        fs::write(&address, "").unwrap();
        let connection = reopen(&address, "plum").unwrap();
        let mut heard = Heard(&connection, VecDeque::new());
        let stranger = post(&address, &signed("another", &turn));
        assert!(stranger.unwrap_or_default().is_empty());
        assert!(!post(&address, &signed("plum", &turn)).unwrap().is_empty());
        assert_eq!(heard.next(), Event::Began);
        connection.tell(Command::End);
        while socket::connect(&address).is_ok() || Path::new(&address).exists() {
            assert!(since.elapsed() < Duration::from_secs(10));
        }
        fs::remove_dir_all(data).unwrap();
    }
}
