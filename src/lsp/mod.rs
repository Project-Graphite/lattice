pub mod client;
pub mod prettier;
#[cfg_attr(target_os = "linux", path = "../linux/lsp_process.rs")]
pub mod process;
pub mod servers;
pub mod text;
#[cfg_attr(target_os = "linux", path = "../linux/lsp_watch.rs")]
pub mod watch;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub format_on_save: bool,
    pub organise_on_save: bool,
    pub inlay_hints: bool,
    pub code_lens: bool,
    pub trusted: BTreeMap<PathBuf, bool>,
    pub servers: BTreeMap<String, Own>,
}

impl Config {
    pub fn trusts(&self, folder: &Path) -> Option<bool> {
        folder
            .ancestors()
            .find_map(|at| self.trusted.get(at).copied())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Own {
    pub command: Vec<String>,
    pub extensions: Vec<String>,
}
