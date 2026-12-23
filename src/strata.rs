use crate::browsers::encoded;
use crate::credentials;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::time::Duration;
use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime};

const DAY: u64 = 24 * 60 * 60 * 10_000_000;

pub const CREDENTIAL: &str = "Lattice/Strata";
const UNBOUND: &str = "Lattice";
pub const TOKEN_PREFIX: &str = "strata_pat_";

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: String,
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub quick: bool,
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

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Space {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub archived: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub id: String,
    #[serde(default)]
    pub slug: Option<String>,
    pub title: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub quick: bool,
    #[serde(default)]
    pub has_children: bool,
    #[serde(default)]
    pub space_name: Option<String>,
}

impl Page {
    pub fn address(&self) -> String {
        let slug = self.slug.as_deref().unwrap_or(&self.id);
        match self.kind.as_str() {
            "task" => format!("/tasks?task={}", self.id),
            "board" => format!("/boards/{slug}"),
            _ => format!("/pages/{slug}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Branch {
    pub space: Option<String>,
    pub parent: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum Leaf<'a> {
    Space(&'a str),
    Page(&'a Page),
}

pub fn tree<'a>(
    spaces: &'a [Space],
    open: &BTreeSet<Branch>,
    loaded: &'a BTreeMap<Branch, Vec<Page>>,
) -> Vec<(usize, Branch, Leaf<'a>)> {
    fn under<'a>(
        branch: &Branch,
        depth: usize,
        open: &BTreeSet<Branch>,
        loaded: &'a BTreeMap<Branch, Vec<Page>>,
        rows: &mut Vec<(usize, Branch, Leaf<'a>)>,
    ) {
        for page in loaded.get(branch).into_iter().flatten() {
            let inside = Branch {
                space: branch.space.clone(),
                parent: Some(page.id.clone()),
            };
            rows.push((depth, inside.clone(), Leaf::Page(page)));
            if open.contains(&inside) {
                under(&inside, depth + 1, open, loaded, rows);
            }
        }
    }
    let mut rows = Vec::new();
    let roots = [(None, "My pages")].into_iter().chain(
        spaces
            .iter()
            .map(|space| (Some(space.id.clone()), space.name.as_str())),
    );
    for (space, name) in roots {
        let root = Branch {
            space,
            parent: None,
        };
        rows.push((0, root.clone(), Leaf::Space(name)));
        if open.contains(&root) {
            under(&root, 1, open, loaded, &mut rows);
        }
    }
    rows
}

pub type Pins = BTreeMap<String, Vec<Page>>;
pub type Written = BTreeMap<String, String>;

pub fn toggle_pin(pins: &mut Pins, key: &str, page: &Page) {
    let kept = pins.entry(key.to_owned()).or_default();
    let before = kept.len();
    kept.retain(|known| known.id != page.id);
    if kept.len() == before {
        kept.push(page.clone());
    }
    pins.retain(|_, kept| !kept.is_empty());
}

pub fn date_in(days: u64) -> String {
    let mut now = SYSTEMTIME::default();
    let mut file = FILETIME::default();
    unsafe {
        GetLocalTime(&mut now);
        SystemTimeToFileTime(&now, &mut file);
    }
    let later = (u64::from(file.dwHighDateTime) << 32 | u64::from(file.dwLowDateTime)) + days * DAY;
    let file = FILETIME {
        dwLowDateTime: later as u32,
        dwHighDateTime: (later >> 32) as u32,
    };
    unsafe { FileTimeToSystemTime(&file, &mut now) };
    format!("{:04}-{:02}-{:02}", now.wYear, now.wMonth, now.wDay)
}

pub fn split_due(text: &str, date_in: impl Fn(u64) -> String) -> (String, Option<String>) {
    let text = text.trim();
    let Some((title, last)) = text.rsplit_once(char::is_whitespace) else {
        return (text.to_owned(), None);
    };
    let is_date = last.len() == 10
        && last.bytes().enumerate().all(|(at, byte)| {
            if at == 4 || at == 7 {
                byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        });
    let due = match last.to_ascii_lowercase().as_str() {
        "today" => Some(date_in(0)),
        "tomorrow" => Some(date_in(1)),
        _ => is_date.then(|| last.to_owned()),
    };
    match due {
        Some(due) => (title.trim_end().to_owned(), Some(due)),
        None => (text.to_owned(), None),
    }
}

pub fn keeps_token_private(url: &str) -> bool {
    url.parse::<ureq::http::Uri>()
        .is_ok_and(|uri| match uri.scheme_str() {
            Some("https") => true,
            Some("http") => matches!(uri.host(), Some("localhost" | "127.0.0.1" | "[::1]")),
            _ => false,
        })
}

pub fn saved_token(target: &str, url: &str) -> io::Result<Option<String>> {
    if !keeps_token_private(url) {
        return Ok(None);
    }
    let Some((address, token)) = credentials::read(target)? else {
        return Ok(None);
    };
    if address == UNBOUND {
        credentials::write(target, url, &token)?;
        return Ok(Some(token));
    }
    Ok(address.eq_ignore_ascii_case(url).then_some(token))
}

pub fn path_in<'a>(url: &'a str, base: &str) -> Option<&'a str> {
    let rest = url.strip_prefix(base.trim_end_matches('/'))?;
    match rest.chars().next() {
        None => Some("/"),
        Some('/') => Some(rest),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    SignedOut,
    Changed,
    Failed(String),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SignedOut => write!(f, "Strata did not accept the access token"),
            Self::Changed => write!(f, "This changed in Strata while you were editing it"),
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

fn base(url: &str) -> String {
    format!("{}/api/v1", url.trim_end_matches('/'))
}

impl Client {
    pub fn new(url: &str, token: &str) -> Self {
        Self {
            agent: ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(15)))
                .http_status_as_error(false)
                .build()
                .into(),
            base: base(url),
            token: token.to_owned(),
        }
    }

    pub fn is_for(&self, url: &str) -> bool {
        self.base == base(url)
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
        Self::parse(self.call(method, path, body)?)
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

    fn write_content(&self, note: &Note, text: &str) -> Answer<Note> {
        let current = self.note(&note.id)?;
        if current.updated_at != note.updated_at {
            return Err(Problem::Changed);
        }
        self.call(
            "PUT",
            &format!("/notes/{}/content", note.id),
            Some(json!({ "text": text })),
        )?;
        Ok(current)
    }

    pub fn save_page(&self, note: &Note, text: &str) -> Answer<Note> {
        self.write_content(note, text)?;
        self.note(&note.id)
    }

    pub fn save_note(&self, note: &Note, before: &str, text: &str) -> Answer<Note> {
        let current = self.write_content(note, text)?;
        let title = title_of(text);
        if title != current.title && current.title == title_of(before) {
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

    pub fn spaces(&self) -> Answer<Vec<Space>> {
        let mut spaces: Vec<Space> = self.read("GET", "/spaces", None)?;
        spaces.retain(|space| !space.archived);
        Ok(spaces)
    }

    pub fn pages(&self, branch: &Branch) -> Answer<Vec<Page>> {
        let home = match &branch.space {
            Some(space) => format!("/spaces/{space}"),
            None => "/me".to_owned(),
        };
        let parent = branch
            .parent
            .as_ref()
            .map(|parent| format!("parentId={parent}"));
        let mut found: Vec<Page> = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let query = parent
                .clone()
                .into_iter()
                .chain(cursor.map(|cursor| format!("cursor={cursor}")))
                .collect::<Vec<_>>()
                .join("&");
            let mut answer = self.call("GET", &format!("{home}/page-children?{query}"), None)?;
            found.append(&mut Self::parse(answer["pages"].take())?);
            cursor = answer["nextCursor"].as_str().map(str::to_owned);
            if cursor.is_none() {
                return Ok(found);
            }
        }
    }

    pub fn search(&self, text: &str) -> Answer<Vec<Page>> {
        let mut answer = self.call("GET", &format!("/search?q={}", encoded(text)), None)?;
        let mut found: Vec<Page> = Self::parse(answer["items"].take())?;
        found.retain(|page| matches!(page.kind.as_str(), "note" | "board" | "task"));
        Ok(found)
    }

    fn parse<T: DeserializeOwned>(value: Value) -> Answer<T> {
        serde_json::from_value(value)
            .map_err(|error| Problem::Failed(format!("Strata sent something unexpected: {error}")))
    }

    pub fn tasks(&self) -> Answer<Vec<Task>> {
        let mut tasks: Vec<Task> = Vec::new();
        for page in 1.. {
            let mut answer = self.call("GET", &format!("/me/tasks?page={page}"), None)?;
            tasks.append(&mut Self::parse(answer["results"].take())?);
            if answer["totalPages"]
                .as_u64()
                .is_none_or(|last| page >= last)
            {
                break;
            }
        }
        tasks.retain(|task| task.completed_at.is_none());
        tasks.sort_by(|a, b| {
            (a.due_date.is_none(), &a.due_date).cmp(&(b.due_date.is_none(), &b.due_date))
        });
        Ok(tasks)
    }

    pub fn today(&self) -> Answer<Vec<Task>> {
        self.read("GET", "/tasks/today", None)
    }

    pub fn create_task(&self, title: &str, due: Option<&str>) -> Answer<Task> {
        self.read(
            "POST",
            "/me/tasks",
            Some(match due {
                Some(due) => json!({"title": title, "dueDate": due}),
                None => json!({ "title": title }),
            }),
        )
    }

    pub fn set_due(&self, id: &str, due: Option<&str>) -> Answer<()> {
        self.call(
            "PATCH",
            &format!("/tasks/{id}"),
            Some(json!({ "dueDate": due })),
        )
        .map(drop)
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
        let saved = client
            .save_note(&known, "Old\nbody", "# New\nbody")
            .unwrap();
        assert_eq!(saved.updated_at, "2");
        let bodies = server.join().unwrap();
        assert_eq!(bodies[1], r##"{"text":"# New\nbody"}"##);
        assert_eq!(bodies[2], r#"{"title":"New","expectedTitle":"Old"}"#);
    }

    #[test]
    fn a_note_changed_elsewhere_is_not_overwritten() {
        let (client, server) = serve(vec![("GET /api/v1/notes/n1 ", 200, note("9", "Old"))]);
        let known = serde_json::from_value(note("1", "Old")).unwrap();
        assert!(client.save_note(&known, "Old", "mine").is_err());
        assert_eq!(server.join().unwrap().len(), 1);
    }

    #[test]
    fn a_title_of_its_own_is_kept() {
        let (client, server) = serve(vec![
            ("GET /api/v1/notes/n1 ", 200, note("1", "Chosen")),
            ("PUT /api/v1/notes/n1/content ", 200, json!({"text": ""})),
            ("GET /api/v1/notes/n1 ", 200, note("2", "Chosen")),
        ]);
        let known = serde_json::from_value(note("1", "Chosen")).unwrap();
        client.save_note(&known, "Old\nbody", "New\nbody").unwrap();
        server.join().unwrap();
    }

    #[test]
    fn every_page_of_to_dos_is_read() {
        let page = |id: &str| json!({"totalPages": 2, "results": [{"id": id, "title": id}]});
        let (client, server) = serve(vec![
            ("GET /api/v1/me/tasks?page=1 ", 200, page("a")),
            ("GET /api/v1/me/tasks?page=2 ", 200, page("b")),
        ]);
        assert_eq!(client.tasks().unwrap().len(), 2);
        server.join().unwrap();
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

    #[test]
    fn pages_are_read_to_the_end_searched_and_dates_are_set() {
        let page = |id: &str| json!({"id": id, "slug": id, "title": id, "kind": "note"});
        let (client, server) = serve(vec![
            (
                "GET /api/v1/spaces/s1/page-children?parentId=p ",
                200,
                json!({"pages": [page("a")], "nextCursor": "a"}),
            ),
            (
                "GET /api/v1/spaces/s1/page-children?parentId=p&cursor=a ",
                200,
                json!({"pages": [page("b")], "nextCursor": null}),
            ),
            (
                "GET /api/v1/search?q=a+%26+b ",
                200,
                json!({"items": [page("a"), {"id": "f", "title": "f", "kind": "file"}]}),
            ),
            ("PATCH /api/v1/tasks/t ", 200, json!({})),
        ]);
        let branch = Branch {
            space: Some("s1".to_owned()),
            parent: Some("p".to_owned()),
        };
        assert_eq!(client.pages(&branch).unwrap().len(), 2);
        assert_eq!(client.search("a & b").unwrap().len(), 1);
        client.set_due("t", None).unwrap();
        assert_eq!(server.join().unwrap()[3], r#"{"dueDate":null}"#);
    }

    #[test]
    fn a_page_is_saved_without_renaming_it() {
        let (client, server) = serve(vec![
            ("GET /api/v1/notes/n1 ", 200, note("1", "Title")),
            ("PUT /api/v1/notes/n1/content ", 200, json!({"text": ""})),
            ("GET /api/v1/notes/n1 ", 200, note("2", "Title")),
        ]);
        let known = serde_json::from_value(note("1", "Title")).unwrap();
        assert_eq!(client.save_page(&known, "body").unwrap().updated_at, "2");
        server.join().unwrap();
    }

    #[test]
    fn a_due_date_can_end_a_new_to_do() {
        let day = |days: u64| format!("day{days}");
        for (typed, title, due) in [
            ("Send it tomorrow", "Send it", Some("day1")),
            ("Send it TODAY", "Send it", Some("day0")),
            ("Send it 2027-01-05", "Send it", Some("2027-01-05")),
            ("today", "today", None),
            ("Send it soon", "Send it soon", None),
        ] {
            assert_eq!(
                split_due(typed, day),
                (title.to_owned(), due.map(str::to_owned))
            );
        }
        assert_eq!(date_in(0).len(), 10);
        assert!(date_in(1) > date_in(0));
    }

    #[test]
    fn links_into_strata_are_told_from_other_sites() {
        let base = "https://notes.example/";
        assert_eq!(
            path_in("https://notes.example/pages/x", base),
            Some("/pages/x")
        );
        assert_eq!(path_in("https://notes.example", base), Some("/"));
        assert_eq!(path_in("https://notes.example.other/x", base), None);
    }

    #[test]
    fn a_token_goes_only_to_the_address_that_accepted_it() {
        let target = format!("Lattice token test {}", std::process::id());
        let (first, second) = ("https://notes.example", "https://other.example");
        assert_eq!(saved_token(&target, first).unwrap(), None);
        credentials::write(&target, first, "secret").unwrap();
        assert_eq!(saved_token(&target, second).unwrap(), None);
        assert_eq!(
            saved_token(&target, "https://Notes.example")
                .unwrap()
                .as_deref(),
            Some("secret")
        );
        credentials::write(&target, "Lattice", "older").unwrap();
        for unusable in ["none", "http://notes.example"] {
            assert_eq!(saved_token(&target, unusable).unwrap(), None);
        }
        assert_eq!(
            saved_token(&target, first).unwrap().as_deref(),
            Some("older")
        );
        assert_eq!(saved_token(&target, second).unwrap(), None);
        credentials::delete(&target).unwrap();
    }

    #[test]
    fn a_token_is_sent_without_encryption_only_inside_this_pc() {
        for url in [
            "https://notes.example",
            "http://localhost:3000",
            "http://127.0.0.1:3000",
            "http://[::1]:3000",
        ] {
            assert!(keeps_token_private(url), "{url}");
        }
        for url in [
            "http://notes.example",
            "http://192.168.1.5:3000",
            "http://localhost@notes.example",
            "http://localhost.notes.example",
            "none",
        ] {
            assert!(!keeps_token_private(url), "{url}");
        }
    }

    #[test]
    fn the_page_tree_shows_what_is_open_and_pins_come_and_go() {
        let spaces = [Space {
            id: "s".to_owned(),
            name: "Team".to_owned(),
            archived: false,
        }];
        let page: Page = serde_json::from_value(json!({"id": "p", "title": "P"})).unwrap();
        let root = Branch {
            space: Some("s".to_owned()),
            parent: None,
        };
        let loaded = BTreeMap::from([(root.clone(), vec![page.clone()])]);
        assert_eq!(tree(&spaces, &BTreeSet::new(), &loaded).len(), 2);
        let rows = tree(&spaces, &BTreeSet::from([root]), &loaded);
        assert_eq!(rows.len(), 3);
        assert_eq!((rows[2].0, &rows[2].2), (1, &Leaf::Page(&page)));
        let mut pins = Pins::new();
        toggle_pin(&mut pins, "folder:x", &page);
        assert_eq!(pins["folder:x"], std::slice::from_ref(&page));
        toggle_pin(&mut pins, "folder:x", &page);
        assert!(pins.is_empty());
    }
}
