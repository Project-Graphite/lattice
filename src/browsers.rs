use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Once;
use std::sync::atomic::{AtomicU64, Ordering};
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey,
    RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
};

const CLIENTS: &str = r"SOFTWARE\Clients\StartMenuInternet";
const HISTORY_READ: u32 = 3_000;
const VISITS_KEPT: usize = 500;
const SUGGESTED: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub folder: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    pub name: String,
    pub program: PathBuf,
    pub profiles: Vec<Profile>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub program: PathBuf,
    pub profile: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinksIn {
    #[default]
    Lattice,
    Windows,
    Browser(Choice),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub url: String,
    pub title: String,
    pub weight: u32,
    pub bookmark: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Family {
    Edge,
    Chrome,
    Brave,
}

impl Family {
    pub fn of(program: &Path) -> Option<Self> {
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

fn local() -> Option<PathBuf> {
    env::var_os("LOCALAPPDATA").map(PathBuf::from)
}

pub fn profile_folder(program: &Path, profile: &str) -> Option<PathBuf> {
    Some(
        Family::of(program)?
            .user_data(program, &local()?)
            .join(profile),
    )
}

fn profiles(state: &Value) -> Vec<Profile> {
    let mut found = state["profile"]["info_cache"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(folder, profile)| Profile {
            folder: folder.clone(),
            name: profile["name"].as_str().unwrap_or(folder).to_owned(),
        })
        .collect::<Vec<_>>();
    found.sort_by(|a, b| (a.folder != "Default", &a.name).cmp(&(b.folder != "Default", &b.name)));
    found
}

fn profiles_of(program: &Path) -> Vec<Profile> {
    Family::of(program)
        .zip(local())
        .and_then(|(family, local)| {
            fs::read(family.user_data(program, &local).join("Local State")).ok()
        })
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .map(|state| profiles(&state))
        .unwrap_or_default()
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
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

pub fn value(root: HKEY, path: &str, name: Option<&str>) -> Option<String> {
    let mut text = [0u16; 1024];
    let mut size = size_of_val(&text) as u32;
    let name = name.map(wide);
    let read = unsafe {
        RegGetValueW(
            root,
            wide(path).as_ptr(),
            name.as_ref().map_or(std::ptr::null(), |name| name.as_ptr()),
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

pub fn installed() -> Vec<Installed> {
    let mut found: Vec<Installed> = Vec::new();
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for key in subkeys(root, CLIENTS) {
            let at = format!(r"{CLIENTS}\{key}");
            let Some(command) = value(root, &format!(r"{at}\shell\open\command"), None) else {
                continue;
            };
            let program = program_of(&command);
            let known = found.iter().any(|browser| {
                browser
                    .program
                    .as_os_str()
                    .eq_ignore_ascii_case(program.as_os_str())
            });
            if known || !program.is_file() || key.eq_ignore_ascii_case("IEXPLORE.EXE") {
                continue;
            }
            found.push(Installed {
                name: value(root, &at, None).unwrap_or(key),
                profiles: profiles_of(&program),
                program,
            });
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

fn arguments(choice: &Choice, url: &str) -> Vec<String> {
    choice
        .profile
        .as_ref()
        .map(|profile| format!("--profile-directory={profile}"))
        .into_iter()
        .chain([url.to_owned()])
        .collect()
}

pub fn is_web(url: &str) -> bool {
    ["http://", "https://", "file://"]
        .iter()
        .any(|start| url.starts_with(start))
}

pub fn open_in(choice: &Choice, url: &str) -> io::Result<()> {
    if !is_web(url) {
        return Err(io::Error::other("Only web addresses open in a browser"));
    }
    Command::new(&choice.program)
        .args(arguments(choice, url))
        .spawn()
        .map(drop)
}

fn bookmarks(node: &Value, into: &mut Vec<Saved>) {
    match node["type"].as_str() {
        Some("url") => {
            if let Some(url) = node["url"].as_str().filter(|url| is_web(url)) {
                into.push(Saved {
                    url: url.to_owned(),
                    title: node["name"].as_str().unwrap_or_default().to_owned(),
                    weight: 0,
                    bookmark: true,
                });
            }
        }
        _ => {
            for child in node["children"].as_array().into_iter().flatten() {
                bookmarks(child, into);
            }
        }
    }
}

fn history(database: &Path) -> rusqlite::Result<Vec<Saved>> {
    let connection = rusqlite::Connection::open(database)?;
    let mut query = connection.prepare(
        "SELECT url, title, visit_count FROM urls WHERE hidden = 0 ORDER BY visit_count DESC, last_visit_time DESC LIMIT ?1",
    )?;
    query
        .query_map([HISTORY_READ], |row| {
            Ok(Saved {
                url: row.get(0)?,
                title: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                weight: row.get::<_, i64>(2)?.clamp(0, u32::MAX.into()) as u32,
                bookmark: false,
            })
        })?
        .filter(|saved| saved.as_ref().map_or(true, |saved| is_web(&saved.url)))
        .collect()
}

pub fn clear_copies(scratch: &Path) -> Result<(), String> {
    static CLEARED: Once = Once::new();
    let mut cleared = Ok(());
    CLEARED.call_once(|| {
        for entry in fs::read_dir(scratch).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("history-")
                && name.ends_with(".tmp")
                && let Err(error) = fs::remove_file(entry.path())
            {
                cleared = Err(format!("A temporary copy stayed behind: {error}"));
            }
        }
    });
    cleared
}

pub fn read_profile(folder: &Path, scratch: &Path) -> Result<Vec<Saved>, String> {
    let mut found = Vec::new();
    let marks = folder.join("Bookmarks");
    if marks.is_file() {
        let marks: Value = fs::read(&marks)
            .and_then(|bytes| serde_json::from_slice(&bytes).map_err(io::Error::other))
            .map_err(|error| format!("The bookmarks could not be read: {error}"))?;
        for root in marks["roots"].as_object().into_iter().flatten() {
            bookmarks(root.1, &mut found);
        }
    }
    let past = folder.join("History");
    if past.is_file() {
        static COPIES: AtomicU64 = AtomicU64::new(0);
        let copy = scratch.join(format!(
            "history-{}-{}.tmp",
            std::process::id(),
            COPIES.fetch_add(1, Ordering::Relaxed)
        ));
        let read = fs::copy(&past, &copy)
            .map_err(|error| error.to_string())
            .and_then(|_| history(&copy).map_err(|error| error.to_string()));
        if copy.exists() {
            fs::remove_file(&copy)
                .map_err(|error| format!("The temporary copy stayed behind: {error}"))?;
        }
        found.append(&mut read.map_err(|error| format!("The history could not be read: {error}"))?);
    }
    Ok(found)
}

pub fn read_chosen(chosen: &BTreeSet<PathBuf>, scratch: &Path) -> (Vec<Saved>, Option<String>) {
    let mut found = Vec::new();
    let mut problem = clear_copies(scratch).err();
    for folder in chosen {
        match read_profile(folder, scratch) {
            Ok(mut saved) => found.append(&mut saved),
            Err(error) => problem = Some(error),
        }
    }
    (found, problem)
}

pub fn encoded(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            b' ' => "+".to_owned(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

pub fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

pub fn is_local(url: &str) -> bool {
    let host = host(url);
    let name = host.split(':').next().unwrap_or(host);
    name == "localhost" || name.parse::<std::net::Ipv4Addr>().is_ok()
}

pub fn visit(visits: &mut Vec<Saved>, url: &str, title: &str) {
    if !is_web(url) {
        return;
    }
    match visits.iter_mut().find(|saved| saved.url == url) {
        Some(saved) => {
            saved.weight = saved.weight.saturating_add(1);
            saved.title = title.to_owned();
        }
        None => {
            if visits.len() == VISITS_KEPT
                && let Some(least) = (0..visits.len()).min_by_key(|&at| visits[at].weight)
            {
                visits.remove(least);
            }
            visits.push(Saved {
                url: url.to_owned(),
                title: title.to_owned(),
                weight: 1,
                bookmark: false,
            });
        }
    }
}

pub fn suggest<'a>(saved: impl Iterator<Item = &'a Saved>, typed: &str) -> Vec<&'a Saved> {
    let typed = typed.trim().to_lowercase();
    if typed.is_empty() {
        return Vec::new();
    }
    let mut found = saved
        .filter(|saved| {
            saved.url.to_lowercase().contains(&typed) || saved.title.to_lowercase().contains(&typed)
        })
        .collect::<Vec<_>>();
    found.sort_by_key(|saved| {
        let host = host(&saved.url).to_lowercase();
        (
            !host.trim_start_matches("www.").starts_with(&typed),
            !saved.bookmark,
            std::cmp::Reverse(saved.weight),
            saved.url.len(),
        )
    });
    let mut seen = BTreeSet::new();
    found.retain(|saved| seen.insert(saved.url.trim_end_matches('/')));
    found.truncate(SUGGESTED);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn browser_commands_and_profiles_are_read() {
        assert_eq!(
            program_of(r#""C:\Apps\Web\one.exe" -- "%1""#),
            PathBuf::from(r"C:\Apps\Web\one.exe")
        );
        assert_eq!(
            program_of(r"C:\Program Files\two.EXE -url %1"),
            PathBuf::from(r"C:\Program Files\two.EXE")
        );
        let found = profiles(&json!({"profile": {"info_cache": {
            "Profile 1": {"name": "Aaa"}, "Default": {"name": "Me"}}}}));
        assert_eq!(found[0].folder, "Default");
        assert_eq!(found[1].name, "Aaa");
    }

    #[test]
    fn a_link_opens_in_the_chosen_profile_and_only_if_it_is_an_address() {
        let choice = Choice {
            program: PathBuf::from(r"C:\nowhere\msedge.exe"),
            profile: Some("Profile 2".to_owned()),
        };
        assert_eq!(
            arguments(&choice, "https://a.test"),
            ["--profile-directory=Profile 2", "https://a.test"]
        );
        assert!(open_in(&choice, "--remote-debugging-port=1").is_err());
        assert_eq!(Family::of(&choice.program), Some(Family::Edge));
    }

    #[test]
    fn bookmarks_and_history_are_read_without_touching_the_profile() {
        let folder = env::temp_dir().join(format!("lattice-profile-{}", std::process::id()));
        let scratch = folder.join("scratch");
        fs::create_dir_all(&scratch).unwrap();
        fs::write(
            folder.join("Bookmarks"),
            json!({"roots": {"bar": {"type": "folder", "children": [
                {"type": "url", "name": "Docs", "url": "https://docs.test/"},
                {"type": "url", "name": "Script", "url": "javascript:alert(1)"}]}}})
            .to_string(),
        )
        .unwrap();
        let database = rusqlite::Connection::open(folder.join("History")).unwrap();
        database
            .execute_batch(
                "CREATE TABLE urls (url TEXT, title TEXT, visit_count INTEGER, hidden INTEGER, last_visit_time INTEGER);
                 INSERT INTO urls VALUES ('https://often.test/', 'Often', 9, 0, 1), ('https://hidden.test/', '', 3, 1, 1);",
            )
            .unwrap();
        drop(database);
        let before = fs::read(folder.join("History")).unwrap();
        let found = read_profile(&folder, &scratch).unwrap();
        assert_eq!(
            found
                .iter()
                .map(|saved| saved.url.as_str())
                .collect::<Vec<_>>(),
            ["https://docs.test/", "https://often.test/"]
        );
        assert_eq!(fs::read(folder.join("History")).unwrap(), before);
        assert_eq!(fs::read_dir(&scratch).unwrap().count(), 0);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn suggestions_put_the_typed_site_first_and_list_an_address_once() {
        let mut visits = Vec::new();
        visit(&mut visits, "https://other.test/about-docs", "About");
        visit(&mut visits, "https://other.test/about-docs", "About");
        visit(&mut visits, "https://www.docs.test/", "Manual");
        visit(&mut visits, "https://www.docs.test", "Manual");
        visit(&mut visits, "about:blank", "");
        assert_eq!(visits.len(), 3);
        assert_eq!(
            suggest(visits.iter(), "Docs")
                .iter()
                .map(|saved| saved.url.as_str())
                .collect::<Vec<_>>(),
            ["https://www.docs.test", "https://other.test/about-docs"]
        );
        assert!(suggest(visits.iter(), " ").is_empty());
        assert!(is_local("http://localhost:3000/x"));
        assert!(!is_local("https://docs.test"));
    }
}
