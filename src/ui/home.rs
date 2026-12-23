use super::cast::{self, Persona, Tones};
use super::desk::Desk;
use super::groups::cards;
use super::motion::{glide, rise, settle};
use super::requests::{RequestCard, press, sync};
use super::services::ServicesPanel;
use super::usage::limits;
use super::{
    Hub, Open, agent_icon, ago, background, context, empty, heading, icon, now_ms, row, state_mark,
    tool, workspace,
};
use crate::agents::{Agent, Origin};
use crate::council::{Mood, convening, sharing};
use crate::devsuite::ServiceState;
use crate::files;
use crate::live::{Activity, LiveSession};
use crate::scopes::Sight;
use crate::theme::{DISPLAY_FONT, ink};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme, Icon, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::PathBuf;
use std::time::Duration;

const RECENT: usize = 8;
const IDLE: usize = 4;
const SPACING: f32 = 24.;
const FIELD: f32 = 300.;
const GLOW: f32 = 150.;
const WAVE: Duration = Duration::from_millis(1_100);

pub struct Home {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    services: Entity<ServicesPanel>,
    cards: Vec<Entity<RequestCard>>,
    focus: FocusHandle,
    pointer: Option<Point<Pixels>>,
    last_pointer: Point<Pixels>,
    _observations: [Subscription; 3],
}

impl Home {
    pub fn new(
        desk: Entity<Desk>,
        services: Entity<ServicesPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hub = desk.read(cx).hub.clone();
        Self {
            _observations: [
                cx.observe_in(&hub, window, |this, _, window, cx| this.call(window, cx)),
                cx.observe_in(&desk, window, |this, _, window, cx| this.call(window, cx)),
                cx.observe(&services, |_, _, cx| cx.notify()),
            ],
            hub,
            desk,
            services,
            cards: Vec::new(),
            focus: cx.focus_handle(),
            pointer: None,
            last_pointer: Point::default(),
        }
    }

    fn point_at(&mut self, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        if at != self.pointer {
            self.pointer = at;
            self.last_pointer = at.unwrap_or(self.last_pointer);
            cx.notify();
        }
    }

    fn call(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let space = self.desk.read(cx).space;
        let calls = |hub: &Hub, id: &str| {
            let sight = Sight {
                scopes: &hub.scopes,
                space,
            };
            sight.calls(id, hub.cwd_of(id))
        };
        sync(&mut self.cards, &self.hub, calls, true, window, cx);
        cx.notify();
    }

    fn live_here<'a>(&self, cx: &'a App) -> impl Iterator<Item = &'a LiveSession> {
        let hub = self.hub.read(cx);
        let sight = self.desk.read(cx).sight(hub);
        let live = hub.live.sessions.iter();
        live.filter(move |session| sight.has(&session.id, session.cwd.as_deref()))
    }

    fn neighbours(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let desk = self.desk.read(cx);
        let neighbours = hub.neighbours(desk.space);
        (!neighbours.is_empty() && !desk.sight(hub).everything()).then(|| {
            v_flex()
                .gap_3()
                .child(heading("Other workspaces", cx))
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .children(neighbours.into_iter().map(|neighbour| {
                            let space = neighbour.space;
                            h_flex()
                                .id(("neighbour", space as usize))
                                .h(px(36.))
                                .px_3()
                                .gap_2()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(ink.outline_strong)
                                .bg(ink.background)
                                .cursor_pointer()
                                .hover(|style| style.bg(ink.raised))
                                .child(state_mark(neighbour.activity, cx))
                                .child(
                                    div()
                                        .max_w(px(220.))
                                        .truncate()
                                        .font_medium()
                                        .child(neighbour.name),
                                )
                                .child(div().text_color(ink.muted).child(neighbour.said))
                                .on_click(move |_, window, cx| {
                                    window.dispatch_action(
                                        Box::new(workspace::beside::ShowWorkspace(space)),
                                        cx,
                                    );
                                })
                        })),
                )
        })
    }

    fn start(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let folder = self.desk.read(cx).folder.clone();
        let name = folder.as_deref().map(files::name);
        let tile = |id: &'static str, glyph: Icon, label: &'static str| {
            h_flex()
                .id(id)
                .flex_1()
                .min_w_0()
                .h(px(56.))
                .px_4()
                .gap_3()
                .bg(ink.background)
                .cursor_pointer()
                .hover(|style| style.bg(ink.overlay))
                .text_size(px(13.5))
                .child(glyph)
                .child(div().min_w_0().truncate().child(label))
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
                    .children(
                        self.hub
                            .read(cx)
                            .agents()
                            .collect::<Vec<_>>()
                            .into_iter()
                            .map(|agent| {
                                let folder = folder.clone();
                                tile(agent.key(), icon(agent.icon(), 18.), agent.name()).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        let cwd = folder.clone().unwrap_or_else(|| {
                                            this.hub.read(cx).paths.home.clone()
                                        });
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
                            }),
                    )
                    .child(
                        tile("shell", icon(IconName::SquareTerminal, 18.), "Terminal").on_click(
                            |_, window, cx| {
                                window.dispatch_action(Box::new(workspace::NewTerminal), cx);
                            },
                        ),
                    )
                    .children(self.hub.read(cx).on("web").then(|| {
                        tile("web", icon(IconName::Globe, 18.), "Web page").on_click(
                            |_, window, cx| {
                                window.dispatch_action(Box::new(workspace::NewWebTab), cx);
                            },
                        )
                    }))
                    .children(self.hub.read(cx).lacks_an_agent().then(|| {
                        tile("add", icon(IconName::Plus, 18.), "Add an agent").on_click(
                            |_, window, cx| {
                                window.dispatch_action(Box::new(workspace::ShowCustomise), cx);
                            },
                        )
                    })),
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
                    .child(session.activity.label())
                    .when(self.hub.read(cx).job(&session.id).is_some(), |this| {
                        this.child(background::chip("Background", cx))
                    })
                    .child(div().flex_1())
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
                    .children(
                        self.hub
                            .read(cx)
                            .fill(&session.id)
                            .map(|fill| context::mark(fill, "card-context", cx)),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let id = id.clone();
                this.hub
                    .update(cx, |hub, cx| hub.open(Open::Session(id), cx));
            }))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn line(
        &self,
        id: String,
        agent: Option<Agent>,
        title: String,
        folder: Option<PathBuf>,
        when: u64,
        chip: Option<String>,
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
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(div().min_w_0().truncate().child(title))
                    .children(chip.map(|chip| background::chip(chip, cx))),
            )
            .child(
                div()
                    .max_w(px(130.))
                    .truncate()
                    .text_size(px(12.))
                    .text_color(ink.muted)
                    .children(folder.as_deref().map(files::name)),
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

    fn recent(&self, idle: Vec<LiveSession>, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let sight = self.desk.read(cx).sight(hub);
        let everything = sight.everything();
        let own = sight
            .root()
            .filter(|_| !sight.is_alone())
            .map(|root| root.name.clone());
        let past = hub
            .index
            .sessions
            .iter()
            .filter(|session| {
                sight.has(&session.id, session.cwd.as_deref())
                    && session.origin != Origin::Headless
                    && !session.archived
                    && !hub.state.archived.contains(&session.id)
                    && hub.live_session(&session.id).is_none()
            })
            .take(RECENT)
            .cloned()
            .collect::<Vec<_>>();
        let nothing = idle.is_empty() && past.is_empty();
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .pb_1()
                    .justify_between()
                    .gap_2()
                    .child(heading("Recent sessions", cx))
                    .children(own.map(|own| {
                        h_flex()
                            .id("whose-sessions")
                            .px_2()
                            .h(px(22.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(ink.muted)
                            .hover(|style| style.bg(ink.raised).text_color(ink.text))
                            .child(if everything {
                                "Every workspace".to_owned()
                            } else {
                                format!("Only {own}")
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.desk
                                    .update(cx, |desk, cx| desk.show_everything(!everything, cx));
                            }))
                    }))
                    .child(div().flex_1())
                    .child(
                        tool("home-sessions", IconName::ArrowRight, "Show every session").on_click(
                            |_, window, cx| {
                                window.dispatch_action(Box::new(workspace::ShowSessions), cx);
                            },
                        ),
                    ),
            )
            .when(nothing, |this| {
                this.child(div().text_size(px(13.)).text_color(ink.muted).child(
                    if hub.index.reading.is_some() {
                        "Reading your sessions"
                    } else {
                        "Your past sessions appear here"
                    },
                ))
            })
            .children(idle.into_iter().take(IDLE).map(|session| {
                self.line(
                    session.id,
                    session.agent,
                    session.title,
                    session.cwd,
                    session.since_ms,
                    Some("Open".to_owned()),
                    cx,
                )
            }))
            .children(past.into_iter().map(|session| {
                let chip = self
                    .hub
                    .read(cx)
                    .job(&session.id)
                    .map(|job| format!("Background · {}", job.state.label()));
                self.line(
                    session.id,
                    Some(session.agent),
                    session.title,
                    session.cwd,
                    session.updated_ms,
                    chip,
                    cx,
                )
            }))
    }

    fn gathering(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let ink = ink(cx);
        let live = self.live_here(cx).cloned().collect::<Vec<_>>();
        let working = live
            .iter()
            .filter(|session| session.activity == Activity::Working)
            .collect::<Vec<_>>();
        let news = if convening(&live) {
            "A council is sitting".to_owned()
        } else if live.iter().any(sharing) {
            "The shared book is open".to_owned()
        } else if working.len() > 1 {
            format!("{} agents are at work", working.len())
        } else {
            return None;
        };
        let tones = Tones::of(ink, cx.theme().is_dark());
        let faces = working
            .iter()
            .take(6)
            .map(|session| {
                (
                    Persona::of(session.agent, session.model.as_deref()),
                    Mood::of(session.activity, session.doing.as_deref()),
                )
            })
            .collect::<Vec<_>>();
        let wide = faces.len() as f32 * 44.;
        Some(
            h_flex()
                .id("gathering")
                .h(px(56.))
                .px_4()
                .gap_3()
                .border_1()
                .border_color(ink.outline_strong)
                .rounded(px(10.))
                .bg(ink.background)
                .cursor_pointer()
                .hover(|style| style.bg(ink.raised))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            for (at, &(persona, mood)) in faces.iter().enumerate() {
                                let origin = bounds.origin + point(px(at as f32 * 44.), px(0.));
                                cast::draw(window, origin, 40., persona, mood, 0., tones);
                            }
                        },
                    )
                    .w(px(wide))
                    .h(px(40.))
                    .flex_shrink_0(),
                )
                .child(div().flex_1().min_w_0().truncate().child(news))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(ink.muted)
                        .child("Round table"),
                )
                .child(icon(IconName::ArrowRight, 14.).text_color(ink.muted))
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(workspace::ShowTable), cx);
                }),
        )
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

fn field(glow: Point<Pixels>, strength: f32, color: Hsla) -> impl IntoElement {
    let paint = move |wave: f32| {
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let width = f32::from(bounds.size.width);
                let (columns, rows) = ((width / SPACING) as usize, (FIELD / SPACING) as usize);
                let front = wave * (width + 2. * GLOW) - GLOW;
                let glow = glow - bounds.origin;
                let lowest = (f32::from(glow.y) + GLOW).max(0.) / SPACING;
                for column in 0..=columns {
                    for row in 0..rows.max(lowest as usize + 1) {
                        let (x, y) = (
                            (column as f32 + 0.5) * SPACING,
                            (row as f32 + 0.5) * SPACING,
                        );
                        let fall = (1. - y / FIELD).max(0.);
                        let near = |distance: f32| (1. - distance / GLOW).max(0.).powi(2);
                        let lit =
                            strength * near((x - f32::from(glow.x)).hypot(y - f32::from(glow.y)));
                        let passing = near((x + y * 0.5 - front).abs()) * (1. - wave);
                        let light = (0.1 + 0.5 * passing) * fall + 0.55 * lit;
                        if light < 0.002 {
                            continue;
                        }
                        let half = 1. + lit;
                        let spot = bounds.origin + point(px(x), px(y));
                        let mut block = |from: Point<Pixels>, size: Size<Pixels>, light: f32| {
                            window.paint_quad(fill(Bounds::new(from, size), color.opacity(light)));
                        };
                        block(
                            spot - point(px(half), px(half)),
                            size(px(half * 2.), px(half * 2.)),
                            light.min(0.8),
                        );
                        if lit > 0.02 {
                            let reach = px(SPACING - 8.);
                            block(
                                spot + point(px(4.), px(-0.5)),
                                size(reach, px(1.)),
                                lit * 0.3,
                            );
                            block(
                                spot + point(px(-0.5), px(4.)),
                                size(px(1.), reach),
                                lit * 0.3,
                            );
                        }
                    }
                }
            },
        )
        .size_full()
    };
    div()
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h(px(FIELD))
        .with_animation(
            "wave",
            Animation::new(WAVE).with_easing(settle),
            move |field, wave| field.child(paint(wave)),
        )
}

impl Focusable for Home {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Home {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let (idle, sessions) = self
            .live_here(cx)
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
        let now = now_ms();
        let mut plans = self.hub.read(cx).limits();
        plans.retain(|plan| {
            plan.windows
                .iter()
                .any(|window| window.resets_ms.is_none_or(|resets| resets > now))
        });
        let limits = limits(plans, cx);
        let suite = self.suite(cx);
        let look = self.hub.read(cx).look();
        let shows = |part: &str| !look.hide.iter().any(|hidden| hidden == part);
        let hub = self.hub.read(cx);
        let recent = shows("overview-recent") && Agent::ALL.iter().any(|agent| hub.on(agent.key()));
        let groups = shows("overview-groups") && hub.on("groups");
        let table = shows("overview-table") && hub.on("table");
        let compact = look.compact == Some(true);
        let strength = glide(
            "glow",
            if self.pointer.is_some() { 1. } else { 0. },
            true,
            window,
            cx,
        );
        let at = self.pointer.unwrap_or(self.last_pointer);
        let glow = point(
            glide("glow-x", at.x.into(), true, window, cx),
            glide("glow-y", at.y.into(), true, window, cx),
        );
        div()
            .id("home")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event, window, cx| {
                if this.focus.is_focused(window) {
                    press(&this.cards, event, window, cx);
                }
            }))
            .relative()
            .size_full()
            .overflow_y_scroll()
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.point_at(Some(event.position), cx);
            }))
            .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                if !inside {
                    this.point_at(None, cx);
                }
            }))
            .child(field(glow, strength.into(), ink.text))
            .child(
                v_flex()
                    .max_w(px(1_120.))
                    .mx_auto()
                    .px_8()
                    .map(|this| {
                        if compact {
                            this.py_5().gap_5()
                        } else {
                            this.py_10().gap_10()
                        }
                    })
                    .when(shows("overview-start"), |this| {
                        this.child(rise("start", 0, self.start(cx)))
                    })
                    .when(groups, |this| {
                        this.children(cards(&self.desk, cx).map(|cards| rise("groups", 1, cards)))
                    })
                    .when(!self.cards.is_empty(), |this| {
                        this.child(rise(
                            "waiting",
                            1,
                            v_flex()
                                .gap_3()
                                .child(heading("Waiting for you", cx))
                                .child(
                                    lattice(ink.outline_strong).flex().flex_col().children(
                                        self.cards.iter().map(|card| {
                                            div().bg(ink.background).child(card.clone())
                                        }),
                                    ),
                                ),
                        ))
                    })
                    .children(self.neighbours(cx).map(|row| rise("neighbours", 1, row)))
                    .when(table, |this| {
                        this.children(self.gathering(cx).map(|row| rise("gathering", 1, row)))
                    })
                    .when(nothing || !sessions.is_empty(), |this| {
                        this.child(rise(
                            "now",
                            2,
                            v_flex().gap_3().child(heading("Now", cx)).child(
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
                                        .children(
                                            sessions.iter().map(|session| self.live(session, cx)),
                                        )
                                        .children((0..blanks).map(|_| div().bg(ink.background)))
                                },
                            ),
                        ))
                    })
                    .child(rise(
                        "lists",
                        4,
                        h_flex()
                            .items_start()
                            .gap_12()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .when(recent, |this| this.child(self.recent(idle, cx))),
                            )
                            .child(
                                v_flex()
                                    .w(px(340.))
                                    .flex_shrink_0()
                                    .gap_8()
                                    .when(shows("overview-limits") && !limits.is_empty(), |this| {
                                        this.child(
                                            v_flex()
                                                .gap_4()
                                                .child(heading("Plan limits", cx))
                                                .children(limits),
                                        )
                                    })
                                    .children(suite.filter(|_| shows("overview-suite"))),
                            ),
                    )),
            )
    }
}
