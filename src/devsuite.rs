use crate::files;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{CloseHandle, NO_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP_STATE_LISTEN, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID,
    TCP_TABLE_OWNER_PID_LISTENER,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

const LOG_TAIL: u64 = 512 * 1024;
const SHARE_ALL: u32 = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ServiceState {
    Running,
    Starting,
    Outside,
    Stopped,
    Crashed,
}

impl ServiceState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Running => "Running",
            Self::Starting => "Starting",
            Self::Outside => "Running outside",
            Self::Stopped => "Stopped",
            Self::Crashed => "Crashed",
        }
    }

    pub fn is_up(self) -> bool {
        matches!(self, Self::Running | Self::Starting | Self::Outside)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Service {
    pub name: String,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub about: String,
    pub port: Option<u16>,
    pub url: Option<String>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, deserialize_with = "text_or_nothing")]
    pub branch: Option<String>,
    pub state: ServiceState,
    #[serde(default)]
    pub needs_restart: bool,
    #[serde(default, deserialize_with = "problem_of")]
    pub problem: Option<Problem>,
    #[serde(default, deserialize_with = "text_or_nothing")]
    pub repo: Option<String>,
    #[serde(default, deserialize_with = "text_or_nothing")]
    pub command: Option<String>,
    #[serde(default, deserialize_with = "text_or_nothing")]
    pub folder: Option<String>,
    #[serde(default, deserialize_with = "text_or_nothing")]
    pub dir: Option<String>,
    #[serde(default)]
    pub on_worktree: bool,
    #[serde(default)]
    pub watched: bool,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default, deserialize_with = "text_or_nothing")]
    pub started_at: Option<String>,
    #[serde(default)]
    pub outside: Option<Outside>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Outside {
    #[serde(default)]
    pub name: String,
    pub pid: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Problem {
    pub text: String,
    pub fix: Option<String>,
    pub key: Option<String>,
}

fn problem_of<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<Problem>, D::Error> {
    Ok(match Value::deserialize(from)? {
        Value::String(text) => Some(Problem {
            text,
            ..Problem::default()
        }),
        fields @ Value::Object(_) => serde_json::from_value(fields).ok(),
        _ => None,
    })
}

fn text_or_nothing<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(from)? {
        Value::String(text) if !text.is_empty() => Some(text),
        _ => None,
    })
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Dependency {
    pub name: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub up: bool,
    #[serde(default)]
    pub address: Option<String>,
    #[serde(default)]
    pub logs: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Setting {
    pub key: String,
    pub value: String,
    pub options: Vec<String>,
    pub about: Option<String>,
    pub choices: Option<BTreeMap<String, String>>,
    pub from_environment: bool,
    pub group: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EnvKey {
    pub key: String,
    pub about: Option<String>,
    pub secret: bool,
    pub set: bool,
    pub value: Option<String>,
    pub from_environment: bool,
    pub required: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Link {
    pub label: String,
    pub url: String,
    pub up: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Activity {
    pub id: String,
    pub command: String,
    #[serde(deserialize_with = "text_or_nothing")]
    pub name: Option<String>,
    #[serde(deserialize_with = "text_or_nothing")]
    pub command_line: Option<String>,
    pub title: String,
    pub source: String,
    pub state: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub exit_code: Option<i64>,
    pub cancellable: bool,
}

impl Activity {
    pub fn pending(&self) -> bool {
        matches!(self.state.as_str(), "running" | "queued")
    }

    pub fn again(&self) -> Option<Action> {
        Action::from_key(&self.command).filter(|action| {
            !self.pending() && !matches!(action, Action::InfraReset | Action::DbReset)
        })
    }

    pub fn names(&self, service: &str) -> bool {
        self.name
            .as_deref()
            .is_some_and(|names| names.split(',').any(|name| name == service))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Event {
    pub id: u64,
    pub r#type: String,
    pub message: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Server {
    commands: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
struct ConsoleState {
    services: Vec<Service>,
    #[serde(default)]
    infra: Vec<Dependency>,
    #[serde(default)]
    server: Server,
    #[serde(default)]
    settings: Vec<Setting>,
    #[serde(default)]
    env: Vec<EnvKey>,
    #[serde(default)]
    links: Vec<Link>,
    #[serde(default)]
    problems: Vec<Problem>,
    #[serde(default)]
    activities: Vec<Activity>,
    #[serde(default)]
    selected: Vec<String>,
    #[serde(default)]
    events: Vec<Event>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Suite {
    pub console: Option<String>,
    pub services: Vec<Service>,
    pub infra: Vec<Dependency>,
    pub commands: Vec<String>,
    pub settings: Vec<Setting>,
    pub env: Vec<EnvKey>,
    pub links: Vec<Link>,
    pub problems: Vec<Problem>,
    pub activities: Vec<Activity>,
    pub selected: Vec<String>,
    pub events: Vec<Event>,
    pub problem: Option<String>,
}

impl Suite {
    pub fn working(&self, service: &str) -> bool {
        self.activities
            .iter()
            .any(|activity| activity.pending() && activity.names(service))
    }

    pub fn can(&self, command: &str) -> bool {
        self.commands.iter().any(|known| known == command)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Start,
    Stop,
    Restart,
    Select,
    Enable,
    Disable,
    Setup,
    DownloadModels,
    Exec,
    Worktree,
    InfraUp,
    InfraDown,
    InfraReset,
    DbMigrate,
    DbReset,
}

impl Action {
    pub fn key(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
            Self::Select => "select",
            Self::Enable => "enable",
            Self::Disable => "disable",
            Self::Setup => "setup",
            Self::DownloadModels => "download-models",
            Self::Exec => "exec",
            Self::Worktree => "worktree",
            Self::InfraUp => "infra-up",
            Self::InfraDown => "infra-down",
            Self::InfraReset => "infra-reset",
            Self::DbMigrate => "db-migrate",
            Self::DbReset => "db-reset",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        [
            Self::Start,
            Self::Stop,
            Self::Restart,
            Self::Select,
            Self::Enable,
            Self::Disable,
            Self::Setup,
            Self::DownloadModels,
            Self::Exec,
            Self::Worktree,
            Self::InfraUp,
            Self::InfraDown,
            Self::InfraReset,
            Self::DbMigrate,
            Self::DbReset,
        ]
        .into_iter()
        .find(|action| action.key() == key)
    }

    fn may_cover_everything(self) -> bool {
        !matches!(
            self,
            Self::Select | Self::Enable | Self::Disable | Self::Exec | Self::Worktree
        )
    }
}

#[derive(Debug, PartialEq)]
struct Order {
    action: Action,
    names: Option<String>,
    line: Option<String>,
}

fn order(action: Action, services: &[String], line: Option<&str>) -> Result<Order, String> {
    if services.is_empty() || services.iter().any(|name| name.trim().is_empty()) {
        return Err("Choose at least one service".to_owned());
    }
    let line = line.map(str::trim).filter(|line| !line.is_empty());
    if matches!(action, Action::Exec | Action::Worktree) && line.is_none() {
        return Err("Say what to run".to_owned());
    }
    Ok(Order {
        action,
        names: Some(services.join(",")),
        line: line.map(str::to_owned),
    })
}

fn everything(action: Action) -> Result<Order, String> {
    if !action.may_cover_everything() {
        return Err("Choose at least one service".to_owned());
    }
    Ok(Order {
        action,
        names: None,
        line: None,
    })
}

pub fn fix(text: &str) -> Option<(Action, Option<String>, Option<String>)> {
    let mut words = text.split_whitespace();
    let action = Action::from_key(words.next()?)?;
    let name = words.next().map(str::to_owned);
    let line = words.collect::<Vec<_>>().join(" ");
    Some((action, name, (!line.is_empty()).then_some(line)))
}

#[derive(Deserialize)]
struct Session {
    url: String,
    token: String,
    pid: u32,
}

pub fn is_suite(folder: &Path) -> bool {
    folder.join("dev.ps1").is_file() && folder.join("console").is_dir()
}

pub fn locate(folders: &[PathBuf]) -> Option<PathBuf> {
    let mut roots = folders
        .iter()
        .flat_map(|folder| folder.ancestors().take(3))
        .filter(|folder| folder.parent().is_some())
        .map(Path::to_owned)
        .collect::<Vec<_>>();
    roots.sort();
    roots.dedup();
    roots.iter().find_map(|root| search(root, 2))
}

fn search(folder: &Path, depth: usize) -> Option<PathBuf> {
    if is_suite(folder) {
        return Some(folder.to_owned());
    }
    if depth == 0 {
        return None;
    }
    files::list(folder)
        .ok()?
        .into_iter()
        .filter(|item| item.folder && !item.quiet && !item.name.starts_with('.'))
        .find_map(|item| search(&item.path, depth - 1))
}

fn alive(pid: u32) -> bool {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return false;
        }
        CloseHandle(process);
        true
    }
}

fn session(suite: &Path) -> Option<Session> {
    let session: Session =
        serde_json::from_slice(&fs::read(suite.join(".console-session.json")).ok()?).ok()?;
    alive(session.pid).then_some(session)
}

impl Session {
    fn at(&self, path: &str) -> String {
        format!("{}/{path}", self.url.trim_end_matches('/'))
    }

    fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T, ureq::Error> {
        agent()
            .get(self.at(path))
            .header("X-Dev-Env-Token", &self.token)
            .call()
            .and_then(|mut response| response.body_mut().read_json::<T>())
    }

    fn send(&self, method: &str, path: &str, body: Value) -> Result<(), String> {
        let url = self.at(path);
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .http_status_as_error(false)
            .build()
            .into();
        let request = match method {
            "PUT" => agent.put(url),
            _ => agent.post(url),
        };
        let mut response = request
            .header("X-Dev-Env-Token", &self.token)
            .header("X-Dev-Env-Client", "lattice")
            .send_json(body)
            .map_err(|error| format!("The dev suite console did not answer: {error}"))?;
        if response.status().is_success() {
            return Ok(());
        }
        let why = response
            .body_mut()
            .read_json::<Value>()
            .ok()
            .and_then(|body| body["error"].as_str().map(str::to_owned))
            .unwrap_or_else(|| response.status().to_string());
        Err(format!("The dev suite refused: {why}"))
    }
}

fn console(suite: &Path) -> Result<Session, String> {
    session(suite).ok_or_else(|| "The dev suite console is not running".to_owned())
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(4)))
        .build()
        .into()
}

pub fn read(suite: &Path, cache: &Path) -> Suite {
    let mut problem = None;
    if let Some(session) = session(suite) {
        let state = session.get::<ConsoleState>("api/state");
        match state {
            Ok(state) => {
                let _ = fs::write(
                    cache,
                    serde_json::to_vec(&state.services).unwrap_or_default(),
                );
                return Suite {
                    console: Some(session.url),
                    services: state.services,
                    infra: state.infra,
                    commands: state.server.commands,
                    settings: state.settings,
                    env: without_secrets(state.env),
                    links: state.links,
                    problems: state.problems,
                    activities: state.activities,
                    selected: state.selected,
                    events: state.events,
                    problem: None,
                };
            }
            Err(error) => problem = Some(format!("The dev suite console did not answer: {error}")),
        }
    }
    let mut services: Vec<Service> = fs::read(cache)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let listening = listeners();
    for service in &mut services {
        let process = fs::read_to_string(suite.join("pids").join(format!("{}.pid", service.name)))
            .ok()
            .and_then(|pid| pid.trim().parse().ok());
        service.state = state_of(
            process.map(alive),
            service
                .port
                .is_some_and(|port| listening.contains_key(&port)),
        );
        service.needs_restart = false;
        service.problem = None;
    }
    Suite {
        services,
        problem,
        ..Suite::default()
    }
}

fn without_secrets(mut keys: Vec<EnvKey>) -> Vec<EnvKey> {
    for key in keys.iter_mut().filter(|key| key.secret) {
        key.value = None;
    }
    keys
}

fn state_of(process: Option<bool>, listening: bool) -> ServiceState {
    match (process, listening) {
        (Some(true), true) => ServiceState::Running,
        (Some(true), false) => ServiceState::Starting,
        (_, true) => ServiceState::Outside,
        (Some(false), false) => ServiceState::Crashed,
        (None, false) => ServiceState::Stopped,
    }
}

fn listeners() -> HashMap<u16, u32> {
    let mut found = HashMap::new();
    for (family, row) in [
        (AF_INET, size_of::<MIB_TCPROW_OWNER_PID>()),
        (AF_INET6, size_of::<MIB_TCP6ROW_OWNER_PID>()),
    ] {
        let mut size = 0;
        let mut table = Vec::<u32>::new();
        loop {
            let result = unsafe {
                GetExtendedTcpTable(
                    table.as_mut_ptr().cast(),
                    &mut size,
                    0,
                    family.into(),
                    TCP_TABLE_OWNER_PID_LISTENER,
                    0,
                )
            };
            if result == NO_ERROR || table.len() * 4 >= size as usize {
                break;
            }
            table.resize(size as usize / 4 + 64, 0);
            size = (table.len() * 4) as u32;
        }
        let Some(&count) = table.first() else {
            continue;
        };
        for index in 0..count as usize {
            let start = unsafe { table.as_ptr().cast::<u8>().add(4 + index * row) };
            let (state, port, pid) = unsafe {
                if family == AF_INET {
                    let row = start.cast::<MIB_TCPROW_OWNER_PID>().read_unaligned();
                    (row.dwState, row.dwLocalPort, row.dwOwningPid)
                } else {
                    let row = start.cast::<MIB_TCP6ROW_OWNER_PID>().read_unaligned();
                    (row.dwState, row.dwLocalPort, row.dwOwningPid)
                }
            };
            if state == MIB_TCP_STATE_LISTEN as u32 {
                found.insert((port as u16).swap_bytes(), pid);
            }
        }
    }
    found
}

pub fn act(suite: &Path, action: Action, services: &[String]) -> Result<(), String> {
    send(suite, order(action, services, None)?)
}

pub fn act_with(suite: &Path, action: Action, name: &str, line: &str) -> Result<(), String> {
    send(suite, order(action, &[name.to_owned()], Some(line))?)
}

pub fn act_on_everything(suite: &Path, action: Action) -> Result<(), String> {
    send(suite, everything(action)?)
}

fn send(suite: &Path, order: Order) -> Result<(), String> {
    match session(suite) {
        Some(session) => session.send("POST", "api/activities", request(&order)),
        None => run_script(suite, &order).map_err(|error| error.to_string()),
    }
}

pub fn apply_fix(suite: &Path, text: &str) -> Result<(), String> {
    let (action, name, line) =
        fix(text).ok_or_else(|| format!("Lattice does not know how to run {text}"))?;
    match (name, line) {
        (None, _) => act_on_everything(suite, action),
        (Some(name), None) => act(suite, action, &[name]),
        (Some(name), Some(line)) => act_with(suite, action, &name, &line),
    }
}

pub fn millis(time: &str) -> Option<u64> {
    let number = |from: usize, to: usize| time.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let year = year - i64::from(month <= 2);
    let days = year / 400 * 146_097 + (year % 400) * 365 + (year % 400) / 4 - (year % 400) / 100
        + (153 * ((month + 9) % 12) + 2) / 5
        + day
        - 1
        - 719_468;
    let seconds = days * 86_400 + number(11, 13)? * 3_600 + number(14, 16)? * 60 + number(17, 19)?;
    u64::try_from(seconds * 1_000).ok()
}

pub fn env_files(suite: &Path) -> Vec<PathBuf> {
    let mut found = [suite.join(".env")]
        .into_iter()
        .filter(|file| file.is_file())
        .collect::<Vec<_>>();
    let mut others = fs::read_dir(suite.join("envs"))
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|end| end == "env"))
        .collect::<Vec<_>>();
    others.sort();
    found.append(&mut others);
    found
}

fn request(order: &Order) -> Value {
    let mut body = json!({"command": order.action.key()});
    if let Some(names) = &order.names {
        body["name"] = json!(names);
    }
    if let Some(line) = &order.line {
        body["commandLine"] = json!(line);
    }
    body
}

fn arguments(order: &Order) -> Vec<String> {
    [
        Some(order.action.key().to_owned()),
        order.names.clone(),
        order.line.clone(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn powershell(suite: &Path, script: &str) -> Command {
    let mut command = Command::new("powershell.exe");
    command
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(suite.join(script));
    command
}

fn run_script(suite: &Path, order: &Order) -> io::Result<()> {
    let logs = suite.join(r"logs\activity");
    fs::create_dir_all(&logs)?;
    let id = format!(
        "lattice-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
    );
    let log = logs.join(format!("{id}.log"));
    let output = File::create(&log)?;
    let status = powershell(suite, "dev.ps1")
        .args(arguments(order))
        .env("DEV_ENV_ACTIVITY_ID", &id)
        .env("DEV_ENV_ACTIVITY_SOURCE", "lattice")
        .stdin(Stdio::null())
        .stderr(output.try_clone()?)
        .stdout(output)
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
        .status()?;
    if status.success() {
        return Ok(());
    }
    Err(io::Error::other(format!(
        r".\dev.ps1 {} failed with exit code {}. Its output is in {}",
        arguments(order).join(" "),
        status.code().unwrap_or_default(),
        log.display()
    )))
}

pub fn start_console(suite: &Path) -> Result<(), String> {
    powershell(suite, "dev.ps1")
        .arg("console")
        .env(
            "DEV_ENV_CONSOLE_TOKEN",
            format!(
                "{:016x}{:016x}",
                RandomState::new().hash_one(0),
                RandomState::new().hash_one(1)
            ),
        )
        .env("DEV_ENV_CONSOLE_OWNER", std::process::id().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .map(drop)
        .map_err(|error| format!("The console could not start: {error}"))
}

pub fn stop_console(suite: &Path) -> Result<(), String> {
    console(suite)?.send("POST", "api/shutdown", json!({}))
}

pub fn set_setting(suite: &Path, key: &str, value: &str) -> Result<(), String> {
    console(suite)?.send("PUT", "api/settings", json!({"key": key, "value": value}))
}

pub fn set_env(suite: &Path, key: &str, value: &str) -> Result<(), String> {
    console(suite)?.send("PUT", "api/env", json!({"key": key, "value": value}))
}

pub fn cancel(suite: &Path, activity: &str) -> Result<(), String> {
    console(suite)?.send(
        "POST",
        &format!("api/activities/{activity}/cancel"),
        json!({}),
    )
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Worktree {
    pub path: String,
    pub label: String,
    pub branch: Option<String>,
    pub current: bool,
    pub default: bool,
}

pub fn worktrees(suite: &Path, service: &str) -> Result<Vec<Worktree>, String> {
    #[derive(Deserialize)]
    struct Listed {
        worktrees: Vec<Worktree>,
    }
    console(suite)?
        .get::<Listed>(&format!("api/services/{service}/worktrees"))
        .map(|listed| listed.worktrees)
        .map_err(|error| format!("The worktrees could not be listed: {error}"))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Usage {
    pub cpu: Option<f32>,
    pub memory: u64,
}

pub fn metrics(suite: &Path) -> HashMap<String, Usage> {
    #[derive(Deserialize)]
    struct Measured {
        services: HashMap<String, Usage>,
    }
    session(suite)
        .and_then(|session| session.get::<Measured>("api/metrics").ok())
        .map(|measured| measured.services)
        .unwrap_or_default()
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Output {
    pub text: String,
    pub next: i64,
    pub reset: bool,
}

pub fn activity_output(suite: &Path, activity: &str, from: i64) -> Result<Output, String> {
    console(suite)?
        .get(&format!("api/activities/{activity}/log?from={from}"))
        .map_err(|error| format!("Its output could not be read: {error}"))
}

pub fn command_line(suite: &Path, script: &str, args: &[&str]) -> (String, Vec<String>) {
    let mut all = [
        "-NoLogo",
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
    ]
    .map(str::to_owned)
    .to_vec();
    all.push(suite.join(script).to_string_lossy().into_owned());
    all.extend(args.iter().map(|arg| (*arg).to_owned()));
    ("powershell.exe".to_owned(), all)
}

pub fn restarted(seen: &mut Option<String>, started_at: Option<&str>) -> bool {
    let news = started_at.is_some() && seen.as_deref() != started_at;
    if news {
        *seen = started_at.map(str::to_owned);
    }
    news
}

pub fn log_path(suite: &Path, service: &str) -> PathBuf {
    suite.join("logs").join(format!("{service}.log"))
}

pub fn log_size(suite: &Path, service: &str) -> Option<(usize, usize)> {
    let text = fs::read_to_string(suite.join("logs").join(format!("{service}.size"))).ok()?;
    let mut sides = text.split_whitespace().map(|side| side.parse().ok());
    Some((sides.next()??, sides.next()??))
}

pub fn read_log(path: &Path, from: u64) -> io::Result<(u64, Vec<u8>)> {
    let mut file = fs::OpenOptions::new()
        .read(true)
        .share_mode(SHARE_ALL)
        .open(path)?;
    let size = file.metadata()?.len();
    let start = if from > size { 0 } else { from }.max(size.saturating_sub(LOG_TAIL));
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(size - start).read_to_end(&mut bytes)?;
    Ok((size, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_is_judged_by_its_process_and_its_port() {
        assert_eq!(state_of(Some(true), true), ServiceState::Running);
        assert_eq!(state_of(Some(true), false), ServiceState::Starting);
        assert_eq!(state_of(None, true), ServiceState::Outside);
        assert_eq!(state_of(Some(false), false), ServiceState::Crashed);
        assert_eq!(state_of(None, false), ServiceState::Stopped);
    }

    #[test]
    fn open_ports_are_seen() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        assert_eq!(listeners().get(&port), Some(&std::process::id()));
    }

    #[test]
    fn acting_on_everything_by_accident_is_refused() {
        let nowhere = Path::new(r"C:\nowhere");
        assert!(act(nowhere, Action::Stop, &[]).is_err());
        assert!(act(nowhere, Action::Stop, &[" ".to_owned()]).is_err());
    }

    #[test]
    fn the_console_state_is_read_without_its_connection_details() {
        let state: ConsoleState = serde_json::from_value(json!({
            "services": [{"name": "api", "group": "Core", "port": 1, "state": "running",
                "needsRestart": true, "problem": {"text": "Port is taken", "fix": "x"}, "branch": {}},
                {"name": "web", "port": null, "url": null, "state": "stopped", "branch": "main"}],
            "infra": [{"name": "db", "mode": "docker", "up": true, "connection": "secret"}]
        }))
        .unwrap();
        let problem = state.services[0].problem.as_ref().unwrap();
        assert_eq!(
            (problem.text.as_str(), problem.fix.as_deref()),
            ("Port is taken", Some("x"))
        );
        assert_eq!(state.services[0].branch, None);
        assert_eq!(state.services[1].branch.as_deref(), Some("main"));
        assert!(!format!("{state:?}").contains("secret"));
    }

    #[test]
    fn secret_values_are_dropped_even_if_sent() {
        let keys = without_secrets(vec![EnvKey {
            key: "API_KEY".to_owned(),
            secret: true,
            set: true,
            value: Some("hidden".to_owned()),
            ..EnvKey::default()
        }]);
        assert_eq!(keys[0].value, None);
    }

    #[test]
    fn everything_is_only_sent_when_asked_for_without_a_name() {
        let stop = everything(Action::Stop).unwrap();
        assert_eq!(request(&stop), json!({"command": "stop"}));
        assert_eq!(arguments(&stop), ["stop"]);
        assert!(everything(Action::Select).is_err());
        assert!(everything(Action::Disable).is_err());
        assert!(order(Action::Exec, &["api".to_owned()], Some(" ")).is_err());
        assert_eq!(
            arguments(&order(Action::Exec, &["api".to_owned()], Some("npm test")).unwrap()),
            ["exec", "api", "npm test"]
        );
    }

    #[test]
    fn a_time_from_the_console_is_read() {
        assert_eq!(millis("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(millis("2024-03-01T12:30:45.123Z"), Some(1_709_296_245_000));
        assert_eq!(millis("soon"), None);
    }

    #[test]
    fn a_suggested_fix_is_understood() {
        assert_eq!(
            fix("worktree api default"),
            Some((
                Action::Worktree,
                Some("api".to_owned()),
                Some("default".to_owned())
            ))
        );
        assert_eq!(fix("setup"), Some((Action::Setup, None, None)));
        assert_eq!(fix("format c:"), None);
    }

    #[test]
    fn empty_names_and_command_lines_are_read_as_nothing() {
        let activity: Activity = serde_json::from_value(json!({
            "command": "stop", "name": "api,web", "commandLine": "", "state": "succeeded"
        }))
        .unwrap();
        assert_eq!(activity.name.as_deref(), Some("api,web"));
        assert_eq!(activity.command_line, None);
        let unnamed: Activity =
            serde_json::from_value(json!({"command": "setup", "name": ""})).unwrap();
        assert_eq!(unnamed.name, None);
    }

    #[test]
    fn only_finished_runs_that_delete_nothing_are_run_again() {
        let run = |command: &str, state: &str| {
            Activity {
                command: command.to_owned(),
                state: state.to_owned(),
                ..Activity::default()
            }
            .again()
        };
        assert_eq!(run("select", "succeeded"), Some(Action::Select));
        assert_eq!(run("start", "failed"), Some(Action::Start));
        assert_eq!(run("start", "running"), None);
        assert_eq!(run("infra-reset", "succeeded"), None);
        assert_eq!(run("db-reset", "succeeded"), None);
    }

    #[test]
    fn a_new_start_time_means_the_service_restarted() {
        let mut seen = None;
        assert!(!restarted(&mut seen, None));
        assert!(restarted(&mut seen, Some("1")));
        assert!(!restarted(&mut seen, Some("1")));
        assert!(!restarted(&mut seen, None));
        assert!(restarted(&mut seen, Some("2")));
    }

    #[test]
    fn a_script_that_fails_is_reported_with_its_output() {
        let suite = std::env::temp_dir().join(format!("lattice-failing-{}", std::process::id()));
        fs::create_dir_all(&suite).unwrap();
        fs::write(suite.join("dev.ps1"), "exit 3").unwrap();
        let problem = act(&suite, Action::Start, &["api".to_owned()]).unwrap_err();
        assert!(problem.contains(r".\dev.ps1 start api failed with exit code 3"));
        assert!(problem.contains(r"logs\activity"));
        fs::remove_dir_all(suite).ok();
    }

    #[test]
    fn a_script_without_a_console_is_told_exactly_what_was_asked() {
        let suite = std::env::temp_dir().join(format!("lattice-suite-{}", std::process::id()));
        fs::create_dir_all(&suite).unwrap();
        fs::write(
            suite.join("dev.ps1"),
            "Add-Content (Join-Path $PSScriptRoot 'calls.log') ($args -join ' ')",
        )
        .unwrap();
        act_with(&suite, Action::Worktree, "api", "default").unwrap();
        let calls = suite.join("calls.log");
        for _ in 0..150 {
            if fs::read_to_string(&calls).is_ok_and(|calls| calls.ends_with('\n')) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(
            fs::read_to_string(&calls).unwrap().trim(),
            "worktree api default"
        );
        std::thread::sleep(Duration::from_millis(500));
        fs::remove_dir_all(suite).ok();
    }
}
