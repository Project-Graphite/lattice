use super::cast::{self, Persona, Tones};
use super::controls::columns;
use super::desk::Desk;
use super::groups::cards;
use super::missing::{self, Missing};
use super::motion::{glide, lit, rise, settle};
use super::parts::{Pressed, dispatches, one_line, opens};
use super::requests::{LETTERS, RequestCard, press, sync};
use super::usage::limits;
use super::{
    Hub, Open, agent_icon, ago, context, empty, heading, icon, now_ms, parts, row, standing, tool,
    workspace,
};
use crate::agents::{Agent, Origin};
use crate::files;
use crate::live::{Activity, LiveSession};
use crate::seats::Mood;
use crate::theme::{DISPLAY_FONT, corner, ink};
use crate::ui::scroll::Scrolls;
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme, Icon, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::PathBuf;
use std::time::Duration;

const RECENT: usize = 12;
const IDLE: usize = 4;
const TILE: f32 = 150.;
const SPACING: f32 = 24.;
const FIELD: f32 = 300.;
const GLOW: f32 = 150.;
const WAVE: Duration = Duration::from_millis(1_100);

pub struct Home {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    cards: Vec<Entity<RequestCard>>,
    focus: FocusHandle,
    pointer: Option<Point<Pixels>>,
    last_pointer: Point<Pixels>,
    _observations: [Subscription; 3],
}

impl Home {
    pub fn new(desk: Entity<Desk>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = desk.read(cx).hub.clone();
        let connect = hub.read(cx).connect.clone();
        Self {
            _observations: [
                cx.observe(&connect, |_, _, cx| cx.notify()),
                cx.observe_in(&hub, window, |this, _, window, cx| this.call(window, cx)),
                cx.observe_in(&desk, window, |this, _, window, cx| this.call(window, cx)),
            ],
            hub,
            desk,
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
        let calls = |hub: &Hub, id: &str| hub.sight(space).calls(id, hub.cwd_of(id));
        sync(&mut self.cards, &self.hub, calls, Some(LETTERS), window, cx);
        cx.notify();
    }

    fn live_here<'a>(&self, cx: &'a App) -> impl Iterator<Item = &'a LiveSession> {
        let hub = self.hub.read(cx);
        let sight = self.desk.read(cx).sight(hub);
        let live = hub.live.sessions.iter();
        live.filter(move |session| sight.has(&session.id, session.cwd.as_deref()))
    }

    fn start(&self, room: f32, cx: &App) -> Div {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let folder = self.desk.read(cx).start_folder();
        let name = folder.map(|folder| files::name(folder));
        let tile = |id: &'static str, glyph: Icon, label: &'static str| {
            h_flex()
                .id(id)
                .pressable(label, ink)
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
        let mut tiles = hub
            .agents()
            .map(|agent| {
                let session = Open::NewSession {
                    agent,
                    cwd: folder.unwrap_or(&hub.paths.home).to_owned(),
                    account: None,
                };
                lit(
                    agent.key(),
                    tile(agent.key(), icon(agent.icon(), 18.), agent.name())
                        .on_click(opens(&self.hub, session)),
                )
            })
            .collect::<Vec<_>>();
        tiles.push(lit(
            "shell",
            tile("shell", icon(IconName::SquareTerminal, 18.), "Terminal")
                .on_click(opens(&self.hub, Open::Shell(folder.cloned()))),
        ));
        if hub.on("web") {
            tiles.push(lit(
                "web",
                tile("web", icon(IconName::Globe, 18.), "Web page")
                    .on_click(dispatches(workspace::NewWebTab)),
            ));
        }
        if hub.lacks_an_agent() && !hub.missing(cx).contains(&Missing::AnyAgent) {
            tiles.push(lit(
                "add",
                tile("add", icon(IconName::Plus, 18.), "Add an agent")
                    .on_click(dispatches(workspace::SetUpAgents)),
            ));
        }
        let rows = (tiles.len() as f32 * TILE / room.max(TILE)).ceil() as usize;
        let across = tiles.len().div_ceil(rows);
        let blanks = tiles.len().next_multiple_of(across) - tiles.len();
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
                            .pressable("Choose the folder to start in", ink)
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
                            .on_click(dispatches(workspace::SwitchFolder)),
                    ),
            )
            .child(
                lattice(ink.outline_strong)
                    .grid()
                    .grid_cols(across as u16)
                    .children(tiles)
                    .children((0..blanks).map(|_| div().bg(ink.background))),
            )
    }

    fn live(&self, at: usize, session: &LiveSession, cx: &App) -> AnyElement {
        let ink = ink(cx);
        let place = [
            session.cwd.as_deref().map(files::name),
            session.branch.clone(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let (done, all) = session.tasks;
        let (told, when) = standing::untold(session);
        let card = v_flex()
            .id(SharedString::from(session.id.clone()))
            .pressable(session.title.clone(), ink)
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
                    .child(standing::mark_of(session, cx))
                    .child(self.hub.read(cx).words_of(session, cx))
                    .when(self.hub.read(cx).job(&session.id).is_some(), |this| {
                        this.child(parts::chip("Background", cx))
                    })
                    .child(div().flex_1())
                    .child(div().flex_shrink_0().child(when))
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
                    .child(told.unwrap_or_default()),
            )
            .child(div().flex_1())
            .child(
                h_flex()
                    .gap_2()
                    .text_size(px(11.5))
                    .text_color(ink.muted)
                    .child(one_line(place))
                    .when(all > 0, |this| this.child(format!("{done} of {all} tasks")))
                    .children(
                        self.hub
                            .read(cx)
                            .fill(&session.id)
                            .map(|fill| context::mark(fill, "card-context", cx)),
                    ),
            )
            .on_click(opens(&self.hub, Open::Session(session.id.clone())));
        lit(("live", at), card).into_any_element()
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
        row(SharedString::from(id.clone()), false, cx)
            .pressable(title.clone(), ink)
            .mx(px(-12.))
            .w_auto()
            .h(px(34.))
            .rounded(corner(6.))
            .cursor_pointer()
            .text_size(px(13.))
            .child(agent_icon(agent, 13.).text_color(ink.muted))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(div().min_w_0().truncate().child(title))
                    .children(chip.map(|chip| parts::chip(chip, cx))),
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
            .on_click(opens(&self.hub, Open::Session(id)))
            .into_any_element()
    }

    fn recent(&self, idle: Vec<LiveSession>, most: usize, cx: &mut Context<Self>) -> Div {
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
            .take(most)
            .cloned()
            .collect::<Vec<_>>();
        let nothing = idle.is_empty() && past.is_empty();
        let running = idle.into_iter().take(IDLE).map(|session| {
            self.line(
                session.id,
                session.agent,
                session.title,
                session.cwd,
                session.since_ms,
                Some("Open".to_owned()),
                cx,
            )
        });
        let mut lines = running.collect::<Vec<_>>();
        for session in past {
            let chip = self
                .hub
                .read(cx)
                .job(&session.id)
                .map(|job| format!("Background · {}", job.state.label()));
            lines.push(self.line(
                session.id,
                Some(session.agent),
                session.title,
                session.cwd,
                session.updated_ms,
                chip,
                cx,
            ));
        }
        let hub = self.hub.read(cx);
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
                            .pressable(
                                if everything {
                                    "Show only this workspace"
                                } else {
                                    "Show every workspace"
                                },
                                ink,
                            )
                            .px_2()
                            .h(px(22.))
                            .rounded(corner(6.))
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
                        tool("home-sessions", IconName::ArrowRight, "Show every session")
                            .on_click(dispatches(workspace::ShowSessions)),
                    ),
            )
            .when(nothing, |this| {
                this.child(div().text_size(px(13.)).text_color(ink.muted).child(
                    if hub.index.reading.is_some() {
                        "Loading sessions…"
                    } else {
                        "Your recent sessions will appear here"
                    },
                ))
            })
            .child(columns("recent", 460., size(px(56.), px(0.)), lines))
    }

    fn gathering(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let ink = ink(cx);
        let working = self
            .live_here(cx)
            .filter(|session| session.shown() == Activity::Working)
            .collect::<Vec<_>>();
        let hub = self.hub.read(cx);
        let sitting = hub
            .gatherings(self.desk.read(cx).sight(hub))
            .filter(|gathering| !gathering.over)
            .map(|gathering| gathering.title.as_str())
            .collect::<Vec<_>>();
        let news = if !sitting.is_empty() {
            sitting.join(", ")
        } else if working.len() > 1 {
            format!("{} agents working", working.len())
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
                    Mood::of_session(session),
                )
            })
            .collect::<Vec<_>>();
        let wide = faces.len() as f32 * 44.;
        Some(
            h_flex()
                .id("gathering")
                .pressable("Round table", ink)
                .h(px(56.))
                .px_4()
                .gap_3()
                .border_1()
                .border_color(ink.outline_strong)
                .rounded(corner(10.))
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
                .child(one_line(news))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(ink.muted)
                        .child("Round table"),
                )
                .child(icon(IconName::ArrowRight, 14.).text_color(ink.muted))
                .on_click(dispatches(workspace::ShowTable)),
        )
    }
}

fn lattice(color: Hsla) -> Div {
    div()
        .border_1()
        .border_color(color)
        .bg(color)
        .gap(px(1.))
        .rounded(corner(10.))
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
        if std::env::var_os("RIG_STATES").is_some() {
            return standing::rig_gallery(cx).into_any_element();
        }
        let ink = ink(cx);
        let (idle, sessions) = self
            .live_here(cx)
            .filter(|session| !session.headless)
            .cloned()
            .partition::<Vec<_>, _>(|session| session.activity == Activity::Idle);
        let nothing = idle.is_empty() && sessions.is_empty();
        let is_tall = self.hub.read(cx).is_tall(window);
        let (beside, most) = if is_tall {
            (108., 2 * RECENT)
        } else {
            (410., RECENT)
        };
        let room = f32::from(window.viewport_size().width) - beside;
        let across = ((room / 290.) as usize)
            .clamp(1, 6)
            .min(sessions.len().max(1));
        let blanks = sessions.len().next_multiple_of(across) - sessions.len();
        let now = now_ms();
        let mut plans = self.hub.read(cx).limits();
        plans.retain(|plan| {
            plan.windows
                .iter()
                .any(|window| window.resets_ms.is_none_or(|resets| resets > now))
        });
        let limits = limits(plans, cx);
        let look = self.hub.read(cx).look();
        let shows = |part: &str| !look.hide.iter().any(|hidden| hidden == part);
        let hub = self.hub.read(cx);
        let has_limits = shows("overview-limits") && !limits.is_empty();
        let recent = shows("overview-recent") && Agent::ALL.iter().any(|agent| hub.on(agent.key()));
        let groups = shows("overview-groups") && hub.on("groups");
        let table = shows("overview-table") && hub.on("table");
        let missing = missing::list(&self.hub, cx);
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
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.point_at(Some(event.position), cx);
            }))
            .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                if !inside {
                    this.point_at(None, cx);
                }
            }))
            .scrolls()
            .child(field(glow, strength.into(), ink.text))
            .child(
                v_flex()
                    .px_8()
                    .map(|this| {
                        if compact {
                            this.py_5().gap_5()
                        } else {
                            this.py_10().gap_10()
                        }
                    })
                    .when(shows("overview-start"), |this| {
                        this.child(rise("start", 0, self.start(room, cx)))
                    })
                    .children(missing.map(|list| rise("missing", 1, list)))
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
                                        .rounded(corner(10.))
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
                                        .grid_cols(across as u16)
                                        .children(
                                            sessions
                                                .iter()
                                                .enumerate()
                                                .map(|(at, session)| self.live(at, session, cx)),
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
                            .flex_wrap()
                            .gap_12()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w(px(300.))
                                    .when(recent, |this| this.child(self.recent(idle, most, cx))),
                            )
                            .when(!is_tall || has_limits, |this| {
                                this.child(v_flex().w(px(340.)).max_w_full().gap_8().when(
                                    has_limits,
                                    |this| {
                                        this.child(
                                            v_flex()
                                                .gap_4()
                                                .child(heading("Plan limits", cx))
                                                .children(limits),
                                        )
                                    },
                                ))
                            }),
                    )),
            )
            .into_any_element()
    }
}
