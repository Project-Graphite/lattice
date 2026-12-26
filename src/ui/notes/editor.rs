use super::lists::as_page;
use super::{Editing, NotesPanel, SAVE_AFTER, Sending, View};
use crate::strata::{Note, Problem};
use crate::theme::{corner, ink};
use crate::ui::parts::{HubExt, quiet, small_button, spawn_then};
use crate::ui::{Open, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::{Selectable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

fn copy_away(text: String, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
}

fn joined(copied: &[(u64, String)]) -> String {
    copied
        .iter()
        .map(|(_, text)| text.as_str())
        .collect::<Vec<_>>()
        .join("\n\n")
}

impl Editing {
    pub(super) fn unsaved(&self, text: &str) -> bool {
        text != self.saved && !text.trim().is_empty()
    }
}

impl NotesPanel {
    pub fn write(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.leave(cx);
        self.view = View::Notes;
        let draft = Editing {
            note: None,
            saved: String::new(),
            problem: None,
            page: false,
            locked: false,
        };
        self.fill(draft, text.to_owned(), window, cx);
        self.save_soon(cx);
        cx.notify();
    }

    fn fill(
        &mut self,
        editing: Editing,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let locked = editing.locked;
        self.editing = Some(editing);
        self.text.update(cx, |state, cx| {
            state.set_value(text, window, cx);
            if !locked {
                state.focus(window, cx);
            }
        });
    }

    pub(super) fn edit(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.leave(cx);
        self.editing = None;
        let turn = self.turn;
        if let Some(sending) = self
            .sending
            .as_mut()
            .filter(|sending| sending.note.as_ref().is_some_and(|note| note.id == id))
        {
            sending.turn = turn;
            let editing = Editing {
                note: sending.note.clone(),
                saved: sending.saved.clone(),
                problem: None,
                page: sending.page,
                locked: false,
            };
            let text = sending.text.clone();
            self.fill(editing, text, window, cx);
            cx.notify();
            return;
        }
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
                let page = !note.quick;
                let editing = Editing {
                    locked: page || this.written.get(&note.id) != Some(&note.updated_at),
                    note: Some(note),
                    saved: text.clone(),
                    problem: None,
                    page,
                };
                this.fill(editing, text, window, cx);
            },
            window,
            cx,
        );
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        self.held = None;
        let text = self.text.read(cx).value().to_string();
        if let Some(editing) = self
            .editing
            .as_ref()
            .filter(|editing| editing.unsaved(&text))
        {
            if !editing.page && editing.problem.is_none() && self.sending.is_none() {
                self.save(cx);
            } else {
                if self.sending.is_some() {
                    self.copied.push((self.turn, text));
                    copy_away(joined(&self.copied), cx);
                } else {
                    copy_away(text, cx);
                }
                self.hub.say("Your unsaved text is on the clipboard", cx);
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
        let (Some(client), Some(editing), None) = (
            self.client.clone(),
            self.editing.as_ref(),
            self.sending.as_ref(),
        ) else {
            return;
        };
        if !editing.unsaved(&text)
            || editing.problem.is_some()
            || editing.locked
            || self.held == Some(self.turn)
        {
            return;
        }
        let (note, page, before) = (editing.note.clone(), editing.page, editing.saved.clone());
        self.sending = Some(Sending {
            turn: self.turn,
            page,
            note: note.clone(),
            saved: before.clone(),
            text: text.clone(),
        });
        cx.notify();
        let saving = async move {
            match note {
                Some(note) if page => client.save_page(&note, &text),
                Some(note) => client.save_note(&note, &before, &text),
                None => client.create_note(&text),
            }
        };
        self._saving = Some(spawn_then(cx, saving, |this, result, cx| {
            let Some(Sending {
                turn, page, text, ..
            }) = this.sending.take()
            else {
                return;
            };
            let mut copied = std::mem::take(&mut this.copied);
            let still_open = this.turn == turn;
            match result {
                Ok(note) => {
                    if !page {
                        this.notes.retain(|known| known.id != note.id);
                        this.notes.insert(0, note.clone());
                        this.remember_written(&note, cx);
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
                        if !copied.iter().any(|(newer, _)| *newer == turn) {
                            copied.insert(0, (turn, text));
                        }
                        copy_away(joined(&copied), cx);
                        this.hub
                            .fail(format!("{problem}. Your text is on the clipboard"), cx);
                        this.save_soon(cx);
                    }
                },
            }
            cx.notify();
        }));
    }

    fn try_again(&mut self, cx: &mut Context<Self>) {
        if let Some(editing) = &mut self.editing {
            editing.problem = None;
        }
        self.save(cx);
        cx.notify();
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
                this.hub.say("Moved to Strata's trash", cx);
                this.refresh(cx);
            },
            window,
            cx,
        );
    }

    fn conflict(&self, problem: &Problem, cx: &mut Context<Self>) -> Div {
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
            .rounded(corner(6.))
            .bg(ink.raised)
            .text_size(px(12.))
            .child(problem.to_string())
            .map(|this| match id {
                None => this.child(
                    h_flex().child(
                        small_button("retry-note", "Try again")
                            .on_click(cx.listener(|this, _, _, cx| this.try_again(cx))),
                    ),
                ),
                Some(id) => this.child(
                    h_flex()
                        .gap_2()
                        .child(
                            small_button("reload-note", "Load theirs")
                                .tooltip("Your text goes to the clipboard")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.edit(id.clone(), window, cx);
                                })),
                        )
                        .child(small_button("keep-mine", "Save mine").on_click(cx.listener(
                            |this, _, window, cx| {
                                this.keep_mine(window, cx);
                            },
                        ))),
                ),
            })
    }

    pub(super) fn editor(&self, editing: &Editing, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let page = editing.page;
        let text = self.text.read(cx).value();
        let state = if self.sending.is_some() {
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
                    .child(quiet(11.5, state, cx).flex_1().px_1().truncate())
                    .when(page && !editing.locked, |this| {
                        this.child(
                            small_button("save-page", "Save")
                                .primary()
                                .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                        )
                    })
                    .when_some(editing.note.as_ref(), |this, note| {
                        let shown = as_page(note, !page);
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
                                    this.hub.open(Open::StrataPage(address.clone()), cx);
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
                        this.child(small_button("as-todo", "Make it a to-do").on_click(
                            cx.listener(|this, _, window, cx| {
                                this.draft_as_todo(window, cx);
                            }),
                        ))
                    }),
            )
            .when_some(editing.problem.clone(), |this, problem| {
                this.child(self.conflict(&problem, cx))
            })
            .when(editing.locked, |this| {
                this.child(
                    v_flex()
                        .mx_3()
                        .mb_2()
                        .p_2()
                        .gap_2()
                        .rounded(corner(6.))
                        .bg(ink.raised)
                        .text_size(px(12.))
                        .child(format!(
                            "Only the text is shown here. Strata keeps the {}'s formatting, images \
                             and tables when you save.",
                            if page { "page" } else { "note" }
                        ))
                        .child(h_flex().child(
                            small_button("unlock-page", "Edit as text").on_click(cx.listener(
                                |this, _, window, cx| {
                                    if let Some(editing) = &mut this.editing {
                                        editing.locked = false;
                                        this.text.update(cx, |state, cx| state.focus(window, cx));
                                        cx.notify();
                                    }
                                },
                            )),
                        )),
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
    use super::super::Here;
    use super::*;
    use crate::custom::Custom;
    use crate::settings::{Settings, State};
    use crate::strata::Client;
    use crate::theme;
    use crate::ui::desk::Desk;
    use crate::ui::{Hub, Paths};
    use gpui_kit::TestAppContext;
    use gpui_kit::component::Root;
    use gpui_kit::component::input::InputEvent;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::prelude::v1::test;
    use std::sync::mpsc;

    const QUICK: &str =
        r#"{"id":"n0","slug":"n0","title":"T","updatedAt":"1","quick":true,"text":"body"}"#;

    fn strata_answering(
        answer: impl Fn(usize) -> (u16, String) + Send + 'static,
    ) -> (String, mpsc::Receiver<(String, String)>) {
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
                let asked = first.rsplit_once(' ').unwrap().0.to_owned();
                let told = tell.send((asked, String::from_utf8(body).unwrap()));
                let (status, answer) = answer(at);
                write!(
                    stream.get_mut(),
                    "HTTP/1.1 {status} X\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{answer}",
                    answer.len()
                )
                .unwrap();
                if told.is_err() {
                    break;
                }
            }
        });
        (address, told)
    }

    fn strata_that_keeps_everything() -> (String, mpsc::Receiver<(String, String)>) {
        strata_answering(|at| {
            (
                200,
                format!(r#"{{"id":"n{at}","slug":"n{at}","title":"T","updatedAt":"1"}}"#),
            )
        })
    }

    fn opened<'a>(
        name: &str,
        address: &str,
        cx: &'a mut TestAppContext,
    ) -> (Entity<NotesPanel>, &'a mut VisualTestContext, PathBuf) {
        cx.executor().allow_parking();
        let folder =
            std::env::temp_dir().join(format!("lattice-notes-{name}-{}", std::process::id()));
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
            let desk = cx.new(|_| Desk::new(hub));
            let view = cx.new(|cx| NotesPanel::new(desk, window, cx));
            panel = Some(view.clone());
            Root::new(view, window, cx)
        });
        let panel = panel.unwrap();
        window.run_until_parked();
        panel.update(window, |panel, _| {
            panel.client = Some(Client::new(address, "made-up"));
        });
        (panel, window, folder)
    }

    fn closed(panel: Entity<NotesPanel>, window: &mut VisualTestContext, folder: PathBuf) {
        drop(panel);
        window.update(|window, _| window.remove_window());
        window.run_until_parked();
        let started = std::time::Instant::now();
        while std::fs::remove_dir_all(&folder).is_err() {
            assert!(started.elapsed() < std::time::Duration::from_secs(10));
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    fn typed(panel: &NotesPanel, text: &str, window: &mut Window, cx: &mut Context<NotesPanel>) {
        panel
            .text
            .update(cx, |state, cx| state.set_value(text.to_owned(), window, cx));
    }

    #[gpui_kit::test]
    fn a_second_new_note_never_lands_in_the_first(cx: &mut TestAppContext) {
        let (address, told) = strata_that_keeps_everything();
        let (panel, window, folder) = opened("second", &address, cx);
        panel.update_in(window, |panel, window, cx| {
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
        closed(panel, window, folder);
    }

    #[gpui_kit::test]
    fn a_new_note_whose_first_save_failed_can_be_tried_again(cx: &mut TestAppContext) {
        let (address, _told) =
            strata_answering(|at| (if at == 0 { 500 } else { 200 }, QUICK.to_owned()));
        let (panel, window, folder) = opened("retry", &address, cx);
        panel.update_in(window, |panel, window, cx| {
            panel.write("first", window, cx);
        });
        window.executor().advance_clock(SAVE_AFTER * 2);
        window.run_until_parked();
        panel.update(window, |panel, cx| {
            assert!(panel.editing.as_ref().unwrap().problem.is_some());
            assert!(panel.unsaved(cx));
            panel.try_again(cx);
        });
        window.run_until_parked();
        panel.update(window, |panel, cx| {
            assert!(panel.editing.as_ref().unwrap().note.is_some());
            assert!(!panel.unsaved(cx));
        });
        closed(panel, window, folder);
    }

    #[gpui_kit::test]
    fn newer_text_stays_on_the_clipboard_when_an_older_save_fails(cx: &mut TestAppContext) {
        let (address, _told) = strata_answering(|_| (500, "{}".to_owned()));
        let (panel, window, folder) = opened("clipboard", &address, cx);
        panel.update_in(window, |panel, window, cx| {
            panel.write("first", window, cx);
            panel.save(cx);
            typed(panel, "first and more", window, cx);
            panel.close_note(cx);
        });
        window.run_until_parked();
        let kept = window.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
        assert_eq!(kept.as_deref(), Some("first and more"));
        closed(panel, window, folder);
    }

    #[gpui_kit::test]
    fn a_note_reopened_while_saving_shows_what_was_sent(cx: &mut TestAppContext) {
        let (address, _told) = strata_answering(|_| (200, QUICK.to_owned()));
        let (panel, window, folder) = opened("reopen", &address, cx);
        panel.update_in(window, |panel, window, cx| {
            panel.write("first", window, cx);
            panel.save(cx);
        });
        window.run_until_parked();
        panel.update_in(window, |panel, window, cx| {
            typed(panel, "first and more", window, cx);
            panel.save(cx);
            panel.close_note(cx);
            panel.edit("n0".to_owned(), window, cx);
            assert!(panel.editing.is_some());
            assert_eq!(panel.text.read(cx).value().as_ref(), "first and more");
        });
        window.run_until_parked();
        panel.update(window, |panel, cx| assert!(!panel.unsaved(cx)));
        closed(panel, window, folder);
    }

    #[gpui_kit::test]
    fn only_quick_notes_lattice_wrote_open_for_editing(cx: &mut TestAppContext) {
        let (address, _told) = strata_answering(|_| (200, QUICK.to_owned()));
        let (panel, window, folder) = opened("locked", &address, cx);
        for wrote in [false, true] {
            panel.update_in(window, |panel, window, cx| {
                if wrote {
                    panel.written.insert("n0".to_owned(), "1".to_owned());
                }
                panel.edit("n0".to_owned(), window, cx);
            });
            window.run_until_parked();
            panel.update(window, |panel, _| {
                let editing = panel.editing.as_ref().unwrap();
                assert!(!editing.page);
                assert_eq!(editing.locked, !wrote);
            });
        }
        closed(panel, window, folder);
    }

    #[gpui_kit::test]
    fn leaving_the_text_saves_a_note_but_never_a_page(cx: &mut TestAppContext) {
        let (address, _told) = strata_answering(|_| (200, QUICK.to_owned()));
        let (panel, window, folder) = opened("blur", &address, cx);
        for page in [true, false] {
            panel.update_in(window, |panel, window, cx| {
                panel.editing = Some(Editing {
                    note: Some(serde_json::from_str(QUICK).unwrap()),
                    saved: String::new(),
                    problem: None,
                    page,
                    locked: false,
                });
                typed(panel, "typed", window, cx);
                panel.text.update(cx, |_, cx| cx.emit(InputEvent::Blur));
            });
            panel.update(window, |panel, _| {
                assert_eq!(panel.sending.is_some(), !page);
            });
        }
        window.run_until_parked();
        closed(panel, window, folder);
    }

    #[gpui_kit::test]
    fn a_note_still_being_written_is_saved_when_strata_is_disconnected(cx: &mut TestAppContext) {
        let (address, told) = strata_that_keeps_everything();
        let (panel, window, folder) = opened("disconnected", &address, cx);
        panel.update_in(window, |panel, window, cx| {
            panel.write("first", window, cx);
            panel.forget(cx);
            assert!(panel.editing.is_none() && !panel.connected());
        });
        window.run_until_parked();
        let saved = told.try_iter().collect::<Vec<_>>();
        assert_eq!(saved.len(), 1, "{saved:?}");
        assert!(saved[0].1.contains(r#""text":"first""#));
        closed(panel, window, folder);
    }

    #[gpui_kit::test]
    fn what_each_window_keeps_with_a_file_stays_and_shows_in_the_others(cx: &mut TestAppContext) {
        let (address, _told) = strata_that_keeps_everything();
        let (panel, window, folder) = opened("windows", &address, cx);
        let desk = panel.read_with(window, |panel, _| panel.desk.clone());
        let other = window.update(|window, cx| cx.new(|cx| NotesPanel::new(desk, window, cx)));
        for (panel, id) in [(&panel, "gate"), (&other, "quince")] {
            panel.update(window, |panel, cx| {
                panel.tab = Some(Here {
                    key: "file:plan.md".to_owned(),
                    what: "file",
                    name: "plan.md".to_owned(),
                });
                let note = serde_json::from_str::<Note>(&QUICK.replace("n0", id)).unwrap();
                panel.keep_here(&as_page(&note, true), cx);
            });
        }
        window.run_until_parked();
        for panel in [&panel, &other] {
            panel.read_with(window, |panel, _| {
                let mut kept = panel.pins["file:plan.md"]
                    .iter()
                    .map(|page| page.id.as_str())
                    .collect::<Vec<_>>();
                kept.sort_unstable();
                assert_eq!(kept, ["gate", "quince"]);
            });
        }
        drop(other);
        closed(panel, window, folder);
    }

    #[gpui_kit::test]
    fn a_draft_stays_when_it_cannot_be_made_a_to_do(cx: &mut TestAppContext) {
        let (address, _told) = strata_answering(|_| (500, "{}".to_owned()));
        let (panel, window, folder) = opened("todo", &address, cx);
        panel.update_in(window, |panel, window, cx| {
            panel.write("first", window, cx);
            panel.draft_as_todo(window, cx);
        });
        window.run_until_parked();
        panel.update(window, |panel, cx| {
            assert!(panel.editing.is_some());
            assert_eq!(panel.text.read(cx).value().as_ref(), "first");
            assert!(panel.unsaved(cx));
        });
        closed(panel, window, folder);
    }
}
