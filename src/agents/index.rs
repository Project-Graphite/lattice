use super::limits::{self, Limits};
use super::said::{Listener, Progress};
use super::{Agent, Left, SessionRecord, Tally, accounts, antigravity, claude, codex};
use crate::mailbox::Mailbox;
use crate::{files, wsl};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

pub const FOLDERS_KEPT: usize = 40;
const WORKERS: usize = 4;
const PROJECTS: &str = "projects";
const REPORT_EVERY: Duration = Duration::from_millis(250);
const READ_BUFFER: usize = 1 << 20;
const STARTED_KEPT: i64 = 5_000;
const LISTENS: Duration = Duration::from_secs(1);
const LISTENS_FIRST: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl Usage {
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }
}

impl std::ops::AddAssign for Usage {
    fn add_assign(&mut self, other: Self) {
        self.input += other.input;
        self.output += other.output;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UsageEntry {
    pub id: String,
    pub at_ms: u64,
    pub model: String,
    pub usage: Usage,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UsageRow {
    pub day: i64,
    pub agent: Agent,
    pub model: String,
    pub usage: Usage,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Index {
    pub sessions: Vec<SessionRecord>,
    pub folders: Vec<PathBuf>,
    pub usage: Vec<UsageRow>,
    pub today: i64,
    pub limits: Vec<Limits>,
    pub reading: Option<(usize, usize)>,
    pub said: Progress,
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
struct Look {
    agents: Vec<Agent>,
    open: Option<PathBuf>,
    started: Vec<(String, String)>,
}

pub struct Indexer {
    requests: Sender<Look>,
}

impl Indexer {
    pub fn start(home: PathBuf, database: PathBuf, left: Left) -> (Self, Mailbox<Index>) {
        let (requests, inbox) = mpsc::channel();
        let updates = Mailbox::new();
        let outbox = updates.clone();
        thread::Builder::new()
            .name("index".to_owned())
            .spawn(move || run(&home, &database, left, &inbox, &outbox))
            .expect("the index thread starts");
        (Self { requests }, updates)
    }

    fn look(&self, agents: &[Agent], open: Option<PathBuf>) {
        let agents = agents.to_vec();
        let _ = self.requests.send(Look {
            agents,
            open,
            started: Vec::new(),
        });
    }

    pub fn remember(&self, started: Vec<(String, String)>) {
        let _ = self.requests.send(Look {
            agents: Vec::new(),
            open: None,
            started,
        });
    }

    pub fn refresh(&self) {
        self.look(&Agent::ALL, None);
    }

    pub fn refresh_open(&self, transcript: PathBuf) {
        self.look(&Agent::ALL, Some(transcript));
    }

    pub fn refresh_only(&self, agent: Agent) {
        self.look(&[agent], None);
    }

    pub fn refresh_in_wsl(&self) {
        self.look(&[], None);
    }
}

fn run(home: &Path, database: &Path, left: Left, inbox: &Receiver<Look>, outbox: &Mailbox<Index>) {
    let mut library = match Library::open(home.to_owned(), database, left) {
        Ok(library) => library,
        Err(error) => {
            outbox.replace(Index {
                problem: Some(format!("{}: {error}", database.display())),
                ..Index::default()
            });
            return;
        }
    };
    let mut last = Index::default();
    loop {
        let asked = if last.said.unread == 0 {
            inbox.recv().map_err(|_| TryRecvError::Disconnected)
        } else {
            inbox.try_recv()
        };
        if asked == Err(TryRecvError::Disconnected) {
            break;
        }
        let more = std::iter::from_fn(|| inbox.try_recv().ok());
        let (mut agents, mut started) = (Vec::new(), Vec::new());
        for look in asked.iter().cloned().chain(more) {
            agents.extend(look.agents);
            started.extend(look.started);
            look.open.into_iter().for_each(bring_up_to_date);
        }
        let mut next = if asked.is_ok() {
            library
                .remember(started)
                .and_then(|()| library.refresh(&agents, outbox))
                .unwrap_or_else(|error| Index {
                    problem: Some(error.to_string()),
                    ..last.clone()
                })
        } else {
            last.clone()
        };
        library.listen(&mut next, asked.is_ok());
        if next != last {
            outbox.replace(next.clone());
            last = next;
        }
    }
}

struct FileState {
    agent: Agent,
    modified: u64,
    offset: u64,
    head: claude::Head,
}

struct Found {
    path: PathBuf,
    agent: Agent,
    modified: u64,
    size: u64,
}

struct Scanned {
    path: PathBuf,
    file: FileState,
    entries: HashMap<String, UsageEntry>,
    limits: Option<Limits>,
}

#[derive(Default)]
struct Share {
    generation: u64,
    sessions: Vec<SessionRecord>,
    limits: Option<Limits>,
}

struct Library {
    home: PathBuf,
    shares: BTreeMap<String, Share>,
    connection: Connection,
    files: HashMap<PathBuf, FileState>,
    started: HashMap<String, String>,
    codex_limits: Option<Limits>,
    listener: Listener,
    left: Left,
}

fn bring_up_to_date(listed: PathBuf) {
    drop(File::open(listed));
}

impl Library {
    fn open(home: PathBuf, database: &Path, left: Left) -> rusqlite::Result<Self> {
        let connection = Connection::open(database)?;
        connection.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA secure_delete = ON;
             CREATE TABLE IF NOT EXISTS file (
                 path TEXT PRIMARY KEY, agent TEXT NOT NULL, modified INTEGER NOT NULL,
                 offset INTEGER NOT NULL, head TEXT NOT NULL
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS reply (id INTEGER PRIMARY KEY, output INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS usage (
                 hour INTEGER NOT NULL, agent TEXT NOT NULL, model TEXT NOT NULL,
                 input INTEGER NOT NULL, output INTEGER NOT NULL,
                 cache_read INTEGER NOT NULL, cache_write INTEGER NOT NULL,
                 PRIMARY KEY (hour, agent, model)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS started (job TEXT PRIMARY KEY, starter TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS codex_limits (at_ms INTEGER NOT NULL, windows TEXT NOT NULL);",
        )?;
        let files = connection
            .prepare("SELECT path, agent, modified, offset, head FROM file")?
            .query_map([], |row| {
                Ok((
                    PathBuf::from(row.get::<_, String>(0)?),
                    row.get::<_, String>(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get::<_, String>(4)?,
                ))
            })?
            .filter_map(|row| match row {
                Ok((path, agent, modified, offset, text)) => {
                    let mut head = serde_json::from_str::<claude::Head>(&text).ok()?;
                    head.lacks_own_title = head.named && !text.contains(r#""own_title":"#);
                    let agent = Agent::from_key(&agent)?;
                    head.lacks_starter = (agent == Agent::Codex || head.is_headless())
                        && !text.contains(r#""started_by":"#);
                    Some(Ok((
                        path,
                        FileState {
                            agent,
                            modified,
                            offset,
                            head,
                        },
                    )))
                }
                Err(error) => Some(Err(error)),
            })
            .collect::<rusqlite::Result<_>>()?;
        let started = connection
            .prepare("SELECT job, starter FROM started")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let codex_limits = connection
            .query_row("SELECT at_ms, windows FROM codex_limits", [], |row| {
                Ok((row.get(0)?, row.get::<_, String>(1)?))
            })
            .optional()?
            .and_then(|(at_ms, windows)| {
                let windows = serde_json::from_str(&windows).ok()?;
                Some(Limits::of(Agent::Codex, at_ms, windows))
            });
        let listener = Listener::open(&connection)?;
        Ok(Self {
            home,
            shares: BTreeMap::new(),
            connection,
            files,
            started,
            codex_limits,
            listener,
            left,
        })
    }

    fn remember(&mut self, started: Vec<(String, String)>) -> rusqlite::Result<()> {
        for (job, starter) in started {
            if self.started.contains_key(&job) {
                continue;
            }
            self.connection.execute(
                "INSERT OR IGNORE INTO started (job, starter) VALUES (?1, ?2)",
                [&job, &starter],
            )?;
            self.connection.execute(
                "DELETE FROM started WHERE rowid <= (SELECT max(rowid) FROM started) - ?1",
                [STARTED_KEPT],
            )?;
            self.started.insert(job, starter);
        }
        Ok(())
    }

    fn listen(&mut self, index: &mut Index, asked: bool) {
        let Self {
            files,
            listener,
            connection,
            ..
        } = self;
        let sessions = &index.sessions;
        let heard = thread::scope(|scope| {
            scope
                .spawn(|| {
                    crate::system::run_at_low_priority();
                    if !asked {
                        return listener.listen(connection, LISTENS);
                    }
                    listener.follow(connection, sessions, |path| {
                        files.get(path).map(|file| file.offset)
                    })?;
                    listener.listen(connection, LISTENS_FIRST)
                })
                .join()
                .expect("reading what was said does not panic")
        });
        index.said = listener.progress;
        if let Err(error) = heard {
            index.problem = Some(error.to_string());
            index.said.unread = 0;
        }
    }

    fn refresh(&mut self, agents: &[Agent], outbox: &Mailbox<Index>) -> rusqlite::Result<Index> {
        let due = wsl::distros()
            .into_iter()
            .filter(|distro| {
                let known = self.shares.get(&distro.name);
                distro.running && known.map_or(0, |share| share.generation) != distro.generation
            })
            .filter_map(|distro| {
                let home = wsl::unc(&distro.name, &distro.home?);
                Some((distro.name, home, distro.generation))
            })
            .collect::<Vec<_>>();
        let (mut found, mut read, mut missed) = (HashMap::new(), Vec::new(), Vec::new());
        self.find(&self.home, agents, &mut found, &mut read, &mut missed);
        for (_, home, _) in &due {
            self.find(home, &Agent::ALL, &mut found, &mut read, &mut missed);
        }
        let holds =
            |roots: &[PathBuf], path: &Path| roots.iter().any(|root| path.starts_with(root));
        let gone = self
            .files
            .extract_if(|path, _| {
                !found.contains_key(path)
                    && (holds(&read, path) && !holds(&missed, path)
                        || wsl::split(path).is_some_and(|(name, _)| wsl::gone(&name)))
            })
            .collect::<Vec<_>>();
        if !gone.is_empty() {
            let transaction = self.connection.transaction()?;
            for (path, _) in gone {
                transaction
                    .prepare_cached("DELETE FROM file WHERE path = ?1")?
                    .execute([path.to_string_lossy()])?;
            }
            transaction.commit()?;
        }
        for (name, home, generation) in due {
            let share = Share {
                generation,
                sessions: self.shared(&name, &home),
                limits: limits::claude_in_wsl(&name, &home),
            };
            self.shares.insert(name, share);
        }
        let mut changed = found
            .into_values()
            .filter(|file| {
                self.files.get(&file.path).is_none_or(|known| {
                    known.modified != file.modified
                        || file.size != known.offset
                        || known.head.is_outdated()
                })
            })
            .collect::<Vec<_>>();
        if changed.is_empty() {
            return self.index(None);
        }
        changed.sort_by_key(|file| std::cmp::Reverse(file.modified));
        let total = changed.len();
        let jobs = changed
            .into_iter()
            .map(|file| {
                let known = self.files.get(&file.path);
                let offset = known.map_or(0, |known| known.offset);
                let restart =
                    file.size < offset || known.is_some_and(|known| known.head.is_outdated());
                (
                    if restart { 0 } else { offset },
                    known
                        .filter(|_| !restart)
                        .map_or_else(claude::Head::default, |known| known.head.clone()),
                    file,
                )
            })
            .collect::<Vec<_>>();
        let next = AtomicUsize::new(0);
        let (results, scanned) = mpsc::channel();
        thread::scope(|scope| {
            for _ in 0..WORKERS.min(total) {
                let (results, jobs, next) = (results.clone(), &jobs, &next);
                scope.spawn(move || {
                    crate::system::run_at_low_priority();
                    while let Some((offset, head, file)) =
                        jobs.get(next.fetch_add(1, Ordering::Relaxed))
                    {
                        if results.send(scan(file, *offset, head.clone())).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(results);
            let mut reported = Instant::now();
            let mut batch = Vec::new();
            let mut done = 0;
            for result in scanned {
                done += 1;
                batch.extend(result.ok());
                if reported.elapsed() > REPORT_EVERY {
                    self.store(std::mem::take(&mut batch))?;
                    outbox.replace(self.index(Some((done, total)))?);
                    reported = Instant::now();
                }
            }
            self.store(batch)
        })?;
        self.index(None)
    }

    fn listed(
        &self,
        home: &Path,
    ) -> impl Iterator<Item = rusqlite::Result<Vec<SessionRecord>>> + use<> {
        let codex =
            (!self.left.out(Agent::Codex)).then(|| codex::sessions(&accounts::codex_home(home)));
        let antigravity = (!self.left.out(Agent::Antigravity))
            .then(|| antigravity::sessions(&home.join(".gemini")));
        codex.into_iter().chain(antigravity)
    }

    fn shared(&self, distro: &str, home: &Path) -> Vec<SessionRecord> {
        let mut sessions = self.listed(home).flatten().flatten().collect::<Vec<_>>();
        for session in &mut sessions {
            if wsl::split(&session.transcript).is_none() {
                session.transcript = wsl::unc(distro, &session.transcript.to_string_lossy());
            }
        }
        sessions
    }

    fn find(
        &self,
        home: &Path,
        agents: &[Agent],
        found: &mut HashMap<PathBuf, Found>,
        read: &mut Vec<PathBuf>,
        missed: &mut Vec<PathBuf>,
    ) {
        let is_wanted = |agent| agents.contains(&agent) && !self.left.out(agent);
        let gemini = home.join(".gemini");
        let codex = accounts::codex_home(home);
        let claude = accounts::claude_places(home, PROJECTS).into_iter();
        for (agent, root) in claude.map(|root| (Agent::Claude, root)).chain([
            (Agent::Codex, codex.join("sessions")),
            (Agent::Codex, codex.join("archived_sessions")),
        ]) {
            if is_wanted(agent) && is_in_reach(&root) {
                walk(&root, agent, found, missed);
                read.push(root);
            }
        }
        for folder in ["antigravity", "antigravity-cli"] {
            let root = gemini.join(folder).join("brain");
            if !is_wanted(Agent::Antigravity) || !is_in_reach(&root) {
                continue;
            }
            for entry in files::entries(&root) {
                if let Some(id) = entry.file_name().to_str() {
                    let path = antigravity::transcript(&gemini, folder, id);
                    if let Ok(metadata) = fs::metadata(&path) {
                        add(path, &metadata, Agent::Antigravity, found);
                    }
                }
            }
            read.push(root);
        }
    }

    fn store(&mut self, batch: Vec<Scanned>) -> rusqlite::Result<()> {
        if batch.is_empty() {
            return Ok(());
        }
        let transaction = self.connection.transaction()?;
        {
            let mut known = transaction.prepare_cached("SELECT output FROM reply WHERE id = ?1")?;
            let mut remember = transaction.prepare_cached(
                "INSERT INTO reply (id, output) VALUES (?1, ?2)
                 ON CONFLICT (id) DO UPDATE SET output = excluded.output",
            )?;
            let mut count = transaction.prepare_cached(
                "INSERT INTO usage VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT (hour, agent, model) DO UPDATE SET
                     input = input + excluded.input, output = output + excluded.output,
                     cache_read = cache_read + excluded.cache_read,
                     cache_write = cache_write + excluded.cache_write",
            )?;
            let mut save = transaction
                .prepare_cached("INSERT OR REPLACE INTO file VALUES (?1, ?2, ?3, ?4, ?5)")?;
            for scanned in batch {
                for entry in scanned.entries.into_values() {
                    let id = fingerprint(&entry.id);
                    let before: Option<u64> = known.query_row([id], |row| row.get(0)).optional()?;
                    let usage = match before {
                        Some(output) if entry.usage.output <= output => continue,
                        Some(output) => Usage {
                            output: entry.usage.output - output,
                            ..Usage::default()
                        },
                        None => entry.usage,
                    };
                    remember.execute(params![id, entry.usage.output])?;
                    count.execute(params![
                        entry.at_ms / 3_600_000,
                        scanned.file.agent.key(),
                        entry.model,
                        usage.input,
                        usage.output,
                        usage.cache_read,
                        usage.cache_write
                    ])?;
                }
                save.execute(params![
                    scanned.path.to_string_lossy(),
                    scanned.file.agent.key(),
                    scanned.file.modified,
                    scanned.file.offset,
                    serde_json::to_string(&scanned.file.head)
                        .expect("a session head is plain data")
                ])?;
                if let Some(limits) = scanned.limits
                    && wsl::split(&scanned.path).is_none()
                    && self
                        .codex_limits
                        .as_ref()
                        .is_none_or(|known| known.at_ms < limits.at_ms)
                {
                    transaction.execute("DELETE FROM codex_limits", [])?;
                    transaction.execute(
                        "INSERT INTO codex_limits VALUES (?1, ?2)",
                        params![
                            limits.at_ms,
                            serde_json::to_string(&limits.windows).expect("limits are plain data")
                        ],
                    )?;
                    self.codex_limits = Some(limits);
                }
                self.files.insert(scanned.path, scanned.file);
            }
        }
        transaction.commit()
    }

    fn index(&self, reading: Option<(usize, usize)>) -> rusqlite::Result<Index> {
        let projects = accounts::claude_places(&self.home, PROJECTS);
        let mut sessions = self
            .files
            .iter()
            .filter(|(path, file)| {
                file.agent == Agent::Claude
                    && !self.left.out(Agent::Claude)
                    && path.parent().and_then(Path::parent).is_some_and(|folder| {
                        match wsl::split(folder) {
                            Some(_) => folder.ends_with(".claude/projects"),
                            None => projects.iter().any(|own| own == folder),
                        }
                    })
            })
            .filter_map(|(path, file)| claude::record(path, file.modified, &file.head))
            .collect::<Vec<_>>();
        let mut problem = None;
        for others in self.listed(&self.home) {
            match others {
                Ok(others) => sessions.extend(others),
                Err(error) => problem = Some(error.to_string()),
            }
        }
        let shared = self.shares.values().flat_map(|share| &share.sessions);
        sessions.extend(
            shared
                .filter(|session| !self.left.out(session.agent))
                .cloned(),
        );
        let claude_settings = files::json(&accounts::claude_home(&self.home).join("settings.json"))
            .unwrap_or_default();
        for session in &mut sessions {
            if let Some((distro, _)) = wsl::split(&session.transcript)
                && let Some(cwd) = &session.cwd
                && wsl::split(cwd).is_none()
            {
                session.cwd = Some(wsl::unc(&distro, &cwd.to_string_lossy()));
            }
            if session.agent == Agent::Claude {
                session.tally.window =
                    session.model.as_deref().zip(session.tally.tokens).and_then(
                        |(model, tokens)| claude::window(model, tokens, &claude_settings),
                    );
            } else if let Some(file) = self.files.get(&session.transcript) {
                session.tally = Tally {
                    own_title: session.tally.own_title.take(),
                    ..file.head.tally.clone()
                };
            }
            if session.tally.started_by.is_none() {
                session.tally.started_by = self.started.get(&session.id).cloned();
            }
        }
        sessions.sort_by(|a, b| {
            b.updated_ms
                .cmp(&a.updated_ms)
                .then_with(|| a.id.cmp(&b.id))
        });
        let mut seen = HashSet::new();
        sessions.retain(|session| seen.insert(session.id.clone()));
        let usage = self
            .connection
            .prepare_cached(
                "SELECT unixepoch(date(hour * 3600, 'unixepoch', 'localtime')) / 86400 AS day, agent, model,
                        sum(input), sum(output), sum(cache_read), sum(cache_write)
                 FROM usage GROUP BY day, agent, model ORDER BY day",
            )?
            .query_map([], |row| {
                Ok(UsageRow {
                    day: row.get(0)?,
                    agent: Agent::from_key(&row.get::<_, String>(1)?).unwrap_or(Agent::Claude),
                    model: row.get(2)?,
                    usage: Usage {
                        input: row.get(3)?,
                        output: row.get(4)?,
                        cache_read: row.get(5)?,
                        cache_write: row.get(6)?,
                    },
                })
            })?
            .filter(|row| {
                row.as_ref()
                    .map_or(true, |row| !self.left.out(row.agent))
            })
            .collect::<rusqlite::Result<_>>()?;
        let mut limits = if self.left.out(Agent::Claude) {
            Vec::new()
        } else {
            let shares = self.shares.iter().filter(|(name, _)| !wsl::gone(name));
            limits::claude(&self.home)
                .into_iter()
                .chain(shares.filter_map(|(_, share)| share.limits.clone()))
                .collect()
        };
        limits.extend(
            self.codex_limits
                .clone()
                .filter(|_| !self.left.out(Agent::Codex)),
        );
        Ok(Index {
            folders: folders(&sessions, &self.home),
            sessions,
            usage,
            today: self.connection.query_row(
                "SELECT unixepoch(date('now', 'localtime')) / 86400",
                [],
                |row| row.get(0),
            )?,
            limits,
            reading,
            said: self.listener.progress,
            problem,
        })
    }
}

fn folders(sessions: &[SessionRecord], home: &Path) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut folders = Vec::new();
    for cwd in sessions
        .iter()
        .filter_map(|session| session.cwd.as_ref())
        .take(400)
        .filter(|cwd| seen.insert(*cwd))
    {
        let folder = Some(cwd)
            .filter(|cwd| wsl::split(cwd).is_none())
            .and_then(|cwd| crate::git::place(cwd))
            .unwrap_or_else(|| cwd.clone());
        if !folders.contains(&folder)
            && folder.parent().is_some()
            && folder != home
            && wsl::is_dir(&folder)
        {
            folders.push(folder);
        }
        if folders.len() >= FOLDERS_KEPT {
            break;
        }
    }
    folders
}

fn is_in_reach(folder: &Path) -> bool {
    match fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => folder
            .ancestors()
            .find(|above| fs::symlink_metadata(above).is_ok())
            .is_some_and(Path::exists),
        read => read.is_ok(),
    }
}

fn walk(
    folder: &Path,
    agent: Agent,
    found: &mut HashMap<PathBuf, Found>,
    missed: &mut Vec<PathBuf>,
) {
    let Ok(entries) = fs::read_dir(folder) else {
        return missed.push(folder.to_owned());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(metadata) = entry.metadata() else {
            missed.push(path);
            continue;
        };
        if metadata.is_dir() {
            walk(&path, agent, found, missed);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "jsonl")
        {
            add(path, &metadata, agent, found);
        }
    }
}

fn add(path: PathBuf, metadata: &fs::Metadata, agent: Agent, found: &mut HashMap<PathBuf, Found>) {
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |time| time.as_millis() as u64);
    found.insert(
        path.clone(),
        Found {
            path,
            agent,
            modified,
            size: metadata.len(),
        },
    );
}

fn scan(file: &Found, start: u64, mut head: claude::Head) -> io::Result<Scanned> {
    let mut reader = BufReader::with_capacity(READ_BUFFER, File::open(&file.path)?);
    reader.seek(SeekFrom::Start(start))?;
    let conversation = file
        .path
        .ancestors()
        .nth(3)
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut offset = start;
    let mut limits = None;
    let mut entries = HashMap::<String, UsageEntry>::new();
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = reader.read_until(b'\n', &mut line)?;
        if read == 0 || line.last() != Some(&b'\n') {
            break;
        }
        offset += read as u64;
        let Ok(text) = std::str::from_utf8(&line) else {
            continue;
        };
        let entry = match file.agent {
            Agent::Claude => claude::read_line(text, &mut head),
            Agent::Codex => codex::read_line(text, &mut limits, &mut head.tally),
            Agent::Antigravity => antigravity::read_line(text, &conversation),
        };
        if let Some(entry) = entry {
            match entries.get_mut(&entry.id) {
                Some(known) if known.usage.output >= entry.usage.output => {}
                Some(known) => *known = entry,
                None => {
                    entries.insert(entry.id.clone(), entry);
                }
            }
        }
    }
    if file.agent == Agent::Antigravity
        && let Some((tokens, window)) = antigravity::context(&file.path)
    {
        head.tally.tokens = Some(tokens);
        head.tally.window = Some(window);
    }
    Ok(Scanned {
        path: file.path.clone(),
        file: FileState {
            agent: file.agent,
            modified: file.modified,
            offset,
            head,
        },
        entries,
        limits,
    })
}

fn fingerprint(id: &str) -> i64 {
    id.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    }) as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn reply(id: &str, output: u64) -> String {
        format!(
            r#"{{"type":"assistant","timestamp":"2026-12-22T10:00:00Z","cwd":"C:\\work","message":{{"id":"{id}","model":"claude-opus-5-6","usage":{{"input_tokens":1,"output_tokens":{output}}}}}}}"#
        )
    }

    #[test]
    fn replies_are_counted_once_and_new_lines_are_added_on_the_next_refresh() {
        let home = std::env::temp_dir().join(format!("lattice-index-{}", std::process::id()));
        let project = home.join(".claude").join("projects").join("C--work");
        fs::create_dir_all(&project).unwrap();
        let session = project.join("one.jsonl");
        fs::write(
            &session,
            format!("{}\n{}\n{}\n", reply("a", 1), reply("a", 40), reply("b", 5)),
        )
        .unwrap();
        fs::write(project.join("fork.jsonl"), format!("{}\n", reply("a", 40))).unwrap();
        let outbox = Mailbox::new();
        let database = home.join("index.db");
        let mut library = Library::open(home.clone(), &database, Left::default()).unwrap();
        let index = library.refresh(&Agent::ALL, &outbox).unwrap();
        assert_eq!(index.sessions.len(), 2);
        assert_eq!(index.usage.len(), 1);
        assert_eq!(
            (index.usage[0].usage.input, index.usage[0].usage.output),
            (2, 45)
        );

        let mut file = File::options().append(true).open(&session).unwrap();
        writeln!(file, "{}", reply("c", 10)).unwrap();
        write!(file, "{{\"type\":\"assist").unwrap();
        file.set_modified(std::time::SystemTime::now() + Duration::from_secs(5))
            .unwrap();
        drop((file, library));
        let left = Left::default();
        let mut library = Library::open(home.clone(), &database, left.clone()).unwrap();
        let index = library.refresh(&Agent::ALL, &outbox).unwrap();
        assert_eq!(index.usage[0].usage.output, 55);
        assert!(left.set(|agent| agent == Agent::Claude));
        let index = library.refresh(&Agent::ALL, &outbox).unwrap();
        assert!(index.sessions.is_empty() && index.usage.is_empty());
        assert!(left.set(|_| false));
        assert_eq!(
            library.refresh(&Agent::ALL, &outbox).unwrap().usage[0]
                .usage
                .output,
            55
        );

        let mut held = File::options().append(true).open(&session).unwrap();
        let frozen = held.metadata().unwrap().modified().unwrap();
        writeln!(held).unwrap();
        writeln!(held, "{}", reply("d", 3)).unwrap();
        held.set_modified(frozen).unwrap();
        bring_up_to_date(session);
        assert_eq!(
            library.refresh(&Agent::ALL, &outbox).unwrap().usage[0]
                .usage
                .output,
            58
        );
        drop((held, library));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_named_session_indexed_before_its_own_title_was_kept_is_read_again() {
        let home = std::env::temp_dir().join(format!("lattice-reread-{}", std::process::id()));
        let project = home.join(".claude").join("projects").join("C--garden");
        fs::create_dir_all(&project).unwrap();
        let lines = [
            r#"{"type":"user","cwd":"C:\\garden","message":{"content":"Mend it"}}"#,
            r#"{"type":"ai-title","aiTitle":"The garden gate"}"#,
            r#"{"type":"custom-title","customTitle":"Mine"}"#,
            &reply("a", 40),
        ];
        fs::write(project.join("one.jsonl"), lines.join("\n") + "\n").unwrap();
        let database = home.join("index.db");
        let open = || Library::open(home.clone(), &database, Left::default()).unwrap();
        let index = |mut library: Library| {
            let index = library.refresh(&Agent::ALL, &Mailbox::new()).unwrap();
            let session = &index.sessions[0];
            assert_eq!(session.title, "Mine");
            (
                session.tally.own_title.clone(),
                index.usage[0].usage.output,
                library.files.values().any(|file| file.head.lacks_own_title),
            )
        };
        let whole = (Some("The garden gate".to_owned()), 40, false);
        assert_eq!(index(open()), whole);

        let library = open();
        let head = library.files.values().next().unwrap().head.clone();
        let mut head = serde_json::to_value(head).unwrap();
        head.as_object_mut().unwrap().remove("own_title");
        head["tally"].as_object_mut().unwrap().remove("own_title");
        library
            .connection
            .execute("UPDATE file SET head = ?1", [head.to_string()])
            .unwrap();
        drop(library);
        let library = open();
        assert!(library.files.values().all(|file| file.head.lacks_own_title));
        assert_eq!(index(library), whole);
        assert!(!open().files.values().any(|file| file.head.lacks_own_title));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn who_started_a_job_is_read_once_more_and_remembered() {
        let home = std::env::temp_dir().join(format!("lattice-started-{}", std::process::id()));
        let project = home.join(".claude").join("projects").join("C--orchard");
        fs::create_dir_all(&project).unwrap();
        let line = r#"{"type":"user","cwd":"C:\\orchard","entrypoint":"sdk-cli","message":{"content":"Prune"}}"#;
        let named = r#"{"type":"derived-from","v":1,"sessionId":"named","sessions":[{"type":"claude_code_session","id":"lead","via":"subprocess","started":"named"}]}"#;
        fs::write(project.join("named.jsonl"), format!("{named}\n{line}\n")).unwrap();
        fs::write(project.join("seen.jsonl"), format!("{line}\n")).unwrap();
        let database = home.join("index.db");
        let open = || Library::open(home.clone(), &database, Left::default()).unwrap();
        let starters = |library: &mut Library| {
            let index = library.refresh(&Agent::ALL, &Mailbox::new()).unwrap();
            let sessions = index.sessions.into_iter();
            let starters = sessions.map(|session| (session.id, session.tally.started_by));
            starters.collect::<BTreeMap<_, _>>()
        };
        let known = |seen: Option<&str>| {
            let named = ("named".to_owned(), Some("lead".to_owned()));
            BTreeMap::from([named, ("seen".to_owned(), seen.map(str::to_owned))])
        };
        assert_eq!(starters(&mut open()), known(None));

        let library = open();
        for (path, file) in &library.files {
            let mut head = serde_json::to_value(&file.head).unwrap();
            head["tally"].as_object_mut().unwrap().remove("started_by");
            let head = [head.to_string(), path.to_string_lossy().into_owned()];
            library
                .connection
                .execute("UPDATE file SET head = ?1 WHERE path = ?2", head)
                .unwrap();
        }
        drop(library);
        let mut library = open();
        assert!(library.files.values().all(|file| file.head.is_outdated()));
        let pair = |starter: &str| vec![("seen".to_owned(), starter.to_owned())];
        library.remember(pair("lead")).unwrap();
        library.remember(pair("another")).unwrap();
        assert_eq!(starters(&mut library), known(Some("lead")));
        drop(library);
        let mut library = open();
        assert!(!library.files.values().any(|file| file.head.is_outdated()));
        assert_eq!(starters(&mut library), known(Some("lead")));

        library.connection.execute_batch("BEGIN").unwrap();
        let many = (0..STARTED_KEPT).map(|at| (format!("job {at}"), "lead".to_owned()));
        library.remember(many.collect()).unwrap();
        library.connection.execute_batch("COMMIT").unwrap();
        drop(library);
        let library = open();
        assert_eq!(library.started.len(), STARTED_KEPT as usize);
        assert!(!library.started.contains_key("seen"));
        drop(library);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_deleted_session_leaves_the_index_and_one_out_of_reach_stays() {
        let home = std::env::temp_dir().join(format!("lattice-forgets-{}", std::process::id()));
        let project = home.join(".claude").join("projects").join("C--garden");
        fs::create_dir_all(&project).unwrap();
        for (name, asked) in [("one", "Water the quinces"), ("two", "Paint the gate")] {
            let line = format!(
                r#"{{"type":"user","timestamp":"2026-12-22T10:00:00Z","cwd":"C:\\garden","message":{{"content":"{asked}"}}}}"#
            );
            fs::write(project.join(format!("{name}.jsonl")), format!("{line}\n")).unwrap();
        }
        let outbox = Mailbox::new();
        let database = home.join("index.db");
        let open = || Library::open(home.clone(), &database, Left::default()).unwrap();
        let kept = |word: &str| {
            let bytes = fs::read(&database).unwrap();
            bytes
                .windows(word.len())
                .any(|held| held == word.as_bytes())
        };
        let mut library = open();
        let mut index = library.refresh(&Agent::ALL, &outbox).unwrap();
        library.listen(&mut index, true);
        let away = PathBuf::from(r"\\wsl.localhost\Orchard\home\me\.claude\projects\p\three.jsonl");
        let elsewhere = library.files[&project.join("two.jsonl")].head.clone();
        library
            .store(vec![Scanned {
                path: away.clone(),
                file: FileState {
                    agent: Agent::Claude,
                    modified: 1,
                    offset: 1,
                    head: elsewhere,
                },
                entries: HashMap::new(),
                limits: None,
            }])
            .unwrap();
        drop(library);
        assert!(kept("quinces"));

        fs::remove_file(project.join("one.jsonl")).unwrap();
        let mut library = open();
        let mut index = library.refresh(&Agent::ALL, &outbox).unwrap();
        library.listen(&mut index, true);
        drop(library);
        assert!(!kept("quinces") && kept("Paint the gate"));
        assert!(open().files.contains_key(&away));

        assert!(is_in_reach(&project.join("never").join("made")));
        assert!(!is_in_reach(&database));
        assert!(!is_in_reach(Path::new(r"\\?\Volume{0}\projects")));
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn sessions_in_a_folder_that_cannot_be_read_stay() {
        let home = std::env::temp_dir().join(format!("lattice-no-entry-{}", std::process::id()));
        let project = home.join(".claude").join("projects").join("C--gate");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("one.jsonl"), reply("one", 1) + "\n").unwrap();
        let mut library =
            Library::open(home.clone(), &home.join("index.db"), Left::default()).unwrap();
        let mut known = || {
            let index = library.refresh(&Agent::ALL, &Mailbox::new()).unwrap();
            index.sessions.len()
        };
        let set = |access: &[&str]| {
            let mut icacls = std::process::Command::new("icacls");
            assert!(
                icacls
                    .arg(&project)
                    .args(access)
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
        };
        assert_eq!(known(), 1);
        set(&["/deny", "*S-1-1-0:(RD)"]);
        let locked = fs::read_dir(&project).is_err();
        let count = known();
        set(&["/remove:d", "*S-1-1-0"]);
        assert_eq!((locked, count, known()), (true, 1, 1));
        fs::remove_file(project.join("one.jsonl")).unwrap();
        assert_eq!(known(), 0);
        drop(library);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_look_at_one_agent_or_at_wsl_leaves_the_other_sessions_alone() {
        let home = std::env::temp_dir().join(format!("lattice-looks-{}", std::process::id()));
        let project = home.join(".claude").join("projects").join("C--work");
        fs::create_dir_all(&project).unwrap();
        let write = |name: &str| fs::write(project.join(name), reply(name, 1) + "\n").unwrap();
        write("one.jsonl");
        let database = home.join("index.db");
        let mut library = Library::open(home.clone(), &database, Left::default()).unwrap();
        let mut known = |agents: &[Agent]| {
            let index = library.refresh(agents, &Mailbox::new()).unwrap();
            index.sessions.len()
        };
        assert_eq!(known(&Agent::ALL), 1);
        write("two.jsonl");
        assert_eq!(known(&[]), 1);
        assert_eq!(known(&[Agent::Codex, Agent::Antigravity]), 1);
        assert_eq!(known(&[Agent::Claude]), 2);
        drop(library);
        fs::remove_dir_all(home).unwrap();
    }
}
