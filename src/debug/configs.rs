use crate::files;
use crate::scripts::without_comments;
use regex::{Captures, Regex};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{MAIN_SEPARATOR_STR, Path, PathBuf};
use std::sync::LazyLock;

const SYSTEM: &str = if cfg!(windows) { "windows" } else { "linux" };
const LEFT_OUT: [&str; 5] = [
    "preLaunchTask",
    "postDebugTask",
    "envFile",
    "cargo",
    "serverReadyAction",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub name: String,
    pub folder: PathBuf,
    pub raw: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub path: PathBuf,
    pub line: u32,
    pub selected: String,
}

pub fn read(folder: &Path) -> Result<Vec<Choice>, String> {
    let file = folder.join(".vscode").join("launch.json");
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("{}: {error}", file.display())),
    };
    let listed = serde_json::from_str::<Value>(&without_comments(&text))
        .map_err(|error| format!("{}: {error}", file.display()))?;
    Ok(listed["configurations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|raw| {
            let mut raw = raw.clone();
            let own = raw[SYSTEM].as_object().cloned().unwrap_or_default();
            let fields = raw.as_object_mut()?;
            fields.extend(own);
            for system in ["windows", "linux", "osx"] {
                fields.remove(system);
            }
            Some(Choice {
                name: raw["name"].as_str()?.to_owned(),
                folder: folder.to_owned(),
                raw,
            })
        })
        .collect())
}

pub fn left_out(raw: &Value) -> Vec<&'static str> {
    LEFT_OUT
        .into_iter()
        .filter(|field| !raw[field].is_null())
        .collect()
}

fn variable(name: &str, folder: &Path, home: &Path, open: Option<&Place>) -> Option<String> {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let without_a_file = match name {
        "workspaceFolder" | "workspaceRoot" | "fileWorkspaceFolder" | "cwd" => Some(text(folder)),
        "workspaceFolderBasename" => Some(files::name(folder)),
        "userHome" => Some(text(home)),
        "pathSeparator" | "/" => Some(MAIN_SEPARATOR_STR.to_owned()),
        _ => name
            .strip_prefix("env:")
            .map(|name| std::env::var(name).unwrap_or_default()),
    };
    if without_a_file.is_some() {
        return without_a_file;
    }
    let open = open?;
    let path = &open.path;
    let relative = path.strip_prefix(folder).unwrap_or(path);
    let part = |part: Option<&std::ffi::OsStr>| {
        part.map(|part| part.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    Some(match name {
        "file" => text(path),
        "fileBasename" => files::name(path),
        "fileBasenameNoExtension" => part(path.file_stem()),
        "fileExtname" => match path.extension() {
            Some(end) => format!(".{}", end.to_string_lossy()),
            None => String::new(),
        },
        "fileDirname" => text(path.parent()?),
        "fileDirnameBasename" => part(path.parent()?.file_name()),
        "relativeFile" => text(relative),
        "relativeFileDirname" => match text(relative.parent()?) {
            inside if inside.is_empty() => ".".to_owned(),
            inside => inside,
        },
        "lineNumber" => open.line.to_string(),
        "selectedText" => open.selected.clone(),
        _ => return None,
    })
}

pub fn resolve(
    raw: &Value,
    folder: &Path,
    home: &Path,
    open: Option<&Place>,
) -> Result<Value, String> {
    static VARIABLES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\$\{([^}]+)\}").unwrap());
    fn filled(value: &Value, fill: &dyn Fn(&str) -> String) -> Value {
        match value {
            Value::String(text) => fill(text).into(),
            Value::Array(items) => items.iter().map(|item| filled(item, fill)).collect(),
            Value::Object(fields) => fields
                .iter()
                .map(|(name, item)| (name.clone(), filled(item, fill)))
                .collect(),
            other => other.clone(),
        }
    }
    let unknown = RefCell::new(BTreeSet::new());
    let done = filled(raw, &|text| {
        VARIABLES
            .replace_all(text, |found: &Captures| {
                variable(&found[1], folder, home, open).unwrap_or_else(|| {
                    unknown.borrow_mut().insert(found[0].to_owned());
                    String::new()
                })
            })
            .into_owned()
    });
    let unknown = unknown.into_inner();
    if unknown.is_empty() {
        return Ok(done);
    }
    let needs_a_file = open.is_none()
        && unknown.iter().all(|name| {
            ["${file", "${relativeFile", "${lineNumber", "${selectedText"]
                .iter()
                .any(|start| name.starts_with(start))
        });
    let names = unknown.into_iter().collect::<Vec<_>>().join(", ");
    Err(if needs_a_file {
        format!("It uses {names}. Open the file it is about first.")
    } else {
        format!("It uses {names}, which Lattice does not support.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn configurations_are_read_with_comments_and_this_systems_own_part() {
        let folder = std::env::temp_dir().join(format!("lattice-configs-{}", std::process::id()));
        assert_eq!(read(&folder), Ok(Vec::new()));
        fs::create_dir_all(folder.join(".vscode")).unwrap();
        let put = |text: &str| fs::write(folder.join(".vscode").join("launch.json"), text).unwrap();
        put(r#"{
            // two of them
            "configurations": [
                { "name": "App", "type": "gdb", "program": "a",
                  "windows": { "program": "b" }, "linux": { "program": "b" }, "osx": { "program": "c" } },
                { "type": "nameless" },
            ],
            "compounds": [{ "name": "Both" }],
        }"#);
        let found = read(&folder).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].name.as_str(), &found[0].raw),
            (
                "App",
                &json!({ "name": "App", "type": "gdb", "program": "b" })
            )
        );
        put("{ nonsense");
        assert!(read(&folder).unwrap_err().contains("launch.json"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn variables_are_filled_in_and_the_ones_that_cannot_be_are_named() {
        let folder = Path::new("projects").join("app");
        let open = Place {
            path: folder.join("src").join("main.test.py"),
            line: 7,
            selected: "picked".to_owned(),
        };
        let fill = |text: &str, open: Option<&Place>| {
            resolve(&json!({ "args": [text] }), &folder, Path::new("me"), open)
                .map(|done| done["args"][0].as_str().unwrap().to_owned())
        };
        let shown = |path: PathBuf| Ok(path.to_string_lossy().into_owned());
        assert_eq!(
            fill("${workspaceFolder}${/}x", None),
            shown(folder.join("x"))
        );
        assert_eq!(
            fill("${relativeFile}", Some(&open)),
            shown(Path::new("src").join("main.test.py"))
        );
        assert_eq!(
            fill(
                "${fileBasenameNoExtension}|${fileExtname}|${fileDirnameBasename}|${lineNumber}|${selectedText}|${workspaceFolderBasename}",
                Some(&open)
            ),
            Ok("main.test|.py|src|7|picked|app".to_owned())
        );
        assert_eq!(fill("${env:LATTICE_MADE_UP}!", None), Ok("!".to_owned()));
        let problem = fill("${file} ${fileDirname}", None).unwrap_err();
        assert!(problem.contains("${fileDirname}, ${file}. Open the file"));
        let problem = fill("${command:pick} ${input:port}", Some(&open)).unwrap_err();
        assert!(problem.contains("${command:pick}, ${input:port}, which Lattice does not support"));
        assert_eq!(
            left_out(&json!({ "preLaunchTask": "build", "program": "a" })),
            ["preLaunchTask"]
        );
    }
}
