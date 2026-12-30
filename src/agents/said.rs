use super::transcript::{self, Entry};
use super::{Agent, SessionRecord, read_only};
use crate::wsl;
use regex::Regex;
use rusqlite::{Connection, params};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const PLACE_BITS: u32 = 40;
const PLACES: i64 = (1 << PLACE_BITS) - 1;
const SLICE: u64 = 16 << 20;
const READ_BUFFER: usize = 1 << 20;
const EXCERPTS: usize = 100;
const LEAD: usize = 30;
const EXCERPT: usize = 220;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    pub edition: u64,
    pub unread: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub session: String,
    pub place: u64,
    pub times: usize,
    pub by_you: bool,
    pub at_ms: Option<u64>,
    pub excerpt: String,
    pub marks: Vec<Range<usize>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Within {
    pub session: String,
    pub agent: Agent,
    pub transcript: PathBuf,
    pub here: bool,
}

#[derive(Debug, Default, PartialEq)]
pub struct Found {
    pub hits: Vec<Hit>,
    pub count: usize,
    pub elsewhere: Vec<String>,
}

struct Known {
    id: i64,
    read_to: u64,
}

pub(super) struct Listener {
    known: HashMap<PathBuf, Known>,
    waiting: VecDeque<(PathBuf, Agent, u64)>,
    pub progress: Progress,
}

impl Listener {
    pub fn open(connection: &Connection) -> rusqlite::Result<Self> {
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS talk (
                 id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, read_to INTEGER NOT NULL
             );
             CREATE VIRTUAL TABLE IF NOT EXISTS words USING fts5 (
                 text, content = '', contentless_delete = 1,
                 tokenize = 'unicode61 remove_diacritics 2'
             );",
        )?;
        let known = connection
            .prepare("SELECT path, id, read_to FROM talk")?
            .query_map([], |row| {
                Ok((
                    PathBuf::from(row.get::<_, String>(0)?),
                    Known {
                        id: row.get(1)?,
                        read_to: row.get(2)?,
                    },
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Self {
            known,
            waiting: VecDeque::new(),
            progress: Progress::default(),
        })
    }

    pub fn follow(
        &mut self,
        connection: &mut Connection,
        sessions: &[SessionRecord],
        read_to: impl Fn(&Path) -> Option<u64>,
    ) -> rusqlite::Result<()> {
        let gone = self
            .known
            .iter()
            .filter(|(path, known)| read_to(path).is_none_or(|read_to| read_to < known.read_to))
            .map(|(path, known)| (path.clone(), known.id))
            .collect::<Vec<_>>();
        if !gone.is_empty() {
            let transaction = connection.transaction()?;
            for (_, id) in &gone {
                transaction.execute(
                    "DELETE FROM words WHERE rowid BETWEEN ?1 AND ?2",
                    params![id << PLACE_BITS, id << PLACE_BITS | PLACES],
                )?;
                transaction.execute("DELETE FROM talk WHERE id = ?1", [id])?;
            }
            transaction.execute("INSERT INTO words (words) VALUES ('optimize')", [])?;
            transaction.commit()?;
            for (path, _) in &gone {
                self.known.remove(path);
            }
            self.progress.edition += 1;
        }
        let mut seen = HashSet::new();
        self.waiting = sessions
            .iter()
            .filter_map(|session| {
                let until = read_to(&session.transcript)?;
                let from = self
                    .known
                    .get(&session.transcript)
                    .map_or(0, |known| known.read_to);
                (from < until && seen.insert(&session.transcript))
                    .then(|| (session.transcript.clone(), session.agent, until))
            })
            .collect();
        self.progress.unread = self.waiting.len();
        Ok(())
    }

    pub fn listen(&mut self, connection: &mut Connection, time: Duration) -> rusqlite::Result<()> {
        let started = Instant::now();
        while started.elapsed() < time
            && let Some((path, agent, until)) = self.waiting.front().cloned()
        {
            let from = self.known.get(&path).map_or(0, |known| known.read_to);
            let heard =
                (!wsl::asleep(&path)).then(|| read(agent, &path, from, until.min(from + SLICE)));
            let read_to = match heard {
                Some(Ok((spoken, read_to))) if read_to > from => {
                    self.keep(connection, &path, spoken, read_to)?;
                    read_to
                }
                _ => until,
            };
            if read_to >= until {
                self.waiting.pop_front();
            }
        }
        self.progress.unread = self.waiting.len();
        Ok(())
    }

    fn keep(
        &mut self,
        connection: &mut Connection,
        path: &Path,
        spoken: Vec<(u64, String)>,
        read_to: u64,
    ) -> rusqlite::Result<()> {
        let transaction = connection.transaction()?;
        let id = transaction
            .prepare_cached(
                "INSERT INTO talk (path, read_to) VALUES (?1, ?2)
                 ON CONFLICT (path) DO UPDATE SET read_to = excluded.read_to RETURNING id",
            )?
            .query_row(params![path.to_string_lossy(), read_to], |row| {
                row.get::<_, i64>(0)
            })?;
        for (place, text) in &spoken {
            transaction
                .prepare_cached("INSERT INTO words (rowid, text) VALUES (?1, ?2)")?
                .execute(params![id << PLACE_BITS | *place as i64, text])?;
        }
        transaction.commit()?;
        self.known.insert(path.to_owned(), Known { id, read_to });
        self.progress.edition += u64::from(!spoken.is_empty());
        Ok(())
    }
}

fn read(agent: Agent, path: &Path, from: u64, until: u64) -> io::Result<(Vec<(u64, String)>, u64)> {
    let mut reader = BufReader::with_capacity(READ_BUFFER, File::open(path)?);
    reader.seek(SeekFrom::Start(from))?;
    let (mut place, mut spoken, mut line) = (from, Vec::new(), Vec::new());
    while place < until {
        line.clear();
        reader.read_until(b'\n', &mut line)?;
        if line.last() != Some(&b'\n') {
            break;
        }
        if let Some(said) = str::from_utf8(&line)
            .ok()
            .and_then(|line| transcript::said(agent, line))
        {
            spoken.push((place, said.text));
        }
        place += line.len() as u64;
    }
    Ok((spoken, place))
}

fn terms(query: &str) -> Vec<&str> {
    query
        .split('"')
        .enumerate()
        .flat_map(|(at, part)| {
            if at % 2 == 1 {
                vec![part]
            } else {
                part.split_whitespace().collect()
            }
        })
        .filter(|term| term.contains(char::is_alphanumeric))
        .collect()
}

fn expression(terms: &[&str]) -> String {
    terms
        .iter()
        .map(|term| format!("\"{term}\"*"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn wanted(terms: &[&str]) -> Vec<Regex> {
    terms
        .iter()
        .filter_map(|term| {
            let words = term
                .split(|letter: char| !letter.is_alphanumeric())
                .filter(|word| !word.is_empty())
                .collect::<Vec<_>>()
                .join(r"[^\p{L}\p{N}]+");
            Regex::new(&format!(r"(?i)(?:^|[^\p{{L}}\p{{N}}])({words})")).ok()
        })
        .collect()
}

fn excerpt(text: &str, wanted: &[Regex]) -> (String, Vec<Range<usize>>) {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut found = wanted
        .iter()
        .enumerate()
        .flat_map(|(term, wanted)| {
            wanted
                .captures_iter(&text)
                .filter_map(move |found| Some((found.get(1)?.range(), term)))
        })
        .collect::<Vec<_>>();
    found.sort_by_key(|(range, _)| range.start);
    let together = |from: usize| {
        found[from..]
            .iter()
            .take_while(|(range, _)| range.end <= found[from].0.start + EXCERPT - LEAD)
            .map(|(_, term)| term)
            .collect::<HashSet<_>>()
            .len()
    };
    let best = (0..found.len())
        .rev()
        .max_by_key(|&from| together(from))
        .map_or(0, |from| found[from].0.start);
    let from = text[..best]
        .char_indices()
        .rev()
        .take(LEAD)
        .filter(|(at, letter)| *at == 0 || *letter == ' ')
        .last()
        .map_or(best, |(at, letter)| at + usize::from(letter == ' '));
    let until = text.floor_char_boundary(from + EXCERPT);
    let lead = if from > 0 { "…" } else { "" };
    let tail = if until < text.len() { "…" } else { "" };
    let marks = found
        .into_iter()
        .filter(|(range, _)| from <= range.start && range.end <= until)
        .map(|(range, _)| range.start - from + lead.len()..range.end - from + lead.len())
        .collect::<Vec<_>>();
    (format!("{lead}{}{tail}", &text[from..until]), marks)
}

pub fn search(database: &Path, query: &str, sessions: Vec<Within>) -> rusqlite::Result<Found> {
    let terms = terms(query);
    if terms.is_empty() {
        return Ok(Found::default());
    }
    let mut found = read_only(database)?
        .prepare(
            "SELECT talk.path, newest & ?2, times FROM talk JOIN (
                 SELECT rowid >> ?3 AS id, max(rowid) AS newest, count(*) AS times
                 FROM words WHERE words MATCH ?1 GROUP BY rowid >> ?3
             ) USING (id)",
        )?
        .query_map(params![expression(&terms), PLACES, PLACE_BITS], |row| {
            Ok((
                PathBuf::from(row.get::<_, String>(0)?),
                (row.get::<_, u64>(1)?, row.get::<_, usize>(2)?),
            ))
        })?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;
    let (here, away) = sessions
        .into_iter()
        .filter(|within| !wsl::asleep(&within.transcript))
        .filter_map(|within| Some((found.remove(&within.transcript)?, within)))
        .partition::<Vec<_>, _>(|(_, within)| within.here);
    let count = here.len();
    let wanted = wanted(&terms);
    let hits = here
        .into_iter()
        .take(EXCERPTS)
        .filter_map(|((place, times), within)| {
            let mut reader = BufReader::new(File::open(within.transcript).ok()?);
            reader.seek(SeekFrom::Start(place)).ok()?;
            let mut line = String::new();
            reader.read_line(&mut line).ok()?;
            let said = transcript::said(within.agent, &line)?;
            let (excerpt, marks) = excerpt(&said.text, &wanted);
            Some(Hit {
                session: within.session,
                place,
                times,
                by_you: said.by_you,
                at_ms: said.at_ms,
                excerpt,
                marks,
            })
        })
        .collect();
    Ok(Found {
        hits,
        count,
        elsewhere: away.into_iter().map(|(_, within)| within.session).collect(),
    })
}

pub fn places(database: &Path, query: &str, path: &Path) -> rusqlite::Result<Vec<u64>> {
    read_only(database)?
        .prepare(
            "SELECT words.rowid & ?3 FROM words
             WHERE words MATCH ?1 AND rowid BETWEEN
                 (SELECT id << ?4 FROM talk WHERE path = ?2) AND
                 (SELECT id << ?4 | ?3 FROM talk WHERE path = ?2)
             ORDER BY rowid",
        )?
        .query_map(
            params![
                expression(&terms(query)),
                path.to_string_lossy(),
                PLACES,
                PLACE_BITS
            ],
            |row| row.get(0),
        )?
        .collect()
}

pub fn outside_steps(agent: Agent, path: &Path, places: &[u64]) -> io::Result<Vec<u64>> {
    let mut reader = BufReader::new(File::open(path)?);
    let (mut outside, mut line) = (Vec::new(), Vec::new());
    for &place in places {
        line.clear();
        reader.seek(SeekFrom::Start(place))?;
        reader.read_until(b'\n', &mut line)?;
        let entries = serde_json::from_slice(&line).map(|line| transcript::entries(agent, &line));
        if entries.is_ok_and(|entries| entries.iter().any(Entry::is_said)) {
            outside.push(place);
        }
    }
    Ok(outside)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{Origin, Tally};
    use serde_json::json;
    use std::fs;

    const TIME: Duration = Duration::from_secs(20);

    fn session(id: &str, agent: Agent, transcript: &Path) -> SessionRecord {
        SessionRecord {
            id: id.to_owned(),
            agent,
            title: String::new(),
            cwd: None,
            branch: None,
            model: None,
            updated_ms: 0,
            origin: Origin::Terminal,
            archived: false,
            transcript: transcript.to_owned(),
            tally: Tally::default(),
        }
    }

    #[test]
    fn what_an_agent_says_between_its_steps_is_told_apart_from_its_answer() {
        let path = std::env::temp_dir().join(format!("lattice-outside-{}", std::process::id()));
        let claude = |stopped: &str| json!({"type":"assistant","message":{"stop_reason":stopped,"content":[{"type":"text","text":"The gate"}]}});
        let codex = |phase: &str| json!({"type":"response_item","payload":{"type":"message","role":"assistant","phase":phase,"content":[{"text":"The gate"}]}});
        let asked = json!({"type":"user","message":{"content":"Where is the gate?"}});
        for (agent, lines, said) in [
            (
                Agent::Claude,
                vec![asked, claude("tool_use"), claude("end_turn")],
                vec![0, 2],
            ),
            (
                Agent::Codex,
                vec![codex("commentary"), codex("final_answer")],
                vec![1],
            ),
        ] {
            let (mut written, mut places) = (String::new(), Vec::new());
            for line in &lines {
                places.push(written.len() as u64);
                written += &format!("{line}\n");
            }
            fs::write(&path, written).unwrap();
            let said = said.into_iter().map(|at: usize| places[at]);
            let outside = outside_steps(agent, &path, &places).unwrap();
            assert_eq!(outside, said.collect::<Vec<_>>());
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn what_was_said_is_found_by_its_words_and_followed_as_it_grows() {
        let folder = std::env::temp_dir().join(format!("lattice-said-{}", std::process::id()));
        fs::remove_dir_all(&folder).ok();
        fs::create_dir_all(&folder).unwrap();
        let database = folder.join("index.db");
        let write = |name: &str, lines: &[serde_json::Value]| {
            let path = folder.join(name);
            let lines = lines.iter().map(|line| format!("{line}\n"));
            fs::write(&path, lines.collect::<String>()).unwrap();
            path
        };
        let asked = json!({"type":"user","timestamp":"1970-01-02T00:00:00Z","message":{"content":"Why does the login page flicker?"}});
        let answered = json!({"type":"assistant","timestamp":"1970-01-02T00:00:09Z","message":{"content":[{"type":"text","text":"The login form in read_line.rs draws twice."},{"type":"tool_use","name":"Bash","input":{"command":"secret-tool"}}]}});
        let printed = json!({"type":"user","message":{"content":[{"type":"tool_result","content":[{"type":"text","text":"login printed"}]}]}});
        let claude = write("claude.jsonl", &[asked.clone(), printed, answered.clone()]);
        let codex = write(
            "codex.jsonl",
            &[
                json!({"type":"response_item","timestamp":"1970-01-03T00:00:00Z","payload":{"type":"message","role":"assistant","content":[{"text":"Café menus have no login."}]}}),
            ],
        );
        let sessions = [
            session("one", Agent::Claude, &claude),
            session("two", Agent::Codex, &codex),
        ];
        let mut connection = Connection::open(&database).unwrap();
        connection
            .execute_batch("PRAGMA journal_mode = WAL;")
            .unwrap();
        let size = |path: &Path| fs::metadata(path).ok().map(|metadata| metadata.len());
        let follow = |connection: &mut Connection| {
            let mut listener = Listener::open(connection).unwrap();
            listener.follow(connection, &sessions, size).unwrap();
            listener.listen(connection, TIME).unwrap();
            assert_eq!(listener.progress.unread, 0);
        };
        let find = |query: &str| {
            let sessions = sessions
                .iter()
                .map(|session| Within {
                    session: session.id.clone(),
                    agent: session.agent,
                    transcript: session.transcript.clone(),
                    here: true,
                })
                .collect();
            let found = search(&database, query, sessions).unwrap();
            (found.hits, found.count)
        };
        let marked = |hit: &Hit| {
            hit.marks
                .iter()
                .map(|mark| hit.excerpt[mark.clone()].to_owned())
                .collect::<Vec<_>>()
        };
        follow(&mut connection);

        let (hits, count) = find("LOGIN");
        assert_eq!(count, 2);
        assert_eq!((hits[0].session.as_str(), hits[0].times), ("one", 2));
        assert_eq!((hits[0].by_you, hits[0].at_ms), (false, Some(86_409_000)));
        assert_eq!(marked(&hits[0]), ["login"]);
        let (hits, _) = find("login flick");
        assert_eq!((hits.len(), hits[0].by_you, hits[0].place), (1, true, 0));
        assert_eq!(marked(&hits[0]), ["login", "flick"]);
        assert_eq!(marked(&find("read_line.rs").0[0]), ["read_line.rs"]);
        assert_eq!(find("cafe").0[0].session, "two");
        assert_eq!(find("\"form login\"").1, 0);
        assert_eq!(find("\"login form\"").1, 1);
        for nothing in ["secret", "printed", "ogin", "\"", " * "] {
            assert_eq!(find(nothing), (Vec::new(), 0), "{nothing}");
        }

        let first = asked.to_string().len() as u64 + 1;
        let found = places(&database, "login", &claude).unwrap();
        assert_eq!((found.len(), found[0]), (2, 0));
        let around = transcript::around(Agent::Claude, &claude, found[1]).unwrap();
        assert!(around.places.contains(&found[1]) && around.ended);
        assert!(found[1] > first);

        let later = json!({"type":"user","message":{"content":"Ship it"}});
        write("claude.jsonl", &[asked, answered, later]);
        fs::remove_file(&codex).unwrap();
        follow(&mut connection);
        assert_eq!(find("ship").1, 1);
        assert_eq!(find("login").0[0].times, 2);
        assert_eq!(find("menus").1, 0);
        let kept = |table: &str| {
            connection
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get::<_, u64>(0)
                })
                .unwrap()
        };
        assert_eq!((kept("talk"), kept("words")), (1, 3));
        drop(connection);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_excerpt_shows_where_most_of_the_words_are_together() {
        let text = format!("page one {} the login  page\nbroke", "filler ".repeat(80));
        let (shown, marks) = excerpt(&text, &wanted(&terms("login page")));
        assert!(shown.starts_with('…') && shown.ends_with("the login page broke"));
        assert_eq!(marks.len(), 2);
        assert_eq!(&shown[marks[0].clone()], "login");
        let (shown, marks) = excerpt("Straße für alle", &wanted(&terms("fur")));
        assert_eq!((shown.as_str(), marks.len()), ("Straße für alle", 0));
    }
}
