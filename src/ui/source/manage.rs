use super::{Line, Section, SourcePanel, dialogs};
use crate::git::Change;
use crate::git::combine;
use crate::git::manage::{self, Removal};
use crate::system::REVEAL;
use crate::ui::asker::About;
use crate::ui::{Open, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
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

pub fn plural(count: usize, one: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {one}s")
    }
}

impl SourcePanel {
    fn pushed(&self) -> &'static str {
        let pushed = self.repository.as_ref().is_some_and(|repository| {
            repository.status.upstream.is_some() && repository.status.ahead == 0
        });
        if pushed {
            " It has already been pushed, so the next push will be refused."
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
            PopupMenuItem::new(label).on_click(move |_, _, cx| {
                let open = open.clone();
                hub.update(cx, |hub, cx| hub.open(open, cx));
            })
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
                        menu
                    } else {
                        let menu = if file.change == Change::Untracked {
                            let path = file.path.clone();
                            menu.item(entry(&this, "Add to .gitignore", move |this, _, cx| {
                                let path = path.clone();
                                this.work(
                                    "Ignoring",
                                    "Added to .gitignore",
                                    move |root| combine::ignore(&root, &path),
                                    cx,
                                );
                            }))
                        } else {
                            menu
                        };
                        let file = file.clone();
                        menu.item(entry(
                            &this,
                            "Discard change…",
                            move |this, window, cx| {
                                this.confirm_discard(file.clone(), window, cx);
                            },
                        ))
                    }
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
                    };
                    let (hash, from) = (commit.hash.clone(), commit.hash.clone());
                    let reverted = commit.hash.clone();
                    menu.min_w(px(200.))
                        .item(show("Open the commit"))
                        .item(open("Ask an agent", Open::About(about)))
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
                        .item(entry(&this, "Revert this commit", move |this, _, cx| {
                            let hash = reverted.clone();
                            this.work(
                                "Reverting",
                                "Commit reverted",
                                move |root| combine::revert(&root, &hash),
                                cx,
                            );
                        }))
                })
            }
            Line::Stash(at) => {
                let hash = repository.stashes.get(at)?.hash.clone();
                PopupMenu::build(window, cx, move |menu, _, _| {
                    let (applied, popped, dropped) = (hash.clone(), hash.clone(), hash.clone());
                    menu.min_w(px(200.))
                        .item(show("Open the changes"))
                        .item(entry(&this, "Apply", move |this, _, cx| {
                            let hash = applied.clone();
                            this.work(
                                "Applying",
                                "Stash applied",
                                move |root| manage::apply_stash(&root, &hash),
                                cx,
                            );
                        }))
                        .item(entry(&this, "Pop", move |this, _, cx| {
                            let hash = popped.clone();
                            this.work(
                                "Applying",
                                "Stash applied and dropped",
                                move |root| manage::pop_stash(&root, &hash),
                                cx,
                            );
                        }))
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
                    let menu = menu
                        .min_w(px(200.))
                        .item(show("Open as a workspace"))
                        .item(open("Terminal here", Open::Shell(Some(folder.clone()))))
                        .item(
                            PopupMenuItem::new(REVEAL)
                                .on_click(move |_, _, cx| cx.reveal_path(&revealed)),
                        );
                    if !removable {
                        return menu;
                    }
                    let folder = folder.clone();
                    menu.separator().item(entry(
                        &this,
                        "Remove worktree…",
                        move |this, window, cx| {
                            this.remove_worktree(folder.clone(), window, cx);
                        },
                    ))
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
        let fetches = self.hub.read(cx).settings.fetch_by_itself;
        let hub = self.hub.clone();
        PopupMenu::build(window, cx, move |menu, _, _| {
            let menu = menu
                .min_w(px(200.))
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
                .separator();
            let menu = if free {
                menu.item(entry(
                    &this,
                    "Merge a branch into this one…",
                    |this, window, cx| this.merge(window, cx),
                ))
                .item(entry(
                    &this,
                    "Rebase onto a branch…",
                    |this, window, cx| this.rebase(window, cx),
                ))
            } else {
                menu
            };
            let menu = if both {
                menu.item(entry(
                    &this,
                    "Replace the remote branch…",
                    |this, window, cx| this.push_over(window, cx),
                ))
            } else {
                menu
            };
            menu.separator().item(
                PopupMenuItem::new("Fetch every 3 minutes")
                    .checked(fetches)
                    .on_click(move |_, _, cx| {
                        hub.update(cx, |hub, cx| {
                            hub.change_settings(|now| now.fetch_by_itself = !fetches, cx);
                        });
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
            .map(|from| format!("Starts at {from} and switches to it."));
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
        let told = format!("{from} gets the new name.");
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
        let this = cx.entity();
        dialogs::confirm(
            "Delete this branch?",
            format!("{name} is deleted from this repository, not from any remote."),
            "Delete",
            move |window, cx| {
                this.update(cx, |this, cx| {
                    this.delete_checked(root.clone(), name.clone(), false, window, cx);
                });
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
                Removal::Done => this.say("Branch deleted", cx),
                Removal::WouldLose(count) | Removal::WouldLeave(count) => {
                    let panel = cx.entity();
                    dialogs::confirm(
                        "Lose unmerged work?",
                        format!(
                            "{name} has {} that the current branch does not have.",
                            plural(count, "commit")
                        ),
                        "Delete anyway",
                        move |window, cx| {
                            panel.update(cx, |this, cx| {
                                this.delete_checked(
                                    repository.clone(),
                                    name.clone(),
                                    true,
                                    window,
                                    cx,
                                );
                            });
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
            &["Branch name", "Folder, if not the one below"],
            "Create",
            move |typed| {
                Some(if typed[0].is_empty() {
                    "A second folder of this repository on its own branch, made beside it."
                        .to_owned()
                } else {
                    format!(
                        "Goes in {} and opens as a workspace.",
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
                            this.say("Worktree created", cx);
                            this.hub
                                .update(cx, |hub, cx| hub.open(Open::Workspace(made), cx));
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
        let this = cx.entity();
        dialogs::confirm(
            "Remove this worktree?",
            format!(
                "The folder {} is deleted. Its branch stays.",
                folder.display()
            ),
            "Remove",
            move |window, cx| {
                this.update(cx, |this, cx| {
                    this.remove_checked(root.clone(), folder.clone(), false, window, cx);
                });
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
                    Removal::Done => return this.say("Worktree removed", cx),
                    Removal::WouldLose(count) => (
                        "Lose uncommitted changes?",
                        format!(
                            "{} with changes that are not committed",
                            plural(count, "file")
                        ),
                    ),
                    Removal::WouldLeave(count) => (
                        "Lose commits without a branch?",
                        format!("{} that no branch or tag has", plural(count, "commit")),
                    ),
                };
                let panel = cx.entity();
                dialogs::confirm(
                    title,
                    format!(
                        "{} has {told}. They cannot be brought back.",
                        folder.display()
                    ),
                    "Remove anyway",
                    move |window, cx| {
                        panel.update(cx, |this, cx| {
                            this.remove_checked(
                                repository.clone(),
                                folder.clone(),
                                true,
                                window,
                                cx,
                            );
                        });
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
            self.fail("There is nothing to stash", cx);
            return;
        }
        let this = cx.entity();
        dialogs::form(
            "Stash changes",
            &["Message, if you want one"],
            "Stash",
            |_| Some("Puts every change aside, new files too.".to_owned()),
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
        let this = cx.entity();
        dialogs::confirm(
            "Drop this stash?",
            "The changes it holds are thrown away.".to_owned(),
            "Drop",
            move |_, cx| {
                let (hash, root) = (hash.clone(), root.clone());
                this.update(cx, |this, cx| {
                    this.work_at(
                        root,
                        "Dropping",
                        "Stash dropped",
                        move |root| manage::drop_stash(&root, &hash),
                        cx,
                    );
                });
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
            self.fail("There is no commit to amend", cx);
            return;
        };
        let message = self.message.read(cx).value().trim().to_owned();
        let staged = self
            .repository
            .as_ref()
            .map_or(0, |repository| repository.status.staged.len());
        let this = cx.entity();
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
        dialogs::confirm(
            "Amend the last commit?",
            told,
            "Amend",
            move |window, cx| {
                let (message, root) = (message.clone(), root.clone());
                this.update(cx, |this, cx| {
                    this.record(
                        root,
                        message,
                        ("Amending", "Commit amended"),
                        manage::amend,
                        window,
                        cx,
                    );
                });
            },
            window,
            cx,
        );
    }

    fn undo_commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(root), Some(subject)) = (self.root.clone(), self.head_subject()) else {
            self.fail("There is no commit to undo", cx);
            return;
        };
        let this = cx.entity();
        dialogs::confirm(
            "Undo the last commit?",
            format!(
                "\"{subject}\" comes off the branch and its changes stay staged.{}",
                self.pushed()
            ),
            "Undo commit",
            move |_, cx| {
                let root = root.clone();
                this.update(cx, |this, cx| {
                    this.work_at(
                        root,
                        "Undoing",
                        "Commit undone",
                        |root| manage::undo_last_commit(&root),
                        cx,
                    );
                });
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
        let given = message.clone();
        let recorded = root.clone();
        self.attempt(
            root,
            doing,
            move |root| job(&root, &given),
            move |this, (), window, cx| {
                this.messages.remove(&recorded);
                this.message.update(cx, |state, cx| {
                    if state.value().trim() == message {
                        state.set_value("", window, cx);
                    }
                });
                this.say(done, cx);
            },
            window,
            cx,
        );
    }

    fn say(&self, text: &'static str, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| hub.say(text, cx));
    }

    fn fail(&self, text: &'static str, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| hub.fail(text, cx));
    }
}
