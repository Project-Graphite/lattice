use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

static HELD: Mutex<Option<(Vec<PathBuf>, bool)>> = Mutex::new(None);

pub fn write(paths: &[PathBuf], cut: bool) -> Result<(), String> {
    *HELD.lock().unwrap_or_else(PoisonError::into_inner) = Some((paths.to_vec(), cut));
    Ok(())
}

pub fn read() -> Option<(Vec<PathBuf>, bool)> {
    HELD.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

pub fn clear() {
    *HELD.lock().unwrap_or_else(PoisonError::into_inner) = None;
}
