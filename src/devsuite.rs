use crate::files;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs::{self, File};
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
    #[serde(default, deserialize_with = "problem_text")]
    pub problem: Option<String>,
}

fn problem_text<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(from)? {
        Value::String(text) => Some(text),
        Value::Object(fields) => fields
            .get("text")
            .and_then(Value::as_str)
            .map(str::to_owned),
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
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
struct ConsoleState {
    services: Vec<Service>,
    #[serde(default)]
    infra: Vec<Dependency>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Suite {
    pub console: Option<String>,
    pub services: Vec<Service>,
    pub infra: Vec<Dependency>,
    pub problem: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Start,
    Stop,
    Restart,
}

impl Action {
    pub fn key(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
        }
    }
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

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(4)))
        .build()
        .into()
}

pub fn read(suite: &Path, cache: &Path) -> Suite {
    let mut problem = None;
    if let Some(session) = session(suite) {
        let state = agent()
            .get(format!("{}/api/state", session.url.trim_end_matches('/')))
            .header("X-Dev-Env-Token", &session.token)
            .call()
            .and_then(|mut response| response.body_mut().read_json::<ConsoleState>());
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
        console: None,
        services,
        infra: Vec::new(),
        problem,
    }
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
    if services.is_empty() || services.iter().any(|name| name.trim().is_empty()) {
        return Err("Choose at least one service".to_owned());
    }
    let names = services.join(",");
    match session(suite) {
        Some(session) => {
            agent()
                .post(format!(
                    "{}/api/activities",
                    session.url.trim_end_matches('/')
                ))
                .header("X-Dev-Env-Token", &session.token)
                .header("X-Dev-Env-Client", "lattice")
                .send_json(json!({
                    "command": action.key(),
                    "name": names,
                    "commandLine": format!("dev {} {names}", action.key()),
                }))
                .map_err(|error| format!("The dev suite refused: {error}"))?;
        }
        None => run_script(suite, action, &names).map_err(|error| error.to_string())?,
    }
    Ok(())
}

fn run_script(suite: &Path, action: Action, names: &str) -> io::Result<()> {
    let logs = suite.join(r"logs\activity");
    fs::create_dir_all(&logs)?;
    let id = format!(
        "lattice-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
    );
    let output = File::create(logs.join(format!("{id}.log")))?;
    Command::new("powershell.exe")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(suite.join("dev.ps1"))
        .args([action.key(), names])
        .env("DEV_ENV_ACTIVITY_ID", &id)
        .env("DEV_ENV_ACTIVITY_SOURCE", "lattice")
        .stdin(Stdio::null())
        .stderr(output.try_clone()?)
        .stdout(output)
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .map(drop)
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
        assert_eq!(state.services[0].problem.as_deref(), Some("Port is taken"));
        assert_eq!(state.services[0].branch, None);
        assert_eq!(state.services[1].branch.as_deref(), Some("main"));
        assert!(!format!("{state:?}").contains("secret"));
    }
}
