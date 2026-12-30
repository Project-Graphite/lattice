use crate::mailbox::Mailbox;
use crate::system::wide;
use gpui_kit::{
    App, Application, Bounds, CursorStyle, DisplayId, Pixels, PlatformDisplay, Point, Window, point,
};
use std::cell::RefCell;
use std::io;
use std::path::Path;
use std::rc::Rc;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM,
    LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    ClientToScreen, MONITOR_DEFAULTTONEAREST, MonitorFromPoint,
};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetCurrentThreadId, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE,
};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetCapture;
use windows_sys::Win32::UI::Shell::{
    QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, EVENT_SYSTEM_FOREGROUND, EnumWindows, GA_ROOT, GWL_STYLE, GetAncestor,
    GetClientRect, GetCursorPos, GetPropW, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, HC_ACTION, HTCLIENT, IDC_CROSS, IDC_SIZEALL, IMAGE_CURSOR, IsIconic,
    LR_DEFAULTSIZE, LR_SHARED, LoadImageW, MSG, PM_REMOVE, PostMessageW, SW_HIDE, SW_RESTORE,
    SW_SHOW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW,
    SetForegroundWindow, SetPropW, SetWindowLongPtrW, SetWindowPos, SetWindowsHookExW, ShowWindow,
    WH_GETMESSAGE, WINEVENT_OUTOFCONTEXT, WM_DPICHANGED, WM_NCHITTEST, WM_SETCURSOR, WM_USER,
    WS_CAPTION, WS_POPUP, WindowFromPoint,
};
use windows_sys::core::{BOOL, PCWSTR};
use wry::raw_window_handle::{HasWindowHandle, RawWindowHandle};

type Search = (Vec<u16>, Option<Frame>);

pub const ZOOMS_LIVE: bool = true;
pub const GRAB: CursorStyle = CursorStyle::Crosshair;
pub const GRABBING: CursorStyle = GRAB;
const CURSOR_CHANGED: u32 = WM_USER + 1;

pub fn application() -> Application {
    gpui_kit::application()
}

pub fn prepare(_: u32) {
    unsafe {
        SetWindowsHookExW(
            WH_GETMESSAGE,
            Some(cursor_changed),
            std::ptr::null_mut(),
            GetCurrentThreadId(),
        )
    };
}

fn cursor(name: PCWSTR) -> LPARAM {
    let flags = LR_DEFAULTSIZE | LR_SHARED;
    unsafe { LoadImageW(std::ptr::null_mut(), name, IMAGE_CURSOR, 0, 0, flags) as LPARAM }
}

unsafe extern "system" fn cursor_changed(code: i32, taken: WPARAM, sent: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 && taken as u32 & PM_REMOVE != 0 {
            let message = &mut *(sent as *mut MSG);
            if message.message == CURSOR_CHANGED {
                if message.lParam == cursor(IDC_CROSS) {
                    message.lParam = cursor(IDC_SIZEALL);
                }
                show_cursor();
            }
        }
        CallNextHookEx(std::ptr::null_mut(), code, taken, sent)
    }
}

fn show_cursor() {
    unsafe {
        let holds = GetCapture();
        let mut at = POINT::default();
        GetCursorPos(&mut at);
        let under = if holds.is_null() {
            WindowFromPoint(at)
        } else {
            holds
        };
        if GetWindowThreadProcessId(under, std::ptr::null_mut()) != GetCurrentThreadId() {
            return;
        }
        let part = if holds.is_null() {
            let at = (at.y as u16 as u32) << 16 | at.x as u16 as u32;
            SendMessageW(under, WM_NCHITTEST, 0, at as LPARAM)
        } else {
            HTCLIENT as LRESULT
        };
        PostMessageW(under, WM_SETCURSOR, under as WPARAM, part);
    }
}

pub fn only_one(_: &Path, background: bool) -> Option<HANDLE> {
    let name = wide(&format!("Local\\{}", mark()));
    unsafe {
        let held = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return Some(held);
        }
        if !background && let Some(frame) = Frame::marked() {
            frame.bring_forward();
        }
        None
    }
}

pub fn is_open() -> bool {
    let name = wide(&format!("Local\\{}", mark()));
    unsafe {
        let held = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr());
        if held.is_null() {
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        CloseHandle(held);
    }
    true
}

pub fn give_up(held: HANDLE) -> io::Result<()> {
    if unsafe { CloseHandle(held) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn mark() -> String {
    format!(
        "Project-Graphite.Lattice{}",
        std::env::var("LATTICE_DATA")
            .unwrap_or_default()
            .replace('\\', "/")
    )
}

unsafe extern "system" fn find_marked(window: HWND, search: LPARAM) -> BOOL {
    let search = unsafe { &mut *(search as *mut Search) };
    if unsafe { GetPropW(window, search.0.as_ptr()) }.is_null() {
        return 1;
    }
    search.1 = Some(Frame(window as isize));
    0
}

#[derive(Clone, Copy)]
pub struct Frame(isize);

impl Frame {
    pub fn of(window: &Window) -> Option<Self> {
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(Self(handle.hwnd.get())),
            _ => None,
        }
    }

    pub fn zoom_of(window: &Window) -> f32 {
        Self::of(window).map_or(1., |frame| window.scale_factor() / frame.scale(100))
    }

    pub fn corner_of(window: &Window) -> Point<f32> {
        let scale = window.scale_factor();
        Self::of(window).map_or_else(
            || window.bounds().origin.map(|at| f32::from(at) * scale),
            Self::corner,
        )
    }

    fn corner(self) -> Point<f32> {
        let mut corner = POINT::default();
        unsafe { ClientToScreen(self.0 as HWND, &mut corner) };
        point(corner.x as f32, corner.y as f32)
    }

    pub fn is_on_top_at(self, spot: Point<f32>) -> bool {
        unsafe { GetAncestor(WindowFromPoint(dot(spot)), GA_ROOT) as isize == self.0 }
    }

    pub fn mark(self) {
        unsafe { SetPropW(self.0 as HWND, wide(&mark()).as_ptr(), 1 as HANDLE) };
    }

    fn marked() -> Option<Self> {
        let mut search: Search = (wide(&mark()), None);
        unsafe { EnumWindows(Some(find_marked), &raw mut search as LPARAM) };
        search.1
    }

    pub fn bring_forward(self) {
        let window = self.0 as HWND;
        unsafe {
            ShowWindow(
                window,
                if IsIconic(window) != 0 {
                    SW_RESTORE
                } else {
                    SW_SHOW
                },
            );
            SetForegroundWindow(window);
        }
    }

    pub fn hide(self) {
        unsafe { ShowWindow(self.0 as HWND, SW_HIDE) };
    }

    fn dots(self, percent: u32) -> u32 {
        unsafe { GetDpiForWindow(self.0 as HWND) * percent / 100 }
    }

    pub fn is_zoomed(self, window: &Window, percent: u32) -> bool {
        window.scale_factor() == self.scale(percent)
    }

    fn scale(self, percent: u32) -> f32 {
        self.dots(percent) as f32 / 96.
    }

    pub fn zoom(self, percent: u32) {
        let window = self.0 as HWND;
        let dpi = self.dots(percent) as usize;
        unsafe {
            let mut outer = RECT::default();
            GetWindowRect(window, &mut outer);
            SendMessageW(
                window,
                WM_DPICHANGED,
                dpi | dpi << 16,
                &raw const outer as isize,
            );
        }
    }

    pub fn strip_title(self) {
        let window = self.0 as HWND;
        unsafe {
            let style = GetWindowLongPtrW(window, GWL_STYLE) & !(WS_CAPTION as isize);
            SetWindowLongPtrW(window, GWL_STYLE, style | WS_POPUP as isize);
            SetWindowPos(
                window,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            );
        }
    }

    pub fn place(self, bounds: Bounds<Pixels>, scale: f32) {
        let window = self.0 as HWND;
        let at = |length: Pixels| (f32::from(length) * scale).round() as i32;
        unsafe {
            let (mut outer, mut inner) = (RECT::default(), RECT::default());
            let mut corner = POINT::default();
            GetWindowRect(window, &mut outer);
            GetClientRect(window, &mut inner);
            ClientToScreen(window, &mut corner);
            SetWindowPos(
                window,
                std::ptr::null_mut(),
                at(bounds.origin.x) - (corner.x - outer.left),
                at(bounds.origin.y) - (corner.y - outer.top),
                at(bounds.size.width) + (outer.right - outer.left) - inner.right,
                at(bounds.size.height) + (outer.bottom - outer.top) - inner.bottom,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
        };
    }
}

fn dot(spot: Point<f32>) -> POINT {
    POINT {
        x: spot.x.round() as i32,
        y: spot.y.round() as i32,
    }
}

pub fn monitor_at(
    spot: Point<f32>,
    _: &Window,
    cx: &App,
) -> Option<(Rc<dyn PlatformDisplay>, Bounds<Pixels>, f32)> {
    let (mut dpi, mut same) = (0, 0);
    let monitor = unsafe {
        let monitor = MonitorFromPoint(dot(spot), MONITOR_DEFAULTTONEAREST);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
        monitor
    };
    let display = cx.find_display(DisplayId::new(monitor as u64))?;
    let room = display.visible_bounds();
    Some((display, room, dpi as f32 / 96.))
}

pub fn screen_is_taken() -> bool {
    let mut state = 0;
    unsafe { SHQueryUserNotificationState(&mut state) };
    matches!(
        state,
        QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE
    )
}

thread_local! {
    static FRONT: RefCell<Option<Mailbox<()>>> = const { RefCell::new(None) };
}

unsafe extern "system" fn front_changed(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    FRONT.with_borrow(|front| {
        if let Some(front) = front {
            front.replace(());
        }
    });
}

pub fn follow_front() -> Mailbox<()> {
    let changes = Mailbox::new();
    FRONT.set(Some(changes.clone()));
    unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            std::ptr::null_mut(),
            Some(front_changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, PeekMessageW,
    };

    #[test]
    fn a_changed_cursor_shows_at_once_while_the_mouse_is_held() {
        let null = std::ptr::null_mut();
        let class = wide("STATIC");
        prepare(100);
        unsafe {
            let window = CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                WS_POPUP,
                0,
                0,
                9,
                9,
                null,
                null,
                null,
                null,
            );
            SetCapture(window);
            PostMessageW(window, CURSOR_CHANGED, 0, cursor(IDC_CROSS));
            let mut seen = Vec::new();
            let mut message = MSG::default();
            while PeekMessageW(&mut message, window, 0, 0, PM_REMOVE) != 0 {
                if [CURSOR_CHANGED, WM_SETCURSOR].contains(&message.message) {
                    seen.push((message.message, message.lParam));
                }
            }
            ReleaseCapture();
            DestroyWindow(window);
            assert_eq!(
                seen,
                [
                    (CURSOR_CHANGED, cursor(IDC_SIZEALL)),
                    (WM_SETCURSOR, HTCLIENT as LPARAM),
                ]
            );
        }
    }
}
