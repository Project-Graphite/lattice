use super::{Editing, NotesPanel, SAVE_AFTER, View};
use crate::strata::{Note, Page, Problem};
use crate::theme::ink;
use crate::ui::{Open, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::{Selectable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

fn copy_away(text: String, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
}

impl Editing {
    fn unsaved(&self, text: &str) -> bool {
        text != self.saved && !text.trim().is_empty()
    }

    fn shown_as_page(&self) -> Option<Page> {
        let note = self.note.as_ref()?;
        Some(Page {
            id: note.id.clone(),
            slug: Some(note.slug.clone()),
            title: note.title.clone(),
            kind: "note".to_owned(),
            quick: !self.page,
            has_children: false,
            space_name: None,
        })
    }
}

impl NotesPanel {
    pub fn write(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.leave(cx);
        self.view = View::Notes;
        self.editing = Some(Editing {
            note: None,
            saved: String::new(),
            problem: None,
            page: false,
            locked: false,
        });
        self.text.update(cx, |state, cx| {
            state.set_value(text.to_owned(), window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    pub(super) fn edit(
        &mut self,
        id: String,
        page: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave(cx);
        self.editing = None;
        let turn = self.turn;
        self.ask(
            move |client| {
                let note = client.note(&id)?;
                let text = client.text(&id)?;
                Ok((note, text))
            },
            move |this, (note, text): (Note, String), window, cx| {
                if this.turn != turn {
                    return;
                }
                this.editing = Some(Editing {
                    note: Some(note),
                    saved: text.clone(),
                    problem: None,
                    page,
                    locked: page,
                });
                this.text.update(cx, |state, cx| {
                    state.set_value(text, window, cx);
                    if !page {
                        state.focus(window, cx);
                    }
                });
            },
            window,
            cx,
        );
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        let text = self.text.read(cx).value().to_string();
        if let Some(editing) = self
            .editing
            .as_ref()
            .filter(|editing| editing.unsaved(&text))
        {
            if !editing.page && editing.problem.is_none() && !self.saving {
                self.save(cx);
            } else {
                copy_away(text, cx);
                self.hub.update(cx, |hub, cx| {
                    hub.say("Your unsaved text is on the clipboard", cx)
                });
            }
        }
        self.turn += 1;
    }

    pub(super) fn close_note(&mut self, cx: &mut Context<Self>) {
        self.leave(cx);
        self.editing = None;
        cx.notify();
    }

    pub(super) fn save_soon(&mut self, cx: &mut Context<Self>) {
        if self.editing.as_ref().is_none_or(|editing| editing.page) {
            cx.notify();
            return;
        }
        self._waiting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_AFTER).await;
            this.update(cx, |this, cx| {
                if this.editing.as_ref().is_some_and(|editing| !editing.page) {
                    this.save(cx);
                }
            })
            .ok();
        }));
    }

    pub(super) fn save(&mut self, cx: &mut Context<Self>) {
        let text = self.text.read(cx).value().to_string();
        let (Some(client), Some(editing), false) =
            (self.client.clone(), self.editing.as_ref(), self.saving)
        else {
            return;
        };
        if !editing.unsaved(&text) || editing.problem.is_some() || editing.locked {
            return;
        }
        let (note, page, turn) = (editing.note.clone(), editing.page, self.turn);
        self.saving = true;
        cx.notify();
        let sent = text.clone();
        let saving = cx.background_spawn(async move {
            match note {
                Some(note) if page => client.save_page(&note, &sent),
                Some(note) => client.save_note(&note, &sent),
                None => client.create_note(&sent),
            }
        });
        self._saving = Some(cx.spawn(async move |this, cx| {
            let result = saving.await;
            this.update(cx, |this, cx| {
                this.saving = false;
                let still_open = this.turn == turn;
                match result {
                    Ok(note) => {
                        if !page {
                            this.notes.retain(|known| known.id != note.id);
                            this.notes.insert(0, note.clone());
                        }
                        if let Some(editing) = this.editing.as_mut().filter(|_| still_open) {
                            editing.note = Some(note);
                            editing.saved = text;
                        }
                        this.save_soon(cx);
                    }
                    Err(problem) => match this.editing.as_mut().filter(|_| still_open) {
                        Some(editing) => editing.problem = Some(problem),
                        None => {
                            copy_away(text, cx);
                            this.hub.update(cx, |hub, cx| {
                                hub.fail(format!("{problem}. Your text is on the clipboard"), cx)
                            });
                        }
                    },
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn keep_mine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self
            .editing
            .as_ref()
            .and_then(|editing| editing.note.as_ref())
            .map(|note| note.id.clone())
        else {
            return;
        };
        let turn = self.turn;
        self.ask(
            move |client| client.note(&id),
            move |this, note, _, cx| {
                if let Some(editing) = this.editing.as_mut().filter(|_| this.turn == turn) {
                    editing.note = Some(note);
                    editing.problem = None;
                    this.save(cx);
                }
            },
            window,
            cx,
        );
    }

    fn trash(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.editing = None;
        self.notes.retain(|note| note.id != id);
        cx.notify();
        self.ask(
            move |client| client.trash(&id),
            |this, (), _, cx| {
                this.hub
                    .update(cx, |hub, cx| hub.say("Moved to Strata's trash", cx));
                this.refresh(cx);
            },
            window,
            cx,
        );
    }

    fn conflict(&self, problem: &Problem, page: bool, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let id = self
            .editing
            .as_ref()
            .and_then(|editing| editing.note.as_ref())
            .map(|note| note.id.clone());
        v_flex()
            .mx_3()
            .mb_2()
            .p_2()
            .gap_2()
            .rounded(px(6.))
            .bg(ink.raised)
            .text_size(px(12.))
            .child(problem.to_string())
            .when_some(id, |this, id| {
                this.child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("reload-note")
                                .xsmall()
                                .label("Load theirs")
                                .tooltip("Your text goes to the clipboard")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.edit(id.clone(), page, window, cx);
                                })),
                        )
                        .child(
                            Button::new("keep-mine")
                                .xsmall()
                                .label("Save mine")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.keep_mine(window, cx);
                                })),
                        ),
                )
            })
    }

    pub(super) fn editor(&self, editing: &Editing, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let page = editing.page;
        let text = self.text.read(cx).value();
        let state = if self.saving {
            "Saving"
        } else if editing.note.is_some() && text.as_ref() == editing.saved {
            if editing.locked { "Read only" } else { "Saved" }
        } else {
            "Not saved yet"
        };
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .px_2()
                    .pb_1()
                    .gap_0p5()
                    .child(
                        tool("back", IconName::ArrowLeft, "Back to the list")
                            .on_click(cx.listener(|this, _, _, cx| this.close_note(cx))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .px_1()
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(ink.muted)
                            .child(state),
                    )
                    .when(page && !editing.locked, |this| {
                        this.child(
                            Button::new("save-page")
                                .xsmall()
                                .primary()
                                .label("Save")
                                .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                        )
                    })
                    .when_some(editing.shown_as_page(), |this, shown| {
                        let (address, id) = (shown.address(), shown.id.clone());
                        let kept = self.kept_with().is_some_and(|here| {
                            self.pins
                                .get(&here.key)
                                .is_some_and(|pins| pins.iter().any(|pin| pin.id == id))
                        });
                        this.when_some(self.kept_with(), |this, here| {
                            this.child(
                                tool(
                                    "keep-here",
                                    IconName::Pin,
                                    match here.what {
                                        "session" => "Keep with this session",
                                        "file" => "Keep with this file",
                                        _ => "Keep with this folder",
                                    },
                                )
                                .selected(kept)
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.keep_here(&shown, cx)),
                                ),
                            )
                        })
                        .child(
                            tool("open-note", IconName::ExternalLink, "Open in Strata").on_click(
                                cx.listener(move |this, _, _, cx| {
                                    let page = address.clone();
                                    this.hub
                                        .update(cx, |hub, cx| hub.open(Open::StrataPage(page), cx));
                                }),
                            ),
                        )
                        .when(!page, |this| {
                            this.child(
                                tool("trash-note", IconName::Trash, "Move to trash").on_click(
                                    cx.listener(move |this, _, window, cx| {
                                        this.trash(id.clone(), window, cx)
                                    }),
                                ),
                            )
                        })
                    })
                    .when(editing.note.is_none(), |this| {
                        this.child(
                            Button::new("as-todo")
                                .xsmall()
                                .label("Make it a to-do")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.draft_as_todo(window, cx);
                                })),
                        )
                    }),
            )
            .when_some(editing.problem.clone(), |this, problem| {
                this.child(self.conflict(&problem, page, cx))
            })
            .when(editing.locked, |this| {
                this.child(
                    v_flex()
                        .mx_3()
                        .mb_2()
                        .p_2()
                        .gap_2()
                        .rounded(px(6.))
                        .bg(ink.raised)
                        .text_size(px(12.))
                        .child(
                            "Saving from here keeps only the text: formatting, images and tables \
                             are dropped. Strata keeps the earlier version in the page's history.",
                        )
                        .child(
                            h_flex().child(
                                Button::new("unlock-page")
                                    .xsmall()
                                    .label("Edit as text")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if let Some(editing) = &mut this.editing {
                                            editing.locked = false;
                                            this.text
                                                .update(cx, |state, cx| state.focus(window, cx));
                                            cx.notify();
                                        }
                                    })),
                            ),
                        ),
                )
            })
            .child(
                div().flex_1().min_h_0().px_2().pb_2().child(
                    Textarea::new(&self.text)
                        .appearance(false)
                        .disabled(editing.locked)
                        .h(relative(1.))
                        .text_size(px(13.)),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::custom::Custom;
    use crate::settings::{Settings, State};
    use crate::strata::Client;
    use crate::theme;
    use crate::ui::{Hub, Paths};
    use gpui_kit::TestAppContext;
    use gpui_kit::component::Root;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::prelude::v1::test;
    use std::sync::mpsc;

    fn strata_that_keeps_everything() -> (String, mpsc::Receiver<(String, String)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let (tell, told) = mpsc::channel();
        std::thread::spawn(move || {
            for (at, stream) in listener.incoming().enumerate() {
                let mut stream = BufReader::new(stream.unwrap());
                let mut first = String::new();
                stream.read_line(&mut first).unwrap();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    stream.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(found) = line.to_lowercase().strip_prefix("content-length:") {
                        length = found.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                stream.read_exact(&mut body).unwrap();
                let note =
                    format!(r#"{{"id":"n{at}","slug":"n{at}","title":"T","updatedAt":"1"}}"#);
                write!(
                    stream.get_mut(),
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{note}",
                    note.len()
                )
                .unwrap();
                let asked = first.rsplit_once(' ').unwrap().0.to_owned();
                if tell
                    .send((asked, String::from_utf8(body).unwrap()))
                    .is_err()
                {
                    break;
                }
            }
        });
        (address, told)
    }

    #[gpui_kit::test]
    fn a_second_new_note_never_lands_in_the_first(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let folder = std::env::temp_dir().join(format!("lattice-notes-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(Default::default(), cx);
        });
        let paths = Paths {
            home: folder.clone(),
            beacon: folder.join("beacon"),
            data: folder.clone(),
            settings: folder.join("settings.json"),
            state: folder.join("state.json"),
        };
        let mut custom = Custom::default();
        custom.off.insert("strata".to_owned());
        let settings = Settings {
            custom,
            ..Settings::default()
        };
        let mut panel = None;
        let (_, window) = cx.add_window_view(|window, cx| {
            let hub = cx.new(|cx| Hub::new(paths, settings, State::default(), false, false, cx));
            let view = cx.new(|cx| NotesPanel::new(hub, window, cx));
            panel = Some(view.clone());
            Root::new(view, window, cx)
        });
        let panel = panel.unwrap();
        let (address, told) = strata_that_keeps_everything();
        panel.update_in(window, |panel, window, cx| {
            panel.client = Some(Client::new(&address, "made-up"));
            panel.write("first", window, cx);
            panel.write("second", window, cx);
        });
        window.run_until_parked();
        window.executor().advance_clock(SAVE_AFTER * 2);
        window.run_until_parked();
        let saved = told.try_iter().collect::<Vec<_>>();
        assert_eq!(saved.len(), 2, "{saved:?}");
        for ((asked, body), text) in saved.iter().zip(["first", "second"]) {
            assert_eq!(asked, "POST /api/v1/me/notes");
            assert!(body.contains(&format!(r#""text":"{text}""#)));
        }
        drop(panel);
        window.update(|window, _| window.remove_window());
        window.run_until_parked();
        let started = std::time::Instant::now();
        while std::fs::remove_dir_all(&folder).is_err() {
            assert!(started.elapsed() < std::time::Duration::from_secs(10));
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}
