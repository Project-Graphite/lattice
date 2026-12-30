use super::cast::{At, Pose};
use crate::frame::GRABBING;
use gpui_kit::component::ElementExt;
use gpui_kit::*;
use std::collections::BTreeMap;
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

const PULL: f32 = 4.;
pub const GRAVITY: f32 = 2_400.;
const EASY: f32 = 1_800.;
const FASTEST: f32 = 5_200.;
const MEMORY: Duration = Duration::from_millis(130);
const TWIN: Duration = Duration::from_millis(3);
const RECENT: f32 = 0.035;
const LEAD: f32 = 0.012;
const PAUSE: (f32, f32) = (0.03, 0.08);
pub const SPRINGS: f32 = 1_300.;
const LONGEST: Duration = Duration::from_millis(50);
const STEP: f32 = 1. / 480.;
const SHAKE: f32 = 0.6;
const RUB: f32 = 7.;
const RUBBING: Duration = Duration::from_millis(900);
const SHAKES: f32 = 480.;
const GENTLE: f32 = 420.;
const STAYS: f32 = 14.;
const HIGHEST: usize = 2;

#[derive(Default)]
pub struct Hand {
    trail: Vec<(Instant, At)>,
}

#[derive(Clone, Copy, Default)]
pub struct Pull {
    pub speed: At,
    pub gain: At,
}

impl Hand {
    pub fn moves(&mut self, to: At, now: Instant) {
        self.trail.retain(|(then, _)| now - *then < MEMORY);
        match self.trail.last_mut() {
            Some((then, at)) if now - *then < TWIN => *at = to,
            _ => self.trail.push((now, to)),
        }
    }

    pub fn pull(&self, now: Instant) -> Pull {
        let Some((last, _)) = self.trail.last() else {
            return Pull::default();
        };
        let paused = (now - *last).as_secs_f32();
        let goes_on = 1. - ((paused - PAUSE.0) / (PAUSE.1 - PAUSE.0)).clamp(0., 1.);
        let along = |axis: fn(&At) -> f32| {
            let paths = self.trail.windows(2).map(|pair| {
                let seconds = (pair[1].0 - pair[0].0).as_secs_f32();
                let age = (*last - pair[1].0).as_secs_f32() + seconds / 2.;
                let speed = (axis(&pair[1].1) - axis(&pair[0].1)) / seconds;
                (seconds * (-age / RECENT).exp(), -age, speed)
            });
            let paths = without_strays(paths.collect());
            let end = paths.last().map_or(0., |path| path.2);
            let (speed, gain) = leaning(paths);
            (onward(speed, end) * goes_on, gain * goes_on)
        };
        let (across, down) = (along(|at| at.0), along(|at| at.1));
        Pull {
            speed: (across.0, down.0),
            gain: (across.1, down.1),
        }
    }

    pub fn speed(&self, now: Instant) -> At {
        let Pull { speed, gain } = self.pull(now);
        let carried = (
            onward(speed.0 + gain.0 * LEAD, speed.0),
            onward(speed.1 + gain.1 * LEAD, speed.1),
        );
        let (fast, room) = (length(carried), FASTEST - EASY);
        let eased = fast.min(EASY + room * (1. - (-(fast - EASY).max(0.) / room).exp()));
        let share = eased / fast.max(1.);
        (carried.0 * share, carried.1 * share)
    }
}

fn onward(speed: f32, before: f32) -> f32 {
    if speed * before > 0. { speed } else { 0. }
}

type Path = (f32, f32, f32);

fn without_strays(mut paths: Vec<Path>) -> Vec<Path> {
    let middle = |one: f32, two: f32, three: f32| one.min(two).max(one.max(two).min(three));
    let Some(end) = paths.len().checked_sub(1) else {
        return paths;
    };
    let was = paths.iter().map(|path| path.2).collect::<Vec<_>>();
    let before = |at: usize| if at == 0 { 0. } else { was[at - 1] };
    for at in 0..end {
        paths[at].2 = middle(before(at), was[at], was[at + 1]);
    }
    let [older, old] = [2, 1].map(|back| end.checked_sub(back).map_or(0., |at| paths[at].2));
    paths[end].2 = middle(was[end], old, 3. * old - 2. * older);
    paths
}

fn leaning(paths: Vec<Path>) -> (f32, f32) {
    let sum = |of: fn(&Path) -> f32| paths.iter().map(|path| path.0 * of(path)).sum::<f32>();
    let all = sum(|_| 1.);
    if all == 0. {
        return (0., 0.);
    }
    let (then, speed) = (sum(|path| path.1) / all, sum(|path| path.2) / all);
    let spread = sum(|path| path.1 * path.1) / all - then * then;
    let gain = (sum(|path| path.1 * path.2) / all - then * speed) / (spread + 0.000_025);
    (speed - gain * then, gain)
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

pub fn grabbed<E: InteractiveElement + ParentElement>(
    figure: E,
    grabs: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> E {
    figure.keep_text_selection("keeps-selection").on_mouse_down(
        MouseButton::Left,
        move |event, window, cx| {
            cx.stop_propagation();
            grabs(event, window, cx);
        },
    )
}

pub fn listening<V: Holds>(is_lifted: bool, this: Entity<V>) -> impl IntoElement + use<V> {
    let listens = canvas(
        move |_, window, _| {
            if is_lifted {
                let everywhere = Bounds::new(Point::default(), window.viewport_size());
                window.insert_hitbox(everywhere, HitboxBehavior::BlockMouse);
            }
        },
        move |_, _, window, _| {
            window.set_window_cursor_style(if is_lifted {
                GRABBING
            } else {
                CursorStyle::PointingHand
            });
            let view = this.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase.capture() {
                    view.update(cx, |this, cx| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            cx.stop_propagation();
                            this.pull(event.position, cx);
                        } else {
                            this.let_go(cx);
                        }
                    });
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase.capture() && event.button == MouseButton::Left {
                    if is_lifted {
                        cx.stop_propagation();
                    }
                    this.update(cx, V::let_go);
                }
            });
        },
    );
    deferred(listens.absolute().size_0()).with_priority(1)
}

pub fn length((x, y): At) -> f32 {
    x.hypot(y)
}

pub fn gentle(speed: At) -> bool {
    length(speed) < GENTLE
}

pub struct Stacks<K>(BTreeMap<K, (K, f32)>);

impl<K> Default for Stacks<K> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<K: Ord + Clone> Stacks<K> {
    pub fn put(&mut self, rider: K, base: K) {
        self.0.insert(rider, (base, STAYS));
    }

    pub fn remove(&mut self, rider: &K) {
        self.0.remove(rider);
    }

    pub fn keeps(&mut self, is_here: impl Fn(&K) -> bool) {
        self.0.retain(|rider, _| is_here(rider));
    }

    pub fn ends(&mut self, one: &K) {
        for (rider, (base, left)) in &mut self.0 {
            if rider == one || base == one {
                *left = 0.;
            }
        }
    }

    pub fn rides(&self, one: &K) -> bool {
        self.0.contains_key(one)
    }

    pub fn is_over(&self, rider: &K) -> bool {
        self.0.get(rider).is_none_or(|(_, left)| *left <= 0.)
    }

    pub fn on(&self, base: &K) -> Option<&K> {
        let mut pairs = self.0.iter();
        pairs.find_map(|(rider, (other, _))| (other == base).then_some(rider))
    }

    pub fn takes(&self, base: &K) -> bool {
        let mut under = base;
        let mut high = 0;
        while let Some((next, _)) = self.0.get(under) {
            (under, high) = (next, high + 1);
        }
        high < HIGHEST && self.on(base).is_none()
    }

    pub fn passes(&mut self, seconds: f32) {
        for (_, left) in self.0.values_mut() {
            *left -= seconds;
        }
    }

    pub fn pairs(&self) -> Vec<(K, K)> {
        let pairs = self.0.iter();
        pairs
            .map(|(rider, (base, _))| (rider.clone(), base.clone()))
            .collect()
    }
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
    pub gravity: f32,
}

impl Body {
    pub fn new(at: At, radius: f32) -> Self {
        Self {
            at,
            speed: (0., 0.),
            turn: 0.,
            spin: 0.,
            radius,
            gravity: GRAVITY,
        }
    }

    pub fn moves(&mut self, seconds: f32, room: &Room) -> Option<f32> {
        let before = self.at.1 + self.radius;
        self.speed.1 += self.gravity * seconds;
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

#[derive(Clone, Copy)]
pub struct Flight {
    pub body: Body,
    pub age: f32,
    hang: f32,
    slack: At,
    squash: f32,
    squashing: f32,
    shaken: f32,
    shake: f32,
    side: f32,
    dizzy: bool,
}

impl Flight {
    pub fn new(body: Body, hang: f32) -> Self {
        Self {
            body,
            age: 0.,
            hang,
            slack: (0., 0.),
            squash: 0.,
            squashing: 0.,
            shaken: 0.,
            shake: 0.,
            side: 0.,
            dizzy: false,
        }
    }

    fn hangs(&self, from: At) -> At {
        let (sin, cos) = self.body.turn.sin_cos();
        (from.0 - sin * self.hang, from.1 + cos * self.hang)
    }

    pub fn caught(&mut self, by: At) {
        self.body.turn -= (self.body.turn / TAU).round() * TAU;
        self.shaken = 0.;
        self.squashing -= 4.;
        let hangs = self.hangs(by);
        self.slack = (self.body.at.0 - hangs.0, self.body.at.1 - hangs.1);
    }

    pub fn thrown(&mut self, speed: At) {
        self.body.speed = speed;
        self.body.spin += (speed.0 * 0.008).clamp(-14., 14.);
    }

    fn passes(&mut self, seconds: f32) {
        self.age += seconds;
        self.squashing -= (self.squash * 700. + self.squashing * 18.) * seconds;
        self.squash = (self.squash + self.squashing * seconds).clamp(-0.3, 0.3);
    }

    pub fn dangles(&mut self, seconds: f32, from: At, pull: Pull, room: &Room) {
        self.passes(seconds);
        if pull.speed.0.abs() > SHAKES {
            let side = pull.speed.0.signum();
            self.shake += if side * self.side < 0. { 0.3 } else { 0. };
            self.side = side;
        }
        self.shake = (self.shake - 0.4 * seconds).max(0.);
        self.dizzy |= self.shake > 0.9;
        let lean = (pull.speed.0 * 0.0006 + pull.gain.0 * 0.000_02).clamp(-1.2, 1.2);
        self.body.spin += ((lean - self.body.turn) * 160. - self.body.spin * 7.) * seconds;
        self.body.turn += self.body.spin * seconds;
        let lags = |slack: f32, gain: f32| {
            slack - (slack + (gain * 0.000_5).clamp(-16., 16.)) * 14. * seconds
        };
        self.slack = (
            lags(self.slack.0, pull.gain.0),
            lags(self.slack.1, pull.gain.1),
        );
        let hangs = self.hangs(from);
        self.body.at = (hangs.0 + self.slack.0, hangs.1 + self.slack.1);
        self.body.at = self.body.kept(room);
    }

    pub fn falls(&mut self, seconds: f32, room: &Room) -> bool {
        self.passes(seconds);
        let Some(hit) = self.body.moves(seconds, room) else {
            return true;
        };
        let crooked = (self.body.turn / TAU).round() * TAU - self.body.turn;
        let righting = if crooked.abs() > 0.08 {
            (crooked.abs() * 85.).max(100.)
        } else {
            0.
        };
        let up = (hit * 0.46).min(SPRINGS).max(righting);
        if up > 90. {
            let tumbles = if hit > 1_000. && self.body.speed.0.abs() > 300. {
                TAU.copysign(self.body.speed.0)
            } else {
                0.
            };
            self.squashing += hit * 0.012;
            self.body.spin = (crooked + tumbles) * GRAVITY / (2. * up);
            self.body.speed = (self.body.speed.0 * 0.75, -up);
            return true;
        }
        self.body.turn = 0.;
        self.body.spin = 0.;
        self.body.slides(1_100. * seconds);
        if self.body.speed.0 == 0. {
            self.shaken += seconds;
        }
        self.shaken < SHAKE
    }

    pub fn rides(&mut self, seconds: f32, on: At) {
        self.passes(seconds);
        let quick = 1. - (-20. * seconds).exp();
        let sways = (self.age * 1.9).sin() * 0.05;
        self.body.speed = (0., 0.);
        self.body.spin = 0.;
        self.body.turn += (sways - self.body.turn) * quick;
        self.body.at.0 += (on.0 + sways * 40. - self.body.at.0) * quick;
        self.body.at.1 += (on.1 - self.body.at.1) * quick;
    }

    pub fn is_dizzy(&self) -> bool {
        self.dizzy
    }

    pub fn trail(&self) -> At {
        let lags = |speed: f32| (speed * -0.012).clamp(-7., 7.);
        (lags(self.body.speed.0), lags(self.body.speed.1))
    }

    pub fn kicks(&self) -> bool {
        self.shaken == 0.
    }

    pub fn pose(&self) -> Pose {
        let shakes = if self.shaken > 0. {
            (self.shaken * 42.).sin() * 0.2 * (1. - self.shaken / SHAKE)
        } else {
            0.
        };
        Pose {
            turn: self.body.turn + shakes,
            squash: self.squash - (self.body.speed.1.abs() * 0.000_06).min(0.12),
            about: (50., 50.),
        }
    }
}

pub struct Strokes<K> {
    over: Option<(K, f32, f32)>,
    turns: Vec<Instant>,
}

impl<K> Default for Strokes<K> {
    fn default() -> Self {
        Self {
            over: None,
            turns: Vec::new(),
        }
    }
}

impl<K: PartialEq> Strokes<K> {
    pub fn is_stroked(&mut self, what: K, x: f32, now: Instant) -> bool {
        let Some((_, furthest, side)) = self.over.as_mut().filter(|(over, ..)| *over == what)
        else {
            self.over = Some((what, x, 0.));
            self.turns.clear();
            return false;
        };
        let moved = x - *furthest;
        if moved * *side >= 0. {
            *furthest = x;
            if *side == 0. {
                *side = moved.signum() * f32::from(moved != 0.);
            }
        } else if moved.abs() > RUB {
            (*furthest, *side) = (x, moved.signum());
            self.turns.retain(|then| now - *then < RUBBING);
            self.turns.push(now);
            return self.turns.len() > 1;
        }
        false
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

    const PULLS: u64 = 120;

    fn speeding(share: f32) -> f32 {
        share * share * share
    }

    fn slowing(share: f32) -> f32 {
        1. - speeding(1. - share)
    }

    fn released(path: fn(f32) -> f32, times: impl IntoIterator<Item = u64>) -> f32 {
        let start = Instant::now();
        let mut hand = Hand::default();
        for ms in times {
            let far = 200. * path(ms as f32 / PULLS as f32);
            hand.moves((far, far / -2.), start + Duration::from_millis(ms));
        }
        length(hand.speed(start + Duration::from_millis(PULLS)))
    }

    #[test]
    fn a_pull_that_speeds_up_throws_further_than_an_even_one_and_a_slowing_one_softer() {
        let every = |ms: usize| (0..=PULLS).step_by(ms);
        let even = released(|share| share, every(8));
        assert!((1_700. ..1_900.).contains(&even), "{even}");
        assert!(released(speeding, every(8)) > 1.6 * even);
        assert!(released(slowing, every(8)) < 0.3 * even);
    }

    #[test]
    fn a_pull_throws_the_same_at_any_event_rate() {
        for path in [|share| share, speeding, slowing] {
            let usual = released(path, (0..=PULLS).step_by(8));
            let uneven = [0, 5, 21, 24, 40, 63, 66, 82, 95, 110, 112, PULLS];
            let doubled = (0..=PULLS).step_by(8).flat_map(|ms| [ms, ms]);
            let rates = [1, 4, 12, 15, 20].map(|ms| released(path, (0..=PULLS).step_by(ms)));
            let others = [released(path, uneven), released(path, doubled)];
            for speed in rates.into_iter().chain(others) {
                assert!(
                    (speed - usual).abs() < 0.15 * usual.max(1_500.),
                    "{speed} {usual}"
                );
            }
        }
    }

    #[test]
    fn one_stray_event_flings_nothing() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        for (every, stray) in [(4, 25), (16, 7), (16, 4), (33, 3), (33, 1)] {
            for last in [stray, stray + 1, stray + 2] {
                let mut hand = Hand::default();
                for step in 0..=last {
                    let x = if step == stray { 700. } else { 0. };
                    hand.moves((x, x), at(step * every));
                }
                let speed = length(hand.speed(at(last * every)));
                assert!(speed < 60., "{speed} at {every} {stray} {last}");
            }
        }
    }

    #[test]
    fn whatever_is_thrown_hardest_goes_through_nothing() {
        let ledges = [Ledge {
            from: 0.,
            to: 900.,
            y: 250.,
        }];
        let room = Room {
            width: 900.,
            top: 0.,
            bottom: 300.,
            ledges: &ledges,
        };
        let mut falls = Body::new((450., 20.), 8.);
        falls.speed = (0., FASTEST);
        while falls.moves(STEP, &room).is_none() {}
        assert_eq!(falls.at.1, 242.);
        let (mut one, mut two) = (Body::new((20., 100.), 20.), Body::new((892., 100.), 8.));
        (one.gravity, two.gravity) = (0., 0.);
        (one.speed.0, two.speed.0) = (FASTEST, -FASTEST);
        let met = (0..60).any(|_| {
            one.moves(STEP, &room);
            two.moves(STEP, &room);
            one.bumps(&mut two, 140.)
        });
        assert!(met && one.at.0 < two.at.0);
    }

    #[test]
    fn what_is_held_leans_and_lags_while_it_speeds_up() {
        let room = Room {
            width: 900.,
            top: 0.,
            bottom: 600.,
            ledges: &[],
        };
        let hung = |gain: f32| {
            let mut flight = Flight::new(Body::new((400., 300.), 20.), 11.);
            flight.caught((400., 289.));
            let pull = Pull {
                speed: (600., 0.),
                gain: (gain, 0.),
            };
            for _ in 0..240 {
                flight.dangles(STEP, (400., 289.), pull, &room);
            }
            (flight.body.turn, flight.body.at.0)
        };
        let (even, speeding) = (hung(0.), hung(15_000.));
        assert!(speeding.0 > even.0 + 0.1 && speeding.1 < even.1 - 4.);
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
    fn only_a_pointer_that_goes_back_and_forth_strokes() {
        let start = Instant::now();
        let strokes = |path: &[f32], pause: u64| {
            let mut strokes = Strokes::default();
            let mut at = path.iter().enumerate();
            at.any(|(step, x)| {
                let now = start + Duration::from_millis(step as u64 * pause);
                strokes.is_stroked("pear", *x, now)
            })
        };
        assert!(!strokes(&[0., 10., 20., 30., 40., 50.], 30));
        assert!(!strokes(&[0., 20., 18., 20., 18., 20., 18.], 30));
        assert!(!strokes(&[0., 20., 5., 5.], 30));
        assert!(strokes(&[0., 20., 5., 20.], 30));
        assert!(!strokes(&[0., 20., 5., 20.], 950));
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
