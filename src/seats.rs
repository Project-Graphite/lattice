use crate::agents::{Agent, Origin, SessionRecord};
use crate::files;
use crate::live::{Activity, LiveSession};
use crate::mods::{Gathering, Sitter};
use serde::Deserialize;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

const HELPER_QUIET: Duration = Duration::from_secs(600);
const TAIL: u64 = 65_536;
pub const BAR_MS: u64 = 86_400_000;
const BAR_KEPT: usize = 6;
const AWAKE_MS: u64 = 3 * 3_600_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Helper {
    pub lead: String,
    pub agent: Agent,
    pub model: Option<String>,
    pub task: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mood {
    #[default]
    Thinking,
    Typing,
    Scribbling,
    Calling,
    Staring,
    Broken,
    LeaningBack,
    Dozing,
    Sipping,
}

impl Mood {
    pub fn of(activity: Activity, doing: Option<&str>) -> Self {
        match activity {
            Activity::NeedsYou => Self::Calling,
            Activity::Failed => Self::Broken,
            Activity::Stalled => Self::Staring,
            Activity::Finished => Self::LeaningBack,
            Activity::Waiting => Self::Sipping,
            Activity::Idle => Self::Dozing,
            Activity::Working => match doing.and_then(|doing| doing.split(' ').next()) {
                Some("Editing") => Self::Scribbling,
                Some("Running") => Self::Typing,
                _ => Self::Thinking,
            },
        }
    }

    pub fn of_session(session: &LiveSession) -> Self {
        let standing = session.standing();
        let told = standing.doing.words().text();
        Self::of(standing.doing.activity(), Some(&told))
    }

    pub fn busy(self) -> bool {
        matches!(
            self,
            Self::Thinking | Self::Typing | Self::Scribbling | Self::Calling
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seat {
    pub id: Option<String>,
    pub agent: Option<Agent>,
    pub model: Option<String>,
    pub title: String,
    pub doing: Option<String>,
    pub mood: Mood,
    pub account: Option<String>,
    pub folder: Option<PathBuf>,
    pub since_ms: u64,
    pub context_tokens: Option<u64>,
    pub helpers: Vec<Helper>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Party {
    pub title: String,
    pub head: Option<Seat>,
    pub guests: Vec<Seat>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub parties: Vec<Party>,
    pub over: Vec<Party>,
    pub lounge: Vec<Seat>,
    pub bar: Vec<Seat>,
}

impl Scene {
    pub fn awake(&self) -> impl Iterator<Item = &Seat> {
        self.parties
            .iter()
            .flat_map(|party| party.head.iter().chain(&party.guests))
            .chain(&self.lounge)
    }
}

pub fn helpers(leads: &[(String, PathBuf)]) -> Vec<Helper> {
    leads
        .iter()
        .flat_map(|(lead, transcript)| helpers_of(lead, transcript))
        .collect()
}

fn helpers_of(lead: &str, transcript: &Path) -> Vec<Helper> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Meta {
        agent_type: Option<String>,
        description: Option<String>,
        model: Option<String>,
    }
    let mut found = files::entries(&transcript.with_extension("").join("subagents"))
        .filter_map(|entry| {
            let path = entry.path();
            let quiet = entry.metadata().ok()?.modified().ok()?.elapsed().ok();
            (path.extension()? == "jsonl"
                && quiet.is_none_or(|quiet| quiet < HELPER_QUIET)
                && !ended(&path))
            .then_some(path)
        })
        .collect::<Vec<_>>();
    found.sort();
    found
        .into_iter()
        .filter_map(|path| {
            let meta = fs::read(path.with_extension("meta.json")).ok()?;
            let meta = serde_json::from_slice::<Meta>(&meta).ok()?;
            Some(Helper {
                lead: lead.to_owned(),
                agent: Agent::Claude,
                model: meta.model,
                task: meta
                    .description
                    .or(meta.agent_type)
                    .unwrap_or_else(|| "Helping".to_owned()),
            })
        })
        .collect()
}

fn ended(transcript: &Path) -> bool {
    let tail = || -> std::io::Result<Vec<u8>> {
        let mut file = File::open(transcript)?;
        let length = file.metadata()?.len();
        file.seek(SeekFrom::Start(length.saturating_sub(TAIL)))?;
        let mut tail = Vec::new();
        file.read_to_end(&mut tail)?;
        Ok(tail)
    };
    tail().is_ok_and(|tail| {
        String::from_utf8_lossy(&tail)
            .lines()
            .next_back()
            .is_some_and(|last| last.contains(r#""stop_reason":"end_turn""#))
    })
}

fn seat(session: &LiveSession, record: Option<&SessionRecord>, helpers: &[Helper]) -> Seat {
    Seat {
        id: Some(session.id.clone()),
        agent: session.agent,
        model: session
            .model
            .clone()
            .or_else(|| record.and_then(|record| record.model.clone())),
        title: session.title.clone(),
        doing: match session.shown() {
            Activity::Working | Activity::Waiting => Some(session.standing().doing.words().text()),
            _ => session.doing.clone(),
        },
        mood: Mood::of_session(session),
        account: session.account.clone(),
        folder: session.cwd.clone(),
        since_ms: session.since_ms,
        context_tokens: session.context_tokens,
        helpers: helpers
            .iter()
            .filter(|helper| helper.lead == session.id)
            .cloned()
            .collect(),
    }
}

fn kept(record: &SessionRecord, mood: Mood) -> Seat {
    Seat {
        id: Some(record.id.clone()),
        agent: Some(record.agent),
        model: record.model.clone(),
        title: record.title.clone(),
        mood,
        folder: record.cwd.clone(),
        since_ms: record.updated_ms,
        ..Seat::default()
    }
}

fn invited(
    sitter: &Sitter,
    live: &[LiveSession],
    records: &[SessionRecord],
    helpers: &[Helper],
) -> Seat {
    let id = sitter.session.as_deref();
    let record = records.iter().find(|record| Some(record.id.as_str()) == id);
    let known = match live.iter().find(|session| Some(session.id.as_str()) == id) {
        Some(session) => Some(seat(session, record, helpers)),
        None => record.map(|record| kept(record, Mood::Thinking)),
    };
    let mut seat = known.unwrap_or_else(|| Seat {
        agent: sitter.agent,
        title: sitter
            .agent
            .map_or("An agent", |agent| agent.name())
            .to_owned(),
        ..Seat::default()
    });
    if let Some(title) = &sitter.title {
        seat.title = title.clone();
    }
    seat.model = seat.model.or_else(|| sitter.model.clone());
    seat.account = seat.account.or_else(|| sitter.account.clone());
    seat.folder = seat.folder.or_else(|| sitter.folder.clone());
    if sitter.done && seat.mood.busy() {
        seat.mood = Mood::LeaningBack;
    }
    seat
}

pub fn scene(
    live: &[LiveSession],
    records: &[SessionRecord],
    archived: impl Fn(&SessionRecord) -> bool,
    helpers: &[Helper],
    gatherings: &[Gathering],
    now: u64,
) -> Scene {
    let seated = gatherings
        .iter()
        .filter(|gathering| !gathering.over)
        .flat_map(Gathering::sitters)
        .filter_map(|sitter| sitter.session.as_deref())
        .collect::<HashSet<_>>();
    let parties = |over: bool| {
        gatherings
            .iter()
            .filter(|gathering| gathering.over == over)
            .map(|gathering| {
                let invited = |sitter| invited(sitter, live, records, helpers);
                Party {
                    title: gathering.title.clone(),
                    head: gathering.head.as_ref().map(invited),
                    guests: gathering.guests.iter().map(invited).collect(),
                }
            })
            .collect()
    };
    Scene {
        parties: parties(false),
        over: parties(true),
        lounge: live
            .iter()
            .filter(|session| !seated.contains(session.id.as_str()))
            .map(|session| {
                let record = records.iter().find(|record| record.id == session.id);
                seat(session, record, helpers)
            })
            .collect(),
        bar: records
            .iter()
            .filter(|record| {
                record.origin != Origin::Headless
                    && !archived(record)
                    && now.saturating_sub(record.updated_ms) < BAR_MS
                    && !seated.contains(record.id.as_str())
                    && !live.iter().any(|session| session.id == record.id)
            })
            .take(BAR_KEPT)
            .map(|record| {
                let mood = if now.saturating_sub(record.updated_ms) < AWAKE_MS {
                    Mood::Sipping
                } else {
                    Mood::Dozing
                };
                kept(record, mood)
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 10 * 86_400_000;

    fn live(id: &str, agent: Agent, activity: Activity) -> LiveSession {
        LiveSession {
            id: id.to_owned(),
            agent: Some(agent),
            activity,
            title: id.to_owned(),
            cwd: Some(PathBuf::from(r"C:\work")),
            branch: None,
            doing: None,
            model: None,
            account: None,
            since_ms: NOW,
            context_tokens: None,
            tasks: (0, 0),
            headless: false,
            beacon: None,
            wsl: None,
            lattice: None,
        }
    }

    fn record(id: &str, origin: Origin, updated_ms: u64) -> SessionRecord {
        SessionRecord {
            id: id.to_owned(),
            agent: Agent::Claude,
            title: id.to_owned(),
            cwd: Some(PathBuf::from(r"C:\work")),
            branch: None,
            model: None,
            updated_ms,
            origin,
            archived: false,
            transcript: PathBuf::new(),
            tally: Default::default(),
        }
    }

    #[test]
    fn open_sessions_sit_in_the_lounge_with_their_own_helpers() {
        let sessions = [
            live("lead", Agent::Claude, Activity::Working),
            live("other", Agent::Codex, Activity::Idle),
        ];
        let helper = Helper {
            lead: "lead".to_owned(),
            agent: Agent::Claude,
            model: None,
            task: "Look around".to_owned(),
        };
        let scene = scene(
            &sessions,
            &[record("lead", Origin::Terminal, NOW)],
            |_| false,
            std::slice::from_ref(&helper),
            &[],
            NOW,
        );
        assert_eq!(
            scene
                .lounge
                .iter()
                .map(|seat| (seat.id.as_deref(), seat.mood, seat.helpers.as_slice()))
                .collect::<Vec<_>>(),
            [
                (Some("lead"), Mood::Thinking, &[helper][..]),
                (Some("other"), Mood::Dozing, &[])
            ]
        );
        assert!(scene.bar.is_empty());
    }

    #[test]
    fn those_a_mod_seats_together_leave_the_lounge_and_the_bar() {
        let sitter = |session: Option<&str>, title: Option<&str>| Sitter {
            session: session.map(str::to_owned),
            agent: Some(Agent::Codex),
            title: title.map(str::to_owned),
            ..Sitter::default()
        };
        let gathering = |head, guests, over| Gathering {
            title: "Reviews".to_owned(),
            head: Some(head),
            guests,
            over,
        };
        let sessions = [
            live("lead", Agent::Claude, Activity::NeedsYou),
            live("other", Agent::Claude, Activity::Idle),
        ];
        let records = [
            record("fresh", Origin::Terminal, NOW),
            record("done", Origin::Terminal, NOW),
        ];
        let scene = scene(
            &sessions,
            &records,
            |_| false,
            &[],
            &[
                gathering(
                    sitter(Some("lead"), None),
                    vec![
                        sitter(Some("fresh"), Some("Read it")),
                        Sitter {
                            done: true,
                            ..sitter(None, Some("Try it"))
                        },
                    ],
                    false,
                ),
                gathering(sitter(Some("done"), None), Vec::new(), true),
            ],
            NOW,
        );
        let ids = |seats: &[Seat]| seats.iter().map(|seat| seat.id.clone()).collect::<Vec<_>>();
        let party = &scene.parties[0];
        let head = party.head.as_ref().unwrap();
        assert_eq!(
            (head.agent, head.mood),
            (Some(Agent::Claude), Mood::Calling)
        );
        assert_eq!(ids(&party.guests), [Some("fresh".to_owned()), None]);
        assert_eq!(
            (party.guests[1].agent, party.guests[1].mood),
            (Some(Agent::Codex), Mood::LeaningBack)
        );
        assert_eq!(
            party
                .guests
                .iter()
                .map(|seat| seat.title.as_str())
                .collect::<Vec<_>>(),
            ["Read it", "Try it"]
        );
        assert_eq!((scene.parties.len(), scene.over.len()), (1, 1));
        assert_eq!(ids(&scene.lounge), [Some("other".to_owned())]);
        assert_eq!(ids(&scene.bar), [Some("done".to_owned())]);
    }

    #[test]
    fn recent_sessions_wait_at_the_bar_and_older_ones_sleep() {
        let records = [
            record("fresh", Origin::Terminal, NOW - 1_000),
            record("old", Origin::Terminal, NOW - AWAKE_MS - 1),
            record("job", Origin::Headless, NOW),
            record("gone", Origin::Terminal, NOW - BAR_MS - 1),
        ];
        let scene = scene(&[], &records, |_| false, &[], &[], NOW);
        assert_eq!(
            scene.bar.iter().map(|seat| seat.mood).collect::<Vec<_>>(),
            [Mood::Sipping, Mood::Dozing]
        );
    }

    #[test]
    fn what_a_session_is_doing_sets_its_pose() {
        assert_eq!(
            Mood::of(Activity::Working, Some("Editing a.rs")),
            Mood::Scribbling
        );
        assert_eq!(
            Mood::of(Activity::Working, Some("Running npm test")),
            Mood::Typing
        );
        assert_eq!(Mood::of(Activity::Working, None), Mood::Thinking);
        assert_eq!(Mood::of(Activity::NeedsYou, None), Mood::Calling);
    }
}
