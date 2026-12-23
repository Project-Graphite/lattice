use crate::agents::launch::{on_path, powershell_quoted};
use crate::finder;
use crate::system::{SHELL_RUN, quoted};
use crate::terminal::Launch;
use crate::wsl;
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{MAIN_SEPARATOR_STR, Path, PathBuf};
use std::sync::LazyLock;

const DEEPEST: usize = 3;
const SOURCES: usize = 40;

#[derive(Clone, Debug, PartialEq)]
enum How {
    Command,
    Shell,
    Program(String, Vec<String>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Script {
    pub name: String,
    pub line: String,
    pub does: String,
    pub folder: PathBuf,
    how: How,
    env: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub place: String,
    pub scripts: Vec<Script>,
}

impl Script {
    fn command(name: &str, line: String, does: &str, folder: &Path) -> Self {
        Self {
            name: name.to_owned(),
            line,
            does: does.to_owned(),
            folder: folder.to_owned(),
            how: How::Command,
            env: Vec::new(),
        }
    }

    pub fn key(&self) -> String {
        format!("{}\n{}", self.folder.display(), self.line)
    }

    pub fn is_test(&self) -> bool {
        static TEST: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)(^|[^a-z])(tests?|specs?|e2e)([^a-z]|$)").unwrap());
        TEST.is_match(&self.name)
    }

    fn launch_in_wsl(&self, distro: &str, inside: &str) -> Launch {
        let mut args = wsl::args(distro, inside);
        args.extend(["--exec", "env"].map(str::to_owned));
        args.extend(
            self.env
                .iter()
                .map(|(name, value)| format!("{name}={value}")),
        );
        args.extend(["bash", "-lic"].map(str::to_owned));
        match &self.how {
            How::Command | How::Shell => args.push(self.line.clone()),
            How::Program(program, given) => {
                args.extend([r#"exec "$@""#, "bash", program].map(str::to_owned));
                args.extend(given.iter().cloned());
            }
        }
        Launch {
            program: "wsl.exe".to_owned(),
            args,
            cwd: None,
            env: HashMap::new(),
            image_paste: b"",
        }
    }

    pub fn launch(&self, shell: &Launch) -> Launch {
        if let Some((distro, inside)) = wsl::split(&self.folder) {
            return self.launch_in_wsl(&distro, &inside);
        }
        let (program, args) = match &self.how {
            How::Command => {
                let [program, given @ ..] = SHELL_RUN;
                let given = given.iter().map(|&word| word.to_owned());
                (
                    program.to_owned(),
                    given.chain([self.line.clone()]).collect(),
                )
            }
            How::Shell => {
                let name = Path::new(&shell.program).file_stem().unwrap_or_default();
                let run = match name.to_string_lossy().to_lowercase().as_str() {
                    "cmd" => "/c",
                    "pwsh" | "powershell" => "-Command",
                    _ => "-c",
                };
                let mut args = shell.args.clone();
                args.extend([run.to_owned(), self.line.clone()]);
                (shell.program.clone(), args)
            }
            How::Program(program, args) => (
                on_path(program).map_or_else(
                    || program.clone(),
                    |found| found.to_string_lossy().into_owned(),
                ),
                args.clone(),
            ),
        };
        Launch {
            program,
            args,
            cwd: Some(self.folder.clone()),
            env: self.env.iter().cloned().collect::<HashMap<_, _>>(),
            image_paste: b"",
        }
    }
}

struct Project<'a> {
    root: &'a Path,
    files: Vec<String>,
}

impl Project<'_> {
    fn holds(&self, path: &str) -> bool {
        self.files
            .binary_search_by(|known| known.as_str().cmp(path))
            .is_ok()
    }

    fn above(&self, folder: &str, names: &[&str]) -> Option<usize> {
        let mut folder = folder;
        loop {
            let found = names
                .iter()
                .position(|name| self.holds(&join(folder, name)));
            if found.is_some() || folder.is_empty() {
                return found;
            }
            folder = folder.rsplit_once('/').map_or("", |(above, _)| above);
        }
    }
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

pub fn find(root: &Path) -> Vec<Source> {
    let project = Project {
        root,
        files: finder::files(root),
    };
    let mut places = project
        .files
        .iter()
        .filter(|path| path.matches('/').count() <= DEEPEST)
        .collect::<Vec<_>>();
    places.sort_by_key(|path| path.matches('/').count());
    let mut sources = Vec::<Source>::new();
    let mut crates = Vec::<String>::new();
    for path in places {
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        let within = root.join(folder);
        let read = || fs::read_to_string(root.join(path)).ok();
        let found = match name {
            "package.json" => read().and_then(|text| package(&text, folder, &within, &project)),
            "deno.json" | "deno.jsonc" => read().and_then(|text| deno(&text, &within)),
            "composer.json" => read().and_then(|text| composer(&text, &within)),
            "Cargo.toml" if !crates.iter().any(|known| inside(folder, known)) => {
                crates.push(folder.to_owned());
                let binary = project.holds(&join(folder, "src/main.rs"));
                Some(cargo(binary, &within))
            }
            "go.mod" => Some(fixed(
                "go",
                &["build ./...", "test ./...", "vet ./..."],
                &within,
            )),
            "Makefile" | "makefile" | "GNUmakefile" => read().map(|text| make(&text, &within)),
            "justfile" | "Justfile" | ".justfile" => read().map(|text| just(&text, &within)),
            "tasks.json" if folder == ".vscode" || folder.ends_with("/.vscode") => {
                read().and_then(|text| tasks(&text, within.parent()?))
            }
            "pytest.ini" => Some(fixed("pytest", &[""], &within)),
            "pyproject.toml" => read()
                .filter(|text| text.contains("pytest"))
                .map(|_| fixed("pytest", &[""], &within)),
            _ if name.ends_with(".sln") || name.ends_with(".slnx") => {
                Some(fixed("dotnet", &["build", "test"], &within))
            }
            _ if name.ends_with(".ps1") && (folder.is_empty() || folder == "scripts") => {
                let script = powershell(name, folder, project.root);
                match sources.iter_mut().find(|source| source.place == SCRIPTS) {
                    Some(source) => source.scripts.push(script),
                    None => sources.push(Source {
                        place: SCRIPTS.to_owned(),
                        scripts: vec![script],
                    }),
                }
                None
            }
            _ => None,
        };
        if let Some(scripts) = found.filter(|scripts| !scripts.is_empty()) {
            sources.push(Source {
                place: path.clone(),
                scripts,
            });
        }
        if sources.len() >= SOURCES {
            break;
        }
    }
    sources
}

const SCRIPTS: &str = "PowerShell scripts";

fn inside(folder: &str, known: &str) -> bool {
    known.is_empty() || folder == known || folder.starts_with(&format!("{known}/"))
}

fn plain(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "_-:./@+".contains(c))
}

fn fixed(program: &str, all: &[&str], folder: &Path) -> Vec<Script> {
    if on_path(program).is_none() {
        return Vec::new();
    }
    all.iter()
        .map(|args| {
            let line = format!("{program} {args}").trim().to_owned();
            Script::command(&line, line.clone(), "", folder)
        })
        .collect()
}

fn cargo(binary: bool, folder: &Path) -> Vec<Script> {
    let mut all = vec!["build", "test", "check", "clippy", "fmt"];
    if binary {
        all.insert(0, "run");
    }
    fixed("cargo", &all, folder)
}

fn described(scripts: &Value, runner: &str, folder: &Path) -> Vec<Script> {
    let text = |value: &Value| match value {
        Value::String(text) => text.clone(),
        Value::Array(lines) => lines
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" && "),
        Value::Object(task) => task
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        _ => String::new(),
    };
    scripts
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, _)| plain(name))
        .map(|(name, does)| Script::command(name, format!("{runner} {name}"), &text(does), folder))
        .collect()
}

fn package(text: &str, place: &str, folder: &Path, project: &Project) -> Option<Vec<Script>> {
    const LOCKS: [(&str, &str); 6] = [
        ("pnpm-lock.yaml", "pnpm run"),
        ("yarn.lock", "yarn run"),
        ("bun.lock", "bun run"),
        ("bun.lockb", "bun run"),
        ("package-lock.json", "npm run"),
        ("npm-shrinkwrap.json", "npm run"),
    ];
    let manifest = serde_json::from_str::<Value>(text).ok()?;
    let named = manifest["packageManager"]
        .as_str()
        .and_then(|named| named.split('@').next())
        .filter(|named| ["npm", "pnpm", "yarn", "bun"].contains(named))
        .map(|named| format!("{named} run"));
    let runner = named.unwrap_or_else(|| {
        project
            .above(place, &LOCKS.map(|(lock, _)| lock))
            .map_or("npm run", |at| LOCKS[at].1)
            .to_owned()
    });
    Some(described(&manifest["scripts"], &runner, folder))
}

fn deno(text: &str, folder: &Path) -> Option<Vec<Script>> {
    on_path("deno")?;
    let manifest = serde_json::from_str::<Value>(&without_comments(text)).ok()?;
    Some(described(&manifest["tasks"], "deno task", folder))
}

fn composer(text: &str, folder: &Path) -> Option<Vec<Script>> {
    on_path("composer")?;
    let manifest = serde_json::from_str::<Value>(text).ok()?;
    Some(described(&manifest["scripts"], "composer run", folder))
}

fn make(text: &str, folder: &Path) -> Vec<Script> {
    static TARGET: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^([A-Za-z0-9][\w./-]*)[ \t]*:(?:[^=]|$)").unwrap());
    listed(&TARGET, text, "make", folder)
}

fn just(text: &str, folder: &Path) -> Vec<Script> {
    static RECIPE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?m)^@?([A-Za-z][\w-]*)(?:[ \t]+[*+$]?\w+=(?:"[^"]*"|'[^']*'|\S+))*[ \t]*:(?:[^=]|$)"#).unwrap()
    });
    listed(&RECIPE, text, "just", folder)
}

fn listed(pattern: &Regex, text: &str, program: &str, folder: &Path) -> Vec<Script> {
    if on_path(program).is_none() {
        return Vec::new();
    }
    named(pattern, text)
        .into_iter()
        .map(|name| Script::command(&name, format!("{program} {name}"), "", folder))
        .collect()
}

fn named(pattern: &Regex, text: &str) -> Vec<String> {
    let mut names = Vec::<String>::new();
    for found in pattern.captures_iter(text) {
        if !names.iter().any(|known| *known == found[1]) {
            names.push(found[1].to_owned());
        }
    }
    names
}

fn powershell(name: &str, folder: &str, root: &Path) -> Script {
    let path = join(folder, name).replace('/', MAIN_SEPARATOR_STR);
    Script {
        name: name.to_owned(),
        line: format!(
            "& {}",
            powershell_quoted(&format!(".{MAIN_SEPARATOR_STR}{path}"))
        ),
        does: String::new(),
        folder: root.to_owned(),
        how: How::Program(
            if on_path("pwsh").is_some() {
                "pwsh"
            } else {
                "powershell"
            }
            .to_owned(),
            ["-NoLogo", "-ExecutionPolicy", "Bypass", "-File", &path]
                .map(str::to_owned)
                .to_vec(),
        ),
        env: Vec::new(),
    }
}

fn tasks(text: &str, folder: &Path) -> Option<Vec<Script>> {
    let file = serde_json::from_str::<Value>(&without_comments(text)).ok()?;
    let filled = |text: &str| {
        let place = folder.to_string_lossy();
        let filled = ["${workspaceFolder}", "${workspaceRoot}", "${cwd}"]
            .iter()
            .fold(text.to_owned(), |text, name| text.replace(name, &place));
        (!filled.contains("${")).then_some(filled)
    };
    let read = |task: &Value| {
        let own = &task[std::env::consts::OS];
        let get = |key: &str| {
            Some(&own[key])
                .filter(|value| !value.is_null())
                .unwrap_or(&task[key])
        };
        let label = task["label"].as_str().or(task["taskName"].as_str())?;
        let written = |value: &Value| {
            let value = value.get("value").unwrap_or(value);
            filled(value.as_str()?)
        };
        let command = written(get("command"))?;
        let args = get("args")
            .as_array()
            .into_iter()
            .flatten()
            .map(written)
            .collect::<Option<Vec<_>>>()?;
        let options = get("options");
        let within = match options["cwd"].as_str() {
            Some(cwd) => folder.join(filled(cwd)?),
            None => folder.to_owned(),
        };
        let env = options["env"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(name, value)| Some((name.clone(), filled(value.as_str()?)?)))
            .collect::<Option<Vec<_>>>()?;
        let quoted = args.iter().map(|arg| {
            if arg.contains(' ') && !arg.starts_with(['"', '\'']) {
                quoted(arg)
            } else {
                arg.clone()
            }
        });
        let line = std::iter::once(command.clone())
            .chain(quoted)
            .collect::<Vec<_>>()
            .join(" ");
        Some(Script {
            name: label.to_owned(),
            does: line.clone(),
            line,
            folder: within,
            how: match task["type"].as_str()? {
                "process" => How::Program(command, args),
                "shell" => How::Shell,
                _ => return None,
            },
            env,
        })
    };
    Some(file["tasks"].as_array()?.iter().filter_map(read).collect())
}

pub fn without_comments(text: &str) -> String {
    static PARTS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)("(?:\\.|[^"\\])*")|//[^\n]*|/\*.*?\*/|,(\s*(?:(?://[^\n]*|/\*.*?\*/)\s*)*[}\]])"#)
            .unwrap()
    });
    let mut plain = text.to_owned();
    loop {
        let next = PARTS
            .replace_all(&plain, |found: &regex::Captures| {
                let kept = found.get(1).or(found.get(2));
                kept.map_or(String::new(), |kept| kept.as_str().to_owned())
            })
            .into_owned();
        if next == plain {
            return next;
        }
        plain = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(scripts: &[Script]) -> Vec<&str> {
        scripts.iter().map(|script| script.line.as_str()).collect()
    }

    #[cfg(windows)]
    #[test]
    fn a_script_in_wsl_runs_inside_its_distribution() {
        let script = Script::command(
            "test",
            "cargo test".to_owned(),
            "",
            Path::new(r"\\wsl.localhost\Ubuntu\home\me\app"),
        );
        let shell = Launch {
            program: "pwsh.exe".to_owned(),
            args: Vec::new(),
            cwd: None,
            env: HashMap::new(),
            image_paste: b"",
        };
        let launch = script.launch(&shell);
        assert_eq!(launch.program, "wsl.exe");
        assert_eq!(launch.cwd, None);
        assert_eq!(
            launch.args,
            [
                "-d",
                "Ubuntu",
                "--cd",
                "/home/me/app",
                "--exec",
                "env",
                "bash",
                "-lic",
                "cargo test"
            ]
        );
    }

    #[test]
    fn package_scripts_run_with_the_manager_the_project_uses() {
        let folder = std::env::temp_dir().join(format!("lattice-scripts-{}", std::process::id()));
        fs::create_dir_all(folder.join("app/web")).unwrap();
        fs::create_dir_all(folder.join("node_modules/thing")).unwrap();
        let manifest = r#"{"scripts":{"build":"vite build","test:unit":"vitest","a & b":"no"}}"#;
        for (path, text) in [
            ("package.json", r#"{"scripts":{"lint":"eslint ."}}"#),
            ("package-lock.json", "{}"),
            ("app/pnpm-lock.yaml", ""),
            ("app/web/package.json", manifest),
            ("node_modules/thing/package.json", manifest),
            (
                "app/package.json",
                r#"{"packageManager":"yarn@4.1.0","scripts":{"dev":"vite"}}"#,
            ),
        ] {
            fs::write(folder.join(path), text).unwrap();
        }
        let sources = find(&folder);
        let found = sources
            .iter()
            .map(|source| (source.place.as_str(), lines(&source.scripts)))
            .collect::<Vec<_>>();
        assert_eq!(
            found,
            [
                ("package.json", vec!["npm run lint"]),
                ("app/package.json", vec!["yarn run dev"]),
                (
                    "app/web/package.json",
                    vec!["pnpm run build", "pnpm run test:unit"]
                ),
            ]
        );
        let web = &sources[2].scripts;
        assert_eq!(web[0].does, "vite build");
        assert!(!web[0].is_test() && web[1].is_test());
        assert_eq!(web[0].folder, folder.join("app/web"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn targets_and_recipes_are_told_apart_from_variables() {
        static MAKE: &str = "CC := gcc\nOUT = bin\n.PHONY: all\nall: build test\nbuild:\n\tgo build\n%.o: %.c\nbuild: more\n";
        let target = Regex::new(r"(?m)^([A-Za-z0-9][\w./-]*)[ \t]*:(?:[^=]|$)").unwrap();
        assert_eq!(named(&target, MAKE), ["all", "build"]);
    }

    #[test]
    fn editor_tasks_are_read_with_comments_and_only_when_they_can_run() {
        let file = r#"{
            // the tasks
            "version": "2.0.0",
            "tasks": [
                {
                    "label": "Serve", "type": "shell", "command": "npx",
                    "args": ["serve", "${workspaceFolder}/my site", "--url", "http://localhost"],
                    "options": { "cwd": "${workspaceFolder}/web", "env": { "PORT": "80" } },
                },
                { "label": "Pick", "type": "shell", "command": "echo ${input:which}" },
                { "label": "Own", "type": "npm", "script": "build" },
                { "label": "Tool", "type": "process", "command": "tool", "args": ["a b"],
                  "windows": { "command": "tool.exe" } /* here */, },
            ],
        }"#;
        let root = if cfg!(windows) {
            r"C:\made-up"
        } else {
            "/made-up"
        };
        let found = tasks(file, Path::new(root)).unwrap();
        assert_eq!(
            lines(&found),
            [
                format!("npx serve '{root}/my site' --url http://localhost").as_str(),
                if cfg!(windows) {
                    "tool.exe 'a b'"
                } else {
                    "tool 'a b'"
                }
            ]
        );
        assert_eq!(found[0].folder, Path::new(&format!("{root}/web")));
        let shell = Launch {
            program: "pwsh.exe".to_owned(),
            args: vec!["-NoLogo".to_owned()],
            cwd: None,
            env: HashMap::new(),
            image_paste: b"",
        };
        let launch = found[0].launch(&shell);
        assert_eq!(launch.args[..2], ["-NoLogo", "-Command"]);
        assert_eq!(launch.env["PORT"], "80");
        assert_eq!(found[1].launch(&shell).args, ["a b"]);
    }
}
