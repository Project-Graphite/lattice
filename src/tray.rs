use crate::mailbox::{Mailbox, locked};
use crate::system::wide;
use crate::tray_menu::{Chosen, Told};
use std::cell::RefCell;
use std::ptr::null_mut;
use std::sync::{Arc, Mutex};
use std::thread;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, LoadIconW, MF_CHECKED, MF_SEPARATOR, MF_STRING,
    PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP, WM_CLOSE, WM_DESTROY, WM_LBUTTONUP,
    WM_RBUTTONUP, WNDCLASSW, WS_OVERLAPPED,
};
use windows_sys::w;

const PRESSED: u32 = WM_APP + 1;
const TOLD: u32 = WM_APP + 2;

pub struct Tray {
    window: isize,
    told: Arc<Mutex<Told>>,
    pub is_shown: bool,
}

struct Shown {
    chosen: Mailbox<Chosen>,
    told: Arc<Mutex<Told>>,
    taskbar_made: u32,
}

thread_local! {
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
}

impl Tray {
    pub fn show() -> Option<(Self, Mailbox<Chosen>)> {
        let chosen = Mailbox::new();
        let told = Arc::<Mutex<Told>>::default();
        let (outbox, shown) = (chosen.clone(), told.clone());
        let (ready, made) = std::sync::mpsc::channel();
        thread::Builder::new()
            .name("tray".to_owned())
            .spawn(move || run(outbox, shown, &ready))
            .ok()?;
        let (window, is_shown) = made.recv().ok()?;
        let tray = Self {
            window,
            told,
            is_shown,
        };
        Some((tray, chosen))
    }

    #[cfg(test)]
    pub fn made_up() -> Option<(Self, Mailbox<Chosen>)> {
        let tray = Self {
            window: 0,
            told: Arc::default(),
            is_shown: true,
        };
        Some((tray, Mailbox::new()))
    }

    pub fn tell(&self, told: Told) {
        let mut known = locked(&self.told);
        if *known != told {
            *known = told;
            unsafe { PostMessageW(self.window as HWND, TOLD, 0, 0) };
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe { PostMessageW(self.window as HWND, WM_CLOSE, 0, 0) };
    }
}

fn run(
    chosen: Mailbox<Chosen>,
    told: Arc<Mutex<Told>>,
    ready: &std::sync::mpsc::Sender<(isize, bool)>,
) {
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
            told,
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
        let is_shown = Shell_NotifyIconW(NIM_ADD, &icon(window)) != 0;
        if ready.send((window as isize, is_shown)).is_err() {
            DestroyWindow(window);
        }
        let mut message = std::mem::zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
}

fn told() -> Told {
    SHOWN
        .with_borrow(|shown| {
            let shown = shown.as_ref();
            shown.map(|shown| locked(&shown.told).clone())
        })
        .unwrap_or_default()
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
    let room = icon.szTip.len() - 1;
    let tip = told().tip();
    for (to, from) in icon.szTip[..room].iter_mut().zip(tip.encode_utf16()) {
        *to = from;
    }
    icon
}

unsafe fn choose(window: HWND) -> Option<Chosen> {
    let mut known = Vec::new();
    unsafe {
        let menu = CreatePopupMenu();
        for (at, group) in told().choices().into_iter().enumerate() {
            if at > 0 {
                AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            }
            for choice in group {
                known.push(choice.chosen);
                let ticked = if choice.is_on == Some(true) {
                    MF_CHECKED
                } else {
                    0
                };
                let label = wide(&choice.label);
                AppendMenuW(menu, MF_STRING | ticked, known.len(), label.as_ptr());
            }
        }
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
        known.get((picked as usize).checked_sub(1)?).copied()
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
                    WM_RBUTTONUP => {
                        if let Some(chosen) = choose(window) {
                            tell(chosen);
                        }
                    }
                    _ => {}
                }
                0
            }
            TOLD => {
                Shell_NotifyIconW(NIM_MODIFY, &icon(window));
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
