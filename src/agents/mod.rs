pub mod accounts;
pub mod antigravity;
pub mod back;
pub mod background;
mod claude;
pub mod codex;
pub mod conversation;
pub mod deleting;
pub mod documents;
pub mod edits;
pub mod helpers;
mod index;
pub mod launch;
pub mod limits;
pub mod options;
pub mod prompts;
pub mod proposal;
pub mod review;
pub mod said;
pub mod saved;
pub mod send_now;
pub mod steps;
pub mod terminal_state;
pub mod text;
pub mod transcript;
pub mod words;
pub mod work;

pub use index::{FOLDERS_KEPT, Index, Indexer, Usage, UsageRow};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Tally {
    pub tokens: Option<u64>,
    pub window: Option<u64>,
    pub lines: Option<(u64, u64)>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub cost: Option<f64>,
    pub pull_request: Option<(u64, String)>,
    pub effort: Option<String>,
    pub mode: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub set_ms: Option<u64>,
    #[serde(default)]
    pub own_title: Option<String>,
    pub started_ms: Option<u64>,
    #[serde(default)]
    pub started_by: Option<String>,
}

use crate::wsl;
use beacon_core::Provider;
use gpui_kit::assets::IconName;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Agent {
    Claude,
    Codex,
    Antigravity,
}

impl Agent {
    pub const ALL: [Self; 3] = [Self::Claude, Self::Codex, Self::Antigravity];

    pub fn key(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|agent| agent.key() == key)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Antigravity => "Antigravity",
        }
    }

    pub fn unnamed(self) -> String {
        format!("New {} session", self.name())
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::Claude => IconName::Asterisk,
            Self::Codex => IconName::Hexagon,
            Self::Antigravity => IconName::Orbit,
        }
    }

    pub fn from_provider(provider: Provider) -> Option<Self> {
        match provider {
            Provider::Claude => Some(Self::Claude),
            Provider::Codex => Some(Self::Codex),
            Provider::Antigravity => Some(Self::Antigravity),
            Provider::Copilot | Provider::External => None,
        }
    }
}

fn read_only(database: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(wsl::readable(database), OpenFlags::SQLITE_OPEN_READ_ONLY)
}

#[derive(Clone, Default)]
pub struct Left(Arc<AtomicU8>);

impl Left {
    pub fn set(&self, out: impl Fn(Agent) -> bool) -> bool {
        let next = Agent::ALL
            .into_iter()
            .filter(|&agent| out(agent))
            .fold(0, |mask, agent| mask | 1 << agent as u8);
        self.0.swap(next, Ordering::Relaxed) != next
    }

    pub fn out(&self, agent: Agent) -> bool {
        self.0.load(Ordering::Relaxed) & (1 << agent as u8) != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Terminal,
    Editor,
    App,
    Headless,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionRecord {
    pub id: String,
    pub agent: Agent,
    pub title: String,
    pub cwd: Option<PathBuf>,
    pub branch: Option<String>,
    pub model: Option<String>,
    pub updated_ms: u64,
    pub origin: Origin,
    pub archived: bool,
    pub transcript: PathBuf,
    pub tally: Tally,
}
