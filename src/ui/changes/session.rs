use super::{ChangesTab, What};
use crate::agents::edits::Record;
use crate::agents::review::{self, Reviewed, Step, Undone};
use crate::git::part::Place;
use crate::mailbox::locked;
use crate::theme::ink;
use crate::ui::parts::{HubExt, plural, small_button, spawn_then};
use crate::ui::{Hub, Open, ago, dialogs, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::diff::{Diff, DiffAnnotation, DiffFile, DiffLinePosition, DiffSide};
use gpui_kit::component::h_flex;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Which {
    All,
    File(usize),
    Change(usize, usize),
}

type Chosen = (Arc<Vec<Reviewed>>, Vec<(usize, Option<usize>)>);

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

    fn chosen(&self, which: Which) -> Chosen {
        let changes = match which {
            Which::All => (0..self.files.len()).map(|file| (file, None)).collect(),
            Which::File(file) => vec![(file, None)],
            Which::Change(file, change) => vec![(file, Some(change))],
        };
        (self.files.clone(), changes)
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
        let earlier = hub.copied_from(id);
        let session = self.session.get_or_insert_default();
        session.title = title;
        let (record, since, root) = (session.record.clone(), session.since, self.root.clone());
        let reading = async move {
            let mut record = locked(&record);
            record
                .read_on(agent, &transcript)
                .and_then(|()| {
                    let mut earlier = earlier.iter();
                    earlier.try_for_each(|(from, until_ms)| {
                        record.read_helpers(agent, from, *until_ms)
                    })
                })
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
        };
        self._reading = Some(spawn_then(cx, reading, |this, read, cx| {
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
        }));
    }

    fn keep(&mut self, which: Which, cx: &mut Context<Self>) {
        let (What::Session(id), Some(session)) = (&self.what, &self.session) else {
            return;
        };
        let (files, chosen) = session.chosen(which);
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
        if let Some(chosen) = self.session.as_ref().map(|session| session.chosen(which)) {
            self.undo_chosen(chosen, cx);
        }
    }

    fn undo_chosen(&mut self, (files, chosen): Chosen, cx: &mut Context<Self>) {
        let data = self.hub.read(cx).paths.data.clone();
        let undoing = async move {
            chosen
                .into_iter()
                .map(|(file, change)| files[file].undo(change, &data))
                .partition::<Vec<_>, _>(Result::is_ok)
        };
        spawn_then(cx, undoing, |this, (done, failed), cx| {
            if let Some(session) = this.session.as_mut().filter(|_| !done.is_empty()) {
                let done = done.into_iter().flatten().collect();
                session.undone.push(done);
            }
            this.changed_files(failed.into_iter().find_map(Result::err), cx);
        })
        .detach();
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
        let putting = async move {
            let mut problem = None;
            let left = undone.into_iter().filter(|undone| {
                let failed = undone.put_back(&data).err();
                let is_left = failed.is_some();
                problem = problem.take().or(failed);
                is_left
            });
            (left.collect::<Vec<_>>(), problem)
        };
        spawn_then(cx, putting, |this, (left, problem), cx| {
            if let Some(session) = this.session.as_mut().filter(|_| !left.is_empty()) {
                session.undone.insert(0, left);
            }
            this.changed_files(problem, cx);
        })
        .detach();
    }

    fn changed_files(&mut self, problem: Option<String>, cx: &mut Context<Self>) {
        if let Some(problem) = problem {
            self.hub.fail(problem, cx);
        }
        self.refresh(cx);
    }

    fn undo_after_asking(&mut self, which: Which, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = &self.session else {
            return;
        };
        let told = match which {
            Which::File(file) => session.files[file].name.clone(),
            _ => plural(session.files.len(), "file"),
        };
        let chosen = session.chosen(which);
        let this = cx.entity().downgrade();
        dialogs::confirm(
            "Undo these changes?",
            format!(
                "{told} goes back to how it was before this session changed it. Your own edits stay, and you can put the changes back from this tab."
            ),
            "Undo",
            move |_, cx| {
                this.update(cx, |this, cx| this.undo_chosen(chosen.clone(), cx))
                    .ok();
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
                    small_button("since", chosen)
                        .outline()
                        .max_w(px(220.))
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
                    this.child(small_button("undo-all", "Undo all").outline().on_click(
                        cx.listener(|this, _, window, cx| {
                            this.undo_after_asking(Which::All, window, cx);
                        }),
                    ))
                })
                .when(!nothing && since == 0, |this| {
                    this.child(
                        small_button("keep-all", "Keep all")
                            .outline()
                            .on_click(cx.listener(|this, _, _, cx| this.keep(Which::All, cx))),
                    )
                }),
        )
    }

    pub(super) fn session_diff(&self, diff: Diff, cx: &mut Context<Self>) -> Diff {
        let Some(session) = &self.session else {
            return diff;
        };
        let (places, notes) = session.notes();
        diff.annotations(notes)
            .render_annotation(session.note(places, cx))
            .render_header_suffix(session.file(self.hub.clone(), cx))
    }
}

impl Session {
    fn notes(&self) -> (HashMap<ElementId, Which>, Vec<DiffAnnotation>) {
        let files = self.files.iter().enumerate();
        files
            .flat_map(|(at, file)| {
                file.changes.iter().enumerate().map(move |(nth, change)| {
                    let (side, line) = match file.place(change) {
                        Place::Old(line) => (DiffSide::Original, line),
                        Place::New(line) => (DiffSide::Modified, line),
                    };
                    let id = ElementId::from(SharedString::from(format!("change-{at}-{nth}")));
                    let place = DiffLinePosition::new(file.name.clone(), side, line);
                    (
                        (id.clone(), Which::Change(at, nth)),
                        DiffAnnotation::line(id, place),
                    )
                })
            })
            .unzip()
    }

    fn note(
        &self,
        places: HashMap<ElementId, Which>,
        cx: &mut Context<ChangesTab>,
    ) -> impl Fn(&DiffAnnotation, &mut Window, &mut App) -> Div + use<> {
        let can_keep = self.since == 0;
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
                    small_button("undo-change", "Undo")
                        .outline()
                        .on_click(move |_, _, cx| {
                            undo.update(cx, |this, cx| this.undo(which, cx)).ok();
                        }),
                )
                .when(can_keep, |this| {
                    this.child(small_button("keep-change", "Keep").outline().on_click(
                        move |_, _, cx| {
                            keep.update(cx, |this, cx| this.keep(which, cx)).ok();
                        },
                    ))
                })
        }
    }

    fn file(
        &self,
        hub: Entity<Hub>,
        cx: &mut Context<ChangesTab>,
    ) -> impl Fn(&DiffFile, &mut Window, &mut App) -> Div + use<> {
        let (files, can_keep) = (self.files.clone(), self.since == 0);
        let this = cx.entity().downgrade();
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
                            hub.open(Open::File(path.clone()), cx);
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
        root: crate::git::place(folder).unwrap_or_else(|| folder.to_owned()),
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

        tab.update(cx, |tab, cx| tab.undo(Which::Change(0, 0), cx));
        until(cx, |cx| files(cx) == 0);
        fs::write(&file, "pears\n").unwrap();
        tab.update(cx, |tab, cx| tab.put_back(cx));
        until(cx, |cx| {
            tab.read_with(cx, |tab, _| tab.session.as_ref().unwrap().undone.len() == 1)
        });
        assert_eq!(text(), "pears\n");
        fs::write(&file, "top\nold\nmine\n").unwrap();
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
