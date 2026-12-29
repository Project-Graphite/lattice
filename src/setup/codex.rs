use super::{
    Act, COMPANY, Form, Kind, PROJECT, Part, Place, Row, Setup, Talk, YOU, above, covered,
    described, field, first_line, form, hidden, instructions, is_address, list, objects, part,
    server, server_fields, text, told,
};
use crate::direct::{Model, codex};
use crate::files;
use crate::wsl;
use serde_json::{Map, Value, json};
use std::path::Path;
use std::time::Instant;

const UNTRUSTED: &str = "Folder not yet trusted by Codex. Project configuration excluded";
const APPROVALS: [(&str, &str); 3] = [
    ("untrusted", "Before actions not known to be safe"),
    ("on-request", "When extra permissions are needed"),
    ("never", "Never"),
];
const SEARCHES: [(&str, &str); 4] = [
    ("disabled", "Off"),
    ("cached", "Cached pages"),
    ("indexed", "Indexed pages"),
    ("live", "Live"),
];
const SANDBOXES: [(&str, &str); 3] = [
    ("read-only", "Read only"),
    ("workspace-write", "Write in project"),
    ("danger-full-access", "No sandbox"),
];
const LENGTHS: [(&str, &str); 3] = [("low", "Short"), ("medium", "Medium"), ("high", "Long")];
const SUMMARIES: [(&str, &str); 4] = [
    ("auto", "Automatic"),
    ("concise", "Short"),
    ("detailed", "Detailed"),
    ("none", "None"),
];

fn ask(place: &Place, asked: &[(&str, Value)]) -> Result<Vec<Result<Value, String>>, String> {
    ask_with(place, &[], asked)
}

fn ask_with(
    place: &Place,
    args: &[String],
    asked: &[(&str, Value)],
) -> Result<Vec<Result<Value, String>>, String> {
    let args = ["app-server"]
        .into_iter()
        .chain(args.iter().map(String::as_str));
    let mut talk = Talk::start(place.call(&args.collect::<Vec<_>>(), &[])?)?;
    talk.say(&json!({"id": 0, "method": "initialize", "params": {
        "clientInfo": {"name": "lattice", "title": "Lattice", "version": env!("CARGO_PKG_VERSION")},
        "capabilities": {"experimentalApi": true}
    }}))?;
    talk.say(&json!({"method": "initialized"}))?;
    for (at, (method, params)) in asked.iter().enumerate() {
        talk.say(&json!({"id": at + 1, "method": method, "params": params}))?;
    }
    let since = Instant::now();
    let mut answers = vec![None; asked.len() + 1];
    while answers.iter().any(Option::is_none) {
        let mut said = talk.hear(since)?;
        let at = said["id"].as_u64().filter(|_| said["method"].is_null());
        if let Some(answer) = at.and_then(|at| answers.get_mut(at as usize)) {
            *answer = Some(match said["error"]["message"].as_str() {
                Some(problem) => Err(told(problem)),
                None => Ok(said["result"].take()),
            });
        }
    }
    Ok(answers.into_iter().flatten().collect())
}

fn one(place: &Place, method: &str, params: Value) -> Result<Value, String> {
    ask(place, &[(method, params)])?.remove(1)
}

pub fn models(place: &Place) -> Result<Vec<Model>, String> {
    one(place, "model/list", json!({})).map(|said| codex::models(&said))
}

fn from(source: &str) -> &'static str {
    match source {
        "user" => YOU,
        "project" | "repo" => PROJECT,
        "packagedDefaults" | "system" => "Codex",
        "plugin" => "A plugin",
        "sessionFlags" | "unknown" => "This session",
        _ => COMPANY,
    }
}

fn named(id: &str) -> &str {
    id.split('@').next().unwrap_or(id)
}

pub fn read(place: &Place) -> Result<Setup, String> {
    let folder = wsl::shown(&place.folder);
    let here = json!({"cwds": [folder]});
    let answers = ask(
        place,
        &[
            ("config/read", json!({"includeLayers": true, "cwd": folder})),
            ("plugin/installed", here.clone()),
            ("skills/list", here.clone()),
            ("hooks/list", here),
            ("account/read", json!({})),
        ],
    )?;
    let [started, config, plugins, skills, hooks, account] =
        <[_; 6]>::try_from(answers).map_err(|_| "Codex did not answer".to_owned())?;
    let (started, config) = (started?, config?);
    let layers = list(&config["layers"]);
    let own = layers
        .clone()
        .find(|layer| layer["name"]["type"] == "user" && layer["name"]["profile"].is_null());
    let own = own.unwrap_or(&Value::Null);
    let names = objects(&own["config"]["mcp_servers"]).map(|(name, _)| name.as_str());
    let version = &own["version"];
    let is_left_out = place.has_project()
        && layers
            .filter(|layer| layer["name"]["type"] == "project")
            .any(|layer| !layer["disabledReason"].is_null());
    let home = place.outside(text(&started["codexHome"]));
    let set = |key, name, choices| setting(&config, own, key, name, choices);
    let mut parts = vec![Part {
        forms: vec![Form {
            seen: json!({"version": version, "names": names.collect::<Vec<_>>()}),
            ..form("Add a server", server_fields(true), &[])
        }],
        ..part(Kind::Servers, servers(&config, version, place))
    }];
    let mut notes = Vec::from_iter(is_left_out.then(|| UNTRUSTED.to_owned()));
    let mut listed = |said: Result<Value, String>, what: &str| {
        let note = |problem| notes.push(format!("Codex did not list its {what}: {problem}"));
        said.map_err(note).ok()
    };
    if let Some(plugins) = listed(plugins, "plugins") {
        parts.push(Part {
            forms: vec![form(
                "Add a marketplace",
                vec![field(
                    "Marketplace",
                    "owner/repository, an address or a folder",
                )],
                &[],
            )],
            has_more: true,
            ..part(Kind::Plugins, plugged(&plugins, &own["config"], version))
        });
    }
    if let Some(skills) = listed(skills, "skills") {
        parts.push(part(Kind::Skills, skilled(&skills, place)));
    }
    if let Some(hooks) = listed(hooks, "hooks") {
        parts.push(part(Kind::Hooks, hooked(&hooks, version, place)));
    }
    let mut rules = vec![
        set("approval_policy", "Ask me", &APPROVALS[..]),
        set("web_search", "Web search", &SEARCHES),
    ];
    rules.extend(ruled(&home.join("rules"), YOU));
    for folder in above(&place.folder) {
        rules.extend(ruled(&folder.join(".codex").join("rules"), PROJECT));
    }
    parts.push(part(Kind::Rules, rules));
    let read = |folder: &Path, from| {
        let files = ["AGENTS.override.md", "AGENTS.md"].map(|name| folder.join(name));
        files.into_iter().map(move |file| (file, from))
    };
    let memory = read(&home, YOU).chain(
        above(&place.folder)
            .into_iter()
            .flat_map(|folder| read(folder, PROJECT)),
    );
    let expected = [home.join("AGENTS.md"), place.folder.join("AGENTS.md")];
    let memory = memory.filter(|(file, _)| file.is_file() || expected.contains(file));
    parts.push(part(Kind::Memory, instructions(memory)));
    parts.push(part(
        Kind::Styles,
        vec![
            set("model_verbosity", "Reply length", &LENGTHS),
            set("model_reasoning_summary", "Reasoning summary", &SUMMARIES),
        ],
    ));
    let mut sandbox = vec![set("sandbox_mode", "Command permissions", &SANDBOXES)];
    if config["config"]["sandbox_mode"] == "workspace-write" {
        let key = "sandbox_workspace_write.network_access";
        sandbox.push(set(key, "Its commands may use the network", &[]));
    }
    parts.push(part(Kind::Sandbox, sandbox));
    if let Some(account) = listed(account, "account") {
        parts.push(part(Kind::Account, signed_in(&account, &started)));
    }
    Ok(Setup { parts, notes })
}

fn servers(config: &Value, version: &Value, place: &Place) -> Vec<Row> {
    let layers = list(&config["layers"]).filter(|layer| layer["disabledReason"].is_null());
    layers
        .flat_map(|layer| {
            let source = text(&layer["name"]["type"]);
            let folder = layer["name"]["dotCodexFolder"].as_str();
            objects(&layer["config"]["mcp_servers"])
                .filter(|(_, set)| ["command", "url"].iter().any(|key| set[*key].is_string()))
                .map(move |(name, set)| {
                    let row = server(name, set);
                    let is_on = set["enabled"] != false;
                    let is_yours = source == "user";
                    let signs_in =
                        is_yours && is_address(&row.about) && set["bearer_token_env_var"].is_null();
                    let mut acts = Vec::new();
                    if signs_in {
                        acts.extend([Act::SignIn, Act::SignOut]);
                    }
                    if is_yours {
                        acts.extend([Act::Switch(true), Act::Remove]);
                    }
                    Row {
                        key: format!("{}/{name}", folder.unwrap_or(source)),
                        from: from(source).to_owned(),
                        on: is_yours.then_some(is_on),
                        state: (!is_yours && !is_on).then(|| "Off".to_owned()),
                        file: folder.map(|folder| place.outside(folder).join("config.toml")),
                        acts,
                        handle: json!({"version": version}),
                        ..row
                    }
                })
        })
        .collect()
}

fn plugins(said: &Value) -> impl Iterator<Item = (&Value, &Value)> {
    list(&said["marketplaces"])
        .flat_map(|market| list(&market["plugins"]).map(move |plugin| (market, plugin)))
}

fn plugin(market: &Value, plugin: &Value) -> Row {
    let shown = &plugin["interface"];
    let version = plugin["localVersion"]
        .as_str()
        .or(plugin["version"].as_str());
    let about = version
        .into_iter()
        .chain(shown["shortDescription"].as_str());
    let market = market["interface"]["displayName"]
        .as_str()
        .or(market["name"].as_str());
    Row {
        key: text(&plugin["id"]).to_owned(),
        name: shown["displayName"]
            .as_str()
            .unwrap_or(text(&plugin["name"]))
            .to_owned(),
        about: about.collect::<Vec<_>>().join(" · "),
        from: market.unwrap_or_default().to_owned(),
        ..Row::default()
    }
}

fn plugged(said: &Value, own: &Value, version: &Value) -> Vec<Row> {
    let installed = plugins(said).filter(|(_, plugin)| plugin["installed"] == true);
    let installed = installed.map(|(market, one)| Row {
        on: Some(one["enabled"] == true),
        acts: vec![Act::Switch(true), Act::Remove],
        handle: json!({"version": version}),
        ..plugin(market, one)
    });
    let markets = objects(&own["marketplaces"]).map(|(name, market)| Row {
        key: format!("marketplace {name}"),
        name: name.clone(),
        about: covered(text(&market["source"])),
        from: "Marketplace".to_owned(),
        acts: vec![Act::Update, Act::Remove],
        handle: json!({"market": name}),
        ..Row::default()
    });
    installed.chain(markets).collect()
}

pub fn more(place: &Place) -> Result<Vec<Row>, String> {
    let here = json!({"cwds": [wsl::shown(&place.folder)]});
    let said = one(place, "plugin/list", here)?;
    Ok(plugins(&said)
        .filter(|(_, plugin)| {
            plugin["installed"] != true
                && plugin["availability"] == "AVAILABLE"
                && plugin["installPolicy"] != "NOT_AVAILABLE"
        })
        .map(|(market, one)| {
            let shows_more = one["mustShowInstallationInterstitial"] == true;
            let from = match &market["path"] {
                Value::Null => json!({"remoteMarketplaceName": market["name"]}),
                path => json!({"marketplacePath": path}),
            };
            let mut handle = from;
            handle["pluginName"] = one["name"].clone();
            Row {
                state: shows_more.then(|| "Install it in Codex".to_owned()),
                acts: Vec::from_iter((!shows_more).then_some(Act::Install)),
                handle,
                ..plugin(market, one)
            }
        })
        .collect())
}

fn skilled(said: &Value, place: &Place) -> Vec<Row> {
    let found = list(&said["data"]).flat_map(|entry| {
        let skills = list(&entry["skills"]).map(|skill| {
            let path = text(&skill["path"]);
            let shown = &skill["interface"];
            let about = [&shown["shortDescription"], &skill["shortDescription"]];
            let about = about.iter().find_map(|about| about.as_str());
            Row {
                key: path.to_owned(),
                name: shown["displayName"]
                    .as_str()
                    .unwrap_or(text(&skill["name"]))
                    .to_owned(),
                about: first_line(about.unwrap_or(text(&skill["description"]))),
                from: match skill["pluginId"].as_str() {
                    Some(plugin) => format!("Plugin {}", named(plugin)),
                    None if skill["scope"] == "admin" => COMPANY.to_owned(),
                    None => from(text(&skill["scope"])).to_owned(),
                },
                on: Some(skill["enabled"] == true),
                file: Some(place.outside(path)),
                acts: vec![Act::Switch(true)],
                ..Row::default()
            }
        });
        let broken = list(&entry["errors"]).map(|error| {
            let path = text(&error["path"]);
            Row {
                key: path.to_owned(),
                name: Path::new(path)
                    .parent()
                    .map_or_else(|| path.to_owned(), files::name),
                about: first_line(text(&error["message"])),
                state: Some("Unreadable by Codex".to_owned()),
                file: Some(place.outside(path)),
                ..Row::default()
            }
        });
        skills.chain(broken)
    });
    found.collect()
}

fn hooked(said: &Value, version: &Value, place: &Place) -> Vec<Row> {
    list(&said["data"])
        .flat_map(|entry| list(&entry["hooks"]))
        .map(|hook| {
            let event = text(&hook["eventName"]);
            let first = event.chars().next().map(|first| first.to_ascii_uppercase());
            let event = first.into_iter().chain(event.chars().skip(1));
            let event = event.collect::<String>();
            let is_managed = hook["isManaged"] == true;
            let is_new = hook["trustStatus"] == "untrusted";
            let has_changed = hook["trustStatus"] == "modified";
            let mut acts = Vec::from_iter((!is_managed).then_some(Act::Switch(true)));
            acts.extend((is_new || has_changed).then_some(Act::Trust));
            Row {
                key: text(&hook["key"]).to_owned(),
                name: match text(&hook["matcher"]) {
                    "" => event,
                    matcher => format!("{event} · {matcher}"),
                },
                about: match text(&hook["handlerType"]) {
                    "command" => hidden(text(&hook["command"])),
                    "mcpTool" => format!("{} {}", text(&hook["server"]), text(&hook["tool"])),
                    other => format!("Runs as {other}"),
                },
                from: match hook["pluginId"].as_str() {
                    Some(plugin) => format!("Plugin {}", named(plugin)),
                    None if hook["source"] == "system" => COMPANY.to_owned(),
                    None => from(text(&hook["source"])).to_owned(),
                },
                state: if is_new {
                    Some("Disabled until trusted".to_owned())
                } else {
                    has_changed.then(|| "Changed since you trusted it".to_owned())
                },
                on: (!is_managed).then_some(hook["enabled"] == true),
                file: hook["sourcePath"].as_str().map(|path| place.outside(path)),
                acts,
                handle: json!({"version": version, "hash": hook["currentHash"]}),
                ..Row::default()
            }
        })
        .collect()
}

fn ruled(folder: &Path, from: &str) -> Vec<Row> {
    files::entries(folder)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "rules"))
        .map(|path| Row {
            key: path.to_string_lossy().into_owned(),
            name: files::name(&path),
            about: "Rules for commands".to_owned(),
            from: from.to_owned(),
            file: Some(path),
            ..Row::default()
        })
        .collect()
}

fn setting(config: &Value, own: &Value, key: &str, name: &str, choices: &[(&str, &str)]) -> Row {
    let at = format!("/{}", key.replace('.', "/"));
    let now = config["config"].pointer(&at).unwrap_or(&Value::Null);
    let source = config["origins"][key]["name"]["type"].as_str();
    let is_yours = matches!(source, None | Some("user" | "packagedDefaults"));
    let shown = |value: &Value| {
        let known = choices.iter().find(|(key, _)| value == key);
        known.map(|(_, name)| (*name).to_owned())
    };
    let is_switch = choices.is_empty();
    let row = Row {
        key: key.to_owned(),
        name: name.to_owned(),
        from: source.map_or("Codex", from).to_owned(),
        handle: json!({"version": own["version"]}),
        ..Row::default()
    };
    if !is_yours {
        let state = shown(now).or(is_switch.then(|| match now == true {
            true => "On".to_owned(),
            false => "Off".to_owned(),
        }));
        return Row { state, ..row };
    }
    if is_switch {
        return Row {
            on: Some(now == true),
            acts: vec![Act::Switch(true)],
            ..row
        };
    }
    let set = own["config"].pointer(&at).unwrap_or(&Value::Null);
    let choices = [("", "Codex default")].iter().chain(choices);
    Row {
        choices: choices
            .map(|(value, name)| ((*value).to_owned(), (*name).to_owned()))
            .collect(),
        chosen: match set {
            Value::Null => Some(String::new()),
            set => set.as_str().map(str::to_owned),
        },
        ..row
    }
}

fn signed_in(said: &Value, started: &Value) -> Vec<Row> {
    let account = &said["account"];
    let (name, about) = match text(&account["type"]) {
        "chatgpt" => (
            account["email"].as_str().unwrap_or("Signed in"),
            [&account["workspaceName"], &account["planType"]]
                .iter()
                .filter_map(|said| said.as_str())
                .filter(|said| *said != "unknown")
                .collect::<Vec<_>>()
                .join(" · "),
        ),
        "apiKey" => ("An API key", String::new()),
        "amazonBedrock" => ("Amazon Bedrock", String::new()),
        "gcp" => ("Google Cloud", String::new()),
        _ if said["requiresOpenaiAuth"] == false => ("No sign-in needed", String::new()),
        _ => ("Not signed in", String::new()),
    };
    let is_in = !account.is_null();
    let mut acts = vec![Act::SignIn];
    acts.extend(is_in.then_some(Act::SignOut));
    let mut rows = vec![Row {
        key: "account".to_owned(),
        name: name.to_owned(),
        about,
        acts,
        ..Row::default()
    }];
    let version = text(&started["userAgent"]).split(['/', ' ']).nth(1);
    rows.extend(version.map(|version| Row {
        key: "version".to_owned(),
        name: format!("Codex {version}"),
        ..Row::default()
    }));
    rows
}

fn write(place: &Place, row: &Row, key: &str, value: Value, way: &str) -> Result<(), String> {
    let said = one(
        place,
        "config/value/write",
        json!({"keyPath": key, "value": value, "mergeStrategy": way,
            "expectedVersion": row.handle["version"]}),
    )?;
    match said["overriddenMetadata"]["message"].as_str() {
        Some(problem) => Err(format!(
            "Saved, but another setting takes priority: {}",
            told(problem)
        )),
        None => Ok(()),
    }
}

pub fn act(place: &Place, kind: Kind, row: &Row, act: &Act) -> Result<(), String> {
    let market = &row.handle["market"];
    let set = |group: &str, value: Value| {
        write(
            place,
            row,
            group,
            json!({row.key.as_str(): value}),
            "upsert",
        )
    };
    let asked = |method, params| one(place, method, params).map(drop);
    match (kind, act) {
        (Kind::Servers, Act::Switch(on)) => write(
            place,
            row,
            "mcp_servers",
            json!({row.name.as_str(): {"enabled": on}}),
            "upsert",
        ),
        (Kind::Servers, Act::Remove) => {
            let key = format!("mcp_servers.{}", json!(row.name));
            write(place, row, &key, Value::Null, "replace")
        }
        (Kind::Plugins, Act::Update) => {
            asked("marketplace/upgrade", json!({"marketplaceName": market}))
        }
        (Kind::Plugins, Act::Remove) if !market.is_null() => {
            asked("marketplace/remove", json!({"marketplaceName": market}))
        }
        (Kind::Plugins, Act::Remove) => asked("plugin/uninstall", json!({"pluginId": row.key})),
        (Kind::Plugins, Act::Install) => asked("plugin/install", row.handle.clone()),
        (Kind::Plugins, Act::Switch(on)) => set("plugins", json!({"enabled": on})),
        (Kind::Skills, Act::Switch(on)) => asked(
            "skills/config/write",
            json!({"path": row.key, "enabled": on}),
        ),
        (Kind::Hooks, Act::Switch(on)) => set("hooks.state", json!({"enabled": on})),
        (Kind::Hooks, Act::Trust) => {
            set("hooks.state", json!({"trusted_hash": row.handle["hash"]}))
        }
        (_, Act::Choose(value)) => {
            let value = match value.as_str() {
                "" => Value::Null,
                value => value.into(),
            };
            write(place, row, &row.key, value, "replace")
        }
        (_, Act::Switch(on)) => write(place, row, &row.key, json!(on), "replace"),
        _ => Err("Not supported by Codex".to_owned()),
    }
}

fn untrusted(hooks: &Value, helper: &Path) -> Result<Map<String, Value>, String> {
    let bare = |text: &str| text.replace('\'', "");
    let helper = bare(&helper.to_string_lossy());
    let own = list(&hooks["data"])
        .flat_map(|entry| list(&entry["hooks"]))
        .filter(|hook| hook["source"] == "user" && bare(text(&hook["command"])).contains(&helper))
        .collect::<Vec<_>>();
    if own.is_empty() {
        return Err("Codex does not list the added hooks".to_owned());
    }
    Ok(waiting(own.into_iter()))
}

fn waiting<'a>(hooks: impl Iterator<Item = &'a Value>) -> Map<String, Value> {
    hooks
        .filter(|hook| matches!(text(&hook["trustStatus"]), "untrusted" | "modified"))
        .map(|hook| {
            let state = json!({"trusted_hash": hook["currentHash"]});
            (text(&hook["key"]).to_owned(), state)
        })
        .collect()
}

fn of_the_project(hooks: &Value) -> Map<String, Value> {
    let hooks = list(&hooks["data"]).flat_map(|entry| list(&entry["hooks"]));
    waiting(hooks.filter(|hook| hook["source"] == "project" && hook["isManaged"] != true))
}

pub fn trust_project(place: &Place, args: &[String]) -> Result<(), String> {
    let folder = wsl::shown(&place.folder);
    let asked = [
        ("config/read", json!({"includeLayers": true, "cwd": folder})),
        ("hooks/list", json!({"cwds": [folder]})),
        ("configRequirements/read", json!({})),
    ];
    let [_, config, hooks, rules] = <[_; 4]>::try_from(ask_with(place, args, &asked)?)
        .map_err(|_| "Codex did not answer".to_owned())?;
    let is_decided =
        rules.is_ok_and(|rules| rules["requirements"]["allowManagedHooksOnly"] == true);
    if is_decided {
        return Ok(());
    }
    keep(place, &config?, of_the_project(&hooks?))
}

pub fn trust(place: &Place, helper: &Path) -> Result<(), String> {
    let folder = wsl::shown(&place.folder);
    let asked = [
        ("config/read", json!({"includeLayers": true, "cwd": folder})),
        ("hooks/list", json!({"cwds": [folder]})),
    ];
    let [_, config, hooks] =
        <[_; 3]>::try_from(ask(place, &asked)?).map_err(|_| "Codex did not answer".to_owned())?;
    let waiting = untrusted(&hooks?, helper)?;
    keep(place, &config?, waiting)
}

fn keep(place: &Place, config: &Value, waiting: Map<String, Value>) -> Result<(), String> {
    if waiting.is_empty() {
        return Ok(());
    }
    let own = list(&config["layers"])
        .find(|layer| layer["name"]["type"] == "user" && layer["name"]["profile"].is_null());
    let row = Row {
        handle: json!({"version": own.map(|own| &own["version"])}),
        ..Row::default()
    };
    write(place, &row, "hooks.state", waiting.into(), "upsert")
}

pub fn add(place: &Place, kind: Kind, form: &Form, values: &[String]) -> Result<(), String> {
    let value = |at: usize| values.get(at).map_or("", |value| value.trim());
    if kind == Kind::Plugins {
        return one(place, "marketplace/add", json!({"source": value(0)})).map(drop);
    }
    let name = value(0);
    let is_plain = |letter: char| letter.is_ascii_alphanumeric() || "-_".contains(letter);
    if !name.chars().all(is_plain) {
        return Err("Use letters, digits, - or _ for the name".to_owned());
    }
    if list(&form.seen["names"]).any(|known| known == name) {
        return Err(format!("Codex already has a server called {name}"));
    }
    let row = Row {
        handle: json!({"version": form.seen["version"]}),
        ..Row::default()
    };
    let set = json!({name: described(value(1), value(2), value(3), "http_headers")?});
    write(place, &row, "mcp_servers", set, "upsert")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::Agent;
    use std::path::PathBuf;

    fn place() -> Place {
        Place {
            agent: Agent::Codex,
            folder: PathBuf::from("orchard"),
            account: None,
            home: PathBuf::from("home"),
        }
    }

    #[test]
    fn only_your_own_servers_can_be_changed() {
        let config = json!({"layers": [
            {"name": {"type": "user"}, "config": {"mcp_servers": {
                "garden": {"command": "garden", "env": {"KEY": "plum"}, "enabled": false},
                "well": {"url": "https://well.example"},
                "half": {"enabled": true}}}},
            {"name": {"type": "project", "dotCodexFolder": "/orchard/.codex"},
             "config": {"mcp_servers": {"gate": {"command": "gate"}}}},
            {"name": {"type": "project", "dotCodexFolder": "/lantern/.codex"},
             "disabledReason": "not trusted",
             "config": {"mcp_servers": {"lamp": {"command": "lamp"}}}}
        ]});
        let rows = servers(&config, &json!("v1"), &place());
        let names = rows.iter().map(|row| (&*row.name, &*row.from, row.on));
        assert_eq!(
            names.collect::<Vec<_>>(),
            [
                ("garden", YOU, Some(false)),
                ("well", YOU, Some(true)),
                ("gate", PROJECT, None)
            ]
        );
        assert_eq!(rows[0].about, "garden · KEY set");
        assert_eq!(rows[0].acts, [Act::Switch(true), Act::Remove]);
        assert!(rows[1].acts.contains(&Act::SignIn) && rows[2].acts.is_empty());
    }

    #[test]
    fn a_hook_can_be_trusted_until_it_changes() {
        let hook = |trust: &str, is_managed: bool| {
            json!({"key": trust, "eventName": "preToolUse", "matcher": "Bash", "enabled": true,
                "handlerType": "command", "command": "check --token plum", "source": "user",
                "isManaged": is_managed, "trustStatus": trust, "currentHash": "h"})
        };
        let hooks = [
            hook("untrusted", false),
            hook("modified", false),
            hook("trusted", false),
            hook("managed", true),
        ];
        let rows = hooked(&json!({"data": [{"hooks": hooks}]}), &json!("v1"), &place());
        assert_eq!(rows[0].name, "PreToolUse · Bash");
        assert_eq!(rows[0].about, "check --token •••");
        let trusts = rows.iter().map(|row| row.acts.contains(&Act::Trust));
        assert_eq!(trusts.collect::<Vec<_>>(), [true, true, false, false]);
        assert!(rows[3].acts.is_empty() && rows[3].on.is_none());
    }

    #[test]
    fn a_trusted_project_brings_its_own_hooks_and_no_others() {
        let hook = |key: &str, source: &str, trust: &str, is_managed: bool| {
            json!({"key": key, "source": source, "trustStatus": trust, "isManaged": is_managed,
                "currentHash": format!("hash of {key}")})
        };
        let hooks = json!({"data": [{"hooks": [
            hook("new", "project", "untrusted", false),
            hook("changed", "project", "modified", false),
            hook("known", "project", "trusted", false),
            hook("yours", "user", "untrusted", false),
            hook("plugin", "plugin", "untrusted", false),
            hook("company", "project", "untrusted", true)
        ]}]});
        assert_eq!(
            Value::from(of_the_project(&hooks)),
            json!({"new": {"trusted_hash": "hash of new"},
                "changed": {"trusted_hash": "hash of changed"}})
        );
    }

    #[test]
    fn only_the_helpers_own_hooks_are_trusted() {
        let hook = |key: &str, command: &str, source: &str, trust: &str| {
            json!({"key": key, "command": command, "source": source,
                "trustStatus": trust, "currentHash": format!("hash of {key}")})
        };
        let helper = Path::new("/beacon/O'Hare/helper");
        let runs = "& '/beacon/O''Hare/helper' 'codex:Stop'";
        let said = |hooks: Value| json!({"data": [{"hooks": hooks}]});
        let hooks = json!([
            hook("new", runs, "user", "untrusted"),
            hook("changed", runs, "user", "modified"),
            hook("known", runs, "user", "trusted"),
            hook("project", runs, "project", "untrusted"),
            hook("other", "plum.sh", "user", "untrusted")
        ]);
        assert_eq!(
            Value::from(untrusted(&said(hooks), helper).unwrap()),
            json!({"new": {"trusted_hash": "hash of new"},
                "changed": {"trusted_hash": "hash of changed"}})
        );
        let other = json!([hook("other", "plum.sh", "user", "untrusted")]);
        assert!(untrusted(&said(other), helper).is_err());
    }

    #[test]
    fn a_choice_made_above_you_is_shown_and_not_offered() {
        let own = json!({"version": "v1", "config": {"sandbox_mode": "read-only"}});
        let config = |source: &str| {
            json!({"config": {"sandbox_mode": "read-only"},
                "origins": {"sandbox_mode": {"name": {"type": source}}}})
        };
        let row = |source: &str| {
            let config = config(source);
            setting(&config, &own, "sandbox_mode", "It may", &SANDBOXES)
        };
        let yours = row("user");
        assert_eq!(yours.chosen.as_deref(), Some("read-only"));
        assert_eq!(yours.choices.len(), SANDBOXES.len() + 1);
        let theirs = row("mdm");
        assert!(theirs.choices.is_empty() && theirs.state.is_some());
        assert_eq!(theirs.from, COMPANY);

        let config = json!({"config": {}, "origins": {}});
        let untouched = setting(&config, &json!({}), "web_search", "Web", &SEARCHES);
        assert_eq!(untouched.chosen.as_deref(), Some(""));
        assert_eq!(untouched.from, "Codex");
    }
}
