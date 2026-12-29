mod client;
mod pipe;
mod proof;
mod serve;
mod start;
mod terminal;
#[cfg(test)]
pub mod tests;
mod wire;

pub use client::{Keeper, Line, News, pid};
pub use proof::{Held, Program};
pub use start::{HELPER, KEEPER};
pub use wire::{Listed, Look, Size, Start};

use start::Place;
use std::ffi::OsString;
use std::io;
use std::path::Path;

pub fn run(args: &[OsString]) -> io::Result<()> {
    let [form, data, ..] = args else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let data = Path::new(data);
    if form == HELPER {
        return Place::new(data).start(KEEPER);
    }
    let is_test_copy = std::env::var_os("LATTICE_DATA").is_some();
    serve::run(data, serve::ALONE_FOR, is_test_copy)
}
