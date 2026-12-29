use super::cast::{Act, At, Face, Persona, Pose, mixed};
use super::motion;
use super::table::drawn::{BUBBLE, Painting, Stirs};
use super::toss::{
    Body, Clock, Flight, Hand, Held, Ledge, Room, SPRINGS, Stacks, Strokes, gentle, length,
};
use crate::files;
use crate::seats::Mood;
use crate::settings::TableToy;
use gpui_kit::*;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::PI;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub const BALL: f32 = 9.;
pub const FIGURE: f32 = 112.;
const BESIDE: f32 = 102.;
const REACH: f32 = 38.;
const HARD: f32 = 260.;
const NEAR: f32 = 260.;
const RETURNS: f32 = 0.75;
const ASLEEP: u32 = 5;
const EASES: f32 = 0.45;
const WALKS: f32 = 1.3;
const HANDS_OVER: f32 = 0.9;
const BRINGS: f32 = 1.1;
const WAITS: f32 = 0.7;
const LANDS: f32 = 0.7;
const LEAVES: f32 = 1.4;
const WAVES_EVERY: Duration = Duration::from_secs(4);
const CURL: f32 = 1. / 230.;
const BLENDS: f32 = 0.14;
const LEAPS: f32 = 16.;
const LAGS: Duration = Duration::from_millis(65);
const HOPS_UP: f32 = 0.16;
const WHOOSH: f32 = 1_700.;
const KNOCKS: f32 = 0.9;
const HEARD: f32 = 340.;
const SPREADS: f32 = 1_800.;

fn seconds(length: f32) -> Duration {
    Duration::from_secs_f32(length)
}

#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub key: u64,
    pub at: At,
    pub mood: Mood,
}

#[derive(Default)]
pub struct Stage {
    pub origin: Point<Pixels>,
    pub width: f32,
    pub bottom: f32,
    pub places: Vec<(f32, f32)>,
    pub spots: Vec<Spot>,
    pub ledges: Vec<Ledge>,
}

impl Stage {
    pub fn on_stage(&self, at: Point<Pixels>) -> At {
        let at = at - self.origin;
        (f32::from(at.x), f32::from(at.y))
    }

    pub fn clear(&mut self) {
        self.bottom = 0.;
        self.places.clear();
        self.spots.clear();
        self.ledges.clear();
    }

    pub fn spot(&self, key: u64) -> Option<&Spot> {
        self.spots.iter().find(|spot| spot.key == key)
    }

    fn asks(&self, key: u64) -> bool {
        let spot = self.spot(key);
        spot.is_none_or(|spot| spot.mood == Mood::Calling)
    }

    fn room(&self) -> Room<'_> {
        Room {
            width: self.width,
            top: 0.,
            bottom: self.bottom,
            ledges: &self.ledges,
        }
    }

    fn place_of(&self, body: &Body) -> Room<'_> {
        let (over, under) = (body.at.1 - body.radius, body.at.1 + body.radius);
        let mut places = self.places.iter();
        match places.find(|(_, bottom)| under <= bottom + 0.5) {
            Some(&(top, bottom)) => Room {
                top: top.min(over.max(0.)),
                bottom,
                ..self.room()
            },
            None => self.room(),
        }
    }

    fn down(&self, spot: &Spot) -> f32 {
        let stands = spot.at.1 + FIGURE * 0.45;
        let mut places = self.places.iter();
        let floor = places.find(|(top, floor)| (*top..=*floor).contains(&stands));
        floor.map_or(0., |(_, floor)| floor - stands)
    }

    fn under(&self, at: At) -> Option<&Spot> {
        let mut spots = self.spots.iter();
        spots.find(|spot| (spot.at.0 - at.0).abs() < 44. && (spot.at.1 - at.1).abs() < 56.)
    }
}

#[derive(Clone)]
pub struct Figure {
    pub persona: Persona,
    pub mood: Mood,
    pub phase: f32,
    pub helpers: Vec<Persona>,
}

impl Figure {
    fn is_at_it(&self) -> bool {
        self.mood.busy() && self.mood != Mood::Calling || !self.helpers.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Reaction {
    Greets,
    Jolts(f32),
    Bats,
    Cheers,
    Joins,
    Ducks,
    Heads,
    Pats,
    Settles,
    Enjoys,
    Looks(f32),
    Nods(f32),
    Stretches,
    Sips,
    Snores,
    Waves,
    Toasts,
    Sways(f32),
    Reels,
    Carries,
}

impl Reaction {
    fn lasts(self, mood: Mood) -> f32 {
        match self {
            Self::Greets if mood == Mood::Dozing => 1.6,
            Self::Greets | Self::Joins if mood == Mood::Sipping => 1.,
            Self::Greets => 0.4,
            Self::Joins | Self::Ducks => 0.8,
            Self::Jolts(_) => 0.9,
            Self::Bats | Self::Heads | Self::Pats => 0.6,
            Self::Cheers => 2.,
            Self::Settles => 0.5,
            Self::Enjoys => 1.6,
            Self::Looks(_) | Self::Stretches | Self::Sips => 1.9,
            Self::Nods(_) => 1.1,
            Self::Snores => 2.6,
            Self::Waves => 1.8,
            Self::Toasts => 2.4,
            Self::Sways(_) | Self::Carries => 0.9,
            Self::Reels => 2.4,
        }
    }

    fn is_small(self) -> bool {
        matches!(
            self,
            Self::Looks(_)
                | Self::Nods(_)
                | Self::Stretches
                | Self::Sips
                | Self::Snores
                | Self::Waves
        )
    }

    fn is_gust(self) -> bool {
        matches!(self, Self::Sways(_))
    }

    fn is_struck(self) -> bool {
        matches!(
            self,
            Self::Jolts(_)
                | Self::Bats
                | Self::Cheers
                | Self::Ducks
                | Self::Heads
                | Self::Pats
                | Self::Reels
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moved {
    pub by: At,
    pub turn: f32,
    pub squash: f32,
    pub raised: f32,
    pub face: Face,
    pub glance: At,
    pub spin: f32,
    pub trail: At,
    pub gait: Option<f32>,
    pub floor: Option<f32>,
    pub confetti: Option<f32>,
    pub hearts: Option<f32>,
}

impl Moved {
    fn towards(self, to: Self, share: f32) -> Self {
        let part = |of: fn(&Self) -> f32| of(&self) + (of(&to) - of(&self)) * share;
        Self {
            by: mixed(self.by, to.by, share),
            turn: part(|one| one.turn),
            squash: part(|one| one.squash),
            raised: part(|one| one.raised),
            spin: part(|one| one.spin),
            glance: mixed(self.glance, to.glance, share),
            ..to
        }
    }
}

fn moved(reaction: Reaction, mood: Mood, time: f32) -> Moved {
    let share = time / reaction.lasts(mood);
    if !(0. ..1.).contains(&share) {
        return Moved::default();
    }
    let still = Moved::default();
    let bow = (share * PI).sin().max(0.);
    let raised = bow.sqrt();
    let hops = |height: f32, times: f32| {
        let up = (share * times * PI).sin().abs();
        Moved {
            by: (0., -up * height * motion::vigour()),
            squash: (0.25 - up).max(0.) * 0.3 * raised,
            ..still
        }
    };
    let startled = if time < 0.6 {
        Face::Startled
    } else {
        Face::Usual
    };
    match reaction {
        Reaction::Greets if mood == Mood::Dozing => Moved {
            face: Face::Peeking,
            ..still
        },
        Reaction::Greets | Reaction::Joins if mood == Mood::Sipping => Moved { raised, ..still },
        Reaction::Greets => hops(5., 1.),
        Reaction::Joins => Moved {
            raised: raised * 0.7,
            ..hops(6., 2.)
        },
        Reaction::Jolts(side) => Moved {
            turn: side * 0.24 * (time * 15.).cos() * (-4.5 * time).exp() * (1. - share),
            face: startled,
            ..still
        },
        Reaction::Ducks => Moved {
            squash: 0.26 * (3. * bow).min(1.),
            face: startled,
            glance: (0., -3. * bow),
            ..still
        },
        Reaction::Bats => Moved {
            raised,
            ..hops(16., 1.)
        },
        Reaction::Heads => hops(20., 1.),
        Reaction::Pats => Moved {
            raised,
            squash: -0.07 * bow,
            glance: (0., -3. * bow),
            ..still
        },
        Reaction::Cheers => Moved {
            raised,
            spin: smooth(share),
            confetti: Some(time),
            ..hops(11., 4.)
        },
        Reaction::Toasts => Moved {
            raised,
            face: Face::Happy,
            ..hops(9., 4.)
        },
        Reaction::Settles => Moved {
            squash: 0.13 * (time * 24.).cos() * (-7. * time).exp() * (1. - share),
            ..still
        },
        Reaction::Enjoys => Moved {
            turn: (time * 6.).sin() * 0.05 * bow,
            squash: 0.04 * bow,
            face: Face::Happy,
            spin: smooth(share),
            hearts: Some(time),
            ..still
        },
        Reaction::Looks(side) => {
            let over = side * (share * 2. * PI).sin();
            let over = over.signum() * (over.abs() * 2.4).min(1.);
            Moved {
                turn: over * 0.035,
                glance: (over * 3.4, 0.),
                ..still
            }
        }
        Reaction::Nods(side) => Moved {
            turn: side * 0.06 * raised,
            squash: 0.08 * (share * 3. * PI).sin().max(0.),
            glance: (side * 3.2 * raised, 0.),
            ..still
        },
        Reaction::Stretches => Moved {
            raised: (bow * 1.6).min(1.),
            squash: -0.08 * (bow * 1.6).min(1.),
            turn: (share * 2. * PI).sin() * 0.03,
            face: if (0.2..0.75).contains(&share) {
                Face::Yawning
            } else {
                Face::Usual
            },
            ..still
        },
        Reaction::Sips => Moved {
            raised: (bow * 1.8).min(1.),
            ..still
        },
        Reaction::Snores => Moved {
            squash: -0.045 * (share * 2. * PI).sin(),
            ..still
        },
        Reaction::Waves => hops(8., 3.),
        Reaction::Sways(side) => Moved {
            turn: side * 0.26 * (time * 8.).sin() * (-2.6 * time).exp() * (1. - share),
            glance: (side * 3. * bow, 0.),
            ..still
        },
        Reaction::Reels => {
            let shakes = smooth((share - 0.65) / 0.1);
            let reels = (time * 5.).sin() * 0.13 * (time * 5.).min(1.);
            let clears = (time * 34.).sin() * 0.3 * (1. - share);
            Moved {
                turn: reels + (clears - reels) * shakes,
                squash: 0.05 * (time * 7.).sin() * (1. - share),
                face: if shakes < 0.5 {
                    Face::Dizzy
                } else {
                    Face::Usual
                },
                ..still
            }
        }
        Reaction::Carries => Moved {
            squash: 0.2 * (time * 9.).sin() * (-3. * time).exp() * (1. - share),
            glance: (0., -3.4 * raised),
            face: startled,
            ..still
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Errand {
    Arrives(f32),
    Brings(At),
    Returns(At),
}

impl Errand {
    fn lasts(self) -> f32 {
        match self {
            Self::Arrives(_) => WALKS + HANDS_OVER,
            Self::Brings(_) => 2. * BRINGS + WAITS,
            Self::Returns(_) => LANDS,
        }
    }
}

fn smooth(share: f32) -> f32 {
    let share = share.clamp(0., 1.);
    share * share * (3. - 2. * share)
}

fn walked((x, down): At, left: f32, time: f32) -> Moved {
    let off = smooth(left / HOPS_UP);
    let walks = f32::from(off >= 1. && left < 0.99);
    let steps = (time * 11.).sin();
    Moved {
        by: (
            x * left,
            down * off - (off * PI).sin() * 34. - steps.abs() * 4. * walks,
        ),
        turn: steps * 0.05 * walks,
        gait: (off > 0.).then_some(if walks > 0. { time * 11. } else { 0. }),
        floor: (off >= 1.).then_some(down),
        ..Moved::default()
    }
}

#[derive(Clone, Copy)]
pub enum Grabbed {
    Toy(At),
    Figure(u64),
}

pub struct Leaving {
    pub figure: Figure,
    pub at: At,
    drop: f32,
    since: Instant,
}

impl Leaving {
    pub fn passed(&self, now: Instant) -> f32 {
        (now - self.since).as_secs_f32() / LEAVES
    }

    pub fn walks(&self, side: f32, now: Instant) -> Moved {
        let passed = self.passed(now).clamp(0., 1.);
        walked((side * 260., self.drop), passed, passed * LEAVES)
    }
}

pub struct Picked(pub TableToy);

impl EventEmitter<Picked> for Play {}

pub struct Opens(pub u64);

impl EventEmitter<Opens> for Play {}

#[derive(Default)]
pub struct Play {
    pub stage: Rc<RefCell<Stage>>,
    pub held: Option<Held<Grabbed>>,
    pub gaze: Option<(At, f32)>,
    pub time: f32,
    pub lively: bool,
    pub figures: BTreeMap<u64, Figure>,
    pub heads: BTreeSet<u64>,
    pub paintings: Vec<Entity<Painting>>,
    pub above: Option<EntityId>,
    pub left: Vec<Leaving>,
    pub choosing: bool,
    pub side: f32,
    toy: TableToy,
    pointer: Option<At>,
    ball: Option<Body>,
    rolls: bool,
    touched: bool,
    thrown_from: At,
    returned: bool,
    returns: usize,
    reactions: BTreeMap<u64, (Reaction, Instant)>,
    errands: BTreeMap<u64, (Errand, Instant)>,
    aloft: BTreeMap<u64, Flight>,
    moods: BTreeMap<u64, Mood>,
    turns: BTreeMap<u64, (Mood, Mood, Instant)>,
    blends: BTreeMap<u64, (Moved, Instant)>,
    stacks: Stacks<u64>,
    carriers: BTreeSet<u64>,
    dizzy: BTreeSet<u64>,
    knocked: Option<(At, Instant)>,
    hand: Hand,
    seen: Option<Instant>,
    tables: Option<Vec<Vec<u64>>>,
    places: BTreeMap<u64, At>,
    slides: BTreeMap<u64, (f32, Instant)>,
    reseated: bool,
    strokes: Strokes<u64>,
    clock: Clock,
    quick: motion::Beat,
    beat: motion::Beat,
    breath: motion::Beat,
    runs: bool,
    luck: u64,
    next_idle: Option<Instant>,
    waved: Option<Instant>,
    toasts: Vec<(Vec<u64>, Instant)>,
}

impl Play {
    pub fn stop(&mut self) {
        *self = Self {
            stage: self.stage.clone(),
            toy: self.toy,
            above: self.above,
            runs: self.runs,
            ..Self::default()
        };
    }

    pub fn run(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.runs, true) {
            self.wait(window, cx);
        }
    }

    pub fn runs(&self) -> bool {
        self.runs
    }

    fn wait(&self, window: &Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            this.update(cx, |this, cx| this.frame(window, cx)).ok();
        });
    }

    fn frame(&mut self, window: &Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let travels = self.travels();
        if travels && !self.quick.falls(motion::refresh(window, cx), now) {
            return self.wait(window, cx);
        }
        let calmly = self.beat.falls_calmly(window, cx, now);
        if !travels && !calmly {
            return self.wait(window, cx);
        }
        let (floated, was_looking, carried) = (self.floats(), self.is_looking(), self.carries());
        let knocked = self.knocked.is_some();
        let mut travelled = self.travellers().collect::<BTreeSet<_>>();
        let acted = self.reactions.keys().chain(self.turns.keys()).copied();
        let acted = acted.collect::<BTreeSet<_>>();
        self.runs = !cx.reduce_motion() && self.goes_on(now) && window.is_visible();
        if let Some(above) = self.above.filter(|_| floated || self.floats()) {
            App::notify(cx, above);
        }
        travelled.extend(self.travellers());
        let carriers = self.stacks.pairs().into_iter().map(|(_, base)| base);
        let carriers = carriers.collect::<BTreeSet<_>>();
        travelled.extend(&carriers);
        travelled.extend(std::mem::replace(&mut self.carriers, carriers));
        let breathes = !self.runs || calmly && self.breath.falls(motion::BREATHES, now);
        let all = breathes || calmly && (was_looking || self.is_looking());
        for painting in &self.paintings {
            let is_due = match painting.read(cx).stirs {
                Stirs::Never => false,
                Stirs::Slowly => breathes,
                Stirs::With(key) => {
                    all || travelled.contains(&key)
                        || calmly && (acted.contains(&key) || self.stirs(key))
                }
                Stirs::WhenCarried => carried || self.carries() || !self.runs,
                Stirs::WhenKnocked => knocked || self.knocked.is_some(),
            };
            if is_due {
                App::notify(cx, painting.entity_id());
            }
        }
        if self.runs {
            self.wait(window, cx);
        }
    }

    fn stirs(&self, key: u64) -> bool {
        self.reactions.contains_key(&key)
            || self.turns.contains_key(&key)
            || self
                .figures
                .get(&key)
                .is_some_and(|figure| figure.is_at_it())
    }

    fn carries(&self) -> bool {
        !self.errands.is_empty()
            || !self.turns.is_empty()
            || !self.slides.is_empty()
            || !self.aloft.is_empty()
            || self.knocked.is_some()
            || self.reactions.values().any(|(one, _)| one.is_gust())
    }

    fn is_looking(&self) -> bool {
        match (self.target(), self.gaze) {
            (Some(target), Some((at, drawn))) => {
                drawn < 0.98 || length((target.0 - at.0, target.1 - at.1)) > 1.
            }
            (target, gaze) => target.is_some() || gaze.is_some(),
        }
    }

    fn floats(&self) -> bool {
        self.rolls
            || self.held.is_some()
            || !self.aloft.is_empty()
            || !self.left.is_empty()
            || self.returning().next().is_some()
    }

    fn travels(&self) -> bool {
        self.floats() || self.travellers().next().is_some()
    }

    fn travellers(&self) -> impl Iterator<Item = u64> {
        let walking = self.errands.keys().chain(self.slides.keys());
        walking.chain(self.aloft.keys()).copied()
    }

    fn is_quick(&self) -> bool {
        self.rolls
            || self.held.is_some()
            || self.is_looking()
            || self.reactions.values().any(|(one, _)| !one.is_small())
            || self.carries()
            || !self.left.is_empty()
    }
    pub fn ball(&self) -> Option<Body> {
        self.ball
    }

    pub fn toy(&self) -> TableToy {
        self.toy
    }

    pub fn give(&mut self, toy: TableToy) {
        if self.toy != toy {
            self.toy = toy;
            self.touched = false;
            self.rolls = false;
            self.held = None;
        }
    }

    pub fn rides(&self, key: u64) -> bool {
        self.stacks.rides(&key)
    }

    pub fn riders(&self, base: u64) -> impl Iterator<Item = (u64, &Flight)> {
        let riders = std::iter::successors(self.stacks.on(&base), |rider| self.stacks.on(rider));
        riders.filter_map(|rider| Some((*rider, self.aloft.get(rider)?)))
    }

    fn perch(&self, rider: u64, base: u64, stage: &Stage) -> Option<At> {
        let (x, y) = self.head_of(base, stage)?;
        if self.stacks.rides(&base) {
            return Some((x, y - FIGURE * 0.45));
        }
        let chin = self.figures.get(&rider)?.persona.chin();
        Some((x, stage.spot(base)?.at.1 - BUBBLE - FIGURE * (1. - chin)))
    }

    pub fn face_aloft(&self, key: u64, flight: &Flight) -> Face {
        match () {
            _ if self.stacks.rides(&key) => Face::Happy,
            _ if flight.is_dizzy() => Face::Dizzy,
            _ if flight.kicks() => Face::Startled,
            _ => Face::Yawning,
        }
    }

    pub fn flights(&self) -> impl Iterator<Item = (u64, &Flight)> {
        self.aloft.iter().map(|(key, flight)| (*key, flight))
    }

    fn returning(&self) -> impl Iterator<Item = u64> {
        let returns = |errand: &Errand| matches!(errand, Errand::Returns(_));
        let errands = self.errands.iter();
        errands.filter_map(move |(key, (errand, _))| returns(errand).then_some(*key))
    }

    pub fn on_the_way_back(&self, now: Instant) -> Vec<(Act, At)> {
        self.returning()
            .filter_map(|key| {
                let (figure, seat) = self.figures.get(&key).zip(self.places.get(&key))?;
                let (act, moved) = self.act(key, figure, now)?;
                Some((act, (seat.0 + moved.by.0, seat.1 + moved.by.1)))
            })
            .collect()
    }

    pub fn is_away(&self, key: u64) -> bool {
        self.aloft.contains_key(&key) || self.returning().any(|one| one == key)
    }

    pub fn opens(&self, key: u64) -> bool {
        !self.is_away(key) || self.rides(key) || self.stage.borrow().asks(key)
    }

    pub fn arrives(&self, key: u64) -> Option<Instant> {
        match self.errands.get(&key) {
            Some((Errand::Arrives(_), since)) => Some(*since + seconds(WALKS)),
            _ => None,
        }
    }

    fn errand(&self, key: u64, now: Instant) -> Option<(Errand, f32)> {
        let (errand, since) = self.errands.get(&key)?;
        Some((*errand, (now.max(*since) - *since).as_secs_f32()))
    }

    fn moved(&self, key: u64, mood: Mood, now: Instant) -> Moved {
        let found = self.poses(key, mood, now);
        match self.blends.get(&key) {
            Some((from, since)) => {
                let share = (now.max(*since) - *since).as_secs_f32() / BLENDS;
                from.towards(found, smooth(share))
            }
            None => found,
        }
    }

    fn poses(&self, key: u64, mood: Mood, now: Instant) -> Moved {
        let mut found = match self.reactions.get(&key) {
            Some(&(reaction, since)) if now >= since => {
                moved(reaction, mood, (now - since).as_secs_f32())
            }
            _ => Moved::default(),
        };
        let stage = self.stage.borrow();
        let drop = stage.spot(key).map_or(0., |spot| stage.down(spot));
        let walk = match self.errand(key, now) {
            Some((Errand::Arrives(from), time)) => {
                walked((from, drop), 1. - smooth(time / WALKS), time)
            }
            Some((Errand::Brings(to), time)) => {
                let back = 2. * BRINGS + WAITS - time;
                Moved {
                    face: Face::Happy,
                    ..walked((to.0, drop), smooth(time.min(back) / BRINGS), time)
                }
            }
            Some((Errand::Returns(from), time)) => {
                let share = time / LANDS;
                Moved {
                    by: (
                        from.0 * (1. - share),
                        from.1 * (1. - share) - (share * PI).sin() * 70.,
                    ),
                    turn: (share * PI).sin() * -0.12 * from.0.signum(),
                    face: if self.dizzy.contains(&key) {
                        Face::Dizzy
                    } else {
                        Face::Usual
                    },
                    ..Moved::default()
                }
            }
            None => Moved::default(),
        };
        if let Some((from, since)) = self.slides.get(&key) {
            let left = 1. - motion::settle(((now - *since).as_secs_f32() / EASES).min(1.));
            found.by.0 += from * left;
        } else if self.reseated
            && let Some(spot) = self.stage.borrow().spot(key)
        {
            found.by.0 += self.shifted(key, spot.at).unwrap_or_default();
        }
        found.by = (found.by.0 + walk.by.0, found.by.1 + walk.by.1);
        found.turn += walk.turn;
        (found.gait, found.floor) = (walk.gait, walk.floor);
        if walk.face != Face::Usual {
            found.face = walk.face;
        }
        found
    }

    pub fn act(&self, key: u64, figure: &Figure, now: Instant) -> Option<(Act, Moved)> {
        if let Some((Errand::Arrives(from), since)) = self.errands.get(&key)
            && (now < *since || from.abs() <= 1.)
        {
            return None;
        }
        let mood = figure.mood;
        let empty_handed = |eased: f32| (Mood::Staring, mood, smooth(eased));
        let (was, mood, eased) = match self.errand(key, now) {
            Some((Errand::Arrives(_), time)) => empty_handed((time - WALKS) / EASES),
            Some((Errand::Brings(_), _)) => empty_handed(0.),
            _ => self.turned(key, mood, now),
        };
        let mut moved = self.moved(key, mood, now);
        if let Some(before) = now.checked_sub(LAGS).filter(|_| moved != Moved::default()) {
            let before = self.moved(key, mood, before);
            let lean = (before.turn - moved.turn) * 60.;
            let lags = |lag: f32| (lag * 0.7).clamp(-7., 7.);
            moved.trail = (
                lags(before.by.0 - moved.by.0 + lean),
                lags(before.by.1 - moved.by.1),
            );
        }
        let time = if self.time == 0. {
            0.
        } else {
            self.time + figure.phase
        };
        let act = Act {
            was,
            eased,
            pose: Pose {
                turn: moved.turn,
                squash: moved.squash,
                about: (50., 100.),
            },
            face: moved.face,
            raised: moved.raised,
            trail: moved.trail,
            spin: moved.spin,
            gait: moved.gait,
            ..Act::of(figure.persona, mood, time)
        };
        Some((act, moved))
    }

    fn turned(&self, key: u64, mood: Mood, now: Instant) -> (Mood, Mood, f32) {
        match self.turns.get(&key) {
            Some((was, to, since)) => (
                *was,
                *to,
                smooth(((now - *since).as_secs_f32() / EASES).max(0.01)),
            ),
            None => (mood, mood, 1.),
        }
    }

    pub fn sheet(&self, key: u64, mood: Mood, now: Instant) -> f32 {
        let with_guest = |mood: Mood| match mood {
            Mood::LeaningBack | Mood::Dozing | Mood::Sipping => 0.,
            _ => 1.,
        };
        match self.errand(key, now) {
            Some((Errand::Arrives(_), time)) => smooth((time - WALKS) / HANDS_OVER),
            Some((Errand::Brings(_), time)) => 1. - smooth(time / BRINGS),
            _ => {
                let (was, to, eased) = self.turned(key, mood, now);
                mixed((with_guest(was), 0.), (with_guest(to), 0.), eased).0
            }
        }
    }

    pub fn gust(&self, key: u64, now: Instant) -> f32 {
        match self.reactions.get(&key) {
            Some((reaction, since)) if reaction.is_gust() && now >= *since => {
                let share = (now - *since).as_secs_f32() / reaction.lasts(Mood::Typing);
                (share.min(1.) * PI).sin().max(0.)
            }
            _ => 0.,
        }
    }

    pub fn on_stage(&self, at: Point<Pixels>) -> At {
        self.stage.borrow().on_stage(at)
    }

    fn knock_on(&self, y: f32, now: Instant) -> Option<(f32, f32)> {
        let ((x, from), since) = self.knocked?;
        let is_here = (-4. ..=60.).contains(&(from - y));
        is_here.then(|| (x, now.saturating_duration_since(since).as_secs_f32()))
    }

    pub fn dip(&self, y: f32, now: Instant) -> f32 {
        self.knock_on(y, now).map_or(0., |(_, time)| {
            3.4 * (time * 26.).sin() * (-9. * time).exp()
        })
    }

    pub fn shaken(&self, (x, y): At, now: Instant) -> f32 {
        self.knock_on(y, now).map_or(0., |(from, time)| {
            let away = (x - from).abs();
            let hop = |height: f32, since: f32, lasts: f32| {
                let share = ((time - away / SPREADS - since) / lasts).clamp(0., 1.);
                height * 4. * share * (1. - share)
            };
            (hop(10., 0., 0.24) + hop(3., 0.24, 0.14)) * (1. - away / HEARD).max(0.15)
        })
    }

    pub fn knock(&mut self, at: Point<Pixels>, now: Instant) {
        let stage = self.stage.clone();
        let stage = stage.borrow();
        let at = stage.on_stage(at);
        self.knocked = Some((at, now));
        for spot in &stage.spots {
            let away = at.0 - spot.at.0;
            let reaction = match spot.mood {
                Mood::Calling | Mood::Broken | Mood::Staring => continue,
                Mood::Dozing => Reaction::Greets,
                _ => Reaction::Nods(away.signum()),
            };
            if away.abs() < HEARD && (spot.at.1 - at.1).abs() < FIGURE {
                let heard = now + seconds(away.abs() / SPREADS);
                self.reactions.entry(spot.key).or_insert((reaction, heard));
            }
        }
        if self.is_still()
            && let Some(ball) = &mut self.ball
            && (-4. ..=60.).contains(&(at.1 - ball.at.1 - ball.radius))
        {
            let near = 1. - (ball.at.0 - at.0).abs() / HEARD;
            ball.speed = (0., -320. * near.max(0.3));
            (self.rolls, self.touched) = (true, true);
        }
    }

    fn head_of(&self, key: u64, stage: &Stage) -> Option<At> {
        let (x, y) = match self.aloft.get(&key) {
            Some(flight) => flight.body.at,
            None => stage.spot(key)?.at,
        };
        let tall = self.figures.get(&key)?.persona.tall();
        Some((x, y + FIGURE * (0.45 - tall)))
    }

    fn whoever_is_under(&self, key: u64, stage: &Stage) -> Option<u64> {
        let (x, y) = self.aloft.get(&key)?.body.at;
        let feet = y + FIGURE * 0.45;
        let mut under = stage.spots.iter().map(|spot| spot.key).filter(|&base| {
            let stands = !self.is_away(base) || self.stacks.rides(&base);
            base != key && stands && !stage.asks(base) && self.stacks.takes(&base)
        });
        under
            .find(|&base| {
                self.head_of(base, stage).is_some_and(|head| {
                    (head.0 - x).abs() < 44. && (-64. ..=48.).contains(&(feet - head.1))
                })
            })
            .filter(|_| !stage.asks(key))
    }

    fn whoosh(&mut self, from: At, to: At, now: Instant) {
        let (left, right) = (from.0.min(to.0), from.0.max(to.0));
        let stage = self.stage.clone();
        for spot in &stage.borrow().spots {
            let is_free = self.reactions.get(&spot.key).is_none_or(|(one, _)| {
                one.is_small() && *one != Reaction::Waves || *one == Reaction::Greets
            });
            if is_free
                && spot.mood != Mood::Calling
                && (left..=right).contains(&spot.at.0)
                && (spot.at.1 - to.1).abs() < 64.
            {
                self.reacts(spot.key, Reaction::Sways((to.0 - from.0).signum()), now);
            }
        }
    }

    fn reacts(&mut self, key: u64, reaction: Reaction, at: Instant) {
        if let Some(now) = self.seen.filter(|_| self.reactions.contains_key(&key)) {
            let mood = self.figures.get(&key).map_or(Mood::Typing, |one| one.mood);
            self.blends.insert(key, (self.moved(key, mood, now), now));
        }
        self.reactions.insert(key, (reaction, at));
    }

    pub fn greet(&mut self, key: u64, now: Instant) {
        self.reactions.entry(key).or_insert((Reaction::Greets, now));
    }

    pub fn point(&mut self, at: Option<Point<Pixels>>, now: Instant) -> bool {
        let stage = self.stage.borrow();
        let pointer = at.map(|at| stage.on_stage(at)).filter(|at| {
            let mut spots = stage.spots.iter();
            spots.any(|spot| length((spot.at.0 - at.0, spot.at.1 - at.1)) < NEAR)
        });
        let under = pointer.and_then(|at| Some((stage.under(at)?.key, at.0)));
        drop(stage);
        if let Some(at) = pointer {
            self.hand.moves(at, now);
            if let Some(from) = self.pointer.filter(|_| self.held.is_none())
                && self.hand.pull(now).speed.0.abs() > WHOOSH
            {
                self.whoosh(from, at, now);
            }
        }
        if let Some((key, x)) = under.filter(|_| self.held.is_none())
            && self.strokes.is_stroked(key, x, now)
        {
            let enjoys = self.reactions.get(&key);
            if !enjoys.is_some_and(|(reaction, _)| *reaction == Reaction::Enjoys) {
                self.reacts(key, Reaction::Enjoys, now);
            }
        }
        let changed = self.pointer != pointer;
        self.pointer = pointer;
        changed
    }

    pub fn seat(&mut self, tables: Vec<Vec<u64>>, now: Instant) {
        let Some(before) = self.tables.replace(tables.clone()) else {
            return;
        };
        if before == tables {
            return;
        }
        self.reseated = true;
        let sat = before.iter().flatten().copied().collect::<BTreeSet<_>>();
        let sits = tables.iter().flatten().copied().collect::<BTreeSet<_>>();
        for table in &tables {
            let known = before
                .iter()
                .find(|other| other.iter().any(|key| table.contains(key)));
            let renamed = |at: usize| {
                let old = known?.get(at).filter(|old| !sits.contains(*old))?;
                Some(*old)
            };
            let mut order = 0;
            for (at, key) in table.iter().enumerate() {
                if sat.contains(key) {
                    continue;
                }
                match renamed(at) {
                    Some(old) => self.rename(old, *key),
                    None => {
                        let side = if at % 2 == 1 { 1. } else { -1. };
                        let since = now + seconds(0.45 * order as f32);
                        self.errands.insert(*key, (Errand::Arrives(side), since));
                        self.reacts(*key, Reaction::Settles, since + seconds(WALKS));
                        order += 1;
                    }
                }
            }
            for old in known.into_iter().flatten() {
                let is_renamed = |at: usize| table.get(at).is_some_and(|key| !sat.contains(key));
                let place = known.and_then(|known| known.iter().position(|key| key == old));
                if !sits.contains(old)
                    && !place.is_some_and(is_renamed)
                    && let Some((figure, at)) = self.figures.get(old).zip(self.places.get(old))
                {
                    let stage = self.stage.borrow();
                    self.left.push(Leaving {
                        figure: figure.clone(),
                        at: *at,
                        drop: stage.spot(*old).map_or(0., |spot| stage.down(spot)),
                        since: now,
                    });
                }
            }
        }
    }

    fn rename(&mut self, old: u64, new: u64) {
        if let Some(mood) = self.moods.remove(&old) {
            self.moods.insert(new, mood);
        }
        if let Some(errand) = self.errands.remove(&old) {
            self.errands.insert(new, errand);
        }
        if let Some(reaction) = self.reactions.remove(&old) {
            self.reactions.insert(new, reaction);
        }
        if let Some(place) = self.places.remove(&old) {
            self.places.insert(new, place);
        }
    }

    pub fn see(&mut self, moods: BTreeMap<u64, Mood>, now: Instant) {
        let was = std::mem::replace(&mut self.moods, moods.clone());
        for (key, mood) in moods {
            if mood == Mood::Calling && self.arrives(key).is_some() {
                self.errands.remove(&key);
                self.reactions.remove(&key);
            }
            let Some(was) = was.get(&key).filter(|was| **was != mood) else {
                continue;
            };
            self.turns.entry(key).or_insert((*was, mood, now));
            self.stacks.ends(&key);
            if mood == Mood::LeaningBack && was.busy() {
                let there = match self.way_to_head(key) {
                    Some((head, way)) => {
                        self.errands.insert(key, (Errand::Brings(way), now));
                        let there = now + seconds(BRINGS);
                        self.reacts(head, Reaction::Nods(-way.0.signum()), there);
                        there
                    }
                    None => now,
                };
                self.cheer(key, there);
            }
        }
    }

    fn way_to_head(&self, key: u64) -> Option<(u64, At)> {
        let tables = self.tables.as_ref()?;
        let table = tables.iter().find(|table| table.contains(&key))?;
        if table[0] == key || !self.heads.contains(&table[0]) {
            return None;
        }
        let stage = self.stage.borrow();
        let (own, head) = (stage.spot(key)?.at, stage.spot(table[0])?.at);
        let way = (head.0 - own.0, head.1 - own.1);
        Some((table[0], (way.0 - 74. * way.0.signum(), way.1)))
    }

    pub fn toast(&mut self, keys: Vec<u64>, now: Instant) -> Instant {
        let errands = keys.iter().filter_map(|key| self.errands.get(key));
        let errands = errands.map(|(errand, since)| *since + seconds(errand.lasts()));
        let cheers = keys.iter().filter_map(|key| self.reactions.get(key));
        let cheers = cheers
            .filter(|(reaction, _)| *reaction == Reaction::Cheers)
            .map(|(cheers, since)| *since + seconds(cheers.lasts(Mood::LeaningBack)));
        let at = errands.chain(cheers).fold(now, Instant::max);
        self.toasts.push((keys, at));
        at + seconds(Reaction::Toasts.lasts(Mood::LeaningBack))
    }
    fn cheer(&mut self, key: u64, now: Instant) {
        let stage = self.stage.clone();
        let stage = stage.borrow();
        if let Some(from) = stage.spot(key) {
            for spot in &stage.spots {
                let joins = matches!(
                    spot.mood,
                    Mood::Thinking
                        | Mood::Typing
                        | Mood::Scribbling
                        | Mood::LeaningBack
                        | Mood::Sipping
                );
                if joins && spot.key != key {
                    let away = length((spot.at.0 - from.at.0, spot.at.1 - from.at.1));
                    self.reacts(
                        spot.key,
                        Reaction::Joins,
                        now + seconds(0.25 + away / 1_400.),
                    );
                }
            }
        }
        self.reacts(key, Reaction::Cheers, now);
    }

    fn roll(&mut self) -> f32 {
        self.luck += 1;
        (files::hashed(self.luck) % 1_000) as f32 / 1_000.
    }

    pub fn idles(&mut self, now: Instant) -> bool {
        let every = motion::idles() * if self.lively { 1 } else { ASLEEP };
        let stage = self.stage.clone();
        let stage = stage.borrow();
        let mut acts = Vec::new();
        if self.waved.is_none_or(|waved| now - waved > WAVES_EVERY) {
            let calling = stage.spots.iter().filter(|spot| spot.mood == Mood::Calling);
            acts.extend(calling.map(|spot| (spot.key, Reaction::Waves, now)));
            self.waved = Some(now);
        }
        if now >= *self.next_idle.get_or_insert(now + every / 2) {
            self.next_idle = Some(now + every.mul_f32(0.7 + 0.6 * self.roll()));
            let quiet = |spot: &&Spot| {
                !matches!(spot.mood, Mood::Calling | Mood::Broken | Mood::Staring)
                    && !self.reactions.contains_key(&spot.key)
                    && !self.errands.contains_key(&spot.key)
                    && !self.aloft.contains_key(&spot.key)
            };
            let spots = stage.spots.iter().filter(quiet).collect::<Vec<_>>();
            if !spots.is_empty() {
                let spot = spots[(self.roll() * spots.len() as f32) as usize];
                let away = |other: &Spot| other.at.0 - spot.at.0;
                let beside = spots
                    .iter()
                    .filter(|other| {
                        other.mood != Mood::Dozing
                            && away(other) != 0.
                            && (other.at.1 - spot.at.1).abs() < 60.
                    })
                    .min_by(|one, two| away(one).abs().total_cmp(&away(two).abs()));
                let luck = self.roll();
                let act = match spot.mood {
                    Mood::Dozing => Reaction::Snores,
                    Mood::Sipping if luck < 0.4 => Reaction::Sips,
                    _ if luck < 0.6 => match beside {
                        Some(other) => {
                            let side = away(other).signum();
                            let later = now + seconds(0.6);
                            acts.push((other.key, Reaction::Nods(-side), later));
                            Reaction::Nods(side)
                        }
                        None => Reaction::Looks(1.),
                    },
                    _ if luck < 0.8 => Reaction::Looks(-1.),
                    _ => Reaction::Stretches,
                };
                acts.push((spot.key, act, now));
            }
        }
        let any = !acts.is_empty();
        for (key, act, at) in acts {
            self.reactions.entry(key).or_insert((act, at));
        }
        any
    }

    pub fn grab(&mut self, at: Point<Pixels>, now: Instant) {
        if let Some(ball) = &self.ball {
            let at = self.stage.borrow().on_stage(at);
            let away = (ball.at.0 - at.0, ball.at.1 - at.1);
            let mut held = Held::new(Grabbed::Toy(away), at, now);
            held.lifted = self.rolls;
            self.held = Some(held);
        }
    }

    pub fn grab_figure(&mut self, key: u64, at: Point<Pixels>, now: Instant) {
        let at = self.stage.borrow().on_stage(at);
        let mut held = Held::new(Grabbed::Figure(key), at, now);
        held.lifted = self.aloft.contains_key(&key) && !self.opens(key);
        self.held = Some(held);
        self.reacts(key, Reaction::Settles, now);
        self.lift();
    }

    fn lift(&mut self) {
        let Some((key, to)) = self.held.as_ref().and_then(|held| match held.what {
            Grabbed::Figure(key) if held.lifted => Some((key, held.to)),
            _ => None,
        }) else {
            return;
        };
        let home = self.stage.borrow().spot(key).copied();
        if let Some(Spot { at: home, mood, .. }) = home {
            let by = self
                .seen
                .map_or((0., 0.), |now| self.moved(key, mood, now).by);
            let home = (home.0 + by.0, home.1 + by.1);
            self.errands.remove(&key);
            self.stacks.remove(&key);
            self.aloft
                .entry(key)
                .or_insert_with(|| Flight::new(Body::new(home, FIGURE * 0.45), FIGURE * 0.28))
                .caught(to);
        }
    }

    pub fn pull(&mut self, to: Point<Pixels>, now: Instant) {
        let to = self.stage.borrow().on_stage(to);
        if let Some(held) = &mut self.held {
            let was_lifted = held.lifted;
            held.pulled(to, now);
            if !was_lifted {
                self.lift();
            }
        }
    }

    pub fn let_go(&mut self, now: Instant) {
        let Some(held) = self.held.take().filter(|held| held.lifted) else {
            return;
        };
        let speed = held.hand.speed(now);
        match held.what {
            Grabbed::Figure(key) => {
                if let Some(flight) = self.aloft.get_mut(&key) {
                    flight.thrown(speed);
                }
                let stage = self.stage.clone();
                let under = self.whoever_is_under(key, &stage.borrow());
                if let Some(base) = under.filter(|_| gentle(speed)) {
                    self.stacks.put(key, base);
                    self.reacts(base, Reaction::Carries, now);
                }
            }
            Grabbed::Toy(_) => {
                if let Some(ball) = &mut self.ball {
                    ball.speed = speed;
                    self.thrown_from = ball.at;
                    self.returned = false;
                    self.returns = 0;
                    self.rolls = true;
                    self.touched = true;
                    if speed.0 != 0. {
                        self.side = speed.0.signum();
                    }
                }
            }
        }
    }

    pub fn goes_on(&mut self, now: Instant) -> bool {
        self.seen = Some(now);
        let stage = self.stage.clone();
        let stage = stage.borrow();
        self.blends
            .retain(|_, (_, since)| now < *since + seconds(BLENDS));
        self.knocked = self
            .knocked
            .filter(|(_, since)| now < *since + seconds(KNOCKS));
        self.reactions.retain(|key, (reaction, since)| {
            stage
                .spot(*key)
                .is_some_and(|spot| now < *since + seconds(reaction.lasts(spot.mood)))
        });
        let mut landed = Vec::new();
        self.errands.retain(|key, (errand, since)| {
            let goes = stage.spot(*key).is_some() && now < *since + seconds(errand.lasts());
            if !goes && matches!(errand, Errand::Returns(_)) {
                landed.push(*key);
            }
            goes
        });
        for key in landed {
            let reaction = if self.dizzy.remove(&key) {
                Reaction::Reels
            } else {
                Reaction::Settles
            };
            self.reacts(key, reaction, now);
        }
        for (keys, at) in std::mem::take(&mut self.toasts) {
            if now >= at {
                for key in keys {
                    self.reacts(key, Reaction::Toasts, at);
                }
            } else {
                self.toasts.push((keys, at));
            }
        }
        self.aloft.retain(|key, _| stage.spot(*key).is_some());
        let moods = &self.moods;
        self.turns.retain(|key, (was, to, since)| {
            if now < *since + seconds(EASES) {
                return true;
            }
            let next = moods.get(key).filter(|mood| *mood != to);
            if let Some(mood) = next {
                (*was, *to, *since) = (*to, *mood, now);
            }
            next.is_some()
        });
        self.slides
            .retain(|_, (_, since)| now < *since + seconds(EASES));
        self.left.retain(|left| left.passed(now) < 1.);
        self.resettle(&stage, now);
        self.settle(&stage);
        for seconds in self.clock.steps(now) {
            self.time += seconds;
            self.passes(seconds, &stage, now);
            self.look(seconds);
        }
        let goes =
            self.lively || self.is_quick() || !self.reactions.is_empty() || !self.toasts.is_empty();
        if !goes {
            self.clock.rest();
        }
        goes
    }

    fn shifted(&self, key: u64, to: At) -> Option<f32> {
        let was = self.places.get(&key)?;
        let by = was.0 - to.0;
        (by.abs() > 1. && (was.1 - to.1).abs() < FIGURE).then_some(by)
    }

    fn resettle(&mut self, stage: &Stage, now: Instant) {
        if stage.spots.is_empty() {
            return;
        }
        let places = stage.spots.iter().map(|spot| (spot.key, spot.at));
        let places = places.collect::<BTreeMap<_, _>>();
        if std::mem::take(&mut self.reseated) {
            for (key, at) in &places {
                if let Some(by) = self.shifted(*key, *at) {
                    self.slides.insert(*key, (by, now));
                }
            }
        }
        for (key, (errand, _)) in &mut self.errands {
            if let (Errand::Arrives(from), Some(at)) = (errand, places.get(key))
                && from.abs() <= 1.
            {
                *from = if *from < 0. {
                    -at.0 - FIGURE
                } else {
                    stage.width - at.0 + FIGURE
                };
            }
        }
        self.places = places;
    }

    fn settle(&mut self, stage: &Stage) {
        let Some(first) = stage.ledges.first() else {
            return;
        };
        if !self.touched && self.held.is_none() {
            let radius = radius(self.toy);
            let beside = stage.spots.iter().filter(|spot| spot.at.1 < first.y);
            let x = beside
                .map(|spot| spot.at.0 + BESIDE)
                .reduce(f32::max)
                .unwrap_or(first.to)
                .min(first.to - 2. * radius);
            self.side = 1.;
            self.ball = Some(Body {
                gravity: match self.toy {
                    TableToy::PaperPlane => 520.,
                    TableToy::Balloon => 130.,
                    _ => super::toss::GRAVITY,
                },
                ..Body::new((x, first.y - radius), radius)
            });
        } else if let Some(ball) = &self.ball {
            self.rolls |= self.held.is_none() && ball.hovers(&stage.place_of(ball));
        }
    }

    fn target(&self) -> Option<At> {
        let ball = self.ball.filter(|_| !self.is_still()).map(|ball| ball.at);
        let mut flying = self.flights().filter(|(key, _)| !self.stacks.rides(key));
        let flying = flying.next().map(|(_, flight)| flight.body.at);
        ball.or(flying).or(self.pointer)
    }

    pub fn is_still(&self) -> bool {
        !self.rolls && !self.is_lifted()
    }

    fn is_lifted(&self) -> bool {
        let held = self.held.as_ref();
        held.is_some_and(|held| held.lifted && matches!(held.what, Grabbed::Toy(_)))
    }

    fn look(&mut self, seconds: f32) {
        let quick = 1. - (-14. * seconds).exp();
        self.gaze = match (self.target(), self.gaze) {
            (Some(target), Some((at, drawn))) => {
                Some((mixed(at, target, quick), drawn + (1. - drawn) * quick))
            }
            (Some(target), None) => Some((target, 0.)),
            (None, Some((at, drawn))) if drawn > 0.02 => Some((at, drawn * (1. - quick))),
            (None, _) => None,
        };
    }

    fn fly(&mut self, seconds: f32, stage: &Stage, now: Instant) {
        self.stacks.passes(seconds);
        for (rider, base) in self.stacks.pairs() {
            let is_gone = self.is_away(base) && !self.stacks.rides(&base);
            let asks = stage.asks(rider) || stage.asks(base);
            if self.stacks.is_over(&rider) || is_gone || asks {
                self.stacks.remove(&rider);
                if let Some(flight) = self.aloft.get_mut(&rider) {
                    flight.thrown((190., -420.));
                }
            }
        }
        let perches = self.stacks.pairs().into_iter();
        let perches =
            perches.filter_map(|(rider, base)| Some((rider, self.perch(rider, base, stage)?)));
        let perches = perches.collect::<BTreeMap<_, _>>();
        let held = self.held.as_ref().filter(|held| held.lifted);
        let pressed = self.held.as_ref().filter(|held| !held.lifted);
        let mut landed = Vec::new();
        let mut struck = Vec::new();
        for (key, flight) in &mut self.aloft {
            if let Some(held) =
                held.filter(|held| matches!(held.what, Grabbed::Figure(who) if who == *key))
            {
                flight.dangles(seconds, held.to, held.hand.pull(now), &stage.room());
                continue;
            }
            if let Some(perch) = perches.get(key) {
                flight.rides(seconds, *perch);
                if let Some(ball) = &mut self.ball
                    && self.rolls
                    && flight.body.bumps(ball, 140.)
                {
                    self.stacks.ends(key);
                }
                continue;
            }
            if pressed.is_some_and(|held| matches!(held.what, Grabbed::Figure(who) if who == *key))
            {
                continue;
            }
            if !flight.falls(seconds, &stage.place_of(&flight.body)) {
                if flight.is_dizzy() {
                    self.dizzy.insert(*key);
                }
                landed.push((*key, flight.body.at));
                continue;
            }
            if let Some(ball) = &mut self.ball
                && held.is_none()
                && flight.body.bumps(ball, 140.)
            {
                (self.rolls, self.touched) = (true, true);
            }
            let speed = flight.body.speed;
            for spot in stage.spots.iter().filter(|spot| spot.key != *key) {
                let away = (flight.body.at.0 - spot.at.0, flight.body.at.1 - spot.at.1);
                if length(away) < 2. * REACH
                    && length(speed) > HARD
                    && !self
                        .reactions
                        .get(&spot.key)
                        .is_some_and(|(one, _)| one.is_struck())
                {
                    struck.push((spot.key, Reaction::Jolts(speed.0.signum())));
                    flight.body.speed = (speed.0 * -0.35, speed.1 * 0.6 - 160.);
                }
            }
        }
        for (key, reaction) in struck {
            self.reacts(key, reaction, now);
        }
        for (key, at) in landed {
            self.aloft.remove(&key);
            if let Some(spot) = stage.spot(key) {
                let from = (at.0 - spot.at.0, at.1 - spot.at.1);
                self.errands.insert(key, (Errand::Returns(from), now));
            }
        }
    }

    fn passes(&mut self, seconds: f32, stage: &Stage, now: Instant) {
        self.fly(seconds, stage, now);
        let Some(ball) = &mut self.ball else {
            return;
        };
        if let Some(held) = &self.held {
            if let Grabbed::Toy(away) = held.what
                && held.lifted
            {
                let was = ball.at;
                ball.at = (held.to.0 + away.0, held.to.1 + away.1);
                ball.at = ball.kept(&stage.room());
                let across = ball.at.0 - was.0;
                match self.toy {
                    TableToy::PaperBall | TableToy::RubberBall => ball.turn += across / BALL,
                    TableToy::Balloon => ball.turn += (across * 0.05 - ball.turn) * 6. * seconds,
                    TableToy::PaperPlane => {
                        if across.abs() > 0.5 {
                            self.side = across.signum();
                        }
                        ball.turn = level(self.side);
                    }
                }
            }
            return;
        }
        if !self.rolls {
            return;
        }
        let mut struck = Vec::new();
        let room = stage.place_of(ball);
        self.rolls = goes(self.toy, ball, &mut self.side, seconds, &room);
        for spot in &stage.spots {
            let apart = (ball.at.0 - spot.at.0, ball.at.1 - spot.at.1);
            let distance = length(apart);
            let out = (apart.0 / distance.max(1.), apart.1 / distance.max(1.));
            let closing = ball.speed.0 * out.0 + ball.speed.1 * out.1;
            let is_busy = self
                .reactions
                .get(&spot.key)
                .is_some_and(|(reaction, _)| reaction.is_struck());
            let slowest = if self.toy == TableToy::Balloon {
                30.
            } else {
                HARD
            };
            let is_free = |spot: &Spot| matches!(spot.mood, Mood::LeaningBack | Mood::Sipping);
            let leaps = is_free(spot) && !self.returned;
            let reach = if leaps { REACH + LEAPS } else { REACH };
            if is_busy
                || closing >= 0.
                || distance > reach + ball.radius
                || length(ball.speed) < slowest
                || self.aloft.contains_key(&spot.key)
            {
                continue;
            }
            let reaction = if leaps {
                let (most, reaction) = match self.toy {
                    TableToy::PaperBall | TableToy::PaperPlane => (1, Reaction::Bats),
                    TableToy::RubberBall => (3, Reaction::Heads),
                    TableToy::Balloon => (4, Reaction::Pats),
                };
                self.returns += 1;
                self.returned = self.returns == most;
                let next = stage.spots.iter().filter(|other| {
                    let is_near = (room.top..room.bottom).contains(&other.at.1);
                    most > 1 && other.key != spot.key && is_near && is_free(other) && !self.returned
                });
                let away = |other: &Spot| (other.at.0 - spot.at.0).abs();
                let to = next
                    .min_by(|one, two| away(one).total_cmp(&away(two)))
                    .map_or(self.thrown_from, |other| other.at);
                throws(self.toy, ball, &mut self.side, to);
                reaction
            } else if self.toy == TableToy::PaperPlane {
                Reaction::Ducks
            } else {
                let side = ball.speed.0.signum();
                ball.speed.0 -= 1.5 * closing * out.0;
                ball.speed.1 -= 1.5 * closing * out.1;
                if self.toy == TableToy::Balloon {
                    Reaction::Nods(-side)
                } else {
                    Reaction::Jolts(side)
                }
            };
            if self.toy != TableToy::PaperPlane {
                ball.spin = ball.speed.0 / BALL;
            }
            struck.push((spot.key, reaction));
        }
        for (key, reaction) in struck {
            self.reacts(key, reaction, now);
        }
    }
}

pub fn radius(toy: TableToy) -> f32 {
    match toy {
        TableToy::PaperBall => BALL,
        TableToy::PaperPlane => 7.,
        TableToy::RubberBall => 10.,
        TableToy::Balloon => 17.,
    }
}

fn level(side: f32) -> f32 {
    if side < 0. { PI } else { 0. }
}

pub fn goes(toy: TableToy, ball: &mut Body, side: &mut f32, seconds: f32, room: &Room) -> bool {
    match toy {
        TableToy::PaperBall | TableToy::RubberBall => {
            let (springs, keeps) = if toy == TableToy::PaperBall {
                (0.52, 0.8)
            } else {
                (0.78, 0.94)
            };
            ball.speed.0 *= 1. - 0.5 * seconds;
            if let Some(hit) = ball.moves(seconds, room) {
                let is_over = hit * springs <= 70.;
                if is_over {
                    ball.slides(420. * seconds);
                } else {
                    ball.speed = (ball.speed.0 * keeps, -(hit * springs).min(SPRINGS));
                }
                ball.spin = ball.speed.0 / ball.radius;
                return !is_over || ball.speed.0 != 0.;
            }
            true
        }
        TableToy::PaperPlane => {
            let speed = length(ball.speed).max(1.);
            let (x, y) = (ball.speed.0 / speed, ball.speed.1 / speed);
            let lift = (speed * speed * CURL).min(9_000.);
            let drag = speed * speed * CURL / 7.;
            ball.speed.0 += (y * *side * lift - x * drag) * seconds;
            ball.speed.1 -= (x * *side * lift + y * drag) * seconds;
            let across = ball.speed.0;
            let hit = ball.moves(seconds, room);
            if across * ball.speed.0 < 0. {
                *side = -*side;
            }
            let Some(hit) = hit else {
                ball.turn = ball.speed.1.atan2(ball.speed.0);
                return true;
            };
            ball.turn = level(*side);
            if hit > 260. {
                ball.speed.1 = hit * -0.25;
                return true;
            }
            ball.slides(620. * seconds);
            ball.speed.0 != 0.
        }
        TableToy::Balloon => {
            let slower = 1. - (1.3 + length(ball.speed) * 0.004) * seconds;
            ball.speed = (ball.speed.0 * slower, ball.speed.1 * slower);
            let hit = ball.moves(seconds, room);
            ball.spin = 0.;
            ball.turn += ((ball.speed.0 * 0.002).clamp(-0.5, 0.5) - ball.turn) * 5. * seconds;
            let Some(hit) = hit else {
                return true;
            };
            if hit > 30. {
                ball.speed.1 = hit * -0.55;
                return true;
            }
            ball.slides(90. * seconds);
            ball.speed.0 != 0. || ball.turn.abs() > 0.01
        }
    }
}

fn throws(toy: TableToy, ball: &mut Body, side: &mut f32, to: At) {
    let away = (to.0 - ball.at.0, to.1 - ball.at.1);
    ball.speed = match toy {
        TableToy::PaperBall | TableToy::RubberBall => (
            away.0 / RETURNS,
            away.1 / RETURNS - ball.gravity * RETURNS / 2.,
        ),
        TableToy::PaperPlane => {
            *side = if away.0 < 0. { -1. } else { 1. };
            (*side * 560., -150.)
        }
        TableToy::Balloon => ((away.0 * 1.7).clamp(-420., 420.), -330.),
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    fn play(moods: &[Mood]) -> Play {
        let play = Play::default();
        {
            let mut stage = play.stage.borrow_mut();
            stage.width = 1_000.;
            stage.bottom = 260.;
            stage.ledges.push(Ledge {
                from: 0.,
                to: 1_000.,
                y: 200.,
            });
            for (at, &mood) in moods.iter().enumerate() {
                stage.spots.push(Spot {
                    key: at as u64,
                    at: (100. + at as f32 * 176., 140.),
                    mood,
                });
            }
        }
        play
    }

    fn until_quiet(play: &mut Play, mut now: Instant, mut each: impl FnMut(&Play)) -> Instant {
        let started = now;
        while play.goes_on(now) {
            each(play);
            now += Duration::from_millis(16);
            assert!(now - started < Duration::from_secs(12), "it never rests");
        }
        now
    }

    fn throw(play: &mut Play, by: At, now: Instant) -> Instant {
        let ball = play.ball().unwrap().at;
        let at = |share: f32| point(px(ball.0 + by.0 * share), px(ball.1 + by.1 * share));
        play.grab(at(0.), now);
        let mut later = now;
        for step in 1..=5 {
            later += Duration::from_millis(12);
            play.pull(at(step as f32 / 5.), later);
            play.goes_on(later);
        }
        play.let_go(later);
        later
    }

    #[test]
    fn the_paper_ball_stays_on_the_page_and_comes_to_rest() {
        for by in [
            (-120., -20.),
            (-60., -110.),
            (10., -140.),
            (90., -5.),
            (-600., -90.),
        ] {
            let mut play = play(&[Mood::Typing, Mood::Dozing]);
            let start = until_quiet(&mut play, Instant::now(), |_| ());
            let end = throw(&mut play, by, start);
            assert!(play.rolls);
            until_quiet(&mut play, end, |play| {
                let (x, y) = play.ball().unwrap().at;
                assert!((BALL..=1_000. - BALL).contains(&x) && (BALL..=191.5).contains(&y));
            });
            assert_eq!(play.ball().unwrap().at.1, 200. - BALL);
        }
    }

    #[test]
    fn whoever_is_thrown_hard_stays_in_the_place_and_comes_back_to_the_seat() {
        for speed in [(5_000., -900.), (-4_000., 3_000.), (300., -5_000.)] {
            let mut play = play(&[Mood::Typing, Mood::Dozing]);
            {
                let mut stage = play.stage.borrow_mut();
                stage.bottom = 900.;
                stage.places = vec![(30., 260.), (320., 900.)];
            }
            let now = until_quiet(&mut play, Instant::now(), |_| ());
            let mut flight = Flight::new(Body::new((276., 140.), FIGURE * 0.45), 0.);
            flight.thrown(speed);
            play.aloft.insert(1, flight);
            until_quiet(&mut play, now, |play| {
                for (_, flight) in play.flights() {
                    let (x, y) = flight.body.at;
                    assert!((50. ..=950.).contains(&x) && (80. ..=210.).contains(&y));
                }
            });
            assert!(!play.is_away(1));
        }
    }

    #[test]
    fn whoever_comes_back_is_drawn_while_the_page_lays_its_seats_out_anew() {
        let mut play = play(&[Mood::Typing, Mood::Dozing]);
        let now = until_quiet(&mut play, Instant::now(), |_| ());
        play.figures.insert(
            1,
            Figure {
                persona: Persona::Sonnet,
                mood: Mood::Dozing,
                phase: 0.,
                helpers: Vec::new(),
            },
        );
        play.errands.insert(1, (Errand::Returns((200., 40.)), now));
        play.stage.borrow_mut().clear();
        let way = |after: f32| play.on_the_way_back(now + seconds(after))[0].1;
        assert_eq!(way(0.), (476., 180.));
        assert!((way(LANDS).0 - 276.).abs() < 0.01 && (way(LANDS).1 - 140.).abs() < 0.01);
    }

    #[test]
    fn a_click_on_the_paper_ball_leaves_it_where_it_is() {
        let mut play = play(&[Mood::Typing]);
        let now = until_quiet(&mut play, Instant::now(), |_| ());
        let before = play.ball().unwrap().at;
        throw(&mut play, (2., 1.), now);
        assert!(!play.rolls);
        assert_eq!(play.ball().unwrap().at, before);
    }

    #[test]
    fn whoever_is_free_throws_the_ball_back_and_whoever_works_only_flinches() {
        for (mood, wanted) in [
            (Mood::Sipping, Reaction::Bats),
            (Mood::Typing, Reaction::Jolts(-1.)),
            (Mood::Calling, Reaction::Jolts(-1.)),
        ] {
            let mut play = play(&[Mood::Typing, Mood::Typing, mood, Mood::Typing]);
            let start = until_quiet(&mut play, Instant::now(), |_| ());
            let mut found = None;
            let end = throw(&mut play, (-130., -30.), start);
            until_quiet(&mut play, end, |play| {
                found = found.or(play.reactions.get(&2).map(|(reaction, _)| *reaction));
            });
            assert_eq!(found, Some(wanted), "{mood:?}");
        }
    }

    #[test]
    fn a_ball_among_those_who_are_free_is_returned_once_and_then_rests() {
        let mut play = play(&[Mood::Sipping; 5]);
        let start = until_quiet(&mut play, Instant::now(), |_| ());
        let end = throw(&mut play, (-130., -30.), start);
        until_quiet(&mut play, end, |_| ());
        assert!(play.returned);
    }

    #[test]
    fn only_a_session_that_was_at_work_is_cheered_and_whoever_needs_you_keeps_calling() {
        let mut play = play(&[Mood::LeaningBack, Mood::Typing, Mood::Calling, Mood::Dozing]);
        let now = Instant::now();
        let seen = |mood| BTreeMap::from([(0, mood), (1, Mood::Typing)]);
        play.see(seen(Mood::LeaningBack), now);
        assert!(play.reactions.is_empty());
        play.see(seen(Mood::Scribbling), now);
        play.see(seen(Mood::LeaningBack), now);
        let who = play.reactions.iter().map(|(key, (what, _))| (*key, *what));
        assert_eq!(
            who.collect::<Vec<_>>(),
            [(0, Reaction::Cheers), (1, Reaction::Joins)]
        );
        until_quiet(&mut play, now, |_| ());
        assert!(play.reactions.is_empty());
    }

    fn council(moods: &[Mood]) -> Play {
        let mut play = play(moods);
        let keys = (0..moods.len() as u64).collect::<Vec<_>>();
        play.heads.insert(0);
        play.seat(vec![keys], Instant::now());
        play
    }

    fn sees(play: &mut Play, moods: &[Mood], now: Instant) {
        let moods = moods.iter().enumerate();
        play.see(moods.map(|(key, mood)| (key as u64, *mood)).collect(), now);
    }

    #[test]
    fn a_guest_comes_in_only_while_somebody_watches() {
        let moods = [Mood::Typing; 3];
        let mut play = council(&moods);
        assert!(play.errands.is_empty());
        let now = Instant::now();
        play.tables = Some(vec![vec![0, 1]]);
        play.seat(vec![vec![0, 1, 2]], now);
        assert_eq!(play.errands.keys().collect::<Vec<_>>(), [&2]);
        assert_eq!(play.sheet(2, Mood::Typing, now), 0.);
        assert_eq!(play.sheet(1, Mood::Typing, now), 1.);
        let figure = Figure {
            persona: Persona::Opus,
            mood: Mood::Typing,
            phase: 0.,
            helpers: Vec::new(),
        };
        assert!(play.act(2, &figure, now).is_none());
        play.goes_on(now);
        let (_, first) = play.act(2, &figure, now).unwrap();
        assert!(first.by.0.abs() > 300.);
        let end = until_quiet(&mut play, now, |_| ());
        let (_, last) = play.act(2, &figure, end).unwrap();
        assert_eq!(last.by, (0., 0.));
        assert_eq!(play.sheet(2, Mood::Typing, end), 1.);
    }

    #[test]
    fn a_guest_whose_session_becomes_known_does_not_come_in_again() {
        let mut play = council(&[Mood::Typing; 3]);
        play.seat(vec![vec![0, 1, 7]], Instant::now());
        assert!(play.errands.is_empty() && play.left.is_empty());
    }

    #[test]
    fn whoever_finishes_takes_the_answer_to_the_head() {
        let (busy, done) = ([Mood::Typing; 3], Mood::LeaningBack);
        let mut play = council(&busy);
        let now = Instant::now();
        sees(&mut play, &busy, now);
        sees(&mut play, &[Mood::Typing, Mood::Typing, done], now);
        assert_eq!(play.sheet(2, done, now), 1.);
        let there = now + seconds(BRINGS + 0.1);
        let by = play.moved(2, done, there).by;
        assert!((-300. ..-240.).contains(&by.0), "{by:?}");
        assert_eq!(play.sheet(2, done, there), 0.);
        assert!(matches!(
            play.reactions[&0],
            (Reaction::Nods(_) | Reaction::Joins, _)
        ));
        let end = until_quiet(&mut play, now, |_| ());
        assert_eq!(play.moved(2, done, end).by, (0., 0.));

        let mut alone = play;
        alone.heads.clear();
        sees(&mut alone, &busy, end);
        sees(&mut alone, &[Mood::Typing, Mood::Typing, done], end);
        assert!(alone.errands.is_empty());
    }

    #[test]
    fn what_lies_on_the_table_is_drawn_again_only_while_something_travels() {
        let (busy, done) = ([Mood::Typing; 3], Mood::LeaningBack);
        let mut play = council(&busy);
        play.lively = true;
        let now = Instant::now();
        sees(&mut play, &busy, now);
        assert!(play.goes_on(now) && !play.carries());
        sees(&mut play, &[Mood::Typing, Mood::Typing, done], now);
        assert!(play.goes_on(now) && play.carries());
        let later = now + seconds(Errand::Brings((0., 0.)).lasts());
        assert!(play.goes_on(later) && !play.carries());
    }
    #[test]
    fn a_council_raises_its_hands_after_the_last_answer() {
        let (busy, done) = ([Mood::Typing; 2], Mood::LeaningBack);
        let mut play = council(&busy);
        let now = Instant::now();
        sees(&mut play, &busy, now);
        sees(&mut play, &[Mood::Typing, done], now);
        let brought = now + seconds(Errand::Brings((0., 0.)).lasts());
        assert!(play.toast(vec![0, 1], now) > brought);
        let mut toasted = false;
        until_quiet(&mut play, now, |play| {
            let toasts = |key| play.reactions.get(&key).map(|(reaction, _)| *reaction);
            toasted |= [toasts(0), toasts(1)] == [Some(Reaction::Toasts); 2];
        });
        assert!(toasted && play.toasts.is_empty());
    }

    #[test]
    fn every_toy_comes_to_rest_and_is_met_in_its_own_way() {
        for (toy, free, works) in [
            (TableToy::PaperBall, Reaction::Bats, Reaction::Jolts(-1.)),
            (TableToy::PaperPlane, Reaction::Bats, Reaction::Ducks),
            (TableToy::RubberBall, Reaction::Heads, Reaction::Jolts(-1.)),
            (TableToy::Balloon, Reaction::Pats, Reaction::Nods(1.)),
        ] {
            for (mood, wanted) in [(Mood::Sipping, free), (Mood::Typing, works)] {
                let mut play = play(&[Mood::Typing, Mood::Typing, mood, Mood::Typing]);
                play.give(toy);
                let start = until_quiet(&mut play, Instant::now(), |_| ());
                let mut found = None;
                let end = throw(&mut play, (-130., -30.), start);
                until_quiet(&mut play, end, |play| {
                    let reaction = play.reactions.get(&2).map(|(reaction, _)| *reaction);
                    found = found.or(reaction);
                    let (x, y) = play.ball().unwrap().at;
                    assert!((0. ..=1_000.).contains(&x) && (0. ..=260.).contains(&y));
                });
                assert_eq!(found, Some(wanted), "{toy:?} {mood:?}");
            }
        }
    }

    #[test]
    fn whoever_is_picked_up_and_thrown_comes_back_to_the_seat() {
        let mut play = play(&[Mood::Typing; 3]);
        let now = Instant::now();
        play.grab_figure(1, point(px(276.), px(140.)), now);
        assert!(!play.is_away(1));
        let mut later = now;
        for step in 1..=5 {
            later += Duration::from_millis(12);
            let at = point(px(276. + step as f32 * 20.), px(140. - step as f32 * 15.));
            play.pull(at, later);
            play.goes_on(later);
        }
        assert!(play.is_away(1));
        play.let_go(later);
        let end = until_quiet(&mut play, later, |_| ());
        assert!(!play.is_away(1));
        assert_eq!(play.moved(1, Mood::Typing, end), Moved::default());
    }

    #[test]
    fn a_character_that_moves_up_slides_there_from_its_old_seat() {
        let mut play = council(&[Mood::Typing; 3]);
        let now = Instant::now();
        play.goes_on(now);
        play.seat(vec![vec![0, 1]], now);
        play.stage.borrow_mut().spots[1].at.0 -= 60.;
        assert_eq!(play.moved(1, Mood::Typing, now).by.0, 60.);
        play.goes_on(now);
        assert_eq!(play.moved(1, Mood::Typing, now).by.0, 60.);
        let end = until_quiet(&mut play, now, |_| ());
        assert_eq!(play.moved(1, Mood::Typing, end).by.0, 0.);
    }

    #[test]
    fn a_quiet_table_rests_between_the_small_things_it_does() {
        let mut play = play(&[Mood::LeaningBack, Mood::Dozing, Mood::Sipping]);
        let start = until_quiet(&mut play, Instant::now(), |_| ());
        let (mut now, mut acts) = (start, 0);
        while now < start + Duration::from_secs(600) {
            now += Duration::from_millis(400);
            if play.idles(now) {
                acts += 1;
                now = until_quiet(&mut play, now, |_| ());
            }
            assert!(!play.goes_on(now));
        }
        assert!((8..=24).contains(&acts), "{acts}");
    }

    #[test]
    fn stroking_a_character_pleases_it() {
        let mut play = play(&[Mood::Typing]);
        let mut now = Instant::now();
        for x in [90., 110., 92., 112., 94.] {
            now += Duration::from_millis(60);
            play.point(Some(point(px(x), px(140.))), now);
        }
        assert_eq!(play.reactions[&0].0, Reaction::Enjoys);
    }

    fn at(x: f32, y: f32) -> Point<Pixels> {
        point(px(x), px(y))
    }

    #[test]
    fn a_knock_makes_everything_hop_once_and_leaves_whoever_needs_you_alone() {
        let mut play = play(&[Mood::Typing, Mood::Dozing, Mood::Calling]);
        let start = until_quiet(&mut play, Instant::now(), |_| ());
        play.knock(at(276., 210.), start);
        assert_eq!(play.reactions[&0].0, Reaction::Nods(1.));
        assert_eq!(play.reactions[&1].0, Reaction::Greets);
        assert!(!play.reactions.contains_key(&2));
        let hops = |play: &Play, x: f32, after: f32| play.shaken((x, 200.), start + seconds(after));
        assert!(hops(&play, 276., 0.1) > hops(&play, 100., 0.1));
        assert!(play.dip(200., start + seconds(0.05)) > 0.);
        assert_eq!(play.dip(422., start + seconds(0.05)), 0.);
        let end = until_quiet(&mut play, start, |_| ());
        assert_eq!(
            (play.dip(200., end), play.shaken((276., 200.), end)),
            (0., 0.)
        );
    }

    #[test]
    fn a_quick_pointer_along_the_row_sways_everybody_but_whoever_needs_you() {
        let sweeps = |pause: u64| {
            let mut play = play(&[Mood::Typing, Mood::Calling, Mood::Dozing]);
            let mut now = until_quiet(&mut play, Instant::now(), |_| ());
            for step in 0..12 {
                now += Duration::from_millis(pause);
                play.point(Some(at(step as f32 * 50., 140.)), now);
            }
            let swayed = |(key, (reaction, _)): (&u64, &(Reaction, Instant))| {
                (*reaction == Reaction::Sways(1.)).then_some(*key)
            };
            play.reactions.iter().filter_map(swayed).collect::<Vec<_>>()
        };
        assert_eq!(sweeps(8), [0, 2]);
        assert!(sweeps(60).is_empty());
    }

    #[test]
    fn whoever_is_shaken_gets_dizzy_and_recovers_in_the_seat() {
        let mut play = council(&[Mood::Typing, Mood::Dozing]);
        let mut now = until_quiet(&mut play, Instant::now(), |_| ());
        play.grab_figure(1, at(276., 110.), now);
        for step in 0..60 {
            now += Duration::from_millis(16);
            play.pull(at(276. + (step as f32 * 0.7).sin() * 70., 90.), now);
            play.goes_on(now);
        }
        assert!(play.flights().all(|(_, flight)| flight.is_dizzy()));
        now += Duration::from_millis(400);
        play.let_go(now);
        let mut reeled = false;
        until_quiet(&mut play, now, |play| {
            let reaction = play.reactions.get(&1);
            reeled |= reaction.is_some_and(|(one, _)| *one == Reaction::Reels);
        });
        assert!(reeled && !play.is_away(1));
    }

    fn stacked(moods: &[Mood]) -> (Play, Instant) {
        let mut play = play(moods);
        for (key, &mood) in moods.iter().enumerate() {
            let figure = Figure {
                persona: Persona::Sonnet,
                mood,
                phase: 0.,
                helpers: Vec::new(),
            };
            play.figures.insert(key as u64, figure);
        }
        let mut now = until_quiet(&mut play, Instant::now(), |_| ());
        let stage = play.stage.clone();
        let head = play.head_of(0, &stage.borrow()).unwrap();
        let to = (head.0, head.1 - FIGURE * 0.73);
        play.grab_figure(1, at(276., 110.), now);
        for step in 1..=60 {
            now += Duration::from_millis(16);
            let (x, y) = mixed((276., 110.), to, (step as f32 / 40.).min(1.));
            play.pull(at(x, y), now);
            play.goes_on(now);
        }
        play.let_go(now);
        (play, now)
    }

    fn after(play: &mut Play, mut now: Instant, passed: f32) -> Instant {
        let until = now + seconds(passed);
        while now < until {
            now += Duration::from_millis(16);
            play.goes_on(now);
        }
        now
    }

    #[test]
    fn whoever_is_put_on_a_head_stays_a_while_and_then_goes_home() {
        let (mut play, now) = stacked(&[Mood::Typing, Mood::Dozing]);
        assert!(play.rides(1));
        assert_eq!(play.reactions[&0].0, Reaction::Carries);
        let now = after(&mut play, now, 5.);
        assert!(play.rides(1));
        let now = after(&mut play, now, 14.);
        assert!(!play.rides(1) && !play.is_away(1));
        assert!(!play.goes_on(now));
    }

    #[test]
    fn only_a_drag_lifts_a_rider_off() {
        let (mut play, now) = stacked(&[Mood::Typing, Mood::Dozing]);
        let now = after(&mut play, now, 1.);
        let (x, y) = play.aloft[&1].body.at;
        play.grab_figure(1, at(x, y), now);
        let now = after(&mut play, now, 0.1);
        play.let_go(now);
        assert!(play.rides(1) && play.opens(1));
        play.grab_figure(1, at(x, y), now);
        play.pull(at(x + 30., y), now);
        assert!(!play.rides(1) && !play.opens(1));
    }

    #[test]
    fn whoever_needs_you_opens_even_in_the_air() {
        let (mut play, now) = stacked(&[Mood::Typing, Mood::Dozing]);
        play.stage.borrow_mut().spots[1].mood = Mood::Calling;
        let now = after(&mut play, now, 0.1);
        assert!(play.is_away(1) && !play.rides(1) && play.opens(1));
        let there = play.aloft[&1].body.at;
        play.grab_figure(1, at(there.0, there.1), now);
        let now = after(&mut play, now, 0.1);
        assert_eq!(play.aloft[&1].body.at, there);
        play.let_go(now);
        until_quiet(&mut play, now, |play| assert!(play.opens(1)));
        assert!(!play.is_away(1));
    }

    #[test]
    fn whoever_needs_you_is_there_without_the_walk() {
        let mut play = council(&[Mood::Typing; 4]);
        let now = Instant::now();
        play.seat(vec![vec![0]], now);
        play.seat(vec![vec![0, 1, 2, 3]], now);
        let sees = |play: &mut Play, calling: &[u64]| {
            let mood = |key| match calling.contains(&key) {
                true => Mood::Calling,
                false => Mood::Typing,
            };
            play.see((0..4).map(|key| (key, mood(key))).collect(), now);
            [1, 2, 3].map(|key| play.arrives(key).is_some())
        };
        assert_eq!(sees(&mut play, &[3]), [true, true, false]);
        assert_eq!(sees(&mut play, &[2, 3]), [true, false, false]);
    }

    #[test]
    fn nobody_sits_on_whoever_needs_you() {
        assert!(!stacked(&[Mood::Calling, Mood::Dozing]).0.rides(1));
        assert!(!stacked(&[Mood::Typing, Mood::Calling]).0.rides(1));
        for asks in [0, 1] {
            let (mut play, now) = stacked(&[Mood::Typing, Mood::Dozing]);
            play.stage.borrow_mut().spots[asks].mood = Mood::Calling;
            after(&mut play, now, 0.1);
            assert!(!play.rides(1));
        }
    }

    #[test]
    fn a_new_reaction_goes_on_from_the_pose_there_is() {
        let mut play = council(&[Mood::Typing]);
        let start = until_quiet(&mut play, Instant::now(), |_| ());
        for (first, next) in [
            (Reaction::Greets, Reaction::Jolts(1.)),
            (Reaction::Cheers, Reaction::Sways(-1.)),
            (Reaction::Reels, Reaction::Settles),
        ] {
            play.reactions.insert(0, (first, start));
            let now = start + seconds(0.3);
            play.goes_on(now);
            let was = play.moved(0, Mood::Typing, now);
            play.reacts(0, next, now);
            let is = play.moved(0, Mood::Typing, now);
            assert_eq!((is.by, is.turn, is.squash), (was.by, was.turn, was.squash));
        }
    }

    #[test]
    fn every_reaction_ends_where_it_began() {
        for reaction in [
            Reaction::Greets,
            Reaction::Jolts(1.),
            Reaction::Bats,
            Reaction::Cheers,
            Reaction::Joins,
            Reaction::Ducks,
            Reaction::Heads,
            Reaction::Pats,
            Reaction::Settles,
            Reaction::Enjoys,
            Reaction::Looks(1.),
            Reaction::Nods(1.),
            Reaction::Stretches,
            Reaction::Sips,
            Reaction::Snores,
            Reaction::Waves,
            Reaction::Toasts,
            Reaction::Sways(1.),
            Reaction::Reels,
            Reaction::Carries,
        ] {
            for mood in [Mood::Typing, Mood::Sipping, Mood::Dozing] {
                let lasts = reaction.lasts(mood);
                for step in 0..=1_000 {
                    let found = moved(reaction, mood, lasts * step as f32 / 1_000.);
                    let still = [
                        found.by.1 / 30.,
                        found.turn,
                        found.squash,
                        found.raised,
                        found.glance.0 / 4.,
                    ];
                    assert!(still.iter().all(|part| part.abs() <= 1.), "{reaction:?}");
                    if step == 999 {
                        assert!(still.iter().all(|part| part.abs() < 0.12), "{reaction:?}");
                    }
                }
            }
        }
    }
}
