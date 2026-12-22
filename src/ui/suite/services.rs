use super::{SuitePage, action, chip};
use crate::devsuite::{self, Action, Service, ServiceState};
use crate::theme::{Ink, MONO_FONT, ink};
use crate::ui::browser_links::open_in_menu;
use crate::ui::services::{grouped, state_dot};
use crate::ui::{Open, ago, heading, icon, row, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::component::{Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::PathBuf;

fn megabytes(bytes: u64) -> String {
    match bytes >> 20 {
        small @ 0..1024 => format!("{small} MB"),
        large => format!("{:.1} GB", large as f64 / 1024.),
    }
}

impl SuitePage {
    pub(super) fn measure(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let panel = self.panel.read(cx);
        let Some(folder) = panel.folder.clone().filter(|_| {
            panel
                .suite
                .services
                .iter()
                .any(|service| service.pid.is_some())
        }) else {
            return Task::ready(());
        };
        let measuring = cx.background_spawn(async move { devsuite::metrics(&folder) });
        cx.spawn(async move |this, cx| {
            let metrics = measuring.await;
            this.update(cx, |this, cx| {
                if this.metrics != metrics {
                    this.metrics = metrics;
                    cx.notify();
                }
            })
            .ok();
        })
    }

    pub(super) fn run_command(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = format!("command:{name}");
        let line = self.typed(&key, cx);
        if line.is_empty() {
            return;
        }
        let console = self.panel.read(cx).suite.console.is_some();
        if (console || !self.is_busy(cx))
            && let Some((field, _)) = self.fields.get(&key)
        {
            field.update(cx, |field, cx| field.set_value("", window, cx));
        }
        if console {
            self.change(
                move |folder| devsuite::act_with(folder, Action::Exec, &name, &line),
                cx,
            );
        } else {
            self.run("dev.ps1", vec!["exec".to_owned(), name, line], cx);
        }
    }

    fn toggle(&mut self, name: &str, cx: &mut Context<Self>) {
        self.open = (self.open.as_deref() != Some(name)).then(|| name.to_owned());
        self.worktrees = None;
        cx.notify();
    }

    fn list_worktrees(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(folder) = self.folder(cx) else {
            return;
        };
        let (wanted, asked) = (name.clone(), folder.clone());
        let listing = cx.background_spawn(async move { devsuite::worktrees(&folder, &wanted) });
        cx.spawn(async move |this, cx| {
            let listed = listing.await;
            this.update(cx, |this, cx| {
                if this.suite_folder.as_ref() != Some(&asked) {
                    return;
                }
                match listed {
                    Ok(worktrees) => this.worktrees = Some((name, worktrees)),
                    Err(error) => this.hub.update(cx, |hub, cx| hub.fail(error, cx)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn choose_services(&mut self, cx: &mut Context<Self>) {
        let suite = &self.panel.read(cx).suite;
        let running = suite
            .services
            .iter()
            .filter(|service| service.state.is_up())
            .map(|service| service.name.clone())
            .collect::<Vec<_>>();
        self.chosen = Some(match (running.is_empty(), suite.selected.is_empty()) {
            (false, _) => running.into_iter().collect(),
            (true, false) => suite.selected.iter().cloned().collect(),
            (true, true) => suite
                .services
                .iter()
                .filter(|service| service.enabled)
                .map(|service| service.name.clone())
                .collect(),
        });
        cx.notify();
    }

    fn apply(&mut self, verb: Action, cx: &mut Context<Self>) {
        let names = self.chosen.take().unwrap_or_default().into_iter().collect();
        self.act(verb, names, cx);
        cx.notify();
    }

    fn choosing_bar(&self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let count = self.chosen.as_ref().map_or(0, |chosen| chosen.len());
        let apply = |id: &'static str, label: &'static str, verb, cx: &mut Context<Self>| {
            Button::new(id)
                .outline()
                .small()
                .label(label)
                .disabled(count == 0)
                .on_click(cx.listener(move |this, _, _, cx| this.apply(verb, cx)))
        };
        h_flex()
            .w_full()
            .px_3()
            .py_2()
            .gap_2()
            .flex_wrap()
            .rounded(px(10.))
            .border_1()
            .border_color(ink.outline_strong)
            .bg(ink.surface)
            .text_size(px(12.5))
            .child(div().flex_1().child(format!("{count} chosen")))
            .child(apply("only", "Run only these", Action::Select, cx).primary())
            .child(apply("start-chosen", "Start", Action::Start, cx))
            .child(apply("restart-chosen", "Restart", Action::Restart, cx))
            .child(apply("stop-chosen", "Stop", Action::Stop, cx))
            .child(apply("enable-chosen", "Enable", Action::Enable, cx))
            .child(apply("disable-chosen", "Disable", Action::Disable, cx))
            .child(
                tool("cancel-choosing", IconName::X, "Cancel").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.chosen = None;
                        cx.notify();
                    },
                )),
            )
    }

    pub(super) fn services_section(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let suite = self.panel.read(cx).suite.clone();
        let links = (!suite.links.is_empty()).then(|| {
            h_flex()
                .gap_2()
                .flex_wrap()
                .children(suite.links.iter().enumerate().map(|(at, link)| {
                    let url = link.url.clone();
                    Button::new(("link", at))
                        .ghost()
                        .xsmall()
                        .icon(icon(IconName::ExternalLink, 12.).text_color(if link.up {
                            ink.positive
                        } else {
                            ink.faint
                        }))
                        .label(link.label.clone())
                        .tooltip(if link.up {
                            link.url.clone()
                        } else {
                            format!("{} (not running)", link.url)
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open(Open::Web(url.clone()), cx);
                        }))
                        .context_menu({
                            let (hub, address) = (self.hub.clone(), link.url.clone());
                            move |menu, _, cx| open_in_menu(menu, &hub, &address, cx)
                        })
                }))
        });
        if suite.services.is_empty() {
            return v_flex();
        }
        let top = match self.chosen {
            Some(_) => self.choosing_bar(ink, cx),
            None => h_flex()
                .gap_2()
                .items_start()
                .child(div().flex_1().min_w_0().children(links))
                .child(
                    action("choose", "Choose services", IconName::ListChecks)
                        .on_click(cx.listener(|this, _, _, cx| this.choose_services(cx))),
                ),
        };
        let mut groups = Vec::new();
        for (name, members) in grouped(&suite.services) {
            let title = if name.is_empty() {
                "Services".to_owned()
            } else {
                name
            };
            let rows = members
                .into_iter()
                .map(|service| self.service_row(service, ink, window, cx))
                .collect::<Vec<_>>();
            groups.push(
                v_flex()
                    .gap_1()
                    .child(heading(title, cx).px_3().pt_2())
                    .children(rows),
            );
        }
        v_flex().gap_2().child(top).children(groups)
    }

    fn service_row(
        &mut self,
        service: &Service,
        ink: &Ink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let name = service.name.clone();
        let up = service.state.is_up();
        let busy = self.panel.read(cx).working(&name);
        let open = self.open.as_deref() == Some(name.as_str());
        let checked = self.chosen.as_ref().map(|chosen| chosen.contains(&name));
        let usage = self.metrics.get(&name).copied().filter(|_| up);
        let click = name.clone();
        let button = |id: &str, glyph, tip, verb, cx: &mut Context<Self>| {
            let name = name.clone();
            tool(SharedString::from(format!("{id}-{name}")), glyph, tip).on_click(cx.listener(
                move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.act(verb, vec![name.clone()], cx);
                },
            ))
        };
        let log = name.clone();
        let line = row(SharedString::from(format!("suite-{name}")), open, cx)
            .h(px(38.))
            .rounded(px(8.))
            .cursor_pointer()
            .when_some(checked, |this, checked| {
                let name = name.clone();
                this.child(
                    Checkbox::new(SharedString::from(format!("pick-{name}"))).checked(checked),
                )
            })
            .child(state_dot(service.state, ink))
            .child(
                div()
                    .w(px(190.))
                    .min_w(px(90.))
                    .truncate()
                    .when(!service.enabled, |this| this.text_color(ink.faint))
                    .child(name.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.5))
                    .map(|this| match &service.problem {
                        Some(problem) => this.text_color(ink.danger).child(problem.text.clone()),
                        None if service.needs_restart => this
                            .text_color(ink.warning)
                            .child("Restart it to pick up its new settings"),
                        None => this.text_color(ink.muted).child(service.about.clone()),
                    }),
            )
            .when(!service.enabled, |this| {
                this.child(chip("Disabled", ink.muted, ink))
            })
            .when(service.on_worktree, |this| {
                this.child(icon(IconName::GitBranch, 12.).text_color(ink.muted))
            })
            .when_some(usage, |this, usage| {
                this.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.5))
                        .text_color(ink.muted)
                        .child(match usage.cpu {
                            Some(cpu) => format!("{cpu:.0}% · {}", megabytes(usage.memory)),
                            None => megabytes(usage.memory),
                        }),
                )
            })
            .child(
                div()
                    .w(px(52.))
                    .flex_shrink_0()
                    .text_size(px(11.5))
                    .text_color(ink.muted)
                    .child(
                        service
                            .port
                            .map(|port| format!(":{port}"))
                            .unwrap_or_default(),
                    ),
            )
            .child(
                h_flex()
                    .w(px(110.))
                    .flex_shrink_0()
                    .justify_end()
                    .map(|this| {
                        if busy {
                            this.text_size(px(11.5))
                                .text_color(ink.muted)
                                .child("Working")
                        } else if service.state == ServiceState::Outside {
                            this.text_size(px(11.5))
                                .text_color(ink.muted)
                                .child("Outside")
                        } else if up {
                            this.child(button(
                                "again",
                                IconName::RotateCcw,
                                "Restart",
                                Action::Restart,
                                cx,
                            ))
                            .child(button(
                                "stop",
                                IconName::CircleStop,
                                "Stop",
                                Action::Stop,
                                cx,
                            ))
                        } else {
                            this.child(button("start", IconName::Play, "Start", Action::Start, cx))
                        }
                    })
                    .child(
                        tool(
                            SharedString::from(format!("log-{name}")),
                            IconName::ScrollText,
                            "Show its log",
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.open(Open::ServiceLog(log.clone()), cx);
                        })),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| match &mut this.chosen {
                Some(chosen) => {
                    if !chosen.remove(&click) {
                        chosen.insert(click.clone());
                    }
                    cx.notify();
                }
                None => this.toggle(&click, cx),
            }));
        v_flex()
            .child(line)
            .when(open && self.chosen.is_none(), |this| {
                this.child(self.details(service, ink, window, cx))
            })
    }

    fn details(
        &mut self,
        service: &Service,
        ink: &Ink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let name = service.name.clone();
        let up = service.state.is_up();
        let console = self.panel.read(cx).suite.console.is_some();
        let dir = service.dir.as_deref().map(PathBuf::from);
        let file = self
            .files
            .iter()
            .find(|file| file.ends_with(format!("envs/{name}.env")))
            .cloned();
        let facts = [
            ("State", Some(service.state.label().to_owned())),
            (
                "About",
                Some(service.about.clone()).filter(|about| !about.is_empty()),
            ),
            ("Address", service.url.clone()),
            ("Runs from", service.folder.clone()),
            ("Branch", service.branch.clone()),
            ("Command", service.command.clone()),
            (
                "Process",
                service.pid.map(|pid| {
                    service
                        .started_at
                        .as_deref()
                        .and_then(devsuite::millis)
                        .map_or_else(
                            || pid.to_string(),
                            |since| format!("{pid}, started {} ago", ago(since)),
                        )
                }),
            ),
            (
                "Held by",
                service
                    .outside
                    .as_ref()
                    .map(|outside| format!("{}, process {}", outside.name, outside.pid)),
            ),
            (
                "Code changes",
                service.watched.then(|| "Reloads on save".to_owned()),
            ),
        ];
        let script =
            |id: &'static str, label: &'static str, glyph, verb: Action, cx: &mut Context<Self>| {
                let name = name.clone();
                action(id, label, glyph).on_click(
                    cx.listener(move |this, _, _, cx| this.act(verb, vec![name.clone()], cx)),
                )
            };
        let command = self.field(&format!("command:{name}"), window, cx, |window, cx| {
            InputState::new(window, cx).placeholder("Run a command in its folder")
        });
        let mut actions = h_flex().gap_2().flex_wrap();
        if let Some(url) = service.url.clone().filter(|_| up) {
            let (hub, address) = (self.hub.clone(), url.clone());
            actions = actions.child(
                action("open-service", "Open", IconName::Globe)
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.open(Open::Web(url.clone()), cx)),
                    )
                    .context_menu(move |menu, _, cx| open_in_menu(menu, &hub, &address, cx)),
            );
        }
        actions = actions
            .child(
                script(
                    "setup-service",
                    "Set up",
                    IconName::Package,
                    Action::Setup,
                    cx,
                )
                .disabled(up)
                .tooltip("Install its packages again. Stop it first"),
            )
            .child(if service.enabled {
                script(
                    "disable-service",
                    "Disable",
                    IconName::CirclePause,
                    Action::Disable,
                    cx,
                )
                .tooltip("Start everything skips it")
            } else {
                script(
                    "enable-service",
                    "Enable",
                    IconName::Check,
                    Action::Enable,
                    cx,
                )
            })
            .child({
                let name = name.clone();
                action(
                    "foreground",
                    "Run in the foreground",
                    IconName::SquareTerminal,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.run("dev.ps1", vec!["run".to_owned(), name.clone()], cx);
                }))
            })
            .when(console, |this| {
                let name = name.clone();
                this.child(
                    action("switch-worktree", "Switch worktree", IconName::GitBranch).on_click(
                        cx.listener(move |this, _, _, cx| this.list_worktrees(name.clone(), cx)),
                    ),
                )
            });
        if let Some(dir) = dir {
            let (work, shell) = (dir.clone(), dir);
            actions = actions
                .child(
                    action("work-here", "Work here", IconName::FolderTree)
                        .tooltip("Point Files and Git at its folder")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let folder = crate::git::root(&work).unwrap_or_else(|| work.clone());
                            this.hub.update(cx, |hub, cx| hub.set_folder(folder, cx));
                        })),
                )
                .child(
                    action("terminal-here", "Terminal", IconName::Terminal).on_click(cx.listener(
                        move |this, _, _, cx| this.open(Open::Shell(Some(shell.clone())), cx),
                    )),
                );
        }
        if let Some(file) = file {
            actions = actions.child(
                action("env-file", "Settings file", IconName::FileText).on_click(
                    cx.listener(move |this, _, _, cx| this.open(Open::File(file.clone()), cx)),
                ),
            );
        }
        let worktrees = self
            .worktrees
            .as_ref()
            .filter(|(known, _)| *known == name)
            .map(|(_, worktrees)| {
                let mut list = v_flex().gap_1().child(heading("Run it from", cx));
                if worktrees.is_empty() {
                    list = list.child(
                        div()
                            .text_color(ink.muted)
                            .child("Its repository has no other worktrees."),
                    );
                }
                for (at, worktree) in worktrees.iter().enumerate() {
                    let choice = if worktree.default {
                        "default".to_owned()
                    } else {
                        worktree.path.clone()
                    };
                    let (name, current) = (name.clone(), worktree.current);
                    list = list.child(
                        row(("worktree", at), current, cx)
                            .h(px(28.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(worktree.label.clone()),
                            )
                            .child(
                                div()
                                    .text_color(ink.muted)
                                    .child(worktree.branch.clone().unwrap_or_default()),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if current {
                                    return;
                                }
                                let (name, choice) = (name.clone(), choice.clone());
                                this.worktrees = None;
                                this.change(
                                    move |folder| {
                                        devsuite::act_with(folder, Action::Worktree, &name, &choice)
                                    },
                                    cx,
                                );
                            })),
                    );
                }
                list
            });
        v_flex()
            .mx_3()
            .mt_1()
            .mb_2()
            .p_3()
            .gap_3()
            .rounded(px(10.))
            .bg(ink.surface)
            .border_1()
            .border_color(ink.outline)
            .text_size(px(12.))
            .child(
                v_flex().gap_1().children(
                    facts
                        .into_iter()
                        .filter_map(|(label, value)| Some((label, value?)))
                        .map(|(label, value)| {
                            h_flex()
                                .gap_3()
                                .items_start()
                                .child(
                                    div()
                                        .w(px(100.))
                                        .flex_shrink_0()
                                        .text_color(ink.muted)
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .when(label == "Command", |this| {
                                            this.font_family(MONO_FONT)
                                        })
                                        .child(value),
                                )
                        }),
                ),
            )
            .child(actions)
            .children(worktrees)
            .child(Input::new(&command).small())
    }
}
