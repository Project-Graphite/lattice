use super::{Line, Section, SourcePanel};
use crate::git::Change;
use crate::git::combine;
use crate::git::manage::{self, Removal};
use crate::system::REVEAL;
use crate::ui::asker::About;
use crate::ui::parts::{HubExt, confirm, plural};
use crate::ui::{Hub, Open, dialogs, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::{Path, PathBuf};

pub fn entry(
    this: &Entity<SourcePanel>,
    label: impl Into<SharedString>,
    run: impl Fn(&mut SourcePanel, &mut Window, &mut Context<SourcePanel>) + 'static,
) -> PopupMenuItem {
    let this = this.clone();
    let run = std::rc::Rc::new(run);
    PopupMenuItem::new(label.into()).on_click(move |_, window, _| {
        let (this, run) = (this.clone(), run.clone());
        window.on_next_frame(move |window, cx| {
            this.update(cx, |this, cx| run(this, window, cx));
        });
    })
}

pub fn act_on(
    this: &Entity<SourcePanel>,
    label: impl Into<SharedString>,
    (doing, done): (&'static str, &'static str),
    job: fn(&Path, &str) -> Result<(), String>,
    target: String,
) -> PopupMenuItem {
    entry(this, label, move |this, _, cx| {
        let target = target.clone();
        this.work(doing, done, move |root| job(&root, &target), cx);
    })
}

impl SourcePanel {
    fn pushed(&self) -> &'static str {
        let pushed = self.repository.as_ref().is_some_and(|repository| {
            repository.status.upstream.is_some() && repository.status.ahead == 0
        });
        if pushed {
            " Already pushed; the next push will be refused."
        } else {
            ""
        }
    }

    pub(super) fn header_tool(
        &self,
        section: Section,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (id, glyph, tip) = match section {
            Section::Staged => ("unstage-all", IconName::Minus, "Unstage all"),
            Section::Changes => ("stage-all", IconName::Plus, "Stage all"),
            Section::Worktrees => ("new-worktree", IconName::Plus, "New worktree for an agent"),
            Section::Stashes | Section::Commits | Section::Pull | Section::Open => return None,
        };
        Some(
            tool(id, glyph, tip)
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    if section == Section::Worktrees {
                        this.new_worktree(window, cx);
                        return;
                    }
                    let staged = section == Section::Staged;
                    let status = this.repository.clone().unwrap_or_default().status;
                    let files = if staged {
                        status.staged
                    } else {
                        status.unstaged
                    };
                    this.stage(files, staged, cx);
                }))
                .into_any_element(),
        )
    }

    pub(super) fn row_menu(
        &self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<PopupMenu>> {
        let line = self.lines.get(index)?.clone();
        let repository = self.repository.clone()?;
        let root = self.root.clone()?;
        let (this, hub) = (cx.entity(), self.hub.clone());
        let open = move |label: &'static str, open: Open| {
            let hub = hub.clone();
            PopupMenuItem::new(label).on_click(move |_, _, cx| hub.open(open.clone(), cx))
        };
        let shown = line.clone();
        let show = move |label: &'static str| {
            let shown = shown.clone();
            entry(&this, label, move |this, window, cx| {
                this.activate(shown.clone(), window, cx);
            })
        };
        let this = cx.entity();
        Some(match line {
            Line::Header(..) | Line::NewPull | Line::PullNote => return None,
            Line::Pull | Line::Review | Line::Check(_) | Line::Listed(_) => {
                return self.pull_menu(line, window, cx);
            }
            Line::File(file, staged) => {
                let path = file.on_disk(&root);
                PopupMenu::build(window, cx, move |menu, _, _| {
                    let menu = menu
                        .min_w(px(200.))
                        .item(show("Open the changes"))
                        .item(open("Open the file", Open::File(path.clone())))
                        .item(open("File history", Open::History { path, lines: None }))
                        .separator();
                    let toggled = file.clone();
                    let menu = menu.item(entry(
                        &this,
                        if staged { "Unstage" } else { "Stage" },
                        move |this, _, cx| {
                            this.stage(vec![toggled.clone()], staged, cx);
                        },
                    ));
                    if staged || file.change == Change::Conflicted {
                        return menu;
                    }
                    menu.when(file.change == Change::Untracked, |menu| {
                        menu.item(act_on(
                            &this,
                            "Add to .gitignore",
                            ("Ignoring", "Added to .gitignore"),
                            combine::ignore,
                            file.path.clone(),
                        ))
                    })
                    .item(entry(
                        &this,
                        "Discard change…",
                        move |this, window, cx| {
                            this.confirm_discard(file.clone(), window, cx);
                        },
                    ))
                })
            }
            Line::Commit(at) => {
                let commit = repository.commits.get(at)?.clone();
                PopupMenu::build(window, cx, move |menu, _, _| {
                    let about = About {
                        label: format!("Commit {}", commit.hash),
                        text: format!(
                            "This is about commit {} (\"{}\" by {}).",
                            commit.hash, commit.subject, commit.author
                        ),
                        folder: Some(root.clone()),
                        ..About::default()
                    };
                    let (hash, from) = (commit.hash.clone(), commit.hash.clone());
                    let reviewed = commit.clone();
                    menu.min_w(px(200.))
                        .item(show("Open the commit"))
                        .item(open("Ask an agent", Open::About(about)))
                        .item(entry(&this, "Ask for a review", move |this, _, cx| {
                            this.review_commit(&reviewed, cx);
                        }))
                        .item(entry(&this, "Copy the hash", move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(hash.clone()));
                        }))
                        .item(entry(
                            &this,
                            "New branch here…",
                            move |this, window, cx| {
                                this.new_branch(Some(from.clone()), window, cx);
                            },
                        ))
                        .item(act_on(
                            &this,
                            "Revert commit",
                            ("Reverting", "Commit reverted"),
                            combine::revert,
                            commit.hash,
                        ))
                })
            }
            Line::Stash(at) => {
                let hash = repository.stashes.get(at)?.hash.clone();
                PopupMenu::build(window, cx, move |menu, _, _| {
                    let dropped = hash.clone();
                    menu.min_w(px(200.))
                        .item(show("Open the changes"))
                        .item(act_on(
                            &this,
                            "Apply",
                            ("Applying", "Stash applied"),
                            manage::apply_stash,
                            hash.clone(),
                        ))
                        .item(act_on(
                            &this,
                            "Pop",
                            ("Applying", "Stash applied and dropped"),
                            manage::pop_stash,
                            hash,
                        ))
                        .separator()
                        .item(entry(&this, "Drop…", move |this, window, cx| {
                            this.drop_stash(dropped.clone(), window, cx);
                        }))
                })
            }
            Line::Worktree(at) => {
                let folder = repository.worktrees.get(at)?.path.clone();
                let removable = at > 0 && root != folder;
                PopupMenu::build(window, cx, move |menu, _, _| {
                    let revealed = folder.clone();
                    menu.min_w(px(200.))
                        .item(show("Open as a workspace"))
                        .item(open("Terminal here", Open::Shell(Some(folder.clone()))))
                        .item(
                            PopupMenuItem::new(REVEAL)
                                .on_click(move |_, _, cx| cx.reveal_path(&revealed)),
                        )
                        .when(removable, |menu| {
                            menu.separator().item(entry(
                                &this,
                                "Remove worktree…",
                                move |this, window, cx| {
                                    this.remove_worktree(folder.clone(), window, cx);
                                },
                            ))
                        })
                })
            }
        })
    }

    pub(super) fn more_menu(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        let this = cx.entity();
        let free = self
            .repository
            .as_ref()
            .is_some_and(|repository| repository.underway.is_none());
        let both = self.both_sides().is_some();
        let changed = self.repository.as_ref().is_some_and(|repository| {
            !repository.status.staged.is_empty() || !repository.status.unstaged.is_empty()
        });
        let fetches = self.hub.read(cx).settings.fetch_by_itself;
        let hub = self.hub.clone();
        PopupMenu::build(window, cx, move |menu, _, _| {
            menu.min_w(px(200.))
                .item(entry(&this, "Amend last commit", |this, window, cx| {
                    this.amend(window, cx);
                }))
                .item(entry(&this, "Undo last commit…", |this, window, cx| {
                    this.undo_commit(window, cx);
                }))
                .separator()
                .item(entry(&this, "Stash changes…", |this, window, cx| {
                    this.stash(window, cx);
                }))
                .separator()
                .when(changed, |menu| {
                    menu.item(entry(
                        &this,
                        "Ask for a review of the changes",
                        |this, _, cx| this.review_changes(cx),
                    ))
                })
                .item(entry(
                    &this,
                    "Ask for branch review…",
                    |this, window, cx| this.review_branch(window, cx),
                ))
                .separator()
                .when(free, |menu| {
                    menu.item(entry(
                        &this,
                        "Merge branch into current…",
                        |this, window, cx| this.merge(window, cx),
                    ))
                    .item(entry(
                        &this,
                        "Rebase onto a branch…",
                        |this, window, cx| this.rebase(window, cx),
                    ))
                })
                .when(both, |menu| {
                    menu.item(entry(
                        &this,
                        "Force-push (with lease)…",
                        |this, window, cx| this.push_over(window, cx),
                    ))
                })
                .separator()
                .item(
                    PopupMenuItem::new("Fetch every 3 minutes")
                        .checked(fetches)
                        .on_click(move |_, _, cx| {
                            hub.change_settings(|now| now.fetch_by_itself = !fetches, cx);
                        }),
                )
        })
    }

    pub(super) fn new_branch(
        &mut self,
        from: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let this = cx.entity();
        let told = from
            .as_ref()
            .map(|from| format!("Create and switch to a branch starting at {from}."));
        dialogs::form(
            "New branch",
            &["Branch name"],
            "Create",
            move |_| told.clone(),
            move |typed, _, cx| {
                let (name, from, root) = (typed[0].clone(), from.clone(), root.clone());
                if name.is_empty() {
                    return false;
                }
                this.update(cx, |this, cx| {
                    this.work_at(
                        root,
                        "Creating branch",
                        "Branch created",
                        move |root| manage::create_branch(&root, &name, from.as_deref()),
                        cx,
                    );
                });
                true
            },
            window,
            cx,
        );
    }

    pub(super) fn rename_branch(
        &mut self,
        from: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let this = cx.entity();
        let told = format!("Rename {from}.");
        dialogs::form(
            "Rename branch",
            &["New name"],
            "Rename",
            move |_| Some(told.clone()),
            move |typed, _, cx| {
                let (from, to, root) = (from.clone(), typed[0].clone(), root.clone());
                if to.is_empty() {
                    return false;
                }
                this.update(cx, |this, cx| {
                    this.work_at(
                        root,
                        "Renaming",
                        "Branch renamed",
                        move |root| manage::rename_branch(&root, &from, &to),
                        cx,
                    );
                });
                true
            },
            window,
            cx,
        );
    }

    pub(super) fn delete_branch(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root.clone() else {
            return;
        };
        confirm(
            &cx.entity(),
            "Delete branch?",
            format!("Deletes {name} locally. Remote branches are unchanged."),
            "Delete",
            move |this, window, cx| {
                this.delete_checked(root.clone(), name.clone(), false, window, cx);
            },
            window,
            cx,
        );
    }

    fn delete_checked(
        &mut self,
        root: PathBuf,
        name: String,
        lose: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (branch, repository) = (name.clone(), root.clone());
        self.attempt(
            root.clone(),
            "Deleting",
            move |root| manage::delete_branch(&root, &branch, lose),
            move |this, removal, window, cx| match removal {
                Removal::Done => this.hub.say("Branch deleted", cx),
                Removal::WouldLose(count) | Removal::WouldLeave(count) => {
                    confirm(
                        &cx.entity(),
                        "Lose unmerged work?",
                        format!(
                            "{name} contains {} missing from the current branch.",
                            plural(count, "commit")
                        ),
                        "Delete anyway",
                        move |this, window, cx| {
                            this.delete_checked(repository.clone(), name.clone(), true, window, cx);
                        },
                        window,
                        cx,
                    );
                }
            },
            window,
            cx,
        );
    }

    fn new_worktree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((root, main)) = self.root.clone().zip(
            self.repository
                .as_ref()
                .and_then(|repository| repository.worktrees.first())
                .map(|worktree| worktree.path.clone()),
        ) else {
            return;
        };
        let this = cx.entity();
        let place = move |branch: &str, folder: &str| {
            if folder.is_empty() {
                manage::worktree_folder(&main, branch)
            } else {
                main.parent().unwrap_or(&main).join(folder)
            }
        };
        let shown = place.clone();
        dialogs::form(
            "New worktree for an agent",
            &["Branch name", "Folder (optional)"],
            "Create",
            move |typed| {
                Some(if typed[0].is_empty() {
                    "Create a separate folder for the repository on its own branch beside the original."
                        .to_owned()
                } else {
                    format!(
                        "Creates the worktree in {} and opens it as a workspace.",
                        shown(&typed[0], &typed[1]).display()
                    )
                })
            },
            move |typed, window, cx| {
                let branch = typed[0].clone();
                if branch.is_empty() {
                    return false;
                }
                let folder = place(&branch, &typed[1]);
                this.update(cx, |this, cx| {
                    let made = folder.clone();
                    this.attempt(
                        root.clone(),
                        "Creating worktree",
                        move |root| manage::add_worktree(&root, &branch, &folder),
                        move |this, (), _, cx| {
                            this.hub.say("Worktree created", cx);
                            this.hub.open(Open::Workspace(made), cx);
                        },
                        window,
                        cx,
                    );
                });
                true
            },
            window,
            cx,
        );
    }

    fn remove_worktree(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        confirm(
            &cx.entity(),
            "Remove worktree?",
            format!("Deletes folder {} and keeps its branch.", folder.display()),
            "Remove",
            move |this, window, cx| {
                this.remove_checked(root.clone(), folder.clone(), false, window, cx);
            },
            window,
            cx,
        );
    }

    fn remove_checked(
        &mut self,
        root: PathBuf,
        folder: PathBuf,
        lose: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (removed, repository) = (folder.clone(), root.clone());
        self.attempt(
            root,
            "Removing",
            move |root| manage::remove_worktree(&root, &removed, lose),
            move |this, removal, window, cx| {
                let (title, told) = match removal {
                    Removal::Done => return this.hub.say("Worktree removed", cx),
                    Removal::WouldLose(count) => (
                        "Lose uncommitted changes?",
                        format!("{} with uncommitted changes", plural(count, "file")),
                    ),
                    Removal::WouldLeave(count) => (
                        "Lose commits without a branch?",
                        format!(
                            "{} unreachable from any branch or tag",
                            plural(count, "commit")
                        ),
                    ),
                };
                confirm(
                    &cx.entity(),
                    title,
                    format!(
                        "{} contains {told}. Removing the worktree permanently discards them.",
                        folder.display()
                    ),
                    "Remove anyway",
                    move |this, window, cx| {
                        this.remove_checked(repository.clone(), folder.clone(), true, window, cx);
                    },
                    window,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    fn stash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let changed = self.repository.as_ref().is_some_and(|repository| {
            !repository.status.staged.is_empty() || !repository.status.unstaged.is_empty()
        });
        if !changed {
            self.hub.fail("Nothing to stash", cx);
            return;
        }
        let this = cx.entity();
        dialogs::form(
            "Stash changes",
            &["Optional message"],
            "Stash",
            |_| Some("Stash all changes, including new files.".to_owned()),
            move |typed, _, cx| {
                let (message, root) = (typed[0].clone(), root.clone());
                this.update(cx, |this, cx| {
                    this.work_at(
                        root,
                        "Stashing",
                        "Changes stashed",
                        move |root| manage::stash(&root, &message),
                        cx,
                    );
                });
                true
            },
            window,
            cx,
        );
    }

    fn drop_stash(&mut self, hash: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        confirm(
            &cx.entity(),
            "Drop stash?",
            "Discards changes saved in the stash.".to_owned(),
            "Drop",
            move |this, _, cx| {
                let (hash, root) = (hash.clone(), root.clone());
                this.work_at(
                    root,
                    "Dropping",
                    "Stash dropped",
                    move |root| manage::drop_stash(&root, &hash),
                    cx,
                );
            },
            window,
            cx,
        );
    }

    pub(super) fn head_subject(&self) -> Option<String> {
        self.repository
            .as_ref()?
            .commits
            .iter()
            .find(|commit| commit.is_head())
            .map(|commit| commit.subject.clone())
    }

    fn amend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(root), Some(subject)) = (self.root.clone(), self.head_subject()) else {
            self.hub.fail("No commit to amend", cx);
            return;
        };
        let message = self.message.read(cx).value().trim().to_owned();
        let staged = self
            .repository
            .as_ref()
            .map_or(0, |repository| repository.status.staged.len());
        let told = format!(
            "\"{subject}\" takes in {} and {}.{}",
            plural(staged, "staged file"),
            if message.is_empty() {
                "keeps its message"
            } else {
                "gets the message you typed"
            },
            self.pushed()
        );
        confirm(
            &cx.entity(),
            "Amend the last commit?",
            told,
            "Amend",
            move |this, window, cx| {
                let (message, root) = (message.clone(), root.clone());
                this.record(
                    root,
                    message,
                    ("Amending", "Commit amended"),
                    manage::amend,
                    window,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    fn undo_commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(root), Some(subject)) = (self.root.clone(), self.head_subject()) else {
            self.hub.fail("No commit to undo", cx);
            return;
        };
        confirm(
            &cx.entity(),
            "Undo the last commit?",
            format!(
                "\"{subject}\" will be removed from the branch. Its changes stay staged.{}",
                self.pushed()
            ),
            "Undo commit",
            move |this, _, cx| {
                let root = root.clone();
                this.work_at(
                    root,
                    "Undoing",
                    "Commit undone",
                    |root| manage::undo_last_commit(&root),
                    cx,
                );
            },
            window,
            cx,
        );
    }

    pub(super) fn record(
        &mut self,
        root: PathBuf,
        message: String,
        (doing, done): (&'static str, &'static str),
        job: impl FnOnce(&Path, &str) -> Result<(), String> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (at, kept, given) = (root.clone(), root.clone(), message.clone());
        let written = message.clone();
        self.carry_out(
            root,
            (doing, done),
            move |root| job(root, &message),
            (
                move |hub: &mut Hub, cx: &mut Context<Hub>| {
                    let known = hub.state.commit_messages.get(&kept);
                    if known.is_some_and(|known| known.trim() == written) {
                        hub.keep_commit_message(&kept, "", cx);
                    }
                },
                move |this: &mut Self, is_done, window: &mut Window, cx: &mut Context<Self>| {
                    let is_used = is_done
                        && this.root.as_ref() == Some(&at)
                        && this.message.read(cx).value().trim() == given;
                    if is_used {
                        this.put_message(this.kept_message(cx), window, cx);
                    }
                },
            ),
            window,
            cx,
        );
    }

    pub(super) fn carry_out(
        &mut self,
        root: PathBuf,
        (doing, done): (&'static str, &'static str),
        job: impl FnOnce(&Path) -> Result<(), String> + Send + 'static,
        (used, then): (
            impl FnOnce(&mut Hub, &mut Context<Hub>) + 'static,
            impl FnOnce(&mut Self, bool, &mut Window, &mut Context<Self>) + 'static,
        ),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(doing);
        cx.notify();
        let at = root.clone();
        let working = cx.background_spawn(async move { job(&root) });
        let (this, window) = (cx.weak_entity(), window.window_handle());
        let then = move |is_done: bool, cx: &mut App| {
            window
                .update(cx, |_, window, cx| {
                    this.update(cx, |this, cx| {
                        this.busy = None;
                        then(this, is_done, window, cx);
                        this.read_again(&at, cx);
                        cx.notify();
                    })
                    .ok();
                })
                .ok();
        };
        self.hub.update(cx, |hub, cx| {
            hub.carry_out(done, working, used, then, cx);
        });
    }
}
