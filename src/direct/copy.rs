use super::rpc::{Out, Protocol, connect};
use super::{Command, Connection, Event, antigravity, codex, text};
use crate::agents::back::Cut;
use crate::agents::transcript::{self, Entry};
use crate::agents::{Agent, SessionRecord, launch};
use crate::settings::Settings;
use crate::wsl;
use serde_json::{Value, json};
use std::mem;
use std::path::Path;

pub fn begin(
    session: &SessionRecord,
    cut: Option<Cut>,
    name: String,
    settings: &Settings,
    home: &Path,
) -> Result<Connection, String> {
    if cut == Some(Cut::Nothing) {
        return Err("There is nothing before this message to copy".to_owned());
    }
    let id = session.id.clone();
    let folder = session.cwd.as_deref().map(wsl::shown).unwrap_or_default();
    let connected = match session.agent {
        Agent::Claude => {
            let cut = match &cut {
                Some(Cut::Row(row)) => vec!["--resume-session-at", row],
                _ => Vec::new(),
            };
            connect(launch::branch(session, &cut, home)?, Claude { name })
        }
        Agent::Codex => {
            let turn = match cut {
                Some(Cut::Turn(turn)) => Some(turn),
                _ => None,
            };
            let codex = Codex {
                id,
                turn,
                name,
                copy: None,
            };
            connect(launch::serve(session, false, settings, home)?, codex)
        }
        Agent::Antigravity => {
            let message = match cut {
                Some(Cut::Message { text, nth }) => Some((text, nth)),
                _ => None,
            };
            let antigravity = Antigravity {
                id,
                folder,
                message,
                ..Antigravity::default()
            };
            connect(launch::serve(session, false, settings, home)?, antigravity)
        }
    };
    connected.map_err(|error| format!("{} could not start: {error}", session.agent.name()))
}

pub async fn made(connection: Connection) -> Result<String, String> {
    let mut made = None;
    loop {
        for event in connection.told.receive().await {
            match event {
                Event::Session(id) => made = Some(id),
                Event::Gone(problem) => {
                    return made.ok_or_else(|| {
                        problem.unwrap_or_else(|| "The agent made no copy".to_owned())
                    });
                }
                _ => {}
            }
        }
    }
}

fn end(copy: Option<&str>, problem: Option<String>, out: &mut Out) {
    out.events
        .extend(copy.map(|copy| Event::Session(copy.to_owned())));
    out.tell(Event::Gone(problem));
}

struct Claude {
    name: String,
}

impl Protocol for Claude {
    const MARKED: bool = false;

    fn begin(&mut self, out: &mut Out) {
        let words = format!("/rename {}", self.name);
        out.lines
            .push(json!({"type": "user", "message": {"role": "user", "content": words}}));
    }

    fn hear(&mut self, message: Value, out: &mut Out) {
        if message["type"] != "result" {
            return;
        }
        if message["is_error"] == true {
            let problem = message["errors"][0].as_str().or(message["result"].as_str());
            end(None, problem.map(str::to_owned), out);
        } else {
            end(message["session_id"].as_str(), None, out);
        }
    }

    fn obey(&mut self, _: Command, _: &mut Out) {}
}

struct Codex {
    id: String,
    turn: Option<String>,
    name: String,
    copy: Option<String>,
}

impl Protocol for Codex {
    const MARKED: bool = false;

    fn begin(&mut self, out: &mut Out) {
        out.ask("initialize", codex::hello());
    }

    fn hear(&mut self, message: Value, out: &mut Out) {
        let id = &message["id"];
        if message["method"].is_string() {
            if !id.is_null() {
                out.refuse(id);
            }
            return;
        }
        if self.copy.is_some() {
            return end(self.copy.as_deref(), None, out);
        }
        if let Some(problem) = message["error"]["message"].as_str() {
            return end(None, Some(problem.to_owned()), out);
        }
        match message["result"]["thread"]["id"].as_str() {
            Some(copy) => {
                out.ask(
                    "thread/name/set",
                    json!({"threadId": copy, "name": self.name}),
                );
                self.copy = Some(copy.to_owned());
            }
            None => {
                out.notify("initialized", json!({}));
                let mut asked = json!({"threadId": self.id, "excludeTurns": true});
                if let Some(turn) = &self.turn {
                    asked["beforeTurnId"] = turn.as_str().into();
                }
                out.ask("thread/fork", asked);
            }
        }
    }

    fn obey(&mut self, _: Command, _: &mut Out) {}
}

#[derive(Default)]
struct Antigravity {
    id: String,
    folder: String,
    message: Option<(String, usize)>,
    has_met: bool,
    asks: Option<String>,
    latest: Option<String>,
    said: Vec<(String, Option<String>)>,
}

impl Antigravity {
    fn fork(&self, after: Option<&str>, out: &mut Out) {
        let mut asked = json!({"sessionId": self.id, "cwd": self.folder, "mcpServers": []});
        if let Some(after) = after {
            asked["_meta"] = json!({"jetbrains": {"air": {"fork": {"messageId": after}}}});
        }
        out.ask("session/fork", asked);
    }

    fn told(&mut self, update: &Value) {
        let kind = update["sessionUpdate"].as_str().unwrap_or_default();
        if kind == "user_message_chunk" {
            let asks = self.asks.get_or_insert_default();
            asks.push_str(&text(&update["content"]["text"]));
            return;
        }
        self.keep_asked();
        if let Some(id) = update["messageId"].as_str() {
            self.latest = Some(id.to_owned());
        }
    }

    fn keep_asked(&mut self) {
        if let Some(asked) = self.asks.take() {
            self.said.push((asked, self.latest.clone()));
        }
    }

    fn before(&self) -> Option<&str> {
        let (wanted, nth) = self.message.as_ref()?;
        let is_wanted = |said: &str| {
            let line = json!({"type": "USER_INPUT", "content": said});
            transcript::entries(Agent::Antigravity, &line) == [Entry::User(wanted.clone())]
        };
        let mut same = self.said.iter().filter(|(said, _)| is_wanted(said));
        same.nth(*nth)?.1.as_deref()
    }
}

impl Protocol for Antigravity {
    const MARKED: bool = true;

    fn begin(&mut self, out: &mut Out) {
        out.ask("initialize", antigravity::hello());
    }

    fn hear(&mut self, message: Value, out: &mut Out) {
        let id = &message["id"];
        if message["method"].is_string() {
            if !id.is_null() {
                out.refuse(id);
            } else if message["params"]["sessionId"] == self.id {
                self.told(&message["params"]["update"]);
            }
            return;
        }
        if message["error"].is_object() {
            return end(None, Some(antigravity::trouble(&message["error"])), out);
        }
        if let Some(copy) = message["result"]["sessionId"]
            .as_str()
            .filter(|copy| *copy != self.id)
        {
            return end(Some(copy), None, out);
        }
        if mem::replace(&mut self.has_met, true) {
            self.keep_asked();
            return match self.before() {
                Some(after) => self.fork(Some(after), out),
                None => {
                    let problem = "Antigravity does not find this message in its own history";
                    end(None, Some(problem.to_owned()), out);
                }
            };
        }
        let able = &message["result"]["agentCapabilities"]["sessionCapabilities"]["fork"];
        if let Some(problem) = antigravity::outdated(&message) {
            end(None, Some(problem), out);
        } else if able.is_null() {
            let problem = "This version of Antigravity cannot copy a session";
            end(None, Some(problem.to_owned()), out);
        } else if self.message.is_some() {
            let asked = json!({"sessionId": self.id, "cwd": self.folder, "mcpServers": []});
            out.ask("session/load", asked);
        } else {
            self.fork(None, out);
        }
    }

    fn obey(&mut self, _: Command, _: &mut Out) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hears(protocol: &mut impl Protocol, message: Value) -> (Vec<Value>, Vec<Event>) {
        let mut out = Out::default();
        protocol.hear(message, &mut out);
        (out.lines, out.events)
    }

    fn copied(id: &str) -> Vec<Event> {
        vec![Event::Session(id.to_owned()), Event::Gone(None)]
    }

    fn gone(problem: &str) -> Vec<Event> {
        vec![Event::Gone(Some(problem.to_owned()))]
    }

    #[test]
    fn claude_names_its_copy_without_asking_the_model() {
        let mut claude = Claude {
            name: "Copy of \"the gate\" & more".to_owned(),
        };
        let mut out = Out::default();
        claude.begin(&mut out);
        assert_eq!(
            out.lines[0]["message"]["content"],
            "/rename Copy of \"the gate\" & more"
        );
        let told = hears(&mut claude, json!({"type": "system", "session_id": "new"}));
        assert_eq!(told, (vec![], vec![]));
        let done = json!({"type": "result", "is_error": false, "session_id": "new"});
        assert_eq!(hears(&mut claude, done).1, copied("new"));
        let failed = json!({"type": "result", "is_error": true, "session_id": "new",
            "errors": ["No message found"]});
        assert_eq!(hears(&mut claude, failed).1, gone("No message found"));
    }

    #[test]
    fn codex_copies_what_was_said_before_a_turn_and_names_it() {
        let mut codex = Codex {
            id: "t".to_owned(),
            turn: Some("turn-2".to_owned()),
            name: "Copy of the gate".to_owned(),
            copy: None,
        };
        let asked = hears(&mut codex, json!({"id": 1, "result": {}})).0;
        assert_eq!(asked[0]["method"], "initialized");
        assert_eq!(asked[1]["method"], "thread/fork");
        assert_eq!(
            asked[1]["params"],
            json!({"threadId": "t", "excludeTurns": true, "beforeTurnId": "turn-2"})
        );
        let wants = json!({"id": 7, "method": "item/tool/requestUserInput", "params": {}});
        assert!(hears(&mut codex, wants).0[0]["error"].is_object());
        let forked = json!({"id": 2, "result": {"thread": {"id": "new"}}});
        let asked = hears(&mut codex, forked).0;
        assert_eq!(
            asked[0]["params"],
            json!({"threadId": "new", "name": "Copy of the gate"})
        );
        let named = json!({"id": 3, "error": {"message": "no name"}});
        assert_eq!(hears(&mut codex, named).1, copied("new"));
        codex.copy = None;
        let failed = json!({"id": 2, "error": {"message": "turn not found: turn-2"}});
        assert_eq!(hears(&mut codex, failed).1, gone("turn not found: turn-2"));
    }

    fn antigravity(message: Option<(&str, usize)>) -> Antigravity {
        Antigravity {
            id: "a".to_owned(),
            folder: "orchard".to_owned(),
            message: message.map(|(text, nth)| (text.to_owned(), nth)),
            ..Antigravity::default()
        }
    }

    fn met(able: Value) -> Value {
        json!({"id": 1, "result": {"agentInfo": {"version": "1.6.4"},
            "agentCapabilities": {"sessionCapabilities": able}}})
    }

    #[test]
    fn antigravity_copies_through_the_answer_before_the_message() {
        let mut copying = antigravity(Some(("Go on", 1)));
        let asked = hears(&mut copying, met(json!({"fork": {}}))).0;
        assert_eq!(asked[0]["method"], "session/load");
        let update = |kind: &str, id: Value, text: &str| {
            json!({"method": "session/update", "params": {"sessionId": "a", "update":
                {"sessionUpdate": kind, "messageId": id, "content": {"type": "text", "text": text}}}})
        };
        for (kind, id, text) in [
            ("user_message_chunk", Value::Null, "Go on"),
            ("agent_message_chunk", json!("m1"), "Done"),
            ("user_message_chunk", Value::Null, "Mend "),
            ("user_message_chunk", Value::Null, "it"),
            ("agent_thought_chunk", json!("m2"), "Hm"),
            ("tool_call", Value::Null, ""),
            ("agent_message_chunk", json!("m3"), "Mended"),
            ("user_message_chunk", Value::Null, "Go on"),
            ("agent_message_chunk", json!("m4"), "Done"),
        ] {
            let told = hears(&mut copying, update(kind, id, text));
            assert_eq!(told, (vec![], vec![]));
        }
        let asked = hears(&mut copying, json!({"id": 2, "result": {}})).0;
        assert_eq!(asked[0]["method"], "session/fork");
        assert_eq!(
            asked[0]["params"]["_meta"]["jetbrains"]["air"]["fork"]["messageId"],
            "m3"
        );
        let made = json!({"id": 3, "result": {"sessionId": "new"}});
        assert_eq!(hears(&mut copying, made).1, copied("new"));
    }

    #[test]
    fn antigravity_copies_nothing_it_cannot_place() {
        let mut whole = antigravity(None);
        let asked = hears(&mut whole, met(json!({"fork": {}}))).0;
        assert_eq!(asked[0]["method"], "session/fork");
        assert!(asked[0]["params"]["_meta"].is_null());
        let mut old = antigravity(None);
        assert_eq!(
            hears(&mut old, met(json!({}))).1,
            gone("This version of Antigravity cannot copy a session")
        );
        let mut lost = antigravity(Some(("Never said", 0)));
        hears(&mut lost, met(json!({"fork": {}})));
        assert_eq!(
            hears(&mut lost, json!({"id": 2, "result": {}})).1,
            gone("Antigravity does not find this message in its own history")
        );
    }
}
