use crate::scripts::without_comments;
use crate::strata::date_in;
use crate::system;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

const SHARED: &str = "code-snippets";

#[derive(Clone, Debug, PartialEq)]
pub struct Snippet {
    pub prefixes: Vec<String>,
    pub body: String,
    pub about: String,
}

pub fn known_as(language: &'static str, path: &Path) -> &'static str {
    match language {
        "bash" => "shellscript",
        "make" => "makefile",
        "tsx" => "typescriptreact",
        "javascript" if path.extension().is_some_and(|end| end == "jsx") => "javascriptreact",
        "text" => "plaintext",
        _ => language,
    }
}

pub fn own_file(data: &Path, language: &str) -> PathBuf {
    data.join("snippets").join(format!("{language}.json"))
}

pub fn example() -> &'static str {
    r#"{
  // Type the prefix in a file of this kind and choose the snippet from the list.
  // $1 is where the cursor goes first, and ${1:name} fills in a word to replace.
  "Note to self": {
    "prefix": "note",
    "body": ["NOTE $CURRENT_YEAR-$CURRENT_MONTH-$CURRENT_DATE: ${1:what to remember}"],
    "description": "A dated note"
  }
}
"#
}

pub fn load(data: &Path, home: &Path, folders: &[PathBuf], language: &str) -> Vec<Snippet> {
    let editor = system::editor(home).join("snippets");
    [data.join("snippets"), editor]
        .into_iter()
        .flat_map(|folder| {
            std::iter::once(folder.join(format!("{language}.json"))).chain(shared(&folder))
        })
        .chain(
            folders
                .iter()
                .flat_map(|folder| shared(&folder.join(".vscode"))),
        )
        .filter_map(|file| fs::read_to_string(file).ok())
        .flat_map(|text| parse(&text, language))
        .collect()
}

fn shared(folder: &Path) -> Vec<PathBuf> {
    let mut files = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|end| end == SHARED))
        .collect::<Vec<_>>();
    files.sort();
    files
}

fn parse(text: &str, language: &str) -> Vec<Snippet> {
    let lines = |value: &Value| match value {
        Value::String(text) => vec![text.clone()],
        Value::Array(lines) => lines
            .iter()
            .filter_map(|line| line.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    };
    serde_json::from_str::<Value>(&without_comments(text))
        .ok()
        .as_ref()
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(_, snippet)| {
            snippet["scope"]
                .as_str()
                .filter(|scope| !scope.trim().is_empty())
                .is_none_or(|scope| scope.split(',').any(|named| named.trim() == language))
        })
        .map(|(name, snippet)| Snippet {
            prefixes: lines(&snippet["prefix"]),
            body: lines(&snippet["body"]).join("\n"),
            about: lines(&snippet["description"])
                .first()
                .unwrap_or(name)
                .clone(),
        })
        .filter(|snippet| !snippet.prefixes.is_empty() && !snippet.body.is_empty())
        .collect()
}

pub fn filled(body: &str, path: &Path, indent: &str, unit: &str) -> String {
    let named = |part: Option<&std::ffi::OsStr>| {
        part.map(|part| part.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let today = date_in(0);
    let date = |at: usize| today.split('-').nth(at).unwrap_or_default().to_owned();
    let known = [
        ("TM_FILENAME_BASE", named(path.file_stem())),
        ("TM_FILENAME", named(path.file_name())),
        (
            "TM_DIRECTORY",
            path.parent()
                .map(|parent| parent.display().to_string())
                .unwrap_or_default(),
        ),
        ("TM_FILEPATH", path.display().to_string()),
        ("CURRENT_YEAR", date(0)),
        ("CURRENT_MONTH", date(1)),
        ("CURRENT_DATE", date(2)),
    ];
    known
        .into_iter()
        .fold(body.to_owned(), |body, (name, value)| {
            let value = value.replace('\\', r"\\").replace('$', r"\$");
            body.replace(&format!("${{{name}}}"), &value)
                .replace(&format!("${name}"), &value)
        })
        .replace('\t', unit)
        .replace('\n', &format!("\n{indent}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippets_come_from_lattice_vs_code_and_the_project_for_the_right_language() {
        let root = std::env::temp_dir().join(format!("lattice-snippets-{}", std::process::id()));
        let (data, home, project) = (root.join("data"), root.join("home"), root.join("project"));
        for (path, text) in [
            (
                own_file(&data, "rust"),
                r#"{"One":{"prefix":"one","body":"1"}}"#,
            ),
            (
                system::editor(&home).join("snippets").join("rust.json"),
                r#"{/* mine */ "Two":{"prefix":["two","deux"],"body":["a","\tb",],"description":"Second"},}"#,
            ),
            (
                project.join(".vscode").join("team.code-snippets"),
                r#"{"Three":{"scope":"go, rust","prefix":"three","body":"3"},
                    "Four":{"scope":"go","prefix":"four","body":"4"},
                    "Broken":{"body":"5"}}"#,
            ),
        ] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let found = load(&data, &home, std::slice::from_ref(&project), "rust");
        let about = found.iter().map(|one| one.about.as_str());
        assert_eq!(about.collect::<Vec<_>>(), ["One", "Second", "Three"]);
        assert_eq!(found[1].prefixes, ["two", "deux"]);
        assert_eq!(found[1].body, "a\n\tb");
        assert_eq!(load(&data, &home, &[project], "go").len(), 2);
        assert_eq!(parse(example(), "rust").len(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_body_takes_the_file_name_and_the_indent_of_its_line() {
        let path = Path::new("C:/made-up/tree.rs");
        assert_eq!(
            filled(
                "mod $TM_FILENAME_BASE {\n\t$1\n} // ${TM_FILENAME}",
                path,
                "  ",
                "    "
            ),
            "mod tree {\n      $1\n  } // tree.rs"
        );
        assert!(filled("$CURRENT_YEAR", path, "", "").starts_with("20"));
    }
}
