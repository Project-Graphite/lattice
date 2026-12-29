mod pets;

use super::cast::{self, Act, At, Face, Pen, Persona, Pose, Tones};
use super::desk::Desk;
use super::motion;
use super::parts::{HubExt, Pressed, tip};
use super::play::goes;
use super::table::drawn::plaything;
use super::toss::{self, Body, Clock, Flight, Hand, Held, Holds, Room, Stacks, Strokes};
use super::{Hub, Open};
use crate::files;
use crate::live::{Activity, LiveSession};
use crate::seats::Mood;
use crate::settings::{Companions, TableToy};
use crate::theme::{Ink, ink};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use pets::{Manner, Pet};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::f32::consts::PI;
use std::rc::Rc;
use std::time::{Duration, Instant};

const MOST: usize = 24;
const STRIP: f32 = 46.;
const FIGURE: f32 = 40.;
const HANG: f32 = 11.;
const SPEED: f32 = 24.;
const TROT: f32 = 84.;
const STRIDE: f32 = 0.42;
const ASIDE: f32 = 3.;
const QUIET_FRAME: Duration = Duration::from_millis(400);
const BOWL: f32 = 44.;
const BALL: f32 = 8.;
const CRUMB: f32 = 4.;
const TREATS: usize = 6;
const EATS: f32 = 0.9;
const ENJOYS: f32 = 1.6;
const HOPS: f32 = 1.5;
const NODS_OFF: f32 = 0.7;
const FUN: f32 = 9.;
const CLOSE: f32 = 44.;
const DAZED: f32 = 2.;
const SWAYS: f32 = 0.9;
const WHOOSH: f32 = 1_700.;
const HEAD: f32 = FIGURE * 0.7;

struct Walker {
    look: u64,
    luck: u64,
    x: f32,
    goal: f32,
    rest: f32,
    walked: f32,
    left: bool,
    stands: At,
    flight: Option<Flight>,
    activity: Activity,
    asleep: f32,
    up: f32,
    joy: f32,
    hop: f32,
    dazed: f32,
    sways: f32,
    side: f32,
    alone: f32,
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
            stands: (0., 0.),
            flight: None,
            activity: Activity::Working,
            asleep: 0.,
            up: 0.,
            joy: 0.,
            hop: 0.,
            dazed: 0.,
            sways: 0.,
            side: 1.,
            alone: 6.,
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

    fn steps(&mut self, to: f32, speed: f32, seconds: f32, width: f32) -> bool {
        let (ahead, step) = ((to - self.x) * width, speed * seconds);
        if ahead.abs() <= step {
            self.x = to;
            return true;
        }
        self.left = ahead < 0.;
        self.x += step.copysign(ahead) / width;
        self.walked += step * (SPEED / speed).sqrt();
        false
    }

    fn walk(&mut self, seconds: f32, width: f32) {
        self.rest -= seconds;
        if !self.rests() && self.steps(self.goal, SPEED, seconds, width) {
            self.goal = self.roll();
            self.rest = 3. + self.roll() * 11.;
        }
    }

    fn rests(&self) -> bool {
        self.rest > 0.
    }

    fn is_free(&self) -> bool {
        self.flight.is_none() && self.activity != Activity::NeedsYou
    }

    fn strolls(&self) -> bool {
        let stands = self.flight.is_none() && self.hop <= 0. && self.dazed <= 0.;
        stands && self.activity == Activity::Working
    }

    fn dozes(&self) -> bool {
        let has_nothing_to_do = matches!(self.activity, Activity::Finished | Activity::Idle);
        has_nothing_to_do && self.up <= 0. && self.flight.is_none()
    }

    fn lives(&mut self, seconds: f32) {
        let left = [&mut self.up, &mut self.joy, &mut self.hop, &mut self.alone];
        for left in left.into_iter().chain([&mut self.dazed, &mut self.sways]) {
            *left = (*left - seconds).max(0.);
        }
        let towards = if self.dozes() { seconds } else { -seconds };
        self.asleep = (self.asleep + towards / NODS_OFF).clamp(0., 1.);
    }

    fn waves(&self, time: f32) -> f32 {
        if self.activity == Activity::NeedsYou {
            (time.rem_euclid(4.) / 1.6 * PI)
                .min(PI)
                .sin()
                .max(0.)
                .sqrt()
        } else {
            0.
        }
    }

    fn moves(&self, time: f32) -> bool {
        self.flight.is_some()
            || self.joy > 0.
            || self.hop > 0.
            || self.dazed > 0.
            || self.sways > 0.
            || self.asleep != f32::from(self.dozes())
            || self.waves(time) > 0.05
            || self.strolls() && !self.rests()
    }

    fn pose(&self, time: f32) -> Pose {
        let passed = SWAYS - self.sways;
        let sways = self.side * 0.26 * (passed * 8.).sin() * (-2.6 * passed).exp();
        let reels = (time * 5.).sin() * 0.13 * self.dazed.min(1.);
        self.flight.map_or(
            Pose {
                turn: sways * (self.sways / SWAYS) + reels,
                squash: 0.,
                about: (50., 100.),
            },
            |flight| flight.pose(),
        )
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

    fn corner(&self, width: f32) -> At {
        let (x, y) = self.body(width).at;
        (x - FIGURE / 2., y - FIGURE / 2.)
    }

    fn strays(&self, width: f32) -> bool {
        let (x, y) = self.corner(width);
        toss::length((x - self.stands.0, y - self.stands.1)) > ASIDE
    }

    fn lifted(&mut self, by: At, width: f32) {
        let body = self.body(width);
        self.flight
            .get_or_insert_with(|| Flight::new(body, HANG))
            .caught(by);
    }

    fn thrown(&mut self, speed: At) {
        if let Some(flight) = &mut self.flight {
            flight.thrown(speed);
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
            self.dazed = if flight.is_dizzy() { DAZED } else { 0. };
            self.flight = None;
            self.goal = self.roll();
            self.rest = 1.;
            self.up = 4.;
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
                walker
                    .flight
                    .get_or_insert_with(|| Flight::new(body, HANG))
                    .body = body;
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Shown {
    pet: Option<Pet>,
    look: u64,
    persona: Persona,
    pose: Pose,
    manner: Manner,
    by: At,
    enjoyed: Option<f32>,
}

impl Shown {
    fn looks_like(self, mut other: Self) -> bool {
        other.manner.time = self.manner.time;
        self == other
    }
}

struct Picture(Rc<Cell<Shown>>);

impl Render for Picture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tones = Tones::of(ink(cx), cx.theme().is_dark());
        let Shown {
            pet,
            look,
            persona,
            pose,
            manner,
            by,
            enjoyed,
        } = self.0.get();
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let origin = bounds.origin + point(px(by.0), px(by.1));
                match pet {
                    Some(pet) => pet_with_signs(window, origin, (pet, look), pose, manner, tones),
                    None => character(window, origin, persona, pose, manner, tones),
                }
                if let Some(passed) = enjoyed {
                    let mut pen = Pen::new(window, origin, FIGURE / 100.);
                    let x = if manner.left { 25. } else { 75. };
                    pen.hearts((x, 26.), passed, tones.danger);
                }
            },
        )
        .size_full()
    }
}

struct Treat {
    body: Body,
    lies: bool,
    left: f32,
}

enum Grabbed {
    Walker(String),
    Ball(At),
}

#[derive(Clone, Copy)]
enum Wish {
    Treat(usize),
    Ball(f32),
}

struct Yard {
    walkers: BTreeMap<String, Walker>,
    ball: Body,
    rolls: bool,
    touched: bool,
    fun: f32,
    treats: Vec<Treat>,
    held: Option<Held<Grabbed>>,
    stacks: Stacks<String>,
    chased: bool,
    width: f32,
    top: f32,
    time: f32,
}

impl Yard {
    fn new() -> Self {
        Self {
            walkers: BTreeMap::new(),
            ball: Body::new((0., 0.), BALL),
            rolls: false,
            touched: false,
            fun: 0.,
            treats: Vec::new(),
            held: None,
            stacks: Stacks::default(),
            chased: false,
            width: FIGURE * 2.,
            top: 0.,
            time: 0.,
        }
    }

    fn follow(&mut self, present: &BTreeMap<&str, &LiveSession>, width: f32, top: f32) {
        (self.width, self.top) = (width, top);
        self.walkers
            .retain(|id, _| present.contains_key(id.as_str()));
        self.stacks.keeps(|id| present.contains_key(id.as_str()));
        for (id, session) in present {
            if let Some(walker) = self.walkers.get_mut(*id) {
                if std::mem::replace(&mut walker.activity, session.shown()) != session.shown() {
                    self.stacks.ends(&(*id).to_owned());
                }
            } else {
                let mut walker = Walker::new(id);
                walker.activity = session.shown();
                walker.asleep = f32::from(walker.dozes());
                self.walkers.insert((*id).to_owned(), walker);
            }
        }
        if self.touched {
            self.ball.at.0 = self.ball.at.0.min(width - BALL);
        } else {
            self.ball.at = (width - 1.5 * BALL, STRIP - BALL);
        }
    }

    fn settle(&mut self) {
        self.held = None;
        self.stacks = Stacks::default();
        self.treats.clear();
        self.rolls = false;
        self.fun = 0.;
        for walker in self.walkers.values_mut() {
            walker.flight = None;
        }
    }

    fn lift(&mut self) {
        if let Some(held) = self.held.as_ref().filter(|held| held.lifted)
            && let Grabbed::Walker(id) = &held.what
            && let Some(walker) = self.walkers.get_mut(id)
        {
            self.stacks.remove(id);
            walker.lifted(held.to, self.width);
        }
    }

    fn whoever_is_under(&self, id: &String) -> Option<String> {
        let asks = |walker: &Walker| walker.activity == Activity::NeedsYou;
        let own = self.walkers.get(id).filter(|own| !asks(own))?;
        let (x, y) = own.body(self.width).at;
        let mut others = self.walkers.iter().filter(|(base, walker)| {
            let stands = walker.flight.is_none() || self.stacks.rides(base);
            *base != id && stands && !asks(walker) && self.stacks.takes(base)
        });
        let under = others.find(|(_, walker)| {
            let at = walker.body(self.width).at;
            (at.0 - x).abs() < 22. && (-24. ..=20.).contains(&(y - at.1 + HEAD))
        });
        under.map(|(base, _)| base.clone())
    }

    fn breeze(&mut self, from: f32, to: f32) {
        let width = self.width;
        for walker in self.walkers.values_mut().filter(|walker| walker.is_free()) {
            let x = walker.body(width).at.0;
            if (from.min(to)..=from.max(to)).contains(&x) && walker.sways <= 0. {
                (walker.sways, walker.side) = (SWAYS, (to - from).signum());
            }
        }
    }

    fn rides(&mut self, seconds: f32) -> BTreeMap<String, At> {
        self.stacks.passes(seconds);
        let mut perches = BTreeMap::new();
        for (rider, base) in self.stacks.pairs() {
            let under = self
                .walkers
                .get(&base)
                .filter(|walker| walker.flight.is_none() || self.stacks.rides(&base));
            match under.filter(|_| !self.stacks.is_over(&rider)) {
                Some(walker) => {
                    let (x, y) = walker.body(self.width).at;
                    perches.insert(rider, (x, y - HEAD));
                }
                None => {
                    self.stacks.remove(&rider);
                    if let Some(walker) = self.walkers.get_mut(&rider) {
                        walker.thrown((150., -320.));
                    }
                }
            }
        }
        perches
    }

    fn let_go(&mut self, now: Instant) {
        let Some(held) = self.held.take() else {
            return;
        };
        let speed = held.hand.speed(now);
        match &held.what {
            Grabbed::Walker(id) => {
                if let Some(walker) = self.walkers.get_mut(id).filter(|_| held.lifted) {
                    walker.thrown(speed);
                    if toss::gentle(speed)
                        && let Some(base) = self.whoever_is_under(id)
                    {
                        self.stacks.put(id.clone(), base);
                    }
                }
            }
            Grabbed::Ball(_) => {
                self.ball.speed = if held.lifted {
                    speed
                } else if self.ball.at.0 > self.width / 2. {
                    (-420., -640.)
                } else {
                    (420., -640.)
                };
                (self.rolls, self.touched, self.fun) = (true, true, FUN);
            }
        }
    }

    fn gives(&mut self) {
        if self.treats.len() < TREATS {
            let luck = files::hashed((self.time.to_bits(), self.treats.len())) % 1_000;
            let mut body = Body::new((self.width, STRIP - 18.), CRUMB);
            body.gravity = 1_100.;
            body.speed = (-120. - luck as f32 * 0.7, -330.);
            self.treats.push(Treat {
                body,
                lies: false,
                left: 1.,
            });
        }
    }

    fn is_held(&self, id: &str) -> bool {
        let held = self.held.as_ref();
        held.is_some_and(|held| matches!(&held.what, Grabbed::Walker(who) if who == id))
    }

    fn passes(&mut self, seconds: f32, now: Instant) {
        let room = Room {
            width: self.width,
            top: self.top,
            bottom: STRIP,
            ledges: &[],
        };
        let perches = self.rides(seconds);
        let held = self.held.as_ref().filter(|held| held.lifted);
        let pressed = self.held.as_ref().filter(|held| !held.lifted);
        let mut free = Vec::new();
        for (id, walker) in &mut self.walkers {
            match held.filter(|held| matches!(&held.what, Grabbed::Walker(who) if who == id)) {
                Some(held) => {
                    let pull = held.hand.pull(now);
                    if pull.speed.0.abs() > 60. {
                        walker.left = pull.speed.0 < 0.;
                    }
                    if let Some(flight) = &mut walker.flight {
                        flight.dangles(seconds, held.to, pull, &room);
                    }
                }
                None => {
                    if let Some((flight, on)) = walker.flight.as_mut().zip(perches.get(id)) {
                        flight.rides(seconds, *on);
                    } else {
                        let is_pressed = |held: &Held<Grabbed>| matches!(&held.what, Grabbed::Walker(who) if who == id);
                        if !pressed.is_some_and(is_pressed) {
                            walker.flies(seconds, &room);
                        }
                        free.push(walker);
                    }
                }
            }
        }
        if let Some(Held {
            what: Grabbed::Ball(away),
            to,
            ..
        }) = held
        {
            let was = self.ball.at.0;
            self.ball.at = (to.0 + away.0, to.1 + away.1);
            self.ball.at = self.ball.kept(&room);
            self.ball.turn += (self.ball.at.0 - was) / BALL;
        } else {
            for walker in &mut free {
                if let Some(flight) = &mut walker.flight
                    && flight.body.bumps(&mut self.ball, 140.)
                {
                    (self.rolls, self.touched) = (true, true);
                }
            }
            if self.rolls {
                let toy = TableToy::RubberBall;
                self.rolls = goes(toy, &mut self.ball, &mut 1., seconds, &room);
            }
        }
        while let Some(one) = free.pop() {
            for other in &mut free {
                one.bumps(other, room.width);
            }
        }
        for treat in self.treats.iter_mut().filter(|treat| !treat.lies) {
            if treat.body.moves(seconds, &room).is_some() {
                treat.body.slides(700. * seconds);
                treat.lies = treat.body.speed.0 == 0.;
            }
        }
    }

    fn wishes(&self) -> BTreeMap<String, Wish> {
        let mut wishes = BTreeMap::new();
        let treats = self.treats.iter().enumerate();
        let treats = treats.filter(|(_, treat)| treat.lies);
        let mut wanted = treats
            .map(|(at, treat)| (Wish::Treat(at), treat.body.at.0))
            .collect::<Vec<_>>();
        if self.fun > 0. {
            wanted.extend([0., 30.].map(|behind| (Wish::Ball(behind), self.ball.at.0)));
        }
        for (wish, x) in wanted {
            let free = self.walkers.iter().filter(|(id, walker)| {
                walker.is_free() && !self.is_held(id) && !wishes.contains_key(*id)
            });
            let away = |walker: &Walker| (walker.body(self.width).at.0 - x).abs();
            if let Some((id, _)) = free.min_by(|(_, one), (_, two)| away(one).total_cmp(&away(two)))
            {
                wishes.insert(id.clone(), wish);
            }
        }
        wishes
    }

    fn lives(&mut self, seconds: f32) {
        self.time += seconds;
        self.fun = (self.fun - seconds).max(0.);
        let wishes = self.wishes();
        self.chased = !wishes.is_empty();
        let width = self.width;
        for (id, walker) in &mut self.walkers {
            walker.lives(seconds);
            let Some(wish) = wishes.get(id) else {
                if walker.strolls() {
                    walker.walk(seconds, width);
                }
                continue;
            };
            walker.up = walker.up.max(3.);
            if walker.asleep > 0.2 {
                continue;
            }
            let own = walker.body(width).at.0;
            let (target, behind) = match wish {
                Wish::Treat(at) => (self.treats[*at].body.at.0, 0.),
                Wish::Ball(behind) => (self.ball.at.0, *behind),
            };
            let ahead = target - own;
            let stands = (target - (13. + behind).copysign(ahead) - FIGURE / 2.) / (width - FIGURE);
            let is_there = ahead.abs() < 15.
                || walker.steps(stands.clamp(0., 1.), TROT, seconds, width - FIGURE);
            if !is_there {
                continue;
            }
            walker.left = ahead < 0.;
            match wish {
                Wish::Treat(at) => {
                    let treat = &mut self.treats[*at];
                    treat.left -= seconds / EATS;
                    if treat.left <= 0. {
                        walker.joy = ENJOYS;
                    }
                }
                Wish::Ball(_) => {
                    let close = ahead.abs() < 24. && self.ball.at.1 > STRIP - FIGURE;
                    if close && walker.hop <= 0. && self.held.is_none() {
                        let side = if target < CLOSE {
                            1.
                        } else if target > width - CLOSE {
                            -1.
                        } else {
                            1_f32.copysign(ahead)
                        };
                        let strength = 0.6 + 0.6 * walker.roll();
                        self.ball.speed = (side * 420. * strength, -640. * strength);
                        self.rolls = true;
                        walker.hop = 0.5;
                    }
                }
            }
        }
        self.treats.retain(|treat| treat.left > 0.);
        self.meet(&wishes);
    }

    fn meet(&mut self, wishes: &BTreeMap<String, Wish>) {
        let width = self.width;
        let walkers = self.walkers.iter_mut();
        let mut out = walkers
            .filter(|(id, walker)| {
                walker.strolls() && walker.alone <= 0. && !wishes.contains_key(*id)
            })
            .map(|(_, walker)| walker)
            .collect::<Vec<_>>();
        out.sort_by(|one, two| one.x.total_cmp(&two.x));
        for [one, two] in out.as_chunks_mut::<2>().0 {
            let apart = (two.x - one.x) * (width - FIGURE);
            if (24. ..CLOSE).contains(&apart) {
                (one.left, two.left) = (false, true);
                for walker in [one, two] {
                    walker.hop = HOPS;
                    walker.rest = HOPS + 0.8;
                    walker.alone = 20. + 30. * walker.roll();
                }
            }
        }
    }

    fn plays(&self) -> bool {
        self.held.is_some()
            || self.rolls
            || self.chased
            || self.treats.iter().any(|treat| !treat.lies)
            || self.walkers.values().any(|walker| walker.flight.is_some())
    }

    fn sleeps(&self) -> bool {
        self.walkers.values().all(|walker| walker.asleep >= 1.)
    }

    fn is_above(&self) -> bool {
        let loose = self.treats.iter().map(|treat| &treat.body);
        loose
            .chain([&self.ball])
            .any(|body| body.at.1 < body.radius)
            || self.walkers.values().any(|walker| walker.flight.is_some())
    }

    fn has_loose_ends(&self) -> bool {
        self.rolls || self.held.is_some() || !self.treats.is_empty()
    }

    fn moves(&self) -> bool {
        self.plays() || self.walkers.values().any(|walker| walker.moves(self.time))
    }
}

fn out<'a>(
    hub: &Entity<Hub>,
    desk: &Entity<Desk>,
    cx: &'a App,
) -> impl Iterator<Item = (&'a str, &'a LiveSession)> + use<'a> {
    let hub = hub.read(cx);
    let sight = desk.read(cx).sight(hub);
    let live = hub.live.sessions.iter();
    live.filter(move |session| {
        hub.settings.companions != Companions::Nobody
            && !session.headless
            && sight.has(&session.id, session.cwd.as_deref())
    })
    .take(MOST)
    .map(|session| (session.id.as_str(), session))
}

pub fn are_out(hub: &Entity<Hub>, desk: &Entity<Desk>, cx: &App) -> bool {
    out(hub, desk, cx).next().is_some()
}

pub struct Company {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    yard: Yard,
    strip: Rc<Cell<Point<Pixels>>>,
    strokes: Strokes<String>,
    hand: Hand,
    swept: f32,
    pictures: BTreeMap<String, (Rc<Cell<Shown>>, Entity<Picture>)>,
    clock: Clock,
    quick: motion::Beat,
    beat: motion::Beat,
    breath: motion::Beat,
    runs: bool,
    skips: bool,
    over_page: bool,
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
            yard: Yard::new(),
            strip: Rc::default(),
            strokes: Strokes::default(),
            hand: Hand::default(),
            swept: 0.,
            pictures: BTreeMap::new(),
            clock: Clock::default(),
            quick: motion::Beat::default(),
            beat: motion::Beat::default(),
            breath: motion::Beat::default(),
            runs: false,
            skips: false,
            over_page: false,
            ticking: None,
        }
    }

    fn present<'a>(&self, cx: &'a App) -> BTreeMap<&'a str, &'a LiveSession> {
        out(&self.hub, &self.desk, cx).collect()
    }

    fn is_out(&self, cx: &App) -> bool {
        are_out(&self.hub, &self.desk, cx)
    }

    pub fn stand_over(&mut self, page: bool, cx: &mut Context<Self>) {
        if self.over_page != page {
            self.over_page = page;
            cx.notify();
        }
    }

    fn pace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let goes = window.is_visible() && self.is_out(cx);
        self.ticking = goes.then(|| {
            cx.spawn_in(window, async move |this, cx| {
                while let Ok(true) = this.update_in(cx, |this, window, cx| this.tick(window, cx)) {
                    cx.background_executor().timer(QUIET_FRAME).await;
                }
            })
        });
    }

    fn tick(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if !self.is_out(cx) || cx.reduce_motion() {
            self.ticking = None;
            cx.notify();
            return false;
        }
        if !self.runs {
            self.yard.lives(QUIET_FRAME.as_secs_f32());
            self.run(window, cx);
            self.skips = !self.skips && self.yard.sleeps();
            if !self.skips {
                self.redraw(true, cx.background_executor().now(), cx);
            }
        }
        true
    }

    fn run(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.runs && !cx.reduce_motion() && self.yard.moves() {
            self.runs = true;
            self.wait(window, cx);
        }
    }

    fn wait(&self, window: &Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            this.update(cx, |this, cx| this.frame(window, cx)).ok();
        });
    }

    fn frame(&mut self, window: &Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let plays = self.yard.plays();
        if plays && !self.quick.falls(motion::refresh(window, cx), now) {
            return self.wait(window, cx);
        }
        let calmly = self.beat.falls_calmly(window, cx, now);
        if !plays && !calmly {
            return self.wait(window, cx);
        }
        let mut passed = 0.;
        for seconds in self.clock.steps(now) {
            self.yard.passes(seconds, now);
            passed += seconds;
        }
        self.yard.lives(passed);
        self.runs = !cx.reduce_motion() && window.is_visible() && self.yard.moves();
        self.redraw(calmly, now, cx);
        if self.runs {
            self.wait(window, cx);
        } else {
            self.clock.rest();
        }
    }

    fn redraw(&mut self, calmly: bool, now: Instant, cx: &mut Context<Self>) {
        let breathes = !self.runs || calmly && self.breath.falls(motion::BREATHES, now);
        let yard = &self.yard;
        let mut walkers = yard.walkers.values();
        if !self.runs || yard.has_loose_ends() || walkers.any(|walker| walker.strays(yard.width)) {
            cx.notify();
        }
        for (id, (shown, picture)) in &self.pictures {
            if let Some(walker) = yard.walkers.get(id)
                && (breathes
                    || walker.moves(yard.time)
                    || calmly && walker.activity == Activity::Working)
            {
                shown.set(self.shown(id, walker, shown.get(), false));
                App::notify(cx, picture.entity_id());
            }
        }
    }

    fn shown(&self, id: &str, walker: &Walker, known: Shown, still: bool) -> Shown {
        let rides = self.yard.stacks.rides(&id.to_owned());
        let flight = walker.flight;
        let time = if still { 0. } else { self.yard.time };
        let is_kicking = !rides && flight.is_some_and(|flight| flight.kicks());
        let walks =
            !still && (walker.strolls() && !walker.rests() || self.yard.chased && walker.up >= 3.);
        let hop = (walker.hop * 2. * PI).sin().abs() * (3.5 * motion::vigour()).min(5.);
        let (x, y) = walker.corner(self.yard.width);
        Shown {
            pose: if still {
                Pose::default()
            } else {
                walker.pose(time)
            },
            manner: Manner {
                gait: match flight {
                    Some(flight) => is_kicking.then_some(flight.age * 15.),
                    None => walks.then_some(walker.walked * STRIDE),
                },
                left: walker.left,
                startled: is_kicking,
                dizzy: walker.dazed > 0. || flight.is_some_and(|flight| flight.is_dizzy()),
                happy: rides || walker.joy > 0. || walker.hop > 0.,
                asleep: if still {
                    f32::from(walker.dozes())
                } else {
                    walker.asleep
                },
                waves: walker.waves(time),
                time,
                ..known.manner
            },
            by: if still {
                (0., 0.)
            } else {
                (x - walker.stands.0, y - walker.stands.1 - hop)
            },
            enjoyed: (walker.joy > 0.).then_some(ENJOYS - walker.joy),
            ..known
        }
    }

    fn on_strip(&self, at: Point<Pixels>) -> At {
        let at = at - self.strip.get();
        (f32::from(at.x), f32::from(at.y))
    }

    fn grab(
        &mut self,
        what: Grabbed,
        lifted: bool,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !cx.reduce_motion() {
            let now = cx.background_executor().now();
            let mut held = Held::new(what, self.on_strip(at), now);
            held.lifted = lifted;
            self.yard.held = Some(held);
            self.yard.lift();
            self.run(window, cx);
            cx.notify();
        }
    }

    fn is_kicking(&self, id: &str) -> bool {
        let walker = self.yard.walkers.get(id);
        let walker = walker.filter(|walker| walker.activity != Activity::NeedsYou);
        let flight = walker.and_then(|walker| walker.flight);
        flight.is_some_and(|flight| flight.kicks()) && !self.yard.stacks.rides(&id.to_owned())
    }

    fn sweeps(&mut self, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let (now, x) = (cx.background_executor().now(), f32::from(at.x));
        self.hand.moves((x, 0.), now);
        let from = std::mem::replace(&mut self.swept, x);
        if self.yard.held.is_none()
            && !cx.reduce_motion()
            && self.hand.pull(now).speed.0.abs() > WHOOSH
        {
            self.yard.breeze(from, x);
            self.run(window, cx);
        }
    }

    fn strokes(&mut self, id: &str, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        if self.yard.held.is_none()
            && !cx.reduce_motion()
            && self.strokes.is_stroked(id.to_owned(), f32::from(at.x), now)
            && let Some(walker) = self.yard.walkers.get_mut(id)
            && walker.joy <= 0.
        {
            walker.joy = ENJOYS;
            walker.rest = walker.rest.max(ENJOYS);
            self.run(window, cx);
            cx.notify();
        }
    }

    fn figure(
        &mut self,
        (at, of): (usize, usize),
        session: &LiveSession,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let still = cx.reduce_motion();
        let width = self.yard.width;
        let walker = self.yard.walkers.get_mut(&session.id)?;
        let is_aloft = walker.flight.is_some();
        let (x, y) = if still {
            let share = (at as f32 + 0.5) / of as f32;
            (share * (width - FIGURE), STRIP - FIGURE)
        } else {
            walker.corner(width)
        };
        walker.stands = (x.floor(), y.floor());
        let (left, top) = walker.stands;
        let look = walker.look;
        let known = Shown {
            pet: Pet::of(self.hub.read(cx).settings.companions, look),
            look,
            persona: Persona::of(session.agent, session.model.as_deref()),
            pose: Pose::default(),
            manner: Manner {
                mood: Mood::of_session(session),
                gait: None,
                left: false,
                startled: false,
                dizzy: false,
                happy: false,
                asleep: 0.,
                waves: 0.,
                time: 0.,
            },
            by: (0., 0.),
            enjoyed: None,
        };
        let shown = self.shown(
            &session.id,
            self.yard.walkers.get(&session.id)?,
            known,
            still,
        );
        let (kept, picture) = self.pictures.entry(session.id.clone()).or_insert_with(|| {
            let shown = Rc::new(Cell::new(shown));
            (shown.clone(), cx.new(|_| Picture(shown)))
        });
        let picture = picture.clone();
        if !shown.looks_like(kept.get()) {
            picture.update(cx, |picture, _| picture.0.set(shown));
        }
        let says = format!(
            "{}: {}",
            session.title,
            session.standing().doing.words().text()
        );
        let id = session.id.clone();
        let (grabbed, stroked) = (id.clone(), id.clone());
        Some(
            div()
                .id(SharedString::from(format!("companion-{id}")))
                .named(says.clone())
                .absolute()
                .left(px(left))
                .map(|this| match is_aloft {
                    true => this.block_mouse_except_scroll().top(px(top)),
                    false => this.bottom_0(),
                })
                .size(px(FIGURE))
                .cursor_pointer()
                .tooltip(tip(says))
                .map(|this| {
                    let grabs = cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        let lifted = this.is_kicking(&grabbed);
                        let what = Grabbed::Walker(grabbed.clone());
                        this.grab(what, lifted, event.position, window, cx);
                    });
                    toss::grabbed(this, grabs)
                })
                .on_mouse_move(
                    cx.listener(move |this, event: &MouseMoveEvent, window, cx| {
                        this.strokes(&stroked, event.position, window, cx);
                    }),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.is_kicking(&id) {
                        this.hub.open(Open::Session(id.clone()), cx);
                    }
                }))
                .child(picture),
        )
    }

    fn ball(&self, tones: Tones, cx: &Context<Self>) -> Stateful<Div> {
        let ball = self.yard.ball;
        div()
            .id("pets-ball")
            .named("Ball")
            .absolute()
            .block_mouse_except_scroll()
            .left(px(ball.at.0 - BALL))
            .top(px(ball.at.1 - BALL))
            .size(px(2. * BALL))
            .cursor_pointer()
            .map(|this| {
                let grabs = cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    let (at, ball) = (this.on_strip(event.position), this.yard.ball.at);
                    let away = (ball.0 - at.0, ball.1 - at.1);
                    let lifted = this.yard.rolls;
                    this.grab(Grabbed::Ball(away), lifted, event.position, window, cx);
                });
                toss::grabbed(this, grabs)
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        let mut pen = Pen::new(window, bounds.center(), BALL / 10.);
                        plaything(&mut pen, TableToy::RubberBall, ball.turn, 1., tones);
                    },
                )
                .size_full(),
            )
    }

    fn bowl(&self, ink: &Ink, tones: Tones, cx: &Context<Self>) -> Stateful<Div> {
        div()
            .id("treats")
            .named("Give a treat")
            .absolute()
            .right_0()
            .bottom_0()
            .w(px(BOWL))
            .h(px(STRIP - 1.))
            .cursor_pointer()
            .bg(ink.surface)
            .tooltip(tip("Give a treat"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.yard.gives();
                this.run(window, cx);
                cx.notify();
            }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        let mut pen = Pen::new(window, bounds.origin, 1.);
                        for (x, y) in [(15., 29.), (21., 26.), (27., 28.), (18., 30.), (24., 30.)] {
                            biscuit(&mut pen, (x, y), 1.);
                        }
                        pen.polygon(
                            &[(7., 31.), (35., 31.), (31., 44.), (11., 44.)],
                            tones.shade,
                        );
                        pen.line(&[(7., 31.), (35., 31.)], 2.4, tones.metal);
                    },
                )
                .size_full(),
            )
    }
}

fn biscuit(pen: &mut Pen, (x, y): At, left: f32) {
    let reach = CRUMB * (0.4 + 0.6 * left);
    pen.dot((x, y), reach, rgb(0xC98A4B).into());
    pen.dot(
        (x - reach * 0.3, y - reach * 0.3),
        reach * 0.3,
        rgb(0x7A4B24).into(),
    );
    pen.dot(
        (x + reach * 0.4, y + reach * 0.2),
        reach * 0.25,
        rgb(0x7A4B24).into(),
    );
}

fn pet_with_signs(
    window: &mut Window,
    origin: Point<Pixels>,
    who: (Pet, u64),
    pose: Pose,
    manner: Manner,
    tones: Tones,
) {
    let mut pen = Pen::new(window, origin, FIGURE / 100.);
    pen.pose = pose;
    pets::draw(&mut pen, who, manner);
    let is_dozing = manner.mood == Mood::Dozing;
    if manner.happy || is_dozing && manner.asleep < 1. {
        return;
    }
    if manner.left {
        pen.origin.x -= px(FIGURE * 0.72);
    }
    pen.pose = Pose::default();
    let time = if manner.mood == Mood::Calling && manner.waves == 0. {
        PI / 12.
    } else {
        manner.time
    };
    cast::signs(&mut pen, manner.mood, time, tones);
}

fn character(
    window: &mut Window,
    origin: Point<Pixels>,
    persona: Persona,
    pose: Pose,
    manner: Manner,
    tones: Tones,
) {
    let bobs = match manner.gait {
        Some(gait) if !manner.startled => gait.sin().abs() * 3.,
        _ => 0.,
    };
    let act = Act {
        pose,
        gait: manner.gait,
        face: if manner.startled {
            Face::Startled
        } else if manner.dizzy {
            Face::Dizzy
        } else if manner.happy {
            Face::Happy
        } else {
            Face::Usual
        },
        ..Act::of(persona, manner.mood, manner.time)
    };
    cast::perform(window, origin - point(px(0.), px(bobs)), FIGURE, act, tones);
}

pub fn posing(company: Companions, cx: &App) -> Div {
    let tones = Tones::of(ink(cx), cx.theme().is_dark());
    div().bg(ink(cx).surface).child(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let manner = Manner {
                    mood: Mood::Sipping,
                    gait: None,
                    left: false,
                    startled: false,
                    dizzy: false,
                    happy: false,
                    asleep: 0.,
                    waves: 0.,
                    time: 0.,
                };
                let count = match company {
                    Companions::Nobody => 0,
                    Companions::Characters | Companions::Mixed => 2,
                    _ => 1,
                };
                for order in 0..count {
                    let across = (order as f32 - (count - 1) as f32 / 2.) * FIGURE * 0.9;
                    let middle = f32::from(bounds.size.width) / 2. + across - FIGURE / 2.;
                    let down = f32::from(bounds.size.height) - FIGURE - 4.;
                    let origin = bounds.origin + point(px(middle), px(down));
                    let look = 2 + order * 0x1_0003;
                    if let Some(pet) = Pet::of(company, look) {
                        let mut pen = Pen::new(window, origin, FIGURE / 100.);
                        pets::draw(&mut pen, (pet, look), manner);
                    } else {
                        let persona = [Persona::Opus, Persona::Gemini][order as usize];
                        cast::draw(window, origin, FIGURE, persona, Mood::Thinking, 0., tones);
                    }
                }
            },
        )
        .size_full(),
    )
}

impl Holds for Company {
    fn pull(&mut self, to: Point<Pixels>, cx: &mut Context<Self>) {
        let to = self.on_strip(to);
        if let Some(held) = &mut self.yard.held {
            let was_lifted = held.lifted;
            held.pulled(to, cx.background_executor().now());
            if !was_lifted {
                self.yard.lift();
            }
        }
        cx.notify();
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        self.yard.let_go(cx.background_executor().now());
        cx.notify();
    }
}

impl Render for Company {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let still = cx.reduce_motion();
        let tones = Tones::of(ink, cx.theme().is_dark());
        let kept = if still { 0. } else { BOWL };
        let width = f32::from(window.viewport_size().width).max(FIGURE * 2. + kept) - kept;
        let present = self.present(cx);
        self.yard
            .follow(&present, width, -f32::from(self.strip.get().y));
        let sessions = present.into_values().cloned().collect::<Vec<_>>();
        if still {
            self.yard.settle();
        }
        self.run(window, cx);
        self.pictures
            .retain(|id, _| self.yard.walkers.contains_key(id));
        let (mut grounded, mut flying) = (Vec::new(), Vec::new());
        for (at, session) in sessions.iter().enumerate() {
            let figure = self.figure((at, sessions.len()), session, cx);
            let walker = self.yard.walkers.get(&session.id);
            if walker.is_some_and(|walker| walker.flight.is_some()) {
                flying.extend(figure);
            } else {
                grounded.extend(figure);
            }
        }
        let treats = self.yard.treats.iter();
        let treats = treats.map(|treat| (treat.body.at, treat.left));
        let treats = treats.collect::<Vec<_>>();
        let strip = self.strip.clone();
        let loose = div()
            .absolute()
            .top_0()
            .size_full()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        let mut pen = Pen::new(window, bounds.origin, 1.);
                        for (at, left) in treats {
                            biscuit(&mut pen, at, left);
                        }
                    },
                )
                .size_full(),
            )
            .when(!still, |this| this.child(self.ball(tones, cx)))
            .children(flying);
        let is_lifted = self.yard.held.as_ref().map(|held| held.lifted);
        div()
            .id("companions")
            .relative()
            .w_full()
            .h(px(STRIP))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                this.sweeps(event.position, window, cx);
            }))
            .child(
                div()
                    .relative()
                    .size_full()
                    .overflow_hidden()
                    .bg(ink.surface)
                    .border_t_1()
                    .border_color(ink.outline)
                    .children(grounded)
                    .when(!still, |this| this.child(self.bowl(ink, tones, cx))),
            )
            .child(
                canvas(
                    move |bounds, _, _| strip.set(bounds.origin),
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .size_full(),
            )
            .child(if self.over_page && self.yard.is_above() {
                deferred(loose).beyond_window().into_any_element()
            } else {
                loose.into_any_element()
            })
            .children(is_lifted.map(|is_lifted| toss::listening(is_lifted, cx.entity())))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::HubEvent;
    use crate::ui::saying::tests::live;
    use crate::ui::session::tests::Told;
    use gpui_kit::base::TextSelection;
    use gpui_kit::component::text::TextView;
    use gpui_kit::component::v_flex;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::prelude::v1::test;

    struct Page(Entity<Company>);

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let words = "Plums ripen late this year\n\nPears came early\n\nApples are still green";
            v_flex()
                .size_full()
                .child(
                    div()
                        .flex_1()
                        .child(TextView::markdown("words", words).selectable(true)),
                )
                .child(self.0.clone())
        }
    }

    fn middle_of_pear(company: &Company, _: &App) -> Point<Pixels> {
        let (x, y) = company.yard.walkers["pear"].body(company.yard.width).at;
        company.strip.get() + point(px(x), px(y))
    }
    #[gpui_kit::test]
    fn dragging_one_over_text_leaves_it_and_the_focus_alone(cx: &mut TestAppContext) {
        let mut told = Told::new("pets-drag", cx);
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, _| {
            hub.settings.companions = Companions::Bears;
            hub.live.sessions = vec![live("pear", Activity::NeedsYou, 0)];
        });
        let company = told.cx.update(|window, cx| {
            let desk = cx.new(|_| Desk::new(hub.clone()));
            cx.new(|cx| Company::new(desk, window, cx))
        });
        let page = told.cx.new(|_| Page(company.clone()));
        told.show(&page);
        let (left, none) = (MouseButton::Left, Modifiers::none());
        let selected = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                TextSelection::selected_text(window, cx)
            })
        };
        let drags = |cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>| {
            cx.simulate_mouse_down(from, left, none);
            for step in 1..=10 {
                cx.executor().advance_clock(Duration::from_millis(16));
                let at = from + (to - from) * (step as f32 / 10.);
                cx.simulate_mouse_move(at, Some(left), none);
                cx.run_until_parked();
            }
        };
        let figure = |cx: &mut VisualTestContext| company.read_with(cx, middle_of_pear);
        let focused = |cx: &mut VisualTestContext| cx.update(|window, cx| window.focused(cx));
        let (start, middle) = (point(px(2.), px(4.)), point(px(300.), px(60.)));
        told.cx.simulate_click(middle, none);
        assert_eq!(selected(told.cx), "");

        let focus = focused(told.cx);
        let from = figure(told.cx);
        drags(told.cx, from, middle);
        company.read_with(told.cx, |company, _| {
            assert!(company.yard.held.as_ref().unwrap().lifted);
            assert!(company.yard.walkers["pear"].flight.is_some());
        });
        assert_eq!(selected(told.cx), "");
        told.cx.simulate_mouse_up(middle, left, none);
        assert!(company.read_with(told.cx, |company, _| company.yard.held.is_none()));
        assert_eq!(selected(told.cx), "");
        assert_eq!(focused(told.cx), focus);

        drags(told.cx, start, middle);
        told.cx.simulate_mouse_up(middle, left, none);
        let text = selected(told.cx);
        assert!(!text.is_empty());
        let flies = |cx: &mut VisualTestContext| {
            company.read_with(cx, |company, _| {
                company.yard.walkers["pear"].flight.is_some()
            })
        };
        for _ in 0..800 {
            told.cx.executor().advance_clock(Duration::from_millis(16));
            told.cx.update(|window, cx| window.simulate_next_frame(cx));
            told.cx.run_until_parked();
        }
        assert!(!flies(told.cx));
        let from = figure(told.cx);
        drags(told.cx, from, middle);
        told.cx.simulate_mouse_up(middle, left, none);
        assert_eq!(selected(told.cx), text);
        assert!(flies(told.cx));
        drop((company, page, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn a_click_on_one_opens_its_session(cx: &mut TestAppContext) {
        let mut told = Told::new("pets-click", cx);
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, _| {
            hub.settings.companions = Companions::Bears;
            hub.live.sessions = vec![live("pear", Activity::NeedsYou, 0)];
        });
        let company = told.cx.update(|window, cx| {
            let desk = cx.new(|_| Desk::new(hub.clone()));
            cx.new(|cx| Company::new(desk, window, cx))
        });
        told.show(&company);
        let opened = Rc::new(Cell::new(0));
        let counts = opened.clone();
        let _subscription = told.cx.update(|_, cx| {
            cx.subscribe(&hub, move |_, event: &HubEvent, _| {
                if matches!(event, HubEvent::Open(Open::Session(id)) if id == "pear") {
                    counts.set(counts.get() + 1);
                }
            })
        });
        let at = company.read_with(told.cx, middle_of_pear);

        told.cx.simulate_click(at, Modifiers::none());
        told.cx.run_until_parked();
        assert_eq!(opened.get(), 1);
        assert!(company.read_with(told.cx, |company, _| company.yard.held.is_none()));
        drop((company, hub));
        told.end();
    }

    #[test]
    fn only_what_is_above_the_strip_is_drawn_over_a_page() {
        let mut yard = yard(&[("a", 0.5, Activity::NeedsYou)]);
        assert!(!yard.is_above());
        yard.ball.at.1 = -30.;
        assert!(yard.is_above());
        yard.ball.at.1 = STRIP - BALL;
        let walker = yard.walkers.get_mut("a").unwrap();
        walker.lifted((400., -200.), 900.);
        assert!(yard.is_above());
    }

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
            (5_200., 0.),
            (-3_600., -3_700.),
            (200., 5_200.),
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

    fn yard(activities: &[(&str, f32, Activity)]) -> Yard {
        let mut yard = Yard::new();
        (yard.width, yard.top) = (900., -600.);
        for (id, x, activity) in activities {
            let mut walker = Walker::new(id);
            (walker.x, walker.activity, walker.rest) = (*x, *activity, 1_000.);
            walker.asleep = f32::from(walker.dozes());
            yard.walkers.insert((*id).to_owned(), walker);
        }
        yard.ball.at = (888., STRIP - BALL);
        yard
    }

    fn until_quiet(yard: &mut Yard, mut each: impl FnMut(&Yard)) {
        let now = Instant::now();
        let mut frames = 0;
        while yard.moves() {
            for _ in 0..4 {
                yard.passes(1. / 240., now);
            }
            yard.lives(4. / 240.);
            each(yard);
            frames += 1;
            assert!(frames < 60 * 40, "it never rests");
        }
    }

    #[test]
    fn a_walk_covers_the_same_way_at_every_refresh_rate() {
        let walked = |rate: u32| {
            let mut yard = yard(&[("a", 0.1, Activity::Working)]);
            let walker = yard.walkers.get_mut("a").unwrap();
            (walker.rest, walker.goal) = (0., 0.9);
            for _ in 0..rate * 3 {
                yard.lives(1. / rate as f32);
            }
            yard.walkers["a"].corner(yard.width).0
        };
        let at = [60, 180, 240].map(walked);
        assert!(at[0] > 0.1 * (900. - FIGURE) + 2. * SPEED, "{at:?}");
        assert!(at.iter().all(|one| (one - at[0]).abs() < 0.1), "{at:?}");
    }

    #[gpui_kit::test]
    fn one_that_walks_is_drawn_without_the_others(cx: &mut TestAppContext) {
        let mut told = Told::new("pets-alone", cx);
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, _| {
            hub.settings.companions = Companions::Characters;
            hub.live.sessions = vec![
                live("pear", Activity::Working, 0),
                live("plum", Activity::Idle, 0),
                live("fig", Activity::Idle, 0),
            ];
        });
        let company = told.cx.update(|window, cx| {
            let desk = cx.new(|_| Desk::new(hub.clone()));
            cx.new(|cx| Company::new(desk, window, cx))
        });
        told.show(&company);
        company.update(told.cx, |company, _| {
            let walker = company.yard.walkers.get_mut("pear").unwrap();
            (walker.x, walker.goal, walker.rest) = (0.2, 0.8, 0.);
        });
        let frame = |told: &mut Told| {
            told.cx.executor().advance_clock(Duration::from_millis(17));
            told.cx.update(|window, cx| {
                window.reset_layout_stats();
                window.simulate_next_frame(cx);
            });
            told.cx.run_until_parked();
            told.cx
                .update(|window, _| window.layout_stats().views_built)
        };
        for _ in 0..30 {
            frame(&mut told);
        }
        let before = company.read_with(told.cx, |company, _| company.yard.walkers["pear"].x);
        let built = [0; 24].map(|_| frame(&mut told));
        let after = company.read_with(told.cx, |company, _| company.yard.walkers["pear"].x);
        assert!(after > before);
        let alone = built.iter().filter(|built| **built == 1).count();
        assert!(alone >= 6, "{built:?}");
        drop((company, hub));
        told.end();
    }

    #[test]
    fn those_who_sleep_or_stand_need_no_frames() {
        let quiet = yard(&[
            ("a", 0.2, Activity::Idle),
            ("b", 0.5, Activity::Finished),
            ("c", 0.8, Activity::Working),
        ]);
        assert!(!quiet.moves());
        let mut walks = yard(&[("a", 0.2, Activity::Working)]);
        walks.walkers.get_mut("a").unwrap().rest = 0.;
        assert!(walks.moves());
    }

    #[test]
    fn a_treat_is_eaten_by_the_nearest_who_then_sleeps_again() {
        let mut yard = yard(&[
            ("near", 0.6, Activity::Idle),
            ("far", 0.1, Activity::Idle),
            ("asks", 0.8, Activity::NeedsYou),
        ]);
        yard.time = 2.;
        yard.gives();
        let (mut woke, mut enjoyed) = (Vec::new(), Vec::new());
        for _ in 0..60 * 30 {
            for _ in 0..4 {
                yard.passes(1. / 240., Instant::now());
            }
            yard.lives(4. / 240.);
            for (id, walker) in &yard.walkers {
                if walker.asleep < 0.5 && !woke.contains(id) {
                    woke.push(id.clone());
                }
                if walker.joy > 0. && !enjoyed.contains(id) {
                    enjoyed.push(id.clone());
                }
            }
        }
        assert_eq!(
            (woke, enjoyed),
            (vec!["asks".into(), "near".into()], vec!["near".to_owned()])
        );
        assert!(yard.treats.is_empty());
        assert_eq!(yard.walkers["near"].asleep, 1.);
        assert_eq!(yard.walkers["asks"].x, 0.8);
    }

    #[test]
    fn a_ball_is_chased_for_a_while_and_then_everyone_rests() {
        let mut yard = yard(&[("a", 0.7, Activity::Idle), ("b", 0.4, Activity::Working)]);
        yard.held = Some(Held::new(
            Grabbed::Ball((0., 0.)),
            (888., 38.),
            Instant::now(),
        ));
        yard.let_go(Instant::now());
        assert!(yard.rolls);
        let mut batted = false;
        until_quiet(&mut yard, |yard| {
            batted |= yard.walkers.values().any(|walker| walker.hop > 0.);
            let (x, y) = yard.ball.at;
            assert!((BALL..=900. - BALL).contains(&x) && y <= STRIP - BALL + 0.01);
        });
        assert!(batted && !yard.rolls);
        yard.lives(4.);
        until_quiet(&mut yard, |_| ());
        assert_eq!(yard.walkers["a"].asleep, 1.);
    }

    #[test]
    fn two_who_meet_while_walking_play_once() {
        let mut yard = yard(&[
            ("a", 0.5, Activity::Working),
            ("b", 0.54, Activity::Working),
        ]);
        yard.lives(0.1);
        assert!(yard.walkers.values().all(|walker| walker.hop == 0.));
        for walker in yard.walkers.values_mut() {
            walker.alone = 0.;
        }
        yard.lives(0.1);
        assert!(yard.walkers.values().all(|walker| walker.hop == HOPS));
        assert!(!yard.walkers["a"].left && yard.walkers["b"].left);
        until_quiet(&mut yard, |_| ());
        yard.lives(0.1);
        assert!(yard.walkers.values().all(|walker| walker.hop == 0.));
    }

    #[test]
    fn one_put_on_another_rides_a_while_but_never_on_one_that_needs_you() {
        for (under, rides) in [(Activity::Working, true), (Activity::NeedsYou, false)] {
            let mut yard = yard(&[("a", 0.2, Activity::Working), ("b", 0.6, under)]);
            let now = Instant::now();
            let (x, y) = yard.walkers["b"].body(yard.width).at;
            let mut held = Held::new(Grabbed::Walker("a".to_owned()), (x, y), now);
            held.lifted = true;
            yard.held = Some(held);
            yard.lift();
            let flight = yard.walkers.get_mut("a").unwrap().flight.as_mut();
            flight.unwrap().body.at = (x, y - HEAD);
            yard.let_go(now);
            assert_eq!(yard.stacks.rides(&"a".to_owned()), rides);
            until_quiet(&mut yard, |_| ());
            assert!(yard.walkers["a"].flight.is_none());
            assert!(!yard.stacks.rides(&"a".to_owned()));
        }
    }

    #[test]
    fn a_quick_pointer_sways_those_it_passes() {
        let mut yard = yard(&[
            ("a", 0.2, Activity::Working),
            ("b", 0.4, Activity::NeedsYou),
            ("c", 0.9, Activity::Working),
        ]);
        yard.breeze(50., 500.);
        let sways = |yard: &Yard| yard.walkers.values().map(|one| one.sways > 0.).collect();
        let swayed: Vec<_> = sways(&yard);
        assert_eq!(swayed, [true, false, false]);
        until_quiet(&mut yard, |_| ());
        let swayed: Vec<_> = sways(&yard);
        assert_eq!(swayed, [false; 3]);
    }

    #[test]
    fn every_kind_of_pet_can_be_chosen_and_turns_up_among_all_pets() {
        let chosen = Companions::CHOICES.map(|(_, company)| Pet::of(company, 0));
        assert!(Pet::ALL.iter().all(|pet| chosen.contains(&Some(*pet))));
        let mixed = (0..6).map(|look| Pet::of(Companions::Mixed, look).unwrap());
        assert_eq!(mixed.collect::<Vec<_>>(), Pet::ALL);
    }

    #[test]
    fn whoever_carried_one_that_ended_takes_another_at_once() {
        let mut yard = yard(&[("a", 0.5, Activity::Working), ("b", 0.2, Activity::Working)]);
        yard.stacks.put("b".to_owned(), "a".to_owned());
        let session = live("a", Activity::Working, 0);
        yard.follow(&BTreeMap::from([("a", &session)]), 900., -600.);
        assert!(yard.stacks.takes(&"a".to_owned()));
    }

    #[test]
    fn one_that_needs_you_waves_now_and_then() {
        let mut walker = Walker::new("a");
        walker.activity = Activity::NeedsYou;
        let waves = (0..400).map(|step| walker.waves(step as f32 / 100.));
        let waves = waves.collect::<Vec<_>>();
        assert!(waves.iter().all(|wave| (0. ..=1.).contains(wave)));
        assert!(waves[80] > 0.99 && waves[200..].iter().all(|wave| *wave == 0.));
    }
}
