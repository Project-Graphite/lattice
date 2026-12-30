use super::super::cast::{At, Pen, Persona, Pose, Tones, mixed};
use super::super::play::Play;
use super::drawn::paper_ball;
use crate::seats::Mood;
use gpui_kit::{Hsla, hsla, point, px};
use std::f32::consts::{PI, TAU};
use std::time::{Duration, Instant};

const USUAL: f32 = 176.;
const BESIDE: f32 = 0.33;
const FURTHEST: f32 = 68.;
const LIFTS: f32 = 34.;
const DROPS: f32 = 0.86;
const HELD: f32 = 15.;
const SHEET: f32 = 3.2;

pub struct Station {
    pub key: u64,
    pub persona: Persona,
    pub mood: Mood,
    pub at: At,
    pub side: f32,
    pub pages: usize,
}

pub struct Work {
    pub slot: f32,
    pub shelf: [Hsla; 2],
    pub head: Option<Station>,
    pub guests: Vec<Station>,
    pub tones: Tones,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    Awaited(f32),
    AtWork,
    Brought(f32),
    Answered,
}

pub fn pages(worked: Duration) -> usize {
    let steps = [10, 25, 60, 150, 400, 900];
    1 + steps
        .iter()
        .filter(|step| worked.as_secs() >= **step)
        .count()
}

fn hop(share: f32) -> f32 {
    if share < 0.92 {
        (share / 0.92 * PI).sin() * LIFTS
    } else {
        ((share - 0.92) / 0.08 * PI).sin() * 3.
    }
}

fn on(pen: &mut Pen, at: At, size: f32, draws: impl FnOnce(&mut Pen)) {
    let (origin, scale) = (pen.origin, pen.scale);
    pen.origin += point(px(at.0 * scale), px(at.1 * scale));
    pen.scale *= size;
    draws(pen);
    (pen.origin, pen.scale) = (origin, scale);
}

fn shade(pen: &mut Pen, x: f32, reach: f32, tones: Tones) {
    let shade = tones.shade.opacity(0.4);
    pen.block((x - reach, -1.), (2. * reach, 2.), 1., shade);
}

impl Work {
    fn size(&self) -> f32 {
        1.12 * (self.slot / USUAL).clamp(0.84, 1.1)
    }

    fn stage(&self, one: &Station, play: &Play, now: Instant) -> Stage {
        let share = play.sheet(one.key, one.mood, now);
        if play.arrives(one.key).is_some() && share < 1. {
            Stage::Awaited(share)
        } else if share >= 1. {
            Stage::AtWork
        } else if share <= 0. || self.head.is_none() {
            Stage::Answered
        } else {
            Stage::Brought(1. - share)
        }
    }

    fn beside(&self, one: &Station, side: f32) -> At {
        (
            one.at.0 + side * (self.slot * BESIDE).min(FURTHEST),
            one.at.1,
        )
    }

    fn shelf(&self) -> (At, f32, f32) {
        let head = self.head.as_ref().map_or((0., 0.), |head| head.at);
        let count = self.guests.len().max(1) as f32;
        let wide = (count * 11.).min(self.slot * 0.33 / self.size()).max(16.);
        let across = (self.slot * 0.42).min(88.);
        ((head.0 + across, head.1), wide, wide / count)
    }

    fn slot(&self, order: usize) -> At {
        let (at, wide, slot) = self.shelf();
        let x = (order as f32 + 0.5) * slot - wide / 2.;
        (at.0 + x * self.size(), at.1)
    }

    fn cover(&self, order: usize) -> Hsla {
        [self.tones.body, self.tones.metal, self.tones.shade][order % 3]
    }

    pub fn draw(&self, pen: &mut Pen, play: &Play, now: Instant) {
        let guests = self.guests.iter();
        let stages = guests.map(|one| (one, self.stage(one, play, now)));
        let stages = stages.collect::<Vec<_>>();
        if let Some(head) = &self.head {
            let books = stages.iter().map(|(_, stage)| match *stage {
                Stage::Answered => Some(0.),
                Stage::Brought(share) if share >= DROPS => {
                    let left = (1. - share) / (1. - DROPS);
                    Some(HELD * (1. - (1. - left).powi(2)))
                }
                _ => None,
            });
            self.lead(pen, head, &books.collect::<Vec<_>>(), play, now);
        }
        for (one, stage) in &stages {
            self.guest(pen, one, *stage, play, now);
        }
        for (order, (one, stage)) in stages.iter().enumerate() {
            let own = self.beside(one, one.side);
            match *stage {
                Stage::Awaited(share) if share > 0. && self.head.is_some() => {
                    self.travels(pen, (self.slot(order), own), share, None)
                }
                Stage::Brought(share) if share < DROPS => {
                    let cover = self.cover(order);
                    self.travels(pen, (own, self.slot(order)), share / DROPS, Some(cover))
                }
                _ => {}
            }
        }
    }

    fn lays(
        &self,
        pen: &mut Pen,
        at: At,
        (play, now): (&Play, Instant),
        draws: impl FnOnce(&mut Pen),
    ) {
        let place = pen.origin + point(px(at.0), px(at.1));
        let lift = play.shaken(play.on_stage(place), now);
        on(pen, (at.0, at.1 - lift), self.size(), draws);
    }

    fn lead(
        &self,
        pen: &mut Pen,
        head: &Station,
        books: &[Option<f32>],
        play: &Play,
        now: Instant,
    ) {
        let (tones, [wood, dark]) = (self.tones, self.shelf);
        self.lays(pen, self.beside(head, -1.), (play, now), |pen| {
            keepsake(pen, head.persona, 0., tones);
        });
        if books.is_empty() {
            return;
        }
        let (at, wide, slot) = self.shelf();
        self.lays(pen, at, (play, now), |pen| {
            let left = -wide / 2.;
            shade(pen, 0., wide / 2. + 6., tones);
            for x in [left - 4., left + wide + 0.5] {
                pen.block((x, -13.), (3.5, 13.), 1.5, dark);
            }
            for (order, lift) in books.iter().enumerate() {
                let x = left + order as f32 * slot;
                if let Some(lift) = lift {
                    let high = [23., 20., 25., 21., 24., 22.][order % 6];
                    let (wide, top) = (slot - 1.4, -high - lift - 2.);
                    pen.block((x + 0.7, top), (wide, high), 1.3, self.cover(order));
                    pen.block((x + 0.7, top + 4.), (wide, 2.8), 0., tones.positive);
                } else {
                    pen.block((x + 1.6, -5.), (slot - 3.2, 2.4), 1., dark.opacity(0.6));
                }
            }
            pen.block((left - 4., -3.5), (wide + 8., 4.), 1.5, wood);
        });
    }

    fn guest(&self, pen: &mut Pen, one: &Station, stage: Stage, play: &Play, now: Instant) {
        let tones = self.tones;
        let grown = match stage {
            Stage::Awaited(share) => (share * 3.).min(1.),
            _ => 1.,
        };
        if grown > 0. {
            self.lays(pen, self.beside(one, -one.side), (play, now), |pen| {
                on(pen, (0., 0.), grown, |pen| {
                    if one.mood == Mood::Calling {
                        bell(pen, 0., tones);
                    } else {
                        keepsake(pen, one.persona, 0., tones);
                    }
                });
            });
        }
        let gust = play.gust(one.key, now);
        self.lays(
            pen,
            self.beside(one, one.side),
            (play, now),
            |pen| match stage {
                Stage::AtWork => {
                    pile(pen, one.pages, gust, tones);
                    let top = -SHEET * (one.pages + 1) as f32;
                    match one.mood {
                        Mood::Scribbling => {
                            pen.line(&[(-9., top - 1.4), (8., top - 1.4)], 2.4, tones.warning);
                        }
                        Mood::Broken => on(pen, (0., top - 6.), 0.75, |pen| {
                            paper_ball(pen, 0.4, tones);
                        }),
                        _ => {}
                    }
                }
                Stage::Answered if self.head.is_none() => book(pen, tones.body, tones),
                Stage::Answered => mug(pen, tones),
                Stage::Awaited(_) | Stage::Brought(_) => {}
            },
        );
    }

    fn travels(&self, pen: &mut Pen, (from, to): (At, At), share: f32, cover: Option<Hsla>) {
        let ground = mixed(from, to, share);
        let lift = match cover {
            Some(_) => (share * PI).sin() * LIFTS + share * HELD * self.size(),
            None => hop(share),
        };
        let tones = self.tones;
        let turn = (to.0 - from.0).signum() * (share * TAU).sin() * 0.2;
        on(pen, (ground.0, ground.1 - lift), self.size(), |pen| {
            pen.pose = Pose {
                turn,
                ..Pose::default()
            };
            match cover {
                Some(cover) => book(pen, cover, tones),
                None => page(pen, tones),
            }
            pen.pose = Pose::default();
        });
    }
}

fn page(pen: &mut Pen, tones: Tones) {
    pen.block((-13., -30.), (26., 31.), 2., tones.shade);
    pen.block((-12., -29.), (24., 29.), 1.4, tones.paper);
    let lines = [(-23., 7.), (-18., 8.), (-13., 7.), (-8., 1.)];
    let lines = lines.map(|(y, to)| [(-8., y), (to, y)]);
    pen.strokes(&lines, 1.4, tones.shade);
}

fn pile(pen: &mut Pen, pages: usize, gust: f32, tones: Tones) {
    shade(pen, 0., 18., tones);
    pen.block((-16., -SHEET - 2.6), (11., 4.), 1.4, tones.metal);
    pen.block((-16., -SHEET), (32., SHEET), 1.2, tones.metal);
    for page in 0..pages {
        let x = [0., 1.8, -1.6, 1., -2., 1.3, -0.8][page % 7];
        let is_top = page + 1 == pages;
        let up = if is_top { gust * 9. } else { gust * 2. };
        let y = -SHEET * (page + 2) as f32 - up;
        pen.pose.turn = if is_top { gust * 0.35 } else { 0. };
        pen.block((x - 15., y), (30., SHEET), 0.8, tones.shade);
        pen.block((x - 14.4, y + 0.3), (28.8, SHEET - 0.9), 0.6, tones.paper);
        pen.pose = Pose::default();
    }
}

fn book(pen: &mut Pen, color: Hsla, tones: Tones) {
    pen.block((-16., -10.), (32., 10.), 2., color);
    pen.block((-14., -7.6), (30., 5.2), 0., tones.paper);
    pen.line(&[(-13., -5.), (15., -5.)], 0.8, tones.shade);
    pen.block((-11., -10.), (4., 10.), 0., tones.positive);
}

fn mug(pen: &mut Pen, tones: Tones) {
    shade(pen, 0., 9., tones);
    pen.arc((7., -7.), (4., 4.2), 0., (-1.5, 1.5), 2.2, tones.metal);
    pen.block((-7., -14.), (14., 14.), 2.6, tones.metal);
    pen.block((-7., -10.), (14., 3.), 0., tones.positive);
    for (x, high) in [(-2.5, 6.), (2., 8.)] {
        let steam = tones.muted.opacity(0.45);
        for side in [-1., 1.] {
            let from = (x, -17. - (side + 1.) * high / 4.);
            let over = (x + side * 2.4, from.1 - high / 4.);
            pen.bend(from, over, (x, from.1 - high / 2.), 1.1, steam);
        }
    }
}

fn bell(pen: &mut Pen, x: f32, tones: Tones) {
    shade(pen, x, 10., tones);
    pen.shape(
        (x - 8., -3.),
        &[
            [(x - 8., -14.), (x + 8., -14.), (x + 8., -3.)],
            [(x + 4., -3.), (x - 4., -3.), (x - 8., -3.)],
        ],
        tones.warning,
    );
    pen.dot((x, -12.6), 1.7, tones.warning);
    pen.block((x - 9.5, -3.), (19., 3.2), 1.4, tones.metal);
}

fn pot(pen: &mut Pen, x: f32, tones: Tones) {
    pen.block((x - 6., -12.), (12., 12.5), 2.2, tones.metal);
    pen.line(&[(x - 5.6, -9.), (x + 5.6, -9.)], 1., tones.shade);
}

fn keepsake(pen: &mut Pen, persona: Persona, x: f32, tones: Tones) {
    shade(pen, x, 9., tones);
    match persona {
        Persona::Opus => {
            let tip = (x + 9., -27.);
            pen.shape(
                (x + 1., -9.),
                &[
                    [(x - 2., -16.), (x + 2., -25.), tip],
                    [(x + 10., -20.), (x + 7., -13.), (x + 1., -9.)],
                ],
                tones.paper,
            );
            pen.bend((x, -7.), (x + 2., -17.), tip, 1.1, tones.shade);
            pen.block((x - 7.5, -9.), (14., 9.5), 3., tones.metal);
            pen.block((x - 4., -11.5), (7., 3.), 1., tones.body);
        }
        Persona::Sonnet => {
            for (lean, high, tip) in [
                (-4., -23., tones.warning),
                (1., -26., tones.positive),
                (6., -22., tones.danger),
            ] {
                pen.line(&[(x + lean * 0.4, -8.), (x + lean, high)], 1.8, tones.shade);
                pen.line(&[(x + lean, high), (x + lean * 1.12, high - 3.)], 3.2, tip);
            }
            pot(pen, x, tones);
        }
        Persona::Haiku | Persona::Stranger => {
            for lean in [-7.5, -2.5, 2.5, 7.5_f32] {
                let to = (x + lean, -22. + lean.abs() * 0.7);
                pen.bend((x, -8.), (x + lean * 0.3, -18.), to, 2.8, tones.positive);
            }
            let sides = [(x - 7., -10.), (x + 7., -10.), (x + 4.8, 0.), (x - 4.8, 0.)];
            pen.polygon(&sides, tones.metal);
        }
        Persona::Fable => {
            let flame = hsla(0.11, 0.85, 0.62, 1.);
            pen.dot((x, -19.), 9., flame.opacity(0.18));
            pen.block((x - 4.3, -15.8), (8.6, 15.), 1.8, tones.shade);
            pen.block((x - 3.5, -15.), (7., 14.), 1.4, tones.paper);
            pen.line(&[(x + 2.8, -13.), (x + 2.8, -3.)], 1., tones.shade);
            pen.oval((x, -19.5), (2.3, 4.4), 0., flame);
            pen.block((x - 8.5, -3.), (17., 3.), 1.5, tones.metal);
        }
        Persona::Coder | Persona::Mini => {
            pen.oval((x, -4.8), (9.5, 5.6), 0., tones.warning);
            pen.polygon(
                &[(x + 5., -7.), (x + 11., -11.), (x + 9., -3.)],
                tones.warning,
            );
            pen.dot((x - 4., -12.5), 5.4, tones.warning);
            pen.polygon(
                &[(x - 8., -14.), (x - 13.5, -11.6), (x - 8., -10.)],
                tones.danger,
            );
            pen.dot((x - 5.6, -13.8), 1., tones.body);
        }
        Persona::Senior => {
            pen.block((x - 7., -4.), (14., 4.4), 1.6, tones.metal);
            let body = [(x - 3., -15.), (x + 3., -15.), (x + 5., -4.), (x - 5., -4.)];
            pen.polygon(&body, tones.shade);
            let crown = [
                (x - 5., -15.),
                (x - 6.5, -23.),
                (x - 2.5, -19.5),
                (x, -25.),
                (x + 2.5, -19.5),
                (x + 6.5, -23.),
                (x + 5., -15.),
            ];
            pen.polygon(&crown, tones.metal);
        }
        Persona::Flash => {
            for y in [-23., -2.6] {
                pen.block((x - 7., y), (14., 3.), 1.2, tones.metal);
            }
            let glass = [(x - 5.4, -20.), (x + 5.4, -20.), (x, -11.4)];
            pen.polygon(&glass, tones.shade.opacity(0.45));
            pen.polygon(
                &[(x, -11.4), (x + 5.4, -2.6), (x - 5.4, -2.6)],
                tones.warning,
            );
        }
        Persona::Pro | Persona::Gemini | Persona::Open | Persona::Visitor => {
            pen.block((x - 6.5, -3.), (13., 3.6), 1.6, tones.metal);
            pen.line(&[(x, -3.), (x, -9.)], 2., tones.metal);
            pen.dot((x, -15.5), 7.5, tones.shade);
            pen.arc(
                (x, -15.5),
                (5., 5.),
                0.,
                (3.4, 4.6),
                1.6,
                tones.paper.opacity(0.6),
            );
            pen.arc((x, -15.5), (11.5, 3.4), -0.35, (0., PI), 1.6, tones.body);
        }
        Persona::Claude | Persona::Gpt => {
            let pens: [(f32, f32, Hsla); 3] = [
                (-3., -23., tones.shade),
                (2., -26., tones.body),
                (6., -21., tones.warning),
            ];
            for (lean, high, color) in pens {
                pen.line(&[(x + lean * 0.4, -8.), (x + lean, high)], 2.6, color);
            }
            pot(pen, x, tones);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Places, outward};
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn the_pile_grows_with_the_time_at_work_and_stays_small() {
        let after = |seconds| pages(Duration::from_secs(seconds));
        assert_eq!([0, 9, 10, 60, 300].map(after), [1, 1, 2, 4, 5]);
        assert_eq!(after(86_400), 7);
    }

    #[test]
    fn everything_an_agent_works_with_lies_on_the_table() {
        for (width, most) in [
            (340., 0.),
            (520., 0.),
            (792., 0.),
            (1_056., 0.),
            (972., 1_400.),
        ] {
            for count in 1..=14 {
                let places = Places::around(count, width, most);
                let seats = places.seats().collect::<Vec<_>>();
                let mut stations = seats.iter().enumerate().map(|(key, &at)| Station {
                    key: key as u64,
                    persona: Persona::Opus,
                    mood: Mood::Typing,
                    at,
                    side: outward(at.0, seats[0].0),
                    pages: 1,
                });
                let ink = crate::theme::dark();
                let work = Work {
                    slot: places.slot,
                    shelf: [ink.text; 2],
                    head: stations.next(),
                    guests: stations.collect(),
                    tones: Tones::of(&ink, true),
                };
                let size = work.size();
                let mut laid = Vec::new();
                for one in &work.guests {
                    laid.push((work.beside(one, one.side), 16. * size));
                    laid.push((work.beside(one, -one.side), 9. * size));
                }
                if let Some(head) = &work.head {
                    laid.push((work.beside(head, -1.), 9. * size));
                }
                if count > 1 {
                    let (at, wide, _) = work.shelf();
                    laid.push((at, (wide / 2. + 4.) * size));
                }
                for (order, &((x, y), reach)) in laid.iter().enumerate() {
                    let off = (x - width / 2.).abs() + reach;
                    assert!(off <= places.half, "{x} of {count} in {width}");
                    for &((other, row), beside) in &laid[..order] {
                        let apart = (x - other).abs() - reach - beside;
                        assert!(y != row || apart > -1., "{count} in {width}: {apart}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_shelf_keeps_its_least_width_in_the_narrowest_pane() {
        for width in [1., 60., 90., 150.] {
            let ink = crate::theme::dark();
            let work = Work {
                slot: Places::around(5, width, 0.).slot,
                shelf: [ink.text; 2],
                head: None,
                guests: Vec::new(),
                tones: Tones::of(&ink, true),
            };
            assert!(work.shelf().1 >= 16., "{width}");
        }
    }

    #[test]
    fn whatever_travels_starts_and_lands_on_the_table() {
        for share in [0., 0.92, 1.] {
            assert!(hop(share).abs() < 0.01);
        }
        for step in 0..=100 {
            assert!((-0.01..=LIFTS).contains(&hop(step as f32 / 100.)));
        }
    }
}
