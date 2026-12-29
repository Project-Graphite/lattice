use crate::files;
use crate::live::{Activity, Live};
use crate::mailbox::Mailbox;
use crate::pipe::{self, Pipe};
use crate::settings::DiscordSettings;
use crate::ui::cast::model_name;
use crate::ui::tokens;
use crate::updates::RUNNING;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read, Write};
use std::path::Path;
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
const PICTURES: &str = "https://raw.githubusercontent.com/Project-Graphite/lattice/main/assets";
pub const LINK: (&str, &str) = ("What is Lattice?", "https://project-graphite.com/lattice");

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
    pub details: Option<String>,
    pub state: Option<String>,
    pub since_ms: Option<u64>,
    pub pictures: bool,
    pub at_work: Option<Activity>,
    pub link: bool,
}

impl Shown {
    pub fn new(
        wanted: &DiscordSettings,
        live: &Live,
        folder: Option<&Path>,
        tokens_today: u64,
        since_ms: u64,
    ) -> Option<Self> {
        let doing = |activity| {
            let sessions = live.sessions.iter();
            sessions.filter(move |session| session.shown() == activity)
        };
        let order = [Activity::Working, Activity::Waiting, Activity::NeedsYou];
        let counts = order.map(|activity| (activity, doing(activity).count()));
        let counts = counts.into_iter().filter(|(_, count)| *count > 0);
        let counts = counts.collect::<Vec<_>>();
        if wanted.only_at_work && counts.is_empty() {
            return None;
        }
        let agents = |count| match count {
            1 => "1 agent".to_owned(),
            _ => format!("{count} agents"),
        };
        let parts = counts.iter().enumerate().map(|(at, (activity, count))| {
            let what = match activity {
                Activity::Working => "working",
                Activity::Waiting => "waiting",
                _ if *count == 1 => "needs you",
                _ => "need you",
            };
            match at {
                0 => format!("{} {what}", agents(*count)),
                _ => format!("{count} {what}"),
            }
        });
        let parts = parts.collect::<Vec<_>>().join(" · ");
        let count = Some(parts).filter(|parts| !parts.is_empty());
        let title = order
            .into_iter()
            .filter(|_| wanted.title)
            .find_map(|activity| doing(activity).min_by_key(|at| (at.since_ms, &at.id)))
            .map(|session| session.title.clone());
        let branch = folder.filter(|_| wanted.branch).and_then(|folder| {
            let mut sessions = live.sessions.iter();
            sessions.find_map(|session| {
                let cwd = session.cwd.as_ref()?;
                session.branch.clone().filter(|_| cwd.starts_with(folder))
            })
        });
        let place = match (folder.filter(|_| wanted.folder).map(files::name), branch) {
            (Some(folder), Some(branch)) => Some(format!("{folder} on {branch}")),
            (folder, branch) => folder.or(branch),
        };
        let mut who = BTreeMap::<String, BTreeSet<String>>::new();
        for session in order.into_iter().flat_map(doing) {
            let agent = session.agent.filter(|_| wanted.agents);
            let model = session.model.as_deref().filter(|_| wanted.models);
            match (agent, model.map(model_name)) {
                (Some(agent), model) => {
                    who.entry(agent.name().to_owned())
                        .or_default()
                        .extend(model);
                }
                (None, Some(model)) => {
                    who.entry(model).or_default();
                }
                (None, None) => {}
            }
        }
        let who = who.into_iter().map(|(name, models)| {
            if models.is_empty() {
                name
            } else {
                format!("{name} ({})", Vec::from_iter(models).join(", "))
            }
        });
        let who = who.collect::<Vec<_>>().join(", ");
        let who = (!who.is_empty()).then_some(who);
        let used = (wanted.tokens && tokens_today > 0)
            .then(|| format!("{} tokens today", tokens(tokens_today)));
        let (details, count) = match title {
            Some(title) => (Some(title), count),
            None => (count, None),
        };
        let state = [count, place, who, used].into_iter().flatten();
        let state = state.collect::<Vec<_>>().join(" · ");
        let short = |text: String| text.chars().take(LETTERS).collect::<String>();
        Some(Self {
            details: details.map(short),
            state: Some(short(state)).filter(|state| !state.is_empty()),
            since_ms: wanted.time.then_some(since_ms),
            pictures: wanted.pictures,
            at_work: counts.first().map(|(activity, _)| *activity),
            link: wanted.link,
        })
    }

    fn activity(&self) -> Value {
        let mut activity = json!({});
        for (field, text) in [("details", &self.details), ("state", &self.state)] {
            if let Some(text) = text {
                activity[field] = json!(text);
            }
        }
        if let Some(since_ms) = self.since_ms {
            activity["timestamps"] = json!({ "start": since_ms });
        }
        if self.pictures {
            activity["assets"] = json!({
                "large_image": format!("{PICTURES}/lattice.png"),
                "large_text": format!("Lattice {RUNNING}"),
            });
            if let Some(at_work) = self.at_work {
                let name = match at_work {
                    Activity::Working => "working",
                    _ => "waiting",
                };
                activity["assets"]["small_image"] = json!(format!("{PICTURES}/discord/{name}.png"));
                activity["assets"]["small_text"] = json!(at_work.label());
            }
        }
        if self.link {
            let (label, url) = LINK;
            activity["buttons"] = json!([{ "label": label, "url": url }]);
        }
        activity
    }
}

fn command(shown: Option<&Shown>, turn: u64) -> Value {
    let mut args = json!({ "pid": std::process::id() });
    if let Some(shown) = shown {
        args["activity"] = shown.activity();
    }
    json!({ "cmd": "SET_ACTIVITY", "args": args, "nonce": turn.to_string() })
}

pub struct Discord {
    last: Option<Option<Shown>>,
    shown: Sender<Option<Shown>>,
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

    pub fn show(&mut self, shown: Option<Shown>) {
        if self.last.as_ref() != Some(&shown) {
            self.last = Some(shown.clone());
            let _ = self.shown.send(shown);
        }
    }
}

fn follow(
    wanted: &Receiver<Option<Shown>>,
    names: &[String],
    pace: Pace,
    connected: &Mailbox<bool>,
) {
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
                send(&mut pipe, FRAME, &command(now.as_ref(), turn)).ok()?;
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
    use crate::agents::Agent;
    use crate::live::LiveSession;
    use crate::pipe::Listener;

    const NOTHING: DiscordSettings = DiscordSettings {
        agents: false,
        models: false,
        title: false,
        folder: false,
        branch: false,
        tokens: false,
        time: false,
        pictures: false,
        link: false,
        only_at_work: false,
    };

    fn working(id: usize) -> LiveSession {
        LiveSession {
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
            wsl: None,
            lattice: None,
        }
    }

    fn shown(agents: usize, project: Option<&str>) -> Option<Shown> {
        let live = Live {
            sessions: (0..agents).map(working).collect(),
            ..Live::default()
        };
        let wanted = DiscordSettings {
            folder: true,
            time: true,
            ..NOTHING
        };
        Shown::new(&wanted, &live, project.map(Path::new), 0, 1_000)
    }

    #[test]
    fn a_profile_shows_only_what_was_chosen() {
        let session = |id, agent, model: &str, activity| LiveSession {
            agent: Some(agent),
            activity,
            title: format!("Secret {id}"),
            cwd: Some(Path::new("orchard").join("src")),
            branch: Some("late-frost".to_owned()),
            model: Some(model.to_owned()),
            since_ms: 10 - id as u64,
            ..working(id)
        };
        let live = Live {
            sessions: vec![
                session(1, Agent::Claude, "claude-opus-5-6", Activity::Working),
                session(2, Agent::Codex, "gpt-6.3-astra", Activity::Working),
                session(3, Agent::Claude, "claude-sonnet-5-6", Activity::NeedsYou),
                session(4, Agent::Antigravity, "gemini-4-neon", Activity::Idle),
            ],
            ..Live::default()
        };
        let orchard = Some(Path::new("orchard"));
        let told = |change: fn(&mut DiscordSettings), live: &Live| {
            let mut wanted = NOTHING;
            change(&mut wanted);
            Shown::new(&wanted, live, orchard, 4_200_000, 1_000).map(|shown| shown.activity())
        };
        let count = "2 agents working · 1 needs you";
        assert_eq!(told(|_| {}, &live), Some(json!({ "details": count })));
        for (change, state) in [
            (
                (|wanted| wanted.agents = true) as fn(&mut DiscordSettings),
                "Claude Code, Codex",
            ),
            (
                |wanted| wanted.models = true,
                "GPT-6.3 Astra, Opus 5.6, Sonnet 5.6",
            ),
            (|wanted| wanted.folder = true, "orchard"),
            (|wanted| wanted.branch = true, "late-frost"),
            (|wanted| wanted.tokens = true, "4.2M tokens today"),
            (
                |wanted| {
                    for (_, flag) in DiscordSettings::FLAGS {
                        *flag(wanted) = true;
                    }
                    (wanted.title, wanted.time) = (false, false);
                    (wanted.pictures, wanted.link) = (false, false);
                },
                "orchard on late-frost · Claude Code (Opus 5.6, Sonnet 5.6), Codex (GPT-6.3 Astra) · 4.2M tokens today",
            ),
        ] {
            let expected = json!({ "details": count, "state": state });
            assert_eq!(told(change, &live), Some(expected));
        }
        let titled = json!({ "details": "Secret 2", "state": count });
        assert_eq!(told(|wanted| wanted.title = true, &live), Some(titled));

        let usual = Shown::new(&DiscordSettings::default(), &live, orchard, 5, 1_000);
        let usual = usual.unwrap().activity().to_string();
        assert!(usual.contains("lattice.png") && usual.contains("discord/working.png"));
        assert!(usual.contains(LINK.1) && usual.contains("1000"));
        for secret in ["Secret", "orchard", "late-frost", "Opus", "tokens"] {
            assert!(!usual.contains(secret), "{secret} is on the profile");
        }

        let quiet = Live::default();
        assert_eq!(told(|_| {}, &quiet), Some(json!({})));
        assert_eq!(told(|wanted| wanted.only_at_work = true, &quiet), None);
        assert!(told(|wanted| wanted.only_at_work = true, &live).is_some());
        assert!(command(None, 1)["args"].get("activity").is_none());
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
