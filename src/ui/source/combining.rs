use super::manage::entry;
use super::picker::pick;
use super::{DETACHED, SourcePanel};
use crate::git::combine::{self, Underway};
use crate::git::{self, Change, Commit, Repository};
use crate::theme::{corner, ink};
use crate::ui::asker::About;
use crate::ui::parts::{HubExt, confirm, one_line, plural, small_button, spawn_then};
use crate::ui::{Open, icon};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::{Disableable, h_flex};
use gpui_kit::*;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const FETCH_EVERY: Duration = Duration::from_secs(180);

impl SourcePanel {
    fn choose_branch(
        &mut self,
        title: &'static str,
        remote_too: bool,
        then: impl Fn(&mut Self, PathBuf, String, &mut Context<Self>) + Clone + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(root), Some(repository)) = (self.root.clone(), &self.repository) else {
            return;
        };
        let current = repository.status.branch.clone();
        let mut options = repository.branches.clone();
        self.attempt(
            root.clone(),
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
                            this.update(cx, |this, cx| then(this, root.clone(), branch, cx));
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
        let local = self.repository.as_ref();
        let local = local.map_or_else(Vec::new, |repository| repository.branches.clone());
        self.choose_branch(
            "Switch to a branch",
            false,
            move |this, root, branch, cx| {
                let is_local = local.contains(&branch);
                this.work_at(
                    root,
                    "Switching branch",
                    "Switched branch",
                    move |root| {
                        if is_local {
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
            |this, root, branch, cx| {
                let job = move |root: PathBuf| combine::merge(&root, &branch);
                this.work_at(root, "Merging", "Branch merged", job, cx);
            },
            window,
            cx,
        );
    }

    pub(super) fn rebase(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_branch(
            "Put this branch's commits on top of",
            true,
            |this, root, branch, cx| {
                let job = move |root: PathBuf| combine::rebase(&root, &branch);
                this.work_at(root, "Rebasing", "Branch rebased", job, cx);
            },
            window,
            cx,
        );
    }

    pub(super) fn review_changes(&mut self, cx: &mut Context<Self>) {
        let Some(root) = &self.root else {
            return;
        };
        let about = About::review(
            "Uncommitted changes".to_owned(),
            "The review is about everything that is not committed: `git diff HEAD` shows it, and `git ls-files --others --exclude-standard` names the new files, which are not in that.",
            root,
        );
        self.hub.open(Open::About(about), cx);
    }

    pub(super) fn review_commit(&mut self, commit: &Commit, cx: &mut Context<Self>) {
        let Some(root) = &self.root else {
            return;
        };
        let about = About::review(
            format!("Commit {}", commit.hash),
            &format!(
                "The review is about commit {} (\"{}\" by {}): `git show --first-parent {0}` shows it.",
                commit.hash, commit.subject, commit.author
            ),
            root,
        );
        self.hub.open(Open::About(about), cx);
    }

    pub(super) fn review_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repository) = &self.repository else {
            return;
        };
        let current = match repository.status.branch.as_str() {
            DETACHED => "HEAD".to_owned(),
            branch => branch.to_owned(),
        };
        self.choose_branch(
            "Review this branch against",
            true,
            move |this, root, branch, cx| {
                let about = About::review(
                    format!("{current} against {branch}"),
                    &format!(
                        "The review is about what {current} adds to {branch}: `git diff {branch}...{current}` shows it from where the two parted, and `git log {branch}..{current}` lists its commits. What is not committed is not part of it."
                    ),
                    &root,
                );
                this.hub.open(Open::About(about), cx);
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
        confirm(
            &cx.entity(),
            "Replace the remote branch?",
            format!(
                "The remote branch has {} that yours does not, and loses them. Git refuses if someone pushed since your last fetch.",
                plural(behind as usize, "commit")
            ),
            "Replace it",
            move |this, _, cx| {
                let job = |root: PathBuf| combine::push_over(&root);
                this.work_at(root.clone(), "Pushing", "Pushed", job, cx);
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
        let fetching = async move { combine::fetch_quietly(&root) };
        spawn_then(cx, fetching, |this, fetched, cx| {
            if fetched {
                this.refresh(cx);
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
            .rounded(corner(6.))
            .bg(ink.raised)
            .text_size(px(12.))
            .child(icon(IconName::TriangleAlert, 13.).text_color(ink.warning))
            .child(one_line(if left == 0 {
                format!("{} is ready to go on", underway.name())
            } else {
                format!("{}: {} to solve", underway.name(), plural(left, "file"))
            }))
            .child(
                small_button("give-up", "Give up")
                    .ghost()
                    .disabled(self.busy.is_some())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.give_up(underway, window, cx);
                    })),
            )
            .child(
                small_button("go-on", "Continue")
                    .primary()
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
        confirm(
            &cx.entity(),
            "Give up and go back?",
            "The branch goes back to how it was before. What you solved so far is lost.".to_owned(),
            "Go back",
            move |this, _, cx| {
                this.work_at(
                    root.clone(),
                    "Going back",
                    "The branch is back to how it was",
                    move |root| combine::abort(&root, underway),
                    cx,
                );
            },
            window,
            cx,
        );
    }
}
