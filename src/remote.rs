use crate::agents::Agent;
use crate::mailbox::Mailbox;
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::Duration;
use windows_sys::Win32::Foundation::{ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_UNLIMITED_INSTANCES,
};
use windows_sys::w;

const HELLO: usize = 68;
const LONGEST_REQUEST: u64 = 16 * 1024;
const PATIENCE: Duration = Duration::from_secs(5);

#[derive(Debug, PartialEq)]
pub enum Ask {
    Look,
    Open { id: String, resume: bool },
    Start { agent: Agent, folder: PathBuf },
}

pub type Asked = (Ask, Sender<Result<(), String>>);

pub struct Remote(Arc<Shared>);

struct Shared {
    hello: String,
    asks: Mailbox<Asked>,
    latest: Mutex<(u64, Arc<str>)>,
    changed: Condvar,
    watchers: AtomicUsize,
    name: String,
    closed: AtomicBool,
    endpoint: PathBuf,
}

impl Remote {
    pub fn start(data: &Path) -> io::Result<(Self, Mailbox<Asked>)> {
        let mut random = [0; 40];
        let filled = unsafe {
            BCryptGenRandom(
                ptr::null_mut(),
                random.as_mut_ptr(),
                random.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if filled != 0 {
            return Err(io::Error::other("Windows gave no random bytes"));
        }
        let hex = random.map(|byte| format!("{byte:02x}")).concat();
        let (name, token) = hex.split_at(16);
        let name = format!(r"\\.\pipe\lattice-{name}");
        let mut waiting = instance(&name, FILE_FLAG_FIRST_PIPE_INSTANCE)?;
        fs::write(data.join("endpoint"), format!("{name}\n{token}\n"))?;
        let asks = Mailbox::new();
        let shared = Arc::new(Shared {
            hello: format!("LAT1{token}"),
            asks: asks.clone(),
            latest: Mutex::default(),
            changed: Condvar::new(),
            watchers: AtomicUsize::new(0),
            name: name.clone(),
            closed: AtomicBool::new(false),
            endpoint: data.join("endpoint"),
        });
        let serving = shared.clone();
        thread::Builder::new()
            .name("remote".to_owned())
            .spawn(move || {
                while accept(&waiting).is_ok()
                    && !serving.closed.load(Ordering::SeqCst)
                    && let Ok(next) = instance(&name, 0)
                {
                    let pipe = std::mem::replace(&mut waiting, next);
                    let shared = serving.clone();
                    thread::spawn(move || shared.serve(pipe));
                }
            })?;
        Ok((Self(shared), asks))
    }

    pub fn watched(&self) -> bool {
        self.0.watchers.load(Ordering::Relaxed) > 0
    }

    pub fn publish(&self, snapshot: &Value) {
        let line: Arc<str> = format!("{}\n", json!({"ok": true, "snapshot": snapshot})).into();
        let mut latest = self.0.latest.lock().unwrap_or_else(PoisonError::into_inner);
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
        let _ = File::open(&self.0.name);
        let _latest = self.0.latest.lock().unwrap_or_else(PoisonError::into_inner);
        self.0.changed.notify_all();
    }
}

impl Shared {
    fn serve(&self, mut pipe: File) -> io::Result<()> {
        let mut hello = [0; HELLO];
        pipe.read_exact(&mut hello)?;
        if hello != self.hello.as_bytes() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut line = String::new();
        BufReader::new((&pipe).take(LONGEST_REQUEST)).read_line(&mut line)?;
        let request = serde_json::from_str::<Value>(&line)?;
        if request["op"] == "subscribe" {
            self.watchers.fetch_add(1, Ordering::Relaxed);
            let left = self.follow(&mut pipe);
            self.watchers.fetch_sub(1, Ordering::Relaxed);
            return left;
        }
        let reply = match read(&request).and_then(|ask| self.ask(ask)) {
            Ok(()) => json!({"ok": true}),
            Err(problem) => json!({"ok": false, "error": problem}),
        };
        pipe.write_all(format!("{reply}\n").as_bytes())?;
        pipe.sync_all()
    }

    fn follow(&self, pipe: &mut File) -> io::Result<()> {
        self.ask(Ask::Look).map_err(io::Error::other)?;
        let mut seen = 0;
        loop {
            let line = {
                let latest = self
                    .changed
                    .wait_while(
                        self.latest.lock().unwrap_or_else(PoisonError::into_inner),
                        |latest| latest.0 == seen && !self.closed.load(Ordering::SeqCst),
                    )
                    .unwrap_or_else(PoisonError::into_inner);
                if self.closed.load(Ordering::SeqCst) {
                    return Ok(());
                }
                seen = latest.0;
                latest.1.clone()
            };
            pipe.write_all(line.as_bytes())?;
        }
    }

    fn ask(&self, ask: Ask) -> Result<(), String> {
        let (reply, answer) = channel();
        self.asks.send((ask, reply));
        answer
            .recv_timeout(PATIENCE)
            .unwrap_or_else(|_| Err("Lattice is busy".to_owned()))
    }
}

fn read(request: &Value) -> Result<Ask, String> {
    match request["op"].as_str() {
        Some("open") => Ok(Ask::Open {
            id: request["id"]
                .as_str()
                .ok_or("a session is needed")?
                .to_owned(),
            resume: request["resume"] == true,
        }),
        Some("start") => {
            let folder = PathBuf::from(request["folder"].as_str().ok_or("a folder is needed")?);
            if !folder.is_dir() {
                return Err(format!("{} is not there any more", folder.display()));
            }
            Ok(Ask::Start {
                agent: request["agent"]
                    .as_str()
                    .and_then(Agent::from_key)
                    .ok_or("an agent is needed")?,
                folder,
            })
        }
        _ => Err("unknown request".to_owned()),
    }
}

fn instance(name: &str, first: u32) -> io::Result<File> {
    let name = name.encode_utf16().chain([0]).collect::<Vec<_>>();
    unsafe {
        let mut only_the_owner = ptr::null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            w!("D:P(A;;GA;;;OW)"),
            SDDL_REVISION_1,
            &mut only_the_owner,
            ptr::null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let pipe = CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | first,
            PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            64 * 1024,
            4 * 1024,
            0,
            &SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: only_the_owner,
                bInheritHandle: 0,
            },
        );
        let problem = io::Error::last_os_error();
        LocalFree(only_the_owner);
        if pipe == INVALID_HANDLE_VALUE {
            Err(problem)
        } else {
            Ok(File::from_raw_handle(pipe))
        }
    }
}

fn accept(pipe: &File) -> io::Result<()> {
    if unsafe { ConnectNamedPipe(pipe.as_raw_handle(), ptr::null_mut()) } != 0 {
        return Ok(());
    }
    let problem = io::Error::last_os_error();
    if problem.raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32) {
        Ok(())
    } else {
        Err(problem)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::OpenOptions;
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

        fn connect(&self, token: Option<&str>, request: &Value) -> BufReader<File> {
            let endpoint = fs::read_to_string(self.0.join("endpoint")).unwrap();
            let (name, known) = endpoint.trim_end().split_once('\n').unwrap();
            let mut pipe = OpenOptions::new()
                .read(true)
                .write(true)
                .open(name)
                .unwrap();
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

    fn line(pipe: &mut BufReader<File>) -> Value {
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
        let (remote, asks) = Remote::start(&home.0).unwrap();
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
    fn a_request_is_answered_with_what_came_of_it() {
        let home = Home::new("ask");
        let (_remote, asks) = Remote::start(&home.0).unwrap();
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
    fn a_wrong_token_gets_nothing() {
        let home = Home::new("token");
        let (_remote, _asks) = Remote::start(&home.0).unwrap();
        let mut pipe = home.connect(Some(&"0".repeat(64)), &json!({"op": "subscribe"}));
        let mut said = String::new();
        assert!(!matches!(pipe.read_line(&mut said), Ok(1..)));
    }
}
