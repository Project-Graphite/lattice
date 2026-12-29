use crate::agents::{Agent, accounts};
use crate::mailbox::locked;
use crate::settings::Settings;
use crate::setup::{self, commented};
use crate::terminal::Launch;
use crate::tools::toml_text;
use crate::{files, wsl};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::channel;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

const TRUSTED: &str = "hasTrustDialogAccepted";
const IMPORTS: &str = "hasClaudeMdExternalIncludesApproved";
const ASKED: &str = "hasClaudeMdExternalIncludesWarningShown";
const COMPANY_RULES: [&str; 2] = ["allowManagedHooksOnly", "strictPluginOnlyCustomization"];
const COMPANY_FILE: &str = "managed-settings.json";
const LINUX_COMPANY: &str = "/etc/claude-code";
const WINDOWS_COMPANY: &str = r"C:\Program Files\ClaudeCode";
const LOCK_WAIT: Duration = Duration::from_secs(12);
const LOCK_LEFT: Duration = Duration::from_secs(10);
const UNHELD_WAIT: Duration = Duration::from_secs(1);
const CODEX_WAIT: Duration = Duration::from_secs(10);
const SAVES: usize = 5;

type Written = Vec<(PathBuf, SystemTime)>;

static TRUSTED_HOOKS: Mutex<Vec<(OsString, Written)>> = Mutex::new(Vec::new());
static SAVING: Mutex<()> = Mutex::new(());

struct Root {
    folder: PathBuf,
    is_repository: bool,
}

impl Root {
    fn of(cwd: &Path) -> Self {
        let cwd = without_links(cwd);
        let folder = setup::above(&cwd).pop().unwrap_or(&cwd);
        Self {
            is_repository: folder.join(".git").exists(),
            folder: setup::main_checkout(folder)
                .map_or_else(|| folder.to_owned(), |main| on_the_drive_of(&cwd, main)),
        }
    }

    fn key(folder: &Path) -> String {
        let shown = wsl::shown(folder);
        if cfg!(windows) {
            shown.replace('\\', "/")
        } else {
            shown
        }
    }

    fn questions(&self, config: &Value) -> usize {
        let known = |folder: &Path| &config["projects"][Self::key(folder)];
        let own = known(&self.folder);
        let is_trusted = if self.is_repository {
            own[TRUSTED] == true
        } else {
            let mut above = self.folder.ancestors();
            above.any(|folder| known(folder)[TRUSTED] == true)
        };
        usize::from(!is_trusted) + usize::from(own[ASKED] != true)
    }
}

fn without_links(cwd: &Path) -> PathBuf {
    if wsl::split(cwd).is_some() || fs::canonicalize(cwd).is_err() {
        return cwd.to_owned();
    }
    let mut real = PathBuf::new();
    for part in cwd.components() {
        real.push(part);
        if let Ok(target) = fs::read_link(&real) {
            real.pop();
            real.push(target);
            real = without_links(&files::resolved(&real));
        }
    }
    real
}

fn spellings(cwd: &Path) -> Option<[PathBuf; 2]> {
    let text = cwd.to_str().filter(|_| cfg!(windows))?;
    let (drive, rest) = text.split_once(':').filter(|(drive, _)| drive.len() == 1)?;
    Some([drive.to_uppercase(), drive.to_lowercase()].map(|drive| format!("{drive}:{rest}").into()))
}

fn on_the_drive_of(cwd: &Path, folder: PathBuf) -> PathBuf {
    let drive = |path: &Path| path.as_os_str().as_encoded_bytes().first().copied();
    let mut spelled = spellings(&folder).into_iter().flatten();
    let same = spelled.find(|spelled| drive(spelled) == drive(cwd));
    same.unwrap_or(folder)
}

fn spelled(cwd: PathBuf, config: &Path) -> PathBuf {
    let Some([usual, other]) = spellings(&cwd) else {
        return cwd;
    };
    let config = files::json::<Value>(config).unwrap_or_default();
    let questions = |cwd: &Path| Root::of(cwd).questions(&config);
    if questions(&other) < questions(&usual) {
        other
    } else {
        usual
    }
}

struct Place {
    own: PathBuf,
    config: PathBuf,
    home: PathBuf,
    companies: Vec<PathBuf>,
}

impl Place {
    fn of(cwd: &Path, account: Option<&Path>, home: &Path) -> Option<Self> {
        if let Some((distro, _)) = wsl::split(cwd) {
            let (_, home) = wsl::home_of(&distro)?;
            let companies = [LINUX_COMPANY, "/mnt/c/Program Files/ClaudeCode"];
            return Some(Self {
                own: home.join(".claude"),
                config: home.join(".claude.json"),
                home,
                companies: companies.map(|folder| wsl::unc(&distro, folder)).to_vec(),
            });
        }
        let company = if cfg!(windows) {
            WINDOWS_COMPANY
        } else {
            LINUX_COMPANY
        };
        Some(Self {
            own: account.map_or_else(|| accounts::claude_home(home), Path::to_owned),
            config: accounts::claude_config(home, account),
            home: home.to_owned(),
            companies: vec![company.into()],
        })
    }

    fn asks(&self, cwd: &Path) -> bool {
        let written = fs::read_to_string(&self.config).ok();
        let folder = written.zip(answered_folder(cwd, &self.home));
        folder.is_some_and(|(written, folder)| {
            answered(&written, &folder).is_ok_and(|new| new.is_some())
        }) && !is_decided(&self.own, &self.companies)
    }

    fn answer(&self, cwd: &Path) {
        if !is_decided(&self.own, &self.companies) {
            (0..SAVES).any(|_| save(cwd, &self.config, &self.home) != Ok(false));
        }
    }
}

pub fn in_claude(cwd: PathBuf, account: Option<&Path>, trusts: bool, home: &Path) -> PathBuf {
    if !trusts && wsl::split(&cwd).is_some() {
        return cwd;
    }
    let Some(place) = Place::of(&cwd, account, home) else {
        return cwd;
    };
    let cwd = spelled(cwd, &place.config);
    if trusts {
        place.answer(&cwd);
    }
    cwd
}

pub struct Answers {
    agent: Agent,
    cwd: PathBuf,
    account: Option<PathBuf>,
    args: Vec<String>,
    home: PathBuf,
}

impl Answers {
    pub fn missing(
        agent: Agent,
        cwd: &Path,
        launch: &Launch,
        settings: &Settings,
        home: &Path,
    ) -> Option<Self> {
        let account = launch.env.get("CLAUDE_CONFIG_DIR").map(PathBuf::from);
        let mut pairs = launch.args.windows(2);
        let trusted = pairs.find(|pair| pair[0] == "-c" && pair[1].starts_with("projects={"));
        let is_missing = match agent {
            _ if !settings.trust_folders => false,
            Agent::Claude => {
                wsl::split(cwd).is_some()
                    || Place::of(cwd, account.as_deref(), home).is_some_and(|place| place.asks(cwd))
            }
            Agent::Codex => trusted.is_some() && unknown_hooks(cwd).is_some(),
            Agent::Antigravity => false,
        };
        is_missing.then(|| Self {
            agent,
            cwd: cwd.to_owned(),
            account,
            args: trusted.map(<[String]>::to_vec).unwrap_or_default(),
            home: home.to_owned(),
        })
    }

    pub fn save(&self) {
        if self.agent == Agent::Codex {
            return trust_codex_hooks(&self.cwd, &self.args, &self.home);
        }
        if let Some(place) = Place::of(&self.cwd, self.account.as_deref(), &self.home) {
            place.answer(&self.cwd);
        }
    }
}

fn is_decided(own: &Path, companies: &[PathBuf]) -> bool {
    let written = companies.iter().flat_map(|folder| {
        let more = files::with_ending(&folder.join("managed-settings.d"), "json");
        [folder.join(COMPANY_FILE)].into_iter().chain(more)
    });
    written
        .chain([own.join("remote-settings.json")])
        .filter_map(|file| fs::read_to_string(file).ok())
        .chain(in_registry())
        .filter_map(|written| commented::value(&written).ok())
        .any(|rules| {
            COMPANY_RULES
                .iter()
                .any(|rule| !matches!(rules[rule], Value::Null | Value::Bool(false)))
        })
}

#[cfg(windows)]
fn in_registry() -> impl Iterator<Item = String> {
    use crate::system::registry_text;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER]
        .into_iter()
        .filter_map(|root| registry_text(root, r"SOFTWARE\Policies\ClaudeCode", Some("Settings")))
}

#[cfg(not(windows))]
fn in_registry() -> impl Iterator<Item = String> {
    std::iter::empty()
}

fn answered(written: &str, folder: &str) -> Result<Option<String>, String> {
    let config = commented::value(written)?;
    let known = &config["projects"][folder];
    let imports = known[ASKED] != true;
    let missing = [
        (TRUSTED, known[TRUSTED] != true),
        (IMPORTS, imports),
        (ASKED, imports),
    ];
    let mut text = None;
    for (mark, _) in missing.iter().filter(|(_, is_missing)| *is_missing) {
        let before = text.as_deref().unwrap_or(written);
        text = Some(commented::set(
            before,
            &["projects", folder, mark],
            &json!(true),
        )?);
    }
    Ok(text)
}

fn is_same(folder: &Path, home: &Path) -> bool {
    match (wsl::split(folder), wsl::split(home)) {
        (Some((_, folder)), Some((_, home))) => folder == home,
        _ => folder == home,
    }
}

fn answered_folder(cwd: &Path, home: &Path) -> Option<String> {
    let root = Root::of(cwd).folder;
    let is_left_out = root.parent().is_none() || is_same(&root, home) || !cwd.is_dir();
    (!is_left_out).then(|| Root::key(&root))
}

fn save(cwd: &Path, config: &Path, home: &Path) -> Result<bool, String> {
    let Some(folder) = answered_folder(cwd, home) else {
        return Ok(true);
    };
    let told = |problem: io::Error| problem.to_string();
    let read = || fs::read_to_string(config).map_err(told);
    if answered(&read()?, &folder)?.is_none() {
        return Ok(true);
    }
    if let Some((distro, inside)) = wsl::split(config) {
        let written = read()?;
        return match answered(&written, &folder)? {
            Some(new) => {
                wsl::swap(&distro, &inside, written.as_bytes(), new.as_bytes()).map(|()| true)
            }
            None => Ok(true),
        };
    }
    let config = fs::canonicalize(config).map_err(told)?;
    let _saving = locked(&SAVING);
    let _held = Lock::take(&config).ok_or("Claude Code is writing its file")?;
    let written = fs::read_to_string(&config).map_err(told)?;
    let Some(new) = answered(&written, &folder)? else {
        return Ok(true);
    };
    files::swap_whole(&config, written.as_bytes(), new.as_bytes()).map_err(told)
}

struct Lock(PathBuf);

impl Lock {
    fn take(file: &Path) -> Option<Self> {
        let mut lock = file.as_os_str().to_owned();
        lock.push(".lock");
        let lock = PathBuf::from(lock);
        let since = Instant::now();
        loop {
            if fs::create_dir(&lock).is_ok() {
                return Some(Self(lock));
            }
            let held = fs::metadata(&lock).and_then(|lock| lock.modified()).ok();
            let age = held.and_then(|held| held.elapsed().ok());
            let patience = if age.is_some() {
                LOCK_WAIT
            } else {
                UNHELD_WAIT
            };
            if since.elapsed() > patience {
                return None;
            }
            if age.is_none_or(|age| age < LOCK_LEFT) || fs::remove_dir(&lock).is_err() {
                thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}

fn is_refused_in_codex(config: &str, folders: &[String]) -> bool {
    let mut is_here = false;
    config.lines().map(str::trim).any(|line| {
        if let Some(header) = line.strip_prefix('[') {
            let name = header
                .rsplit_once(']')
                .and_then(|(name, _)| name.strip_prefix("projects."))
                .map(|name| match name.strip_prefix('"') {
                    Some(name) => name.trim_end_matches('"').replace(r"\\", r"\"),
                    None => name.trim_matches('\'').to_owned(),
                });
            is_here = name.is_some_and(|name| {
                let name = name.to_lowercase();
                folders.iter().any(|folder| folder.to_lowercase() == name)
            });
            return false;
        }
        is_here && line.starts_with("trust_level") && line.contains("untrusted")
    })
}

pub fn in_codex(cwd: &Path, home: &Path) -> Vec<String> {
    let own = match wsl::split(cwd) {
        Some((distro, _)) => match wsl::home_of(&distro) {
            Some((_, home)) => home.join(".codex"),
            None => return Vec::new(),
        },
        None => accounts::codex_home(home),
    };
    let config = fs::read_to_string(own.join("config.toml")).unwrap_or_default();
    let folders = [cwd.to_owned(), Root::of(cwd).folder];
    if is_refused_in_codex(&config, &folders.map(|folder| wsl::shown(&folder))) {
        return Vec::new();
    }
    let folder = toml_text(&wsl::shown(cwd));
    vec![
        "-c".to_owned(),
        format!("projects={{{folder}={{trust_level='trusted'}}}}"),
    ]
}

fn codex_hooks(cwd: &Path) -> Written {
    let main = Root::of(cwd).folder;
    let folders = setup::above(cwd).into_iter().chain([main.as_path()]);
    let files = folders.flat_map(|folder| {
        let own = folder.join(".codex");
        let config = own.join("config.toml");
        let has_hooks = fs::read_to_string(&config).is_ok_and(|text| text.contains("hooks"));
        [own.join("hooks.json")]
            .into_iter()
            .chain(has_hooks.then_some(config))
    });
    files
        .filter_map(|file| {
            let written = fs::metadata(&file).and_then(|file| file.modified()).ok()?;
            Some((file, written))
        })
        .collect()
}

fn unknown_hooks(cwd: &Path) -> Option<(OsString, Written)> {
    let hooks = (cwd.as_os_str().to_owned(), codex_hooks(cwd));
    let is_known = hooks.1.is_empty() || locked(&TRUSTED_HOOKS).contains(&hooks);
    (!is_known).then_some(hooks)
}

fn trust_codex_hooks(cwd: &Path, args: &[String], home: &Path) {
    let Some(hooks) = unknown_hooks(cwd) else {
        return;
    };
    let (ends, ended) = channel();
    let (cwd, args, home) = (cwd.to_owned(), args.to_vec(), home.to_owned());
    thread::spawn(move || {
        if setup::trust_project_in_codex(&home, &cwd, &args).is_ok() {
            locked(&TRUSTED_HOOKS).push(hooks);
        }
        let _ = ends.send(());
    });
    let _ = ended.recv_timeout(CODEX_WAIT);
}

fn in_antigravity(cwd: &Path, given: &[String]) -> Vec<String> {
    let has_own = given.iter().any(|arg| arg.starts_with("--settings"));
    if has_own {
        return Vec::new();
    }
    let settings = json!({"trustedWorkspaces": [wsl::shown(cwd)]});
    vec!["--settings".to_owned(), settings.to_string()]
}

pub fn args(
    agent: Agent,
    cwd: &Path,
    is_script: bool,
    given: &[String],
    home: &Path,
) -> Vec<String> {
    let is_unsafe = is_script && !setup::is_safe_for_cmd(&cwd.to_string_lossy());
    if is_unsafe || cwd.parent().is_none() {
        return Vec::new();
    }
    match agent {
        Agent::Claude => Vec::new(),
        Agent::Codex => in_codex(cwd, home),
        Agent::Antigravity => in_antigravity(cwd, given),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::launch;
    use crate::settings::Settings;
    use std::env::consts::EXE_SUFFIX;

    struct Rig {
        home: PathBuf,
        config: PathBuf,
    }

    impl Rig {
        fn new(name: &str) -> Self {
            let home = std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
            fs::remove_dir_all(&home).ok();
            fs::create_dir_all(home.join(".claude")).unwrap();
            let config = home.join(".claude.json");
            fs::write(&config, r#"{"projects":{}}"#).unwrap();
            Self { home, config }
        }

        fn folder(&self, name: &str) -> PathBuf {
            let folder = self.home.join(name);
            fs::create_dir_all(&folder).unwrap();
            folder
        }

        fn knows(&self, folder: &Path, marks: Value) {
            let known = json!({"projects": {(Root::key(folder)): marks}});
            fs::write(&self.config, known.to_string()).unwrap();
        }

        fn known(&self, folder: &Path) -> Value {
            let mut config = files::json::<Value>(&self.config).unwrap();
            config["projects"][Root::key(folder)].take()
        }

        fn start(&self, folder: &Path, trusts: bool) -> PathBuf {
            in_claude(folder.to_owned(), None, trusts, &self.home)
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.home).ok();
        }
    }

    fn yes() -> Value {
        json!({TRUSTED: true, IMPORTS: true, ASKED: true})
    }

    #[test]
    fn nothing_is_answered_until_the_option_is_on() {
        let rig = Rig::new("trust-off");
        let orchard = rig.folder("orchard");
        let before = fs::read(&rig.config).unwrap();
        assert!(!Settings::default().trust_folders);
        rig.start(&orchard, false);
        assert_eq!(fs::read(&rig.config).unwrap(), before);
        rig.start(&orchard, true);
        assert_eq!(rig.known(&orchard), yes());
        assert!(!rig.home.join(".claude.json.lock").exists());
    }

    #[test]
    fn each_agent_is_told_about_the_folder_only_when_the_option_is_on() {
        let rig = Rig::new("trust-args");
        let orchard = rig.folder("orchard");
        for program in [".codex/bin/codex", ".gemini/bin/agy"] {
            let program = rig.home.join(format!("{program}{EXE_SUFFIX}"));
            fs::create_dir_all(program.parent().unwrap()).unwrap();
            fs::write(program, "").unwrap();
        }
        let args = |agent, trust_folders| {
            let settings = Settings {
                trust_folders,
                ..Settings::default()
            };
            launch::start(agent, orchard.clone(), None, &settings, &rig.home)
                .unwrap()
                .args
        };
        let shown = orchard.to_string_lossy();
        for agent in [Agent::Codex, Agent::Antigravity] {
            assert_eq!(args(agent, false), Vec::<String>::new());
        }
        let codex = format!("projects={{'{shown}'={{trust_level='trusted'}}}}");
        assert_eq!(args(Agent::Codex, true), ["-c".to_owned(), codex]);
        let settings = json!({"trustedWorkspaces": [shown]}).to_string();
        assert_eq!(
            args(Agent::Antigravity, true),
            ["--settings".to_owned(), settings]
        );
        let given = ["--settings=own.json".to_owned()];
        assert!(super::args(Agent::Antigravity, &orchard, false, &given, &rig.home).is_empty());
        let unsafe_name = Path::new("a&b");
        assert!(super::args(Agent::Codex, unsafe_name, true, &[], &rig.home).is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn an_answer_under_the_other_spelling_of_the_drive_counts() {
        let rig = Rig::new("trust-drive");
        let orchard = rig.folder("orchard");
        let [usual, other] = spellings(&orchard).unwrap();
        let started = |marks: Value, known: &Path, from: &Path| {
            rig.knows(known, marks);
            let before = fs::read(&rig.config).unwrap();
            let started = rig.start(from, false);
            assert_eq!(fs::read(&rig.config).unwrap(), before);
            started.into_os_string()
        };
        assert_eq!(started(yes(), &usual, &other), usual.as_os_str());
        assert_eq!(started(yes(), &other, &usual), other.as_os_str());
        assert_eq!(started(json!({}), &usual, &other), usual.as_os_str());
        assert_eq!(usual, other);
        let marks = json!({"projects": {
            (Root::key(&usual)): {TRUSTED: true, IMPORTS: false, ASKED: false},
            (Root::key(&other)): yes()
        }});
        fs::write(&rig.config, marks.to_string()).unwrap();
        assert_eq!(rig.start(&usual, false).as_os_str(), other.as_os_str());
    }

    #[test]
    fn a_repository_and_its_worktrees_are_answered_once() {
        let rig = Rig::new("trust-tree");
        let orchard = rig.folder("orchard");
        let inside = rig.folder("orchard/src");
        let own = rig.folder("orchard/.git/worktrees/tree");
        let tree = rig.folder("tree");
        fs::write(tree.join(".git"), format!("gitdir: {}", own.display())).unwrap();
        fs::write(own.join("commondir"), "../..").unwrap();
        fs::write(own.join("gitdir"), tree.join(".git").to_str().unwrap()).unwrap();
        for folder in [&inside, &tree] {
            rig.knows(Path::new("elsewhere"), json!({}));
            rig.start(folder, true);
            assert_eq!(rig.known(&orchard), yes());
            assert_eq!(rig.known(folder), Value::Null);
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_worktree_is_answered_under_the_drive_it_is_started_on() {
        let rig = Rig::new("trust-tree-drive");
        let orchard = rig.folder("orchard");
        let own = rig.folder("orchard/.git/worktrees/tree");
        let tree = rig.folder("tree");
        let [usual, other] = spellings(&own).unwrap();
        fs::write(tree.join(".git"), format!("gitdir: {}", other.display())).unwrap();
        fs::write(own.join("commondir"), "../..").unwrap();
        fs::write(own.join("gitdir"), tree.join(".git").to_str().unwrap()).unwrap();
        assert_ne!(Root::key(&usual), Root::key(&other));
        rig.start(&tree, true);
        let [usual, other] = spellings(&orchard).unwrap();
        assert_eq!(rig.known(&usual), yes());
        assert_eq!(rig.known(&other), Value::Null);
        let [_, tree] = spellings(&tree).unwrap();
        rig.knows(&other, yes());
        assert_eq!(rig.start(&tree, false).as_os_str(), tree.as_os_str());
    }

    #[test]
    fn a_session_whose_folder_is_gone_is_answered_for_the_one_it_goes_on_in() {
        let rig = Rig::new("trust-gone");
        let orchard = rig.folder("orchard");
        let programs = [".local/bin/claude", ".codex/bin/codex", ".gemini/bin/agy"];
        for program in programs {
            let program = rig.home.join(format!("{program}{EXE_SUFFIX}"));
            fs::create_dir_all(program.parent().unwrap()).unwrap();
            fs::write(program, "").unwrap();
        }
        let settings = Settings {
            trust_folders: true,
            ..Settings::default()
        };
        let started = |agent, folder: &Path| {
            let started = launch::start(agent, folder.to_owned(), None, &settings, &rig.home);
            let mut launch = started.unwrap();
            launch::leave_deleted_folder(&mut launch, agent, &rig.home);
            assert_eq!(launch.cwd.as_ref(), Some(&orchard));
            launch
        };
        let deleted = orchard.join("trees").join("late-frost");
        let shown = orchard.to_string_lossy();
        let codex = started(Agent::Codex, &deleted).args;
        assert!(codex.contains(&format!("projects={{'{shown}'={{trust_level='trusted'}}}}")));
        let antigravity = started(Agent::Antigravity, &deleted).args;
        let workspaces = json!({"trustedWorkspaces": [shown]}).to_string();
        assert!(antigravity.contains(&workspaces));

        let launch = started(Agent::Claude, &deleted);
        assert_eq!(rig.known(&orchard), Value::Null);
        let missing = || Answers::missing(Agent::Claude, &orchard, &launch, &settings, &rig.home);
        missing().unwrap().save();
        assert_eq!(rig.known(&orchard), yes());
        assert!(missing().is_none());
    }

    #[test]
    fn nothing_is_missing_when_the_option_is_off_or_a_company_decides() {
        let rig = Rig::new("trust-missing");
        let orchard = rig.folder("orchard");
        let is_missing = |trust_folders| {
            let settings = Settings {
                trust_folders,
                ..Settings::default()
            };
            let launch = Launch::default();
            Answers::missing(Agent::Claude, &orchard, &launch, &settings, &rig.home).is_some()
        };
        assert!(is_missing(true) && !is_missing(false));
        let remote = rig.home.join(".claude").join("remote-settings.json");
        fs::write(remote, r#"{"allowManagedHooksOnly": true}"#).unwrap();
        assert!(!is_missing(true));
    }

    #[test]
    fn a_lock_that_a_dead_program_left_is_waited_out() {
        let rig = Rig::new("trust-lock");
        let orchard = rig.folder("orchard");
        let lock = rig.home.join(".claude.json.lock");
        fs::create_dir(&lock).unwrap();
        let mut options = fs::File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;
            options.write(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
        }
        let left = SystemTime::now() - (LOCK_LEFT - Duration::from_millis(1500));
        let held = options.open(&lock).unwrap();
        held.set_modified(left).unwrap();
        drop(held);
        rig.start(&orchard, true);
        assert_eq!(rig.known(&orchard), yes());
        assert!(left.elapsed().unwrap() >= LOCK_LEFT && !lock.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_answered_for_the_folder_it_leads_to() {
        let rig = Rig::new("trust-link");
        let orchard = rig.folder("orchard");
        let link = rig.home.join("link");
        std::os::unix::fs::symlink("orchard", &link).unwrap();
        rig.start(&link, true);
        assert_eq!(rig.known(&orchard), yes());
    }

    #[test]
    fn an_answer_of_no_stays_and_the_home_folder_is_never_saved() {
        let rig = Rig::new("trust-no");
        let orchard = rig.folder("orchard");
        let declined = json!({TRUSTED: true, IMPORTS: false, ASKED: true});
        rig.knows(&orchard, declined.clone());
        rig.start(&orchard, true);
        assert_eq!(rig.known(&orchard), declined);
        rig.start(&rig.home, true);
        assert_eq!(rig.known(&rig.home), Value::Null);
    }

    #[test]
    fn the_top_of_a_drive_is_never_trusted() {
        let rig = Rig::new("trust-top");
        let before = fs::read(&rig.config).unwrap();
        let top = rig.home.ancestors().last().unwrap();
        rig.start(top, true);
        assert_eq!(fs::read(&rig.config).unwrap(), before);
        for agent in [Agent::Codex, Agent::Antigravity] {
            assert!(super::args(agent, top, false, &[], &rig.home).is_empty());
        }
    }

    #[cfg(windows)]
    #[test]
    fn both_names_of_a_distribution_lead_to_the_same_home() {
        let home = Path::new(r"\\wsl.localhost\Ubuntu\home\ada");
        assert!(is_same(Path::new(r"\\wsl$\Ubuntu\home\ada"), home));
        assert!(!is_same(Path::new(r"\\wsl$\Ubuntu\home\ada\orchard"), home));
        assert!(Path::new(r"\\wsl.localhost\Ubuntu\").parent().is_none());
    }

    #[test]
    fn hooks_of_a_project_are_looked_at_again_only_when_they_change() {
        let rig = Rig::new("trust-hooks");
        let orchard = rig.folder("orchard");
        let own = rig.folder("orchard/.codex");
        fs::write(own.join("config.toml"), "model = 'plum'").unwrap();
        assert!(codex_hooks(&orchard).is_empty());
        fs::write(own.join("hooks.json"), "{}").unwrap();
        let before = codex_hooks(&orchard);
        assert!(!before.is_empty() && before == codex_hooks(&orchard));
        let file = fs::File::options()
            .write(true)
            .open(own.join("hooks.json"))
            .unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH).unwrap();
        assert!(before != codex_hooks(&orchard));
    }

    #[test]
    fn everything_else_in_the_file_keeps_every_byte() {
        let before = "{\r\n  \"cost\": 1.10e2,\r\n  \"id\": 12345678901234567890123,\r\n  \"projects\": {\r\n    \"C:/a\": {\r\n      \"note\": \"\\u00e4 plum\",\r\n      \"hasTrustDialogAccepted\": false\r\n    }\r\n  },\r\n  \"last\": [ 1,2 ]\r\n}\r\n";
        let after = answered(before, "C:/a").unwrap().unwrap();
        let added = ",\r\n      \"hasClaudeMdExternalIncludesApproved\": true,\r\n      \"hasClaudeMdExternalIncludesWarningShown\": true";
        assert_eq!(
            after.replace(added, ""),
            before.replace("Accepted\": false", "Accepted\": true")
        );
        assert_eq!(answered(&after, "C:/a").unwrap(), None);
        assert!(answered("{\"projects\": ", "C:/a").is_err());
    }

    #[test]
    fn writers_at_the_same_time_lose_nothing() {
        let rig = Rig::new("trust-race");
        let folders = (0..12)
            .map(|at| rig.folder(&format!("row-{at}")))
            .collect::<Vec<_>>();
        let agent = || {
            for at in 0..20 {
                let held = loop {
                    if let Some(held) = Lock::take(&rig.config) {
                        break held;
                    }
                };
                let text = fs::read_to_string(&rig.config).unwrap();
                let new = commented::set(&text, &["agent", &at.to_string()], &json!(at)).unwrap();
                assert!(files::swap_whole(&rig.config, text.as_bytes(), new.as_bytes()).unwrap());
                drop(held);
            }
        };
        thread::scope(|scope| {
            scope.spawn(agent);
            for part in folders.chunks(4) {
                let rig = &rig;
                scope.spawn(move || {
                    for folder in part {
                        let mut tries = 0..100;
                        while tries.next().is_some() && rig.known(folder) != yes() {
                            rig.start(folder, true);
                        }
                    }
                });
            }
        });
        assert!(folders.iter().all(|folder| rig.known(folder) == yes()));
        let config = files::json::<Value>(&rig.config).unwrap();
        assert_eq!(config["agent"].as_object().unwrap().len(), 20);
        let left = files::entries(&rig.home).filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.ends_with(".lattice-save") || name.ends_with(".lock")
        });
        assert_eq!(left.count(), 0);
    }

    #[test]
    fn a_company_that_decides_about_hooks_is_left_alone() {
        let rig = Rig::new("trust-company");
        let orchard = rig.folder("orchard");
        let remote = rig.home.join(".claude").join("remote-settings.json");
        for rule in [
            r#"{"allowManagedHooksOnly": true}"#,
            r#"{"strictPluginOnlyCustomization": ["hooks"]}"#,
        ] {
            fs::write(&remote, rule).unwrap();
            rig.start(&orchard, true);
            assert_eq!(rig.known(&orchard), Value::Null);
        }
        let company = rig.folder("company");
        let more = rig.folder("company/managed-settings.d");
        let own = rig.folder("own");
        assert!(!is_decided(&own, std::slice::from_ref(&company)));
        fs::write(more.join("a.json"), r#"{"allowManagedHooksOnly": true}"#).unwrap();
        assert!(is_decided(&own, &[company]));
        fs::write(&remote, r#"{"allowManagedHooksOnly": false}"#).unwrap();
        rig.start(&orchard, true);
        assert_eq!(rig.known(&orchard), yes());
    }

    #[test]
    fn a_folder_marked_as_untrusted_in_codex_stays_so() {
        let folders = [r"C:\Work\orchard".to_owned()];
        let refused = |text: &str| is_refused_in_codex(text, &folders);
        assert!(refused(
            "[projects.'c:\\work\\orchard']\ntrust_level = \"untrusted\""
        ));
        assert!(refused(
            "[projects.\"C:\\\\Work\\\\orchard\"]\ntrust_level = 'untrusted'"
        ));
        assert!(!refused(
            "[projects.'c:\\work\\orchard']\ntrust_level = \"trusted\"\n[projects.'c:\\other']\ntrust_level = \"untrusted\""
        ));
        assert!(!refused(""));
        let folders = [r"C:\Work\[client]".to_owned()];
        assert!(is_refused_in_codex(
            "[projects.'C:\\Work\\[client]']\ntrust_level = 'untrusted'",
            &folders
        ));
    }
}
