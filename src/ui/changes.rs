use super::{Hub, Open, empty, tool};
use crate::files;
use crate::git::{self, FileChange};
use crate::theme::{MONO_FONT, ink};
use gpui_kit::assets::IconName;
use gpui_kit::component::diff::{Diff, DiffFile, DiffMode, DiffState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::PathBuf;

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
}

pub struct ChangesTab {
    hub: Entity<Hub>,
    pub root: PathBuf,
    pub what: What,
    shown: Option<Entity<DiffState>>,
    counts: (usize, usize),
    mode: DiffMode,
    problem: Option<String>,
    _reading: Option<Task<()>>,
}

impl ChangesTab {
    pub fn new(hub: Entity<Hub>, root: PathBuf, what: What, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            hub,
            root,
            what,
            shown: None,
            counts: (0, 0),
            mode: DiffMode::Unified,
            problem: None,
            _reading: None,
        };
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
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let (root, what) = (self.root.clone(), self.what.clone());
        let reading = cx.background_spawn(async move {
            let patch = match &what {
                What::File { file, staged } => git::diff(&root, file, *staged),
                What::Commit { hash, .. } => git::commit_diff(&root, hash),
                What::Stash { hash, .. } => git::manage::stash_diff(&root, hash),
                What::Compare { left: None, right } => git::since_commit(right),
                What::Compare {
                    left: Some(left),
                    right,
                } => git::compare(left, right),
            }?;
            DiffFile::parse(&patch).map_err(|error| error.to_string())
        });
        self._reading = Some(cx.spawn(async move |this, cx| {
            let read = reading.await;
            this.update(cx, |this, cx| {
                match read {
                    Ok(files) => {
                        this.counts = files.iter().fold((0, 0), |(added, deleted), file| {
                            (added + file.additions(), deleted + file.deletions())
                        });
                        this.problem = files
                            .is_empty()
                            .then(|| "There is nothing to show".to_owned());
                        let mode = this.mode;
                        match &this.shown {
                            Some(shown) => {
                                shown.update(cx, |state, cx| state.set_files(files, cx));
                            }
                            None => {
                                this.shown =
                                    Some(cx.new(|cx| DiffState::new(files, cx).with_mode(mode)));
                            }
                        }
                    }
                    Err(problem) => this.problem = Some(problem),
                }
                cx.notify();
            })
            .ok();
        }));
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
        cx.notify();
    }
}

impl Render for ChangesTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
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
        };
        let file = match &self.what {
            What::File { file, .. } => Some(self.root.join(&file.path)),
            What::Commit { .. } | What::Stash { .. } => None,
            What::Compare { right, .. } => Some(right.clone()),
        };
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .h(px(38.))
                    .flex_shrink_0()
                    .px_3()
                    .gap_2()
                    .border_b_1()
                    .border_color(ink.outline)
                    .text_size(px(12.5))
                    .child(div().min_w_0().truncate().child(title))
                    .child(div().flex_1().text_color(ink.muted).child(detail))
                    .child(
                        h_flex()
                            .gap_2()
                            .font_family(MONO_FONT)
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
                    .child(
                        tool(
                            "diff-mode",
                            if self.mode == DiffMode::Unified {
                                IconName::Columns2
                            } else {
                                IconName::Rows2
                            },
                            "Side by side or in one column",
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.turn(cx))),
                    )
                    .when_some(file, |this, file| {
                        this.child(tool("diff-open", IconName::File, "Open the file").on_click(
                            cx.listener(move |this, _, _, cx| {
                                let file = file.clone();
                                this.hub
                                    .update(cx, |hub, cx| hub.open(Open::File(file), cx));
                            }),
                        ))
                    }),
            )
            .map(|this| match (&self.problem, &self.shown) {
                (Some(problem), _) => this.child(empty(
                    IconName::GitCommitHorizontal,
                    "No difference to show",
                    problem.clone(),
                    None,
                    cx,
                )),
                (None, Some(shown)) => this.child(div().flex_1().min_h_0().child(
                    Diff::new(shown).header_visible(matches!(
                        self.what,
                        What::Commit { .. } | What::Stash { .. }
                    )),
                )),
                (None, None) => this,
            })
    }
}
