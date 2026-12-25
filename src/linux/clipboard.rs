use crate::mailbox::locked;
use std::path::PathBuf;
use std::sync::Mutex;

static HELD: Mutex<Option<(Vec<PathBuf>, bool)>> = Mutex::new(None);

pub fn write(paths: &[PathBuf], cut: bool) -> Result<(), String> {
    *locked(&HELD) = Some((paths.to_vec(), cut));
    Ok(())
}

pub fn read() -> Option<(Vec<PathBuf>, bool)> {
    locked(&HELD).clone()
}

pub fn clear() {
    *locked(&HELD) = None;
}
