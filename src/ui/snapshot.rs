use super::usage::summarise;
use super::{Hub, now_ms};
use crate::agents::launch::can_resume;
use crate::agents::{Agent, Origin};
use gpui_kit::App;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::PathBuf;

const SESSIONS: usize = 60;
const FOLDERS: usize = 16;
const MODELS: usize = 8;
const DAYS: i64 = 30;

impl Hub {
    pub fn known_sessions(&self, cx: &App) -> Vec<Value> {
        let running = self.live.sessions.iter().filter(|live| !live.headless);
        let known = self
            .live
            .sessions
            .iter()
            .map(|live| live.id.as_str())
            .collect::<HashSet<_>>();
        let mut past = self
            .index
            .sessions
            .iter()
            .filter(|session| {
                session.origin != Origin::Headless
                    && !session.archived
                    && !self.state.archived.contains(&session.id)
                    && !known.contains(session.id.as_str())
            })
            .collect::<Vec<_>>();
        past.sort_by_key(|session| !self.state.pinned.contains(&session.id));
        running
            .map(|live| {
                let standing = self.standing_of(live, cx);
                json!({
                    "id": live.id,
                    "agent": live.agent.map(Agent::key),
                    "title": live.title,
                    "folder": live.cwd,
                    "branch": live.branch,
                    "model": live.model,
                    "state": live.activity.told_outside(),
                    "standing": {
                        "group": standing.doing.mark().key(),
                        "words": standing.doing.words().text(),
                        "short": standing.doing.short(),
                        "since": standing.since_ms,
                    },
                    "doing": live.doing.as_ref().map(|doing| doing.chars().take(240).collect::<String>()),
                    "at": live.since_ms,
                    "terminal": self.runs_here(&live.id, cx),
                })
            })
            .chain(past.into_iter().map(|session| {
                json!({
                    "id": session.id,
                    "agent": session.agent.key(),
                    "title": session.title,
                    "folder": session.cwd,
                    "branch": session.branch,
                    "model": session.model,
                    "at": session.updated_ms,
                    "pinned": self.state.pinned.contains(&session.id),
                    "resumable": can_resume(session),
                })
            }))
            .take(SESSIONS)
            .collect()
    }

    pub fn snapshot(&self, cx: &App) -> Value {
        let mut folders = Vec::<&PathBuf>::new();
        for folder in self.settings.folders.iter().chain(
            self.index
                .sessions
                .iter()
                .filter(|session| session.origin != Origin::Headless)
                .filter_map(|session| session.cwd.as_ref()),
        ) {
            if folders.len() == FOLDERS {
                break;
            }
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        let usage: &[_] = if self.on("usage") {
            &self.index.usage
        } else {
            &[]
        };
        let used = summarise(usage, self.index.today, DAYS, None);
        let now = now_ms();
        json!({
            "takes": ["text", "say", "interrupt"],
            "sessions": self.known_sessions(cx),
            "folders": folders,
            "agents": self.agents().map(Agent::key).collect::<Vec<_>>(),
            "days": used.bars.iter().map(|(_, tokens)| tokens).collect::<Vec<_>>(),
            "models": used.models.iter().take(MODELS).map(|(agent, model, usage)| json!({
                "agent": agent.key(),
                "name": model,
                "tokens": usage.total(),
            })).collect::<Vec<_>>(),
            "limits": self.limits().iter().map(|limits| json!({
                "name": match &limits.account {
                    Some(account) => format!("{}, {account}", limits.agent.name()),
                    None => limits.agent.name().to_owned(),
                },
                "windows": limits.windows.iter().map(|window| json!({
                    "name": window.label(),
                    "used": window.used_at(now),
                    "resets": window.resets_ms,
                })).chain(limits.spend.iter().map(|spend| json!({
                    "name": "Extra usage",
                    "used": spend.used_percent,
                    "resets": null,
                }))).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        })
    }
}
