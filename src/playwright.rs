use crate::mailbox::{Mailbox, locked};
use crate::system;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

pub const VARIABLE: &str = "PLAYWRIGHT_MCP_CDP_ENDPOINT";
const HERE: &str = "http://127.0.0.1:";
const LONGEST_HEAD: usize = 16 * 1024;
const LONGEST_ORDER: usize = 64 * 1024;
const LONGEST_FRAME: u64 = 512 * 1024 * 1024;
const OPENS_WITHIN: Duration = Duration::from_secs(20);
const LOOKS_AGAIN: Duration = Duration::from_millis(50);

pub enum Wish {
    Open {
        key: String,
        url: Option<String>,
        opened: Sender<Result<Page, String>>,
    },
    Close {
        target: String,
        closed: Sender<bool>,
    },
    Left {
        key: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub target: String,
    pub folder: PathBuf,
}

#[derive(Clone)]
pub struct Door {
    pub port: u16,
    keys: Arc<Mutex<HashMap<String, usize>>>,
    pub wishes: Mailbox<Wish>,
}

struct Frame {
    raw: Vec<u8>,
    body: usize,
    mask: Option<[u8; 4]>,
}

#[derive(Default)]
struct Attached {
    targets: Mutex<HashSet<String>>,
    changed: Condvar,
}

pub fn port_and_key(address: &str) -> Option<(u16, &str)> {
    let (port, key) = address.strip_prefix(HERE)?.split_once('/')?;
    Some((port.parse().ok()?, key))
}

pub fn port_file(folder: &Path) -> PathBuf {
    folder.join("EBWebView").join("DevToolsActivePort")
}

fn browser_at(folder: &Path) -> Option<(u16, String)> {
    let told = fs::read_to_string(port_file(folder)).ok()?;
    let (port, path) = told.split_once('\n')?;
    Some((port.trim().parse().ok()?, path.trim().to_owned()))
}

fn head(stream: &mut impl Read) -> io::Result<String> {
    let mut read = Vec::new();
    let mut byte = [0];
    while !read.ends_with(b"\r\n\r\n") {
        if read.len() == LONGEST_HEAD {
            return Err(io::ErrorKind::InvalidData.into());
        }
        stream.read_exact(&mut byte)?;
        read.push(byte[0]);
    }
    String::from_utf8(read).map_err(|_| io::ErrorKind::InvalidData.into())
}

fn say(stream: &mut TcpStream, status: &str, body: &str) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn passed_on(head: &str, port: u16, path: &str) -> String {
    let mut passed = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n");
    for line in head.lines().skip(1).filter(|line| !line.is_empty()) {
        let name = line.split(':').next().unwrap_or_default();
        let is_own = ["host", "sec-websocket-extensions"];
        if !is_own.contains(&name.to_ascii_lowercase().as_str()) {
            passed += line;
            passed += "\r\n";
        }
    }
    passed + "\r\n"
}

impl Frame {
    fn read(stream: &mut impl Read) -> io::Result<Self> {
        let mut raw = vec![0; 2];
        stream.read_exact(&mut raw)?;
        let more = match raw[1] & 0x7f {
            126 => 2,
            127 => 8,
            _ => 0,
        };
        let masked = raw[1] & 0x80 != 0;
        raw.resize(2 + more + if masked { 4 } else { 0 }, 0);
        stream.read_exact(&mut raw[2..])?;
        let length = match more {
            0 => u64::from(raw[1] & 0x7f),
            _ => raw[2..2 + more]
                .iter()
                .fold(0, |length, &byte| length << 8 | u64::from(byte)),
        };
        if length > LONGEST_FRAME {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let body = raw.len();
        let mask = masked.then(|| [raw[body - 4], raw[body - 3], raw[body - 2], raw[body - 1]]);
        raw.resize(body + length as usize, 0);
        stream.read_exact(&mut raw[body..])?;
        Ok(Self { raw, body, mask })
    }

    fn is_goodbye(&self) -> bool {
        self.raw[0] & 0x0f == 8
    }

    fn text(said: &str) -> Vec<u8> {
        let mut raw = vec![0x81];
        match said.len() {
            length @ ..126 => raw.push(length as u8),
            length @ ..0x1_0000 => {
                raw.push(126);
                raw.extend((length as u16).to_be_bytes());
            }
            length => {
                raw.push(127);
                raw.extend((length as u64).to_be_bytes());
            }
        }
        raw.extend(said.as_bytes());
        raw
    }

    fn says(&self, words: &str) -> Option<Value> {
        let body = &self.raw[self.body..];
        if self.raw[0] != 0x81 || body.len() > LONGEST_ORDER {
            return None;
        }
        let body = match self.mask {
            Some(mask) => {
                let mask = mask.iter().cycle();
                body.iter()
                    .zip(mask)
                    .map(|(byte, mask)| byte ^ mask)
                    .collect()
            }
            None => body.to_vec(),
        };
        let said = String::from_utf8(body).ok()?;
        said.contains(words)
            .then(|| serde_json::from_str(&said).ok())?
    }
}

impl Attached {
    fn wait_for(&self, target: &str) {
        let targets = locked(&self.targets);
        let is_missing = |targets: &mut HashSet<String>| !targets.contains(target);
        drop(
            self.changed
                .wait_timeout_while(targets, OPENS_WITHIN, is_missing),
        );
    }
}

fn reply(client: &Mutex<TcpStream>, order: &Value, told: Result<Value, String>) {
    let mut answer = json!({"id": order["id"]});
    if let Some(session) = order.get("sessionId") {
        answer["sessionId"] = session.clone();
    }
    match told {
        Ok(result) => answer["result"] = result,
        Err(message) => answer["error"] = json!({"code": -32000, "message": message}),
    }
    let _ = locked(client).write_all(&Frame::text(&answer.to_string()));
}

impl Door {
    pub fn open(port: u16) -> io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let door = Self {
            port: listener.local_addr()?.port(),
            keys: Arc::default(),
            wishes: Mailbox::new(),
        };
        let serving = door.clone();
        thread::Builder::new()
            .name("playwright".to_owned())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let door = serving.clone();
                    thread::spawn(move || door.serve(stream));
                }
            })?;
        Ok(door)
    }

    pub fn key(&self) -> io::Result<(String, String)> {
        let mut random = [0; 16];
        system::random(&mut random)?;
        let key = format!("{:032x}", u128::from_ne_bytes(random));
        locked(&self.keys).insert(key.clone(), 0);
        let address = format!("{HERE}{}/{key}", self.port);
        Ok((key, address))
    }

    pub fn know(&self, address: &str) -> Option<String> {
        let (port, key) = port_and_key(address)?;
        (port == self.port).then(|| {
            locked(&self.keys).insert(key.to_owned(), 0);
            key.to_owned()
        })
    }

    pub fn forget(&self, key: &str) {
        locked(&self.keys).remove(key);
    }

    fn enter(&self, key: &str) {
        if let Some(open) = locked(&self.keys).get_mut(key) {
            *open += 1;
        }
    }

    fn leave(&self, key: &str, is_goodbye: bool) {
        let mut keys = locked(&self.keys);
        let Some(open) = keys.get_mut(key) else {
            return;
        };
        *open -= 1;
        if is_goodbye && *open == 0 {
            self.wishes.send(Wish::Left {
                key: key.to_owned(),
            });
        }
    }

    fn wish(&self, key: &str, url: Option<String>) -> Result<Page, String> {
        let (opened, told) = channel();
        self.wishes.send(Wish::Open {
            key: key.to_owned(),
            url,
            opened,
        });
        told.recv_timeout(OPENS_WITHIN)
            .unwrap_or_else(|_| Err("Lattice did not open a page".to_owned()))
    }

    fn serve(&self, mut client: TcpStream) -> io::Result<()> {
        client.set_read_timeout(Some(OPENS_WITHIN))?;
        let asked = head(&mut client)?;
        let path = asked.split(' ').nth(1).unwrap_or_default();
        let (key, what) = path[path.len().min(1)..]
            .split_once('/')
            .unwrap_or_default();
        let key = key.to_owned();
        if !locked(&self.keys).contains_key(&key)
            || asked.to_ascii_lowercase().contains("\r\norigin:")
        {
            return say(&mut client, "404 Not Found", "{}");
        }
        if what != "devtools" {
            let address = format!("ws://127.0.0.1:{}/{key}/devtools", self.port);
            let told = json!({"Browser": "Lattice", "webSocketDebuggerUrl": address});
            return say(&mut client, "200 OK", &told.to_string());
        }
        self.enter(&key);
        let mut has_left = false;
        let found = self.wish(&key, None).and_then(|page| {
            for _ in 0..OPENS_WITHIN.as_millis() / LOOKS_AGAIN.as_millis() {
                if let Some(found) = browser_at(&page.folder) {
                    return Ok(found);
                }
                thread::sleep(LOOKS_AGAIN);
            }
            Err("The page's browser did not start".to_owned())
        });
        let served = match found {
            Ok((port, path)) => {
                let asked = passed_on(&asked, port, &path);
                self.pass_on(&key, client, (&asked, port), &mut has_left)
            }
            Err(problem) => say(
                &mut client,
                "503 Service Unavailable",
                &json!(problem).to_string(),
            ),
        };
        if !has_left {
            self.leave(&key, false);
        }
        served
    }

    fn pass_on(
        &self,
        key: &str,
        client: TcpStream,
        (asked, port): (&str, u16),
        has_left: &mut bool,
    ) -> io::Result<()> {
        let mut browser = TcpStream::connect(("127.0.0.1", port))?;
        browser.write_all(asked.as_bytes())?;
        let (mut orders, mut answers) = (client.try_clone()?, browser.try_clone()?);
        orders.set_read_timeout(None)?;
        let told = head(&mut answers)?;
        let client = Arc::new(Mutex::new(client));
        locked(&client).write_all(told.as_bytes())?;
        let attached = Arc::new(Attached::default());
        let (to_client, seen) = (client.clone(), attached.clone());
        thread::spawn(move || {
            while let Ok(frame) = Frame::read(&mut answers) {
                if locked(&to_client).write_all(&frame.raw).is_err() {
                    break;
                }
                if let Some(said) = frame.says("Target.attachedToTarget")
                    && let Some(target) = said["params"]["targetInfo"]["targetId"].as_str()
                {
                    locked(&seen.targets).insert(target.to_owned());
                    seen.changed.notify_all();
                }
            }
            let _ = answers.shutdown(Shutdown::Both);
            let _ = locked(&to_client).shutdown(Shutdown::Both);
        });
        while let Ok(frame) = Frame::read(&mut orders) {
            if frame.is_goodbye() && !*has_left {
                *has_left = true;
                self.leave(key, true);
            }
            let order = frame.says("\"Target.c").filter(|order| {
                let params = &order["params"];
                match order["method"].as_str() {
                    Some("Target.createTarget") => params["browserContextId"].is_null(),
                    Some("Target.closeTarget") => true,
                    _ => false,
                }
            });
            let Some(order) = order else {
                if browser.write_all(&frame.raw).is_err() {
                    break;
                }
                continue;
            };
            let (door, key, client) = (self.clone(), key.to_owned(), client.clone());
            let (attached, browser) = (attached.clone(), browser.try_clone()?);
            if order["method"] == "Target.closeTarget" {
                if door.closes(&order) {
                    reply(&client, &order, Ok(json!({"success": true})));
                } else if (&browser).write_all(&frame.raw).is_err() {
                    break;
                }
                continue;
            }
            thread::spawn(move || {
                let url = order["params"]["url"].as_str().map(str::to_owned);
                let page = door.wish(&key, Some(url.unwrap_or_default()));
                let told = page.map(|page| {
                    attached.wait_for(&page.target);
                    json!({"targetId": page.target})
                });
                reply(&client, &order, told);
            });
        }
        browser.shutdown(Shutdown::Both)
    }

    fn closes(&self, order: &Value) -> bool {
        let (closed, told) = channel();
        self.wishes.send(Wish::Close {
            target: order["params"]["targetId"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            closed,
        });
        told.recv_timeout(OPENS_WITHIN).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    fn masked(said: &str) -> Vec<u8> {
        let mut raw = Frame::text(said);
        let body = raw.len() - said.len();
        raw[1] |= 0x80;
        let mask = [7, 1, 9, 3];
        let hidden = said.bytes().zip(mask.iter().cycle()).map(|(a, b)| a ^ b);
        let hidden = hidden.collect::<Vec<_>>();
        raw.truncate(body);
        raw.extend(mask);
        raw.extend(hidden);
        raw
    }

    #[test]
    fn a_frame_is_read_whole_and_passed_on_as_it_was() {
        for length in [5, 126, 70_000] {
            let said = "a".repeat(length);
            for raw in [Frame::text(&said), masked(&said)] {
                let frame = Frame::read(&mut raw.as_slice()).unwrap();
                assert_eq!(frame.raw, raw);
                assert_eq!(frame.raw.len() - frame.body, length);
            }
        }
        let order = json!({"id": 1, "method": "Target.createTarget"}).to_string();
        let frame = Frame::read(&mut masked(&order).as_slice()).unwrap();
        assert_eq!(frame.says("Target.c").unwrap()["id"], 1);
        assert!(frame.says("Page.").is_none());
    }

    #[test]
    fn a_request_goes_to_the_browser_without_compression() {
        let asked = "GET /k/devtools HTTP/1.1\r\nHost: a\r\nUpgrade: websocket\r\nSec-WebSocket-Extensions: permessage-deflate\r\n\r\n";
        assert_eq!(
            passed_on(asked, 5, "/devtools/browser/x"),
            "GET /devtools/browser/x HTTP/1.1\r\nHost: 127.0.0.1:5\r\nUpgrade: websocket\r\n\r\n"
        );
    }

    #[test]
    fn a_page_that_playwright_opens_and_closes_is_a_tab_of_lattice() {
        let folder = std::env::temp_dir().join(format!("lattice-door-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("EBWebView")).unwrap();
        let browser = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = browser.local_addr().unwrap().port();
        fs::write(port_file(&folder), format!("{port}\n/devtools/browser/x")).unwrap();
        let door = Door::open(0).unwrap();
        let (key, address) = door.key().unwrap();
        let ask = |path: &str, more: &str| {
            let mut client = TcpStream::connect(("127.0.0.1", door.port)).unwrap();
            write!(client, "GET /{path} HTTP/1.1\r\n{more}\r\n").unwrap();
            client
        };
        let told = |mut client: TcpStream| {
            let mut told = String::new();
            client.read_to_string(&mut told).unwrap();
            told
        };
        assert!(address.ends_with(&key));
        assert!(told(ask("other/json/version/", "")).starts_with("HTTP/1.1 404"));
        let page = format!("{key}/devtools");
        assert!(told(ask(&page, "Origin: https://a.test\r\n")).starts_with("HTTP/1.1 404"));
        let version = told(ask(&format!("{key}/json/version/"), ""));
        assert!(version.contains(&format!("/{key}/devtools")));

        let wishes = door.wishes.clone();
        let place = folder.clone();
        thread::spawn(move || {
            loop {
                for wish in wishes.empty() {
                    match wish {
                        Wish::Open { url, opened, .. } => {
                            let target = url.map_or("first", |_| "second").to_owned();
                            let folder = place.clone();
                            opened.send(Ok(Page { target, folder })).unwrap();
                        }
                        Wish::Close { target, closed } => closed.send(target == "second").unwrap(),
                        Wish::Left { .. } => {}
                    }
                }
                thread::sleep(Duration::from_millis(5));
            }
        });
        let mut client = ask(&page, "Upgrade: websocket\r\n");
        let (mut inside, _) = browser.accept().unwrap();
        assert!(
            head(&mut inside)
                .unwrap()
                .starts_with("GET /devtools/browser/x ")
        );
        inside.write_all(b"HTTP/1.1 101 Switching\r\n\r\n").unwrap();
        assert!(head(&mut client).unwrap().starts_with("HTTP/1.1 101"));
        let order = |id: u32, method: &str, target: &str| {
            let params = json!({"targetId": target, "url": "about:blank"});
            masked(&json!({"id": id, "method": method, "params": params}).to_string())
        };
        client
            .write_all(&order(1, "Target.createTarget", ""))
            .unwrap();
        client.write_all(&order(2, "Page.enable", "")).unwrap();
        let passed = Frame::read(&mut inside).unwrap();
        assert_eq!(passed.says("Page.enable").unwrap()["id"], 2);
        let attached = json!({"method": "Target.attachedToTarget", "params": {"targetInfo": {"targetId": "second"}}});
        inside
            .write_all(&Frame::text(&attached.to_string()))
            .unwrap();
        let mut hears = || Frame::read(&mut client).unwrap().says("").unwrap();
        assert_eq!(hears(), attached);
        assert_eq!(hears(), json!({"id": 1, "result": {"targetId": "second"}}));
        client
            .write_all(&order(3, "Target.closeTarget", "second"))
            .unwrap();
        let closed = Frame::read(&mut client).unwrap().says("").unwrap();
        assert_eq!(closed, json!({"id": 3, "result": {"success": true}}));
        client
            .write_all(&order(4, "Target.closeTarget", "unknown"))
            .unwrap();
        let passed = Frame::read(&mut inside).unwrap();
        assert_eq!(passed.says("closeTarget").unwrap()["id"], 4);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn pages_go_when_the_last_connection_says_goodbye() {
        let folder = std::env::temp_dir().join(format!("lattice-goodbye-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("EBWebView")).unwrap();
        let browser = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = browser.local_addr().unwrap().port();
        fs::write(port_file(&folder), format!("{port}\n/devtools/browser/x")).unwrap();
        let door = Door::open(0).unwrap();
        let (key, _) = door.key().unwrap();
        let (leaves, left) = channel();
        let (wishes, place) = (door.wishes.clone(), folder.clone());
        thread::spawn(move || {
            loop {
                for wish in wishes.empty() {
                    match wish {
                        Wish::Open { opened, .. } => {
                            let (target, folder) = ("first".to_owned(), place.clone());
                            opened.send(Ok(Page { target, folder })).unwrap();
                        }
                        Wish::Close { .. } => {}
                        Wish::Left { key } => leaves.send(key).unwrap(),
                    }
                }
                thread::sleep(Duration::from_millis(5));
            }
        });
        let connect = || {
            let mut client = TcpStream::connect(("127.0.0.1", door.port)).unwrap();
            write!(client, "GET /{key}/devtools HTTP/1.1\r\n\r\n").unwrap();
            let (mut inside, _) = browser.accept().unwrap();
            head(&mut inside).unwrap();
            inside.write_all(b"HTTP/1.1 101 Switching\r\n\r\n").unwrap();
            head(&mut client).unwrap();
            (client, inside)
        };
        let until = |open: usize| {
            for _ in 0..2000 {
                if locked(&door.keys)[&key] == open {
                    return;
                }
                thread::sleep(Duration::from_millis(5));
            }
            panic!("{open} connections were expected");
        };
        let goodbye = [0x88, 0x80, 0, 0, 0, 0];
        let ((mut one, _in_one), (two, _in_two)) = (connect(), connect());
        until(2);
        one.write_all(&goodbye).unwrap();
        until(1);
        two.shutdown(Shutdown::Both).unwrap();
        until(0);
        assert!(left.recv_timeout(Duration::from_millis(200)).is_err());
        let (mut three, _in_three) = connect();
        until(1);
        three.write_all(&goodbye).unwrap();
        assert_eq!(left.recv_timeout(OPENS_WITHIN).unwrap(), key);
        until(0);
        fs::remove_dir_all(folder).unwrap();
    }
}
