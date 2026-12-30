mod proposal;
mod remarks;
mod session;

pub use proposal::{Proposal, Rewritten, open as open_proposal};
pub use session::review;

use super::asker::About;
use super::kinds::{are_coloured, file_icon};
use super::parts::{HubExt, follow_width, small_button, spawn_then};
use super::remarks::{Remark, Remarks};
use super::{Hub, HubEvent, Open, empty, tool};
use crate::files;
use crate::git::part::{self, Patch, Place};
use crate::git::{self, Change, FileChange};
use crate::theme::{ink, mono};
use crate::wsl;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{ButtonVariant, ButtonVariants};
use gpui_kit::component::diff::{
    Diff, DiffEvent, DiffFile, DiffGutterMarker, DiffLinePosition, DiffMode, DiffSide, DiffState,
};
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime};

const LOOK_EVERY: Duration = Duration::from_secs(1);
const TWO_SIDES: Pixels = px(880.);

#[derive(Clone, PartialEq)]
pub enum What {
    File {
        file: FileChange,
        staged: bool,
    },
    Commit {
        hash: String,
        subject: String,
    },
    Compare {
        left: Option<PathBuf>,
        right: PathBuf,
    },
    Stash {
        hash: String,
        message: String,
    },
    Session(String),
    Proposal(WeakEntity<Proposal>),
}

pub struct ChangesTab {
    hub: Entity<Hub>,
    pub root: PathBuf,
    pub what: What,
    shown: Option<Entity<DiffState>>,
    counts: (usize, usize),
    mode: DiffMode,
    fits_two: Rc<Cell<bool>>,
    problem: Option<String>,
    conflicted: Option<String>,
    patch: Patch,
    parts: Vec<(DiffLinePosition, Vec<usize>)>,
    session: Option<session::Session>,
    proposed: Option<proposal::Looked>,
    remarks: Remarks,
    remarked: Vec<(WeakEntity<Remark>, DiffLinePosition)>,
    seen: Option<Vec<Option<SystemTime>>>,
    _reading: Option<Task<()>>,
    _watching: Option<Task<()>>,
    _choosing: Option<Subscription>,
    _told: Subscription,
}

fn conflicts(root: &Path, file: &FileChange) -> Option<(DiffFile, String)> {
    let text = fs::read_to_string(file.on_disk(root)).ok()?;
    let parsed = DiffFile::parse_conflicts(file.path.clone(), &text).ok()?;
    (!parsed.conflicts().is_empty()).then_some((parsed, text))
}

impl ChangesTab {
    pub fn new(hub: Entity<Hub>, root: PathBuf, what: What, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            _told: cx.subscribe(&hub, |this, _, event, cx| {
                if matches!(event, HubEvent::NotesKept) {
                    cx.notify();
                }
                if let (HubEvent::Reviewed(id), What::Session(shown)) = (event, &this.what)
                    && id == shown
                {
                    if this._watching.is_none() && this.seen.is_some() {
                        this.seen = Some(Vec::new());
                    } else {
                        this.refresh(cx);
                    }
                }
            }),
            mode: if hub.read(cx).state.split_diffs {
                DiffMode::Split
            } else {
                DiffMode::Unified
            },
            fits_two: Rc::new(Cell::new(true)),
            hub,
            root,
            what,
            shown: None,
            counts: (0, 0),
            problem: None,
            conflicted: None,
            patch: Patch::default(),
            parts: Vec::new(),
            session: None,
            proposed: None,
            remarks: Remarks::default(),
            remarked: Vec::new(),
            seen: None,
            _reading: None,
            _watching: None,
            _choosing: None,
        };
        this.follow_proposal(cx);
        this.refresh(cx);
        this
    }

    pub fn title(&self) -> String {
        match &self.what {
            What::File { file, .. } => file
                .path
                .rsplit('/')
                .next()
                .unwrap_or(&file.path)
                .to_owned(),
            What::Commit { subject, .. } => subject.clone(),
            What::Stash { message, .. } => message.clone(),
            What::Compare { right, .. } => files::name(right),
            What::Session(_) => self
                .session
                .as_ref()
                .map(session::Session::title)
                .unwrap_or_default(),
            What::Proposal(_) => self
                .proposed
                .as_ref()
                .map(proposal::Looked::title)
                .unwrap_or_default(),
        }
    }

    fn places(&self, cx: &App) -> Vec<PathBuf> {
        match &self.what {
            What::File { file, .. } => std::iter::once(file.on_disk(&self.root))
                .chain(git::combine::folder(&self.root).map(|git| git.join("index")))
                .collect(),
            What::Compare { left, right } => left.iter().chain([right]).cloned().collect(),
            What::Session(id) => {
                let record = self.hub.read(cx).session(id);
                record
                    .map(|record| record.transcript.clone())
                    .into_iter()
                    .chain(self.session.iter().flat_map(session::Session::paths))
                    .collect()
            }
            What::Proposal(_) => {
                let looked = self.proposed.iter();
                looked.flat_map(proposal::Looked::paths).collect()
            }
            What::Commit { .. } | What::Stash { .. } => Vec::new(),
        }
    }

    pub fn show(&mut self, shown: bool, cx: &mut Context<Self>) {
        if shown == self._watching.is_some() {
            return;
        }
        self._watching = (shown && !self.places(cx).is_empty()).then(|| {
            cx.spawn(async move |this, cx| {
                let mut share = None;
                while let Ok(places) = this.read_with(cx, |this, cx| this.places(cx)) {
                    let now = places.first().and_then(|place| wsl::generation(place));
                    if now.is_none() || now != share {
                        share = now;
                        let looking = cx.background_spawn(async move {
                            places
                                .iter()
                                .map(|path| fs::metadata(path).and_then(|found| found.modified()))
                                .map(Result::ok)
                                .collect::<Vec<_>>()
                        });
                        let found = looking.await;
                        let alive = this.update(cx, |this, cx| {
                            if this.seen.as_ref() != Some(&found)
                                && this.seen.replace(found).is_some()
                            {
                                this.refresh(cx);
                            }
                        });
                        if alive.is_err() {
                            break;
                        }
                    }
                    cx.background_executor().timer(LOOK_EVERY).await;
                }
            })
        });
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let (root, what) = (self.root.clone(), self.what.clone());
        if let What::Session(id) = &what {
            return self.look_at_session(id, cx);
        }
        if let What::Proposal(_) = &what {
            return self.look_at_proposal(cx);
        }
        let reading = async move {
            if let What::File {
                file,
                staged: false,
            } = &what
                && file.change == Change::Conflicted
                && let Some((parsed, text)) = conflicts(&root, file)
            {
                return Ok((vec![parsed], Some(text), Patch::default()));
            }
            let patch = match &what {
                What::File { file, staged } => git::diff(&root, file, *staged),
                What::Commit { hash, .. } => git::commit_diff(&root, hash),
                What::Stash { hash, .. } => git::manage::stash_diff(&root, hash),
                What::Session(_) | What::Proposal(_) => return Ok(Default::default()),
                What::Compare { left: None, right } => git::since_commit(right),
                What::Compare {
                    left: Some(left),
                    right,
                } => git::compare(left, right),
            }?;
            let files = DiffFile::parse(&patch).map_err(|error| error.to_string())?;
            let parts = match &what {
                What::File { file, .. }
                    if !matches!(
                        file.change,
                        Change::Untracked | Change::Deleted | Change::Conflicted
                    ) =>
                {
                    Patch::read(&patch)
                }
                _ => Patch::default(),
            };
            Ok((files, None, parts))
        };
        self._reading = Some(spawn_then(cx, reading, |this, read, cx| {
            match read {
                Ok((files, conflicted, patch)) => {
                    this.conflicted = conflicted;
                    this.parts = files.first().map_or_else(Vec::new, |file| {
                        patch
                            .changes()
                            .into_iter()
                            .map(|(place, lines)| {
                                let (side, line) = match place {
                                    Place::Old(line) => (DiffSide::Original, line),
                                    Place::New(line) => (DiffSide::Modified, line),
                                };
                                let at = DiffLinePosition::new(file.path().clone(), side, line);
                                (at, lines)
                            })
                            .collect()
                    });
                    this.patch = patch;
                    this.problem = files.is_empty().then(|| "Nothing to show".to_owned());
                    this.display(files, cx);
                }
                Err(problem) => this.problem = Some(problem),
            }
            cx.notify();
        }));
    }

    fn display(&mut self, files: Vec<DiffFile>, cx: &mut Context<Self>) {
        self.counts = files.iter().fold((0, 0), |(added, deleted), file| {
            (added + file.additions(), deleted + file.deletions())
        });
        self.follow_remarks(&files, cx);
        self.bring_remarks(&files, cx);
        let mode = self.mode;
        match &self.shown {
            Some(shown) => {
                shown.update(cx, |state, cx| state.set_files(files, cx));
            }
            None => {
                let shown = cx.new(|cx| DiffState::new(files, cx).with_mode(mode));
                self._choosing = Some(cx.subscribe(&shown, |_, _, event: &DiffEvent, cx| {
                    if matches!(
                        event,
                        DiffEvent::ConflictResolved(..) | DiffEvent::SelectionChanged(_)
                    ) {
                        cx.notify();
                    }
                }));
                self.shown = Some(shown);
            }
        }
    }

    fn turn(&mut self, cx: &mut Context<Self>) {
        self.mode = if self.mode == DiffMode::Unified {
            DiffMode::Split
        } else {
            DiffMode::Unified
        };
        if let Some(shown) = &self.shown {
            let mode = self.mode;
            shown.update(cx, |state, cx| state.set_mode(mode, cx));
        }
        let split = self.mode == DiffMode::Split;
        self.hub.update(cx, |hub, cx| {
            hub.state.split_diffs = split;
            hub.save_state(cx);
        });
        cx.notify();
    }

    fn step(&self, forward: bool, cx: &mut Context<Self>) {
        if let Some(shown) = &self.shown {
            shown.update(cx, |state, cx| {
                if forward {
                    state.next_change(cx);
                } else {
                    state.previous_change(cx);
                }
            });
        }
    }

    fn chosen(&self, cx: &App) -> Vec<usize> {
        let range = self
            .shown
            .as_ref()
            .and_then(|shown| shown.read(cx).selected_lines());
        range.map_or_else(Vec::new, |range| {
            let place = |side, line| match side {
                DiffSide::Original => Place::Old(line),
                DiffSide::Modified => Place::New(line),
            };
            self.patch.between(
                place(range.side(), range.start()),
                place(range.end_side(), range.end()),
            )
        })
    }

    fn move_lines(&mut self, lines: Vec<usize>, cx: &mut Context<Self>) {
        let What::File { file, staged } = &self.what else {
            return;
        };
        let (root, path, staged, patch) = (
            self.root.clone(),
            file.path.clone(),
            *staged,
            self.patch.clone(),
        );
        let moving = async move { part::stage(&root, &path, &patch, &lines, staged) };
        spawn_then(cx, moving, |this, moved, cx| {
            match (moved, &this.shown) {
                (Ok(()), Some(shown)) => {
                    shown.update(cx, |state, cx| state.set_selected_lines(None, cx));
                    this.hub.update(cx, |_, cx| cx.emit(HubEvent::Staged));
                }
                (Err(problem), _) => this.hub.fail(problem, cx),
                _ => {}
            }
            this.refresh(cx);
        })
        .detach();
    }

    fn left(&self, cx: &App) -> Option<usize> {
        self.conflicted.as_ref()?;
        let state = self.shown.as_ref()?.read(cx);
        let file = state.files().first()?;
        let unsolved = (0..file.conflicts().len())
            .filter(|&at| state.conflict_resolution(file.path(), at).is_none())
            .count();
        Some(unsolved)
    }

    fn ask_to_solve(&self, cx: &mut Context<Self>) {
        if let What::File { file, .. } = &self.what {
            let about = About::conflicts(&file.on_disk(&self.root), &self.root);
            self.hub.open(Open::About(about), cx);
        }
    }

    fn solve(&mut self, cx: &mut Context<Self>) {
        let What::File { file, .. } = &self.what else {
            return;
        };
        let (Some(known), Some(text)) = (
            self.conflicted.clone(),
            self.shown
                .as_ref()
                .and_then(|shown| shown.read(cx).resolved_text(&file.path)),
        ) else {
            return;
        };
        let (root, file) = (self.root.clone(), file.clone());
        let saving = async move {
            let place = file.on_disk(&root);
            let is_saved = files::write_over(&place, known.as_bytes(), text.as_bytes())
                .map_err(|error| format!("{}: {error}", place.display()))?;
            if !is_saved {
                return Err("File changed. Review again before saving".to_owned());
            }
            git::stage(&root, &[file.path])
        };
        spawn_then(cx, saving, |this, saved, cx| {
            this.hub.update(cx, |hub, cx| match saved {
                Ok(()) => {
                    hub.say("Conflicts resolved and file staged", cx);
                    cx.emit(HubEvent::Staged);
                }
                Err(problem) => hub.fail(problem, cx),
            });
            this.refresh(cx);
        })
        .detach();
    }
}

impl Render for ChangesTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.show_proposal(window, cx);
        let ink = ink(cx);
        let is_narrow = !self.fits_two.get() && self.hub.read(cx).is_tall(window);
        let mode = if is_narrow {
            DiffMode::Unified
        } else {
            self.mode
        };
        if let Some(shown) = &self.shown {
            shown.update(cx, |state, cx| state.set_mode(mode, cx));
        }
        let (title, detail) = match &self.what {
            What::File { file, staged } => (
                file.path.clone(),
                if *staged { "Staged" } else { "Not staged" }.to_owned(),
            ),
            What::Commit { hash, subject } => (subject.clone(), hash.clone()),
            What::Stash { message, .. } => (message.clone(), "Stash".to_owned()),
            What::Compare { left, right } => (
                self.hub.read(cx).short(right),
                match left {
                    Some(left) => format!("Compared with {}", self.hub.read(cx).short(left)),
                    None => "Compared with the last commit".to_owned(),
                },
            ),
            What::Session(_) => (self.title(), String::new()),
            What::Proposal(_) => (self.title(), self.proposal_detail(cx).unwrap_or_default()),
        };
        let left = self.left(cx);
        let is_typing = self
            .proposed
            .as_ref()
            .is_some_and(proposal::Looked::is_typing);
        let chosen = self.chosen(cx);
        let staged = matches!(self.what, What::File { staged: true, .. });
        let (sign, one, several) = if staged {
            (IconName::Minus, "Unstage change", "Unstage lines")
        } else {
            (IconName::Plus, "Stage change", "Stage lines")
        };
        let view = cx.entity().downgrade();
        let markers = self
            .parts
            .iter()
            .enumerate()
            .map(|(at, (place, _))| {
                DiffGutterMarker::new(("part", at), place.clone()).with_label(one)
            })
            .collect::<Vec<_>>();
        let detail = match left {
            Some(0) => "All conflicts resolved".to_owned(),
            Some(1) => "1 conflict left".to_owned(),
            Some(left) => format!("{left} conflicts left"),
            None => detail,
        };
        let file = match &self.what {
            What::File { file, .. } => Some(self.root.join(&file.path)),
            What::Commit { .. } | What::Stash { .. } | What::Session(_) | What::Proposal(_) => None,
            What::Compare { right, .. } => Some(right.clone()),
        };
        follow_width(v_flex().size_full(), TWO_SIDES, &self.fits_two, cx)
            .child(
                h_flex()
                    .h(px(38.))
                    .flex_shrink_0()
                    .px_3()
                    .gap_2()
                    .border_b_1()
                    .border_color(ink.outline)
                    .text_size(px(12.5))
                    .children(
                        file.as_deref()
                            .and_then(|file| file_icon(file).only_coloured(14.)),
                    )
                    .child(div().min_w_0().truncate().child(title))
                    .child(div().flex_1().text_color(ink.muted).child(detail))
                    .children(self.session_tools(cx))
                    .children(self.proposal_tools(cx))
                    .child(
                        h_flex()
                            .gap_2()
                            .font_family(mono(cx))
                            .text_size(px(12.))
                            .child(
                                div()
                                    .text_color(ink.positive)
                                    .child(format!("+{}", self.counts.0)),
                            )
                            .child(
                                div()
                                    .text_color(ink.danger)
                                    .child(format!("-{}", self.counts.1)),
                            ),
                    )
                    .when_some(left, |this, left| {
                        this.child(
                            small_button("solve", "Save and stage")
                                .primary()
                                .disabled(left > 0)
                                .on_click(cx.listener(|this, _, _, cx| this.solve(cx))),
                        )
                        .when(left > 0, |this| {
                            this.child(
                                small_button("ask-to-solve", "Ask an agent")
                                    .outline()
                                    .on_click(cx.listener(|this, _, _, cx| this.ask_to_solve(cx))),
                            )
                        })
                    })
                    .when(!chosen.is_empty(), |this| {
                        this.child(small_button("move-lines", several).outline().on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.move_lines(chosen.clone(), cx);
                            }),
                        ))
                    })
                    .child(
                        tool("diff-previous", IconName::ChevronUp, "Previous change")
                            .disabled(is_typing)
                            .on_click(cx.listener(|this, _, _, cx| this.step(false, cx))),
                    )
                    .child(
                        tool("diff-next", IconName::ChevronDown, "Next change")
                            .disabled(is_typing)
                            .on_click(cx.listener(|this, _, _, cx| this.step(true, cx))),
                    )
                    .child(
                        tool(
                            "diff-mode",
                            if mode == DiffMode::Unified {
                                IconName::Columns2
                            } else {
                                IconName::Rows2
                            },
                            "Switch between side-by-side and inline views",
                        )
                        .disabled(is_typing || is_narrow)
                        .on_click(cx.listener(|this, _, _, cx| this.turn(cx))),
                    )
                    .when_some(file, |this, file| {
                        this.child(tool("diff-open", IconName::File, "Open the file").on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.hub.open(Open::File(file.clone()), cx);
                            }),
                        ))
                    }),
            )
            .children(self.box_without_line(cx))
            .map(|this| match (&self.problem, &self.shown) {
                _ if is_typing => this.children(self.typed_over(cx)),
                (Some(problem), _) => this.child(empty(
                    IconName::GitCommitHorizontal,
                    "No differences",
                    problem.clone(),
                    None,
                    cx,
                )),
                (None, Some(shown)) => this.child(
                    div().flex_1().min_h_0().child(
                        self.annotated(
                            self.proposal_diff(self.session_diff(Diff::new(shown), cx)),
                            cx,
                        )
                        .header_visible(matches!(
                            self.what,
                            What::Commit { .. }
                                | What::Stash { .. }
                                | What::Session(_)
                                | What::Proposal(_)
                        ))
                        .when(are_coloured(), |diff| {
                            diff.render_header_prefix(|file, _, _| {
                                file_icon(Path::new(file.path().as_str())).mark(14., None)
                            })
                        })
                        .gutter_markers(markers)
                        .render_gutter_marker(move |marker, _, _| {
                            let (this, place) = (view.clone(), marker.position().clone());
                            tool(marker.id().clone(), sign, one)
                                .with_variant(ButtonVariant::Default)
                                .size_4()
                                .on_click(move |_, _, cx| {
                                    this.update(cx, |this, cx| {
                                        let lines = this
                                            .parts
                                            .iter()
                                            .find(|(known, _)| *known == place)
                                            .map(|(_, lines)| lines.clone());
                                        if let Some(lines) = lines {
                                            this.move_lines(lines, cx);
                                        }
                                    })
                                    .ok();
                                })
                        }),
                    ),
                ),
                (None, None) => this,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::repository_with;
    use crate::ui::remarks::At;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use std::cell::RefCell;
    use std::prelude::v1::test;
    use std::rc::Rc;

    #[gpui_kit::test]
    fn an_agent_can_be_asked_to_solve_the_conflicts_of_the_file(cx: &mut TestAppContext) {
        let root = repository_with("both-sides", &[("gate.md", "shut\n")]);
        for (switch, text) in [
            (&["switch", "-q", "-c", "side"][..], "open\n"),
            (&["switch", "-q", "main"], "painted\n"),
        ] {
            git::run(&root, switch).unwrap();
            fs::write(root.join("gate.md"), text).unwrap();
            git::run(&root, &["commit", "-qam", text]).unwrap();
        }
        assert!(git::run(&root, &["merge", "-q", "side"]).is_err());
        let mut told = Told::new("solving", cx);
        let (hub, asked) = (told.hub.clone(), Rc::<RefCell<Vec<About>>>::default());
        let (tab, heard) = told.cx.update(|_, cx| {
            let asked = asked.clone();
            let heard = cx.subscribe(&hub, move |_, event, _| {
                if let HubEvent::Open(Open::About(about)) = event {
                    asked.borrow_mut().push(about.clone());
                }
            });
            let file = git::status(&root).unwrap().unstaged.remove(0);
            let what = What::File {
                file,
                staged: false,
            };
            let tab = cx.new(|cx| ChangesTab::new(hub.clone(), root.clone(), what, cx));
            (tab, heard)
        });
        told.show(&tab);
        told.until(|cx| tab.read_with(cx, |tab, cx| tab.left(cx) == Some(1)));
        tab.update(told.cx, |tab, cx| tab.ask_to_solve(cx));
        let about = asked.take().remove(0);
        assert_eq!(about, About::conflicts(&root.join("gate.md"), &root));
        assert!(about.text.ends_with("gate.md. Git left conflicts in it."));
        assert!(about.request.contains("Keep what both sides wanted"));
        drop((tab, heard, hub));
        told.end();
        fs::remove_dir_all(root).unwrap();
    }

    #[gpui_kit::test]
    fn a_note_that_is_not_finished_comes_back_to_its_line_in_a_diff(cx: &mut TestAppContext) {
        let root = repository_with("noted-diff", &[("gate.md", "shut\npost\n")]);
        fs::write(root.join("gate.md"), "fence\nopen\npost\nopen\n").unwrap();
        let mut told = Told::new("noted", cx);
        let hub = told.hub.clone();
        let notes = [
            ("open", None, 7),
            ("open", None, 2),
            ("shut", Some("before the change"), 1),
            ("wall", None, 1),
        ];
        let tab = told.cx.update(|_, cx| {
            for (quote, of, line) in notes {
                let at = At::Lines {
                    path: root.join("gate.md"),
                    lines: (line, line),
                    of: of.map(str::to_owned),
                };
                let remark = cx.new(|_| Remark {
                    words: "Oil it".to_owned(),
                    is_unfinished: true,
                    ..Remark::new(at, quote)
                });
                hub.update(cx, |hub, cx| hub.keep_note(&remark, cx));
            }
            let file = git::status(&root).unwrap().unstaged.remove(0);
            let what = What::File {
                file,
                staged: false,
            };
            cx.new(|cx| ChangesTab::new(hub.clone(), root.clone(), what, cx))
        });
        told.show(&tab);
        told.until(|cx| tab.read_with(cx, |tab, _| tab.shown.is_some()));
        tab.read_with(told.cx, |tab, _| {
            let places = tab.remarked.iter();
            let places = places.map(|(_, place)| (place.side(), place.line()));
            assert_eq!(
                places.collect::<Vec<_>>(),
                [
                    (DiffSide::Modified, 4),
                    (DiffSide::Modified, 2),
                    (DiffSide::Original, 1)
                ]
            );
        });
        drop((tab, hub));
        told.end();
        fs::remove_dir_all(root).unwrap();
    }
}
