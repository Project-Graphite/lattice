use crate::agents::{Agent, Origin, SessionRecord};
use crate::live::{Activity, LiveSession};
use serde::Deserialize;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

const HELPER_QUIET: Duration = Duration::from_secs(600);
const TAIL: u64 = 65_536;
const BAR_MS: u64 = 86_400_000;
const BAR_KEPT: usize = 6;
const AWAKE_MS: u64 = 3 * 3_600_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Helper {
    pub lead: String,
    pub agent: Agent,
    pub model: Option<String>,
    pub task: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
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
            Activity::Idle => Self::Dozing,
            Activity::Working => match doing.and_then(|doing| doing.split(' ').next()) {
                Some("Editing") => Self::Scribbling,
                Some("Running") => Self::Typing,
                _ => Self::Thinking,
            },
        }
    }

    pub fn busy(self) -> bool {
        matches!(
            self,
            Self::Thinking | Self::Typing | Self::Scribbling | Self::Calling
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Seat {
    pub id: String,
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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub lounge: Vec<Seat>,
    pub bar: Vec<Seat>,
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
    let mut found = fs::read_dir(transcript.with_extension("").join("subagents"))
        .into_iter()
        .flatten()
        .flatten()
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
        id: session.id.clone(),
        agent: session.agent,
        model: session
            .model
            .clone()
            .or_else(|| record.and_then(|record| record.model.clone())),
        title: session.title.clone(),
        doing: session.doing.clone(),
        mood: Mood::of(session.activity, session.doing.as_deref()),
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
        id: record.id.clone(),
        agent: Some(record.agent),
        model: record.model.clone(),
        title: record.title.clone(),
        doing: None,
        mood,
        account: None,
        folder: record.cwd.clone(),
        since_ms: record.updated_ms,
        context_tokens: None,
        helpers: Vec::new(),
    }
}

pub fn scene(
    live: &[LiveSession],
    records: &[SessionRecord],
    archived: impl Fn(&SessionRecord) -> bool,
    helpers: &[Helper],
    now: u64,
) -> Scene {
    Scene {
        lounge: live
            .iter()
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
            NOW,
        );
        assert_eq!(
            scene
                .lounge
                .iter()
                .map(|seat| (seat.id.as_str(), seat.mood, seat.helpers.as_slice()))
                .collect::<Vec<_>>(),
            [
                ("lead", Mood::Thinking, &[helper][..]),
                ("other", Mood::Dozing, &[])
            ]
        );
        assert!(scene.bar.is_empty());
    }

    #[test]
    fn recent_sessions_wait_at_the_bar_and_older_ones_sleep() {
        let records = [
            record("fresh", Origin::Terminal, NOW - 1_000),
            record("old", Origin::Terminal, NOW - AWAKE_MS - 1),
            record("job", Origin::Headless, NOW),
            record("gone", Origin::Terminal, NOW - BAR_MS - 1),
        ];
        let scene = scene(&[], &records, |_| false, &[], NOW);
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
