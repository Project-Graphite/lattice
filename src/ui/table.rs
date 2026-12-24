use super::cast::{self, Pen, Persona, Tones, along, model_name};
use super::desk::Desk;
use super::{Hub, Open, agent_icon, ago, heading, icon, now_ms, row, tokens};
use crate::agents::Agent;
use crate::council::{self, History, Mood, Past, Scan, Scene, Seat};
use crate::files;
use crate::settings::Shared;
use crate::theme::{DISPLAY_FONT, ink};
use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::time::Duration;

const SLOT: f32 = 176.;
const NARROWEST: f32 = 132.;
const MOST_BEHIND: usize = 7;
const FIGURE: f32 = 112.;
const BUBBLE: f32 = 50.;
const PLATE: f32 = 38.;
const DEPTH: f32 = 82.;
const RIM: f32 = 30.;
const BUSY_FRAME: Duration = Duration::from_millis(90);
const QUIET_FRAME: Duration = Duration::from_millis(400);
const LOOK_EVERY: Duration = Duration::from_secs(3);

#[derive(Debug, PartialEq)]
struct Places {
    behind: Vec<(f32, f32)>,
    front: usize,
    slot: f32,
    half: f32,
}

impl Places {
    fn around(count: usize, width: f32) -> Self {
        let behind = count.min(((width / NARROWEST) as usize).clamp(2, MOST_BEHIND));
        let slot = (width / behind.max(2) as f32).min(SLOT);
        let half = (behind.max(2) as f32 * slot / 2. + 20.).min(width / 2.);
        let mut steps = (0..behind)
            .map(|at| {
                let step = at.div_ceil(2) as f32;
                if at % 2 == 1 { step } else { -step }
            })
            .collect::<Vec<_>>();
        let middle = steps.iter().sum::<f32>() / behind.max(1) as f32;
        for step in &mut steps {
            *step -= middle;
        }
        Self {
            behind: steps
                .into_iter()
                .map(|step| {
                    let x = step * slot;
                    let drop = DEPTH * (1. - (1. - (x / (half + 14.)).powi(2)).max(0.).sqrt());
                    (width / 2. + x, drop)
                })
                .collect(),
            front: count - behind,
            slot,
            half,
        }
    }

    fn surface(&self) -> f32 {
        BUBBLE + FIGURE
    }

    fn height(&self) -> f32 {
        self.surface() + 2. * DEPTH + RIM
    }
}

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

fn floats(seat: &Seat) -> bool {
    seat.agent == Some(Agent::Antigravity)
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
    line: Hsla,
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
            line: ink.faint.opacity(0.5),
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

#[derive(Clone, Copy)]
struct Paper {
    from: (f32, f32),
    to: (f32, f32),
    moves: bool,
    back: bool,
}

fn table(
    pen: &mut Pen,
    (x, y): (f32, f32),
    half: f32,
    shades: &Shades,
    papers: &[Paper],
    time: f32,
    tones: Tones,
) {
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
    for (order, paper) in papers.iter().enumerate() {
        let over = ((paper.from.0 + paper.to.0) / 2., y + DEPTH + 14.);
        for step in 1..22 {
            pen.dot(
                along(paper.from, over, paper.to, step as f32 / 22.),
                1.3,
                shades.line,
            );
        }
        let share = if paper.moves && time > 0. {
            (time * 0.32 + order as f32 * 0.31).rem_euclid(1.)
        } else {
            0.62
        };
        let share = if paper.back { 1. - share } else { share };
        let (px, py) = along(paper.from, over, paper.to, share);
        let lift = (share * std::f32::consts::PI).sin() * 9.;
        let tilt = (share * 7. + order as f32).sin() * 2.5;
        let sheet = [
            (px - 9., py - lift - 6. - tilt),
            (px + 9., py - lift - 6. + tilt),
            (px + 9., py - lift + 6. + tilt),
            (px - 9., py - lift + 6. - tilt),
        ];
        pen.polygon(&sheet, tones.paper);
        pen.line(
            &[sheet[0], sheet[1], sheet[2], sheet[3], sheet[0]],
            1.,
            tones.shade,
        );
        for line in [-2.5, 0.5, 3.5] {
            pen.line(
                &[
                    (px - 6., py - lift + line - tilt * 0.6),
                    (px + 4., py - lift + line + tilt * 0.4),
                ],
                1.,
                tones.shade,
            );
        }
    }
}

fn book(pen: &mut Pen, (x, y): (f32, f32), time: f32, shades: &Shades, tones: Tones) {
    let spine = y + 20.;
    pen.polygon(
        &[
            (x - 66., spine - 6.),
            (x, spine + 6.),
            (x + 66., spine - 6.),
            (x + 70., spine + 34.),
            (x, spine + 46.),
            (x - 70., spine + 34.),
        ],
        tones.shade,
    );
    for side in [-1., 1.] {
        pen.shape(
            (x, spine + 3.),
            &[
                [
                    (x + side * 18., spine - 14.),
                    (x + side * 42., spine - 12.),
                    (x + side * 62., spine - 6.),
                ],
                [
                    (x + side * 63., spine + 8.),
                    (x + side * 65., spine + 20.),
                    (x + side * 66., spine + 31.),
                ],
                [
                    (x + side * 44., spine + 25.),
                    (x + side * 20., spine + 26.),
                    (x, spine + 40.),
                ],
            ],
            tones.paper,
        );
        for line in 0..4 {
            let down = spine + 4. + line as f32 * 7.;
            pen.bend(
                (x + side * 10., down + 3.),
                (x + side * 30., down - 6.),
                (x + side * 52., down - 2.),
                1.4,
                tones.shade,
            );
        }
    }
    pen.line(&[(x, spine + 3.), (x, spine + 40.)], 1.6, shades.side);
    if time > 0. {
        let turn = (time * 0.45).rem_euclid(1.);
        let reach = (turn * std::f32::consts::PI).cos() * 60.;
        let lift = (turn * std::f32::consts::PI).sin() * 30.;
        pen.shape(
            (x, spine + 3.),
            &[
                [
                    (x + reach * 0.3, spine - 10. - lift),
                    (x + reach * 0.7, spine - 9. - lift),
                    (x + reach, spine - 5. - lift),
                ],
                [
                    (x + reach, spine + 8. - lift),
                    (x + reach, spine + 20. - lift),
                    (x + reach, spine + 30. - lift),
                ],
                [
                    (x + reach * 0.6, spine + 25. - lift),
                    (x + reach * 0.3, spine + 27. - lift * 0.5),
                    (x, spine + 40.),
                ],
            ],
            tones.paper.opacity(0.92),
        );
    }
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
    scan: Scan,
    history: History,
    past: Vec<Past>,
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
            scan: Scan::default(),
            history: History::default(),
            past: Vec::new(),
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
        let home = hub.paths.home.clone();
        let records = hub.index.sessions.clone();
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
        let mut history = std::mem::take(&mut self.history);
        let found = cx.background_spawn(async move {
            let past = history.past(&records, now_ms());
            (council::scan(&home, &leads), past, history)
        });
        self.looking = Some(cx.spawn(async move |this, cx| {
            let (scan, past, history) = found.await;
            this.update(cx, |this, cx| {
                this.history = history;
                this.looking = None;
                if this.scan != scan || this.past != past {
                    this.scan = scan;
                    this.past = past;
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
        let mut scan = self.scan.clone();
        scan.jobs.retain(|job| {
            let caller = job.caller.as_ref().map_or("", |(_, id)| id);
            sight.has(caller, hub.cwd_of(caller).or(job.folder.as_deref()))
        });
        council::scene(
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
            &scan,
            now_ms(),
        )
    }

    fn past_here(&self, cx: &App) -> Vec<Past> {
        let hub = self.hub.read(cx);
        let sight = self.desk.read(cx).sight(hub).of(Shared::Table);
        let here = |past: &&Past| sight.has(&past.caller.id, past.caller.cwd.as_deref());
        self.past.iter().filter(here).cloned().collect()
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
        place: Option<bool>,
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
            .when_some(id, |this, id| {
                this.cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.open(id.clone(), cx)))
            });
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
                    .when(place.is_some(), |this| {
                        this.px_2()
                            .rounded(px(5.))
                            .border_1()
                            .border_color(ink.outline_strong)
                            .bg(ink.surface)
                    })
                    .children(seat.agent.map(|agent| agent_icon(Some(agent), 11.)))
                    .child(div().min_w_0().truncate().child(name))
                    .when(!seat.helpers.is_empty(), |this| {
                        this.child(format!("+{}", seat.helpers.len()))
                    })
                    .when(place == Some(true), |this| {
                        this.child(div().text_color(ink.text).child("· called it"))
                    }),
            );
        [spot.into_any_element(), label.into_any_element()]
    }

    fn gathering(
        &self,
        key: usize,
        seats: Vec<(&Seat, bool)>,
        shared: bool,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let places = Places::around(seats.len(), width);
        let tones = Tones::of(ink(cx), cx.theme().is_dark());
        let shades = Shades::of(cx);
        let time = self.clock(cx);
        let surface = places.surface();
        let mut figures = Vec::new();
        let mut chairs = Vec::new();
        let mut papers = Vec::new();
        let mut children = Vec::new();
        let head = places.behind.first().copied();
        for (at, (&(x, drop), &(seat, leads))) in places.behind.iter().zip(&seats).enumerate() {
            let top = BUBBLE + drop;
            if !floats(seat) {
                chairs.push((x, top, leads));
            }
            figures.push(figure(seat, (x, top)));
            children.extend(self.person(
                format!("table-{key}-{at}").into(),
                seat,
                (x, top),
                places.slot,
                Some(leads),
                cx,
            ));
            if !shared
                && at > 0
                && let Some((head_x, head_drop)) = head
            {
                papers.push(Paper {
                    from: (head_x, surface + head_drop + 54.),
                    to: (x, surface + drop + 54.),
                    moves: seat.mood.busy() || seat.mood == Mood::LeaningBack,
                    back: seat.mood == Mood::LeaningBack,
                });
            }
        }
        let below = places.height();
        let per_row = ((width / SLOT) as usize).max(1);
        let rows = places.front.div_ceil(per_row);
        for (order, &(seat, _)) in seats[places.behind.len()..].iter().enumerate() {
            let row = order / per_row;
            let in_row = per_row.min(places.front - row * per_row);
            let x = width / 2. + ((order % per_row) as f32 - (in_row - 1) as f32 / 2.) * SLOT;
            let top = below + row as f32 * (BUBBLE + FIGURE + PLATE) + BUBBLE;
            if !floats(seat) {
                chairs.push((x, top, false));
            }
            figures.push(figure(seat, (x, top)));
            children.extend(self.person(
                format!("table-{key}-front-{order}").into(),
                seat,
                (x, top),
                SLOT,
                None,
                cx,
            ));
        }
        let height = below + rows as f32 * (BUBBLE + FIGURE + PLATE);
        let (middle, half) = (width / 2., places.half);
        div()
            .relative()
            .w(px(width))
            .h(px(height))
            .child(scenery(width, height, move |window, origin| {
                let pen = &mut Pen {
                    window,
                    origin,
                    scale: 1.,
                };
                for &(x, top, leads) in &chairs {
                    chair(pen, x, top, leads, &shades);
                }
                let (behind, front) = figures.split_at(figures.len() - places.front);
                for figure in behind {
                    put(window, origin, figure, time, tones);
                }
                let pen = &mut Pen {
                    window,
                    origin,
                    scale: 1.,
                };
                table(pen, (middle, surface), half, &shades, &papers, time, tones);
                if shared {
                    book(pen, (middle, surface + DEPTH - 30.), time, &shades, tones);
                }
                for figure in front {
                    put(window, origin, figure, time, tones);
                }
            }))
            .children(children)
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
                None,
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
                    table(pen, (middle, surface), half, &shades, &[], 0., tones);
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

    fn history(&self, past: &[Past], cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        v_flex()
            .gap_1()
            .child(div().pb_1().child(heading("Past councils", cx)))
            .children(past.iter().enumerate().map(|(at, past)| {
                let caller = past.caller.id.clone();
                row(("past", at), false, cx)
                    .h(px(34.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(px(13.))
                    .child(agent_icon(Some(past.caller.agent), 13.).text_color(ink.muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(past.caller.title.clone()),
                    )
                    .child(icon(IconName::ArrowRight, 12.).text_color(ink.faint))
                    .child(
                        h_flex()
                            .gap_1()
                            .children(past.guests.iter().take(6).enumerate().map(
                                |(guest, record)| {
                                    let (id, title) = (record.id.clone(), record.title.clone());
                                    div()
                                        .id(("guest", at * 8 + guest))
                                        .size(px(24.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(6.))
                                        .bg(ink.raised)
                                        .hover(|style| style.bg(ink.outline_strong))
                                        .child(agent_icon(Some(record.agent), 13.))
                                        .tooltip(move |window, cx| {
                                            Tooltip::new(title.clone()).build(window, cx)
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.open(id.clone(), cx);
                                        }))
                                },
                            )),
                    )
                    .child(
                        div()
                            .w(px(84.))
                            .truncate()
                            .text_size(px(12.))
                            .text_color(ink.muted)
                            .children(past.caller.cwd.as_deref().map(files::name)),
                    )
                    .child(
                        div()
                            .w(px(34.))
                            .text_right()
                            .text_size(px(12.))
                            .text_color(ink.muted)
                            .child(ago(past.caller.updated_ms)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.open(caller.clone(), cx)))
            }))
    }
}

impl Scene {
    fn lively(&self) -> bool {
        self.councils
            .iter()
            .flat_map(|council| council.head.iter().chain(&council.guests))
            .chain(&self.book)
            .chain(&self.lounge)
            .any(|seat| seat.mood.busy() || !seat.helpers.is_empty())
    }

    fn summary(&self) -> String {
        let seats = || {
            self.councils
                .iter()
                .flat_map(|council| council.head.iter().chain(&council.guests))
                .chain(self.book.iter().filter(|seat| seat.id.is_some()))
                .chain(&self.lounge)
        };
        let calling = seats().filter(|seat| seat.mood == Mood::Calling).count();
        let working = seats().filter(|seat| seat.mood.busy()).count() - calling;
        let parts = [
            match self.councils.len() {
                0 => None,
                1 => Some("A council is sitting".to_owned()),
                count => Some(format!("{count} councils are sitting")),
            },
            (!self.book.is_empty()).then(|| "The shared book is open".to_owned()),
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
        let section = |title: String, content: Div, cx: &App| {
            v_flex().gap_3().child(heading(title, cx)).child(content)
        };
        let empty = scene.councils.is_empty() && scene.book.is_empty() && scene.lounge.is_empty();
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
        for (at, council) in scene.councils.iter().enumerate() {
            let seats = council
                .head
                .iter()
                .map(|seat| (seat, true))
                .chain(council.guests.iter().map(|seat| (seat, false)))
                .collect::<Vec<_>>();
            let folder = council
                .head
                .iter()
                .chain(&council.guests)
                .find_map(|seat| seat.folder.as_deref())
                .map(files::name);
            let title = match (&council.head, folder) {
                (None, _) => "Council called by hand".to_owned(),
                (Some(_), Some(folder)) => format!("Council in {folder}"),
                (Some(_), None) => "Council".to_owned(),
            };
            let table = self.gathering(at, seats, false, width, cx);
            content = content.child(section(title, table, cx));
        }
        if !scene.book.is_empty() {
            let seats = scene.book.iter().map(|seat| (seat, false)).collect();
            let table = self.gathering(usize::MAX, seats, true, width, cx);
            content = content.child(section("One book, three families".to_owned(), table, cx));
        }
        if empty {
            content = content.child(self.vacant(width, cx));
        }
        if !scene.lounge.is_empty() {
            let corner = self.corner("lounge", &scene.lounge, Furniture::Armchair, width, cx);
            content = content.child(section("In the lounge".to_owned(), corner, cx));
        }
        if !scene.bar.is_empty() {
            let corner = self.corner("bar", &scene.bar, Furniture::Stool, width, cx);
            content = content.child(section("At the bar".to_owned(), corner, cx));
        }
        let past = self.past_here(cx);
        if !past.is_empty() {
            content = content.child(self.history(&past, cx));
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn the_head_sits_highest_and_everyone_fits_at_any_width() {
        for width in [340., 520., 760., 1_056.] {
            for count in 1..=14 {
                let places = Places::around(count, width);
                assert_eq!(places.behind.len() + places.front, count);
                let head = places.behind[0].1;
                for (at, &(x, drop)) in places.behind.iter().enumerate() {
                    assert!(head <= drop + 0.01 || places.behind.len().is_multiple_of(2));
                    assert!(x - places.slot / 2. >= -0.01 && x + places.slot / 2. <= width + 0.01);
                    for &(other, _) in &places.behind[..at] {
                        assert!((x - other).abs() >= places.slot - 0.01);
                    }
                }
            }
        }
        let three = Places::around(3, 1_056.);
        assert_eq!(three.behind[0].0, 528.);
        assert!(three.behind[1].0 > 528. && three.behind[2].0 < 528.);
    }
}
