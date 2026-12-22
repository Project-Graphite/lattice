use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::time::Duration;

pub const CREDENTIAL: &str = "Lattice/Strata";
pub const TOKEN_PREFIX: &str = "strata_pat_";

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: String,
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub pinned_at: Option<String>,
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub title: String,
    pub due_date: Option<String>,
    pub completed_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    SignedOut,
    Failed(String),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SignedOut => write!(f, "Strata did not accept the access token"),
            Self::Failed(text) => write!(f, "{text}"),
        }
    }
}

type Answer<T> = Result<T, Problem>;

#[derive(Clone)]
pub struct Client {
    agent: ureq::Agent,
    base: String,
    token: String,
}

impl Client {
    pub fn new(url: &str, token: &str) -> Self {
        Self {
            agent: ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(15)))
                .http_status_as_error(false)
                .build()
                .into(),
            base: format!("{}/api/v1", url.trim_end_matches('/')),
            token: token.to_owned(),
        }
    }

    fn call(&self, method: &str, path: &str, body: Option<Value>) -> Answer<Value> {
        let failed =
            |error: ureq::Error| Problem::Failed(format!("Strata is out of reach: {error}"));
        let request = ureq::http::Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.base))
            .header("Authorization", format!("Bearer {}", self.token));
        let mut response = match body {
            Some(body) => self.agent.run(
                request
                    .header("Content-Type", "application/json")
                    .body(body.to_string())
                    .map_err(|error| Problem::Failed(error.to_string()))?,
            ),
            None => self.agent.run(
                request
                    .body(())
                    .map_err(|error| Problem::Failed(error.to_string()))?,
            ),
        }
        .map_err(failed)?;
        let status = response.status().as_u16();
        let text = response.body_mut().read_to_string().map_err(failed)?;
        let body = serde_json::from_str::<Value>(&text).unwrap_or_default();
        match status {
            200..300 => Ok(body),
            401 => Err(Problem::SignedOut),
            _ => Err(Problem::Failed(match &body["message"] {
                Value::String(message) => message.clone(),
                Value::Array(messages) => messages
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", "),
                _ => format!("Strata answered with error {status}"),
            })),
        }
    }

    fn read<T: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Answer<T> {
        serde_json::from_value(self.call(method, path, body)?)
            .map_err(|error| Problem::Failed(format!("Strata sent something unexpected: {error}")))
    }

    pub fn notes(&self) -> Answer<Vec<Note>> {
        let mut notes: Vec<Note> = self.read("GET", "/me/notes?kind=quick", None)?;
        notes.sort_by(|a, b| {
            (b.pinned_at.is_some(), &b.updated_at).cmp(&(a.pinned_at.is_some(), &a.updated_at))
        });
        Ok(notes)
    }

    pub fn note(&self, id: &str) -> Answer<Note> {
        self.read("GET", &format!("/notes/{id}"), None)
    }

    pub fn text(&self, id: &str) -> Answer<String> {
        let content = self.call("GET", &format!("/notes/{id}/content"), None)?;
        Ok(content["text"].as_str().unwrap_or_default().to_owned())
    }

    pub fn create_note(&self, text: &str) -> Answer<Note> {
        self.read(
            "POST",
            "/me/notes",
            Some(json!({"title": title_of(text), "text": text, "quick": true})),
        )
    }

    pub fn save_note(&self, note: &Note, text: &str) -> Answer<Note> {
        let current = self.note(&note.id)?;
        if current.updated_at != note.updated_at {
            return Err(Problem::Failed(
                "This note changed in Strata while you were editing it. Reload it before saving."
                    .to_owned(),
            ));
        }
        self.call(
            "PUT",
            &format!("/notes/{}/content", note.id),
            Some(json!({ "text": text })),
        )?;
        let title = title_of(text);
        if title != current.title {
            self.call(
                "PATCH",
                &format!("/notes/{}", note.id),
                Some(json!({"title": title, "expectedTitle": current.title})),
            )?;
        }
        self.note(&note.id)
    }

    pub fn trash(&self, id: &str) -> Answer<()> {
        self.call("POST", &format!("/items/{id}/trash"), None)
            .map(drop)
    }

    pub fn tasks(&self) -> Answer<Vec<Task>> {
        let mut answer = self.call("GET", "/me/tasks", None)?;
        let mut tasks: Vec<Task> =
            serde_json::from_value(answer["results"].take()).map_err(|error| {
                Problem::Failed(format!("Strata sent something unexpected: {error}"))
            })?;
        tasks.retain(|task| task.completed_at.is_none());
        tasks.sort_by(|a, b| {
            (a.due_date.is_none(), &a.due_date).cmp(&(b.due_date.is_none(), &b.due_date))
        });
        Ok(tasks)
    }

    pub fn create_task(&self, title: &str) -> Answer<Task> {
        self.read("POST", "/me/tasks", Some(json!({ "title": title })))
    }

    pub fn complete_task(&self, id: &str) -> Answer<()> {
        self.call("POST", &format!("/tasks/{id}/complete"), None)
            .map(drop)
    }
}

fn title_of(text: &str) -> String {
    text.lines()
        .map(|line| line.trim_start_matches('#').trim())
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .chars()
        .take(200)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::thread;

    fn serve(
        answers: Vec<(&'static str, u16, Value)>,
    ) -> (Client, thread::JoinHandle<Vec<String>>) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = Client::new(
            &format!("http://{}", server.local_addr().unwrap()),
            "strata_pat_test",
        );
        let handle = thread::spawn(move || {
            let mut bodies = Vec::new();
            for (expected, status, answer) in answers {
                let (stream, _) = server.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert!(line.starts_with(expected), "{line} is not {expected}");
                let (mut length, mut signed) = (0, false);
                loop {
                    line.clear();
                    reader.read_line(&mut line).unwrap();
                    let header = line.trim().to_lowercase();
                    if header.is_empty() {
                        break;
                    }
                    signed |= header == "authorization: bearer strata_pat_test";
                    if let Some(value) = header.strip_prefix("content-length: ") {
                        length = value.parse().unwrap();
                    }
                }
                assert!(signed);
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                bodies.push(String::from_utf8(body).unwrap());
                let answer = answer.to_string();
                write!(
                    reader.into_inner(),
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                )
                .unwrap();
            }
            bodies
        });
        (client, handle)
    }

    fn note(updated_at: &str, title: &str) -> Value {
        json!({"id": "n1", "slug": "n", "title": title, "updatedAt": updated_at})
    }

    #[test]
    fn a_note_is_saved_and_renamed_after_its_first_line() {
        let (client, server) = serve(vec![
            ("GET /api/v1/notes/n1 ", 200, note("1", "Old")),
            ("PUT /api/v1/notes/n1/content ", 200, json!({"text": ""})),
            ("PATCH /api/v1/notes/n1 ", 200, note("2", "New")),
            ("GET /api/v1/notes/n1 ", 200, note("2", "New")),
        ]);
        let known = serde_json::from_value(note("1", "Old")).unwrap();
        let saved = client.save_note(&known, "# New\nbody").unwrap();
        assert_eq!(saved.updated_at, "2");
        let bodies = server.join().unwrap();
        assert_eq!(bodies[1], r##"{"text":"# New\nbody"}"##);
        assert_eq!(bodies[2], r#"{"title":"New","expectedTitle":"Old"}"#);
    }

    #[test]
    fn a_note_changed_elsewhere_is_not_overwritten() {
        let (client, server) = serve(vec![("GET /api/v1/notes/n1 ", 200, note("9", "Old"))]);
        let known = serde_json::from_value(note("1", "Old")).unwrap();
        assert!(client.save_note(&known, "mine").is_err());
        assert_eq!(server.join().unwrap().len(), 1);
    }

    #[test]
    fn a_refused_token_is_told_apart_from_other_problems() {
        let (client, server) = serve(vec![
            ("GET /api/v1/me/notes?kind=quick ", 401, json!({})),
            (
                "GET /api/v1/me/notes?kind=quick ",
                400,
                json!({"message": ["bad", "worse"]}),
            ),
        ]);
        assert_eq!(client.notes(), Err(Problem::SignedOut));
        assert_eq!(
            client.notes(),
            Err(Problem::Failed("bad, worse".to_owned()))
        );
        server.join().unwrap();
    }
}
