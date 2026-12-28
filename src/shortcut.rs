use crate::mailbox::Mailbox;
use std::ptr::null_mut;
use std::sync::mpsc;
use std::thread;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, VK_F1, VK_SPACE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetMessageW, PostThreadMessageW, WM_HOTKEY, WM_QUIT,
};

pub struct Shortcut {
    thread: u32,
}

impl Shortcut {
    pub fn listen(keys: &str) -> Result<(Self, Mailbox<()>), String> {
        let (modifiers, key) =
            parse(keys).ok_or_else(|| format!("{keys} can't be used as a global shortcut"))?;
        let presses = Mailbox::new();
        let outbox = presses.clone();
        let (ready, answer) = mpsc::channel();
        thread::Builder::new()
            .name("shortcut".to_owned())
            .spawn(move || unsafe {
                let taken = RegisterHotKey(null_mut(), 1, modifiers | MOD_NOREPEAT, key) == 0;
                if ready.send((!taken).then(|| GetCurrentThreadId())).is_err() || taken {
                    return;
                }
                let mut message = std::mem::zeroed();
                while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                    if message.message == WM_HOTKEY {
                        outbox.replace(());
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        match answer.recv() {
            Ok(Some(thread)) => Ok((Self { thread }, presses)),
            _ => Err("Shortcut already in use by another program".to_owned()),
        }
    }
}

impl Drop for Shortcut {
    fn drop(&mut self) {
        unsafe { PostThreadMessageW(self.thread, WM_QUIT, 0, 0) };
    }
}

pub fn parse(keys: &str) -> Option<(u32, u32)> {
    let mut parts = keys.rsplit('-');
    let key = match parts.next()? {
        "space" => VK_SPACE as u32,
        key if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() => {
            key.as_bytes()[0].to_ascii_uppercase() as u32
        }
        key => {
            let number = key.strip_prefix('f')?.parse::<u32>().ok()?;
            (1..=24)
                .contains(&number)
                .then(|| VK_F1 as u32 + number - 1)?
        }
    };
    let modifiers = parts.try_fold(0, |all, part| {
        Some(
            all | match part {
                "ctrl" => MOD_CONTROL,
                "alt" => MOD_ALT,
                "shift" => MOD_SHIFT,
                _ => return None,
            },
        )
    })?;
    (modifiers & (MOD_CONTROL | MOD_ALT) != 0).then_some((modifiers, key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_keys_that_do_not_get_in_the_way_of_typing_are_taken() {
        assert_eq!(
            parse("ctrl-alt-space"),
            Some((MOD_CONTROL | MOD_ALT, VK_SPACE as u32))
        );
        assert_eq!(
            parse("ctrl-shift-l"),
            Some((MOD_CONTROL | MOD_SHIFT, 'L' as u32))
        );
        assert_eq!(parse("alt-f12"), Some((MOD_ALT, VK_F1 as u32 + 11)));
        for refused in ["l", "shift-l", "ctrl-alt", "win-l", "ctrl-f25", "ctrl-é"] {
            assert_eq!(parse(refused), None, "{refused}");
        }
    }
}
