use super::Language;
use super::answers::range;
use crate::lsp::client::{Connection, Event};
use crate::lsp::servers::{self, Places, Wanted};
use crate::lsp::watch::{self, What};
use crate::lsp::{process, text};
use crate::mailbox::Mailbox;
use crate::system::folded;
use crate::ui::Hub;
use gpui_kit::*;
use lsp_types::TextEdit;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::future::{Future, poll_fn};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::rc::Rc;
use std::sync::Arc;
use std::task::Poll;
use std::time::{Duration, Instant};

const IDLE: Duration = Duration::from_secs(180);
const STARTING: Duration = Duration::from_secs(90);
const RESTARTS: usize = 3;
const RESTARTS_WITHIN: Duration = Duration::from_secs(180);
const SETTLE: Duration = Duration::from_millis(300);
const BOM: char = '\u{feff}';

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

pub struct Link {
    pub connection: Connection,
    pub capabilities: Value,
}

impl Link {
    pub fn can(&self, provider: &str) -> bool {
        !matches!(
            self.capabilities[provider],
            Value::Null | Value::Bool(false)
        )
    }

    fn close(&self, uri: &str) {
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
    version: i64,
    pub text: String,
    pub links: Vec<Arc<Link>>,
    pub inlay_hints: bool,
}

impl Document {
    pub fn new(path: PathBuf, text: String, inlay_hints: bool) -> Self {
        Self {
            uri: text::uri(&path),
            path,
            version: 1,
            text,
            links: Vec::new(),
            inlay_hints,
        }
    }

    pub fn sync(&mut self, text: &str) {
        let Some((range, inserted)) = text::change(&self.text, text) else {
            return;
        };
        self.version += 1;
        self.text = text.to_owned();
        for link in &self.links {
            let change = if link.incremental() {
                json!({ "range": range, "text": inserted })
            } else {
                json!({ "text": text })
            };
            link.connection.notify(
                "textDocument/didChange",
                json!({
                    "textDocument": { "uri": self.uri, "version": self.version },
                    "contentChanges": [change],
                }),
            );
        }
    }

    fn open(&mut self, link: Arc<Link>, language: &str) {
        link.connection.notify(
            "textDocument/didOpen",
            json!({ "textDocument": {
                "uri": self.uri,
                "languageId": language,
                "version": self.version,
                "text": self.text,
            } }),
        );
        self.links.push(link);
    }

    pub fn saved(&self) {
        for link in &self.links {
            link.connection.notify(
                "textDocument/didSave",
                json!({ "textDocument": { "uri": self.uri }, "text": self.text }),
            );
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    pub id: String,
    pub root: PathBuf,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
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
    pub server: Key,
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

pub fn same(a: &Path, b: &Path) -> bool {
    folded(&a.to_string_lossy()) == folded(&b.to_string_lossy())
}

pub struct Pool {
    hub: WeakEntity<Hub>,
    pub places: Places,
    servers: BTreeMap<Key, Server>,
    pub problems: Vec<Problem>,
    pub reached: HashMap<PathBuf, Key>,
    pub back: Vec<super::answers::Spot>,
    pub forward: Vec<super::answers::Spot>,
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
            back: Vec::new(),
            forward: Vec::new(),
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
        let key = Key {
            id: wanted.id.clone(),
            root: wanted.root.clone(),
        };
        let fresh = !self.servers.contains_key(&key);
        let server = self
            .servers
            .entry(key.clone())
            .or_insert_with(|| Server::new(wanted.clone(), folder));
        server.idle = None;
        if server.users.iter().any(|user| user.id == view.entity_id()) {
            return;
        }
        if let Some(link) = &server.link {
            let path = document.borrow().path.clone();
            if let Some(open) = server
                .users
                .iter()
                .find(|user| user.document.borrow().path == path)
            {
                link.close(&open.document.borrow().uri);
            }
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
            let document = user.document.borrow();
            let still_open = server
                .users
                .iter()
                .any(|other| other.document.borrow().path == document.path);
            if let Some(link) = &server.link
                && !still_open
            {
                link.close(&document.uri);
            }
            if server.users.is_empty() {
                if server.link.is_none() {
                    forgotten.push(key.clone());
                } else {
                    let key = key.clone();
                    server.idle = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(IDLE).await;
                        this.update(cx, |this, cx| this.stop(&key, cx)).ok();
                    }));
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
                json!({ "uri": text::uri(&wanted.root), "name": crate::files::name(&wanted.root) }),
                servers::configuration(&wanted.id, &wanted.root),
                events.clone(),
            )?;
            Ok::<_, std::io::Error>(Some((connection, running, events)))
        });
        server._starting = Some(cx.spawn(async move |this, cx| {
            let spawned = spawning.await;
            this.update(cx, |this, cx| match spawned {
                Ok(Some((connection, running, events))) => {
                    this.connected(&key, connection, Some(running), events, cx);
                }
                Ok(None) => this.give_up(&key, Status::Missing, cx),
                Err(error) => {
                    let problem = format!("{} did not start: {error}", key.id);
                    this.give_up(&key, Status::Off(problem), cx);
                }
            })
            .ok();
        }));
        cx.emit(PoolEvent::Status);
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
        let root = json!({ "uri": text::uri(&key.root), "name": crate::files::name(&key.root) });
        let initialize = connection.request("initialize", initialize_params(&root));
        let executor = cx.background_executor().clone();
        let key = key.clone();
        server._starting = Some(cx.spawn(async move |this, cx| {
            let answer = within(initialize.receive(), STARTING, executor).await;
            this.update(cx, |this, cx| match answer {
                Ok(answer) => this.ready(&key, connection, &answer, cx),
                Err(error) => {
                    let problem = format!("{} did not start: {error}", key.id);
                    this.give_up(&key, Status::Off(problem), cx);
                }
            })
            .ok();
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
            connection,
            capabilities: answer["capabilities"].clone(),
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
            server._starting = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                this.update(cx, |this, cx| this.start(key, cx)).ok();
            }));
        }
        cx.emit(PoolEvent::Status);
    }

    fn heard(&mut self, key: &Key, connection: &Connection, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Diagnostics(params) => {
                let Some(path) = params["uri"].as_str().and_then(text::path) else {
                    return;
                };
                self.problems
                    .retain(|known| known.server != *key || !same(&known.path, &path));
                self.problems
                    .extend(
                        params["diagnostics"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|raw| Problem {
                                path: path.clone(),
                                server: key.clone(),
                                raw: raw.clone(),
                            }),
                    );
                cx.emit(PoolEvent::Problems);
            }
            Event::Progress => cx.emit(PoolEvent::Status),
            Event::Refresh => cx.emit(PoolEvent::Refresh),
            Event::Apply { id, edit } => {
                let applying = match text::workspace_edit(&edit) {
                    Ok(files) => self.apply(files, cx),
                    Err(problem) => Task::ready(Err(problem)),
                };
                let connection = connection.clone();
                cx.spawn(async move |_, _| {
                    let applied = applying.await;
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
        cx: &mut Context<Self>,
    ) -> Task<Result<(), String>> {
        let mut closed = Vec::new();
        let mut open = Vec::new();
        for (path, edits) in files {
            let view = self
                .servers
                .values()
                .flat_map(|server| &server.users)
                .find(|user| same(&user.document.borrow().path, &path))
                .and_then(|user| user.view.upgrade());
            match view {
                Some(view) => open.push((view, edits)),
                None => closed.push((path, edits)),
            }
        }
        let writing = cx.background_spawn(async move {
            for (path, edits) in closed {
                rewrite(&path, edits)
                    .map_err(|error| format!("{}: {error}", crate::files::name(&path)))?;
            }
            Ok(())
        });
        cx.defer(move |cx| {
            for (view, edits) in open {
                view.update(cx, |view, cx| view.edit(edits, cx));
            }
        });
        writing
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

    pub fn problems<'a>(&'a self, folder: &'a Path) -> impl Iterator<Item = &'a Problem> {
        self.problems
            .iter()
            .filter(move |problem| problem.path.starts_with(folder))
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
        let key = Key {
            id: wanted.id.clone(),
            root: wanted.root.clone(),
        };
        self.servers
            .insert(key.clone(), Server::new(wanted, folder));
        self.connected(&key, connection, None, events, cx);
    }
}

impl Server {
    fn new(wanted: Wanted, folder: PathBuf) -> Self {
        Self {
            folder,
            wanted,
            status: Status::Starting,
            link: None,
            running: None,
            users: Vec::new(),
            crashes: Vec::new(),
            watch: None,
            idle: None,
            _starting: None,
            _events: None,
        }
    }
}

fn rewrite(path: &Path, mut edits: Vec<TextEdit>) -> std::io::Result<()> {
    let text = fs::read_to_string(path)?;
    let (mark, body) = match text.strip_prefix(BOM) {
        Some(body) => (true, body),
        None => (false, text.as_str()),
    };
    if body.contains("\r\n") {
        for edit in &mut edits {
            edit.new_text = edit.new_text.replace("\r\n", "\n").replace('\n', "\r\n");
        }
    }
    let made = text::apply(body, &edits);
    crate::files::write(
        path,
        if mark { format!("{BOM}{made}") } else { made }.as_bytes(),
    )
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
            },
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
            },
        },
    })
}
