use super::{
    Act, Form, Kind, PROJECT, Part, Place, Row, Setup, YOU, above, broken, change, commented,
    field, form, hashed, hidden, instructions, is_address, list, objects, part, picked, seen,
    server, server_fields, skills_in, text,
};
use crate::files;
use crate::ui::arguments;
use serde_json::{Value, json};
use std::path::Path;

const ASKS: [(&str, &str); 4] = [
    ("request-review", "Before it runs a command"),
    ("proceed-in-sandbox", "Only to run one outside the sandbox"),
    ("strict", "Before every tool"),
    ("always-proceed", "Never"),
];
const LISTS: [(&str, &str); 3] = [("allow", "Allow"), ("ask", "Ask"), ("deny", "Deny")];

pub fn read(place: &Place) -> Result<Setup, String> {
    let own = place.own_home()?.join(".gemini");
    let (config, cli) = (own.join("config"), own.join("antigravity-cli"));
    let plugins = place.run(&["plugin", "list", "--json"], &[], "")?;
    let plugins = serde_json::from_str::<Value>(&plugins).unwrap_or_default();
    let folders = above(&place.folder);
    let agents = folders.iter().map(|folder| folder.join(".agents"));
    let agents = agents.collect::<Vec<_>>();
    let mut skills = skills_in(&config.join("skills"), YOU);
    skills.extend(skills_in(&cli.join("skills"), YOU));
    skills.extend(
        agents
            .iter()
            .flat_map(|folder| skills_in(&folder.join("skills"), PROJECT)),
    );
    for plugin in list(&plugins) {
        let folder = place.outside(text(&plugin["path"])).join("skills");
        let from = format!("Plugin {}", text(&plugin["name"]));
        skills.extend(skills_in(&folder, &from));
    }
    let mut hooks = hooked(&config.join("hooks.json"), YOU)?;
    for folder in &agents {
        hooks.extend(hooked(&folder.join("hooks.json"), PROJECT)?);
    }
    let rules_in = |folder: &Path, from| {
        let files = files::entries(folder).map(|entry| entry.path());
        let files = files.filter(|file| file.extension().is_some_and(|kind| kind == "md"));
        files.map(move |file| (file, from)).collect::<Vec<_>>()
    };
    let mut memory = vec![(own.join("GEMINI.md"), YOU)];
    memory.extend(rules_in(&config.join("rules"), YOU));
    memory.push((place.folder.join("AGENTS.md"), PROJECT));
    for folder in &folders {
        let files = ["GEMINI.md", "AGENTS.md"].map(|name| (folder.join(name), PROJECT));
        memory.extend(files.into_iter().filter(|(file, _)| file.is_file()));
        memory.extend(rules_in(&folder.join(".agents").join("rules"), PROJECT));
    }
    let written = config.join("mcp_config.json");
    let servers = servers(&written).ok_or_else(|| broken(&written, YOU));
    let settings = cli.join("settings.json");
    let written = seen(&settings)?;
    let set = commented::value(&written)
        .map_err(|problem| format!("{} cannot be read: {problem}", settings.display()))?;
    let handle = json!({"seen": hashed(&written)});
    let switch = |key: &str, name: &str, about: &str| Row {
        key: key.to_owned(),
        name: name.to_owned(),
        about: about.to_owned(),
        from: YOU.to_owned(),
        on: Some(set[key] == true),
        acts: vec![Act::Switch(true)],
        handle: handle.clone(),
        ..Row::default()
    };
    let parts = vec![
        Part {
            forms: { servers.iter() }
                .map(|servers| Form {
                    seen: servers.iter().map(|row| row.name.clone()).collect(),
                    ..form("Add a server", server_fields(false), &[])
                })
                .collect(),
            ..part(Kind::Servers, servers.unwrap_or_else(|broken| vec![broken]))
        },
        Part {
            forms: vec![form(
                "Install a plugin",
                vec![field("Plugin", "name@marketplace, an address or a folder")],
                &[],
            )],
            ..part(Kind::Plugins, plugged(&plugins))
        },
        part(Kind::Skills, skills),
        part(Kind::Hooks, hooks),
        Part {
            forms: vec![Form {
                seen: handle.clone(),
                ..form(
                    "Add a rule",
                    vec![
                        picked("Then", &LISTS),
                        field("Rule", "command(git status), or read_file(.env)"),
                    ],
                    &[],
                )
            }],
            ..part(Kind::Rules, ruled(&set, &handle, &settings))
        },
        part(Kind::Memory, instructions(memory)),
        part(
            Kind::Sandbox,
            vec![switch(
                "enableTerminalSandbox",
                "Commands run in a sandbox",
                "",
            )],
        ),
        part(
            Kind::Account,
            vec![
                Row {
                    key: "account".to_owned(),
                    name: "Your Google account".to_owned(),
                    about: "Antigravity does not say which one is signed in".to_owned(),
                    acts: vec![Act::SignIn, Act::SignOut],
                    ..Row::default()
                },
                switch(
                    "useG1Credits",
                    "Go on with AI credits",
                    "When the plan's limit is reached",
                ),
            ],
        ),
    ];
    Ok(Setup {
        parts,
        notes: Vec::new(),
    })
}

fn ruled(set: &Value, handle: &Value, settings: &Path) -> Vec<Row> {
    let chosen = set["toolPermission"].as_str().map(str::to_owned);
    let asks = Row {
        key: "toolPermission".to_owned(),
        name: "It asks you".to_owned(),
        about: match chosen {
            Some(_) => String::new(),
            None => "Nothing is set, so Antigravity decides".to_owned(),
        },
        from: YOU.to_owned(),
        choices: ASKS
            .iter()
            .map(|(value, name)| ((*value).to_owned(), (*name).to_owned()))
            .collect(),
        chosen,
        handle: handle.clone(),
        ..Row::default()
    };
    let rules = LISTS.iter().flat_map(|(key, state)| {
        list(&set["permissions"][*key]).map(move |rule| {
            let mut handle = handle.clone();
            handle["list"] = (*key).into();
            handle["rule"] = rule.clone();
            Row {
                key: format!("{key} {}", text(rule)),
                name: hidden(text(rule)),
                from: YOU.to_owned(),
                state: Some((*state).to_owned()),
                file: Some(settings.to_owned()),
                acts: vec![Act::Remove],
                handle,
                ..Row::default()
            }
        })
    });
    [asks].into_iter().chain(rules).collect()
}

fn servers(file: &Path) -> Option<Vec<Row>> {
    let written = commented::value(&seen(file).ok()?).ok()?;
    let servers = objects(&written["mcpServers"]);
    let servers = servers.map(|(name, set)| Row {
        from: YOU.to_owned(),
        on: Some(set["disabled"] != true),
        acts: vec![Act::Switch(true), Act::Remove],
        ..server(name, set)
    });
    Some(servers.collect())
}

fn plugged(said: &Value) -> Vec<Row> {
    list(said)
        .map(|plugin| {
            let name = text(&plugin["name"]);
            Row {
                key: name.to_owned(),
                name: name.to_owned(),
                about: text(&plugin["version"]).to_owned(),
                from: YOU.to_owned(),
                on: Some(plugin["enabled"] == true),
                acts: vec![Act::Switch(true), Act::Remove],
                ..Row::default()
            }
        })
        .collect()
}

fn hooked(file: &Path, from: &str) -> Result<Vec<Row>, String> {
    let written = seen(file)?;
    let Ok(set) = commented::value(&written) else {
        return Ok(vec![broken(file, from)]);
    };
    let rows = objects(&set).map(|(name, hook)| {
        let events = objects(hook).filter(|(_, runs)| runs.is_array());
        let runs = events.map(|(event, runs)| {
            let single = list(runs).filter_map(|one| one["command"].as_str());
            let grouped = list(runs).flat_map(|group| list(&group["hooks"]));
            let grouped = grouped.filter_map(|one| one["command"].as_str());
            let commands = single.chain(grouped).map(hidden).collect::<Vec<_>>();
            format!("{event}: {}", commands.join(", "))
        });
        Row {
            key: format!("{} {name}", file.display()),
            name: name.clone(),
            about: runs.collect::<Vec<_>>().join(" · "),
            from: from.to_owned(),
            on: Some(hook["enabled"] != false),
            file: Some(file.to_owned()),
            acts: vec![Act::Switch(true)],
            handle: json!({"seen": hashed(&written)}),
            ..Row::default()
        }
    });
    Ok(rows.collect())
}

fn settings(
    place: &Place,
    known: &Value,
    edit: impl FnOnce(&str) -> Result<String, String>,
) -> Result<(), String> {
    let path = place.own_home()?.join(".gemini").join("antigravity-cli");
    change(&path.join("settings.json"), known, edit)
}

pub fn act(place: &Place, kind: Kind, row: &Row, act: &Act) -> Result<(), String> {
    let run = |args: &[&str]| match row.name.starts_with('-') {
        true => Err("Antigravity would read this name as an option".to_owned()),
        false => place.run(args, &[&row.name], "").map(drop),
    };
    let verb = |on: &bool| if *on { "enable" } else { "disable" };
    let known = &row.handle;
    match (kind, act) {
        (Kind::Servers, Act::Switch(on)) => run(&["mcp", verb(on)]),
        (Kind::Servers, Act::Remove) => run(&["mcp", "remove"]),
        (Kind::Plugins, Act::Switch(on)) => run(&["plugin", verb(on)]),
        (Kind::Plugins, Act::Remove) => run(&["plugin", "uninstall"]),
        (Kind::Hooks, Act::Switch(on)) => {
            let file = row.file.as_deref().ok_or("Its file is not known")?;
            change(file, known, |text| {
                commented::set(text, &[&row.name, "enabled"], &json!(on))
            })
        }
        (Kind::Rules, Act::Remove) => settings(place, known, |text| {
            let list = super::text(&known["list"]);
            commented::remove(text, &["permissions", list], super::text(&known["rule"]))
        }),
        (_, Act::Choose(value)) => settings(place, known, |text| {
            commented::set(text, &[&row.key], &json!(value))
        }),
        (_, Act::Switch(on)) => settings(place, known, |text| {
            commented::set(text, &[&row.key], &json!(on))
        }),
        _ => Err("Antigravity cannot do that".to_owned()),
    }
}

pub fn add(place: &Place, kind: Kind, form: &Form, values: &[String]) -> Result<(), String> {
    let value = |at: usize| values.get(at).map_or("", |value| value.trim());
    match kind {
        Kind::Servers if list(&form.seen).any(|name| name == value(0)) => Err(format!(
            "Antigravity already has a server called {}",
            value(0)
        )),
        Kind::Servers => {
            let mut given = vec![value(0)];
            let words = match is_address(value(1)) {
                true => vec![value(1).to_owned()],
                false => arguments(value(1)),
            };
            given.push("--");
            given.extend(words.iter().map(String::as_str));
            place.run(&["mcp", "add"], &given, "").map(drop)
        }
        Kind::Plugins => place.run(&["plugin", "install"], &[value(0)], "").map(drop),
        Kind::Rules => settings(place, &form.seen, |text| {
            commented::add(text, &["permissions", value(0)], value(1))
        }),
        _ => Err("Antigravity cannot do that".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::Agent;
    use std::fs;

    #[test]
    fn a_rule_and_a_hook_change_their_own_line_and_nothing_else() {
        let home = std::env::temp_dir().join(format!("lattice-agy-{}", std::process::id()));
        let file = home.join(".gemini/antigravity-cli/settings.json");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let written = "{\n  // mine\n  \"model\": \"neon\",\n  \"permissions\": {\"allow\": [\"command(git status)\", \"command(ls)\"]}\n}\n";
        fs::write(&file, written).unwrap();
        let place = Place {
            agent: Agent::Antigravity,
            folder: home.join("orchard"),
            account: None,
            home: home.clone(),
        };
        let rows = || {
            let written = seen(&file).unwrap();
            let handle = json!({"seen": hashed(&written)});
            ruled(&commented::value(&written).unwrap(), &handle, &file)
        };
        let rule = rows().remove(1);
        assert_eq!(rule.name, "command(git status)");
        act(&place, Kind::Rules, &rule, &Act::Remove).unwrap();
        let left = fs::read_to_string(&file).unwrap();
        assert!(
            left.contains("// mine") && left.contains("command(ls)"),
            "{left}"
        );
        assert!(!left.contains("git status"), "{left}");
        let again = act(&place, Kind::Rules, &rule, &Act::Remove);
        assert!(again.unwrap_err().contains("changed since"));
        let asks = rows().remove(0);
        assert_eq!(asks.chosen, None);
        act(
            &place,
            Kind::Rules,
            &asks,
            &Act::Choose("strict".to_owned()),
        )
        .unwrap();
        assert_eq!(rows()[0].chosen.as_deref(), Some("strict"));

        let hooks = home.join("hooks.json");
        fs::write(
            &hooks,
            "{\"tidy\": {\"PostToolUse\": [{\"command\": \"tidy --key plum\"}]}}",
        )
        .unwrap();
        let hook = hooked(&hooks, YOU).unwrap().remove(0);
        assert_eq!(
            (hook.on, &*hook.about),
            (Some(true), "PostToolUse: tidy --key •••")
        );
        act(&place, Kind::Hooks, &hook, &Act::Switch(false)).unwrap();
        assert_eq!(hooked(&hooks, YOU).unwrap()[0].on, Some(false));
        fs::write(&hooks, "{\"tidy\": ").unwrap();
        let broken = hooked(&hooks, YOU).unwrap().remove(0);
        assert!(broken.acts.is_empty() && broken.state.is_some());

        assert!(hooked(&home.join("none.json"), YOU).unwrap().is_empty());
        assert!(servers(&hooks).is_none());
        assert!(servers(&home.join("none.json")).unwrap().is_empty());

        let odd = Row {
            name: "--all".to_owned(),
            ..Row::default()
        };
        assert!(act(&place, Kind::Servers, &odd, &Act::Remove).is_err());
        let known = Form {
            seen: json!(["garden"]),
            ..form("Add a server", server_fields(false), &[])
        };
        let again = add(&place, Kind::Servers, &known, &["garden".to_owned()]);
        assert!(again.unwrap_err().contains("already has"));
        fs::remove_dir_all(home).unwrap();
    }
}
