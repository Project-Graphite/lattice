use crate::system;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde::Deserialize;
use serde_json::Value;
use std::path::Path;

const EXTENSION: &str = "Anthropic.claude-code";
const GROUPS: &str = "sessionGroups:";

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub name: String,
    #[serde(default)]
    pub session_ids: Vec<String>,
}

pub fn read(home: &Path) -> Result<Vec<Found>, String> {
    let store = system::editor(home).join("globalStorage/state.vscdb");
    if !store.is_file() {
        return Ok(Vec::new());
    }
    let kept = Connection::open_with_flags(store, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .and_then(|connection| {
            connection
                .query_row(
                    "SELECT CAST(value AS TEXT) FROM ItemTable WHERE key = ?1",
                    [EXTENSION],
                    |row| row.get::<_, String>(0),
                )
                .optional()
        })
        .map_err(|error| format!("VS Code's session groups could not be read: {error}"))?;
    Ok(kept.as_deref().map(groups).unwrap_or_default())
}

fn groups(kept: &str) -> Vec<Found> {
    let Ok(Value::Object(kept)) = serde_json::from_str(kept) else {
        return Vec::new();
    };
    kept.into_iter()
        .filter(|(key, _)| key.starts_with(GROUPS))
        .filter_map(|(_, groups)| serde_json::from_value::<Vec<Found>>(groups).ok())
        .flatten()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn session_groups_are_read_from_every_folder() {
        let home = std::env::temp_dir().join(format!("lattice-code-groups-{}", std::process::id()));
        assert_eq!(read(&home), Ok(Vec::new()));
        let store = system::editor(&home).join("globalStorage");
        fs::create_dir_all(&store).unwrap();
        let connection = Connection::open(store.join("state.vscdb")).unwrap();
        connection
            .execute_batch("CREATE TABLE ItemTable (key TEXT, value BLOB)")
            .unwrap();
        assert_eq!(read(&home), Ok(Vec::new()));
        let kept = r#"{"other":[1],
            "sessionGroups:c:\\one":[{"id":"1","name":"Login","collapsed":true,"sessionIds":["a","b"]}],
            "sessionGroups:/two":[{"id":"2","name":"Empty"}]}"#;
        connection
            .execute("INSERT INTO ItemTable VALUES (?1, ?2)", [EXTENSION, kept])
            .unwrap();
        let found = |name: &str, ids: &[&str]| Found {
            name: name.to_owned(),
            session_ids: ids.iter().map(|id| (*id).to_owned()).collect(),
        };
        let mut read = read(&home).unwrap();
        read.sort_by(|a, b| b.name.cmp(&a.name));
        assert_eq!(read, [found("Login", &["a", "b"]), found("Empty", &[])]);
        drop(connection);
        fs::remove_dir_all(home).unwrap();
    }
}
