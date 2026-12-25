use crate::mailbox::Mailbox;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;

const LARGEST_MESSAGE: usize = 64 * 1024 * 1024;
const GONE: &str = "The language server has stopped";

#[derive(Debug)]
pub enum Event {
    Diagnostics(Value),
    Progress,
    Apply { id: Value, edit: Value },
    Refresh,
    Watch,
    Exited,
}

pub type Answer = Result<Value, String>;

#[derive(Default)]
struct Pending {
    waiting: HashMap<i64, Mailbox<Answer>>,
    closed: bool,
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Wire<E> {
    gone: &'static str,
    next: AtomicI64,
    pending: Mutex<Pending>,
    out: Mutex<Option<mpsc::Sender<Value>>>,
    pub events: Mailbox<E>,
}

impl<E> Wire<E> {
    pub fn new(
        name: &str,
        gone: &'static str,
        mut writer: impl Write + Send + 'static,
        events: Mailbox<E>,
    ) -> io::Result<Self> {
        let (out, outgoing) = mpsc::channel::<Value>();
        thread::Builder::new()
            .name(format!("{name}-write"))
            .spawn(move || {
                for message in outgoing {
                    if write(&mut writer, &message).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            gone,
            next: AtomicI64::new(1),
            pending: Mutex::default(),
            out: Mutex::new(Some(out)),
            events,
        })
    }

    pub fn number(&self) -> i64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    pub fn send(&self, message: Value) {
        if let Some(out) = lock(&self.out).as_ref() {
            let _ = out.send(message);
        }
    }

    pub fn wait_for(&self, number: i64) -> Mailbox<Answer> {
        let inbox = Mailbox::new();
        let mut pending = lock(&self.pending);
        if pending.closed {
            inbox.send(Err(self.gone.to_owned()));
        } else {
            pending.waiting.insert(number, inbox.clone());
        }
        inbox
    }

    pub fn answer(&self, number: &Value, answer: Answer) {
        let waiting = number
            .as_i64()
            .and_then(|number| lock(&self.pending).waiting.remove(&number));
        if let Some(waiting) = waiting {
            waiting.send(answer);
        }
    }

    pub fn close(&self, exited: E) {
        let mut pending = lock(&self.pending);
        pending.closed = true;
        for (_, waiting) in pending.waiting.drain() {
            waiting.send(Err(self.gone.to_owned()));
        }
        drop(pending);
        lock(&self.out).take();
        self.events.send(exited);
    }
}

pub fn listen(
    name: &str,
    reader: impl Read + Send + 'static,
    heard: impl Fn(Option<Value>) + Send + 'static,
) -> io::Result<()> {
    thread::Builder::new()
        .name(format!("{name}-read"))
        .spawn(move || {
            let mut reader = BufReader::new(reader);
            while let Ok(Some(message)) = read(&mut reader) {
                heard(Some(message));
            }
            heard(None);
        })?;
    Ok(())
}

struct Shared {
    wire: Wire<Event>,
    progress: Mutex<BTreeMap<String, String>>,
    watching: Mutex<BTreeSet<String>>,
    configuration: Value,
    folder: Value,
}

impl Shared {
    fn send(&self, mut message: Value) {
        message["jsonrpc"] = "2.0".into();
        self.wire.send(message);
    }

    fn receive(&self, message: Value) {
        let method = message["method"].as_str();
        let id = message.get("id").filter(|id| !id.is_null()).cloned();
        let params = &message["params"];
        match (method, id) {
            (None, Some(id)) => self.wire.answer(
                &id,
                match message.get("error") {
                    Some(error) => Err(error["message"]
                        .as_str()
                        .unwrap_or("The language server refused")
                        .to_owned()),
                    None => Ok(message["result"].clone()),
                },
            ),
            (Some("workspace/applyEdit"), Some(id)) => self.wire.events.send(Event::Apply {
                id,
                edit: params["edit"].clone(),
            }),
            (Some(method), Some(id)) => self.answer(method, id, params),
            (Some("textDocument/publishDiagnostics"), None) => {
                self.wire.events.send(Event::Diagnostics(params.clone()));
            }
            (Some("$/progress"), None) => self.progressed(params),
            _ => {}
        }
    }

    fn answer(&self, method: &str, id: Value, params: &Value) {
        let result = match method {
            "workspace/configuration" => params["items"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|item| match item["section"].as_str() {
                    Some(section) if !section.is_empty() => section
                        .split('.')
                        .fold(&self.configuration, |at, part| &at[part])
                        .clone(),
                    _ => self.configuration.clone(),
                })
                .collect(),
            "workspace/workspaceFolders" => json!([self.folder]),
            "client/registerCapability" => {
                self.registered(&params["registrations"], true);
                Value::Null
            }
            "client/unregisterCapability" => {
                self.registered(&params["unregisterations"], false);
                Value::Null
            }
            "workspace/semanticTokens/refresh"
            | "workspace/inlayHint/refresh"
            | "workspace/codeLens/refresh"
            | "workspace/diagnostic/refresh" => {
                self.wire.events.send(Event::Refresh);
                Value::Null
            }
            "window/workDoneProgress/create" | "window/showMessageRequest" => Value::Null,
            _ => {
                return self.send(json!({
                    "id": id,
                    "error": { "code": -32601, "message": "Not supported" },
                }));
            }
        };
        self.send(json!({ "id": id, "result": result }));
    }

    fn registered(&self, entries: &Value, adding: bool) {
        for entry in entries.as_array().into_iter().flatten() {
            if entry["method"] == "workspace/didChangeWatchedFiles" {
                let id = entry["id"].to_string();
                let mut watching = lock(&self.watching);
                if adding {
                    watching.insert(id);
                } else {
                    watching.remove(&id);
                }
            }
        }
        self.wire.events.send(Event::Watch);
    }

    fn progressed(&self, params: &Value) {
        let token = params["token"].to_string();
        let value = &params["value"];
        let mut progress = lock(&self.progress);
        match value["kind"].as_str() {
            Some("begin") => {
                let title = value["title"].as_str().unwrap_or_default().to_owned();
                progress.insert(token, title);
            }
            Some("end") => {
                progress.remove(&token);
            }
            _ => return,
        }
        drop(progress);
        self.wire.events.send(Event::Progress);
    }
}

pub struct Reply {
    id: i64,
    inbox: Mailbox<Answer>,
    shared: Arc<Shared>,
    answered: bool,
}

impl Reply {
    pub async fn receive(mut self) -> Answer {
        let answer = self.inbox.receive().await.pop_front();
        self.answered = true;
        answer.expect("a mailbox is never empty when it wakes")
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        let pending = &self.shared.wire.pending;
        if !self.answered && lock(pending).waiting.remove(&self.id).is_some() {
            self.shared
                .send(json!({ "method": "$/cancelRequest", "params": { "id": self.id } }));
        }
    }
}

#[derive(Clone)]
pub struct Connection(Arc<Shared>);

impl Connection {
    pub fn new(
        reader: impl Read + Send + 'static,
        writer: impl Write + Send + 'static,
        folder: Value,
        configuration: Value,
        events: Mailbox<Event>,
    ) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            wire: Wire::new("language", GONE, writer, events)?,
            progress: Mutex::default(),
            watching: Mutex::default(),
            configuration,
            folder,
        });
        let hearing = shared.clone();
        listen("language", reader, move |message| match message {
            Some(message) => hearing.receive(message),
            None => {
                lock(&hearing.progress).clear();
                hearing.wire.close(Event::Exited);
            }
        })?;
        Ok(Self(shared))
    }

    pub fn request(&self, method: &str, params: Value) -> Reply {
        let id = self.0.wire.number();
        let inbox = self.0.wire.wait_for(id);
        self.0
            .send(json!({ "id": id, "method": method, "params": params }));
        Reply {
            id,
            inbox,
            shared: self.0.clone(),
            answered: false,
        }
    }

    pub fn notify(&self, method: &str, params: Value) {
        self.0.send(json!({ "method": method, "params": params }));
    }

    pub fn respond(&self, id: Value, result: Value) {
        self.0.send(json!({ "id": id, "result": result }));
    }

    pub fn progress(&self) -> Option<String> {
        lock(&self.0.progress).values().next().cloned()
    }

    pub fn watches(&self) -> bool {
        !lock(&self.0.watching).is_empty()
    }
}

pub fn write(writer: &mut impl Write, message: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(message)?;
    write!(writer, "Content-Length: {}\r\n\r\n", body.len())?;
    writer.write_all(&body)?;
    writer.flush()
}

pub fn read(reader: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse::<usize>().ok();
        }
    }
    let Some(length) = length.filter(|length| *length <= LARGEST_MESSAGE) else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    Ok(Some(serde_json::from_slice(&body)?))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::future::Future;
    use std::io::{PipeReader, PipeWriter};
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};
    use std::time::{Duration, Instant};

    pub struct Server {
        reader: BufReader<PipeReader>,
        writer: PipeWriter,
    }

    impl Server {
        pub fn hear(&mut self) -> Value {
            read(&mut self.reader).unwrap().unwrap()
        }

        pub fn try_hear(&mut self) -> Option<Value> {
            read(&mut self.reader).ok().flatten()
        }

        pub fn say(&mut self, message: Value) {
            write(&mut self.writer, &message).unwrap();
        }

        pub fn answer(&mut self, request: &Value, result: Value) {
            self.say(json!({ "jsonrpc": "2.0", "id": request["id"], "result": result }));
        }
    }

    pub fn connected() -> (Connection, Server, Mailbox<Event>) {
        let (from_client, to_server) = std::io::pipe().unwrap();
        let (from_server, to_client) = std::io::pipe().unwrap();
        let events = Mailbox::new();
        let connection = Connection::new(
            from_server,
            to_server,
            json!({ "uri": "file:///made-up", "name": "made-up" }),
            json!({ "made": { "up": true } }),
            events.clone(),
        )
        .unwrap();
        let server = Server {
            reader: BufReader::new(from_client),
            writer: to_client,
        };
        (connection, server, events)
    }

    pub fn wait<T>(future: impl Future<Output = T>) -> T {
        let mut future = pin!(future);
        let mut cx = Context::from_waker(Waker::noop());
        let started = Instant::now();
        loop {
            if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
                return value;
            }
            assert!(started.elapsed() < Duration::from_secs(10));
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn late_answers_reach_the_request_that_asked() {
        let (connection, mut server, _) = connected();
        let first = connection.request("first", json!({}));
        let second = connection.request("second", json!({}));
        let (one, two) = (server.hear(), server.hear());
        server.answer(&two, json!(2));
        thread::sleep(Duration::from_millis(50));
        server.answer(&one, json!(1));
        assert_eq!(wait(first.receive()), Ok(json!(1)));
        assert_eq!(wait(second.receive()), Ok(json!(2)));
    }

    #[test]
    fn a_request_given_up_is_cancelled_and_its_late_answer_ignored() {
        let (connection, mut server, _) = connected();
        let asked = connection.request("slow", json!({}));
        let request = server.hear();
        drop(asked);
        let cancel = server.hear();
        assert_eq!(cancel["method"], "$/cancelRequest");
        assert_eq!(cancel["params"]["id"], request["id"]);
        server.answer(&request, json!(1));
        let next = connection.request("next", json!({}));
        let request = server.hear();
        server.answer(&request, json!(2));
        assert_eq!(wait(next.receive()), Ok(json!(2)));
    }

    #[test]
    fn a_server_that_stops_fails_what_was_waiting_and_what_comes_after() {
        let (connection, mut server, events) = connected();
        let asked = connection.request("never", json!({}));
        server.hear();
        drop(server);
        assert_eq!(wait(asked.receive()), Err(GONE.to_owned()));
        assert!(matches!(
            wait(events.receive()).pop_back(),
            Some(Event::Exited)
        ));
        assert!(wait(connection.request("after", json!({})).receive()).is_err());
    }

    #[test]
    fn the_server_gets_answers_to_what_it_asks() {
        let (connection, mut server, events) = connected();
        server.say(
            json!({ "jsonrpc": "2.0", "id": "a", "method": "workspace/configuration",
            "params": { "items": [{ "section": "made.up" }, { "section": "other" }] } }),
        );
        assert_eq!(server.hear()["result"], json!([true, null]));
        server.say(json!({ "jsonrpc": "2.0", "id": 7, "method": "client/registerCapability",
            "params": { "registrations": [{ "id": "w", "method": "workspace/didChangeWatchedFiles" }] } }));
        assert_eq!(server.hear()["id"], 7);
        assert!(connection.watches());
        server.say(json!({ "jsonrpc": "2.0", "method": "$/progress",
            "params": { "token": 1, "value": { "kind": "begin", "title": "Indexing" } } }));
        server.say(
            json!({ "jsonrpc": "2.0", "id": 8, "method": "workspace/applyEdit",
            "params": { "edit": { "changes": {} } } }),
        );
        server.say(json!({ "jsonrpc": "2.0", "id": 9, "method": "made/up" }));
        assert_eq!(server.hear()["error"]["code"], -32601);
        assert_eq!(connection.progress(), Some("Indexing".to_owned()));
        let seen = wait(events.receive());
        assert!(
            seen.iter()
                .any(|event| matches!(event, Event::Apply { id, .. } if id == &json!(8)))
        );
    }
}
