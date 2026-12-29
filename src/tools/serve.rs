use super::TOOLS;
use crate::direct::bridge::Caller;
use serde_json::{Map, Value, json};
use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

pub const ARG: &str = "--tools";
const SPOKEN: &str = "2025-06-18";
const RECALLS_WITHIN: Duration = Duration::from_secs(2);
const SHORTEST_PAUSE: Duration = Duration::from_secs(1);
const LONGEST_PAUSE: Duration = Duration::from_secs(4);
const ABOUT: &str = "Lattice is the program the person works in. These tools reach what is open beside this conversation there: its web pages, terminals, files and a board you draw for them. Use the board on your own when work has several parts to follow.";

fn message(what: &str, input: Value) -> Value {
    static ASKED: AtomicU64 = AtomicU64::new(0);
    let mut said = match what {
        "board" => input.as_object().cloned().unwrap_or_default(),
        _ => Map::from_iter([
            ("commands".to_owned(), input["commands"].clone()),
            ("file".to_owned(), input["file"].clone()),
            ("asked".to_owned(), input),
        ]),
    };
    let at = format!("t{}", ASKED.fetch_add(1, Ordering::Relaxed));
    said.extend([
        ("role".to_owned(), "see".into()),
        ("what".to_owned(), what.into()),
        ("at".to_owned(), at.into()),
    ]);
    said.into()
}

fn result(answer: io::Result<Value>) -> Value {
    let told = answer.unwrap_or_default();
    let Some(seen) = told["seen"].as_str() else {
        let text = "Lattice did not answer";
        return json!({"content": [{"type": "text", "text": text}], "isError": true});
    };
    let picture = told["picture"]
        .as_str()
        .map(|data| json!({"type": "image", "data": data, "mimeType": "image/jpeg"}));
    let content = [json!({"type": "text", "text": seen})]
        .into_iter()
        .chain(picture)
        .collect::<Vec<_>>();
    json!({"content": content, "isError": false})
}

fn recalled(caller: &Arc<Caller>) -> Option<String> {
    let (tells, told) = channel();
    let caller = caller.clone();
    thread::spawn(move || tells.send(caller.say(&message("board", json!({"action": "recall"})))));
    let told = told.recv_timeout(RECALLS_WITHIN).ok()?.ok()?;
    let told = told["seen"].as_str().filter(|told| !told.is_empty())?;
    Some(told.to_owned())
}

fn answer(caller: &Arc<Caller>, method: &str, params: &Value) -> Result<Value, (i64, String)> {
    match method {
        "initialize" => {
            let about = [ABOUT.to_owned()].into_iter().chain(recalled(caller));
            Ok(json!({
                "protocolVersion": params["protocolVersion"].as_str().unwrap_or(SPOKEN),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": super::SERVER, "version": env!("CARGO_PKG_VERSION")},
                "instructions": about.collect::<Vec<_>>().join("\n\n"),
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => {
            Ok(json!({"tools": TOOLS.iter().map(super::Tool::listed).collect::<Vec<_>>()}))
        }
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or_default();
            if !TOOLS.iter().any(|tool| tool.name == name) {
                return Err((-32602, format!("There is no tool {name}")));
            }
            Ok(result(
                caller.say(&message(name, params["arguments"].clone())),
            ))
        }
        _ => Err((-32601, "Unknown request".to_owned())),
    }
}

fn stay(caller: &Caller) {
    let mut pause = SHORTEST_PAUSE;
    loop {
        match caller.say(&json!({"role": "hear", "front": false})) {
            Ok(_) => pause = SHORTEST_PAUSE,
            Err(_) => {
                thread::sleep(pause);
                pause = (pause * 2).min(LONGEST_PAUSE);
            }
        }
    }
}

pub fn serve(address: &str) -> io::Result<()> {
    let caller = Arc::new(Caller::new(address)?);
    let stays = caller.clone();
    thread::spawn(move || stay(&stays));
    for line in io::stdin().lines() {
        let Ok(asked) = serde_json::from_str::<Value>(&line?) else {
            continue;
        };
        let (id, Some(method)) = (asked["id"].clone(), asked["method"].as_str()) else {
            continue;
        };
        if id.is_null() {
            continue;
        }
        let (caller, method, params) = (caller.clone(), method.to_owned(), asked["params"].clone());
        thread::spawn(move || {
            let mut said = json!({"jsonrpc": "2.0", "id": id});
            match answer(&caller, &method, &params) {
                Ok(result) => said["result"] = result,
                Err((code, message)) => said["error"] = json!({"code": code, "message": message}),
            }
            writeln!(io::stdout(), "{said}")
        });
    }
    let _ = caller.say(&json!({"role": "leave"}));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::{Command, Event, Surrounding, bridge};

    #[test]
    fn a_call_reaches_lattice_and_its_answer_comes_back() {
        let data = std::env::temp_dir().join(format!("lattice-tools-{}", std::process::id()));
        let (address, connection) = bridge::open(&data, false).unwrap();
        let caller = Arc::new(Caller::new(&address).unwrap());
        let ask = |name: &str, input: Value| {
            let (caller, params) = (caller.clone(), json!({"name": name, "arguments": input}));
            thread::spawn(move || answer(&caller, "tools/call", &params).unwrap())
        };
        let hear = || gpui_kit::block_on(connection.told.receive()).pop_front();
        let looks = ask("terminals", json!({"commands": 2}));
        let Some(Event::Sees { key, surrounding }) = hear() else {
            panic!("it did not look");
        };
        assert_eq!(surrounding, Surrounding::Terminals(2));
        connection.tell(Command::Seen {
            key,
            seen: "$ npm test".to_owned(),
            picture: Some("cGx1bQ==".to_owned()),
        });
        let told = looks.join().unwrap();
        assert_eq!(told["content"][0]["text"], "$ npm test");
        assert_eq!(told["content"][1]["mimeType"], "image/jpeg");
        let draws = ask("board", json!({"action": "show", "title": "Harvest"}));
        let Some(Event::Draws { key, said }) = hear() else {
            panic!("it did not draw");
        };
        assert_eq!(said["title"], "Harvest");
        connection.tell(Command::Seen {
            key,
            seen: "Up to date".to_owned(),
            picture: None,
        });
        let told = draws.join().unwrap();
        assert_eq!(told["content"].as_array().unwrap().len(), 1);
        let another = Arc::new(Caller::new(&address).unwrap());
        let refused = answer(&another, "tools/call", &json!({"name": "open_tabs"})).unwrap();
        assert_eq!(refused["isError"], true);
        assert!(answer(&caller, "tools/call", &json!({"name": "dig"})).is_err());
        assert!(answer(&caller, "resources/list", &Value::Null).is_err());
        connection.tell(Command::End);
        std::fs::remove_dir_all(data).unwrap();
    }
}
