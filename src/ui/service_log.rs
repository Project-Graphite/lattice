use super::services::ServicesPanel;
use super::{Hub, Open, tool};
use crate::devsuite::{self, Action};
use crate::terminal::{Terminal, TerminalEvent};
use crate::theme::ink;
use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::time::Duration;

const EVERY: Duration = Duration::from_millis(700);
const SIZE: (usize, usize) = (120, 30);

pub struct ServiceLog {
    hub: Entity<Hub>,
    services: Entity<ServicesPanel>,
    pub name: String,
    screen: Option<Entity<Terminal>>,
    read_to: u64,
    problem: Option<String>,
    _reading: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl ServiceLog {
    pub fn new(
        hub: Entity<Hub>,
        services: Entity<ServicesPanel>,
        name: String,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            _subscriptions: vec![cx.observe(&services, |_, _, cx| cx.notify())],
            hub,
            services,
            name,
            screen: None,
            read_to: 0,
            problem: None,
            _reading: None,
        }
    }

    pub fn show(&mut self, shown: bool, cx: &mut Context<Self>) {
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
                let Ok(from) = this.update(cx, |this, _| this.read_to) else {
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
                    match read {
                        Ok((end, bytes)) => {
                            if end < from {
                                this.screen = None;
                            }
                            this.read_to = end;
                            this.problem = None;
                            if !bytes.is_empty() {
                                this.write(&bytes, size.unwrap_or(SIZE), cx);
                            }
                        }
                        Err(error) => this.problem = Some(error.to_string()),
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
        if self.screen.is_none() {
            let screen = Terminal::replay(size, self.hub.read(cx).settings.terminal_font_size, cx);
            self._subscriptions.truncate(1);
            self._subscriptions
                .push(cx.subscribe(&screen, |this, _, event, cx| {
                    if let TerminalEvent::OpenUrl(url) = event {
                        let url = url.clone();
                        this.hub.update(cx, |hub, cx| hub.open(Open::Web(url), cx));
                    }
                }));
            self.screen = Some(screen);
        }
        if let Some(screen) = &self.screen {
            screen.update(cx, |screen, cx| screen.feed(bytes, cx));
        }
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
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.name.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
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
            .map(|this| match (&self.screen, &self.problem) {
                (Some(screen), _) => this.child(div().flex_1().min_h_0().child(screen.clone())),
                (None, problem) => this.child(super::empty(
                    IconName::ScrollText,
                    "No output yet",
                    match problem {
                        Some(_) => "This service has not been started by the dev suite.",
                        None => "Its output appears here as soon as it writes some.",
                    },
                    None,
                    cx,
                )),
            })
    }
}
