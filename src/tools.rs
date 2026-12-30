pub mod serve;

use crate::agents::Agent;
use crate::direct::{Look, PageAct, PageAsk, StartAsk, Surrounding, TerminalAsk};
use crate::files;
use crate::wsl;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::LazyLock;

pub const LIST: &str = include_str!("../assets/tools.json");
pub const SERVER: &str = "lattice";
pub const STARTS_ONE: &str = "start_conversation";
const CALLS_WITHIN: u32 = 600;
const STARTED: &str = " is starting in tab ";
const AS: &str = ", behind the others, as conversation ";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tool {
    pub name: String,
    title: Option<String>,
    why: String,
    reads: bool,
    asks: bool,
    #[serde(default)]
    runs: bool,
    description: String,
    when_to_use: String,
    input_schema: Value,
}

pub static TOOLS: LazyLock<Vec<Tool>> =
    LazyLock::new(|| serde_json::from_str(LIST).expect("the tools are written in valid JSON"));

impl Tool {
    fn listed(&self) -> Value {
        json!({
            "name": self.name,
            "title": self.title.as_ref().unwrap_or(&self.name),
            "description": format!("{} {}", self.description, self.when_to_use),
            "inputSchema": self.input_schema,
            "annotations": {
                "readOnlyHint": self.reads && !self.asks,
                "destructiveHint": self.runs || !self.reads,
                "openWorldHint": self.asks,
            },
        })
    }
}

pub fn filled(tool: &str, mut input: Value, agent: Agent, folder: Option<&Path>) -> Value {
    if tool.strip_prefix("mcp__lattice__") == Some(STARTS_ONE)
        && let Some(asked) = input.as_object_mut()
    {
        let folder = folder.unwrap_or(Path::new(""));
        let folder = asked.get("folder").and_then(Value::as_str).map_or_else(
            || folder.to_owned(),
            |asked| files::resolved(&wsl::joined(folder, asked)),
        );
        asked.insert("folder".to_owned(), wsl::shown(&folder).into());
        asked.entry("agent").or_insert_with(|| agent.key().into());
    }
    input
}

pub fn started(agent: Agent, tab: u64, number: u64, folder: &str) -> String {
    format!(
        "{}{STARTED}{tab}{AS}{number}, in {folder}. It is the person's conversation now, and its answers do not come back to you",
        agent.name()
    )
}

pub fn started_in(answer: &str) -> Option<(Agent, u64)> {
    let (before, after) = answer.split_once(STARTED)?;
    let mut agents = Agent::ALL.into_iter();
    let agent = agents.find(|agent| before.ends_with(agent.name()))?;
    let (tab, after) = after.split_once(AS)?;
    let end = after.find(|letter: char| !letter.is_ascii_digit())?;
    tab.parse::<u64>().ok()?;
    Some((agent, after[..end].parse().ok()?))
}

pub fn why(tool: &str) -> Option<&'static str> {
    let name = tool.strip_prefix("mcp__lattice__")?;
    let tool = TOOLS.iter().find(|tool| tool.name == name)?;
    Some(&tool.why)
}

pub fn surrounding(said: &Value) -> Surrounding {
    let asked = &said["asked"];
    let word = |name: &str| asked[name].as_str().map(str::to_owned);
    let words = |name: &str| word(name).unwrap_or_default();
    match said["what"].as_str() {
        Some("terminals") => {
            Surrounding::Terminals(said["commands"].as_u64().unwrap_or(3) as usize)
        }
        Some("open_tabs") => Surrounding::Tabs,
        Some("show") => Surrounding::Show {
            file: words("file"),
            line: asked["line"].as_u64().and_then(|line| line.try_into().ok()),
            changes: asked["changes"] == true,
        },
        Some("use_terminal") => Surrounding::Terminal(TerminalAsk {
            what: words("do"),
            text: words("text"),
            terminal: asked["terminal"].as_u64(),
            folder: word("folder"),
            wait: asked["wait"].as_u64(),
        }),
        Some(STARTS_ONE) => Surrounding::Start(StartAsk {
            prompt: words("prompt"),
            agent: word("agent"),
            folder: word("folder"),
        }),
        Some(what @ ("read_page" | "use_page" | "page_log" | "page_script")) => {
            let look = match asked["of"].as_str() {
                Some("page") => Look::Page,
                Some("thing") => Look::Thing,
                Some("phone") => Look::Phone,
                _ => Look::View,
            };
            Surrounding::Page(PageAsk {
                page: asked["page"].as_u64(),
                part: asked["part"].as_u64().unwrap_or(1).max(1) as usize,
                picture: asked["picture"] == true || asked["of"].is_string(),
                look,
                at: asked["at"].as_u64(),
                to: asked["to"].as_u64(),
                find: word("find").filter(|words| !words.trim().is_empty()),
                wait_for: word("wait_for").filter(|words| !words.trim().is_empty()),
                log: (what == "page_log").then_some(asked["all"] == true),
                script: word("script").filter(|_| what == "page_script"),
                act: word("do")
                    .filter(|_| what == "use_page")
                    .map(|what| PageAct {
                        what,
                        at: asked["at"].as_u64(),
                        text: word("text"),
                        enter: asked["enter"] == true,
                    }),
            })
        }
        _ => Surrounding::Problems(said["file"].as_str().map(str::to_owned)),
    }
}

pub struct Offer {
    program: String,
    args: [String; 2],
}

impl Offer {
    pub fn new(program: &Path, address: &str, is_in_wsl: bool) -> Self {
        Self {
            program: match is_in_wsl {
                true => wsl::inside(program),
                false => program.to_string_lossy().into_owned(),
            },
            args: [serve::ARG.to_owned(), address.to_owned()],
        }
    }

    pub fn for_codex(&self) -> Vec<String> {
        let args = self.args.each_ref().map(|arg| toml_text(arg)).join(",");
        let asks = TOOLS.iter().filter(|tool| tool.name == "page_script");
        [
            format!("command={}", toml_text(&self.program)),
            format!("args=[{args}]"),
            format!("tool_timeout_sec={CALLS_WITHIN}"),
        ]
        .into_iter()
        .chain(asks.map(|tool| format!("tools.{}.approval_mode='prompt'", tool.name)))
        .flat_map(|set| ["-c".to_owned(), format!("mcp_servers.{SERVER}.{set}")])
        .collect()
    }

    pub fn for_acp(&self) -> Value {
        json!({"name": SERVER, "command": self.program, "args": self.args, "env": []})
    }
}

pub fn toml_text(text: &str) -> String {
    match text.contains('\'') {
        true => json!(text).to_string(),
        false => format!("'{text}'"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn what_an_agent_wants_to_see_is_known_by_its_name() {
        assert_eq!(
            surrounding(&json!({"what": "terminals"})),
            Surrounding::Terminals(3)
        );
        assert_eq!(
            surrounding(&json!({"what": "terminals", "commands": 7})),
            Surrounding::Terminals(7)
        );
        assert_eq!(
            surrounding(&json!({"what": "open_tabs"})),
            Surrounding::Tabs
        );
        assert_eq!(
            surrounding(&json!({"what": "read_page", "asked": {"picture": true}})),
            Surrounding::Page(PageAsk {
                part: 1,
                picture: true,
                ..PageAsk::default()
            })
        );
        let ran = json!({"do": "run", "text": "npm run dev", "folder": "app"});
        assert_eq!(
            surrounding(&json!({"what": "use_terminal", "asked": ran})),
            Surrounding::Terminal(TerminalAsk {
                what: "run".to_owned(),
                text: "npm run dev".to_owned(),
                folder: Some("app".to_owned()),
                ..TerminalAsk::default()
            })
        );
        let typed = json!({"page": 4, "do": "type", "at": 9, "text": "Plum", "enter": true});
        assert_eq!(
            surrounding(&json!({"what": "use_page", "asked": typed})),
            Surrounding::Page(PageAsk {
                page: Some(4),
                part: 1,
                picture: false,
                act: Some(PageAct {
                    what: "type".to_owned(),
                    at: Some(9),
                    text: Some("Plum".to_owned()),
                    enter: true,
                }),
                at: Some(9),
                ..PageAsk::default()
            })
        );
        assert_eq!(
            surrounding(&json!({"what": "problems"})),
            Surrounding::Problems(None)
        );
        assert_eq!(
            surrounding(&json!({"what": "problems", "file": "gate.rs"})),
            Surrounding::Problems(Some("gate.rs".to_owned()))
        );
    }

    #[test]
    fn every_tool_is_offered_with_what_an_agent_needs_to_decide_about_it() {
        let names = TOOLS.iter().map(|tool| &tool.name).collect::<HashSet<_>>();
        assert_eq!(names.len(), TOOLS.len());
        let hints = |name: &str| {
            let tool = TOOLS.iter().find(|tool| tool.name == name).unwrap();
            let listed = tool.listed();
            assert_eq!(listed["inputSchema"]["type"], "object", "{name}");
            let hints = &listed["annotations"];
            (
                hints["readOnlyHint"] == true,
                hints["destructiveHint"] == true,
            )
        };
        assert_eq!(hints("board"), (true, false));
        assert_eq!(hints("read_page"), (false, false));
        for name in [
            "use_page",
            "use_terminal",
            "start_conversation",
            "page_script",
        ] {
            assert_eq!(hints(name), (false, true), "{name}");
        }
        assert!(why("mcp__lattice__show").is_some() && why("mcp__notes__show").is_none());
    }

    #[test]
    fn each_agent_is_told_of_the_server_in_its_own_words() {
        let offer = Offer::new(
            Path::new(r"C:\It's here\lattice.exe"),
            "C:/data/a.sock",
            false,
        );
        let codex = offer.for_codex();
        assert_eq!(codex.len() % 2, 0);
        assert!(codex.iter().step_by(2).all(|flag| flag == "-c"));
        assert_eq!(
            codex[1],
            r#"mcp_servers.lattice.command="C:\\It's here\\lattice.exe""#
        );
        assert_eq!(
            codex[3],
            "mcp_servers.lattice.args=['--tools','C:/data/a.sock']"
        );
        assert_eq!(
            offer.for_acp(),
            json!({"name": "lattice", "command": r"C:\It's here\lattice.exe",
                "args": ["--tools", "C:/data/a.sock"], "env": []})
        );
    }

    #[test]
    fn a_request_to_start_one_says_which_agent_where_and_what() {
        let name = "mcp__lattice__start_conversation";
        let folder = std::env::temp_dir();
        let shown = |input: Value| filled(name, input, Agent::Codex, Some(&folder));
        assert_eq!(
            shown(json!({ "prompt": "Oil the gate" })),
            json!({ "prompt": "Oil the gate", "agent": "codex", "folder": wsl::shown(&folder) })
        );
        assert_eq!(
            shown(json!({ "prompt": "Oil", "agent": "claude", "folder": "oak/../gate" })),
            json!({ "prompt": "Oil", "agent": "claude", "folder": wsl::shown(&folder.join("gate")) })
        );
        let inside = Path::new(r"\\wsl.localhost\Ubuntu\home\me");
        let inside = filled(
            name,
            json!({ "folder": "/srv" }),
            Agent::Claude,
            Some(inside),
        );
        if cfg!(windows) {
            assert_eq!(inside["folder"], "/srv");
        }
        let other = json!({ "do": "run" });
        let left = filled(
            "mcp__lattice__use_terminal",
            other.clone(),
            Agent::Claude,
            None,
        );
        assert_eq!(left, other);
        assert_eq!(
            surrounding(
                &json!({"what": "start_conversation", "asked": {"prompt": "Oil", "agent": "codex"}})
            ),
            Surrounding::Start(StartAsk {
                prompt: "Oil".to_owned(),
                agent: Some("codex".to_owned()),
                folder: None,
            })
        );
    }

    #[test]
    fn the_answer_leads_to_the_conversation_it_is_about() {
        for agent in Agent::ALL {
            for number in [1, 12, 40_071] {
                let answer = started(agent, 3, number, &started(agent, 4, 5, "C:/gate"));
                assert_eq!(started_in(&answer), Some((agent, number)));
                assert_eq!(
                    started_in(&format!("Output:\n{answer}")),
                    Some((agent, number))
                );
            }
        }
        for refused in [
            "",
            "Codex is not signed in",
            "Gate is starting in tab 3, behind the others, as conversation 4,",
            "Codex is starting in tab 3,",
        ] {
            assert_eq!(started_in(refused), None);
        }
    }
}
