use super::rpc::{Out, Protocol, connect};
use super::{Command, Connection, Event, codex, text};
use crate::agents::{Agent, SessionRecord, launch};
use crate::settings::Settings;
use crate::wsl;
use serde_json::{Map, Value, json};
use std::path::Path;

const ANSWER: &str = "answer";
const ABOUT: &str = "This is a side question about what we did so far. Answer it from what you \
                     already know, briefly. You have no tools here and change nothing.";

pub fn is_possible(agent: Agent) -> bool {
    agent != Agent::Antigravity
}

pub fn ask(
    session: &SessionRecord,
    question: String,
    model: Option<&str>,
    settings: &Settings,
    home: &Path,
) -> Result<Connection, String> {
    let connected = if session.agent == Agent::Codex {
        let codex = Codex {
            id: session.id.clone(),
            folder: session.cwd.as_deref().map(wsl::shown),
            question,
            copy: None,
            problem: None,
        };
        connect(launch::serve(session, false, settings, home)?, codex)
    } else {
        let model = model.into_iter().flat_map(|model| ["--model", model]);
        let more = ["--no-session-persistence"].into_iter().chain(model);
        let launch = launch::branch(session, &more.collect::<Vec<_>>(), home)?;
        connect(launch, Claude { question })
    };
    connected.map_err(|error| format!("{} could not start: {error}", session.agent.name()))
}

fn answered(answer: String, out: &mut Out) {
    out.tell(Event::Wrote {
        at: ANSWER.to_owned(),
        text: Some(answer),
        on_the_way: false,
    });
}

struct Claude {
    question: String,
}

impl Protocol for Claude {
    const MARKED: bool = false;

    fn begin(&mut self, out: &mut Out) {
        let request = json!({"subtype": "side_question", "question": self.question, "history": []});
        out.lines
            .push(json!({"type": "control_request", "request_id": ANSWER, "request": request}));
    }

    fn hear(&mut self, message: Value, out: &mut Out) {
        let reply = &message["response"];
        match message["type"].as_str() {
            Some("control_response") if reply["request_id"] == ANSWER => {
                let said = &reply["response"];
                if let Some(problem) = reply["error"].as_str() {
                    return out.tell(Event::Gone(Some(problem.to_owned())));
                }
                if let Some(answer) = said["response"].as_str() {
                    answered(answer.to_owned(), out);
                }
                let is_cut = said["unfinished"] == true;
                out.tell(Event::Gone(
                    is_cut.then(|| "The answer was cut off".to_owned()),
                ));
            }
            Some("result") if message["is_error"] == true => {
                let problem = message["errors"][0].as_str().or(message["result"].as_str());
                out.tell(Event::Gone(problem.map(str::to_owned)));
            }
            Some("system") => out.tell(Event::Ready),
            _ => {}
        }
    }

    fn obey(&mut self, _: Command, _: &mut Out) {}
}

struct Codex {
    id: String,
    folder: Option<String>,
    question: String,
    copy: Option<String>,
    problem: Option<String>,
}

impl Codex {
    fn told(&mut self, method: &str, params: &Value, out: &mut Out) {
        let item = &params["item"];
        match method {
            "item/agentMessage/delta" => out.tell(Event::Text {
                at: text(&params["itemId"]),
                piece: text(&params["delta"]),
            }),
            "item/completed" if item["type"] == "agentMessage" => {
                if item["phase"] == "commentary" {
                    out.tell(Event::Wrote {
                        at: text(&item["id"]),
                        text: None,
                        on_the_way: true,
                    });
                } else {
                    answered(text(&item["text"]), out);
                }
            }
            "error" if params["willRetry"] != true => {
                self.problem = Some(codex::complaint(&params["error"]));
            }
            "turn/completed" => {
                let error = &params["turn"]["error"];
                let problem = error.is_object().then(|| codex::complaint(error));
                out.tell(Event::Gone(self.problem.take().or(problem)));
            }
            _ => {}
        }
    }
}

impl Protocol for Codex {
    const MARKED: bool = false;

    fn begin(&mut self, out: &mut Out) {
        out.ask("initialize", codex::hello());
    }

    fn hear(&mut self, message: Value, out: &mut Out) {
        let id = &message["id"];
        match message["method"].as_str() {
            Some(method) if id.is_null() => return self.told(method, &message["params"], out),
            Some(_) => return out.refuse(id),
            None => {}
        }
        if let Some(problem) = message["error"]["message"].as_str() {
            return out.tell(Event::Gone(Some(problem.to_owned())));
        }
        if self.copy.is_some() {
            return out.tell(Event::Ready);
        }
        let (settings, copy) = (
            &message["result"]["config"],
            &message["result"]["thread"]["id"],
        );
        if let Some(copy) = copy.as_str() {
            let words = format!("{ABOUT}\n\n{}", self.question);
            out.ask(
                "turn/start",
                json!({
                    "threadId": copy,
                    "environments": [],
                    "input": [{"type": "text", "text": words, "text_elements": []}],
                }),
            );
            self.copy = Some(copy.to_owned());
        } else if settings.is_object() {
            let servers = settings["mcp_servers"].as_object().into_iter().flatten();
            let servers = servers.map(|(name, _)| (name.clone(), json!({"enabled": false})));
            out.ask(
                "thread/fork",
                json!({
                    "threadId": self.id,
                    "excludeTurns": true,
                    "ephemeral": true,
                    "sandbox": "read-only",
                    "approvalPolicy": "never",
                    "config": {
                        "features": {"apps": false, "plugins": false, "hooks": false},
                        "mcp_servers": servers.collect::<Map<_, _>>(),
                    },
                }),
            );
        } else {
            out.notify("initialized", json!({}));
            out.ask(
                "config/read",
                json!({"cwd": self.folder, "excludeOrigins": true}),
            );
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

    fn wrote(text: &str) -> Event {
        Event::Wrote {
            at: ANSWER.to_owned(),
            text: Some(text.to_owned()),
            on_the_way: false,
        }
    }

    #[test]
    fn claude_answers_beside_the_session() {
        let mut claude = Claude {
            question: "Which hinge?".to_owned(),
        };
        let mut out = Out::default();
        claude.begin(&mut out);
        let request = &out.lines[0]["request"];
        assert_eq!(request["subtype"], "side_question");
        assert_eq!(request["question"], "Which hinge?");
        let reply = |response: Value| {
            json!({"type": "control_response", "response":
                {"subtype": "success", "request_id": ANSWER, "response": response}})
        };
        let told = hears(&mut claude, reply(json!({"response": "The left one"})));
        assert_eq!(told.1, [wrote("The left one"), Event::Gone(None)]);
        let cut = json!({"response": "The", "unfinished": true});
        let problem = Event::Gone(Some("The answer was cut off".to_owned()));
        assert_eq!(hears(&mut claude, reply(cut)).1, [wrote("The"), problem]);
        let failed = json!({"type": "result", "is_error": true, "errors": ["No conversation"]});
        assert_eq!(
            hears(&mut claude, failed).1,
            [Event::Gone(Some("No conversation".to_owned()))]
        );
    }

    #[test]
    fn codex_answers_in_a_copy_that_is_not_kept_and_has_no_tools() {
        let mut codex = Codex {
            id: "t".to_owned(),
            folder: Some("/work/orchard".to_owned()),
            question: "Which hinge?".to_owned(),
            copy: None,
            problem: None,
        };
        let asked = hears(&mut codex, json!({"id": 1, "result": {}})).0;
        assert_eq!(asked[1]["method"], "config/read");
        assert_eq!(asked[1]["params"]["cwd"], "/work/orchard");
        let settings = json!({"id": 2, "result": {"config":
            {"model": "gpt-6.3-astra", "mcp_servers": {"notes": {"command": "notes"}}}}});
        let asked = hears(&mut codex, settings).0;
        let fork = &asked[0]["params"];
        assert_eq!(asked[0]["method"], "thread/fork");
        assert_eq!(
            fork["config"],
            json!({
                "features": {"apps": false, "plugins": false, "hooks": false},
                "mcp_servers": {"notes": {"enabled": false}},
            })
        );
        assert_eq!(
            (&fork["ephemeral"], &fork["sandbox"]),
            (&json!(true), &json!("read-only"))
        );
        assert_eq!(fork["approvalPolicy"], "never");
        let forked = json!({"id": 3, "result": {"thread": {"id": "copy"}}});
        let turn = &hears(&mut codex, forked).0[0];
        assert_eq!(turn["method"], "turn/start");
        assert_eq!(turn["params"]["threadId"], "copy");
        assert_eq!(turn["params"]["environments"], json!([]));
        assert!(text(&turn["params"]["input"][0]["text"]).ends_with("Which hinge?"));
        assert_eq!(
            hears(&mut codex, json!({"id": 4, "result": {}})).1,
            [Event::Ready]
        );
        let asks = json!({"id": 9, "method": "item/fileChange/requestApproval", "params": {}});
        assert!(hears(&mut codex, asks).0[0]["error"].is_object());
        let item = |phase: &str, text: &str| {
            json!({"method": "item/completed", "params":
                {"item": {"type": "agentMessage", "id": "m", "phase": phase, "text": text}}})
        };
        let on_the_way = Event::Wrote {
            at: "m".to_owned(),
            text: None,
            on_the_way: true,
        };
        let looked = hears(&mut codex, item("commentary", "Looking"));
        assert_eq!(looked.1, [on_the_way]);
        let answer = hears(&mut codex, item("final_answer", "The left one"));
        assert_eq!(answer.1, [wrote("The left one")]);
        let done = json!({"method": "turn/completed", "params": {"turn": {"status": "completed"}}});
        assert_eq!(hears(&mut codex, done).1, [Event::Gone(None)]);
        let failed = json!({"method": "turn/completed", "params":
            {"turn": {"status": "failed", "error": {"message": "No more today"}}}});
        assert_eq!(
            hears(&mut codex, failed).1,
            [Event::Gone(Some("No more today".to_owned()))]
        );
    }
}
