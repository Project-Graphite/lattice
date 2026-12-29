use super::ops::{is_there, relocate, taken, told};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf, Prefix};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CopyFileW, FILE_SHARE_DELETE, FILE_SHARE_READ,
    GetFileInformationByHandle, GetLongPathNameW, MoveFileExW, ReplaceFileW,
};
use windows_sys::Win32::UI::Shell::{
    FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING,
    SHFILEOPSTRUCTW, SHFileOperationW,
};

pub fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn wide_of_any_length(path: &Path) -> io::Result<Vec<u16>> {
    let full = std::path::absolute(path)?;
    let on_drive = matches!(
        full.components().next(),
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_))
    );
    let mut name = OsString::from(if on_drive { r"\\?\" } else { "" });
    name.push(full);
    Ok(wide(Path::new(&name)))
}

pub fn same(one: &Path, other: &Path) -> bool {
    one.to_string_lossy().to_lowercase() == other.to_string_lossy().to_lowercase()
}

fn succeeded(result: i32) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub fn shift(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (wide_of_any_length(from)?, wide_of_any_length(to)?);
    succeeded(unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) })
}

pub fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (wide_of_any_length(from)?, wide_of_any_length(to)?);
    succeeded(unsafe { CopyFileW(from.as_ptr(), to.as_ptr(), 1) })
}

pub fn replace(old: &Path, new: &Path) -> io::Result<()> {
    succeeded(unsafe {
        ReplaceFileW(
            wide(old).as_ptr(),
            wide(new).as_ptr(),
            std::ptr::null(),
            0,
            std::ptr::null(),
            std::ptr::null(),
        )
    })
}

pub fn keep_writers_out(options: &mut fs::OpenOptions, can_move: bool) {
    options.share_mode(FILE_SHARE_READ | if can_move { FILE_SHARE_DELETE } else { 0 });
}

pub fn links(path: &Path) -> u32 {
    let Ok(file) = fs::File::open(path) else {
        return 0;
    };
    let mut information = BY_HANDLE_FILE_INFORMATION::default();
    let read = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut information) };
    if read == 0 {
        0
    } else {
        information.nNumberOfLinks
    }
}

pub fn recycle(paths: &[PathBuf]) -> Result<(), String> {
    let mut from = paths.iter().flat_map(|path| wide(path)).collect::<Vec<_>>();
    from.push(0);
    let mut operation = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        fFlags: (FOF_ALLOWUNDO
            | FOF_NOCONFIRMATION
            | FOF_NOERRORUI
            | FOF_SILENT
            | FOF_WANTNUKEWARNING) as u16,
        ..unsafe { std::mem::zeroed() }
    };
    let code = unsafe { SHFileOperationW(&mut operation) };
    if code != 0 || paths.iter().any(|path| path.exists()) {
        return Err("Couldn't move everything to the recycle bin".to_owned());
    }
    Ok(())
}

fn long(path: &Path) -> PathBuf {
    path.ancestors()
        .find_map(|known| {
            let mut full = [0; 1_024];
            let length = unsafe {
                GetLongPathNameW(wide(known).as_ptr(), full.as_mut_ptr(), full.len() as u32)
            } as usize;
            let full = (1..full.len())
                .contains(&length)
                .then(|| PathBuf::from(OsString::from_wide(&full[..length])))?;
            Some(full.join(path.strip_prefix(known).ok()?))
        })
        .unwrap_or_else(|| path.to_owned())
}

fn binned(info: &[u8]) -> Option<(u64, String)> {
    let number = |at: usize| Some(u64::from_le_bytes(info.get(at..at + 8)?.try_into().ok()?));
    if number(0)? != 2 {
        return None;
    }
    let length = u32::from_le_bytes(info.get(24..28)?.try_into().ok()?) as usize;
    let name = info
        .get(28..28 + length * 2)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .take_while(|&unit| unit != 0)
        .collect::<Vec<_>>();
    let name = String::from_utf16_lossy(&name);
    let plain = name.strip_prefix(r"\\?\").unwrap_or(&name);
    Some((number(16)?, plain.to_owned()))
}

pub fn restore(path: &Path) -> Result<(), String> {
    if is_there(path) {
        return Err(taken(path));
    }
    let drive = path.ancestors().last().unwrap_or(path);
    let wanted = long(path);
    let info = fs::read_dir(drive.join("$Recycle.Bin"))
        .map_err(|error| told(path, error))?
        .flatten()
        .flat_map(|owner| super::entries(&owner.path()))
        .filter(|file| file.file_name().to_string_lossy().starts_with("$I"))
        .filter_map(|file| {
            let (when, original) = binned(&fs::read(file.path()).ok()?)?;
            same(Path::new(&original), &wanted).then(|| (when, file.path()))
        })
        .max_by_key(|(when, _)| *when)
        .map(|(_, info)| info)
        .ok_or_else(|| format!("{} is not in the recycle bin", super::name(path)))?;
    let content = info.with_file_name(super::name(&info).replacen("$I", "$R", 1));
    fs::create_dir_all(path.parent().unwrap_or(drive))
        .and_then(|()| relocate(&content, path))
        .and_then(|()| fs::remove_file(&info))
        .map_err(|error| told(path, error))
}
