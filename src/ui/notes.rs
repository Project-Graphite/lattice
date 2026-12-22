use super::{Hub, HubEvent, Open, empty, icon, row, tool};
use crate::credentials;
use crate::strata::{CREDENTIAL, Client, Note, Problem, TOKEN_PREFIX, Task as Todo};
use crate::theme::ink;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{Disableable, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::time::Duration;

const SAVE_AFTER: Duration = Duration::from_millis(1_500);

#[derive(Clone, Copy, PartialEq)]
enum View {
    Notes,
    Todos,
}

struct Editing {
    note: Option<Note>,
    saved: String,
    problem: Option<String>,
}

pub struct NotesPanel {
    hub: Entity<Hub>,
    client: Option<Client>,
    view: View,
    notes: Vec<Note>,
    todos: Vec<Todo>,
    loaded: bool,
    problem: Option<String>,
    token: Entity<InputState>,
    todo: Entity<InputState>,
    text: Entity<TextareaState>,
    editing: Option<Editing>,
    saving: bool,
    _loading: Option<Task<()>>,
    _saving: Option<Task<()>>,
    _waiting: Option<Task<()>>,
    _subscriptions: [Subscription; 4],
}

impl NotesPanel {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let token = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Paste an access token")
                .masked(true)
        });
        let todo = cx.new(|cx| InputState::new(window, cx).placeholder("Add a to-do"));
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
                cx.subscribe(&text, |this, _, event, cx| match event {
                    InputEvent::Change => this.save_soon(cx),
                    InputEvent::Blur => this.save(cx),
                    _ => {}
                }),
                cx.subscribe(&hub, |this, _, event, cx| {
                    if matches!(event, HubEvent::SettingsChanged) && this.hub.read(cx).on("strata")
                    {
                        this.reconnect(cx);
                    }
                }),
            ],
            hub,
            client: None,
            view: View::Notes,
            notes: Vec::new(),
            todos: Vec::new(),
            loaded: false,
            problem: None,
            token,
            todo,
            text,
            editing: None,
            saving: false,
            _loading: None,
            _saving: None,
            _waiting: None,
        };
        this.reconnect(cx);
        this
    }

    fn reconnect(&mut self, cx: &mut Context<Self>) {
        let url = self.hub.read(cx).settings.strata_url.clone();
        if !self.hub.read(cx).on("strata") {
            self.client = None;
            return;
        }
        match credentials::read(CREDENTIAL) {
            Ok(token) => self.client = token.map(|token| Client::new(&url, &token)),
            Err(error) => self.problem = Some(format!("Windows kept the token back: {error}")),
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
        let client = Client::new(&self.hub.read(cx).settings.strata_url, &token);
        let trial = client.clone();
        self.problem = None;
        self.saving = true;
        cx.notify();
        let trying = cx.background_spawn(async move { trial.notes() });
        self._loading = Some(cx.spawn_in(window, async move |this, cx| {
            let result = trying.await;
            this.update_in(cx, |this, window, cx| {
                this.saving = false;
                match result {
                    Ok(notes) => {
                        if let Err(error) = credentials::write(CREDENTIAL, &token) {
                            this.problem =
                                Some(format!("Windows could not keep the token: {error}"));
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
        self.client = None;
        self.editing = None;
        self.notes.clear();
        self.todos.clear();
        self.loaded = false;
        cx.notify();
    }

    pub fn connected(&self) -> bool {
        self.client.is_some()
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let view = self.view;
        let loading = cx.background_spawn(async move {
            match view {
                View::Notes => client.notes().map(|notes| (Some(notes), None)),
                View::Todos => client.tasks().map(|todos| (None, Some(todos))),
            }
        });
        self._loading = Some(cx.spawn(async move |this, cx| {
            let result = loading.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok((notes, todos)) => {
                        this.notes = notes.unwrap_or(std::mem::take(&mut this.notes));
                        this.todos = todos.unwrap_or(std::mem::take(&mut this.todos));
                        this.loaded = true;
                        this.problem = None;
                    }
                    Err(Problem::SignedOut) => {
                        this.client = None;
                        this.problem = Some(Problem::SignedOut.to_string());
                    }
                    Err(problem) => this.problem = Some(problem.to_string()),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    pub fn write(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.save(cx);
        self.view = View::Notes;
        self.editing = Some(Editing {
            note: None,
            saved: String::new(),
            problem: None,
        });
        self.text.update(cx, |state, cx| {
            state.set_value(text.to_owned(), window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    fn edit(&mut self, note: Note, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self._loading = Some(cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let note = client.note(&note.id)?;
                    let text = client.text(&note.id)?;
                    Ok::<_, Problem>((note, text))
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                match result {
                    Ok((note, text)) => {
                        this.editing = Some(Editing {
                            note: Some(note),
                            saved: text.clone(),
                            problem: None,
                        });
                        this.text.update(cx, |state, cx| {
                            state.set_value(text, window, cx);
                            state.focus(window, cx);
                        });
                    }
                    Err(problem) => this.problem = Some(problem.to_string()),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn save_soon(&mut self, cx: &mut Context<Self>) {
        self._waiting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_AFTER).await;
            this.update(cx, |this, cx| this.save(cx)).ok();
        }));
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let text = self.text.read(cx).value().to_string();
        let (Some(client), Some(editing), false) =
            (self.client.clone(), self.editing.as_mut(), self.saving)
        else {
            return;
        };
        if text == editing.saved || text.trim().is_empty() || editing.problem.is_some() {
            return;
        }
        let note = editing.note.clone();
        let editing_id = note.as_ref().map(|note| note.id.clone());
        self.saving = true;
        cx.notify();
        let sent = text.clone();
        let saving = cx.background_spawn(async move {
            match note {
                Some(note) => client.save_note(&note, &sent),
                None => client.create_note(&sent),
            }
        });
        self._saving =
            Some(cx.spawn(async move |this, cx| {
                let result = saving.await;
                this.update(cx, |this, cx| {
                    this.saving = false;
                    match result {
                        Ok(note) => {
                            this.notes.retain(|known| known.id != note.id);
                            this.notes.insert(0, note.clone());
                            if let Some(editing) = this.editing.as_mut().filter(|e| {
                                e.note.as_ref().map(|note| &note.id) == editing_id.as_ref()
                            }) {
                                editing.note = Some(note);
                                editing.saved = text;
                                if this.text.read(cx).value()
                                    != this.editing.as_ref().map_or("", |e| &e.saved)
                                {
                                    this.save_soon(cx);
                                }
                            }
                        }
                        Err(problem) => {
                            if let Some(editing) = &mut this.editing {
                                editing.problem = Some(problem.to_string());
                            }
                        }
                    }
                    cx.notify();
                })
                .ok();
            }));
    }

    fn close_note(&mut self, cx: &mut Context<Self>) {
        self.save(cx);
        self.editing = None;
        cx.notify();
    }

    fn trash(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.editing = None;
        self.notes.retain(|note| note.id != id);
        cx.notify();
        let trashing = cx.background_spawn(async move { client.trash(&id) });
        self._loading = Some(cx.spawn(async move |this, cx| {
            let result = trashing.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(()) => this
                        .hub
                        .update(cx, |hub, cx| hub.say("Moved to Strata's trash", cx)),
                    Err(problem) => this.problem = Some(problem.to_string()),
                }
                this.refresh(cx);
            })
            .ok();
        }));
    }

    fn add_todo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.todo.read(cx).value().trim().to_owned();
        let Some(client) = self.client.clone().filter(|_| !title.is_empty()) else {
            return;
        };
        self.todo
            .update(cx, |state, cx| state.set_value("", window, cx));
        let adding = cx.background_spawn(async move { client.create_task(&title) });
        self._saving = Some(cx.spawn(async move |this, cx| {
            let result = adding.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(todo) => this.todos.push(todo),
                    Err(problem) => this.problem = Some(problem.to_string()),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn finish_todo(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.todos.retain(|todo| todo.id != id);
        cx.notify();
        let finishing = cx.background_spawn(async move { client.complete_task(&id) });
        cx.spawn(async move |this, cx| {
            if let Err(problem) = finishing.await {
                this.update(cx, |this, cx| {
                    this.refresh(cx);
                    this.problem = Some(problem.to_string());
                })
                .ok();
            }
        })
        .detach();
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
            .child(div().text_size(px(12.5)).text_color(ink.muted).child(
                "Create an access token in Strata with items:read, items:write, \
                         spaces:read and account:read, then paste it here. Windows keeps it in \
                         Credential Manager.",
            ))
            .child(Input::new(&self.token).small())
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("connect")
                            .primary()
                            .small()
                            .label("Connect")
                            .loading(self.saving)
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

    fn editor(&self, editing: &Editing, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let note = editing.note.clone();
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .px_2()
                    .pb_1()
                    .child(
                        tool("back", IconName::ArrowLeft, "All notes")
                            .on_click(cx.listener(|this, _, _, cx| this.close_note(cx))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .px_1()
                            .text_size(px(11.5))
                            .text_color(ink.muted)
                            .child(if self.saving {
                                "Saving"
                            } else if self.text.read(cx).value() == editing.saved.as_str()
                                && note.is_some()
                            {
                                "Saved"
                            } else {
                                "Not saved yet"
                            }),
                    )
                    .when_some(note, |this, note| {
                        let (slug, id) = (note.slug.clone(), note.id);
                        this.child(
                            tool("open-note", IconName::ExternalLink, "Open in Strata").on_click(
                                cx.listener(move |this, _, _, cx| {
                                    let page = format!("/pages/{slug}");
                                    this.hub
                                        .update(cx, |hub, cx| hub.open(Open::StrataPage(page), cx));
                                }),
                            ),
                        )
                        .child(
                            tool("trash-note", IconName::Trash, "Move to trash").on_click(
                                cx.listener(move |this, _, _, cx| this.trash(id.clone(), cx)),
                            ),
                        )
                    }),
            )
            .when_some(editing.problem.clone(), |this, problem| {
                let id = editing.note.clone();
                this.child(
                    v_flex()
                        .mx_3()
                        .mb_2()
                        .p_2()
                        .gap_2()
                        .rounded(px(6.))
                        .bg(ink.raised)
                        .text_size(px(12.))
                        .child(problem)
                        .when_some(id, |this, note| {
                            this.child(
                                Button::new("reload-note")
                                    .xsmall()
                                    .label("Reload note")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.edit(note.clone(), window, cx);
                                    })),
                            )
                        }),
                )
            })
            .child(
                div().flex_1().min_h_0().px_2().pb_2().child(
                    Textarea::new(&self.text)
                        .appearance(false)
                        .h(relative(1.))
                        .text_size(px(13.)),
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
                .px_2()
                .h(px(24.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .cursor_pointer()
                .text_size(px(13.))
                .font_semibold()
                .text_color(if on { ink.text } else { ink.muted })
                .when(on, |this| this.bg(ink.overlay))
                .hover(|style| style.text_color(ink.text))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.view = view;
                    this.close_note(cx);
                    this.refresh(cx);
                }))
        };
        v_flex()
            .size_full()
            .bg(ink.surface)
            .child(
                h_flex()
                    .h(px(40.))
                    .flex_shrink_0()
                    .px_2()
                    .gap_1()
                    .child(switch("Notes", View::Notes, cx))
                    .child(switch("To-dos", View::Todos, cx))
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
                    return this.child(self.sign_in(cx));
                }
                if let Some(editing) = &self.editing {
                    return this.child(self.editor(editing, cx));
                }
                match self.view {
                    View::Notes if self.notes.is_empty() && self.loaded => this.child(empty(
                        IconName::NotebookPen,
                        "No quick notes",
                        "Notes you write here appear in Strata's quick notes.",
                        None,
                        cx,
                    )),
                    View::Notes => this.child(
                        v_flex()
                            .id("notes")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .children(self.notes.iter().enumerate().map(|(index, note)| {
                                let opened = note.clone();
                                row(("note", index), false, cx)
                                    .h(px(34.))
                                    .cursor_pointer()
                                    .text_size(px(13.))
                                    .child(div().flex_1().min_w_0().truncate().child(
                                        if note.title.is_empty() {
                                            "Untitled".to_owned()
                                        } else {
                                            note.title.clone()
                                        },
                                    ))
                                    .when(note.pinned_at.is_some(), |this| {
                                        this.child(icon(IconName::Pin, 12.).text_color(ink.muted))
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.edit(opened.clone(), window, cx);
                                    }))
                            })),
                    ),
                    View::Todos => this
                        .child(div().px_3().pb_2().child(Input::new(&self.todo).small()))
                        .child(
                            v_flex()
                                .id("todos")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .children(self.todos.iter().enumerate().map(|(index, todo)| {
                                    let id = todo.id.clone();
                                    row(("todo", index), false, cx)
                                        .min_h(px(34.))
                                        .py_1p5()
                                        .text_size(px(13.))
                                        .child(
                                            div()
                                                .id(("finish", index))
                                                .size(px(15.))
                                                .flex_shrink_0()
                                                .rounded(px(4.))
                                                .border_1()
                                                .border_color(ink.muted)
                                                .cursor_pointer()
                                                .hover(|style| style.bg(ink.overlay))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.finish_todo(id.clone(), cx);
                                                })),
                                        )
                                        .child(div().flex_1().min_w_0().child(todo.title.clone()))
                                        .when_some(todo.due_date.clone(), |this, due| {
                                            this.child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .text_color(ink.muted)
                                                    .child(
                                                        due.chars().take(10).collect::<String>(),
                                                    ),
                                            )
                                        })
                                })),
                        ),
                }
            })
    }
}
