const WHITE: u32 = 0xFF_FFFF;
const BLACK: u32 = 0;
const INK: u32 = 0x16_161A;

fn parts(colour: u32) -> [u8; 3] {
    let [_, red, green, blue] = colour.to_be_bytes();
    [red, green, blue]
}

pub fn brightness(colour: u32) -> f32 {
    let [red, green, blue] = parts(colour).map(|part| {
        let part = f32::from(part) / 255.;
        if part <= 0.039_28 {
            part / 12.92
        } else {
            ((part + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

pub fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (brightness(a), brightness(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

pub fn mix(from: u32, to: u32, share: f32) -> u32 {
    let (from, to) = (parts(from), parts(to));
    let mixed = std::array::from_fn::<_, 3, _>(|at| {
        let (from, to) = (f32::from(from[at]), f32::from(to[at]));
        (from + (to - from) * share).round() as u8
    });
    u32::from_be_bytes([0, mixed[0], mixed[1], mixed[2]])
}

pub fn far_from(behind: u32) -> u32 {
    if contrast(WHITE, behind) >= contrast(BLACK, behind) {
        WHITE
    } else {
        BLACK
    }
}

pub fn readable(colour: u32, behind: &[u32], least: f32) -> u32 {
    let far = far_from(behind[0]);
    (0..=40)
        .map(|step| mix(colour, far, step as f32 / 40.))
        .find(|&colour| {
            behind
                .iter()
                .all(|&behind| contrast(colour, behind) >= least)
        })
        .unwrap_or(far)
}

pub fn words_on(behind: u32) -> u32 {
    readable(
        if far_from(behind) == WHITE {
            WHITE
        } else {
            INK
        },
        &[behind],
        4.5,
    )
}
