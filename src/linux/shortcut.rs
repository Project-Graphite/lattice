use crate::mailbox::Mailbox;
use std::os::fd::AsRawFd;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{ConnectionExt, GrabMode, ModMask};
use x11rb::rust_connection::RustConnection;

const LOOK: i32 = 1_000;
const SPACE: u32 = 0x20;
const F1: u32 = 0xffbe;

pub struct Shortcut {
    connection: Arc<RustConnection>,
    root: u32,
    stopped: Arc<AtomicBool>,
}

fn locks(modifiers: ModMask) -> [ModMask; 4] {
    [
        modifiers,
        modifiers | ModMask::LOCK,
        modifiers | ModMask::M2,
        modifiers | ModMask::LOCK | ModMask::M2,
    ]
}

impl Shortcut {
    pub fn listen(keys: &str) -> Result<(Self, Mailbox<()>), String> {
        let (modifiers, key) =
            parse(keys).ok_or_else(|| format!("{keys} cannot be a shortcut everywhere"))?;
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            return Err(
                "A Wayland desktop does not let a program take a shortcut everywhere".to_owned(),
            );
        }
        let failed = |error: &dyn std::fmt::Display| format!("The shortcut was not taken: {error}");
        let (connection, screen) = x11rb::connect(None).map_err(|error| failed(&error))?;
        let setup = connection.setup();
        let root = setup.roots[screen].root;
        let first = setup.min_keycode;
        let known = connection
            .get_keyboard_mapping(first, setup.max_keycode - first + 1)
            .map_err(|error| failed(&error))?
            .reply()
            .map_err(|error| failed(&error))?;
        let code = known
            .keysyms
            .chunks(usize::from(known.keysyms_per_keycode).max(1))
            .position(|symbols| symbols.first() == Some(&key))
            .map(|at| first + at as u8)
            .ok_or_else(|| format!("This keyboard has no key for {keys}"))?;
        for modifiers in locks(modifiers) {
            connection
                .grab_key(
                    false,
                    root,
                    modifiers,
                    code,
                    GrabMode::ASYNC,
                    GrabMode::ASYNC,
                )
                .map_err(|error| failed(&error))?
                .check()
                .map_err(|_| "Another program already uses this shortcut".to_owned())?;
        }
        let connection = Arc::new(connection);
        let stopped = Arc::new(AtomicBool::new(false));
        let presses = Mailbox::new();
        let (outbox, heard, stop) = (presses.clone(), connection.clone(), stopped.clone());
        thread::Builder::new()
            .name("shortcut".to_owned())
            .spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    match heard.poll_for_event() {
                        Ok(Some(Event::KeyPress(_))) => outbox.replace(()),
                        Ok(Some(_)) => {}
                        Ok(None) => {
                            let mut wait = libc::pollfd {
                                fd: heard.stream().as_raw_fd(),
                                events: libc::POLLIN,
                                revents: 0,
                            };
                            unsafe { libc::poll(&mut wait, 1, LOOK) };
                        }
                        Err(_) => break,
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        Ok((
            Self {
                connection,
                root,
                stopped,
            },
            presses,
        ))
    }
}

impl Drop for Shortcut {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        let _ = self
            .connection
            .ungrab_key(0u8, self.root, ModMask::ANY)
            .map(|asked| asked.check());
    }
}

pub fn parse(keys: &str) -> Option<(ModMask, u32)> {
    let mut parts = keys.rsplit('-');
    let key = match parts.next()? {
        "space" => SPACE,
        key if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() => {
            u32::from(key.as_bytes()[0].to_ascii_lowercase())
        }
        key => {
            let number = key.strip_prefix('f')?.parse::<u32>().ok()?;
            (1..=24).contains(&number).then(|| F1 + number - 1)?
        }
    };
    let modifiers = parts.try_fold(ModMask::from(0u16), |all, part| {
        Some(
            all | match part {
                "ctrl" => ModMask::CONTROL,
                "alt" => ModMask::M1,
                "shift" => ModMask::SHIFT,
                _ => return None,
            },
        )
    })?;
    (modifiers.contains(ModMask::CONTROL) || modifiers.contains(ModMask::M1))
        .then_some((modifiers, key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_keys_that_do_not_get_in_the_way_of_typing_are_taken() {
        assert_eq!(
            parse("ctrl-alt-space"),
            Some((ModMask::CONTROL | ModMask::M1, SPACE))
        );
        assert_eq!(
            parse("ctrl-shift-l"),
            Some((ModMask::CONTROL | ModMask::SHIFT, 'l' as u32))
        );
        assert_eq!(parse("alt-f12"), Some((ModMask::M1, F1 + 11)));
        for refused in ["l", "shift-l", "ctrl-alt", "win-l", "ctrl-f25", "ctrl-é"] {
            assert_eq!(parse(refused), None, "{refused}");
        }
    }
}
