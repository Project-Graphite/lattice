use crate::agents::Agent;
use crate::features::CONNECTED;
use crate::live;
use crate::mailbox::{Mailbox, locked};
use crate::pipe::{self, Listener, Pipe};
use crate::system;
use serde_json::{Value, json};
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SendError, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

const VERSION: u32 = 1;
const HELLO: usize = 68;
const LONGEST_REQUEST: u64 = 128 * 1024;
const LONGEST_TEXT: usize = 8000;
const PATIENCE: Duration = Duration::from_secs(5);
const STARTS: [&str; 5] = ["explorer", "wininit", "lattice", "slate", "duet"];

#[derive(Debug, PartialEq)]
pub enum Ask {
    Look,
    Open {
        id: String,
        resume: bool,
    },
    Start {
        agent: Agent,
        folder: PathBuf,
    },
    With {
        ask: Box<Ask>,
        text: Option<String>,
        quiet: bool,
        held: Arc<OnceLock<()>>,
    },
    Say {
        id: String,
        text: String,
        held: Arc<OnceLock<()>>,
    },
    Interrupt {
        id: String,
    },
}

impl Ask {
    fn acts(&self) -> bool {
        matches!(
            self,
            Self::With { text: Some(_), .. } | Self::Say { .. } | Self::Interrupt { .. }
        )
    }
}

pub struct Reply {
    to: Sender<Result<(), String>>,
    is_settled: Arc<AtomicBool>,
}

impl Reply {
    pub fn begin(&self) -> bool {
        !self.is_settled.swap(true, Ordering::SeqCst)
    }

    pub fn send(&self, answer: Result<(), String>) -> Result<(), SendError<Result<(), String>>> {
        self.to.send(answer)
    }
}

pub type Asked = (Ask, Reply);

pub struct Remote(Arc<Shared>);

struct Shared {
    hello: String,
    asks: Mailbox<Asked>,
    latest: Mutex<(u64, Arc<str>)>,
    changed: Condvar,
    watching: Mutex<Vec<String>>,
    off: Mutex<Vec<String>>,
    name: String,
    closed: AtomicBool,
    endpoint: PathBuf,
    from_an_agent: fn(&Pipe) -> bool,
}

impl Remote {
    pub fn start(data: &Path, off: Vec<String>) -> io::Result<(Self, Mailbox<Asked>)> {
        Self::start_telling_agents_by(data, off, from_an_agent)
    }

    fn start_telling_agents_by(
        data: &Path,
        off: Vec<String>,
        from_an_agent: fn(&Pipe) -> bool,
    ) -> io::Result<(Self, Mailbox<Asked>)> {
        let mut random = [0; 40];
        system::random(&mut random)?;
        let hex = random.map(|byte| format!("{byte:02x}")).concat();
        let (name, token) = hex.split_at(16);
        let name = pipe::name(data, name);
        let mut listener = Listener::new(&name)?;
        fs::write(
            data.join("endpoint"),
            format!("{name}\n{token}\n{VERSION}\n"),
        )?;
        let asks = Mailbox::new();
        let shared = Arc::new(Shared {
            hello: format!("LAT1{token}"),
            asks: asks.clone(),
            latest: Mutex::default(),
            changed: Condvar::new(),
            watching: Mutex::default(),
            off: Mutex::new(off),
            name,
            closed: AtomicBool::new(false),
            endpoint: data.join("endpoint"),
            from_an_agent,
        });
        let serving = shared.clone();
        thread::Builder::new()
            .name("remote".to_owned())
            .spawn(move || {
                while let Ok(pipe) = listener.accept()
                    && !serving.closed.load(Ordering::SeqCst)
                {
                    let shared = serving.clone();
                    thread::spawn(move || shared.serve(pipe));
                }
            })?;
        Ok((Self(shared), asks))
    }

    pub fn watched(&self) -> bool {
        !locked(&self.0.watching).is_empty()
    }

    pub fn watched_by(&self, program: &str) -> bool {
        locked(&self.0.watching).iter().any(|one| one == program)
    }

    pub fn refuse(&self, off: Vec<String>) {
        let _latest = locked(&self.0.latest);
        *locked(&self.0.off) = off;
        self.0.changed.notify_all();
    }

    pub fn let_go_of_gone(&self) {
        let _latest = locked(&self.0.latest);
        self.0.changed.notify_all();
    }

    pub fn publish(&self, snapshot: &Value) {
        let line: Arc<str> = format!("{}\n", json!({"ok": true, "snapshot": snapshot})).into();
        let mut latest = locked(&self.0.latest);
        if latest.1 != line {
            *latest = (latest.0 + 1, line);
            self.0.changed.notify_all();
        }
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.0.closed.store(true, Ordering::SeqCst);
        let _ = fs::remove_file(&self.0.endpoint);
        let _ = pipe::connect(&self.0.name);
        let _latest = locked(&self.0.latest);
        self.0.changed.notify_all();
    }
}

impl Shared {
    fn refuses(&self, program: &str) -> bool {
        locked(&self.off).iter().any(|off| off == program)
    }

    fn serve(&self, mut pipe: Pipe) -> io::Result<()> {
        let mut hello = [0; HELLO];
        pipe.read_exact(&mut hello)?;
        if hello != self.hello.as_bytes() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut line = String::new();
        BufReader::new((&pipe).take(LONGEST_REQUEST)).read_line(&mut line)?;
        let request = serde_json::from_str::<Value>(&line)?;
        let program = caller(&pipe);
        let is_refused = self.refuses(&program);
        if request["op"] == "subscribe" && !is_refused {
            locked(&self.watching).push(program.clone());
            let left = self.follow(&mut pipe, &program);
            let mut watching = locked(&self.watching);
            if let Some(at) = watching.iter().position(|one| *one == program) {
                watching.remove(at);
            }
            drop(watching);
            let _ = self.ask(Ask::Look);
            return left;
        }
        let held = Arc::default();
        let asked = if is_refused {
            Err("App switched off in Lattice. Switch it on under Customise > Mods".to_owned())
        } else {
            read(&request, &held).and_then(|ask| {
                if ask.acts() && (self.from_an_agent)(&pipe) {
                    return Err("Not allowed from inside an agent session".to_owned());
                }
                self.ask(ask)
            })
        };
        let reply = match asked {
            Ok(()) if held.get().is_some() => json!({"ok": true, "at_turn_end": true}),
            Ok(()) => json!({"ok": true}),
            Err(problem) => json!({"ok": false, "error": problem}),
        };
        pipe.write_all(format!("{reply}\n").as_bytes())?;
        pipe::finish(&pipe)
    }

    fn follow(&self, pipe: &mut Pipe, program: &str) -> io::Result<()> {
        self.ask(Ask::Look).map_err(io::Error::other)?;
        let mut seen = 0;
        loop {
            let is_over = || {
                self.closed.load(Ordering::SeqCst) || self.refuses(program) || pipe::is_gone(pipe)
            };
            let line = {
                let latest = self
                    .changed
                    .wait_while(locked(&self.latest), |latest| {
                        latest.0 == seen && !is_over()
                    })
                    .unwrap_or_else(PoisonError::into_inner);
                if is_over() {
                    return Ok(());
                }
                seen = latest.0;
                latest.1.clone()
            };
            pipe.write_all(line.as_bytes())?;
        }
    }

    fn ask(&self, ask: Ask) -> Result<(), String> {
        let (to, answer) = channel();
        let is_settled = Arc::<AtomicBool>::default();
        let reply = Reply {
            to,
            is_settled: is_settled.clone(),
        };
        self.asks.send((ask, reply));
        let answered = answer.recv_timeout(PATIENCE).ok().or_else(|| {
            let has_begun = is_settled.swap(true, Ordering::SeqCst);
            has_begun.then(|| answer.recv().ok())?
        });
        answered.unwrap_or_else(|| Err("Lattice is busy".to_owned()))
    }
}

fn caller(pipe: &Pipe) -> String {
    pipe::peer(pipe)
        .map(|client| speaks_for(&system::lineage(client)))
        .unwrap_or_default()
}

pub fn running() -> Vec<&'static str> {
    let is_open = |id: &&str| !system::lineages(|name| stem(name) == *id).is_empty();
    CONNECTED.into_iter().filter(is_open).collect()
}

fn speaks_for(lineage: &[(u32, String)]) -> String {
    let names = || lineage.iter().map(|(_, name)| stem(name));
    names()
        .find(|name| CONNECTED.contains(&name.as_str()))
        .or_else(|| names().next())
        .unwrap_or_default()
}

fn stem(name: &str) -> String {
    let name = name.to_ascii_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_owned()
}

fn from_an_agent(pipe: &Pipe) -> bool {
    let Ok(client) = pipe::peer(pipe) else {
        return true;
    };
    let sessions = system::home()
        .map(|home| live::claude_pids(&home))
        .unwrap_or_default();
    let lineage = system::lineage(client);
    holds_an_agent(&lineage, &sessions) || !holds_a_start(&lineage)
}

fn holds_an_agent(lineage: &[(u32, String)], sessions: &[u32]) -> bool {
    lineage.iter().any(|(pid, name)| {
        sessions.contains(pid) || ["claude", "codex", "agy"].contains(&stem(name).as_str())
    })
}

fn holds_a_start(lineage: &[(u32, String)]) -> bool {
    lineage
        .iter()
        .any(|(pid, name)| *pid == 1 || STARTS.contains(&stem(name).as_str()))
}

pub fn not_there(folder: &Path) -> String {
    format!("{} is not there any more", folder.display())
}

pub fn read(request: &Value, held: &Arc<OnceLock<()>>) -> Result<Ask, String> {
    let id = || {
        request["id"]
            .as_str()
            .map(str::to_owned)
            .ok_or("a session is needed")
    };
    let text = match &request["text"] {
        Value::Null => None,
        Value::String(text) if text.chars().count() > LONGEST_TEXT => {
            return Err(format!(
                "A message can be at most {LONGEST_TEXT} characters"
            ));
        }
        Value::String(text) if text.trim_start().starts_with('!') => {
            return Err("A message that starts with ! would run as a command".to_owned());
        }
        Value::String(text) => Some(text.clone()).filter(|text| !text.trim().is_empty()),
        _ => return Err("The message has to be text".to_owned()),
    };
    let ask = match request["op"].as_str() {
        Some("open") => {
            let resume = request["resume"] == true;
            if text.is_some() && !resume {
                return Err("A message needs resume to be true".to_owned());
            }
            Ask::Open { id: id()?, resume }
        }
        Some("start") => {
            let folder = PathBuf::from(request["folder"].as_str().ok_or("a folder is needed")?);
            if !folder.is_dir() {
                return Err(not_there(&folder));
            }
            Ask::Start {
                agent: request["agent"]
                    .as_str()
                    .and_then(Agent::from_key)
                    .ok_or("an agent is needed")?,
                folder,
            }
        }
        Some("say") => {
            return Ok(Ask::Say {
                id: id()?,
                text: text.ok_or("A message is needed")?,
                held: held.clone(),
            });
        }
        Some("interrupt") => return Ok(Ask::Interrupt { id: id()? }),
        _ => return Err("unknown request".to_owned()),
    };
    let quiet = request["quiet"] == true;
    Ok(if text.is_none() && !quiet {
        ask
    } else {
        Ask::With {
            ask: Box::new(ask),
            text,
            quiet,
            held: held.clone(),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("lattice-remote-{name}-{}", std::process::id()));
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn connect(&self, token: Option<&str>, request: &Value) -> BufReader<Pipe> {
            let endpoint = fs::read_to_string(self.0.join("endpoint")).unwrap();
            let lines = endpoint.lines().collect::<Vec<_>>();
            let [name, known, "1"] = lines[..] else {
                panic!("{endpoint}");
            };
            let mut pipe = pipe::connect(name).unwrap();
            let hello = format!("LAT1{}{request}\n", token.unwrap_or(known));
            pipe.write_all(hello.as_bytes()).unwrap();
            BufReader::new(pipe)
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn line(pipe: &mut BufReader<Pipe>) -> Value {
        let mut line = String::new();
        pipe.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or_default()
    }

    fn next(asks: &Mailbox<Asked>) -> Asked {
        loop {
            if let Poll::Ready(mut asked) =
                pin!(asks.receive()).poll(&mut Context::from_waker(Waker::noop()))
            {
                return asked.pop_front().unwrap();
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_watcher_gets_each_change_once() {
        let home = Home::new("watch");
        let (remote, asks) = Remote::start(&home.0, Vec::new()).unwrap();
        assert!(!remote.watched());
        let mut pipe = home.connect(None, &json!({"op": "subscribe"}));
        let (ask, reply) = next(&asks);
        assert_eq!(ask, Ask::Look);
        assert!(remote.watched());
        remote.publish(&json!(1));
        reply.send(Ok(())).unwrap();
        assert_eq!(line(&mut pipe)["snapshot"], 1);
        remote.publish(&json!(1));
        remote.publish(&json!(2));
        assert_eq!(line(&mut pipe)["snapshot"], 2);
    }

    #[test]
    fn a_watcher_that_leaves_is_let_go_and_told_of() {
        let home = Home::new("leaves");
        let (remote, asks) = Remote::start(&home.0, Vec::new()).unwrap();
        let mut pipe = home.connect(None, &json!({"op": "subscribe"}));
        next(&asks).1.send(Ok(())).unwrap();
        remote.publish(&json!(1));
        assert_eq!(line(&mut pipe)["snapshot"], 1);
        remote.let_go_of_gone();
        remote.publish(&json!(2));
        assert_eq!(line(&mut pipe)["snapshot"], 2);
        assert!(remote.watched());
        drop(pipe);
        remote.let_go_of_gone();
        assert_eq!(next(&asks).0, Ask::Look);
        assert!(!remote.watched());
    }

    #[test]
    fn a_program_that_is_switched_off_is_let_go_and_told_so() {
        let home = Home::new("off");
        let own = stem(&system::lineage(std::process::id())[0].1);
        let (remote, asks) = Remote::start(&home.0, vec!["another".to_owned()]).unwrap();
        let subscribe = json!({"op": "subscribe"});
        let mut pipe = home.connect(None, &subscribe);
        next(&asks).1.send(Ok(())).unwrap();
        remote.publish(&json!(1));
        assert_eq!(line(&mut pipe)["snapshot"], 1);
        assert!(remote.watched_by(&own) && !remote.watched_by("another"));
        remote.refuse(vec![own.clone()]);
        assert!(!matches!(pipe.read_line(&mut String::new()), Ok(1..)));
        for request in [subscribe, json!({"op": "open", "id": "a"})] {
            let reply = line(&mut home.connect(None, &request));
            assert_eq!(reply["ok"], false);
            assert!(reply["error"].as_str().unwrap().contains("switched off"));
        }
        assert!(!remote.watched());
    }

    #[test]
    fn a_request_is_answered_with_what_came_of_it() {
        let home = Home::new("ask");
        let (_remote, asks) = Remote::start(&home.0, Vec::new()).unwrap();
        let mut pipe = home.connect(None, &json!({"op": "open", "id": "a", "resume": true}));
        let (ask, reply) = next(&asks);
        assert_eq!(
            ask,
            Ask::Open {
                id: "a".to_owned(),
                resume: true
            }
        );
        reply.send(Err("gone".to_owned())).unwrap();
        assert_eq!(line(&mut pipe), json!({"ok": false, "error": "gone"}));
        let missing = json!({"op": "start", "agent": "claude", "folder": home.0.join("missing")});
        assert_eq!(line(&mut home.connect(None, &missing))["ok"], false);
    }

    #[test]
    fn a_request_called_busy_is_not_carried_out_later() {
        let home = Home::new("busy");
        let (_remote, asks) = Remote::start(&home.0, Vec::new()).unwrap();
        let open = |id: &str| home.connect(None, &json!({"op": "open", "id": id}));
        let mut slow = open("slow");
        let (_, begun) = next(&asks);
        assert!(begun.begin());
        let mut late = open("late");
        let (_, left) = next(&asks);
        assert_eq!(line(&mut late)["error"], "Lattice is busy");
        assert!(!left.begin());
        begun.send(Ok(())).unwrap();
        assert_eq!(line(&mut slow), json!({"ok": true}));
    }

    #[test]
    fn a_message_is_passed_on_and_says_when_it_waits() {
        let home = Home::new("say");
        let (_remote, asks) =
            Remote::start_telling_agents_by(&home.0, Vec::new(), |_| false).unwrap();
        let text = "\u{1f600}".repeat(LONGEST_TEXT);
        let mut pipe = home.connect(None, &json!({"op": "say", "id": "a", "text": text}));
        let (ask, reply) = next(&asks);
        let Ask::Say {
            id,
            text: said,
            held,
        } = ask
        else {
            panic!("{ask:?}");
        };
        assert_eq!((id.as_str(), said), ("a", text.clone()));
        held.set(()).unwrap();
        reply.send(Ok(())).unwrap();
        assert_eq!(line(&mut pipe), json!({"ok": true, "at_turn_end": true}));
        let mut pipe = home.connect(None, &json!({"op": "interrupt", "id": "a"}));
        let (ask, reply) = next(&asks);
        assert_eq!(ask, Ask::Interrupt { id: "a".to_owned() });
        reply.send(Ok(())).unwrap();
        assert_eq!(line(&mut pipe), json!({"ok": true}));
        let longer = json!({"op": "say", "id": "a", "text": text + "a"});
        assert_eq!(
            line(&mut home.connect(None, &longer))["error"],
            "A message can be at most 8000 characters"
        );
        let command = json!({"op": "say", "id": "a", "text": " !git push"});
        assert_eq!(
            line(&mut home.connect(None, &command))["error"],
            "A message that starts with ! would run as a command"
        );
    }

    #[test]
    fn a_start_can_bring_a_first_message_and_stay_quiet() {
        let home = Home::new("first");
        let (_remote, asks) =
            Remote::start_telling_agents_by(&home.0, Vec::new(), |_| false).unwrap();
        let request = json!({
            "op": "start", "agent": "claude", "folder": home.0, "text": "Read it", "quiet": true
        });
        let _pipe = home.connect(None, &request);
        let (ask, _reply) = next(&asks);
        assert_eq!(
            ask,
            Ask::With {
                ask: Box::new(Ask::Start {
                    agent: Agent::Claude,
                    folder: home.0.clone()
                }),
                text: Some("Read it".to_owned()),
                quiet: true,
                held: Arc::default(),
            }
        );
    }

    #[test]
    fn an_agent_can_open_but_not_prompt() {
        let home = Home::new("agent");
        let (_remote, asks) =
            Remote::start_telling_agents_by(&home.0, Vec::new(), |_| true).unwrap();
        for request in [
            json!({"op": "say", "id": "a", "text": "go"}),
            json!({"op": "interrupt", "id": "a"}),
            json!({"op": "open", "id": "a", "resume": true, "text": "go"}),
            json!({"op": "start", "agent": "claude", "folder": home.0, "text": "go"}),
        ] {
            assert_eq!(
                line(&mut home.connect(None, &request))["error"],
                "Not allowed from inside an agent session"
            );
        }
        let _pipe = home.connect(None, &json!({"op": "open", "id": "a"}));
        assert_eq!(
            next(&asks).0,
            Ask::Open {
                id: "a".to_owned(),
                resume: false
            }
        );
    }

    #[test]
    fn a_caller_under_an_agent_is_known_by_its_line_of_parents() {
        let under = |name: &str| vec![(3, "duet.exe".to_owned()), (2, name.to_owned())];
        assert!(holds_an_agent(&under("Claude.exe"), &[]));
        assert!(holds_an_agent(&under("codex"), &[]));
        assert!(holds_an_agent(&under("node.exe"), &[2]));
        assert!(!holds_an_agent(&under("explorer.exe"), &[7]));
        assert!(holds_a_start(&[(4, "Slate.exe".to_owned())]));
        assert!(!holds_a_start(&[(4, "node.exe".to_owned())]));
        assert!(!holds_a_start(&[]));
        let lineage = system::lineage(std::process::id());
        assert!(lineage.len() > 1);
        assert_eq!(lineage[0].0, std::process::id());
    }

    #[test]
    fn a_mod_speaks_for_the_app_that_started_it() {
        let line = |names: &[&str]| {
            speaks_for(
                &names
                    .iter()
                    .map(|name| (1, (*name).to_owned()))
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(
            line(&["graphite-agents.exe", "Duet.exe", "explorer.exe"]),
            "duet"
        );
        assert_eq!(line(&["Slate.exe", "explorer.exe"]), "slate");
        assert_eq!(line(&["tool.exe", "explorer.exe"]), "tool");
        assert_eq!(line(&[]), "");
    }

    #[test]
    fn a_program_that_leaves_at_once_does_not_end_the_pipe() {
        let home = Home::new("left");
        let name = pipe::name(&home.0, "left");
        let mut listener = Listener::new(&name).unwrap();
        for _ in 0..2 {
            drop(pipe::connect(&name).unwrap());
            listener.accept().unwrap();
        }
    }

    #[test]
    fn a_wrong_token_gets_nothing() {
        let home = Home::new("token");
        let (_remote, _asks) = Remote::start(&home.0, Vec::new()).unwrap();
        let mut pipe = home.connect(Some(&"0".repeat(64)), &json!({"op": "subscribe"}));
        let mut said = String::new();
        assert!(!matches!(pipe.read_line(&mut said), Ok(1..)));
    }
}
