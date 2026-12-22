use beacon_core::focus::{self, Desktop, JumpResult};
use beacon_core::{
    AccountSources, ClaudeAgentsLister, ClaudeUsageProber, Config, ControlClient, Core, CoreHandle,
    CoreOptions, Provider, Reply, Request, claude_json_path, claude_projects_dir,
};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows_sys::w;

const HELPER: &str = "beacon-hook.exe";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Files,
    Elsewhere,
    Here,
}

pub struct Host {
    home: PathBuf,
    wanted: AtomicBool,
    deaf: AtomicBool,
    core: Mutex<Option<CoreHandle>>,
}

impl Host {
    pub fn new(home: PathBuf, wanted: bool) -> Arc<Self> {
        Arc::new(Self {
            home,
            wanted: AtomicBool::new(wanted),
            deaf: AtomicBool::new(false),
            core: Mutex::default(),
        })
    }

    pub fn want(&self, wanted: bool) {
        self.wanted.store(wanted, Ordering::SeqCst);
        if !wanted {
            self.finish(CoreHandle::shutdown);
        }
    }

    pub fn listen(&self, listen: bool) {
        self.deaf.store(!listen, Ordering::SeqCst);
    }

    pub fn listens(&self) -> bool {
        !self.deaf.load(Ordering::SeqCst)
    }

    pub fn start(&self) -> Result<(), String> {
        let mut core = self.core.lock().unwrap_or_else(PoisonError::into_inner);
        if core.is_some() || !self.wanted.load(Ordering::SeqCst) || !is_connected(&self.home) {
            return Ok(());
        }
        let started = Config::load(&self.home).and_then(|config| {
            Core::start_with(
                CoreOptions {
                    home: self.home.clone(),
                    lister: Box::new(ClaudeAgentsLister),
                    config,
                    lookout: Some(Box::new(Desktop::default())),
                },
                AccountSources {
                    claude_json: claude_json_path(),
                    prober: Some(Box::new(ClaudeUsageProber::default())),
                    projects_dir: claude_projects_dir(),
                    discover_accounts: true,
                },
            )
        });
        match started {
            Ok(started) => {
                *core = Some(started);
                Ok(())
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            Err(error) => Err(format!("Beacon could not start: {error}")),
        }
    }

    pub fn source(&self) -> Source {
        match *self.core.lock().unwrap_or_else(PoisonError::into_inner) {
            Some(_) => Source::Here,
            None => Source::Elsewhere,
        }
    }

    pub fn stopped(&self) {
        self.finish(CoreHandle::wait);
    }

    fn finish(&self, end: impl FnOnce(CoreHandle) -> io::Result<()>) {
        let core = self
            .core
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(Err(error)) = core.map(end) {
            eprintln!("Beacon did not stop cleanly: {error}");
        }
    }
}

pub fn is_connected(home: &Path) -> bool {
    let bin = home.join("bin");
    bin.join(HELPER).is_file()
        || [Provider::Codex, Provider::Antigravity, Provider::Copilot]
            .iter()
            .any(|provider| bin.join(provider.key()).join(HELPER).is_file())
}

pub fn app_is_open() -> bool {
    let separate = ["LATTICE_DATA", "BEACON_HOME"]
        .iter()
        .all(|name| std::env::var_os(name).is_some());
    if separate {
        return false;
    }
    unsafe {
        let running = OpenMutexW(
            SYNCHRONIZATION_SYNCHRONIZE,
            0,
            w!("com.project-graphite.beacon-sim"),
        );
        !running.is_null() && CloseHandle(running) != 0
    }
}

pub fn ask(home: &Path, request: &Request) -> Result<Reply, String> {
    let reply = ControlClient::connect(home)
        .and_then(|mut client| client.request(request))
        .map_err(|error| format!("Beacon did not answer: {error}"))?;
    if reply.ok {
        Ok(reply)
    } else {
        Err(reply
            .error
            .unwrap_or_else(|| "Beacon refused the request".to_owned()))
    }
}

pub fn show_window(home: &Path, session: &str, prompt: Option<&str>) -> Result<(), String> {
    let session = ask(home, &Request::Snapshot)?
        .snapshot
        .into_iter()
        .flat_map(|snapshot| snapshot.sessions)
        .find(|known| known.session_id == session)
        .ok_or("This session has ended")?;
    let outcome = match prompt {
        Some(prompt) => focus::jump_with_prompt(&session, prompt),
        None => focus::jump(&session),
    }
    .map_err(|error| format!("Its window could not be shown: {error}"))?;
    if outcome.result == JumpResult::NoWindow {
        return Err("This session has no window to show".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn beacon_runs_inside_lattice_once_an_agent_is_connected_and_stops_when_told_to() {
        let home = std::env::temp_dir().join(format!("lattice-beacon-{}", std::process::id()));
        fs::create_dir_all(home.join("bin")).unwrap();
        let host = Host::new(home.clone(), true);
        host.start().unwrap();
        assert_eq!(host.source(), Source::Elsewhere);
        assert!(ask(&home, &Request::Snapshot).is_err());

        fs::write(home.join("bin").join(HELPER), "").unwrap();
        host.start().unwrap();
        assert_eq!(host.source(), Source::Here);
        let second = Host::new(home.clone(), true);
        second.start().unwrap();
        assert_eq!(second.source(), Source::Elsewhere);
        assert!(ask(&home, &Request::Snapshot).unwrap().snapshot.is_some());

        host.want(false);
        assert!(ask(&home, &Request::Snapshot).is_err());
        host.start().unwrap();
        assert_eq!(host.source(), Source::Elsewhere);
        second.start().unwrap();
        assert_eq!(second.source(), Source::Here);
        second.want(false);
        fs::remove_dir_all(home).unwrap();
    }
}
