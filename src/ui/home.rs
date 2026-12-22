use super::requests::{RequestCard, sync};
use super::services::ServicesPanel;
use super::usage::limits;
use super::{
    Hub, Open, agent_icon, ago, empty, heading, icon, row, state_mark, tokens, tool, workspace,
};
use crate::agents::{Agent, Origin};
use crate::devsuite::ServiceState;
use crate::files;
use crate::live::{Activity, LiveSession};
use crate::theme::{DISPLAY_FONT, ink};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const RECENT: usize = 9;
const IDLE: usize = 6;

pub struct Home {
    hub: Entity<Hub>,
    services: Entity<ServicesPanel>,
    cards: Vec<Entity<RequestCard>>,
    _observations: [Subscription; 2],
}

impl Home {
    pub fn new(
        hub: Entity<Hub>,
        services: Entity<ServicesPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            _observations: [
                cx.observe_in(&hub, window, |this, hub, window, cx| {
                    sync(&mut this.cards, &hub, None, window, cx);
                    cx.notify();
                }),
                cx.observe(&services, |_, _, cx| cx.notify()),
            ],
            hub,
            services,
            cards: Vec::new(),
        }
    }

    fn start(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let folder = self.hub.read(cx).state.folder.clone();
        let name = folder.as_deref().map(files::name);
        let tile = |id: &'static str, glyph: Icon, label: &'static str| {
            h_flex()
                .id(id)
                .flex_1()
                .h(px(56.))
                .px_4()
                .gap_3()
                .bg(ink.background)
                .cursor_pointer()
                .hover(|style| style.bg(ink.raised))
                .text_size(px(13.5))
                .child(glyph)
                .child(label)
        };
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .font_family(DISPLAY_FONT)
                            .font_semibold()
                            .text_size(px(22.))
                            .child("Start in"),
                    )
                    .child(
                        h_flex()
                            .id("start-folder")
                            .gap_1()
                            .font_family(DISPLAY_FONT)
                            .font_semibold()
                            .text_size(px(22.))
                            .cursor_pointer()
                            .border_b_1()
                            .border_color(ink.muted)
                            .hover(|style| style.border_color(ink.text))
                            .child(name.unwrap_or_else(|| "your home folder".to_owned()))
                            .child(icon(IconName::ChevronDown, 16.).text_color(ink.muted))
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(workspace::SwitchFolder), cx);
                            }),
                    ),
            )
            .child(
                lattice(ink.outline_strong)
                    .flex()
                    .children(Agent::ALL.map(|agent| {
                        let folder = folder.clone();
                        tile(agent.key(), icon(agent.icon(), 18.), agent.name()).on_click(
                            cx.listener(move |this, _, _, cx| {
                                let cwd = folder
                                    .clone()
                                    .unwrap_or_else(|| this.hub.read(cx).paths.home.clone());
                                this.hub.update(cx, |hub, cx| {
                                    hub.open(
                                        Open::NewSession {
                                            agent,
                                            cwd,
                                            account: None,
                                        },
                                        cx,
                                    );
                                });
                            }),
                        )
                    }))
                    .child(
                        tile("shell", icon(IconName::SquareTerminal, 18.), "Terminal").on_click(
                            |_, window, cx| {
                                window.dispatch_action(Box::new(workspace::NewTerminal), cx);
                            },
                        ),
                    ),
            )
    }

    fn live(&self, session: &LiveSession, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let id = session.id.clone();
        let place = [
            session.cwd.as_deref().map(files::name),
            session.branch.clone(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let (done, all) = session.tasks;
        v_flex()
            .id(SharedString::from(session.id.clone()))
            .min_h(px(124.))
            .p_4()
            .gap_1p5()
            .bg(ink.background)
            .cursor_pointer()
            .hover(|style| style.bg(ink.raised))
            .child(
                h_flex()
                    .gap_2()
                    .text_size(px(12.))
                    .text_color(ink.muted)
                    .child(state_mark(session.activity, cx))
                    .child(div().flex_1().child(session.activity.label()))
                    .child(ago(session.since_ms))
                    .child(agent_icon(session.agent, 13.)),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .font_medium()
                    .line_clamp(2)
                    .child(session.title.clone()),
            )
            .child(
                div()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(ink.muted)
                    .child(session.doing.clone().unwrap_or_default()),
            )
            .child(div().flex_1())
            .child(
                h_flex()
                    .gap_2()
                    .text_size(px(11.5))
                    .text_color(ink.muted)
                    .child(div().flex_1().min_w_0().truncate().child(place))
                    .when(all > 0, |this| this.child(format!("{done} of {all} tasks")))
                    .children(session.context_tokens.map(tokens)),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let id = id.clone();
                this.hub
                    .update(cx, |hub, cx| hub.open(Open::Session(id), cx));
            }))
            .into_any_element()
    }

    fn line(
        &self,
        id: String,
        agent: Option<Agent>,
        title: String,
        folder: Option<String>,
        when: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = ink(cx);
        let opened = id.clone();
        row(SharedString::from(id), false, cx)
            .mx(px(-12.))
            .w_auto()
            .h(px(34.))
            .rounded(px(6.))
            .cursor_pointer()
            .text_size(px(13.))
            .child(agent_icon(agent, 13.).text_color(ink.muted))
            .child(div().flex_1().min_w_0().truncate().child(title))
            .child(
                div()
                    .max_w(px(130.))
                    .truncate()
                    .text_size(px(12.))
                    .text_color(ink.muted)
                    .children(folder),
            )
            .child(
                div()
                    .w(px(34.))
                    .text_right()
                    .text_size(px(12.))
                    .text_color(ink.muted)
                    .child(ago(when)),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let id = opened.clone();
                this.hub
                    .update(cx, |hub, cx| hub.open(Open::Session(id), cx));
            }))
            .into_any_element()
    }

    fn idle(&self, sessions: Vec<LiveSession>, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let more = sessions.len().saturating_sub(IDLE);
        v_flex()
            .gap_1()
            .child(div().pb_1().child(heading("Open and idle", cx)))
            .children(sessions.into_iter().take(IDLE).map(|session| {
                let folder = session.cwd.as_deref().map(files::name);
                self.line(
                    session.id,
                    session.agent,
                    session.title,
                    folder,
                    session.since_ms,
                    cx,
                )
            }))
            .when(more > 0, |this| {
                this.child(
                    div()
                        .id("more-idle")
                        .py_1()
                        .cursor_pointer()
                        .text_size(px(12.5))
                        .text_color(ink.muted)
                        .hover(|style| style.text_color(ink.text))
                        .child(format!("{more} more"))
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(workspace::ShowSessions), cx);
                        }),
                )
            })
    }

    fn recent(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let sessions = hub
            .index
            .sessions
            .iter()
            .filter(|session| {
                session.origin != Origin::Headless
                    && !session.archived
                    && !hub.state.archived.contains(&session.id)
                    && hub.live_session(&session.id).is_none()
            })
            .take(RECENT)
            .cloned()
            .collect::<Vec<_>>();
        v_flex()
            .gap_1()
            .child(div().pb_1().child(heading("Pick up again", cx)))
            .when(sessions.is_empty(), |this| {
                this.child(div().text_size(px(13.)).text_color(ink.muted).child(
                    if hub.index.reading.is_some() {
                        "Reading your sessions"
                    } else {
                        "Your past sessions appear here"
                    },
                ))
            })
            .children(sessions.into_iter().map(|session| {
                let folder = session.cwd.as_deref().map(files::name);
                self.line(
                    session.id,
                    Some(session.agent),
                    session.title,
                    folder,
                    session.updated_ms,
                    cx,
                )
            }))
    }

    fn suite(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let suite = &self.services.read(cx).suite;
        if suite.services.is_empty() {
            return None;
        }
        let count = |wanted: fn(ServiceState) -> bool| {
            suite
                .services
                .iter()
                .filter(|service| wanted(service.state))
                .count()
        };
        let (up, crashed) = (
            count(ServiceState::is_up),
            count(|state| state == ServiceState::Crashed),
        );
        Some(
            v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .justify_between()
                        .child(heading("Dev suite", cx))
                        .child(
                            tool("home-services", IconName::ArrowRight, "Show its services")
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(workspace::ShowServices), cx);
                                }),
                        ),
                )
                .child(div().flex().flex_wrap().gap_1().children(
                    suite.services.iter().enumerate().map(|(at, service)| {
                        let (name, state) = (service.name.clone(), service.state);
                        div()
                            .id(("service", at))
                            .size(px(14.))
                            .rounded(px(3.))
                            .map(|this| match state {
                                ServiceState::Running | ServiceState::Outside => {
                                    this.bg(ink.positive)
                                }
                                ServiceState::Starting => this.bg(ink.warning),
                                ServiceState::Crashed => this.bg(ink.danger),
                                ServiceState::Stopped => {
                                    this.border_1().border_color(ink.outline_strong)
                                }
                            })
                            .tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(format!(
                                    "{name}: {}",
                                    state.label()
                                ))
                                .build(window, cx)
                            })
                    }),
                ))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(ink.muted)
                        .child(match crashed {
                            0 => format!("{up} of {} running", suite.services.len()),
                            crashed => format!(
                                "{up} of {} running, {crashed} crashed",
                                suite.services.len()
                            ),
                        }),
                ),
        )
    }
}

fn lattice(color: Hsla) -> Div {
    div()
        .border_1()
        .border_color(color)
        .bg(color)
        .gap(px(1.))
        .rounded(px(10.))
        .overflow_hidden()
}

impl Render for Home {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let (idle, sessions) = self
            .hub
            .read(cx)
            .live
            .sessions
            .iter()
            .filter(|session| !session.headless)
            .cloned()
            .partition::<Vec<_>, _>(|session| session.activity == Activity::Idle);
        let nothing = idle.is_empty() && sessions.is_empty();
        let columns = if window.viewport_size().width > px(1_250.) {
            3
        } else {
            2
        }
        .min(sessions.len().max(1));
        let blanks = sessions.len().next_multiple_of(columns) - sessions.len();
        let limits = limits(self.hub.read(cx), cx);
        let suite = self.suite(cx);
        div().id("home").size_full().overflow_y_scroll().child(
            v_flex()
                .max_w(px(1_120.))
                .mx_auto()
                .px_8()
                .py_10()
                .gap_10()
                .child(self.start(cx))
                .when(!self.cards.is_empty(), |this| {
                    this.child(
                        v_flex()
                            .gap_3()
                            .child(heading("Waiting for you", cx))
                            .child(
                                lattice(ink.outline_strong).flex().flex_col().children(
                                    self.cards
                                        .iter()
                                        .map(|card| div().bg(ink.background).child(card.clone())),
                                ),
                            ),
                    )
                })
                .when(nothing || !sessions.is_empty(), |this| {
                    this.child(v_flex().gap_3().child(heading("Now", cx)).child(
                        if sessions.is_empty() {
                            div()
                                .h(px(124.))
                                .border_1()
                                .border_color(ink.outline_strong)
                                .rounded(px(10.))
                                .child(empty(
                                    IconName::Bot,
                                    "No agent is running",
                                    "Sessions appear here wherever you start them.",
                                    None,
                                    cx,
                                ))
                        } else {
                            lattice(ink.outline_strong)
                                .grid()
                                .grid_cols(columns as u16)
                                .children(sessions.iter().map(|session| self.live(session, cx)))
                                .children((0..blanks).map(|_| div().bg(ink.background)))
                        },
                    ))
                })
                .child(
                    h_flex()
                        .items_start()
                        .gap_12()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_8()
                                .when(!idle.is_empty(), |this| this.child(self.idle(idle, cx)))
                                .child(self.recent(cx)),
                        )
                        .child(
                            v_flex()
                                .w(px(340.))
                                .flex_shrink_0()
                                .gap_8()
                                .when(!limits.is_empty(), |this| {
                                    this.child(
                                        v_flex()
                                            .gap_4()
                                            .child(heading("Plan limits", cx))
                                            .children(limits),
                                    )
                                })
                                .children(suite),
                        ),
                ),
        )
    }
}
