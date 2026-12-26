use super::{Answer, Asked, Event, Offer, Offers, Status, codex, list, offer, text};
use crate::agents::steps::{Ending, Step};
use crate::terminal::Launch;
use crate::ui::now_ms;
use crate::versions::program;
use crate::wsl;
use beacon_core::PermissionKind;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::{fs, io};

pub const ACCEPT_EDITS: &str = "acceptEdits";
pub const FORM: &str = "--form";
const FILES: [(&str, &str); 3] = [
    (
        ".claude-plugin/plugin.json",
        include_str!("../../assets/claude/.claude-plugin/plugin.json"),
    ),
    (
        "hooks/hooks.json",
        include_str!("../../assets/claude/hooks/hooks.json"),
    ),
    (
        "hooks/register.js",
        include_str!("../../assets/claude/hooks/register.js"),
    ),
];
const STAYS: [&str; 27] = [
    "compact",
    "clear",
    "init",
    "review",
    "batch",
    "claude-api",
    "claude-approvals",
    "code-review",
    "dataviz",
    "debug",
    "deep-research",
    "design-sync",
    "fewer-permission-prompts",
    "insights",
    "keybindings-help",
    "loop",
    "plugin-authoring",
    "recap",
    "reload-plugins",
    "reload-skills",
    "run",
    "run-skill-generator",
    "security-review",
    "simplify",
    "update-config",
    "verify",
    "workflow-authoring",
];
pub const SAY_ONE_LINE: [&str; 10] = [
    "autocompact",
    "color",
    "config",
    "effort",
    "fast",
    "goal",
    "mcp",
    "model",
    "output-style",
    "rename",
];
const REFUSED: &str = "The user refused this in Lattice";

pub fn equip(launch: &mut Launch, data: &Path, address: &str) -> io::Result<()> {
    let is_inside = launch.program == "wsl.exe";
    let seen = |path: &Path| {
        if is_inside {
            wsl::inside(path)
        } else {
            path.to_string_lossy().into_owned()
        }
    };
    let program = seen(&program()?);
    let folder = data.join(if is_inside {
        "claude-mod-wsl"
    } else {
        "claude-mod"
    });
    for (name, text) in FILES {
        let path = folder.join(name);
        let text = text.replace("\"LATTICE_PROGRAM\"", &json!(program).to_string());
        if fs::read_to_string(&path).ok().as_ref() != Some(&text) {
            fs::create_dir_all(path.parent().unwrap_or(&folder))?;
            fs::write(path, text)?;
        }
    }
    launch.env.extend([
        ("LATTICE_BRIDGE".to_owned(), address.to_owned()),
        ("CLAUDE_CODE_PLUGIN_DIRS".to_owned(), seen(&folder)),
    ]);
    if is_inside {
        let names = "LATTICE_BRIDGE:LATTICE_PROGRAM:CLAUDE_CODE_PLUGIN_DIRS".to_owned();
        let names = std::env::var("WSLENV").into_iter().chain([names]);
        launch.env.extend([
            ("LATTICE_PROGRAM".to_owned(), program),
            ("WSLENV".to_owned(), names.collect::<Vec<_>>().join(":")),
        ]);
    }
    Ok(())
}

struct Call {
    id: String,
    name: String,
    input: String,
}

#[derive(Default)]
pub struct Told {
    texts: Vec<String>,
    calls: Vec<Call>,
}

impl Told {
    fn called(&mut self) -> impl Iterator<Item = Event> {
        self.calls.drain(..).map(|call| {
            let input = serde_json::from_str(&call.input).unwrap_or_default();
            Event::Step(Step::new(&call.id, &call.name, &input))
        })
    }

    pub fn hear(&mut self, said: &Value) -> Vec<Event> {
        let text = |name: &str| text(&said[name]);
        if !said["agent"].is_null() {
            return Vec::new();
        }
        match said["k"].as_str() {
            Some("text") => {
                if !self.texts.contains(&text("at")) {
                    self.texts.push(text("at"));
                }
                vec![Event::Text {
                    at: text("at"),
                    piece: text("piece"),
                }]
            }
            Some("thinking") => vec![Event::Thought {
                at: text("at"),
                piece: text("piece"),
            }],
            Some("tool") => {
                let mut events = self.called().collect::<Vec<_>>();
                let step = Step::new(&text("id"), &text("name"), &Value::Null);
                self.calls.push(Call {
                    id: text("id"),
                    name: text("name"),
                    input: String::new(),
                });
                events.push(Event::Step(Step {
                    at_ms: Some(now_ms()),
                    ..step
                }));
                events
            }
            Some("input") => {
                if let Some(call) = self.calls.last_mut() {
                    call.input.push_str(&text("piece"));
                }
                Vec::new()
            }
            Some("stop") => {
                let on_the_way = said["reason"] == "tool_use";
                let texts = std::mem::take(&mut self.texts).into_iter();
                let texts = texts.map(|at| Event::Wrote {
                    at,
                    text: None,
                    on_the_way,
                });
                texts.chain(self.called()).collect()
            }
            Some("turn") => vec![Event::Began],
            Some("done") => {
                self.texts.clear();
                self.calls.clear();
                let refusal = (said["reason"] == "refusal").then(|| {
                    let why = format!("The model refused to go on. {}", text("why"));
                    Event::Problem(why.trim_end().to_owned())
                });
                let over = Event::Over(match said["reason"].as_str() {
                    Some("aborted") => Ending::Stopped,
                    Some("error" | "refusal") => Ending::Failed,
                    _ => Ending::Done,
                });
                refusal.into_iter().chain([over]).collect()
            }
            Some("suggest") => vec![Event::Suggested(text("text"))],
            Some("left") => vec![Event::Left(said["count"].as_u64())],
            Some("fills") => {
                let fills = pairs(said).map(|(name, tokens)| Some((name, tokens.as_u64()?)));
                vec![Event::Fills(fills.flatten().collect())]
            }
            Some("servers") => {
                let servers = pairs(said).map(|(name, state)| (name, super::text(state)));
                vec![Event::Servers(servers.collect())]
            }
            Some("ran") => {
                let ran = text("text");
                let [fast, usual, ultracode, plain] = [
                    "Fast mode ON",
                    "Fast mode OFF",
                    "Ultracode on",
                    "Ultracode off",
                ]
                .map(|words| ran.contains(words));
                let speed = fast.then(|| "on".to_owned());
                vec![Event::Status(Status {
                    speed: speed.or(usual.then(String::new)),
                    ultracode: (ultracode || plain).then_some(ultracode),
                    ..Status::default()
                })]
            }
            Some("saved") => vec![Event::Saved],
            Some("plan") => vec![Event::Plan(text("text"))],
            Some("state") => vec![Event::AsksInTerminal(said["status"] == "waiting")],
            Some("session") => vec![
                Event::Session(text("id")),
                Event::Ready,
                Event::Status(status(said)),
            ],
            Some("step") => vec![Event::Status(status(said))],
            Some("usage") => vec![Event::Status(Status {
                used: said["tokens"].as_u64(),
                window: said["window"].as_u64(),
                cost: said["usd"].as_f64(),
                ..Status::default()
            })],
            Some("commands") => {
                let known = list(&said["list"]).filter_map(|one| {
                    let name = one["name"].as_str()?;
                    Some(Offer {
                        opens_terminal: one["source"] == "builtin" && !STAYS.contains(&name),
                        ..offer(name, name, &super::text(&one["description"]))
                    })
                });
                vec![Event::Offers(Offers {
                    commands: Some(known.collect()),
                    ..Offers::default()
                })]
            }
            _ => Vec::new(),
        }
    }
}

fn pairs(said: &Value) -> impl Iterator<Item = (String, &Value)> {
    list(&said["list"]).map(|pair| (text(&pair[0]), &pair[1]))
}

fn status(said: &Value) -> Status {
    Status {
        model: said["model"].as_str().map(str::to_owned),
        effort: match &said["effort"] {
            Value::String(effort) => Some(effort.clone()),
            Value::Number(effort) => Some(effort.to_string()),
            _ => None,
        },
        mode: said["mode"].as_str().map(|mode| {
            match mode {
                "default" => "manual",
                "bypassPermissions" => "skip",
                other => other,
            }
            .to_owned()
        }),
        ..Status::default()
    }
}

fn lasting(key: &str, name: &str) -> Vec<(String, String)> {
    vec![(key.to_owned(), format!("{name} in this session"))]
}

pub fn asked(said: &Value) -> Asked {
    static ASKED: AtomicU64 = AtomicU64::new(0);
    let key = ASKED.fetch_add(1, Ordering::Relaxed).to_string();
    if let Some((tool, input, why, reply)) = codex::form(&said["form"]) {
        let kind = match reply {
            codex::Reply::Form(_) => PermissionKind::Question,
            _ => PermissionKind::Tool,
        };
        return Asked {
            why,
            ..Asked::new(&key, kind, &tool, input)
        };
    }
    let tool = said["tool"].as_str().unwrap_or_default();
    let kind = if tool == "AskUserQuestion" {
        PermissionKind::Question
    } else {
        PermissionKind::Tool
    };
    Asked {
        why: said["why"].as_str().map(str::to_owned),
        lasting: match tool {
            "AskUserQuestion" => Vec::new(),
            "Edit" | "Write" | "NotebookEdit" => lasting(ACCEPT_EDITS, "Accept all edits"),
            tool if tool.starts_with("mcp__") => lasting("tool", "Always allow this tool"),
            _ => lasting("same", "Always allow exactly this"),
        },
        ..Asked::new(&key, kind, tool, said["input"].clone())
    }
}

pub fn reply(answer: Answer) -> Value {
    match answer {
        Answer::Allow => json!({"decision": "allow"}),
        Answer::Lasting(lasting) => json!({"decision": "allow", "lasting": lasting}),
        Answer::Answers(answers) => json!({"answers": answers}),
        Answer::Deny { message, stop } => {
            let reason = message.map_or_else(
                || REFUSED.to_owned(),
                |message| format!("{REFUSED} and said: {message}"),
            );
            json!({"decision": "deny", "reason": reason, "stop": stop})
        }
    }
}

pub fn fill(form: &Value, answer: Answer) -> Value {
    let accepted = |content: Value| json!({"action": "accept", "content": content});
    match answer {
        Answer::Answers(given) => {
            let fields = form["requestedSchema"]["properties"].as_object();
            accepted(codex::filled_in(fields.into_iter().flatten(), &given))
        }
        Answer::Allow | Answer::Lasting(_) => accepted(json!({})),
        Answer::Deny { stop: true, .. } => json!({"action": "cancel"}),
        Answer::Deny { .. } => json!({"action": "decline"}),
    }
}

pub fn form_answer(told: &str, address: &str) -> Option<String> {
    let told = serde_json::from_str::<Value>(told).ok()?;
    let mut answer = told["requested_schema"]["x-lattice-answer"]
        .as_object()?
        .clone();
    answer.remove("from").filter(|from| from == address)?;
    answer.insert("hookEventName".to_owned(), "Elicitation".into());
    Some(json!({"hookSpecificOutput": answer}).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::conversation::Conversation;
    use crate::agents::transcript::Entry;
    use crate::files;
    use std::collections::HashMap;

    #[test]
    fn a_turn_is_told_as_it_is_written() {
        let mut told = Told::default();
        let mut talk = Conversation::default();
        for said in [
            json!({"k":"session","id":"s1","model":"opus"}),
            json!({"k":"turn"}),
            json!({"k":"step","model":"opus","effort":"high"}),
            json!({"k":"text","at":"t/0/0","piece":"Let me "}),
            json!({"k":"text","at":"t/0/0","piece":"look"}),
            json!({"k":"tool","at":"t/0/1","id":"a","name":"Bash"}),
            json!({"k":"input","at":"t/0/1","piece":"{\"comm"}),
            json!({"k":"input","at":"t/0/1","piece":"and\":\"ls\"}"}),
            json!({"k":"tool","at":"t/0/2","id":"b","name":"mcp__files__read"}),
            json!({"k":"input","at":"t/0/2","piece":"{\"file_path\":\"a.rs\"}"}),
            json!({"k":"text","at":"x/0/0","piece":"a helper's words","agent":"h"}),
            json!({"k":"stop","at":"t/0","reason":"tool_use"}),
            json!({"k":"text","at":"t/1/0","piece":"Done"}),
            json!({"k":"stop","at":"t/1","reason":"end_turn"}),
        ] {
            for event in told.hear(&said) {
                talk.hear(event);
            }
        }
        let shown = talk.entries.iter().map(|entry| match entry {
            Entry::Note(text) => format!("note {text}"),
            Entry::Reply(text) => format!("reply {text}"),
            Entry::Step(step) => format!("{} {}", step.name, step.detail),
            other => format!("{other:?}"),
        });
        assert_eq!(
            shown.collect::<Vec<_>>(),
            [
                "note Let me look",
                "Bash ls",
                "files: read a.rs",
                "reply Done"
            ]
        );
        let over = |reason: &str| Told::default().hear(&json!({"k":"done","reason":reason}));
        assert_eq!(over("aborted"), [Event::Over(Ending::Stopped)]);
        assert_eq!(over("answer"), [Event::Over(Ending::Done)]);
        assert_eq!(over("error"), [Event::Over(Ending::Failed)]);
        let refused = |why: Value| {
            let told = Told::default().hear(&json!({"k":"done","reason":"refusal","why":why}));
            assert_eq!(told[1], Event::Over(Ending::Failed));
            told.into_iter().next()
        };
        let problem = |words: &str| Some(Event::Problem(words.to_owned()));
        assert_eq!(
            refused(json!("It is about locks.")),
            problem("The model refused to go on. It is about locks.")
        );
        assert_eq!(refused(json!(null)), problem("The model refused to go on."));
    }

    #[test]
    fn a_next_message_the_agent_proposes_is_told() {
        assert_eq!(
            Told::default().hear(&json!({"k":"suggest","text":"Paint the gate too"})),
            [Event::Suggested("Paint the gate too".to_owned())]
        );
    }

    #[test]
    fn what_a_turn_leaves_running_is_counted() {
        let hear = |said: Value| Told::default().hear(&said);
        assert_eq!(hear(json!({"k":"left","count":2})), [Event::Left(Some(2))]);
        assert_eq!(hear(json!({"k":"left"})), [Event::Left(None)]);
    }

    #[test]
    fn a_look_tells_what_fills_the_context_and_how_the_servers_stand() {
        let hear = |said: Value| Told::default().hear(&said);
        assert_eq!(
            hear(json!({"k":"fills","list":[["Messages", 440], ["Skills", 9972]]})),
            [Event::Fills(vec![
                ("Messages".to_owned(), 440),
                ("Skills".to_owned(), 9972)
            ])]
        );
        assert_eq!(
            hear(json!({"k":"servers","list":[["well","needs-auth"]]})),
            [Event::Servers(vec![(
                "well".to_owned(),
                "needs-auth".to_owned()
            )])]
        );
    }

    #[test]
    fn fast_and_ultracode_are_on_only_when_claude_says_so() {
        let hear = |text: Value| Told::default().hear(&json!({"k":"ran","text":text}));
        let status = |speed: Option<&str>, ultracode| {
            [Event::Status(Status {
                speed: speed.map(str::to_owned),
                ultracode,
                ..Status::default()
            })]
        };
        assert_eq!(
            hear(json!(
                "Ultracode on (this session only): dynamic workflows on every task"
            )),
            status(None, Some(true))
        );
        assert_eq!(
            hear(json!("Ultracode off. Effort stays high.")),
            status(None, Some(false))
        );
        assert_eq!(hear(json!("Fast mode ON")), status(Some("on"), None));
        assert_eq!(
            hear(json!("Set model to Haiku 9 · Fast mode OFF")),
            status(Some(""), None)
        );
        for refused in [
            json!("Fast mode unavailable: not in your plan"),
            Value::Null,
        ] {
            assert_eq!(hear(refused), status(None, None));
        }
    }

    #[test]
    fn what_the_terminal_asks_is_told() {
        let hear = |said: Value| Told::default().hear(&said);
        assert_eq!(
            hear(json!({"k":"state","status":"waiting"})),
            [Event::AsksInTerminal(true)]
        );
        assert_eq!(
            hear(json!({"k":"state","status":"busy"})),
            [Event::AsksInTerminal(false)]
        );
        assert_eq!(
            hear(json!({"k":"plan","text":"# Oil the hinge"})),
            [Event::Plan("# Oil the hinge".to_owned())]
        );
    }

    #[test]
    fn each_kind_of_tool_can_be_allowed_for_the_session() {
        let offered = |tool: &str| {
            let asked = asked(&json!({"tool": tool, "input": {}}));
            asked.lasting.into_iter().map(|(key, _)| key).next()
        };
        assert_eq!(offered("Write").as_deref(), Some(ACCEPT_EDITS));
        assert_eq!(offered("Bash").as_deref(), Some("same"));
        assert_eq!(offered("mcp__files__read").as_deref(), Some("tool"));
        assert_eq!(offered("AskUserQuestion"), None);
        assert_eq!(
            reply(Answer::Lasting("same".to_owned())),
            json!({"decision": "allow", "lasting": "same"})
        );
    }

    #[test]
    fn a_form_of_a_server_is_asked_and_its_answer_reaches_claude() {
        let form = json!({"mode": "form", "serverName": "orchard", "message": "Which tree?",
        "requestedSchema": {"type": "object", "properties": {
            "tree": {"type": "string", "enum": ["plum", "pear"]},
            "rows": {"type": "integer", "title": "Rows"},
            "rows_left": {"type": "integer", "title": "Rows"},
        }}});
        let asked = asked(&json!({"form": form}));
        assert_eq!(asked.kind, PermissionKind::Question);
        assert_eq!(asked.why.as_deref(), Some("Which tree?"));
        assert_eq!(asked.input["questions"][1]["question"], "Rows");
        let given = json!({"tree": "pear", "Rows": "3"});
        let filled = fill(&form, Answer::Answers(given.as_object().unwrap().clone()));
        assert_eq!(
            filled,
            json!({"action": "accept", "content": {"tree": "pear", "rows": 3}})
        );
        let told = |from: &str| {
            let mut answer = filled.clone();
            answer["from"] = from.into();
            json!({"requested_schema": {"x-lattice-answer": answer}}).to_string()
        };
        let answer = form_answer(&told("there"), "there").unwrap();
        let answer = serde_json::from_str::<Value>(&answer).unwrap();
        assert_eq!(
            answer["hookSpecificOutput"],
            json!({"hookEventName": "Elicitation", "action": "accept",
                "content": {"tree": "pear", "rows": 3}})
        );
        assert_eq!(form_answer(&told("the server"), "there"), None);
        let own = json!({"requested_schema": {"x-lattice-answer": filled}}).to_string();
        assert_eq!(form_answer(&own, "there"), None);
        assert_eq!(form_answer(r#"{"requested_schema": {}}"#, "there"), None);
        let given = json!({"Rows": "3", "Rows (rows_left)": "4"});
        assert_eq!(
            fill(&form, Answer::Answers(given.as_object().unwrap().clone())),
            json!({"action": "accept", "content": {"rows": 3, "rows_left": 4}})
        );
        let refuse = |stop| {
            fill(
                &form,
                Answer::Deny {
                    message: None,
                    stop,
                },
            )
        };
        assert_eq!(refuse(false), json!({"action": "decline"}));
        assert_eq!(refuse(true), json!({"action": "cancel"}));
    }

    #[test]
    fn a_terminal_gets_the_mod_and_its_address() {
        let data = std::env::temp_dir().join(format!("lattice-mod-address-{}", std::process::id()));
        let mut launch = Launch {
            program: "claude".to_owned(),
            args: Vec::new(),
            cwd: None,
            env: HashMap::new(),
            image_paste: b"",
        };
        equip(&mut launch, &data, "there").unwrap();
        let folder = data.join("claude-mod");
        assert_eq!(launch.env["LATTICE_BRIDGE"], "there");
        assert_eq!(
            launch.env["CLAUDE_CODE_PLUGIN_DIRS"],
            folder.to_string_lossy()
        );
        assert!(!launch.env.contains_key("WSLENV"));
        let module = folder.join("hooks").join("register.js");
        assert_eq!(fs::read_to_string(&module).unwrap(), FILES[2].1);
        let hooks = files::json::<Value>(&folder.join("hooks").join("hooks.json")).unwrap();
        let form = &hooks["hooks"]["Elicitation"][0]["hooks"][0];
        assert_eq!(
            form["command"],
            program().unwrap().to_string_lossy().as_ref()
        );
        assert_eq!(form["args"], json!([FORM]));
        let module = data
            .join("claude-mod-wsl")
            .join("hooks")
            .join("register.js");
        fs::create_dir_all(module.parent().unwrap()).unwrap();
        fs::write(&module, "old").unwrap();
        launch.program = "wsl.exe".to_owned();
        equip(&mut launch, &data, "there").unwrap();
        assert_eq!(fs::read_to_string(&module).unwrap(), FILES[2].1);
        assert!(launch.env["WSLENV"].ends_with("CLAUDE_CODE_PLUGIN_DIRS"));
        fs::remove_dir_all(data).unwrap();
    }
}
