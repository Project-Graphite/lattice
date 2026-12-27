use super::cast::{At, Face};
use super::toss::{Body, Clock, GRAVITY, Held, Ledge, Room, length};
use crate::seats::Mood;
use gpui_kit::*;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::f32::consts::PI;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub const BALL: f32 = 9.;
const BESIDE: f32 = 80.;
const REACH: f32 = 38.;
const HARD: f32 = 260.;
const NEAR: f32 = 260.;
const RETURNS: f32 = 0.75;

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
        self.spots.clear();
        self.ledges.clear();
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Reaction {
    Greets,
    Jolts(f32),
    Bats,
    Cheers,
    Joins,
}

impl Reaction {
    fn lasts(self, mood: Mood) -> f32 {
        match self {
            Self::Greets if mood == Mood::Dozing => 1.6,
            Self::Greets | Self::Joins if mood == Mood::Sipping => 1.,
            Self::Greets => 0.4,
            Self::Joins => 0.8,
            Self::Jolts(_) => 0.9,
            Self::Bats => 0.6,
            Self::Cheers => 2.,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moved {
    pub lift: f32,
    pub turn: f32,
    pub squash: f32,
    pub raised: f32,
    pub face: Face,
    pub confetti: Option<f32>,
}

fn moved(reaction: Reaction, mood: Mood, time: f32) -> Moved {
    let share = time / reaction.lasts(mood);
    if !(0. ..1.).contains(&share) {
        return Moved::default();
    }
    let raised = (share * PI).sin().sqrt();
    let hops = |height: f32, times: f32| {
        let up = (share * times * PI).sin().abs();
        Moved {
            lift: up * height,
            squash: (0.25 - up).max(0.) * 0.3 * raised,
            ..Moved::default()
        }
    };
    match reaction {
        Reaction::Greets if mood == Mood::Dozing => Moved {
            face: Face::Peeking,
            ..Moved::default()
        },
        Reaction::Greets | Reaction::Joins if mood == Mood::Sipping => Moved {
            raised,
            ..Moved::default()
        },
        Reaction::Greets => hops(5., 1.),
        Reaction::Joins => Moved {
            raised: raised * 0.7,
            ..hops(6., 2.)
        },
        Reaction::Jolts(side) => Moved {
            turn: side * 0.24 * (time * 15.).cos() * (-4.5 * time).exp() * (1. - share),
            face: if time < 0.6 {
                Face::Startled
            } else {
                Face::Usual
            },
            ..Moved::default()
        },
        Reaction::Bats => Moved {
            raised,
            ..hops(9., 1.)
        },
        Reaction::Cheers => Moved {
            raised,
            confetti: Some(time),
            ..hops(11., 4.)
        },
    }
}

#[derive(Default)]
pub struct Play {
    pub stage: Rc<RefCell<Stage>>,
    pub held: Option<Held<At>>,
    pub gaze: Option<(At, f32)>,
    pointer: Option<At>,
    ball: Option<Body>,
    rolls: bool,
    touched: bool,
    thrown_from: At,
    returned: bool,
    reactions: BTreeMap<u64, (Reaction, Instant)>,
    moods: BTreeMap<u64, Mood>,
    clock: Clock,
}

impl Play {
    pub fn stop(&mut self) {
        *self = Self {
            stage: self.stage.clone(),
            ..Self::default()
        };
    }

    pub fn forget(&mut self) {
        self.moods.clear();
        self.reactions.clear();
        self.pointer = None;
    }

    pub fn ball(&self) -> Option<Body> {
        self.ball
    }

    pub fn moved(&self, key: u64, mood: Mood, now: Instant) -> Moved {
        match self.reactions.get(&key) {
            Some(&(reaction, since)) if now >= since => {
                moved(reaction, mood, (now - since).as_secs_f32())
            }
            _ => Moved::default(),
        }
    }

    pub fn greet(&mut self, key: u64, now: Instant) {
        self.reactions.entry(key).or_insert((Reaction::Greets, now));
    }

    pub fn point(&mut self, at: Option<Point<Pixels>>) -> bool {
        let stage = self.stage.borrow();
        let pointer = at.map(|at| stage.on_stage(at)).filter(|at| {
            let mut spots = stage.spots.iter();
            spots.any(|spot| length((spot.at.0 - at.0, spot.at.1 - at.1)) < NEAR)
        });
        drop(stage);
        let changed = self.pointer != pointer;
        self.pointer = pointer;
        changed
    }

    pub fn see(&mut self, moods: BTreeMap<u64, Mood>, now: Instant) {
        let finished = moods
            .iter()
            .filter(|(key, mood)| {
                **mood == Mood::LeaningBack && self.moods.get(key).is_some_and(|was| was.busy())
            })
            .map(|(key, _)| *key)
            .collect::<Vec<_>>();
        for key in finished {
            self.cheer(key, now);
        }
        self.moods = moods;
    }

    fn cheer(&mut self, key: u64, now: Instant) {
        let stage = self.stage.borrow();
        if let Some(from) = stage.spots.iter().find(|spot| spot.key == key) {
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
                    let later = now + Duration::from_secs_f32(0.25 + away / 1_400.);
                    self.reactions.insert(spot.key, (Reaction::Joins, later));
                }
            }
        }
        self.reactions.insert(key, (Reaction::Cheers, now));
    }

    pub fn grab(&mut self, at: Point<Pixels>, now: Instant) {
        if let Some(ball) = &self.ball {
            let at = self.stage.borrow().on_stage(at);
            let mut held = Held::new((ball.at.0 - at.0, ball.at.1 - at.1), at, now);
            held.lifted = self.rolls;
            self.held = Some(held);
        }
    }

    pub fn pull(&mut self, to: Point<Pixels>, now: Instant) {
        let to = self.stage.borrow().on_stage(to);
        if let Some(held) = &mut self.held {
            held.pulled(to, now);
        }
    }

    pub fn let_go(&mut self, now: Instant) {
        if let Some((held, ball)) = self.held.take().zip(self.ball.as_mut())
            && held.lifted
        {
            ball.speed = held.hand.speed(now);
            self.thrown_from = ball.at;
            self.returned = false;
            self.rolls = true;
            self.touched = true;
        }
    }

    pub fn goes_on(&mut self, now: Instant) -> bool {
        let stage = self.stage.clone();
        let stage = stage.borrow();
        let spots = &stage.spots;
        self.reactions.retain(|key, (reaction, since)| {
            let mood = spots.iter().find(|spot| spot.key == *key);
            mood.is_some_and(|spot| {
                now < *since + Duration::from_secs_f32(reaction.lasts(spot.mood))
            })
        });
        self.settle(&stage);
        for seconds in self.clock.steps(now) {
            self.passes(seconds, &stage, now);
            self.look(seconds);
        }
        let is_looking = match (self.target(), self.gaze) {
            (Some(target), Some((at, drawn))) => {
                drawn < 0.98 || length((target.0 - at.0, target.1 - at.1)) > 1.
            }
            (target, gaze) => target.is_some() || gaze.is_some(),
        };
        let goes = self.rolls || self.held.is_some() || is_looking || !self.reactions.is_empty();
        if !goes {
            self.clock.rest();
        }
        goes
    }

    fn room(stage: &Stage) -> Room<'_> {
        Room {
            width: stage.width,
            top: 0.,
            bottom: stage.bottom,
            ledges: &stage.ledges,
        }
    }

    fn settle(&mut self, stage: &Stage) {
        let Some(first) = stage.ledges.first() else {
            return;
        };
        if !self.touched && self.held.is_none() {
            let beside = stage.spots.iter().filter(|spot| spot.at.1 < first.y);
            let x = beside
                .map(|spot| spot.at.0 + BESIDE)
                .reduce(f32::max)
                .unwrap_or(first.to)
                .min(first.to - 2. * BALL);
            self.ball = Some(Body::new((x, first.y - BALL), BALL));
        } else if let Some(ball) = &self.ball {
            self.rolls |= ball.hovers(&Self::room(stage));
        }
    }

    fn target(&self) -> Option<At> {
        let ball = self.ball.filter(|_| self.rolls || self.is_lifted());
        ball.map(|ball| ball.at).or(self.pointer)
    }

    pub fn is_still(&self) -> bool {
        !self.rolls && !self.is_lifted()
    }

    fn is_lifted(&self) -> bool {
        self.held.as_ref().is_some_and(|held| held.lifted)
    }

    fn look(&mut self, seconds: f32) {
        let quick = 1. - (-14. * seconds).exp();
        self.gaze = match (self.target(), self.gaze) {
            (Some(target), Some((at, drawn))) => Some((
                (
                    at.0 + (target.0 - at.0) * quick,
                    at.1 + (target.1 - at.1) * quick,
                ),
                drawn + (1. - drawn) * quick,
            )),
            (Some(target), None) => Some((target, 0.)),
            (None, Some((at, drawn))) if drawn > 0.02 => Some((at, drawn * (1. - quick))),
            (None, _) => None,
        };
    }

    fn passes(&mut self, seconds: f32, stage: &Stage, now: Instant) {
        let room = Self::room(stage);
        let Some(ball) = &mut self.ball else {
            return;
        };
        if let Some(held) = &self.held {
            if held.lifted {
                let was = ball.at;
                ball.at = (held.to.0 + held.what.0, held.to.1 + held.what.1);
                ball.at = ball.kept(&room);
                ball.turn += (ball.at.0 - was.0) / BALL;
            }
            return;
        }
        if !self.rolls {
            return;
        }
        ball.speed.0 *= 1. - 0.5 * seconds;
        if let Some(hit) = ball.moves(seconds, &room) {
            if hit * 0.52 > 70. {
                ball.speed = (ball.speed.0 * 0.8, hit * -0.52);
            } else {
                ball.slides(420. * seconds);
                self.rolls = ball.speed.0 != 0.;
            }
            ball.spin = ball.speed.0 / BALL;
        }
        for spot in &stage.spots {
            let apart = (ball.at.0 - spot.at.0, ball.at.1 - spot.at.1);
            let distance = length(apart);
            let is_busy = self.reactions.get(&spot.key).is_some_and(|(reaction, _)| {
                matches!(
                    reaction,
                    Reaction::Jolts(_) | Reaction::Bats | Reaction::Cheers
                )
            });
            if is_busy || distance > REACH + BALL || length(ball.speed) < HARD {
                continue;
            }
            let is_free = matches!(spot.mood, Mood::LeaningBack | Mood::Sipping);
            let reaction = if is_free && !self.returned {
                self.returned = true;
                ball.speed = (
                    (self.thrown_from.0 - ball.at.0) / RETURNS,
                    (self.thrown_from.1 - ball.at.1) / RETURNS - GRAVITY * RETURNS / 2.,
                );
                Reaction::Bats
            } else {
                let side = ball.speed.0.signum();
                let out = (apart.0 / distance.max(1.), apart.1 / distance.max(1.));
                let closing = (ball.speed.0 * out.0 + ball.speed.1 * out.1).min(0.);
                ball.speed.0 -= 1.5 * closing * out.0;
                ball.speed.1 -= 1.5 * closing * out.1;
                Reaction::Jolts(side)
            };
            ball.spin = ball.speed.0 / BALL;
            self.reactions.insert(spot.key, (reaction, now));
        }
    }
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
        for by in [(-120., -20.), (-60., -110.), (10., -140.), (90., -5.)] {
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
}
