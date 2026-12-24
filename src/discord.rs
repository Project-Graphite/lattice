use crate::live::{Activity, Live};
use crate::mailbox::Mailbox;
use crate::pipe::{self, Pipe};
use serde_json::{Value, json};
use std::io::{self, Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

const APPLICATION: &str = "1585447929382965392";
const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;
const PING: u32 = 3;
const PONG: u32 = 4;
const LONGEST: usize = 64 * 1024;
const LETTERS: usize = 128;

#[derive(Clone, Copy)]
struct Pace {
    between: Duration,
    again: Duration,
}

const PACE: Pace = Pace {
    between: Duration::from_secs(15),
    again: Duration::from_secs(60),
};

#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    agents: Option<String>,
    project: Option<String>,
    since_ms: u64,
}

impl Shown {
    pub fn new(live: &Live, project: Option<String>, since_ms: u64) -> Self {
        let working = live
            .sessions
            .iter()
            .filter(|session| session.activity == Activity::Working)
            .count();
        Self {
            agents: match working {
                0 => None,
                1 => Some("1 agent working".to_owned()),
                _ => Some(format!("{working} agents working")),
            },
            project: project.map(|project| project.chars().take(LETTERS).collect()),
            since_ms,
        }
    }

    fn command(&self, turn: u64) -> Value {
        let mut activity = json!({ "timestamps": { "start": self.since_ms } });
        for (field, text) in [("details", &self.agents), ("state", &self.project)] {
            if let Some(text) = text {
                activity[field] = json!(text);
            }
        }
        json!({
            "cmd": "SET_ACTIVITY",
            "args": { "pid": std::process::id(), "activity": activity },
            "nonce": turn.to_string(),
        })
    }
}

pub struct Discord {
    last: Option<Shown>,
    shown: Sender<Shown>,
}

impl Discord {
    pub fn start() -> io::Result<(Self, Mailbox<bool>)> {
        Self::follow(pipe::of_discord(), PACE)
    }

    fn follow(names: Vec<String>, pace: Pace) -> io::Result<(Self, Mailbox<bool>)> {
        let (shown, wanted) = mpsc::channel();
        let connected = Mailbox::new();
        let outbox = connected.clone();
        thread::Builder::new()
            .name("discord".to_owned())
            .spawn(move || follow(&wanted, &names, pace, &outbox))?;
        Ok((Self { last: None, shown }, connected))
    }

    pub fn show(&mut self, shown: Shown) {
        if self.last.as_ref() != Some(&shown) {
            self.last = Some(shown.clone());
            let _ = self.shown.send(shown);
        }
    }
}

fn follow(wanted: &Receiver<Shown>, names: &[String], pace: Pace, connected: &Mailbox<bool>) {
    let Ok(mut now) = wanted.recv() else {
        return;
    };
    let (mut told, mut tried, mut discord, mut turn) = (None, None, None, 0);
    loop {
        let pause = if told.as_ref() == Some(&now) {
            pace.again
        } else {
            pace.between
        };
        let rest = tried.map_or(Duration::ZERO, |tried: Instant| {
            pause.saturating_sub(tried.elapsed())
        });
        match wanted.recv_timeout(rest) {
            Ok(next) => {
                now = next;
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        turn += 1;
        let before = discord.is_some();
        discord = discord
            .or_else(|| names.iter().find_map(|name| join(name).ok()))
            .and_then(|mut pipe| {
                send(&mut pipe, FRAME, &now.command(turn)).ok()?;
                answer(&mut pipe).ok()?;
                Some(pipe)
            });
        told = discord.is_some().then(|| now.clone());
        if discord.is_some() != before {
            connected.send(!before);
        }
        tried = Some(Instant::now());
    }
}

fn join(name: &str) -> io::Result<Pipe> {
    let mut pipe = pipe::connect(name)?;
    send(
        &mut pipe,
        HANDSHAKE,
        &json!({ "v": 1, "client_id": APPLICATION }),
    )?;
    answer(&mut pipe)?;
    Ok(pipe)
}

fn send(pipe: &mut Pipe, kind: u32, body: &Value) -> io::Result<()> {
    let body = body.to_string();
    let mut frame = Vec::with_capacity(8 + body.len());
    frame.extend(kind.to_le_bytes());
    frame.extend((body.len() as u32).to_le_bytes());
    frame.extend(body.as_bytes());
    pipe.write_all(&frame)
}

fn receive(pipe: &mut Pipe) -> io::Result<(u32, Value)> {
    let mut number = [0; 4];
    pipe.read_exact(&mut number)?;
    let kind = u32::from_le_bytes(number);
    pipe.read_exact(&mut number)?;
    let length = u32::from_le_bytes(number) as usize;
    if length > LONGEST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut body = vec![0; length];
    pipe.read_exact(&mut body)?;
    Ok((kind, serde_json::from_slice(&body)?))
}

fn answer(pipe: &mut Pipe) -> io::Result<()> {
    loop {
        match receive(pipe)? {
            (FRAME, body) if body["evt"] != "ERROR" => return Ok(()),
            (PING, body) => send(pipe, PONG, &body)?,
            (_, body) => return Err(io::Error::other(body.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipe::Listener;

    fn shown(agents: usize, project: Option<&str>) -> Shown {
        let working = |id: usize| crate::live::LiveSession {
            id: id.to_string(),
            agent: None,
            activity: Activity::Working,
            title: "A secret title".to_owned(),
            cwd: None,
            branch: None,
            doing: None,
            model: None,
            account: None,
            since_ms: 0,
            context_tokens: None,
            tasks: (0, 0),
            headless: false,
            beacon: None,
        };
        let live = Live {
            sessions: (0..agents).map(working).collect(),
            ..Live::default()
        };
        Shown::new(&live, project.map(str::to_owned), 1_000)
    }

    fn welcome(listener: &mut Listener) -> Pipe {
        let mut pipe = listener.accept().unwrap();
        let hello = json!({ "v": 1, "client_id": APPLICATION });
        assert_eq!(receive(&mut pipe).unwrap(), (HANDSHAKE, hello));
        send(&mut pipe, PING, &json!({ "still": "there" })).unwrap();
        let pong = (PONG, json!({ "still": "there" }));
        assert_eq!(receive(&mut pipe).unwrap(), pong);
        send(&mut pipe, FRAME, &json!({ "evt": "READY" })).unwrap();
        pipe
    }

    fn activity(pipe: &mut Pipe) -> Value {
        let (kind, mut body) = receive(pipe).unwrap();
        assert_eq!((kind, &body["cmd"]), (FRAME, &json!("SET_ACTIVITY")));
        assert_eq!(body["args"]["pid"], std::process::id());
        send(pipe, FRAME, &json!({ "nonce": body["nonce"], "evt": null })).unwrap();
        body["args"]["activity"].take()
    }

    #[test]
    fn discord_hears_what_changed_and_joins_again_after_a_restart() {
        let folder = std::env::temp_dir().join(format!("lattice-discord-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let name = pipe::name(&folder, &format!("discord-{}", std::process::id()));
        let mut listener = Listener::new(&name).unwrap();
        let pace = Pace {
            between: Duration::from_millis(20),
            again: Duration::from_millis(60),
        };
        let (mut discord, connected) = Discord::follow(vec![name], pace).unwrap();
        discord.show(shown(2, Some("orchard")));
        let mut pipe = welcome(&mut listener);
        let first = json!({
            "details": "2 agents working",
            "state": "orchard",
            "timestamps": { "start": 1_000 },
        });
        assert_eq!(activity(&mut pipe), first);
        assert_eq!(activity(&mut pipe), first);
        assert_eq!(gpui_kit::block_on(connected.receive()), [true]);
        drop(pipe);
        let mut pipe = welcome(&mut listener);
        assert_eq!(activity(&mut pipe), first);
        discord.show(shown(0, None));
        let quiet = json!({ "timestamps": { "start": 1_000 } });
        while activity(&mut pipe) != quiet {}
        drop(discord);
        while let Ok((_, body)) = receive(&mut pipe) {
            send(&mut pipe, FRAME, &json!({ "nonce": body["nonce"] })).ok();
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
