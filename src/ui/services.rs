use super::browser_links::open_in_menu;
use super::{Hub, Open, empty, heading, icon, panel_header, row, tool};
use crate::devsuite::{self, Action, Service, ServiceState, Suite};
use crate::scopes::Sight;
use crate::settings::Shared;
use crate::theme::{Ink, ink};
use crate::wsl;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::component::{Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::time::Duration;

const EVERY: Duration = Duration::from_secs(3);
const CONSOLE_TRIES: u32 = 40;

pub struct ServicesPanel {
    hub: Entity<Hub>,
    pub folder: Option<PathBuf>,
    pub suite: Suite,
    read: bool,
    looked: bool,
    acting: Vec<String>,
    watching: bool,
    awaited: u32,
    heard: Option<u64>,
    _polling: Option<Task<()>>,
}

pub fn state_dot(state: ServiceState, ink: &Ink) -> Div {
    let dot = div().size(px(7.)).flex_shrink_0().rounded_full();
    match state {
        ServiceState::Running | ServiceState::Outside => dot.bg(ink.positive),
        ServiceState::Starting => dot.bg(ink.warning),
        ServiceState::Crashed => dot.bg(ink.danger),
        ServiceState::Stopped => dot.border_1().border_color(ink.muted),
    }
}

fn claim(acting: &mut Vec<String>, names: &[String]) -> bool {
    let free = !names.iter().any(|name| acting.contains(name));
    if free {
        acting.extend_from_slice(names);
    }
    free
}

pub fn grouped(services: &[Service]) -> Vec<(String, Vec<&Service>)> {
    let mut groups: Vec<(String, Vec<&Service>)> = Vec::new();
    for service in services {
        match groups.iter_mut().find(|(name, _)| *name == service.group) {
            Some((_, members)) => members.push(service),
            None => groups.push((service.group.clone(), vec![service])),
        }
    }
    groups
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
            acting: Vec::new(),
            watching: false,
            awaited: 0,
            heard: None,
            _polling: None,
        };
        this.refresh(cx);
        this
    }

    pub fn services_in(&self, sight: Sight) -> &[Service] {
        match &self.folder {
            Some(folder) if sight.shares(Shared::DevSuite) || sight.holds(folder) => {
                &self.suite.services
            }
            _ => &[],
        }
    }

    pub fn find(&mut self, cx: &mut Context<Self>) {
        if self.looked || !self.hub.read(cx).on("devsuite") {
            return;
        }
        let mut folders = self.hub.read(cx).folders();
        folders.retain(|folder| wsl::split(folder).is_none());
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
        cx.notify();
    }

    pub fn choose(&mut self, cx: &mut Context<Self>) {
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
                    this.awaited = match suite.console {
                        Some(_) => 0,
                        None => this.awaited.saturating_sub(1),
                    };
                    this.hear(&suite, cx);
                    if this.suite != suite || !this.read {
                        this.suite = suite;
                        this.read = true;
                        cx.notify();
                    }
                    repeat || this.awaited > 0
                });
                if !shown.unwrap_or(false) {
                    break;
                }
                cx.background_executor().timer(EVERY).await;
            }
        }));
    }

    fn hear(&mut self, suite: &Suite, cx: &mut Context<Self>) {
        let Some(last) = suite.events.iter().map(|event| event.id).max() else {
            return;
        };
        if let Some(heard) = self.heard {
            for event in suite.events.iter().filter(|event| {
                event.id > heard && matches!(event.r#type.as_str(), "crashed" | "actionFailed")
            }) {
                let message = event.message.clone();
                self.hub.update(cx, |hub, cx| hub.fail(message, cx));
            }
        }
        self.heard = Some(last);
    }

    pub fn change(
        &mut self,
        work: impl FnOnce(&Path) -> Result<(), String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.change_holding(Vec::new(), work, cx);
    }

    fn change_holding(
        &mut self,
        held: Vec<String>,
        work: impl FnOnce(&Path) -> Result<(), String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let working = cx.background_spawn(async move { work(&folder) });
        cx.spawn(async move |this, cx| {
            let result = working.await;
            this.update(cx, |this, cx| {
                if !held.is_empty() {
                    this.acting.retain(|name| !held.contains(name));
                    cx.notify();
                }
                if let Err(error) = result {
                    this.hub.update(cx, |hub, cx| hub.fail(error, cx));
                }
                this.refresh(cx);
            })
            .ok();
        })
        .detach();
    }

    pub fn act(&mut self, action: Action, names: Vec<String>, cx: &mut Context<Self>) {
        let mut held = Vec::new();
        if matches!(action, Action::Start | Action::Stop | Action::Restart) {
            if !claim(&mut self.acting, &names) {
                return;
            }
            held.clone_from(&names);
            cx.notify();
        }
        self.change_holding(
            held,
            move |folder| devsuite::act(folder, action, &names),
            cx,
        );
    }

    pub fn everything(&mut self, action: Action, cx: &mut Context<Self>) {
        self.change(
            move |folder| devsuite::act_on_everything(folder, action),
            cx,
        );
    }

    pub fn start_console(&mut self, cx: &mut Context<Self>) {
        self.awaited = CONSOLE_TRIES;
        cx.notify();
        self.change(devsuite::start_console, cx);
    }

    pub fn starting_console(&self) -> bool {
        self.awaited > 0
    }

    pub fn working(&self, name: &str) -> bool {
        self.suite.working(name) || self.acting.iter().any(|known| known == name)
    }

    fn show_suite(&self, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| hub.open(Open::Suite, cx));
    }

    fn attention(&self) -> Option<String> {
        let pending = self
            .suite
            .activities
            .iter()
            .filter(|activity| activity.pending())
            .count();
        let restart = self
            .suite
            .services
            .iter()
            .filter(|service| service.needs_restart)
            .count();
        let parts = [
            (pending > 0).then(|| format!("{pending} running or queued")),
            (!self.suite.problems.is_empty())
                .then(|| format!("{} to fix", self.suite.problems.len())),
            (restart > 0).then(|| format!("{restart} to restart")),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    fn service(&self, service: &Service, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let up = service.state.is_up();
        let busy = self.working(&service.name);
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
            (Some(problem), _) => problem.text.clone(),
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
                    .child(state_dot(service.state, ink)),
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
                        let (hub, address) = (self.hub.clone(), url.clone());
                        this.child(
                            tool(
                                SharedString::from(format!("web-{}", service.name)),
                                IconName::Globe,
                                "Open in a tab",
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                let url = url.clone();
                                this.hub.update(cx, |hub, cx| {
                                    hub.open(
                                        Open::Tab {
                                            url,
                                            private: false,
                                        },
                                        cx,
                                    )
                                });
                            }))
                            .context_menu(move |menu, _, cx| {
                                open_in_menu(menu, &hub, &address, cx)
                            }),
                        )
                    })
                    .map(|this| {
                        if service.state == ServiceState::Outside {
                            this
                        } else if up {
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
        v_flex()
            .size_full()
            .child(panel_header(
                "Dev suite",
                h_flex()
                    .child(
                        tool("refresh-suite", IconName::RefreshCw, "Refresh")
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    )
                    .when(self.folder.is_some(), |this| {
                        this.child(
                            tool("suite-page", IconName::Maximize, "Everything it can do")
                                .on_click(cx.listener(|this, _, _, cx| this.show_suite(cx))),
                        )
                    }),
                cx,
            ))
            .when_some(self.attention(), |this, attention| {
                this.child(
                    row("suite-attention", false, cx)
                        .h(px(30.))
                        .cursor_pointer()
                        .text_size(px(12.))
                        .child(icon(IconName::TriangleAlert, 12.).text_color(ink.warning))
                        .child(div().flex_1().truncate().child(attention))
                        .child(icon(IconName::ChevronRight, 12.).text_color(ink.muted))
                        .on_click(cx.listener(|this, _, _, cx| this.show_suite(cx))),
                )
            })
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
                            "Start its console once. Lattice remembers the services after that."
                                .to_owned()
                        }),
                        Some(
                            Button::new("start-console")
                                .small()
                                .label("Start its console")
                                .loading(self.starting_console())
                                .on_click(cx.listener(|this, _, _, cx| this.start_console(cx)))
                                .into_any_element(),
                        ),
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
                        .children(grouped(&suite.services).into_iter().map(|(name, services)| {
                            let names = services
                                .iter()
                                .filter(|service| {
                                    service.enabled
                                        && !service.state.is_up()
                                        && !self.acting.contains(&service.name)
                                })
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
                                        .when(!names.is_empty(), |this| {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn a_service_is_only_held_back_by_work_on_that_service() {
        let names = |names: &[&str]| {
            names
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>()
        };
        let mut acting = Vec::new();
        assert!(claim(&mut acting, &names(&["api"])));
        assert!(claim(&mut acting, &names(&["web"])));
        assert!(!claim(&mut acting, &names(&["worker", "api"])));
        assert_eq!(acting, names(&["api", "web"]));
    }
}
