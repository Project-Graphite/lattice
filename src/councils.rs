#[cfg_attr(target_os = "linux", path = "linux/councils_process.rs")]
mod process;

use crate::agents::{Agent, Origin, SessionRecord};
use crate::live::{self, Activity, LiveSession};
use crate::mods::{Gathering, Sitter};
use crate::system;
pub use process::Process;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const BEGINS_IN_MS: u64 = 60_000;
const SLACK_MS: u64 = 1_000;
const OVER_KEPT: usize = 6;
const OWN: &str = "lattice";
const AGENTS: [Known; 3] = [
    Known {
        agent: Agent::Claude,
        program: "claude",
        session: "CLAUDE_CODE_SESSION_ID",
        runs: &["-p", "--print"],
        resumes: &["-c", "--continue", "-r", "--resume"],
    },
    Known {
        agent: Agent::Codex,
        program: "codex",
        session: "CODEX_THREAD_ID",
        runs: &["exec", "e", "review"],
        resumes: &["resume"],
    },
    Known {
        agent: Agent::Antigravity,
        program: "agy",
        session: "ANTIGRAVITY_CONVERSATION_ID",
        runs: &["-p", "--print", "--prompt"],
        resumes: &["-c", "--continue", "-r", "--resume", "--conversation"],
    },
];

struct Known {
    agent: Agent,
    program: &'static str,
    session: &'static str,
    runs: &'static [&'static str],
    resumes: &'static [&'static str],
}

impl Known {
    fn runs_a_job(&self, words: &[String]) -> bool {
        words.split_first().is_some_and(|(program, words)| {
            Path::new(program).file_stem() == Some(self.program.as_ref())
                && words
                    .iter()
                    .filter_map(|word| word.split('=').next())
                    .any(|word| self.runs.contains(&word))
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pid: u32,
    started_ms: u64,
    agent: Agent,
    folder: PathBuf,
    caller: String,
    session: Option<String>,
    words: Vec<String>,
    done: bool,
}

impl Job {
    fn is(&self, other: &Self) -> bool {
        (self.pid, self.started_ms) == (other.pid, other.started_ms)
    }

    fn is_resumed(&self) -> bool {
        let known = AGENTS.iter().find(|known| known.agent == self.agent);
        let mut words = self.words.iter().filter_map(|word| word.split('=').next());
        known.is_some_and(|known| words.any(|word| known.resumes.contains(&word)))
    }

    fn told(&self) -> impl Iterator<Item = &str> {
        self.words.iter().filter_map(|word| word.rsplit('=').next())
    }

    fn sitter(&self) -> Sitter {
        Sitter {
            session: self.session.clone(),
            agent: Some(self.agent),
            folder: Some(self.folder.clone()),
            done: self.done,
            ..Sitter::default()
        }
    }

    fn is_here(&self, folder: Option<&PathBuf>) -> bool {
        let plain = |path: &Path| {
            let path = path.components().collect::<PathBuf>();
            system::folded(&path.to_string_lossy())
        };
        folder.is_some_and(|folder| {
            let mut named = self.words.iter().map(Path::new);
            plain(folder) == plain(&self.folder) || named.any(|word| plain(folder) == plain(word))
        })
    }

    fn only_session(
        &self,
        taken: &HashSet<String>,
        live: &[LiveSession],
        records: &[SessionRecord],
    ) -> Option<String> {
        let first_turns = live.iter().filter_map(|session| {
            let resting = matches!(session.activity, Activity::Finished | Activity::Idle);
            let began_ms = (!resting).then_some(session.since_ms);
            Some((&session.id, session.agent?, session.cwd.as_ref(), began_ms))
        });
        let recorded = records.iter().map(|record| {
            let began_ms = record.tally.started_ms;
            let began_ms = began_ms.filter(|_| record.origin == Origin::Headless);
            (&record.id, record.agent, record.cwd.as_ref(), began_ms)
        });
        let sessions = first_turns
            .chain(recorded)
            .filter(|(_, agent, ..)| *agent == self.agent)
            .collect::<Vec<_>>();
        if let Some(id) = self
            .told()
            .find(|word| sessions.iter().any(|(id, ..)| id == word))
        {
            return Some(id.to_owned());
        }
        let from = self.started_ms.saturating_sub(SLACK_MS);
        let begins_in = from..self.started_ms + BEGINS_IN_MS;
        let mut own = sessions
            .into_iter()
            .filter(|(id, agent, folder, began_ms)| {
                *agent != Agent::Claude
                    && !taken.contains(*id)
                    && began_ms.is_some_and(|ms| begins_in.contains(&ms))
                    && self.is_here(*folder)
            })
            .map(|(id, ..)| id)
            .collect::<HashSet<_>>()
            .into_iter();
        own.next().filter(|_| own.next().is_none()).cloned()
    }
}

#[derive(Default)]
pub struct Councils {
    seated: Vec<Council>,
    strangers: Vec<Job>,
}

struct Council {
    jobs: Vec<Job>,
    gathering: Gathering,
}

impl Councils {
    pub fn sit(&self) -> bool {
        self.gatherings().any(|gathering| !gathering.over)
    }

    pub fn gatherings(&self) -> impl Iterator<Item = &Gathering> {
        self.seated.iter().map(|council| &council.gathering)
    }

    pub fn started(&self) -> impl Iterator<Item = (&str, &str)> {
        let jobs = self.seated.iter().flat_map(|council| &council.jobs);
        jobs.filter(|job| !job.is_resumed())
            .filter_map(|job| Some((job.session.as_deref()?, job.caller.as_str())))
    }

    pub fn follow(
        &mut self,
        running: Vec<Job>,
        live: &[LiveSession],
        records: &[SessionRecord],
    ) -> bool {
        let before = self.gatherings().cloned().collect::<Vec<_>>();
        for council in &mut self.seated {
            for job in &mut council.jobs {
                match running.iter().find(|now| now.is(job)) {
                    Some(now) => job.session = job.session.take().or(now.session.clone()),
                    None => job.done = true,
                }
            }
            council.gathering.over = council.jobs.iter().all(|job| job.done);
        }
        let waits = self.seated.iter().flat_map(|council| &council.jobs);
        let waits = waits.filter(|job| job.session.is_none());
        let waits = waits.map(|job| job.started_ms).collect::<Vec<_>>();
        self.strangers.retain(|stranger| {
            running.iter().any(|now| now.is(stranger))
                || waits
                    .iter()
                    .any(|ms| ms.abs_diff(stranger.started_ms) <= BEGINS_IN_MS)
        });
        for job in running {
            self.seat(job, live, records);
        }
        self.name(live, records);
        let mut over = 0;
        self.seated.retain_mut(|council| {
            council.gathering.guests = council.jobs.iter().map(Job::sitter).collect();
            over += usize::from(council.gathering.over);
            !council.gathering.over || over <= OVER_KEPT
        });
        !self.gatherings().eq(&before)
    }

    fn seat(&mut self, mut job: Job, live: &[LiveSession], records: &[SessionRecord]) {
        let known = live.iter().any(|session| session.id == job.caller)
            || records.iter().any(|record| record.id == job.caller);
        let mut seated = self.seated.iter().flat_map(|council| &council.jobs);
        if seated.any(|other| other.is(&job)) {
            return;
        }
        let stranger = self.strangers.iter().position(|other| other.is(&job));
        match stranger {
            Some(at) if known => {
                let session = self.strangers.remove(at).session;
                job.session = job.session.or(session);
            }
            None if !known => return self.strangers.push(job),
            Some(_) => return,
            None => {}
        }
        let sitting = self.seated.iter_mut().find(|council| {
            !council.gathering.over && council.jobs.iter().all(|other| other.caller == job.caller)
        });
        if let Some(council) = sitting {
            council.jobs.push(job);
            return;
        }
        let head = Sitter {
            session: Some(job.caller.clone()),
            ..Sitter::default()
        };
        let council = Council {
            jobs: vec![job],
            gathering: Gathering {
                title: "Council".to_owned(),
                head: Some(head),
                guests: Vec::new(),
                over: false,
            },
        };
        self.seated.insert(0, council);
    }

    fn name(&mut self, live: &[LiveSession], records: &[SessionRecord]) {
        let taken = self
            .seated
            .iter()
            .flat_map(|council| &council.jobs)
            .chain(&self.strangers)
            .filter_map(|job| job.session.clone())
            .collect::<HashSet<_>>();
        let mut unnamed = self
            .seated
            .iter_mut()
            .flat_map(|council| &mut council.jobs)
            .chain(&mut self.strangers)
            .filter(|job| job.session.is_none())
            .collect::<Vec<_>>();
        let only = unnamed
            .iter()
            .map(|job| job.only_session(&taken, live, records))
            .collect::<Vec<_>>();
        for (job, session) in unnamed.iter_mut().zip(&only) {
            if only.iter().filter(|other| *other == session).count() == 1 {
                job.session = session.clone();
            }
        }
    }
}

pub fn jobs(home: &Path) -> Vec<Job> {
    system::lineages(is_agent)
        .iter()
        .filter_map(|lineage| job(home, lineage))
        .collect()
}

pub fn is_agent(name: &str) -> bool {
    agent_of(name).is_some()
}

pub fn agent_of(name: &str) -> Option<Agent> {
    agent_named(name).map(|known| known.agent)
}

fn agent_named(name: &str) -> Option<&'static Known> {
    let name = name.trim_end_matches(".exe");
    AGENTS.iter().find(|known| known.program == name)
}

fn job(home: &Path, lineage: &[(u32, String)]) -> Option<Job> {
    let (pid, name) = lineage.first()?;
    let known = agent_named(name)?;
    if lineage.get(1).is_some_and(|(_, above)| above == name) {
        return None;
    }
    let process = Process::open(*pid)?;
    let words = process.words()?;
    if !known.runs_a_job(&words) {
        return None;
    }
    let session_of = |pid| live::session_of(home, pid);
    let caller = caller(lineage, session_of, |pid| {
        let environment = Process::open(pid).and_then(|process| process.environment());
        sessions_in(&environment.unwrap_or_default())
    });
    Some(Job {
        pid: *pid,
        started_ms: process.started_ms()?,
        agent: known.agent,
        folder: process.folder()?,
        caller: caller.unwrap_or_default(),
        session: session_of(*pid).filter(|_| known.agent == Agent::Claude),
        words,
        done: false,
    })
}

fn sessions_in(environment: &[String]) -> Vec<(Agent, String)> {
    AGENTS
        .iter()
        .filter_map(|known| {
            let session = environment.iter().find_map(|pair| {
                let session = pair.strip_prefix(known.session)?.strip_prefix('=')?;
                (!session.is_empty()).then(|| session.to_owned())
            })?;
            Some((known.agent, session))
        })
        .collect()
}

fn caller(
    lineage: &[(u32, String)],
    session_of: impl Fn(u32) -> Option<String>,
    given: impl Fn(u32) -> Vec<(Agent, String)>,
) -> Option<String> {
    for (above, pair) in lineage.windows(2).enumerate() {
        let ((below, _), (pid, name)) = (&pair[0], &pair[1]);
        if name.trim_end_matches(".exe") == OWN || above == 0 && *name == lineage[0].1 {
            return None;
        }
        let Some(known) = agent_named(name) else {
            continue;
        };
        if known.agent == Agent::Claude {
            return session_of(*pid);
        }
        let mut sessions = given(*below).into_iter();
        return sessions.find_map(|(agent, id)| (agent == known.agent).then_some(id));
    }
    let mut sessions = lineage
        .iter()
        .map(|(pid, _)| given(*pid))
        .find(|sessions| !sessions.is_empty())?;
    let (_, session) = sessions.pop()?;
    sessions.is_empty().then_some(session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::Tally;

    const NOW: u64 = 86_400_000;

    fn words(line: &str) -> Vec<String> {
        line.split(' ').map(str::to_owned).collect()
    }

    fn job(pid: u32, agent: Agent, caller: &str) -> Job {
        Job {
            pid,
            started_ms: NOW,
            agent,
            folder: "/orchard".into(),
            caller: caller.to_owned(),
            session: None,
            words: Vec::new(),
            done: false,
        }
    }

    fn record(id: &str, agent: Agent, folder: &str, started_ms: Option<u64>) -> SessionRecord {
        SessionRecord {
            id: id.to_owned(),
            agent,
            title: id.to_owned(),
            cwd: Some(folder.into()),
            branch: None,
            model: None,
            updated_ms: NOW,
            origin: Origin::Headless,
            archived: false,
            transcript: PathBuf::new(),
            tally: Tally {
                started_ms,
                ..Tally::default()
            },
        }
    }

    fn lead() -> SessionRecord {
        record("lead", Agent::Claude, "/orchard", None)
    }

    fn seated(councils: &Councils) -> Vec<(bool, Vec<bool>)> {
        let done = |guests: &[Sitter]| guests.iter().map(|guest| guest.done).collect();
        councils
            .gatherings()
            .map(|gathering| (gathering.over, done(&gathering.guests)))
            .collect()
    }

    fn called(
        lineage: &[(u32, &str)],
        given: impl Fn(u32) -> Vec<(Agent, String)>,
    ) -> Option<String> {
        let lineage = lineage.iter().map(|(pid, name)| (*pid, (*name).to_owned()));
        let session_of = |pid| (pid == 9).then(|| "lead".to_owned());
        caller(&lineage.collect::<Vec<_>>(), session_of, given)
    }

    #[test]
    fn only_an_agent_that_works_on_its_own_is_a_job() {
        let runs = |line: &str| AGENTS.iter().any(|known| known.runs_a_job(&words(line)));
        for line in [
            "/bin/claude.exe -p Prune",
            "codex -c a=b exec Prune",
            "/bin/agy --print=Prune",
        ] {
            assert!(runs(line), "{line}");
        }
        for line in [
            "claude --resume plums",
            "rg -p plums",
            "codex app-server",
            "agy acp",
            "agy usage --output-format json",
        ] {
            assert!(!runs(line), "{line}");
        }
    }

    #[test]
    fn the_nearest_agent_above_a_job_is_its_caller() {
        let nothing = |_| Vec::new();
        let orchard = [(1, "codex.exe"), (2, "pwsh.exe"), (9, "claude.exe")];
        assert_eq!(called(&orchard, nothing).as_deref(), Some("lead"));
        let given = |pid| match pid {
            2 => vec![
                (Agent::Claude, "outer".to_owned()),
                (Agent::Codex, "inner".to_owned()),
            ],
            _ => Vec::new(),
        };
        let nested = [(1, "claude"), (2, "sh"), (3, "codex"), (9, "claude")];
        assert_eq!(called(&nested, given).as_deref(), Some("inner"));
        assert_eq!(called(&nested, nothing), None);
        let launched = [(1, "codex"), (2, "codex"), (3, "sh"), (9, "claude")];
        assert_eq!(called(&launched, nothing), None);
        let own = [(1, "claude"), (2, "lattice"), (3, "sh"), (9, "claude")];
        assert_eq!(called(&own, nothing), None);
    }

    #[test]
    fn a_job_whose_shell_has_gone_still_knows_its_caller() {
        let given = |pid| match pid {
            2 => sessions_in(&words(
                "PATH=/bin CLAUDE_CODE_SESSION_ID=lead CODEX_THREAD_ID=",
            )),
            3 => sessions_in(&words("CLAUDE_CODE_SESSION_ID=outer CODEX_THREAD_ID=inner")),
            _ => Vec::new(),
        };
        let orphan = [(1, "codex"), (2, "timeout")];
        assert_eq!(called(&orphan, given).as_deref(), Some("lead"));
        assert_eq!(called(&[(1, "codex"), (3, "timeout")], given), None);
        assert_eq!(called(&[(1, "codex"), (4, "sh")], given), None);
    }

    #[test]
    fn a_council_sits_until_its_last_guest_is_done() {
        let mut councils = Councils::default();
        let records = [lead()];
        let (first, second) = (job(1, Agent::Codex, "lead"), job(2, Agent::Claude, "lead"));
        assert!(councils.follow(vec![first.clone()], &[], &records));
        assert!(councils.follow(vec![first.clone(), second.clone()], &[], &records));
        assert!(!councils.follow(vec![first, second.clone()], &[], &records));
        assert!(councils.follow(vec![second], &[], &records));
        assert_eq!(seated(&councils), [(false, vec![true, false])]);
        assert!(councils.sit());
        assert!(councils.follow(vec![job(3, Agent::Codex, "lead")], &[], &records));
        assert_eq!(
            seated(&councils),
            [(false, vec![false]), (true, vec![true, true])]
        );
        assert!(councils.follow(Vec::new(), &[], &records));
        assert!(!councils.sit());
    }

    #[test]
    fn a_job_nobody_known_called_is_not_seated() {
        let mut councils = Councils::default();
        assert!(!councils.follow(vec![job(1, Agent::Codex, "stranger")], &[], &[lead()]));
        assert!(seated(&councils).is_empty());
    }

    #[test]
    fn a_guest_gets_its_session_only_when_one_fits() {
        let mut councils = Councils::default();
        let fits = |id: &str| record(id, Agent::Codex, "/orchard", Some(NOW + 300));
        let mut records = vec![
            lead(),
            record("early", Agent::Codex, "/orchard", Some(NOW - 90_000)),
            record("elsewhere", Agent::Codex, "/pond", Some(NOW + 300)),
            record("other", Agent::Antigravity, "/orchard", Some(NOW + 300)),
        ];
        let guests = |councils: &Councils| {
            let guests = councils.gatherings().flat_map(|one| one.guests.clone());
            guests.map(|guest| guest.session).collect::<Vec<_>>()
        };
        let running = vec![job(1, Agent::Codex, "lead")];
        councils.follow(running.clone(), &[], &records);
        assert_eq!(guests(&councils), [None]);
        records.extend([fits("one"), fits("two")]);
        councils.follow(running.clone(), &[], &records);
        assert_eq!(guests(&councils), [None]);
        records.pop();
        let pair = vec![running[0].clone(), job(2, Agent::Codex, "lead")];
        councils.follow(pair, &[], &records);
        assert_eq!(guests(&councils), [None, None]);
        councils.follow(Vec::new(), &[], &records);
        let mut resumed = job(3, Agent::Codex, "lead");
        resumed.words = words("codex exec resume early");
        councils.follow(vec![resumed.clone()], &[], &records);
        assert_eq!(guests(&councils)[0].as_deref(), Some("early"));
        councils.follow(Vec::new(), &[], &records);
        resumed.pid = 4;
        councils.follow(vec![resumed], &[], &records);
        assert_eq!(guests(&councils)[0].as_deref(), Some("early"));
        let mut alone = Councils::default();
        alone.follow(running, &[], &records);
        assert_eq!(guests(&alone), [Some("one".to_owned())]);
    }

    #[test]
    fn who_started_a_job_is_told_only_when_no_other_job_fits() {
        let records = [
            lead(),
            record("early", Agent::Codex, "/orchard", Some(NOW - 90_000)),
            record("one", Agent::Codex, "/orchard", Some(NOW + 300)),
        ];
        let started = |running: Vec<Job>| {
            let mut councils = Councils::default();
            councils.follow(running, &[], &records);
            let told = councils.started();
            told.map(|(job, starter)| (job.to_owned(), starter.to_owned()))
                .collect::<Vec<_>>()
        };
        let own = job(1, Agent::Codex, "lead");
        let told = [("one".to_owned(), "lead".to_owned())];
        assert_eq!(started(vec![own.clone()]), told);
        for caller in ["", "someone gone"] {
            let stranger = job(2, Agent::Codex, caller);
            assert!(started(vec![own.clone(), stranger]).is_empty());
        }
        for line in ["codex exec resume early", "codex exec resume --last"] {
            let mut resumed = own.clone();
            resumed.words = words(line);
            assert!(started(vec![resumed]).is_empty(), "{line}");
        }
        let mut set = own;
        set.words = words("codex exec -c model=x");
        assert_eq!(started(vec![set]), told);
    }

    #[test]
    fn a_job_is_seated_once_its_caller_is_known() {
        let records = [
            record("one", Agent::Codex, "/orchard", Some(NOW + 300)),
            lead(),
        ];
        let mut councils = Councils::default();
        let running = || vec![job(1, Agent::Codex, "lead")];
        councils.follow(running(), &[], &records[..1]);
        assert_eq!(councils.started().count(), 0);
        councils.follow(running(), &[], &records);
        assert!(councils.strangers.is_empty());
        assert_eq!(councils.started().collect::<Vec<_>>(), [("one", "lead")]);
    }
}
