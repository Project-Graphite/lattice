use crate::mailbox::Mailbox;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::thread;
use std::time::Duration;
use windows_sys::Win32::Foundation::{INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE, FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows_sys::Win32::System::Threading::{INFINITE, WaitForSingleObject};

const SETTLE: Duration = Duration::from_millis(300);

pub fn folder(folder: &Path) -> Mailbox<()> {
    let changes = Mailbox::new();
    let outbox = changes.clone();
    let wide = folder
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    let watching = thread::Builder::new()
        .name("mods".to_owned())
        .spawn(move || unsafe {
            let handle = FindFirstChangeNotificationW(
                wide.as_ptr(),
                1,
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_DIR_NAME
                    | FILE_NOTIFY_CHANGE_LAST_WRITE
                    | FILE_NOTIFY_CHANGE_SIZE,
            );
            if handle == INVALID_HANDLE_VALUE {
                return;
            }
            while WaitForSingleObject(handle, INFINITE) == WAIT_OBJECT_0 {
                thread::sleep(SETTLE);
                if FindNextChangeNotification(handle) == 0 {
                    break;
                }
                outbox.replace(());
            }
        });
    if let Err(error) = watching {
        eprintln!("The mods folder is not watched: {error}");
    }
    changes
}
