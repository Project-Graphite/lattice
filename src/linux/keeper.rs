use crate::agents::SessionRecord;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Program {
    pub pid: u32,
    pub created: u64,
}

impl Program {
    pub fn of(_: u32) -> Option<Self> {
        None
    }

    pub fn lives(&self) -> bool {
        false
    }
}

pub fn pids() -> BTreeSet<u32> {
    BTreeSet::new()
}

#[derive(Clone)]
pub enum Keeper {}

impl Keeper {
    pub fn here(_: &Path) -> Option<Self> {
        None
    }

    pub fn goodbye(&self, _: bool) {
        match *self {}
    }

    pub fn runs(&self, _: &SessionRecord, _: &Path) -> io::Result<bool> {
        match *self {}
    }

    pub fn outlives(&self) -> bool {
        match *self {}
    }

    pub fn end_it(&self) -> io::Result<()> {
        match *self {}
    }
}
