use crate::alerts::{FINISHED, Raised, is_current};
use crate::live::Live;
use crate::strata::keeps_token_private;
use beacon_core::{idle_for, now_ms, screen_locked, write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

const FILE: &str = "away.json";
const GATHER: Duration = Duration::from_secs(5);
const REST: Duration = Duration::from_secs(30);
const DETAIL_CHARS: usize = 160;
pub const IDLE_MINUTES: [(&str, u64); 6] = [
    ("1 min", 1),
    ("2 min", 2),
    ("5 min", 5),
    ("10 min", 10),
    ("15 min", 15),
    ("30 min", 30),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Service {
    #[default]
    Ntfy,
    Webhook,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    pub service: Service,
    pub url: String,
    pub token: String,
    pub idle_minutes: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            service: Service::Ntfy,
            url: String::new(),
            token: String::new(),
            idle_minutes: 5,
        }
    }
}

impl Settings {
    pub fn load(beacon: &Path) -> io::Result<Self> {
        crate::settings::load(&beacon.join(FILE))
    }

    pub fn save(&self, beacon: &Path) -> io::Result<()> {
        std::fs::create_dir_all(beacon)?;
        write_atomic(&beacon.join(FILE), &serde_json::to_vec_pretty(self)?)
    }

    pub fn problem(&self) -> Option<&'static str> {
        let reachable = self
            .url
            .strip_prefix("https://")
            .or_else(|| self.url.strip_prefix("http://"))
            .is_some_and(|rest| !rest.is_empty() && !rest.contains(char::is_whitespace));
        if !reachable {
            Some("Enter an address that starts with https://")
        } else if self.service == Service::Ntfy && self.topic().is_none() {
            Some("Enter the full topic URL, such as https://ntfy.sh/my-topic")
        } else if !self.token.is_empty() && !keeps_token_private(&self.url) {
            Some("Use an https:// address with an access token")
        } else {
            None
        }
    }

    pub fn point_at(&mut self, url: String) {
        if !self.url.is_empty() && url.split('/').take(3).ne(self.url.split('/').take(3)) {
            self.token.clear();
        }
        self.url = url;
    }

    fn topic(&self) -> Option<(&str, &str)> {
        let (server, topic) = self.url.trim_end_matches('/').rsplit_once('/')?;
        let (_, host) = server.split_once("://")?;
        (!host.is_empty() && !topic.is_empty() && !topic.contains(['?', '#']))
            .then_some((server, topic))
    }

    fn message(&self, raised: &[Raised]) -> Option<(String, Value)> {
        let (title, text) = match raised {
            [] => (
                "Lattice test".to_owned(),
                "Away alerts are working.".to_owned(),
            ),
            [single] => (
                format!("{} {}", single.title, single.needs),
                cut(&single.detail),
            ),
            several => (
                format!("{} sessions need you", several.len()),
                several
                    .iter()
                    .map(|raised| format!("{} {}", raised.title, raised.needs))
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
        };
        Some(match self.service {
            Service::Ntfy => {
                let (server, topic) = self.topic()?;
                (
                    server.to_owned(),
                    json!({
                        "topic": topic,
                        "title": title,
                        "message": text,
                        "priority": 4,
                        "tags": ["bell"],
                    }),
                )
            }
            Service::Webhook => (
                self.url.clone(),
                json!({
                    "event": "needs_you",
                    "title": title,
                    "message": text,
                    "sent_at_ms": now_ms(),
                    "sessions": raised.iter().map(|raised| json!({
                        "session_id": raised.key,
                        "project": raised.project,
                        "title": raised.title,
                        "needs": raised.needs,
                        "detail": cut(&raised.detail),
                    })).collect::<Vec<_>>(),
                }),
            ),
        })
    }

    pub fn send(&self, raised: &[Raised]) -> Result<(), String> {
        let (url, body) = self.message(raised).ok_or("Add a topic to the address")?;
        let mut request = ureq::post(url)
            .config()
            .timeout_global(Some(Duration::from_secs(20)))
            .build();
        if !self.token.is_empty() {
            request = request.header("Authorization", format!("Bearer {}", self.token));
        }
        request
            .send_json(body)
            .map(drop)
            .map_err(|error| match error {
                ureq::Error::StatusCode(code) => {
                    format!("The alert service rejected the request: {code}")
                }
                _ => "Couldn't send the alert. Check the address and connection".to_owned(),
            })
    }
}

fn cut(text: &str) -> String {
    text.chars().take(DETAIL_CHARS).collect()
}

#[derive(Default)]
pub struct Gate {
    waiting: Vec<Raised>,
    ready_since: Option<Instant>,
    sent: Option<Instant>,
}

pub fn is_away(after: Duration) -> bool {
    screen_locked() || idle_for() >= after
}

impl Gate {
    pub fn add(&mut self, raised: &[Raised]) {
        for raised in raised.iter().filter(|raised| raised.needs != FINISHED) {
            self.waiting.retain(|waiting| waiting.key != raised.key);
            self.waiting.push(raised.clone());
        }
    }

    pub fn is_waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    pub fn due(&mut self, settings: &Settings, live: &Live) -> Option<Vec<Raised>> {
        let away = is_away(Duration::from_secs(settings.idle_minutes * 60));
        self.due_at(away, live, Instant::now())
    }

    fn due_at(&mut self, away: bool, live: &Live, now: Instant) -> Option<Vec<Raised>> {
        self.waiting.retain(|raised| is_current(raised, live));
        if !away || self.waiting.is_empty() {
            self.ready_since = None;
            return None;
        }
        let since = *self.ready_since.get_or_insert(now);
        let rested = self.sent.is_none_or(|sent| now - sent >= REST);
        if now - since < GATHER || !rested {
            return None;
        }
        self.ready_since = None;
        self.sent = Some(now);
        Some(std::mem::take(&mut self.waiting))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::tests::{live, session};

    fn raised(key: &str, needs: &'static str) -> Raised {
        Raised {
            key: key.to_owned(),
            session: key.to_owned(),
            title: format!("Work on {key}"),
            project: Some(key.to_owned()),
            needs,
            detail: "é".repeat(500),
            allowable: None,
        }
    }

    #[test]
    fn away_alerts_wait_for_company_and_leave_out_what_was_answered() {
        let mut gate = Gate::default();
        gate.add(&[
            raised("a", "needs permission"),
            raised("b", "has a question"),
            raised("c", FINISHED),
        ]);
        let start = Instant::now();
        let now = live(vec![
            session("a", Some("needs permission")),
            session("b", None),
        ]);
        assert_eq!(gate.due_at(false, &now, start), None);
        assert_eq!(gate.due_at(true, &now, start), None);
        let due = gate.due_at(true, &now, start + GATHER).unwrap();
        assert_eq!(
            due.iter().map(|raised| &raised.key).collect::<Vec<_>>(),
            ["a"]
        );
        assert!(!gate.is_waiting());

        gate.add(&[raised("a", "needs permission")]);
        let soon = start + GATHER + Duration::from_secs(1);
        assert_eq!(gate.due_at(true, &now, soon), None);
        assert_eq!(gate.due_at(true, &now, soon + GATHER), None);
        assert!(gate.due_at(true, &now, start + GATHER + REST).is_some());
    }

    #[test]
    fn a_token_stays_with_its_own_server_and_off_plain_http() {
        let mut away = Settings {
            token: "pear".to_owned(),
            ..Settings::default()
        };
        for url in ["https://gate.test/plum", "https://gate.test/apple"] {
            away.point_at(url.to_owned());
            assert_eq!(away.token, "pear", "{url}");
        }
        for url in ["https://gate.test.b/plum", "http://gate.test/plum", ""] {
            let mut moved = away.clone();
            moved.point_at(url.to_owned());
            assert_eq!(moved.token, "", "{url}");
        }
        assert_eq!(away.problem(), None);
        away.url = "http://gate.test/plum".to_owned();
        assert!(away.problem().is_some());
        away.token.clear();
        assert_eq!(away.problem(), None);
    }

    #[test]
    fn an_address_must_be_whole_and_ntfy_gets_its_topic() {
        let at = |service, url: &str| Settings {
            service,
            url: url.to_owned(),
            ..Settings::default()
        };
        assert!(at(Service::Ntfy, "ntfy.sh/topic").problem().is_some());
        assert!(at(Service::Ntfy, "https://ntfy.sh").problem().is_some());
        assert!(at(Service::Webhook, "https://a b").problem().is_some());
        assert_eq!(at(Service::Webhook, "https://a.b/c").problem(), None);
        let ntfy = at(Service::Ntfy, "https://ntfy.sh/topic/");
        assert_eq!(ntfy.problem(), None);
        let (server, body) = ntfy.message(&[raised("a", "needs permission")]).unwrap();
        assert_eq!(server, "https://ntfy.sh");
        assert_eq!(body["topic"], "topic");
        assert_eq!(body["title"], "Work on a needs permission");
        assert_eq!(
            body["message"].as_str().unwrap().chars().count(),
            DETAIL_CHARS
        );
    }
}
