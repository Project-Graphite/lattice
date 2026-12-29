use super::super::cast::{At, Pen, Tones, along};
use super::drawn::{DEPTH, SURFACE};
use super::places::{chance, light};
use crate::settings::TablePlace;
use crate::theme::Ink;
use gpui_kit::{Hsla, black, hsla};
use std::f32::consts::{PI, TAU};

const THICK: f32 = 14.;
const USUAL: f32 = 372.;
const LIT: (f32, f32) = (PI * 0.25, PI * 1.02);

#[derive(Clone, Copy)]
pub struct Table {
    pub place: TablePlace,
    pub x: f32,
    pub half: f32,
    pub depth: f32,
    pub laid: Option<f32>,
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

impl Table {
    fn pick(&self, in_dark: f32, in_light: f32) -> f32 {
        if self.dark { in_dark } else { in_light }
    }

    fn stuff(&self) -> Stuff {
        let (hue, saturation, light) = match self.place {
            TablePlace::Plain => {
                let outline = self.ink.outline_strong;
                let light = self.pick(0.29, 0.925);
                (outline.h, outline.s.min(0.18), light)
            }
            TablePlace::Library => (0.045, self.pick(0.34, 0.30), self.pick(0.23, 0.40)),
            TablePlace::Garden => (0.075, self.pick(0.24, 0.30), self.pick(0.30, 0.74)),
            TablePlace::Space => (0.66, 0.14, self.pick(0.36, 0.72)),
        };
        Stuff {
            hue,
            saturation,
            light,
        }
    }

    pub fn shelf(&self) -> [Hsla; 2] {
        let by = match self.place {
            TablePlace::Plain => self.pick(0.18, -0.16),
            TablePlace::Library => 0.14,
            TablePlace::Garden => self.pick(0.14, -0.14),
            TablePlace::Space => self.pick(0.14, -0.04),
        };
        [by, by - 0.11].map(|by| self.stuff().lit(by))
    }

    pub fn shine(&self) -> f32 {
        if self.place == TablePlace::Space {
            0.24
        } else {
            0.15
        }
    }

    fn brass(&self) -> Stuff {
        Stuff {
            hue: 0.11,
            saturation: self.pick(0.45, 0.46),
            light: self.pick(0.56, 0.54),
        }
    }

    pub fn middle(&self) -> f32 {
        SURFACE + self.depth
    }

    fn front(&self) -> f32 {
        self.middle() + self.depth
    }

    fn foot(&self) -> f32 {
        self.front() + 44.
    }

    fn wide(&self, share: f32) -> f32 {
        share * self.half / USUAL
    }

    fn on(&self, turn: f32, reach: f32) -> At {
        let (sin, cos) = turn.sin_cos();
        (
            self.x + cos * self.half * reach,
            self.middle() + sin * self.depth * reach,
        )
    }

    pub fn draw(&self, pen: &mut Pen) {
        match self.place {
            TablePlace::Plain => self.plain(pen),
            TablePlace::Library => self.library(pen),
            TablePlace::Garden => self.garden(pen),
            TablePlace::Space => self.space(pen),
        }
    }

    fn shadow(&self, pen: &mut Pen, y: f32, reach: f32) {
        let shade = black().opacity(self.pick(0.075, 0.03));
        glow(pen, (self.x + 14., y), (self.half * reach, 25.), shade);
    }

    fn edge(&self, pen: &mut Pen, y: f32, reach: f32, thick: f32, stuff: Stuff) {
        let band = |from: f32, to: f32| {
            let radii = (self.half * reach, self.depth * reach);
            let mut points = Pen::ellipse_points((self.x, y), radii, 0., from, to);
            let under = points.iter().rev().map(|&(x, y)| (x, y + thick));
            let under = under.collect::<Vec<_>>();
            points.extend(under);
            points
        };
        pen.slope(&band(PI, 2.18), 90., [stuff.lit(0.03), stuff.lit(0.07)]);
        pen.slope(&band(2.2, 0.), 90., [stuff.lit(0.07), stuff.lit(-0.07)]);
    }

    fn top(&self, pen: &mut Pen, rim: Hsla, stuff: Stuff) {
        let middle = (self.x, self.middle());
        pen.oval(middle, (self.half, self.depth), 0., rim);
        let radii = (self.half - 2.2, self.depth - 1.8);
        pen.oval((self.x, self.middle() + 0.8), radii, 0., stuff.lit(0.));
    }

    fn rim(&self, pen: &mut Pen, color: Hsla) {
        let radii = (self.half - 1., self.depth - 1.);
        pen.arc((self.x, self.middle()), radii, 0., LIT, 1.6, color);
    }

    fn ring(&self, pen: &mut Pen, reach: f32, width: f32, color: Hsla) {
        let radii = (self.half * reach, self.depth * (reach - 0.018));
        pen.arc((self.x, self.middle()), radii, 0., (0., TAU), width, color);
    }

    fn column(&self, pen: &mut Pen, profile: &[At], stuff: Stuff) {
        let turned = profile.windows(2).flat_map(|pair| {
            let [(y, wide), (to, next)] = [pair[0], pair[1]];
            (0..=6).map(move |step| {
                let share = step as f32 / 6.;
                let eased = share * share * (3. - 2. * share);
                (y + (to - y) * share, wide + (next - wide) * eased)
            })
        });
        let turned = turned.collect::<Vec<_>>();
        let side = |across: f32| {
            let points = turned.iter();
            points.map(move |&(y, wide)| (self.x + self.wide(wide) * across, y))
        };
        for (from, to, shades) in [
            (-1., -0.48, [stuff.lit(0.02), stuff.lit(0.07)]),
            (-0.5, 1., [stuff.lit(0.07), stuff.lit(-0.13)]),
        ] {
            let points = side(from).chain(side(to).rev()).collect::<Vec<_>>();
            pen.slope(&points, 90., shades);
        }
    }

    fn leg(&self, pen: &mut Pen, (top, foot): (At, At), wide: f32, stuff: Stuff) {
        for (from, by) in [(-1., 0.), (0.2, -0.05)] {
            let points = [
                (top.0 + from * wide, top.1),
                (top.0 + wide, top.1),
                (foot.0 + wide * 0.62, foot.1),
                (foot.0 + from * wide * 0.62, foot.1),
            ];
            pen.polygon(&points, stuff.lit(by));
        }
    }

    fn plain(&self, pen: &mut Pen) {
        let (middle, front, foot_at) = (self.middle(), self.front(), self.foot());
        let (stuff, brass) = (self.stuff(), self.brass());
        let foot = (self.wide(118.), 14.);
        self.shadow(pen, foot_at + 2., 0.62);
        pen.oval((self.x, foot_at + 5.), foot, 0., stuff.lit(-0.17));
        pen.oval((self.x, foot_at), foot, 0., stuff.lit(-0.06));
        pen.arc(
            (self.x, foot_at),
            (foot.0 - 2., 13.),
            0.,
            LIT,
            1.4,
            stuff.lit(0.05),
        );
        let base = Stuff {
            light: stuff.light - 0.12,
            ..stuff
        };
        let profile = [
            (front - 12., 74.),
            (front + 22., 30.),
            (foot_at - 10., 34.),
            (foot_at + 4., 62.),
        ];
        self.column(pen, &profile, base);
        self.edge(pen, middle + 9., 0.975, THICK, base);
        self.edge(pen, middle, 1., THICK - 2., stuff);
        self.top(pen, stuff.lit(self.pick(0.10, 0.06)), stuff);
        let pool = hsla(0.12, 0.5, 0.97, self.pick(0.024, 0.16));
        let radii = (self.half * 0.72, self.depth * 0.70);
        glow(pen, (self.x - self.half * 0.14, middle - 4.), radii, pool);
        self.ring(pen, 0.90, 4.6, stuff.lit(-0.05));
        self.ring(pen, 0.90, 1.5, brass.lit(0.));
        self.ring(pen, 0.862, 1., stuff.lit(-0.06));
        let (y, reach) = (middle + self.depth * 0.415, self.wide(66.));
        let flat = 0.24 * self.depth / DEPTH;
        for ray in 0..8 {
            let turn = ray as f32 * TAU / 8.;
            let long = if ray % 2 == 0 { reach } else { reach * 0.6 };
            let at = |turn: f32, reach: f32| {
                let (sin, cos) = turn.sin_cos();
                (self.x + cos * reach, y + sin * reach * flat)
            };
            for (side, by) in [(-1., self.pick(-0.06, -0.10)), (1., self.pick(0.10, -0.03))] {
                let points = [
                    (self.x, y),
                    at(turn + side * TAU / 16., reach * 0.26),
                    at(turn, long),
                ];
                pen.polygon(&points, stuff.lit(by));
            }
        }
        let radii = (reach + 8., (reach + 8.) * flat);
        pen.arc((self.x, y), radii, 0., (0., TAU), 1.4, brass.lit(0.));
        self.rim(pen, stuff.lit(0.2));
    }

    fn library(&self, pen: &mut Pen) {
        let (middle, front, foot_at) = (self.middle(), self.front(), self.foot());
        let (stuff, brass) = (self.stuff(), self.brass());
        let leather = Stuff {
            hue: 0.57,
            saturation: self.pick(0.20, 0.22),
            light: self.pick(0.20, 0.58),
        };
        self.shadow(pen, foot_at + 4., 0.72);
        for side in [-1., 1.] {
            let at = |across: f32, y: f32| (self.x + side * self.wide(across), y);
            let curve = |from: At, over: At, to: At| {
                (0..=14).map(move |step| along(from, over, to, step as f32 / 14.))
            };
            let over = curve(
                at(30., front + 10.),
                at(110., front + 14.),
                at(190., foot_at - 2.),
            );
            let over = over.collect::<Vec<_>>();
            let under = curve(
                at(30., front + 40.),
                at(100., front + 36.),
                at(164., foot_at + 2.),
            );
            let mut claw = over.clone();
            claw.extend(under.collect::<Vec<_>>().into_iter().rev());
            let by = side * -0.02;
            pen.polygon(&claw, stuff.lit(by - 0.09));
            pen.line(&over, 1.5, stuff.lit(by * 2. + 0.01));
            let wide = self.wide(17.);
            pen.oval(at(180., foot_at + 1.), (wide, 7.), 0., brass.lit(-0.12));
            pen.oval(
                at(178., foot_at - 1.),
                (wide * 0.76, 4.5),
                0.,
                brass.lit(0.),
            );
        }
        let base = Stuff {
            light: stuff.light - 0.07,
            ..stuff
        };
        let profile = [
            (front - 12., 64.),
            (front + 14., 44.),
            (front + 18., 52.),
            (front + 23., 52.),
            (front + 28., 36.),
            (foot_at + 4., 54.),
        ];
        self.column(pen, &profile, base);
        self.edge(pen, middle + 9., 0.965, THICK + 1., base);
        self.edge(pen, middle, 1., THICK - 2., stuff);
        self.top(pen, stuff.lit(0.12), stuff);
        let joints = (0..28).map(|joint| joint as f32 * TAU / 28. + 0.05);
        let joints = joints.map(|turn| [self.on(turn, 0.85), self.on(turn, 0.98)]);
        pen.strokes(&joints.collect::<Vec<_>>(), 1., stuff.lit(-0.06));
        let inlay = |reach: f32| (self.half * reach, self.depth * (reach - 0.02));
        pen.oval((self.x, middle), inlay(0.86), 0., stuff.lit(-0.11));
        pen.oval((self.x, middle + 1.), inlay(0.852), 0., leather.lit(0.));
        self.ring(pen, 0.815, 1.6, brass.lit(0.));
        self.ring(pen, 0.795, 0.8, brass.lit(0.).opacity(0.7));
        let pool = hsla(0.12, 0.75, 0.82, self.pick(0.032, 0.042));
        let radii = (self.half * 0.52, self.depth * 0.54);
        glow(pen, (self.x, middle + 26.), radii, pool);
        if let Some(laid) = self.laid {
            self.lamp(
                pen,
                (self.x + self.wide(22.), middle + self.depth * 0.61 * laid),
                brass,
            );
        }
        self.rim(pen, stuff.lit(0.24));
    }

    fn lamp(&self, pen: &mut Pen, (x, y): At, brass: Stuff) {
        let bulb = hsla(0.12, 0.9, 0.78, 1.);
        let glass = |light: f32| hsla(0.40, 0.42, light, 1.);
        pen.oval((x + 6., y + 1.), (26., 6.), 0., black().opacity(0.2));
        pen.oval((x, y), (19., 5.5), 0., brass.lit(-0.14));
        pen.oval((x, y - 2.), (19., 5.5), 0., brass.lit(0.));
        pen.line(&[(x, y - 3.), (x, y - 40.)], 3.2, brass.lit(-0.04));
        pen.line(&[(x - 0.8, y - 5.), (x - 0.8, y - 38.)], 1., brass.lit(0.2));
        let cone = [
            (x - 28., y - 23.),
            (x + 28., y - 23.),
            (x + 48., y + 4.),
            (x - 48., y + 4.),
        ];
        pen.slope(&cone, 180., [bulb.opacity(0.22), bulb.opacity(0.)]);
        let shade = [
            (x - 21., y - 38.),
            (x + 21., y - 38.),
            (x + 30., y - 25.),
            (x - 30., y - 25.),
        ];
        pen.slope(&shade, 180., [glass(0.38), glass(0.27)]);
        let gleam = [
            (x - 19., y - 36.5),
            (x - 9., y - 36.5),
            (x - 14., y - 27.),
            (x - 26., y - 27.),
        ];
        pen.polygon(&gleam, glass(0.7).opacity(0.28));
        pen.line(&[(x - 29., y - 24.), (x + 29., y - 24.)], 2.2, bulb);
        pen.dot((x, y - 41.), 2.8, brass.lit(0.));
    }

    fn garden(&self, pen: &mut Pen) {
        let (middle, front, foot_at) = (self.middle(), self.front(), self.foot());
        let stuff = self.stuff();
        let under = |by: f32| Stuff {
            light: stuff.light + by,
            ..stuff
        };
        self.shadow(pen, foot_at - 4., 0.9);
        for side in [-1., 1.] {
            let at = |across: f32, y: f32| (self.x + side * self.wide(across), y);
            let back = (at(60., front - 22.), at(46., foot_at - 14.));
            self.leg(pen, back, 9., under(-0.24));
            let front = (at(222., middle + self.depth * 0.61), at(246., foot_at - 3.));
            self.leg(pen, front, 13., under(-0.17 - side * 0.02));
        }
        self.edge(pen, middle + THICK, 0.94, 11., under(-0.23));
        self.edge(pen, middle, 1., THICK + 2., under(-0.10));
        self.top(pen, stuff.lit(0.08), stuff);
        self.planks(pen, stuff);
        let sun = hsla(0.12, 0.6, 0.92, self.pick(0.018, 0.05));
        let radii = (self.half * 0.62, self.depth * 0.62);
        glow(pen, (self.x - self.half * 0.22, middle - 8.), radii, sun);
        if let Some(laid) = self.laid {
            self.lantern(
                pen,
                (self.x + self.wide(14.), middle + self.depth * 0.68 * laid),
            );
        }
        self.rim(pen, stuff.lit(0.16));
    }

    fn planks(&self, pen: &mut Pen, stuff: Stuff) {
        let (half, depth) = (self.half - 3., self.depth - 2.4);
        let count = (4.5 + self.depth / 18.).round() as usize;
        let wide = |plank: usize| 0.72 + 0.63 * plank as f32 / count as f32;
        let whole = (0..count).map(wide).sum::<f32>();
        let mut from = -PI / 2.;
        let (mut down, mut seams, mut grain) = (0., Vec::new(), Vec::new());
        for plank in 0..count {
            down += 2. * wide(plank) / whole;
            let to = (down - 1.).clamp(-1., 1.).asin();
            let mut points =
                Pen::ellipse_points((self.x, self.middle()), (half, depth), 0., from, to);
            let left = points.iter().rev().map(|&(x, y)| (2. * self.x - x, y));
            let left = left.collect::<Vec<_>>();
            points.extend(left);
            pen.polygon(&points, stuff.lit([0., 0.02, -0.014, 0.01][plank % 4]));
            let level = |turn: f32| (turn.cos() * half - 2., self.middle() + turn.sin() * depth);
            let (reach, y) = level(to);
            if plank + 1 < count {
                seams.push([(self.x - reach, y), (self.x + reach, y)]);
            }
            let (_, above) = level(from);
            for line in 0..4 {
                let key = |part: &str| chance((plank, line, part));
                let y = above + (y - above) * (0.25 + key("down") * 0.5);
                let reach =
                    (1. - ((y - self.middle()) / depth).powi(2)).max(0.).sqrt() * half - 24.;
                let x = self.x + (key("x") * 2. - 1.) * reach;
                let long = 16. + key("long") * 46.;
                grain.push([(x, y), ((x + long).min(self.x + reach.max(0.)), y)]);
            }
            from = to;
        }
        pen.strokes(&grain, 1., stuff.lit(-0.05).opacity(0.7));
        pen.strokes(&seams, 1.2, stuff.lit(-0.13).opacity(0.85));
    }

    fn lantern(&self, pen: &mut Pen, (x, y): At) {
        let metal = Tones::of(self.ink, self.dark).shade;
        let light = light(self.place, self.ink, self.dark);
        let strong = self.pick(0.05, 0.035);
        glow(pen, (x, y - 2.), (88., 23.), light.opacity(strong));
        pen.oval((x + 5., y + 1.), (19., 5.), 0., black().opacity(0.16));
        pen.block((x - 15., y - 6.), (30., 6.5), 2., metal);
        pen.block((x - 12.5, y - 38.), (25., 33.), 2., light.opacity(0.32));
        pen.oval((x, y - 14.), (4.2, 9.), 0., light);
        pen.oval((x, y - 12.), (2., 4.6), 0., hsla(0.13, 0.9, 0.93, 1.));
        for (side, width) in [(-12., 1.8), (0., 0.8), (12., 1.8)] {
            let rail = [(x + side, y - 37.), (x + side, y - 6.)];
            pen.line(&rail, width, metal);
        }
        let roof = [
            (x - 16.5, y - 37.),
            (x + 16.5, y - 37.),
            (x + 6.5, y - 47.),
            (x - 6.5, y - 47.),
        ];
        pen.polygon(&roof, metal);
        pen.arc((x, y - 50.), (6., 6.), 0., (PI * 0.9, PI * 2.1), 1.7, metal);
    }

    fn space(&self, pen: &mut Pen) {
        let (middle, front, foot_at) = (self.middle(), self.front(), self.foot());
        let metal = self.stuff();
        let shine = hsla(0.55, self.pick(0.75, 0.55), self.pick(0.72, 0.46), 1.);
        let bright = Hsla {
            l: shine.l + self.pick(0.12, -0.08),
            ..shine
        };
        let glass = |light: f32| Stuff {
            hue: 0.64,
            saturation: 0.28,
            light,
        };
        let faint = shine.opacity(self.pick(0.032, 0.045));
        glow(pen, (self.x, foot_at + 2.), (self.half * 0.8, 26.), faint);
        let foot = |reach: f32, high: f32| (self.wide(reach), high);
        pen.oval(
            (self.x, foot_at + 5.),
            foot(104., 14.),
            0.,
            metal.lit(-0.16),
        );
        pen.oval((self.x, foot_at), foot(104., 14.), 0., metal.lit(0.));
        pen.oval((self.x, foot_at - 1.), foot(82., 10.), 0., metal.lit(-0.12));
        pen.arc(
            (self.x, foot_at - 1.),
            foot(70., 8.),
            0.,
            (0., TAU),
            2.,
            shine,
        );
        let beam = [
            (self.x - self.wide(190.), middle + self.depth * 0.85),
            (self.x + self.wide(190.), middle + self.depth * 0.85),
            (self.x + self.wide(66.), foot_at - 2.),
            (self.x - self.wide(66.), foot_at - 2.),
        ];
        pen.slope(&beam, 180., [shine.opacity(0.04), shine.opacity(0.32)]);
        let profile = [
            (front - 10., 46.),
            (front + 16., 19.),
            (foot_at - 8., 16.),
            (foot_at - 1., 34.),
        ];
        self.column(pen, &profile, metal);
        let side = glass(self.pick(0.34, 0.76));
        self.edge(pen, middle, 1., THICK - 1., side);
        let radii = (self.half, self.depth);
        let below = (self.x, middle + THICK - 1.);
        pen.arc(below, radii, 0., (0., PI), 1.6, shine.opacity(0.8));
        let top = glass(self.pick(0.155, 0.87));
        self.top(pen, side.lit(self.pick(0.26, 0.22)), top);
        let radii = (self.half * 0.70, self.depth * 0.72);
        glow(pen, (self.x, middle + 14.), radii, shine.opacity(0.028));
        self.stars(pen, shine, bright);
        for (from, to, inner, strong) in [(1.02, 1.42, 0.80, 0.07), (0.10, 0.24, 0.90, 0.10)] {
            let band = |reach: f32| {
                let radii = (self.half * reach, self.depth * (reach - 0.02));
                Pen::ellipse_points((self.x, middle), radii, 0., PI * from, PI * to)
            };
            let mut gleam = band(0.965);
            gleam.extend(band(inner).into_iter().rev());
            let strong = strong * self.pick(1., 5.);
            pen.polygon(&gleam, hsla(0.6, 0.3, 1., strong));
        }
        self.rim(pen, side.lit(0.5));
    }

    fn stars(&self, pen: &mut Pen, shine: Hsla, bright: Hsla) {
        for reach in [0.88, 0.62, 0.36] {
            self.ring(pen, reach, 1.1, shine.opacity(0.42));
        }
        let rays = (0..12).map(|ray| ray as f32 * TAU / 12. + 0.13);
        let rays = rays.map(|turn| [self.on(turn, 0.36), self.on(turn, 0.87)]);
        pen.strokes(&rays.collect::<Vec<_>>(), 0.8, shine.opacity(0.18));
        let ticks = (0..48).map(|tick| {
            let turn = tick as f32 * TAU / 48.;
            let long = if tick % 4 == 0 { 0.915 } else { 0.895 };
            [self.on(turn, 0.87), self.on(turn, long)]
        });
        pen.strokes(&ticks.collect::<Vec<_>>(), 1., shine.opacity(0.5));
        for star in 0..64 {
            let key = |part: &str| chance((star, part));
            let at = self.on(key("turn") * TAU, 0.1 + key("reach") * 0.74);
            pen.dot(at, 0.7 + key("size") * 0.9, bright.opacity(0.75));
        }
        for figure in [
            &[
                (1.0, 0.75),
                (1.25, 0.62),
                (1.5, 0.80),
                (1.72, 0.66),
                (1.95, 0.76),
            ][..],
            &[(2.3, 0.55), (2.45, 0.76), (2.7, 0.66), (2.62, 0.44)],
            &[(0.2, 0.6), (0.42, 0.72), (0.62, 0.55), (0.36, 0.44)],
        ] {
            let points = figure.iter().map(|&(turn, reach)| self.on(turn, reach));
            let points = points.collect::<Vec<_>>();
            pen.line(&points, 1., shine.opacity(0.6));
            for at in points {
                pen.dot(at, 2., bright);
            }
        }
        if let Some(laid) = self.laid {
            let (x, y) = (
                self.x + self.wide(6.),
                self.middle() + self.depth * 0.37 * laid,
            );
            pen.dot((x, y), 19., shine.opacity(0.12));
            pen.dot((x, y), 12.5, shine.opacity(0.45));
            pen.dot((x - 3.5, y - 3.5), 5.5, bright.opacity(0.7));
            pen.arc((x, y), (24., 7.), -0.25, (0., TAU), 1.6, shine.opacity(0.9));
        }
    }
}

fn glow(pen: &mut Pen, middle: At, (wide, high): At, color: Hsla) {
    let steps = (14. * (high / 60.).clamp(1., 2.)).round();
    for step in 0..steps as usize {
        let share = 1. - step as f32 * 0.868 / steps;
        let points = (0..40).map(|corner| {
            let (sin, cos) = (corner as f32 * TAU / 40.).sin_cos();
            (middle.0 + cos * wide * share, middle.1 + sin * high * share)
        });
        pen.polygon(&points.collect::<Vec<_>>(), color.opacity(6. / steps));
    }
}
