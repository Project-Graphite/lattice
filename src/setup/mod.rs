mod antigravity;
mod claude;
mod codex;
pub mod commented;
mod hidden;

use crate::agents::{Agent, launch};
use crate::direct::Model;
use crate::files::{self, hashed};
use crate::lsp::process::{Running, start_command, start_tree};
use crate::terminal::Launch;
use crate::ui::arguments;
use crate::wsl;
pub use claude::main_checkout;
use hidden::{hidden, hidden_in, site};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(90);
const LONGEST_PROBLEM: usize = 400;
const YOU: &str = "You";
const PROJECT: &str = "This project";
const HERE: &str = "You, in this project";
const COMPANY: &str = "Your organisation";

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub agent: Agent,
    pub folder: PathBuf,
    pub account: Option<PathBuf>,
    pub home: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Servers,
    Plugins,
    Skills,
    Hooks,
    Rules,
    Memory,
    Styles,
    Sandbox,
    Account,
}

impl Kind {
    pub const ALL: [Self; 9] = [
        Self::Servers,
        Self::Plugins,
        Self::Skills,
        Self::Hooks,
        Self::Rules,
        Self::Memory,
        Self::Styles,
        Self::Sandbox,
        Self::Account,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Servers => "MCP servers",
            Self::Plugins => "Plugins",
            Self::Skills => "Skills",
            Self::Hooks => "Hooks",
            Self::Rules => "Permissions",
            Self::Memory => "Instructions",
            Self::Styles => "Output style",
            Self::Sandbox => "Sandbox",
            Self::Account => "Account",
        }
    }

    pub fn of(command: &str) -> Option<Self> {
        Some(match command {
            "mcp" => Self::Servers,
            "plugin" | "plugins" => Self::Plugins,
            "skills" => Self::Skills,
            "hooks" => Self::Hooks,
            "permissions" => Self::Rules,
            "memory" => Self::Memory,
            "output-style" => Self::Styles,
            "sandbox" => Self::Sandbox,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Switch(bool),
    Choose(String),
    Install,
    Update,
    Trust,
    SignIn,
    SignOut,
    Remove,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub key: String,
    pub name: String,
    pub about: String,
    pub from: String,
    pub state: Option<String>,
    pub on: Option<bool>,
    pub choices: Vec<(String, String)>,
    pub chosen: Option<String>,
    pub file: Option<PathBuf>,
    pub is_missing: bool,
    pub acts: Vec<Act>,
    handle: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub name: &'static str,
    pub hint: &'static str,
    pub options: Vec<(String, String)>,
    pub is_secret: bool,
    pub is_needed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub label: &'static str,
    pub fields: Vec<Field>,
    pub places: Vec<(&'static str, &'static str)>,
    seen: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub kind: Kind,
    pub rows: Vec<Row>,
    pub forms: Vec<Form>,
    pub has_more: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Setup {
    pub parts: Vec<Part>,
    pub notes: Vec<String>,
}

fn field(name: &'static str, hint: &'static str) -> Field {
    Field {
        name,
        hint,
        options: Vec::new(),
        is_secret: false,
        is_needed: true,
    }
}

fn picked(name: &'static str, options: &[(&str, &str)]) -> Field {
    Field {
        options: options
            .iter()
            .map(|(value, name)| ((*value).to_owned(), (*name).to_owned()))
            .collect(),
        ..field(name, "")
    }
}

fn form(label: &'static str, fields: Vec<Field>, places: &[(&'static str, &'static str)]) -> Form {
    Form {
        label,
        fields,
        places: places.to_vec(),
        seen: Value::Null,
    }
}

fn server_fields(has_secrets: bool) -> Vec<Field> {
    let mut fields = vec![
        field("Name", "garden"),
        field("Command or address", "npx -y some-server, or https://"),
    ];
    if has_secrets {
        fields.extend([
            Field {
                is_needed: false,
                ..field("Key name", "API_KEY, or Authorization for an address")
            },
            Field {
                is_secret: true,
                is_needed: false,
                ..field("Key value", "Kept by the agent, never shown again")
            },
        ]);
    }
    fields
}

fn part(kind: Kind, rows: Vec<Row>) -> Part {
    Part {
        kind,
        rows,
        forms: Vec::new(),
        has_more: false,
    }
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn first_line(text: &str) -> String {
    let mut lines = text.lines().map(str::trim);
    lines
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .to_owned()
}

fn objects(value: &Value) -> impl Iterator<Item = (&String, &Value)> {
    value.as_object().into_iter().flatten()
}

fn list(value: &Value) -> impl Iterator<Item = &Value> + Clone {
    value.as_array().into_iter().flatten()
}

fn is_address(runs: &str) -> bool {
    runs.starts_with("http://") || runs.starts_with("https://")
}

fn covered(said: &str) -> String {
    match is_address(said) {
        true => site(said),
        false => hidden(said),
    }
}

fn described(runs: &str, key: &str, value: &str, headers: &str) -> Result<Value, String> {
    if key.is_empty() != value.is_empty() {
        return Err("Enter both the key name and value, or leave both blank".to_owned());
    }
    let keys = (!key.is_empty()).then(|| Map::from_iter([(key.to_owned(), value.into())]));
    let mut words = arguments(runs).into_iter();
    let (mut set, group) = match is_address(runs) {
        true => (json!({"url": runs}), headers),
        false => {
            let command = words.next().unwrap_or_default();
            let args = words.collect::<Vec<_>>();
            (json!({"command": command, "args": args}), "env")
        }
    };
    if let Some(keys) = keys {
        set[group] = keys.into();
    }
    Ok(set)
}

fn server(name: &str, set: &Value) -> Row {
    let address = ["url", "serverUrl", "httpUrl"]
        .into_iter()
        .find_map(|key| set[key].as_str());
    let args = list(&set["args"]).map(text);
    let runs = match address {
        Some(address) => site(address),
        None => hidden_in([text(&set["command"])].into_iter().chain(args)),
    };
    let groups = ["env", "headers", "http_headers", "env_http_headers"];
    let named = groups
        .iter()
        .flat_map(|group| objects(&set[*group]).map(|(name, _)| name.clone()));
    let single = set["bearer_token_env_var"].as_str().map(str::to_owned);
    let keys = named.chain(single).collect::<BTreeSet<_>>();
    let mut about = runs;
    if !keys.is_empty() {
        let keys = keys.into_iter().collect::<Vec<_>>().join(", ");
        about.push_str(&format!(" · {keys} set"));
    }
    Row {
        key: name.to_owned(),
        name: name.to_owned(),
        about,
        ..Row::default()
    }
}

fn broken(file: &Path, from: &str) -> Row {
    Row {
        key: file.to_string_lossy().into_owned(),
        name: files::name(file),
        from: from.to_owned(),
        state: Some("Invalid file".to_owned()),
        file: Some(file.to_owned()),
        ..Row::default()
    }
}

fn instructions(files: impl IntoIterator<Item = (PathBuf, &'static str)>) -> Vec<Row> {
    let mut rows = Vec::<Row>::new();
    for (path, from) in files {
        if rows.iter().any(|row| row.file.as_ref() == Some(&path)) {
            continue;
        }
        rows.push(Row {
            key: path.to_string_lossy().into_owned(),
            name: files::name(&path),
            about: path.to_string_lossy().into_owned(),
            from: from.to_owned(),
            is_missing: !path.is_file(),
            file: Some(path),
            ..Row::default()
        });
    }
    rows
}

pub fn above(folder: &Path) -> Vec<&Path> {
    let root = folder
        .ancestors()
        .position(|folder| folder.join(".git").exists());
    folder.ancestors().take(root.unwrap_or(0) + 1).collect()
}

fn skills_in(folder: &Path, from: &str) -> Vec<Row> {
    files::entries(folder)
        .filter_map(|entry| {
            let file = entry.path().join("SKILL.md");
            let written = fs::read_to_string(&file).ok()?;
            let said = |name: &str| {
                let mut lines = written.lines().skip(1).take_while(|line| *line != "---");
                let line = lines.find_map(|line| line.strip_prefix(name)?.strip_prefix(':'));
                line.map(|line| line.trim().trim_matches('"').to_owned())
            };
            Some(Row {
                key: file.to_string_lossy().into_owned(),
                name: said("name").unwrap_or_else(|| files::name(&entry.path())),
                about: said("description").unwrap_or_default(),
                from: from.to_owned(),
                file: Some(file),
                ..Row::default()
            })
        })
        .collect()
}

fn seen(path: &Path) -> Result<String, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(problem) if problem.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(problem) => Err(format!("Couldn't read {}: {problem}", path.display())),
    }
}

fn change(
    path: &Path,
    known: &Value,
    edit: impl FnOnce(&str) -> Result<String, String>,
) -> Result<(), String> {
    let text = seen(path)?;
    let named = path.display();
    let changed = format!("{named} changed since opening. Reload before editing");
    if known["seen"].as_u64() != Some(hashed(&text)) {
        return Err(changed);
    }
    let next = edit(&text).map_err(|problem| format!("{named} was left unchanged: {problem}"))?;
    commented::value(&next).map_err(|problem| format!("{named} was left unchanged: {problem}"))?;
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(|problem| problem.to_string())?;
    }
    let from = path.exists().then_some(text.as_bytes());
    match files::swap(path, from, next.as_bytes()) {
        Ok(true) => Ok(()),
        Ok(false) => Err(changed),
        Err(problem) => Err(format!("{named} not saved: {problem}")),
    }
}

struct Talk {
    _running: Running,
    input: ChildStdin,
    heard: Receiver<Value>,
}

impl Talk {
    fn start(launch: Launch) -> Result<Self, String> {
        let mut command = Command::new(&launch.program);
        command.args(&launch.args).envs(&launch.env);
        if let Some(folder) = &launch.cwd {
            command.current_dir(folder);
        }
        let (running, input, output) = start_command(command, Stdio::null())
            .map_err(|problem| format!("Couldn't start {}: {problem}", launch.program))?;
        let (says, heard) = channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if let Ok(said) = serde_json::from_str(&line)
                    && says.send(said).is_err()
                {
                    break;
                }
            }
        });
        Ok(Self {
            _running: running,
            input,
            heard,
        })
    }

    fn say(&mut self, said: &Value) -> Result<(), String> {
        writeln!(self.input, "{said}")
            .and_then(|()| self.input.flush())
            .map_err(|_| "The program exited before responding".to_owned())
    }

    fn hear(&self, since: Instant) -> Result<Value, String> {
        let left = PATIENCE.saturating_sub(since.elapsed());
        self.heard
            .recv_timeout(left)
            .map_err(|_| "The program didn't respond".to_owned())
    }
}

pub fn is_safe_for_cmd(arg: &str) -> bool {
    !arg.contains(['&', '|', '<', '>', '^', '%', '!', '"', '\r', '\n'])
}

pub fn trust_in_codex(home: &Path, helper: &Path) -> Result<(), String> {
    let place = Place {
        agent: Agent::Codex,
        folder: home.to_owned(),
        account: None,
        home: home.to_owned(),
    };
    codex::trust(&place, helper)
}

pub fn trust_project_in_codex(home: &Path, folder: &Path, args: &[String]) -> Result<(), String> {
    let place = Place {
        agent: Agent::Codex,
        folder: folder.to_owned(),
        account: None,
        home: home.to_owned(),
    };
    codex::trust_project(&place, args)
}

impl Place {
    fn call(&self, args: &[&str], given: &[&str]) -> Result<Launch, String> {
        let owned = args.iter().chain(given).map(|&arg| arg.to_owned());
        let folder = Some(self.folder.clone());
        let mut launch = launch::call(self.agent, owned.collect(), folder, &self.home)?;
        if launch.program == "cmd.exe" && !given.iter().all(|arg| is_safe_for_cmd(arg)) {
            return Err(format!(
                "{} is a script and can't accept: & | < > ^ % ! \"",
                self.agent.name()
            ));
        }
        if let Some(account) = &self.account {
            let account = account.to_string_lossy().into_owned();
            launch.env.insert("CLAUDE_CONFIG_DIR".to_owned(), account);
        }
        launch.env.insert(
            "NoDefaultCurrentDirectoryInExePath".to_owned(),
            "1".to_owned(),
        );
        Ok(launch)
    }

    fn run(&self, args: &[&str], given: &[&str], said: &str) -> Result<String, String> {
        let launch = self.call(args, given)?;
        let mut command = Command::new(&launch.program);
        command
            .args(&launch.args)
            .envs(&launch.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(folder) = &launch.cwd {
            command.current_dir(folder);
        }
        let name = self.agent.name();
        let (mut child, tree) = start_tree(&mut command)
            .map_err(|problem| format!("Couldn't start {name}: {problem}"))?;
        let (input, said) = (child.stdin.take(), said.to_owned());
        let (ends, ended) = channel();
        thread::spawn(move || {
            if let Some(mut input) = input {
                let _ = input.write_all(said.as_bytes());
            }
            let _ = ends.send(child.wait_with_output());
        });
        let Ok(output) = ended.recv_timeout(PATIENCE) else {
            tree.end();
            return Err(format!("{name} did not finish"));
        };
        let output = output.map_err(|problem| problem.to_string())?;
        let [said, complained] =
            [output.stdout, output.stderr].map(|said| String::from_utf8_lossy(&said).into_owned());
        if output.status.success() {
            return Ok(said);
        }
        let problem = [complained, said]
            .into_iter()
            .find(|said| !said.trim().is_empty())
            .unwrap_or_else(|| format!("{name} refused it"));
        Err(told(&problem))
    }

    pub fn has_project(&self) -> bool {
        self.folder != self.home
    }

    fn own_home(&self) -> Result<PathBuf, String> {
        match wsl::split(&self.folder) {
            Some((distro, _)) => wsl::home_of(&distro)
                .map(|(_, home)| home)
                .ok_or_else(|| format!("Couldn't read {distro}. Is it running?")),
            None => Ok(self.home.clone()),
        }
    }

    fn outside(&self, path: &str) -> PathBuf {
        match wsl::split(&self.folder) {
            Some((distro, _)) => wsl::unc(&distro, path),
            None => path.into(),
        }
    }
}

fn told(problem: &str) -> String {
    let problem = hidden(problem.trim());
    let words = problem.split_whitespace().collect::<Vec<_>>().join(" ");
    words.chars().take(LONGEST_PROBLEM).collect()
}

pub fn read(place: &Place) -> Result<Setup, String> {
    let mut read = match place.agent {
        Agent::Claude => claude::read(place),
        Agent::Codex => codex::read(place),
        Agent::Antigravity => antigravity::read(place),
    }?;
    let yours = ["", YOU, PROJECT, HERE];
    for part in &mut read.parts {
        let is_own = |row: &Row| ![PROJECT, HERE].contains(&&*row.from);
        part.rows.retain(|row| place.has_project() || is_own(row));
        let place = |row: &Row| yours.iter().position(|from| *from == row.from);
        part.rows
            .sort_by_key(|row| place(row).unwrap_or(yours.len()));
    }
    Ok(read)
}

pub fn models(place: &Place) -> Result<Vec<Model>, String> {
    match place.agent {
        Agent::Claude => claude::models(place),
        Agent::Codex => codex::models(place),
        Agent::Antigravity => Ok(Vec::new()),
    }
}

pub fn more(place: &Place) -> Result<Vec<Row>, String> {
    match place.agent {
        Agent::Claude => claude::more(place),
        Agent::Codex => codex::more(place),
        Agent::Antigravity => Ok(Vec::new()),
    }
}

pub fn act(place: &Place, kind: Kind, row: &Row, act: &Act) -> Result<(), String> {
    match place.agent {
        Agent::Claude => claude::act(place, kind, row, act),
        Agent::Codex => codex::act(place, kind, row, act),
        Agent::Antigravity => antigravity::act(place, kind, row, act),
    }
}

pub fn add(
    place: &Place,
    kind: Kind,
    form: &Form,
    values: &[String],
    to: &str,
) -> Result<(), String> {
    match place.agent {
        Agent::Claude => claude::add(place, kind, values, to),
        Agent::Codex => codex::add(place, kind, form, values),
        Agent::Antigravity => antigravity::add(place, kind, form, values),
    }
}

pub fn opens(place: &Place, kind: Kind, row: &Row, act: &Act) -> Option<Result<Launch, String>> {
    let is_in = match act {
        Act::SignIn => true,
        Act::SignOut => false,
        _ => return None,
    };
    let verb = if is_in { "login" } else { "logout" };
    Some(match (kind, place.agent) {
        (Kind::Account, Agent::Claude) => place.call(&["auth", verb], &[]),
        (Kind::Account, _) => place.call(&[verb], &[]),
        _ => place.call(&["mcp", verb, "--"], &[&row.name]),
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn row(name: &str, from: &str) -> Row {
        Row {
            key: format!("{from}/{name}"),
            name: name.to_owned(),
            about: format!("Runs {name}"),
            from: from.to_owned(),
            ..Row::default()
        }
    }

    pub fn server_form() -> Form {
        form("Add a server", server_fields(true), &[(YOU, "user")])
    }

    #[test]
    fn a_server_shows_what_it_runs_and_only_the_names_of_its_keys() {
        let shown = |set: Value| server("garden", &set).about;
        assert_eq!(
            shown(
                json!({"command": "npx", "args": ["-y", "gate", "--token", "plum"],
                "env": {"GATE_KEY": "plum", "AREA": "north"}})
            ),
            "npx -y gate --token ••• · AREA, GATE_KEY set"
        );
        assert_eq!(
            shown(
                json!({"url": "https://a.example/mcp?key=plum", "headers": {"Authorization": "Bearer plum"}})
            ),
            "https://a.example · Authorization set"
        );
        assert_eq!(
            shown(json!({"url": "https://a.example", "bearer_token_env_var": "GATE_TOKEN"})),
            "https://a.example · GATE_TOKEN set"
        );
    }

    #[test]
    fn a_key_goes_with_its_name() {
        let set = |key: &str, value: &str| described("npx garden", key, value, "headers");
        assert_eq!(
            set("GATE_KEY", "plum").unwrap()["env"],
            json!({"GATE_KEY": "plum"})
        );
        assert!(set("", "").unwrap()["env"].is_null());
        for problem in [set("", "plum"), set("GATE_KEY", "")] {
            assert!(!problem.unwrap_err().contains("plum"));
        }
        let away = described("https://a.example/mcp", "X-Gate", "plum", "headers").unwrap();
        assert_eq!(away["headers"], json!({"X-Gate": "plum"}));
    }

    #[test]
    fn a_file_that_changed_meanwhile_is_left_alone() {
        let folder = std::env::temp_dir().join(format!("lattice-setup-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("settings.json");
        let known = |text: &str| json!({"seen": hashed(text)});
        let sandbox = |text: &str| commented::set(text, &["sandbox"], &json!(true));
        change(&path, &known(""), sandbox).unwrap();
        assert_eq!(seen(&path).unwrap(), "{\n  \"sandbox\": true\n}");
        fs::write(&path, "{\"sandbox\": false} // mine").unwrap();
        assert!(
            change(&path, &known(""), sandbox)
                .unwrap_err()
                .contains("changed since")
        );
        assert_eq!(seen(&path).unwrap(), "{\"sandbox\": false} // mine");
        fs::write(&path, "{\"sandbox\": ").unwrap();
        let problem = change(&path, &known("{\"sandbox\": "), sandbox).unwrap_err();
        assert!(problem.contains("was left unchanged"), "{problem}");
        assert_eq!(seen(&path).unwrap(), "{\"sandbox\": ");
        fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_distribution_that_cannot_be_read_never_becomes_the_windows_home() {
        let place = |agent| Place {
            agent,
            folder: wsl::unc("Nowhere", "/home/me/orchard"),
            account: None,
            home: PathBuf::from("home"),
        };
        for agent in [Agent::Claude, Agent::Antigravity] {
            let problem = read(&place(agent)).unwrap_err();
            assert!(problem.starts_with("Couldn't read Nowhere"), "{problem}");
        }
    }

    #[test]
    fn a_sign_in_looks_for_no_program_in_the_project() {
        let home = std::env::temp_dir().join(format!("lattice-sign-in-{}", std::process::id()));
        let program = home.join(".local").join("bin");
        fs::create_dir_all(&program).unwrap();
        fs::write(
            program.join(format!("claude{}", std::env::consts::EXE_SUFFIX)),
            "",
        )
        .unwrap();
        let place = Place {
            agent: Agent::Claude,
            folder: home.join("orchard"),
            account: None,
            home: home.clone(),
        };
        for act in [Act::SignIn, Act::SignOut] {
            for kind in [Kind::Account, Kind::Servers] {
                let launch = opens(&place, kind, &row("gate", YOU), &act);
                let launch = launch.unwrap().unwrap();
                assert_eq!(launch.env["NoDefaultCurrentDirectoryInExePath"], "1");
            }
        }
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_problem_is_told_in_one_line_and_without_secrets() {
        assert_eq!(
            told("\nError: the server\n  refused --token plum\n"),
            "Error: the server refused --token •••"
        );
        assert!(!is_safe_for_cmd("gate & calc") && is_safe_for_cmd("gate-1.2"));
    }

    #[test]
    fn a_command_opens_the_list_it_is_about() {
        assert_eq!(Kind::of("mcp"), Some(Kind::Servers));
        assert_eq!(Kind::of("output-style"), Some(Kind::Styles));
        assert_eq!(Kind::of("compact"), None);
    }
}
