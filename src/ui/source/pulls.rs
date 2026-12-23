use super::manage::entry;
use super::writing::{self, Writer};
use super::{Line, ROW, Section, SourcePanel};
use crate::gh::{self, Board, Check, Listed, Outcome};
use crate::git::{Repository, brief};
use crate::theme::ink;
use crate::ui::asker::About;
use crate::ui::{Open, icon, row, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::{Disableable, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;

#[derive(Default)]
pub struct Pulls {
    read: Option<(Option<String>, Result<Board, String>)>,
    reading: Option<Task<()>>,
}

fn branch(repository: &Repository) -> Option<String> {
    let branch = &repository.status.branch;
    (branch != super::DETACHED && !repository.commits.is_empty()).then(|| branch.clone())
}

impl SourcePanel {
    pub(super) fn read_pulls(&mut self, fresh: bool, cx: &mut Context<Self>) {
        let (Some(root), Some(repository)) = (self.root.clone(), &self.repository) else {
            return;
        };
        if self.pulls.reading.is_some() && !fresh {
            return;
        }
        let branch = branch(repository);
        let (asked_root, asked) = (root.clone(), branch.clone());
        let reading = cx.background_spawn(async move {
            gh::remembered(&gh::program(), &asked_root, asked.as_deref(), fresh)
        });
        self.pulls.reading = Some(cx.spawn(async move |this, cx| {
            let found = reading.await;
            this.update(cx, |this, cx| {
                this.pulls.reading = None;
                let Some(repository) = this.repository.clone() else {
                    return;
                };
                if this.root.as_ref() != Some(&root) || self::branch(&repository) != branch {
                    return;
                }
                let found = found.map(|board| (branch, board));
                if this.pulls.read != found {
                    this.pulls.read = found;
                    this.arrange(&repository);
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    fn board(&self) -> Option<&Board> {
        self.pulls.read.as_ref()?.1.as_ref().ok()
    }

    pub(super) fn pull_lines(&self, repository: &Repository) -> [Vec<Line>; 2] {
        let branch = branch(repository);
        let Some((_, read)) = self.pulls.read.as_ref().filter(|read| read.0 == branch) else {
            return [Vec::new(), Vec::new()];
        };
        let board = match read {
            Ok(board) => board,
            Err(_) => return [vec![Line::PullNote], Vec::new()],
        };
        let current = match &board.current {
            Some(pull) => [Line::Pull, Line::Review]
                .into_iter()
                .chain((0..pull.checks.len()).map(Line::Check))
                .collect(),
            None if branch.is_some() => vec![Line::NewPull],
            None => Vec::new(),
        };
        [current, (0..board.open.len()).map(Line::Listed).collect()]
    }

    fn check(&self, at: usize) -> Option<(u64, Check)> {
        let pull = self.board()?.current.as_ref()?;
        Some((pull.number, pull.checks.get(at)?.clone()))
    }

    fn listed(&self, at: usize) -> Option<Listed> {
        self.board()?.open.get(at).cloned()
    }

    fn address(&self, line: &Line) -> Option<String> {
        let url = match line {
            Line::Pull | Line::Review => self.board()?.current.as_ref()?.url.clone(),
            Line::Check(at) => self.check(*at)?.1.url,
            Line::Listed(at) => self.listed(*at)?.url,
            _ => return None,
        };
        (!url.is_empty()).then_some(url)
    }

    fn open_in_tab(&self, line: &Line, cx: &mut Context<Self>) {
        if let Some(url) = self.address(line) {
            let open = Open::Tab {
                url,
                private: false,
            };
            self.hub.update(cx, |hub, cx| hub.open(open, cx));
        }
    }

    pub(super) fn activate_pull(
        &mut self,
        line: &Line,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match line {
            Line::NewPull => self.new_pull(window, cx),
            line => self.open_in_tab(line, cx),
        }
    }

    fn ask_about_check(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(root), Some((number, check))) = (self.root.clone(), self.check(at)) else {
            return;
        };
        let label = format!("Failed check {}", check.name);
        let folder = root.clone();
        self.attempt(
            root,
            "Reading the log",
            move |root| gh::failure(&gh::program(), &root, number, &check),
            move |this, text, _, cx| {
                let about = About {
                    label,
                    text,
                    folder: Some(folder),
                };
                this.hub
                    .update(cx, |hub, cx| hub.open(Open::About(about), cx));
            },
            window,
            cx,
        );
    }

    fn pull_worktree(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let main = self
            .repository
            .as_ref()
            .and_then(|repository| repository.worktrees.first())
            .map(|worktree| worktree.path.clone());
        let (Some(root), Some(main), Some(pull)) = (self.root.clone(), main, self.listed(at))
        else {
            return;
        };
        self.attempt(
            root,
            "Creating worktree",
            move |root| gh::worktree(&gh::program(), &root, &main, &pull),
            |this, folder, _, cx| {
                this.hub
                    .update(cx, |hub, cx| hub.open(Open::Workspace(folder), cx));
            },
            window,
            cx,
        );
    }

    pub(super) fn pull_menu(
        &self,
        line: Line,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<PopupMenu>> {
        let url = self.address(&line)?;
        let failed = match line {
            Line::Check(at) => self.check(at)?.1.outcome == Outcome::Failed,
            _ => false,
        };
        let this = cx.entity();
        Some(PopupMenu::build(window, cx, move |menu, _, _| {
            let shown = line.clone();
            let menu =
                menu.min_w(px(200.))
                    .item(entry(&this, "Open in a tab", move |this, _, cx| {
                        this.open_in_tab(&shown, cx);
                    }));
            let menu = match line {
                Line::Listed(at) => menu.item(entry(
                    &this,
                    "Open as a worktree",
                    move |this, window, cx| this.pull_worktree(at, window, cx),
                )),
                Line::Check(at) if failed => {
                    menu.item(entry(&this, "Ask an agent", move |this, window, cx| {
                        this.ask_about_check(at, window, cx)
                    }))
                }
                _ => menu,
            };
            menu.item(entry(&this, "Copy the link", move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
            }))
        }))
    }

    pub(super) fn pull_line(&self, index: usize, line: Line, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let asked = cx.listener(move |this: &mut Self, event: &MouseDownEvent, window, cx| {
            this.context(index, event.position, window, cx);
        });
        let shown = row(("pull", index), self.selected == Some(index), cx)
            .h(ROW)
            .gap_1p5()
            .cursor_pointer()
            .text_size(px(12.5))
            .on_mouse_down(MouseButton::Right, asked)
            .on_click(Self::pressed(index, line.clone(), cx));
        let title = |text: String| div().flex_1().min_w_0().truncate().child(text);
        let aside = |text: String| {
            div()
                .flex_shrink_0()
                .text_size(px(11.5))
                .text_color(ink.muted)
                .child(text)
        };
        let mark = |name: IconName| icon(name, 13.).text_color(ink.muted);
        match line {
            Line::NewPull => shown
                .child(mark(IconName::Plus))
                .child(title("Create a pull request…".to_owned())),
            Line::PullNote => {
                let told = self
                    .pulls
                    .read
                    .as_ref()
                    .and_then(|(_, read)| read.as_ref().err())
                    .cloned()
                    .unwrap_or_default();
                shown
                    .child(mark(IconName::TriangleAlert))
                    .child(title(told.clone()).text_color(ink.muted))
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(told.clone()).build(window, cx)
                    })
            }
            Line::Pull | Line::Review => {
                let Some(pull) = self.board().and_then(|board| board.current.as_ref()) else {
                    return div().into_any_element();
                };
                if line == Line::Pull {
                    shown
                        .child(mark(IconName::GitPullRequest))
                        .child(title(format!("#{} {}", pull.number, pull.title)))
                        .child(aside(pull.state.to_owned()))
                } else {
                    let comments = match pull.comments {
                        1 => "1 comment".to_owned(),
                        count => format!("{count} comments"),
                    };
                    shown.child(div().w(px(13.))).child(
                        title(format!("{} · {comments}", pull.review))
                            .text_size(px(11.5))
                            .text_color(ink.muted),
                    )
                }
            }
            Line::Check(at) => {
                let Some((_, check)) = self.check(at) else {
                    return div().into_any_element();
                };
                let (name, color, word) = match check.outcome {
                    Outcome::Passed => (IconName::CircleCheck, ink.positive, "passed"),
                    Outcome::Failed => (IconName::CircleX, ink.danger, "failed"),
                    Outcome::Running => (IconName::Clock, ink.warning, "running"),
                    Outcome::Skipped => (IconName::CircleMinus, ink.muted, "skipped"),
                };
                shown
                    .child(icon(name, 13.).text_color(color))
                    .child(title(check.name))
                    .child(aside(word.to_owned()))
                    .when(check.outcome == Outcome::Failed, |this| {
                        this.child(
                            tool(
                                ("ask-check", at),
                                IconName::BotMessageSquare,
                                "Ask an agent",
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.ask_about_check(at, window, cx);
                                },
                            )),
                        )
                    })
            }
            Line::Listed(at) => {
                let Some(pull) = self.listed(at) else {
                    return div().into_any_element();
                };
                let by = if pull.draft {
                    format!("draft, {}", pull.author)
                } else {
                    pull.author
                };
                shown
                    .group("listed")
                    .child(mark(IconName::GitPullRequest))
                    .child(title(format!("#{} {}", pull.number, pull.title)))
                    .child(aside(by))
                    .child(
                        div()
                            .invisible()
                            .group_hover("listed", |style| style.visible())
                            .child(
                                tool(
                                    ("pull-worktree", at),
                                    IconName::FolderGit2,
                                    "Open as a worktree",
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.pull_worktree(at, window, cx);
                                    },
                                )),
                            ),
                    )
            }
            _ => return div().into_any_element(),
        }
        .into_any_element()
    }

    fn new_pull(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("Title"));
        let subject = self.head_subject().unwrap_or_default();
        title.update(cx, |title, cx| {
            title.set_value(subject.clone(), window, cx);
        });
        let body = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Description")
                .auto_grow(4, 12)
        });
        let draft = Rc::new(Cell::new(false));
        let writer = cx.new(|_| Writer::new(self.hub.clone()));
        let this = cx.entity();
        let first = title.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let writing = writer.read(cx).is_writing();
            let write = {
                let (writer, root) = (writer.clone(), root.clone());
                let (title, body, subject) = (title.clone(), body.clone(), subject.clone());
                move |window: &mut Window, cx: &mut App| {
                    let root = root.clone();
                    let typed = Some(title.read(cx).value()).filter(|title| *title != subject);
                    let started = [typed.unwrap_or_default(), body.read(cx).value()];
                    let (title, body) = (title.clone(), body.clone());
                    writer.update(cx, |writer, cx| {
                        writer.write(
                            move || brief::pull(&root, &started[0], &started[1]),
                            move |text, window, cx| {
                                let (first, rest) = brief::title_and_description(text);
                                title.update(cx, |title, cx| {
                                    title.set_disabled(false, cx);
                                    title.replace_all(first.to_owned(), window, cx);
                                });
                                body.update(cx, |body, cx| {
                                    body.set_disabled(false, cx);
                                    body.replace_all(rest.to_owned(), window, cx);
                                });
                            },
                            window,
                            cx,
                        );
                    });
                }
            };
            let done = {
                let (this, root) = (this.clone(), root.clone());
                let (title, body, draft) = (title.clone(), body.clone(), draft.clone());
                move |window: &mut Window, cx: &mut App| {
                    let title = title.read(cx).value().trim().to_owned();
                    if title.is_empty() || writing {
                        return;
                    }
                    let (body, draft) = (body.read(cx).value().to_string(), draft.get());
                    window.close_dialog(cx);
                    this.update(cx, |this, cx| {
                        this.attempt(
                            root.clone(),
                            "Creating pull request",
                            move |root| gh::create(&gh::program(), &root, &title, &body, draft),
                            |this, (), _, cx| {
                                this.hub
                                    .update(cx, |hub, cx| hub.say("Pull request created", cx));
                                this.read_pulls(true, cx);
                            },
                            window,
                            cx,
                        );
                    });
                }
            };
            let entered = done.clone();
            let drafted = draft.clone();
            dialog
                .title("New pull request")
                .on_ok(move |_, window, cx| {
                    entered(window, cx);
                    false
                })
                .child(
                    v_flex()
                        .gap_2()
                        .text_size(px(13.))
                        .child(Input::new(&title).disabled(writing))
                        .child(Textarea::new(&body).disabled(writing))
                        .child(
                            Checkbox::new("draft")
                                .label("Draft")
                                .checked(draft.get())
                                .on_click(move |checked, window, _| {
                                    drafted.set(*checked);
                                    window.refresh();
                                }),
                        ),
                )
                .footer(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .children(writing::button(
                            &writer,
                            "Let an agent write the title and description",
                            true,
                            write,
                            cx,
                        ))
                        .child(div().flex_1())
                        .child(
                            Button::new("cancel")
                                .small()
                                .label("Cancel")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("ok")
                                .primary()
                                .small()
                                .loading(writing)
                                .disabled(writing)
                                .label(if writing { "Writing" } else { "Create" })
                                .on_click(move |_, window, cx| done(window, cx)),
                        ),
                )
        });
        first.update(cx, |first, cx| first.focus(window, cx));
    }

    pub(super) fn pull_count(&self, section: Section, lines: &[Line]) -> usize {
        match (section, self.board()) {
            (Section::Open, Some(board)) => board.open.len(),
            _ => usize::from(!lines.is_empty()),
        }
    }
}
