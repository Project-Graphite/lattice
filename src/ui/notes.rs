mod editor;
mod lists;
mod todos;

use super::desk::{Desk, DeskEvent};
use super::{Hub, HubEvent, Open, tool};
use crate::credentials;
use crate::strata::{
    Branch, CREDENTIAL, Client, Note, Page, Pins, Problem, Space, TOKEN_PREFIX, Task as Todo,
    Written, keeps_token_private, saved_token,
};
use crate::system;
use crate::theme::ink;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState, TextareaState};
use gpui_kit::component::{Disableable, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

const SAVE_AFTER: Duration = Duration::from_millis(1_500);
const SEARCH_AFTER: Duration = Duration::from_millis(300);
const NOT_PRIVATE: &str = "Strata's address in Settings has to start with https://. Plain http:// works only for a copy on this PC, because it would show your access token to the network.";

#[derive(Clone, Copy, PartialEq)]
enum View {
    Today,
    Todos,
    Notes,
    Pages,
}

#[derive(Clone, PartialEq)]
pub struct Here {
    pub key: String,
    pub what: &'static str,
    pub name: String,
}

struct Editing {
    note: Option<Note>,
    saved: String,
    problem: Option<Problem>,
    page: bool,
    locked: bool,
}

struct Sending {
    turn: u64,
    page: bool,
    note: Option<Note>,
    saved: String,
    text: String,
}

enum Found {
    Notes(Vec<Note>),
    Todos(Vec<Todo>),
    Spaces(Vec<Space>),
}

pub struct NotesPanel {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    client: Option<Client>,
    view: View,
    notes: Vec<Note>,
    todos: Vec<Todo>,
    spaces: Vec<Space>,
    open: BTreeSet<Branch>,
    pages: BTreeMap<Branch, Vec<Page>>,
    results: Option<Vec<Page>>,
    pins: Pins,
    written: Written,
    tab: Option<Here>,
    folder: Option<Here>,
    loaded: bool,
    problem: Option<String>,
    token: Entity<InputState>,
    search: Entity<InputState>,
    todo: Entity<InputState>,
    text: Entity<TextareaState>,
    editing: Option<Editing>,
    turn: u64,
    sending: Option<Sending>,
    held: Option<u64>,
    copied: Vec<(u64, String)>,
    connecting: bool,
    adding: bool,
    _loading: Option<Task<()>>,
    _searching: Option<Task<()>>,
    _saving: Option<Task<()>>,
    _waiting: Option<Task<()>>,
    _subscriptions: [Subscription; 6],
}

impl NotesPanel {
    pub fn new(desk: Entity<Desk>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = desk.read(cx).hub.clone();
        let token = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Paste an access token")
                .masked(true)
        });
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search Strata"));
        let todo = cx
            .new(|cx| InputState::new(window, cx).placeholder("Add a to-do, e.g. Reply tomorrow"));
        let text = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder("The first line becomes the title")
        });
        let mut this = Self {
            _subscriptions: [
                cx.subscribe_in(&token, window, |this, _, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.connect(window, cx);
                    }
                }),
                cx.subscribe_in(&todo, window, |this, _, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.add_todo(window, cx);
                    }
                }),
                cx.subscribe(&search, |this, _, event, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.search(cx);
                    }
                }),
                cx.subscribe(&text, |this, _, event, cx| match event {
                    InputEvent::Change => this.save_soon(cx),
                    InputEvent::Blur
                        if this.editing.as_ref().is_some_and(|editing| !editing.page) =>
                    {
                        this.save(cx)
                    }
                    _ => {}
                }),
                cx.subscribe(&hub, |this, _, event, cx| {
                    if matches!(event, HubEvent::SettingsChanged) && this.hub.read(cx).on("strata")
                    {
                        this.reconnect(cx);
                    }
                }),
                cx.subscribe(&desk, |this, _, event, cx| {
                    if matches!(event, DeskEvent::FolderChanged) {
                        this.folder = this.folder_here(cx);
                        cx.notify();
                    }
                }),
            ],
            hub,
            desk,
            client: None,
            view: View::Today,
            notes: Vec::new(),
            todos: Vec::new(),
            spaces: Vec::new(),
            open: BTreeSet::new(),
            pages: BTreeMap::new(),
            results: None,
            pins: Pins::new(),
            written: Written::new(),
            tab: None,
            folder: None,
            loaded: false,
            problem: None,
            token,
            search,
            todo,
            text,
            editing: None,
            turn: 0,
            sending: None,
            held: None,
            copied: Vec::new(),
            connecting: false,
            adding: false,
            _loading: None,
            _searching: None,
            _saving: None,
            _waiting: None,
        };
        this.folder = this.folder_here(cx);
        this.reconnect(cx);
        this.load_pins(cx);
        this
    }

    fn reconnect(&mut self, cx: &mut Context<Self>) {
        let url = self.hub.read(cx).settings.strata_url.clone();
        if !self.hub.read(cx).on("strata") {
            self.client = None;
            return;
        }
        if self
            .client
            .as_ref()
            .is_some_and(|client| !client.is_for(&url))
        {
            self.close_note(cx);
            self.forget(cx);
        }
        self.problem = None;
        if !keeps_token_private(&url) {
            self.problem = Some(NOT_PRIVATE.to_owned());
            cx.notify();
            return;
        }
        match saved_token(CREDENTIAL, &url) {
            Ok(token) => self.client = token.map(|token| Client::new(&url, &token)),
            Err(error) => {
                self.problem = Some(format!("{} kept the token back: {error}", system::NAME))
            }
        }
        self.refresh(cx);
    }

    fn connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let token = self.token.read(cx).value().trim().to_owned();
        if !token.starts_with(TOKEN_PREFIX) {
            self.problem = Some(format!("Access tokens start with {TOKEN_PREFIX}"));
            cx.notify();
            return;
        }
        let url = self.hub.read(cx).settings.strata_url.clone();
        if !keeps_token_private(&url) {
            self.problem = Some(NOT_PRIVATE.to_owned());
            cx.notify();
            return;
        }
        let client = Client::new(&url, &token);
        let trial = client.clone();
        self.problem = None;
        self.connecting = true;
        cx.notify();
        let trying = cx.background_spawn(async move { trial.notes() });
        self._loading = Some(cx.spawn_in(window, async move |this, cx| {
            let result = trying.await;
            this.update_in(cx, |this, window, cx| {
                this.connecting = false;
                match result {
                    Ok(notes) => {
                        if let Err(error) = credentials::write(CREDENTIAL, &url, &token) {
                            this.problem = Some(format!(
                                "{} could not keep the token: {error}",
                                system::NAME
                            ));
                        }
                        this.token
                            .update(cx, |state, cx| state.set_value("", window, cx));
                        this.client = Some(client);
                        this.notes = notes;
                        this.refresh(cx);
                    }
                    Err(problem) => this.problem = Some(problem.to_string()),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    pub fn disconnect(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = credentials::delete(CREDENTIAL) {
            self.problem = Some(error.to_string());
        }
        self.forget(cx);
    }

    fn forget(&mut self, cx: &mut Context<Self>) {
        self._loading = None;
        self.client = None;
        self.editing = None;
        self.notes.clear();
        self.todos.clear();
        self.spaces.clear();
        self.open.clear();
        self.pages.clear();
        self.results = None;
        self.loaded = false;
        cx.notify();
    }

    pub fn connected(&self) -> bool {
        self.client.is_some()
    }

    pub fn unsaved(&self, cx: &App) -> bool {
        self.sending.is_some()
            || self.adding
            || self
                .editing
                .as_ref()
                .is_some_and(|editing| editing.unsaved(&self.text.read(cx).value()))
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let view = self.view;
        let loading = cx.background_spawn(async move {
            match view {
                View::Today => client.today().map(Found::Todos),
                View::Todos => client.tasks().map(Found::Todos),
                View::Notes => client.notes().map(Found::Notes),
                View::Pages => client.spaces().map(Found::Spaces),
            }
        });
        self._loading = Some(cx.spawn(async move |this, cx| {
            let result = loading.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(found) => {
                        match found {
                            Found::Notes(notes) => this.notes = notes,
                            Found::Todos(todos) => this.todos = todos,
                            Found::Spaces(spaces) => {
                                this.spaces = spaces;
                                for branch in this.open.clone() {
                                    this.load_branch(branch, cx);
                                }
                            }
                        }
                        this.loaded = true;
                        this.problem = None;
                    }
                    Err(problem) => this.failed(problem, cx),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn failed(&mut self, problem: Problem, cx: &mut Context<Self>) {
        if problem == Problem::SignedOut {
            self.client = None;
        }
        self.problem = Some(problem.to_string());
        cx.notify();
    }

    fn ask<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(Client) -> Result<T, Problem> + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let asking = cx.background_spawn(async move { work(client) });
        cx.spawn_in(window, async move |this, cx| {
            let result = asking.await;
            this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(found) => then(this, found, window, cx),
                    Err(problem) => this.failed(problem, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn show(&mut self, view: View, cx: &mut Context<Self>) {
        self.view = view;
        self.loaded = false;
        self.close_note(cx);
        self.refresh(cx);
    }

    fn sign_in(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        v_flex()
            .p_4()
            .gap_3()
            .child(
                div()
                    .font_semibold()
                    .text_size(px(13.))
                    .child("Connect Strata"),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(ink.muted)
                    .child(format!(
                        "Create an access token in Strata with items:read, items:write, \
                         spaces:read and account:read, then paste it here. {}",
                        system::KEEPS_SECRETS
                    )),
            )
            .child(Input::new(&self.token).small())
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("connect")
                            .primary()
                            .small()
                            .label("Connect")
                            .loading(self.connecting)
                            .disabled(self.token.read(cx).value().is_empty())
                            .on_click(cx.listener(|this, _, window, cx| this.connect(window, cx))),
                    )
                    .child(
                        Button::new("make-token")
                            .ghost()
                            .small()
                            .label("Create a token")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hub.update(cx, |hub, cx| {
                                    hub.open(Open::Strata("/settings/developer"), cx);
                                });
                            })),
                    ),
            )
    }
}

impl Render for NotesPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let switch = |label: &'static str, view: View, cx: &mut Context<Self>| {
            let on = self.view == view;
            div()
                .id(label)
                .px_1p5()
                .h(px(24.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .cursor_pointer()
                .text_size(px(12.5))
                .font_semibold()
                .text_color(if on { ink.text } else { ink.muted })
                .when(on, |this| this.bg(ink.overlay))
                .hover(|style| style.text_color(ink.text))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| this.show(view, cx)))
        };
        v_flex()
            .size_full()
            .bg(ink.surface)
            .child(
                h_flex()
                    .h(px(40.))
                    .flex_shrink_0()
                    .px_2()
                    .child(switch("Today", View::Today, cx))
                    .child(switch("To-dos", View::Todos, cx))
                    .child(switch("Notes", View::Notes, cx))
                    .child(switch("Pages", View::Pages, cx))
                    .child(div().flex_1())
                    .when(self.connected(), |this| {
                        this.child(tool("new-note", IconName::SquarePen, "New note").on_click(
                            cx.listener(|this, _, window, cx| this.write("", window, cx)),
                        ))
                    })
                    .child(
                        tool("open-strata", IconName::ExternalLink, "Open Strata").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.hub
                                    .update(cx, |hub, cx| hub.open(Open::Strata("/"), cx));
                            }),
                        ),
                    ),
            )
            .when_some(self.problem.clone(), |this, problem| {
                this.child(
                    div()
                        .mx_3()
                        .mb_2()
                        .text_size(px(12.))
                        .text_color(ink.danger)
                        .child(problem),
                )
            })
            .map(|this| {
                if !self.connected() {
                    this.child(self.sign_in(cx))
                } else if let Some(editing) = &self.editing {
                    this.child(self.editor(editing, cx))
                } else {
                    this.child(div().px_3().pb_2().child(Input::new(&self.search).small()))
                        .child(match (&self.results, self.view) {
                            (Some(results), _) => self.found(results, cx),
                            (None, View::Today | View::Todos) => self.todo_list(cx),
                            (None, View::Notes) => self.note_list(cx),
                            (None, View::Pages) => self.page_tree(cx),
                        })
                }
            })
    }
}
