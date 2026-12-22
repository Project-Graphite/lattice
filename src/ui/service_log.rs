use super::services::{ServicesPanel, state_dot};
use super::{Hub, Open, log_lines, tool};
use crate::devsuite::{self, Action};
use crate::frame::Frame;
use crate::log_text::{Level, LogText};
use crate::terminal::{Terminal, TerminalEvent};
use crate::theme::ink;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::HashMap;
use std::time::Duration;

const EVERY: Duration = Duration::from_millis(700);
const SIZE: (usize, usize) = (120, 30);

#[derive(Default)]
struct Kept {
    screen: Option<Entity<Terminal>>,
    read_to: u64,
    started_at: Option<String>,
    problem: Option<String>,
    text: LogText,
    _links: Option<Subscription>,
}

impl Kept {
    fn start_over(&mut self) {
        self.screen = None;
        self.text = LogText::default();
        self.read_to = 0;
    }
}

pub struct ServiceLog {
    hub: Entity<Hub>,
    services: Entity<ServicesPanel>,
    pub name: String,
    kept: HashMap<String, Kept>,
    search: Option<(Entity<InputState>, Subscription)>,
    level: Level,
    scroll: UniformListScrollHandle,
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
            name,
            kept: HashMap::new(),
            search: None,
            level: Level::Plain,
            scroll: UniformListScrollHandle::new(),
            _reading: None,
        }
    }

    pub fn switch(&mut self, name: String, cx: &mut Context<Self>) {
        if self.name != name {
            self.name = name;
            self._reading = None;
            cx.notify();
        }
    }

    pub fn show(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.services.read(cx).folder.clone().filter(|_| shown) else {
            self._reading = None;
            return;
        };
        if self._reading.is_some() {
            return;
        }
        let path = devsuite::log_path(&folder, &self.name);
        let name = self.name.clone();
        self._reading = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                let Ok(from) = this.update_in(cx, |this, window, cx| {
                    (!Frame::of(window).is_some_and(Frame::is_out_of_sight))
                        .then(|| this.read_from(&name, cx))
                }) else {
                    break;
                };
                if let Some(from) = from {
                    let (path, folder, wanted) = (path.clone(), folder.clone(), name.clone());
                    let (read, size) = cx
                        .background_spawn(async move {
                            (
                                devsuite::read_log(&path, from),
                                devsuite::log_size(&folder, &wanted),
                            )
                        })
                        .await;
                    let taken = this.update(cx, |this, cx| {
                        this.take(&name, from, read, size.unwrap_or(SIZE), cx);
                    });
                    if taken.is_err() {
                        break;
                    }
                }
                cx.background_executor().timer(EVERY).await;
            }
        }));
    }

    fn read_from(&mut self, name: &str, cx: &mut Context<Self>) -> u64 {
        let started_at = self
            .services
            .read(cx)
            .suite
            .services
            .iter()
            .find(|service| service.name == name)
            .and_then(|service| service.started_at.clone());
        let kept = self.kept(name);
        if devsuite::restarted(&mut kept.started_at, started_at.as_deref()) && kept.read_to > 0 {
            kept.start_over();
            cx.notify();
        }
        kept.read_to
    }

    fn take(
        &mut self,
        name: &str,
        from: u64,
        read: std::io::Result<(u64, Vec<u8>)>,
        size: (usize, usize),
        cx: &mut Context<Self>,
    ) {
        let kept = self.kept(name);
        match read {
            Ok((end, bytes)) => {
                let cut = end < from;
                if cut {
                    kept.start_over();
                }
                kept.read_to = end;
                if kept.problem.take().is_some() || cut {
                    cx.notify();
                }
                if !bytes.is_empty() {
                    kept.text.add(name, &bytes);
                    self.write(name, &bytes, size, cx);
                    cx.notify();
                }
            }
            Err(error) => {
                let problem = Some(error.to_string());
                if kept.problem != problem {
                    kept.problem = problem;
                    cx.notify();
                }
            }
        }
    }

    fn kept(&mut self, name: &str) -> &mut Kept {
        self.kept.entry(name.to_owned()).or_default()
    }

    fn write(&mut self, name: &str, bytes: &[u8], size: (usize, usize), cx: &mut Context<Self>) {
        if self.kept(name).screen.is_none() {
            let screen = Terminal::replay(size, self.hub.read(cx).settings.terminal_font_size, cx);
            let links = cx.subscribe(&screen, |this, _, event, cx| {
                if let TerminalEvent::OpenUrl(url) = event {
                    let url = url.clone();
                    this.hub.update(cx, |hub, cx| hub.open(Open::Web(url), cx));
                }
            });
            let kept = self.kept(name);
            kept.screen = Some(screen);
            kept._links = Some(links);
        }
        if let Some(screen) = &self.kept(name).screen {
            screen.update(cx, |screen, cx| screen.feed(bytes, cx));
        }
    }

    fn switcher(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let ink = ink(cx);
        let services = self.services.read(cx).suite.services.clone();
        h_flex()
            .id("log-services")
            .flex_1()
            .min_w(px(260.))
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
                    .child(state_dot(service.state, ink))
                    .child(service.name)
                    .on_click(cx.listener(move |this, _, _, cx| this.switch(name.clone(), cx)))
            }))
    }

    fn search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some((search, _)) = &self.search {
            return search.clone();
        }
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search the log"));
        let changes = cx.subscribe(&search, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        self.search = Some((search.clone(), changes));
        search
    }
}

impl Render for ServiceLog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.show(true, window, cx);
        let ink = ink(cx);
        let search = self.search(window, cx);
        let query = search.read(cx).value().to_string();
        let filtering = !query.is_empty() || self.level != Level::Plain;
        let services = self.services.read(cx);
        let service = services
            .suite
            .services
            .iter()
            .find(|service| service.name == self.name)
            .cloned();
        let infra = services
            .suite
            .infra
            .iter()
            .any(|piece| piece.name == self.name);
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
        let this = cx.entity();
        let kept = self.kept.get(&self.name);
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .min_h(px(40.))
                    .flex_shrink_0()
                    .flex_wrap()
                    .px_3()
                    .py_1p5()
                    .gap_2()
                    .border_b_1()
                    .border_color(ink.outline)
                    .text_size(px(12.5))
                    .child(switcher)
                    .child(
                        h_flex()
                            .min_w_0()
                            .max_w_full()
                            .gap_2()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .max_w(px(220.))
                                    .truncate()
                                    .text_color(ink.muted)
                                    .child(service.map_or(String::new(), |service| {
                                        service.problem.map_or_else(
                                            || service.state.label().to_owned(),
                                            |problem| problem.text,
                                        )
                                    })),
                            )
                            .child(log_lines::filter_bar(
                                &search,
                                self.level,
                                cx,
                                move |level, cx| {
                                    this.update(cx, |this, cx| {
                                        this.level = level;
                                        cx.notify();
                                    });
                                },
                            ))
                            .when(!infra, |this| {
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
                                    this.child(act(
                                        "log-start",
                                        IconName::Play,
                                        "Start",
                                        Action::Start,
                                        cx,
                                    ))
                                }
                            }),
                    ),
            )
            .map(|this| {
                match kept.and_then(|kept| kept.screen.as_ref().map(|screen| (kept, screen))) {
                    Some((kept, _)) if filtering => {
                        this.child(div().flex_1().min_h_0().py_1().child(log_lines::list(
                            "log-matches",
                            kept.text.matching(&query, self.level, |_| false),
                            false,
                            &self.scroll,
                            cx,
                        )))
                    }
                    Some((_, screen)) => this.child(div().flex_1().min_h_0().child(screen.clone())),
                    None => this.child(super::empty(
                        IconName::ScrollText,
                        "No output yet",
                        match kept.and_then(|kept| kept.problem.as_ref()) {
                            Some(_) => "This service has not been started by the dev suite.",
                            None => "Its output appears here as soon as it writes some.",
                        },
                        None,
                        cx,
                    )),
                }
            })
    }
}
