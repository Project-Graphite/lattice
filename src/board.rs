use crate::{files, settings};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::{fs, io};

mod spots;

pub use spots::{Comment, Fold, Holds, Moves, OnBoard, Section, Spot, Went, mark};

const LONGEST: usize = 64 << 10;
const POINTS: RangeInclusive<usize> = 2..=12;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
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
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub struct Follows {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pull: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Bar {
    pub text: String,
    pub done: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub of: Option<f64>,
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
                "Every part needs a text, columns, a timeline, a diagram, progress or a chart"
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
        if json!(self).to_string().len() > LONGEST {
            return Err("This board is too long. Keep only what helps at a glance".to_owned());
        }
        Ok(self)
    }

    fn altered(mut self, said: &Value) -> Result<Self, String> {
        let changes = match &said["changes"] {
            Value::String(changes) => serde_json::from_str(changes),
            changes => serde_json::from_value::<Vec<Alteration>>(changes.clone()),
        };
        let changes = changes.map_err(|problem| {
            format!("Say in changes what to alter, as a list: {problem}. Nothing was changed")
        })?;
        if changes.is_empty() {
            return Err("Say in changes what to alter. Nothing was changed".to_owned());
        }
        for change in changes {
            self.alter(change)
                .map_err(|problem| format!("{problem}. Nothing was changed"))?;
        }
        self.fits()
    }

    fn alter(&mut self, change: Alteration) -> Result<(), String> {
        let Some(card) = &change.card else {
            let text = change.text.clone().ok_or("A new card needs a text")?;
            let mut card = Card {
                when: None,
                text,
                note: None,
                state: None,
                follows: None,
            };
            let to = change.to.clone();
            change.write(&mut card);
            return self.put(card, to.as_deref());
        };
        let missing = || format!("Nothing on the board says \"{card}\"");
        for part in &mut self.parts {
            if let Some(at) = part.progress.iter().position(|bar| bar.text == *card) {
                if change.remove {
                    part.progress.remove(at);
                } else {
                    let bar = &mut part.progress[at];
                    bar.done = change.done.unwrap_or(bar.done);
                    bar.text = change.text.unwrap_or_else(|| bar.text.clone());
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

    pub fn followed(&self) -> HashSet<Follows> {
        let cards = self.parts.iter().flat_map(|part| {
            let columns = part.columns.iter().flat_map(|column| &column.cards);
            columns.chain(&part.timeline)
        });
        cards.filter_map(|card| card.follows).collect()
    }

    pub fn follow(&mut self, stands: impl Fn(Follows) -> Option<Standing>) -> bool {
        let mut has_changed = false;
        for card in self.cards_mut() {
            let state = card.follows.and_then(&stands);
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
        })
    }

    pub fn diagrams(&self) -> impl Iterator<Item = &String> {
        self.parts.iter().filter_map(|part| part.diagram.as_ref())
    }
}

impl Alteration {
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
        card.state = self.state.or(card.state);
        card.follows = self.follows.or(card.follows);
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
}

fn place(data: &Path, session: &str) -> PathBuf {
    data.join("boards").join(format!("{session}.json"))
}

impl Kept {
    pub fn of(data: &Path, session: &str) -> Option<Self> {
        files::json(&place(data, session))
    }

    pub fn keep(&self, data: &Path, session: &str) -> io::Result<()> {
        fs::create_dir_all(data.join("boards"))?;
        settings::save(&place(data, session), self)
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

pub fn forget(data: &Path, session: &str) -> io::Result<()> {
    match fs::remove_file(place(data, session)) {
        Err(problem) if problem.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}

pub fn answer(said: &Value, data: &Path, session: &str, now: u64) -> Result<String, String> {
    let kept = Kept::of(data, session);
    let none = || "No board stands beside this conversation".to_owned();
    Ok(match said["action"].as_str() {
        Some("change") if kept.is_none() => none(),
        Some(what @ ("show" | "change")) => {
            let board = match kept.as_ref().filter(|_| what == "change") {
                Some(kept) => kept.board.clone().altered(said)?,
                None => Board::of(said)?,
            };
            let is_closed = kept.as_ref().is_some_and(|kept| kept.is_closed);
            let carried = kept.as_ref().map(|kept| kept.carried(&board));
            let (folds, opened, comments) = carried.unwrap_or_default();
            kept.filter(|kept| kept.board == board)
                .unwrap_or(Kept {
                    board,
                    changed_ms: now,
                    is_closed,
                    has_news: is_closed,
                    folds,
                    opened,
                    comments,
                })
                .keep(data, session)
                .map_err(|problem| format!("Lattice could not keep the board: {problem}"))?;
            if is_closed {
                "The board is up to date. The person has closed it and sees only that it has news"
                    .to_owned()
            } else {
                "The board is up to date".to_owned()
            }
        }
        Some("read") => match kept {
            Some(kept) => json!(kept.board).to_string(),
            None => none(),
        },
        Some("remove") if kept.is_none() => none(),
        Some("remove") => {
            forget(data, session)
                .map_err(|problem| format!("Lattice could not remove the board: {problem}"))?;
            "The board is gone".to_owned()
        }
        Some("recall") => kept.as_ref().map(Kept::recalled).unwrap_or_default(),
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

    #[test]
    fn a_card_follows_a_terminal_until_the_agent_says_how_it_stands() {
        let said = json!({"title": "Harvest", "parts": [{"columns": [{"name": "Now", "cards": [
            {"text": "Pick", "follows": {"terminal": 4}},
            {"text": "Sort", "follows": {"pull": 7}, "state": "waiting"},
        ]}]}]});
        let mut board = Board::of(&said).unwrap();
        let four = Follows {
            terminal: Some(4),
            pull: None,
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
}
