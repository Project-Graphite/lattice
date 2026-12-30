use super::{
    Alteration, Board, Card, Column, Comment, Kept, LINE, Part, Standing, Went, delete, files,
    place, spots,
};
use crate::agents::Agent;
use crate::seats::{Mood, Scene, Seat};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

const TITLE: &str = "Round table";
const COLUMN: &str = "Work";
const MOST: usize = 12;
const ENDING: &str = ".table";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub id: Option<String>,
    pub agent: Option<Agent>,
    pub title: String,
    pub folder: Option<PathBuf>,
    pub cards: Vec<Card>,
    pub is_told: bool,
    pub left_ms: Option<u64>,
}

pub(super) fn key(session: &str) -> String {
    format!("{session}{ENDING}")
}

pub(super) fn of(data: &Path, session: &str) -> Option<Kept> {
    Kept::of(data, &key(session)).filter(|kept| cards(kept).next().is_some())
}

pub fn all(data: &Path) -> HashMap<String, Kept> {
    let files = files::entries(&data.join("boards"));
    let kept = files.filter_map(|file| {
        let name = file.file_name().into_string().ok()?;
        let session = name.strip_suffix(".json")?.strip_suffix(ENDING)?;
        Some((session.to_owned(), files::json(&file.path())?))
    });
    kept.collect()
}

pub fn keep(data: &Path, session: &str, kept: Option<&Kept>) -> io::Result<()> {
    match kept {
        Some(kept) => kept.keep(data, &key(session)),
        None => delete(&place(data, &key(session))),
    }
}

pub fn cards(kept: &Kept) -> impl Iterator<Item = &Card> {
    kept.board.cards()
}

pub(super) fn recalled(kept: &Kept) -> String {
    let work = cards(kept).map(|card| format!("\"{}\"", card.text));
    format!(
        "Your work on the round table's board: {}. Keep it true with change and table, and remove what no longer matters to the others.",
        work.collect::<Vec<_>>().join(", ")
    )
}

fn is_a_line(words: &str) -> bool {
    !words.trim().is_empty() && words.chars().count() <= LINE && !words.contains(char::is_control)
}

fn checked(board: Board) -> Result<Board, String> {
    let mut texts = HashSet::new();
    for card in board.cards() {
        if ![Some(&card.text), card.note.as_ref()]
            .into_iter()
            .flatten()
            .all(|words| is_a_line(words))
        {
            return Err(format!(
                "Work on the round table is a few words and a note of one line, up to {LINE} characters each"
            ));
        }
        if !texts.insert(&card.text) {
            return Err(format!("Your work says \"{}\" twice", card.text));
        }
    }
    if texts.len() > MOST {
        return Err(format!(
            "You can put up to {MOST} items on the round table. Remove what is done"
        ));
    }
    board.fits()
}

pub fn change(
    said: &Value,
    kept: Option<Kept>,
    now: u64,
) -> Result<(Option<Kept>, String), String> {
    let unchanged = |problem| format!("{problem}. Nothing was changed");
    let old = kept.as_ref().map(|kept| kept.board.clone());
    let mut board = old.unwrap_or_else(|| Board {
        title: TITLE.to_owned(),
        parts: vec![Part {
            columns: vec![Column {
                name: COLUMN.to_owned(),
                cards: Vec::new(),
            }],
            ..Part::default()
        }],
    });
    let told = match said["action"].as_str() {
        Some("change") => {
            for mut change in Alteration::all_in(said)? {
                if change.question.is_some() || change.picture.is_some() {
                    return Err(unchanged(
                        "The round table takes cards only. Draw the rest on your own board"
                            .to_owned(),
                    ));
                }
                let text = change.text.as_ref();
                let is_known =
                    text.is_some_and(|text| board.cards().any(|card| card.text == *text));
                if change.card.is_none() && is_known {
                    change.card.clone_from(&change.text);
                }
                change.to = change.card.is_none().then(|| COLUMN.to_owned());
                change.when = None;
                board.alter(change).map_err(unchanged)?;
            }
            board = checked(board).map_err(unchanged)?;
            "Your work on the round table is up to date"
        }
        Some("remove") => {
            let lists = board.parts.iter_mut().flat_map(|part| &mut part.columns);
            lists.for_each(|column| column.cards.clear());
            "Your work is off the round table"
        }
        _ => {
            return Err(
                "On the round table the action is change, read or remove. change without card adds an item"
                    .to_owned(),
            );
        }
    };
    let next = Kept {
        drawn_again: Default::default(),
        ..Kept::next(kept, board, now)
    };
    let waits = |comment: &Comment| comment.went == Went::Unsent;
    let is_needed = cards(&next).next().is_some() || next.comments.iter().any(waits);
    Ok((is_needed.then_some(next), told.to_owned()))
}

fn told_by_lattice(seat: &Seat) -> Option<Card> {
    let state = match seat.mood {
        Mood::Dozing => return None,
        Mood::Broken | Mood::Staring => Standing::Stuck,
        Mood::Calling | Mood::Sipping => Standing::Waiting,
        Mood::LeaningBack => Standing::Done,
        _ => Standing::Doing,
    };
    let line = |words: &str| Some(spots::short(words, LINE)).filter(|line| !line.is_empty());
    Some(Card {
        when: None,
        text: line(&seat.title)?,
        note: seat.doing.as_deref().and_then(line),
        state: Some(state),
        follows: None,
        opens: None,
    })
}

pub fn rows(
    scene: &Scene,
    work: &HashMap<String, Kept>,
    left: impl IntoIterator<Item = Row>,
) -> Vec<Row> {
    let mut seen = HashSet::new();
    let awake = scene.awake().filter(|seat| {
        let id = seat.id.as_ref();
        id.is_none_or(|id| seen.insert(id.clone()))
    });
    let mut rows = awake
        .filter_map(|seat| {
            let kept = seat.id.as_ref().and_then(|id| work.get(id));
            let own = kept.map(|kept| cards(kept).cloned().collect::<Vec<_>>());
            let own = own.filter(|own| !own.is_empty());
            let is_told = own.is_none();
            Some(Row {
                id: seat.id.clone(),
                agent: seat.agent,
                title: seat.title.clone(),
                folder: seat.folder.clone(),
                cards: match own {
                    Some(own) => own,
                    None => vec![told_by_lattice(seat)?],
                },
                is_told,
                left_ms: None,
            })
        })
        .collect::<Vec<_>>();
    rows.sort_by_key(|row| row.is_told);
    let left = left.into_iter().filter(|row| {
        let id = row.id.as_ref();
        !row.cards.is_empty() && id.is_some_and(|id| !seen.contains(id))
    });
    let mut left = left.collect::<Vec<_>>();
    left.sort_by_key(|row| (std::cmp::Reverse(row.left_ms), row.id.clone()));
    rows.extend(left);
    rows
}

pub fn read(rows: &[Row], session: &str) -> String {
    let told = rows.iter().map(|row| {
        let mut told =
            json!({"agent": row.agent.map(Agent::name), "session": row.title, "work": row.cards});
        if let Some(folder) = &row.folder {
            told["folder"] = json!(folder);
        }
        let marks = [
            ("yours", row.id.as_deref() == Some(session)),
            ("told by Lattice", row.is_told),
            ("has left", row.left_ms.is_some()),
        ];
        for (mark, _) in marks.into_iter().filter(|(_, is_so)| *is_so) {
            told[mark] = json!(true);
        }
        told
    });
    let told = told.collect::<Vec<_>>();
    if told.is_empty() {
        return "Nobody has put work on the round table yet".to_owned();
    }
    json!({"round table": told}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const NAMES: [&str; 4] = ["ada", "ben", "cleo", "dov"];

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn says(data: &Path, work: &mut HashMap<String, Kept>, session: &str, said: &Value) -> String {
        match change(said, work.get(session).cloned(), 7) {
            Ok((next, told)) => {
                keep(data, session, next.as_ref()).unwrap();
                match next {
                    Some(next) => work.insert(session.to_owned(), next),
                    None => work.remove(session),
                };
                told
            }
            Err(problem) => problem,
        }
    }

    fn put(changes: Value) -> Value {
        json!({"action": "change", "table": true, "changes": changes})
    }

    fn texts(kept: &Kept) -> Vec<&str> {
        cards(kept).map(|card| card.text.as_str()).collect()
    }

    fn seat(id: &str, mood: Mood) -> Seat {
        Seat {
            id: Some(id.to_owned()),
            title: format!("Work of {id}"),
            doing: Some("Editing gate.rs".to_owned()),
            mood,
            ..Seat::default()
        }
    }

    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, sides: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (self.0 >> 33) as usize % sides
        }
    }

    #[test]
    fn an_agent_puts_changes_and_removes_its_own_work() {
        let data = folder("table-work");
        let mut work = HashMap::new();
        let mut ada = |said: Value| says(&data, &mut work, "ada", &said);
        let up_to_date = "Your work on the round table is up to date";
        let first = json!([
            {"text": "Hang the gate", "state": "doing", "note": "In the shed", "opens": {"file": "gate.rs"}},
            {"text": "Paint it", "follows": {"pull": 4}, "to": "Elsewhere"},
        ]);
        assert_eq!(ada(put(first)), up_to_date);
        assert_eq!(
            ada(put(
                json!([{"card": "Paint it", "text": "Oil it", "to": "Done"}])
            )),
            up_to_date
        );
        assert_eq!(
            ada(put(json!([{"text": "Oil it", "state": "waiting"}]))),
            up_to_date
        );
        let kept = Kept::of(&data, &key("ada")).unwrap();
        assert_eq!(texts(&kept), ["Hang the gate", "Oil it"]);
        let oil = cards(&kept).nth(1).unwrap();
        assert_eq!((oil.state, &oil.follows), (Some(Standing::Waiting), &None));
        assert!(
            recalled(&kept).starts_with(
                "Your work on the round table's board: \"Hang the gate\", \"Oil it\"."
            )
        );
        for (changes, problem) in [
            (
                json!([{"card": "Mow", "remove": true}]),
                "Nothing on the board says \"Mow\"",
            ),
            (
                json!([{"text": "Mow"}, {"text": "a".repeat(LINE + 1)}]),
                "one line",
            ),
            (json!([{"text": "Mow\nRake"}]), "one line"),
            (
                json!([{"card": "Oil it", "text": "Hang the gate"}]),
                "twice",
            ),
            (json!([{"picture": {"file": "gate.png"}}]), "cards only"),
            (
                json!(
                    (0..MOST)
                        .map(|at| json!({"text": format!("Row {at}")}))
                        .collect::<Vec<_>>()
                ),
                "up to 12",
            ),
        ] {
            let told = ada(put(changes));
            assert!(
                told.contains(problem) && told.ends_with("Nothing was changed"),
                "{told}"
            );
            assert_eq!(Kept::of(&data, &key("ada")).unwrap(), kept);
        }
        assert!(ada(json!({"action": "show", "parts": []})).contains("change without card"));
        ada(put(json!([{"card": "Oil it", "remove": true}])));
        ada(put(json!([{"card": "Hang the gate", "remove": true}])));
        assert!(Kept::of(&data, &key("ada")).is_none());
        ada(put(json!([{"text": "Mow"}])));
        assert_eq!(
            ada(json!({"action": "remove"})),
            "Your work is off the round table"
        );
        assert!(work.is_empty() && all(&data).is_empty());
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn whatever_the_order_agents_write_in_nothing_is_lost() {
        let data = folder("table-orders");
        let steps = |name: &str| {
            [
                put(json!([{"text": format!("{name} first")}, {"text": "The same words"}])),
                put(json!([{"card": "The same words", "state": "done", "note": name}])),
                put(
                    json!([{"card": format!("{name} first"), "remove": true}, {"text": format!("{name} last")}]),
                ),
            ]
        };
        let mut dice = Dice(41);
        for _ in 0..60 {
            let mut work = HashMap::new();
            let mut left = NAMES.map(|name| (name, steps(name).into_iter()));
            while left.iter().any(|(_, steps)| steps.len() > 0) {
                let (name, steps) = &mut left[dice.roll(NAMES.len())];
                if let Some(step) = steps.next() {
                    says(&data, &mut work, name, &step);
                    assert_eq!(all(&data), work);
                }
            }
            assert_eq!(work.len(), NAMES.len());
            for name in NAMES {
                let last = format!("{name} last");
                assert_eq!(texts(&work[name]), ["The same words", last.as_str()]);
                let same = cards(&work[name]).next().unwrap();
                assert_eq!(
                    (same.state, same.note.as_deref()),
                    (Some(Standing::Done), Some(name))
                );
            }
            for name in NAMES {
                says(&data, &mut work, name, &json!({"action": "remove"}));
            }
            assert!(all(&data).is_empty());
        }
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn everybody_at_the_table_is_read_with_whose_work_it_is() {
        let data = folder("table-read");
        let mut work = HashMap::new();
        for name in ["ada", "gone", "far"] {
            says(
                &data,
                &mut work,
                name,
                &put(json!([{"text": format!("{name} digs"), "state": "doing"}])),
            );
        }
        let scene = Scene {
            lounge: vec![
                seat("ben", Mood::Typing),
                seat("ada", Mood::Dozing),
                seat("cleo", Mood::Dozing),
                Seat {
                    id: None,
                    ..seat("guest", Mood::Broken)
                },
            ],
            ..Scene::default()
        };
        let left = Row {
            id: Some("gone".to_owned()),
            title: "Work of gone".to_owned(),
            cards: cards(&work["gone"]).cloned().collect(),
            left_ms: Some(3),
            ..Row::default()
        };
        let again = Row {
            id: Some("ada".to_owned()),
            ..left.clone()
        };
        let rows = rows(&scene, &work, [left, again]);
        let told = serde_json::from_str::<Value>(&read(&rows, "ada")).unwrap();
        let told = told["round table"].as_array().unwrap();
        let of = |at: usize| {
            (
                told[at]["session"].as_str().unwrap(),
                told[at]["work"][0]["text"].as_str().unwrap(),
            )
        };
        assert_eq!(told.len(), 4);
        assert_eq!(of(0), ("Work of ada", "ada digs"));
        assert_eq!(
            (&told[0]["yours"], &told[1]["yours"]),
            (&json!(true), &Value::Null)
        );
        assert_eq!(of(1), ("Work of ben", "Work of ben"));
        assert_eq!(told[1]["told by Lattice"], true);
        assert_eq!(told[1]["work"][0]["note"], "Editing gate.rs");
        assert_eq!(told[1]["work"][0]["state"], "doing");
        assert_eq!(told[2]["work"][0]["state"], "stuck");
        assert_eq!(of(3), ("Work of gone", "gone digs"));
        assert_eq!(told[3]["has left"], true);
        assert!(!told.iter().any(|row| row.to_string().contains("far")));
        assert!(read(&[], "ada").starts_with("Nobody"));
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_comment_not_yet_sent_outlives_the_work_it_is_about() {
        let work = put(json!([{"text": "Mow"}]));
        let (kept, _) = change(&work, None, 7).unwrap();
        let mut kept = kept.unwrap();
        let sections = kept.board.sections();
        let spot = sections[0].spots().remove(0);
        kept.comments.push(Comment {
            at_ms: 4,
            on: crate::board::OnBoard {
                title: TITLE.to_owned(),
                spot,
                is_gone: false,
                answer: None,
                is_at_table: true,
            },
            quote: "Mow".to_owned(),
            words: "Mind the hedge".to_owned(),
            went: Went::Unsent,
        });
        let told = kept.comments[0].on.told();
        assert_eq!(told, "On your work \"Mow\" on the round table's board:");
        let removes = json!({"action": "remove"});
        let (left, _) = change(&removes, Some(kept.clone()), 8).unwrap();
        let left = left.unwrap();
        assert!(left.comments[0].on.is_gone && cards(&left).next().is_none());
        assert!(
            left.comments[0]
                .on
                .told()
                .contains("which is no longer on the round table")
        );
        kept.comments[0].went = Went::Sent;
        assert!(change(&removes, Some(kept), 8).unwrap().0.is_none());
    }

    #[test]
    fn a_damaged_file_does_not_keep_the_others_from_loading() {
        let data = folder("table-damaged");
        let mut work = HashMap::new();
        for name in NAMES {
            says(&data, &mut work, name, &put(json!([{"text": "Dig"}])));
        }
        fs::write(place(&data, &key("ben")), "{\"board\": {").unwrap();
        work.remove("ben");
        assert_eq!(all(&data), work);
        fs::remove_dir_all(data).unwrap();
    }
}
