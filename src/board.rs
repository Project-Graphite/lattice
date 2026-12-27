use crate::{files, settings};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::{fs, io};

const LONGEST: usize = 64 << 10;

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
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Board {
    pub title: String,
    pub parts: Vec<Part>,
}

impl Board {
    fn of(said: &Value) -> Result<Self, String> {
        let unread = |problem| format!("This board could not be read: {problem}");
        let parts = match &said["parts"] {
            Value::String(parts) => serde_json::from_str(parts).map_err(unread)?,
            parts => parts.clone(),
        };
        let board = json!({"title": said["title"], "parts": parts});
        if board.to_string().len() > LONGEST {
            return Err("This board is too long. Keep only what helps at a glance".to_owned());
        }
        let board = serde_json::from_value::<Self>(board).map_err(unread)?;
        if board.parts.is_empty() || board.parts.contains(&Part::default()) {
            return Err("Every part needs a text, columns, a timeline or a diagram".to_owned());
        }
        Ok(board)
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
        parts.any(|part| part.text == of.text && part.diagram == of.diagram)
    }

    pub fn diagrams(&self) -> impl Iterator<Item = &String> {
        self.parts.iter().filter_map(|part| part.diagram.as_ref())
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Kept {
    pub board: Board,
    pub changed_ms: u64,
    pub is_closed: bool,
    pub has_news: bool,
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
        Some("show") => {
            let board = Board::of(said)?;
            let is_closed = kept.as_ref().is_some_and(|kept| kept.is_closed);
            kept.filter(|kept| kept.board == board)
                .unwrap_or(Kept {
                    board,
                    changed_ms: now,
                    is_closed,
                    has_news: is_closed,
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
        _ => return Err("The action is show, read or remove".to_owned()),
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
