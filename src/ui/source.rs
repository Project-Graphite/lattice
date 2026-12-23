use super::desk::{Desk, DeskEvent};
use super::{Hub, HubEvent, Open, empty, heading, icon, panel_header, row, tool};
use crate::git::{self, Change, FileChange, Repository};
use crate::theme::{MONO_FONT, ink};
use crate::wsl;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{Disableable, ElementExt, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::Cell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

const ROW: Pixels = px(26.);
const EVERY: Duration = Duration::from_secs(5);

#[derive(Clone)]
enum Line {
    Header(&'static str, usize),
    File(FileChange, bool),
    Commit(usize),
}

pub struct SourcePanel {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    root: Option<PathBuf>,
    pub repository: Option<Repository>,
    problem: Option<String>,
    message: Entity<TextareaState>,
    lines: Vec<Line>,
    under_branch: Rc<Cell<Point<Pixels>>>,
    busy: Option<&'static str>,
    _reading: Option<Task<()>>,
    _working: Option<Task<()>>,
    _watching: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

pub enum SourceEvent {
    Menu(Point<Pixels>, Entity<PopupMenu>),
}

impl EventEmitter<SourceEvent> for SourcePanel {}

impl SourcePanel {
    pub fn new(desk: Entity<Desk>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = desk.read(cx).hub.clone();
        let mut this = Self {
            _subscriptions: [
                cx.subscribe(&hub, |this, _, event, cx| {
                    if matches!(event, HubEvent::Customised) {
                        this.show_folder(cx);
                    }
                }),
                cx.subscribe(&desk, |this, _, event, cx| {
                    if matches!(event, DeskEvent::FolderChanged) {
                        this.show_folder(cx);
                    }
                }),
            ],
            hub,
            desk,
            root: None,
            repository: None,
            problem: None,
            message: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .placeholder("Commit message")
                    .auto_grow(2, 8)
            }),
            lines: Vec::new(),
            under_branch: Rc::default(),
            busy: None,
            _reading: None,
            _working: None,
            _watching: None,
        };
        this.show_folder(cx);
        this
    }

    fn show_folder(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let root = self
            .desk
            .read(cx)
            .folder
            .as_deref()
            .filter(|_| hub.on("git"))
            .and_then(git::root);
        if root.is_some() && root == self.root {
            return;
        }
        self.root = root;
        self.repository = None;
        self.lines.clear();
        self.refresh(cx);
    }

    pub fn set_watching(&mut self, watching: bool, cx: &mut Context<Self>) {
        if watching == self._watching.is_some() {
            return;
        }
        self._watching = watching.then(|| {
            cx.spawn(async move |this, cx| {
                let mut seen = None;
                while this
                    .update(cx, |this, cx| {
                        let share = this.root.as_deref().and_then(wsl::generation);
                        let now = share.map(|share| (this.root.clone(), share));
                        if now.is_none() || now != seen {
                            seen = now;
                            this.refresh(cx);
                        }
                    })
                    .is_ok()
                {
                    cx.background_executor().timer(EVERY).await;
                }
            })
        });
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            cx.notify();
            return;
        };
        let reading = cx.background_spawn(async move { git::repository(&root) });
        self._reading = Some(cx.spawn(async move |this, cx| {
            let found = reading.await;
            this.update(cx, |this, cx| match found {
                Ok(repository) => {
                    if this.repository.as_ref() != Some(&repository) {
                        this.arrange(&repository);
                        this.repository = Some(repository);
                        cx.notify();
                    }
                    this.problem = None;
                }
                Err(problem) => {
                    this.problem = Some(problem);
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    fn arrange(&mut self, repository: &Repository) {
        self.lines.clear();
        for (name, files, staged) in [
            ("Staged", &repository.status.staged, true),
            ("Changes", &repository.status.unstaged, false),
        ] {
            if !files.is_empty() {
                self.lines.push(Line::Header(name, files.len()));
                self.lines
                    .extend(files.iter().map(|file| Line::File(file.clone(), staged)));
            }
        }
        if !repository.commits.is_empty() {
            self.lines
                .push(Line::Header("Recent commits", repository.commits.len()));
            self.lines
                .extend((0..repository.commits.len()).map(Line::Commit));
        }
    }

    fn work(
        &mut self,
        doing: &'static str,
        done: &'static str,
        job: impl FnOnce(PathBuf) -> Result<(), String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root.clone().filter(|_| self.busy.is_none()) else {
            return;
        };
        self.busy = Some(doing);
        cx.notify();
        let working = cx.background_spawn(async move { job(root) });
        self._working = Some(cx.spawn(async move |this, cx| {
            let result = working.await;
            this.update(cx, |this, cx| {
                this.busy = None;
                this.hub.update(cx, |hub, cx| match result {
                    Ok(()) if done.is_empty() => {}
                    Ok(()) => hub.say(done, cx),
                    Err(error) => hub.fail(error, cx),
                });
                this.refresh(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let message = self.message.read(cx).value().trim().to_owned();
        let Some(repository) = &self.repository else {
            return;
        };
        if message.is_empty() {
            return;
        }
        let all = repository.status.staged.is_empty().then(|| {
            repository
                .status
                .unstaged
                .iter()
                .map(|file| file.path.clone())
                .collect::<Vec<_>>()
        });
        self.message
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.work(
            "Committing",
            "Committed",
            move |root| {
                if let Some(paths) = all {
                    git::stage(&root, &paths)?;
                }
                git::commit(&root, &message)
            },
            cx,
        );
    }

    fn branch_menu(&self, window: &mut Window, cx: &mut Context<Self>) -> Entity<PopupMenu> {
        let this = cx.entity();
        let repository = self.repository.clone().unwrap_or_default();
        PopupMenu::build(window, cx, move |menu, _, _| {
            let current = repository.status.branch;
            repository.branches.into_iter().take(40).fold(
                menu.min_w(px(220.)).max_h(px(420.)).scrollable(true),
                |menu, branch| {
                    let this = this.clone();
                    let checked = branch == current;
                    menu.item(
                        PopupMenuItem::new(branch.clone())
                            .checked(checked)
                            .on_click(move |_, _, cx| {
                                let branch = branch.clone();
                                this.update(cx, |this, cx| {
                                    this.work(
                                        "Switching branch",
                                        "Switched branch",
                                        move |root| git::switch(&root, &branch),
                                        cx,
                                    );
                                });
                            }),
                    )
                },
            )
        })
    }

    fn confirm_discard(&self, file: FileChange, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (this, file) = (this.clone(), file.clone());
            dialog
                .title("Discard this change?")
                .description(format!(
                    "{} goes back to its last committed state. This cannot be undone.",
                    file.path
                ))
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    let file = file.clone();
                    this.update(cx, |this, cx| {
                        this.work(
                            "Discarding",
                            "Change discarded",
                            move |root| git::discard(&root, &file),
                            cx,
                        );
                    });
                    true
                })
        });
    }

    fn line(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        match self.lines.get(index).cloned() {
            None => div().into_any_element(),
            Some(Line::Header(name, count)) => h_flex()
                .h(ROW)
                .px_3()
                .gap_2()
                .child(heading(name, cx))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(11.5))
                        .text_color(ink.muted)
                        .child(count.to_string()),
                )
                .when(name != "Recent commits", |this| {
                    let staged = name == "Staged";
                    this.child(
                        tool(
                            name,
                            if staged {
                                IconName::Minus
                            } else {
                                IconName::Plus
                            },
                            if staged { "Unstage all" } else { "Stage all" },
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let status = this.repository.clone().unwrap_or_default().status;
                            let files = if staged {
                                status.staged
                            } else {
                                status.unstaged
                            };
                            let paths = files.into_iter().map(|file| file.path).collect::<Vec<_>>();
                            this.work(
                                "Staging",
                                "",
                                move |root| {
                                    if staged {
                                        git::unstage(&root, &paths)
                                    } else {
                                        git::stage(&root, &paths)
                                    }
                                },
                                cx,
                            );
                        })),
                    )
                })
                .into_any_element(),
            Some(Line::File(file, staged)) => {
                let (name, folder) = match file.path.rsplit_once('/') {
                    Some((folder, name)) => (name.to_owned(), folder.to_owned()),
                    None => (file.path.clone(), String::new()),
                };
                let color = match file.change {
                    Change::Added | Change::Untracked => ink.positive,
                    Change::Deleted | Change::Conflicted => ink.danger,
                    Change::Modified | Change::Renamed => ink.warning,
                };
                let (opened, toggled, dropped) = (file.clone(), file.path.clone(), file.clone());
                row(("change", index), false, cx)
                    .group("change")
                    .h(ROW)
                    .cursor_pointer()
                    .text_size(px(13.))
                    .child(
                        div()
                            .w(px(12.))
                            .flex_shrink_0()
                            .font_family(MONO_FONT)
                            .text_size(px(12.))
                            .text_color(color)
                            .child(file.change.letter()),
                    )
                    .child(div().flex_shrink_0().max_w(px(200.)).truncate().child(name))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(ink.muted)
                            .child(folder),
                    )
                    .child(
                        h_flex()
                            .invisible()
                            .group_hover("change", |style| style.visible())
                            .when(!staged, |this| {
                                this.child(
                                    tool(("discard", index), IconName::Undo2, "Discard change")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.confirm_discard(dropped.clone(), window, cx);
                                        })),
                                )
                            })
                            .child(
                                tool(
                                    ("stage", index),
                                    if staged {
                                        IconName::Minus
                                    } else {
                                        IconName::Plus
                                    },
                                    if staged { "Unstage" } else { "Stage" },
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        let paths = vec![toggled.clone()];
                                        this.work(
                                            "Staging",
                                            "",
                                            move |root| {
                                                if staged {
                                                    git::unstage(&root, &paths)
                                                } else {
                                                    git::stage(&root, &paths)
                                                }
                                            },
                                            cx,
                                        );
                                    },
                                )),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(root) = this.root.clone() {
                            let file = opened.clone();
                            this.hub.update(cx, |hub, cx| {
                                hub.open(Open::Diff { root, file, staged }, cx);
                            });
                        }
                    }))
                    .into_any_element()
            }
            Some(Line::Commit(at)) => {
                let Some(commit) = self
                    .repository
                    .as_ref()
                    .and_then(|repository| repository.commits.get(at))
                    .cloned()
                else {
                    return div().into_any_element();
                };
                row(("commit", index), false, cx)
                    .h(ROW)
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_family(MONO_FONT)
                            .text_size(px(11.5))
                            .text_color(ink.muted)
                            .child(commit.hash.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(commit.subject.clone()),
                    )
                    .tooltip({
                        let about = format!("{}, {}", commit.author, commit.when);
                        move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(about.clone())
                                .build(window, cx)
                        }
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(root) = this.root.clone() {
                            let (hash, subject) = (commit.hash.clone(), commit.subject.clone());
                            this.hub.update(cx, |hub, cx| {
                                hub.open(
                                    Open::Commit {
                                        root,
                                        hash,
                                        subject,
                                    },
                                    cx,
                                );
                            });
                        }
                    }))
                    .into_any_element()
            }
        }
    }

    fn top(&self, repository: &Repository, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let status = &repository.status;
        let changes = status.staged.len() + status.unstaged.len();
        let ready = !self.message.read(cx).value().trim().is_empty() && changes > 0;
        let push_status = status.clone();
        v_flex()
            .px_3()
            .pb_3()
            .gap_2()
            .border_b_1()
            .border_color(ink.outline)
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        h_flex()
                            .id("branch")
                            .flex_1()
                            .min_w_0()
                            .h(px(26.))
                            .px_2()
                            .gap_1p5()
                            .rounded(px(6.))
                            .bg(ink.raised)
                            .cursor_pointer()
                            .hover(|style| style.bg(ink.overlay))
                            .text_size(px(12.5))
                            .child(icon(IconName::GitBranch, 13.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(status.branch.clone()),
                            )
                            .child(icon(IconName::ChevronDown, 12.).text_color(ink.muted))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    let menu = this.branch_menu(window, cx);
                                    cx.emit(SourceEvent::Menu(this.under_branch.get(), menu));
                                }),
                            )
                            .on_prepaint({
                                let under_branch = self.under_branch.clone();
                                move |bounds, _, _| {
                                    under_branch.set(bounds.bottom_left() + point(px(0.), px(4.)));
                                }
                            }),
                    )
                    .child(
                        Button::new("pull")
                            .ghost()
                            .xsmall()
                            .icon(icon(IconName::ArrowDownToLine, 14.))
                            .when(status.behind > 0, |this| {
                                this.label(status.behind.to_string())
                            })
                            .tooltip("Pull")
                            .disabled(self.busy.is_some() || status.upstream.is_none())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.work("Pulling", "Pulled", |root| git::pull(&root), cx);
                            })),
                    )
                    .child(
                        Button::new("push")
                            .ghost()
                            .xsmall()
                            .icon(icon(IconName::ArrowUpFromLine, 14.))
                            .when(status.ahead > 0, |this| {
                                this.label(status.ahead.to_string())
                            })
                            .tooltip("Push")
                            .disabled(self.busy.is_some())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let status = push_status.clone();
                                this.work(
                                    "Pushing",
                                    "Pushed",
                                    move |root| git::push(&root, &status),
                                    cx,
                                );
                            })),
                    ),
            )
            .child(Textarea::new(&self.message).text_size(px(13.)))
            .child(
                Button::new("commit")
                    .primary()
                    .small()
                    .w_full()
                    .label(match self.busy {
                        Some(doing) => doing.to_owned(),
                        None if status.staged.is_empty() && changes > 0 => {
                            "Commit all changes".to_owned()
                        }
                        None => "Commit".to_owned(),
                    })
                    .loading(self.busy.is_some())
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.commit(window, cx))),
            )
    }
}

impl Render for SourcePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let repository = self.repository.clone();
        v_flex()
            .size_full()
            .child(panel_header(
                "Git",
                h_flex().child(
                    tool("fetch", IconName::RefreshCw, "Fetch and refresh").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.work("Fetching", "Fetched", |root| git::fetch(&root), cx);
                        },
                    )),
                ),
                cx,
            ))
            .map(|this| match (repository, &self.root) {
                (_, None) => this.child(empty(
                    IconName::GitBranch,
                    "Not a git repository",
                    "The current folder is not inside a repository.",
                    None,
                    cx,
                )),
                (Some(repository), _) => this.child(self.top(&repository, cx)).child(
                    uniform_list(
                        "changes",
                        self.lines.len(),
                        cx.processor(|this, range: Range<usize>, _, cx| {
                            range.map(|index| this.line(index, cx)).collect()
                        }),
                    )
                    .flex_1()
                    .py_1(),
                ),
                (None, _) => this.when_some(self.problem.clone(), |this, problem| {
                    this.child(div().p_3().child(heading(problem, cx)))
                }),
            })
    }
}
