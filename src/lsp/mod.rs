pub mod client;
pub mod process;
pub mod servers;
pub mod text;
pub mod watch;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub format_on_save: bool,
    pub inlay_hints: bool,
    pub trusted: BTreeMap<PathBuf, bool>,
    pub servers: BTreeMap<String, Own>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Own {
    pub command: Vec<String>,
    pub extensions: Vec<String>,
}
