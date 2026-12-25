use crate::mailbox::Mailbox;
use crate::wsl;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;
use windows_sys::Win32::Foundation::{INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE, FindCloseChangeNotification, FindFirstChangeNotificationW,
    FindNextChangeNotification,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};

const SETTLE: Duration = Duration::from_millis(300);
const SHARE_LOOK: u32 = 2_000;

pub struct Watch {
    pub changes: Mailbox<()>,
    stop: Arc<OwnedHandle>,
    is_blind: Arc<AtomicBool>,
}

impl Watch {
    pub fn has_changed(&self) -> bool {
        !self.changes.empty().is_empty() || self.is_blind.load(Ordering::Relaxed)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        unsafe { SetEvent(self.stop.as_raw_handle()) };
    }
}

pub fn folder(folder: &Path) -> Watch {
    let changes = Mailbox::new();
    let outbox = changes.clone();
    let wide = folder
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    let stop = Arc::new(unsafe {
        OwnedHandle::from_raw_handle(CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()))
    });
    let stopped = stop.clone();
    let folder = folder.to_owned();
    let is_blind = Arc::<AtomicBool>::default();
    let blinded = is_blind.clone();
    let watching = thread::Builder::new()
        .name("watch".to_owned())
        .spawn(move || unsafe {
            let mut seen = wsl::generation(&folder);
            if seen.is_some() {
                while WaitForSingleObject(stopped.as_raw_handle(), SHARE_LOOK) == WAIT_TIMEOUT {
                    let generation = wsl::generation(&folder);
                    if generation != seen {
                        seen = generation;
                        outbox.replace(());
                    }
                }
                return;
            }
            let handle = FindFirstChangeNotificationW(
                wide.as_ptr(),
                1,
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_DIR_NAME
                    | FILE_NOTIFY_CHANGE_LAST_WRITE
                    | FILE_NOTIFY_CHANGE_SIZE,
            );
            if handle == INVALID_HANDLE_VALUE {
                blinded.store(true, Ordering::Relaxed);
                return;
            }
            let waits = [handle, stopped.as_raw_handle()];
            while WaitForMultipleObjects(2, waits.as_ptr(), 0, INFINITE) == WAIT_OBJECT_0 {
                thread::sleep(SETTLE);
                if FindNextChangeNotification(handle) == 0 {
                    break;
                }
                outbox.replace(());
            }
            FindCloseChangeNotification(handle);
        });
    if let Err(error) = watching {
        eprintln!("A folder is not watched: {error}");
    }
    Watch {
        changes,
        stop,
        is_blind,
    }
}
