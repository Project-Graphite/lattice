use crate::system::{processes, stat};
use std::fs;

pub struct Process {
    pub pid: u32,
    pub parent: u32,
    pub name: String,
}

pub struct Details {
    pub command_line: String,
    pub environment: Vec<(String, String)>,
    pub started_ms: u64,
}

pub fn all() -> Vec<Process> {
    processes()
        .filter_map(|pid| {
            let stat = stat(pid)?;
            Some(Process {
                pid,
                parent: stat.parent,
                name: stat.name.to_ascii_lowercase(),
            })
        })
        .collect()
}

fn fields(pid: u32, file: &str) -> Option<Vec<String>> {
    let text = fs::read(format!("/proc/{pid}/{file}")).ok()?;
    Some(
        String::from_utf8_lossy(&text)
            .split_terminator('\0')
            .map(str::to_owned)
            .collect(),
    )
}

pub fn details(pid: u32) -> Option<Details> {
    let boot = fs::read_to_string("/proc/stat").ok()?;
    let boot = boot
        .lines()
        .find_map(|line| line.strip_prefix("btime "))?
        .parse::<u64>()
        .ok()?;
    let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) } as u64;
    Some(Details {
        command_line: fields(pid, "cmdline")?
            .into_iter()
            .map(|word| {
                if word.contains(char::is_whitespace) {
                    format!("\"{word}\"")
                } else {
                    word
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
        environment: fields(pid, "environ")?
            .iter()
            .filter_map(|pair| pair.split_once('='))
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect(),
        started_ms: boot * 1_000 + stat(pid)?.started * 1_000 / ticks.max(1),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_process_tells_how_it_was_started() {
        let own = std::process::id();
        assert!(all().iter().any(|process| process.pid == own));
        let details = details(own).unwrap();
        assert!(details.command_line.contains("lattice"));
        assert!(
            details
                .environment
                .contains(&("PATH".to_owned(), std::env::var("PATH").unwrap()))
        );
        assert!(details.started_ms > 1_700_000_000_000);
    }
}
