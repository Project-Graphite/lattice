use super::cast::{self, Act, At, Face, Pen, Persona, Pose, Tones};
use super::desk::Desk;
use super::parts::{HubExt, Pressed, tip};
use super::toss::{self, Body, Clock, GRAVITY, Held, Holds, Room};
use super::{Hub, Open};
use crate::files;
use crate::live::{Activity, LiveSession};
use crate::seats::Mood;
use crate::settings::Companions;
use crate::theme::ink;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};
use std::rc::Rc;
use std::time::{Duration, Instant};

const MOST: usize = 24;
const STRIP: f32 = 46.;
const FIGURE: f32 = 40.;
const HANG: f32 = 11.;
const SHAKE: f32 = 0.6;
const SPEED: f32 = 24.;
const STRIDE: f32 = 0.42;
const FRAME: Duration = Duration::from_millis(70);
const QUIET_FRAME: Duration = Duration::from_millis(400);
const SCARVES: [u32; 6] = [0xE5484D, 0xF5A524, 0x30A46C, 0x3E8FD8, 0x8E6FD8, 0xD8598F];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pet {
    Bear,
    Pup,
    Cat,
}

impl Pet {
    fn of(company: Companions, look: u64) -> Option<Self> {
        match company {
            Companions::Bears => Some(Self::Bear),
            Companions::Pups => Some(Self::Pup),
            Companions::Cats => Some(Self::Cat),
            Companions::Mixed => Some([Self::Bear, Self::Pup, Self::Cat][look as usize % 3]),
            Companions::Characters | Companions::Nobody => None,
        }
    }

    fn furs(self) -> [u32; 4] {
        match self {
            Self::Bear => [0x9A6A44, 0x6F4E37, 0xC79A6B, 0xE2D2B8],
            Self::Pup => [0xD29A55, 0xE6C897, 0x7A5A44, 0xBFB7AD],
            Self::Cat => [0xE08E45, 0x7C7C88, 0x5A5A66, 0xE9DCC6],
        }
    }
}

#[derive(Clone, Copy)]
struct Flight {
    body: Body,
    slack: At,
    squash: f32,
    squashing: f32,
    age: f32,
    shaken: f32,
}

impl Flight {
    fn new(body: Body) -> Self {
        Self {
            body,
            slack: (0., 0.),
            squash: 0.,
            squashing: 0.,
            age: 0.,
            shaken: 0.,
        }
    }

    fn hangs(&self, from: At) -> At {
        let (sin, cos) = self.body.turn.sin_cos();
        (from.0 - sin * HANG, from.1 + cos * HANG)
    }

    fn caught(&mut self, by: At) {
        self.body.turn -= (self.body.turn / TAU).round() * TAU;
        self.shaken = 0.;
        let hangs = self.hangs(by);
        self.slack = (self.body.at.0 - hangs.0, self.body.at.1 - hangs.1);
    }

    fn passes(&mut self, seconds: f32) {
        self.age += seconds;
        self.squashing -= (self.squash * 700. + self.squashing * 18.) * seconds;
        self.squash = (self.squash + self.squashing * seconds).clamp(-0.3, 0.3);
    }

    fn dangles(&mut self, seconds: f32, from: At, across: f32, room: &Room) {
        self.passes(seconds);
        let lean = (across * 0.0008).clamp(-1., 1.);
        self.body.spin += ((lean - self.body.turn) * 160. - self.body.spin * 7.) * seconds;
        self.body.turn += self.body.spin * seconds;
        let left = 1. - 14. * seconds;
        self.slack = (self.slack.0 * left, self.slack.1 * left);
        let hangs = self.hangs(from);
        self.body.at = (hangs.0 + self.slack.0, hangs.1 + self.slack.1);
        self.body.at = self.body.kept(room);
    }

    fn falls(&mut self, seconds: f32, room: &Room) -> bool {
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
        let up = (hit * 0.46).max(righting);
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

    fn kicks(&self) -> bool {
        self.shaken == 0.
    }

    fn pose(&self) -> Pose {
        let shakes = if self.shaken > 0. {
            (self.shaken * 42.).sin() * 0.2 * (1. - self.shaken / SHAKE)
        } else {
            0.
        };
        Pose {
            turn: self.body.turn + shakes,
            squash: self.squash,
            about: (50., 50.),
        }
    }
}

struct Walker {
    look: u64,
    luck: u64,
    x: f32,
    goal: f32,
    rest: f32,
    walked: f32,
    left: bool,
    flight: Option<Flight>,
}

impl Walker {
    fn new(id: &str) -> Self {
        let look = files::hashed(id);
        let mut this = Self {
            look,
            luck: look,
            x: 0.,
            goal: 0.,
            rest: 0.,
            walked: 0.,
            left: false,
            flight: None,
        };
        this.x = this.roll();
        this.goal = this.roll();
        this
    }

    fn roll(&mut self) -> f32 {
        self.luck = self
            .luck
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.luck >> 40) as f32 / (1 << 24) as f32
    }

    fn walk(&mut self, seconds: f32, width: f32) {
        self.rest -= seconds;
        if self.rests() {
            return;
        }
        let (ahead, step) = ((self.goal - self.x) * width, SPEED * seconds);
        if ahead.abs() <= step {
            self.x = self.goal;
            self.goal = self.roll();
            self.rest = 3. + self.roll() * 11.;
        } else {
            self.left = ahead < 0.;
            self.x += step.copysign(ahead) / width;
            self.walked += step;
        }
    }

    fn rests(&self) -> bool {
        self.rest > 0.
    }

    fn body(&self, width: f32) -> Body {
        match &self.flight {
            Some(flight) => flight.body,
            None => {
                let at = (self.x * (width - FIGURE) + FIGURE / 2., STRIP - FIGURE / 2.);
                Body::new(at, FIGURE / 2.)
            }
        }
    }

    fn lifted(&mut self, by: At, width: f32) {
        let body = self.body(width);
        self.flight
            .get_or_insert_with(|| Flight::new(body))
            .caught(by);
    }

    fn thrown(&mut self, speed: At) {
        if let Some(flight) = &mut self.flight {
            flight.body.speed = speed;
            flight.body.spin += (speed.0 * 0.008).clamp(-14., 14.);
        }
    }

    fn flies(&mut self, seconds: f32, room: &Room) {
        let Some(flight) = &mut self.flight else {
            return;
        };
        let across = flight.body.speed.0;
        if across.abs() > 30. {
            self.left = across < 0.;
        }
        if !flight.falls(seconds, room) {
            self.x = ((flight.body.at.0 - FIGURE / 2.) / (room.width - FIGURE)).clamp(0., 1.);
            self.flight = None;
            self.goal = self.roll();
            self.rest = 1.;
        }
    }

    fn bumps(&mut self, other: &mut Self, width: f32) {
        if self.flight.is_none() && other.flight.is_none() {
            return;
        }
        let (mut one, mut two) = (self.body(width), other.body(width));
        if one.bumps(&mut two, 140.) {
            for (walker, mut body) in [(self, one), (other, two)] {
                if walker.flight.is_none() {
                    body.speed.1 -= 180.;
                }
                walker.flight.get_or_insert_with(|| Flight::new(body)).body = body;
            }
        }
    }
}

pub struct Company {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    walkers: BTreeMap<String, Walker>,
    time: f32,
    width: f32,
    strip: Rc<Cell<Point<Pixels>>>,
    held: Option<Held<String>>,
    clock: Clock,
    ticking: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl Company {
    pub fn new(desk: Entity<Desk>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = desk.read(cx).hub.clone();
        Self {
            _subscriptions: [
                cx.observe_in(&hub, window, |this, _, window, cx| {
                    if this.ticking.is_none() {
                        this.pace(window, cx);
                    }
                    cx.notify();
                }),
                cx.observe_window_visibility(window, |this, _, window, cx| this.pace(window, cx)),
            ],
            hub,
            desk,
            walkers: BTreeMap::new(),
            time: 0.,
            width: 1.,
            strip: Rc::default(),
            held: None,
            clock: Clock::default(),
            ticking: None,
        }
    }

    fn present<'a>(&self, cx: &'a App) -> BTreeMap<&'a str, &'a LiveSession> {
        let hub = self.hub.read(cx);
        if hub.settings.companions == Companions::Nobody {
            return BTreeMap::new();
        }
        let sight = self.desk.read(cx).sight(hub);
        let live = hub.live.sessions.iter();
        live.filter(|session| !session.headless && sight.has(&session.id, session.cwd.as_deref()))
            .take(MOST)
            .map(|session| (session.id.as_str(), session))
            .collect()
    }

    pub fn is_out(&self, cx: &App) -> bool {
        !self.present(cx).is_empty()
    }

    fn pace(&mut self, window: &Window, cx: &mut Context<Self>) {
        let goes = window.is_visible() && self.is_out(cx);
        self.ticking = goes.then(|| {
            cx.spawn(async move |this, cx| {
                let mut waited = Duration::ZERO;
                while let Ok(Some(wait)) = this.update(cx, |this, cx| this.step(waited, cx)) {
                    cx.background_executor().timer(wait).await;
                    waited = wait;
                }
            })
        });
    }

    fn step(&mut self, waited: Duration, cx: &mut Context<Self>) -> Option<Duration> {
        let present = self.present(cx);
        if present.is_empty() || cx.reduce_motion() {
            self.ticking = None;
            cx.notify();
            return None;
        }
        let seconds = waited.as_secs_f32();
        self.time += seconds;
        self.walkers
            .retain(|id, _| present.contains_key(id.as_str()));
        let mut lively = false;
        for (id, session) in &present {
            let walker = self
                .walkers
                .entry((*id).to_owned())
                .or_insert_with(|| Walker::new(id));
            match session.activity {
                Activity::Working if walker.flight.is_none() => {
                    walker.walk(seconds, self.width);
                    lively |= !walker.rests();
                }
                Activity::NeedsYou => lively = true,
                _ => {}
            }
        }
        cx.notify();
        Some(if lively { FRAME } else { QUIET_FRAME })
    }

    fn on_strip(&self, at: Point<Pixels>) -> At {
        let at = at - self.strip.get();
        (f32::from(at.x), f32::from(at.y))
    }

    fn grab(&mut self, id: &str, at: Point<Pixels>, cx: &mut Context<Self>) {
        if cx.reduce_motion() {
            return;
        }
        let now = cx.background_executor().now();
        let mut held = Held::new(id.to_owned(), self.on_strip(at), now);
        held.lifted = self.is_kicking(id);
        self.held = Some(held);
        self.lift();
        cx.notify();
    }

    fn lift(&mut self) {
        if let Some(held) = self.held.as_ref().filter(|held| held.lifted)
            && let Some(walker) = self.walkers.get_mut(&held.what)
        {
            walker.lifted(held.to, self.width);
        }
    }

    fn is_aloft(&self, id: &str) -> bool {
        let walker = self.walkers.get(id);
        walker.is_some_and(|walker| walker.flight.is_some())
    }

    fn is_kicking(&self, id: &str) -> bool {
        let flight = self.walkers.get(id).and_then(|walker| walker.flight);
        flight.is_some_and(|flight| flight.kicks())
    }

    fn fly(&mut self, window: &Window, cx: &App) {
        if cx.reduce_motion() {
            self.held = None;
            for walker in self.walkers.values_mut() {
                walker.flight = None;
            }
        }
        if self.walkers.values().all(|walker| walker.flight.is_none()) {
            self.clock.rest();
            return;
        }
        window.request_animation_frame();
        let now = cx.background_executor().now();
        let room = Room {
            width: self.width,
            top: -f32::from(self.strip.get().y),
            bottom: STRIP,
            ledges: &[],
        };
        for seconds in self.clock.steps(now) {
            self.passes(seconds, &room, now);
        }
    }

    fn passes(&mut self, seconds: f32, room: &Room, now: Instant) {
        let held = self.held.as_ref().filter(|held| held.lifted);
        let mut free = Vec::new();
        for (id, walker) in &mut self.walkers {
            match held.filter(|held| held.what == *id) {
                Some(held) => {
                    let across = held.hand.speed(now).0;
                    if across.abs() > 60. {
                        walker.left = across < 0.;
                    }
                    if let Some(flight) = &mut walker.flight {
                        flight.dangles(seconds, held.to, across, room);
                    }
                }
                None => {
                    walker.flies(seconds, room);
                    free.push(walker);
                }
            }
        }
        while let Some(one) = free.pop() {
            for other in &mut free {
                one.bumps(other, room.width);
            }
        }
    }

    fn figure(
        &self,
        (at, of): (usize, usize),
        session: &LiveSession,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let still = cx.reduce_motion();
        let fresh = Walker::new(&session.id);
        let walker = self.walkers.get(&session.id).unwrap_or(&fresh);
        let x = if still {
            (at as f32 + 0.5) / of as f32
        } else {
            walker.x
        };
        let flight = walker.flight;
        let time = if still { 0. } else { self.time };
        let walks = !still && session.activity == Activity::Working && !walker.rests();
        let is_kicking = flight.is_some_and(|flight| flight.kicks());
        let gait = match flight {
            Some(flight) => is_kicking.then_some(flight.age * 15.),
            None => walks.then_some(walker.walked * STRIDE),
        };
        let pose = flight.map(|flight| flight.pose()).unwrap_or_default();
        let (look, left) = (walker.look, walker.left);
        let pet = Pet::of(self.hub.read(cx).settings.companions, look);
        let tones = Tones::of(ink(cx), cx.theme().is_dark());
        let persona = Persona::of(session.agent, session.model.as_deref());
        let mood = Mood::of(session.activity, session.doing.as_deref());
        let says = format!(
            "{}: {}",
            session.title,
            session.activity.label().to_lowercase()
        );
        let id = session.id.clone();
        let grabbed = id.clone();
        div()
            .id(SharedString::from(format!("companion-{id}")))
            .named(says.clone())
            .absolute()
            .map(|this| match flight {
                Some(flight) => this
                    .block_mouse_except_scroll()
                    .left(px(flight.body.at.0 - FIGURE / 2.))
                    .top(px(flight.body.at.1 - FIGURE / 2.)),
                None => this.bottom_0().left(px(x * (self.width - FIGURE))),
            })
            .size(px(FIGURE))
            .cursor_pointer()
            .tooltip(tip(says))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.grab(&grabbed, event.position, cx);
                }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.is_kicking(&id) {
                    this.hub.open(Open::Session(id.clone()), cx);
                }
            }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| match pet {
                        Some(pet) => {
                            let mut pen = Pen {
                                window,
                                origin: bounds.origin,
                                scale: FIGURE / 100.,
                                pose,
                            };
                            draw(&mut pen, (pet, look), mood, gait, (left, is_kicking), time);
                            if !is_kicking || mood != Mood::Dozing {
                                if left {
                                    pen.origin.x -= px(FIGURE * 0.72);
                                }
                                pen.pose = Pose::default();
                                cast::signs(&mut pen, mood, time, tones);
                            }
                        }
                        None => {
                            let hop = if is_kicking {
                                0.
                            } else {
                                gait.map_or(0., |gait| gait.sin().abs() * 3.)
                            };
                            let origin = bounds.origin - point(px(0.), px(hop));
                            let act = Act {
                                pose,
                                face: if is_kicking {
                                    Face::Startled
                                } else {
                                    Face::Usual
                                },
                                ..Act::of(persona, mood, time)
                            };
                            cast::perform(window, origin, FIGURE, act, tones);
                        }
                    },
                )
                .size_full(),
            )
    }
}

fn shaded(color: Hsla, by: f32) -> Hsla {
    Hsla {
        l: (color.l + by).clamp(0., 1.),
        ..color
    }
}

fn draw(
    pen: &mut Pen,
    (pet, look): (Pet, u64),
    mood: Mood,
    gait: Option<f32>,
    (left, startled): (bool, bool),
    time: f32,
) {
    let at = |x: f32, y: f32| -> At { (if left { 100. - x } else { x }, y) };
    let turned = |turn: f32| if left { -turn } else { turn };
    let fur: Hsla = rgb(pet.furs()[(look >> 8) as usize % 4]).into();
    let scarf: Hsla = rgb(SCARVES[(look >> 16) as usize % SCARVES.len()]).into();
    let (far, pale) = (shaded(fur, -0.1), shaded(fur, 0.16));
    let night: Hsla = rgb(0x1B1B20).into();
    let asleep = !startled && matches!(mood, Mood::Dozing | Mood::LeaningBack | Mood::Sipping);
    let calls = !startled && mood == Mood::Calling;
    let low = if asleep { 17. } else { 0. };
    let breath = match gait {
        Some(gait) => gait.sin().abs() * -2.,
        None => (time * 1.6).sin() * 0.7,
    };
    let body = 63. + low * 0.9 + breath;
    let (hx, hy) = (75., 41. + low * 1.7 + breath);

    match pet {
        Pet::Bear => pen.dot(at(23., body - 6.), 5.5, far),
        Pet::Pup => {
            let wag = (time * if asleep { 0. } else { 9. }).sin() * 5.;
            pen.bend(
                at(27., body - 4.),
                at(12., body - 8.),
                at(13. + wag, body - 27.),
                6.5,
                far,
            );
        }
        Pet::Cat => {
            let sway = (time * 1.8).sin() * 5.;
            let tip = if asleep {
                at(40., 96.)
            } else {
                at(13. + sway, body - 41.)
            };
            let over = if asleep {
                at(6., 98.)
            } else {
                at(2., body - 6.)
            };
            pen.bend(at(27., body), over, tip, 5.5, far);
        }
    }
    let leg = |pen: &mut Pen, x: f32, phase: f32, color: Hsla| {
        let (swing, lift) = gait.map_or((0., 0.), |gait| {
            let (sin, cos) = (gait + phase).sin_cos();
            (sin * 7., cos.max(0.) * 4.)
        });
        pen.line(&[at(x, body + 6.), at(x + swing, 94. - lift)], 9., color);
    };
    if !asleep {
        leg(pen, 41., PI, far);
        leg(pen, 67., 0., far);
    }
    pen.oval(at(49., body), (28., 17.5), 0., fur);
    if asleep {
        pen.oval(at(70., 94.), (12., 5.), 0., far);
    } else {
        leg(pen, 33., 0., fur);
        if calls {
            let wave = (time * 7.).sin() * 5.;
            pen.bend(
                at(62., body + 2.),
                at(92., body),
                at(97., 38. + wave),
                9.,
                fur,
            );
        } else {
            leg(pen, 59., PI, fur);
        }
    }
    pen.line(&[at(61., hy + 14.), at(82., hy + 17.)], 7., scarf);
    if !asleep {
        pen.line(&[at(63., hy + 16.), at(58., hy + 30.)], 6., scarf);
    }

    match pet {
        Pet::Bear => {
            for x in [hx - 12., hx + 9.] {
                pen.dot(at(x, hy - 14.), 6.5, fur);
                pen.dot(at(x, hy - 14.), 3.2, pale);
            }
        }
        Pet::Cat => {
            for (x, lean) in [(hx - 9., -4.), (hx + 8., 4.)] {
                let ear = [
                    at(x - 7., hy - 9.),
                    at(x + lean, hy - 26.),
                    at(x + 7., hy - 11.),
                ];
                pen.polygon(&ear, fur);
            }
        }
        Pet::Pup => {}
    }
    pen.dot(at(hx, hy), 17., fur);
    let (reach, nose) = match pet {
        Pet::Bear => (9., 3.2),
        Pet::Pup => (12., 3.4),
        Pet::Cat => (7., 2.),
    };
    pen.oval(at(hx + 10., hy + 6.), (reach, 7.), 0., pale);
    pen.dot(at(hx + 9. + reach, hy + 3.), nose, night);
    if pet == Pet::Pup {
        pen.oval(at(hx - 11., hy + 1.), (6.5, 13.), turned(0.22), far);
    }
    if pet == Pet::Cat {
        for y in [4., 8.] {
            pen.line(
                &[at(hx + 12., hy + y), at(hx + 25., hy + y * 1.6 - 3.)],
                1.1,
                night,
            );
        }
    } else if look % 5 < 2 {
        pen.oval(at(hx - 1., hy - 14.), (12.5, 5.5), 0., scarf);
        pen.dot(at(hx - 1., hy - 21.), 4., pale);
    }
    let (ex, ey) = (hx + 4., hy - 3.);
    if startled {
        pen.dot(at(ex, ey), 6., rgb(0xFFFFFF).into());
        pen.dot(at(ex + 1., ey), 2.8, night);
    } else if asleep {
        pen.bend(
            at(ex - 4., ey),
            at(ex, ey + 4.),
            at(ex + 4., ey),
            2.2,
            night,
        );
    } else if mood == Mood::Broken {
        pen.line(&[at(ex - 3., ey - 3.), at(ex + 3., ey + 3.)], 2.2, night);
        pen.line(&[at(ex - 3., ey + 3.), at(ex + 3., ey - 3.)], 2.2, night);
    } else if cast::blinking(time + (look % 7) as f32) {
        pen.line(&[at(ex - 3., ey), at(ex + 3., ey)], 2.2, night);
    } else {
        pen.dot(at(ex, ey), 2.8, night);
    }
}

impl Holds for Company {
    fn pull(&mut self, to: Point<Pixels>, cx: &mut Context<Self>) {
        let to = self.on_strip(to);
        if let Some(held) = &mut self.held {
            let was_lifted = held.lifted;
            held.pulled(to, cx.background_executor().now());
            if !was_lifted {
                self.lift();
            }
        }
        cx.notify();
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        if let Some(held) = self.held.take().filter(|held| held.lifted)
            && let Some(walker) = self.walkers.get_mut(&held.what)
        {
            walker.thrown(held.hand.speed(cx.background_executor().now()));
        }
        cx.notify();
    }
}

impl Render for Company {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        self.width = f32::from(window.viewport_size().width).max(FIGURE * 2.);
        self.fly(window, cx);
        let present = self.present(cx);
        let count = present.len();
        let (aloft, standing) = present
            .into_values()
            .enumerate()
            .partition::<Vec<_>, _>(|(_, session)| self.is_aloft(&session.id));
        let figures = |found: Vec<(usize, &LiveSession)>| {
            found
                .into_iter()
                .map(|(at, session)| self.figure((at, count), session, cx))
                .collect::<Vec<_>>()
        };
        let strip = self.strip.clone();
        div()
            .relative()
            .w_full()
            .h(px(STRIP))
            .child(
                div()
                    .relative()
                    .size_full()
                    .overflow_hidden()
                    .bg(ink.surface)
                    .border_t_1()
                    .border_color(ink.outline)
                    .children(figures(standing)),
            )
            .child(
                canvas(
                    move |bounds, _, _| strip.set(bounds.origin),
                    |_, _, _, _| (),
                )
                .absolute()
                .top_0()
                .size_full(),
            )
            .children(figures(aloft))
            .when(self.held.is_some(), |this| this.child(toss::listening(cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn a_companion_walks_rests_and_stays_on_the_strip() {
        let mut walker = Walker::new("a");
        let (mut walked, mut rested) = (0, 0);
        for _ in 0..20_000 {
            walker.walk(0.07, 900.);
            assert!((0. ..=1.).contains(&walker.x));
            if walker.rests() {
                rested += 1;
            } else {
                walked += 1;
            }
        }
        assert!(walked > 2_000 && rested > 2_000);
    }

    const ROOM: Room<'static> = Room {
        width: 900.,
        top: -600.,
        bottom: STRIP,
        ledges: &[],
    };

    fn is_inside(walker: &Walker, room: &Room) -> bool {
        let (x, y) = walker.body(room.width).at;
        (20. ..=room.width - 20.).contains(&x) && (room.top + 20. ..=STRIP - 20.).contains(&y)
    }

    #[test]
    fn a_thrown_companion_stays_in_the_window_lands_on_its_feet_and_walks_on() {
        for (across, down) in [
            (0., 0.),
            (2_400., -300.),
            (-1_700., -1_700.),
            (300., 2_300.),
            (-40., -2_400.),
        ] {
            let mut walker = Walker::new("a");
            walker.lifted((450., -300.), ROOM.width);
            walker.thrown((across, down));
            let mut steps = 0;
            while walker.flight.is_some() {
                walker.flies(1. / 240., &ROOM);
                assert!(is_inside(&walker, &ROOM));
                steps += 1;
                assert!(steps < 240 * 8, "never rests after {across} {down}");
            }
            assert_eq!(walker.body(ROOM.width).turn, 0.);
            let before = walker.walked;
            for _ in 0..400 {
                walker.walk(0.07, ROOM.width);
            }
            assert!(walker.walked > before);
        }
    }

    #[test]
    fn one_in_the_air_comes_back_in_when_the_window_gets_smaller() {
        let mut walker = Walker::new("a");
        walker.lifted((880., -580.), ROOM.width);
        walker.thrown((0., -200.));
        let smaller = Room {
            width: 320.,
            top: -200.,
            ..ROOM
        };
        walker.flies(1. / 240., &smaller);
        assert!(is_inside(&walker, &smaller));
    }

    #[test]
    fn one_that_is_thrown_at_another_sends_it_flying() {
        let stands = |x: f32| {
            let mut walker = Walker::new("a");
            walker.x = x;
            walker
        };
        let (mut thrown, mut other) = (stands(0.4), stands(0.5));
        thrown.bumps(&mut other, ROOM.width);
        assert!(other.flight.is_none());
        let at = thrown.body(ROOM.width).at;
        thrown.lifted((at.0, at.1 - HANG), ROOM.width);
        thrown.thrown((1_200., 0.));
        for _ in 0..60 {
            thrown.flies(1. / 240., &ROOM);
            other.flies(1. / 240., &ROOM);
            thrown.bumps(&mut other, ROOM.width);
        }
        assert!(other.flight.is_some());
        assert!(other.body(ROOM.width).at.0 > thrown.body(ROOM.width).at.0);
    }

    #[test]
    fn a_session_keeps_its_companion() {
        let look = |id: &str| Walker::new(id).look;
        assert_eq!(look("a"), look("a"));
        assert_ne!(look("a"), look("b"));
        assert_eq!(Pet::of(Companions::Cats, look("a")), Some(Pet::Cat));
        assert!(Pet::of(Companions::Mixed, look("a")).is_some());
        assert_eq!(Pet::of(Companions::Characters, look("a")), None);
    }
}
