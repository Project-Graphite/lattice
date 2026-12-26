use super::{Agent, SessionRecord};
use crate::files;
use serde_json::Value;
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

const ABOUT: &str = ".metadata.json";

#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    pub path: PathBuf,
    pub about: Option<String>,
    pub updated_ms: u64,
}

impl Document {
    pub fn name(&self) -> String {
        let stem = self.path.file_stem().unwrap_or_default().to_string_lossy();
        let words = stem.replace('_', " ");
        let mut letters = words.chars();
        letters
            .next()
            .into_iter()
            .flat_map(char::to_uppercase)
            .chain(letters)
            .collect()
    }
}

pub fn of(session: &SessionRecord) -> Vec<Document> {
    let folder = session.transcript.ancestors().nth(3);
    let Some(folder) = folder.filter(|_| session.agent == Agent::Antigravity) else {
        return Vec::new();
    };
    let mut found = files::entries(folder)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let known = entry.metadata().ok().filter(|known| known.is_file())?;
            if name.starts_with('.') || name.ends_with(ABOUT) {
                return None;
            }
            let about = std::fs::read(folder.join(name + ABOUT)).ok();
            let about = about.and_then(|about| serde_json::from_slice::<Value>(&about).ok());
            let about = about.unwrap_or_default();
            let changed = known.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
            (about["userFacing"] != false).then(|| Document {
                path: entry.path(),
                about: about["summary"].as_str().map(str::to_owned),
                updated_ms: changed.as_millis() as u64,
            })
        })
        .collect::<Vec<_>>();
    found.sort_by_key(|document| std::cmp::Reverse(document.updated_ms));
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{Origin, Tally, antigravity};
    use std::prelude::v1::test;
    use std::{env, fs, process};

    #[test]
    fn plans_and_walkthroughs_beside_a_conversation_are_found_with_what_they_are_about() {
        let gemini = env::temp_dir().join(format!("lattice-documents-{}", process::id()));
        let transcript = antigravity::transcript(&gemini, "antigravity", "gate");
        let folder = transcript.ancestors().nth(3).unwrap();
        fs::create_dir_all(transcript.parent().unwrap()).unwrap();
        fs::create_dir_all(folder.join("scratch")).unwrap();
        let session = |agent| SessionRecord {
            id: "gate".to_owned(),
            agent,
            title: "The garden gate".to_owned(),
            cwd: None,
            branch: None,
            model: None,
            updated_ms: 0,
            origin: Origin::App,
            archived: false,
            transcript: transcript.clone(),
            tally: Tally::default(),
        };
        assert!(of(&session(Agent::Antigravity)).is_empty());

        for (name, text) in [
            ("implementation_plan.md", "# Hinges"),
            (
                "implementation_plan.md.metadata.json",
                r#"{"summary": "How the gate gets new hinges", "userFacing": true}"#,
            ),
            ("task.md", "- [ ] Oil"),
            ("task.md.metadata.json", r#"{"userFacing": false}"#),
            ("gate_drawing.jpg", ""),
            (".hidden", ""),
        ] {
            fs::write(folder.join(name), text).unwrap();
        }
        let mut found = of(&session(Agent::Antigravity));
        found.sort_by_key(Document::name);
        let found = found
            .iter()
            .map(|known| (known.name(), known.about.as_deref()));
        assert_eq!(
            found.collect::<Vec<_>>(),
            [
                ("Gate drawing".to_owned(), None),
                (
                    "Implementation plan".to_owned(),
                    Some("How the gate gets new hinges")
                ),
            ]
        );
        assert!(of(&session(Agent::Claude)).is_empty());
        fs::remove_dir_all(gemini).unwrap();
    }
}
