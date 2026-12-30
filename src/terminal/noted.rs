use crate::agents::Agent;
use crate::settings::Begun;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reached {
    pub address: String,
    pub key: String,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabNote {
    pub agent: Option<Agent>,
    pub session: Option<String>,
    pub folder: Option<PathBuf>,
    pub account: Option<PathBuf>,
    pub name: Option<String>,
    pub reading: bool,
    pub draft: String,
    pub since_ms: u64,
    pub bridge: Option<Reached>,
    pub tools: Option<Reached>,
    pub playwright: Option<String>,
    pub tells: Option<PathBuf>,
    pub is_alone: bool,
    pub number: Option<u64>,
    pub opener: Option<String>,
    pub begun: Option<Begun>,
}
