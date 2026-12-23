use super::edits::{Did, Edit, Kind, Line, Part, Record};
use super::text;
use crate::files;
use crate::git;
use crate::git::part::Place;
use crate::local_history::{self, Why};
use crate::system::folded;
use serde::{Deserialize, Serialize};
use similar::{Algorithm, DiffTag, capture_diff_slices_deadline};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const AROUND: usize = 3;
const LONGEST_LOOK: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    until: BTreeMap<String, u64>,
    changes: BTreeSet<u64>,
}

impl Kept {
    pub fn change(&mut self, change: &Change) {
        self.changes.insert(change.key);
    }

    pub fn file(&mut self, file: &Reviewed) {
        self.until.insert(id(&file.path), file.edited_ms);
        for change in &file.changes {
            self.changes.remove(&change.key);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub old: Range<usize>,
    pub new: Range<usize>,
    key: u64,
}

#[derive(Clone, Debug)]
pub struct Reviewed {
    pub path: PathBuf,
    pub name: String,
    edited_ms: u64,
    before: Option<String>,
    now: Option<String>,
    pub changes: Vec<Change>,
}

#[derive(Clone)]
pub struct Step {
    pub at_ms: u64,
    pub title: String,
    pub files: usize,
}

#[derive(Clone)]
pub struct Undone {
    path: PathBuf,
    held: Option<String>,
    left: Option<String>,
}

#[derive(Default)]
pub struct Review {
    pub files: Vec<Reviewed>,
    pub lost: usize,
}

fn split(text: &Option<String>) -> Vec<&str> {
    text.iter()
        .flat_map(|text| text.split_inclusive('\n'))
        .collect()
}

fn id(path: &Path) -> String {
    folded(&path.to_string_lossy())
}

fn bare(line: &str) -> &str {
    line.trim_end_matches(['\n', '\r'])
}

fn read(path: &Path) -> io::Result<Option<String>> {
    match fs::read(path) {
        Ok(bytes) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| io::ErrorKind::InvalidData.into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

struct Spot<'a> {
    at: usize,
    above: &'a [Line],
    below: &'a [Line],
    old: Vec<&'a Line>,
    new: Vec<&'a Line>,
}

fn spots(part: &Part) -> Vec<Spot<'_>> {
    let mut at = part.at;
    let mut found = Vec::new();
    let groups = part
        .lines
        .chunk_by(|one, next| (one.kind == Kind::Same) == (next.kind == Kind::Same))
        .collect::<Vec<_>>();
    for (index, group) in groups.iter().enumerate() {
        let beside = |index: Option<usize>| {
            index
                .and_then(|index| groups.get(index))
                .copied()
                .unwrap_or_default()
        };
        if group[0].kind != Kind::Same {
            let side = |kind| group.iter().filter(|line| line.kind == kind).collect();
            found.push(Spot {
                at,
                above: beside(index.checked_sub(1)),
                below: beside(Some(index + 1)),
                old: side(Kind::Removed),
                new: side(Kind::Added),
            });
        }
        at += group
            .iter()
            .filter(|line| line.kind != Kind::Removed)
            .count();
    }
    found
}

impl Spot<'_> {
    fn find(&self, inside: &[String], held: &[&Line], near: usize) -> Option<usize> {
        for around in (0..=AROUND).rev() {
            let above = &self.above[self.above.len().saturating_sub(around)..];
            let below = &self.below[..self.below.len().min(around)];
            let wanted = above
                .iter()
                .chain(held.iter().copied())
                .chain(below)
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>();
            if wanted.is_empty() || wanted.iter().all(|line| line.trim().is_empty()) {
                continue;
            }
            let near = near.saturating_sub(above.len());
            let mut places = inside
                .windows(wanted.len())
                .enumerate()
                .filter(|(_, lines)| {
                    lines
                        .iter()
                        .map(|line| bare(line))
                        .eq(wanted.iter().copied())
                })
                .map(|(at, _)| at)
                .collect::<Vec<_>>();
            places.sort_by_key(|at| at.abs_diff(near));
            let sure = around == AROUND || places.len() == 1 || places.first() == Some(&near);
            if let Some(at) = places.first().filter(|_| sure) {
                return Some(at + above.len());
            }
        }
        None
    }

    fn shares_a_line(&self, other: &Self) -> bool {
        let mut lines = self.old.iter().chain(&self.new);
        lines.any(|line| {
            line.text.contains(char::is_alphanumeric)
                && other
                    .old
                    .iter()
                    .chain(&other.new)
                    .any(|held| held.text == line.text)
        })
    }
}

fn take_back<'a>(inside: &mut Vec<String>, parts: &'a [Part], lost: &mut Vec<Spot<'a>>) {
    let mut missed = Vec::new();
    let ending = if inside.first().is_some_and(|line| line.ends_with("\r\n")) {
        "\r\n"
    } else {
        "\n"
    };
    for spot in parts.iter().flat_map(spots).rev() {
        if let Some(at) = spot.find(inside, &spot.new, spot.at) {
            let old = spot.old.iter().map(|line| {
                let ending = if line.unended { "" } else { ending };
                format!("{}{ending}", line.text)
            });
            inside.splice(at..at + spot.new.len(), old.collect::<Vec<_>>());
            let last = inside.len().saturating_sub(1);
            for line in &mut inside[..last] {
                if !line.ends_with('\n') {
                    line.push_str(ending);
                }
            }
        } else {
            lost.retain(|later| !later.shares_a_line(&spot));
            if spot.find(inside, &spot.old, spot.at).is_none() {
                missed.push(spot);
            }
        }
    }
    lost.append(&mut missed);
}

fn before(now: &Option<String>, edits: &[&Edit]) -> (Option<String>, usize) {
    let mut lost = Vec::new();
    let mut text = now.as_ref().map(|text| {
        text.split_inclusive('\n')
            .map(str::to_owned)
            .collect::<Vec<_>>()
    });
    for edit in edits.iter().rev() {
        match (&edit.did, &mut text) {
            (Did::Made, _) => (text, lost) = (None, Vec::new()),
            (Did::Deleted(held), None) => {
                text = Some(held.split_inclusive('\n').map(str::to_owned).collect());
            }
            (Did::Deleted(_), Some(_)) => {}
            (Did::Changed(parts), Some(text)) => take_back(text, parts, &mut lost),
            (Did::Changed(parts), None) => lost.extend(parts.iter().flat_map(spots)),
            (Did::Wrote, _) => {
                let held = git::committed(&edit.path).and_then(|held| String::from_utf8(held).ok());
                return (held, lost.len());
            }
        }
    }
    (text.map(|lines| lines.concat()), lost.len())
}

fn key(path: &Path, old: &[&str], new: &[&str], nth: usize) -> u64 {
    let mut hasher = DefaultHasher::new();
    (id(path), old, new, nth).hash(&mut hasher);
    hasher.finish()
}

fn reviewed(
    path: &Path,
    name: String,
    edited_ms: u64,
    before: Option<String>,
    now: Option<String>,
    kept: &BTreeSet<u64>,
) -> Option<Reviewed> {
    let (old, new) = (split(&before), split(&now));
    let mut changes = Vec::new();
    let mut held = Vec::new();
    let mut alike = HashMap::new();
    let until = Instant::now() + LONGEST_LOOK;
    for step in capture_diff_slices_deadline(Algorithm::Myers, &old, &new, Some(until)) {
        let (was, is) = (step.old_range(), step.new_range());
        let nth = alike
            .entry((&old[was.clone()], &new[is.clone()]))
            .and_modify(|nth| *nth += 1)
            .or_insert(0);
        let key = key(path, &old[was.clone()], &new[is.clone()], *nth);
        if step.tag() == DiffTag::Equal || kept.contains(&key) {
            held.extend_from_slice(&new[is]);
        } else {
            let from = held.len();
            held.extend_from_slice(&old[was]);
            changes.push(Change {
                old: from..held.len(),
                new: is,
                key,
            });
        }
    }
    let held = held.concat();
    (!changes.is_empty()).then(|| Reviewed {
        path: path.to_owned(),
        name,
        edited_ms,
        before: before.is_some().then_some(held),
        now,
        changes,
    })
}

pub fn look(record: &Record, since: u64, kept: &Kept, root: &Path) -> Review {
    let mut touched = BTreeMap::<String, (&Path, Vec<&Edit>)>::new();
    let made_up = std::env::temp_dir();
    for edit in &record.edits {
        let id = id(&edit.path);
        let seen = kept.until.get(&id);
        if edit.at_ms >= since
            && seen.is_none_or(|seen| edit.at_ms > *seen)
            && !edit.path.starts_with(&made_up)
        {
            touched
                .entry(id)
                .or_insert_with(|| (&edit.path, Vec::new()))
                .1
                .push(edit);
        }
    }
    let mut review = Review::default();
    for (path, edits) in touched.into_values() {
        let edited_ms = edits.last().map_or(0, |edit| edit.at_ms);
        let Ok(now) = read(path) else {
            review.lost += edits.len();
            continue;
        };
        let (before, lost) = before(&now, &edits);
        review.lost += lost;
        let name = path
            .strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        review
            .files
            .extend(reviewed(path, name, edited_ms, before, now, &kept.changes));
    }
    review.files.sort_by(|one, other| {
        let outside = |file: &Reviewed| !file.path.starts_with(root);
        (outside(one), &one.name).cmp(&(outside(other), &other.name))
    });
    review
}

pub fn steps(record: &Record) -> Vec<Step> {
    let ends = record.asked.iter().skip(1).map(|asked| asked.at_ms);
    let asked = record.asked.iter().zip(ends.chain([u64::MAX]));
    asked
        .filter_map(|(asked, end)| {
            let files = record
                .edits
                .iter()
                .filter(|edit| (asked.at_ms..end).contains(&edit.at_ms))
                .map(|edit| id(&edit.path))
                .collect::<BTreeSet<_>>()
                .len();
            (files > 0).then(|| Step {
                at_ms: asked.at_ms,
                title: text::title(&asked.text).unwrap_or_default(),
                files,
            })
        })
        .collect()
}

impl Reviewed {
    pub fn place(&self, change: &Change) -> Place {
        if change.new.is_empty() {
            Place::Old(change.old.end)
        } else {
            Place::New(change.new.end)
        }
    }

    pub fn patch(&self) -> String {
        let (old, new) = (split(&self.before), split(&self.now));
        let name = &self.name;
        let mut out = format!("diff --git a/{name} b/{name}\n");
        out.push_str(match (&self.before, &self.now) {
            (None, _) => "new file mode 100644\n",
            (_, None) => "deleted file mode 100644\n",
            _ => "",
        });
        let side = |mark, held: &Option<String>| match held {
            Some(_) => format!("{mark}/{name}\t"),
            None => "/dev/null".to_owned(),
        };
        let (from, to) = (side('a', &self.before), side('b', &self.now));
        writeln!(out, "--- {from}\n+++ {to}").ok();
        let apart = |one: &Change, next: &Change| next.new.start - one.new.end <= 2 * AROUND;
        for near in self.changes.chunk_by(apart) {
            let (first, last) = (&near[0], &near[near.len() - 1]);
            let above = first.new.start.min(AROUND);
            let below = (new.len() - last.new.end).min(AROUND);
            let was = first.old.start - above..last.old.end + below;
            let is = first.new.start - above..last.new.end + below;
            let start = |range: &Range<usize>| range.start + usize::from(!range.is_empty());
            writeln!(
                out,
                "@@ -{},{} +{},{} @@",
                start(&was),
                was.len(),
                start(&is),
                is.len()
            )
            .ok();
            let mut put = |mark: char, lines: &[&str]| {
                for line in lines {
                    out.push(mark);
                    out.push_str(line);
                    if !line.ends_with('\n') {
                        out.push_str("\n\\ No newline at end of file\n");
                    }
                }
            };
            let mut at = is.start;
            for change in near {
                put(' ', &new[at..change.new.start]);
                put('-', &old[change.old.clone()]);
                put('+', &new[change.new.clone()]);
                at = change.new.end;
            }
            put(' ', &new[at..is.end]);
        }
        out
    }

    fn without(&self, only: Option<usize>) -> Option<String> {
        self.before.as_ref()?;
        let chosen = only.map_or(0..self.changes.len(), |at| at..at + 1);
        let (old, mut now) = (split(&self.before), split(&self.now));
        for change in self.changes[chosen].iter().rev() {
            now.splice(change.new.clone(), old[change.old.clone()].iter().copied());
        }
        Some(now.concat())
    }

    pub fn undo(&self, only: Option<usize>, data: &Path) -> Result<Undone, String> {
        let done = Undone {
            path: self.path.clone(),
            held: self.now.clone(),
            left: self.without(only),
        };
        swap(&done.path, &done.held, &done.left, data)?;
        Ok(done)
    }
}

impl Undone {
    pub fn put_back(&self, data: &Path) -> Result<(), String> {
        swap(&self.path, &self.left, &self.held, data)
    }
}

fn swap(
    path: &Path,
    from: &Option<String>,
    to: &Option<String>,
    data: &Path,
) -> Result<(), String> {
    let name = files::name(path);
    let told = |error: io::Error| format!("{name}: {error}");
    if read(path).map_err(told)? != *from {
        return Err(format!("{name} has changed since, so it was left alone"));
    }
    if let Some(held) = from {
        local_history::keep_bytes(data, path, held.as_bytes(), Why::Replaced).map_err(told)?;
    }
    match to {
        Some(text) => {
            fs::create_dir_all(path.parent().unwrap_or(path)).map_err(told)?;
            files::write(path, text.as_bytes()).map_err(told)
        }
        None => files::ops::recycle(std::slice::from_ref(&path.to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::repository_with;

    struct Desk {
        root: PathBuf,
        file: PathBuf,
        record: Record,
        kept: Kept,
    }

    impl Desk {
        fn new(name: &str) -> Self {
            let root = std::env::current_dir()
                .unwrap()
                .join("target")
                .join(format!("review-{name}-{}", std::process::id()));
            fs::remove_dir_all(&root).ok();
            fs::create_dir_all(&root).unwrap();
            Self {
                file: root.join("a.txt"),
                root,
                record: Record::default(),
                kept: Kept::default(),
            }
        }

        fn did(&mut self, did: Did) {
            self.record.edits.push(Edit {
                at_ms: self.record.edits.len() as u64 + 1,
                path: self.file.clone(),
                did,
            });
        }

        fn agent_writes(&mut self, text: &str) {
            let old = fs::read_to_string(&self.file).unwrap();
            let patch = similar::TextDiff::from_lines(old.as_str(), text)
                .unified_diff()
                .to_string();
            fs::write(&self.file, text).unwrap();
            self.did(Did::Changed(super::super::edits::parts(&patch)));
        }

        fn look(&self) -> Review {
            super::look(&self.record, 0, &self.kept, &self.root)
        }

        fn undo(&self, change: Option<usize>) -> Undone {
            self.look().files[0].undo(change, &self.root).unwrap()
        }

        fn text(&self) -> String {
            fs::read_to_string(&self.file).unwrap()
        }

        fn clear(self) {
            fs::remove_dir_all(self.root).unwrap();
        }
    }

    fn numbered(lines: usize) -> String {
        (1..=lines).map(|line| format!("line {line}\n")).collect()
    }

    #[test]
    fn only_what_the_agent_did_is_shown_and_undone() {
        let mut desk = Desk::new("own");
        let first = numbered(40);
        fs::write(&desk.file, &first).unwrap();
        desk.agent_writes(&first.replace("line 5\n", "line five\n"));
        desk.agent_writes(
            &desk
                .text()
                .replace("line five\n", "line FIVE\n")
                .replace("line 30\n", "line 30\nadded\n"),
        );
        let mine = desk
            .text()
            .replace("line 1\n", "mine\nline 1\n")
            .replace("line 20\n", "");
        fs::write(&desk.file, &mine).unwrap();
        let review = desk.look();
        assert_eq!((review.files.len(), review.lost), (1, 0));
        let file = &review.files[0];
        assert_eq!(file.changes.len(), 2);
        assert_eq!(file.name, "a.txt");
        let patch = file.patch();
        assert!(patch.contains("-line 5\n+line FIVE\n") && patch.contains("+added\n"));
        assert!(!patch.contains("+mine"));
        let undone = desk.undo(Some(0));
        assert_eq!(desk.text(), mine.replace("line FIVE\n", "line 5\n"));
        assert_eq!(desk.look().files[0].changes.len(), 1);
        undone.put_back(&desk.root).unwrap();
        assert_eq!(desk.text(), mine);
        assert!(undone.put_back(&desk.root).is_err());
        desk.undo(None);
        assert_eq!(
            desk.text(),
            mine.replace("line FIVE\n", "line 5\n")
                .replace("added\n", "")
        );
        let review = desk.look();
        assert!(review.files.is_empty() && review.lost == 0);
        desk.clear();
    }

    #[test]
    fn changes_beside_each_other_are_undone_one_by_one() {
        let mut desk = Desk::new("beside");
        let first = numbered(12);
        fs::write(&desk.file, &first).unwrap();
        desk.agent_writes(
            &first
                .replace("line 4\n", "four\n")
                .replace("line 6\n", "six\n")
                .replace("line 8\n", ""),
        );
        desk.undo(Some(1));
        assert_eq!(desk.look().files[0].changes.len(), 2);
        desk.undo(Some(1));
        assert_eq!(desk.text(), first.replace("line 4\n", "four\n"));
        desk.undo(Some(0));
        assert_eq!(desk.text(), first);
        assert_eq!(desk.look().lost, 0);
        desk.clear();
    }

    #[test]
    fn kept_changes_go_away_until_the_agent_edits_again() {
        let mut desk = Desk::new("kept");
        let first = numbered(20);
        fs::write(&desk.file, &first).unwrap();
        desk.agent_writes(
            &first
                .replace("line 3\n", "same\n")
                .replace("line 15\n", "same\n"),
        );
        let file = desk.look().files.remove(0);
        desk.kept.change(&file.changes[1]);
        let file = desk.look().files.remove(0);
        assert_eq!(file.changes.len(), 1);
        assert!(file.patch().contains("-line 3\n+same\n"));
        desk.undo(None);
        assert_eq!(desk.text(), first.replace("line 15\n", "same\n"));
        desk.agent_writes(&desk.text().replace("line 9\n", "nine\n"));
        let file = desk.look().files.remove(0);
        assert_eq!(file.changes.len(), 1);
        desk.kept.file(&file);
        assert!(desk.look().files.is_empty());
        desk.agent_writes(&desk.text().replace("line 10\n", "ten\n"));
        let review = desk.look();
        assert_eq!(review.files[0].changes.len(), 1);
        assert!(review.files[0].patch().contains("+ten\n"));
        desk.clear();
    }

    #[test]
    fn made_deleted_and_rewritten_files_come_back_as_they_were() {
        let mut desk = Desk::new("whole");
        fs::write(&desk.file, "new\n").unwrap();
        desk.did(Did::Made);
        let patch = desk.look().files[0].patch();
        assert!(patch.contains("new file mode") && patch.contains("--- /dev/null"));
        let undone = desk.undo(None);
        assert!(!desk.file.exists());
        undone.put_back(&desk.root).unwrap();
        assert_eq!(desk.text(), "new\n");
        fs::remove_file(&desk.file).unwrap();
        desk.record.edits.clear();
        desk.did(Did::Deleted("old\nlast".to_owned()));
        assert!(desk.look().files[0].patch().contains("+++ /dev/null"));
        desk.undo(None);
        assert_eq!(desk.text(), "old\nlast");
        desk.clear();

        let root = repository_with("review", &[("a.txt", "one\ntwo\n")]);
        let mut desk = Desk::new("rewritten");
        let made = std::mem::replace(&mut desk.file, root.join("a.txt"));
        fs::write(&desk.file, "one\nthree\n").unwrap();
        desk.did(Did::Wrote);
        let (text, lost) = before(
            &Some(desk.text()),
            &desk.record.edits.iter().collect::<Vec<_>>(),
        );
        assert_eq!((text.as_deref(), lost), (Some("one\ntwo\n"), 0));
        desk.file = made;
        fs::remove_dir_all(root).unwrap();
        desk.clear();
    }

    #[test]
    fn line_endings_stay_and_what_changed_again_is_counted() {
        let mut desk = Desk::new("endings");
        let first = numbered(10).replace('\n', "\r\n") + "last";
        fs::write(&desk.file, &first).unwrap();
        desk.agent_writes(
            &first
                .replace("line 2\r\n", "two\r\nand more\r\n")
                .replace("last", "last\r\nend"),
        );
        assert_eq!(desk.look().files[0].changes.len(), 2);
        desk.undo(None);
        assert_eq!(desk.text(), first);
        desk.agent_writes(&first.replace("line 2\r\n", "two\r\n"));
        fs::write(&desk.file, first.replace("line 2\r\n", "mine\r\n")).unwrap();
        let review = desk.look();
        assert!(review.files.is_empty());
        assert_eq!(review.lost, 1);
        desk.clear();
    }
}
