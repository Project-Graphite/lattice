use super::client::Keeper;
use super::proof::{Held, Program};
use crate::agents::{Agent, SessionRecord, accounts, antigravity};
use crate::councils::{Process, agent_of, is_agent};
use crate::terminal::is_an_agents;
use crate::{live, system, wsl};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const CLOSES_WITHIN: Duration = Duration::from_secs(3);
const LOOKS_AGAIN: Duration = Duration::from_millis(100);
const IN_WSL: &str = r"for p in /proc/[0-9]*; do
case $(cat $p/comm) in claude|codex|agy|node) ;; *) continue ;; esac
tr '\0' '\n' < $p/cmdline
ls -l $p/fd
c=$(tr '\0' '\n' < $p/environ | sed -n 's/^CLAUDE_CONFIG_DIR=//p')
cat ${c:-$HOME/.claude}/sessions/${p#/proc/}.json
done 2>/dev/null";

struct Seen<'a> {
    words: Option<&'a [String]>,
    folder: Option<PathBuf>,
    told: Option<String>,
    is_kept: bool,
    is_using: bool,
    is_served: bool,
}

impl Seen<'_> {
    fn runs(&self, session: &SessionRecord) -> bool {
        if session.agent == Agent::Claude
            && let Some(told) = &self.told
        {
            return *told == session.id;
        }
        let is_named = |words: &[String]| {
            let mut words = words.iter().filter_map(|word| word.rsplit('=').next());
            words.any(|word| word == session.id)
        };
        let is_near = || match (&self.folder, &session.cwd) {
            (Some(folder), Some(cwd)) => plain(folder) == plain(cwd),
            _ => true,
        };
        let is_unsure = session.agent != Agent::Codex || self.is_served;
        self.is_using
            || self.words.is_some_and(is_named)
            || self.is_kept && is_unsure && (self.words.is_none() || is_near())
    }
}

fn plain(path: &Path) -> String {
    let path = path.components().collect::<PathBuf>();
    system::folded(&path.to_string_lossy())
}

fn is_a_server(words: &[String]) -> bool {
    ["app-server", "--listen"].map(|wanted| words.iter().any(|word| word == wanted)) == [true; 2]
}

fn kept_open(session: &SessionRecord, home: &Path) -> Vec<PathBuf> {
    let transcript = session.transcript.clone();
    match session.agent {
        Agent::Claude => Vec::new(),
        Agent::Codex => {
            let locks = accounts::codex_home(home).join("thread-writer-locks");
            vec![transcript, locks.join(format!("{}.lock", session.id))]
        }
        Agent::Antigravity => [Some(transcript.clone()), antigravity::database(&transcript)]
            .into_iter()
            .flatten()
            .collect(),
    }
}

fn is_in(lineage: &[(u32, String)], pids: &[u32]) -> bool {
    lineage.iter().any(|(pid, _)| pids.contains(pid))
}

fn found(session: &SessionRecord, home: &Path, kept: &[u32]) -> Option<(Program, bool)> {
    let users = kept_open(session, home);
    let users = users.iter().flat_map(|file| system::users_of(file));
    let users = users.collect::<Vec<_>>();
    let own = std::process::id();
    let programs = system::lineages(is_agent).into_iter().filter(|lineage| {
        let name = lineage.first().map(|(_, name)| name.as_str());
        name.and_then(agent_of) == Some(session.agent)
            && (is_in(lineage, kept) || !is_in(lineage, &[own]))
    });
    let programs = programs.map(|lineage| {
        let process = Process::open(lineage[0].0);
        let words = process.as_ref().and_then(Process::words);
        (lineage, process, words)
    });
    let programs = programs.collect::<Vec<_>>();
    let serves = |pid: u32, words: &Option<Vec<String>>| {
        users.contains(&pid) && words.as_deref().is_some_and(is_a_server)
    };
    let is_served = programs
        .iter()
        .any(|(lineage, _, words)| serves(lineage[0].0, words));
    programs.iter().find_map(|(lineage, process, words)| {
        let (pid, name) = &lineage[0];
        let is_using = users.contains(pid) && !serves(*pid, words);
        let is_part = lineage.get(1).is_some_and(|(_, above)| above == name);
        if is_part && !is_using {
            return None;
        }
        let seen = Seen {
            words: words.as_deref(),
            folder: process.as_ref().and_then(Process::folder),
            told: live::session_of(home, *pid),
            is_kept: is_in(lineage, kept),
            is_using,
            is_served,
        };
        let program = Program::of(*pid).filter(|_| seen.runs(session))?;
        Some((program, seen.is_kept))
    })
}

fn is_in_wsl(distro: &str, id: &str) -> bool {
    let mut look = wsl::command(distro, "/");
    look.args(["sh", "-c", IN_WSL]);
    match wsl::answer(look) {
        Ok(Some((_, said))) => said.contains(id),
        Ok(None) => true,
        Err(_) => false,
    }
}

impl Keeper {
    pub fn runs(&self, session: &SessionRecord, home: &Path) -> io::Result<bool> {
        let mut kept = match self.held() {
            Held::Nothing => Vec::new(),
            Held::Terminals(listed) => {
                let shells = listed.iter().filter(|kept| !is_an_agents(kept));
                shells.map(|kept| kept.pid).collect()
            }
            Held::NoAnswer => return Err(io::ErrorKind::TimedOut.into()),
        };
        kept.extend(self.unreachable());
        let since = Instant::now();
        let inside = session.cwd.as_deref().and_then(wsl::split);
        if let Some((distro, _)) = inside {
            while is_in_wsl(&distro, &session.id) {
                if since.elapsed() > CLOSES_WITHIN {
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        while let Some((program, is_kept)) = found(session, home, &kept) {
            while !is_kept && program.lives() && since.elapsed() < CLOSES_WITHIN {
                std::thread::sleep(LOOKS_AGAIN);
            }
            if is_kept || since.elapsed() >= CLOSES_WITHIN {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{Home, SOON, Shown, typing};
    use super::*;
    use crate::agents::{Origin, Tally};
    use std::fs;
    use std::io::{Write, stdin};
    use std::prelude::v1::test;

    const HOLDS: &str = "LATTICE_TEST_HOLDS";
    const STANDS_IN: &str = "keeper::by_hand::tests::stands_in_for_an_agent";

    fn session(home: &Home, id: &str, agent: Agent) -> SessionRecord {
        let transcript = home.data.join(format!("{id}.jsonl"));
        fs::write(&transcript, "").unwrap();
        SessionRecord {
            id: id.to_owned(),
            agent,
            title: id.to_owned(),
            cwd: Some(home.data.clone()),
            branch: None,
            model: None,
            updated_ms: 0,
            origin: Origin::Terminal,
            archived: false,
            transcript,
            tally: Tally::default(),
        }
    }

    fn stand_in(home: &Home, agent: &str) {
        let copy = home.data.join(format!("{agent}.exe"));
        let own = std::env::current_exe().unwrap();
        fs::hard_link(&own, &copy)
            .or_else(|_| fs::copy(&own, &copy).map(drop))
            .unwrap();
    }

    fn program_of(home: &Home, agent: &str) -> Option<u32> {
        let own = fs::read_to_string(home.data.join("pid")).ok()?;
        let pid = own.parse::<u32>().ok()?;
        let is_it = system::lineage(pid)
            .first()
            .is_some_and(|(_, name)| agent_of(name).is_some() && name.starts_with(agent));
        is_it.then_some(pid)
    }

    #[test]
    fn stands_in_for_an_agent() {
        let Some(file) = std::env::var_os(HOLDS).map(PathBuf::from) else {
            return;
        };
        let mut held = fs::OpenOptions::new().append(true).open(&file).unwrap();
        held.write_all(b"{}\n").unwrap();
        let own = std::process::id().to_string();
        fs::write(file.with_file_name("pid"), own).unwrap();
        stdin().read_line(&mut String::new()).unwrap();
    }

    #[test]
    fn an_agent_typed_into_a_kept_shell_is_found_until_it_is_gone() {
        let home = Home::patient("by-hand");
        stand_in(&home, "codex");
        stand_in(&home, "claude");
        let plum = session(&home, "plum", Agent::Codex);
        let pear = session(&home, "pear", Agent::Codex);
        let gate = session(&home, "gate", Agent::Claude);
        let runs = |session| home.keeper.runs(session, &home.data).unwrap();
        assert!(!runs(&plum));
        let mut start = typing("shell");
        start.cwd = Some(home.data.clone());
        let holds = plum.transcript.to_string_lossy().into_owned();
        start.env.push((HOLDS.to_owned(), holds));
        let shell = home.open("shell", Some(start));
        shell.until("the prompt", Shown::has_prompt);
        let line = &shell.line;
        let types = |agent: &str, more: &str| {
            fs::remove_file(home.data.join("pid")).ok();
            let typed = format!(".\\{agent}.exe {STANDS_IN} {more} --exact --nocapture\r");
            line.input(typed.as_bytes());
            shell.until("the agent", |_| program_of(&home, agent).is_some());
        };

        types("codex", "");
        assert!(runs(&plum));
        assert!(!runs(&pear) && !runs(&gate));
        line.input(b"\r");
        home.until("the end of Codex", |home| {
            program_of(home, "codex").is_none()
        });
        assert!(!runs(&plum));

        types("codex", "pear");
        assert!(runs(&pear));
        line.input(b"\r");
        home.until("the end of Codex", |home| {
            program_of(home, "codex").is_none()
        });

        types("claude", "");
        assert!(runs(&gate));
        let sessions = home.data.join(".claude").join("sessions");
        fs::create_dir_all(&sessions).unwrap();
        let pid = program_of(&home, "claude").unwrap();
        let known = |id: &str| {
            let known = serde_json::json!({"pid": pid, "sessionId": id}).to_string();
            fs::write(sessions.join(format!("{pid}.json")), known).unwrap();
        };
        known("fence");
        assert!(!runs(&gate));
        known("gate");
        assert!(runs(&gate));

        line.let_go();
        home.keeper.goodbye(false);
        std::thread::sleep(2 * SOON);
        assert!(runs(&gate));
        home.keeper.goodbye(true);
        home.until("the keeper's end", |home| !home.keeper.is_there());
        assert!(!runs(&gate));
        home.leave();
    }

    #[test]
    fn an_agent_that_lattice_started_holds_no_other_session() {
        let home = Home::patient("by-hand-started");
        stand_in(&home, "claude");
        let gate = session(&home, "gate", Agent::Claude);
        let mut start = typing("agent");
        start.cwd = Some(home.data.clone());
        let holds = gate.transcript.to_string_lossy().into_owned();
        start.env.push((HOLDS.to_owned(), holds));
        let known = serde_json::json!({"agent": Agent::Claude, "session": "fence"});
        start.note = serde_json::json!({ "tab": known }).to_string();
        let shell = home.open("agent", Some(start));
        shell.until("the prompt", Shown::has_prompt);
        shell
            .line
            .input(format!(".\\claude.exe {STANDS_IN} --exact --nocapture\r").as_bytes());
        shell.until("the agent", |_| program_of(&home, "claude").is_some());
        assert!(!home.keeper.runs(&gate, &home.data).unwrap());
        home.keeper.goodbye(true);
        home.until("the keeper's end", |home| !home.keeper.is_there());
        home.leave();
    }

    #[test]
    fn a_keeper_that_does_not_answer_may_hold_any_session() {
        let home = Home::patient("by-hand-silent");
        let gate = session(&home, "gate", Agent::Claude);
        let held = home.hang();
        assert!(home.keeper.runs(&gate, &home.data).is_err());
        drop(held);
        assert!(!home.keeper.runs(&gate, &home.data).unwrap());
        home.leave();
    }

    #[test]
    fn what_is_not_known_for_certain_counts_only_in_a_kept_shell() {
        let home = Home::patient("by-hand-unsure");
        let words = ["codex".to_owned()];
        let seen = |is_kept, is_served, folder: Option<&Path>| Seen {
            words: Some(&words),
            folder: folder.map(Path::to_owned),
            told: None,
            is_kept,
            is_using: false,
            is_served,
        };
        let here = Some(home.data.as_path());
        let codex = session(&home, "plum", Agent::Codex);
        assert!(!seen(true, false, here).runs(&codex));
        assert!(seen(true, true, here).runs(&codex));
        assert!(!seen(false, true, here).runs(&codex));
        for agent in [Agent::Claude, Agent::Antigravity] {
            let other = session(&home, "gate", agent);
            assert!(seen(true, false, here).runs(&other));
            assert!(seen(true, false, None).runs(&other));
            assert!(!seen(true, false, Some(Path::new("C:/elsewhere"))).runs(&other));
            assert!(!seen(false, false, here).runs(&other));
        }
        home.leave();
    }
}
