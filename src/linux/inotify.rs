use crate::files;
use std::collections::HashMap;
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const EVENTS: u32 = libc::IN_ATTRIB
    | libc::IN_CREATE
    | libc::IN_DELETE
    | libc::IN_MODIFY
    | libc::IN_MOVED_FROM
    | libc::IN_MOVED_TO
    | libc::IN_ONLYDIR
    | libc::IN_DONT_FOLLOW;
const HEADER: usize = size_of::<libc::inotify_event>();

pub struct Stop(Arc<OwnedFd>);

impl Drop for Stop {
    fn drop(&mut self) {
        unsafe { libc::eventfd_write(self.0.as_raw_fd(), 1) };
    }
}

pub struct Tree {
    events: File,
    stop: Arc<OwnedFd>,
    folders: HashMap<i32, PathBuf>,
    skipped: fn(&Path) -> bool,
    full: bool,
}

fn owned(descriptor: i32) -> io::Result<OwnedFd> {
    if descriptor < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedFd::from_raw_fd(descriptor) })
}

impl Tree {
    pub fn new(root: &Path, skipped: fn(&Path) -> bool) -> io::Result<(Self, Stop)> {
        fs::read_dir(root)?;
        let events = owned(unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) })?;
        let stop = Arc::new(owned(unsafe { libc::eventfd(0, libc::EFD_CLOEXEC) })?);
        let mut tree = Self {
            events: events.into(),
            stop: stop.clone(),
            folders: HashMap::new(),
            skipped,
            full: false,
        };
        tree.add(root, &mut Vec::new());
        Ok((tree, Stop(stop)))
    }

    fn add(&mut self, folder: &Path, inside: &mut Vec<(PathBuf, u32)>) {
        let Ok(name) = CString::new(folder.as_os_str().as_bytes()) else {
            return;
        };
        let watched =
            unsafe { libc::inotify_add_watch(self.events.as_raw_fd(), name.as_ptr(), EVENTS) };
        if watched < 0 {
            if !self.full && io::Error::last_os_error().raw_os_error() == Some(libc::ENOSPC) {
                self.full = true;
                eprintln!(
                    "{} has more folders than fs.inotify.max_user_watches allows, so some changes are not seen",
                    folder.display()
                );
            }
            return;
        }
        self.folders.insert(watched, folder.to_owned());
        for entry in files::entries(folder) {
            let path = entry.path();
            inside.push((path.clone(), libc::IN_CREATE));
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) && !(self.skipped)(&path) {
                self.add(&path, inside);
            }
        }
    }

    pub fn wait(&self, milliseconds: i32) -> Option<bool> {
        let mut waits = [self.stop.as_raw_fd(), self.events.as_raw_fd()].map(|fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        });
        loop {
            let ready = unsafe { libc::poll(waits.as_mut_ptr(), 2, milliseconds) };
            if ready >= 0 {
                return (waits[0].revents == 0).then_some(waits[1].revents != 0);
            }
            if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                return None;
            }
        }
    }

    pub fn read(&mut self) -> Vec<(PathBuf, u32)> {
        let mut found = Vec::new();
        let mut buffer = vec![0u8; 64 * 1024];
        while let Ok(length @ 1..) = self.events.read(&mut buffer) {
            let mut at = 0;
            while at + HEADER <= length {
                let event = unsafe {
                    buffer
                        .as_ptr()
                        .add(at)
                        .cast::<libc::inotify_event>()
                        .read_unaligned()
                };
                let name = &buffer[at + HEADER..at + HEADER + event.len as usize];
                at += HEADER + event.len as usize;
                self.note(event.wd, event.mask, name, &mut found);
            }
        }
        found
    }

    fn note(&mut self, watch: i32, mask: u32, name: &[u8], found: &mut Vec<(PathBuf, u32)>) {
        if mask & libc::IN_IGNORED != 0 {
            self.folders.remove(&watch);
            return;
        }
        let Some(folder) = self.folders.get(&watch) else {
            return;
        };
        let end = name
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(name.len());
        let path = folder.join(std::ffi::OsStr::from_bytes(&name[..end]));
        found.push((path.clone(), mask));
        if mask & libc::IN_ISDIR == 0 {
            return;
        }
        if mask & libc::IN_MOVED_FROM != 0 {
            let events = self.events.as_raw_fd();
            self.folders.retain(|&watch, folder| {
                let stays = !folder.starts_with(&path);
                if !stays {
                    unsafe { libc::inotify_rm_watch(events, watch) };
                }
                stays
            });
        } else if mask & (libc::IN_CREATE | libc::IN_MOVED_TO) != 0 && !(self.skipped)(&path) {
            self.add(&path, found);
        }
    }
}
