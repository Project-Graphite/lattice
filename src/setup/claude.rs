use super::{
    Act, COMPANY, HERE, Kind, PROJECT, Part, Place, Row, Setup, Talk, YOU, above, broken,
    commented, covered, described, field, first_line, form, hidden, is_address, list, objects,
    part, picked, seen, server, server_fields, text,
};
use crate::direct::Model;
use crate::files;
use crate::git::combine;
use crate::wsl;
use regex::Regex;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Instant;
use std::{env, fs, thread};

const QUIET: &str = r#"{"disableAllHooks":true,"apiKeyHelper":""}"#;
const TALKS: [&str; 11] = [
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--no-session-persistence",
    "--strict-mcp-config",
    "--settings",
    QUIET,
    "--setting-sources",
];
const EVERYTHING: &str = "user,project,local";
const ASKED: [&str; 7] = [
    "initialize",
    "get_settings",
    "get_hooks_listing",
    "get_memory_dialog",
    "get_sandbox_dialog",
    "get_skills_dialog",
    "list_permission_rules",
];
const SCOPES: [(&str, &str); 3] = [(YOU, "user"), (PROJECT, "project"), (HERE, "local")];
const SOURCES: [(&str, &str); 3] = [
    (YOU, "userSettings"),
    (PROJECT, "projectSettings"),
    (HERE, "localSettings"),
];
const UNTRUSTED: &str =
    "Claude Code does not trust this folder yet, so what the folder itself brings is left out";

static VARIABLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?i:(?:bearer|basic|digest|token|apikey) +)?\$\{[A-Za-z_][A-Za-z0-9_]*(?::-)?\}$")
        .expect("the pattern is right")
});

fn from(source: &str) -> String {
    match source {
        "user" | "userSettings" => YOU,
        "project" | "projectSettings" => PROJECT,
        "local" | "localSettings" => HERE,
        "policy" | "managed" | "policySettings" => COMPANY,
        "builtin" | "bundled" | "builtInHook" => "Claude Code",
        "plugin" => "A plugin",
        other => other,
    }
    .to_owned()
}

fn same(a: &str, b: &str) -> bool {
    let plain = |path: &str| {
        let path = path.replace('\\', "/");
        let path = path.trim_end_matches('/');
        if cfg!(windows) && path.contains(':') {
            path.to_lowercase()
        } else {
            path.to_owned()
        }
    };
    plain(a) == plain(b)
}

fn project<'a>(config: &'a Value, folder: &Path) -> &'a Value {
    let folder = wsl::shown(folder);
    objects(&config["projects"])
        .find(|(known, _)| same(known, &folder))
        .map_or(&Value::Null, |(_, project)| project)
}

fn main_checkout(root: &Path) -> Option<PathBuf> {
    let [own, shared] = <[PathBuf; 2]>::try_from(combine::folders(root)).ok()?;
    let told = fs::read_to_string(own.join("gitdir")).ok()?;
    let [told, link] = [own.join(told.trim()), root.join(".git")]
        .map(|path| files::resolved(&path).to_string_lossy().into_owned());
    let is_its_own = files::name(&shared) == ".git"
        && own.parent() == Some(&shared.join("worktrees"))
        && same(&told, &link);
    shared.parent().filter(|_| is_its_own).map(PathBuf::from)
}

struct Known {
    config: Value,
    root: PathBuf,
    is_trusted: bool,
    own: PathBuf,
}

impl Known {
    fn new(place: &Place) -> Result<Self, String> {
        let home = place.own_home()?;
        let moved = env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from);
        let moved = moved.filter(|_| wsl::split(&place.folder).is_none());
        let (own, config) = match place.account.clone().or(moved) {
            Some(account) => (account.clone(), account.join(".claude.json")),
            None => (home.join(".claude"), home.join(".claude.json")),
        };
        let config = files::json::<Value>(&config).unwrap_or_default();
        let mut folders = above(&place.folder);
        let main = folders.last().and_then(|root| main_checkout(root));
        folders.extend(main.as_deref());
        let mut known = folders.iter().map(|folder| project(&config, folder));
        Ok(Self {
            is_trusted: place.has_project()
                && known.any(|known| known["hasTrustDialogAccepted"] == true),
            root: folders
                .last()
                .map_or_else(|| place.folder.clone(), PathBuf::from),
            config,
            own,
        })
    }

    fn settings(&self, source: &str, folder: &Path) -> Option<PathBuf> {
        let path = match source {
            "userSettings" => self.own.join("settings.json"),
            "projectSettings" => folder.join(".claude").join("settings.json"),
            "localSettings" => folder.join(".claude").join("settings.local.json"),
            _ => return None,
        };
        path.is_file().then_some(path)
    }
}

fn ask(place: &Place, sources: &str, asked: &[&str]) -> Result<HashMap<String, Value>, String> {
    let mut talk = Talk::start(place.call(&TALKS, &[sources])?)?;
    for subtype in asked {
        talk.say(&json!({
            "type": "control_request", "request_id": subtype, "request": {"subtype": subtype}
        }))?;
    }
    let (mut answers, since) = (HashMap::new(), Instant::now());
    while answers.len() < asked.len() {
        let mut said = talk.hear(since)?;
        if said["type"] == "control_response" {
            let id = text(&said["response"]["request_id"]).to_owned();
            answers.insert(id, said["response"]["response"].take());
        }
    }
    Ok(answers)
}

pub fn models(place: &Place) -> Result<Vec<Model>, String> {
    let answers = ask(place, "user", &["initialize", "get_settings"])?;
    let applied = &answers["get_settings"]["applied"];
    Ok(offered(
        &answers["initialize"],
        applied["ultracodeAvailable"] == true,
    ))
}

fn offered(said: &Value, has_ultracode: bool) -> Vec<Model> {
    list(&said["models"])
        .filter_map(|model| {
            let key = model["value"].as_str()?;
            let is_fast = model["supportsFastMode"] == true;
            Some(Model {
                key: key.to_owned(),
                id: text(&model["resolvedModel"]).to_owned(),
                name: model["displayName"].as_str().unwrap_or(key).to_owned(),
                about: text(&model["description"]).to_owned(),
                efforts: list(&model["supportedEffortLevels"])
                    .map(|effort| text(effort).to_owned())
                    .collect(),
                has_ultracode,
                speeds: Vec::from_iter(is_fast.then(|| ("on".to_owned(), "Fast".to_owned()))),
            })
        })
        .collect()
}

pub fn read(place: &Place) -> Result<Setup, String> {
    let known = Known::new(place)?;
    let is_trusted = known.is_trusted;
    let sources = if is_trusted { EVERYTHING } else { "user" };
    let listed = |args: &[&str]| {
        let said = place.run(args, &[], "")?;
        serde_json::from_str::<Value>(&said).map_err(|_| "it gave no list".to_owned())
    };
    let (answers, plugins, markets) = thread::scope(|scope| {
        let plugins = scope.spawn(|| listed(&["plugin", "list", "--json"]));
        let markets = scope.spawn(|| listed(&["plugin", "marketplace", "list", "--json"]));
        let answers = ask(place, sources, &ASKED);
        let [plugins, markets] = [plugins, markets].map(|asked| asked.join());
        (answers, plugins, markets)
    });
    let is_left_out = place.has_project() && !is_trusted;
    let mut notes = Vec::from_iter(is_left_out.then(|| UNTRUSTED.to_owned()));
    let mut listed = |said: thread::Result<Result<Value, String>>, what: &str| {
        let said = said.unwrap_or_else(|_| Err("it did not finish".to_owned()));
        said.unwrap_or_else(|problem| {
            notes.push(format!("Claude Code did not list its {what}: {problem}"));
            Value::Null
        })
    };
    let plugins = listed(plugins, "plugins");
    let plugins = in_use(&plugins, place);
    let markets = listed(markets, "marketplaces");
    let mut answers = answers?;
    let mut told = |name: &str| answers.remove(name).unwrap_or_default();
    let started = told("initialize");
    let settings = told("get_settings");
    let hooks = told("get_hooks_listing");
    let rules = told("list_permission_rules");
    let places = if is_trusted {
        &SOURCES[..]
    } else {
        &SOURCES[..1]
    };
    let scopes = if is_trusted {
        &SCOPES[..]
    } else {
        &SCOPES[..1]
    };
    let parts = [
        Part {
            forms: vec![form("Add a server", server_fields(true), scopes)],
            ..part(
                Kind::Servers,
                servers(place, &known, &plugins, &settings["effective"]),
            )
        },
        Part {
            forms: vec![form(
                "Add a marketplace",
                vec![field(
                    "Marketplace",
                    "owner/repository, an address or a folder",
                )],
                &[],
            )],
            has_more: list(&markets).next().is_some(),
            ..part(Kind::Plugins, plugged(&plugins, &markets))
        },
        part(Kind::Skills, skills(&told("get_skills_dialog"), is_trusted)),
        part(Kind::Hooks, hooked(&hooks, &settings, &known, place)),
        Part {
            forms: vec![form(
                "Add a rule",
                vec![
                    picked(
                        "Then",
                        &[("allow", "Allow"), ("ask", "Ask"), ("deny", "Deny")],
                    ),
                    field("Rule", "Bash(npm test:*), or Read(./secrets/**)"),
                ],
                places,
            )],
            ..part(Kind::Rules, ruled(&rules["state"], &known, place))
        },
        part(Kind::Memory, remembered(&told("get_memory_dialog"), place)),
        part(Kind::Styles, styled(&started, is_trusted)),
        part(
            Kind::Sandbox,
            boxed(&told("get_sandbox_dialog"), is_trusted),
        ),
        part(Kind::Account, signed_in(&started)),
    ];
    Ok(Setup {
        parts: parts.into(),
        notes,
    })
}

fn in_use<'a>(listed: &'a Value, place: &Place) -> Vec<&'a Value> {
    let folder = wsl::shown(&place.folder);
    let here = list(listed).filter(|plugin| {
        let path = plugin["projectPath"].as_str();
        path.is_none_or(|path| place.has_project() && same(path, &folder))
    });
    let rank = |plugin: &Value| {
        let mut scopes = SCOPES.iter();
        let rank = scopes.position(|(_, scope)| plugin["scope"] == *scope);
        rank.unwrap_or(SCOPES.len())
    };
    let decides = |plugin: &&Value| {
        let mut others = here.clone().filter(|other| other["id"] == plugin["id"]);
        others.all(|other| rank(other) <= rank(plugin))
    };
    here.clone().filter(decides).collect()
}

fn servers(place: &Place, known: &Known, plugins: &[&Value], settings: &Value) -> Vec<Row> {
    let own = project(&known.config, &known.root);
    let is_trusted = known.is_trusted;
    let names = |value: &Value, name: &str| list(value).any(|known| known == name);
    let off_here =
        |name: &str| names(&own["disabledMcpServers"], name).then(|| "Off here".to_owned());
    let placed = |name: &String, set: &Value, scope: &str, is_removed: bool| {
        let row = server(name, set);
        let signs_in = is_address(&row.about) && (scope != "project" || is_trusted);
        let signs = signs_in.then_some([Act::SignIn, Act::SignOut]);
        Row {
            key: format!("{scope}/{name}"),
            from: from(scope),
            state: off_here(name),
            acts: signs
                .into_iter()
                .flatten()
                .chain(is_removed.then_some(Act::Remove))
                .collect(),
            handle: json!({"scope": scope}),
            ..row
        }
    };
    let yours = objects(&known.config["mcpServers"]);
    let here = objects(&own["mcpServers"]);
    let mut rows = yours
        .map(|(name, set)| placed(name, set, "user", true))
        .chain(here.map(|(name, set)| placed(name, set, "local", true)))
        .collect::<Vec<_>>();
    for folder in above(&place.folder) {
        let file = folder.join(".mcp.json");
        let Ok(written) = seen(&file).and_then(|text| commented::value(&text)) else {
            rows.push(broken(&file, PROJECT));
            continue;
        };
        let is_own = folder == place.folder;
        rows.extend(objects(&written["mcpServers"]).map(|(name, set)| Row {
            state: if names(&settings["disabledMcpjsonServers"], name) {
                Some("Refused".to_owned())
            } else if settings["enableAllProjectMcpServers"] != true
                && !names(&settings["enabledMcpjsonServers"], name)
            {
                Some("Not approved yet".to_owned())
            } else {
                off_here(name)
            },
            file: Some(file.clone()),
            ..placed(name, set, "project", is_own && is_trusted)
        }));
    }
    rows.extend(plugins.iter().flat_map(|plugin| {
        let id = text(&plugin["id"]);
        let is_on = plugin["enabled"] == true;
        let plugin_name = named(id).0;
        objects(&plugin["mcpServers"]).map(move |(name, set)| Row {
            key: format!("{id}/{name}"),
            from: format!("Plugin {plugin_name}"),
            state: match is_on {
                true => off_here(&format!("plugin:{plugin_name}:{name}")),
                false => Some("Its plugin is off".to_owned()),
            },
            ..server(name, set)
        })
    }));
    rows
}

fn named(id: &str) -> (&str, &str) {
    id.rsplit_once('@').unwrap_or((id, ""))
}

fn on_or_off(is_on: bool) -> String {
    if is_on { "On" } else { "Off" }.to_owned()
}

fn plugged(plugins: &[&Value], markets: &Value) -> Vec<Row> {
    let plugins = plugins.iter().map(|plugin| {
        let id = text(&plugin["id"]);
        let (name, market) = named(id);
        let is_on = plugin["enabled"] == true;
        let is_free = SCOPES.iter().any(|(_, scope)| plugin["scope"] == *scope);
        let is_installed = is_free && plugin["installedAt"].is_string();
        let changes = is_installed.then_some([Act::Update, Act::Remove]);
        let switch = is_free.then_some(Act::Switch(true));
        let version = Some(text(&plugin["version"])).filter(|version| *version != "unknown");
        let about = plugin["summary"]
            .as_str()
            .or(plugin["description"].as_str());
        let about = version.into_iter().chain(about).collect::<Vec<_>>();
        Row {
            key: id.to_owned(),
            name: plugin["displayName"].as_str().unwrap_or(name).to_owned(),
            about: about.join(" · "),
            from: match market {
                "builtin" => from(market),
                _ => format!("{}, from {market}", from(text(&plugin["scope"]))),
            },
            state: (!is_free).then(|| on_or_off(is_on)),
            on: Some(is_on),
            acts: switch
                .into_iter()
                .chain(changes.into_iter().flatten())
                .collect(),
            handle: json!({"scope": plugin["scope"]}),
            ..Row::default()
        }
    });
    let markets = list(markets).map(|market| {
        let name = text(&market["name"]);
        let found = ["repo", "url", "path"]
            .iter()
            .find_map(|key| market[*key].as_str());
        Row {
            key: format!("marketplace {name}"),
            name: name.to_owned(),
            about: covered(found.unwrap_or_default()),
            from: "Marketplace".to_owned(),
            acts: vec![Act::Update, Act::Remove],
            handle: json!({"market": name}),
            ..Row::default()
        }
    });
    let mut rows = plugins.collect::<Vec<_>>();
    rows.sort_by_key(|row| row.from == from("builtin"));
    rows.extend(markets);
    rows
}

pub fn more(place: &Place) -> Result<Vec<Row>, String> {
    let said = place.run(&["plugin", "list", "--available", "--json"], &[], "")?;
    let said = serde_json::from_str::<Value>(&said)
        .map_err(|_| "Claude Code did not list its plugins".to_owned())?;
    Ok(list(&said["available"])
        .map(|plugin| {
            let id = text(&plugin["pluginId"]);
            let (name, market) = named(id);
            Row {
                key: id.to_owned(),
                name: plugin["name"].as_str().unwrap_or(name).to_owned(),
                about: first_line(text(&plugin["description"])),
                from: market.to_owned(),
                acts: vec![Act::Install],
                ..Row::default()
            }
        })
        .collect())
}

fn skills(said: &Value, is_trusted: bool) -> Vec<Row> {
    list(&said["skills"])
        .map(|skill| {
            let name = text(&skill["name"]);
            let is_free = is_trusted && skill["locked_by"].is_null();
            let states = [
                ("on", "On"),
                ("name-only", "Only its name"),
                ("user-invocable-only", "Only when you call it"),
                ("off", "Off"),
            ];
            let state = text(&skill["state"]);
            let plugin = name.split_once(':').map(|(plugin, _)| plugin);
            let source = text(&skill["source"]);
            let shown = states.iter().find(|(key, _)| *key == state);
            Row {
                key: name.to_owned(),
                name: skill["display_name"].as_str().unwrap_or(name).to_owned(),
                about: first_line(text(&skill["description"])),
                from: match plugin.filter(|_| source == "plugin") {
                    Some(plugin) => format!("Plugin {plugin}"),
                    None => from(source),
                },
                state: { shown.filter(|_| !is_free) }.map(|(_, name)| (*name).to_owned()),
                choices: { states.iter().filter(|_| is_free) }
                    .map(|(key, name)| ((*key).to_owned(), (*name).to_owned()))
                    .collect(),
                chosen: Some(state.to_owned()),
                handle: json!({"handles": skill["handles"]}),
                ..Row::default()
            }
        })
        .collect()
}

fn hooked(said: &Value, settings: &Value, known: &Known, place: &Place) -> Vec<Row> {
    let are_off = list(&settings["sources"])
        .filter(|one| one["source"] != "flagSettings")
        .any(|one| one["settings"]["disableAllHooks"] == true);
    list(&said["hooks"])
        .enumerate()
        .map(|(at, hook)| {
            let (event, matcher) = (text(&hook["event"]), text(&hook["matcher"]));
            let source = text(&hook["source"]);
            let runs = ["commandText", "displayText", "contentLabel"]
                .iter()
                .find_map(|key| hook[*key].as_str());
            let editable = &hook["editable"];
            Row {
                key: format!("{at} {event}"),
                name: match matcher {
                    "" => event.to_owned(),
                    matcher => format!("{event} · {matcher}"),
                },
                about: covered(runs.unwrap_or_default()),
                from: match hook["pluginName"].as_str() {
                    Some(plugin) => format!("Plugin {}", named(plugin).0),
                    None => from(source),
                },
                state: are_off.then(|| "All hooks are off".to_owned()),
                file: known.settings(source, &place.folder),
                acts: Vec::from_iter((!editable.is_null()).then_some(Act::Remove)),
                handle: json!({"source": source, "event": event, "target": {
                    "event": event, "matcher": editable["matcher"], "hook": editable["config"]
                }}),
                ..Row::default()
            }
        })
        .collect()
}

fn ruled(state: &Value, known: &Known, place: &Place) -> Vec<Row> {
    let mut rows = list(&state["rules"])
        .map(|rule| {
            let (behavior, source) = (text(&rule["behavior"]), text(&rule["source"]));
            let raw = text(&rule["rule"]);
            Row {
                key: format!("{source} {behavior} {raw}"),
                name: hidden(raw),
                from: from(source),
                state: Some(
                    match behavior {
                        "allow" => "Allow",
                        "ask" => "Ask",
                        _ => "Deny",
                    }
                    .to_owned(),
                ),
                file: known.settings(source, &place.folder),
                acts: Vec::from_iter(
                    (text(&rule["editability"]) == "editable").then_some(Act::Remove),
                ),
                handle: json!({"rule": raw, "behavior": behavior, "source": source}),
                ..Row::default()
            }
        })
        .collect::<Vec<_>>();
    rows.sort_by_key(|row| match row.state.as_deref() {
        Some("Allow") => 0,
        Some("Ask") => 1,
        _ => 2,
    });
    rows
}

fn remembered(said: &Value, place: &Place) -> Vec<Row> {
    let auto = &said["auto_memory"];
    let switch = auto["enabled"].as_bool().map(|on| Row {
        key: "auto memory".to_owned(),
        name: "Auto memory".to_owned(),
        from: YOU.to_owned(),
        on: Some(on),
        acts: Vec::from_iter((auto["toggleable"] == true).then_some(Act::Switch(true))),
        ..Row::default()
    });
    let written = |one: &Value| {
        let path = one["path"].as_str()?;
        let file = place.outside(path);
        let label = one["label"].as_str().or(one["name"].as_str());
        let label = label.filter(|label| *label != path);
        Some(Row {
            key: path.to_owned(),
            name: label.map_or_else(|| files::name(&file), str::to_owned),
            about: path.to_owned(),
            from: match text(&one["kind"]) {
                "user" => YOU,
                "project" => PROJECT,
                _ => "Read along",
            }
            .to_owned(),
            is_missing: one["exists"] == false,
            file: Some(file),
            ..Row::default()
        })
    };
    let kept = list(&said["memories"]).filter_map(|one| {
        Some(Row {
            from: "Auto memory".to_owned(),
            ..written(one)?
        })
    });
    switch
        .into_iter()
        .chain(list(&said["files"]).filter_map(written))
        .chain(kept)
        .collect()
}

fn styled(started: &Value, is_trusted: bool) -> Vec<Row> {
    let styles = list(&started["available_output_styles"]).map(text);
    let choices = styles
        .map(|style| {
            let name = if style == "default" { "Usual" } else { style };
            (style.to_owned(), name.to_owned())
        })
        .collect::<Vec<_>>();
    if choices.is_empty() {
        return Vec::new();
    }
    let row = Row {
        key: "output style".to_owned(),
        name: "How it answers".to_owned(),
        ..Row::default()
    };
    let chosen = started["output_style"].as_str();
    vec![match is_trusted {
        true => Row {
            from: HERE.to_owned(),
            choices,
            chosen: chosen.map(str::to_owned),
            ..row
        },
        false => Row {
            state: { choices.into_iter() }
                .find(|(style, _)| Some(style.as_str()) == chosen)
                .map(|(_, name)| name),
            ..row
        },
    }]
}

fn boxed(said: &Value, is_trusted: bool) -> Vec<Row> {
    let row = Row {
        key: "mode".to_owned(),
        name: "Commands run in a sandbox".to_owned(),
        ..Row::default()
    };
    if said["supported"] != true {
        let about = match text(&said["unsupported_reason"]) {
            "platform" => "Claude Code has no sandbox on this system".to_owned(),
            reason => format!("Claude Code cannot use it here: {reason}"),
        };
        return vec![Row { about, ..row }];
    }
    let is_on = said["mode"] != "disabled";
    let is_locked = said["locked"] == true;
    vec![if is_locked || !is_trusted {
        Row {
            from: if is_locked { COMPANY } else { "" }.to_owned(),
            state: Some(on_or_off(is_on)),
            ..row
        }
    } else {
        Row {
            from: HERE.to_owned(),
            on: Some(is_on),
            acts: vec![Act::Switch(true)],
            ..row
        }
    }]
}

fn signed_in(started: &Value) -> Vec<Row> {
    let account = &started["account"];
    let said = |key: &str| account[key].as_str().filter(|said| *said != "none");
    let email = said("email");
    let plan = [said("organization"), said("subscriptionType")];
    let key = said("apiKeySource").map(|key| format!("A key from {key}"));
    let is_in = email.is_some() || said("tokenSource").is_some();
    let name = match (email, &key) {
        (Some(email), _) => email.to_owned(),
        (None, _) if is_in => "Signed in".to_owned(),
        (None, Some(key)) => key.clone(),
        (None, None) => "Not signed in".to_owned(),
    };
    let mut rows = vec![Row {
        key: "account".to_owned(),
        name,
        about: plan.into_iter().flatten().collect::<Vec<_>>().join(" · "),
        acts: if is_in {
            vec![Act::SignIn, Act::SignOut]
        } else {
            vec![Act::SignIn]
        },
        ..Row::default()
    }];
    if let Some(version) = started["claude_code_version"].as_str() {
        rows.push(Row {
            key: "version".to_owned(),
            name: format!("Claude Code {version}"),
            ..Row::default()
        });
    }
    rows
}

fn edit(place: &Place, command: &str, said: &Value) -> Result<(), String> {
    let answer = place.run(&[command, "--json"], &[], &said.to_string())?;
    let last = answer.lines().rev().find(|line| !line.trim().is_empty());
    let answer = last.and_then(|line| serde_json::from_str::<Value>(line).ok());
    let answer = answer.unwrap_or_default();
    if answer["ok"] == true || !answer["stored"].is_null() {
        return Ok(());
    }
    let refusal = &answer["refusal"];
    let why = [&answer["error"], &refusal["message"], &refusal["code"]];
    let why = why.iter().find_map(|why| why.as_str());
    let file = refusal["file"].as_str().map(|file| format!(" {file}"));
    Err(super::told(&format!(
        "Claude Code did not change it: {}{}",
        why.unwrap_or("it gave no reason"),
        file.unwrap_or_default()
    )))
}

fn plugin(place: &Place, args: &[&str], id: &str) -> Result<(), String> {
    let args = [&["plugin"], args, &["--"]].concat();
    place.run(&args, &[id], "").map(drop).map_err(|problem| {
        let told = serde_json::from_str::<Value>(&problem).unwrap_or_default();
        let told = told["message"].as_str().or(told["error"].as_str());
        told.map_or(problem.clone(), str::to_owned)
    })
}

pub fn act(place: &Place, kind: Kind, row: &Row, act: &Act) -> Result<(), String> {
    let scope = text(&row.handle["scope"]);
    let is_market = !row.handle["market"].is_null();
    match (kind, act) {
        (Kind::Servers, Act::Remove) => place
            .run(&["mcp", "remove", "--scope", scope, "--"], &[&row.name], "")
            .map(drop),
        (Kind::Plugins, Act::Update) if is_market => {
            plugin(place, &["marketplace", "update"], &row.name)
        }
        (Kind::Plugins, Act::Remove) if is_market => {
            plugin(place, &["marketplace", "remove"], &row.name)
        }
        (Kind::Plugins, Act::Switch(on)) => {
            let verb = if *on { "enable" } else { "disable" };
            plugin(place, &[verb, "--json", "--scope", scope], &row.key)
        }
        (Kind::Plugins, Act::Install) => plugin(place, &["install", "--json"], &row.key),
        (Kind::Plugins, Act::Update) => plugin(place, &["update", "--scope", scope], &row.key),
        (Kind::Plugins, Act::Remove) => {
            plugin(place, &["uninstall", "--json", "--scope", scope], &row.key)
        }
        (Kind::Skills, Act::Choose(state)) => {
            let mut said = json!({"name": row.key, "state": state});
            if !row.handle["handles"].is_null() {
                said["handles"] = row.handle["handles"].clone();
            }
            edit(place, "edit-skill-overrides", &said)
        }
        (Kind::Hooks, Act::Remove) => {
            let mut said = row.handle.clone();
            said["op"] = "remove".into();
            edit(place, "edit-hook", &said)
        }
        (Kind::Rules, Act::Remove) => {
            let mut said = row.handle.clone();
            said["op"] = "remove".into();
            edit(place, "edit-permission-rules", &said)
        }
        (Kind::Memory, Act::Switch(on)) => edit(
            place,
            "edit-memory-settings",
            &json!({"autoMemoryEnabled": on}),
        ),
        (Kind::Styles, Act::Choose(style)) => {
            let args = [
                "-p",
                "--no-session-persistence",
                "--strict-mcp-config",
                "--settings",
                QUIET,
            ];
            let said = place.run(&args, &[&format!("/output-style {style}")], "")?;
            match said.contains("set to") {
                true => Ok(()),
                false => Err(super::told(&said)),
            }
        }
        (Kind::Sandbox, Act::Switch(on)) => {
            let mode = if *on { "regular" } else { "disabled" };
            edit(place, "edit-sandbox-settings", &json!({"mode": mode}))
        }
        _ => Err("Claude Code cannot do that".to_owned()),
    }
}

pub fn add(place: &Place, kind: Kind, values: &[String], to: &str) -> Result<(), String> {
    let value = |at: usize| values.get(at).map_or("", |value| value.trim());
    match kind {
        Kind::Servers
            if to == "project" && !value(3).is_empty() && !VARIABLE.is_match(value(3)) =>
        {
            Err("A project's servers are in a file that others may get, so a key does not belong there. Add it for you, or write only ${NAME} to use a variable of that name".to_owned())
        }
        Kind::Servers => {
            let mut set = described(value(1), value(2), value(3), "headers")?;
            set["type"] = if is_address(value(1)) {
                "http"
            } else {
                "stdio"
            }
            .into();
            let args = ["mcp", "add-json", "--scope", to, "--"];
            place
                .run(&args, &[value(0), "-"], &set.to_string())
                .map(drop)
        }
        Kind::Plugins => plugin(place, &["marketplace", "add"], value(0)),
        Kind::Rules => edit(
            place,
            "edit-permission-rules",
            &json!({"op": "add", "behavior": value(0), "rules": [value(1)], "destination": to}),
        ),
        _ => Err("Claude Code cannot do that".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::Agent;

    fn place(name: &str) -> Place {
        let home = std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
        let folder = home.join("orchard");
        fs::create_dir_all(&folder).unwrap();
        Place {
            agent: Agent::Claude,
            folder,
            account: Some(home.clone()),
            home,
        }
    }

    fn known(place: &Place, config: &Value) -> Known {
        fs::write(place.home.join(".claude.json"), config.to_string()).unwrap();
        Known::new(place).unwrap()
    }

    #[test]
    fn a_model_brings_only_what_claude_says_it_has() {
        let said = json!({"models": [
            {"value": "opus", "resolvedModel": "claude-opus-9", "displayName": "Opus 9",
             "description": "Most capable", "supportsFastMode": true,
             "supportedEffortLevels": ["low", "high"]},
            {"value": "haiku", "displayName": "Haiku 9"},
            {"displayName": "Not to be picked"}
        ]});
        let models = offered(&said, true);
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "claude-opus-9");
        assert_eq!(models[0].efforts, ["low", "high"]);
        assert_eq!(models[0].speeds, [("on".to_owned(), "Fast".to_owned())]);
        assert!(models[1].efforts.is_empty() && models[1].speeds.is_empty());
        assert!(models[1].has_ultracode && !offered(&said, false)[0].has_ultracode);
    }

    #[test]
    fn a_folder_is_trusted_only_with_its_own_repository() {
        let mut place = place("trust");
        let orchard = place.folder.clone();
        let tree = place.home.join("tree");
        let shared = orchard.join(".git");
        let own = shared.join("worktrees").join("tree");
        for folder in ["plums", "nested/.git"].map(|name| orchard.join(name)) {
            fs::create_dir_all(folder).unwrap();
        }
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("commondir"), "../..\n").unwrap();
        let back = |tree: &Path| format!("{}\n", tree.join(".git").display());
        fs::write(own.join("gitdir"), back(&tree)).unwrap();
        fs::create_dir_all(tree.join("plums")).unwrap();
        fs::write(tree.join(".git"), format!("gitdir: {}\n", own.display())).unwrap();
        fs::create_dir_all(place.home.join("shed").join("plums")).unwrap();
        let [borrowed, made_up] = ["borrowed", "made-up"].map(|name| place.home.join(name));
        fs::create_dir_all(&borrowed).unwrap();
        fs::copy(tree.join(".git"), borrowed.join(".git")).unwrap();
        let entry = made_up.join("worktrees").join("tree");
        fs::create_dir_all(&entry).unwrap();
        fs::write(made_up.join(".git"), "gitdir: worktrees/tree\n").unwrap();
        fs::write(entry.join("commondir"), shared.to_string_lossy().as_ref()).unwrap();
        fs::write(entry.join("gitdir"), back(&made_up)).unwrap();
        let mut trusts = |trusted: &Path, folder: &Path| {
            let config = json!({"projects": {
                (trusted.to_string_lossy()): {"hasTrustDialogAccepted": true}
            }});
            place.folder = folder.to_owned();
            let known = known(&place, &config);
            (known.is_trusted, files::name(&known.root))
        };
        let named = |is_trusted, root: &str| (is_trusted, root.to_owned());
        assert_eq!(trusts(&orchard, &orchard), named(true, "orchard"));
        assert_eq!(
            trusts(&orchard, &orchard.join("plums")),
            named(true, "orchard")
        );
        assert_eq!(
            trusts(&orchard, &orchard.join("nested")),
            named(false, "nested")
        );
        assert_eq!(
            trusts(&orchard, &tree.join("plums")),
            named(true, "orchard")
        );
        assert_eq!(trusts(&tree, &tree), named(true, "orchard"));
        assert_eq!(trusts(&tree, &orchard), named(false, "orchard"));
        assert_eq!(trusts(&orchard, &borrowed), named(false, "borrowed"));
        assert_eq!(trusts(&orchard, &made_up), named(false, "made-up"));
        let shed = orchard.with_file_name("shed");
        assert_eq!(trusts(&shed, &shed.join("plums")), named(false, "plums"));
        let home = place.home.clone();
        place.folder.clone_from(&home);
        let config = json!({"projects": {
            (home.to_string_lossy()): {"hasTrustDialogAccepted": true}
        }});
        assert!(!known(&place, &config).is_trusted);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_server_of_a_project_tells_whether_you_let_it_in() {
        let place = place("servers");
        let gate = json!({"mcpServers": {"gate": {"command": "gate", "env": {"GATE_KEY": "plum"}},
            "well": {"type": "http", "url": "https://well.example/mcp"}}});
        fs::write(place.folder.join(".mcp.json"), gate.to_string()).unwrap();
        let config = |is_trusted: bool| {
            let off = ["garden", "well", "plugin:rake:tine"];
            json!({
                "mcpServers": {"garden": {"command": "npx", "args": ["garden"]}},
                "projects": {(place.folder.to_string_lossy()): {
                    "disabledMcpServers": off, "hasTrustDialogAccepted": is_trusted
                }}
            })
        };
        let plugins = [
            json!({"id": "shears@market", "enabled": false,
                "mcpServers": {"blade": {"command": "blade"}}}),
            json!({"id": "rake@market", "enabled": true,
                "mcpServers": {"tine": {"command": "tine"}}}),
        ];
        let plugins = plugins.iter().collect::<Vec<_>>();
        let settings = json!({"enabledMcpjsonServers": ["gate"]});
        let rows = servers(&place, &known(&place, &config(false)), &plugins, &settings);
        let shown = rows.iter().map(|row| {
            let state = row.state.as_deref().unwrap_or_default();
            [&*row.name, &*row.from, state].join(" | ")
        });
        assert_eq!(
            shown.collect::<Vec<_>>(),
            [
                "garden | You | Off here",
                "gate | This project | ",
                "well | This project | Not approved yet",
                "blade | Plugin shears | Its plugin is off",
                "tine | Plugin rake | Off here"
            ]
        );
        assert!(rows.iter().all(|row| !row.about.contains("plum")));
        assert_eq!(rows[0].acts, [Act::Remove]);
        assert!(rows[1..].iter().all(|row| row.acts.is_empty()));
        let settings =
            json!({"enableAllProjectMcpServers": true, "disabledMcpjsonServers": ["gate"]});
        let known = known(&place, &config(true));
        let trusted = servers(&place, &known, &plugins, &settings);
        assert_eq!(trusted[1].state.as_deref(), Some("Refused"));
        assert_eq!(trusted[2].state.as_deref(), Some("Off here"));
        assert_eq!(
            trusted[2].acts,
            [Act::SignIn, Act::SignOut, Act::Remove],
            "a sign-in runs only for a server of a folder that is trusted"
        );
        fs::write(place.folder.join(".mcp.json"), "{\"mcpServers\": ").unwrap();
        let broken = &servers(&place, &known, &plugins, &settings)[1];
        assert_eq!(broken.state.as_deref(), Some("Has a mistake in it"));
        assert!(broken.acts.is_empty() && broken.file.is_some());
        fs::remove_dir_all(place.home).unwrap();
    }

    #[test]
    fn a_plugin_shows_once_with_the_place_that_decides() {
        let mut place = place("plugins");
        let folder = place.folder.to_string_lossy().into_owned();
        let at = "2026-05-01T08:00:00Z";
        let said = json!([
            {"id": "shears@market", "scope": "user", "enabled": true, "installedAt": at},
            {"id": "shears@market", "scope": "project", "enabled": true, "installedAt": at,
             "projectPath": folder},
            {"id": "rake@market", "scope": "project", "enabled": true, "installedAt": at,
             "projectPath": place.home.join("tidepool").to_string_lossy()},
            {"id": "plums@skills-dir", "scope": "user", "enabled": true},
            {"id": "gate@market", "scope": "managed", "enabled": true, "installedAt": at}
        ]);
        let shown = |place: &Place| {
            let rows = plugged(&in_use(&said, place), &Value::Null);
            let rows = rows.into_iter().map(|row| {
                assert_eq!(row.acts.is_empty(), row.state.is_some());
                format!("{} | {} | {}", row.name, row.from, row.acts.len())
            });
            rows.collect::<Vec<_>>()
        };
        assert_eq!(
            shown(&place),
            [
                "shears | This project, from market | 3",
                "plums | You, from skills-dir | 1",
                "gate | Your organisation, from market | 0"
            ]
        );
        place.folder.clone_from(&place.home);
        assert_eq!(shown(&place)[0], "shears | You, from market | 3");
        fs::remove_dir_all(place.home).unwrap();
    }

    #[test]
    fn a_key_is_never_written_into_the_file_a_project_shares() {
        let place = place("shared");
        for key in [
            "plum",
            "plum${GATE}",
            "${GATE}plum",
            "${GATE:-plum}",
            "Bearer plum${GATE}",
            "plum ${GATE}",
            "${GATE} ${WELL:-plum}",
        ] {
            let values = ["garden", "npx garden", "GARDEN_KEY", key].map(str::to_owned);
            let refused = add(&place, Kind::Servers, &values, "project").unwrap_err();
            assert!(refused.contains("${NAME}") && !refused.contains("plum"));
        }
        for key in ["${GATE}", "${GATE_2:-}", "Bearer ${GATE}", "token ${GATE}"] {
            assert!(VARIABLE.is_match(key), "{key}");
        }
        assert!(!place.folder.join(".mcp.json").exists());
        fs::remove_dir_all(place.home).unwrap();
    }

    #[test]
    fn the_sandbox_is_a_switch_only_where_it_can_be_changed() {
        let told = |said: Value, is_trusted| {
            let row = boxed(&said, is_trusted).remove(0);
            (row.on, row.state.unwrap_or_default(), row.acts.len())
        };
        let shown = |said| told(said, true);
        for (mode, is_on) in [("auto-allow", true), ("regular", true), ("disabled", false)] {
            let said = json!({"supported": true, "locked": false, "mode": mode});
            assert_eq!(shown(said.clone()), (Some(is_on), String::new(), 1));
            assert_eq!(told(said, false), (None, on_or_off(is_on), 0));
        }
        let locked = json!({"supported": true, "locked": true, "mode": "auto-allow"});
        assert_eq!(shown(locked), (None, "On".to_owned(), 0));
        let missing = json!({"supported": false, "unsupported_reason": "platform"});
        assert_eq!(shown(missing), (None, String::new(), 0));
    }

    #[test]
    fn what_claude_locks_can_be_read_and_not_changed() {
        let place = place("locked");
        let known = known(&place, &Value::Null);
        let said = json!({"rules": [
            {"behavior": "deny", "source": "policySettings", "rule": "Read(./keys/**)"},
            {"behavior": "allow", "source": "userSettings", "rule": "Bash(npm test:*)",
             "editability": "editable"}
        ]});
        let rows = ruled(&said, &known, &place);
        assert_eq!(rows[0].state.as_deref(), Some("Allow"));
        assert_eq!(rows[0].acts, [Act::Remove]);
        assert_eq!(rows[1].from, COMPANY);
        assert!(rows[1].acts.is_empty());

        let said = json!({"skills": [
            {"name": "harvest", "source": "project", "state": "on", "description": "\nPicks\nmore"},
            {"name": "shears:prune", "source": "plugin", "state": "off", "locked_by": "plugin"}
        ]});
        let untrusted = skills(&said, false).remove(0);
        assert!(untrusted.choices.is_empty() && untrusted.state.as_deref() == Some("On"));
        let rows = skills(&said, true);
        assert_eq!((rows[0].choices.len(), &*rows[0].about), (4, "Picks"));
        assert!(rows[1].choices.is_empty());
        assert_eq!(rows[1].from, "Plugin shears");
        assert_eq!(rows[1].state.as_deref(), Some("Off"));

        let said =
            json!({"available_output_styles": ["default", "Plain"], "output_style": "default"});
        let style = |is_trusted| styled(&said, is_trusted).remove(0);
        assert_eq!(style(true).choices.len(), 2);
        let locked = style(false);
        assert!(locked.choices.is_empty());
        assert_eq!(locked.state.as_deref(), Some("Usual"));
        fs::remove_dir_all(place.home).unwrap();
    }
}
