use crate::system::stat;
use std::fs;
use std::path::PathBuf;

pub struct Process(u32);

impl Process {
    pub fn open(pid: u32) -> Option<Self> {
        Some(Self(pid))
    }

    pub fn started_ms(&self) -> Option<u64> {
        let boot = fs::read_to_string("/proc/stat").ok()?;
        let boot = boot.lines().find_map(|line| line.strip_prefix("btime "))?;
        let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) } as u64;
        Some(boot.parse::<u64>().ok()? * 1_000 + stat(self.0)?.started * 1_000 / ticks)
    }

    pub fn words(&self) -> Option<Vec<String>> {
        self.fields("cmdline")
    }

    pub fn folder(&self) -> Option<PathBuf> {
        fs::read_link(format!("/proc/{}/cwd", self.0)).ok()
    }

    pub fn environment(&self) -> Option<Vec<String>> {
        self.fields("environ")
    }

    fn fields(&self, file: &str) -> Option<Vec<String>> {
        let text = fs::read(format!("/proc/{}/{file}", self.0)).ok()?;
        let text = String::from_utf8_lossy(&text);
        Some(text.split_terminator('\0').map(str::to_owned).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_process_tells_how_it_was_started() {
        let own = Process::open(std::process::id()).unwrap();
        assert_eq!(own.words().unwrap(), std::env::args().collect::<Vec<_>>());
        assert_eq!(own.folder(), std::env::current_dir().ok());
        assert!(own.started_ms().unwrap() > 1_700_000_000_000);
        let path = std::env::var("PATH").unwrap();
        let path = format!("PATH={path}").to_lowercase();
        let environment = own.environment().unwrap();
        assert!(environment.iter().any(|pair| pair.to_lowercase() == path));
    }
}
