use crate::settings::TerminalCursor;
use alacritty_terminal::event::WindowSize;
use alacritty_terminal::grid::Dimensions;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::PathBuf;

pub const LEVEL: u32 = 1;
pub const PROTOCOL: u32 = 1;
pub const MOST_ASKED: usize = 4 << 20;
pub const MOST_NOTED: usize = 64 * 1024;
pub const MOST_AT_ONCE: usize = 32 * 1024;

pub mod ask {
    pub const HELLO: u8 = b'H';
    pub const LIST: u8 = b'L';
    pub const START: u8 = b'B';
    pub const ATTACH: u8 = b'A';
    pub const INPUT: u8 = b'I';
    pub const SIZE: u8 = b'Z';
    pub const LOOK: u8 = b'K';
    pub const NOTE: u8 = b'M';
    pub const CLEAR: u8 = b'C';
    pub const SEEN: u8 = b'S';
    pub const END: u8 = b'E';
    pub const PING: u8 = b'P';
    pub const GOODBYE: u8 = b'G';
    pub const RETURN: u8 = b'R';
    pub const LOAD: u8 = b'F';
    pub const LOADED: u8 = b'J';
}

pub mod tell {
    pub const WELCOME: u8 = b'w';
    pub const LISTED: u8 = b'l';
    pub const STARTED: u8 = b'b';
    pub const REFUSED: u8 = b'r';
    pub const UNKNOWN: u8 = b'u';
    pub const SCREEN: u8 = b's';
    pub const PART: u8 = b't';
    pub const OUTPUT: u8 = b'o';
    pub const SHOWN: u8 = b'y';
    pub const SIZE: u8 = b'z';
    pub const ENDED: u8 = b'e';
    pub const PONG: u8 = b'p';
    pub const DONE: u8 = b'd';
    pub const WITHHELD: u8 = b'h';
}

#[derive(Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u32,
    pub token: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Welcome {
    pub protocol: u32,
    pub level: u32,
    pub pid: u32,
    pub outlives: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Size {
    pub columns: u16,
    pub lines: u16,
    pub cell_width: u16,
    pub cell_height: u16,
}

impl From<WindowSize> for Size {
    fn from(size: WindowSize) -> Self {
        Self {
            columns: size.num_cols,
            lines: size.num_lines,
            cell_width: size.cell_width,
            cell_height: size.cell_height,
        }
    }
}

impl From<Size> for WindowSize {
    fn from(size: Size) -> Self {
        Self {
            num_cols: size.columns,
            num_lines: size.lines,
            cell_width: size.cell_width,
            cell_height: size.cell_height,
        }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        self.lines.into()
    }

    fn columns(&self) -> usize {
        self.columns.into()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Look {
    pub history: usize,
    pub cursor: TerminalCursor,
    pub colors: Vec<(u8, u8, u8)>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Start {
    pub id: String,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    pub size: Size,
    pub look: Look,
    pub note: String,
}

#[derive(Serialize, Deserialize)]
pub struct Attach {
    pub id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Ended {
    pub code: i32,
    pub ran_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Screen {
    pub size: Size,
    pub place: u64,
    pub pid: u32,
    pub ran_ms: u64,
    pub ended: Option<Ended>,
    pub note: String,
    pub length: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Listed {
    pub id: String,
    pub pid: u32,
    pub ended: Option<Ended>,
    pub note: String,
    #[serde(default)]
    pub is_held: bool,
}

#[derive(Serialize, Deserialize)]
pub struct Goodbye {
    pub closes: bool,
}

#[derive(Serialize, Deserialize)]
pub struct Return {
    pub pid: u32,
    pub program: Option<PathBuf>,
    #[serde(default)]
    pub is_needed: bool,
}

pub fn put<T: Serialize>(told: &T) -> io::Result<Vec<u8>> {
    Ok(serde_json::to_vec(told)?)
}

pub fn taken<T: DeserializeOwned>(body: &[u8]) -> io::Result<T> {
    Ok(serde_json::from_slice(body)?)
}
