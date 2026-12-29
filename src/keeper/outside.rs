use super::client::Keeper;
use super::serve::Server;
use super::start::create_apart;
use crate::frame;
use crate::system::{self, wide};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows_sys::Win32::Foundation::{HWND, LPARAM, S_OK, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TDF_CALLBACK_TIMER, TDM_CLICK_BUTTON,
    TDN_CREATED, TDN_TIMER, TaskDialogIndirect,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SendMessageW, SetWindowPos,
};
use windows_sys::core::HRESULT;

const PAUSES_FOR: Duration = Duration::from_secs(10 * 60);
const ICON: usize = 1;
const FIRST: i32 = 101;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Question {
    Closed(usize),
    NotShown(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    Goes,
    Stops,
}

pub trait Outside {
    fn is_ending(&self) -> bool;
    fn is_open(&self) -> bool;
    fn start(&self, program: &Path) -> io::Result<()>;
    fn another_brings_back(&self, level: u32) -> bool;
    fn count(&self) -> usize;
    fn stop_all(&self);
    fn ask(&self, question: Question, is_over: &dyn Fn() -> bool) -> Option<Choice>;
}

impl Question {
    pub fn words(self) -> (&'static str, String, [&'static str; 2]) {
        let still = |count: usize| match count {
            1 => "1 session is still running.".to_owned(),
            count => format!("{count} sessions are still running."),
        };
        match self {
            Self::Closed(count) => (
                "Lattice closed.",
                still(count),
                ["Open Lattice", "Stop sessions"],
            ),
            Self::NotShown(count) => (
                "This Lattice can't show every session.",
                format!(
                    "{} They belong to a newer version or to one that ran as administrator.",
                    still(count)
                ),
                ["Keep running", "Stop sessions"],
            ),
        }
    }
}

impl Server {
    pub fn bring_back(&self, program: &Path, waits: Duration, outside: &dyn Outside) {
        while !self.is_settled() && !outside.is_ending() && outside.another_brings_back(self.level)
        {
            self.settles_within(waits);
        }
        let mut starts = !self.was_just_brought_back();
        loop {
            if outside.is_ending() || outside.is_open() {
                self.settles_within(waits);
            }
            if self.is_settled() || outside.is_ending() {
                return;
            }
            let is_open = outside.is_open();
            if !is_open && std::mem::take(&mut starts) {
                std::fs::write(self.mark(), "").ok();
                if outside.start(program).is_ok() {
                    self.settles_within(waits);
                }
                continue;
            }
            let is_over = || self.is_settled() || outside.is_ending();
            let question = if is_open {
                Question::NotShown
            } else {
                Question::Closed
            };
            match outside.ask(question(outside.count()), &is_over) {
                Some(Choice::Stops) => {
                    outside.stop_all();
                    return self.close();
                }
                Some(Choice::Goes) if !is_open => starts = true,
                _ => {
                    while outside.is_open() && !self.settles_within(waits) {}
                    if self.settles_within(waits) {
                        return;
                    }
                }
            }
        }
    }

    fn mark(&self) -> PathBuf {
        self.data.join("keeper.returned")
    }

    fn was_just_brought_back(&self) -> bool {
        let at = std::fs::metadata(self.mark()).and_then(|mark| mark.modified());
        at.is_ok_and(|at| at.elapsed().is_ok_and(|ago| ago < PAUSES_FOR))
    }
}

pub struct Windows {
    pub data: PathBuf,
}

struct Dialog<'a> {
    is_over: &'a dyn Fn() -> bool,
    has_ended: bool,
}

unsafe extern "system" fn hear(
    window: HWND,
    event: u32,
    _: WPARAM,
    _: LPARAM,
    dialog: isize,
) -> HRESULT {
    let dialog = unsafe { &mut *(dialog as *mut Dialog) };
    match event as i32 {
        TDN_CREATED => unsafe {
            let stays = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
            SetWindowPos(window, HWND_TOPMOST, 0, 0, 0, 0, stays);
        },
        TDN_TIMER if !dialog.has_ended && (dialog.is_over)() => {
            dialog.has_ended = true;
            unsafe { SendMessageW(window, TDM_CLICK_BUTTON as u32, FIRST as WPARAM, 0) };
        }
        _ => {}
    }
    S_OK
}

impl Outside for Windows {
    fn is_ending(&self) -> bool {
        system::is_ending()
    }

    fn is_open(&self) -> bool {
        frame::is_open()
    }

    fn start(&self, program: &Path) -> io::Result<()> {
        create_apart(&format!("\"{}\"", program.display()), 0)
    }

    fn another_brings_back(&self, level: u32) -> bool {
        Keeper::looking(&self.data).holds_above(level)
    }

    fn count(&self) -> usize {
        Keeper::looking(&self.data).count()
    }

    fn stop_all(&self) {
        Keeper::looking(&self.data).goodbye(true);
    }

    fn ask(&self, question: Question, is_over: &dyn Fn() -> bool) -> Option<Choice> {
        let (title, text, words) = question.words();
        let [title, text] = [title, &text].map(wide);
        let words = words.map(wide);
        let buttons = [0, 1].map(|at| TASKDIALOG_BUTTON {
            nButtonID: FIRST + at as i32,
            pszButtonText: words[at].as_ptr(),
        });
        let name = wide(crate::TITLE);
        let mut dialog = Dialog {
            is_over,
            has_ended: false,
        };
        let mut chosen = 0;
        let shown = unsafe {
            let config = TASKDIALOGCONFIG {
                cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
                hInstance: GetModuleHandleW(std::ptr::null()),
                dwFlags: TDF_CALLBACK_TIMER,
                pszWindowTitle: name.as_ptr(),
                Anonymous1: TASKDIALOGCONFIG_0 {
                    pszMainIcon: ICON as *const u16,
                },
                pszMainInstruction: title.as_ptr(),
                pszContent: text.as_ptr(),
                cButtons: buttons.len() as u32,
                pButtons: buttons.as_ptr(),
                nDefaultButton: FIRST,
                pfCallback: Some(hear),
                lpCallbackData: &raw mut dialog as isize,
                ..Default::default()
            };
            let (none, unchecked) = (std::ptr::null_mut(), std::ptr::null_mut());
            TaskDialogIndirect(&config, &mut chosen, none, unchecked)
        };
        match chosen - FIRST {
            _ if shown != S_OK || dialog.has_ended => None,
            0 => Some(Choice::Goes),
            1 => Some(Choice::Stops),
            _ => None,
        }
    }
}
