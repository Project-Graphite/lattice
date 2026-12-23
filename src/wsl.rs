use crate::mailbox::Mailbox;
use crate::system::Quietly;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::path::{Component, Path, PathBuf, Prefix};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{OnceLock, RwLock};
use std::thread::{self, Thread};
use std::time::{Duration, Instant, SystemTime};

const LOOK: Duration = Duration::from_secs(15);
const LOOK_FOR_A_FIRST: Duration = Duration::from_secs(60);
const LOOK_WHILE_AWAY: Duration = Duration::from_secs(120);
const READ: Duration = Duration::from_secs(45);
const READ_ON_FOCUS: Duration = Duration::from_secs(5);
const ANSWER: Duration = Duration::from_secs(10);
const SHARES: [&str; 2] = ["wsl.localhost", "wsl$"];

#[derive(Clone, Debug, PartialEq)]
pub struct Distro {
    pub name: String,
    pub running: bool,
    pub home: Option<String>,
    pub generation: u64,
}

static DISTROS: RwLock<Vec<Distro>> = RwLock::new(Vec::new());
static WATCHER: OnceLock<Thread> = OnceLock::new();
static COPIES: OnceLock<PathBuf> = OnceLock::new();
static NUDGED: AtomicBool = AtomicBool::new(false);
static AWAY: AtomicBool = AtomicBool::new(false);

pub fn distros() -> Vec<Distro> {
    DISTROS
        .read()
        .map(|known| known.clone())
        .unwrap_or_default()
}

fn find(name: &str) -> Option<Distro> {
    distros()
        .into_iter()
        .find(|distro| distro.name.eq_ignore_ascii_case(name))
}

pub fn gone(name: &str) -> bool {
    !distros().is_empty() && find(name).is_none()
}

pub fn asleep(path: &Path) -> bool {
    split(path).is_some_and(|(name, _)| find(&name).is_none_or(|distro| !distro.running))
}

pub fn generation(path: &Path) -> Option<u64> {
    let (name, _) = split(path)?;
    Some(find(&name).map_or(0, |distro| distro.generation))
}

pub fn split(path: &Path) -> Option<(String, String)> {
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return None;
    };
    let (Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share)) = prefix.kind() else {
        return None;
    };
    if !SHARES
        .iter()
        .any(|known| server.eq_ignore_ascii_case(known))
    {
        return None;
    }
    let inside = components
        .filter(|part| matches!(part, Component::Normal(_)))
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    Some((share.to_string_lossy().into_owned(), format!("/{inside}")))
}

pub fn unc(distro: &str, inside: &str) -> PathBuf {
    let inside = inside.replace('\\', "/");
    let mut parts = inside.split('/').filter(|part| !part.is_empty()).peekable();
    let mut path = format!(r"\\{}\{distro}\", SHARES[0]);
    while let Some(part) = parts.next() {
        path.push_str(part);
        if parts.peek().is_some() {
            path.push('\\');
        }
    }
    PathBuf::from(path)
}

pub fn shown(path: &Path) -> String {
    split(path).map_or_else(|| path.display().to_string(), |(_, inside)| inside)
}

pub fn inside(path: &Path) -> String {
    if let Some((_, inside)) = split(path) {
        return inside;
    }
    let text = path.to_string_lossy();
    match text.split_once(':') {
        Some((drive, rest)) if drive.len() == 1 => {
            format!(
                "/mnt/{}{}",
                drive.to_ascii_lowercase(),
                rest.replace('\\', "/")
            )
        }
        _ => text.into_owned(),
    }
}

pub fn is_dir(path: &Path) -> bool {
    split(path).is_some() || path.is_dir()
}

pub fn folders() -> Vec<PathBuf> {
    distros()
        .iter()
        .map(|distro| unc(&distro.name, distro.home.as_deref().unwrap_or("/")))
        .collect()
}

pub fn label(path: &Path) -> Option<String> {
    let (name, inside) = split(path)?;
    let home = find(&name).and_then(|distro| distro.home);
    Some(labelled(&name, &inside, home.as_deref()))
}

fn labelled(name: &str, inside: &str, home: Option<&str>) -> String {
    let rest = home.and_then(|home| inside.strip_prefix(home));
    match rest {
        _ if inside == "/" => name.to_owned(),
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{name}: ~{rest}"),
        _ => format!("{name}: {inside}"),
    }
}

pub fn title(path: &Path) -> Option<String> {
    let (name, inside) = split(path)?;
    let home = find(&name).and_then(|distro| distro.home);
    (inside == "/" || home == Some(inside)).then_some(name)
}

pub fn args(distro: &str, inside: &str) -> Vec<String> {
    let folder = if inside == "/" { "~" } else { inside };
    ["-d", distro, "--cd", folder].map(str::to_owned).to_vec()
}

pub fn command(distro: &str, inside: &str) -> Command {
    let mut command = Command::new("wsl.exe");
    command.args(args(distro, inside)).arg("--exec").quietly();
    command
}

pub fn readable(database: &Path) -> PathBuf {
    let (Some(_), Some(copies), Some(name)) = (split(database), COPIES.get(), database.file_name())
    else {
        return database.to_owned();
    };
    let mut hasher = DefaultHasher::new();
    database.hash(&mut hasher);
    let folder = copies.join(format!("{:016x}", hasher.finish()));
    let copy = folder.join(name);
    let beside = |path: &Path| {
        let mut path = path.as_os_str().to_owned();
        path.push("-wal");
        PathBuf::from(path)
    };
    let written = |path: &Path| {
        fs::metadata(path)
            .and_then(|metadata| metadata.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH)
    };
    let changed = [database.to_owned(), beside(database)]
        .iter()
        .zip([copy.clone(), beside(&copy)])
        .any(|(from, to)| written(from) > written(&to));
    if changed && fs::create_dir_all(&folder).is_ok() {
        let _ = fs::remove_file(beside(&copy));
        let _ = fs::remove_file(folder.join(format!("{}-shm", name.to_string_lossy())));
        if fs::copy(database, &copy).is_err() {
            return database.to_owned();
        }
        let _ = fs::copy(beside(database), beside(&copy));
    }
    copy
}

fn said(mut command: Command) -> std::io::Result<Option<String>> {
    let mut child = command
        .env("WSL_UTF8", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .quietly()
        .spawn()?;
    let asked = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            let mut bytes = Vec::new();
            if let Some(mut out) = child.stdout.take() {
                out.read_to_end(&mut bytes)?;
            }
            return Ok(status.success().then(|| decode(&bytes)));
        }
        if asked.elapsed() > ANSWER {
            child.kill()?;
            child.wait()?;
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn decode(bytes: &[u8]) -> String {
    if bytes.contains(&0) {
        let wide = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect::<Vec<_>>();
        String::from_utf16_lossy(&wide)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

fn names(said: &str) -> Vec<String> {
    said.lines()
        .map(|line| line.trim_matches(['\u{feff}', ' ', '\r']))
        .filter(|name| !name.is_empty() && !name.starts_with("docker-desktop"))
        .map(str::to_owned)
        .collect()
}

fn list(which: &[&str]) -> std::io::Result<Vec<String>> {
    let mut command = Command::new("wsl.exe");
    command.arg("--list").arg("--quiet").args(which);
    Ok(said(command)?.map(|said| names(&said)).unwrap_or_default())
}

fn home(distro: &str) -> Option<String> {
    let mut command = command(distro, "/");
    command.args(["printenv", "HOME"]);
    let home = said(command).ok()??.trim().to_owned();
    home.starts_with('/').then_some(home)
}

fn look(read: &mut Vec<(String, Instant)>, wait: Duration) -> std::io::Result<Vec<Distro>> {
    let all = list(&[])?;
    let running = if all.is_empty() {
        Vec::new()
    } else {
        list(&["--running"])?
    };
    Ok(all
        .into_iter()
        .map(|name| {
            let old = find(&name);
            let running = running.contains(&name);
            let last = read.iter().position(|(known, _)| *known == name);
            let due = running
                && (!old.as_ref().is_some_and(|old| old.running)
                    || last.is_none_or(|at| read[at].1.elapsed() >= wait));
            if due {
                if let Some(at) = last {
                    read.swap_remove(at);
                }
                read.push((name.clone(), Instant::now()));
            }
            let known = old.as_ref().and_then(|old| old.home.clone());
            Distro {
                home: known.or_else(|| running.then(|| home(&name)).flatten()),
                generation: old.map_or(0, |old| old.generation) + u64::from(due),
                running,
                name,
            }
        })
        .collect())
}

pub fn watch(copies: PathBuf) -> Mailbox<()> {
    let _ = COPIES.set(copies);
    let changes = Mailbox::new();
    if cfg!(any(test, unix)) {
        return changes;
    }
    let outbox = changes.clone();
    let watching = thread::Builder::new()
        .name("wsl".to_owned())
        .spawn(move || {
            let mut read = Vec::new();
            loop {
                let wait = if NUDGED.swap(false, Ordering::Relaxed) {
                    READ_ON_FOCUS
                } else {
                    READ
                };
                let Ok(found) = look(&mut read, wait) else {
                    return;
                };
                let none = found.is_empty();
                if found != distros() {
                    if let Ok(mut known) = DISTROS.write() {
                        *known = found;
                    }
                    outbox.replace(());
                }
                thread::park_timeout(if AWAY.load(Ordering::Relaxed) {
                    LOOK_WHILE_AWAY
                } else if none {
                    LOOK_FOR_A_FIRST
                } else {
                    LOOK
                });
            }
        });
    match watching {
        Ok(watching) => {
            let _ = WATCHER.set(watching.thread().clone());
        }
        Err(error) => eprintln!("WSL is not watched: {error}"),
    }
    changes
}

pub fn set_away(away: bool) {
    AWAY.store(away, Ordering::Relaxed);
}

pub fn nudge() {
    if let Some(watcher) = WATCHER.get() {
        NUDGED.store(true, Ordering::Relaxed);
        watcher.unpark();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn paths_are_translated_both_ways() {
        let project = Path::new(r"\\wsl.localhost\Ubuntu\home\me\project");
        assert_eq!(
            split(project),
            Some(("Ubuntu".to_owned(), "/home/me/project".to_owned()))
        );
        assert_eq!(unc("Ubuntu", "/home/me/project"), project);
        assert_eq!(unc("Ubuntu", r"\home\me\project"), project);
        assert_eq!(
            split(Path::new(r"\\wsl$\Ubuntu\")),
            Some(("Ubuntu".to_owned(), "/".to_owned()))
        );
        assert_eq!(split(Path::new(r"\\server\share\folder")), None);
        assert_eq!(split(Path::new(r"C:\work")), None);
        assert_eq!(inside(Path::new(r"C:\work\app")), "/mnt/c/work/app");
        assert_eq!(inside(project), "/home/me/project");
    }

    #[cfg(windows)]
    #[test]
    fn only_a_distribution_that_is_not_running_is_asleep() {
        assert!(asleep(Path::new(r"\\wsl.localhost\Nowhere\home\me")));
        assert!(!asleep(Path::new(r"C:\work")));
        assert!(!asleep(Path::new(r"\\server\share\folder")));
    }

    #[test]
    fn a_folder_is_named_with_its_distribution_and_from_its_home() {
        let home = Some("/home/me");
        assert_eq!(labelled("Ubuntu", "/home/me/app", home), "Ubuntu: ~/app");
        assert_eq!(labelled("Ubuntu", "/home/me", home), "Ubuntu: ~");
        assert_eq!(labelled("Ubuntu", "/home/meg", home), "Ubuntu: /home/meg");
        assert_eq!(labelled("Ubuntu", "/", None), "Ubuntu");
    }

    #[test]
    fn the_distribution_list_is_read_in_either_encoding() {
        let wide = "Ubuntu\r\ndocker-desktop\r\nDebian\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        assert_eq!(names(&decode(&wide)), ["Ubuntu", "Debian"]);
        assert_eq!(names(&decode(b"Ubuntu\n")), ["Ubuntu"]);
    }
}
