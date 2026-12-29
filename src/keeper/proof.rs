use super::client::{ANSWERS_WITHIN, Keeper};
use super::wire::Listed;
use crate::system;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

const ASKS_AGAIN: Duration = Duration::from_millis(50);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Program {
    pub pid: u32,
    pub created: u64,
}

impl Program {
    pub fn of(pid: u32) -> Option<Self> {
        let created = system::created(pid)?;
        Some(Self { pid, created })
    }

    pub fn lives(&self) -> bool {
        system::is_running(self.pid) && Self::of(self.pid).is_none_or(|now| now == *self)
    }
}

pub enum Held {
    Nothing,
    Terminals(Vec<Listed>),
    NoAnswer,
}

impl Keeper {
    pub fn held(&self) -> Held {
        let asked = Instant::now();
        loop {
            match self.list() {
                Ok(listed) if listed.is_empty() => return Held::Nothing,
                Ok(listed) => return Held::Terminals(listed),
                Err(_) if !self.is_there() => return Held::Nothing,
                Err(_) if asked.elapsed() >= ANSWERS_WITHIN => return Held::NoAnswer,
                Err(_) => std::thread::sleep(ASKS_AGAIN),
            }
        }
    }
}
