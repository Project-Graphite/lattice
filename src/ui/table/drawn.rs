use super::super::cast::{self, Act, At, Face, Pen, Persona, Tones};
use super::super::parts::{Pressed, tip};
use super::super::play::{BALL, FIGURE, Figure, Opens, Picked, Play};
use super::super::toss::{self, Flight, Holds, length};
use crate::files;
use crate::seats::Mood;
use crate::settings::TableToy;
use crate::theme::{corner, ink};
use gpui_kit::component::{ActiveTheme, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::rc::Rc;
use std::time::Instant;

pub const BUBBLE: f32 = 50.;
pub const SURFACE: f32 = BUBBLE + FIGURE;
const CHOICE: f32 = 36.;

pub type Paint = Rc<dyn Fn(&mut Pen, &Play, Instant)>;

#[derive(Clone, Copy)]
pub enum Stirs {
    Never,
    Slowly,
    With(u64),
    WhenCarried,
    WhenKnocked,
}

pub struct Painting {
    pub stirs: Stirs,
    pub play: Entity<Play>,
    pub paint: Paint,
}

impl Render for Painting {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (stirs, play, paint) = (self.stirs, self.play.clone(), self.paint.clone());
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let now = cx.background_executor().now();
                let mut mask = window.content_mask();
                if matches!(stirs, Stirs::With(_)) {
                    let (left, right) = (mask.bounds.left(), mask.bounds.right());
                    let left = left.max(bounds.left());
                    mask.bounds.size.width = right.min(bounds.right()) - left;
                    mask.bounds.origin.x = left;
                }
                window.with_content_mask(Some(mask), |window| {
                    paint(&mut Pen::new(window, bounds.origin, 1.), play.read(cx), now);
                });
            },
        )
        .size_full()
    }
}

pub fn tones(cx: &App) -> Tones {
    Tones::of(ink(cx), cx.theme().is_dark())
}

pub fn put(pen: &mut Pen, key: u64, (x, top): At, play: &Play, now: Instant, tones: Tones) {
    let Some(figure) = play.figures.get(&key) else {
        return;
    };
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
            if play.time == 0. {
                0.
            } else {
                play.time + figure.phase + order as f32 * 1.7
            },
            tones,
        );
    }
    if !play.is_away(key) {
        person(pen, key, (x, top), figure, play, now, tones);
    }
    for (rider, flight) in play.riders(key) {
        if let Some(act) = play.aloft(rider, flight) {
            let at = (
                flight.body.at.0 - FIGURE / 2.,
                flight.body.at.1 - FIGURE * 0.55,
            );
            let origin = play.stage.borrow().origin + point(px(at.0), px(at.1));
            let mut mask = pen.window.content_mask();
            let card = pen.origin.y + px(top - BUBBLE / 2.);
            mask.bounds.size.height = card - mask.bounds.top();
            pen.window.with_content_mask(Some(mask), |window| {
                cast::perform(window, origin, FIGURE, act, tones);
            });
        }
    }
}

fn person(
    pen: &mut Pen,
    key: u64,
    (x, top): At,
    figure: &Figure,
    play: &Play,
    now: Instant,
    tones: Tones,
) {
    let Some((act, moved)) = play.act(key, figure, now) else {
        return;
    };
    let below = top + FIGURE;
    let (x, top) = (x + moved.by.0, top + moved.by.1);
    let gaze = play.gaze.map_or((0., 0.), |(at, drawn)| {
        let at = point(px(at.0), px(at.1)) + play.stage.borrow().origin - pen.origin;
        let away = (f32::from(at.x) - x, f32::from(at.y) - top - FIGURE * 0.42);
        let far = length(away).max(1.);
        let reach = 3.2 * drawn * (far / 40.).min(1.) * (2.2 - far / 200.).clamp(0., 1.);
        (away.0 / far * reach, away.1 / far * reach)
    });
    let act = Act {
        glance: if moved.glance == (0., 0.) {
            gaze
        } else {
            moved.glance
        },
        ..act
    };
    if let Some(floor) = moved.floor {
        on_the_floor(pen, (x, below + floor), act.persona, tones);
    }
    let origin = pen.origin + point(px(x - FIGURE / 2.), px(top));
    cast::perform(pen.window, origin, FIGURE, act, tones);
    if let Some(passed) = moved.confetti {
        confetti(pen, (x, top + 24.), passed, tones);
    }
    if let Some(passed) = moved.hearts {
        pen.hearts((x, top + 14.), passed, tones.danger);
    }
}

fn on_the_floor(pen: &mut Pen, (x, y): At, persona: Persona, tones: Tones) {
    if !persona.floats() {
        pen.block((x - 32., y - 1.), (64., 4.), 2., tones.shade.opacity(0.4));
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

pub fn paper_ball(pen: &mut Pen, turn: f32, tones: Tones) {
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

pub fn plaything(pen: &mut Pen, toy: TableToy, turn: f32, side: f32, tones: Tones) {
    let (sin, cos) = turn.sin_cos();
    let at = |x: f32, y: f32| (x * cos - y * sin, x * sin + y * cos);
    match toy {
        TableToy::PaperBall => paper_ball(pen, turn, tones),
        TableToy::PaperPlane => {
            let at = |x: f32, y: f32| at(x, y * side);
            let far = [at(16., 0.), at(-12., -9.), at(-7., -1.)];
            let near = [at(16., 0.), at(-13., -2.), at(-6., 2.)];
            let keel = [at(16., 0.), at(-6., 1.), at(-8., 7.)];
            for (part, color) in [(far, tones.metal), (keel, tones.shade), (near, tones.paper)] {
                pen.polygon(&part, color);
            }
            for part in [far, near, keel] {
                pen.line(&[part[0], part[1], part[2], part[0]], 0.8, tones.shade);
            }
        }
        TableToy::RubberBall => {
            pen.dot((0., 0.), 10., tones.danger);
            pen.bend(at(-9., -3.), at(0., 4.), at(9., -3.), 2.6, tones.paper);
            pen.dot(at(0., -5.5), 1.8, tones.paper);
            pen.dot((-3.5, -4.5), 2., tones.paper.opacity(0.45));
        }
        TableToy::Balloon => {
            pen.bend(at(0., 17.), at(-4., 22.), at(3., 27.), 1., tones.muted);
            pen.polygon(&[at(0., 14.), at(-3., 19.), at(3., 19.)], tones.danger);
            pen.oval(at(0., -1.), (14., 16.5), turn, tones.danger);
            pen.arc(
                at(0., -1.),
                (9.5, 11.5),
                turn,
                (3.4, 4.3),
                2.4,
                tones.paper.opacity(0.6),
            );
        }
    }
}

impl Holds for Play {
    fn pull(&mut self, to: Point<Pixels>, cx: &mut Context<Self>) {
        self.pull(to, cx.background_executor().now());
        if !self.runs() {
            cx.notify();
        }
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        self.let_go(cx.background_executor().now());
        cx.notify();
    }
}

impl Play {
    fn toy_box(&self, this: &Entity<Self>, tones: Tones, window: &Window) -> Option<Stateful<Div>> {
        let ball = self.ball()?;
        let (toy, side, is_still) = (self.toy(), self.side, self.is_still());
        let reach = ball.radius + 5.;
        Some(
            div()
                .id("toy")
                .named("Toy")
                .absolute()
                .block_mouse_except_scroll()
                .left(px(ball.at.0 - reach))
                .top(px(ball.at.1 - reach))
                .size(px(2. * reach))
                .cursor_pointer()
                .map(|toy| {
                    let grabs = |this: &mut Self,
                                 event: &MouseDownEvent,
                                 window: &mut Window,
                                 cx: &mut Context<Self>| {
                        let now = cx.background_executor().now();
                        this.grab(event.position, now);
                        this.run(window, cx);
                        cx.notify();
                    };
                    toss::grabbed(toy, window.listener_for(this, grabs))
                })
                .on_click(window.listener_for(this, |this, _: &ClickEvent, _, cx| {
                    if this.is_still() {
                        this.choosing = !this.choosing;
                        cx.notify();
                    }
                }))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let mut pen = Pen::new(window, bounds.center(), 1.);
                            if is_still {
                                let shadow = tones.shade.opacity(0.4);
                                let (left, wide) = (-0.8 * ball.radius, 1.6 * ball.radius);
                                pen.block((left, ball.radius - 0.5), (wide, 2.), 1., shadow);
                            }
                            plaything(&mut pen, toy, ball.turn, side, tones);
                        },
                    )
                    .size_full(),
                ),
        )
    }

    fn choices(&self, this: &Entity<Self>, tones: Tones, window: &Window, cx: &App) -> Option<Div> {
        let ball = self.ball().filter(|_| self.choosing && self.is_still())?;
        let ink = ink(cx);
        let wide = TableToy::CHOICES.len() as f32 * (CHOICE + 4.) + 6.;
        let most = (self.stage.borrow().width - wide).max(0.);
        Some(
            h_flex()
                .absolute()
                .block_mouse_except_scroll()
                .left(px((ball.at.0 - wide / 2.).clamp(0., most)))
                .top(px(ball.at.1 - ball.radius - CHOICE - 18.))
                .p(px(4.))
                .gap(px(4.))
                .rounded(corner(10.))
                .border_1()
                .border_color(ink.outline_strong)
                .bg(ink.surface)
                .shadow_md()
                .on_mouse_down_out(window.listener_for(
                    this,
                    move |this, event: &MouseDownEvent, _, cx| {
                        let at = this.stage.borrow().on_stage(event.position);
                        if length((at.0 - ball.at.0, at.1 - ball.at.1)) > ball.radius + 8. {
                            this.choosing = false;
                            cx.notify();
                        }
                    },
                ))
                .children(TableToy::CHOICES.map(|(name, toy)| {
                    div()
                        .id(name)
                        .pressable(name, ink)
                        .size(px(CHOICE))
                        .rounded(corner(7.))
                        .border_1()
                        .border_color(transparent_black())
                        .cursor_pointer()
                        .when(toy == self.toy(), |this| this.bg(ink.overlay))
                        .hover(|style| style.bg(ink.overlay))
                        .tooltip(tip(name))
                        .on_click(
                            window.listener_for(this, move |this, _: &ClickEvent, _, cx| {
                                this.choosing = false;
                                cx.emit(Picked(toy));
                                cx.notify();
                            }),
                        )
                        .child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, _, window, _| {
                                    let mut pen = Pen::new(window, bounds.center(), 0.85);
                                    let turn = if toy == TableToy::PaperPlane {
                                        -0.3
                                    } else {
                                        0.
                                    };
                                    plaything(&mut pen, toy, turn, 1., tones);
                                },
                            )
                            .size_full(),
                        )
                })),
        )
    }

    fn aloft(&self, key: u64, flight: &Flight) -> Option<Act> {
        let figure = self.figures.get(&key)?;
        let kicks = flight.kicks() && !self.rides(key);
        Some(Act {
            pose: flight.pose(),
            was: Mood::Staring,
            eased: 0.,
            face: self.face_aloft(key, flight),
            raised: if kicks { 1. } else { 0. },
            trail: flight.trail(),
            gait: Some(if kicks { flight.age * 15. } else { 0. }),
            ..Act::of(figure.persona, figure.mood, 0.)
        })
    }

    fn above(
        &self,
        this: &Entity<Self>,
        tones: Tones,
        now: Instant,
        window: &Window,
    ) -> Vec<AnyElement> {
        let framed = |(x, y): At| {
            div()
                .absolute()
                .left(px(x - FIGURE / 2.))
                .top(px(y - FIGURE * 0.55))
                .size(px(FIGURE))
        };
        let mut shown = Vec::new();
        for (key, flight) in self.flights() {
            let Some(act) = self.aloft(key, flight) else {
                continue;
            };
            let rides = self.rides(key);
            shown.push(
                framed(flight.body.at)
                    .id(("aloft", key))
                    .block_mouse_except_scroll()
                    .cursor_pointer()
                    .map(|figure| {
                        let grabs =
                            move |this: &mut Self,
                                  event: &MouseDownEvent,
                                  _: &mut Window,
                                  cx: &mut Context<Self>| {
                                let now = cx.background_executor().now();
                                this.grab_figure(key, event.position, now);
                                cx.notify();
                            };
                        toss::grabbed(figure, window.listener_for(this, grabs))
                    })
                    .on_click(
                        window.listener_for(this, move |this, _: &ClickEvent, _, cx| {
                            if this.opens(key) {
                                cx.emit(Opens(key));
                            }
                        }),
                    )
                    .map(|this| {
                        if rides {
                            this.h(px(FIGURE * (1. - act.persona.chin())))
                        } else {
                            this.child(figured(act, tones))
                        }
                    })
                    .into_any_element(),
            );
        }
        for (act, at) in self.on_the_way_back(now) {
            shown.push(framed(at).child(figured(act, tones)).into_any_element());
        }
        for left in &self.left {
            let passed = left.passed(now);
            let side = if left.at.0 < self.stage.borrow().width / 2. {
                -1.
            } else {
                1.
            };
            let moved = left.walks(side, now);
            let at = (left.at.0 + moved.by.0, left.at.1 + moved.by.1);
            let act = Act {
                was: Mood::Staring,
                eased: 0.,
                face: Face::Happy,
                gait: moved.gait,
                ..Act::of(left.figure.persona, left.figure.mood, 0.)
            };
            shown.push(
                framed(at)
                    .opacity(1. - passed * passed)
                    .child(figured(act, tones))
                    .into_any_element(),
            );
        }
        shown
    }
}

fn figured(act: Act, tones: Tones) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| cast::perform(window, bounds.origin, FIGURE, act, tones),
    )
    .size_full()
}

pub struct Above(pub Entity<Play>);

impl Render for Above {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tones = tones(cx);
        let now = cx.background_executor().now();
        let (this, play) = (&self.0, self.0.read(cx));
        let stage = play.stage.clone();
        let origin = canvas(
            move |bounds, _, _| stage.borrow_mut().origin = bounds.origin,
            |_, _, _, _| {},
        );
        let is_lifted = play.held.as_ref().map(|held| held.lifted);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(origin.absolute().size_0())
            .children(play.toy_box(this, tones, window))
            .children(play.above(this, tones, now, window))
            .children(play.choices(this, tones, window, cx))
            .children(is_lifted.map(|is_lifted| toss::listening(is_lifted, this.clone())))
    }
}

pub fn asleep_on_the_table(pen: &mut Pen, (x, y): At, time: f32, tones: Tones) {
    pen.block((x - 40., y - 2.), (80., 2.), 1., tones.shade.opacity(0.4));
    cast::draw(
        pen.window,
        pen.origin + point(px(x - 45.), px(y - 90.)),
        90.,
        Persona::Haiku,
        Mood::Dozing,
        time,
        tones,
    );
}

#[cfg(test)]
mod tests {
    use super::super::super::play::radius;
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn every_toy_fits_in_its_choice() {
        assert!(
            TableToy::CHOICES
                .iter()
                .all(|(_, toy)| radius(*toy) * 2. <= CHOICE)
        );
    }
}
