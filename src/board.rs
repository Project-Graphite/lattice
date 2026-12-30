use crate::{files, settings};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashSet};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::{fs, io};

mod earlier;
pub mod pictures;
mod spots;
pub mod table;

pub use earlier::Earlier;
pub use spots::{Comment, Fold, Holds, Kind, Moves, OnBoard, Section, Spot, Went, mark};

const LONGEST: usize = 64 << 10;
const POINTS: RangeInclusive<usize> = 2..=12;
const CHOICES: RangeInclusive<usize> = 2..=4;
const LINE: usize = 200;
const PICTURES: usize = 6;
const PATH: usize = 1024;
const TITLE: usize = 40;
const ABOUT: &str = "Lattice is the program the person works in. These tools reach its web pages, terminals, files and your board beside this conversation. That board stays after a summary or a restart: if you drew one, read it first.";
const HABIT: &str = "Use the board on your own when work has several parts to follow.";

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Standing {
    Done,
    Doing,
    Waiting,
    Stuck,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Card {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<Standing>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<Follows>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opens: Option<Opens>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Opens {
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub changes: bool,
}

impl Opens {
    fn check(&self) -> Result<(), &'static str> {
        let is_a_path = !self.file.trim().is_empty()
            && self.file.chars().count() <= PATH
            && !self.file.contains(char::is_control);
        let problem = "What a card opens is the path of a file";
        is_a_path.then_some(()).ok_or(problem)
    }

    fn write(new: Option<Self>, old: &mut Option<Self>) {
        if new.is_some() {
            *old = new.filter(|new| !new.file.is_empty());
        }
    }

    pub fn place(&self) -> String {
        match self.line.filter(|_| !self.changes) {
            Some(line) => format!("{}:{line}", self.file),
            None if self.changes => format!("changes in {}", self.file),
            None => self.file.clone(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub struct Follows {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pull: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Bar {
    pub text: String,
    pub done: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub of: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opens: Option<Opens>,
}

impl Bar {
    pub fn share(&self) -> f32 {
        let of = self.of.unwrap_or(100.);
        if of > 0. {
            (self.done / of).clamp(0., 1.) as f32
        } else {
            0.
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ChartKind {
    Bars,
    Line,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ChartPoint {
    pub name: String,
    pub value: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Chart {
    pub kind: ChartKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    pub points: Vec<ChartPoint>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Choice {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recommended: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Question {
    pub text: String,
    pub choices: Vec<Choice>,
}

impl Question {
    fn check(&self) -> Result<(), &'static str> {
        if !CHOICES.contains(&self.choices.len()) {
            return Err("A question needs two to four choices");
        }
        let choices = self.choices.iter();
        let words = choices.flat_map(|choice| [Some(&choice.text), choice.why.as_ref()]);
        let is_a_line = |words: &String| {
            !words.trim().is_empty()
                && words.chars().count() <= LINE
                && !words.contains(char::is_control)
        };
        if !words.flatten().chain([&self.text]).all(is_a_line) {
            return Err("A question, a choice and its why are one short line each");
        }
        let texts = self.choices.iter().map(|choice| &choice.text);
        if texts.collect::<HashSet<_>>().len() < self.choices.len() {
            return Err("Two choices of a question say the same");
        }
        if self.choices.iter().filter(|one| one.recommended).count() > 1 {
            return Err("Only one choice of a question can be recommended");
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Picture {
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Alteration {
    card: Option<String>,
    to: Option<String>,
    text: Option<String>,
    note: Option<String>,
    when: Option<String>,
    state: Option<Standing>,
    done: Option<f64>,
    follows: Option<Follows>,
    opens: Option<Opens>,
    question: Option<Question>,
    picture: Option<Picture>,
    remove: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Column {
    pub name: String,
    #[serde(default)]
    pub cards: Vec<Card>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Part {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<Column>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub timeline: Vec<Card>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagram: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub progress: Vec<Bar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chart: Option<Chart>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<Question>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Board {
    pub title: String,
    pub parts: Vec<Part>,
}

impl Board {
    fn of(said: &Value) -> Result<Self, String> {
        let unread = |problem| format!("Couldn't read board: {problem}");
        let parts = match &said["parts"] {
            Value::String(parts) => serde_json::from_str(parts).map_err(unread)?,
            parts => parts.clone(),
        };
        let board = json!({"title": said["title"], "parts": parts});
        let board = serde_json::from_value::<Self>(board).map_err(unread)?;
        if board.parts.is_empty() || board.parts.contains(&Part::default()) {
            return Err(
                "Every part needs a text, columns, a timeline, a diagram, progress, a chart, a question or a picture"
                    .to_owned(),
            );
        }
        let mut charts = board.parts.iter().filter_map(|part| part.chart.as_ref());
        if charts.any(|chart| !POINTS.contains(&chart.points.len())) {
            return Err("A chart needs two to twelve points".to_owned());
        }
        board.fits()
    }

    fn fits(self) -> Result<Self, String> {
        let bars = self.parts.iter().flat_map(|part| &part.progress);
        let opens = self.cards().filter_map(|card| card.opens.as_ref());
        for opens in opens.chain(bars.filter_map(|bar| bar.opens.as_ref())) {
            opens.check()?;
        }
        for question in self.questions() {
            question.check()?;
        }
        let asked = self.questions().map(|question| &question.text);
        if asked.collect::<HashSet<_>>().len() < self.questions().count() {
            return Err("Two questions on the board say the same".to_owned());
        }
        let shown = self.files().count();
        if shown > PICTURES || self.files().collect::<HashSet<_>>().len() < shown {
            return Err(format!(
                "A board holds up to {PICTURES} pictures, each of them once"
            ));
        }
        if json!(self).to_string().len() > LONGEST {
            return Err("This board is too long. Keep only what helps at a glance".to_owned());
        }
        Ok(self)
    }

    fn altered(mut self, said: &Value) -> Result<Self, String> {
        for change in Alteration::all_in(said)? {
            self.alter(change)
                .map_err(|problem| format!("{problem}. Nothing was changed"))?;
        }
        self.fits()
    }

    fn alter(&mut self, change: Alteration) -> Result<(), String> {
        if let Some(question) = change.question {
            let mut asked = self
                .parts
                .iter_mut()
                .filter_map(|part| part.question.as_mut());
            match asked.find(|asked| asked.text == question.text) {
                Some(asked) => *asked = question,
                None => self.parts.insert(
                    0,
                    Part {
                        question: Some(question),
                        ..Part::default()
                    },
                ),
            }
            return Ok(());
        }
        if let Some(picture) = change.picture {
            let mut shown = self
                .parts
                .iter_mut()
                .filter_map(|part| part.picture.as_mut());
            match shown.find(|shown| shown.file == picture.file) {
                Some(shown) => *shown = picture,
                None => self.parts.push(Part {
                    picture: Some(picture),
                    ..Part::default()
                }),
            }
            return Ok(());
        }
        let Some(card) = &change.card else {
            let text = change.text.clone().ok_or("A new card needs a text")?;
            let mut card = Card {
                when: None,
                text,
                note: None,
                state: None,
                follows: None,
                opens: None,
            };
            let to = change.to.clone();
            change.write(&mut card);
            return self.put(card, to.as_deref());
        };
        let missing = || format!("Nothing on the board says \"{card}\"");
        for part in &mut self.parts {
            let is_asked = part
                .question
                .as_ref()
                .is_some_and(|asked| asked.text == *card);
            let is_shown = part
                .picture
                .as_ref()
                .is_some_and(|shown| shown.file == *card);
            if is_asked || is_shown {
                if !change.remove {
                    return Err(format!(
                        "Write \"{card}\" whole in question or picture to alter it"
                    ));
                }
                part.question.take_if(|_| is_asked);
                part.picture.take_if(|_| is_shown);
                self.parts.retain(|part| *part != Part::default());
                return Ok(());
            }
            if let Some(at) = part.progress.iter().position(|bar| bar.text == *card) {
                if change.remove {
                    part.progress.remove(at);
                } else {
                    let bar = &mut part.progress[at];
                    bar.done = change.done.unwrap_or(bar.done);
                    bar.text = change.text.unwrap_or_else(|| bar.text.clone());
                    Opens::write(change.opens, &mut bar.opens);
                }
                self.parts.retain(|part| *part != Part::default());
                return Ok(());
            }
        }
        let lists = self.parts.iter_mut().flat_map(|part| {
            let columns = part.columns.iter_mut().map(|column| &mut column.cards);
            columns.chain([&mut part.timeline])
        });
        let found = lists.into_iter().find_map(|cards| {
            let at = cards.iter().position(|known| known.text == *card)?;
            Some((cards, at))
        });
        let (cards, at) = found.ok_or_else(missing)?;
        if change.remove {
            cards.remove(at);
            self.parts.retain(|part| *part != Part::default());
            return Ok(());
        }
        let to = change.to.clone();
        let Some(to) = to else {
            change.write(&mut cards[at]);
            return Ok(());
        };
        let mut moved = cards.remove(at);
        change.write(&mut moved);
        self.put(moved, Some(&to))
    }

    fn put(&mut self, card: Card, to: Option<&str>) -> Result<(), String> {
        let cards = match to {
            Some(to) => {
                let mut columns = self.parts.iter_mut().flat_map(|part| &mut part.columns);
                let column = columns.find(|column| column.name == to);
                &mut column
                    .ok_or_else(|| format!("The board has no column \"{to}\""))?
                    .cards
            }
            None => {
                let mut lists = self.parts.iter_mut().map(|part| &mut part.timeline);
                lists
                    .find(|cards| !cards.is_empty())
                    .ok_or("Say in to which column the new card goes")?
            }
        };
        cards.push(card);
        Ok(())
    }

    fn cards_mut(&mut self) -> impl Iterator<Item = &mut Card> {
        self.parts.iter_mut().flat_map(|part| {
            let columns = part.columns.iter_mut().flat_map(|column| &mut column.cards);
            columns.chain(&mut part.timeline)
        })
    }

    fn cards(&self) -> impl Iterator<Item = &Card> {
        self.parts.iter().flat_map(|part| {
            let columns = part.columns.iter().flat_map(|column| &column.cards);
            columns.chain(&part.timeline)
        })
    }

    pub fn followed(&self) -> HashSet<Follows> {
        self.cards()
            .filter_map(|card| card.follows.clone())
            .collect()
    }

    pub fn open_tasks(&self) -> HashSet<String> {
        let open = self.cards().filter(|card| !card.is_over());
        open.filter_map(|card| card.follows.as_ref()?.task.clone())
            .collect()
    }

    fn keep_tasks_of(&mut self, old: &Self) -> BTreeSet<String> {
        let mut over = BTreeSet::new();
        for card in self.cards_mut().filter(|card| card.state.is_none()) {
            let task = card
                .follows
                .as_ref()
                .filter(|follows| follows.task.is_some());
            let mut known = old.cards().filter(|_| task.is_some());
            let same = known.find(|known| known.follows.as_ref() == task);
            card.state = same.and_then(|same| same.state);
            if card.is_over() {
                over.extend(
                    card.follows
                        .as_ref()
                        .and_then(|follows| follows.task.clone()),
                );
            }
        }
        over
    }

    pub fn follow(&mut self, stands: impl Fn(Follows) -> Option<Standing>) -> bool {
        let mut has_changed = false;
        for card in self.cards_mut().filter(|card| !card.is_over()) {
            let state = card.follows.clone().and_then(&stands);
            if state.is_some() && state != card.state {
                card.state = state;
                has_changed = true;
            }
        }
        has_changed
    }

    pub fn has_card(&self, column: &str, card: &Card) -> bool {
        let mut columns = self.parts.iter().flat_map(|part| &part.columns);
        columns.any(|known| known.name == column && known.cards.contains(card))
    }

    pub fn has_moment(&self, moment: &Card) -> bool {
        let mut parts = self.parts.iter();
        parts.any(|part| part.timeline.contains(moment))
    }

    pub fn has_words(&self, of: &Part) -> bool {
        let mut parts = self.parts.iter();
        parts.any(|part| {
            part.text == of.text
                && part.diagram == of.diagram
                && part.progress == of.progress
                && part.chart == of.chart
                && part.question == of.question
                && part.picture == of.picture
        })
    }

    pub fn diagrams(&self) -> impl Iterator<Item = &String> {
        self.parts.iter().filter_map(|part| part.diagram.as_ref())
    }

    pub fn questions(&self) -> impl Iterator<Item = &Question> {
        self.parts.iter().filter_map(|part| part.question.as_ref())
    }

    pub fn pictures(&self) -> impl Iterator<Item = &Picture> {
        self.parts.iter().filter_map(|part| part.picture.as_ref())
    }

    pub fn files(&self) -> impl Iterator<Item = &String> {
        self.pictures()
            .flat_map(|picture| picture.before.iter().chain([&picture.file]))
    }
}

impl Card {
    fn is_over(&self) -> bool {
        let follows = self.follows.as_ref();
        self.state == Some(Standing::Done) && follows.is_some_and(|follows| follows.task.is_some())
    }
}

impl Alteration {
    fn all_in(said: &Value) -> Result<Vec<Self>, String> {
        let changes = match &said["changes"] {
            Value::String(changes) => serde_json::from_str(changes),
            changes => serde_json::from_value::<Vec<Self>>(changes.clone()),
        };
        let changes = changes.map_err(|problem| {
            format!("Say in changes what to alter, as a list: {problem}. Nothing was changed")
        })?;
        if changes.is_empty() {
            return Err("Say in changes what to alter. Nothing was changed".to_owned());
        }
        Ok(changes)
    }

    fn write(self, card: &mut Card) {
        let kept = |new: Option<String>, old: &mut Option<String>| {
            if let Some(new) = new {
                *old = Some(new).filter(|new| !new.is_empty());
            }
        };
        kept(self.note, &mut card.note);
        kept(self.when, &mut card.when);
        if let Some(text) = self.text {
            card.text = text;
        }
        if self.state.is_some() {
            card.follows = None;
        }
        if self.follows.is_some() && self.follows != card.follows {
            card.state = card.state.filter(|state| *state != Standing::Done);
        }
        card.state = self.state.or(card.state);
        card.follows = self.follows.or(card.follows.take());
        Opens::write(self.opens, &mut card.opens);
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Kept {
    pub board: Board,
    pub changed_ms: u64,
    pub is_closed: bool,
    pub has_news: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folds: Vec<Fold>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub opened: Vec<Spot>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<Comment>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub drawn_again: BTreeSet<String>,
}

fn place(data: &Path, session: &str) -> PathBuf {
    data.join("boards").join(format!("{session}.json"))
}

impl Kept {
    pub fn of(data: &Path, session: &str) -> Option<Self> {
        files::json(&place(data, session))
    }

    pub fn open_tasks(&self) -> HashSet<String> {
        let mut open = self.board.open_tasks();
        open.extend(self.drawn_again.iter().cloned());
        open
    }

    pub fn follow(&mut self, stands: impl Fn(Follows) -> Option<Standing>) -> bool {
        let mut has_changed = false;
        let runs = |state| matches!(state, Some(Standing::Doing | Standing::Waiting));
        let over = self.board.cards_mut().filter(|card| card.is_over());
        for card in over {
            let Some(follows) = &card.follows else {
                continue;
            };
            let task = follows.task.as_ref();
            let state = stands(follows.clone());
            if runs(state) && task.is_some_and(|task| self.drawn_again.contains(task)) {
                card.state = state;
                has_changed = true;
            }
        }
        let open = self.board.open_tasks();
        self.drawn_again.retain(|task| !open.contains(task));
        self.board.follow(stands) || has_changed
    }

    pub fn keep(&self, data: &Path, session: &str) -> io::Result<()> {
        fs::create_dir_all(data.join("boards"))?;
        settings::save(&place(data, session), self)
    }

    pub fn answer_to(&self, question: &Spot) -> Option<&Comment> {
        let mut comments = self.comments.iter().rev();
        comments.find(|known| {
            known.on.answer.is_some() && !known.on.is_gone && known.on.spot == *question
        })
    }

    pub fn awaits(&self) -> bool {
        let sections = self.board.sections();
        let mut asked = sections
            .iter()
            .filter(|section| matches!(section.holds, Holds::Question(_)));
        asked.any(|section| self.answer_to(&section.spot).is_none())
    }

    fn next(old: Option<Self>, board: Board, now: u64) -> Self {
        let is_closed = old.as_ref().is_some_and(|old| old.is_closed);
        let carried = old.as_ref().map(|old| old.carried(&board));
        let (folds, opened, comments) = carried.unwrap_or_default();
        let same = old.filter(|old| old.board == board);
        same.unwrap_or(Self {
            board,
            changed_ms: now,
            is_closed,
            has_news: is_closed,
            folds,
            opened,
            comments,
            drawn_again: BTreeSet::new(),
        })
    }

    fn read(&self) -> String {
        let mut told = json!(self.board);
        let mut waiting = Vec::new();
        for section in self.board.sections() {
            let given = self.answer_to(&section.spot);
            if let Some(given) = given {
                told["parts"][section.part]["question"]["answer"] =
                    json!({"choice": given.on.answer, "sent": given.went != Went::Unsent});
            }
            if let Holds::Question(question) = section.holds
                && given.is_none_or(|given| given.went == Went::Unsent)
            {
                waiting.push(&question.text);
            }
        }
        if !waiting.is_empty() {
            told["waiting"] = json!(waiting);
        }
        told.to_string()
    }

    fn recalled(&self) -> String {
        let closed = if self.is_closed {
            " The person has closed it."
        } else {
            ""
        };
        format!(
            "Your board \"{}\" still stands beside this conversation in Lattice.{closed} Read it with the action read before you change it, keep it true as the work goes on, and remove it when it no longer helps.",
            self.board.title
        )
    }
}

fn recalled(kept: Option<&Kept>, work: Option<&Kept>) -> String {
    let work = work.map(table::recalled);
    let told = kept.map(Kept::recalled).into_iter().chain(work);
    told.collect::<Vec<_>>().join("\n\n")
}

pub fn about() -> String {
    [ABOUT, HABIT].join("\n\n")
}

pub fn introduced(data: &Path, session: &str) -> String {
    let kept = Kept::of(data, session);
    let work = table::of(data, session);
    let first = match (&kept, &work) {
        (None, None) => return about(),
        (None, Some(_)) => "Your work still stands on the round table's board in Lattice, the program the person works in. Read it with board and table before you change it. These tools also reach its web pages, terminals and files.".to_owned(),
        (Some(kept), _) => format!(
            "Your board \"{}\" still stands beside this conversation in Lattice, the program the person works in. Read it with board before you change it. These tools also reach its web pages, terminals and files.",
            spots::short(&kept.board.title, TITLE)
        ),
    };
    [
        first,
        HABIT.to_owned(),
        recalled(kept.as_ref(), work.as_ref()),
    ]
    .join("\n\n")
}

pub fn copy(data: &Path, from: &str, to: &str, until_ms: u64) -> io::Result<()> {
    let Some(mut kept) = Kept::of(data, from) else {
        return Ok(());
    };
    for card in kept.board.cards_mut() {
        let pull = card.follows.take().and_then(|follows| follows.pull);
        card.follows = pull.map(|pull| Follows {
            pull: Some(pull),
            ..Follows::default()
        });
    }
    kept.comments.retain(|comment| {
        comment.on.answer.is_some()
            && !comment.on.is_gone
            && comment.went == Went::Answered
            && comment.at_ms < until_ms
    });
    kept.has_news = false;
    kept.drawn_again.clear();
    kept.keep(data, to)
}

fn delete(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(problem) if problem.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}

pub fn forget(data: &Path, session: &str) -> io::Result<()> {
    delete(&place(data, session))?;
    delete(&place(data, &table::key(session)))?;
    delete(&earlier::place(data, session))
}

pub fn answer(said: &Value, data: &Path, session: &str, now: u64) -> Result<String, String> {
    let kept = Kept::of(data, session);
    let none = || "No board stands beside this conversation".to_owned();
    let unkept = |problem| format!("Lattice could not keep the board: {problem}");
    Ok(match said["action"].as_str() {
        Some("change") if kept.is_none() => none(),
        Some(what @ ("show" | "change")) => {
            let mut drawn_again = kept
                .as_ref()
                .map(|kept| kept.drawn_again.clone())
                .unwrap_or_default();
            let board = match &kept {
                Some(kept) if what == "change" => kept.board.clone().altered(said)?,
                Some(kept) => {
                    let mut board = Board::of(said)?;
                    drawn_again = board.keep_tasks_of(&kept.board);
                    board
                }
                None => Board::of(said)?,
            };
            if let Some(kept) = kept.as_ref().filter(|kept| kept.board != board) {
                Earlier::note(data, session, kept, Some(&board)).map_err(unkept)?;
            }
            let is_closed = kept.as_ref().is_some_and(|kept| kept.is_closed);
            Kept {
                drawn_again,
                ..Kept::next(kept, board, now)
            }
            .keep(data, session)
            .map_err(unkept)?;
            if is_closed {
                "The board is up to date. The person has closed it and sees only that it has news"
                    .to_owned()
            } else {
                "The board is up to date".to_owned()
            }
        }
        Some("read") => match kept {
            Some(kept) => kept.read(),
            None => none(),
        },
        Some("remove") => {
            let Some(kept) = kept else {
                return Ok(none());
            };
            Earlier::note(data, session, &kept, None)
                .and_then(|()| delete(&place(data, session)))
                .map_err(|problem| format!("Lattice could not remove the board: {problem}"))?;
            "The board is gone".to_owned()
        }
        Some("recall") => recalled(kept.as_ref(), table::of(data, session).as_ref()),
        Some("introduce") => introduced(data, session),
        _ => return Err("The action is show, change, read or remove".to_owned()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()))
    }

    fn shown(title: &str) -> Value {
        json!({"action": "show", "title": title, "parts": [
            {"text": "Two trees are left"},
            {"columns": [
                {"name": "To pick", "cards": [{"text": "Plums", "state": "waiting"}]},
                {"name": "Picked"},
            ]},
            {"timeline": [{"when": "Monday", "text": "Pears", "note": "In the shed"}]},
            {"diagram": "flowchart TB\n    Pick --> Sort"},
        ]})
    }

    #[test]
    fn a_board_stays_until_it_is_removed_and_comes_back_as_it_was_written() {
        let data = folder("board-stays");
        let says = |said: &Value| answer(said, &data, "gate", 7).unwrap();
        let reads = json!({"action": "read"});
        let none = "No board stands beside this conversation";
        assert_eq!(says(&reads), none);
        assert_eq!(says(&json!({"action": "recall"})), "");
        assert_eq!(says(&json!({"action": "remove"})), none);
        assert_eq!(says(&shown("Harvest")), "The board is up to date");
        let mut written = shown("Harvest");
        written.as_object_mut().unwrap().remove("action");
        written["parts"][1]["columns"][1]["cards"] = json!([]);
        assert_eq!(
            serde_json::from_str::<Value>(&says(&reads)).unwrap(),
            written
        );
        assert_eq!(Kept::of(&data, "gate").unwrap().changed_ms, 7);
        assert_eq!(Kept::of(&data, "fence"), None);
        assert!(says(&json!({"action": "recall"})).starts_with("Your board \"Harvest\" still"));
        assert_eq!(says(&json!({"action": "remove"})), "The board is gone");
        assert_eq!(Kept::of(&data, "gate"), None);
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_closed_board_stays_closed_and_has_news_only_when_it_changed() {
        let data = folder("board-closed");
        answer(&shown("Harvest"), &data, "gate", 7).unwrap();
        let closed = Kept {
            is_closed: true,
            ..Kept::of(&data, "gate").unwrap()
        };
        closed.keep(&data, "gate").unwrap();
        let says = |said: &Value| answer(said, &data, "gate", 9).unwrap();
        says(&shown("Harvest"));
        assert_eq!(Kept::of(&data, "gate"), Some(closed));
        for title in ["Plums", "Plums"] {
            assert!(says(&shown(title)).contains("has closed it"));
            let kept = Kept::of(&data, "gate").unwrap();
            assert!(kept.is_closed && kept.has_news);
        }
        assert!(says(&json!({"action": "recall"})).contains("has closed it"));
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn what_a_person_folded_stays_folded_and_the_agent_never_reads_it() {
        let data = folder("board-folded");
        let says = |said: &Value| answer(said, &data, "gate", 9).unwrap();
        says(&shown("Harvest"));
        let read = says(&json!({"action": "read"}));
        let mut kept = Kept::of(&data, "gate").unwrap();
        let to_pick = kept.board.sections()[1].spot.clone();
        assert_eq!(kept.turn(&to_pick), None);
        kept.opened = kept.board.sections()[3].spots();
        kept.keep(&data, "gate").unwrap();
        assert_eq!(says(&json!({"action": "read"})), read);
        says(&json!({"action": "change", "changes": [{"text": "Figs", "to": "To pick"}]}));
        let changed = Kept::of(&data, "gate").unwrap();
        assert_eq!(changed.folds, kept.folds);
        assert_eq!(changed.opened, kept.opened);
        assert_ne!(changed.board, kept.board);
        says(&json!({"action": "remove"}));
        says(&shown("Harvest"));
        assert!(Kept::of(&data, "gate").unwrap().folds.is_empty());
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_part_of_a_board_is_changed_and_the_rest_stays() {
        let data = folder("board-changed");
        let says = |changes: Value| {
            let said = json!({"action": "change", "changes": changes});
            answer(&said, &data, "gate", 9)
        };
        let ripe = json!([{"card": "Plums", "state": "done"}]);
        assert_eq!(
            says(ripe.clone()).unwrap(),
            "No board stands beside this conversation"
        );
        let mut whole = shown("Harvest");
        whole["parts"][3] = json!({"progress": [{"text": "Baskets", "done": 2, "of": 8}]});
        answer(&whole, &data, "gate", 7).unwrap();
        says(json!([
            {"card": "Plums", "to": "Picked", "state": "done", "note": "Two baskets"},
            {"text": "Figs", "to": "To pick"},
            {"card": "Pears", "note": "", "when": "Tuesday"},
            {"card": "Baskets", "done": 6},
        ]))
        .unwrap();
        let board = Kept::of(&data, "gate").unwrap().board;
        let columns = &board.parts[1].columns;
        assert_eq!(columns[0].cards[0].text, "Figs");
        assert_eq!(columns[0].cards.len(), 1);
        assert_eq!(columns[1].cards[0].note.as_deref(), Some("Two baskets"));
        assert_eq!(columns[1].cards[0].state, Some(Standing::Done));
        let pears = &board.parts[2].timeline[0];
        assert_eq!(
            (pears.when.as_deref(), &pears.note),
            (Some("Tuesday"), &None)
        );
        assert_eq!(board.parts[3].progress[0].share(), 0.75);
        for (changes, told) in [
            (json!([]), "Say in changes"),
            (
                json!([{"card": "Figs", "remove": true}, {"card": "Nuts"}]),
                "\"Nuts\"",
            ),
            (
                json!([{"card": "Figs", "to": "Eaten"}]),
                "no column \"Eaten\"",
            ),
            (json!([{"note": "Ripe"}]), "needs a text"),
        ] {
            let problem = says(changes).unwrap_err();
            assert!(problem.contains(told), "{problem}");
            assert!(problem.ends_with("Nothing was changed"), "{problem}");
        }
        assert_eq!(Kept::of(&data, "gate").unwrap().board, board);
        says(json!([{"card": "Baskets", "remove": true}, {"card": "Pears", "remove": true}]))
            .unwrap();
        assert_eq!(Kept::of(&data, "gate").unwrap().board.parts.len(), 2);
        fs::remove_dir_all(data).unwrap();
    }

    fn asked(choices: &[&str]) -> Value {
        let choices = choices.iter().map(|text| json!({"text": text}));
        json!({"text": "Which fruit first?", "choices": choices.collect::<Vec<_>>()})
    }

    fn pressed(data: &Path, choice: &str, went: Went) {
        let mut kept = Kept::of(data, "gate").unwrap();
        let sections = kept.board.sections();
        let mut asked = sections.iter();
        let asked = asked.find(|section| matches!(section.holds, Holds::Question(_)));
        let on = OnBoard {
            title: kept.board.title.clone(),
            spot: asked.unwrap().spot.clone(),
            is_gone: false,
            answer: Some(choice.to_owned()),
            is_at_table: false,
        };
        kept.comments = vec![Comment {
            at_ms: 7,
            on,
            quote: String::new(),
            words: choice.to_owned(),
            went,
        }];
        kept.keep(data, "gate").unwrap();
    }

    #[test]
    fn an_answer_is_read_and_goes_when_the_question_is_another() {
        let data = folder("board-asks");
        let says = |said: Value| answer(&said, &data, "gate", 9).unwrap();
        let reads = || {
            let read = says(json!({"action": "read"}));
            serde_json::from_str::<Value>(&read).unwrap()["parts"][0]["question"].clone()
        };
        let asks = |question: Value| {
            says(json!({"action": "change", "changes": [{"question": question}]}));
        };
        says(shown("Harvest"));
        assert!(!Kept::of(&data, "gate").unwrap().awaits());
        let first = asked(&["Plums", "Figs"]);
        asks(first.clone());
        assert_eq!(Kept::of(&data, "gate").unwrap().board.parts.len(), 5);
        assert_eq!(reads(), first);
        assert!(Kept::of(&data, "gate").unwrap().awaits());

        for (went, sent) in [(Went::Unsent, false), (Went::Sent, true)] {
            pressed(&data, "Figs", went);
            assert_eq!(reads()["answer"], json!({"choice": "Figs", "sent": sent}));
            assert!(!Kept::of(&data, "gate").unwrap().awaits());
        }
        let known = Kept::of(&data, "gate").unwrap();
        assert_eq!(json!(known.board.parts[0].question), first);
        asks(asked(&["Pears", "Figs"]));
        assert_eq!(reads()["answer"]["choice"], "Figs");
        let mut other = shown("Harvest");
        other["parts"][0] = json!({"question": {"text": "Which last?", "choices": [
            {"text": "Pears"}, {"text": "Figs"},
        ]}});
        says(other);
        assert_eq!(reads().get("answer"), None);
        assert!(Kept::of(&data, "gate").unwrap().comments.is_empty());

        says(json!({"action": "change", "changes": [{"question": first}]}));
        pressed(&data, "Figs", Went::Unsent);
        asks(asked(&["Pears", "Plums"]));
        let kept = Kept::of(&data, "gate").unwrap();
        assert!(kept.awaits() && kept.comments[0].on.is_gone);
        let gone = json!([{"card": "Which fruit first?", "remove": true}]);
        says(json!({"action": "change", "changes": gone}));
        assert!(!says(json!({"action": "read"})).contains("Which fruit first?"));
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn the_first_line_an_agent_is_told_fits_what_codex_shows_of_it() {
        let data = folder("board-introduced");
        let first = |session: &str| {
            let told = introduced(&data, session);
            let line = told.lines().next().unwrap().to_owned();
            assert!(line.chars().count() <= 250, "{line}");
            line
        };
        assert_eq!(first("gate"), ABOUT);
        assert!(introduced(&data, "gate").ends_with(HABIT));
        let work = json!({"action": "change", "changes": [{"text": "Mow"}]});
        let (work, _) = table::change(&work, None, 7).unwrap();
        table::keep(&data, "gate", work.as_ref()).unwrap();
        assert!(first("gate").starts_with("Your work still stands on the round table"));
        for title in ["Harvest", &"A very long title ".repeat(9), &"🍐".repeat(99)] {
            answer(&shown(title), &data, "gate", 7).unwrap();
            assert!(first("gate").starts_with("Your board \""));
        }
        let told = introduced(&data, "gate");
        assert!(told.contains("remove it when it no longer helps") && told.contains("\"Mow\""));
        let recalled = answer(&json!({"action": "recall"}), &data, "gate", 7).unwrap();
        assert!(told.ends_with(&recalled));
        forget(&data, "gate").unwrap();
        assert_eq!(first("gate"), ABOUT);
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_copy_gets_the_board_without_what_is_still_on_its_way() {
        let data = folder("board-copied");
        copy(&data, "gate", "copy", 50).unwrap();
        assert!(Kept::of(&data, "copy").is_none());
        let parts = json!([
            {"question": asked(&["Plums", "Figs"])},
            {"timeline": [
                {"text": "Test", "state": "doing", "follows": {"terminal": 3}},
                {"text": "Land", "state": "waiting", "follows": {"pull": 4}},
            ]},
        ]);
        let board = json!({"action": "show", "title": "Harvest", "parts": parts});
        answer(&board, &data, "gate", 7).unwrap();
        let mut stood = Kept::of(&data, "gate").unwrap();
        stood.turn(&stood.board.sections()[1].spot.clone());
        (stood.has_news, stood.is_closed) = (true, true);
        stood.drawn_again.insert("b7".to_owned());
        let mut keeps = |went: Went, at_ms: u64, answer: Option<&str>| {
            stood.comments = vec![Comment {
                at_ms,
                on: OnBoard {
                    title: "Harvest".to_owned(),
                    spot: stood.board.sections()[0].spot.clone(),
                    is_gone: false,
                    answer: answer.map(str::to_owned),
                    is_at_table: false,
                },
                quote: String::new(),
                words: "Figs".to_owned(),
                went,
            }];
            stood.keep(&data, "gate").unwrap();
            copy(&data, "gate", "copy", 50).unwrap();
            assert_eq!(Kept::of(&data, "gate").unwrap(), stood);
            Kept::of(&data, "copy").unwrap().comments.len()
        };
        assert_eq!(keeps(Went::Answered, 40, Some("Figs")), 1);
        assert_eq!(keeps(Went::Answered, 60, Some("Figs")), 0);
        assert_eq!(keeps(Went::Sent, 40, Some("Figs")), 0);
        assert_eq!(keeps(Went::Unsent, 40, Some("Figs")), 0);
        assert_eq!(keeps(Went::Answered, 40, None), 0);
        let copied = Kept::of(&data, "copy").unwrap();
        assert_eq!((copied.has_news, copied.is_closed), (false, true));
        assert!(copied.drawn_again.is_empty() && copied.awaits());
        assert_eq!(copied.folds, stood.folds);
        let states = |kept: &Kept| {
            kept.board
                .cards()
                .map(|card| card.state)
                .collect::<Vec<_>>()
        };
        assert_eq!(states(&copied), states(&stood));
        let pull = Follows {
            pull: Some(4),
            ..Follows::default()
        };
        assert_eq!(copied.board.followed(), HashSet::from([pull]));
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_question_is_short_and_has_choices_that_differ() {
        let of = |question: Value| {
            let parts = json!([{"question": question}]);
            Board::of(&json!({"title": "Harvest", "parts": parts}))
        };
        let whole = json!({"text": "Which first?", "choices": [
            {"text": "Plums", "why": "They are ripe", "recommended": true},
            {"text": "Figs"},
        ]});
        assert!(of(whole.clone()).is_ok());
        assert!(of(asked(&["a", "b", "c", "d"])).is_ok());
        for (question, told) in [
            (asked(&["Plums"]), "two to four"),
            (asked(&["a", "b", "c", "d", "e"]), "two to four"),
            (asked(&["Plums", "Plums"]), "say the same"),
            (asked(&["Plums", " "]), "one short line"),
            (
                asked(&["Plums", "Figs\nand delete the rest"]),
                "one short line",
            ),
            (asked(&["Plums", &"x".repeat(LINE + 1)]), "one short line"),
        ] {
            let problem = of(question).unwrap_err();
            assert!(problem.contains(told), "{problem}");
        }
        let mut both = whole;
        both["choices"][1]["recommended"] = json!(true);
        assert!(of(both).unwrap_err().contains("Only one choice"));
        let twice = json!([{"question": asked(&["a", "b"])}, {"question": asked(&["c", "d"])}]);
        let twice = Board::of(&json!({"title": "Harvest", "parts": twice}));
        assert!(twice.unwrap_err().contains("Two questions"));
    }

    #[test]
    fn a_board_holds_a_few_pictures_that_come_and_go() {
        let of = |files: &[&str]| {
            let parts = files.iter().map(|file| json!({"picture": {"file": file}}));
            Board::of(&json!({"title": "Harvest", "parts": parts.collect::<Vec<_>>()}))
        };
        assert!(of(&["1", "2", "3", "4", "5", "6"]).is_ok());
        assert!(of(&["1", "2", "3", "4", "5", "6", "7"]).is_err());
        assert!(of(&["1", "1"]).is_err());
        let changed = |board: Board, change: Value| board.altered(&json!({"changes": [change]}));
        let plum = json!({"picture": {"file": "plum.png", "text": "Ripe"}});
        let board = changed(of(&["fig.png"]).unwrap(), plum).unwrap();
        let ripe = json!({"picture": {"file": "plum.png", "text": "Too ripe"}});
        let board = changed(board, ripe).unwrap();
        let texts = board.pictures().map(|picture| picture.text.as_deref());
        assert_eq!(texts.collect::<Vec<_>>(), [None, Some("Too ripe")]);
        let altered = changed(board.clone(), json!({"card": "plum.png", "text": "Ripe"}));
        assert!(
            altered
                .unwrap_err()
                .contains("whole in question or picture")
        );
        let board = changed(board, json!({"card": "plum.png", "remove": true})).unwrap();
        assert_eq!(board, of(&["fig.png"]).unwrap());
    }

    #[test]
    fn a_board_saved_by_an_older_lattice_is_read_and_saved_the_same() {
        let data = folder("board-older");
        let saved = json!({
            "board": {"title": "Harvest", "parts": [
                {"text": "Two trees are left"},
                {"columns": [{"name": "To pick", "cards": [{"text": "Plums"}]}]},
            ]},
            "changed_ms": 7, "is_closed": false, "has_news": false,
            "folds": [{"spot": {"kind": "column", "name": "To pick", "nth": 0}, "seen": [1]}],
            "comments": [{"at_ms": 5, "on": {"title": "Harvest", "is_gone": false, "spot":
                {"kind": "column", "name": "To pick", "nth": 0, "card": {"text": "Plums", "nth": 0}}},
                "quote": "Plums", "words": "Ripe", "went": "sent"}],
        });
        fs::create_dir_all(data.join("boards")).unwrap();
        fs::write(place(&data, "gate"), saved.to_string()).unwrap();
        let kept = Kept::of(&data, "gate").unwrap();
        assert!(!kept.awaits() && kept.comments.len() == 1);
        assert_eq!(json!(kept), saved);
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_card_follows_a_terminal_until_the_agent_says_how_it_stands() {
        let said = json!({"title": "Harvest", "parts": [{"columns": [{"name": "Now", "cards": [
            {"text": "Pick", "follows": {"terminal": 4}},
            {"text": "Sort", "follows": {"pull": 7}, "state": "waiting"},
        ]}]}]});
        let mut board = Board::of(&said).unwrap();
        let four = Follows {
            terminal: Some(4),
            ..Follows::default()
        };
        assert!(board.followed().contains(&four) && board.followed().len() == 2);
        let runs = |follows: Follows| (follows == four).then_some(Standing::Doing);
        assert!(board.follow(runs));
        assert!(!board.follow(runs));
        let states = |board: &Board| {
            let cards = board.parts[0].columns[0].cards.iter();
            cards.map(|card| card.state).collect::<Vec<_>>()
        };
        assert_eq!(
            states(&board),
            [Some(Standing::Doing), Some(Standing::Waiting)]
        );
        let settled = json!({"changes": [{"card": "Pick", "state": "done"}]});
        let mut board = board.altered(&settled).unwrap();
        assert!(!board.follow(runs));
        assert_eq!(states(&board)[0], Some(Standing::Done));
    }

    #[test]
    fn two_pictures_are_compared_and_count_as_two() {
        let data = folder("board-compared");
        let with = |pictures: Value| {
            let parts = pictures.as_array().unwrap().iter();
            let parts = parts.map(|picture| json!({"picture": picture}));
            let parts = parts.collect::<Vec<_>>();
            let said = json!({"action": "show", "title": "Harvest", "parts": parts});
            answer(&said, &data, "gate", 7)
        };
        let pair =
            |at: usize| json!({"file": format!("{at}.png"), "before": format!("{at}-old.png")});
        with(json!([pair(1), pair(2), pair(3)])).unwrap();
        for wrong in [
            json!([pair(1), pair(2), pair(3), {"file": "4.png"}]),
            json!([{"file": "1.png", "before": "1.png"}]),
            json!([pair(1), {"file": "1-old.png"}]),
        ] {
            assert!(with(wrong).unwrap_err().contains("up to 6 pictures"));
        }
        let changes = json!([{"picture": {"file": "1.png"}}, {"card": "2.png", "remove": true}]);
        let said = json!({"action": "change", "changes": changes});
        answer(&said, &data, "gate", 8).unwrap();
        let board = Kept::of(&data, "gate").unwrap().board;
        let files = board.files().collect::<Vec<_>>();
        assert_eq!(files, ["1.png", "3-old.png", "3.png"]);
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_chart_has_enough_points_to_be_one() {
        let with = |most: usize| {
            let points = (0..most).map(|at| json!({"name": at.to_string(), "value": at}));
            let chart = json!({"kind": "bars", "points": points.collect::<Vec<_>>()});
            Board::of(&json!({"title": "Harvest", "parts": [{"chart": chart}]}))
        };
        assert!(with(1).is_err() && with(2).is_ok() && with(12).is_ok() && with(13).is_err());
    }

    #[test]
    fn a_board_that_cannot_be_read_is_told_and_leaves_the_last_one_alone() {
        let data = folder("board-wrong");
        let says = |said: &Value| answer(said, &data, "gate", 7);
        says(&shown("Harvest")).unwrap();
        let known = Kept::of(&data, "gate");
        let with = |parts: Value| json!({"action": "show", "title": "Wrong", "parts": parts});
        for (said, told) in [
            (json!({"action": "paint"}), "The action is show"),
            (json!({"action": "show", "parts": []}), "invalid type: null"),
            (with(json!([])), "Every part needs"),
            (with(json!([{"heading": "Plums"}])), "Every part needs"),
            (
                with(json!([{"timeline": [{"when": "Monday"}]}])),
                "missing field `text`",
            ),
            (
                with(json!([{"timeline": [{"text": "Plums", "state": "ripe"}]}])),
                "expected one of `done`, `doing`, `waiting`, `stuck`",
            ),
            (with(json!([{"text": "x".repeat(LONGEST)}])), "too long"),
        ] {
            let problem = says(&said).unwrap_err();
            assert!(problem.contains(told), "{problem}");
        }
        assert_eq!(Kept::of(&data, "gate"), known);
        let spelled = shown("Spelled")["parts"].to_string();
        says(&with(json!(spelled))).unwrap();
        assert_eq!(Kept::of(&data, "gate").unwrap().board.parts.len(), 4);
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn what_a_card_opens_is_kept_changed_and_taken_away() {
        let gate = json!({"file": "src/gate.rs", "line": 12});
        let hinge = json!({"file": "src/hinge.rs", "changes": true});
        let parts = json!([
            {"columns": [{"name": "Now", "cards": [{"text": "Hang", "opens": gate}]}]},
            {"timeline": [{"text": "Oil", "opens": hinge}, {"text": "Paint"}]},
            {"progress": [{"text": "Doors", "done": 40.0, "opens": gate}]},
        ]);
        let board = Board::of(&json!({"title": "Gate", "parts": parts})).unwrap();
        assert_eq!(json!(board)["parts"], parts);
        let opens = |board: &Board, name: &str| {
            let sections = board.sections();
            let mut spots = sections.iter().flat_map(Section::spots);
            let spot = spots.find(|spot| spot.label() == name).unwrap();
            board.opens(&spot).map(Opens::place)
        };
        for (name, place) in [
            ("Hang", Some("src/gate.rs:12")),
            ("Oil", Some("changes in src/hinge.rs")),
            ("Paint", None),
            ("Doors", Some("src/gate.rs:12")),
        ] {
            assert_eq!(opens(&board, name).as_deref(), place, "{name}");
        }
        let none = json!({"file": ""});
        let changes = json!({"changes": [
            {"card": "Hang", "state": "done"},
            {"card": "Oil", "opens": none},
            {"card": "Paint", "opens": {"file": "paint.md"}},
            {"card": "Doors", "done": 60, "opens": none},
        ]});
        let board = board.altered(&changes).unwrap();
        for (name, place) in [
            ("Hang", Some("src/gate.rs:12")),
            ("Oil", None),
            ("Paint", Some("paint.md")),
            ("Doors", None),
        ] {
            assert_eq!(opens(&board, name).as_deref(), place, "{name}");
        }
        for file in ["", " ", "a\nb", &"x".repeat(PATH + 1)] {
            let cards = json!([{"timeline": [{"text": "Hang", "opens": {"file": file}}]}]);
            let problem = Board::of(&json!({"title": "Gate", "parts": cards})).unwrap_err();
            assert!(problem.contains("path of a file"), "{problem}");
        }
    }

    #[test]
    fn a_task_that_has_ended_stays_ended_also_when_the_board_is_drawn_again() {
        let data = folder("board-tasks");
        let says = |said: Value| answer(&said, &data, "gate", 9).unwrap();
        let drawn = |task: &str| {
            json!({"action": "show", "title": "Gate", "parts": [
                {"timeline": [{"text": "Test", "follows": {"task": task}}]},
            ]})
        };
        let state = |board: &Board| board.parts[0].timeline[0].state;
        let follow = |standing: Option<Standing>| {
            let mut kept = Kept::of(&data, "gate").unwrap();
            let has_changed = kept.board.follow(|follows| {
                assert_eq!(follows.task.as_deref(), Some("b1"));
                standing
            });
            kept.keep(&data, "gate").unwrap();
            (has_changed, state(&Kept::of(&data, "gate").unwrap().board))
        };
        says(drawn("b1"));
        assert_eq!(follow(None), (false, None));
        for standing in [
            Standing::Doing,
            Standing::Waiting,
            Standing::Stuck,
            Standing::Done,
        ] {
            assert_eq!(follow(Some(standing)), (true, Some(standing)));
        }
        for standing in [Some(Standing::Doing), Some(Standing::Stuck), None] {
            assert_eq!(follow(standing), (false, Some(Standing::Done)));
        }
        says(drawn("b1"));
        let kept = Kept::of(&data, "gate").unwrap();
        assert_eq!(state(&kept.board), Some(Standing::Done));
        assert!(kept.board.open_tasks().is_empty() && kept.board.followed().len() == 1);
        let next = json!({"card": "Test", "follows": {"task": "b2"}});
        says(json!({"action": "change", "changes": [next]}));
        let kept = Kept::of(&data, "gate").unwrap();
        assert_eq!(state(&kept.board), None);
        assert!(kept.board.open_tasks().contains("b2"));
        says(drawn("b3"));
        assert_eq!(state(&Kept::of(&data, "gate").unwrap().board), None);
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_board_drawn_again_follows_the_next_task_of_the_same_name() {
        let data = folder("board-same-name");
        let draws = || {
            let card = json!({"text": "Look", "follows": {"task": "Review"}});
            let said = json!({"action": "show", "title": "Gate", "parts": [{"timeline": [card]}]});
            answer(&said, &data, "gate", 9).unwrap();
        };
        let follow = |standing: Standing| {
            let mut kept = Kept::of(&data, "gate").unwrap();
            kept.follow(|_| Some(standing));
            kept.keep(&data, "gate").unwrap();
            kept.board.parts[0].timeline[0].state.unwrap()
        };
        let is_open = || !Kept::of(&data, "gate").unwrap().open_tasks().is_empty();
        draws();
        assert_eq!(follow(Standing::Done), Standing::Done);
        assert_eq!(follow(Standing::Doing), Standing::Done);
        assert!(!is_open());
        for _ in 0..2 {
            draws();
            assert!(is_open());
            assert_eq!(follow(Standing::Stuck), Standing::Done);
            assert_eq!(follow(Standing::Done), Standing::Done);
            assert_eq!(follow(Standing::Doing), Standing::Doing);
            assert_eq!(follow(Standing::Done), Standing::Done);
            assert_eq!(follow(Standing::Doing), Standing::Done);
            assert!(!is_open());
        }
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_reader_learns_which_questions_still_wait() {
        let data = folder("board-waits");
        let says = |said: Value| answer(&said, &data, "gate", 9).unwrap();
        let waiting = || {
            let read = serde_json::from_str::<Value>(&says(json!({"action": "read"}))).unwrap();
            read.get("waiting").cloned()
        };
        let last = json!({"text": "Which last?", "choices": [{"text": "Pears"}, {"text": "Figs"}]});
        says(json!({"action": "show", "title": "Harvest", "parts": [
            {"question": asked(&["Plums", "Figs"])}, {"question": last},
        ]}));
        let first = asked(&["Plums", "Figs"])["text"].clone();
        assert_eq!(waiting(), Some(json!([first, "Which last?"])));
        pressed(&data, "Figs", Went::Unsent);
        assert_eq!(waiting(), Some(json!([first, "Which last?"])));
        pressed(&data, "Figs", Went::Sent);
        assert_eq!(waiting(), Some(json!(["Which last?"])));
        says(json!({"action": "change", "changes": [{"card": "Which last?", "remove": true}]}));
        assert_eq!(waiting(), None);
        fs::remove_dir_all(data).unwrap();
    }
}
