use super::{Section, SuitePage, chip};
use crate::devsuite::{self, Action};
use crate::log_text::Level;
use crate::terminal::Terminal;
use crate::theme::ink;
use crate::ui::{ago, log_lines, row, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const TAIL: u64 = 24 * 1024;
const WIDTH: (usize, usize) = (150, 40);

pub struct Followed {
    id: String,
    terminal: Entity<Terminal>,
    from: i64,
}

impl SuitePage {
    pub(super) fn follow_logs(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let panel = self.panel.read(cx);
        let Some(folder) = panel.folder.clone() else {
            return Task::ready(());
        };
        for service in panel
            .suite
            .services
            .iter()
            .filter(|service| service.state.is_up())
        {
            let seen = self.started.entry(service.name.clone()).or_default();
            if devsuite::restarted(seen, service.started_at.as_deref())
                && let Some(from) = self.read_to.get_mut(&service.name)
            {
                *from = 0;
                self.logs.forget(&service.name);
            }
        }
        let wanted = panel
            .suite
            .services
            .iter()
            .filter(|service| service.state.is_up())
            .map(|service| {
                (
                    service.name.clone(),
                    self.read_to.get(&service.name).copied(),
                )
            })
            .collect::<Vec<_>>();
        let reading = cx.background_spawn(async move {
            wanted
                .into_iter()
                .filter_map(|(name, from)| {
                    let path = devsuite::log_path(&folder, &name);
                    let (end, bytes) = devsuite::read_log(&path, from.unwrap_or(0)).ok()?;
                    let skip = match from {
                        Some(_) => 0,
                        None => bytes.len().saturating_sub(TAIL as usize),
                    };
                    Some((name, from, end, bytes[skip..].to_vec()))
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let read = reading.await;
            this.update(cx, |this, cx| {
                let mut news = false;
                for (name, from, end, bytes) in read {
                    if from.is_some_and(|from| end < from) {
                        this.logs.forget(&name);
                    }
                    this.read_to.insert(name.clone(), end);
                    if !bytes.is_empty() {
                        this.logs.add(&name, &bytes);
                        news = true;
                    }
                }
                if news {
                    this.log_scroll
                        .scroll_to_item(usize::MAX, ScrollStrategy::Bottom);
                    cx.notify();
                }
            })
            .ok();
        })
    }

    pub(super) fn log_section(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let search = self.field("search", window, cx, |window, cx| {
            InputState::new(window, cx).placeholder("Search every log")
        });
        let query = search.read(cx).value().to_string();
        let sources = self
            .panel
            .read(cx)
            .suite
            .services
            .iter()
            .filter(|service| service.state.is_up())
            .map(|service| service.name.clone())
            .collect::<Vec<_>>();
        let lines = self
            .logs
            .matching(&query, self.level, |name| self.hidden.contains(name));
        let this = cx.entity();
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .flex_shrink_0()
                    .px_5()
                    .py_2()
                    .gap_2()
                    .flex_wrap()
                    .child(log_lines::filter_bar(
                        &search,
                        self.level,
                        cx,
                        move |level: Level, cx| {
                            this.update(cx, |this, cx| {
                                this.level = level;
                                cx.notify();
                            });
                        },
                    ))
                    .children(sources.into_iter().map(|name| {
                        let shown = !self.hidden.contains(&name);
                        div()
                            .id(SharedString::from(format!("source-{name}")))
                            .cursor_pointer()
                            .child(chip(
                                name.clone(),
                                if shown { ink.text } else { ink.faint },
                                ink,
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.hidden.remove(&name) {
                                    this.hidden.insert(name.clone());
                                }
                                cx.notify();
                            }))
                    })),
            )
            .child(div().flex_1().min_h_0().px_2().child(log_lines::list(
                "all-logs",
                lines,
                true,
                &self.log_scroll,
                cx,
            )))
    }

    pub(super) fn show_output(&mut self, id: String, cx: &mut Context<Self>) {
        let size = self.hub.read(cx).settings.terminal_font_size;
        self.followed = Some(Followed {
            id,
            terminal: Terminal::replay(WIDTH, size, cx),
            from: -1,
        });
        self.go(Section::Activity, cx);
    }

    pub(super) fn follow_output(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let Some(folder) = self.folder(cx) else {
            return Task::ready(());
        };
        let Some(followed) = &self.followed else {
            return Task::ready(());
        };
        let (id, from) = (followed.id.clone(), followed.from);
        let wanted = id.clone();
        let reading =
            cx.background_spawn(async move { devsuite::activity_output(&folder, &wanted, from) });
        cx.spawn(async move |this, cx| {
            let Ok(output) = reading.await else {
                return;
            };
            this.update(cx, |this, cx| {
                let size = this.hub.read(cx).settings.terminal_font_size;
                let Some(followed) = this.followed.as_mut().filter(|followed| followed.id == id)
                else {
                    return;
                };
                if output.reset && from >= 0 {
                    followed.terminal = Terminal::replay(WIDTH, size, cx);
                }
                followed.from = output.next;
                if !output.text.is_empty() {
                    let text = output.text.replace('\n', "\r\n");
                    followed
                        .terminal
                        .update(cx, |terminal, cx| terminal.feed(text.as_bytes(), cx));
                    cx.notify();
                }
            })
            .ok();
        })
    }

    pub(super) fn activity_section(&mut self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let suite = self.panel.read(cx).suite.clone();
        if suite.activities.is_empty() {
            return v_flex().text_size(px(12.5)).text_color(ink.muted).child(
                if suite.console.is_some() {
                    "Nothing has run yet."
                } else {
                    "Start the console to see what has run and its output."
                },
            );
        }
        let shown = self.followed.as_ref().map(|followed| followed.id.clone());
        let output = self.followed.as_ref().map(|followed| {
            div()
                .h(px(340.))
                .rounded(px(10.))
                .border_1()
                .border_color(ink.outline)
                .overflow_hidden()
                .child(followed.terminal.clone())
        });
        let rows = suite
            .activities
            .iter()
            .enumerate()
            .map(|(at, activity)| {
                let id = activity.id.clone();
                let again = activity.again().filter(|_| suite.can(&activity.command));
                let (name, line) = (activity.name.clone(), activity.command_line.clone());
                let cancel = activity.id.clone();
                row(("activity", at), shown.as_ref() == Some(&activity.id), cx)
                    .h(px(34.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .child(div().size(px(7.)).flex_shrink_0().rounded_full().bg(
                        match activity.state.as_str() {
                            "succeeded" => ink.positive,
                            "failed" | "interrupted" => ink.danger,
                            "running" | "queued" => ink.warning,
                            _ => ink.faint,
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(activity.title.clone()),
                    )
                    .child(chip(activity.source.clone(), ink.muted, ink))
                    .child(
                        div()
                            .w(px(130.))
                            .flex_shrink_0()
                            .text_size(px(11.5))
                            .text_color(ink.muted)
                            .child(format!(
                                "{}{}",
                                activity.state,
                                activity
                                    .started_at
                                    .as_deref()
                                    .and_then(devsuite::millis)
                                    .map(|at| format!(" · {}", ago(at)))
                                    .unwrap_or_default()
                            )),
                    )
                    .child(
                        h_flex()
                            .w(px(26.))
                            .flex_shrink_0()
                            .when(activity.cancellable, |this| {
                                this.child(
                                    tool(("cancel-activity", at), IconName::CircleX, "Cancel it")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            let id = cancel.clone();
                                            this.change(
                                                move |folder| devsuite::cancel(folder, &id),
                                                cx,
                                            );
                                        })),
                                )
                            })
                            .when_some(again, |this, verb| {
                                this.child(
                                    tool(
                                        ("again-activity", at),
                                        IconName::RotateCcw,
                                        "Run it again",
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.repeat(verb, name.clone(), line.clone(), cx);
                                        },
                                    )),
                                )
                            }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.show_output(id.clone(), cx)))
            })
            .collect::<Vec<_>>();
        v_flex().gap_1().children(output).children(rows)
    }

    fn repeat(
        &mut self,
        verb: Action,
        names: Option<String>,
        line: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let names = names
            .unwrap_or_default()
            .split(',')
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        match (names.first(), line) {
            (None, _) => self.everything(verb, cx),
            (Some(name), Some(line)) => {
                let name = name.clone();
                self.change(
                    move |folder| devsuite::act_with(folder, verb, &name, &line),
                    cx,
                );
            }
            (Some(_), None) => self.act(verb, names, cx),
        }
    }
}
