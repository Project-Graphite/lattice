use super::{Hub, Open, empty, heading, icon, panel_header, row, tool};
use crate::devsuite::{self, Action, Service, ServiceState, Suite};
use crate::theme::ink;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::PathBuf;
use std::time::Duration;

const EVERY: Duration = Duration::from_secs(3);

pub struct ServicesPanel {
    hub: Entity<Hub>,
    pub folder: Option<PathBuf>,
    pub suite: Suite,
    read: bool,
    looked: bool,
    acting: Option<(Action, Vec<String>)>,
    watching: bool,
    _polling: Option<Task<()>>,
}

impl ServicesPanel {
    pub fn new(hub: Entity<Hub>, cx: &mut Context<Self>) -> Self {
        let folder = hub.read(cx).settings.dev_suite.clone();
        let mut this = Self {
            looked: folder.is_some(),
            folder,
            hub,
            suite: Suite::default(),
            read: false,
            acting: None,
            watching: false,
            _polling: None,
        };
        this.refresh(cx);
        this
    }

    pub fn find(&mut self, cx: &mut Context<Self>) {
        if self.looked || !self.hub.read(cx).on("devsuite") {
            return;
        }
        let folders = self.hub.read(cx).folders();
        if folders.is_empty() {
            return;
        }
        self.looked = true;
        let looking = cx.background_spawn(async move { devsuite::locate(&folders) });
        cx.spawn(async move |this, cx| {
            if let Some(folder) = looking.await {
                this.update(cx, |this, cx| this.use_folder(folder, cx)).ok();
            }
        })
        .detach();
    }

    fn use_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.folder = Some(folder.clone());
        self.hub.update(cx, |hub, cx| {
            hub.change_settings(|settings| settings.dev_suite = Some(folder), cx);
        });
        self.refresh(cx);
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Use this dev suite".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(folders))) = chosen.await else {
                return;
            };
            this.update(cx, |this, cx| {
                match folders
                    .into_iter()
                    .find(|folder| devsuite::is_suite(folder))
                {
                    Some(folder) => this.use_folder(folder, cx),
                    None => this.hub.update(cx, |hub, cx| {
                        hub.fail("That folder has no dev.ps1 and console folder", cx);
                    }),
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.poll(self.watching, cx);
    }

    pub fn set_watching(&mut self, watching: bool, cx: &mut Context<Self>) {
        if watching != self.watching {
            self.watching = watching;
            self.poll(watching, cx);
        }
    }

    fn poll(&mut self, repeat: bool, cx: &mut Context<Self>) {
        let on = self.hub.read(cx).on("devsuite");
        let Some(folder) = self.folder.clone().filter(|_| on) else {
            self._polling = None;
            self.suite = Suite::default();
            self.read = false;
            cx.notify();
            return;
        };
        let cache = self.hub.read(cx).paths.data.join("services.json");
        self._polling = Some(cx.spawn(async move |this, cx| {
            loop {
                let (folder, cache) = (folder.clone(), cache.clone());
                let suite = cx
                    .background_spawn(async move { devsuite::read(&folder, &cache) })
                    .await;
                let shown = this.update(cx, |this, cx| {
                    let settled = this.acting.as_ref().is_some_and(|(action, names)| {
                        suite
                            .services
                            .iter()
                            .filter(|service| names.contains(&service.name))
                            .all(|service| match action {
                                Action::Stop => !service.state.is_up(),
                                _ => service.state == ServiceState::Running,
                            })
                    });
                    if settled {
                        this.acting = None;
                    }
                    if this.suite != suite || !this.read || settled {
                        this.suite = suite;
                        this.read = true;
                        cx.notify();
                    }
                    repeat || this.acting.is_some()
                });
                if !shown.unwrap_or(false) {
                    break;
                }
                cx.background_executor().timer(EVERY).await;
            }
        }));
    }

    pub fn act(&mut self, action: Action, names: Vec<String>, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone().filter(|_| self.acting.is_none()) else {
            return;
        };
        self.acting = Some((action, names.clone()));
        cx.notify();
        let working = cx.background_spawn(async move { devsuite::act(&folder, action, &names) });
        cx.spawn(async move |this, cx| {
            let result = working.await;
            this.update(cx, |this, cx| {
                if let Err(error) = result {
                    this.acting = None;
                    this.hub.update(cx, |hub, cx| hub.fail(error, cx));
                    cx.notify();
                } else {
                    this.refresh(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn service(&self, service: &Service, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let up = service.state.is_up();
        let busy = self
            .acting
            .as_ref()
            .is_some_and(|(_, names)| names.contains(&service.name));
        let mark = match service.state {
            ServiceState::Running | ServiceState::Outside => {
                div().size(px(7.)).rounded_full().bg(ink.positive)
            }
            ServiceState::Starting => div().size(px(7.)).rounded_full().bg(ink.warning),
            ServiceState::Crashed => div().size(px(7.)).rounded_full().bg(ink.danger),
            ServiceState::Stopped => div()
                .size(px(7.))
                .rounded_full()
                .border_1()
                .border_color(ink.muted),
        };
        let name = service.name.clone();
        let act = |id: &'static str, glyph, tip, action, cx: &mut Context<Self>| {
            let name = name.clone();
            tool(SharedString::from(format!("{id}-{name}")), glyph, tip).on_click(cx.listener(
                move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.act(action, vec![name.clone()], cx);
                },
            ))
        };
        let (log, url) = (service.name.clone(), service.url.clone());
        let detail = match (&service.problem, service.needs_restart) {
            (Some(problem), _) => problem.clone(),
            (None, true) => "Restart it to pick up its new settings".to_owned(),
            (None, false) => [
                (!up || service.port.is_none()).then(|| service.state.label().to_owned()),
                service.port.map(|port| format!(":{port}")),
                service.branch.clone(),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · "),
        };
        row(SharedString::from(service.name.clone()), false, cx)
            .group("service")
            .h(px(42.))
            .cursor_pointer()
            .child(
                div()
                    .w(px(12.))
                    .flex_shrink_0()
                    .flex()
                    .justify_center()
                    .child(mark),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.))
                            .child(service.name.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(if service.problem.is_some() {
                                ink.danger
                            } else {
                                ink.muted
                            })
                            .child(detail),
                    ),
            )
            .child(if busy {
                div()
                    .text_size(px(11.5))
                    .text_color(ink.muted)
                    .child("Working")
                    .into_any_element()
            } else {
                h_flex()
                    .invisible()
                    .group_hover("service", |style| style.visible())
                    .when_some(url.filter(|_| up), |this, url| {
                        this.child(
                            tool(
                                SharedString::from(format!("web-{}", service.name)),
                                IconName::Globe,
                                "Open in a tab",
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    let url = url.clone();
                                    this.hub.update(cx, |hub, cx| hub.open(Open::Web(url), cx));
                                },
                            )),
                        )
                    })
                    .map(|this| {
                        if up {
                            this.child(act(
                                "again",
                                IconName::RotateCcw,
                                "Restart",
                                Action::Restart,
                                cx,
                            ))
                            .child(act(
                                "stop",
                                IconName::CircleStop,
                                "Stop",
                                Action::Stop,
                                cx,
                            ))
                        } else {
                            this.child(act("start", IconName::Play, "Start", Action::Start, cx))
                        }
                    })
                    .into_any_element()
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                let log = log.clone();
                this.hub
                    .update(cx, |hub, cx| hub.open(Open::ServiceLog(log), cx));
            }))
            .into_any_element()
    }
}

impl Render for ServicesPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let suite = self.suite.clone();
        let mut groups: Vec<(String, Vec<&Service>)> = Vec::new();
        for service in &suite.services {
            match groups.iter_mut().find(|(name, _)| *name == service.group) {
                Some((_, services)) => services.push(service),
                None => groups.push((service.group.clone(), vec![service])),
            }
        }
        let console = suite.console.clone();
        v_flex()
            .size_full()
            .child(panel_header(
                "Dev suite",
                h_flex()
                    .when_some(console, |this, url| {
                        this.child(
                            tool("console", IconName::ExternalLink, "Open its console in a tab")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let url = url.clone();
                                    this.hub.update(cx, |hub, cx| hub.open(Open::Web(url), cx));
                                })),
                        )
                    })
                    .child(
                        tool("refresh-suite", IconName::RefreshCw, "Refresh")
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
                cx,
            ))
            .map(|this| {
                if self.folder.is_none() {
                    return this.child(empty(
                        IconName::ServerCog,
                        "No dev suite found",
                        "Lattice looks for a folder with dev.ps1 and a console beside your projects.",
                        Some(
                            Button::new("locate")
                                .small()
                                .label("Choose its folder")
                                .on_click(cx.listener(|this, _, _, cx| this.choose(cx)))
                                .into_any_element(),
                        ),
                        cx,
                    ));
                }
                if suite.services.is_empty() && self.read {
                    return this.child(empty(
                        IconName::ServerCog,
                        "Its services are not known yet",
                        suite.problem.clone().unwrap_or_else(|| {
                            "Open the dev suite's console once. Lattice remembers the services after that."
                                .to_owned()
                        }),
                        None,
                        cx,
                    ));
                }
                this.child(
                    v_flex()
                        .id("services")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .pb_3()
                        .children(groups.into_iter().map(|(name, services)| {
                            let names = services
                                .iter()
                                .filter(|service| service.enabled && !service.state.is_up())
                                .map(|service| service.name.clone())
                                .collect::<Vec<_>>();
                            v_flex()
                                .child(
                                    h_flex()
                                        .h(px(30.))
                                        .pl_3()
                                        .pr_2()
                                        .justify_between()
                                        .child(heading(
                                            if name.is_empty() { "Services".to_owned() } else { name.clone() },
                                            cx,
                                        ))
                                        .when(!names.is_empty() && self.acting.is_none(), |this| {
                                            this.child(
                                                tool(
                                                    SharedString::from(format!("group-{name}")),
                                                    IconName::Play,
                                                    "Start this group",
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.act(Action::Start, names.clone(), cx);
                                                })),
                                            )
                                        }),
                                )
                                .children(
                                    services.into_iter().map(|service| self.service(service, cx)),
                                )
                        }))
                        .when(!suite.infra.is_empty(), |this| {
                            this.child(div().px_3().pt_3().pb_1().child(heading("Depends on", cx)))
                                .children(suite.infra.iter().map(|dependency| {
                                    h_flex()
                                        .h(px(26.))
                                        .px_3()
                                        .gap_2()
                                        .text_size(px(12.5))
                                        .child(
                                            icon(
                                                if dependency.up { IconName::Check } else { IconName::Unplug },
                                                12.,
                                            )
                                            .text_color(if dependency.up { ink.positive } else { ink.danger }),
                                        )
                                        .child(div().flex_1().child(dependency.name.clone()))
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .text_color(ink.muted)
                                                .child(dependency.mode.clone()),
                                        )
                                }))
                        }),
                )
            })
            .when_some(suite.problem.filter(|_| !self.suite.services.is_empty()), |this, problem| {
                this.child(
                    div()
                        .p_3()
                        .border_t_1()
                        .border_color(ink.outline)
                        .font_medium()
                        .text_size(px(11.5))
                        .text_color(ink.muted)
                        .child(problem),
                )
            })
    }
}
