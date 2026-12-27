use super::edits::{Did, Edit, Kind, Line, Part, Record};
use super::{Agent, text};
use crate::files;
use crate::git;
use crate::git::part::Place;
use crate::local_history::{self, Why};
use crate::system::folded;
use crate::wsl;
use serde::{Deserialize, Serialize};
use similar::{Algorithm, DiffTag, capture_diff_slices_deadline};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::ops::{Range, RangeFrom};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const AROUND: usize = 3;
pub(super) const LONGEST_LOOK: Duration = Duration::from_secs(2);
const LONGEST_GLANCE: Duration = Duration::from_millis(500);
const LEAST_DIFF: Duration = Duration::from_millis(100);
pub(super) const FOREIGN: &str = "contains lines this session didn't write";
pub(super) const GONE: &str = "no longer exists";
pub(super) const AGAIN: &str = "exists again";
pub(super) const UNKNOWN: &str = "no saved copy of the previous contents";

type Row = (usize, String);
type Known = Vec<(Option<usize>, bool)>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    until: BTreeMap<String, u64>,
    changes: BTreeSet<u64>,
}

impl Kept {
    pub fn change(&mut self, change: &Change) {
        if let Some((file, at_ms)) = &change.made {
            self.until.insert(file.clone(), *at_ms);
        } else {
            self.changes.insert(change.key);
        }
    }

    pub fn forget(&mut self, change: &Change) {
        if let Some((file, _)) = &change.made {
            self.until.remove(file);
        }
        self.changes.remove(&change.key);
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
    made: Option<(String, u64)>,
}

#[derive(Clone, Debug)]
pub struct Reviewed {
    pub path: PathBuf,
    pub name: String,
    edited_ms: u64,
    pub can_undo: bool,
    pub(super) before: Option<String>,
    pub(super) now: Option<String>,
    pub changes: Vec<Change>,
}

#[derive(Clone)]
pub struct Step {
    pub at_ms: u64,
    pub until_ms: u64,
    pub place: u64,
    pub until: Option<u64>,
    pub title: String,
    pub files: usize,
}

pub struct Answer {
    pub step: Step,
    pub left: Vec<(PathBuf, (usize, usize))>,
}

pub(super) struct Glance {
    path: PathBuf,
    held: Option<(u64, SystemTime)>,
    own: Vec<(u64, usize)>,
    left: Vec<(u64, (usize, usize))>,
    is_cut: bool,
}

#[derive(Clone)]
pub struct Undone {
    pub path: PathBuf,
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

pub(super) fn id(path: &Path) -> String {
    let inside = wsl::split(path).map(|(distro, inside)| wsl::unc(&folded(&distro), &inside));
    inside.map_or_else(
        || folded(&path.to_string_lossy()),
        |path| path.to_string_lossy().into_owned(),
    )
}

fn bare(line: &str) -> &str {
    line.trim_end_matches(['\n', '\r'])
}

pub(super) fn read(path: &Path) -> io::Result<Option<String>> {
    match fs::read(path) {
        Ok(bytes) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| io::ErrorKind::InvalidData.into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub(super) struct Spot<'a> {
    at: usize,
    above: &'a [Line],
    below: &'a [Line],
    old: Vec<&'a Line>,
    new: Vec<&'a Line>,
}

fn groups(part: &Part) -> impl Iterator<Item = &[Line]> {
    let lines = &part.lines;
    lines.chunk_by(|one, next| (one.kind == Kind::Same) == (next.kind == Kind::Same))
}

fn spots(part: &Part) -> Vec<Spot<'_>> {
    let mut at = part.at;
    let mut found = Vec::new();
    let groups = groups(part).collect::<Vec<_>>();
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

struct Held<'a> {
    lines: &'a [Row],
    known: HashMap<Vec<(isize, &'a str)>, Rc<Vec<usize>>>,
}

impl<'a> Held<'a> {
    fn places(&mut self, wanted: Vec<(isize, &'a str)>) -> Rc<Vec<usize>> {
        let lines = self.lines;
        let known = self.known.entry(wanted).or_insert_with_key(|wanted| {
            let is_here = |at: &usize| {
                wanted.iter().all(|(by, text)| {
                    let held = at.checked_add_signed(*by).and_then(|at| lines.get(at));
                    held.is_some_and(|(_, held)| bare(held) == *text)
                })
            };
            let is_blank = wanted.iter().all(|(_, text)| text.trim().is_empty());
            let places = (0..=lines.len()).filter(|_| !is_blank).filter(is_here);
            Rc::new(places.collect())
        });
        known.clone()
    }
}

type Stand = (Rc<Vec<usize>>, Option<isize>, Option<usize>);

fn standing<'a>(part: &'a Part, held: &mut Held<'a>) -> Vec<Stand> {
    let now = part.lines.iter().filter(|line| line.kind != Kind::Removed);
    let now = now.collect::<Vec<_>>();
    let stands = spots(part).into_iter().map(|spot| {
        let from = spot.at - part.at;
        let until = from + spot.new.len();
        let same = |line: &usize| now[*line].kind == Kind::Same;
        let above = (0..from).rev().filter(same).take(AROUND);
        let below = (until..now.len()).filter(same).take(AROUND);
        let (above, below) = (above.collect::<Vec<_>>(), below.collect::<Vec<_>>());
        let mut places = |wanted: &[usize]| {
            let wanted = wanted.iter();
            let wanted = wanted.map(|&line| (line as isize - from as isize, &*now[line].text));
            held.places(wanted.collect())
        };
        let own = (from..until).collect::<Vec<_>>();
        let whole = places(&[&above[..], &own, &below].concat());
        let is_telling = |line: &&usize| now[**line].text.contains(char::is_alphanumeric);
        let telling = own.iter().filter(is_telling).collect::<Vec<_>>();
        let beside = if telling.len() > 1 {
            let repeats = |side: &[usize]| {
                let mut lines = side.iter().map(|line| &now[*line].text);
                lines.any(|line| telling.iter().any(|own| now[**own].text == *line))
            };
            let sides = [(&above, &below), (&below, &above)].into_iter();
            let sides = sides.filter(|(side, other)| !side.is_empty() && !repeats(other));
            sides.map(|(side, _)| side.clone()).collect()
        } else {
            let near = |side: &Vec<usize>| side[..side.len().min(AROUND - telling.len())].to_vec();
            vec![[near(&above), near(&below)].concat()]
        };
        let mut beside = beside.iter();
        let alone = beside.find_map(|side| places(&[&side[..], &own].concat()).first().copied());
        let alone = alone.filter(|_| places(&own).len() == 1);
        let sides = [above, below].into_iter().filter(|side| !side.is_empty());
        let sides = sides.map(|side| places(&side)).collect::<Vec<_>>();
        let sure = sides
            .first()
            .filter(|one| one.len() == 1 && sides.iter().all(|side| side == *one));
        let sure = sure.map(|one| one[0] as isize - spot.at as isize);
        (whole, sure, alone)
    });
    stands.collect()
}

impl<'a> Spot<'a> {
    fn grown(&self) -> isize {
        self.new.len() as isize - self.old.len() as isize
    }

    fn with(&self, held: &[&'a Line], around: usize) -> Vec<(isize, &'a str)> {
        let above = &self.above[self.above.len().saturating_sub(around)..];
        let wanted = above.iter().chain(held.iter().copied());
        let wanted = wanted.chain(self.below.iter().take(around));
        let wanted = (-(above.len() as isize)..).zip(wanted.map(|line| &*line.text));
        wanted.collect()
    }

    fn keeps_the_edges(&self, at: usize, length: usize, until: usize) -> bool {
        let starts = at == 0 || self.at > 0 || !self.above.is_empty();
        starts && (at + length == until || !self.below.is_empty())
    }

    fn is_back(&self, inside: &mut Held<'a>) -> bool {
        let mut far = |held: &[&'a Line], least: usize| {
            (least..=AROUND).rev().find_map(|around| {
                let places = inside.places(self.with(held, around));
                let until = inside.lines.len();
                let places = places.iter().copied();
                let places = places.filter(|at| self.keeps_the_edges(*at, held.len(), until));
                let places = places.collect::<Vec<_>>();
                let far = places.iter().map(|at| at.abs_diff(self.at)).min()?;
                let is_sure = places.len() == 1 || far == 0;
                (around == AROUND || is_sure).then_some((far, is_sure))
            })
        };
        let widest = (1..=AROUND).rev().find_map(|least| {
            let (was, now) = (far(&self.old, least), far(&self.new, least));
            (was.is_some() || now.is_some()).then_some(was.filter(|_| now.is_none()))
        });
        widest
            .flatten()
            .filter(|(_, is_sure)| *is_sure)
            .is_some_and(|(was, _)| far(&self.new, 0).is_none_or(|(now, _)| was < now))
    }

    fn taken_out_of(&self, parts: &[Part], from: usize) -> Option<(Vec<Part>, usize)> {
        let (own, mut to, mut grown) = (from..from + self.new.len(), from, 0);
        let mut left = Vec::new();
        for part in parts {
            let start = part.at.saturating_add_signed(-grown);
            let moved = if start > from && start >= own.end {
                start - own.len() + self.old.len()
            } else {
                start.min(from)
            };
            let new_at = moved.saturating_add_signed(grown);
            let (mut at, mut lines) = (start, Vec::new());
            let mut old = Some(&self.old);
            for line in &part.lines {
                if line.kind == Kind::Added {
                    grown += 1;
                    to += usize::from(at <= from);
                    lines.push(line.clone());
                    continue;
                }
                let is_own = own.contains(&at);
                if is_own || at == from {
                    let old = old.take().into_iter().flatten();
                    lines.extend(old.map(|&line| Line {
                        kind: Kind::Same,
                        ..line.clone()
                    }));
                }
                if line.kind == Kind::Removed {
                    if is_own {
                        return None;
                    }
                    grown -= 1;
                    to -= usize::from(at < from);
                }
                if !is_own {
                    lines.push(line.clone());
                }
                at += 1;
            }
            left.push(Part { at: new_at, lines });
        }
        Some((left, to))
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

fn placed(parts: &[Part], inside: &[Row], drift: &[(usize, isize)], is_untouched: bool) -> Known {
    let spots = parts.iter().flat_map(spots);
    let mut held = Held {
        lines: inside,
        known: HashMap::new(),
    };
    let stands = parts.iter().flat_map(|part| standing(part, &mut held));
    let stands = stands.collect::<Vec<_>>();
    let mut below = Vec::new();
    for (_, sure, _) in stands.iter().rev() {
        below.push(sure.or(below.last().copied().flatten()));
    }
    let mut above = None;
    let placed = spots.zip(&stands).map(|(spot, (whole, sure, alone))| {
        below.pop();
        let below = below.last().copied().flatten();
        let telling = spot.new.iter();
        let telling = telling.filter(|line| line.text.contains(char::is_alphanumeric));
        let is_telling = telling.count() > 1;
        let by = |at: usize| at as isize - spot.at as isize;
        let drift = drift.iter().filter(|(at, _)| *at <= spot.at);
        let drift = drift.map(|(_, by)| by).sum::<isize>();
        let is_expected =
            |moved| [0, drift].contains(&moved) || [above, below].contains(&Some(moved));
        let moved = match (*sure, &whole[..]) {
            (Some(moved), _) => Some(moved),
            (None, &[only]) => Some(by(only)).filter(|&moved| is_telling || is_expected(moved)),
            _ if is_untouched => Some(0),
            _ => below.filter(|&moved| moved == 0 || above == Some(moved)),
        };
        let at = moved.map(|moved| spot.at.wrapping_add_signed(moved));
        let at = at.filter(|at| whole.binary_search(at).is_ok());
        let at = at.or(alone.filter(|&at| is_expected(by(at))));
        above = sure.or(above);
        let at = at.filter(|&at| {
            spot.grown() >= 0 || spot.keeps_the_edges(at, spot.new.len(), inside.len())
        });
        (at, at.is_none() && spot.is_back(&mut held))
    });
    placed.collect()
}

fn without_undone(parts: &[Part], known: &[(Option<usize>, bool)]) -> Vec<Part> {
    let (mut known, mut moved) = (known.iter(), 0);
    let mut left = Vec::new();
    for part in parts {
        let at = part.at.saturating_add_signed(moved);
        let mut lines = Vec::new();
        for group in groups(part) {
            if group[0].kind == Kind::Same || known.next().is_none_or(|(_, is_back)| !is_back) {
                lines.extend_from_slice(group);
                continue;
            }
            for line in group {
                if line.kind == Kind::Removed {
                    let kind = Kind::Same;
                    lines.push(Line {
                        kind,
                        ..line.clone()
                    });
                    moved += 1;
                } else {
                    moved -= 1;
                }
            }
        }
        left.push(Part { at, lines });
    }
    left
}

fn lines(text: &str) -> Vec<String> {
    text.split_inclusive('\n').map(str::to_owned).collect()
}

pub(super) struct Before {
    pub text: Option<String>,
    pub lost: usize,
    pub stays: Option<&'static str>,
}

fn was_there(record: &Record, edit: &Edit, whole: &str) -> bool {
    let id = id(&edit.path);
    let mut earlier = record.edits.iter().rev();
    earlier
        .find(|earlier| earlier.at_ms < edit.at_ms && self::id(&earlier.path) == id)
        .is_some_and(|earlier| !matches!(earlier.did, Did::Deleted(_)))
        || git::committed(&edit.path)
            .is_some_and(|held| !String::from_utf8_lossy(&held).lines().eq(whole.lines()))
}

fn place_in(shown: &[Row], held: &[Row], at: &Range<usize>) -> Option<usize> {
    let place = |row: usize| {
        let is_it = |shown: &Row| shown.0 == held[row].0;
        let is_beside = shown.get(row).is_some_and(is_it);
        is_beside
            .then_some(row)
            .or_else(|| shown.iter().position(is_it))
    };
    if at.is_empty() {
        let above = at.start.checked_sub(1);
        let above = above.map_or(Some(0), |row| Some(place(row)? + 1));
        let below = if at.start == held.len() {
            Some(shown.len())
        } else {
            place(at.start)
        };
        let is_apart = above.is_some() && below.is_some() && above != below;
        return above.or(below).filter(|_| !is_apart);
    }
    let from = place(at.start)?;
    let here = shown.get(from..from + at.len())?.iter().map(|(id, _)| id);
    here.eq(held[at.clone()].iter().map(|(id, _)| id))
        .then_some(from)
}

fn joined(rows: &[Row]) -> String {
    rows.iter().map(|(_, line)| &**line).collect()
}

struct Walk<'a> {
    agent: Agent,
    record: &'a Record,
    now: &'a Option<String>,
    is_untouched: bool,
    ids: RangeFrom<usize>,
    held: Option<Vec<Row>>,
    shown: Option<Vec<Row>>,
    drift: Vec<(usize, isize)>,
    known: Vec<(usize, Known)>,
    standing: Vec<u64>,
}

impl<'a> Walk<'a> {
    fn new(
        agent: Agent,
        record: &'a Record,
        edits: &[&Edit],
        now: &'a Option<String>,
        is_saved: bool,
    ) -> Self {
        let is_untouched = is_saved
            && edits.last().is_none_or(|edit| {
                let edited = UNIX_EPOCH + Duration::from_millis(edit.at_ms);
                !files::ops::edited_since(&edit.path, edited)
            });
        let mut ids = 0..;
        let held = now
            .as_deref()
            .map(|now| ids.by_ref().zip(lines(now)).collect::<Vec<_>>());
        Self {
            agent,
            record,
            now,
            is_untouched,
            ids,
            held,
            shown: None,
            drift: Vec::new(),
            known: Vec::new(),
            standing: Vec::new(),
        }
    }

    fn put(&mut self, at: Range<usize>, old: Vec<String>) -> bool {
        let Some(held) = &mut self.held else {
            return false;
        };
        let mut old = self.ids.by_ref().zip(old).collect::<Vec<_>>();
        for ((id, line), (same, held)) in old.iter_mut().zip(&held[at.clone()]) {
            if bare(line) == bare(held) {
                *id = *same;
            }
        }
        let shown = self.shown.as_mut();
        let is_shown = shown.is_some_and(|shown| {
            place_in(shown, held, &at)
                .map(|from| shown.splice(from..from + at.len(), old.clone()).count())
                .is_some()
        });
        held.splice(at, old);
        is_shown
    }

    fn take_back(&mut self, nth: usize, parts: &'a [Part], lost: &mut Vec<Spot<'a>>) {
        let spots = parts.iter().flat_map(spots).collect::<Vec<_>>();
        let Some(held) = &self.held else {
            lost.extend(spots);
            return;
        };
        let known = placed(parts, held, &self.drift, self.is_untouched);
        let mut grown = vec![0];
        grown.extend(spots.iter().scan(0, |grown, spot| {
            *grown += spot.grown();
            Some(*grown)
        }));
        let was = |at: usize| {
            let above = spots.partition_point(|spot| spot.at < at);
            at.saturating_add_signed(-grown[above])
        };
        let adrift = spots.iter().zip(&known);
        let adrift = adrift.filter(|(_, known)| **known == (None, false));
        let adrift = adrift.map(|(spot, _)| (was(spot.at), spot.grown()));
        let drift = self.drift.iter().map(|(at, by)| (was(*at), *by));
        self.drift = drift.chain(adrift).collect();
        let is_long = held.first().is_some_and(|(_, line)| line.ends_with("\r\n"));
        let ending = if is_long { "\r\n" } else { "\n" };
        let mut until = held.len();
        let mut missed = Vec::new();
        self.known.push((nth, known.clone()));
        for (spot, (at, is_back)) in spots.into_iter().zip(known).rev() {
            let at = at.filter(|at| at + spot.new.len() <= until);
            let is_undone = at.is_some_and(|at| {
                until = at;
                let old = spot.old.iter().map(|line| {
                    let ending = if line.unended { "" } else { ending };
                    format!("{}{ending}", line.text)
                });
                self.put(at..at + spot.new.len(), old.collect())
            });
            if !is_undone {
                lost.retain(|later| !later.shares_a_line(&spot));
                if !is_back {
                    missed.push(spot);
                }
            }
        }
        for rows in [&mut self.held, &mut self.shown].into_iter().flatten() {
            let last = rows.len().saturating_sub(1);
            for (_, line) in &mut rows[..last] {
                if !line.ends_with('\n') {
                    line.push_str(ending);
                }
            }
        }
        lost.append(&mut missed);
    }

    fn turn_to(&mut self, whole: &str) -> bool {
        let (held, old) = (self.held.as_deref().unwrap_or_default(), lines(whole));
        let above = held.iter().zip(&old);
        let above = above.take_while(|((_, held), old)| held == *old).count();
        let below = held[above..].iter().rev().zip(old[above..].iter().rev());
        let below = below.take_while(|((_, held), old)| held == *old).count();
        let old = old[above..old.len() - below].to_vec();
        self.put(above..held.len() - below, old)
    }

    fn put_old_back(&mut self, at: Option<usize>, pieces: &[(String, String)]) -> usize {
        let Some(held) = &self.held else {
            return pieces.len();
        };
        let mut whole = joined(held);
        let ending = if whole.contains("\r\n") { "\r\n" } else { "\n" };
        let mut lost = 0;
        for (old, new) in pieces.iter().rev() {
            let (old, new) = (old.replace('\n', ending), new.replace('\n', ending));
            let said = new
                .lines()
                .filter(|line| line.contains(char::is_alphanumeric));
            let is_telling = said.count() > 1;
            let line = |place: usize| whole[..place].matches('\n').count() + 1;
            let is_whole = |place: usize| {
                let (above, below) = (&whole[..place], &whole[place + new.len()..]);
                let start = above.rsplit('\n').next().unwrap_or_default();
                let end = below.split('\n').next().unwrap_or_default();
                let (starts, ends) = (start.trim().is_empty(), end.trim().is_empty());
                let keeps_above = old.starts_with(ending) || old.is_empty() && ends;
                let keeps_below = old.ends_with('\n') || old.is_empty() && starts;
                (starts || new.starts_with(ending) && keeps_above)
                    && (ends || new.ends_with('\n') && keeps_below)
            };
            let place = whole
                .find(&new)
                .filter(|&place| whole.rfind(&new) == Some(place))
                .filter(|&place| is_whole(place))
                .filter(|&place| is_telling || at == Some(line(place)));
            match place {
                Some(place) => {
                    whole.replace_range(place..place + new.len(), &old);
                    lost += usize::from(!self.turn_to(&whole));
                }
                None if !whole.contains(&new) && !old.is_empty() && whole.contains(&old) => {}
                None => lost += 1,
            }
        }
        lost
    }

    fn back(&mut self, edits: &[&'a Edit]) -> Before {
        let (mut lost, mut unfound, mut is_gone, mut stays) = (Vec::new(), 0, false, None);
        let now = self.now.as_deref().map(|now| (0..).zip(lines(now)));
        self.shown = now.map(Iterator::collect);
        if self.held.is_none() {
            (self.held, self.is_untouched) = (self.shown.clone(), false);
            self.drift.clear();
        }
        for (nth, &edit) in edits.iter().enumerate().rev() {
            match &edit.did {
                Did::Changed(parts) => {
                    is_gone |= self.shown.is_none();
                    self.take_back(nth, parts, &mut lost);
                    let standing = self.standing.len();
                    self.standing.retain(|at_ms| *at_ms != edit.at_ms);
                    unfound += standing - self.standing.len();
                }
                Did::Replaced { at, pieces } => {
                    is_gone |= self.shown.is_none();
                    unfound += self.put_old_back(*at, pieces);
                }
                Did::Deleted(text) if self.held.is_none() => {
                    self.held = Some(self.ids.by_ref().zip(lines(text)).collect());
                    (self.shown, is_gone) = (self.held.clone(), false);
                }
                Did::Deleted(_) => {
                    stays.get_or_insert(AGAIN);
                }
                Did::Made(text) => {
                    let is_new =
                        || self.agent != Agent::Codex || !was_there(self.record, edit, text);
                    match self.shown.as_deref().map(joined) {
                        None => is_gone = !is_new(),
                        Some(shown)
                            if shown.replace("\r\n", "\n") != text.replace("\r\n", "\n") =>
                        {
                            stays.get_or_insert(FOREIGN);
                        }
                        Some(_) if is_new() => {}
                        Some(_) => {
                            stays.get_or_insert(UNKNOWN);
                        }
                    }
                    (self.held, self.shown) = (None, None);
                    (lost, unfound) = (Vec::new(), 0);
                }
                Did::Wrote if self.shown.is_none() => {
                    unfound += 1;
                    is_gone = true;
                }
                Did::Wrote => {
                    stays.get_or_insert(UNKNOWN);
                    let committed = git::committed(&edit.path);
                    let committed = committed.and_then(|held| String::from_utf8(held).ok());
                    let ids = self.ids.by_ref();
                    self.shown = committed.map(|held| ids.zip(lines(&held)).collect());
                    self.held = None;
                    break;
                }
            }
        }
        if is_gone {
            stays.get_or_insert(if self.now.is_some() { UNKNOWN } else { GONE });
        }
        Before {
            text: self.shown.as_deref().map(joined),
            lost: lost.len() + unfound,
            stays,
        }
    }
}

fn without_some(edits: &[Edit], nth: usize, undone: &Known) -> Vec<Edit> {
    let mut left = edits.to_vec();
    let (own, later) = left[nth..].split_at_mut(1);
    if let Did::Changed(parts) = &mut own[0].did {
        let spots = parts.iter().flat_map(spots).collect::<Vec<_>>();
        let spots = spots.iter().zip(undone).rev();
        for (spot, _) in spots.filter(|(_, (_, is_undone))| *is_undone) {
            let mut from = spot.at;
            for edit in &mut *later {
                let Did::Changed(parts) = &mut edit.did else {
                    break;
                };
                let Some((left, to)) = spot.taken_out_of(parts, from) else {
                    break;
                };
                (*parts, from) = (left, to);
            }
        }
        *parts = without_undone(parts, undone);
    }
    left
}

fn gone_but_for_some(spot: &Spot, now: &HashSet<&str>) -> Option<bool> {
    let stands = |wanted: &[&Line]| {
        let telling = wanted.iter().map(|line| line.text.as_str());
        let telling = telling.filter(|line| line.contains(char::is_alphanumeric));
        let (here, gone) = telling.partition::<Vec<_>, _>(|line| now.contains(line));
        (here.len(), gone.len())
    };
    if spot.new.is_empty() {
        let mut beside = spot.above.iter().chain(spot.below);
        let is_repeated = beside.any(|line| spot.old.iter().any(|old| old.text == line.text));
        (!is_repeated && matches!(stands(&spot.old), (1.., 0))).then_some(false)
    } else {
        let (here, gone) = stands(&spot.new);
        (here < gone).then_some(here > 0)
    }
}

fn assumed_undone(
    edits: &[Edit],
    known: &[(usize, Known)],
    undone: impl Fn(&Spot, &(Option<usize>, bool)) -> Option<bool>,
) -> (Vec<Edit>, usize, Vec<usize>) {
    let (mut left, mut assumed, mut standing) = (edits.to_vec(), 0, Vec::new());
    for (nth, known) in known {
        if let Did::Changed(parts) = &edits[*nth].did {
            let taken_out = parts
                .iter()
                .flat_map(spots)
                .zip(known)
                .map(|(spot, known)| {
                    let undone = undone(&spot, known);
                    standing.extend((undone == Some(true)).then_some(*nth));
                    (known.0, undone.is_some())
                });
            let undone = taken_out.collect::<Known>();
            let is_new = |(known, undone): &(&_, &_)| known != undone;
            assumed += known.iter().zip(&undone).filter(is_new).count();
            left = without_some(&left, *nth, &undone);
        }
    }
    (left, assumed, standing)
}

fn without_undone_edits(
    agent: Agent,
    record: &Record,
    edits: &[&Edit],
    now: &Option<String>,
    is_saved: bool,
    until: Instant,
) -> (Option<Vec<Edit>>, Vec<u64>, bool) {
    let is_untouched = Walk::new(agent, record, edits, now, is_saved).is_untouched;
    let Some(first) = edits.first().filter(|_| !is_untouched) else {
        return (None, Vec::new(), false);
    };
    let look = |edits: &[Edit]| {
        let edits = edits.iter().collect::<Vec<_>>();
        let mut walk = Walk::new(agent, record, &edits, now, is_saved);
        walk.back(&edits);
        let known = || walk.known.iter().flat_map(|(_, known)| known);
        let found = known().filter(|(at, _)| at.is_some()).count();
        let unsure = known().filter(|known| **known == (None, false)).count();
        (found, unsure, walk.known)
    };
    let path = id(&first.path);
    let older = record.edits.iter();
    let older = older.filter(|edit| edit.at_ms < first.at_ms && id(&edit.path) == path);
    let all = older.chain(edits.iter().copied()).cloned();
    let mut left = all.collect::<Vec<_>>();
    let (mut found, mut unsure, mut known) = look(&left);
    let held = now.iter().flat_map(|now| now.lines()).collect();
    let (mut standing, mut is_better) = (Vec::new(), false);
    while unsure > 0 {
        let chosen = std::iter::once(&known[..]).chain(known.chunks(1));
        let tries = chosen.flat_map(|chosen| [(chosen, false), (chosen, true)]);
        let tries = tries.take_while(|_| Instant::now() < until);
        let tries = tries.filter_map(|(chosen, takes_all)| {
            let (without, assumed, still) =
                assumed_undone(&left, chosen, |spot, (at, is_back)| match is_back {
                    true => Some(false),
                    false if takes_all && at.is_none() => gone_but_for_some(spot, &held),
                    false => None,
                });
            let looked = (without != left).then(|| look(&without))?;
            let fits = (looked.0, Reverse(looked.1 + assumed), Reverse(assumed));
            Some((fits, looked, without, still))
        });
        let best = tries.max_by_key(|(fits, ..)| *fits);
        let Some((_, looked, without, still)) =
            best.filter(|(fits, ..)| (fits.0, fits.1) > (found, Reverse(unsure)))
        else {
            break;
        };
        ((found, unsure, known), left) = (looked, without);
        standing.extend(still);
        is_better = true;
    }
    let is_cut = unsure > 0 && Instant::now() >= until;
    let own = left.split_off(left.len() - edits.len());
    let standing = standing
        .iter()
        .filter_map(|nth| nth.checked_sub(left.len()));
    let standing = standing.map(|nth| own[nth].at_ms).collect();
    (is_better.then_some(own), standing, is_cut)
}

pub(super) fn before(
    agent: Agent,
    record: &Record,
    edits: &[&Edit],
    now: &Option<String>,
    is_saved: bool,
    until: Instant,
) -> Before {
    let (settled, standing, _) = without_undone_edits(agent, record, edits, now, is_saved, until);
    let settled = settled.iter().flatten().collect::<Vec<_>>();
    let edits = if settled.is_empty() { edits } else { &settled };
    let mut walk = Walk {
        standing,
        ..Walk::new(agent, record, edits, now, is_saved)
    };
    walk.back(edits)
}

fn key(path: &Path, old: &[&str], new: &[&str], nth: usize) -> u64 {
    let plain = |lines: &[&str]| {
        let lines = lines.iter();
        lines
            .map(|line| line.replace("\r\n", "\n"))
            .collect::<Vec<_>>()
    };
    files::hashed((id(path), plain(old), plain(new), nth))
}

pub(super) fn reviewed(
    path: &Path,
    name: String,
    edits: &[&Edit],
    (before, can_undo): (Option<String>, bool),
    now: Option<String>,
    kept: &BTreeSet<u64>,
    until: Instant,
) -> Option<Reviewed> {
    let edited_ms = edits.last()?.at_ms;
    let (old, new) = (split(&before), split(&now));
    let mut changes = Vec::new();
    let mut held = Vec::new();
    let mut alike = HashMap::new();
    let until = Some(until.max(Instant::now() + LEAST_DIFF));
    for step in capture_diff_slices_deadline(Algorithm::Myers, &old, &new, until) {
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
                made: before.is_none().then(|| (id(path), edited_ms)),
            });
        }
    }
    let held = held.concat();
    let is_empty_file = old.is_empty() && new.is_empty() && before.is_some() != now.is_some();
    (is_empty_file || !changes.is_empty()).then(|| Reviewed {
        path: path.to_owned(),
        name,
        edited_ms,
        can_undo,
        before: before.is_some().then_some(held),
        now,
        changes,
    })
}

type File<'a> = (&'a Path, Vec<&'a Edit>);
type Touched<'a> = BTreeMap<String, File<'a>>;

pub(super) fn touched<'a>(record: &'a Record, span: &Range<u64>, kept: &Kept) -> Touched<'a> {
    let mut touched = Touched::new();
    let made_up = std::env::temp_dir();
    let edits = record.edits.iter();
    for edit in edits.filter(|edit| span.contains(&edit.at_ms) && !edit.path.starts_with(&made_up))
    {
        let id = id(&edit.path);
        let seen = kept.until.get(&id);
        if seen.is_none_or(|seen| edit.at_ms > *seen) {
            touched
                .entry(id)
                .or_insert_with(|| (&edit.path, Vec::new()))
                .1
                .push(edit);
        }
    }
    touched
}

pub(super) fn named(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

pub(super) fn easiest_first(touched: Touched<'_>) -> Vec<(String, File<'_>)> {
    let mut files = touched.into_iter().collect::<Vec<_>>();
    files.sort_by_key(|(_, (_, edits))| edits.len());
    files
}

fn look_in(
    agent: Agent,
    record: &Record,
    (path, mut edits): File<'_>,
    spans: &[Range<u64>],
    kept: &Kept,
    root: &Path,
    until: Instant,
) -> (Vec<(usize, Option<Reviewed>)>, Option<bool>) {
    let (now, mut looked) = (read(path), (None, Vec::new(), false));
    if let Ok(now) = &now {
        looked = without_undone_edits(agent, record, &edits, now, true, until);
    }
    let (settled, standing, is_cut) = looked;
    if let Some(settled) = &settled {
        edits = settled.iter().collect();
    }
    let mut walk = now.as_ref().ok().map(|now| Walk {
        standing,
        ..Walk::new(agent, record, &edits, now, true)
    });
    let found = spans.iter().rev().map(|span| {
        let mut since = |at_ms| edits.split_off(edits.partition_point(|edit| edit.at_ms < at_ms));
        let (later, own) = (since(span.end), since(span.start));
        let (Some(walk), Ok(now)) = (&mut walk, &now) else {
            return (own.len(), None);
        };
        if !later.is_empty() {
            walk.back(&later);
        }
        if own.is_empty() {
            return (0, None);
        }
        let before = walk.back(&own);
        let file = reviewed(
            path,
            named(path, root),
            &own,
            (before.text, before.stays.is_none()),
            now.clone(),
            &kept.changes,
            until,
        );
        (before.lost, file)
    });
    let mut found = found.collect::<Vec<_>>();
    found.reverse();
    (found, now.is_ok().then_some(is_cut))
}

fn look_through(
    agent: Agent,
    record: &Record,
    spans: &[Range<u64>],
    kept: &Kept,
    root: &Path,
) -> Vec<Review> {
    let mut reviews = spans.iter().map(|_| Review::default()).collect::<Vec<_>>();
    let since = spans.first().map_or(u64::MAX, |span| span.start);
    let until = Instant::now() + LONGEST_LOOK;
    for (_, file) in easiest_first(touched(record, &(since..u64::MAX), kept)) {
        let (found, _) = look_in(agent, record, file, spans, kept, root, until);
        for (review, (lost, file)) in reviews.iter_mut().zip(found) {
            review.lost += lost;
            review.files.extend(file);
        }
    }
    for review in &mut reviews {
        review.files.sort_by(|one, other| {
            let outside = |file: &Reviewed| !file.path.starts_with(root);
            (outside(one), &one.name).cmp(&(outside(other), &other.name))
        });
    }
    reviews
}

pub fn look(agent: Agent, record: &Record, span: &Range<u64>, kept: &Kept, root: &Path) -> Review {
    let mut reviews = look_through(agent, record, std::slice::from_ref(span), kept, root);
    reviews.pop().unwrap_or_default()
}

pub fn edits(record: &Record, path: &Path) -> bool {
    let sought = id(path);
    record.edits.iter().any(|edit| id(&edit.path) == sought)
}

pub fn look_at(
    agent: Agent,
    record: &Record,
    kept: &Kept,
    path: &Path,
    now: &str,
    is_committed: bool,
) -> Option<Reviewed> {
    let (path, mut edits) = touched(record, &(0..u64::MAX), kept).remove(&id(path))?;
    let made = edits
        .iter()
        .rposition(|edit| matches!(edit.did, Did::Made(_)));
    if let Some(made) = made.filter(|_| is_committed) {
        edits.drain(..=made);
    }
    let is_saved = read(path).is_ok_and(|held| {
        held.is_some_and(|held| held.replace("\r\n", "\n") == now.replace("\r\n", "\n"))
    });
    let (now, until) = (Some(now.to_owned()), Instant::now() + LONGEST_LOOK);
    let before = before(agent, record, &edits, &now, is_saved, until);
    let text = before.text.map(|text| text.replace("\r\n", "\n"));
    let name = files::name(path);
    reviewed(
        path,
        name,
        &edits,
        (text, before.stays.is_none()),
        now,
        &kept.changes,
        until,
    )
}

pub fn mixed(name: &str) -> String {
    format!("Skipped {name} because it may contain other changes")
}

pub fn remove(path: &Path, seen: &str, data: &Path) -> Result<(), String> {
    let name = files::name(path);
    let held = read(path).map_err(|error| format!("{name}: {error}"))?;
    if held
        .as_ref()
        .is_none_or(|held| held.replace("\r\n", "\n") != seen.replace("\r\n", "\n"))
    {
        return Err(mixed(&name));
    }
    swap(path, &held, &None, data)
}

pub fn steps(record: &Record) -> Vec<Step> {
    let next = record.asked.iter().skip(1).map(Some);
    let asked = record.asked.iter().zip(next.chain([None]));
    asked
        .filter_map(|(asked, next)| {
            let until_ms = next.map_or(u64::MAX, |next| next.at_ms);
            let files = record
                .edits
                .iter()
                .filter(|edit| (asked.at_ms..until_ms).contains(&edit.at_ms))
                .map(|edit| id(&edit.path))
                .collect::<BTreeSet<_>>()
                .len();
            (files > 0).then(|| Step {
                at_ms: asked.at_ms,
                until_ms,
                place: asked.place,
                until: next.map(|next| next.place),
                title: text::title(&asked.text).unwrap_or_default(),
                files,
            })
        })
        .collect()
}

impl Step {
    pub fn span(&self) -> Range<u64> {
        self.at_ms..self.until_ms
    }
}

pub fn answers(agent: Agent, record: &mut Record) -> Vec<Answer> {
    answers_within(LONGEST_GLANCE, agent, record)
}

fn answers_within(longest: Duration, agent: Agent, record: &mut Record) -> Vec<Answer> {
    let steps = steps(record);
    let spans = steps.iter().map(Step::span).collect::<Vec<_>>();
    let since = spans.first().map_or(u64::MAX, |span| span.start);
    let (mut known, kept) = (std::mem::take(&mut record.glances), Kept::default());
    let (mut glances, until) = (BTreeMap::new(), Instant::now() + longest);
    for (id, (path, edits)) in easiest_first(touched(record, &(since..u64::MAX), &kept)) {
        let own = steps.iter().map(|step| {
            let own = edits
                .iter()
                .filter(|edit| step.span().contains(&edit.at_ms));
            (step.place, own.count())
        });
        let own = own.filter(|(_, own)| *own > 0).collect::<Vec<_>>();
        let held = fs::metadata(path).ok();
        let held = held.and_then(|held| Some((held.len(), held.modified().ok()?)));
        let is_over = Instant::now() >= until;
        let is_same =
            |known: &Glance| (is_over || !known.is_cut) && known.held == held && known.own == own;
        let glance = known.remove(&id).filter(is_same).or_else(|| {
            let is_late = until.saturating_duration_since(Instant::now()) < longest / 2;
            let (file, root) = ((path, edits), Path::new(""));
            let (found, is_cut) = look_in(agent, record, file, &spans, &kept, root, until);
            let found = steps.iter().zip(found);
            let left = found.filter_map(|(step, (_, file))| Some((step.place, file?.lines())));
            Some(Glance {
                path: path.to_owned(),
                held,
                own,
                left: left.collect(),
                is_cut: is_cut? && is_late,
            })
        });
        glances.extend(glance.map(|glance| (id, glance)));
    }
    record.glances = glances;
    let answers = steps.into_iter().map(|step| {
        let left = record.glances.values().filter_map(|glance| {
            let (_, lines) = glance.left.iter().find(|(place, _)| *place == step.place)?;
            Some((glance.path.clone(), *lines))
        });
        Answer {
            left: left.collect(),
            step,
        }
    });
    answers.collect()
}

pub fn undo_answer(
    agent: Agent,
    record: &Record,
    place: u64,
    data: &Path,
) -> (Vec<Undone>, usize, Option<String>) {
    let step = steps(record).into_iter().find(|step| step.place == place);
    let span = step.map_or(0..0, |step| step.span());
    let review = look(agent, record, &span, &Kept::default(), Path::new(""));
    let (undone, problem) = all_done(review.files.iter().map(|file| file.undo(None, data)));
    (undone, review.lost, problem)
}

pub fn all_done(
    undoing: impl Iterator<Item = Result<Undone, String>>,
) -> (Vec<Undone>, Option<String>) {
    let (done, failed) = undoing.partition::<Vec<_>, _>(Result::is_ok);
    let done = done.into_iter().flatten().collect();
    (done, failed.into_iter().find_map(Result::err))
}

pub fn put_back(undone: Vec<Undone>, data: &Path) -> (Vec<Undone>, Option<String>) {
    let mut problem = None;
    let left = undone.into_iter().filter(|undone| {
        let failed = undone.put_back(data).err();
        let is_left = failed.is_some();
        problem = problem.take().or(failed);
        is_left
    });
    (left.collect(), problem)
}

impl Reviewed {
    pub fn lines(&self) -> (usize, usize) {
        let changes = self.changes.iter();
        changes.fold((0, 0), |(added, removed), change| {
            (added + change.new.len(), removed + change.old.len())
        })
    }

    pub fn edited_ms(&self) -> u64 {
        self.edited_ms
    }

    pub fn is_new(&self) -> bool {
        self.before.is_none()
    }

    pub fn old(&self, change: &Change) -> Vec<String> {
        let old = &split(&self.before)[change.old.clone()];
        old.iter().map(|&line| line.to_owned()).collect()
    }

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
        if !self.can_undo {
            return Err(mixed(&files::name(&self.path)));
        }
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
    let changed = || format!("{name} has changed since, so it was left alone");
    if read(path).map_err(told)? != *from {
        return Err(changed());
    }
    if let Some(held) = from {
        local_history::keep_bytes(data, path, held.as_bytes(), Why::Replaced).map_err(told)?;
    }
    let from = from.as_deref().map(str::as_bytes);
    let is_done = match to {
        Some(text) => {
            fs::create_dir_all(path.parent().unwrap_or(path)).map_err(told)?;
            files::swap(path, from, text.as_bytes()).map_err(told)?
        }
        None => files::discard(path, from.unwrap_or_default())?,
    };
    is_done.then_some(()).ok_or_else(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::edits::Asked;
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
            super::look(
                Agent::Claude,
                &self.record,
                &(0..u64::MAX),
                &self.kept,
                &self.root,
            )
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
        desk.did(Did::Made("new\n".to_owned()));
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
        let before = before(
            Agent::Antigravity,
            &desk.record,
            &desk.record.edits.iter().collect::<Vec<_>>(),
            &Some(desk.text()),
            true,
            Instant::now() + LONGEST_LOOK,
        );
        assert_eq!(
            (before.text.as_deref(), before.lost),
            (Some("one\ntwo\n"), 0)
        );
        desk.file = made;
        fs::remove_dir_all(root).unwrap();
        desk.clear();
    }

    #[test]
    fn each_answer_has_its_own_changes_and_its_own_undo() {
        let mut desk = Desk::new("answers");
        let first = numbered(20);
        fs::write(&desk.file, &first).unwrap();
        desk.record.asked = ["Oil the hinge", "Paint the gate", "Thank you"]
            .into_iter()
            .zip(1..)
            .map(|(text, at)| Asked {
                at_ms: at,
                place: at * 10,
                text: text.to_owned(),
            })
            .collect();
        desk.agent_writes(&first.replace("line 3\n", "three\n"));
        desk.agent_writes(&desk.text().replace("line 15\n", "fifteen\nmore\n"));
        let both = desk.text();
        let shown = answers(Agent::Claude, &mut desk.record);
        let told = shown.iter().map(|answer| {
            let step = &answer.step;
            let (path, lines) = &answer.left[0];
            let name = files::name(path);
            (step.title.as_str(), step.place, step.until, name, *lines)
        });
        assert_eq!(
            told.collect::<Vec<_>>(),
            [
                ("Oil the hinge", 10, Some(20), "a.txt".to_owned(), (1, 1)),
                ("Paint the gate", 20, Some(30), "a.txt".to_owned(), (2, 1)),
            ]
        );
        let (undone, _, problem) =
            undo_answer(Agent::Claude, &desk.record, shown[0].step.place, &desk.root);
        assert_eq!((undone.len(), problem), (1, None));
        assert_eq!(desk.text(), both.replace("three\n", "line 3\n"));
        let left = answers(Agent::Claude, &mut desk.record);
        assert!(left[0].left.is_empty() && left[1].left.len() == 1);
        let (left, problem) = put_back(undone, &desk.root);
        assert!(left.is_empty() && problem.is_none());
        assert_eq!(desk.text(), both);
        desk.clear();
    }

    #[test]
    fn a_file_that_stayed_the_same_is_not_looked_at_again() {
        let mut desk = Desk::new("looked-once");
        asked(&mut desk, 1);
        let first = desk.file.clone();
        for name in ["a.txt", "b.txt"] {
            desk.file = desk.root.join(name);
            fs::write(&desk.file, numbered(20)).unwrap();
            desk.agent_writes(&numbered(20).replace("line 3\n", "three\n"));
        }
        let left = |desk: &mut Desk| {
            let left = &answers(Agent::Claude, &mut desk.record)[0].left;
            left.iter()
                .map(|(path, _)| files::name(path))
                .collect::<Vec<_>>()
        };
        assert_eq!(left(&mut desk), ["a.txt", "b.txt"]);
        let edited = fs::metadata(&first).unwrap().modified().unwrap();
        fs::write(&first, numbered(20).replace("line 3\n", "drei!\n")).unwrap();
        let edit = |at| {
            let file = fs::File::options().write(true).open(&first).unwrap();
            file.set_modified(at).unwrap();
        };
        edit(edited);
        assert_eq!(left(&mut desk), ["a.txt", "b.txt"]);
        edit(edited + Duration::from_secs(1));
        assert_eq!(left(&mut desk), ["b.txt"]);
        desk.clear();
    }

    #[test]
    fn a_file_that_could_not_be_read_is_looked_at_again() {
        let mut desk = Desk::new("unread-once");
        asked(&mut desk, 1);
        fs::write(&desk.file, "gate\nhinge\n").unwrap();
        desk.agent_writes("gate\noiled hinge\n");
        let (held, written) = (fs::metadata(&desk.file).unwrap(), desk.text());
        let mut left = |bytes: &[u8]| {
            fs::write(&desk.file, bytes).unwrap();
            let file = fs::File::options().write(true).open(&desk.file).unwrap();
            file.set_modified(held.modified().unwrap()).unwrap();
            drop(file);
            answers(Agent::Claude, &mut desk.record)[0].left.len()
        };
        assert_eq!(left(&vec![0xFF; written.len()]), 0);
        assert_eq!(left(written.as_bytes()), 1);
        desk.clear();
    }

    #[test]
    fn a_look_that_was_cut_short_goes_on_at_the_next_one() {
        let mut desk = Desk::new("cut-short");
        asked(&mut desk, 2);
        let first = "gate\nhinge\npost\nrail\n";
        fs::write(&desk.file, first).unwrap();
        desk.agent_writes(&first.replace("hinge", "oiled hinge"));
        desk.agent_writes(&desk.text().replace("post", "painted post"));
        undo_only(&desk, 1);
        let mut left = |longest| {
            let shown = answers_within(longest, Agent::Claude, &mut desk.record);
            shown[1].left.len()
        };
        let short = Duration::from_nanos(2);
        assert_eq!([short, LONGEST_GLANCE, short].map(&mut left), [0, 1, 1]);
        desk.record.glances.clear();
        let mut left = |longest| {
            let shown = answers_within(longest, Agent::Claude, &mut desk.record);
            shown[1].left.len()
        };
        assert_eq!([Duration::ZERO, LONGEST_GLANCE].map(&mut left), [0, 0]);
        desk.clear();
    }

    #[test]
    fn a_look_at_many_files_has_one_limit() {
        let mut desk = Desk::new("one-limit");
        asked(&mut desk, 1);
        for file in 0..12 {
            desk.file = desk.root.join(format!("{file}.txt"));
            let mut held = numbered(300);
            fs::write(&desk.file, &held).unwrap();
            for line in (1..60).map(|line| line * 5) {
                let new = format!("gate {line}\npost {line}\n");
                held = held.replace(&format!("line {line}\n"), &new);
                desk.agent_writes(&held);
            }
            let mine = held.replace("gate", "plum").replace("post", "fig");
            fs::write(&desk.file, mine).unwrap();
        }
        let began = Instant::now();
        answers(Agent::Claude, &mut desk.record);
        assert!(began.elapsed() < Duration::from_secs(8));
        desk.clear();
    }

    fn asked(desk: &mut Desk, answers: u64) {
        let asked = (1..=answers).map(|at_ms| Asked {
            at_ms,
            place: at_ms * 10,
            text: format!("Mend gate {at_ms}"),
        });
        desk.record.asked = asked.collect();
    }

    fn told(desk: &Desk) -> Vec<(Vec<(usize, usize)>, usize)> {
        let (record, kept) = (&desk.record, Kept::default());
        let spans = steps(record).iter().map(Step::span).collect::<Vec<_>>();
        let reviews = look_through(Agent::Claude, record, &spans, &kept, &desk.root);
        let told = reviews.iter().map(|review| {
            let lines = review.files.iter().map(Reviewed::lines);
            (lines.collect(), review.lost)
        });
        told.collect()
    }

    fn undo_only(desk: &Desk, answer: u64) -> (Vec<Undone>, usize) {
        let (undone, stays, problem) =
            undo_answer(Agent::Claude, &desk.record, answer * 10, &desk.root);
        assert_eq!(problem, None);
        (undone, stays)
    }

    fn gates(count: usize) -> Vec<String> {
        vec!["{\n  shut\n}\n".to_owned(); count]
    }

    #[test]
    fn answers_that_move_each_other_keep_their_own_changes() {
        let mut desk = Desk::new("moving");
        asked(&mut desk, 3);
        let first = gates(12);
        fs::write(&desk.file, first.concat()).unwrap();
        let mut held = first.clone();
        held[2] = "{\n  oiled\n}\n".to_owned();
        held[8] = "{\n  painted\n}\n".to_owned();
        desk.agent_writes(&held.concat());
        held[0] = "{\n  shut\n  latched\n}\n".to_owned();
        held[5] = "{\n  locked\n  shut\n}\n".to_owned();
        held[11] = "{\n  shut\n  barred\n}\n".to_owned();
        desk.agent_writes(&held.concat());
        held[1] = "{\n}\n".to_owned();
        held[4] = "{\n  shut\n  hinge\n  post\n}\n".to_owned();
        held[8] = "{ wide\n  painted\n}\n".to_owned();
        desk.agent_writes(&held.concat());
        let whole = held.concat();
        let left = |lines| (vec![lines], 0);
        let all = [left((2, 2)), left((3, 0)), left((3, 2))];
        assert_eq!(told(&desk), all);

        let (undone, stays) = undo_only(&desk, 1);
        assert_eq!(stays, 0);
        let shut = |text: &str| text.replace("oiled", "shut").replace("painted", "shut");
        assert_eq!(desk.text(), shut(&whole));
        assert_eq!(told(&desk), [(vec![], 0), left((3, 0)), left((3, 2))]);
        undone[0].put_back(&desk.root).unwrap();
        assert_eq!((desk.text(), told(&desk)), (whole.clone(), all.to_vec()));

        fs::write(&desk.file, format!("mine\n{whole}")).unwrap();
        assert_eq!(told(&desk)[0], (vec![], 2));
        fs::write(&desk.file, &whole).unwrap();

        undo_only(&desk, 2);
        let without = ["  latched\n", "  locked\n", "  barred\n"];
        let without = without
            .iter()
            .fold(whole, |text, line| text.replace(line, ""));
        assert_eq!(desk.text(), without);
        assert_eq!(told(&desk), [left((2, 2)), (vec![], 0), left((3, 2))]);
        undo_only(&desk, 1);
        assert_eq!(desk.text(), shut(&without));
        undo_only(&desk, 3);
        assert_eq!(desk.text(), first.concat());
        assert_eq!(told(&desk), [(vec![], 0), (vec![], 0), (vec![], 0)]);
        desk.clear();
    }

    #[test]
    fn a_later_line_that_somebody_reworded_still_says_how_far_the_rest_moved() {
        let mut desk = Desk::new("reworded");
        asked(&mut desk, 2);
        let first = format!("orchard\npond\nshed\n{}", gates(6).concat());
        fs::write(&desk.file, &first).unwrap();
        let mut held = gates(6);
        held[4] = "{\n  oiled\n}\n".to_owned();
        desk.agent_writes(&format!("orchard\npond\nshed\n{}", held.concat()));
        desk.agent_writes(&desk.text().replace("pond\n", "pond\nplum\npear\n"));
        let mine = desk.text().replace("plum\npear\n", "fig\nquince\n");
        fs::write(&desk.file, &mine).unwrap();
        assert_eq!(told(&desk), [(vec![(1, 1)], 0), (vec![], 1)]);
        undo_only(&desk, 1);
        assert_eq!(desk.text(), mine.replace("oiled", "shut"));
        desk.clear();
    }

    #[test]
    fn a_part_that_is_gone_but_for_a_line_is_told_when_its_answer_is_undone() {
        let mut desk = Desk::new("but-for-a-line");
        asked(&mut desk, 1);
        let first = format!("orchard\npond\nshed\n{}", gates(6).concat());
        fs::write(&desk.file, &first).unwrap();
        desk.agent_writes(&first.replace("pond\n", "pond\nplum\npear\nfig\n"));
        let mut held = gates(6);
        held[3] = "{\n  oiled\n}\n".to_owned();
        let top = "orchard\npond\nplum\npear\nfig\nshed\n";
        desk.agent_writes(&format!("{top}{}", held.concat()));
        for (line, stays) in [("plum\n", 1), ("mine\n", 0)] {
            let mine = format!("pond\n{line}shed\n{}", held.concat());
            fs::write(&desk.file, &mine).unwrap();
            assert_eq!(told(&desk), [(vec![(1, 1)], stays)]);
            assert_eq!(undo_only(&desk, 1).1, stays);
            assert_eq!(desk.text(), mine.replace("oiled", "shut"));
        }
        desk.record.edits.insert(
            0,
            Edit {
                at_ms: 1,
                path: desk.file.clone(),
                did: Did::Made(first),
            },
        );
        let mine = format!("pond\nplum\nshed\n{}", held.concat());
        fs::write(&desk.file, &mine).unwrap();
        assert_eq!(told(&desk), [(vec![(mine.lines().count(), 0)], 0)]);
        desk.clear();
    }

    #[test]
    fn a_line_that_a_later_answer_changed_again_belongs_to_that_answer() {
        let mut desk = Desk::new("again");
        asked(&mut desk, 3);
        let first = numbered(9) + "last";
        fs::write(&desk.file, &first).unwrap();
        desk.agent_writes(&first.replace("line 4\n", "four\n").replace("last", "end"));
        desk.agent_writes(&desk.text().replace("four\n", "4\n"));
        desk.agent_writes(&format!("{}\nmore", desk.text()));
        assert_eq!(told(&desk)[0], (vec![(1, 1)], 1));
        let (undone, stays) = undo_only(&desk, 1);
        assert_eq!((undone.len(), stays), (1, 1));
        assert_eq!(desk.text(), first.replace("line 4\n", "4\n") + "\nmore");
        desk.clear();
    }

    #[test]
    fn empty_files_are_undone_with_their_answer() {
        let mut desk = Desk::new("answer-empty");
        asked(&mut desk, 2);
        let made = desk.file.clone();
        fs::write(&made, "").unwrap();
        desk.did(Did::Made(String::new()));
        desk.file = desk.root.join("b.txt");
        desk.did(Did::Deleted(String::new()));
        assert_eq!(told(&desk), [(vec![(0, 0)], 0), (vec![(0, 0)], 0)]);
        let patch = desk
            .look()
            .files
            .iter()
            .map(Reviewed::patch)
            .collect::<String>();
        assert!(patch.contains("new file mode") && patch.contains("deleted file mode"));
        let shown = gpui_kit::component::diff::DiffFile::parse(&patch).unwrap();
        assert_eq!(shown.len(), 2);
        let undone = [undo_only(&desk, 1).0, undo_only(&desk, 2).0].concat();
        assert!(!made.exists() && desk.text().is_empty());
        assert_eq!(told(&desk), [(vec![], 0), (vec![], 0)]);
        for undone in undone {
            undone.put_back(&desk.root).unwrap();
        }
        assert!(made.exists() && !desk.file.exists());
        let review = desk.look();
        for file in &review.files {
            desk.kept.file(file);
        }
        assert!(review.files.len() == 2 && desk.look().files.is_empty());
        desk.clear();
    }

    #[test]
    fn a_line_taken_out_at_the_edge_of_a_file_comes_back_only_once() {
        for (name, left) in [("top", "b\nc\nd\n"), ("end", "a\nb\nc\n"), ("cut", "a\nb")] {
            let mut desk = Desk::new(name);
            asked(&mut desk, 1);
            let first = if name == "cut" {
                "a\nb\nc"
            } else {
                "a\nb\nc\nd\n"
            };
            fs::write(&desk.file, first).unwrap();
            desk.agent_writes(left);
            let (undone, _) = undo_only(&desk, 1);
            assert_eq!(desk.text(), first);
            assert_eq!(told(&desk), [(vec![], 0)]);
            undone[0].put_back(&desk.root).unwrap();
            assert_eq!((desk.text().as_str(), told(&desk)[0].0.len()), (left, 1));
            desk.clear();
        }
    }

    #[test]
    fn an_answer_beside_an_undone_one_keeps_its_change() {
        let mut desk = Desk::new("beside-undone");
        asked(&mut desk, 2);
        let first = "gate\nhinge\npost\nrail\n";
        fs::write(&desk.file, first).unwrap();
        desk.agent_writes(&first.replace("hinge", "oiled hinge"));
        desk.agent_writes(&desk.text().replace("post", "painted post"));
        undo_only(&desk, 1);
        assert_eq!(desk.text(), first.replace("post", "painted post"));
        assert_eq!(told(&desk), [(vec![], 0), (vec![(1, 1)], 0)]);
        undo_only(&desk, 2);
        assert_eq!(desk.text(), first);
        desk.clear();
    }

    #[test]
    fn an_added_end_that_somebody_changed_is_told_and_not_taken_for_undone() {
        let mut desk = Desk::new("changed-end");
        asked(&mut desk, 1);
        fs::write(&desk.file, "gate\nhinge\n").unwrap();
        desk.agent_writes("gate\nhinge\nplum\nfig\npear\n");
        let mine = desk.text().replace("fig", "my fig");
        fs::write(&desk.file, &mine).unwrap();
        assert_eq!(told(&desk), [(vec![], 1)]);
        assert_eq!(undo_only(&desk, 1).1, 1);
        assert_eq!(desk.text(), mine);
        desk.clear();
    }

    #[test]
    fn a_line_that_stood_twice_does_not_say_that_the_one_taken_out_is_back() {
        let mut desk = Desk::new("stood-twice");
        asked(&mut desk, 2);
        fs::write(&desk.file, "latch\nlatch\n\nrail\npost\nlatch\n}\n").unwrap();
        desk.agent_writes("latch\n\nrail\npost\noiled\n}\n");
        desk.agent_writes("latch\n\nrail\npost\npost\noiled\n");
        fs::write(&desk.file, "mine\nlatch\n\nmine\nrail\npost\noiled\n}\n").unwrap();
        assert_eq!(told(&desk)[0], (vec![], 2));
        desk.clear();
    }

    #[test]
    fn two_equal_lines_without_an_equal_neighbour_are_not_the_agents() {
        let mut desk = Desk::new("neighbours");
        let gate = |name: &str, wide: u32| format!("name {name}\nwide {wide}\ndeep {wide}\n}}\n");
        let around = |held: &str| format!("{}{held}{}", gate("shed", 5), gate("pond", 7));
        let post = gate("post", 2);
        fs::write(&desk.file, around(&(gate("gate", 3) + &post))).unwrap();
        desk.agent_writes(&around(&(gate("gate", 2) + &post)));
        assert_eq!(desk.look().files[0].lines(), (2, 2));
        fs::write(&desk.file, around(&post)).unwrap();
        let review = desk.look();
        assert!(review.files.is_empty() && review.lost == 1);

        desk.record.edits.clear();
        let pair = "plum\npear\n";
        fs::write(&desk.file, format!("top\n{pair}end\n")).unwrap();
        desk.agent_writes(&format!("top\n{pair}{pair}end\n"));
        fs::write(&desk.file, format!("top\n{pair}end\n")).unwrap();
        assert!(desk.look().files.is_empty());
        desk.record.edits.clear();
        let above = "@@ -1,4 +1,6 @@\n top\n+plum\n+pear\n plum\n pear\n end\n";
        desk.did(Did::Changed(super::super::edits::parts(above)));
        assert!(desk.look().files.is_empty());

        desk.record.edits.clear();
        let first = numbered(12);
        fs::write(&desk.file, &first).unwrap();
        desk.agent_writes(&first.replace("line 6\nline 7\n", "six\nseven\n"));
        let mine = desk.text().replace("line 5\n", "mine\n");
        fs::write(&desk.file, &mine).unwrap();
        assert_eq!(desk.look().files[0].lines(), (2, 2));
        desk.undo(None);
        assert_eq!(desk.text(), first.replace("line 5\n", "mine\n"));
        desk.clear();
    }

    #[test]
    fn a_whole_file_is_undone_only_while_it_holds_what_the_agent_wrote() {
        let mut desk = Desk::new("built-on");
        desk.record.asked = vec![Asked {
            at_ms: 1,
            place: 10,
            text: "Make the gate".to_owned(),
        }];
        desk.did(Did::Made("gate\nhinge\n".to_owned()));
        let undo = |desk: &Desk| undo_answer(Agent::Claude, &desk.record, 10, &desk.root);
        let refused = |(undone, _, problem): (Vec<Undone>, usize, Option<String>)| {
            undone.is_empty() && problem == Some(mixed("a.txt"))
        };
        for mine in ["gate\nhinge\nmine\n", "gate\n"] {
            fs::write(&desk.file, mine).unwrap();
            assert!(refused(undo(&desk)));
            assert_eq!(desk.text(), mine);
        }
        fs::write(&desk.file, "gate\r\nhinge\r\n").unwrap();
        desk.agent_writes("gate\r\noiled hinge\r\n");
        assert_eq!(undo(&desk).0.len(), 1);
        assert!(!desk.file.exists());

        fs::write(&desk.file, "mine\nhinge\n").unwrap();
        desk.record.edits.clear();
        desk.did(Did::Wrote);
        assert!(desk.look().files[0].changes.len() == 1 && refused(undo(&desk)));
        assert_eq!(desk.text(), "mine\nhinge\n");
        assert!(remove(&desk.file, "hinge\n", &desk.root).is_err() && desk.file.exists());
        fs::write(&desk.file, "gate\r\nhinge\n").unwrap();
        assert_eq!(remove(&desk.file, "gate\r\nhinge\n", &desk.root), Ok(()));
        assert!(!desk.file.exists());
        desk.clear();
    }

    #[test]
    fn undoing_the_last_answer_leaves_the_edits_of_the_next_one() {
        let mut desk = Desk::new("next-answer");
        let first = numbered(20);
        fs::write(&desk.file, &first).unwrap();
        let asked = |at_ms| Asked {
            at_ms,
            place: at_ms * 10,
            text: "Oil the hinge".to_owned(),
        };
        desk.record.asked = vec![asked(1)];
        desk.agent_writes(&first.replace("line 3\n", "three\n"));
        let shown = answers(Agent::Claude, &mut desk.record);
        desk.record.asked.push(asked(2));
        desk.agent_writes(&desk.text().replace("line 15\n", "fifteen\n"));
        undo_answer(Agent::Claude, &desk.record, shown[0].step.place, &desk.root);
        assert_eq!(desk.text(), first.replace("line 15\n", "fifteen\n"));
        desk.clear();
    }

    #[test]
    fn a_kept_or_committed_new_file_is_no_change_any_more() {
        let mut desk = Desk::new("kept-new");
        fs::write(&desk.file, "gate\nhinge\n").unwrap();
        desk.did(Did::Made("gate\nhinge\n".to_owned()));
        let look = |desk: &Desk, is_committed| {
            let now = desk.text();
            look_at(
                Agent::Claude,
                &desk.record,
                &desk.kept,
                &desk.file,
                &now,
                is_committed,
            )
        };
        let made = look(&desk, false).unwrap();
        assert!(made.is_new() && look(&desk, true).is_none());
        desk.kept.change(&made.changes[0]);
        fs::write(&desk.file, "gate\nhinge\nmine\n").unwrap();
        assert!(look(&desk, false).is_none() && desk.look().files.is_empty());
        desk.agent_writes("gate\noiled hinge\nmine\n");
        for is_committed in [false, true] {
            assert_eq!(look(&desk, is_committed).unwrap().lines(), (1, 1));
        }
        desk.kept.forget(&made.changes[0]);
        assert!(look(&desk, false).unwrap().is_new());
        desk.clear();
    }

    #[test]
    fn the_text_in_the_editor_is_looked_at_like_the_file() {
        let mut desk = Desk::new("in-editor");
        let first = numbered(10).replace('\n', "\r\n");
        fs::write(&desk.file, &first).unwrap();
        desk.agent_writes(
            &first
                .replace("line 2\r\n", "two\r\n")
                .replace("line 9\r\n", "nine\r\nmore\r\n"),
        );
        let now = desk.text().replace("\r\n", "\n");
        let now = now.replace("line 5\n", "mine\n");
        let look = |desk: &Desk| {
            look_at(
                Agent::Claude,
                &desk.record,
                &desk.kept,
                &desk.file,
                &now,
                false,
            )
        };
        let seen = look(&desk).unwrap();
        assert_eq!((seen.changes.len(), seen.lines()), (2, (3, 2)));
        assert_eq!(seen.old(&seen.changes[0]), ["line 2\n"]);
        let change = desk.look().files[0].changes[0].clone();
        desk.kept.change(&change);
        assert_eq!(look(&desk).unwrap().changes.len(), 1);
        desk.kept.forget(&change);
        assert_eq!(look(&desk).unwrap().changes.len(), 2);
        assert!(edits(&desk.record, &desk.file));
        assert!(!edits(&desk.record, Path::new("b.txt")));
        desk.clear();
    }

    #[test]
    fn what_was_undone_does_not_hide_the_changes_below_it() {
        let mut desk = Desk::new("above-undone");
        let first = numbered(30);
        fs::write(&desk.file, &first).unwrap();
        desk.agent_writes(
            &first
                .replace("line 4\n", "")
                .replace("line 6\n", "six\n")
                .replace("line 25\n", "twenty-five\n"),
        );
        desk.undo(Some(0));
        let mine = desk.text().replace("line 23\n", "line 23, mine\n");
        fs::write(&desk.file, &mine).unwrap();
        let review = desk.look();
        assert_eq!((review.files[0].changes.len(), review.lost), (1, 1));
        fs::write(&desk.file, mine.replace(", mine", "")).unwrap();
        assert_eq!(desk.look().files[0].changes.len(), 2);
        desk.undo(None);
        assert_eq!(desk.text(), first);
        desk.clear();
    }

    #[test]
    fn a_file_whose_earlier_text_is_not_known_has_no_undo() {
        let mut desk = Desk::new("not-known");
        fs::write(&desk.file, "gate\n").unwrap();
        desk.agent_writes("hinge\n");
        let can_undo = |desk: &Desk, agent| {
            let span = 0..u64::MAX;
            let review = super::look(agent, &desk.record, &span, &desk.kept, &desk.root);
            review.files[0].can_undo
        };
        assert!(can_undo(&desk, Agent::Codex));
        fs::write(&desk.file, "plum\n").unwrap();
        desk.did(Did::Made("plum\n".to_owned()));
        assert!(!can_undo(&desk, Agent::Codex));
        desk.record.edits.remove(0);
        assert!(can_undo(&desk, Agent::Codex));

        desk.record.edits.clear();
        desk.agent_writes("orchard\n");
        desk.did(Did::Deleted("orchard\n".to_owned()));
        assert!(!can_undo(&desk, Agent::Claude));
        assert_eq!(
            desk.look().files[0].undo(None, &desk.root).err(),
            Some(mixed("a.txt"))
        );
        assert_eq!(desk.text(), "orchard\n");
        desk.clear();
    }

    #[test]
    fn files_in_linux_that_differ_only_in_case_stay_apart() {
        let edit = |name: &str| Edit {
            at_ms: 1,
            path: wsl::unc("Ubuntu", &format!("/home/robin/orchard/{name}")),
            did: Did::Changed(Vec::new()),
        };
        let mut record = Record::default();
        record.edits = ["Gate.rs", "gate.rs", "gate.rs"].map(edit).into();
        let touched = touched(&record, &(0..u64::MAX), &Kept::default()).into_values();
        assert_eq!(
            touched.map(|(_, edits)| edits.len()).collect::<Vec<_>>(),
            [1, 2]
        );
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
