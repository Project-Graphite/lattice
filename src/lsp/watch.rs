use crate::mailbox::Mailbox;
use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ACTION_ADDED, FILE_ACTION_REMOVED, FILE_ACTION_RENAMED_NEW_NAME,
    FILE_ACTION_RENAMED_OLD_NAME, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY,
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, ReadDirectoryChangesW,
};
use windows_sys::Win32::System::IO::CancelIoEx;

const SKIPPED: [&str; 3] = [".git", "node_modules", "target"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Created,
    Changed,
    Deleted,
}

pub struct Watch {
    pub changes: Mailbox<(PathBuf, What)>,
    folder: Arc<File>,
    stopped: Arc<AtomicBool>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
        unsafe { CancelIoEx(self.folder.as_raw_handle(), std::ptr::null()) };
    }
}

pub fn folder(root: &Path) -> std::io::Result<Watch> {
    let folder = Arc::new(
        File::options()
            .access_mode(FILE_LIST_DIRECTORY)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(root)?,
    );
    let changes = Mailbox::new();
    let stopped = Arc::new(AtomicBool::new(false));
    let (handle, outbox, stop, root) = (
        folder.clone(),
        changes.clone(),
        stopped.clone(),
        root.to_owned(),
    );
    thread::Builder::new()
        .name("language-watch".to_owned())
        .spawn(move || {
            let mut buffer = vec![0u32; 16 * 1024];
            while !stop.load(Ordering::SeqCst) {
                let mut length = 0;
                let read = unsafe {
                    ReadDirectoryChangesW(
                        handle.as_raw_handle(),
                        buffer.as_mut_ptr().cast(),
                        size_of_val(buffer.as_slice()) as u32,
                        1,
                        FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE,
                        &mut length,
                        std::ptr::null_mut(),
                        None,
                    )
                };
                if read == 0 {
                    break;
                }
                for (name, action) in entries(&buffer, length as usize / 4) {
                    let name = PathBuf::from(name);
                    if name
                        .components()
                        .any(|part| SKIPPED.iter().any(|skipped| part.as_os_str() == *skipped))
                    {
                        continue;
                    }
                    let what = match action {
                        FILE_ACTION_ADDED | FILE_ACTION_RENAMED_NEW_NAME => What::Created,
                        FILE_ACTION_REMOVED | FILE_ACTION_RENAMED_OLD_NAME => What::Deleted,
                        _ => What::Changed,
                    };
                    outbox.send((root.join(name), what));
                }
            }
        })?;
    Ok(Watch {
        changes,
        folder,
        stopped,
    })
}

fn entries(buffer: &[u32], length: usize) -> Vec<(String, u32)> {
    let mut found = Vec::new();
    let mut at = 0;
    while at + 3 <= length {
        let (next, action, bytes) = (buffer[at], buffer[at + 1], buffer[at + 2] as usize);
        let name = buffer[at + 3..]
            .iter()
            .flat_map(|word| [*word as u16, (*word >> 16) as u16])
            .take(bytes / 2)
            .collect::<Vec<_>>();
        found.push((String::from_utf16_lossy(&name), action));
        if next == 0 {
            break;
        }
        at += next as usize / 4;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};
    use std::time::{Duration, Instant};

    #[test]
    fn a_file_written_in_the_folder_is_named() {
        let root = std::env::temp_dir().join(format!("lattice-watched-{}", std::process::id()));
        std::fs::create_dir_all(root.join("target")).unwrap();
        let watch = folder(&root).unwrap();
        thread::sleep(Duration::from_millis(100));
        std::fs::write(root.join("target").join("skipped"), "a").unwrap();
        std::fs::write(root.join("made.rs"), "a").unwrap();
        let changes = watch.changes.clone();
        let mut receiving = pin!(changes.receive());
        let mut cx = Context::from_waker(Waker::noop());
        let started = Instant::now();
        let seen = loop {
            if let Poll::Ready(seen) = receiving.as_mut().poll(&mut cx) {
                break seen;
            }
            assert!(started.elapsed() < Duration::from_secs(10));
            thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(seen[0], (root.join("made.rs"), What::Created));
        drop(watch);
        std::fs::remove_dir_all(root).unwrap();
    }
}
