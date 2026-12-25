use super::cast::{self, Pen, Persona, Tones, model_name};
use super::desk::Desk;
use super::{Hub, Open, agent_icon, ago, heading, now_ms, tokens};
use crate::agents::Agent;
use crate::seats::{self, Helper, Mood, Scene, Seat};
use crate::settings::Shared;
use crate::theme::{DISPLAY_FONT, ink};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::time::Duration;

const SLOT: f32 = 176.;
const FIGURE: f32 = 112.;
const BUBBLE: f32 = 50.;
const PLATE: f32 = 38.;
const DEPTH: f32 = 82.;
const RIM: f32 = 30.;
const BUSY_FRAME: Duration = Duration::from_millis(90);
const QUIET_FRAME: Duration = Duration::from_millis(400);
const LOOK_EVERY: Duration = Duration::from_secs(3);

#[derive(Clone, Copy)]
enum Furniture {
    Armchair,
    Stool,
}

struct Figure {
    at: (f32, f32),
    persona: Persona,
    mood: Mood,
    phase: f32,
    helpers: Vec<Persona>,
}

fn phase(seat: &Seat) -> f32 {
    let mut hasher = DefaultHasher::new();
    (&seat.id, &seat.title).hash(&mut hasher);
    (hasher.finish() % 977) as f32 / 100.
}

fn figure(seat: &Seat, at: (f32, f32)) -> Figure {
    Figure {
        at,
        persona: Persona::of(seat.agent, seat.model.as_deref()),
        mood: seat.mood,
        phase: phase(seat),
        helpers: seat
            .helpers
            .iter()
            .take(3)
            .map(|helper| Persona::of(Some(helper.agent), helper.model.as_deref()))
            .collect(),
    }
}

fn put(window: &mut Window, origin: Point<Pixels>, figure: &Figure, time: f32, tones: Tones) {
    let time = if time == 0. { 0. } else { time + figure.phase };
    let (x, top) = figure.at;
    for (order, &helper) in figure.helpers.iter().enumerate() {
        let side = if order % 2 == 0 { -1. } else { 1. };
        let height = FIGURE * 0.52;
        let left = x + side * (FIGURE * 0.5 + 4. + (order / 2) as f32 * 8.) - height / 2.;
        cast::draw(
            window,
            origin + point(px(left), px(top + FIGURE - height - 2.)),
            height,
            helper,
            if figure.mood.busy() {
                Mood::Typing
            } else {
                Mood::Dozing
            },
            if time == 0. {
                0.
            } else {
                time + order as f32 * 1.7
            },
            tones,
        );
    }
    cast::draw(
        window,
        origin + point(px(x - FIGURE / 2.), px(top)),
        FIGURE,
        figure.persona,
        figure.mood,
        time,
        tones,
    );
}

#[derive(Clone)]
struct Shades {
    back: Hsla,
    edge: Hsla,
    top: Hsla,
    side: Hsla,
}

impl Shades {
    fn of(cx: &App) -> Self {
        let ink = ink(cx);
        let dark = cx.theme().is_dark();
        Self {
            back: if dark { ink.raised } else { ink.surface },
            edge: ink.outline_strong,
            top: if dark { ink.overlay } else { ink.surface },
            side: ink.outline_strong,
        }
    }
}

fn chair(pen: &mut Pen, x: f32, top: f32, head: bool, shades: &Shades) {
    let (wide, high) = if head {
        (96., FIGURE + 2.)
    } else {
        (84., FIGURE - 30.)
    };
    let from = top + FIGURE - high;
    let round = if head { wide / 2. } else { wide / 3. };
    pen.block((x - wide / 2., from), (wide, high + 8.), round, shades.side);
    pen.block(
        (x - wide / 2. + 2.5, from + 2.5),
        (wide - 5., high + 8.),
        round - 2.,
        shades.back,
    );
    if head {
        pen.dot((x, from - 1.), 4.5, shades.side);
    }
}

fn table(pen: &mut Pen, (x, y): (f32, f32), half: f32, shades: &Shades) {
    pen.oval(
        (x, y + DEPTH + RIM + 6.),
        (half * 0.86, 16.),
        0.,
        shades.side.opacity(0.35),
    );
    for (lift, color) in [(14., shades.side), (0., shades.edge)] {
        pen.oval((x, y + DEPTH + lift), (half, DEPTH), 0., color);
    }
    pen.oval((x, y + DEPTH), (half - 1.5, DEPTH - 1.5), 0., shades.top);
    pen.arc(
        (x, y + DEPTH),
        (half - 14., DEPTH - 12.),
        0.,
        (0., std::f32::consts::TAU),
        1.,
        shades.edge.opacity(0.6),
    );
}

fn scenery(
    width: f32,
    height: f32,
    paint: impl FnOnce(&mut Window, Point<Pixels>) + 'static,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| paint(window, bounds.origin),
    )
    .absolute()
    .left_0()
    .top_0()
    .w(px(width))
    .h(px(height))
}

pub struct TableTab {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    shown: bool,
    time: Duration,
    width: f32,
    helpers: Vec<Helper>,
    looking: Option<Task<()>>,
    ticking: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl TableTab {
    pub fn new(desk: Entity<Desk>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = desk.read(cx).hub.clone();
        Self {
            _subscriptions: [
                cx.observe(&hub, |_, _, cx| cx.notify()),
                cx.observe_window_activation(window, |this, window, cx| this.pace(window, cx)),
            ],
            hub,
            desk,
            shown: false,
            time: Duration::ZERO,
            width: 0.,
            helpers: Vec::new(),
            looking: None,
            ticking: None,
        }
    }

    pub fn show(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.shown != shown {
            self.shown = shown;
            self.look(cx);
            self.pace(window, cx);
        }
    }

    fn pace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ticking = (self.shown && window.is_window_active()).then(|| {
            self.look(cx);
            cx.spawn(async move |this, cx| {
                let mut looked = Duration::ZERO;
                let mut waited = Duration::ZERO;
                while let Ok(wait) = this.update(cx, |this, cx| {
                    looked += waited;
                    if looked >= LOOK_EVERY {
                        looked = Duration::ZERO;
                        this.look(cx);
                    }
                    if cx.reduce_motion() {
                        return LOOK_EVERY;
                    }
                    this.time += waited;
                    cx.notify();
                    if this.scene(cx).lively() {
                        BUSY_FRAME
                    } else {
                        QUIET_FRAME
                    }
                }) {
                    cx.background_executor().timer(wait).await;
                    waited = wait;
                }
            })
        });
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        if !self.shown || self.looking.is_some() {
            return;
        }
        let hub = self.hub.read(cx);
        let leads = hub
            .live
            .sessions
            .iter()
            .filter(|session| {
                session.agent == Some(Agent::Claude) && Mood::of(session.activity, None).busy()
            })
            .filter_map(|session| {
                Some((
                    session.id.clone(),
                    hub.session(&session.id)?.transcript.clone(),
                ))
            })
            .collect::<Vec<(String, PathBuf)>>();
        let found = cx.background_spawn(async move { seats::helpers(&leads) });
        self.looking = Some(cx.spawn(async move |this, cx| {
            let helpers = found.await;
            this.update(cx, |this, cx| {
                this.looking = None;
                if this.helpers != helpers {
                    this.helpers = helpers;
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    fn scene(&self, cx: &App) -> Scene {
        let hub = self.hub.read(cx);
        let sight = self.desk.read(cx).sight(hub).of(Shared::Table);
        let live = hub.live.sessions.iter();
        seats::scene(
            &live
                .filter(|session| sight.has(&session.id, session.cwd.as_deref()))
                .cloned()
                .collect::<Vec<_>>(),
            &hub.index.sessions,
            |record| {
                record.archived
                    || hub.state.archived.contains(&record.id)
                    || !sight.has(&record.id, record.cwd.as_deref())
            },
            &self.helpers,
            now_ms(),
        )
    }

    fn clock(&self, cx: &App) -> f32 {
        if cx.reduce_motion() {
            0.
        } else {
            self.time.as_secs_f32()
        }
    }

    fn open(&self, id: String, cx: &mut Context<Self>) {
        self.hub
            .update(cx, |hub, cx| hub.open(Open::Session(id), cx));
    }

    fn bubble(&self, seat: &Seat, width: f32, cx: &App) -> Div {
        let ink = ink(cx);
        let calling = seat.mood == Mood::Calling;
        let second = match seat.mood {
            Mood::Calling => Some("Needs you. Click to answer".to_owned()),
            Mood::Staring => Some("Stalled. Click to look".to_owned()),
            Mood::Sipping | Mood::Dozing if seat.doing.is_none() && seat.since_ms > 0 => {
                Some(match ago(seat.since_ms).as_str() {
                    "now" => "Just left the desk".to_owned(),
                    ago => format!("Left the desk {ago} ago"),
                })
            }
            _ => seat.doing.clone(),
        };
        v_flex()
            .w(px(width - 12.))
            .h(px(BUBBLE - 8.))
            .justify_center()
            .px_2()
            .rounded(px(9.))
            .border_1()
            .border_color(if calling {
                ink.warning
            } else {
                ink.outline_strong
            })
            .bg(ink.surface)
            .text_size(px(11.))
            .line_height(px(15.))
            .child(
                div()
                    .truncate()
                    .font_medium()
                    .text_size(px(11.5))
                    .child(seat.title.clone()),
            )
            .children(second.map(|text| {
                div()
                    .truncate()
                    .text_color(if calling { ink.warning } else { ink.muted })
                    .child(text)
            }))
    }

    fn person(
        &self,
        key: SharedString,
        seat: &Seat,
        (x, top): (f32, f32),
        width: f32,
        cx: &mut Context<Self>,
    ) -> [AnyElement; 2] {
        let ink = ink(cx);
        let name = seat
            .model
            .as_deref()
            .map(model_name)
            .filter(|name| !name.is_empty())
            .or_else(|| seat.agent.map(|agent| agent.name().to_owned()))
            .unwrap_or_else(|| "Agent".to_owned());
        let facts = [
            Some(match seat.agent {
                Some(agent) => format!("{} · {name}", agent.name()),
                None => name.clone(),
            }),
            seat.account
                .as_ref()
                .map(|account| format!("Account: {account}")),
            seat.folder
                .as_deref()
                .map(|folder| self.hub.read(cx).short(folder)),
            (seat.since_ms > 0).then(|| match ago(seat.since_ms).as_str() {
                "now" => "Just now".to_owned(),
                ago => format!("For {ago}"),
            }),
            seat.context_tokens
                .filter(|context| *context > 0)
                .map(|context| format!("{} of context", tokens(context))),
        ]
        .into_iter()
        .flatten()
        .chain(
            seat.helpers
                .iter()
                .map(|helper| format!("Helper: {}", helper.task)),
        )
        .collect::<Vec<_>>();
        let title = seat.title.clone();
        let id = seat.id.clone();
        let spot = div()
            .id(key)
            .absolute()
            .left(px(x - width / 2.))
            .top(px(top - BUBBLE))
            .w(px(width))
            .h(px(BUBBLE + FIGURE))
            .flex()
            .justify_center()
            .items_start()
            .child(self.bubble(seat, width, cx))
            .tooltip(move |window, cx| {
                let (title, facts) = (title.clone(), facts.clone());
                Tooltip::element(move |_, cx| {
                    v_flex()
                        .max_w(px(360.))
                        .child(div().font_medium().child(title.clone()))
                        .children(facts.iter().map(|fact| {
                            div()
                                .text_color(crate::theme::ink(cx).muted)
                                .child(fact.clone())
                        }))
                })
                .build(window, cx)
            })
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.open(id.clone(), cx)));
        let label = h_flex()
            .absolute()
            .left(px(x - width / 2.))
            .top(px(top + FIGURE + 10.))
            .w(px(width))
            .justify_center()
            .child(
                h_flex()
                    .max_w(px(width - 8.))
                    .h(px(20.))
                    .gap_1()
                    .text_size(px(11.5))
                    .text_color(ink.muted)
                    .children(seat.agent.map(|agent| agent_icon(Some(agent), 11.)))
                    .child(div().min_w_0().truncate().child(name))
                    .when(!seat.helpers.is_empty(), |this| {
                        this.child(format!("+{}", seat.helpers.len()))
                    }),
            );
        [spot.into_any_element(), label.into_any_element()]
    }

    fn corner(
        &self,
        kind: &'static str,
        seats: &[Seat],
        furniture: Furniture,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let per_row = ((width / SLOT) as usize).max(1).min(seats.len().max(1));
        let cell = (width / ((width / SLOT).floor().max(1.))).min(SLOT + 24.);
        let row_height = BUBBLE + FIGURE + PLATE;
        let height = seats.len().div_ceil(per_row) as f32 * row_height;
        let tones = Tones::of(ink(cx), cx.theme().is_dark());
        let shades = Shades::of(cx);
        let time = self.clock(cx);
        let mut figures = Vec::new();
        let mut children = Vec::new();
        for (order, seat) in seats.iter().enumerate() {
            let x = (order % per_row) as f32 * cell + cell / 2.;
            let top = (order / per_row) as f32 * row_height + BUBBLE;
            figures.push(figure(seat, (x, top)));
            children.extend(self.person(
                format!("{kind}-{order}").into(),
                seat,
                (x, top),
                cell,
                cx,
            ));
        }
        let rows = seats.len().div_ceil(per_row);
        let count = seats.len();
        div()
            .relative()
            .w(px(width))
            .h(px(height))
            .child(scenery(width, height, move |window, origin| {
                let floor = |row: usize| row as f32 * row_height + BUBBLE + FIGURE;
                for figure in &figures {
                    let (x, top) = figure.at;
                    let pen = &mut Pen {
                        window,
                        origin,
                        scale: 1.,
                    };
                    if matches!(furniture, Furniture::Armchair) {
                        pen.block((x - 54., top + 30.), (108., FIGURE - 22.), 34., shades.edge);
                        pen.block(
                            (x - 52.5, top + 31.5),
                            (105., FIGURE - 23.),
                            33.,
                            shades.back,
                        );
                    }
                    put(window, origin, figure, time, tones);
                    let pen = &mut Pen {
                        window,
                        origin,
                        scale: 1.,
                    };
                    if matches!(furniture, Furniture::Armchair) {
                        let seat = top + FIGURE - 6.;
                        for side in [-1., 1.] {
                            pen.block(
                                (x + side * 52. - 11., seat - 16.),
                                (22., 30.),
                                11.,
                                shades.side,
                            );
                        }
                        pen.block((x - 58., seat + 2.), (116., 14.), 7., shades.side);
                    }
                }
                if matches!(furniture, Furniture::Stool) {
                    let pen = &mut Pen {
                        window,
                        origin,
                        scale: 1.,
                    };
                    for row in 0..rows {
                        let in_row = per_row.min(count - row * per_row) as f32;
                        pen.block(
                            (8., floor(row) - 1.),
                            (in_row * cell - 16., 9.),
                            4.5,
                            shades.side,
                        );
                        for post in 0..in_row as usize {
                            let x = post as f32 * cell + cell / 2.;
                            pen.block((x - 2., floor(row) + 8.), (4., 4.), 1., shades.edge);
                        }
                    }
                }
            }))
            .children(children)
    }

    fn vacant(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let tones = Tones::of(ink, cx.theme().is_dark());
        let shades = Shades::of(cx);
        let time = self.clock(cx);
        let surface = BUBBLE + FIGURE;
        let height = surface + 2. * DEPTH + RIM;
        let half = (width / 2.).min(300.);
        let middle = width / 2.;
        v_flex()
            .items_center()
            .gap_2()
            .child(div().relative().w(px(width)).h(px(height)).child(scenery(
                width,
                height,
                move |window, origin| {
                    let pen = &mut Pen {
                        window,
                        origin,
                        scale: 1.,
                    };
                    for (side, head) in [(-1., false), (0., true), (1., false)] {
                        let x = middle + side * half * 0.56;
                        chair(pen, x, BUBBLE + side * side * 16., head, &shades);
                    }
                    table(pen, (middle, surface), half, &shades);
                    pen.oval((middle, surface + DEPTH + 10.), (58., 17.), 0., shades.side);
                    cast::draw(
                        window,
                        origin + point(px(middle - 45.), px(surface + DEPTH - 72.)),
                        90.,
                        Persona::Haiku,
                        Mood::Dozing,
                        time,
                        tones,
                    );
                },
            )))
            .child(
                div()
                    .font_family(DISPLAY_FONT)
                    .font_semibold()
                    .text_size(px(17.))
                    .child("The table is empty"),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(ink.muted)
                    .child("Start a session and someone will pull up a chair."),
            )
    }
}

impl Scene {
    fn lively(&self) -> bool {
        self.lounge
            .iter()
            .any(|seat| seat.mood.busy() || !seat.helpers.is_empty())
    }

    fn summary(&self) -> String {
        let seats = self.lounge.iter();
        let calling = seats
            .clone()
            .filter(|seat| seat.mood == Mood::Calling)
            .count();
        let working = seats.filter(|seat| seat.mood.busy()).count() - calling;
        let parts = [
            (working > 0).then(|| format!("{working} at work")),
            match calling {
                0 => None,
                1 => Some("1 needs you".to_owned()),
                count => Some(format!("{count} need you")),
            },
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        if parts.is_empty() {
            "All quiet".to_owned()
        } else {
            parts.join(" · ")
        }
    }
}

impl Render for TableTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let scene = self.scene(cx);
        let width = if self.width > 0. {
            self.width
        } else {
            (f32::from(window.viewport_size().width) - 410.).clamp(320., 1_060.)
        };
        let measured = self.width;
        let view = cx.entity().downgrade();
        let section = |title: &'static str, content: Div, cx: &App| {
            v_flex().gap_3().child(heading(title, cx)).child(content)
        };
        let mut content = v_flex().w_full().gap_8().child(
            canvas(
                move |bounds, _, cx| {
                    let width = f32::from(bounds.size.width);
                    if width != measured {
                        let view = view.clone();
                        cx.defer(move |cx| {
                            view.update(cx, |this, cx| {
                                this.width = width;
                                cx.notify();
                            })
                            .ok();
                        });
                    }
                },
                |_, _, _, _| {},
            )
            .w_full()
            .h(px(1.))
            .mb(px(-33.)),
        );
        if scene.lounge.is_empty() {
            content = content.child(self.vacant(width, cx));
        } else {
            let corner = self.corner("lounge", &scene.lounge, Furniture::Armchair, width, cx);
            content = content.child(section("In the lounge", corner, cx));
        }
        if !scene.bar.is_empty() {
            let corner = self.corner("bar", &scene.bar, Furniture::Stool, width, cx);
            content = content.child(section("At the bar", corner, cx));
        }
        div()
            .id("round-table")
            .size_full()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .max_w(px(1_120.))
                    .mx_auto()
                    .p_8()
                    .gap_8()
                    .child(
                        v_flex()
                            .child(
                                div()
                                    .font_family(DISPLAY_FONT)
                                    .font_semibold()
                                    .text_size(px(22.))
                                    .child("Round table"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(ink.muted)
                                    .child(scene.summary()),
                            ),
                    )
                    .child(content),
            )
    }
}
