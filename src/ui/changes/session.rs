use super::{ChangesTab, What};
use crate::agents::edits::Record;
use crate::agents::review::{self, Reviewed, Step, Undone};
use crate::git::part::Place;
use crate::theme::ink;
use crate::ui::source::dialogs;
use crate::ui::source::manage::plural;
use crate::ui::{Hub, Open, ago, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::diff::{Diff, DiffAnnotation, DiffFile, DiffLinePosition, DiffSide};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{Sizable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Which {
    All,
    File(usize),
    Change(usize, usize),
}

#[derive(Default)]
pub(super) struct Session {
    title: String,
    record: Arc<Mutex<Record>>,
    since: u64,
    steps: Vec<Step>,
    files: Arc<Vec<Reviewed>>,
    lost: usize,
    patch: Option<String>,
    undone: Vec<Vec<Undone>>,
}

impl Session {
    pub fn title(&self) -> String {
        format!("Changes in {}", self.title)
    }

    pub fn paths(&self) -> impl Iterator<Item = PathBuf> {
        self.files.iter().map(|file| file.path.clone())
    }

    fn detail(&self) -> String {
        let files = plural(self.files.len(), "file");
        if self.lost == 0 {
            files
        } else {
            format!(
                "{files} · {} no longer in the files, not shown",
                plural(self.lost, "edit")
            )
        }
    }

    fn chosen(&self, which: Which) -> Vec<(usize, Option<usize>)> {
        match which {
            Which::All => (0..self.files.len()).map(|file| (file, None)).collect(),
            Which::File(file) => vec![(file, None)],
            Which::Change(file, change) => vec![(file, Some(change))],
        }
    }
}

impl ChangesTab {
    pub(super) fn look_at_session(&mut self, id: &str, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let Some(record) = hub.session(id) else {
            self.problem = Some("Lattice can't find this session any more".to_owned());
            return;
        };
        let (agent, transcript, title) = (
            record.agent,
            record.transcript.clone(),
            record.title.clone(),
        );
        let kept = hub.state.kept.get(id).cloned().unwrap_or_default();
        let session = self.session.get_or_insert_default();
        session.title = title;
        let (record, since, root) = (session.record.clone(), session.since, self.root.clone());
        let reading = cx.background_spawn(async move {
            let mut record = record.lock().unwrap_or_else(PoisonError::into_inner);
            record
                .read_on(agent, &transcript)
                .map_err(|error| format!("{}: {error}", transcript.display()))?;
            let review = review::look(&record, since, &kept, &root);
            let patch = review.files.iter().map(Reviewed::patch).collect::<String>();
            let files = DiffFile::parse(&patch).map_err(|error| error.to_string())?;
            let nothing = if record.edits.is_empty() {
                "It has not edited a file yet. Files changed by a command it ran are not recorded"
            } else {
                "Every change is kept, undone or no longer in the files"
            };
            Ok::<_, String>((review, review::steps(&record), patch, files, nothing))
        });
        self._reading = Some(cx.spawn(async move |this, cx| {
            let read = reading.await;
            this.update(cx, |this, cx| {
                match (read, &mut this.session) {
                    (Ok((review, steps, patch, files, nothing)), Some(session)) => {
                        session.files = Arc::new(review.files);
                        session.lost = review.lost;
                        session.steps = steps;
                        this.problem = files.is_empty().then(|| nothing.to_owned());
                        if session.patch.replace(patch) != session.patch {
                            this.display(files, cx);
                        }
                    }
                    (Err(problem), _) => this.problem = Some(problem),
                    _ => {}
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn keep(&mut self, which: Which, cx: &mut Context<Self>) {
        let (What::Session(id), Some(session)) = (&self.what, &self.session) else {
            return;
        };
        let (files, chosen) = (session.files.clone(), session.chosen(which));
        self.hub.update(cx, |hub, cx| {
            hub.keep_changes(
                id,
                |kept| {
                    for (file, change) in chosen {
                        match change {
                            Some(change) => kept.change(&files[file].changes[change]),
                            None => kept.file(&files[file]),
                        }
                    }
                },
                cx,
            );
        });
        self.refresh(cx);
    }

    fn undo(&mut self, which: Which, cx: &mut Context<Self>) {
        let Some(session) = &self.session else {
            return;
        };
        let (files, chosen) = (session.files.clone(), session.chosen(which));
        let data = self.hub.read(cx).paths.data.clone();
        self.change_files(
            move || {
                chosen
                    .into_iter()
                    .map(|(file, change)| files[file].undo(change, &data))
                    .collect()
            },
            |session, done| session.undone.push(done),
            cx,
        );
    }

    fn put_back(&mut self, cx: &mut Context<Self>) {
        let Some(undone) = self
            .session
            .as_mut()
            .and_then(|session| session.undone.pop())
        else {
            return;
        };
        let data = self.hub.read(cx).paths.data.clone();
        self.change_files(
            move || {
                undone
                    .into_iter()
                    .map(|undone| undone.put_back(&data).map(|()| undone))
                    .collect()
            },
            |_, _| {},
            cx,
        );
    }

    fn change_files(
        &mut self,
        change: impl FnOnce() -> Vec<Result<Undone, String>> + Send + 'static,
        then: impl FnOnce(&mut Session, Vec<Undone>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let changing = cx.background_spawn(async move { change() });
        cx.spawn(async move |this, cx| {
            let (done, failed) = changing
                .await
                .into_iter()
                .partition::<Vec<_>, _>(Result::is_ok);
            this.update(cx, |this, cx| {
                let done = done.into_iter().flatten().collect::<Vec<_>>();
                if let Some(session) = this.session.as_mut().filter(|_| !done.is_empty()) {
                    then(session, done);
                }
                if let Some(problem) = failed.into_iter().find_map(Result::err) {
                    this.hub.update(cx, |hub, cx| hub.fail(problem, cx));
                }
                this.refresh(cx);
            })
            .ok();
        })
        .detach();
    }

    fn undo_after_asking(&mut self, which: Which, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = &self.session else {
            return;
        };
        let told = match which {
            Which::File(file) => session.files[file].name.clone(),
            _ => plural(session.files.len(), "file"),
        };
        let this = cx.entity().downgrade();
        dialogs::confirm(
            "Undo these changes?",
            format!(
                "{told} goes back to how it was before this session changed it. Your own edits stay, and you can put the changes back from this tab."
            ),
            "Undo",
            move |_, cx| {
                this.update(cx, |this, cx| this.undo(which, cx)).ok();
            },
            window,
            cx,
        );
    }

    fn since(&mut self, since: u64, cx: &mut Context<Self>) {
        if let Some(session) = &mut self.session {
            session.since = since;
            self.refresh(cx);
        }
    }

    pub(super) fn session_tools(&self, cx: &mut Context<Self>) -> Option<Div> {
        let session = self.session.as_ref()?;
        let ink = ink(cx);
        let nothing = session.files.is_empty();
        let chosen = session
            .steps
            .iter()
            .find(|step| step.at_ms == session.since)
            .map_or_else(|| "Whole session".to_owned(), |step| step.title.clone());
        let (steps, since, this) = (
            session.steps.clone(),
            session.since,
            cx.entity().downgrade(),
        );
        Some(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .text_color(ink.muted)
                        .flex_shrink_0()
                        .child(session.detail()),
                )
                .child(
                    Button::new("since")
                        .outline()
                        .xsmall()
                        .max_w(px(220.))
                        .label(chosen)
                        .dropdown_caret(true)
                        .tooltip("Show what changed since one of your messages")
                        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                            let whole = (0, "Whole session".to_owned());
                            let menu = menu.max_w(px(420.)).max_h(px(420.)).scrollable(true);
                            std::iter::once(whole)
                                .chain(steps.iter().rev().map(|step| {
                                    let files = plural(step.files, "file");
                                    let told = format!(
                                        "Since \"{}\" · {files} · {}",
                                        step.title,
                                        ago(step.at_ms)
                                    );
                                    (step.at_ms, told)
                                }))
                                .fold(menu, |menu, (at_ms, told)| {
                                    let this = this.clone();
                                    menu.item(
                                        PopupMenuItem::new(told).checked(at_ms == since).on_click(
                                            move |_, _, cx| {
                                                this.update(cx, |this, cx| this.since(at_ms, cx))
                                                    .ok();
                                            },
                                        ),
                                    )
                                })
                        }),
                )
                .when(!session.undone.is_empty(), |this| {
                    this.child(
                        tool("put-back", IconName::Redo2, "Put back what you undid last")
                            .on_click(cx.listener(|this, _, _, cx| this.put_back(cx))),
                    )
                })
                .when(!nothing, |this| {
                    this.child(
                        Button::new("undo-all")
                            .outline()
                            .xsmall()
                            .label("Undo all")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.undo_after_asking(Which::All, window, cx);
                            })),
                    )
                })
                .when(!nothing && since == 0, |this| {
                    this.child(
                        Button::new("keep-all")
                            .outline()
                            .xsmall()
                            .label("Keep all")
                            .on_click(cx.listener(|this, _, _, cx| this.keep(Which::All, cx))),
                    )
                }),
        )
    }

    pub(super) fn session_diff(&self, diff: Diff, cx: &mut Context<Self>) -> Diff {
        if self.session.is_none() {
            return diff;
        }
        diff.annotations(self.session_notes())
            .render_annotation(self.session_note(cx))
            .render_header_suffix(self.session_file(cx))
    }

    fn session_notes(&self) -> Vec<DiffAnnotation> {
        let files = self.session.iter().flat_map(|session| session.files.iter());
        files
            .enumerate()
            .flat_map(|(at, file)| {
                file.changes.iter().enumerate().map(move |(nth, change)| {
                    let (side, line) = match file.place(change) {
                        Place::Old(line) => (DiffSide::Original, line),
                        Place::New(line) => (DiffSide::Modified, line),
                    };
                    DiffAnnotation::line(
                        ElementId::from(SharedString::from(format!("change-{at}-{nth}"))),
                        DiffLinePosition::new(file.name.clone(), side, line),
                    )
                })
            })
            .collect()
    }

    fn session_note(
        &self,
        cx: &mut Context<Self>,
    ) -> impl Fn(&DiffAnnotation, &mut Window, &mut App) -> Div + 'static {
        let places = self
            .session_notes()
            .into_iter()
            .zip(self.session.iter().flat_map(|session| {
                session.files.iter().enumerate().flat_map(|(at, file)| {
                    (0..file.changes.len()).map(move |nth| Which::Change(at, nth))
                })
            }))
            .map(|(note, which)| (note.id().clone(), which))
            .collect::<HashMap<_, _>>();
        let can_keep = self
            .session
            .as_ref()
            .is_some_and(|session| session.since == 0);
        let this = cx.entity().downgrade();
        move |note, _, _| {
            let Some(&which) = places.get(note.id()) else {
                return div();
            };
            let (undo, keep) = (this.clone(), this.clone());
            h_flex()
                .my(px(-8.))
                .gap_1()
                .child(
                    Button::new("undo-change")
                        .outline()
                        .xsmall()
                        .label("Undo")
                        .on_click(move |_, _, cx| {
                            undo.update(cx, |this, cx| this.undo(which, cx)).ok();
                        }),
                )
                .when(can_keep, |this| {
                    this.child(
                        Button::new("keep-change")
                            .outline()
                            .xsmall()
                            .label("Keep")
                            .on_click(move |_, _, cx| {
                                keep.update(cx, |this, cx| this.keep(which, cx)).ok();
                            }),
                    )
                })
        }
    }

    fn session_file(
        &self,
        cx: &mut Context<Self>,
    ) -> impl Fn(&DiffFile, &mut Window, &mut App) -> Div + 'static {
        let files = self
            .session
            .as_ref()
            .map(|session| session.files.clone())
            .unwrap_or_default();
        let can_keep = self
            .session
            .as_ref()
            .is_some_and(|session| session.since == 0);
        let (this, hub) = (cx.entity().downgrade(), self.hub.clone());
        move |shown, _, _| {
            let Some(at) = files.iter().position(|file| file.name == **shown.path()) else {
                return div();
            };
            let path = files[at].path.clone();
            let (hub, undo, keep) = (hub.clone(), this.clone(), this.clone());
            h_flex()
                .gap_1()
                .when(path.is_file(), |this| {
                    this.child(tool("open-file", IconName::File, "Open the file").on_click(
                        move |_, _, cx| {
                            let path = path.clone();
                            hub.update(cx, |hub, cx| hub.open(Open::File(path), cx));
                        },
                    ))
                })
                .child(
                    tool(
                        "undo-file",
                        IconName::Undo2,
                        "Undo every change in this file",
                    )
                    .on_click(move |_, window, cx| {
                        undo.update(cx, |this, cx| {
                            this.undo_after_asking(Which::File(at), window, cx);
                        })
                        .ok();
                    }),
                )
                .when(can_keep, |this| {
                    this.child(
                        tool(
                            "keep-file",
                            IconName::Check,
                            "Keep every change in this file",
                        )
                        .on_click(move |_, _, cx| {
                            keep.update(cx, |this, cx| this.keep(Which::File(at), cx))
                                .ok();
                        }),
                    )
                })
        }
    }
}

pub fn review(hub: &Hub, id: &str) -> Open {
    let folder = hub.cwd_of(id).unwrap_or(&hub.paths.home);
    Open::Review {
        root: crate::git::root(folder).unwrap_or_else(|| folder.to_owned()),
        id: id.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Paths;
    use gpui_kit::component::Root;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use serde_json::json;
    use std::fs;
    use std::prelude::v1::test;
    use std::time::{Duration, Instant};

    const ID: &str = "0b9e0c52-6c3a-4d0e-9a55-2f6c2f5d7a10";

    #[track_caller]
    fn until(cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) {
        let started = Instant::now();
        while !done(cx) {
            assert!(started.elapsed() < Duration::from_secs(20), "timed out");
            std::thread::sleep(Duration::from_millis(20));
            cx.run_until_parked();
        }
    }

    #[gpui_kit::test]
    fn what_a_session_changed_is_undone_put_back_and_kept(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let root = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!("lattice-reviewed-{}", std::process::id()));
        fs::remove_dir_all(&root).ok();
        let talks = root.join(".claude").join("projects").join("C--work");
        fs::create_dir_all(&talks).unwrap();
        let file = root.join("a.txt");
        fs::write(&file, "top\nnew\nmine\n").unwrap();
        let talk = [
            json!({"type":"user","timestamp":"2026-12-22T10:00:00Z","cwd":root,
                "message":{"content":"Change it"}}),
            json!({"type":"user","timestamp":"2026-12-22T10:00:01Z","cwd":root,
                "message":{"content":[{"type":"tool_result","content":"ok"}]},
                "toolUseResult":{"filePath":file,"structuredPatch":[{"oldStart":1,"newStart":1,
                    "lines":[" top","-old","+new"]}]}}),
            json!({"type":"assistant","timestamp":"2026-12-22T10:00:02Z","cwd":root,
                "message":{"id":"a","model":"claude-opus-5-6",
                    "usage":{"input_tokens":1,"output_tokens":1}}}),
        ];
        let talk = talk.map(|line| format!("{line}\n")).concat();
        fs::write(talks.join(format!("{ID}.jsonl")), talk).unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(Default::default(), cx);
        });
        let paths = Paths {
            home: root.clone(),
            beacon: root.join("beacon"),
            data: root.join("data"),
            settings: root.join("data").join("settings.json"),
            state: root.join("data").join("state.json"),
        };
        fs::create_dir_all(&paths.data).unwrap();
        let mut made = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let hub = cx.new(|cx| {
                Hub::new(
                    paths,
                    Default::default(),
                    Default::default(),
                    false,
                    false,
                    cx,
                )
            });
            let what = What::Session(ID.to_owned());
            let tab = cx.new(|cx| ChangesTab::new(hub.clone(), root.clone(), what, cx));
            made = Some((hub, tab.clone()));
            Root::new(tab, window, cx)
        });
        let (hub, tab) = made.unwrap();
        until(cx, |cx| {
            hub.read_with(cx, |hub, _| hub.session(ID).is_some())
        });
        let files = |cx: &mut VisualTestContext| {
            tab.read_with(cx, |tab, _| {
                let session = tab.session.as_ref();
                session
                    .filter(|_| tab.shown.is_some())
                    .map_or(9, |session| session.files.len())
            })
        };
        let text = || fs::read_to_string(&file).unwrap();
        tab.update(cx, |tab, cx| tab.refresh(cx));
        until(cx, |cx| files(cx) == 1);
        tab.read_with(cx, |tab, _| {
            let session = tab.session.as_ref().unwrap();
            assert_eq!((session.steps.len(), session.lost), (1, 0));
            assert_eq!(tab.counts, (1, 1));
            assert_eq!(tab.title(), "Changes in Change it");
        });

        tab.update(cx, |tab, cx| tab.undo(Which::Change(0, 0), cx));
        until(cx, |cx| files(cx) == 0);
        assert_eq!(text(), "top\nold\nmine\n");
        tab.update(cx, |tab, cx| tab.put_back(cx));
        until(cx, |cx| files(cx) == 1);
        assert_eq!(text(), "top\nnew\nmine\n");

        tab.update(cx, |tab, cx| tab.keep(Which::Change(0, 0), cx));
        until(cx, |cx| files(cx) == 0);
        assert_eq!(text(), "top\nnew\nmine\n");
        hub.read_with(cx, |hub, _| assert!(hub.state.kept.contains_key(ID)));

        drop((hub, tab));
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
        let started = Instant::now();
        while fs::remove_dir_all(&root).is_err() {
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
