use super::SourcePanel;
use super::manage::{entry, plural};
use super::picker::pick;
use crate::git::combine::{self, Underway};
use crate::git::{self, Change, Repository};
use crate::theme::ink;
use crate::ui::{dialogs, icon};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::{Disableable, Sizable, h_flex};
use gpui_kit::*;
use std::time::{Duration, Instant};

const FETCH_EVERY: Duration = Duration::from_secs(180);

impl SourcePanel {
    fn choose_branch(
        &mut self,
        title: &'static str,
        remote_too: bool,
        then: impl Fn(&mut Self, String, &mut Context<Self>) + Clone + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(root), Some(repository)) = (self.root.clone(), &self.repository) else {
            return;
        };
        let current = repository.status.branch.clone();
        let mut options = repository.branches.clone();
        self.attempt(
            root,
            "Reading branches",
            move |root| combine::remote_branches(&root),
            move |_, remote, window, cx| {
                let kept = remote.into_iter().filter(|name| {
                    let local = name.split_once('/').map_or("", |(_, name)| name);
                    remote_too || !options.iter().any(|known| known == local)
                });
                let kept = kept.collect::<Vec<_>>();
                options.extend(kept);
                options.retain(|name| *name != current);
                let this = cx.entity();
                window.defer(cx, move |window, cx| {
                    pick(
                        title,
                        options,
                        move |branch, _, cx| {
                            this.update(cx, |this, cx| then(this, branch, cx));
                        },
                        window,
                        cx,
                    );
                });
            },
            window,
            cx,
        );
    }

    pub(super) fn switch_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_branch(
            "Switch to a branch",
            false,
            |this, branch, cx| {
                let local = this
                    .repository
                    .as_ref()
                    .is_some_and(|repository| repository.branches.contains(&branch));
                this.work(
                    "Switching branch",
                    "Switched branch",
                    move |root| {
                        if local {
                            git::switch(&root, &branch)
                        } else {
                            combine::switch_to_remote(&root, &branch)
                        }
                    },
                    cx,
                );
            },
            window,
            cx,
        );
    }

    pub(super) fn merge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_branch(
            "Merge a branch into this one",
            true,
            |this, branch, cx| {
                this.work(
                    "Merging",
                    "Branch merged",
                    move |root| combine::merge(&root, &branch),
                    cx,
                );
            },
            window,
            cx,
        );
    }

    pub(super) fn rebase(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_branch(
            "Put this branch's commits on top of",
            true,
            |this, branch, cx| {
                this.work(
                    "Rebasing",
                    "Branch rebased",
                    move |root| combine::rebase(&root, &branch),
                    cx,
                );
            },
            window,
            cx,
        );
    }

    pub(super) fn both_sides(&self) -> Option<(u32, u32)> {
        let status = &self.repository.as_ref()?.status;
        (status.ahead > 0 && status.behind > 0).then_some((status.ahead, status.behind))
    }

    pub(super) fn pull_menu_for_both(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        let this = cx.entity();
        PopupMenu::build(window, cx, move |menu, _, _| {
            [
                ("Pull, then put your commits on top", true),
                ("Pull and merge", false),
            ]
            .into_iter()
            .fold(menu.min_w(px(220.)), |menu, (label, rebase)| {
                menu.item(entry(&this, label, move |this, _, cx| {
                    this.work(
                        "Pulling",
                        "Pulled",
                        move |root| combine::pull(&root, rebase),
                        cx,
                    );
                }))
            })
        })
    }

    pub(super) fn push_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(root), Some((_, behind))) = (self.root.clone(), self.both_sides()) else {
            return;
        };
        let this = cx.entity();
        dialogs::confirm(
            "Replace the remote branch?",
            format!(
                "The remote branch has {} that yours does not, and loses them. Git refuses if someone pushed since your last fetch.",
                plural(behind as usize, "commit")
            ),
            "Replace it",
            move |_, cx| {
                let root = root.clone();
                this.update(cx, |this, cx| {
                    this.work_at(
                        root,
                        "Pushing",
                        "Pushed",
                        |root| combine::push_over(&root),
                        cx,
                    );
                });
            },
            window,
            cx,
        );
    }

    pub(super) fn fetch_by_itself(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let recent = self
            .fetched
            .as_ref()
            .is_some_and(|(known, when)| *known == root && when.elapsed() < FETCH_EVERY);
        let linked = self
            .repository
            .as_ref()
            .is_some_and(|repository| repository.status.upstream.is_some());
        if recent || !linked || self.busy.is_some() || !self.hub.read(cx).settings.fetch_by_itself {
            return;
        }
        self.fetched = Some((root.clone(), Instant::now()));
        let fetching = cx.background_spawn(async move { combine::fetch_quietly(&root) });
        cx.spawn(async move |this, cx| {
            if fetching.await {
                this.update(cx, |this, cx| this.refresh(cx)).ok();
            }
        })
        .detach();
    }

    pub(super) fn waiting(
        &self,
        underway: Underway,
        repository: &Repository,
        cx: &mut Context<Self>,
    ) -> Div {
        let ink = ink(cx);
        let left = repository
            .status
            .unstaged
            .iter()
            .filter(|file| file.change == Change::Conflicted)
            .count();
        h_flex()
            .px_2()
            .py_1()
            .gap_2()
            .rounded(px(6.))
            .bg(ink.raised)
            .text_size(px(12.))
            .child(icon(IconName::TriangleAlert, 13.).text_color(ink.warning))
            .child(div().flex_1().min_w_0().truncate().child(if left == 0 {
                format!("{} is ready to go on", underway.name())
            } else {
                format!("{}: {} to solve", underway.name(), plural(left, "file"))
            }))
            .child(
                Button::new("give-up")
                    .ghost()
                    .xsmall()
                    .label("Give up")
                    .disabled(self.busy.is_some())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.give_up(underway, window, cx);
                    })),
            )
            .child(
                Button::new("go-on")
                    .primary()
                    .xsmall()
                    .label("Continue")
                    .disabled(self.busy.is_some() || left > 0)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.work(
                            "Continuing",
                            "Done",
                            move |root| combine::go_on(&root, underway),
                            cx,
                        );
                    })),
            )
    }

    fn give_up(&mut self, underway: Underway, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let this = cx.entity();
        dialogs::confirm(
            "Give up and go back?",
            "The branch goes back to how it was before. What you solved so far is lost.".to_owned(),
            "Go back",
            move |_, cx| {
                let root = root.clone();
                this.update(cx, |this, cx| {
                    this.work_at(
                        root,
                        "Going back",
                        "The branch is back to how it was",
                        move |root| combine::abort(&root, underway),
                        cx,
                    );
                });
            },
            window,
            cx,
        );
    }
}
