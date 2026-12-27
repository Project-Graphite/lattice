use super::cast::At;
use gpui_kit::*;
use std::time::{Duration, Instant};

const PULL: f32 = 4.;
pub const GRAVITY: f32 = 2_400.;
const FASTEST: f32 = 2_400.;
const MEMORY: Duration = Duration::from_millis(80);
const LONGEST: Duration = Duration::from_millis(50);
const STEP: f32 = 1. / 240.;

#[derive(Default)]
pub struct Hand {
    trail: Vec<(Instant, At)>,
}

impl Hand {
    pub fn moves(&mut self, to: At, now: Instant) {
        self.trail.retain(|(then, _)| now - *then < MEMORY);
        self.trail.push((now, to));
    }

    pub fn speed(&self, now: Instant) -> At {
        let first = self.trail.iter().find(|(then, _)| now - *then < MEMORY);
        let Some(((then, from), (_, to))) = first.zip(self.trail.last()) else {
            return (0., 0.);
        };
        let seconds = (now - *then).as_secs_f32().max(STEP);
        let speed = ((to.0 - from.0) / seconds, (to.1 - from.1) / seconds);
        let share = (FASTEST / length(speed).max(1.)).min(1.);
        (speed.0 * share, speed.1 * share)
    }
}

pub struct Held<T> {
    pub what: T,
    pub to: At,
    pub hand: Hand,
    pub lifted: bool,
    from: At,
}

impl<T> Held<T> {
    pub fn new(what: T, at: At, now: Instant) -> Self {
        let mut hand = Hand::default();
        hand.moves(at, now);
        Self {
            what,
            to: at,
            hand,
            lifted: false,
            from: at,
        }
    }

    pub fn pulled(&mut self, to: At, now: Instant) {
        self.to = to;
        self.hand.moves(to, now);
        self.lifted |= length((to.0 - self.from.0, to.1 - self.from.1)) > PULL;
    }
}

pub trait Holds: Sized + 'static {
    fn pull(&mut self, to: Point<Pixels>, cx: &mut Context<Self>);
    fn let_go(&mut self, cx: &mut Context<Self>);
}

pub fn listening<V: Holds>(cx: &Context<V>) -> impl IntoElement + use<V> {
    let this = cx.entity();
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            window.set_window_cursor_style(CursorStyle::PointingHand);
            let view = this.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase.capture() {
                    view.update(cx, |this, cx| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            this.pull(event.position, cx);
                        } else {
                            this.let_go(cx);
                        }
                    });
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase.capture() && event.button == MouseButton::Left {
                    this.update(cx, V::let_go);
                }
            });
        },
    )
    .absolute()
    .size_0()
}

pub fn length((x, y): At) -> f32 {
    x.hypot(y)
}

pub struct Ledge {
    pub from: f32,
    pub to: f32,
    pub y: f32,
}

pub struct Room<'a> {
    pub width: f32,
    pub top: f32,
    pub bottom: f32,
    pub ledges: &'a [Ledge],
}

impl Room<'_> {
    fn floor(&self, x: f32, from: f32) -> f32 {
        let ledges = self.ledges.iter();
        ledges
            .filter(|ledge| (ledge.from..=ledge.to).contains(&x) && from <= ledge.y + 0.5)
            .map(|ledge| ledge.y)
            .fold(self.bottom, f32::min)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Body {
    pub at: At,
    pub speed: At,
    pub turn: f32,
    pub spin: f32,
    pub radius: f32,
}

impl Body {
    pub fn new(at: At, radius: f32) -> Self {
        Self {
            at,
            speed: (0., 0.),
            turn: 0.,
            spin: 0.,
            radius,
        }
    }

    pub fn moves(&mut self, seconds: f32, room: &Room) -> Option<f32> {
        let before = self.at.1 + self.radius;
        self.speed.1 += GRAVITY * seconds;
        self.at.0 += self.speed.0 * seconds;
        self.at.1 += self.speed.1 * seconds;
        self.turn += self.spin * seconds;
        let inside = self.kept(room);
        if self.at.0 != inside.0 {
            if (self.speed.0 < 0.) == (self.at.0 < inside.0) {
                self.speed.0 *= -0.6;
                self.spin *= -0.6;
            }
            self.at.0 = inside.0;
        }
        if self.at.1 < inside.1 {
            self.at.1 = inside.1;
            self.speed.1 = self.speed.1.abs() * 0.4;
        }
        let floor = room.floor(self.at.0, before);
        (self.at.1 + self.radius >= floor).then(|| {
            self.at.1 = floor - self.radius;
            std::mem::take(&mut self.speed.1)
        })
    }

    pub fn kept(&self, room: &Room) -> At {
        let side = (room.width - self.radius).max(self.radius);
        let bottom = room.bottom - self.radius;
        (
            self.at.0.clamp(self.radius, side),
            self.at
                .1
                .clamp((room.top + self.radius).min(bottom), bottom),
        )
    }

    pub fn hovers(&self, room: &Room) -> bool {
        let bottom = self.at.1 + self.radius;
        self.kept(room) != self.at || room.floor(self.at.0, bottom) > bottom + 1.
    }

    pub fn slides(&mut self, slower: f32) {
        self.speed.0 -= self.speed.0.clamp(-slower, slower);
    }

    pub fn bumps(&mut self, other: &mut Self, least: f32) -> bool {
        let apart = (other.at.0 - self.at.0, other.at.1 - self.at.1);
        let distance = length(apart).max(0.01);
        let towards = (apart.0 / distance, apart.1 / distance);
        let closing =
            (self.speed.0 - other.speed.0) * towards.0 + (self.speed.1 - other.speed.1) * towards.1;
        if distance > self.radius + other.radius || closing <= least {
            return false;
        }
        for (body, push) in [(self, -0.8 * closing), (other, 0.8 * closing)] {
            body.speed.0 += towards.0 * push;
            body.speed.1 += towards.1 * push;
            body.spin += towards.0 * push * 0.012;
        }
        true
    }
}

#[derive(Default)]
pub struct Clock {
    seen: Option<Instant>,
    left: f32,
}

impl Clock {
    pub fn steps(&mut self, now: Instant) -> impl Iterator<Item = f32> + use<> {
        let passed = self
            .seen
            .replace(now)
            .map_or(Duration::ZERO, |seen| (now - seen).min(LONGEST));
        self.left += passed.as_secs_f32();
        let steps = (self.left / STEP) as usize;
        self.left -= steps as f32 * STEP;
        std::iter::repeat_n(STEP, steps)
    }

    pub fn rest(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn a_hand_that_stops_before_it_lets_go_does_not_throw() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut hand = Hand::default();
        for step in 0..10 {
            hand.moves((step as f32 * 10., 0.), at(step * 10));
        }
        let (across, down) = hand.speed(at(90));
        assert!((900. ..=1_100.).contains(&across) && down == 0.);
        assert_eq!(hand.speed(at(300)), (0., 0.));
        assert_eq!(Hand::default().speed(start), (0., 0.));
        hand.moves((90_000., 0.), at(95));
        assert!(length(hand.speed(at(95))) <= FASTEST + 1.);
    }

    #[test]
    fn a_click_that_trembles_is_no_throw() {
        let now = Instant::now();
        let mut held = Held::new((), (100., 20.), now);
        held.pulled((102., 18.), now + Duration::from_millis(20));
        assert!(!held.lifted);
        held.pulled((108., 10.), now + Duration::from_millis(40));
        held.pulled((100., 20.), now + Duration::from_millis(60));
        assert!(held.lifted);
    }

    #[test]
    fn a_ledge_holds_what_falls_on_it_and_lets_through_what_comes_from_below() {
        let room = Room {
            width: 400.,
            top: 0.,
            bottom: 300.,
            ledges: &[Ledge {
                from: 100.,
                to: 200.,
                y: 150.,
            }],
        };
        let lands = |at: At, up: f32| {
            let mut body = Body::new(at, 8.);
            body.speed.1 = -up;
            for _ in 0..2_000 {
                body.moves(STEP, &room);
            }
            body.at.1
        };
        assert_eq!(lands((150., 50.), 0.), 142.);
        assert_eq!(lands((50., 50.), 0.), 292.);
        assert_eq!(lands((150., 250.), 0.), 292.);
        assert_eq!(lands((150., 250.), 900.), 142.);
    }
}
