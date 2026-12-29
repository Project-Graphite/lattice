use super::super::cast::{Pen, along};
use crate::files;
use crate::settings::TablePlace;
use crate::theme::Ink;
use gpui_kit::{Hsla, hsla};

const USUAL: f32 = 156.;
const LIGHTS: f32 = 20.;

pub struct Room {
    pub order: usize,
    pub down: f32,
    pub width: f32,
    pub top: f32,
    pub floor: f32,
    pub bottom: f32,
    pub is_hall: bool,
}

impl Room {
    fn high(&self) -> f32 {
        self.floor - self.top
    }

    fn taller(&self) -> f32 {
        (self.high() / USUAL).max(1.)
    }
}

struct Paints {
    wall: Hsla,
    floor: Hsla,
    far: Hsla,
    near: Hsla,
    light: Hsla,
}

fn paints(place: TablePlace, ink: &Ink, dark: bool) -> Paints {
    let (hue, saturation) = match place {
        TablePlace::Plain | TablePlace::Library => (0.08, 0.16),
        TablePlace::Garden => (0.38, 0.16),
        TablePlace::Space => (0.66, 0.24),
    };
    let tone = |in_dark: f32, in_light: f32| {
        let light = if dark { in_dark } else { in_light };
        hsla(hue, saturation, light, 1.)
    };
    Paints {
        wall: tone(0.115, 0.925),
        floor: tone(0.16, 0.895),
        far: tone(0.165, 0.865),
        near: tone(0.215, 0.80),
        light: if dark {
            hsla(0.11, 0.75, 0.72, 1.)
        } else {
            ink.warning
        },
    }
}

pub fn chance(of: impl std::hash::Hash) -> f32 {
    (files::hashed(of) % 1_000) as f32 / 1_000.
}

pub fn backdrop(pen: &mut Pen, place: TablePlace, room: &Room, ink: &Ink, dark: bool) {
    if place == TablePlace::Plain {
        if room.is_hall {
            plain(pen, room, ink);
        }
        return;
    }
    let paints = paints(place, ink, dark);
    let (width, floor) = (room.width, room.floor);
    pen.block((0., room.top), (width, room.high()), 0., paints.wall);
    match place {
        TablePlace::Plain => {}
        TablePlace::Library => library(pen, room, &paints),
        TablePlace::Garden => garden(pen, room, &paints),
        TablePlace::Space => space(pen, room, &paints),
    }
    let deep = room.bottom - floor;
    pen.block((0., floor), (width, deep), 0., paints.floor);
    match place {
        TablePlace::Library => pen.block((0., floor), (width, 5.), 0., paints.near),
        TablePlace::Garden => {
            pen.block((0., floor), (width, 2.5), 0., paints.near);
            for tuft in 0..(width / 46.) as usize {
                let x = (tuft as f32 + chance((tuft, "x"))) * 46.;
                let y = floor + 1.;
                for lean in [-4., 0., 4.] {
                    pen.line(&[(x, y), (x + lean, y - 8.)], 2., paints.near);
                }
            }
        }
        TablePlace::Space => {
            pen.block((0., floor), (width, 3.), 0., paints.near);
            for seam in 1..(width / 120.) as usize + 1 {
                let x = seam as f32 * 120.;
                let ends = [(x, floor + 3.), (x, room.bottom)];
                pen.line(&ends, 1.2, paints.near);
            }
        }
        TablePlace::Plain => {}
    }
}

fn plain(pen: &mut Pen, room: &Room, ink: &Ink) {
    let (floor, top) = (room.floor, room.top + 8.);
    let arches = ((room.width / 210.) as usize).max(1) | 1;
    let apart = room.width / arches as f32;
    let wide = apart * 0.72;
    for arch in 0..arches {
        let x = (arch as f32 + 0.5) * apart;
        let left = x - wide / 2.;
        let high = floor - top - 10.;
        let frame = ink.raised.blend(ink.outline.opacity(0.7));
        pen.block((left, top), (wide, high), wide / 2., frame);
        let sill = (wide - 24., high - 12.);
        pen.block((left + 12., top + 12.), sill, sill.0 / 2., ink.raised);
        pen.line(&[(x, top + 12.), (x, floor - 60.)], 3., frame);
        for down in [0.42, 0.68] {
            let y = top + high * down;
            pen.line(&[(left + 13., y), (left + wide - 13., y)], 3., frame);
        }
    }
    pen.block((0., floor - 54.), (room.width, 54.), 0., ink.background);
    pen.block((0., floor - 56.), (room.width, 4.), 2., ink.outline);
    pen.block((0., floor), (room.width, 2.), 1., ink.outline_strong);
}

fn library(pen: &mut Pen, room: &Room, paints: &Paints) {
    let (width, wide) = (room.width, 150.);
    let count = (width / wide).ceil() as usize;
    let gap = (width - count as f32 * wide) / 2.;
    let levels = (room.high() / 64.).round() as usize;
    let shelf = (room.high() - 18.) / levels as f32;
    for case in 0..count {
        let left = gap + case as f32 * wide + 5.;
        for level in 0..levels {
            let base = room.top + 18. + (level as f32 + 1.) * shelf;
            pen.block((left, base - 4.), (wide - 10., 4.), 0., paints.near);
            let mut x = left + 5.;
            for book in 0..12 {
                let key = |part: &str| chance((case, level, book, part, room.order));
                let thick = 7. + key("wide") * 7.;
                if x + thick > left + wide - 15. {
                    break;
                }
                if key("gap") > 0.16 {
                    let high = shelf * (0.46 + key("high") * 0.32);
                    let color = Hsla {
                        h: [0.02, 0.08, 0.3, 0.58, 0.75][(key("hue") * 5.) as usize],
                        ..paints.far
                    };
                    pen.block((x, base - 4. - high), (thick - 1.5, high), 1., color);
                    if key("band") > 0.6 {
                        let band = (x, base - 4. - high * 0.8);
                        pen.block(band, (thick - 1.5, 2.), 0., paints.near);
                    }
                }
                x += thick;
            }
        }
        pen.block((left - 5., room.top), (5., room.high()), 0., paints.near);
    }
    for lamp in 0..((width / 460.) as usize).max(1) {
        let lamps = ((width / 460.) as usize).max(1) as f32;
        let x = width * (lamp as f32 + 0.5) / lamps;
        let y = 30. + room.top * 0.6;
        pen.polygon(
            &[
                (x - 14., y),
                (x + 14., y),
                (x + 130., room.floor),
                (x - 130., room.floor),
            ],
            paints.light.opacity(0.05),
        );
        pen.line(&[(x, room.top), (x, y - 12.)], 2., paints.near);
        pen.dot((x, y), 5., paints.light);
        pen.polygon(
            &[
                (x - 6., y - 14.),
                (x + 6., y - 14.),
                (x + 19., y),
                (x - 19., y),
            ],
            paints.near,
        );
    }
}

fn garden(pen: &mut Pen, room: &Room, paints: &Paints) {
    let (width, grown) = (room.width, room.taller().min(2.6));
    for hill in 0..3 {
        let x = width * (0.12 + 0.38 * hill as f32);
        pen.oval(
            (x, room.floor + 14.),
            (width * 0.3, 52. * grown),
            0.,
            paints.far,
        );
    }
    let count = (width / 190.).ceil() as usize;
    for tree in 0..count {
        let key = |part: &str| chance((tree, part, room.order));
        let x = (tree as f32 + 0.2 + key("x") * 0.6) * width / count as f32;
        let high = (62. + key("high") * 44.) * grown;
        let crown = room.floor - high;
        pen.line(&[(x, room.floor), (x, crown)], 6. * grown, paints.near);
        for (across, down, reach) in [(-17., 6., 20.), (17., 8., 19.), (0., -10., 25.)] {
            let at = (x + across * grown, crown + down * grown);
            pen.dot(at, reach * grown, paints.near);
        }
    }
    if room.top > -LIGHTS {
        return;
    }
    let spans = (width / 260.).ceil() as usize;
    for span in 0..spans {
        let from = (span as f32 * width / spans as f32, room.top + 5.);
        let to = (from.0 + width / spans as f32, from.1);
        let sag = (-10. - room.top).clamp(14., 38.);
        let over = ((from.0 + to.0) / 2., from.1 + sag);
        pen.bend(from, over, to, 1.4, paints.near);
        for bulb in 1..6 {
            let (x, y) = along(from, over, to, bulb as f32 / 6.);
            pen.dot((x, y + 5.), 9., paints.light.opacity(0.10));
            pen.dot((x, y + 5.), 3., paints.light);
        }
    }
}

fn space(pen: &mut Pen, room: &Room, paints: &Paints) {
    let (width, high) = (room.width, room.high());
    for star in 0..(width / 13. * room.taller()) as usize {
        let key = |part: &str| chance((star, part, room.order));
        let place = (key("x") * width, room.top + key("y") * high);
        pen.dot(place, 0.7 + key("size") * 0.9, paints.light.opacity(0.35));
    }
    let side = [0.8, 0.28, 0.56][room.order % 3];
    let planet = (width * side, room.top + high * 0.42);
    let ring = |pen: &mut Pen, from: f32| {
        let turn = (from, from + std::f32::consts::PI);
        pen.arc(planet, (62., 13.), -0.3, turn, 4., paints.near);
    };
    ring(pen, std::f32::consts::PI);
    pen.dot(planet, 36., paints.far);
    pen.arc(planet, (27., 27.), 0., (3.4, 4.6), 5., paints.near);
    ring(pen, 0.);
    pen.dot(
        (width * (side - 0.65).abs(), room.top + high * 0.3),
        15.,
        paints.far,
    );
    pen.dot(
        (width * (side - 0.65).abs() - 4., room.top + high * 0.3 - 3.),
        3.5,
        paints.near,
    );
    for strut in 0..(width / 330.).ceil() as usize + 1 {
        let x = strut as f32 * width / (width / 330.).ceil();
        pen.block((x - 3., room.top), (6., high), 0., paints.near);
    }
    pen.block((0., room.top), (width, 6.), 0., paints.near);
}

pub fn alive(pen: &mut Pen, place: TablePlace, room: &Room, time: f32, light: Hsla) {
    let apart = match place {
        TablePlace::Garden => 130.,
        TablePlace::Space => 90.,
        TablePlace::Plain | TablePlace::Library => return,
    };
    for one in 0..(room.width / apart * room.taller()) as usize {
        let key = |part: &str| chance((one, part, room.order));
        let from = (
            30. + key("fx") * (room.width - 60.),
            room.top + 24. + key("fy") * (room.high() - 30.),
        );
        let glow = 0.5 + 0.5 * (time * (0.7 + key("quick")) + key("phase") * 6.).sin();
        if place == TablePlace::Garden {
            let round = time * 0.35 + key("phase") * 6.;
            let to = (
                from.0 + round.sin() * 26.,
                from.1 + (round * 1.7).cos() * 12.,
            );
            pen.dot(to, 5., light.opacity(0.16 * glow));
            pen.dot(to, 1.8, light.opacity(0.25 + 0.75 * glow));
        } else {
            pen.dot(from, 1. + glow * 0.9, light.opacity(0.3 + 0.7 * glow));
        }
    }
}

pub fn light(place: TablePlace, ink: &Ink, dark: bool) -> Hsla {
    paints(place, ink, dark).light
}
