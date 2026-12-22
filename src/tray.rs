use crate::mailbox::Mailbox;
use std::cell::RefCell;
use std::ptr::null_mut;
use std::thread;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, LoadIconW, MF_STRING, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP, WM_CLOSE, WM_DESTROY, WM_LBUTTONUP, WM_RBUTTONUP,
    WNDCLASSW, WS_OVERLAPPED,
};
use windows_sys::w;

const PRESSED: u32 = WM_APP + 1;
const OPEN: usize = 1;
const QUIT: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Chosen {
    Open,
    Quit,
}

pub struct Tray {
    window: isize,
}

struct Shown {
    chosen: Mailbox<Chosen>,
    taskbar_made: u32,
}

thread_local! {
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
}

impl Tray {
    pub fn show() -> Option<(Self, Mailbox<Chosen>)> {
        let chosen = Mailbox::new();
        let outbox = chosen.clone();
        let (ready, made) = std::sync::mpsc::channel();
        thread::Builder::new()
            .name("tray".to_owned())
            .spawn(move || run(outbox, &ready))
            .ok()?;
        let window = made.recv().ok()?;
        Some((Self { window }, chosen))
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe { PostMessageW(self.window as HWND, WM_CLOSE, 0, 0) };
    }
}

fn run(chosen: Mailbox<Chosen>, ready: &std::sync::mpsc::Sender<isize>) {
    unsafe {
        let program = GetModuleHandleW(std::ptr::null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(handle),
            hInstance: program,
            lpszClassName: w!("LatticeTray"),
            ..std::mem::zeroed()
        };
        RegisterClassW(&class);
        SHOWN.set(Some(Shown {
            chosen,
            taskbar_made: RegisterWindowMessageW(w!("TaskbarCreated")),
        }));
        let window = CreateWindowExW(
            0,
            class.lpszClassName,
            w!("LatticeTray"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            program,
            std::ptr::null(),
        );
        if window.is_null() {
            return;
        }
        Shell_NotifyIconW(NIM_ADD, &icon(window));
        if ready.send(window as isize).is_err() {
            DestroyWindow(window);
        }
        let mut message = std::mem::zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
}

fn icon(window: HWND) -> NOTIFYICONDATAW {
    let mut icon = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: PRESSED,
        hIcon: unsafe { LoadIconW(GetModuleHandleW(std::ptr::null()), 1 as _) },
        ..unsafe { std::mem::zeroed() }
    };
    for (to, from) in icon.szTip.iter_mut().zip("Lattice".encode_utf16()) {
        *to = from;
    }
    icon
}

unsafe fn choose(window: HWND) -> usize {
    unsafe {
        let menu = CreatePopupMenu();
        AppendMenuW(menu, MF_STRING, OPEN, w!("Open Lattice"));
        AppendMenuW(menu, MF_STRING, QUIT, w!("Quit"));
        let mut at = POINT { x: 0, y: 0 };
        GetCursorPos(&mut at);
        SetForegroundWindow(window);
        let picked = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            at.x,
            at.y,
            0,
            window,
            std::ptr::null(),
        );
        DestroyMenu(menu);
        picked as usize
    }
}

unsafe extern "system" fn handle(
    window: HWND,
    message: u32,
    wide: WPARAM,
    long: LPARAM,
) -> LRESULT {
    let tell = |chosen| {
        SHOWN.with_borrow(|shown| {
            if let Some(shown) = shown {
                shown.chosen.send(chosen);
            }
        });
    };
    unsafe {
        match message {
            PRESSED => {
                match long as u32 {
                    WM_LBUTTONUP => tell(Chosen::Open),
                    WM_RBUTTONUP => match choose(window) {
                        OPEN => tell(Chosen::Open),
                        QUIT => tell(Chosen::Quit),
                        _ => {}
                    },
                    _ => {}
                }
                0
            }
            WM_DESTROY => {
                Shell_NotifyIconW(NIM_DELETE, &icon(window));
                PostQuitMessage(0);
                0
            }
            _ => {
                let taskbar_made = SHOWN.with_borrow(|shown| {
                    shown
                        .as_ref()
                        .is_some_and(|shown| shown.taskbar_made == message)
                });
                if taskbar_made {
                    Shell_NotifyIconW(NIM_ADD, &icon(window));
                }
                DefWindowProcW(window, message, wide, long)
            }
        }
    }
}
