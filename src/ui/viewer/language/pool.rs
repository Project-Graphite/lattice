use super::Language;
use super::answers::{Texts, range};
use crate::local_history::{self, Why};
use crate::lsp::client::{Answer, Connection, Event, Reply};
use crate::lsp::servers::{self, Places, Wanted};
use crate::lsp::watch::{self, What};
use crate::lsp::{process, text};
use crate::mailbox::{Mailbox, locked};
use crate::system::folded;
use crate::ui::Hub;
use crate::ui::parts::after;
use crate::ui::viewer::format::Shape;
use gpui_kit::*;
use lsp_types::TextEdit;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Display;
use std::fs;
use std::future::{Future, poll_fn};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::Poll;
use std::time::{Duration, Instant};

const IDLE: Duration = Duration::from_secs(180);
const STARTING: Duration = Duration::from_secs(90);
const RESTARTS: usize = 3;
const RESTARTS_WITHIN: Duration = Duration::from_secs(180);
const SETTLE: Duration = Duration::from_millis(300);

pub async fn within<T>(
    answer: impl Future<Output = Result<T, String>>,
    limit: Duration,
    executor: BackgroundExecutor,
) -> Result<T, String> {
    let mut answer = pin!(answer);
    let mut late = pin!(executor.timer(limit));
    poll_fn(|cx| {
        if let Poll::Ready(answer) = answer.as_mut().poll(cx) {
            return Poll::Ready(answer);
        }
        late.as_mut()
            .poll(cx)
            .map(|()| Err("The language server did not answer in time".to_owned()))
    })
    .await
}

struct Shown {
    version: i64,
    text: Arc<str>,
}

pub struct Asked {
    reply: Reply,
    executor: BackgroundExecutor,
}

impl Asked {
    pub async fn within(self, limit: Duration) -> Answer {
        within(self.reply.receive(), limit, self.executor).await
    }
}

pub struct Link {
    pub id: String,
    pub connection: Connection,
    pub capabilities: Value,
    executor: BackgroundExecutor,
    shown: Mutex<HashMap<String, Shown>>,
}

impl Link {
    pub fn request(&self, method: &str, params: Value) -> Asked {
        Asked {
            reply: self.connection.request(method, params),
            executor: self.executor.clone(),
        }
    }

    fn provider(&self, what: &str) -> &Value {
        &self.capabilities[format!("{what}Provider")]
    }

    pub fn can(&self, what: &str) -> bool {
        !matches!(self.provider(what), Value::Null | Value::Bool(false))
    }

    pub fn resolves(&self, what: &str) -> bool {
        self.provider(what)["resolveProvider"] == true
    }

    pub fn triggers(&self, what: &str, list: &str, letter: char) -> bool {
        self.provider(what)[list]
            .as_array()
            .into_iter()
            .flatten()
            .any(|trigger| trigger.as_str() == Some(letter.encode_utf8(&mut [0; 4])))
    }

    fn shown(&self) -> MutexGuard<'_, HashMap<String, Shown>> {
        locked(&self.shown)
    }

    pub fn shows(&self, document: &Document) -> bool {
        self.shown()
            .get(&document.uri)
            .is_some_and(|shown| shown.text == document.text)
    }

    pub fn texts(&self) -> Texts {
        Texts(
            self.shown()
                .iter()
                .filter_map(|(uri, shown)| Some((text::path(uri)?, shown.text.clone())))
                .collect(),
        )
    }

    fn outdated(&self, edit: &Value) -> bool {
        let shown = self.shown();
        edit["documentChanges"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|change| {
                let document = &change["textDocument"];
                let known = document["uri"]
                    .as_str()
                    .and_then(text::path)
                    .and_then(|path| shown.get(&text::uri(&path)));
                known.is_some_and(|known| {
                    document["version"]
                        .as_i64()
                        .is_some_and(|version| version != known.version)
                })
            })
    }

    fn open(&self, document: &Document, language: &str) {
        if self.shown().contains_key(&document.uri) {
            self.show(document);
            return;
        }
        let shown = Shown {
            version: 1,
            text: document.text.clone(),
        };
        self.connection.notify(
            "textDocument/didOpen",
            json!({ "textDocument": {
                "uri": document.uri,
                "languageId": language,
                "version": shown.version,
                "text": &*shown.text,
            } }),
        );
        self.shown().insert(document.uri.clone(), shown);
    }

    fn show(&self, document: &Document) -> bool {
        let mut shown = self.shown();
        let Some(shown) = shown.get_mut(&document.uri) else {
            return false;
        };
        if shown.text == document.text {
            return false;
        }
        let Some((range, inserted)) = text::change(&shown.text, &document.text) else {
            return false;
        };
        shown.version += 1;
        shown.text = document.text.clone();
        let change = if self.incremental() {
            json!({ "range": range, "text": inserted })
        } else {
            json!({ "text": &*shown.text })
        };
        self.connection.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": document.uri, "version": shown.version },
                "contentChanges": [change],
            }),
        );
        true
    }

    fn close(&self, uri: &str) {
        self.shown().remove(uri);
        self.connection.notify(
            "textDocument/didClose",
            json!({ "textDocument": { "uri": uri } }),
        );
    }

    fn incremental(&self) -> bool {
        let sync = &self.capabilities["textDocumentSync"];
        sync.as_u64().or_else(|| sync["change"].as_u64()) == Some(2)
    }
}

pub struct Document {
    pub path: PathBuf,
    pub uri: String,
    pub text: Arc<str>,
    pub links: Vec<Arc<Link>>,
    pub inlay_hints: bool,
}

impl Document {
    pub fn new(path: PathBuf, text: String, inlay_hints: bool) -> Self {
        Self {
            uri: text::uri(&path),
            path,
            text: text.into(),
            links: Vec::new(),
            inlay_hints,
        }
    }

    pub fn can(&self, what: &str) -> bool {
        self.links.iter().any(|link| link.can(what))
    }

    pub fn sync(&mut self, text: &str) -> bool {
        if *self.text != *text {
            self.text = text.into();
        }
        let mut told = false;
        for link in &self.links {
            told |= link.show(self);
        }
        told
    }

    fn open(&mut self, link: Arc<Link>, language: &str) {
        link.open(self, language);
        self.links.push(link);
    }

    pub fn saved(&self) {
        for link in &self.links {
            link.show(self);
            link.connection.notify(
                "textDocument/didSave",
                json!({ "textDocument": { "uri": self.uri }, "text": &*self.text }),
            );
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    pub id: String,
    pub root: PathBuf,
}

impl From<&Wanted> for Key {
    fn from(wanted: &Wanted) -> Self {
        Self {
            id: wanted.id.clone(),
            root: wanted.root.clone(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    #[default]
    Starting,
    Ready,
    Missing,
    Off(String),
}

struct User {
    view: WeakEntity<Language>,
    id: EntityId,
    document: Rc<RefCell<Document>>,
    language: String,
}

#[derive(Default)]
struct Server {
    folder: PathBuf,
    wanted: Wanted,
    status: Status,
    link: Option<Arc<Link>>,
    running: Option<process::Running>,
    users: Vec<User>,
    crashes: Vec<Instant>,
    watch: Option<(watch::Watch, Task<()>)>,
    idle: Option<Task<()>>,
    _starting: Option<Task<()>>,
    _events: Option<Task<()>>,
}

pub enum PoolEvent {
    Status,
    Problems,
    Refresh,
}

pub struct Problem {
    pub path: PathBuf,
    folded: String,
    server: Key,
    pub raw: Value,
}

impl Problem {
    pub fn severity(&self) -> u64 {
        self.raw["severity"].as_u64().unwrap_or(1)
    }

    pub fn message(&self) -> &str {
        self.raw["message"].as_str().unwrap_or_default()
    }

    pub fn range(&self) -> lsp_types::Range {
        range(&self.raw["range"])
    }
}

fn folded_path(path: &Path) -> String {
    folded(&path.to_string_lossy())
}

pub fn same(a: &Path, b: &Path) -> bool {
    folded_path(a) == folded_path(b)
}

pub struct Pool {
    hub: WeakEntity<Hub>,
    pub places: Places,
    servers: BTreeMap<Key, Server>,
    problems: Vec<Problem>,
    pub reached: HashMap<PathBuf, Key>,
    _quit: Subscription,
}

impl EventEmitter<PoolEvent> for Pool {}

impl Pool {
    pub fn of(hub: &Entity<Hub>, cx: &mut App) -> Entity<Self> {
        if let Some(pool) = &hub.read(cx).language {
            return pool.clone();
        }
        let paths = hub.read(cx).paths.clone();
        let weak = hub.downgrade();
        let pool = cx.new(|cx| Self {
            hub: weak,
            places: Places::new(paths.home, paths.data),
            servers: BTreeMap::new(),
            problems: Vec::new(),
            reached: HashMap::new(),
            _quit: cx.on_app_quit(|this: &mut Self, _| {
                this.servers.clear();
                async {}
            }),
        });
        hub.update(cx, |hub, _| hub.language = Some(pool.clone()));
        pool
    }

    pub fn use_server(
        &mut self,
        wanted: Wanted,
        folder: PathBuf,
        view: &Entity<Language>,
        document: Rc<RefCell<Document>>,
        cx: &mut Context<Self>,
    ) {
        let key = Key::from(&wanted);
        let fresh = !self.servers.contains_key(&key);
        let server = self.servers.entry(key.clone()).or_insert_with(|| Server {
            folder,
            wanted: wanted.clone(),
            ..Server::default()
        });
        server.idle = None;
        if server.users.iter().any(|user| user.id == view.entity_id()) {
            return;
        }
        if let Some(link) = &server.link {
            document.borrow_mut().open(link.clone(), &wanted.language);
        }
        server.users.push(User {
            view: view.downgrade(),
            id: view.entity_id(),
            document,
            language: wanted.language,
        });
        if fresh {
            self.start(key, cx);
        }
        cx.emit(PoolEvent::Status);
    }

    pub fn leave(&mut self, view: EntityId, cx: &mut Context<Self>) {
        let mut forgotten = Vec::new();
        for (key, server) in &mut self.servers {
            let Some(at) = server.users.iter().position(|user| user.id == view) else {
                continue;
            };
            let user = server.users.remove(at);
            let uri = &user.document.borrow().uri;
            if let Some(link) = &server.link {
                match server
                    .users
                    .iter()
                    .find(|other| other.document.borrow().uri == *uri)
                {
                    Some(other) => {
                        link.show(&other.document.borrow());
                    }
                    None => link.close(uri),
                }
            }
            if server.users.is_empty() {
                if server.link.is_none() {
                    forgotten.push(key.clone());
                } else {
                    let key = key.clone();
                    let idle = cx.background_executor().timer(IDLE);
                    server.idle = Some(after(idle, cx, move |this, (), cx| this.stop(&key, cx)));
                }
            }
        }
        for key in forgotten {
            self.servers.remove(&key);
        }
    }

    fn stop(&mut self, key: &Key, cx: &mut Context<Self>) {
        let Some(server) = self.servers.remove(key) else {
            return;
        };
        self.problems.retain(|problem| problem.server != *key);
        if let (Some(link), Some(running)) = (server.link, server.running) {
            let executor = cx.background_executor().clone();
            let goodbye = link.connection.request("shutdown", Value::Null);
            cx.background_spawn(async move {
                let _ = within(goodbye.receive(), Duration::from_secs(3), executor.clone()).await;
                link.connection.notify("exit", Value::Null);
                executor.timer(Duration::from_millis(500)).await;
                drop(running);
            })
            .detach();
        }
        cx.emit(PoolEvent::Problems);
        cx.emit(PoolEvent::Status);
    }

    pub fn retry(&mut self, key: &Key, cx: &mut Context<Self>) {
        if let Some(server) = self.servers.get_mut(key) {
            server.crashes.clear();
            self.start(key.clone(), cx);
        }
    }

    fn start(&mut self, key: Key, cx: &mut Context<Self>) {
        let Some(hub) = self.hub.upgrade() else {
            return;
        };
        let config = hub.read(cx).settings.language.clone();
        let places = self.places.clone();
        let Some(server) = self.servers.get_mut(&key) else {
            return;
        };
        server.status = Status::Starting;
        let (wanted, folder) = (server.wanted.clone(), server.folder.clone());
        let spawning = cx.background_spawn(async move {
            let Some(command) = servers::command(&wanted, &folder, &places, &config) else {
                return Ok(None);
            };
            let (running, input, output) =
                process::start(&command.program, &command.args, &wanted.root)?;
            let events = Mailbox::new();
            let connection = Connection::new(
                output,
                input,
                workspace_folder(&wanted.root),
                servers::configuration(&wanted.id, &wanted.root),
                events.clone(),
            )?;
            Ok::<_, std::io::Error>(Some((connection, running, events)))
        });
        server._starting = Some(after(
            spawning,
            cx,
            move |this, spawned, cx| match spawned {
                Ok(Some((connection, running, events))) => {
                    this.connected(&key, connection, Some(running), events, cx);
                }
                Ok(None) => this.give_up(&key, Status::Missing, cx),
                Err(error) => this.not_started(&key, &error, cx),
            },
        ));
        cx.emit(PoolEvent::Status);
    }

    fn not_started(&mut self, key: &Key, error: &dyn Display, cx: &mut Context<Self>) {
        let problem = format!("{} did not start: {error}", key.id);
        self.give_up(key, Status::Off(problem), cx);
    }

    fn give_up(&mut self, key: &Key, status: Status, cx: &mut Context<Self>) {
        if let Some(server) = self.servers.get_mut(key) {
            server.status = status;
            server.link = None;
            server.running = None;
            server.watch = None;
            cx.emit(PoolEvent::Status);
        }
    }

    fn connected(
        &mut self,
        key: &Key,
        connection: Connection,
        running: Option<process::Running>,
        events: Mailbox<Event>,
        cx: &mut Context<Self>,
    ) {
        let Some(server) = self.servers.get_mut(key) else {
            return;
        };
        server.running = running;
        let listening = key.clone();
        let speaking = connection.clone();
        server._events = Some(cx.spawn(async move |this, cx| {
            loop {
                let batch = events.receive().await;
                let heard = this.update(cx, |this, cx| {
                    for event in batch {
                        this.heard(&listening, &speaking, event, cx);
                    }
                });
                if heard.is_err() {
                    break;
                }
            }
        }));
        let initialize = connection.request(
            "initialize",
            initialize_params(&workspace_folder(&key.root)),
        );
        let executor = cx.background_executor().clone();
        let answering = within(initialize.receive(), STARTING, executor);
        let key = key.clone();
        server._starting = Some(after(answering, cx, move |this, answer, cx| match answer {
            Ok(answer) => this.ready(&key, connection, &answer, cx),
            Err(error) => this.not_started(&key, &error, cx),
        }));
    }

    fn ready(&mut self, key: &Key, connection: Connection, answer: &Value, cx: &mut Context<Self>) {
        let Some(server) = self.servers.get_mut(key) else {
            return;
        };
        connection.notify("initialized", json!({}));
        connection.notify(
            "workspace/didChangeConfiguration",
            json!({ "settings": servers::configuration(&key.id, &key.root) }),
        );
        let link = Arc::new(Link {
            id: key.id.clone(),
            connection,
            capabilities: answer["capabilities"].clone(),
            executor: cx.background_executor().clone(),
            shown: Mutex::default(),
        });
        for user in &server.users {
            user.document
                .borrow_mut()
                .open(link.clone(), &user.language);
        }
        server.link = Some(link);
        server.status = Status::Ready;
        cx.emit(PoolEvent::Status);
        cx.emit(PoolEvent::Refresh);
    }

    fn exited(&mut self, key: &Key, cx: &mut Context<Self>) {
        let Some(server) = self.servers.get_mut(key) else {
            return;
        };
        self.problems.retain(|problem| problem.server != *key);
        if let Some(link) = server.link.take() {
            for user in &server.users {
                user.document
                    .borrow_mut()
                    .links
                    .retain(|known| !Arc::ptr_eq(known, &link));
            }
        }
        server.running = None;
        server.watch = None;
        server.crashes.retain(|at| at.elapsed() < RESTARTS_WITHIN);
        server.crashes.push(Instant::now());
        cx.emit(PoolEvent::Problems);
        if server.users.is_empty() {
            self.servers.remove(key);
        } else if server.crashes.len() > RESTARTS {
            let problem = format!("{} keeps stopping", key.id);
            self.give_up(key, Status::Off(problem), cx);
        } else {
            let key = key.clone();
            server.status = Status::Starting;
            let rested = cx.background_executor().timer(Duration::from_secs(1));
            server._starting = Some(after(rested, cx, |this, (), cx| this.start(key, cx)));
        }
        cx.emit(PoolEvent::Status);
    }

    fn heard(&mut self, key: &Key, connection: &Connection, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Diagnostics(params) => {
                let Some(path) = params["uri"].as_str().and_then(text::path) else {
                    return;
                };
                let folded = folded_path(&path);
                self.problems
                    .retain(|known| known.server != *key || known.folded != folded);
                self.problems
                    .extend(
                        params["diagnostics"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|raw| Problem {
                                path: path.clone(),
                                folded: folded.clone(),
                                server: key.clone(),
                                raw: raw.clone(),
                            }),
                    );
                cx.emit(PoolEvent::Problems);
            }
            Event::Progress => cx.emit(PoolEvent::Status),
            Event::Refresh => cx.emit(PoolEvent::Refresh),
            Event::Apply { id, edit } => {
                let Some(link) = self.servers.get(key).and_then(|server| server.link.clone())
                else {
                    return;
                };
                let applying = match text::workspace_edit(&edit) {
                    Ok(_) if link.outdated(&edit) => {
                        Task::ready(Err("the text changed in the meantime".to_owned()))
                    }
                    Ok(files) => self.apply(files, link.texts(), cx),
                    Err(problem) => Task::ready(Err(problem)),
                };
                let connection = connection.clone();
                let hub = self.hub.clone();
                cx.spawn(async move |_, cx| {
                    let applied = applying.await;
                    if let Err(problem) = &applied {
                        hub.update(cx, |hub, cx| {
                            hub.fail(format!("Not changed: {problem}"), cx)
                        })
                        .ok();
                    }
                    connection.respond(
                        id,
                        json!({ "applied": applied.is_ok(), "failureReason": applied.err() }),
                    );
                })
                .detach();
            }
            Event::Watch => self.follow(key, connection, cx),
            Event::Exited => self.exited(key, cx),
        }
    }

    fn follow(&mut self, key: &Key, connection: &Connection, cx: &mut Context<Self>) {
        let Some(server) = self.servers.get_mut(key) else {
            return;
        };
        if !connection.watches() {
            server.watch = None;
        } else if server.watch.is_none() {
            let Ok(watch) = watch::folder(&key.root) else {
                return;
            };
            let (changes, connection) = (watch.changes.clone(), connection.clone());
            let task = cx.background_executor().clone();
            let telling = cx.background_spawn(async move {
                loop {
                    let mut batch = changes.receive().await;
                    task.timer(SETTLE).await;
                    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
                    if let Poll::Ready(more) = pin!(changes.receive()).poll(&mut cx) {
                        batch.extend(more);
                    }
                    let mut told = BTreeMap::new();
                    for (path, what) in batch {
                        told.insert(
                            path,
                            match what {
                                What::Created => 1,
                                What::Changed => 2,
                                What::Deleted => 3,
                            },
                        );
                    }
                    let changes = told
                        .into_iter()
                        .map(|(path, what)| json!({ "uri": text::uri(&path), "type": what }))
                        .collect::<Vec<_>>();
                    connection.notify(
                        "workspace/didChangeWatchedFiles",
                        json!({ "changes": changes }),
                    );
                }
            });
            server.watch = Some((watch, telling));
        }
    }

    pub fn apply(
        &mut self,
        files: Vec<(PathBuf, Vec<TextEdit>)>,
        basis: Texts,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), String>> {
        let mut closed = Vec::new();
        let mut open = Vec::new();
        for (path, edits) in files {
            let mut views = self
                .servers
                .values()
                .flat_map(|server| &server.users)
                .filter(|user| same(&user.document.borrow().path, &path))
                .filter_map(|user| Some((user.document.clone(), user.view.upgrade()?)))
                .peekable();
            if views.peek().is_none() {
                closed.push((path, edits));
                continue;
            }
            match views.find(|(document, _)| basis.agree(&path, &document.borrow().text)) {
                Some((document, view)) => open.push((path, document, view, edits)),
                None => return Task::ready(Err(changed(&path))),
            }
        }
        let data = self.places.data.clone();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |_, cx| {
            let (basis, rewritten) = executor
                .spawn(async move {
                    let rewritten = closed
                        .into_iter()
                        .map(|(path, edits)| rewrite(path, &edits, &basis))
                        .collect::<Result<Vec<_>, _>>()?;
                    Ok::<_, String>((basis, rewritten))
                })
                .await?;
            if let Some((path, ..)) = open
                .iter()
                .find(|(path, document, ..)| !basis.agree(path, &document.borrow().text))
            {
                return Err(changed(path));
            }
            cx.update(|cx| {
                for (_, _, view, edits) in open {
                    view.update(cx, |view, cx| view.edit(edits, cx));
                }
            });
            executor
                .spawn(async move {
                    for Rewritten {
                        path,
                        before,
                        after,
                    } in rewritten
                    {
                        local_history::keep_bytes(&data, &path, &before, Why::Replaced)
                            .and_then(|()| crate::files::write(&path, &after))
                            .map_err(|error| format!("{}: {error}", crate::files::name(&path)))?;
                    }
                    Ok(())
                })
                .await
        })
    }

    #[cfg(test)]
    pub fn states(&self) -> Vec<Status> {
        self.servers
            .values()
            .map(|server| server.status.clone())
            .collect()
    }

    pub fn status(&self, keys: &[Key]) -> Vec<(Key, Status, Option<String>)> {
        keys.iter()
            .filter_map(|key| {
                let server = self.servers.get(key)?;
                if server.wanted.extra && matches!(server.status, Status::Missing) {
                    return None;
                }
                let progress = server
                    .link
                    .as_ref()
                    .and_then(|link| link.connection.progress());
                Some((key.clone(), server.status.clone(), progress))
            })
            .collect()
    }

    pub fn problems_in<'a>(&'a self, folders: &'a [PathBuf]) -> impl Iterator<Item = &'a Problem> {
        self.problems.iter().filter(|problem| {
            folders
                .iter()
                .any(|folder| problem.path.starts_with(folder))
        })
    }

    pub fn problems_at(&self, path: &Path) -> impl Iterator<Item = &Problem> + use<'_> {
        let path = folded_path(path);
        self.problems
            .iter()
            .filter(move |problem| problem.folded == path)
    }

    pub fn links_in(&self, folder: &Path) -> Vec<(Key, Arc<Link>)> {
        self.servers
            .iter()
            .filter(|(_, server)| server.folder == folder)
            .filter_map(|(key, server)| Some((key.clone(), server.link.clone()?)))
            .collect()
    }

    #[cfg(test)]
    pub fn adopt(
        &mut self,
        wanted: Wanted,
        folder: PathBuf,
        connection: Connection,
        events: Mailbox<Event>,
        cx: &mut Context<Self>,
    ) {
        let key = Key::from(&wanted);
        let server = Server {
            folder,
            wanted,
            ..Server::default()
        };
        self.servers.insert(key.clone(), server);
        self.connected(&key, connection, None, events, cx);
    }
}

struct Rewritten {
    path: PathBuf,
    before: Vec<u8>,
    after: Vec<u8>,
}

fn changed(path: &Path) -> String {
    format!(
        "{} changed in the meantime, so nothing was edited",
        crate::files::name(path)
    )
}

fn rewrite(path: PathBuf, edits: &[TextEdit], basis: &Texts) -> Result<Rewritten, String> {
    let named = |problem: String| format!("{}: {problem}", crate::files::name(&path));
    let before = fs::read(&path).map_err(|error| named(error.to_string()))?;
    let (text, shape) =
        Shape::read(&before).ok_or_else(|| named("this is not a text file".to_owned()))?;
    if !basis.agree(&path, &text) {
        return Err(changed(&path));
    }
    let after = shape.write(&text::apply(&text, edits)).map_err(named)?;
    Ok(Rewritten {
        path,
        before,
        after,
    })
}

fn workspace_folder(root: &Path) -> Value {
    json!({ "uri": text::uri(root), "name": crate::files::name(root) })
}

fn initialize_params(root: &Value) -> Value {
    json!({
        "processId": std::process::id(),
        "clientInfo": { "name": "Lattice", "version": env!("CARGO_PKG_VERSION") },
        "rootUri": root["uri"],
        "workspaceFolders": [root],
        "capabilities": {
            "general": { "positionEncodings": ["utf-16"] },
            "window": { "workDoneProgress": true },
            "workspace": {
                "applyEdit": true,
                "configuration": true,
                "workspaceFolders": true,
                "workspaceEdit": { "documentChanges": true },
                "didChangeConfiguration": { "dynamicRegistration": true },
                "didChangeWatchedFiles": { "dynamicRegistration": true },
                "symbol": {},
                "executeCommand": {},
                "semanticTokens": { "refreshSupport": true },
                "inlayHint": { "refreshSupport": true },
                "codeLens": { "refreshSupport": true },
            },
            "experimental": { "commands": { "commands": ["rust-analyzer.showReferences"] } },
            "textDocument": {
                "synchronization": { "didSave": true },
                "completion": {
                    "contextSupport": true,
                    "completionItem": {
                        "snippetSupport": true,
                        "documentationFormat": ["markdown", "plaintext"],
                        "labelDetailsSupport": true,
                        "insertReplaceSupport": false,
                        "resolveSupport": { "properties": ["documentation", "detail", "additionalTextEdits"] },
                    },
                },
                "hover": { "contentFormat": ["markdown", "plaintext"] },
                "signatureHelp": { "signatureInformation": {
                    "documentationFormat": ["markdown", "plaintext"],
                    "activeParameterSupport": true,
                } },
                "definition": { "linkSupport": true },
                "typeDefinition": { "linkSupport": true },
                "implementation": { "linkSupport": true },
                "documentHighlight": {},
                "references": {},
                "rename": {},
                "codeAction": {
                    "codeActionLiteralSupport": { "codeActionKind": { "valueSet": [
                        "quickfix", "refactor", "source", "source.organizeImports",
                    ] } },
                    "dataSupport": true,
                    "resolveSupport": { "properties": ["edit"] },
                },
                "formatting": {},
                "documentSymbol": { "hierarchicalDocumentSymbolSupport": true },
                "publishDiagnostics": { "relatedInformation": true, "dataSupport": true },
                "semanticTokens": {
                    "requests": { "full": true },
                    "tokenTypes": [
                        "namespace", "type", "class", "enum", "interface", "struct",
                        "typeParameter", "parameter", "variable", "property", "enumMember",
                        "event", "function", "method", "macro", "keyword", "modifier",
                        "comment", "string", "number", "regexp", "operator", "decorator",
                    ],
                    "tokenModifiers": [],
                    "formats": ["relative"],
                },
                "inlayHint": {},
                "codeLens": {},
            },
        },
    })
}
