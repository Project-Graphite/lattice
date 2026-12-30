use crate::system::{registry_keys, registry_text};
use std::path::{Path, PathBuf};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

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
        let (maker, name, usual) = match self {
            Self::Edge => ("Microsoft", "Edge", "Edge"),
            Self::Chrome => ("Google", "Chrome", "Chrome"),
            Self::Brave => ("BraveSoftware", "Brave", "Brave-Browser"),
        };
        local
            .join(maker)
            .join(
                channel
                    .filter(|channel| channel.starts_with(name))
                    .unwrap_or(usual),
            )
            .join("User Data")
    }
}

pub fn user_data(program: &Path) -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    Some(Family::of(program)?.user_data(program, Path::new(&local)))
}

fn firefox_folders(program: &Path) -> &'static [&'static str] {
    let file = program.file_name().unwrap_or_default().to_ascii_lowercase();
    match file.to_str() {
        Some("firefox.exe") => &[r"Mozilla\Firefox"],
        Some("librewolf.exe") => &["librewolf"],
        Some("waterfox.exe") => &[r"Waterfox\Waterfox", "Waterfox"],
        Some("zen.exe") => &["zen"],
        Some("floorp.exe") => &["Floorp"],
        _ => &[],
    }
}

pub fn firefox_data(program: &Path) -> Vec<PathBuf> {
    std::env::var_os("APPDATA")
        .into_iter()
        .flat_map(|roaming| {
            firefox_folders(program)
                .iter()
                .map(move |folder| Path::new(&roaming).join(folder))
        })
        .collect()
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
        for key in registry_keys(root, CLIENTS) {
            let at = format!(r"{CLIENTS}\{key}");
            let Some(command) = registry_text(root, &format!(r"{at}\shell\open\command"), None)
            else {
                continue;
            };
            let program = program_of(&command);
            let known = found
                .iter()
                .any(|(_, known)| known.as_os_str().eq_ignore_ascii_case(program.as_os_str()));
            if known || !program.is_file() || key.eq_ignore_ascii_case("IEXPLORE.EXE") {
                continue;
            }
            found.push((registry_text(root, &at, None).unwrap_or(key), program));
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
        assert_eq!(
            firefox_folders(Path::new(r"C:\Program Files\Mozilla Firefox\Firefox.exe")),
            [r"Mozilla\Firefox"]
        );
        assert!(firefox_folders(Path::new(r"C:\nowhere\msedge.exe")).is_empty());
    }
}
