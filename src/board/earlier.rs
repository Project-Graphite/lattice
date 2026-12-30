use super::{Board, Holds, Kept, Kind, Standing, Went, files, settings};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

const MOST: usize = 20;
const HEAVIEST: usize = 512 << 10;
const MUCH: usize = 3;

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Earlier {
    since: Option<Board>,
    versions: Vec<Kept>,
}

pub(super) fn place(data: &Path, session: &str) -> PathBuf {
    data.join("boards").join(format!("{session}.earlier.json"))
}

impl Earlier {
    pub fn versions(data: &Path, session: &str) -> Vec<Kept> {
        let known = files::json::<Self>(&place(data, session));
        known.unwrap_or_default().versions
    }

    pub(super) fn note(
        data: &Path,
        session: &str,
        stood: &Kept,
        next: Option<&Board>,
    ) -> io::Result<()> {
        let path = place(data, session);
        let mut known = files::json::<Self>(&path).unwrap_or_default();
        let is_first = known.since.is_none();
        let since = known.since.get_or_insert_with(|| stood.board.clone());
        if next.is_none_or(|next| next.is_far_from(since)) {
            known.keep(stood, next);
        } else if !is_first {
            return Ok(());
        }
        fs::create_dir_all(data.join("boards"))?;
        settings::save(&path, &known)
    }

    fn keep(&mut self, stood: &Kept, next: Option<&Board>) {
        let mut board = stood.board.clone();
        for card in board.cards_mut() {
            card.follows = None;
        }
        let answers = stood.comments.iter().filter(|comment| {
            comment.on.answer.is_some() && !comment.on.is_gone && comment.went != Went::Unsent
        });
        let mut answers = answers.cloned().collect::<Vec<_>>();
        if let Some(same) = self.versions.pop_if(|last| last.board == board)
            && answers.is_empty()
        {
            answers = same.comments;
        }
        self.versions.push(Kept {
            board,
            changed_ms: stood.changed_ms,
            is_closed: false,
            has_news: false,
            folds: Vec::new(),
            opened: Vec::new(),
            comments: answers,
            drawn_again: Default::default(),
        });
        self.since = next.cloned();
        while self.versions.len() > MOST || self.versions.len() > 1 && self.weight() > HEAVIEST {
            self.versions.remove(0);
        }
    }

    fn weight(&self) -> usize {
        serde_json::to_vec_pretty(self).map_or(0, |written| written.len())
    }
}

impl Board {
    fn pieces(&self) -> Vec<(Kind, &str, &str, Option<Standing>)> {
        let sections = self.sections();
        let pieces = sections.iter().flat_map(|section| {
            let column = match section.holds {
                Holds::Column(column) => column.name.as_str(),
                _ => "",
            };
            let older = match section.holds {
                Holds::Picture(picture) => picture.before.as_deref(),
                _ => None,
            };
            let lines = section.lines().into_iter().chain(older).enumerate();
            lines.map(move |(row, line)| {
                let card = section.cards().get(row);
                let state = card.and_then(|card| card.state);
                (section.spot.kind, column, line, state)
            })
        });
        pieces.collect()
    }

    fn is_far_from(&self, old: &Self) -> bool {
        let is_renamed = self.title != old.title;
        let (old, new) = (old.pieces(), self.pieces());
        let most = old.len().max(new.len());
        let mut left = HashMap::<_, usize>::new();
        for piece in new {
            *left.entry(piece).or_default() += 1;
        }
        let stayed = old.iter().filter(|piece| {
            let left = left.get_mut(piece).filter(|left| **left > 0);
            left.map(|left| *left -= 1).is_some()
        });
        let changed = most - stayed.count();
        most > 0
            && (changed == most
                || changed >= MUCH && changed * 3 >= most
                || is_renamed && changed * 2 >= most)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{Comment, OnBoard, answer, forget};
    use serde_json::{Value, json};
    use std::prelude::v1::test;

    fn folder(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()))
    }

    fn shown(title: &str, cards: &[(&str, &str)]) -> Value {
        let cards = cards
            .iter()
            .map(|(text, state)| json!({"text": text, "state": state}));
        let cards = cards.collect::<Vec<_>>();
        json!({"action": "show", "title": title, "parts": [
            {"columns": [{"name": "To pick", "cards": cards}]},
            {"progress": [{"text": "Baskets", "done": 1, "of": 9}]},
        ]})
    }

    fn row(states: &[bool]) -> Vec<(&'static str, &'static str)> {
        let names = ["Plums", "Pears", "Figs", "Nuts", "Quinces", "Medlars"];
        let states = states.iter().map(|done| match done {
            true => "done",
            false => "waiting",
        });
        names.into_iter().zip(states).collect()
    }

    fn titles(data: &Path) -> Vec<String> {
        let versions = Earlier::versions(data, "gate").into_iter();
        versions.map(|version| version.board.title).collect()
    }

    #[test]
    fn small_changes_make_one_version_and_another_board_makes_its_own() {
        let data = folder("earlier-small");
        let says = |said: Value, now| answer(&said, &data, "gate", now).unwrap();
        says(shown("One", &row(&[false; 6])), 1);
        assert!(titles(&data).is_empty());
        for (now, done) in [(2, 1), (3, 2)] {
            let states = [0, 1, 2, 3, 4, 5].map(|at| at < done);
            says(shown("One", &row(&states)), now);
            let bars = json!([{"card": "Baskets", "done": now}]);
            says(json!({"action": "change", "changes": bars}), now);
            assert!(titles(&data).is_empty());
        }
        let stood = Kept::of(&data, "gate").unwrap().board;
        says(
            shown("Two", &row(&[true, true, true, false, false, false])),
            4,
        );
        let versions = Earlier::versions(&data, "gate");
        assert_eq!(versions.len(), 1);
        assert_eq!((&versions[0].board, versions[0].changed_ms), (&stood, 3));

        says(shown("Two", &row(&[true, true, true, false])), 5);
        assert_eq!(titles(&data), ["One"]);
        let other = |title: &str| {
            let text = format!("{title} fences are left");
            json!({"action": "show", "title": title, "parts": [{"text": text}]})
        };
        says(other("Three"), 6);
        assert_eq!(titles(&data), ["One", "Two"]);
        says(other("Three"), 7);
        assert_eq!(titles(&data), ["One", "Two"]);
        says(json!({"action": "remove"}), 8);
        assert_eq!(titles(&data), ["One", "Two", "Three"]);
        assert_eq!(Kept::of(&data, "gate"), None);
        says(other("Four"), 9);
        says(other("Five"), 10);
        assert_eq!(titles(&data), ["One", "Two", "Three", "Four"]);
        forget(&data, "gate").unwrap();
        assert!(titles(&data).is_empty());
        assert_eq!(fs::read_dir(data.join("boards")).unwrap().count(), 0);
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_new_title_makes_another_board_only_with_half_of_it_new() {
        let data = folder("earlier-renamed");
        let draws = |title: &str, files: &[&str]| {
            let parts = files.iter().map(|file| json!({"picture": {"file": file}}));
            let parts = parts.collect::<Vec<_>>();
            let said = json!({"action": "show", "title": title, "parts": parts});
            answer(&said, &data, "gate", 7).unwrap();
            titles(&data)
        };
        assert!(draws("House", &["old.png", "new.png", "tall.png"]).is_empty());
        assert!(draws("House", &["old.png", "roof.png", "door.png"]).is_empty());
        assert!(draws("Home", &["old.png", "new.png", "door.png"]).is_empty());
        assert_eq!(
            draws("Garden", &["old.png", "hedge.png", "gate.png"]),
            ["Home"]
        );
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn new_older_pictures_beside_the_same_new_ones_make_a_version() {
        let data = folder("earlier-pairs");
        let draws = |before: &str| {
            let pairs = ["roof", "door", "hedge"].map(|name| {
                json!({"picture": {"file": format!("{name}.png"), "before": format!("{before}/{name}.png")}})
            });
            let said = json!({"action": "show", "title": before, "parts": pairs});
            answer(&said, &data, "gate", 7).unwrap();
            titles(&data)
        };
        assert!(draws("May").is_empty());
        assert_eq!(draws("June"), ["May"]);
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn versions_stay_within_their_number_and_their_size_and_the_oldest_go_first() {
        for (name, words, most) in [("number", 2, MOST), ("size", 6_000, 8)] {
            let data = folder(&format!("earlier-{name}"));
            for at in 0..30 {
                let text = format!("fence{at} ").repeat(words);
                let said =
                    json!({"action": "show", "title": at.to_string(), "parts": [{"text": text}]});
                answer(&said, &data, "gate", at).unwrap();
                let versions = Earlier::versions(&data, "gate");
                let size = fs::metadata(place(&data, "gate")).map_or(0, |file| file.len());
                assert!(versions.len() <= MOST && size <= HEAVIEST as u64);
                let newest = versions.iter().rev().map(|one| one.changed_ms);
                assert!(newest.eq((0..at).rev().take(versions.len())));
            }
            let kept = titles(&data).len();
            assert!(kept >= most && kept <= MOST, "{kept}");
            fs::remove_dir_all(data).unwrap();
        }
    }

    #[test]
    fn a_version_follows_nothing_and_holds_only_the_answers_that_were_sent() {
        let data = folder("earlier-answers");
        let asks = |text: &str| json!({"question": {"text": text, "choices": [{"text": "Yes"}, {"text": "No"}]}});
        let said = json!({"action": "show", "title": "Harvest", "parts": [
            asks("Pick?"), asks("Sort?"),
            {"timeline": [{"text": "Pears", "state": "doing", "follows": {"task": "b7"}}]},
        ]});
        answer(&said, &data, "gate", 1).unwrap();
        let mut kept = Kept::of(&data, "gate").unwrap();
        let sections = kept.board.sections();
        let given = [(0, Went::Sent), (1, Went::Unsent)].map(|(at, went)| Comment {
            at_ms: at as u64,
            on: OnBoard {
                title: "Harvest".to_owned(),
                spot: sections[at].spot.clone(),
                is_gone: false,
                answer: Some("Yes".to_owned()),
                is_at_table: false,
            },
            quote: String::new(),
            words: "Yes".to_owned(),
            went,
        });
        kept.comments = given.to_vec();
        kept.is_closed = true;
        kept.keep(&data, "gate").unwrap();
        answer(&json!({"action": "remove"}), &data, "gate", 2).unwrap();
        let versions = Earlier::versions(&data, "gate");
        assert_eq!(versions[0].comments, given[..1]);
        assert!(!versions[0].is_closed && versions[0].board.followed().is_empty());
        let pears = &versions[0].board.parts[2].timeline[0];
        assert_eq!(pears.state, Some(Standing::Doing));

        answer(&said, &data, "gate", 3).unwrap();
        answer(&json!({"action": "remove"}), &data, "gate", 4).unwrap();
        let versions = Earlier::versions(&data, "gate");
        assert_eq!((versions.len(), versions[0].changed_ms), (1, 3));
        assert_eq!(versions[0].comments, given[..1]);
        fs::remove_dir_all(data).unwrap();
    }
}
