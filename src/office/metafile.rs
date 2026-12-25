use crate::pictures::{bmp, header};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    BITMAPINFO, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteEnhMetaFile,
    DeleteObject, ENHMETAHEADER, GetEnhMetaFileHeader, HENHMETAFILE, PlayEnhMetaFile, SelectObject,
    SetEnhMetaFileBits,
};
use windows_sys::Win32::System::DataExchange::SetWinMetaFileBits;

const LARGEST: i32 = 2_400;

pub fn picture(bytes: &[u8]) -> Option<Vec<u8>> {
    let placed = bytes.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A]);
    let sized = placed.then(|| {
        let word = |at: usize| i32::from(i16::from_le_bytes([bytes[at], bytes[at + 1]]));
        (word(10) - word(6), word(12) - word(8))
    });
    let plain = if placed { bytes.get(22..)? } else { bytes };
    unsafe {
        let mut file = if placed {
            null_mut()
        } else {
            SetEnhMetaFileBits(plain.len() as u32, plain.as_ptr())
        };
        if file.is_null() {
            file = SetWinMetaFileBits(plain.len() as u32, plain.as_ptr(), null_mut(), null());
        }
        if file.is_null() {
            return None;
        }
        let mut header = ENHMETAHEADER::default();
        GetEnhMetaFileHeader(file, size_of::<ENHMETAHEADER>() as u32, &mut header);
        let frame = header.rclFrame;
        let (width, height) = sized
            .filter(|(width, height)| *width > 0 && *height > 0)
            .unwrap_or((frame.right - frame.left, frame.bottom - frame.top));
        let (width, height) = (width.max(1), height.max(1));
        let asked = ((frame.right - frame.left) * 2 * 96 / 2_540).clamp(64, LARGEST);
        let tall = (i64::from(asked) * i64::from(height) / i64::from(width))
            .clamp(1, i64::from(LARGEST)) as i32;
        let drawn = painted(file, asked, tall);
        DeleteEnhMetaFile(file);
        drawn
    }
}

unsafe fn painted(file: HENHMETAFILE, width: i32, height: i32) -> Option<Vec<u8>> {
    let about = BITMAPINFO {
        bmiHeader: header(width, height),
        ..Default::default()
    };
    let size = width as usize * height as usize * 4;
    unsafe {
        let context = CreateCompatibleDC(null_mut());
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(context, &about, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bitmap.is_null() || bits.is_null() {
            DeleteDC(context);
            return None;
        }
        std::ptr::write_bytes(bits.cast::<u8>(), 0xFF, size);
        let before = SelectObject(context, bitmap);
        let area = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        let played = PlayEnhMetaFile(context, file, &area);
        let picture = bmp(width, height, std::slice::from_raw_parts(bits.cast(), size));
        SelectObject(context, before);
        DeleteObject(bitmap);
        DeleteDC(context);
        (played != 0).then_some(picture)
    }
}
