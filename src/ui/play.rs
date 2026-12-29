use super::cast::{Act, At, Face, Persona, Pose, mixed};
use super::motion;
use super::table::drawn::{Painting, Stirs};
use super::toss::{Body, Clock, Flight, Held, Ledge, Room, SPRINGS, Strokes, length};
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
const BESIDE: f32 = 80.;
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

    fn is_struck(self) -> bool {
        matches!(
            self,
            Self::Jolts(_) | Self::Bats | Self::Cheers | Self::Ducks | Self::Heads | Self::Pats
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
    pub confetti: Option<f32>,
    pub hearts: Option<f32>,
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
            ..hops(9., 1.)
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
        Reaction::Waves => hops(4., 3.),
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

fn walked((x, y): At, left: f32, time: f32) -> Moved {
    let steps = (time * 11.).sin();
    let goes = f32::from(left > 0.01 && left < 0.99);
    Moved {
        by: (x * left, y * left - steps.abs() * 6. * goes),
        turn: steps * 0.05 * goes,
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
    since: Instant,
}

impl Leaving {
    pub fn passed(&self, now: Instant) -> f32 {
        (now - self.since).as_secs_f32() / LEAVES
    }
}

pub struct Picked(pub TableToy);

impl EventEmitter<Picked> for Play {}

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
    turns: BTreeMap<u64, (Mood, Instant)>,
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
        let mut travelled = self.travellers().collect::<BTreeSet<_>>();
        let acted = self.reactions.keys().chain(self.turns.keys()).copied();
        let acted = acted.collect::<BTreeSet<_>>();
        self.runs = !cx.reduce_motion() && self.goes_on(now) && window.is_visible();
        if let Some(above) = self.above.filter(|_| floated || self.floats()) {
            App::notify(cx, above);
        }
        travelled.extend(self.travellers());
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
        let mut found = match self.reactions.get(&key) {
            Some(&(reaction, since)) if now >= since => {
                moved(reaction, mood, (now - since).as_secs_f32())
            }
            _ => Moved::default(),
        };
        let walk = match self.errand(key, now) {
            Some((Errand::Arrives(from), time)) => {
                walked((from, 0.), 1. - smooth(time / WALKS), time)
            }
            Some((Errand::Brings(to), time)) => {
                let back = 2. * BRINGS + WAITS - time;
                Moved {
                    face: Face::Happy,
                    ..walked(to, smooth(time.min(back) / BRINGS), time)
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
        let empty_handed = |eased: f32| (Mood::Staring, smooth(eased));
        let (was, eased) = match self.errand(key, now) {
            Some((Errand::Arrives(_), time)) => empty_handed((time - WALKS) / EASES),
            Some((Errand::Brings(_), _)) => empty_handed(0.),
            _ => self.turned(key, mood, now),
        };
        let moved = self.moved(key, mood, now);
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
            ..Act::of(figure.persona, mood, time)
        };
        Some((act, moved))
    }

    pub fn aside(&self, key: u64, now: Instant) -> Option<f32> {
        let figure = self.figures.get(&key).filter(|_| !self.is_away(key))?;
        Some(self.act(key, figure, now)?.1.by.0)
    }

    fn turned(&self, key: u64, mood: Mood, now: Instant) -> (Mood, f32) {
        match self.turns.get(&key) {
            Some((was, since)) => (
                *was,
                smooth(((now - *since).as_secs_f32() / EASES).max(0.01)),
            ),
            None => (mood, 1.),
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
                let (was, eased) = self.turned(key, mood, now);
                mixed((with_guest(was), 0.), (with_guest(mood), 0.), eased).0
            }
        }
    }

    fn reacts(&mut self, key: u64, reaction: Reaction, at: Instant) {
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
                    self.left.push(Leaving {
                        figure: figure.clone(),
                        at: *at,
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
            let Some(was) = was.get(&key).filter(|was| **was != mood) else {
                continue;
            };
            self.turns.insert(key, (*was, now));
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
        (way.1.abs() < FIGURE).then(|| (table[0], (way.0 - 74. * way.0.signum(), way.1)))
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
        held.lifted = self.aloft.contains_key(&key);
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
        let home = self.stage.borrow().spot(key).map(|spot| spot.at);
        if let Some(home) = home {
            self.errands.remove(&key);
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
        let stage = self.stage.clone();
        let stage = stage.borrow();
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
            self.reacts(key, Reaction::Settles, now);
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
        self.turns
            .retain(|_, (_, since)| now < *since + seconds(EASES));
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
        let flying = self.aloft.values().next().map(|flight| flight.body.at);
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
        let held = self.held.as_ref().filter(|held| held.lifted);
        let mut landed = Vec::new();
        let mut struck = Vec::new();
        for (key, flight) in &mut self.aloft {
            if let Some(held) =
                held.filter(|held| matches!(held.what, Grabbed::Figure(who) if who == *key))
            {
                flight.dangles(seconds, held.to, held.hand.pull(now), &stage.room());
                continue;
            }
            if !flight.falls(seconds, &stage.place_of(&flight.body)) {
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
            if is_busy
                || closing >= 0.
                || distance > REACH + ball.radius
                || length(ball.speed) < slowest
                || self.aloft.contains_key(&spot.key)
            {
                continue;
            }
            let is_free = |spot: &Spot| matches!(spot.mood, Mood::LeaningBack | Mood::Sipping);
            let reaction = if is_free(spot) && !self.returned {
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
            self.reactions.insert(spot.key, (reaction, now));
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
