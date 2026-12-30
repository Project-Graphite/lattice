use super::{
    Answer, Asked, Awaited, Event, Offer, Offers, Status, Wait,
    call::{self, Called},
    codex, list, offer, text,
};
use crate::agents::proposal;
use crate::agents::steps::{Ending, Step};
use crate::agents::text::iso_ms;
use crate::standing::{Doing, next_fire};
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
        concat!(
            "const TOOLS = ",
            include_str!("../../assets/tools.json"),
            include_str!("../../assets/claude/hooks/register.js")
        ),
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
pub const REFUSED: &str = "The user refused this in Lattice";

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

pub fn command_said(words: &str) -> Vec<Event> {
    let said = [
        json!({"k": "ran", "text": words}),
        json!({"k": "call", "said": words}),
    ];
    let mut told = Told::default();
    said.iter().flat_map(|said| told.hear(said)).collect()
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
                    let why = format!("The model declined to continue. {}", text("why"));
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
            Some("left") => {
                let running = said["running"].as_u64();
                let running = running.map(|count| Event::StillRuns(count as usize));
                let left = Event::Left(said["count"].as_u64());
                let waits = said["tasks"].is_array().then(|| Event::Waits(waits(said)));
                [left].into_iter().chain(running).chain(waits).collect()
            }
            Some("helper") => vec![Event::Helper {
                id: text("id"),
                name: text("name"),
            }],
            Some("through") => vec![Event::Through(text("id"))],
            Some("over") => vec![Event::Waited(text("id"))],
            Some("compacts") => {
                let compacts = said["on"] == true;
                vec![Event::Tells(compacts.then_some(Doing::Summarising))]
            }
            Some("failed") => vec![Event::Tells(Some(failed(said)))],
            Some("ended") => vec![Event::Ended(text("id"))],
            Some("kept") => vec![Event::Problem(match said["why"].as_str() {
                Some(why) => format!("Couldn't stop: {why}"),
                None => "Couldn't stop".to_owned(),
            })],
            Some("again") => vec![match said["why"].as_str() {
                Some(why) => Event::Problem(format!("Couldn't allow: {why}")),
                None => Event::Allowed(text("id")),
            }],
            Some("took") => vec![Event::Taken(text("id"))],
            Some("returned") => vec![Event::Refused(text("id"))],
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
            Some("ruled") => vec![Event::Ruled(said["on"] == true)],
            Some("call") => {
                let called = call::heard(said);
                let saved = (called == Some(Called::On)).then_some(Event::Saved);
                called.map(Event::Called).into_iter().chain(saved).collect()
            }
            Some("plan") => vec![Event::Plan(text("text"))],
            Some("asks") => vec![Event::Shown(Asked {
                key: text("at"),
                ..asked(said)
            })],
            Some("answered") => vec![Event::Settled(text("at"))],
            Some("blocked") => {
                let why = text("why");
                let category = why
                    .strip_prefix('[')
                    .and_then(|why| why.strip_suffix(']'))
                    .map(str::to_owned);
                vec![Event::Blocked {
                    id: text("id"),
                    why: category.unwrap_or(why),
                }]
            }
            Some("state") => {
                let asks = Event::AsksInTerminal(said["status"] == "waiting");
                let rests = (said["status"] == "idle").then_some(Event::Rests);
                [asks].into_iter().chain(rests).collect()
            }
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

fn waits(said: &Value) -> Vec<Wait> {
    let tasks = list(&said["tasks"]).map(|task| {
        let name = text(&task["name"]);
        Wait {
            id: text(&task["id"]),
            what: match task["type"].as_str() {
                Some("subagent" | "workflow") => Awaited::Agent(name),
                Some("shell" | "monitor") => Awaited::Command(name),
                _ => Awaited::Other,
            },
        }
    });
    let wakes = list(&said["wakes"]).map(|wake| {
        let schedule = wake["schedule"].as_str().unwrap_or_default();
        let once = wake["recurring"] == false;
        let at = once.then(|| next_fire(schedule, now_ms())).flatten();
        Wait {
            id: text(&wake["id"]),
            what: Awaited::WakeUp(at),
        }
    });
    tasks.chain(wakes).collect()
}

fn failed(said: &Value) -> Doing {
    let details = text(&said["details"]).to_lowercase();
    if details.contains("prompt is too long") {
        return Doing::Full;
    }
    Doing::Failed(Some(match said["why"].as_str() {
        Some("rate_limit") => match said["resets"].as_str() {
            Some(resets) => return Doing::LimitReached(iso_ms(resets)),
            None => "Too many requests",
        },
        Some("authentication_failed") => return Doing::SignIn,
        Some("oauth_org_not_allowed") => "Organisation not allowed",
        Some("account_on_hold") => "Account on hold",
        Some("verification_required") => "Verification required",
        Some("billing_error") => "Billing problem",
        Some("overloaded") => "Model overloaded",
        Some("invalid_request") => "Invalid request",
        Some("model_not_found") => "Model not found",
        Some("server_error") => "Server error",
        Some("max_output_tokens") => "Answer too long",
        Some("cloud_credential_error") => "Cloud sign-in failed",
        _ => return Doing::Failed(None),
    }))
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
    let kind = match tool {
        "AskUserQuestion" => PermissionKind::Question,
        "ExitPlanMode" => PermissionKind::Plan,
        _ => PermissionKind::Tool,
    };
    Asked {
        changes: proposal::claude(tool, &said["input"]),
        why: said["why"]
            .as_str()
            .filter(|_| kind == PermissionKind::Tool)
            .map(str::to_owned),
        plan: said["input"]["plan"]
            .as_str()
            .filter(|_| kind == PermissionKind::Plan)
            .map(str::to_owned),
        lasting: match tool {
            "AskUserQuestion" | "ExitPlanMode" => Vec::new(),
            "Edit" | "Write" | "NotebookEdit" => lasting(ACCEPT_EDITS, "Accept all edits"),
            tool if tool.starts_with("mcp__") => lasting("tool", "Always allow tool"),
            _ => lasting("same", "Always allow exactly this"),
        },
        offers: said["offers"].clone(),
        helper: said["agent"]
            .as_str()
            .or(said["helper"].as_str())
            .map(str::to_owned),
        ..Asked::new(&key, kind, tool, said["input"].clone())
    }
}

pub fn reply(answer: Answer) -> Value {
    match answer {
        Answer::Allow => json!({"decision": "allow"}),
        Answer::Changed(input) => json!({"decision": "allow", "input": input}),
        Answer::Lasting(lasting) if lasting == ACCEPT_EDITS => {
            let mode = json!({"type": "setMode", "mode": lasting, "destination": "session"});
            reply(Answer::Rules(vec![mode]))
        }
        Answer::Lasting(lasting) => json!({"decision": "allow", "lasting": lasting}),
        Answer::Rules(rules) => json!({"decision": "allow", "rules": rules}),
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
        Answer::Allow | Answer::Lasting(_) | Answer::Rules(_) => accepted(json!({})),
        Answer::Deny { stop: true, .. } => json!({"action": "cancel"}),
        Answer::Deny { .. } | Answer::Changed(_) => json!({"action": "decline"}),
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
    fn a_comment_counts_as_sent_once_claude_code_took_it() {
        let mut told = Told::default();
        let mut hears = |k: &str| told.hear(&json!({"k": k, "id": "said-1"}));
        assert_eq!(hears("took"), [Event::Taken("said-1".to_owned())]);
        assert_eq!(hears("returned"), [Event::Refused("said-1".to_owned())]);
    }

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
            problem("The model declined to continue. It is about locks.")
        );
        assert_eq!(
            refused(json!(null)),
            problem("The model declined to continue.")
        );
    }

    #[test]
    fn a_next_message_the_agent_proposes_is_told() {
        assert_eq!(
            Told::default().hear(&json!({"k":"suggest","text":"Paint the gate too"})),
            [Event::Suggested("Paint the gate too".to_owned())]
        );
    }

    #[test]
    fn an_organisations_rule_is_told() {
        let hear = |said: Value| Told::default().hear(&said);
        assert_eq!(hear(json!({"k":"ruled","on":true})), [Event::Ruled(true)]);
        assert_eq!(hear(json!({"k":"ruled","on":false})), [Event::Ruled(false)]);
    }

    #[test]
    fn a_commands_saved_answer_tells_what_the_module_would() {
        let speed = |words: &str| match &command_said(words)[..] {
            [Event::Status(status), ..] => status.speed.clone(),
            told => panic!("{told:?}"),
        };
        assert_eq!(speed("Fast mode ON").as_deref(), Some("on"));
        assert_eq!(speed("Fast mode OFF").as_deref(), Some(""));
        assert_eq!(speed("Set effort level to low"), None);
        let ended = command_said("Call ended.");
        assert!(ended.contains(&Event::Called(Called::Over(None))));
    }

    #[test]
    fn what_a_turn_leaves_running_is_counted() {
        let hear = |said: Value| Told::default().hear(&said);
        assert_eq!(hear(json!({"k":"left","count":2})), [Event::Left(Some(2))]);
        assert_eq!(hear(json!({"k":"left"})), [Event::Left(None)]);
        assert_eq!(
            hear(json!({"k":"left","count":2,"running":1})),
            [Event::Left(Some(2)), Event::StillRuns(1)]
        );
        let ended = Event::Ended("b1".to_owned());
        assert_eq!(hear(json!({"k":"ended","id":"b1"})), [ended]);
        assert_eq!(
            hear(json!({"k":"kept","why":"A rule forbids it"})),
            [Event::Problem(
                "Couldn't stop: A rule forbids it".to_owned()
            )]
        );
        let allowed = Event::Allowed("c1".to_owned());
        assert_eq!(hear(json!({"k":"again","id":"c1"})), [allowed]);
        assert_eq!(
            hear(json!({"k":"again","id":"c1","why":"It is gone"})),
            [Event::Problem("Couldn't allow: It is gone".to_owned())]
        );
    }

    #[test]
    fn the_module_in_claude_code_keeps_its_calls_apart() {
        let node = || std::process::Command::new("node");
        if node().arg("--version").output().is_err() {
            return;
        }
        let folder = std::env::temp_dir().join(format!("lattice-module-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let module = folder.join("register.mjs");
        fs::write(&module, FILES[2].1).unwrap();
        let tests = concat!(env!("CARGO_MANIFEST_DIR"), "/src/direct/claude_tests.mjs");
        let ran = node().arg(tests).arg(module).output().unwrap();
        fs::remove_dir_all(folder).unwrap();
        assert!(
            ran.status.success(),
            "{}",
            String::from_utf8_lossy(&ran.stderr)
        );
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
        assert_eq!(offered("ExitPlanMode"), None);
        assert_eq!(
            reply(Answer::Lasting("same".to_owned())),
            json!({"decision": "allow", "lasting": "same"})
        );
    }

    #[test]
    fn a_plan_comes_with_its_text_and_a_changed_edit_makes_no_rule() {
        let asks = |tool: &str| asked(&json!({"tool": tool, "input": {"plan": "# Gate"}})).plan;
        assert_eq!(asks("ExitPlanMode").as_deref(), Some("# Gate"));
        assert_eq!(asks("mcp__shed__plan"), None);
        let oil = json!({"old_string": "rust", "new_string": "oil"});
        assert_eq!(
            reply(Answer::Changed(oil.clone())),
            json!({"decision": "allow", "input": oil})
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
    fn a_request_carries_what_claude_offers_to_keep_and_the_rules_go_back() {
        let offers = json!([{"type": "addDirectories", "directories": ["C:\\shed"],
            "destination": "session"}]);
        let said = json!({"k": "asks", "at": "7", "tool": "Bash", "input": {"command": "ls"},
            "offers": offers, "why": "It reads outside the project"});
        let [Event::Shown(shown)] = &Told::default().hear(&said)[..] else {
            panic!("it is not shown");
        };
        assert_eq!((shown.key.as_str(), shown.tool.as_str()), ("7", "Bash"));
        assert_eq!(shown.offers, offers);
        assert_eq!(shown.why.as_deref(), Some("It reads outside the project"));
        assert_eq!(
            Told::default().hear(&json!({"k": "answered", "at": "7"})),
            [Event::Settled("7".to_owned())]
        );
        let rules = offers.as_array().unwrap().clone();
        assert_eq!(
            reply(Answer::Rules(rules)),
            json!({"decision": "allow", "rules": offers})
        );
        assert_eq!(
            reply(Answer::Lasting(ACCEPT_EDITS.to_owned())),
            json!({"decision": "allow", "rules": [
                {"type": "setMode", "mode": "acceptEdits", "destination": "session"}]})
        );
        assert_eq!(
            Told::default().hear(&json!({"k": "blocked", "id": "c1", "why": "[Git Destructive]"})),
            [Event::Blocked {
                id: "c1".to_owned(),
                why: "Git Destructive".to_owned()
            }]
        );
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

    #[test]
    fn a_request_names_the_helper_that_asks() {
        let helper = |said: Value| asked(&said).helper;
        assert_eq!(helper(json!({"tool": "Bash", "input": {}})), None);
        for name in ["agent", "helper"] {
            let said = json!({"tool": "Bash", "input": {}, name: "h1"});
            assert_eq!(helper(said).as_deref(), Some("h1"));
        }
    }
}
