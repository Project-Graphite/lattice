#[cfg(test)]
pub use pretend::{clear, read, write};
#[cfg(not(test))]
pub use windows::{clear, read, write};

#[cfg(test)]
mod pretend {
    use std::cell::RefCell;
    use std::path::PathBuf;

    thread_local! {
        static HELD: RefCell<Option<(Vec<PathBuf>, bool)>> = const { RefCell::new(None) };
    }

    pub fn write(paths: &[PathBuf], cut: bool) -> Result<(), String> {
        HELD.set(Some((paths.to_vec(), cut)));
        Ok(())
    }

    pub fn read() -> Option<(Vec<PathBuf>, bool)> {
        HELD.with_borrow(Clone::clone)
    }

    pub fn clear() {
        HELD.set(None);
    }
}

#[cfg_attr(test, allow(dead_code))]
mod windows {
    use crate::files::disk::wide;
    use std::ffi::OsString;
    use std::io;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
        SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };
    use windows_sys::Win32::System::Ole::{CF_HDROP, DROPEFFECT_COPY, DROPEFFECT_MOVE};
    use windows_sys::Win32::UI::Shell::{DROPFILES, DragQueryFileW};
    use windows_sys::w;

    struct Open;

    impl Open {
        fn new() -> io::Result<Self> {
            if unsafe { OpenClipboard(std::ptr::null_mut()) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self)
        }
    }

    impl Drop for Open {
        fn drop(&mut self) {
            unsafe { CloseClipboard() };
        }
    }

    fn put(format: u32, bytes: &[u8]) -> io::Result<()> {
        unsafe {
            let held = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
            let place = GlobalLock(held);
            if place.is_null() {
                return Err(io::Error::last_os_error());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), place.cast(), bytes.len());
            GlobalUnlock(held);
            if SetClipboardData(format, held).is_null() {
                let error = io::Error::last_os_error();
                GlobalFree(held);
                return Err(error);
            }
        }
        Ok(())
    }

    fn effect_format() -> u32 {
        unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) }
    }

    pub fn write(paths: &[PathBuf], cut: bool) -> Result<(), String> {
        let mut list = [size_of::<DROPFILES>() as u32, 0, 0, 0, 1]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>();
        list.extend(
            paths
                .iter()
                .flat_map(|path| wide(path))
                .chain([0])
                .flat_map(u16::to_le_bytes),
        );
        let effect = if cut {
            DROPEFFECT_MOVE
        } else {
            DROPEFFECT_COPY
        };
        (|| {
            let _open = Open::new()?;
            if unsafe { EmptyClipboard() } == 0 {
                return Err(io::Error::last_os_error());
            }
            put(u32::from(CF_HDROP), &list)?;
            put(effect_format(), &effect.to_le_bytes())
        })()
        .map_err(|error| format!("The clipboard could not be written: {error}"))
    }

    pub fn clear() {
        if let Ok(_open) = Open::new() {
            unsafe { EmptyClipboard() };
        }
    }

    pub fn read() -> Option<(Vec<PathBuf>, bool)> {
        let _open = Open::new().ok()?;
        let list = unsafe { GetClipboardData(u32::from(CF_HDROP)) };
        if list.is_null() {
            return None;
        }
        let count = unsafe { DragQueryFileW(list, u32::MAX, std::ptr::null_mut(), 0) };
        let paths = (0..count)
            .map(|at| {
                let length = unsafe { DragQueryFileW(list, at, std::ptr::null_mut(), 0) };
                let mut name = vec![0; length as usize + 1];
                unsafe { DragQueryFileW(list, at, name.as_mut_ptr(), length + 1) };
                PathBuf::from(OsString::from_wide(&name[..length as usize]))
            })
            .collect();
        let effect = unsafe { GetClipboardData(effect_format()) };
        let cut = !effect.is_null()
            && unsafe {
                let place = GlobalLock(effect);
                let cut = !place.is_null() && *place.cast::<u32>() & DROPEFFECT_MOVE != 0;
                GlobalUnlock(effect);
                cut
            };
        Some((paths, cut))
    }
}
