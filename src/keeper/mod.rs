mod by_hand;
mod client;
mod outside;
mod pipe;
mod proof;
mod serve;
mod start;
mod terminal;
#[cfg(test)]
pub mod tests;
mod wire;

pub use client::{Keeper, Line, News, pids};
pub use proof::{Held, Program};
pub use start::{HELPER, KEEPER};
#[cfg(test)]
pub use wire::MOST_NOTED;
pub use wire::{Listed, Look, Size, Start};

use crate::{TITLE, system};
use outside::{Outside, Windows};
use start::Place;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

pub const COUNT: &str = "--keepers";
pub const STOP: &str = "--stop-keepers";

pub fn look(stops: bool) -> io::Result<i32> {
    let data = std::env::var_os("LATTICE_DATA").map(PathBuf::from);
    let data = data.or_else(|| system::data(TITLE));
    let keeper = Keeper::looking(&data.ok_or(io::ErrorKind::NotFound)?);
    if stops {
        return keeper.stop_all().map(|()| 0);
    }
    Ok(keeper.count() as i32)
}

pub fn run(args: &[OsString]) -> io::Result<()> {
    let [form, data, ..] = args else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let data = Path::new(data);
    if form == HELPER {
        return Place::new(data).start(KEEPER);
    }
    let windows = Windows {
        data: data.to_owned(),
    };
    let is_test_copy = std::env::var_os("LATTICE_DATA").is_some();
    let outside = (!is_test_copy).then_some(&windows as &dyn Outside);
    serve::run(&Place::new(data), serve::ALONE_FOR, outside)
}
