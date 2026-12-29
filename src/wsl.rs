pub mod drive;

use crate::agents::background::{self, Job};
use crate::files;
use crate::live::{self, Activity, LiveSession};
use crate::mailbox::{Mailbox, locked};
use crate::system::{self, Quietly};
use drive::Drive;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf, Prefix};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};
use std::thread::{self, Thread};
use std::time::{Duration, Instant, SystemTime};

const LOOK: Duration = Duration::from_secs(15);
const LOOK_WHILE_AWAY: Duration = Duration::from_secs(120);
const FOLLOW: Duration = Duration::from_secs(2);
const START: Duration = Duration::from_secs(20);
const READ: Duration = Duration::from_secs(45);
const READ_AT_WORK: Duration = Duration::from_secs(5);
const READ_ON_FOCUS: Duration = Duration::from_secs(5);
const ANSWER: Duration = Duration::from_secs(10);
const STARTED: usize = 19;
const PROGRAMS: &str = "wsl";
const SHARES: [&str; 2] = ["wsl.localhost", "wsl$"];
const SWAP: &str = r#"
set -eu
file=$(readlink -f "$1")
lock="$file.lock"
new="$file.$$.lattice-save"
tries=0
until mkdir "$lock" 2>/dev/null; do
    tries=$((tries + 1))
    [ "$tries" -lt 40 ]
    sleep 0.05
done
trap 'rm -f "$new"; rmdir "$lock"' EXIT
cp -p "$file" "$new"
head -c "$2" | cmp -s - "$file"
cat > "$new"
[ "$(wc -c < "$new")" -eq "$3" ]
mv -f "$new" "$file"
"#;

#[derive(Clone, Debug, PartialEq)]
pub struct Distro {
    pub name: String,
    pub running: bool,
    pub home: Option<String>,
    pub generation: u64,
    pub drive: Drive,
    windows_programs: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Agents {
    pub sessions: Vec<LiveSession>,
    pub jobs: Vec<Job>,
}

#[derive(Default)]
struct Followed {
    agents: Agents,
    company: Option<Child>,
    moved_on: Option<Instant>,
}

impl Followed {
    fn read(&mut self, distro: &str, home: &Path) -> bool {
        let mut agents = Agents {
            sessions: live::in_wsl(distro, home),
            jobs: background::read_in_wsl(distro, home),
        };
        for session in &mut agents.sessions {
            let old = self.agents.sessions.iter().find(|old| old.id == session.id);
            session.doing = match old {
                _ if session.activity.goes_on() => None,
                Some(old) if old.since_ms == session.since_ms => old.doing.clone(),
                _ => live::last_words(home, &session.id, session.activity),
            };
        }
        let turns = |agents: &Agents| {
            let sessions = agents.sessions.iter();
            sessions
                .map(|session| (session.id.clone(), session.activity == Activity::Working))
                .collect::<Vec<_>>()
        };
        let turned = turns(&agents) != turns(&self.agents);
        self.agents = agents;
        turned
    }

    fn has_changed_files(&mut self) -> bool {
        let mut sessions = self.agents.sessions.iter();
        let due = sessions.any(|session| session.activity.goes_on())
            && self.moved_on.is_none_or(|at| at.elapsed() >= READ_AT_WORK);
        if due {
            self.moved_on = Some(Instant::now());
        }
        due
    }

    fn runs_something(&self) -> bool {
        !self.agents.sessions.is_empty() || self.agents.jobs.iter().any(|job| job.running)
    }

    fn keep_company(&mut self, distro: &str) {
        if !self.runs_something() {
            self.company = None;
        } else if !self.is_awake() {
            let mut waiting = command(distro, "/");
            waiting
                .arg("cat")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            self.company = waiting.spawn().ok();
        }
    }

    fn is_awake(&mut self) -> bool {
        let company = self.company.as_mut().map(Child::try_wait);
        matches!(company, Some(Ok(None)))
    }

    fn was_left_alone(&mut self) -> bool {
        self.company.is_some() && !self.is_awake()
    }

    fn fall_asleep(&mut self) {
        self.company = None;
        self.agents.sessions.clear();
        for job in &mut self.agents.jobs {
            job.end();
        }
    }
}

pub struct Watched {
    pub changes: Mailbox<()>,
    pub agents: Mailbox<Agents>,
}

static DISTROS: RwLock<Vec<Distro>> = RwLock::new(Vec::new());
static WATCHER: OnceLock<Thread> = OnceLock::new();
static COPIES: OnceLock<PathBuf> = OnceLock::new();
static NUDGED: AtomicBool = AtomicBool::new(false);
static AWAY: AtomicBool = AtomicBool::new(false);
static EXPECTED: Mutex<Option<Instant>> = Mutex::new(None);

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

pub fn is_on_this_pc(path: &Path) -> bool {
    let is_on_a_drive = matches!(
        path.components().next(),
        Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
    );
    cfg!(not(windows)) || is_on_a_drive || split(path).is_some()
}

pub fn is_near(path: &Path, own: &Path) -> bool {
    let is_beside = path.components().next() == own.components().next();
    let is_on_a_disk = is_on_this_pc(path) && split(path).is_none() && !system::is_remote(path);
    path.is_absolute() && (is_beside || is_on_a_disk)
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

pub fn on_a_drive(rest: &str) -> Option<PathBuf> {
    let (drive, rest) = rest.split_once('/').unwrap_or((rest, ""));
    let is_drive = drive.len() == 1 && drive.starts_with(|c: char| c.is_ascii_alphabetic());
    is_drive.then(|| format!(r"{drive}:\{}", rest.replace('/', r"\")).into())
}

pub fn outside(distro: &str, inside: &str) -> PathBuf {
    let on_windows = inside.strip_prefix("/mnt/").and_then(on_a_drive);
    on_windows.unwrap_or_else(|| unc(distro, inside))
}

pub fn joined(folder: &Path, path: &str) -> PathBuf {
    match split(folder) {
        Some((distro, _)) if path.starts_with('/') => outside(&distro, path),
        Some((distro, inside)) => outside(&distro, &format!("{inside}/{path}")),
        None => folder.join(path),
    }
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

pub fn home_of(name: &str) -> Option<(String, PathBuf)> {
    let distro = find(name)?;
    let home = unc(&distro.name, &distro.home?);
    Some((distro.name, home))
}

pub fn is_running(distro: &str, pid: u32, started: Option<&str>) -> bool {
    let stat = fs::read_to_string(unc(distro, &format!("/proc/{pid}/stat")));
    stat.is_ok_and(|stat| is_the_one(&stat, started))
}

fn is_the_one(stat: &str, started: Option<&str>) -> bool {
    let Some((_, fields)) = stat.rsplit_once(") ") else {
        return false;
    };
    !fields.starts_with(['Z', 'X'])
        && started.is_none_or(|started| fields.split(' ').nth(STARTED) == Some(started))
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

pub fn swap(distro: &str, file: &str, from: &[u8], to: &[u8]) -> Result<(), String> {
    let mut swap = command(distro, "/");
    let [before, after] = [from, to].map(|bytes| bytes.len().to_string());
    swap.args(["sh", "-c", SWAP, "sh", file, &before, &after]);
    match answer_to(swap, Some([from, to].concat())) {
        Ok(Some((true, _))) => Ok(()),
        Ok(_) => Err(format!("{file} in {distro} was not changed")),
        Err(problem) => Err(problem.to_string()),
    }
}

pub fn readable(database: &Path) -> PathBuf {
    let (Some(_), Some(copies), Some(name)) = (split(database), COPIES.get(), database.file_name())
    else {
        return database.to_owned();
    };
    let folder = copies.join(format!("{:016x}", files::hashed(database)));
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

pub fn answer(command: Command) -> std::io::Result<Option<(bool, String)>> {
    answer_to(command, None)
}

fn answer_to(
    mut command: Command,
    said: Option<Vec<u8>>,
) -> std::io::Result<Option<(bool, String)>> {
    let mut child = command
        .env("WSL_UTF8", "1")
        .stdin(if said.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .quietly()
        .spawn()?;
    if let Some((mut input, said)) = child.stdin.take().zip(said) {
        thread::spawn(move || input.write_all(&said));
    }
    let asked = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            let mut bytes = Vec::new();
            if let Some(mut out) = child.stdout.take() {
                out.read_to_end(&mut bytes)?;
            }
            return Ok(Some((status.success(), decode(&bytes))));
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

fn running(answered: Option<(bool, String)>, known: Vec<Distro>) -> Vec<String> {
    match answered {
        Some((true, said)) => names(&said),
        Some((false, _)) => Vec::new(),
        None => known
            .into_iter()
            .filter(|distro| distro.running)
            .map(|distro| distro.name)
            .collect(),
    }
}

fn home(distro: &str) -> Option<String> {
    let mut command = command(distro, "/");
    command.args(["printenv", "HOME"]);
    let (went_well, said) = answer(command).ok()??;
    let home = said.trim();
    (went_well && home.starts_with('/')).then(|| home.to_owned())
}

fn look(
    read: &mut Vec<(String, Instant)>,
    wait: Duration,
    asks: bool,
) -> std::io::Result<Vec<Distro>> {
    let all = names(&system::distributions().join("\n"));
    let running = if asks && !all.is_empty() {
        let mut command = Command::new("wsl.exe");
        command.args(["--list", "--quiet", "--running"]);
        running(answer(command)?, distros())
    } else {
        Vec::new()
    };
    Ok(all
        .into_iter()
        .map(|name| {
            let old = find(&name);
            let running = running.contains(&name);
            let last = read.iter().position(|(known, _)| *known == name);
            let was_running = old.as_ref().is_some_and(|old| old.running);
            let due =
                running && (!was_running || last.is_none_or(|at| read[at].1.elapsed() >= wait));
            if due {
                if let Some(at) = last {
                    read.swap_remove(at);
                }
                read.push((name.clone(), Instant::now()));
            }
            let known = old.as_ref().and_then(|old| old.home.clone());
            let home = known.or_else(|| running.then(|| home(&name)).flatten());
            let (mut drive, mut windows_programs) = old
                .as_ref()
                .filter(|old| old.running && running)
                .map(|old| (old.drive.clone(), old.windows_programs.clone()))
                .unwrap_or_default();
            let has_claude = |home: &String| unc(&name, home).join(".claude").is_dir();
            if due && home.as_ref().is_some_and(has_claude) {
                drive = drive::look(&name, drive);
            }
            if due && (!was_running || !windows_programs.is_empty()) {
                windows_programs = drive::windows_programs(&name);
            }
            Distro {
                home,
                drive,
                windows_programs,
                generation: old.map_or(0, |old| old.generation) + u64::from(due),
                running,
                name,
            }
        })
        .collect())
}

fn moved_on(name: &str) {
    if let Ok(mut known) = DISTROS.write()
        && let Some(distro) = known.iter_mut().find(|distro| distro.name == name)
    {
        distro.generation += 1;
    }
}

fn follow(followed: &mut BTreeMap<String, Followed>, looked: bool) -> (Agents, bool) {
    let known = distros();
    followed.retain(|name, _| known.iter().any(|distro| distro.name == *name));
    let mut any_turned = false;
    for distro in known {
        let inside = followed.entry(distro.name.clone()).or_default();
        let awake = if looked {
            distro.running
        } else {
            inside.is_awake()
        };
        match home_of(&distro.name).filter(|_| awake) {
            Some((name, home)) => {
                let turned = inside.read(&name, &home);
                any_turned |= turned;
                if turned || inside.has_changed_files() && !AWAY.load(Ordering::Relaxed) {
                    moved_on(&name);
                }
                inside.keep_company(&name);
            }
            None if looked => inside.fall_asleep(),
            None => {}
        }
    }
    let mut agents = Agents::default();
    for Followed { agents: inside, .. } in followed.values() {
        agents.sessions.extend(inside.sessions.iter().cloned());
        agents.jobs.extend(inside.jobs.iter().cloned());
    }
    (agents, any_turned)
}

pub fn watch(copies: PathBuf) -> Watched {
    let _ = COPIES.set(copies);
    let watched = Watched {
        changes: Mailbox::new(),
        agents: Mailbox::new(),
    };
    if cfg!(any(test, unix)) {
        return watched;
    }
    let (changes, outbox) = (watched.changes.clone(), watched.agents.clone());
    let watching = thread::Builder::new()
        .name("wsl".to_owned())
        .spawn(move || {
            let mut read = Vec::new();
            let mut followed = BTreeMap::<String, Followed>::new();
            let mut told = None;
            let mut looked_at = None::<Instant>;
            let mut asked_at = None::<Instant>;
            let mut programs = Vec::new();
            loop {
                let nudged = NUDGED.swap(false, Ordering::Relaxed);
                let every = if AWAY.load(Ordering::Relaxed) {
                    LOOK_WHILE_AWAY
                } else {
                    LOOK
                };
                let expecting = locked(&EXPECTED).is_some_and(|since| since.elapsed() < START);
                let is_due = nudged
                    || expecting
                    || looked_at.is_none_or(|at| at.elapsed() >= every)
                    || followed.values_mut().any(Followed::was_left_alone);
                if is_due {
                    looked_at = Some(Instant::now());
                    let started = system::named(PROGRAMS);
                    let asks = nudged
                        || expecting
                        || started != programs
                        || asked_at.is_none_or(|at| at.elapsed() >= LOOK_WHILE_AWAY)
                        || distros().iter().any(|distro| distro.running);
                    programs = started;
                    if asks {
                        asked_at = looked_at;
                    }
                    let wait = if nudged { READ_ON_FOCUS } else { READ };
                    let Ok(found) = look(&mut read, wait, asks) else {
                        return outbox.replace(Agents::default());
                    };
                    if found != distros() {
                        if let Ok(mut known) = DISTROS.write() {
                            *known = found;
                        }
                        changes.replace(());
                    }
                }
                let (agents, turned) = follow(&mut followed, is_due);
                if turned {
                    changes.replace(());
                }
                if told.as_ref() != Some(&agents) {
                    outbox.replace(agents.clone());
                    told = Some(agents);
                }
                let follows = expecting || followed.values().any(Followed::runs_something);
                thread::park_timeout(if follows { FOLLOW } else { every });
            }
        });
    match watching {
        Ok(watching) => {
            let _ = WATCHER.set(watching.thread().clone());
        }
        Err(error) => eprintln!("WSL is not watched: {error}"),
    }
    watched
}

pub fn set_away(away: bool) {
    AWAY.store(away, Ordering::Relaxed);
}

pub fn expect_a_session() {
    *locked(&EXPECTED) = Some(Instant::now());
    nudge();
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
        assert_eq!(outside("Ubuntu", "/home/me/project"), project);
        assert_eq!(outside("Ubuntu", "/mnt/wsl"), unc("Ubuntu", "/mnt/wsl"));
        for path in ["/mnt/c/work/app", "/mnt/c/work/app/"] {
            assert_eq!(outside("Ubuntu", path), Path::new(r"C:\work\app"));
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_of_another_pc_is_not_on_this_one() {
        for (folder, is_here) in [
            (r"C:\work", true),
            (r"\\?\C:\work", true),
            (r"\\wsl.localhost\Ubuntu\home\me", true),
            (r"\\?\UNC\wsl$\Ubuntu\home\me", true),
            (r"\\orchard\share\work", false),
            ("//orchard/share/work", false),
            (r"\\orchard", false),
            (r"\\?\UNC\orchard\share\work", false),
            (r"\\.\UNC\orchard\share\work", false),
        ] {
            assert_eq!(is_on_this_pc(Path::new(folder)), is_here, "{folder}");
        }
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

    #[cfg(unix)]
    #[test]
    fn a_file_is_swapped_whole_only_while_it_holds_what_is_expected() {
        use std::os::unix::fs::PermissionsExt;
        let folder = std::env::temp_dir().join(format!("lattice-wsl-swap-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("a.json");
        fs::write(&file, "plum").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        let swap = |from: &str, to: &str| {
            let mut swap = Command::new("sh");
            swap.args(["-c", SWAP, "sh"]).arg(&file);
            swap.args([from, to].map(|text| text.len().to_string()));
            let said = [from, to].concat().into_bytes();
            matches!(answer_to(swap, Some(said)), Ok(Some((true, _))))
        };
        assert!(!swap("pear", "apple"));
        assert_eq!(fs::read_to_string(&file).unwrap(), "plum");
        assert!(swap("plum", "plums and pears"));
        assert_eq!(fs::read_to_string(&file).unwrap(), "plums and pears");
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_process_that_took_an_old_number_is_another_one() {
        let stat = "524 (my (odd) name) S 1 524 524 0 -1 4194560 566 0 0 0 0 0 0 0 20 0 1 0 48720 18075648 1990";
        assert!(is_the_one(stat, Some("48720")));
        assert!(is_the_one(stat, None));
        assert!(!is_the_one(stat, Some("99")));
        assert!(!is_the_one("524 (claude) Z 1 524", None));
        assert!(!is_the_one("", None));
    }

    #[test]
    fn a_list_that_does_not_come_in_time_leaves_what_runs_as_it_was() {
        let known = [("Ubuntu", true), ("Debian", false)].map(|(name, running)| Distro {
            name: name.to_owned(),
            running,
            home: None,
            generation: 0,
            drive: Drive::default(),
            windows_programs: Vec::new(),
        });
        let running = |answered| super::running(answered, known.to_vec());
        assert_eq!(running(None), ["Ubuntu"]);
        assert_eq!(running(Some((true, "Debian\r\n".to_owned()))), ["Debian"]);
        assert!(running(Some((false, "Nothing runs".to_owned()))).is_empty());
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
