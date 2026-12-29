use crate::agents::Agent;
use crate::custom;
use crate::files;
use crate::log_text;
use crate::lsp::process::start_tree;
use crate::settings::{Colour, OwnTheme};
use crate::system;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

pub const MANIFEST: &str = "mod.json";
pub const ICONS: [&str; 16] = [
    "bell",
    "book",
    "bookmark",
    "file",
    "folder",
    "gauge",
    "globe",
    "list",
    "package",
    "pull-request",
    "puzzle",
    "sparkles",
    "star",
    "table",
    "terminal",
    "zap",
];
pub const COLOURS: [&str; 11] = [
    "background",
    "surface",
    "raised",
    "overlay",
    "outline",
    "outline_strong",
    "text",
    "muted",
    "positive",
    "warning",
    "danger",
];
pub const PARTS: [&str; 8] = [
    "status-bar",
    "workspace-button",
    "workspace-strip",
    "overview-start",
    "overview-groups",
    "overview-table",
    "overview-recent",
    "overview-limits",
];
const BRINGS: [&str; 7] = [
    "only_in", "pages", "commands", "panels", "tables", "places", "look",
];
const SHORTEST_INTERVAL: u64 = 10;
const LONGEST_RUN: Duration = Duration::from_secs(60);
const MOST_FILES: usize = 200;
const MOST_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub title: String,
    pub url: String,
    pub icon: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub program: String,
    pub args: Vec<String>,
    pub folder: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModCommand {
    pub title: String,
    pub run: Run,
    pub quietly: bool,
    pub keys: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub title: String,
    pub run: Run,
    pub every: Option<u64>,
    pub allows: Vec<String>,
    pub icon: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub title: String,
    pub run: Run,
    pub every: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    pub title: String,
    pub path: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub dark: BTreeMap<String, u32>,
    pub light: BTreeMap<String, u32>,
    pub size: Option<u32>,
    pub compact: Option<bool>,
    pub radius: Option<u32>,
    pub code_font: Option<String>,
    pub own: OwnTheme,
    pub hide: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Manifest {
    pub name: String,
    pub about: String,
    pub icon: Option<String>,
    pub only_in: Vec<String>,
    pub pages: Vec<Page>,
    pub commands: Vec<ModCommand>,
    pub panels: Vec<Panel>,
    pub tables: Vec<Table>,
    pub places: Vec<Place>,
    pub look: Look,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mod {
    pub id: String,
    pub folder: PathBuf,
    pub manifest: Result<Manifest, String>,
    pub files: Vec<String>,
    pub fingerprint: String,
}

impl Mod {
    pub fn name(&self) -> &str {
        match &self.manifest {
            Ok(manifest) => &manifest.name,
            Err(_) => &self.id,
        }
    }

    pub fn active(&self, consents: &BTreeMap<String, String>) -> Option<&Manifest> {
        self.manifest
            .as_ref()
            .ok()
            .filter(|_| consents.get(&self.id) == Some(&self.fingerprint))
    }

    pub fn changed(&self, consents: &BTreeMap<String, String>) -> bool {
        self.manifest.is_ok()
            && consents
                .get(&self.id)
                .is_some_and(|agreed| *agreed != self.fingerprint)
    }
}

struct Reader<'a> {
    at: String,
    object: &'a Map<String, Value>,
}

impl<'a> Reader<'a> {
    fn new(value: &'a Value, at: String, known: &[&str]) -> Result<Self, String> {
        let object = value
            .as_object()
            .ok_or_else(|| format!("{at}: needs to be an object, in {{ }}"))?;
        let reader = Self { at, object };
        match object.keys().find(|key| !known.contains(&key.as_str())) {
            Some(key) => Err(reader.wrong(
                key,
                format!("is an unknown field. Use {}", known.join(", ")),
            )),
            None => Ok(reader),
        }
    }

    fn path(&self, field: &str) -> String {
        if self.at.is_empty() {
            field.to_owned()
        } else {
            format!("{}.{field}", self.at)
        }
    }

    fn wrong(&self, field: &str, problem: impl std::fmt::Display) -> String {
        format!("{}: {problem}", self.path(field))
    }

    fn optional(&self, field: &str) -> Result<Option<String>, String> {
        match self.object.get(field) {
            None => Ok(None),
            Some(Value::String(text)) if !text.trim().is_empty() => Ok(Some(text.clone())),
            Some(_) => Err(self.wrong(field, "needs to be text")),
        }
    }

    fn text(&self, field: &str) -> Result<String, String> {
        self.optional(field)?
            .ok_or_else(|| self.wrong(field, "is missing"))
    }

    fn number(&self, field: &str, from: u64, to: u64) -> Result<Option<u64>, String> {
        match self.object.get(field) {
            None => Ok(None),
            Some(value) => value
                .as_u64()
                .filter(|number| (from..=to).contains(number))
                .map(Some)
                .ok_or_else(|| {
                    self.wrong(
                        field,
                        format!("needs to be a whole number from {from} to {to}"),
                    )
                }),
        }
    }

    fn texts(&self, field: &str) -> Result<Vec<String>, String> {
        match self.object.get(field) {
            None => Ok(Vec::new()),
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| item.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| self.wrong(field, "needs to be a list of strings")),
            Some(_) => Err(self.wrong(field, "needs to be a list of strings")),
        }
    }

    fn list<T>(
        &self,
        field: &str,
        known: &[&str],
        read: impl Fn(Reader) -> Result<T, String>,
    ) -> Result<Vec<T>, String> {
        match self.object.get(field) {
            None => Ok(Vec::new()),
            Some(Value::Array(items)) => items
                .iter()
                .enumerate()
                .map(|(at, item)| {
                    read(Reader::new(
                        item,
                        format!("{}[{at}]", self.path(field)),
                        known,
                    )?)
                })
                .collect(),
            Some(_) => Err(self.wrong(field, "needs to be a list, in [ ]")),
        }
    }

    fn icon(&self) -> Result<Option<String>, String> {
        let icon = self.optional("icon")?;
        match &icon {
            Some(name) if !ICONS.contains(&name.as_str()) => Err(self.wrong(
                "icon",
                format!("\"{name}\" is not an icon. Use {}", ICONS.join(", ")),
            )),
            _ => Ok(icon),
        }
    }

    fn run(&self) -> Result<Run, String> {
        let mut parts = self.texts("run")?.into_iter();
        let program = parts
            .next()
            .filter(|program| !program.trim().is_empty())
            .ok_or_else(|| self.wrong("run", "needs a list starting with the program name"))?;
        Ok(Run {
            program,
            args: parts.collect(),
            folder: self.optional("folder")?,
        })
    }

    fn colours(&self, field: &str) -> Result<BTreeMap<String, u32>, String> {
        let Some(value) = self.object.get(field) else {
            return Ok(BTreeMap::new());
        };
        let colours = Reader::new(value, self.path(field), &COLOURS)?;
        colours
            .object
            .keys()
            .map(|name| {
                let colour = Colour::read(&colours.text(name)?).ok_or_else(|| {
                    colours.wrong(name, "must be a hex colour such as \"#101418\"")
                })?;
                Ok((name.clone(), colour.0))
            })
            .collect()
    }
}

pub fn parse(text: &str) -> Result<Manifest, String> {
    let value = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}'))
        .map_err(|error| format!("is not valid JSON: {error}"))?;
    let top = Reader::new(
        &value,
        String::new(),
        &[&["name", "about", "icon"][..], &BRINGS].concat(),
    )
    .map_err(|problem| problem.trim_start_matches(": ").to_owned())?;
    Ok(Manifest {
        name: top.text("name")?,
        about: top.optional("about")?.unwrap_or_default(),
        icon: top.icon()?,
        ..brought(&top)?
    })
}

pub fn extras(value: &Value) -> Result<Manifest, String> {
    brought(&Reader::new(value, "for.lattice".to_owned(), &BRINGS)?)
}

fn brought(top: &Reader) -> Result<Manifest, String> {
    let look = match top.object.get("look") {
        None => Look::default(),
        Some(value) => {
            let look = Reader::new(
                value,
                top.path("look"),
                &["dark", "light", "size", "density", "radius", "hide"],
            )?;
            let hide = look.texts("hide")?;
            if let Some(part) = hide.iter().find(|part| !PARTS.contains(&part.as_str())) {
                return Err(look.wrong(
                    "hide",
                    format!("\"{part}\" cannot be hidden. Use {}", PARTS.join(", ")),
                ));
            }
            Look {
                dark: look.colours("dark")?,
                light: look.colours("light")?,
                size: look.number("size", 80, 160)?.map(|size| size as u32),
                compact: match look.optional("density")?.as_deref() {
                    None => None,
                    Some("compact") => Some(true),
                    Some("comfortable") => Some(false),
                    Some(_) => {
                        return Err(look.wrong("density", "is \"compact\" or \"comfortable\""));
                    }
                },
                radius: look.number("radius", 0, 16)?.map(|radius| radius as u32),
                code_font: None,
                own: OwnTheme::default(),
                hide,
            }
        }
    };
    Ok(Manifest {
        only_in: top.texts("only_in")?,
        pages: top.list("pages", &["title", "url", "icon"], |page| {
            let url = page.text("url")?;
            if !url.starts_with("https://") && !url.starts_with("http://") {
                return Err(page.wrong("url", "needs to start with https:// or http://"));
            }
            Ok(Page {
                title: page.text("title")?,
                url,
                icon: page.icon()?,
            })
        })?,
        commands: top.list(
            "commands",
            &["title", "run", "folder", "in", "keys"],
            |command| {
                let keys = command.optional("keys")?;
                if let Some(keys) = keys.as_deref().filter(|keys| !custom::valid_keys(keys)) {
                    return Err(command.wrong(
                        "keys",
                        format!("\"{keys}\" is not a shortcut. Write it like ctrl-shift-u"),
                    ));
                }
                Ok(ModCommand {
                    title: command.text("title")?,
                    run: command.run()?,
                    quietly: match command.optional("in")?.as_deref() {
                        None | Some("terminal") => false,
                        Some("quietly") => true,
                        Some(_) => {
                            return Err(command.wrong("in", "is \"terminal\" or \"quietly\""));
                        }
                    },
                    keys,
                })
            },
        )?,
        panels: top.list(
            "panels",
            &["title", "run", "folder", "every", "allows", "icon"],
            |panel| {
                Ok(Panel {
                    title: panel.text("title")?,
                    run: panel.run()?,
                    every: panel.number("every", SHORTEST_INTERVAL, 86_400)?,
                    allows: panel.texts("allows")?,
                    icon: panel.icon()?,
                })
            },
        )?,
        tables: top.list("tables", &["title", "run", "every"], |table| {
            Ok(Table {
                title: table.text("title")?,
                run: table.run()?,
                every: table.number("every", SHORTEST_INTERVAL, 86_400)?,
            })
        })?,
        places: top.list("places", &["title", "path"], |place| {
            Ok(Place {
                title: place.text("title")?,
                path: place.text("path")?,
            })
        })?,
        look,
        ..Manifest::default()
    })
}

fn gather(root: &Path, folder: &Path, files: &mut Vec<(String, Vec<u8>)>) -> Result<(), String> {
    let mut entries = fs::read_dir(folder)
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let name = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let kind = entry.file_type().map_err(|error| error.to_string())?;
        if kind.is_symlink() {
            return Err(format!("{name}: links are not allowed in a mod"));
        }
        if kind.is_dir() {
            gather(root, &path, files)?;
            continue;
        }
        let size = entry.metadata().map_err(|error| error.to_string())?.len();
        let held = files
            .iter()
            .map(|(_, bytes)| bytes.len() as u64)
            .sum::<u64>();
        if files.len() >= MOST_FILES || held + size > MOST_BYTES {
            return Err("exceeds the mod limit of 200 files or 8 MB".to_owned());
        }
        files.push((
            name,
            fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?,
        ));
    }
    Ok(())
}

pub fn files(folder: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut files = Vec::new();
    gather(folder, folder, &mut files)?;
    Ok(files)
}

pub fn sha256(bytes: &[u8]) -> String {
    system::sha256(bytes)
        .map(|byte| format!("{byte:02x}"))
        .concat()
}

fn fingerprint(manifest: &Manifest, files: &[(String, Vec<u8>)]) -> String {
    let run = |run: &Run| json!([run.program, run.args, run.folder]);
    let scripts = files
        .iter()
        .filter(|(name, _)| name != MANIFEST)
        .map(|(name, bytes)| (name, sha256(bytes)))
        .collect::<Vec<_>>();
    let several = manifest.pages.len()
        + manifest.commands.len()
        + manifest.panels.len()
        + manifest.tables.len()
        + manifest.places.len()
        > 1;
    let mut runs = json!({
        "pages": manifest.pages.iter()
            .map(|page| (several.then_some(&page.title), &page.url))
            .collect::<Vec<_>>(),
        "commands": manifest.commands.iter()
            .map(|command| json!([
                several.then_some(&command.title),
                run(&command.run),
                command.quietly,
                command.keys
            ]))
            .collect::<Vec<_>>(),
        "panels": manifest.panels.iter()
            .map(|panel| json!([
                several.then_some(&panel.title),
                run(&panel.run),
                panel.every,
                panel.allows
            ]))
            .collect::<Vec<_>>(),
        "places": manifest.places.iter()
            .map(|place| (several.then_some(&place.title), &place.path))
            .collect::<Vec<_>>(),
        "files": scripts,
    });
    if !manifest.tables.is_empty() {
        runs["tables"] = manifest
            .tables
            .iter()
            .map(|table| {
                json!([
                    several.then_some(&table.title),
                    run(&table.run),
                    table.every
                ])
            })
            .collect();
    }
    sha256(runs.to_string().as_bytes())
}

pub fn read(folder: &Path) -> Mod {
    let id = folder
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let found = files(folder).and_then(|files| {
        let (_, bytes) = files
            .iter()
            .find(|(name, _)| name == MANIFEST)
            .ok_or("is missing. A mod is a folder with this file in it")?;
        let text = std::str::from_utf8(bytes).map_err(|_| "is not UTF-8 text")?;
        Ok((parse(text)?, files))
    });
    let (manifest, files, fingerprint) = match found {
        Ok((manifest, files)) => {
            let fingerprint = fingerprint(&manifest, &files);
            let files = files.into_iter().map(|(name, _)| name).collect();
            (Ok(manifest), files, fingerprint)
        }
        Err(problem) => (
            Err(format!("{id}/{MANIFEST}: {problem}")),
            Vec::new(),
            String::new(),
        ),
    };
    Mod {
        id,
        folder: folder.to_owned(),
        manifest,
        files,
        fingerprint,
    }
}

pub fn load(mods: &Path) -> Vec<Mod> {
    let mut found = files::entries(mods)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .map(|path| read(&path))
        .collect::<Vec<_>>();
    found.sort_by_key(|found| found.name().to_lowercase());
    found
}

fn words(run: &Run) -> String {
    std::iter::once(&run.program)
        .chain(&run.args)
        .map(|word| {
            if word.is_empty() || word.contains([' ', '"']) {
                format!("\"{}\"", word.replace('"', "\\\""))
            } else {
                word.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn may_run(manifest: &Manifest, files: &[String]) -> Vec<(String, String)> {
    let where_ = |run: &Run| match run.folder.as_deref() {
        Some("current") => " in the folder you work in".to_owned(),
        Some(folder) => format!(" in {folder}"),
        None => String::new(),
    };
    let again = |every: Option<u64>, when: &str| {
        every
            .map(|every| format!(" and every {every} seconds while {when}"))
            .unwrap_or_default()
    };
    let mut lines = Vec::new();
    for command in &manifest.commands {
        let how = if command.quietly {
            "quietly"
        } else {
            "in a terminal tab"
        };
        let keys = command
            .keys
            .as_ref()
            .map(|keys| format!(" or press {keys}"))
            .unwrap_or_default();
        lines.push((
            format!(
                "When you choose \"{}\"{keys}, runs {how}{}",
                command.title,
                where_(&command.run)
            ),
            words(&command.run),
        ));
    }
    for panel in &manifest.panels {
        lines.push((
            format!(
                "Runs when you open the panel \"{}\"{}{}",
                panel.title,
                again(panel.every, "the panel is visible"),
                where_(&panel.run)
            ),
            words(&panel.run),
        ));
        if !panel.allows.is_empty() {
            lines.push((
                format!(
                    "Buttons in \"{}\" may run the listed programs with any arguments",
                    panel.title
                ),
                panel.allows.join(", "),
            ));
        }
    }
    for table in &manifest.tables {
        lines.push((
            format!(
                "Runs when you open the round table{}, to seat \"{}\"",
                again(table.every, "an agent works"),
                table.title
            ),
            words(&table.run),
        ));
    }
    for page in &manifest.pages {
        lines.push((
            format!("Opens the page \"{}\"", page.title),
            page.url.clone(),
        ));
    }
    for place in &manifest.places {
        lines.push((format!("Opens \"{}\"", place.title), place.path.clone()));
    }
    if !manifest.only_in.is_empty() {
        lines.push((
            "Only in workspaces with the listed folders".to_owned(),
            manifest.only_in.join(", "),
        ));
    }
    let others = files
        .iter()
        .filter(|name| *name != MANIFEST)
        .cloned()
        .collect::<Vec<_>>();
    if !others.is_empty() {
        lines.push((
            "Included files. Lattice asks for permission again if any file changes".to_owned(),
            others.join(", "),
        ));
    }
    lines
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum RowState {
    #[default]
    None,
    Good,
    Busy,
    Warning,
    Bad,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RowAct {
    Run(Run),
    Url(String),
    Path(String),
    Session(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub title: String,
    pub detail: String,
    pub state: RowState,
    pub icon: Option<String>,
    pub actions: Vec<(String, RowAct)>,
}

fn printed(output: &str, field: &str) -> Result<Value, String> {
    let value = serde_json::from_str::<Value>(output.trim_start_matches('\u{feff}').trim())
        .map_err(|error| format!("The command did not print JSON: {error}"))?;
    Ok(match value {
        Value::Array(items) => json!({ field: items }),
        other => other,
    })
}

pub fn rows(output: &str, panel: &Panel) -> Result<Vec<Row>, String> {
    Reader::new(&printed(output, "rows")?, String::new(), &["rows"])?.list(
        "rows",
        &["title", "detail", "state", "icon", "actions"],
        |row| {
            Ok(Row {
                title: row.text("title")?,
                detail: row.optional("detail")?.unwrap_or_default(),
                state: match row.optional("state")?.as_deref() {
                    None => RowState::None,
                    Some("good") => RowState::Good,
                    Some("busy") => RowState::Busy,
                    Some("warning") => RowState::Warning,
                    Some("bad") => RowState::Bad,
                    Some(_) => {
                        return Err(row.wrong("state", "must be good, busy, warning or bad"));
                    }
                },
                icon: row.icon()?,
                actions: row.list(
                    "actions",
                    &["label", "run", "folder", "url", "path", "session"],
                    |action| {
                        let act = if action.object.contains_key("run") {
                            let run = action.run()?;
                            if !panel.allows.contains(&run.program) {
                                return Err(action.wrong(
                                    "run",
                                    format!(
                                        "\"{}\" is not in the panel's \"allows\" list",
                                        run.program
                                    ),
                                ));
                            }
                            RowAct::Run(run)
                        } else if let Some(url) = action.optional("url")? {
                            if !url.starts_with("https://") && !url.starts_with("http://") {
                                return Err(action.wrong("url", "needs to be a web address"));
                            }
                            RowAct::Url(url)
                        } else if let Some(path) = action.optional("path")? {
                            RowAct::Path(path)
                        } else if let Some(session) = action.optional("session")? {
                            RowAct::Session(session)
                        } else {
                            return Err(action.wrong("label", "has no run, url, path or session"));
                        };
                        Ok((action.text("label")?, act))
                    },
                )?,
            })
        },
    )
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sitter {
    pub session: Option<String>,
    pub agent: Option<Agent>,
    pub model: Option<String>,
    pub title: Option<String>,
    pub account: Option<String>,
    pub folder: Option<PathBuf>,
    pub done: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gathering {
    pub title: String,
    pub head: Option<Sitter>,
    pub guests: Vec<Sitter>,
    pub over: bool,
}

impl Gathering {
    pub fn sitters(&self) -> impl Iterator<Item = &Sitter> {
        self.head.iter().chain(&self.guests)
    }
}

const SITTER: [&str; 6] = ["session", "agent", "model", "title", "account", "folder"];

fn sitter(seat: Reader) -> Result<Sitter, String> {
    let sitter = Sitter {
        session: seat.optional("session")?,
        agent: seat
            .optional("agent")?
            .map(|agent| {
                Agent::from_key(&agent)
                    .ok_or_else(|| seat.wrong("agent", "needs to be claude, codex or antigravity"))
            })
            .transpose()?,
        model: seat.optional("model")?,
        title: seat.optional("title")?,
        account: seat.optional("account")?,
        folder: seat.optional("folder")?.map(PathBuf::from),
        done: false,
    };
    if sitter.session.is_none() && sitter.agent.is_none() {
        return Err(seat.wrong("session", "or an agent is needed"));
    }
    Ok(sitter)
}

pub fn gatherings(output: &str, table: &Table) -> Result<Vec<Gathering>, String> {
    Reader::new(&printed(output, "tables")?, String::new(), &["tables"])?.list(
        "tables",
        &["title", "head", "guests", "over"],
        |one| {
            Ok(Gathering {
                title: one
                    .optional("title")?
                    .unwrap_or_else(|| table.title.clone()),
                head: one
                    .object
                    .get("head")
                    .filter(|head| !head.is_null())
                    .map(|head| sitter(Reader::new(head, one.path("head"), &SITTER)?))
                    .transpose()?,
                guests: one.list("guests", &SITTER, sitter)?,
                over: match one.object.get("over") {
                    None => false,
                    Some(Value::Bool(over)) => *over,
                    Some(_) => return Err(one.wrong("over", "must be true or false")),
                },
            })
        },
    )
}

pub fn resolve(path: &str, base: &Path, home: &Path) -> PathBuf {
    match path.strip_prefix('~') {
        Some(rest) => home.join(rest.trim_start_matches(['/', '\\'])),
        None => base.join(path),
    }
}

pub fn working_folder(run: &Run, own: &Path, current: Option<&Path>, home: &Path) -> PathBuf {
    match run.folder.as_deref() {
        None => own.to_owned(),
        Some("current") => current.unwrap_or(home).to_owned(),
        Some(folder) => resolve(folder, own, home),
    }
}

pub fn program(name: &str, folder: &Path, path: Option<&std::ffi::OsStr>) -> PathBuf {
    let given = Path::new(name);
    if given.components().count() > 1 {
        return folder.join(given);
    }
    if given.extension().is_none() {
        let found = path
            .into_iter()
            .flat_map(std::env::split_paths)
            .flat_map(|folder| system::candidates(&folder, name, &["exe", "cmd", "bat"]))
            .find(|candidate| system::is_program(candidate));
        if let Some(found) = found {
            return found;
        }
    }
    given.to_owned()
}

pub fn run_quietly(run: &Run, folder: &Path) -> Result<String, String> {
    run_for(LONGEST_RUN, run, folder)
}

pub fn run_for(patience: Duration, run: &Run, folder: &Path) -> Result<String, String> {
    run_whole(patience, run, folder).map_err(|failure| failure.problem)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub problem: String,
    pub said: String,
}

impl From<String> for Failure {
    fn from(problem: String) -> Self {
        Self {
            said: problem.clone(),
            problem,
        }
    }
}

pub fn seated(table: &Table, folder: &Path) -> Result<Vec<Gathering>, Failure> {
    let output = run_whole(LONGEST_RUN, &table.run, folder)?;
    Ok(gatherings(&output, table)?)
}

fn problem_in(said: &str) -> Option<String> {
    let mut lines = said.lines().map(str::trim).filter(|line| !line.is_empty());
    let first = lines.next()?;
    let pointed = lines
        .clone()
        .skip_while(|line| *line != "Line |")
        .filter_map(|line| line.strip_prefix('|').map(str::trim))
        .filter(|line| !line.is_empty() && !line.starts_with('~'))
        .collect::<Vec<_>>();
    if !pointed.is_empty() {
        return Some(pointed.join(" "));
    }
    let is_python = first.starts_with("Traceback (");
    Some(
        lines
            .next_back()
            .filter(|_| is_python)
            .unwrap_or(first)
            .to_owned(),
    )
}

fn run_whole(patience: Duration, run: &Run, folder: &Path) -> Result<String, Failure> {
    let (child, tree) = start_tree(
        Command::new(program(
            &run.program,
            folder,
            std::env::var_os("PATH").as_deref(),
        ))
        .args(&run.args)
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped()),
    )
    .map_err(|error| format!("{} did not start: {error}", run.program))?;
    let pid = child.id();
    let (done, finished) = mpsc::channel();
    thread::spawn(move || {
        let _ = done.send(child.wait_with_output());
    });
    let output = finished
        .recv_timeout(patience)
        .map_err(|_| {
            if system::is_running(pid) {
                tree.end();
            }
            let time = match patience.as_secs() / 60 {
                minutes @ 2.. => format!("{minutes} minutes"),
                _ => "a minute".to_owned(),
            };
            format!("{} took more than {time} and was stopped", run.program)
        })?
        .map_err(|error| error.to_string())?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    if output.status.success() {
        Ok(text)
    } else {
        let said = [String::from_utf8_lossy(&output.stderr).into_owned(), text]
            .map(|said| log_text::plain(&said).trim().to_owned())
            .into_iter()
            .find(|said| !said.is_empty())
            .unwrap_or_else(|| format!("{} failed with {}", run.program, output.status));
        Err(Failure {
            problem: problem_in(&said).unwrap_or_default(),
            said,
        })
    }
}

pub fn split(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = None::<String>;
    let mut quoted = false;
    for letter in line.chars() {
        match letter {
            '"' => {
                quoted = !quoted;
                word.get_or_insert_default();
            }
            letter if letter.is_whitespace() && !quoted => words.extend(word.take()),
            letter => word.get_or_insert_default().push(letter),
        }
    }
    words.extend(word);
    words
}

pub fn folder_name(title: &str, taken: impl Fn(&str) -> bool) -> String {
    let plain = title
        .to_lowercase()
        .split(|letter: char| !letter.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let base = if plain.is_empty() {
        "mod".to_owned()
    } else {
        plain
    };
    (1..)
        .map(|at| match at {
            1 => base.clone(),
            at => format!("{base}-{at}"),
        })
        .find(|name| !taken(name))
        .unwrap_or(base)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: &str = r##"{
        "name": "All of it",
        "pages": [{"title": "Docs", "url": "https://example.com", "icon": "book"}],
        "commands": [{"title": "Fetch", "run": ["git", "fetch"], "folder": "current", "in": "quietly", "keys": "ctrl-shift-u"}],
        "panels": [{"title": "Things", "run": ["pwsh", "-File", "list.ps1"], "every": 60, "allows": ["gh"]}],
        "tables": [{"title": "Reviews", "run": ["pwsh", "-File", "seats.ps1"], "every": 10}],
        "places": [{"title": "Notes", "path": "~/notes"}],
        "look": {"dark": {"background": "#000000"}, "size": 110, "density": "compact", "radius": 0, "hide": ["status-bar"]}
    }"##;

    #[test]
    fn a_mod_is_read_whole_and_says_what_it_may_run() {
        let manifest = parse(FULL).unwrap();
        assert_eq!(manifest.commands[0].run.args, ["fetch"]);
        assert!(manifest.commands[0].quietly);
        assert_eq!(manifest.look.dark["background"], 0);
        let lines = may_run(&manifest, &["mod.json".to_owned(), "list.ps1".to_owned()]);
        let ran = lines
            .iter()
            .map(|(_, what)| what.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            ran,
            [
                "git fetch",
                "pwsh -File list.ps1",
                "gh",
                "pwsh -File seats.ps1",
                "https://example.com",
                "~/notes",
                "list.ps1"
            ]
        );
    }

    #[test]
    fn a_problem_names_the_field() {
        for (text, told) in [
            ("{", "is not valid JSON"),
            ("{}", "name: is missing"),
            (r#"{"nam": "x"}"#, "nam: is an unknown field"),
            (r#"{"name": "x", "pages": {}}"#, "pages: needs to be a list"),
            (
                r#"{"name": "x", "commands": [{"title": "a", "run": []}]}"#,
                "commands[0].run: needs a list",
            ),
            (
                r#"{"name": "x", "commands": [{"title": "a", "run": ["a"], "keys": "u"}]}"#,
                "commands[0].keys",
            ),
            (
                r#"{"name": "x", "panels": [{"title": "a", "run": ["a"], "every": 1}]}"#,
                "panels[0].every",
            ),
            (
                r#"{"name": "x", "tables": [{"title": "a", "run": ["a"], "every": 1}]}"#,
                "tables[0].every",
            ),
            (
                r#"{"name": "x", "pages": [{"title": "a", "url": "file:///c"}]}"#,
                "pages[0].url",
            ),
            (
                r#"{"name": "x", "look": {"light": {"text": "red"}}}"#,
                "look.light.text",
            ),
            (r#"{"name": "x", "icon": "cat"}"#, "icon: \"cat\""),
        ] {
            let problem = parse(text).unwrap_err();
            assert!(problem.starts_with(told), "{problem}");
        }
    }

    #[test]
    fn titles_that_trade_places_ask_again() {
        let folder =
            std::env::temp_dir().join(format!("lattice-mod-titles-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let written = |first: &str, second: &str| {
            fs::write(
                folder.join(MANIFEST),
                format!(
                    r#"{{"name": "a", "commands": [{{"title": "{first}", "run": ["x"]}}, {{"title": "{second}", "run": ["y"]}}]}}"#
                ),
            )
            .unwrap();
            read(&folder)
        };
        let before = written("Fetch", "Clean");
        let consents = [(before.id.clone(), before.fingerprint.clone())].into();
        assert!(before.active(&consents).is_some());
        assert!(written("Clean", "Fetch").changed(&consents));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_change_to_what_runs_asks_again_and_a_change_to_words_or_colours_does_not() {
        let folder = std::env::temp_dir().join(format!("lattice-mod-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let write = |text: &str| fs::write(folder.join(MANIFEST), text).unwrap();
        write(r#"{"name": "a", "commands": [{"title": "t", "run": ["x", "y.ps1"]}]}"#);
        fs::write(folder.join("y.ps1"), "one").unwrap();
        let first = read(&folder);
        let mut consents = BTreeMap::new();
        assert!(first.active(&consents).is_none() && !first.changed(&consents));
        consents.insert(first.id.clone(), first.fingerprint.clone());
        assert!(first.active(&consents).is_some());
        write(
            r#"{"name": "b", "about": "new", "commands": [{"title": "u", "run": ["x", "y.ps1"]}]}"#,
        );
        assert!(read(&folder).active(&consents).is_some());
        fs::write(folder.join("y.ps1"), "two").unwrap();
        assert!(read(&folder).changed(&consents));
        fs::write(folder.join("y.ps1"), "one").unwrap();
        write(r#"{"name": "a", "commands": [{"title": "t", "run": ["x", "z.ps1"]}]}"#);
        assert!(read(&folder).changed(&consents));
        write("{ broken");
        let broken = read(&folder);
        assert!(
            broken
                .manifest
                .unwrap_err()
                .contains("/mod.json: is not valid JSON")
        );
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_table_that_is_added_or_runs_something_else_asks_again() {
        let print = |text: &str| fingerprint(&parse(text).unwrap(), &[]);
        let without = print(r#"{"name": "a"}"#);
        let table = |run: &str| {
            print(&format!(
                r#"{{"name": "a", "tables": [{{"title": "t", "run": ["{run}"]}}]}}"#
            ))
        };
        assert_ne!(without, table("x"));
        assert_ne!(table("x"), table("y"));
    }

    #[test]
    fn who_sits_together_is_read_from_what_the_command_prints() {
        let table = Table {
            title: "Reviews".to_owned(),
            run: Run::default(),
            every: None,
        };
        let found = gatherings(
            r#"[
                {"head": {"session": "lead"}, "guests": [{"agent": "codex", "title": "Read it"}]},
                {"title": "Earlier", "guests": [{"session": "gone"}], "over": true}
            ]"#,
            &table,
        )
        .unwrap();
        assert_eq!(found[0].title, "Reviews");
        assert_eq!(found[0].guests[0].agent, Some(Agent::Codex));
        assert_eq!(found[0].sitters().count(), 2);
        assert!(!found[0].over && found[1].over && found[1].head.is_none());
        for (text, told) in [
            ("nothing", "The command did not print JSON"),
            (
                r#"[{"guests": [{"title": "x"}]}]"#,
                "tables[0].guests[0].session",
            ),
            (
                r#"[{"head": {"agent": "cat"}}]"#,
                "tables[0].head.agent: needs to be claude",
            ),
            (r#"[{"over": 1}]"#, "tables[0].over"),
        ] {
            let problem = gatherings(text, &table).unwrap_err();
            assert!(problem.starts_with(told), "{problem}");
        }
    }

    #[test]
    fn rows_are_read_and_a_button_cannot_run_a_program_the_panel_did_not_name() {
        let panel = Panel {
            title: "p".to_owned(),
            run: Run::default(),
            every: None,
            allows: vec!["gh".to_owned()],
            icon: None,
        };
        let found = rows(
            r#"[{"title": "One", "state": "good", "actions": [
                {"label": "Open", "url": "https://example.com"},
                {"label": "View", "run": ["gh", "pr", "view"]},
                {"label": "Session", "session": "abc"}]}]"#,
            &panel,
        )
        .unwrap();
        assert_eq!(found[0].actions.len(), 3);
        assert_eq!(found[0].state, RowState::Good);
        assert_eq!(rows(r#"{"rows": []}"#, &panel).unwrap(), []);
        let refused = rows(
            r#"[{"title": "One", "actions": [{"label": "x", "run": ["cmd", "/c"]}]}]"#,
            &panel,
        );
        assert!(refused.unwrap_err().contains("\"cmd\" is not in"));
        assert!(
            rows("done", &panel)
                .unwrap_err()
                .contains("did not print JSON")
        );
    }

    #[test]
    fn a_typed_command_line_and_title_become_a_mod() {
        assert_eq!(
            split(r#" gh pr list --search "is open"  "" "#),
            ["gh", "pr", "list", "--search", "is open", ""]
        );
        assert_eq!(folder_name("My Docs!", |_| false), "my-docs");
        assert_eq!(
            folder_name("My Docs", |name| name == "my-docs"),
            "my-docs-2"
        );
        assert_eq!(folder_name("??", |_| false), "mod");
        assert_eq!(
            resolve("~/notes", Path::new("C:/mods/a"), Path::new("C:/me")),
            Path::new("C:/me/notes")
        );
    }

    #[test]
    fn the_shipped_examples_are_valid() {
        let examples = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples")
            .join("mods");
        let found = load(&examples);
        assert!(found.len() >= 2);
        for example in found {
            assert!(example.manifest.is_ok(), "{:?}", example.manifest);
        }
    }

    #[test]
    fn what_went_wrong_is_found_in_what_a_script_printed() {
        let powershell = [
            "\x1b[31;1mWhere-Object: \x1b[0mC:\\councils.ps1:21\x1b[0m",
            "\x1b[31;1mLine |\x1b[0m",
            "\x1b[36;1m  21 | \x1b[0m     $process = Get-Process -Id $_.pid\x1b[0m",
            "\x1b[31;1m     | \x1b[31;1m     ~~~~~~~~~~~\x1b[0m",
            "\x1b[31;1m     | \x1b[31;1mThe orchard gate\x1b[0m",
            "\x1b[31;1m     | \x1b[31;1mis stuck.\x1b[0m",
        ];
        for (said, problem) in [
            (
                powershell.join("\r\n").as_str(),
                "The orchard gate is stuck.",
            ),
            (
                "Traceback (most recent call last):\n  File \"a.py\"\nValueError: no plums",
                "ValueError: no plums",
            ),
            ("\nerror: no plums\nsee the log", "error: no plums"),
        ] {
            assert_eq!(problem_in(&log_text::plain(said)).unwrap(), problem);
        }
    }

    #[test]
    fn a_quiet_command_gives_its_output_or_its_first_problem() {
        let [shell, flags @ ..] = system::SHELL_RUN;
        let run = |line: &str| Run {
            program: shell.to_owned(),
            args: flags
                .iter()
                .chain([&line])
                .map(|&arg| arg.to_owned())
                .collect(),
            folder: None,
        };
        let here = std::env::temp_dir();
        assert_eq!(run_quietly(&run("echo hi"), &here).unwrap().trim(), "hi");
        assert!(run_quietly(&run("exit 3"), &here).is_err());
        let failure = run_whole(LONGEST_RUN, &run("echo oops&& exit 3"), &here);
        assert_eq!(failure, Err("oops".to_owned().into()));
        let long = here.join(format!("lattice-long-{}", std::process::id()));
        fs::create_dir_all(&long).unwrap();
        let line = if cfg!(windows) {
            "ping -n 60 127.0.0.1 >nul& echo late"
        } else {
            "sleep 60; echo late"
        };
        let problem = run_for(Duration::from_secs(1), &run(line), &long).unwrap_err();
        assert!(problem.ends_with("was stopped"), "{problem}");
        assert!((0..100).any(|_| {
            thread::sleep(Duration::from_millis(100));
            fs::remove_dir_all(&long).is_ok()
        }));
    }
}
