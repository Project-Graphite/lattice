use super::tools::{call, hear};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::{Rc, Weak};
use std::time::Instant;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2DevToolsProtocolEventReceiver;
use wry::{WebView, WebViewExtWindows};

const MOST_KEPT: usize = 1_000;
const MOST_TOLD: usize = 100;
const LONGEST: usize = 600;
const DOMAINS: [&str; 4] = [
    "Page.enable",
    "Network.enable",
    "Log.enable",
    "Runtime.enable",
];
type Take = fn(&mut Kept, &Value);

const EVENTS: [(&str, Take); 9] = [
    ("Page.frameNavigated", Kept::arrived),
    ("Runtime.consoleAPICalled", Kept::said),
    ("Runtime.exceptionThrown", Kept::threw),
    ("Log.entryAdded", Kept::logged),
    ("Network.requestWillBeSent", Kept::asked),
    ("Network.responseReceived", Kept::answered),
    ("Network.loadingFinished", Kept::finished),
    ("Network.loadingFailed", Kept::failed),
    ("Input.dragIntercepted", Kept::dragged),
];

struct Note {
    is_bad: bool,
    text: String,
}

struct Request {
    text: String,
    since: Instant,
    is_open: bool,
}

#[derive(Default)]
struct Kept {
    notes: VecDeque<Note>,
    requests: HashMap<String, Request>,
    latest: [f64; 3],
    drag: Option<Value>,
}

pub struct Watch {
    kept: Rc<RefCell<Kept>>,
    receivers: Vec<(ICoreWebView2DevToolsProtocolEventReceiver, i64)>,
}

fn words(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn shown(thing: &Value) -> String {
    match &thing["value"] {
        Value::String(text) => text.clone(),
        Value::Null => {
            let fields = thing["preview"]["properties"].as_array();
            let fields = fields.into_iter().flatten();
            let fields = fields
                .map(|field| format!("{}: {}", words(&field["name"]), words(&field["value"])))
                .collect::<Vec<_>>();
            match (fields.is_empty(), thing["description"].as_str()) {
                (false, _) => format!("{{{}}}", fields.join(", ")),
                (true, Some(description)) => description.to_owned(),
                (true, None) => words(&thing["type"]).to_owned(),
            }
        }
        value => value.to_string(),
    }
}

fn place(url: &Value, line: &Value) -> String {
    match (words(url), line.as_u64()) {
        ("", _) => String::new(),
        (url, Some(line)) => format!(" ({url}:{})", line + 1),
        (url, None) => format!(" ({url})"),
    }
}

impl Kept {
    fn note(&mut self, is_bad: bool, text: String) {
        let text = match text.char_indices().nth(LONGEST) {
            Some((end, _)) => format!("{}…", &text[..end]),
            None => text,
        };
        self.notes.push_back(Note { is_bad, text });
        if self.notes.len() > MOST_KEPT {
            self.notes.pop_front();
        }
    }

    fn is_known(&mut self, kind: usize, at: &Value) -> bool {
        let at = at.as_f64().unwrap_or(f64::MAX);
        let is_known = at <= self.latest[kind];
        self.latest[kind] = self.latest[kind].max(at);
        is_known
    }

    fn arrived(&mut self, event: &Value) {
        if event["frame"]["parentId"].is_null() {
            self.note(false, format!("Opened {}", words(&event["frame"]["url"])));
        }
    }

    fn said(&mut self, event: &Value) {
        if self.is_known(0, &event["timestamp"]) {
            return;
        }
        let kind = words(&event["type"]);
        let args = event["args"].as_array().into_iter().flatten().map(shown);
        let said = args.collect::<Vec<_>>().join(" ");
        let from = &event["stackTrace"]["callFrames"][0];
        let from = place(&from["url"], &from["lineNumber"]);
        let is_bad = ["error", "warning", "assert"].contains(&kind);
        self.note(is_bad, format!("console {kind}: {said}{from}"));
    }

    fn threw(&mut self, event: &Value) {
        if self.is_known(1, &event["timestamp"]) {
            return;
        }
        let details = &event["exceptionDetails"];
        let said = match details["exception"]["description"].as_str() {
            Some(description) => description,
            None => words(&details["text"]),
        };
        let from = place(&details["url"], &details["lineNumber"]);
        self.note(true, format!("uncaught {said}{from}"));
    }

    fn logged(&mut self, event: &Value) {
        let entry = &event["entry"];
        if self.is_known(2, &entry["timestamp"]) {
            return;
        }
        let url = words(&entry["url"]);
        let is_of_network = entry["source"] == "network";
        if is_of_network && self.notes.iter().any(|note| note.text.contains(url)) {
            return;
        }
        let level = words(&entry["level"]);
        let from = place(&entry["url"], &entry["lineNumber"]);
        self.note(
            ["error", "warning"].contains(&level),
            format!("{level}: {}{from}", words(&entry["text"])),
        );
    }

    fn asked(&mut self, event: &Value) {
        let request = &event["request"];
        let kind = words(&event["type"]);
        let url = words(&request["url"]);
        if self.requests.len() >= MOST_KEPT {
            self.requests.retain(|_, request| request.is_open);
        }
        self.requests.insert(
            words(&event["requestId"]).to_owned(),
            Request {
                text: format!("{} {url}", words(&request["method"])),
                since: Instant::now(),
                is_open: !["WebSocket", "EventSource"].contains(&kind),
            },
        );
    }

    fn answered(&mut self, event: &Value) {
        let Some(request) = self.requests.get(words(&event["requestId"])) else {
            return;
        };
        let status = event["response"]["status"].as_u64().unwrap_or_default();
        self.note(status >= 400, format!("{status} {}", request.text));
    }

    fn finished(&mut self, event: &Value) {
        self.requests.remove(words(&event["requestId"]));
    }

    fn failed(&mut self, event: &Value) {
        let Some(request) = self.requests.remove(words(&event["requestId"])) else {
            return;
        };
        let is_bad = event["canceled"] != true;
        let why = words(&event["errorText"]);
        self.note(is_bad, format!("failed {}: {why}", request.text));
    }

    fn dragged(&mut self, event: &Value) {
        self.drag = Some(event["data"].clone());
    }

    fn told(&self, all: bool) -> String {
        let fits = |note: &&Note| all || note.is_bad || note.text.starts_with("Opened ");
        let notes = self.notes.iter().filter(fits).collect::<Vec<_>>();
        let left = notes.len().saturating_sub(MOST_TOLD);
        let is_fine = !all && !notes.iter().any(|note| note.is_bad);
        let left_out = (left > 0).then(|| format!("{left} older ones are not listed"));
        let fine = is_fine.then(|| "No errors, warnings or failed requests".to_owned());
        let notes = notes[left..].iter().map(|note| note.text.clone());
        let lines = left_out.into_iter().chain(notes).chain(fine);
        lines.collect::<Vec<_>>().join("\n")
    }
}

impl Watch {
    pub fn start(view: &WebView) -> Result<Self, String> {
        let kept = Rc::<RefCell<Kept>>::default();
        let mut receivers = Vec::new();
        for (event, take) in EVENTS {
            let kept: Weak<RefCell<Kept>> = Rc::downgrade(&kept);
            let receiver = hear(&view.webview(), event, move |session, params| {
                if session.is_empty()
                    && let Some(kept) = kept.upgrade()
                    && let Ok(params) = serde_json::from_str(&params)
                {
                    take(&mut kept.borrow_mut(), &params);
                }
            });
            receivers.push(receiver.map_err(|error| error.message())?);
        }
        let watch = Self { kept, receivers };
        watch.go_on(view);
        Ok(watch)
    }

    pub fn go_on(&self, view: &WebView) {
        for method in DOMAINS {
            if let Err(error) = call(&view.webview(), "", method, "{}", |_| ()) {
                eprintln!("{method} was not asked: {error}");
            }
        }
    }

    pub fn is_busy(&self, since: Instant) -> bool {
        let kept = self.kept.borrow();
        let mut requests = kept.requests.values();
        requests.any(|request| request.is_open && request.since >= since)
    }

    pub fn dragged(&self) -> Option<Value> {
        self.kept.borrow_mut().drag.take()
    }

    pub fn told(&self, all: bool) -> String {
        self.kept.borrow().told(all)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        for (receiver, token) in self.receivers.drain(..) {
            let _ = unsafe { receiver.remove_DevToolsProtocolEventReceived(token) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_went_wrong_is_told_once_and_the_rest_only_when_asked() {
        let mut kept = Kept::default();
        kept.arrived(&json!({"frame": {"url": "http://localhost/"}}));
        kept.arrived(&json!({"frame": {"url": "http://ads.test/", "parentId": "1"}}));
        assert!(
            kept.told(false)
                .ends_with("\nNo errors, warnings or failed requests")
        );
        let squeak = json!({"type": "error", "timestamp": 5., "args": [
            {"type": "string", "value": "Squeak"},
            {"type": "object", "description": "Object",
                "preview": {"properties": [{"name": "oil", "value": "none"}]}}],
            "stackTrace": {"callFrames": [{"url": "gate.js", "lineNumber": 3}]}});
        kept.said(&squeak);
        kept.said(&squeak);
        kept.said(
            &json!({"type": "log", "timestamp": 6., "args": [{"type": "number", "value": 7}]}),
        );
        let request = |id: &str, kind: &str| {
            json!({"requestId": id, "type": kind,
                "request": {"method": "GET", "url": format!("http://localhost/{id}")}})
        };
        let before = Instant::now();
        for (id, kind) in [
            ("pears", "Fetch"),
            ("plums", "Fetch"),
            ("live", "EventSource"),
        ] {
            kept.asked(&request(id, kind));
        }
        let is_busy = |kept: &Kept| {
            let mut open = kept.requests.values();
            open.any(|request| request.is_open && request.since >= before)
        };
        kept.answered(&json!({"requestId": "pears", "response": {"status": 404}}));
        kept.finished(&json!({"requestId": "pears"}));
        assert!(is_busy(&kept));
        kept.failed(
            &json!({"requestId": "plums", "errorText": "net::ERR_ABORTED", "canceled": true}),
        );
        assert!(!is_busy(&kept));
        kept.logged(
            &json!({"entry": {"source": "network", "level": "error", "timestamp": 7.,
            "text": "Failed to load", "url": "http://localhost/pears"}}),
        );
        assert_eq!(
            kept.told(false),
            "Opened http://localhost/\nconsole error: Squeak {oil: none} (gate.js:4)\n404 GET http://localhost/pears"
        );
        let all = kept.told(true);
        assert!(all.contains("console log: 7") && all.contains("net::ERR_ABORTED"));
    }
}
