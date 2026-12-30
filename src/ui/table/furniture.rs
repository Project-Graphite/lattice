use super::super::cast::{At, Pen, along, mixed};
use super::drawn::SURFACE;
use super::places::chance;
use crate::settings::TablePlace;
use crate::theme::Ink;
use gpui_kit::{Hsla, black, hsla, px, white};
use std::f32::consts::{PI, TAU};

const BOARD: f32 = 14.;
const APRON: f32 = 38.;
const INSET: f32 = 18.;
const ENDS: f32 = 58.;
const UNDER: f32 = SURFACE + BOARD + APRON;
pub const FRONT: f32 = BOARD + APRON;
pub const CLOTH: f32 = 0.16;
pub const PLATE: f32 = SURFACE + BOARD + APRON / 2.;
pub const FLOOR: f32 = SURFACE + 118.;

#[derive(Clone, Copy)]
pub struct Table {
    pub place: TablePlace,
    pub x: f32,
    pub half: f32,
    pub slot: f32,
    pub lamp: Option<f32>,
    pub ink: &'static Ink,
    pub dark: bool,
}

#[derive(Clone, Copy)]
struct Stuff {
    hue: f32,
    saturation: f32,
    light: f32,
}

impl Stuff {
    fn lit(self, by: f32) -> Hsla {
        let light = (self.light + by).clamp(0., 1.);
        hsla(self.hue, self.saturation, light, 1.)
    }
}

pub fn armchair(place: TablePlace, ink: &Ink, dark: bool) -> [Hsla; 2] {
    let (hue, saturation) = match place {
        TablePlace::Plain => {
            return [
                ink.outline_strong,
                if dark { ink.raised } else { ink.surface },
            ];
        }
        TablePlace::Library => (0.045, 0.30),
        TablePlace::Garden => (0.075, 0.28),
        TablePlace::Space => (0.64, 0.20),
    };
    let light = if dark { [0.33, 0.21] } else { [0.62, 0.86] };
    light.map(|light| hsla(hue, saturation, light, 1.))
}

impl Table {
    fn pick(&self, in_dark: f32, in_light: f32) -> f32 {
        if self.dark { in_dark } else { in_light }
    }

    fn stuff(&self) -> Stuff {
        let (hue, saturation, light) = match self.place {
            TablePlace::Plain => {
                let outline = self.ink.outline_strong;
                (outline.h, outline.s.min(0.18), self.pick(0.25, 0.86))
            }
            TablePlace::Library => (0.045, self.pick(0.34, 0.32), self.pick(0.24, 0.42)),
            TablePlace::Garden => (0.075, self.pick(0.26, 0.34), self.pick(0.34, 0.70)),
            TablePlace::Space => (0.64, 0.18, self.pick(0.30, 0.78)),
        };
        Stuff {
            hue,
            saturation,
            light,
        }
    }

    fn edge(&self) -> Hsla {
        self.stuff().lit(self.pick(0.15, -0.17))
    }

    pub fn shelf(&self) -> [Hsla; 2] {
        [self.pick(0.24, -0.20), self.pick(0.14, -0.30)].map(|by| self.stuff().lit(by))
    }

    fn trim(&self) -> Hsla {
        match self.place {
            TablePlace::Plain => self.stuff().lit(0.).blend(self.ink.accent.opacity(0.62)),
            TablePlace::Library => hsla(0.11, 0.48, self.pick(0.56, 0.50), 1.),
            TablePlace::Garden => hsla(0.02, 0.48, self.pick(0.54, 0.56), 1.),
            TablePlace::Space => hsla(0.55, self.pick(0.75, 0.60), self.pick(0.70, 0.42), 1.),
        }
    }

    fn cloth(&self) -> Hsla {
        match self.place {
            TablePlace::Plain => self.stuff().lit(-0.06).blend(self.ink.accent.opacity(0.13)),
            TablePlace::Library => hsla(0.985, 0.40, self.pick(0.28, 0.46), 1.),
            TablePlace::Garden => hsla(0.11, 0.30, self.pick(0.74, 0.96), 1.),
            TablePlace::Space => hsla(0.66, 0.34, self.pick(0.19, 0.88), 1.),
        }
    }

    pub fn draw(&self, pen: &mut Pen, cloths: &[f32], dip: f32) {
        self.rug(pen);
        self.foot(pen);
        let origin = pen.origin;
        pen.origin.y += px(dip);
        self.apron(pen);
        self.board(pen);
        for &x in cloths {
            self.runner(pen, x);
        }
        if let Some(x) = self.lamp {
            self.lamp(pen, (x, SURFACE));
        }
        pen.origin = origin;
    }

    pub fn chair(&self, pen: &mut Pen, x: f32, leads: bool) {
        let (stuff, edge) = (self.stuff(), self.edge());
        let (wide, high, round) = if leads {
            (108., 104., 36.)
        } else {
            (92., 92., 28.)
        };
        let (left, top) = (x - wide / 2., SURFACE - high);
        let legs = stuff.lit(self.pick(-0.03, -0.12));
        for side in [-1., 1.] {
            let across = x + side * (wide / 2. - 12.) - 3.5;
            pen.block((across, UNDER - 10.), (7., FLOOR - UNDER + 10.), 2., legs);
        }
        pen.block((left + 12., UNDER + 24.), (wide - 24., 4.), 2., legs);
        if leads {
            for side in [-1., 1.] {
                let post = x + side * (wide / 2. - 8.);
                pen.block((post - 3., top + 2.), (6., 30.), 2., edge);
                pen.dot((post, top + 2.), 4.6, self.trim());
            }
        }
        pen.block((left, top), (wide, high + 8.), round, edge);
        pen.block(
            (left + 2., top + 2.),
            (wide - 4., high + 8.),
            round - 2.,
            stuff.lit(0.03),
        );
        if leads {
            pen.block(
                (left + 7.4, top + 7.4),
                (wide - 14.8, high),
                round - 6.4,
                self.trim(),
            );
        }
        let seat = match (self.place, self.dark) {
            (TablePlace::Library, false) => stuff.lit(0.42),
            _ if leads => self.cloth(),
            _ => stuff.lit(-0.07),
        };
        pen.block((left + 9., top + 9.), (wide - 18., high), round - 8., seat);
        for (row, buttons) in [(0., [-14., 14.]), (1., [-24., 24.])] {
            for across in buttons {
                let at = (x + across, top + 32. + row * 24.);
                pen.dot(at, 2., stuff.lit(self.pick(0.10, -0.16)));
            }
        }
    }

    fn bowl(&self, inset: f32) -> Vec<At> {
        let (half, top) = (self.half - INSET - inset, SURFACE + BOARD - 4.);
        let ends = (ENDS.min(half) - inset, APRON + 4. - inset);
        let middle = half - ends.0;
        let mut points = Pen::ellipse_points((self.x + middle, top), ends, 0., 0., PI / 2.);
        points.extend(Pen::ellipse_points(
            (self.x - middle, top),
            ends,
            0.,
            PI / 2.,
            PI,
        ));
        points
    }

    fn apron(&self, pen: &mut Pen) {
        let stuff = self.stuff();
        pen.polygon(&self.bowl(0.), self.edge());
        pen.polygon(&self.bowl(1.6), stuff.lit(-0.03));
        let (left, wide) = (self.x - self.half + INSET, 2. * (self.half - INSET));
        let y = SURFACE + BOARD;
        match self.place {
            TablePlace::Plain => pen.line(&self.bowl(8.), 1.8, self.trim()),
            TablePlace::Library => {
                pen.line(&self.bowl(6.), 1.2, self.trim());
                let teeth = ((wide - 16.) / 11.) as usize;
                for tooth in 0..teeth {
                    let x = self.x + (tooth as f32 - (teeth - 1) as f32 / 2.) * 11. - 3.;
                    pen.block((x, y), (6., 5.), 1., stuff.lit(self.pick(0.09, 0.12)));
                }
            }
            TablePlace::Garden => {
                let seams = (wide / 44.) as usize;
                let seams = (1..seams).map(|seam| {
                    let x = left + wide * seam as f32 / seams as f32;
                    [(x, y), (x, y + APRON * 0.62)]
                });
                let seams = seams.collect::<Vec<_>>();
                pen.strokes(&seams, 1.2, stuff.lit(-0.13));
                self.vine(pen);
            }
            TablePlace::Space => {
                pen.line(&self.bowl(5.), 2.6, self.trim());
                for bolt in 0..=(wide / 120.) as usize {
                    let across = wide * 0.5 - ENDS;
                    let x = self.x - across
                        + 2. * across * bolt as f32 / ((wide / 120.) as usize).max(1) as f32;
                    pen.dot((x, y + 9.), 1.8, self.edge());
                }
            }
        }
        pen.block((left + 2., y), (wide - 4., 4.), 0., black().opacity(0.14));
    }

    fn vine(&self, pen: &mut Pen) {
        let leaf = hsla(0.31, 0.32, self.pick(0.42, 0.44), 1.);
        for side in [-1., 1.] {
            let from = (self.x + side * (self.half - 16.), SURFACE + BOARD);
            let to = (from.0 - side * 52., from.1 + 3.);
            for (order, down) in [34., 26., 14.].into_iter().enumerate() {
                let start = mixed(from, to, order as f32 / 3.);
                let end = (start.0 - side * 5., start.1 + down);
                let over = (start.0 + side * 7., start.1 + down / 2.);
                pen.bend(start, over, end, 1.4, leaf);
                for step in 1..=3 {
                    let at = along(start, over, end, step as f32 / 3.);
                    let turn = if step % 2 == 0 { 0.7 } else { -0.7 };
                    pen.oval(at, (4.6, 2.6), turn, leaf);
                }
            }
        }
    }

    fn board(&self, pen: &mut Pen) {
        let stuff = self.stuff();
        let (left, wide) = (self.x - self.half, 2. * self.half);
        pen.block((left, SURFACE), (wide, BOARD), BOARD / 2., self.edge());
        pen.block(
            (left + 1.6, SURFACE + 1.6),
            (wide - 3.2, BOARD - 3.2),
            BOARD / 2. - 1.6,
            stuff.lit(self.pick(0.05, 0.05)),
        );
        let shine = match self.place {
            TablePlace::Space => self.trim().opacity(0.55),
            _ => stuff.lit(self.pick(0.14, 0.12)),
        };
        pen.block((left + 9., SURFACE + 3.2), (wide - 18., 2.2), 1.1, shine);
        if self.place == TablePlace::Garden {
            let grain = (0..(wide / 38.) as usize).map(|line| {
                let x = left + 14. + chance((line, "grain")) * (wide - 60.);
                let y = SURFACE + 8. + chance((line, "down")) * 2.4;
                [(x, y), (x + 10. + chance((line, "long")) * 20., y)]
            });
            pen.strokes(&grain.collect::<Vec<_>>(), 1., stuff.lit(-0.07));
        }
    }

    fn runner(&self, pen: &mut Pen, x: f32) {
        let (half, hem) = (self.slot * CLOTH, UNDER + 26.);
        let (top, cloth, trim) = (SURFACE - 1.6, self.cloth(), self.trim());
        let shape = |inset: f32| match self.place {
            TablePlace::Garden => {
                let scallops = 5;
                let wide = 2. * (half - inset) / scallops as f32;
                let mut points = vec![(x + half - inset, top)];
                for scallop in 0..scallops {
                    let middle = x + half - inset - (scallop as f32 + 0.5) * wide;
                    points.extend(Pen::ellipse_points(
                        (middle, hem - inset),
                        (wide / 2., 7.),
                        0.,
                        0.,
                        PI,
                    ));
                }
                points.push((x - half + inset, top));
                points
            }
            _ => vec![
                (x + half - inset, top),
                (x + half - inset, hem - inset),
                (x, hem + 13. - inset * 1.2),
                (x - half + inset, hem - inset),
                (x - half + inset, top),
            ],
        };
        pen.polygon(&shape(0.), cloth);
        if self.place == TablePlace::Garden {
            let check = trim.opacity(0.38);
            let across = 2. * half / 5.;
            for stripe in 0..5 {
                let left = x - half + (stripe as f32 + 0.25) * across;
                pen.block((left, top), (across / 2., hem - top + 4.), 0., check);
            }
            for stripe in 0..((hem - top) / across) as usize {
                let y = top + (stripe as f32 + 0.6) * across;
                pen.block((x - half, y), (2. * half, across / 2.), 0., check);
            }
        } else {
            pen.line(&shape(5.), 1.6, trim);
            let bands = [(9., 3.), (15., 1.4)].map(|(down, high)| (SURFACE + down, high));
            for (y, high) in bands {
                pen.block((x - half + 5., y), (2. * half - 10., high), 0., trim);
            }
            let count = (half / 8.) as usize;
            for diamond in 0..count {
                let across = (diamond as f32 + 0.5) / count as f32 * 2. - 1.;
                let (x, y) = (x + across * (half - 7.), SURFACE + 23.5);
                let points = [(x, y - 3.6), (x + 3.6, y), (x, y + 3.6), (x - 3.6, y)];
                pen.polygon(&points, trim.opacity(0.75));
            }
            for (across, long) in [(-3.4, 8.), (0., 10.), (3.4, 8.)] {
                let from = (x, hem + 12.);
                pen.line(&[from, (x + across, from.1 + long)], 1.6, trim);
            }
            pen.dot((x, hem + 13.), 3., trim);
        }
        pen.block(
            (x - half, SURFACE - 1.6),
            (2. * half, 3.2),
            1.,
            cloth.blend(white().opacity(0.16)),
        );
        self.emblem(pen, (x, hem - 5.));
    }

    fn emblem(&self, pen: &mut Pen, (x, y): At) {
        let trim = self.trim();
        match self.place {
            TablePlace::Plain => {
                for ray in 0..8 {
                    let turn = ray as f32 * TAU / 8.;
                    let long = if ray % 2 == 0 { 11. } else { 6.5 };
                    let at = |turn: f32, reach: f32| {
                        let (sin, cos) = turn.sin_cos();
                        (x + cos * reach, y + sin * reach)
                    };
                    let points = [
                        (x, y),
                        at(turn - TAU / 16., 3.4),
                        at(turn, long),
                        at(turn + TAU / 16., 3.4),
                    ];
                    pen.polygon(&points, trim);
                }
            }
            TablePlace::Library => {
                for side in [-1., 1.] {
                    let page = [
                        (x, y - 4.),
                        (x + side * 11., y - 7.),
                        (x + side * 11., y + 4.),
                        (x, y + 7.),
                    ];
                    pen.polygon(&page, trim.opacity(if side < 0. { 1. } else { 0.75 }));
                }
            }
            TablePlace::Garden => {}
            TablePlace::Space => {
                pen.dot((x, y), 5.5, trim);
                pen.arc((x, y), (11.5, 3.6), -0.35, (0., TAU), 1.6, trim);
            }
        }
    }

    fn rug(&self, pen: &mut Pen) {
        let (half, trim) = (self.half * 0.86, self.trim());
        let (left, y) = (self.x - half, FLOOR - 1.);
        if self.place == TablePlace::Garden {
            return;
        }
        let rug = match self.place {
            TablePlace::Space => self.stuff().lit(-0.08),
            _ => self.cloth(),
        };
        if self.place != TablePlace::Space {
            let fringe = [-1., 1.].into_iter().flat_map(|side| {
                (0..4).map(move |thread| {
                    let y = y + 1.4 + thread as f32 * 2.2;
                    let x = self.x + side * half;
                    [(x, y), (x + side * 7., y + 0.6)]
                })
            });
            pen.strokes(&fringe.collect::<Vec<_>>(), 1.2, trim.opacity(0.7));
        }
        pen.block((left, y), (2. * half, 9.), 3., rug);
        let stitches = (0..(half / 9.) as usize).map(|stitch| {
            let x = left + 10. + stitch as f32 * 18.;
            [(x, y + 6.), (x + 4., y + 3.), (x + 8., y + 6.)]
        });
        pen.strokes(&stitches.collect::<Vec<_>>(), 1.5, trim.opacity(0.8));
    }

    fn foot(&self, pen: &mut Pen) {
        let stuff = self.stuff();
        let (edge, wide) = (self.edge(), (self.half * 0.34).clamp(62., 150.));
        let base = (wide * 0.86).max(70.);
        let under = |by: f32| stuff.lit(by - self.pick(0.05, 0.06));
        let profile = match self.place {
            TablePlace::Plain => [
                (UNDER - 6., wide),
                (UNDER + 26., wide * 0.40),
                (FLOOR - 22., wide * 0.40),
                (FLOOR - 8., wide * 0.66),
            ],
            TablePlace::Library => [
                (UNDER - 6., wide * 0.92),
                (UNDER + 14., wide * 0.34),
                (FLOOR - 32., wide * 0.52),
                (FLOOR - 8., wide * 0.40),
            ],
            TablePlace::Garden => [
                (UNDER - 6., wide * 0.72),
                (UNDER + 18., wide * 0.50),
                (FLOOR - 26., wide * 0.52),
                (FLOOR + 2., wide * 0.94),
            ],
            TablePlace::Space => [
                (UNDER - 6., wide * 0.70),
                (UNDER + 24., wide * 0.22),
                (FLOOR - 20., wide * 0.22),
                (FLOOR - 7., wide * 0.60),
            ],
        };
        pen.polygon(&self.turned(&profile, 0.), edge);
        pen.polygon(&self.turned(&profile, 1.6), under(0.));
        let plinth = |pen: &mut Pen, half: f32, y: f32, high: f32, fill: Hsla| {
            let left = self.x - half;
            pen.block((left, y), (2. * half, high), high / 2., edge);
            pen.block(
                (left + 1.6, y + 1.6),
                (2. * half - 3.2, high - 3.2),
                high / 2. - 1.6,
                fill,
            );
        };
        match self.place {
            TablePlace::Plain => {
                plinth(pen, base, FLOOR - 12., 12., under(0.03));
                for y in [UNDER + 30., UNDER + 36.] {
                    let half = wide * 0.40 - 1.6;
                    let line = [(self.x - half, y), (self.x + half, y)];
                    pen.line(&line, 1.6, self.trim().opacity(0.8));
                }
            }
            TablePlace::Library => {
                plinth(pen, wide * 0.44, UNDER + 11., 8., self.trim());
                plinth(pen, base, FLOOR - 13., 13., under(0.05));
                for side in [-1., 1.] {
                    let at = (self.x + side * (base - 6.), FLOOR - 8.);
                    pen.dot(at, 7., self.trim());
                }
            }
            TablePlace::Garden => {
                let bark = (0..9).map(|line| {
                    let x = self.x + (chance((line, "bark")) * 2. - 1.) * wide * 0.36;
                    let y = UNDER + 12. + chance((line, "high")) * 22.;
                    [(x, y), (x, y + 8. + chance((line, "tall")) * 14.)]
                });
                pen.strokes(&bark.collect::<Vec<_>>(), 1.6, under(-0.09));
                let knot = (self.x - wide * 0.2, UNDER + 38.);
                pen.arc(knot, (6., 6.), 0., (0., TAU), 1.6, under(-0.09));
                pen.dot(knot, 2.4, under(-0.09));
                let grass = [-0.95, -0.55, 0.2, 0.6, 0.98].into_iter().flat_map(|side| {
                    let x = self.x + side * wide * 0.94;
                    [-5., -1.5, 2., 5.5]
                        .map(|lean| [(x + lean * 0.5, FLOOR + 3.), (x + lean, FLOOR - 7.)])
                });
                let green = hsla(0.36, 0.22, self.pick(0.34, 0.58), 1.);
                pen.strokes(&grass.collect::<Vec<_>>(), 1.8, green);
            }
            TablePlace::Space => {
                let light = self.trim();
                let beam = [
                    (self.x - wide * 0.60, UNDER),
                    (self.x + wide * 0.60, UNDER),
                    (self.x + base * 0.8, FLOOR - 10.),
                    (self.x - base * 0.8, FLOOR - 10.),
                ];
                pen.polygon(&beam, light.opacity(0.10));
                plinth(pen, base, FLOOR - 11., 11., under(0.05));
                let strip = (self.x - base * 0.7, FLOOR - 7.);
                pen.block(strip, (base * 1.4, 3.), 1.5, light);
            }
        }
    }

    fn turned(&self, profile: &[At], inset: f32) -> Vec<At> {
        let sides = profile.windows(2).flat_map(|pair| {
            let [(y, wide), (to, next)] = [pair[0], pair[1]];
            (0..=8).map(move |step| {
                let share = step as f32 / 8.;
                let eased = share * share * (3. - 2. * share);
                (y + (to - y) * share, wide + (next - wide) * eased - inset)
            })
        });
        let sides = sides.collect::<Vec<_>>();
        let right = sides.iter().map(|&(y, wide)| (self.x + wide, y));
        let left = sides.iter().rev().map(|&(y, wide)| (self.x - wide, y));
        right.chain(left).collect()
    }

    fn lamp(&self, pen: &mut Pen, (x, y): At) {
        let light = hsla(0.12, 0.85, self.pick(0.74, 0.62), 1.);
        let metal = self.shelf()[0];
        let shines = |pen: &mut Pen, from: f32, top: f32, to: f32| {
            let cone = [(x - from, top), (x + from, top), (x + to, y), (x - to, y)];
            pen.polygon(&cone, light.opacity(self.pick(0.13, 0.20)));
        };
        match self.place {
            TablePlace::Plain | TablePlace::Library => {
                shines(pen, 19., y - 33., 27.);
                pen.block((x - 13., y - 4.), (26., 4.), 2., metal);
                pen.block((x - 1.6, y - 36.), (3.2, 33.), 1.6, metal);
                let shade = if self.place == TablePlace::Plain {
                    self.trim()
                } else {
                    hsla(0.40, 0.42, self.pick(0.36, 0.38), 1.)
                };
                let dome = Pen::ellipse_points((x, y - 33.), (21., 19.), 0., PI, TAU);
                pen.polygon(&dome, shade);
                let glint = shade.blend(white().opacity(0.3));
                pen.arc(
                    (x, y - 33.),
                    (15., 13.),
                    0.,
                    (PI * 1.12, PI * 1.38),
                    2.2,
                    glint,
                );
                pen.block((x - 21., y - 34.5), (42., 3.), 1.5, light);
                pen.dot((x, y - 53.), 2.6, metal);
            }
            TablePlace::Garden => {
                pen.dot((x, y - 19.), 27., light.opacity(self.pick(0.13, 0.24)));
                pen.block((x - 14., y - 5.), (28., 5.), 2., metal);
                pen.block((x - 11.5, y - 34.), (23., 30.), 2., light.opacity(0.35));
                let flame = [
                    [(x - 7., y - 11.), (x - 2., y - 17.), (x, y - 27.)],
                    [(x + 2., y - 17.), (x + 7., y - 11.), (x, y - 6.)],
                ];
                pen.shape((x, y - 6.), &flame, light);
                for side in [-11.5, 0., 11.5] {
                    let width = if side == 0. { 0.8 } else { 2. };
                    pen.line(&[(x + side, y - 34.), (x + side, y - 5.)], width, metal);
                }
                let roof = [
                    (x - 16., y - 34.),
                    (x + 16., y - 34.),
                    (x + 6., y - 43.),
                    (x - 6., y - 43.),
                ];
                pen.polygon(&roof, metal);
                pen.arc((x, y - 45.), (5.5, 5.5), 0., (PI, TAU), 1.8, metal);
            }
            TablePlace::Space => {
                let glow = self.trim();
                let beam = [
                    (x - 9., y - 4.),
                    (x + 9., y - 4.),
                    (x + 19., y - 32.),
                    (x - 19., y - 32.),
                ];
                pen.polygon(&beam, glow.opacity(0.22));
                pen.block((x - 13., y - 5.), (26., 5.), 2.5, metal);
                pen.dot((x, y - 35.), 13., glow.opacity(0.35));
                pen.dot((x, y - 35.), 8.5, glow.opacity(0.75));
                pen.arc((x, y - 35.), (18., 5.), -0.25, (0., TAU), 1.6, glow);
            }
        }
    }
}
