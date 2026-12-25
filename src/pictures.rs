use std::io;
use std::path::Path;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, HBITMAP, HDC, ReleaseDC,
    SelectObject,
};
use windows_sys::Win32::Storage::Xps::PrintWindow;
use windows_sys::Win32::UI::Shell::ExtractIconExW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetClientRect, GetIconInfo, HICON, ICONINFO, PW_RENDERFULLCONTENT,
};

const ICON: i32 = 32;

pub fn header(width: i32, height: i32) -> BITMAPINFOHEADER {
    BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        biHeight: height,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        ..Default::default()
    }
}

fn pixels(screen: HDC, bitmap: HBITMAP, width: i32, height: i32) -> io::Result<Vec<u8>> {
    let mut info = BITMAPINFO {
        bmiHeader: header(width, height),
        ..Default::default()
    };
    let mut found = vec![0u8; (width * height * 4) as usize];
    let lines = unsafe {
        GetDIBits(
            screen,
            bitmap,
            0,
            height as u32,
            found.as_mut_ptr().cast(),
            &mut info,
            DIB_RGB_COLORS,
        )
    };
    if lines == 0 {
        return Err(io::Error::other("The pixels could not be read"));
    }
    Ok(found)
}

fn bytes(header: BITMAPINFOHEADER) -> [u8; size_of::<BITMAPINFOHEADER>()] {
    unsafe { std::mem::transmute(header) }
}

pub fn bmp(width: i32, height: i32, pixels: &[u8]) -> Vec<u8> {
    let start = 14 + size_of::<BITMAPINFOHEADER>();
    let mut file = b"BM".to_vec();
    file.extend(((start + pixels.len()) as u32).to_le_bytes());
    file.extend([0; 4]);
    file.extend((start as u32).to_le_bytes());
    file.extend(bytes(header(width, height)));
    file.extend(pixels);
    file
}

fn ico(size: i32, pixels: &[u8]) -> Vec<u8> {
    let mask = (size as usize).div_ceil(32) * 4 * size as usize;
    let length = size_of::<BITMAPINFOHEADER>() + pixels.len() + mask;
    let mut file = vec![0, 0, 1, 0, 1, 0, size as u8, size as u8, 0, 0, 1, 0, 32, 0];
    file.extend((length as u32).to_le_bytes());
    file.extend(22u32.to_le_bytes());
    file.extend(bytes(header(size, size * 2)));
    file.extend(pixels);
    file.resize(file.len() + mask, 0);
    file
}

pub fn window(window: isize) -> io::Result<Vec<u8>> {
    let window = window as HWND;
    let mut area = RECT::default();
    unsafe { GetClientRect(window, &mut area) };
    let (width, height) = (area.right - area.left, area.bottom - area.top);
    if width <= 0 || height <= 0 {
        return Err(io::Error::other("The page has no size yet"));
    }
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let canvas = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let before = SelectObject(canvas, bitmap);
        let drawn = PrintWindow(window, canvas, PW_RENDERFULLCONTENT);
        SelectObject(canvas, before);
        let found = match drawn {
            0 => Err(io::Error::other("The page could not be drawn")),
            _ => pixels(screen, bitmap, width, height),
        };
        DeleteObject(bitmap);
        DeleteDC(canvas);
        ReleaseDC(std::ptr::null_mut(), screen);
        found.map(|found| bmp(width, height, &found))
    }
}

pub fn program_icon(program: &Path) -> Option<Vec<u8>> {
    let path = program
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain([0])
        .collect::<Vec<_>>();
    let mut icon: HICON = std::ptr::null_mut();
    unsafe {
        if ExtractIconExW(path.as_ptr(), 0, &mut icon, std::ptr::null_mut(), 1) == 0
            || icon.is_null()
        {
            return None;
        }
        let mut info = ICONINFO::default();
        let found = (GetIconInfo(icon, &mut info) != 0).then(|| {
            let screen = GetDC(std::ptr::null_mut());
            let found = pixels(screen, info.hbmColor, ICON, ICON).ok();
            ReleaseDC(std::ptr::null_mut(), screen);
            DeleteObject(info.hbmColor);
            DeleteObject(info.hbmMask);
            found
        });
        DestroyIcon(icon);
        found.flatten().map(|found| ico(ICON, &found))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixels_are_wrapped_as_picture_files() {
        let picture = bmp(2, 1, &[0; 8]);
        assert_eq!(&picture[..2], b"BM");
        assert_eq!(picture.len(), 14 + 40 + 8);
        let icon = ico(32, &[0; 32 * 32 * 4]);
        assert_eq!(icon.len(), 22 + 40 + 32 * 32 * 4 + 128);
    }
}
