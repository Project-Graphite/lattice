use super::{Command, Connection, Event};
use crate::lsp::process::{Running, start_command};
use crate::mailbox::Mailbox;
use crate::terminal::Launch;
use serde_json::{Value, json};
use std::io::{self, BufRead, BufReader, Write};
use std::process::{self, ChildStdin, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

const ANSWERS_WITHIN: Duration = Duration::from_secs(60);
const ENDS_WITHIN: Duration = Duration::from_secs(5);
const LONGEST_COMPLAINT: usize = 600;

#[derive(Default)]
pub struct Out {
    pub lines: Vec<Value>,
    pub events: Vec<Event>,
    asked: u64,
}

impl Out {
    pub fn ask(&mut self, method: &str, params: Value) -> u64 {
        self.asked += 1;
        self.lines
            .push(json!({"id": self.asked, "method": method, "params": params}));
        self.asked
    }

    pub fn notify(&mut self, method: &str, params: Value) {
        self.lines.push(json!({"method": method, "params": params}));
    }

    pub fn answer(&mut self, id: &Value, result: Value) {
        self.lines.push(json!({"id": id, "result": result}));
    }

    pub fn refuse(&mut self, id: &Value) {
        let error = json!({"code": -32601, "message": "Lattice does not know this request"});
        self.lines.push(json!({"id": id, "error": error}));
    }

    pub fn tell(&mut self, event: Event) {
        self.events.push(event);
    }
}

pub trait Protocol: Send + 'static {
    const MARKED: bool;
    fn begin(&mut self, out: &mut Out);
    fn hear(&mut self, message: Value, out: &mut Out);
    fn obey(&mut self, command: Command, out: &mut Out);
}

enum Heard {
    Message(Value),
    Command(Command),
    Closed,
}

fn write<P: Protocol>(input: &mut ChildStdin, lines: Vec<Value>) -> io::Result<()> {
    for mut line in lines {
        if P::MARKED {
            line["jsonrpc"] = "2.0".into();
        }
        input.write_all(format!("{line}\n").as_bytes())?;
    }
    input.flush()
}

fn talk<P: Protocol>(
    mut protocol: P,
    mut input: ChildStdin,
    heard: &Receiver<Heard>,
    told: &Mailbox<Event>,
) -> Result<Option<String>, &'static str> {
    let (mut out, started) = (Out::default(), Instant::now());
    let mut is_ready = false;
    protocol.begin(&mut out);
    loop {
        for event in out.events.drain(..) {
            is_ready |= event == Event::Ready;
            if let Event::Gone(problem) = event {
                return Ok(problem);
            }
            told.send(event);
        }
        if write::<P>(&mut input, std::mem::take(&mut out.lines)).is_err() {
            return Err("It ended unexpectedly");
        }
        let next = if is_ready {
            heard.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            heard.recv_timeout(ANSWERS_WITHIN.saturating_sub(started.elapsed()))
        };
        match next {
            Ok(Heard::Message(message)) => protocol.hear(message, &mut out),
            Ok(Heard::Command(Command::End)) | Err(RecvTimeoutError::Disconnected) => {
                return Ok(None);
            }
            Ok(Heard::Command(command)) => protocol.obey(command, &mut out),
            Ok(Heard::Closed) => return Err("It ended unexpectedly"),
            Err(RecvTimeoutError::Timeout) => return Err("It did not answer"),
        }
    }
}

pub fn connect<P: Protocol>(launch: Launch, protocol: P) -> io::Result<Connection> {
    let mut command = process::Command::new(&launch.program);
    command.args(&launch.args).envs(&launch.env);
    if let Some(folder) = &launch.cwd {
        command.current_dir(folder);
    }
    let (mut running, input, output) = start_command(command, Stdio::piped())?;
    let complaints = Arc::new(Mutex::new(String::new()));
    let complains = running.errors().map(|errors| {
        let complaints = complaints.clone();
        thread::spawn(move || {
            for line in BufReader::new(errors).lines().map_while(Result::ok) {
                if !line.trim().is_empty() {
                    *complaints.lock().unwrap_or_else(PoisonError::into_inner) = line;
                }
            }
        })
    });
    let running = Arc::new(Mutex::new(Some(running)));
    let (hears, heard) = channel();
    let reads = hears.clone();
    let reader = thread::spawn(move || {
        let mut output = BufReader::new(output);
        let mut line = Vec::new();
        while output
            .read_until(b'\n', &mut line)
            .is_ok_and(|read| read > 0)
        {
            if let Ok(message) = serde_json::from_slice(&line)
                && reads.send(Heard::Message(message)).is_err()
            {
                break;
            }
            line.clear();
        }
        let _ = reads.send(Heard::Closed);
        let _ = io::copy(&mut output, &mut io::sink());
    });
    let told = Mailbox::new();
    let (tells, holds) = (told.clone(), running.clone());
    thread::spawn(move || {
        let ending = talk(protocol, input, &heard, &tells);
        let since = Instant::now();
        let is_over = || {
            let complains = complains.as_ref();
            reader.is_finished() && complains.is_none_or(|complains| complains.is_finished())
        };
        while !is_over() && since.elapsed() < ENDS_WITHIN {
            thread::sleep(Duration::from_millis(20));
        }
        end(&holds);
        tells.send(Event::Gone(ending.unwrap_or_else(|problem| {
            let said = complaints.lock().unwrap_or_else(PoisonError::into_inner);
            let said = said.chars().take(LONGEST_COMPLAINT).collect::<String>();
            Some(if said.is_empty() {
                problem.to_owned()
            } else {
                format!("{problem}: {said}")
            })
        })));
    });
    Ok(Connection::new(told, move |command| {
        if command == Command::End {
            let running = running.clone();
            thread::spawn(move || {
                thread::sleep(2 * ENDS_WITHIN);
                end(&running);
            });
        }
        let _ = hears.send(Heard::Command(command));
    }))
}

fn end(running: &Mutex<Option<Running>>) {
    drop(
        running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take(),
    );
}
