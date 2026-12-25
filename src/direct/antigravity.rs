use super::rpc::{Out, Protocol};
use super::{Command, Status};
use serde_json::Value;

pub struct Antigravity;

impl Antigravity {
    pub fn new(_: String, _: String, _: Status) -> Self {
        Self
    }
}

impl Protocol for Antigravity {
    const MARKED: bool = false;
    fn begin(&mut self, _: &mut Out) {}
    fn hear(&mut self, _: Value, _: &mut Out) {}
    fn obey(&mut self, _: Command, _: &mut Out) {}
}
