use gpui_kit::{Bounds, Pixels, Window};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Shell::{
    QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowRect, IsIconic, IsWindowVisible, SW_HIDE, SW_RESTORE, SW_SHOW,
    SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW, SetForegroundWindow, SetWindowPos, ShowWindow,
    WM_DPICHANGED,
};
use wry::raw_window_handle::{HasWindowHandle, RawWindowHandle};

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

    pub fn from_raw(window: HWND) -> Option<Self> {
        (!window.is_null()).then_some(Self(window as isize))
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

    pub fn is_out_of_sight(self) -> bool {
        let window = self.0 as HWND;
        unsafe { IsIconic(window) != 0 || IsWindowVisible(window) == 0 }
    }

    pub fn hide(self) {
        unsafe { ShowWindow(self.0 as HWND, SW_HIDE) };
    }

    fn dots(self, percent: u32) -> u32 {
        unsafe { GetDpiForWindow(self.0 as HWND) * percent / 100 }
    }

    pub fn scale(self, percent: u32) -> f32 {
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

pub fn screen_is_taken() -> bool {
    let mut state = 0;
    unsafe { SHQueryUserNotificationState(&mut state) };
    matches!(
        state,
        QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE
    )
}
