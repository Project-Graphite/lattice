use super::cast::{self, Act, At, Pen, Persona, Pose, Tones, along, model_name};
use super::desk::Desk;
use super::parts::{HubExt, Pressed, after, one_line, tip};
use super::play::{BALL, Moved, Play, Spot, Stage};
use super::toss::{self, Body, Holds, Ledge, length};
use super::{Hub, Open, agent_icon, ago, heading, icon, now_ms, row, tokens};
use crate::agents::Agent;
use crate::files;
use crate::mods::Gathering;
use crate::seats::{self, Helper, Mood, Party, Scene, Seat};
use crate::settings::Shared;
use crate::theme::{DISPLAY_FONT, corner, ink};
use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

const SLOT: f32 = 176.;
const NARROWEST: f32 = 132.;
const MOST_BEHIND: usize = 7;
const FIGURE: f32 = 112.;
const BUBBLE: f32 = 50.;
const PLATE: f32 = 38.;
const DEPTH: f32 = 82.;
const RIM: f32 = 30.;
const SURFACE: f32 = BUBBLE + FIGURE;
const HEIGHT: f32 = SURFACE + 2. * DEPTH + RIM;
const ROW: f32 = SURFACE + PLATE;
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
}

struct Figure {
    key: u64,
    moved: Moved,
    at: (f32, f32),
    persona: Persona,
    mood: Mood,
    phase: f32,
    helpers: Vec<Persona>,
}

fn key_of(seat: &Seat) -> u64 {
    files::hashed(seat.id.as_ref().unwrap_or(&seat.title))
}

fn figure(seat: &Seat, at: (f32, f32), play: &Play, now: Instant) -> Figure {
    let look = files::hashed((&seat.id, &seat.title));
    let key = key_of(seat);
    Figure {
        key,
        moved: play.moved(key, seat.mood, now),
        at,
        persona: Persona::of(seat.agent, seat.model.as_deref()),
        mood: seat.mood,
        phase: (look % 977) as f32 / 100.,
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

fn put(pen: &mut Pen, figure: &Figure, shades: &Shades) {
    let time = if shades.time == 0. {
        0.
    } else {
        shades.time + figure.phase
    };
    let (x, top) = figure.at;
    for (order, &helper) in figure.helpers.iter().enumerate() {
        let side = if order % 2 == 0 { -1. } else { 1. };
        let height = FIGURE * 0.52;
        let left = x + side * (FIGURE * 0.5 + 4. + (order / 2) as f32 * 8.) - height / 2.;
        cast::draw(
            pen.window,
            pen.origin + point(px(left), px(top + FIGURE - height - 2.)),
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
            shades.tones,
        );
    }
    let moved = figure.moved;
    let glance = shades.gaze.map_or((0., 0.), |(at, drawn)| {
        let away = (
            at.0 - f32::from(pen.origin.x) - x,
            at.1 - f32::from(pen.origin.y) - top - FIGURE * 0.42,
        );
        let far = length(away).max(1.);
        let reach = 3.2 * drawn * (far / 40.).min(1.) * (2.2 - far / 200.).clamp(0., 1.);
        (away.0 / far * reach, away.1 / far * reach)
    });
    cast::perform(
        pen.window,
        pen.origin + point(px(x - FIGURE / 2.), px(top - moved.lift)),
        FIGURE,
        Act {
            pose: Pose {
                turn: moved.turn,
                squash: moved.squash,
                about: (50., 100.),
            },
            face: moved.face,
            glance,
            raised: moved.raised,
            ..Act::of(figure.persona, figure.mood, time)
        },
        shades.tones,
    );
    if let Some(passed) = moved.confetti {
        confetti(pen, (x, top + 24.), passed, shades.tones);
    }
}

fn confetti(pen: &mut Pen, (x, y): At, passed: f32, tones: Tones) {
    let colors = [tones.positive, tones.body, tones.shade, tones.warning];
    for piece in 0..18 {
        let luck = files::hashed(piece);
        let chance = |at: u32| (luck >> at & 0xFF) as f32 / 255.;
        let (across, up) = (chance(0) * 190. - 95., 150. + chance(8) * 130.);
        let at = (
            x + across * passed * (1. - passed * 0.2),
            y - up * passed + 190. * passed * passed,
        );
        let (sin, cos) = (chance(16) * 6. + passed * 7.).sin_cos();
        pen.line(
            &[
                (at.0 - cos * 2.6, at.1 - sin * 2.6),
                (at.0 + cos * 2.6, at.1 + sin * 2.6),
            ],
            3.,
            colors[piece % colors.len()].opacity((2. - passed * 1.1).clamp(0., 1.)),
        );
    }
}

fn paper_ball(pen: &mut Pen, turn: f32, tones: Tones) {
    let edge = [1., 0.82, 0.97, 0.86, 1., 0.8, 0.94, 0.88, 0.98, 0.84];
    let around = |at: usize, reach: f32| {
        let (sin, cos) = (turn + at as f32 * std::f32::consts::TAU / edge.len() as f32).sin_cos();
        (cos * reach * BALL, sin * reach * BALL)
    };
    let mut rim = (0..edge.len())
        .map(|at| around(at, edge[at]))
        .collect::<Vec<_>>();
    pen.polygon(&rim, tones.paper);
    rim.push(rim[0]);
    pen.line(&rim, 1.2, tones.shade);
    for (from, over, to) in [(0, 1, 3), (4, 6, 7), (8, 5, 2)] {
        let crease = [around(from, 0.75), around(over, 0.2), around(to, 0.6)];
        pen.line(&crease, 1., tones.shade);
    }
}

struct Shades {
    gaze: Option<(At, f32)>,
    back: Hsla,
    top: Hsla,
    side: Hsla,
    line: Hsla,
    tones: Tones,
    time: f32,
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

fn top_of_table(x: f32, half: f32) -> Ledge {
    Ledge {
        from: x - half * 0.8,
        to: x + half * 0.8,
        y: SURFACE + DEPTH + 20.,
    }
}

struct Paper {
    from: (f32, f32),
    to: (f32, f32),
    moves: bool,
    back: bool,
}

fn table(pen: &mut Pen, x: f32, half: f32, shades: &Shades, papers: &[Paper]) {
    let (y, tones, time) = (SURFACE, shades.tones, shades.time);
    pen.oval(
        (x, y + DEPTH + RIM + 6.),
        (half * 0.86, 16.),
        0.,
        shades.side.opacity(0.35),
    );
    for lift in [14., 0.] {
        pen.oval((x, y + DEPTH + lift), (half, DEPTH), 0., shades.side);
    }
    pen.oval((x, y + DEPTH), (half - 1.5, DEPTH - 1.5), 0., shades.top);
    pen.arc(
        (x, y + DEPTH),
        (half - 14., DEPTH - 12.),
        0.,
        (0., std::f32::consts::TAU),
        1.,
        shades.side.opacity(0.6),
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

fn scenery(
    width: f32,
    height: f32,
    stage: Rc<RefCell<Stage>>,
    spots: Vec<Spot>,
    ledges: Vec<Ledge>,
    paint: impl FnOnce(&mut Pen) + 'static,
) -> impl IntoElement {
    canvas(
        move |bounds, _, _| {
            let mut stage = stage.borrow_mut();
            let (left, top) = stage.on_stage(bounds.origin);
            stage.bottom = stage.bottom.max(top + height);
            stage.spots.extend(spots.into_iter().map(|spot| Spot {
                at: (left + spot.at.0, top + spot.at.1),
                ..spot
            }));
            stage.ledges.extend(ledges.into_iter().map(|ledge| Ledge {
                from: left + ledge.from,
                to: left + ledge.to,
                y: top + ledge.y,
            }));
        },
        move |bounds, _, window, _| {
            paint(&mut Pen {
                window,
                origin: bounds.origin,
                scale: 1.,
                pose: Pose::default(),
            });
        },
    )
    .absolute()
    .left_0()
    .top_0()
    .w(px(width))
    .h(px(height))
}

fn spots(figures: &[Figure]) -> Vec<Spot> {
    figures
        .iter()
        .map(|figure| Spot {
            key: figure.key,
            at: (figure.at.0, figure.at.1 + FIGURE * 0.55),
            mood: figure.mood,
        })
        .collect()
}

pub struct TableTab {
    hub: Entity<Hub>,
    play: Play,
    desk: Entity<Desk>,
    shown: bool,
    time: Duration,
    width: f32,
    helpers: Vec<Helper>,
    is_lively: bool,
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
                cx.observe_window_visibility(window, |this, _, window, cx| this.pace(window, cx)),
            ],
            hub,
            desk,
            play: Play::default(),
            shown: false,
            time: Duration::ZERO,
            width: 0.,
            helpers: Vec::new(),
            is_lively: true,
            looking: None,
            ticking: None,
        }
    }

    pub fn show(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.shown != shown {
            self.shown = shown;
            self.play.forget();
            if shown {
                self.hub.update(cx, |hub, cx| hub.look_at_tables(cx));
            }
            self.look(cx);
            self.pace(window, cx);
        }
    }

    fn pace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ticking = (self.shown && window.is_visible()).then(|| {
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
                    if this.is_lively {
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
        self.looking = Some(after(found, cx, |this, helpers, cx| {
            this.looking = None;
            if this.helpers != helpers {
                this.helpers = helpers;
                cx.notify();
            }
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
            &hub.gatherings(sight).cloned().collect::<Vec<Gathering>>(),
            now_ms(),
        )
    }

    fn shades(&self, cx: &App) -> Shades {
        let ink = ink(cx);
        let dark = cx.theme().is_dark();
        Shades {
            gaze: self.play.gaze.map(|(at, drawn)| {
                let origin = self.play.stage.borrow().origin;
                let at = (at.0 + f32::from(origin.x), at.1 + f32::from(origin.y));
                (at, drawn)
            }),
            back: if dark { ink.raised } else { ink.surface },
            top: if dark { ink.overlay } else { ink.surface },
            side: ink.outline_strong,
            line: ink.faint.opacity(0.5),
            tones: Tones::of(ink, dark),
            time: if cx.reduce_motion() {
                0.
            } else {
                self.time.as_secs_f32()
            },
        }
    }

    fn open(&self, id: String, cx: &mut Context<Self>) {
        self.hub.open(Open::Session(id), cx);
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
            .rounded(corner(9.))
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
        let who = key_of(seat);
        let spot = div()
            .id(key)
            .named(title.clone())
            .absolute()
            .left(px(x - width / 2.))
            .top(px(top - BUBBLE))
            .w(px(width))
            .h(px(SURFACE))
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
            .on_hover(cx.listener(move |this, is_over: &bool, _, cx| {
                if *is_over && !cx.reduce_motion() {
                    this.play.greet(who, cx.background_executor().now());
                    cx.notify();
                }
            }))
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
                            .rounded(corner(5.))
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
                        this.child(div().text_color(ink.text).child("· leads"))
                    }),
            );
        [spot.into_any_element(), label.into_any_element()]
    }

    fn gathering(
        &self,
        key: usize,
        seats: Vec<(&Seat, bool)>,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let places = Places::around(seats.len(), width);
        let shades = self.shades(cx);
        let now = cx.background_executor().now();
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
            figures.push(figure(seat, (x, top), &self.play, now));
            children.extend(self.person(
                format!("table-{key}-{at}").into(),
                seat,
                (x, top),
                places.slot,
                Some(leads),
                cx,
            ));
            if at > 0
                && let Some((head_x, head_drop)) = head
            {
                papers.push(Paper {
                    from: (head_x, SURFACE + head_drop + 54.),
                    to: (x, SURFACE + drop + 54.),
                    moves: seat.mood.busy() || seat.mood == Mood::LeaningBack,
                    back: seat.mood == Mood::LeaningBack,
                });
            }
        }
        let per_row = ((width / SLOT) as usize).max(1);
        let rows = places.front.div_ceil(per_row);
        for (order, &(seat, _)) in seats[places.behind.len()..].iter().enumerate() {
            let row = order / per_row;
            let in_row = per_row.min(places.front - row * per_row);
            let x = width / 2. + ((order % per_row) as f32 - (in_row - 1) as f32 / 2.) * SLOT;
            let top = HEIGHT + row as f32 * ROW + BUBBLE;
            if !floats(seat) {
                chairs.push((x, top, false));
            }
            figures.push(figure(seat, (x, top), &self.play, now));
            children.extend(self.person(
                format!("table-{key}-front-{order}").into(),
                seat,
                (x, top),
                SLOT,
                None,
                cx,
            ));
        }
        let height = HEIGHT + rows as f32 * ROW;
        let (stage, spots) = (self.play.stage.clone(), spots(&figures));
        let ledges = vec![top_of_table(width / 2., places.half)];
        div()
            .relative()
            .w(px(width))
            .h(px(height))
            .child(scenery(width, height, stage, spots, ledges, move |pen| {
                for &(x, top, leads) in &chairs {
                    chair(pen, x, top, leads, &shades);
                }
                let (behind, front) = figures.split_at(figures.len() - places.front);
                for figure in behind {
                    put(pen, figure, &shades);
                }
                table(pen, width / 2., places.half, &shades, &papers);
                for figure in front {
                    put(pen, figure, &shades);
                }
            }))
            .children(children)
    }

    fn corner(
        &self,
        kind: &'static str,
        seats: &[Seat],
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let per_row = ((width / SLOT) as usize).max(1).min(seats.len().max(1));
        let cell = (width / ((width / SLOT).floor().max(1.))).min(SLOT + 24.);
        let count = seats.len();
        let rows = count.div_ceil(per_row);
        let height = rows as f32 * ROW;
        let shades = self.shades(cx);
        let now = cx.background_executor().now();
        let mut figures = Vec::new();
        let mut children = Vec::new();
        for (order, seat) in seats.iter().enumerate() {
            let x = (order % per_row) as f32 * cell + cell / 2.;
            let top = (order / per_row) as f32 * ROW + BUBBLE;
            figures.push(figure(seat, (x, top), &self.play, now));
            children.extend(self.person(
                format!("{kind}-{order}").into(),
                seat,
                (x, top),
                cell,
                None,
                cx,
            ));
        }
        let has_armchairs = kind == "lounge";
        let ledges = (0..rows).map(|row| {
            let floor = row as f32 * ROW + SURFACE;
            if has_armchairs {
                Ledge {
                    from: 0.,
                    to: width,
                    y: floor + 10.,
                }
            } else {
                let in_row = per_row.min(count - row * per_row) as f32;
                Ledge {
                    from: 8.,
                    to: in_row * cell - 8.,
                    y: floor - 1.,
                }
            }
        });
        let (stage, spots) = (self.play.stage.clone(), spots(&figures));
        let ledges = ledges.collect();
        div()
            .relative()
            .w(px(width))
            .h(px(height))
            .child(scenery(width, height, stage, spots, ledges, move |pen| {
                for figure in &figures {
                    let (x, top) = figure.at;
                    if has_armchairs {
                        pen.block((x - 54., top + 30.), (108., FIGURE - 22.), 34., shades.side);
                        pen.block(
                            (x - 52.5, top + 31.5),
                            (105., FIGURE - 23.),
                            33.,
                            shades.back,
                        );
                    }
                    put(pen, figure, &shades);
                    if has_armchairs {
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
                if !has_armchairs {
                    for row in 0..rows {
                        let floor = row as f32 * ROW + SURFACE;
                        let in_row = per_row.min(count - row * per_row) as f32;
                        pen.block(
                            (8., floor - 1.),
                            (in_row * cell - 16., 9.),
                            4.5,
                            shades.side,
                        );
                        for post in 0..in_row as usize {
                            let x = post as f32 * cell + cell / 2.;
                            pen.block((x - 2., floor + 8.), (4., 4.), 1., shades.side);
                        }
                    }
                }
            }))
            .children(children)
    }

    fn looks_at(&mut self, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        if self.play.point(at) {
            cx.notify();
        }
    }

    fn ball(&self, ball: Body, cx: &mut Context<Self>) -> Stateful<Div> {
        let tones = self.shades(cx).tones;
        let is_still = self.play.is_still();
        div()
            .id("paper-ball")
            .absolute()
            .block_mouse_except_scroll()
            .left(px(ball.at.0 - BALL - 4.))
            .top(px(ball.at.1 - BALL - 4.))
            .size(px(2. * BALL + 8.))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    let now = cx.background_executor().now();
                    this.play.grab(event.position, now);
                    cx.notify();
                }),
            )
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let mut pen = Pen {
                            window,
                            origin: bounds.center(),
                            scale: 1.,
                            pose: Pose::default(),
                        };
                        if is_still {
                            let shadow = tones.shade.opacity(0.35);
                            pen.oval((0., BALL), (BALL, 2.4), 0., shadow);
                        }
                        paper_ball(&mut pen, ball.turn, tones);
                    },
                )
                .size_full(),
            )
    }

    fn plays(&mut self, scene: &Scene, window: &Window, cx: &App) {
        if cx.reduce_motion() {
            self.play.stop();
        } else {
            let now = cx.background_executor().now();
            let moods = scene.awake().map(|seat| (key_of(seat), seat.mood));
            self.play.see(moods.collect::<BTreeMap<_, _>>(), now);
            if self.play.goes_on(now) {
                window.request_animation_frame();
            }
        }
        self.play.stage.borrow_mut().clear();
    }

    fn vacant(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let shades = self.shades(cx);
        let half = (width / 2.).min(300.);
        let middle = width / 2.;
        v_flex()
            .items_center()
            .gap_2()
            .child(div().relative().w(px(width)).h(px(HEIGHT)).child(scenery(
                width,
                HEIGHT,
                self.play.stage.clone(),
                Vec::new(),
                vec![top_of_table(middle, half)],
                move |pen| {
                    for (side, head) in [(-1., false), (0., true), (1., false)] {
                        let x = middle + side * half * 0.56;
                        chair(pen, x, BUBBLE + side * side * 16., head, &shades);
                    }
                    table(pen, middle, half, &shades, &[]);
                    pen.oval((middle, SURFACE + DEPTH + 10.), (58., 17.), 0., shades.side);
                    cast::draw(
                        pen.window,
                        pen.origin + point(px(middle - 45.), px(SURFACE + DEPTH - 72.)),
                        90.,
                        Persona::Haiku,
                        Mood::Dozing,
                        shades.time,
                        shades.tones,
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

    fn earlier(&self, over: &[Party], cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        v_flex()
            .gap_1()
            .child(div().pb_1().child(heading("Earlier", cx)))
            .children(over.iter().enumerate().map(|(at, party)| {
                let first = party.head.as_ref().or(party.guests.first());
                let title = match &party.head {
                    Some(head) => head.title.clone(),
                    None => party.title.clone(),
                };
                row(("earlier", at), false, cx)
                    .named(title.clone())
                    .h(px(34.))
                    .rounded(corner(6.))
                    .text_size(px(13.))
                    .child(agent_icon(first.and_then(|seat| seat.agent), 13.).text_color(ink.muted))
                    .child(one_line(title))
                    .child(icon(IconName::ArrowRight, 12.).text_color(ink.faint))
                    .child(
                        h_flex()
                            .gap_1()
                            .children(party.guests.iter().take(6).enumerate().map(
                                |(guest, seat)| {
                                    div()
                                        .id(("guest", at * 8 + guest))
                                        .named(seat.title.clone())
                                        .size(px(24.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(corner(6.))
                                        .bg(ink.raised)
                                        .hover(|style| style.bg(ink.outline_strong))
                                        .child(agent_icon(seat.agent, 13.))
                                        .tooltip(tip(seat.title.clone()))
                                        .when_some(seat.id.clone(), |this, id| {
                                            this.cursor_pointer().on_click(cx.listener(
                                                move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.open(id.clone(), cx);
                                                },
                                            ))
                                        })
                                },
                            )),
                    )
                    .child(
                        div()
                            .w(px(84.))
                            .truncate()
                            .text_size(px(12.))
                            .text_color(ink.muted)
                            .children(
                                first
                                    .and_then(|seat| seat.folder.as_deref())
                                    .map(files::name),
                            ),
                    )
                    .child(
                        div()
                            .w(px(34.))
                            .text_right()
                            .text_size(px(12.))
                            .text_color(ink.muted)
                            .children(
                                first
                                    .filter(|seat| seat.since_ms > 0)
                                    .map(|seat| ago(seat.since_ms)),
                            ),
                    )
                    .when_some(first.and_then(|seat| seat.id.clone()), |this, id| {
                        this.cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| this.open(id.clone(), cx)))
                    })
            }))
    }
}

impl Scene {
    fn awake(&self) -> impl Iterator<Item = &Seat> {
        self.parties
            .iter()
            .flat_map(|party| party.head.iter().chain(&party.guests))
            .chain(&self.lounge)
    }

    fn lively(&self) -> bool {
        self.awake()
            .any(|seat| seat.mood.busy() || !seat.helpers.is_empty())
    }

    fn summary(&self) -> String {
        let calling = self
            .awake()
            .filter(|seat| seat.mood == Mood::Calling)
            .count();
        let working = self.awake().filter(|seat| seat.mood.busy()).count() - calling;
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

impl Holds for TableTab {
    fn pull(&mut self, to: Point<Pixels>, cx: &mut Context<Self>) {
        self.play.pull(to, cx.background_executor().now());
        cx.notify();
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        self.play.let_go(cx.background_executor().now());
        cx.notify();
    }
}

impl Render for TableTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let scene = self.scene(cx);
        self.is_lively = scene.lively();
        self.plays(&scene, window, cx);
        let width = if self.width > 0. {
            self.width
        } else {
            (f32::from(window.viewport_size().width) - 410.).clamp(320., 1_060.)
        };
        let measured = self.width;
        let view = cx.entity().downgrade();
        let stage = self.play.stage.clone();
        let section = |title: String, content: Div, cx: &App| {
            v_flex().gap_3().child(heading(title, cx)).child(content)
        };
        let mut content = v_flex().relative().w_full().gap_8().child(
            canvas(
                move |bounds, _, cx| {
                    let width = f32::from(bounds.size.width);
                    let mut stage = stage.borrow_mut();
                    (stage.origin, stage.width) = (bounds.origin, width);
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
        for (at, party) in scene.parties.iter().enumerate() {
            let seats = party
                .head
                .iter()
                .map(|seat| (seat, true))
                .chain(party.guests.iter().map(|seat| (seat, false)))
                .collect::<Vec<_>>();
            let table = self.gathering(at, seats, width, cx);
            content = content.child(section(party.title.clone(), table, cx));
        }
        if scene.parties.is_empty() && scene.lounge.is_empty() {
            content = content.child(self.vacant(width, cx));
        }
        for (kind, title, seats) in [
            ("lounge", "In the lounge", &scene.lounge),
            ("bar", "At the bar", &scene.bar),
        ] {
            if !seats.is_empty() {
                let corner = self.corner(kind, seats, width, cx);
                content = content.child(section(title.to_owned(), corner, cx));
            }
        }
        if !scene.over.is_empty() {
            content = content.child(self.earlier(&scene.over, cx));
        }
        let problems = self.hub.read(cx).gathered.iter().filter_map(|one| {
            let problem = one.found.as_ref().err()?;
            Some(format!("{}: {problem}", one.table.title))
        });
        content = content.children(problems.map(|problem| {
            div()
                .text_size(px(12.))
                .text_color(ink.danger)
                .child(problem)
        }));
        content = content
            .children(self.play.ball().map(|ball| self.ball(ball, cx)))
            .when(self.play.held.is_some(), |this| {
                this.child(toss::listening(cx))
            });
        div()
            .id("round-table")
            .size_full()
            .overflow_y_scroll()
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.looks_at(Some(event.position), cx);
            }))
            .on_hover(cx.listener(|this, is_over: &bool, _, cx| {
                if !is_over {
                    this.looks_at(None, cx);
                }
            }))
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
    use crate::ui::session::tests::Told;
    use gpui_kit::{TestAppContext, WindowVisibility};
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn the_table_goes_on_behind_another_window_and_rests_when_it_is_minimized(
        cx: &mut TestAppContext,
    ) {
        let mut told = Told::new("table-behind", cx);
        let hub = told.hub.clone();
        let table = told.cx.update(|window, cx| {
            let desk = cx.new(|_| Desk::new(hub));
            cx.new(|cx| TableTab::new(desk, window, cx))
        });
        told.show(&table);
        told.cx.update(|window, cx| {
            window.activate_window();
            table.update(cx, |table, cx| table.show(true, window, cx));
        });
        told.cx.deactivate_window();
        let moves = |told: &mut Told| {
            let before = table.read_with(told.cx, |table, _| table.time);
            for _ in 0..3 {
                told.cx.executor().advance_clock(QUIET_FRAME);
                told.cx.run_until_parked();
            }
            table.read_with(told.cx, |table, _| table.time) > before
        };
        assert!(moves(&mut told));
        told.cx.simulate_visibility_change(WindowVisibility::Hidden);
        assert!(!moves(&mut told));
        told.cx
            .simulate_visibility_change(WindowVisibility::Visible);
        assert!(moves(&mut told));
        drop(table);
        told.end();
    }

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
