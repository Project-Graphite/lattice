use super::conversation::without_images;
use super::edits::{self, Did, Edit, Record};
use super::review::{self, Kept, Reviewed};
use super::saved::Saved;
use super::steps::Picture;
use super::transcript::{self, Entry};
use super::{Agent, text};
use crate::{files, git};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

const LINES: usize = 1 << 20;
const FOREIGN: &str = "holds lines this session did not write";
const GONE: &str = "is no longer there";
const AGAIN: &str = "is there again";
const MOVED: &str = "was moved to this place";
const UNKNOWN: &str = "what it held before is not saved";
const UNREADABLE: &str = "could not be read as text";
const OVER: &str = "can't be taken back safely";

#[derive(Clone, Debug, PartialEq)]
pub enum Cut {
    Nothing,
    Row(String),
    Turn(String),
    Message { text: String, nth: usize },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    pub cut: Cut,
    pub at_ms: u64,
    pub text: String,
    pub pictures: Vec<Picture>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Copied {
    pub title: String,
    pub from: String,
    pub until_ms: u64,
}

fn matters(agent: Agent, line: &str) -> bool {
    match agent {
        Agent::Claude => {
            line.contains("\"queued_command\"")
                || line.contains("\"type\":\"user\"") && !line.contains("\"tool_result\"")
        }
        Agent::Codex => line.contains("\"task_started\"") || line.contains("\"role\":\"user\""),
        Agent::Antigravity => line.contains("\"USER_INPUT\""),
    }
}

fn uncut(agent: Agent, transcript: &Path) -> io::Result<BTreeMap<u64, Value>> {
    let mut said = BTreeMap::new();
    if let Some(uncut) = edits::uncut(agent, transcript) {
        for line in BufReader::with_capacity(LINES, File::open(uncut)?).lines() {
            let line = line?;
            if matters(agent, &line)
                && let Ok(row) = serde_json::from_str::<Value>(&line)
                && let Some(step) = row["step_index"].as_u64()
            {
                said.insert(step, row);
            }
        }
    }
    Ok(said)
}

fn find(
    agent: Agent,
    transcript: &Path,
    place: u64,
    is_next: bool,
) -> io::Result<Option<Option<Point>>> {
    let mut uncut = uncut(agent, transcript)?;
    let mut reader = BufReader::with_capacity(LINES, Saved::open(agent, transcript)?);
    let (mut at, mut line) = (0, Vec::new());
    let (mut said, mut turn, mut own) = (Vec::<String>::new(), None, None);
    let mut point = None::<Point>;
    while (is_next || at <= place) && reader.read_until(b'\n', &mut line)? > 0 {
        let here = std::str::from_utf8(&line)
            .ok()
            .filter(|line| matters(agent, line))
            .and_then(|line| serde_json::from_str::<Value>(line).ok());
        if let Some(here) = here {
            let step = here["step_index"].as_u64();
            let here = step.and_then(|step| uncut.remove(&step)).unwrap_or(here);
            let payload = &here["payload"];
            if payload["type"] == "task_started" {
                turn = payload["turn_id"].as_str().map(str::to_owned);
                point = None;
                if at <= place {
                    own = turn.clone();
                }
            }
            let (mut texts, mut pictures, mut is_yours) = (Vec::new(), Vec::new(), false);
            for entry in transcript::entries(agent, &here) {
                is_yours |= matches!(entry, Entry::User(_) | Entry::Picture(_));
                match entry {
                    Entry::User(text) | Entry::Summary(text) => texts.push(text),
                    Entry::Picture(picture) => pictures.push(picture),
                    _ => {}
                }
            }
            if !texts.is_empty() || !pictures.is_empty() {
                let text = texts.join("\n\n");
                let cut = match agent {
                    _ if said.is_empty() => Some(Cut::Nothing),
                    Agent::Claude => here["parentUuid"]
                        .as_str()
                        .map(|id| Cut::Row(id.to_owned())),
                    Agent::Codex => turn.clone().map(Cut::Turn),
                    Agent::Antigravity => Some(Cut::Message {
                        nth: said.iter().filter(|earlier| **earlier == text).count(),
                        text: text.clone(),
                    }),
                };
                said.push(text.clone());
                let earlier = point.take().filter(|_| agent == Agent::Codex);
                point = match earlier {
                    Some(earlier) => Some(Point {
                        text: [earlier.text, text].join("\n\n"),
                        pictures: [earlier.pictures, pictures].concat(),
                        ..earlier
                    }),
                    None => cut.zip(text::at_ms(&here)).map(|(cut, at_ms)| Point {
                        cut,
                        at_ms,
                        text: if pictures.is_empty() {
                            text
                        } else {
                            without_images(&text)
                        },
                        pictures,
                    }),
                };
                let is_it = if is_next {
                    at > place && is_yours && (turn.is_none() || turn != own)
                } else {
                    at == place
                };
                if is_it {
                    return Ok(Some(point));
                }
            }
        }
        at += line.len() as u64;
        line.clear();
    }
    Ok(None)
}

pub fn point(agent: Agent, transcript: &Path, place: u64) -> io::Result<Option<Point>> {
    Ok(find(agent, transcript, place, false)?.flatten())
}

pub fn next(agent: Agent, transcript: &Path, place: u64) -> io::Result<Option<Option<Point>>> {
    let next = find(agent, transcript, place, true)?;
    if let Some(Some(Point {
        cut: Cut::Row(row), ..
    })) = &next
    {
        let row = format!("\"uuid\":\"{row}\"");
        let mut since = File::open(transcript)?;
        since.seek(SeekFrom::Start(place))?;
        for line in BufReader::with_capacity(LINES, since).lines() {
            if line?.contains(&row) {
                return Ok(next);
            }
        }
        return Ok(Some(None));
    }
    Ok(next)
}

pub struct Left {
    pub name: String,
    pub why: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fate {
    Leaves,
    Returns,
    Changes,
}

impl Reviewed {
    pub fn fate(&self) -> Fate {
        match (&self.before, &self.now) {
            (None, _) => Fate::Leaves,
            (_, None) => Fate::Returns,
            _ => Fate::Changes,
        }
    }

    pub fn lines(&self) -> (usize, usize) {
        let changes = self.changes.iter();
        changes.fold((0, 0), |(added, removed), change| {
            (added + change.new.len(), removed + change.old.len())
        })
    }
}

#[derive(Default)]
pub struct Files {
    pub back: Vec<(Reviewed, usize)>,
    pub left: Vec<Left>,
}

fn alike(held: &[String], whole: &str) -> bool {
    held.concat().lines().eq(whole.lines())
}

fn written(record: &Record, edit: &Edit) -> Option<String> {
    let mut whole = record.whole.iter();
    whole
        .find(|whole| whole.at_ms == edit.at_ms && whole.path == edit.path)
        .map(|whole| whole.text.clone())
}

fn was_there(record: &Record, edit: &Edit, whole: &str) -> bool {
    let id = review::id(&edit.path);
    let mut earlier = record.edits.iter().rev();
    earlier
        .find(|earlier| earlier.at_ms < edit.at_ms && review::id(&earlier.path) == id)
        .is_some_and(|earlier| !matches!(earlier.did, Did::Deleted(_)))
        || git::committed(&edit.path)
            .is_some_and(|held| !String::from_utf8_lossy(&held).lines().eq(whole.lines()))
}

fn before(
    agent: Agent,
    record: &Record,
    edits: &[&Edit],
    now: &Option<String>,
) -> Result<(Option<String>, usize), &'static str> {
    let (mut lost, mut unfound, mut is_gone) = (Vec::new(), 0, false);
    let is_untouched = edits.last().is_none_or(|edit| {
        let edited = UNIX_EPOCH + Duration::from_millis(edit.at_ms);
        !files::ops::edited_since(&edit.path, edited)
    });
    let mut held = now.as_deref().map(review::lines);
    for &edit in edits.iter().rev() {
        let is_moved = |(at, path): &(u64, _)| *at == edit.at_ms && *path == edit.path;
        if record.moved.iter().any(is_moved) {
            return Err(MOVED);
        }
        match (&edit.did, &mut held) {
            (Did::Changed(parts), Some(held)) => {
                review::take_back(held, parts, &mut lost, Some(is_untouched));
            }
            (Did::Replaced { at, pieces }, Some(held)) => {
                unfound += review::put_back(held, *at, pieces, true);
            }
            (Did::Deleted(text), None) => (held, is_gone) = (Some(review::lines(text)), false),
            (Did::Deleted(_), Some(_)) => return Err(AGAIN),
            (Did::Made, None) => {
                let text = written(record, edit).unwrap_or_default();
                is_gone = agent == Agent::Codex && was_there(record, edit, &text);
            }
            (Did::Made, Some(whole)) => {
                let text = written(record, edit).filter(|text| alike(whole, text));
                let text = text.ok_or(FOREIGN)?;
                if agent == Agent::Codex && was_there(record, edit, &text) {
                    return Err(UNKNOWN);
                }
                (held, lost, unfound) = (None, Vec::new(), 0);
            }
            (Did::Wrote, Some(_)) => return Err(UNKNOWN),
            (Did::Changed(_) | Did::Replaced { .. } | Did::Wrote, None) => is_gone = true,
        }
    }
    if is_gone {
        return Err(if now.is_some() { UNKNOWN } else { GONE });
    }
    Ok((held.map(|held| held.concat()), lost.len() + unfound))
}

pub fn files(agent: Agent, record: &Record, since: u64, root: &Path) -> Files {
    let mut files = Files::default();
    for (path, edits) in review::touched(record, since, &Kept::default()).into_values() {
        let name = review::named(path, root);
        let found = review::read(path)
            .map_err(|_| UNREADABLE)
            .and_then(|now| Ok((before(agent, record, &edits, &now)?, now)));
        let why = match found {
            Ok(((before, lost), now)) => {
                let edited_ms = edits.last().map_or(0, |edit| edit.at_ms);
                let none = BTreeSet::new();
                let (was, is) = (before.clone(), now.clone());
                let file = review::reviewed(path, name.clone(), edited_ms, was, is, &none);
                let is_an_empty_file = before.is_some() != now.is_some();
                let file = file.or_else(|| {
                    is_an_empty_file.then(|| Reviewed {
                        path: path.to_owned(),
                        name: name.clone(),
                        edited_ms,
                        before,
                        now,
                        changes: Vec::new(),
                    })
                });
                match file {
                    Some(file) => {
                        files.back.push((file, lost));
                        continue;
                    }
                    None if lost == 0 => continue,
                    None => OVER,
                }
            }
            Err(why) => why,
        };
        files.left.push(Left { name, why });
    }
    files
}

#[cfg(test)]
mod tests {
    use super::super::edits::{Whole, parts};
    use super::*;
    use crate::git::tests::repository_with;
    use serde_json::json;
    use std::fs;
    use std::path::PathBuf;
    use std::time::Instant;

    struct Desk {
        agent: Agent,
        root: PathBuf,
        record: Record,
    }

    impl Desk {
        fn new(name: &str, agent: Agent) -> Self {
            let root = std::env::current_dir()
                .unwrap()
                .join("target")
                .join(format!("back-{name}-{}", std::process::id()));
            fs::remove_dir_all(&root).ok();
            fs::create_dir_all(&root).unwrap();
            Self {
                agent,
                root,
                record: Record::default(),
            }
        }

        fn path(&self, name: &str) -> PathBuf {
            self.root.join(name)
        }

        fn text(&self, name: &str) -> String {
            fs::read_to_string(self.path(name)).unwrap()
        }

        fn holds(&self, name: &str, text: &str) {
            fs::write(self.path(name), text).unwrap();
        }

        fn did(&mut self, name: &str, did: Did) -> u64 {
            let at_ms = self.record.edits.len() as u64 + 1;
            let path = self.path(name);
            self.record.edits.push(Edit { at_ms, path, did });
            at_ms
        }

        fn changes(&mut self, name: &str, text: &str) -> u64 {
            let patch = similar::TextDiff::from_lines(self.text(name).as_str(), text)
                .unified_diff()
                .context_radius(if self.agent == Agent::Codex { 1 } else { 3 })
                .to_string();
            self.holds(name, text);
            self.did(name, Did::Changed(parts(&patch)))
        }

        fn writes(&mut self, name: &str, text: &str, did: Did) -> u64 {
            self.holds(name, text);
            let at_ms = self.did(name, did);
            self.record.whole.push(Whole {
                at_ms,
                path: self.path(name),
                text: text.to_owned(),
            });
            at_ms
        }

        fn files(&self, since: u64) -> Files {
            files(self.agent, &self.record, since, &self.root)
        }

        fn left(&self, since: u64) -> Vec<(String, &'static str)> {
            let files = self.files(since);
            assert!(files.back.is_empty());
            let left = files.left.into_iter();
            left.map(|left| (left.name, left.why)).collect()
        }

        fn go_back(&self, since: u64) -> Vec<review::Undone> {
            let files = self.files(since).back.into_iter();
            files
                .map(|(file, _)| file.undo(None, &self.root).unwrap())
                .collect()
        }

        fn clear(self) {
            fs::remove_dir_all(self.root).unwrap();
        }
    }

    fn numbered(lines: usize) -> String {
        (1..=lines).map(|line| format!("line {line}\n")).collect()
    }

    #[test]
    fn files_go_back_to_the_message_and_what_others_wrote_stays() {
        let mut desk = Desk::new("others", Agent::Claude);
        let first = numbered(40);
        desk.holds("a.txt", &first);
        desk.changes("a.txt", &first.replace("line 5\n", "five\n"));
        let since = desk.changes(
            "a.txt",
            &desk.text("a.txt").replace("line 20\n", "twenty\nmore\n"),
        );
        desk.changes("a.txt", &desk.text("a.txt").replace("twenty\n", "TWENTY\n"));
        let mine = desk
            .text("a.txt")
            .replace("line 1\n", "mine\nline 1\n")
            .replace("line 35\n", "");
        desk.holds("a.txt", &mine);
        let files = desk.files(since);
        assert_eq!((files.back.len(), files.back[0].1), (1, 0));
        assert!(files.left.is_empty());
        let undone = desk.go_back(since);
        assert_eq!(
            desk.text("a.txt"),
            mine.replace("TWENTY\nmore\n", "line 20\n")
        );
        assert!(desk.files(since).back.is_empty() && desk.files(since).left.is_empty());
        undone[0].put_back(&desk.root).unwrap();
        assert_eq!(desk.text("a.txt"), mine);
        desk.clear();
    }

    #[test]
    fn a_made_file_goes_only_when_nobody_else_wrote_in_it() {
        let mut desk = Desk::new("made", Agent::Claude);
        let since = desk.writes("new.txt", "one\ntwo\n", Did::Made);
        desk.changes("new.txt", "one\ntwo\nthree\n");
        desk.holds("new.txt", "one\r\ntwo\r\nthree\r\n");
        let undone = desk.go_back(since);
        assert!(!desk.path("new.txt").exists());
        assert!(desk.files(since).back.is_empty() && desk.files(since).left.is_empty());
        undone[0].put_back(&desk.root).unwrap();
        assert_eq!(desk.text("new.txt"), "one\r\ntwo\r\nthree\r\n");
        desk.holds("new.txt", "one\ntwo\nmine\nthree\n");
        assert_eq!(desk.left(since), [("new.txt".to_owned(), FOREIGN)]);
        desk.holds("new.txt", "one\nTWO\nthree\n");
        assert_eq!(desk.left(since), [("new.txt".to_owned(), FOREIGN)]);
        desk.record.whole.clear();
        desk.holds("new.txt", "one\ntwo\nthree\n");
        assert_eq!(desk.left(since), [("new.txt".to_owned(), FOREIGN)]);
        desk.clear();
    }

    #[test]
    fn what_somebody_wrote_over_the_agent_stays_and_is_counted() {
        let mut desk = Desk::new("over", Agent::Claude);
        let first = numbered(30);
        desk.holds("a.txt", &first);
        let since = desk.changes(
            "a.txt",
            &first
                .replace("line 3\n", "three\n")
                .replace("line 25\n", "twenty-five\n"),
        );
        desk.holds("a.txt", &desk.text("a.txt").replace("three\n", "mine\n"));
        let files = desk.files(since);
        assert_eq!((files.back.len(), files.back[0].1), (1, 1));
        desk.go_back(since);
        assert_eq!(desk.text("a.txt"), first.replace("line 3\n", "mine\n"));
        assert_eq!(desk.left(since), [("a.txt".to_owned(), OVER)]);
        desk.clear();
    }

    #[test]
    fn a_line_like_the_agents_that_stands_elsewhere_stays() {
        let mut desk = Desk::new("alike", Agent::Claude);
        let first = "[gate]\nopen = false\nwide = 3\n\n[pond]\ndeep = 2\nopen = true\n";
        desk.holds("a.txt", first);
        let since = desk.changes("a.txt", &first.replace("open = false", "open = true"));
        let changed = desk.text("a.txt");
        for held in [
            changed.replacen("open = true", "open = maybe", 1),
            changed.replacen("open = true\n", "", 1),
            format!(
                "mine\n{}",
                changed.replacen("open = true", "open = maybe", 1)
            ),
        ] {
            desk.holds("a.txt", &held);
            assert_eq!(desk.left(since), [("a.txt".to_owned(), OVER)]);
        }
        desk.holds("a.txt", &format!("mine\n{changed}and mine\n"));
        desk.go_back(since);
        assert_eq!(desk.text("a.txt"), format!("mine\n{first}and mine\n"));

        let block = "{\n  open = false\n}\n";
        let first = format!("{block}{}one\ntwo\n", block.repeat(3));
        desk.holds("b.txt", &first);
        let changed = format!("{}one\nTWO\n", block.repeat(4).replace("false", "true"));
        let since = desk.changes("b.txt", &changed);
        let mine = changed.replacen("open = true", "open = maybe", 1);
        desk.holds("b.txt", &mine);
        assert_eq!(desk.files(since).back[0].1, 1);
        desk.go_back(since);
        assert_eq!(
            desk.text("b.txt"),
            first.replacen("open = false", "open = maybe", 1)
        );
        desk.clear();
    }

    #[test]
    fn a_change_whose_place_cannot_be_told_stays() {
        let mut desk = Desk::new("unsure", Agent::Codex);
        let patch =
            |at: u32, lines: &str| Did::Changed(parts(&format!("@@ -{at},3 +{at},3 @@\n{lines}")));
        let block = "{\nshut\n}\n";
        let changed = [block, "{\nopen\n}\n", block].concat();
        desk.holds("a.txt", &changed);
        let since = desk.did("a.txt", patch(4, " {\n-shut\n+open\n }\n"));
        desk.holds("a.txt", &format!("mine\n{changed}"));
        assert_eq!(desk.left(since), [("a.txt".to_owned(), OVER)]);
        desk.holds("a.txt", &format!("{changed}mine\n"));
        desk.go_back(since);
        assert_eq!(desk.text("a.txt"), format!("{}mine\n", block.repeat(3)));
        desk.clear();
    }

    #[test]
    fn an_entry_like_the_agents_that_came_to_its_place_stays() {
        let mut desk = Desk::new("entries", Agent::Claude);
        let entry = |name: &str, cpu: u32| {
            format!(
                "- name: {name}\n  kind: web\n  resources:\n    limits:\n      cpu: {cpu}\n      memory: 1\n"
            )
        };
        for cpu in [1, 2] {
            let first = [entry("a", cpu), entry("b", 2), entry("c", 1)].concat();
            desk.holds("a.txt", &first);
            let changed = [entry("a", cpu), entry("b", 1), entry("c", 1)].concat();
            let since = desk.changes("a.txt", &changed);
            for held in [
                format!("{}{changed}", entry("mine", 3)),
                changed.replace(&entry("b", 1), ""),
                changed.replace(&entry("a", cpu), ""),
                changed.replace(&entry("b", 1), &entry("b", 1).replace("web", "mine")),
            ] {
                desk.holds("a.txt", &held);
                assert_eq!(desk.left(since), [("a.txt".to_owned(), OVER)]);
            }
            desk.holds("a.txt", &format!("{changed}mine\n"));
            desk.go_back(since);
            assert_eq!(desk.text("a.txt"), format!("{first}mine\n"));
            assert!(desk.files(since).back.is_empty() && desk.files(since).left.is_empty());
            desk.record = Record::default();
        }
        desk.holds("b.txt", &[entry("a", 2), entry("b", 1)].concat());
        let mended = entry("a", 1).replace("resources", "uses");
        let since = desk.changes("b.txt", &[mended, entry("b", 1)].concat());
        desk.holds("b.txt", &entry("b", 1));
        assert_eq!(desk.left(since), [("b.txt".to_owned(), OVER)]);

        desk.agent = Agent::Codex;
        for cpu in [1, 2] {
            let first = [entry("a", cpu), entry("b", 2), entry("c", 1)].concat();
            desk.holds("a.txt", &first);
            let changed = [entry("a", cpu), entry("b", 1), entry("c", 1)].concat();
            let since = desk.changes("a.txt", &changed);
            for held in [
                format!("{}{changed}", entry("mine", 3)),
                changed.replace(&entry("a", cpu), ""),
                changed.replace(&entry("b", 1), &entry("b", 3)),
            ] {
                desk.holds("a.txt", &held);
                assert_eq!(desk.left(since), [("a.txt".to_owned(), OVER)]);
            }
            desk.holds("a.txt", &changed);
            for edit in &mut desk.record.edits {
                edit.at_ms += 1 << 42;
            }
            desk.go_back(since + (1 << 42));
            assert_eq!(desk.text("a.txt"), first);
            desk.record = Record::default();
        }
        desk.clear();
    }

    #[test]
    fn thousands_of_equal_changes_are_decided_quickly() {
        let mut desk = Desk::new("equal", Agent::Codex);
        let many = 4_000;
        let [shut, open] = ["shut", "open"].map(|gate| format!("{{\n{gate}\n}}\n").repeat(many));
        let patch = format!("@@ -1 +1 @@\n{}", " {\n-shut\n+open\n }\n".repeat(many));
        desk.did("a.txt", Did::Changed(parts(&patch)));
        let before = |now: &String| {
            let edits = [&desk.record.edits[0]];
            before(desk.agent, &desk.record, &edits, &Some(now.clone())).unwrap()
        };
        let began = Instant::now();
        assert_eq!(before(&open), (Some(shut.clone()), 0));
        assert_eq!(before(&shut), (Some(shut), 0));
        desk.holds("a.txt", &open);
        assert_eq!(before(&open), (Some(open), many));
        assert!(began.elapsed() < Duration::from_secs(10));
        desk.clear();
    }

    #[test]
    fn deleted_moved_and_lost_files_are_told_apart() {
        let mut desk = Desk::new("deleted", Agent::Codex);
        desk.holds("a.txt", "one\n");
        let changed = desk.changes("a.txt", "two\n");
        fs::remove_file(desk.path("a.txt")).unwrap();
        assert_eq!(desk.left(changed), [("a.txt".to_owned(), GONE)]);
        let deleted = desk.did("a.txt", Did::Deleted("two\n".to_owned()));
        let undone = desk.go_back(changed);
        assert_eq!(desk.text("a.txt"), "one\n");
        undone[0].put_back(&desk.root).unwrap();
        assert!(!desk.path("a.txt").exists());
        desk.go_back(deleted);
        assert_eq!(desk.text("a.txt"), "two\n");
        desk.holds("a.txt", "somebody made it anew\n");
        assert_eq!(desk.left(changed), [("a.txt".to_owned(), AGAIN)]);
        desk.holds("b.txt", "one\n");
        let moved = desk.changes("b.txt", "two\n");
        desk.record.moved.push((moved, desk.path("b.txt")));
        assert_eq!(desk.left(moved), [("b.txt".to_owned(), MOVED)]);
        desk.holds("b.txt", "two\n");
        fs::write(desk.path("c.bin"), [0xff, 0xfe, 0]).unwrap();
        let read = desk.did("c.bin", Did::Changed(Vec::new()));
        assert_eq!(desk.left(read), [("c.bin".to_owned(), UNREADABLE)]);
        desk.clear();
    }

    #[test]
    fn a_file_codex_wrote_over_is_not_taken_for_a_new_one() {
        let mut desk = Desk::new("again", Agent::Codex);
        desk.holds("a.txt", "one\n");
        desk.changes("a.txt", "two\n");
        let since = desk.writes("a.txt", "all new\n", Did::Made);
        assert_eq!(desk.left(since), [("a.txt".to_owned(), UNKNOWN)]);
        let made = desk.writes("b.txt", "new\n", Did::Made);
        assert_eq!(desk.go_back(made).len(), 1);
        assert!(!desk.path("b.txt").exists());
        desk.clear();
        let root = repository_with("back", &[("a.txt", "one\n"), ("b.txt", "new\n")]);
        let mut desk = Desk::new("committed", Agent::Codex);
        let made = std::mem::replace(&mut desk.root, root.clone());
        desk.writes("a.txt", "all new\n", Did::Made);
        desk.writes("b.txt", "new\n", Did::Made);
        let earlier = |at: usize, now: Option<&str>| {
            let edits = [&desk.record.edits[at]];
            before(Agent::Codex, &desk.record, &edits, &now.map(str::to_owned))
        };
        assert_eq!(earlier(0, Some("all new\n")), Err(UNKNOWN));
        assert_eq!(earlier(0, None), Err(GONE));
        assert_eq!(earlier(1, Some("new\n")), Ok((None, 0)));
        desk.root = made;
        fs::remove_dir_all(root).unwrap();
        desk.clear();
    }

    #[test]
    fn a_file_antigravity_wrote_whole_stays_as_it_is() {
        let mut desk = Desk::new("whole", Agent::Antigravity);
        desk.did("a.txt", Did::Wrote);
        desk.holds("a.txt", "two\n");
        let since = desk.did("a.txt", Did::Wrote);
        assert_eq!(desk.left(since), [("a.txt".to_owned(), UNKNOWN)]);
        fs::remove_file(desk.path("a.txt")).unwrap();
        assert_eq!(desk.left(since), [("a.txt".to_owned(), GONE)]);
        desk.clear();
    }

    #[test]
    fn a_file_made_anew_after_it_was_lost_stays() {
        let mut desk = Desk::new("anew", Agent::Claude);
        desk.holds("a.txt", "one\n");
        let since = desk.changes("a.txt", "two\n");
        fs::remove_file(desk.path("a.txt")).unwrap();
        let made = desk.writes("a.txt", "new\n", Did::Made);
        assert_eq!(desk.left(since), [("a.txt".to_owned(), UNKNOWN)]);
        fs::remove_file(desk.path("a.txt")).unwrap();
        assert_eq!(desk.left(since), [("a.txt".to_owned(), GONE)]);
        desk.holds("a.txt", "new\n");
        assert_eq!(desk.go_back(made).len(), 1);
        assert!(!desk.path("a.txt").exists());
        desk.clear();
    }

    #[test]
    fn empty_files_go_and_come_back_too() {
        let mut desk = Desk::new("empty", Agent::Codex);
        let made = desk.writes("made.txt", "", Did::Made);
        desk.did("deleted.txt", Did::Deleted(String::new()));
        let undone = desk.go_back(made);
        assert_eq!(undone.len(), 2);
        assert!(!desk.path("made.txt").exists());
        assert_eq!(desk.text("deleted.txt"), "");
        for undone in &undone {
            undone.put_back(&desk.root).unwrap();
        }
        assert_eq!(desk.text("made.txt"), "");
        assert!(!desk.path("deleted.txt").exists());
        desk.clear();
    }

    #[test]
    fn replaced_text_goes_back_only_where_the_agent_put_it() {
        let mut desk = Desk::new("replaced", Agent::Antigravity);
        let replaced = |at, old: &str, new: &str| Did::Replaced {
            at,
            pieces: vec![(old.to_owned(), new.to_owned())],
        };
        desk.holds("a.txt", "a\nstop();\nb\n");
        let since = desk.did("a.txt", replaced(Some(2), "go();", "stop();"));
        let undone = desk.go_back(since);
        assert_eq!(desk.text("a.txt"), "a\ngo();\nb\n");
        undone[0].put_back(&desk.root).unwrap();
        for held in [
            "a\nstop();\nb\nstop();\n",
            "a\nstop(); stop();\nb\n",
            "mine();\na\nstop();\nb\n",
            "a\nmine();\nb\n",
        ] {
            desk.holds("a.txt", held);
            assert_eq!(desk.left(since), [("a.txt".to_owned(), OVER)]);
        }
        desk.holds("b.txt", "mine\r\nup();\r\ndown();\r\nend\r\n");
        let since = desk.did("b.txt", replaced(None, "left();", "up();\ndown();"));
        desk.go_back(since);
        assert_eq!(desk.text("b.txt"), "mine\r\nleft();\r\nend\r\n");
        let since = desk.did("c.txt", replaced(Some(2), "foo", "bar"));
        for held in ["a\nbarrier\n", "a\nx = bar;\n", "a\ncrossbar\n"] {
            desk.holds("c.txt", held);
            assert_eq!(desk.left(since), [("c.txt".to_owned(), OVER)]);
        }
        desk.holds("c.txt", "a\n    bar\nb\n");
        desk.go_back(since);
        assert_eq!(desk.text("c.txt"), "a\n    foo\nb\n");
        let since = desk.did("e.txt", replaced(Some(1), "up();", "up();\ndown();\n"));
        desk.holds("e.txt", "up();\ndown();\nmine();\n");
        assert_eq!(desk.left(since), [("e.txt".to_owned(), OVER)]);
        desk.holds("e.txt", "up();\ndown();\n\nmine();\n");
        desk.go_back(since);
        assert_eq!(desk.text("e.txt"), "up();\nmine();\n");
        let since = desk.did("d.txt", replaced(None, "left();", "up();\ndown()"));
        desk.holds("d.txt", "up();\ndown().then(mine);\n");
        assert_eq!(desk.left(since), [("d.txt".to_owned(), OVER)]);
        desk.clear();
    }

    #[test]
    fn text_the_agent_took_out_is_not_put_back_by_guessing() {
        let mut desk = Desk::new("taken", Agent::Antigravity);
        let removed = |old: &str, new: &str| Did::Replaced {
            at: Some(1),
            pieces: vec![(old.to_owned(), new.to_owned())],
        };
        desk.holds("a.txt", "one\nstop();\n");
        let since = desk.did("a.txt", removed("stop();", ""));
        assert_eq!(desk.left(since), [("a.txt".to_owned(), OVER)]);
        desk.holds("b.txt", "up();\ndown();\nup();\ndown();\nup();\n");
        let since = desk.did("b.txt", removed("left();", "up();\ndown();\nup();"));
        assert_eq!(desk.left(since), [("b.txt".to_owned(), OVER)]);
        desk.clear();
    }

    #[test]
    fn a_file_changed_after_it_was_listed_is_left_alone() {
        let mut desk = Desk::new("since", Agent::Claude);
        desk.holds("a.txt", "one\n");
        let since = desk.changes("a.txt", "two\n");
        let files = desk.files(since);
        desk.holds("a.txt", "two\nmine\n");
        let problem = files.back[0].0.undo(None, &desk.root).err().unwrap();
        assert_eq!(problem, "a.txt has changed since, so it was left alone");
        assert_eq!(desk.text("a.txt"), "two\nmine\n");
        desk.clear();
    }

    fn saved(name: &str, lines: &[Value]) -> (PathBuf, Vec<u64>) {
        let path = std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
        let lines = lines.iter().map(|line| format!("{line}\n"));
        let lines = lines.collect::<Vec<_>>();
        fs::write(&path, lines.concat()).unwrap();
        let places = lines.iter().scan(0, |at, line| {
            let place = *at;
            *at += line.len() as u64;
            Some(place)
        });
        (path, places.collect())
    }

    #[test]
    fn a_message_is_found_with_the_row_before_it() {
        let said = |id: &str, parent: Value, text: &str| {
            json!({"type":"user","uuid":id,"parentUuid":parent,
                "timestamp":"1970-01-01T00:00:05Z","message":{"content":text}})
        };
        let (path, places) = saved(
            "back-claude",
            &[
                json!({"type":"attachment","uuid":"h","parentUuid":null,"attachment":{"type":"hook"}}),
                said("a", json!("h"), "One"),
                json!({"type":"assistant","uuid":"b","parentUuid":"a","message":{"content":[]}}),
                said("c", json!("b"), "Two"),
                json!({"type":"attachment","uuid":"d","parentUuid":"c","timestamp":"1970-01-01T00:00:09Z",
                    "attachment":{"type":"queued_command","prompt":"Three","origin":{"kind":"human"}}}),
            ],
        );
        let point = |at: usize| point(Agent::Claude, &path, places[at]).unwrap();
        assert_eq!(point(1).unwrap().cut, Cut::Nothing);
        let second = point(3).unwrap();
        assert_eq!(second.cut, Cut::Row("b".to_owned()));
        assert_eq!((second.at_ms, second.text.as_str()), (5_000, "Two"));
        let third = point(4).unwrap();
        assert_eq!(third.cut, Cut::Row("c".to_owned()));
        assert_eq!((third.at_ms, third.text.as_str()), (9_000, "Three"));
        assert_eq!(point(2), None);
        let next = |at: usize| next(Agent::Claude, &path, places[at]).unwrap();
        assert_eq!(next(2), Some(Some(second)));
        assert_eq!(next(3), Some(Some(third)));
        assert_eq!(next(4), None);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_message_that_is_only_a_picture_ends_the_answer_before_it() {
        let picture = json!([{"type":"image","source":{"type":"base64","data":"iVBORw=="}}]);
        let row = |kind: &str, id: &str, parent: &str, content: Value| {
            json!({"type":kind,"uuid":id,"parentUuid":parent,
                "timestamp":"1970-01-01T00:00:05Z","message":{"content":content}})
        };
        let (path, places) = saved(
            "back-picture",
            &[
                row("user", "a", "", json!("One")),
                row(
                    "assistant",
                    "b",
                    "a",
                    json!([{"type":"text","text":"Looking"}]),
                ),
                row(
                    "user",
                    "c",
                    "b",
                    json!([{"type":"tool_result","content":picture}]),
                ),
                row(
                    "assistant",
                    "d",
                    "c",
                    json!([{"type":"text","text":"Seen"}]),
                ),
                row("user", "e", "d", picture.clone()),
                row(
                    "assistant",
                    "f",
                    "e",
                    json!([{"type":"text","text":"A gate"}]),
                ),
                json!({"type":"attachment","uuid":"g","parentUuid":"f","timestamp":"1970-01-01T00:00:09Z",
                    "attachment":{"type":"queued_command","prompt":picture,"origin":{"kind":"human"}}}),
            ],
        );
        let next = |at: usize| next(Agent::Claude, &path, places[at]).unwrap().unwrap();
        for at in [1, 3] {
            let point = next(at).unwrap();
            assert_eq!(point.cut, Cut::Row("d".to_owned()));
            assert_eq!((point.text.as_str(), point.pictures.len()), ("", 1));
        }
        assert_eq!(next(5).unwrap().cut, Cut::Row("f".to_owned()));
        fs::remove_file(path).unwrap();

        let begun =
            |id: &str| json!({"type":"event_msg","payload":{"type":"task_started","turn_id":id}});
        let said = |role: &str, part: Value| {
            json!({"type":"response_item","timestamp":"1970-01-01T00:00:05Z",
                "payload":{"type":"message","role":role,"content":[part]}})
        };
        let picture = json!({"type":"input_image","image_url":"data:image/png;base64,iVBORw=="});
        let (path, places) = saved(
            "back-codex-picture",
            &[
                begun("t1"),
                said("user", json!({"text":"One"})),
                said("assistant", json!({"text":"Looking"})),
                said("user", picture.clone()),
                begun("t2"),
                said("user", picture),
            ],
        );
        let point = super::next(Agent::Codex, &path, places[2])
            .unwrap()
            .unwrap();
        assert_eq!(point.unwrap().cut, Cut::Turn("t2".to_owned()));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn an_answer_left_behind_by_going_back_in_the_terminal_is_not_cut_before_it() {
        let row = |kind: &str, id: &str, parent: Value| {
            json!({"type":kind,"uuid":id,"parentUuid":parent,
                "timestamp":"1970-01-01T00:00:05Z","message":{"content":"Said"}})
        };
        let (path, places) = saved(
            "back-rewound",
            &[
                row("user", "a", json!(null)),
                row("assistant", "b", json!("a")),
                row("user", "c", json!("b")),
                row("assistant", "d", json!("c")),
                row("user", "e", json!("b")),
            ],
        );
        let next = |at: usize| next(Agent::Claude, &path, places[at]).unwrap();
        assert_eq!(next(1).unwrap().unwrap().cut, Cut::Row("b".to_owned()));
        assert_eq!(next(3), Some(None));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_codex_turn_goes_back_with_all_that_was_said_in_it() {
        let begun =
            |id: &str| json!({"type":"event_msg","payload":{"type":"task_started","turn_id":id}});
        let said = |second: u32, text: &str| {
            json!({"type":"response_item","timestamp":format!("1970-01-01T00:00:{second:02}Z"),
                "payload":{"type":"message","role":"user","content":[{"text":text}]}})
        };
        let (path, places) = saved(
            "back-codex",
            &[
                begun("t1"),
                said(1, "<environment_context>here</environment_context>"),
                said(1, "One"),
                begun("t2"),
                said(4, "Two"),
                said(6, "And this"),
                json!({"type":"response_item","payload":{"type":"message","role":"assistant",
                    "content":[{"text":"Done"}]}}),
            ],
        );
        let point = |at: usize| point(Agent::Codex, &path, places[at]).unwrap().unwrap();
        assert_eq!(point(2).cut, Cut::Nothing);
        assert_eq!(point(4).cut, Cut::Turn("t2".to_owned()));
        let steered = point(5);
        assert_eq!(steered.cut, Cut::Turn("t2".to_owned()));
        assert_eq!(
            (steered.at_ms, steered.text.as_str()),
            (4_000, "Two\n\nAnd this")
        );
        let next = |at: usize| next(Agent::Codex, &path, places[at]).unwrap();
        assert_eq!(next(2), Some(Some(point(4))));
        assert_eq!((next(4), next(6)), (None, None));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_message_without_a_turn_or_a_time_is_no_place_to_go_back_to() {
        let said = |at: Option<&str>, text: &str| {
            json!({"type":"response_item","timestamp":at,
                "payload":{"type":"message","role":"user","content":[{"text":text}]}})
        };
        let at = Some("1970-01-01T00:00:01Z");
        let (path, places) = saved(
            "back-unsure",
            &[said(None, "One"), said(at, "Two"), said(at, "Three")],
        );
        assert_eq!(point(Agent::Codex, &path, places[0]).unwrap(), None);
        assert_eq!(point(Agent::Codex, &path, places[1]).unwrap(), None);
        assert_eq!(next(Agent::Codex, &path, places[1]).unwrap(), Some(None));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn an_antigravity_message_is_counted_among_the_same_ones() {
        let said = |text: &str| json!({"type":"USER_INPUT","created_at":"1970-01-01T00:00:01Z","content":text});
        let (path, places) = saved(
            "back-antigravity",
            &[said("Go on"), said("Mend it"), said("Go on"), said("Go on")],
        );
        let cut = |at: usize| {
            point(Agent::Antigravity, &path, places[at])
                .unwrap()
                .unwrap()
                .cut
        };
        let message = |text: &str, nth| Cut::Message {
            text: text.to_owned(),
            nth,
        };
        assert_eq!(cut(0), Cut::Nothing);
        assert_eq!(cut(1), message("Mend it", 0));
        assert_eq!(cut(3), message("Go on", 2));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_long_antigravity_message_is_read_from_its_uncut_log() {
        let folder = std::env::temp_dir().join(format!("lattice-uncut-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let said = |step: u32, text: &str| {
            json!({"type":"USER_INPUT","step_index":step,
                "created_at":"1970-01-01T00:00:01Z","content":text})
        };
        let row = |step: u32, text: &str| format!("{}\n", said(step, text));
        let short = [row(0, "Hello"), row(4, "Mend the g")];
        let path = folder.join("transcript.jsonl");
        fs::write(&path, short.concat()).unwrap();
        let whole = [row(0, "Hello"), row(4, "Mend the gate, please")];
        fs::write(folder.join("transcript_full.jsonl"), whole.concat()).unwrap();
        let place = short[0].len() as u64;
        let point = point(Agent::Antigravity, &path, place).unwrap().unwrap();
        assert_eq!(point.text, "Mend the gate, please");
        fs::remove_dir_all(folder).unwrap();
    }
}
