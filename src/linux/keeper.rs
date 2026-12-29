use crate::agents::SessionRecord;
use std::io;
use std::path::Path;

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
