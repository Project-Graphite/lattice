use crate::files;
use crate::lsp::text;
use crate::panes::Tree;
use crate::scripts::without_comments;
use crate::settings::{SavedPane, SavedTab};
use crate::system;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const RECENT: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const LISTED: usize = 12;
const EDITORS: &str = "memento/workbench.parts.editor";

#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    pub folders: Vec<PathBuf>,
    pub panes: Tree<SavedPane>,
    pub changed: SystemTime,
}

impl Window {
    pub fn name(&self) -> String {
        self.folders
            .iter()
            .map(|folder| files::name(folder))
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn holds(&self) -> String {
        let tabs = self
            .panes
            .leaves()
            .into_iter()
            .flat_map(|pane| &pane.tabs)
            .collect::<Vec<_>>();
        let sessions = tabs
            .iter()
            .filter(|tab| matches!(tab, SavedTab::Session { .. }))
            .count();
        [(sessions, "session"), (tabs.len() - sessions, "file")]
            .into_iter()
            .filter(|(count, _)| *count > 0)
            .map(|(count, name)| format!("{count} {name}{}", if count == 1 { "" } else { "s" }))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

pub fn windows(home: &Path) -> Vec<Window> {
    let store = system::editor(home).join("workspaceStorage");
    let mut known = fs::read_dir(store)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let changed = fs::metadata(entry.path().join("state.vscdb"))
                .and_then(|metadata| metadata.modified())
                .ok()?;
            (changed.elapsed().unwrap_or_default() < RECENT).then(|| (changed, entry.path()))
        })
        .collect::<Vec<_>>();
    known.sort_by_key(|(changed, _)| std::cmp::Reverse(*changed));
    let mut found = Vec::<Window>::new();
    for (changed, folder) in known {
        if let Some((folders, panes)) = window(&folder)
            && !found.iter().any(|window| window.folders == folders)
        {
            found.push(Window {
                folders,
                panes,
                changed,
            });
        }
        if found.len() == LISTED {
            break;
        }
    }
    found
}

fn window(storage: &Path) -> Option<(Vec<PathBuf>, Tree<SavedPane>)> {
    let place = fs::read_to_string(storage.join("workspace.json")).ok()?;
    let folders = folders(&serde_json::from_str(&place).ok()?)?;
    let connection = Connection::open_with_flags(
        storage.join("state.vscdb"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .ok()?;
    let editors = connection
        .query_row(
            "SELECT value FROM ItemTable WHERE key = ?1",
            [EDITORS],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .ok()??;
    let grid = &serde_json::from_str::<Value>(&editors).ok()?["editorpart.state"]["serializedGrid"];
    Some((folders, panes(&grid["root"], grid["orientation"] == 1)?))
}

fn folders(place: &Value) -> Option<Vec<PathBuf>> {
    let folders = if let Some(folder) = place["folder"].as_str() {
        vec![text::path(folder)?]
    } else {
        let file = text::path(place["workspace"].as_str()?)?;
        let listed = fs::read_to_string(&file).ok()?;
        serde_json::from_str::<Value>(&without_comments(&listed)).ok()?["folders"]
            .as_array()?
            .iter()
            .filter_map(|folder| {
                let path = folder["path"]
                    .as_str()?
                    .replace('/', std::path::MAIN_SEPARATOR_STR);
                file.parent()?.join(path).canonicalize().ok()
            })
            .map(|folder| PathBuf::from(folder.to_string_lossy().trim_start_matches(r"\\?\")))
            .collect()
    };
    (!folders.is_empty() && folders.iter().all(|folder| folder.is_dir())).then_some(folders)
}

fn panes(node: &Value, across: bool) -> Option<Tree<SavedPane>> {
    if node["type"] == "leaf" {
        return pane(&node["data"]).map(Tree::Pane);
    }
    let parts = node["data"]
        .as_array()?
        .iter()
        .filter_map(|part| {
            let size = part["size"].as_f64().unwrap_or(1.).max(1.) as f32;
            Some((size, panes(part, !across)?))
        })
        .collect();
    Tree::joined(across, parts)
}

fn pane(group: &Value) -> Option<SavedPane> {
    let mut pane = SavedPane::default();
    for (at, editor) in group["editors"].as_array()?.iter().enumerate() {
        if let Some(tab) = tab(editor) {
            pane.tabs.push(tab);
            if group["mru"][0] == at {
                pane.active = pane.tabs.len() - 1;
            }
        }
    }
    (!pane.tabs.is_empty()).then_some(pane)
}

fn tab(editor: &Value) -> Option<SavedTab> {
    let value = serde_json::from_str::<Value>(editor["value"].as_str()?).ok()?;
    if editor["id"] == "workbench.editors.files.fileEditorInput" {
        let path = text::path(value["resourceJSON"]["external"].as_str()?)?;
        return path.is_file().then_some(SavedTab::File { path });
    }
    if !value["viewType"].as_str()?.ends_with("claudeVSCodePanel") {
        return None;
    }
    let state = serde_json::from_str::<Value>(value["state"].as_str()?).ok()?;
    Some(SavedTab::Session {
        id: state["sessionID"].as_str()?.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_window_keeps_its_groups_sessions_and_files_side_by_side() {
        let home = std::env::temp_dir().join(format!("lattice-vscode-{}", std::process::id()));
        let storage = system::editor(&home).join("workspaceStorage").join("abc");
        let project = home.join("my project");
        fs::create_dir_all(&storage).unwrap();
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("a.rs"), "").unwrap();
        fs::write(
            storage.join("workspace.json"),
            json!({ "folder": text::uri(&project) }).to_string(),
        )
        .unwrap();
        let session = |id: &str| {
            let state = json!({ "sessionID": id }).to_string();
            let value =
                json!({ "viewType": "mainThreadWebview-claudeVSCodePanel", "state": state });
            json!({ "id": "workbench.editors.webviewInput", "value": value.to_string() })
        };
        let file = |name: &str| {
            let value = json!({ "resourceJSON": { "external": text::uri(&project.join(name)) } });
            json!({ "id": "workbench.editors.files.fileEditorInput", "value": value.to_string() })
        };
        let leaf = |size: u32, editors: Value| json!({ "type": "leaf", "size": size, "data": { "editors": editors, "mru": [1, 0] } });
        let editors = json!({ "editorpart.state": { "serializedGrid": {
            "orientation": 1,
            "root": { "type": "branch", "data": [
                leaf(300, json!([session("one"), session("two")])),
                leaf(100, json!([file("a.rs"), file("gone.rs")])),
                leaf(100, json!([file("gone.rs")])),
            ] },
        } } });
        let connection = Connection::open(storage.join("state.vscdb")).unwrap();
        connection
            .execute_batch("CREATE TABLE ItemTable (key TEXT, value BLOB)")
            .unwrap();
        connection
            .execute(
                "INSERT INTO ItemTable VALUES (?1, ?2)",
                [EDITORS, &editors.to_string()],
            )
            .unwrap();
        drop(connection);
        let found = windows(&home);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].folders, std::slice::from_ref(&project));
        assert_eq!(found[0].name(), "my project");
        assert_eq!(found[0].holds(), "2 sessions, 1 file");
        let Tree::Split { across, parts } = &found[0].panes else {
            panic!("the groups are gone");
        };
        assert!(across);
        assert_eq!(
            parts.iter().map(|(size, _)| *size).collect::<Vec<_>>(),
            [0.75, 0.25]
        );
        assert_eq!(found[0].panes.leaves()[0].active, 1);
        assert_eq!(
            found[0].panes.leaves()[1].tabs,
            [SavedTab::File {
                path: project.join("a.rs")
            }]
        );
        fs::remove_dir_all(home).unwrap();
    }
}
