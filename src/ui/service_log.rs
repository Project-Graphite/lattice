use super::services::ServicesPanel;
use super::{Hub, Open, tool};
use crate::devsuite::{self, Action, ServiceState};
use crate::terminal::{Terminal, TerminalEvent};
use crate::theme::ink;
use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::HashMap;
use std::time::Duration;

const EVERY: Duration = Duration::from_millis(700);
const SIZE: (usize, usize) = (120, 30);

#[derive(Default)]
struct Log {
    screen: Option<Entity<Terminal>>,
    read_to: u64,
    problem: Option<String>,
    _links: Option<Subscription>,
}

pub struct ServiceLog {
    hub: Entity<Hub>,
    services: Entity<ServicesPanel>,
    pub name: String,
    logs: HashMap<String, Log>,
    shown: bool,
    _reading: Option<Task<()>>,
    _observation: Subscription,
}

impl ServiceLog {
    pub fn new(
        hub: Entity<Hub>,
        services: Entity<ServicesPanel>,
        name: String,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            _observation: cx.observe(&services, |_, _, cx| cx.notify()),
            hub,
            services,
            logs: HashMap::from([(name.clone(), Log::default())]),
            name,
            shown: false,
            _reading: None,
        }
    }

    pub fn switch(&mut self, name: String, cx: &mut Context<Self>) {
        if self.name != name {
            self.logs.entry(name.clone()).or_default();
            self.name = name;
            self._reading = None;
            self.show(self.shown, cx);
            cx.notify();
        }
    }

    pub fn show(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.shown = shown;
        let Some(folder) = self.services.read(cx).folder.clone().filter(|_| shown) else {
            self._reading = None;
            return;
        };
        if self._reading.is_some() {
            return;
        }
        let path = devsuite::log_path(&folder, &self.name);
        let name = self.name.clone();
        self._reading = Some(cx.spawn(async move |this, cx| {
            loop {
                let Ok(from) = this.update(cx, |this, _| this.logs[&this.name].read_to) else {
                    break;
                };
                let (path, folder, name) = (path.clone(), folder.clone(), name.clone());
                let (read, size) = cx
                    .background_spawn(async move {
                        (
                            devsuite::read_log(&path, from),
                            devsuite::log_size(&folder, &name),
                        )
                    })
                    .await;
                let shown = this.update(cx, |this, cx| {
                    let Some(log) = this.logs.get_mut(&this.name) else {
                        return;
                    };
                    match read {
                        Ok((end, bytes)) => {
                            if end < from {
                                log.screen = None;
                            }
                            log.read_to = end;
                            log.problem = None;
                            if !bytes.is_empty() {
                                this.write(&bytes, size.unwrap_or(SIZE), cx);
                            }
                        }
                        Err(error) => log.problem = Some(error.to_string()),
                    }
                    cx.notify();
                });
                if shown.is_err() {
                    break;
                }
                cx.background_executor().timer(EVERY).await;
            }
        }));
    }

    fn write(&mut self, bytes: &[u8], size: (usize, usize), cx: &mut Context<Self>) {
        let font_size = self.hub.read(cx).settings.terminal_font_size;
        let Some(log) = self.logs.get_mut(&self.name) else {
            return;
        };
        let screen = match &log.screen {
            Some(screen) => screen.clone(),
            None => {
                let screen = Terminal::replay(size, font_size, cx);
                log._links = Some(cx.subscribe(&screen, |this, _, event, cx| {
                    if let TerminalEvent::OpenUrl(url) = event {
                        let url = url.clone();
                        this.hub.update(cx, |hub, cx| hub.open(Open::Web(url), cx));
                    }
                }));
                log.screen = Some(screen.clone());
                screen
            }
        };
        screen.update(cx, |screen, cx| screen.feed(bytes, cx));
    }

    fn switcher(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let ink = ink(cx);
        let services = self.services.read(cx).suite.services.clone();
        h_flex()
            .id("log-services")
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .overflow_x_scroll()
            .children(services.into_iter().map(|service| {
                let on = service.name == self.name;
                let name = service.name.clone();
                h_flex()
                    .id(SharedString::from(service.name.clone()))
                    .flex_shrink_0()
                    .h(px(24.))
                    .px_2()
                    .gap_1p5()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_color(if on { ink.text } else { ink.muted })
                    .when(on, |this| this.bg(ink.overlay))
                    .hover(|style| style.text_color(ink.text))
                    .child(
                        div()
                            .size(px(6.))
                            .rounded_full()
                            .bg(if service.state == ServiceState::Crashed {
                                ink.danger
                            } else if service.state.is_up() {
                                ink.positive
                            } else {
                                ink.outline_strong
                            }),
                    )
                    .child(service.name)
                    .on_click(cx.listener(move |this, _, _, cx| this.switch(name.clone(), cx)))
            }))
    }
}

impl Render for ServiceLog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let service = self
            .services
            .read(cx)
            .suite
            .services
            .iter()
            .find(|service| service.name == self.name)
            .cloned();
        let log = &self.logs[&self.name];
        let (screen, problem) = (log.screen.clone(), log.problem.is_some());
        let switcher = self.switcher(cx);
        let up = service
            .as_ref()
            .is_some_and(|service| service.state.is_up());
        let act = |id: &'static str, glyph, tip, action, cx: &mut Context<Self>| {
            tool(id, glyph, tip).on_click(cx.listener(move |this, _, _, cx| {
                let names = vec![this.name.clone()];
                this.services
                    .update(cx, |services, cx| services.act(action, names, cx));
            }))
        };
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .h(px(38.))
                    .flex_shrink_0()
                    .px_3()
                    .gap_2()
                    .border_b_1()
                    .border_color(ink.outline)
                    .text_size(px(12.5))
                    .child(switcher)
                    .child(
                        div()
                            .flex_shrink_0()
                            .max_w(px(220.))
                            .truncate()
                            .text_color(ink.muted)
                            .child(service.map_or(String::new(), |service| {
                                service
                                    .problem
                                    .unwrap_or_else(|| service.state.label().to_owned())
                            })),
                    )
                    .map(|this| {
                        if up {
                            this.child(act(
                                "log-restart",
                                IconName::RotateCcw,
                                "Restart",
                                Action::Restart,
                                cx,
                            ))
                            .child(act(
                                "log-stop",
                                IconName::CircleStop,
                                "Stop",
                                Action::Stop,
                                cx,
                            ))
                        } else {
                            this.child(act("log-start", IconName::Play, "Start", Action::Start, cx))
                        }
                    }),
            )
            .map(|this| match screen {
                Some(screen) => this.child(div().flex_1().min_h_0().child(screen)),
                None => this.child(super::empty(
                    IconName::ScrollText,
                    "No output yet",
                    if problem {
                        "This service has not been started by the dev suite."
                    } else {
                        "Its output appears here as soon as it writes some."
                    },
                    None,
                    cx,
                )),
            })
    }
}
