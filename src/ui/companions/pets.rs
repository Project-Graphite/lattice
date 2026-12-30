use super::super::cast::{At, Pen, blinking, mixed};
use crate::seats::Mood;
use crate::settings::Companions;
use gpui_kit::{Hsla, rgb};
use std::f32::consts::{PI, TAU};

const SCARVES: [u32; 6] = [0xE5484D, 0xF5A524, 0x30A46C, 0x3E8FD8, 0x8E6FD8, 0xD8598F];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pet {
    Bear,
    Pup,
    Cat,
    Fox,
    Bunny,
    Penguin,
}

impl Pet {
    pub const ALL: [Self; 6] = [
        Self::Bear,
        Self::Pup,
        Self::Cat,
        Self::Fox,
        Self::Bunny,
        Self::Penguin,
    ];

    pub fn of(company: Companions, look: u64) -> Option<Self> {
        match company {
            Companions::Bears => Some(Self::Bear),
            Companions::Pups => Some(Self::Pup),
            Companions::Cats => Some(Self::Cat),
            Companions::Foxes => Some(Self::Fox),
            Companions::Bunnies => Some(Self::Bunny),
            Companions::Penguins => Some(Self::Penguin),
            Companions::Mixed => Some(Self::ALL[look as usize % Self::ALL.len()]),
            Companions::Characters | Companions::Nobody => None,
        }
    }

    fn furs(self) -> [u32; 4] {
        match self {
            Self::Bear => [0x9A6A44, 0x6F4E37, 0xC79A6B, 0xE2D2B8],
            Self::Pup => [0xD29A55, 0xE6C897, 0x7A5A44, 0xBFB7AD],
            Self::Cat => [0xE08E45, 0x7C7C88, 0x5A5A66, 0xE9DCC6],
            Self::Fox => [0xD9682F, 0xC24E2A, 0xE0D8CC, 0x8C8F99],
            Self::Bunny => [0xE4DCD0, 0xB9A48E, 0x8E8A92, 0xD9B99B],
            Self::Penguin => [0x4A5364, 0x5C6F8C, 0x6A6472, 0x3F5A6B],
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Manner {
    pub mood: Mood,
    pub gait: Option<f32>,
    pub left: bool,
    pub startled: bool,
    pub dizzy: bool,
    pub happy: bool,
    pub asleep: f32,
    pub waves: f32,
    pub time: f32,
}

fn shaded(color: Hsla, by: f32) -> Hsla {
    Hsla {
        l: (color.l + by).clamp(0., 1.),
        ..color
    }
}

struct Coat {
    fur: Hsla,
    far: Hsla,
    pale: Hsla,
    scarf: Hsla,
    night: Hsla,
}

pub fn draw(pen: &mut Pen, (pet, look): (Pet, u64), manner: Manner) {
    let fur: Hsla = rgb(pet.furs()[(look >> 8) as usize % 4]).into();
    let coat = Coat {
        fur,
        far: shaded(fur, -0.1),
        pale: shaded(fur, 0.16),
        scarf: rgb(SCARVES[(look >> 16) as usize % SCARVES.len()]).into(),
        night: rgb(0x1B1B20).into(),
    };
    if pet == Pet::Penguin {
        penguin(pen, look, manner, &coat);
    } else {
        on_four_legs(pen, (pet, look), manner, &coat);
    }
}

fn eye(pen: &mut Pen, at: impl Fn(f32, f32) -> At, look: u64, manner: Manner, night: Hsla) {
    if manner.dizzy {
        let coil = (0..=24).map(|step| {
            let share = step as f32 / 24.;
            let (sin, cos) = (share * 2.2 * TAU + manner.time * 7.).sin_cos();
            at(cos * share * 6., sin * share * 6.)
        });
        pen.line(&coil.collect::<Vec<_>>(), 1.6, night);
    } else if manner.startled {
        pen.dot(at(0., 0.), 6., rgb(0xFFFFFF).into());
        pen.dot(at(1., 0.), 2.8, night);
    } else if manner.asleep > 0.5 {
        pen.bend(at(-4., 0.), at(0., 4.), at(4., 0.), 2.2, night);
    } else if manner.happy {
        pen.bend(at(-4., 1.5), at(0., -5.), at(4., 1.5), 2.4, night);
    } else if manner.mood == Mood::Broken {
        pen.line(&[at(-3., -3.), at(3., 3.)], 2.2, night);
        pen.line(&[at(-3., 3.), at(3., -3.)], 2.2, night);
    } else if manner.asleep > 0. || blinking(manner.time + (look % 7) as f32) {
        pen.line(&[at(-3., 0.), at(3., 0.)], 2.2, night);
    } else {
        pen.dot(at(0., 0.), 2.8, night);
    }
}

fn hat(pen: &mut Pen, at: impl Fn(f32, f32) -> At, coat: &Coat) {
    pen.oval(at(0., 0.), (12.5, 5.5), 0., coat.scarf);
    pen.dot(at(0., -7.), 4., coat.pale);
}

fn on_four_legs(pen: &mut Pen, (pet, look): (Pet, u64), manner: Manner, coat: &Coat) {
    let Manner {
        gait,
        left,
        asleep,
        time,
        ..
    } = manner;
    let at = |x: f32, y: f32| -> At { (if left { 100. - x } else { x }, y) };
    let turned = |turn: f32| if left { -turn } else { turn };
    let calls = !manner.startled && manner.mood == Mood::Calling;
    let low = 17. * asleep;
    let breath = match gait {
        Some(gait) if pet == Pet::Bunny => (gait * 0.6).sin().abs() * -7.,
        Some(gait) => gait.sin().abs() * -2.,
        None => (time * 1.6).sin() * 0.7,
    };
    let body = 63. + low * 0.9 + breath;
    let (hx, hy) = (75., 41. + low * 1.7 + breath);
    let up = 1. - asleep;

    match pet {
        Pet::Bear => pen.dot(at(23., body - 6.), 5.5, coat.far),
        Pet::Bunny => pen.dot(at(22., body - 5.), 7., coat.pale),
        Pet::Pup => {
            let wags = if gait.is_some() || manner.happy {
                (time * 9.).sin() * 5.
            } else {
                (time * 1.6).sin() * 1.5
            };
            pen.bend(
                at(27., body - 4.),
                at(12., body - 8.),
                at(13. + wags * up, body - 27. + low),
                6.5,
                coat.far,
            );
        }
        Pet::Cat => {
            let sway = (time * 1.8).sin() * 5.;
            pen.bend(
                at(27., body),
                mixed(at(2., body - 6.), at(6., 98.), asleep),
                mixed(at(13. + sway, body - 41.), at(40., 96.), asleep),
                5.5,
                coat.far,
            );
        }
        _ => {
            let sway = (time * 1.8).sin() * 4.;
            let over = mixed(at(2., body + 2.), at(2., 99.), asleep);
            let tip = mixed(at(9. + sway, body - 27.), at(38., 95.), asleep);
            pen.bend(at(28., body), over, tip, 12., coat.far);
            pen.dot(tip, 6.5, coat.pale);
        }
    }
    let leg = |pen: &mut Pen, x: f32, phase: f32, color: Hsla| {
        let (swing, lift) = gait.map_or((0., 0.), |gait| {
            let (sin, cos) = (gait + phase).sin_cos();
            (sin * 7., cos.max(0.) * 4.)
        });
        pen.line(&[at(x, body + 6.), at(x + swing, 94. - lift)], 9., color);
    };
    if asleep < 0.95 {
        leg(pen, 41., PI, coat.far.opacity(up));
        leg(pen, 67., 0., coat.far.opacity(up));
    }
    pen.oval(at(49., body), (28., 17.5), 0., coat.fur);
    if asleep > 0. {
        pen.oval(at(70., 94.), (12., 5.), 0., coat.far.opacity(asleep));
    }
    if asleep < 0.95 {
        let fur = coat.fur.opacity(up);
        leg(pen, 33., 0., fur);
        if calls {
            let wave = (time * 7.).sin() * 5. * manner.waves;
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
    pen.line(&[at(61., hy + 14.), at(82., hy + 17.)], 7., coat.scarf);
    if asleep < 0.95 {
        let scarf = coat.scarf.opacity(up);
        pen.line(&[at(63., hy + 16.), at(58., hy + 30.)], 6., scarf);
    }

    match pet {
        Pet::Bear => {
            for x in [hx - 12., hx + 9.] {
                pen.dot(at(x, hy - 14.), 6.5, coat.fur);
                pen.dot(at(x, hy - 14.), 3.2, coat.pale);
            }
        }
        Pet::Bunny => {
            let back = 0.25 + asleep * 1.1 + breath.abs() * 0.05;
            for (x, lean, color) in [(4., 0.1, coat.far), (-6., 0., coat.fur)] {
                let turn = back - lean;
                let (sin, cos) = turn.sin_cos();
                let middle = at(hx + x - sin * 24., hy - cos * 24.);
                pen.oval(middle, (5., 16.), turned(-turn), color);
                pen.oval(middle, (2.2, 11.), turned(-turn), coat.pale);
            }
        }
        Pet::Cat | Pet::Fox => {
            for (x, lean) in [(hx - 9., -4.), (hx + 8., 4.)] {
                let tip = at(x + lean, hy - if pet == Pet::Fox { 29. } else { 26. });
                pen.polygon(&[at(x - 7., hy - 9.), tip, at(x + 7., hy - 11.)], coat.fur);
                if pet == Pet::Fox {
                    let dark = [
                        at(x + lean * 0.4 - 3.5, hy - 19.5),
                        tip,
                        at(x + lean * 0.4 + 3.5, hy - 20.),
                    ];
                    pen.polygon(&dark, coat.night);
                }
            }
        }
        _ => {}
    }
    pen.dot(at(hx, hy), 17., coat.fur);
    let (reach, nose) = match pet {
        Pet::Bear => (9., 3.2),
        Pet::Pup => (12., 3.4),
        Pet::Fox => (13., 2.8),
        Pet::Bunny => (6.5, 1.9),
        _ => (7., 2.),
    };
    let thick = if pet == Pet::Fox { 5.4 } else { 7. };
    pen.oval(at(hx + 10., hy + 6.), (reach, thick), 0., coat.pale);
    pen.dot(at(hx + 9. + reach, hy + 3.), nose, coat.night);
    match pet {
        Pet::Pup => pen.oval(at(hx - 11., hy + 1.), (6.5, 13.), turned(0.22), coat.far),
        Pet::Cat | Pet::Bunny => {
            for y in [4., 8.] {
                pen.line(
                    &[at(hx + 12., hy + y), at(hx + 25., hy + y * 1.6 - 3.)],
                    1.1,
                    coat.night,
                );
            }
        }
        _ => {}
    }
    if matches!(pet, Pet::Bear | Pet::Pup) && look % 5 < 2 {
        hat(pen, |x, y| at(hx - 1. + x, hy - 14. + y), coat);
    }
    eye(
        pen,
        |x, y| at(hx + 4. + x, hy - 3. + y),
        look,
        manner,
        coat.night,
    );
}

fn penguin(pen: &mut Pen, look: u64, manner: Manner, coat: &Coat) {
    let Manner {
        gait,
        left,
        asleep,
        time,
        ..
    } = manner;
    let at = |x: f32, y: f32| -> At { (if left { 100. - x } else { x }, y) };
    let turned = |turn: f32| if left { -turn } else { turn };
    let (orange, white): (Hsla, Hsla) = (rgb(0xF0932B).into(), rgb(0xF2EFE8).into());
    let calls = !manner.startled && manner.mood == Mood::Calling;
    let rocks = gait.map_or(0., |gait| (gait * 0.6).sin());
    let breath = match gait {
        Some(_) => rocks.abs() * -2.,
        None => (time * 1.6).sin() * 0.7,
    };
    for (x, side) in [(42., 1.), (60., -1.)] {
        let lift = (rocks * side).max(0.) * 5.;
        pen.oval(at(x + 3., 96. - lift), (9., 3.8), 0., orange);
    }
    let lean = rocks * 4.;
    let body = 66. + asleep * 6. + breath;
    let (hx, hy) = (51. + lean, 30. + asleep * 15. + breath);
    let flaps = if manner.happy {
        (time * 16.).sin() * 5. - 8.
    } else {
        rocks * 3.
    };
    pen.line(
        &[
            at(68., body - 14.),
            at(81. - asleep * 6., body + 8. + flaps),
        ],
        8.,
        coat.far,
    );
    pen.oval(
        at(50. + lean * 0.5, body),
        (25. + asleep * 4., 31. - asleep * 5.),
        0.,
        coat.fur,
    );
    pen.oval(
        at(56. + lean * 0.5, body + 4.),
        (17. + asleep * 3., 25. - asleep * 4.),
        0.,
        white,
    );
    pen.dot(at(hx, hy), 19., coat.fur);
    pen.oval(at(hx + 8., hy + 3.), (10.5, 11.), 0., white);
    pen.polygon(
        &[
            at(hx + 15., hy - 1.),
            at(hx + 30., hy + 4.),
            at(hx + 15., hy + 8.),
        ],
        orange,
    );
    pen.line(
        &[at(hx - 15., hy + 17.), at(hx + 14., hy + 19.)],
        7.,
        coat.scarf,
    );
    pen.line(
        &[at(hx - 10., hy + 19.), at(hx - 14., hy + 33.)],
        6.,
        coat.scarf,
    );
    let hand = if calls {
        at(12., 34. + (time * 7.).sin() * 5. * manner.waves)
    } else {
        at(21. + asleep * 4., body + 10. + flaps)
    };
    pen.line(&[at(30., body - 13.), hand], 9., coat.far);
    if look % 5 < 2 {
        hat(pen, |x, y| at(hx - 2. + x, hy - 16. + y), coat);
    }
    pen.oval(at(hx - 9., hy + 4.), (3.4, 2.2), turned(0.2), coat.far);
    eye(
        pen,
        |x, y| at(hx + 8. + x, hy - 3. + y),
        look,
        manner,
        coat.night,
    );
}
