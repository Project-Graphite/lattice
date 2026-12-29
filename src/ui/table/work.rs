use super::super::cast::{At, Pen, Persona, Pose, Tones, along};
use super::super::play::Play;
use super::drawn::{SURFACE, paper_ball};
use super::furniture::Table;
use crate::seats::Mood;
use gpui_kit::{Hsla, black, hsla, point, px};
use std::f32::consts::{PI, TAU};
use std::time::{Duration, Instant};

const SIZE: f32 = 1.25;
const REACH: f32 = 40.;
const MOST_WIDE: f32 = 76.;
const LIFTS: f32 = 34.;
const DROPS: f32 = 0.86;
const HELD: f32 = 15.;

pub struct Station {
    pub key: u64,
    pub persona: Persona,
    pub mood: Mood,
    pub seat: Option<f32>,
    pub at: At,
    pub pages: usize,
}

pub struct Work {
    pub table: Table,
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

pub fn before_seat(across: f32, drop: f32, (half, depth): (f32, f32)) -> At {
    let y = SURFACE + drop + 72.;
    let edge = (half * 0.95 * narrowed(y, depth) - REACH).max(0.);
    ((across * 0.88).clamp(-edge, edge), y)
}

pub fn at_the_front(order: usize, count: usize, slot: f32, (half, depth): (f32, f32)) -> At {
    let apart = slot.min(half * 1.5 / count as f32);
    let across = (order as f32 - (count - 1) as f32 / 2.) * apart;
    let bow = (1. - (across / half).powi(2)).max(0.).sqrt();
    (across, SURFACE + depth * (1. + 0.82 * bow))
}

fn narrowed(y: f32, depth: f32) -> f32 {
    (1. - ((y - SURFACE - depth) / depth).powi(2))
        .max(0.)
        .sqrt()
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
    pen.origin = origin + point(px(at.0 * scale), px(at.1 * scale));
    pen.scale = scale * size;
    draws(pen);
    (pen.origin, pen.scale) = (origin, scale);
}

fn shade(pen: &mut Pen, x: f32, reach: f32) {
    let radii = (reach, reach * 0.26);
    pen.oval((x + 3., 0.5), radii, 0., black().opacity(0.16));
}

impl Work {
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

    fn shelf(&self) -> (f32, f32) {
        let wide = (self.guests.len() as f32 * 10.).clamp(14., MOST_WIDE);
        (wide, wide / self.guests.len().max(1) as f32)
    }

    fn slot(&self, order: usize) -> At {
        let (wide, slot) = self.shelf();
        let head = self.head.as_ref().map_or((0., 0.), |head| head.at);
        let x = (order as f32 + 0.5) * slot - wide / 2.;
        (self.table.x + head.0 + (x + 9.) * SIZE, head.1)
    }

    fn cover(&self, order: usize) -> Hsla {
        [self.tones.body, self.tones.metal, self.tones.shade][order % 3]
    }

    pub fn draw(&self, pen: &mut Pen, play: &Play, now: Instant) {
        let guests = self.guests.iter();
        let stages = guests.map(|one| (one, self.stage(one, play, now)));
        let stages = stages.collect::<Vec<_>>();
        for one in self.head.iter().chain(&self.guests) {
            self.mirrored(pen, one, play, now);
        }
        if let Some(head) = &self.head {
            let books = stages.iter().map(|(_, stage)| match *stage {
                Stage::Answered => Some(0.),
                Stage::Brought(share) if share >= DROPS => {
                    let left = (1. - share) / (1. - DROPS);
                    Some(HELD * (1. - (1. - left).powi(2)))
                }
                _ => None,
            });
            self.lead(pen, head, &books.collect::<Vec<_>>());
        }
        for (one, stage) in &stages {
            self.guest(pen, one, *stage);
        }
        for (order, (one, stage)) in stages.iter().enumerate() {
            let own = (self.table.x + one.at.0, one.at.1);
            match *stage {
                Stage::Awaited(share) if share > 0. => {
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

    fn mirrored(&self, pen: &mut Pen, one: &Station, play: &Play, now: Instant) {
        let Some((seat, aside)) = one.seat.zip(play.aside(one.key, now)) else {
            return;
        };
        let across = seat + aside;
        let bow = 1. - (across / self.table.half).powi(2);
        if across.abs() + REACH < self.table.half {
            let edge = self.table.middle() - self.table.depth * bow.sqrt();
            let (x, y) = (self.table.x + across, edge + 2.);
            let shape = [
                (x - 36., y + across.abs() * 0.02),
                (x + 36., y + across.abs() * 0.02),
                (x + 31., y + 34.),
                (x + 17., y + 48.),
                (x - 17., y + 48.),
                (x - 31., y + 34.),
            ];
            let color = self.tones.body;
            let shine = [color.opacity(self.table.shine()), color.opacity(0.)];
            pen.slope(&shape, 180., shine);
        }
    }

    fn lead(&self, pen: &mut Pen, head: &Station, books: &[Option<f32>]) {
        let (at, tones) = ((self.table.x + head.at.0, head.at.1), self.tones);
        let ([wood, dark], (wide, slot)) = (self.table.shelf(), self.shelf());
        on(pen, at, SIZE, |pen| {
            let left = 9. - wide / 2.;
            if books.is_empty() {
                keepsake(pen, head.persona, 0., tones);
                return;
            }
            keepsake(pen, head.persona, left - 17., tones);
            if head.mood == Mood::Calling {
                bell(pen, left + wide + 18., tones);
            }
            pen.oval((12., 1.5), (wide / 2. + 8., 5.), 0., black().opacity(0.16));
            for x in [left - 4., left + wide + 0.5] {
                pen.block((x, -11.), (3.5, 13.), 1.5, dark);
            }
            pen.block((left, -8.), (wide, 2.4), 1., dark);
            for (order, lift) in books.iter().enumerate() {
                let x = left + order as f32 * slot;
                if let Some(lift) = lift {
                    let high = [23., 20., 25., 21., 24., 22.][order % 6];
                    let (wide, top) = (slot - 1.4, -high - lift);
                    pen.block((x + 0.7, top), (wide, high), 1.3, self.cover(order));
                    pen.block((x + 0.7, top + 4.), (wide, 2.8), 0., tones.positive);
                } else {
                    pen.block((x + 1.6, -5.), (slot - 3.2, 3.), 1., dark.opacity(0.4));
                }
            }
            pen.block((left - 4., -3.5), (wide + 8., 5.5), 2., wood);
        });
    }

    fn guest(&self, pen: &mut Pen, one: &Station, stage: Stage) {
        let side = if one.at.0 < 0. { 1. } else { -1. };
        let tones = self.tones;
        let grown = match stage {
            Stage::Awaited(share) => (share * 3.).min(1.),
            _ => 1.,
        };
        on(pen, (self.table.x + one.at.0, one.at.1), SIZE, |pen| {
            if one.seat.is_some() && grown > 0. {
                on(pen, (side * 29., 0.), grown, |pen| {
                    keepsake(pen, one.persona, 0., tones);
                });
            }
            match stage {
                Stage::AtWork => {
                    pile(pen, one.pages, tones);
                    match one.mood {
                        Mood::Scribbling => {
                            let y = -4. - one.pages as f32 * 2.6;
                            pen.line(&[(-7., y + 4.), (10., y - 1.)], 2.4, tones.warning);
                            pen.dot((-8., y + 4.3), 1., tones.body);
                        }
                        Mood::Calling => bell(pen, side * -27., tones),
                        Mood::Broken => on(pen, (side * -26., -6.), 0.75, |pen| {
                            paper_ball(pen, 0.4, tones);
                        }),
                        _ => {}
                    }
                }
                Stage::Answered if self.head.is_none() => book(pen, tones.body, tones),
                Stage::Answered => mug(pen, tones),
                Stage::Awaited(_) | Stage::Brought(_) => {}
            }
        });
    }

    fn travels(&self, pen: &mut Pen, (from, to): (At, At), share: f32, cover: Option<Hsla>) {
        let over = ((from.0 + to.0) / 2., from.1.max(to.1) + 36.);
        let ground = along(from, over, to, share);
        let lift = match cover {
            Some(_) => (share * PI).sin() * LIFTS + share * HELD * SIZE,
            None => hop(share),
        };
        let air = (lift / LIFTS).min(1.);
        let radii = (24. - air * 5., 6. - air * 1.4);
        let under = (ground.0 + 4. + air * 12., ground.1 + 3.);
        pen.oval(under, radii, 0., black().opacity(0.20 - air * 0.07));
        let tones = self.tones;
        let turn = (to.0 - from.0).signum() * (share * TAU).sin() * 0.2;
        let grown = SIZE * (1. + air * 0.16);
        on(pen, (ground.0, ground.1 - lift), grown, |pen| {
            pen.pose = Pose {
                turn,
                ..Pose::default()
            };
            match cover {
                Some(cover) => book(pen, cover, tones),
                None => sheet(pen, (0., 0.), 0., true, tones),
            }
            pen.pose = Pose::default();
        });
    }
}

fn sheet(pen: &mut Pen, (x, y): At, lean: f32, is_top: bool, tones: Tones) {
    let corners = [
        (x - 13. + lean, y - 6.),
        (x + 14. + lean, y - 6.),
        (x + 17. - lean, y + 5.),
        (x - 17. - lean, y + 5.),
        (x - 13. + lean, y - 6.),
    ];
    pen.polygon(&corners[..4], tones.paper);
    pen.line(&corners, 0.8, tones.shade.opacity(0.8));
    if is_top {
        let lines = [(-9., 9.), (-10., 11.), (-11., 3.)];
        let lines = lines.iter().enumerate().map(|(order, (from, to))| {
            let y = y - 3. + order as f32 * 2.9;
            [(x + from, y), (x + to, y)]
        });
        pen.strokes(&lines.collect::<Vec<_>>(), 1., tones.shade.opacity(0.8));
    }
}

fn pile(pen: &mut Pen, pages: usize, tones: Tones) {
    pen.oval((3., 0.), (20., 5.), 0., black().opacity(0.16));
    for page in 0..pages {
        let x = [0., 1.6, -1.4, 0.9, -1.8, 1.1, -0.6][page % 7];
        let y = -4. - page as f32 * 2.6;
        sheet(pen, (x, y), x * 0.6, page + 1 == pages, tones);
    }
}

fn book(pen: &mut Pen, color: Hsla, tones: Tones) {
    pen.polygon(
        &[(-17., 0.5), (17., 0.5), (17., 5.), (-17., 5.)],
        tones.paper,
    );
    pen.line(&[(-16., 2.8), (16., 2.8)], 0.8, tones.shade);
    pen.line(&[(-17., 5.4), (17., 5.4)], 1.8, color);
    let cover = [(-13., -11.), (14., -11.), (18., 1.), (-17.5, 1.)];
    pen.polygon(&cover, color);
    let band = [(-7., -11.), (-3.6, -11.), (-5.8, 1.), (-9.8, 1.)];
    pen.polygon(&band, tones.positive);
}

fn mug(pen: &mut Pen, tones: Tones) {
    shade(pen, 0., 10.);
    pen.arc((6.5, -6.5), (4.2, 4.2), 0., (-1.5, 1.5), 2., tones.metal);
    pen.block((-7., -13.), (13.5, 13.5), 2.6, tones.metal);
    pen.oval((-0.2, -13.), (6.8, 2.1), 0., tones.shade);
    pen.oval((-0.2, -12.6), (5.2, 1.3), 0., tones.deep);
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
    shade(pen, x, 10.);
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
    shade(pen, x, 9.);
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
            pen.oval((x, -20.), (8., 10.), 0., flame.opacity(0.16));
            pen.block((x - 3.5, -15.), (7., 14.), 1.4, tones.paper);
            pen.line(&[(x + 2.8, -13.), (x + 2.8, -3.)], 1., tones.shade);
            pen.oval((x, -19.5), (2.3, 4.4), 0., flame);
            pen.oval((x, -0.8), (8.5, 2.6), 0., tones.metal);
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
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn the_pile_grows_with_the_time_at_work_and_stays_small() {
        let after = |seconds| pages(Duration::from_secs(seconds));
        assert_eq!([0, 9, 10, 60, 300].map(after), [1, 1, 2, 4, 5]);
        assert_eq!(after(86_400), 7);
    }

    #[test]
    fn everything_in_front_of_an_agent_lies_on_the_table() {
        let is_on = |(x, y): At, (half, depth): (f32, f32)| {
            let reach = (x.abs() + 20.) / half;
            reach.powi(2) + ((y - SURFACE - depth) / depth).powi(2) <= 1.
        };
        for (half, depth) in [
            (170., 82.),
            (372., 82.),
            (530., 82.),
            (372., 156.),
            (484., 203.),
        ] {
            for step in 0..=20 {
                let across = (half - 85.) * step as f32 / 20.;
                let bow = 1. - (across / (half + 14.)).powi(2);
                let drop = depth * (1. - bow.sqrt());
                let at = before_seat(across, drop, (half, depth));
                assert!(is_on(at, (half, depth)), "{across} {depth}");
            }
            for count in 1..=8 {
                let mut last = f32::MIN;
                for order in 0..count {
                    let at = at_the_front(order, count, 176., (half, depth));
                    assert!(is_on(at, (half, depth)) && at.0 > last + 30., "{at:?}");
                    last = at.0;
                }
            }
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
