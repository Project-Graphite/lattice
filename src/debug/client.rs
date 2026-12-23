use crate::lsp::client::{Answer, Pending, lock, read, write};
use crate::mailbox::Mailbox;
use serde_json::{Value, json};
use std::io::{self, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

const GONE: &str = "The debugger has stopped";
const LISTENS_WITHIN: Duration = Duration::from_secs(10);

#[derive(Debug)]
pub enum Event {
    Told {
        event: String,
        body: Value,
    },
    Asked {
        seq: i64,
        command: String,
        arguments: Value,
    },
    Exited,
}

struct Shared {
    next: AtomicI64,
    pending: Mutex<Pending>,
    out: Mutex<Option<mpsc::Sender<Value>>>,
    events: Mailbox<Event>,
}

fn refusal(message: &Value) -> String {
    let error = &message["body"]["error"];
    let Some(format) = error["format"].as_str() else {
        return message["message"]
            .as_str()
            .unwrap_or("The debugger refused")
            .to_owned();
    };
    error["variables"].as_object().into_iter().flatten().fold(
        format.to_owned(),
        |text, (name, value)| {
            text.replace(&format!("{{{name}}}"), value.as_str().unwrap_or_default())
        },
    )
}

impl Shared {
    fn send(&self, message: Value) {
        if let Some(out) = lock(&self.out).as_ref() {
            let _ = out.send(message);
        }
    }

    fn receive(&self, message: &Value) {
        let text = |field: &str| message[field].as_str().unwrap_or_default().to_owned();
        match message["type"].as_str() {
            Some("response") => {
                let waiting = message["request_seq"]
                    .as_i64()
                    .and_then(|seq| lock(&self.pending).waiting.remove(&seq));
                if let Some(waiting) = waiting {
                    waiting.send(if message["success"] == true {
                        Ok(message["body"].clone())
                    } else {
                        Err(refusal(message))
                    });
                }
            }
            Some("event") => self.events.send(Event::Told {
                event: text("event"),
                body: message["body"].clone(),
            }),
            Some("request") => self.events.send(Event::Asked {
                seq: message["seq"].as_i64().unwrap_or_default(),
                command: text("command"),
                arguments: message["arguments"].clone(),
            }),
            _ => {}
        }
    }

    fn close(&self) {
        let mut pending = lock(&self.pending);
        pending.closed = true;
        for (_, waiting) in pending.waiting.drain() {
            waiting.send(Err(GONE.to_owned()));
        }
        drop(pending);
        lock(&self.out).take();
        self.events.send(Event::Exited);
    }
}

#[derive(Clone)]
pub struct Connection(Arc<Shared>);

impl Connection {
    pub fn new(
        reader: impl Read + Send + 'static,
        mut writer: impl Write + Send + 'static,
        events: Mailbox<Event>,
    ) -> io::Result<Self> {
        let (out, outgoing) = mpsc::channel::<Value>();
        let shared = Arc::new(Shared {
            next: AtomicI64::new(1),
            pending: Mutex::default(),
            out: Mutex::new(Some(out)),
            events,
        });
        thread::Builder::new()
            .name("debugger-write".to_owned())
            .spawn(move || {
                for message in outgoing {
                    if write(&mut writer, &message).is_err() {
                        break;
                    }
                }
            })?;
        let reading = shared.clone();
        thread::Builder::new()
            .name("debugger-read".to_owned())
            .spawn(move || {
                let mut reader = BufReader::new(reader);
                while let Ok(Some(message)) = read(&mut reader) {
                    reading.receive(&message);
                }
                reading.close();
            })?;
        Ok(Self(shared))
    }

    pub fn dial(port: u16, events: Mailbox<Event>) -> io::Result<Self> {
        let started = Instant::now();
        loop {
            match TcpStream::connect((Ipv4Addr::LOCALHOST, port)) {
                Ok(stream) => return Self::new(stream.try_clone()?, stream, events),
                Err(error) if started.elapsed() > LISTENS_WITHIN => return Err(error),
                Err(_) => thread::sleep(Duration::from_millis(100)),
            }
        }
    }

    pub fn request(
        &self,
        command: &str,
        arguments: Value,
    ) -> impl Future<Output = Answer> + Send + use<> {
        let inbox = Mailbox::new();
        let mut message = json!({ "type": "request", "command": command });
        if !arguments.is_null() {
            message["arguments"] = arguments;
        }
        let mut pending = lock(&self.0.pending);
        if pending.closed {
            inbox.send(Err(GONE.to_owned()));
        } else {
            let seq = self.0.next.fetch_add(1, Ordering::Relaxed);
            message["seq"] = seq.into();
            pending.waiting.insert(seq, inbox.clone());
            self.0.send(message);
        }
        drop(pending);
        async move {
            inbox
                .receive()
                .await
                .pop_front()
                .unwrap_or_else(|| Err(GONE.to_owned()))
        }
    }

    pub fn respond(&self, seq: i64, command: &str, refused: Option<&str>) {
        self.0.send(json!({
            "seq": self.0.next.fetch_add(1, Ordering::Relaxed),
            "type": "response",
            "request_seq": seq,
            "command": command,
            "success": refused.is_none(),
            "message": refused,
        }));
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::lsp::client::tests::wait;
    use std::io::{PipeReader, PipeWriter};
    use std::net::TcpListener;

    pub struct Adapter {
        reader: BufReader<PipeReader>,
        writer: PipeWriter,
    }

    impl Adapter {
        pub fn hear(&mut self) -> Option<Value> {
            read(&mut self.reader).ok().flatten()
        }

        pub fn say(&mut self, message: Value) {
            write(&mut self.writer, &message).unwrap();
        }

        pub fn answer(&mut self, request: &Value, body: Value) {
            self.say(json!({ "type": "response", "request_seq": request["seq"],
                "command": request["command"], "success": true, "body": body }));
        }

        pub fn tell(&mut self, event: &str, body: Value) {
            self.say(json!({ "type": "event", "event": event, "body": body }));
        }
    }

    pub fn connected() -> (Connection, Adapter, Mailbox<Event>) {
        let (from_client, to_adapter) = std::io::pipe().unwrap();
        let (from_adapter, to_client) = std::io::pipe().unwrap();
        let events = Mailbox::new();
        let connection = Connection::new(from_adapter, to_adapter, events.clone()).unwrap();
        let adapter = Adapter {
            reader: BufReader::new(from_client),
            writer: to_client,
        };
        (connection, adapter, events)
    }

    #[test]
    fn answers_find_their_request_and_a_refusal_says_why() {
        let (connection, mut adapter, _) = connected();
        let first = connection.request("first", json!({ "a": 1 }));
        let second = connection.request("second", Value::Null);
        let (one, two) = (adapter.hear().unwrap(), adapter.hear().unwrap());
        assert_eq!(one["arguments"], json!({ "a": 1 }));
        assert!(two.get("arguments").is_none());
        adapter.say(
            json!({ "type": "response", "request_seq": two["seq"], "success": false,
            "message": "short", "body": { "error": { "format": "No {what} here",
            "variables": { "what": "file" } } } }),
        );
        adapter.answer(&one, json!(1));
        assert_eq!(wait(second), Err("No file here".to_owned()));
        assert_eq!(wait(first), Ok(json!(1)));
    }

    #[test]
    fn events_and_questions_arrive_in_order_and_the_end_fails_what_waits() {
        let (connection, mut adapter, events) = connected();
        let waiting = connection.request("threads", Value::Null);
        adapter.hear();
        adapter.tell("output", json!({ "output": "hi" }));
        adapter.say(json!({ "type": "request", "seq": 9, "command": "runInTerminal" }));
        std::thread::sleep(Duration::from_millis(50));
        let heard = wait(events.receive());
        assert!(matches!(&heard[0], Event::Told { event, .. } if event == "output"));
        assert!(matches!(&heard[1], Event::Asked { seq: 9, .. }));
        connection.respond(9, "runInTerminal", Some("no"));
        let refused = adapter.hear().unwrap();
        assert_eq!(
            (&refused["request_seq"], &refused["success"]),
            (&json!(9), &json!(false))
        );
        drop(adapter);
        assert_eq!(wait(waiting), Err(GONE.to_owned()));
        assert!(matches!(
            wait(events.receive()).pop_back(),
            Some(Event::Exited)
        ));
        assert!(wait(connection.request("after", Value::Null)).is_err());
    }

    #[test]
    fn an_adapter_that_listens_late_is_still_reached() {
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let adapter = thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            let (mut stream, _) = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
                .unwrap()
                .accept()
                .unwrap();
            let request = read(&mut BufReader::new(stream.try_clone().unwrap()))
                .unwrap()
                .unwrap();
            write(
                &mut stream,
                &json!({ "type": "response", "request_seq": request["seq"], "success": true, "body": 7 }),
            )
            .unwrap();
        });
        let connection = Connection::dial(port, Mailbox::new()).unwrap();
        assert_eq!(wait(connection.request("hello", Value::Null)), Ok(json!(7)));
        adapter.join().unwrap();
    }
}
