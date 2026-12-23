use crate::system::wide;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey,
    RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
};

const CLIENTS: &str = r"SOFTWARE\Clients\StartMenuInternet";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Family {
    Edge,
    Chrome,
    Brave,
}

impl Family {
    fn of(program: &Path) -> Option<Self> {
        let file = program.file_name()?.to_str()?.to_ascii_lowercase();
        match file.as_str() {
            "msedge.exe" => Some(Self::Edge),
            "chrome.exe" => Some(Self::Chrome),
            "brave.exe" => Some(Self::Brave),
            _ => None,
        }
    }

    fn user_data(self, program: &Path, local: &Path) -> PathBuf {
        let channel = program
            .ancestors()
            .nth(2)
            .and_then(Path::file_name)
            .and_then(|name| name.to_str());
        local
            .join(match self {
                Self::Edge => PathBuf::from("Microsoft").join(
                    channel
                        .filter(|name| name.starts_with("Edge"))
                        .unwrap_or("Edge"),
                ),
                Self::Chrome => PathBuf::from("Google").join(
                    channel
                        .filter(|name| name.starts_with("Chrome"))
                        .unwrap_or("Chrome"),
                ),
                Self::Brave => PathBuf::from("BraveSoftware").join(
                    channel
                        .filter(|name| name.starts_with("Brave"))
                        .unwrap_or("Brave-Browser"),
                ),
            })
            .join("User Data")
    }
}

pub fn user_data(program: &Path) -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    Some(Family::of(program)?.user_data(program, Path::new(&local)))
}

fn subkeys(root: HKEY, path: &str) -> Vec<String> {
    let mut key: HKEY = std::ptr::null_mut();
    let mut found = Vec::new();
    unsafe {
        if RegOpenKeyExW(root, wide(path).as_ptr(), 0, KEY_READ, &mut key) != ERROR_SUCCESS {
            return found;
        }
        for index in 0.. {
            let mut name = [0u16; 256];
            let mut length = name.len() as u32;
            if RegEnumKeyExW(
                key,
                index,
                name.as_mut_ptr(),
                &mut length,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ) != ERROR_SUCCESS
            {
                break;
            }
            found.push(String::from_utf16_lossy(&name[..length as usize]));
        }
        RegCloseKey(key);
    }
    found
}

fn value(root: HKEY, path: &str) -> Option<String> {
    let mut text = [0u16; 1024];
    let mut size = size_of_val(&text) as u32;
    let read = unsafe {
        RegGetValueW(
            root,
            wide(path).as_ptr(),
            std::ptr::null(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            text.as_mut_ptr().cast(),
            &mut size,
        )
    };
    (read == ERROR_SUCCESS).then(|| {
        String::from_utf16_lossy(&text[..(size as usize / 2).saturating_sub(1)]).to_owned()
    })
}

fn program_of(command: &str) -> PathBuf {
    let command = command.trim();
    PathBuf::from(match command.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next().unwrap_or(quoted),
        None => match command.to_ascii_lowercase().find(".exe") {
            Some(at) => &command[..at + 4],
            None => command,
        },
    })
}

pub fn programs() -> Vec<(String, PathBuf)> {
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for key in subkeys(root, CLIENTS) {
            let at = format!(r"{CLIENTS}\{key}");
            let Some(command) = value(root, &format!(r"{at}\shell\open\command")) else {
                continue;
            };
            let program = program_of(&command);
            let known = found
                .iter()
                .any(|(_, known)| known.as_os_str().eq_ignore_ascii_case(program.as_os_str()));
            if known || !program.is_file() || key.eq_ignore_ascii_case("IEXPLORE.EXE") {
                continue;
            }
            found.push((value(root, &at).unwrap_or(key), program));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_commands_and_families_are_read() {
        assert_eq!(
            program_of(r#""C:\Apps\Web\one.exe" -- "%1""#),
            PathBuf::from(r"C:\Apps\Web\one.exe")
        );
        assert_eq!(
            program_of(r"C:\Program Files\two.EXE -url %1"),
            PathBuf::from(r"C:\Program Files\two.EXE")
        );
        assert_eq!(
            Family::of(Path::new(r"C:\nowhere\msedge.exe")),
            Some(Family::Edge)
        );
    }
}
