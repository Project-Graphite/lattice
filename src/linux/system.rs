use gpui_kit::SharedString;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt, KeyButMask};

pub const NAME: &str = "Linux";
pub const BIN: &str = "trash";
pub const REVEAL: &str = "Show in the file manager";
pub const AT_SIGN_IN: &str = "When I sign in";
pub const LIKE_IT: &str = "Like the system";
pub const USUAL_BROWSER: &str = "System default";
pub const KEEPS_SECRETS: &str = "Your keyring keeps it.";
pub const WEB_ENGINE: &str = "WebKitGTK 4.1";
pub const GET_GIT: &str = "https://git-scm.com/downloads/linux";
pub const RUNS_SLATE: bool = false;
pub const POWERSHELL: &str = "pwsh";
pub const SHELL_RUN: [&str; 2] = ["sh", "-c"];
pub const USUAL_SHELL: &str = "The shell you sign in with";
pub const FONT: Family = Family::Text;
pub const DISPLAY_FONT: Family = Family::Text;
pub const MONO_FONT: Family = Family::Mono;
pub const WINDOW_BUTTONS: f32 = 0.;

const TIME_TO_END: Duration = Duration::from_secs(5);
const LISTENING: &str = "0A";

#[derive(Clone, Copy)]
pub enum Family {
    Text,
    Mono,
}

impl From<Family> for SharedString {
    fn from(family: Family) -> Self {
        static FOUND: LazyLock<[SharedString; 2]> = LazyLock::new(|| {
            [
                ("sans-serif", "DejaVu Sans"),
                ("monospace", "DejaVu Sans Mono"),
            ]
            .map(|(kind, usual)| {
                Command::new("fc-match")
                    .args(["-f", "%{family[0]}", kind])
                    .output()
                    .ok()
                    .filter(|found| found.status.success() && !found.stdout.is_empty())
                    .map_or_else(
                        || usual.into(),
                        |found| String::from_utf8_lossy(&found.stdout).into_owned().into(),
                    )
            })
        });
        FOUND[family as usize].clone()
    }
}

pub trait Quietly {
    fn quietly(&mut self) -> &mut Self;
    fn on_its_own(&mut self) -> &mut Self;
}

impl Quietly for Command {
    fn quietly(&mut self) -> &mut Self {
        self
    }

    fn on_its_own(&mut self) -> &mut Self {
        self.process_group(0)
    }
}

pub fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

pub fn shell() -> String {
    std::env::var("SHELL").unwrap_or_else(|_| "bash".to_owned())
}

pub fn beacon_is_open() -> bool {
    false
}

pub fn beacon_is_installed() -> bool {
    false
}

pub fn open_shared(path: &Path) -> io::Result<File> {
    File::open(path)
}

pub fn shift_is_held() -> bool {
    x11rb::connect(None)
        .ok()
        .and_then(|(display, screen)| {
            let root = display.setup().roots[screen].root;
            let pointer = display.query_pointer(root).ok()?.reply().ok()?;
            Some(pointer.mask.contains(KeyButMask::SHIFT))
        })
        .unwrap_or_default()
}

pub fn candidates(folder: &Path, name: &str, _: &[&str]) -> Vec<PathBuf> {
    vec![folder.join(name)]
}

pub fn is_program(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|found| found.is_file() && found.permissions().mode() & 0o111 != 0)
}

pub fn folded(name: &str) -> String {
    name.to_owned()
}

fn user_folder(variable: &str, usual: &str) -> Option<PathBuf> {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .or_else(|| Some(home()?.join(usual)))
}

pub fn data(name: &str) -> Option<PathBuf> {
    Some(user_folder("XDG_DATA_HOME", ".local/share")?.join(name.to_lowercase()))
}

pub fn config() -> Option<PathBuf> {
    user_folder("XDG_CONFIG_HOME", ".config")
}

pub fn home() -> Option<PathBuf> {
    std::env::home_dir()
}

pub fn editor(home: &Path) -> PathBuf {
    home.join(".config/Code/User")
}

pub fn run_at_low_priority() {
    unsafe { libc::setpriority(libc::PRIO_PROCESS, libc::gettid() as libc::id_t, 5) };
}

pub struct Stat {
    pub parent: u32,
    pub name: String,
    pub started: u64,
    ended: bool,
}

pub fn stat(pid: u32) -> Option<Stat> {
    let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (start, rest) = text.rsplit_once(')')?;
    let rest = rest.split_whitespace().collect::<Vec<_>>();
    Some(Stat {
        name: start.split_once('(')?.1.to_owned(),
        ended: matches!(*rest.first()?, "Z" | "X"),
        parent: rest.get(1)?.parse().ok()?,
        started: rest.get(19)?.parse().ok()?,
    })
}

pub fn processes() -> impl Iterator<Item = u32> {
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
}

pub fn is_running(pid: u32) -> bool {
    stat(pid).is_some_and(|stat| !stat.ended)
}

pub fn end(pid: u32) {
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
}

pub fn end_if_it_stays(pid: u32) {
    let Some(stat) = stat(pid) else {
        return;
    };
    thread::spawn(move || {
        thread::sleep(TIME_TO_END);
        if self::stat(pid).is_some_and(|now| now.started == stat.started && !now.ended) {
            unsafe { libc::kill(-(pid as i32), libc::SIGKILL) };
        }
    });
}

pub fn lineage(pid: u32) -> Vec<(u32, String)> {
    let mut lineage = Vec::new();
    let mut child = pid;
    let mut known = stat(child);
    while let Some(Stat {
        name,
        parent,
        started,
        ..
    }) = known
    {
        lineage.push((child, name));
        child = parent;
        known = stat(child).filter(|above| above.started <= started);
    }
    lineage
}

pub fn has_children(pid: u32) -> bool {
    processes().any(|other| stat(other).is_some_and(|stat| stat.parent == pid && !stat.ended))
}

pub fn listeners() -> HashMap<u16, u32> {
    let mut sockets = HashMap::<String, u16>::new();
    for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
        for line in fs::read_to_string(table).unwrap_or_default().lines() {
            let fields = line.split_whitespace().collect::<Vec<_>>();
            if let [_, local, _, LISTENING, _, _, _, _, _, inode, ..] = fields[..]
                && let Some((_, port)) = local.rsplit_once(':')
                && let Ok(port) = u16::from_str_radix(port, 16)
            {
                sockets.insert(format!("socket:[{inode}]"), port);
            }
        }
    }
    let mut found = HashMap::new();
    let mut left = sockets.values().copied().collect::<HashSet<_>>();
    for pid in processes() {
        if left.is_empty() {
            break;
        }
        for open in fs::read_dir(format!("/proc/{pid}/fd"))
            .into_iter()
            .flatten()
            .flatten()
        {
            if let Ok(target) = fs::read_link(open.path())
                && let Some(port) = target.to_str().and_then(|target| sockets.get(target))
            {
                found.entry(*port).or_insert(pid);
                left.remove(port);
            }
        }
    }
    for port in left {
        found.insert(port, 0);
    }
    found
}

pub fn random(bytes: &mut [u8]) -> io::Result<()> {
    File::open("/dev/urandom")?.read_exact(bytes)
}

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub fn local(seconds: i64) -> libc::tm {
    unsafe {
        let mut found = std::mem::zeroed();
        libc::localtime_r(&seconds, &mut found);
        found
    }
}

fn date(time: &libc::tm) -> (i64, i64, i64) {
    (
        i64::from(time.tm_year) + 1900,
        i64::from(time.tm_mon) + 1,
        i64::from(time.tm_mday),
    )
}

pub fn local_date(ms: u64) -> (i64, i64, i64) {
    date(&local((ms / 1_000) as i64))
}

pub fn date_in(days: u64) -> (i64, i64, i64) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let mut later = local(now.as_secs() as i64);
    later.tm_mday += days as i32;
    later.tm_hour = 12;
    unsafe { libc::mktime(&mut later) };
    date(&later)
}

fn quiet(program: &str) -> Command {
    let mut command = Command::new(program);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

pub fn beep(waiting: bool) {
    let sound = if waiting {
        "dialog-warning"
    } else {
        "dialog-information"
    };
    thread::spawn(move || {
        let _ = quiet("canberra-gtk-play").args(["-i", sound]).status();
    });
}

pub fn tell(problem: &str) {
    eprintln!("{problem}");
    let shown = [
        (
            "zenity",
            vec!["--error", "--no-markup", "--title=Lattice", "--text"],
        ),
        ("kdialog", vec!["--title", "Lattice", "--error"]),
        ("xmessage", vec!["-center"]),
    ]
    .into_iter()
    .any(|(program, args)| quiet(program).args(args).arg(problem).status().is_ok());
    if !shown {
        let _ = quiet("notify-send").args(["Lattice", problem]).status();
    }
}

fn autostart() -> io::Result<PathBuf> {
    Ok(config()
        .ok_or_else(|| io::Error::other("The home folder is not known"))?
        .join("autostart")
        .join("lattice.desktop"))
}

pub fn starts_at_sign_in() -> bool {
    autostart().is_ok_and(|entry| entry.is_file())
}

pub fn start_at_sign_in(command: Option<(&Path, &str)>) -> io::Result<()> {
    let entry = autostart()?;
    let Some((program, argument)) = command else {
        return match fs::remove_file(entry) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    };
    fs::create_dir_all(entry.parent().unwrap_or(&entry))?;
    let program = program
        .display()
        .to_string()
        .replace('\\', r"\\\\")
        .replace('"', r#"\\""#)
        .replace('$', r"\\$")
        .replace('`', r"\\`")
        .replace('%', "%%");
    fs::write(
        entry,
        format!(
            "[Desktop Entry]\nType=Application\nName=Lattice\nIcon=lattice\nExec=\"{program}\" {argument}\n"
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn a_process_and_its_children_are_known() {
        let own = std::process::id();
        assert!(is_running(own));
        let mut child = Command::new("sleep").arg("60").spawn().unwrap();
        assert!(has_children(own));
        assert_eq!(stat(child.id()).unwrap().parent, own);
        end(child.id());
        assert!(!child.wait().unwrap().success());
        assert!(!is_running(child.id()));
    }

    #[test]
    fn a_listening_port_names_its_process() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        assert_eq!(listeners().get(&port), Some(&std::process::id()));
    }

    #[test]
    fn dates_follow_the_calendar() {
        let (year, month, day) = date_in(0);
        assert!(year > 2025 && (1..=12).contains(&month) && (1..=31).contains(&day));
        assert!(date_in(1) > date_in(0) && date_in(40) > date_in(1));
        assert_eq!(format!("{:x?}", &sha256(b"abc")[..3]), "[ba, 78, 16]");
    }
}
