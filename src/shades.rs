use gpui_kit::{Hsla, Rgba, rgb};

const WHITE: u32 = 0xFF_FFFF;
const BLACK: u32 = 0;
const INK: u32 = 0x16_161A;
const GREY: u32 = 0x80_8080;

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

const LIGHT_WORDS: f32 = 5.5;
const DARK_WORDS: f32 = 8.;
const QUIET: f32 = 0.85;

fn ease(words: u32, band: u32) -> f32 {
    let least = if brightness(words) > brightness(band) {
        LIGHT_WORDS
    } else {
        DARK_WORDS
    };
    contrast(words, band) / least
}

pub fn suits_words(band: u32) -> bool {
    [WHITE, INK].iter().any(|&words| ease(words, band) >= 1.)
}

fn best_on(band: u32) -> u32 {
    if ease(WHITE, band) >= 1. { WHITE } else { INK }
}

pub fn number_of(colour: Hsla) -> u32 {
    let Rgba { r, g, b, .. } = Rgba::from(colour);
    let [red, green, blue] = [r, g, b].map(|part| (part.clamp(0., 1.) * 255.).round() as u8);
    u32::from_be_bytes([0, red, green, blue])
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub band: u32,
    pub words: u32,
    pub quiet: u32,
    pub inset: u32,
    pub line: u32,
    pub edge: u32,
    pub selection: (u32, f32),
}

impl Band {
    pub fn new(band: u32, words: u32, is_chosen: bool, code: u32, on_code: &[u32]) -> Self {
        let band = (0..=40)
            .flat_map(|step| [BLACK, WHITE].map(|to| mix(band, to, step as f32 / 40.)))
            .find(|&band| suits_words(band) || ease(words, band) >= 1.)
            .expect("black and white both suit words");
        let words = if ease(words, band) >= 1. {
            words
        } else if is_chosen {
            let hue = Hsla::from(rgb(words));
            (1..=100)
                .flat_map(|step| [1., -1.].map(|way| hue.l + way * step as f32 / 100.))
                .filter(|light| (0. ..=1.).contains(light))
                .map(|l| number_of(Hsla { l, ..hue }))
                .find(|&words| ease(words, band) >= 1.)
                .unwrap_or_else(|| best_on(band))
        } else {
            best_on(band)
        };
        let away = far_from(words);
        let inset = Some(mix(band, away, 0.25))
            .filter(|&inset| contrast(inset, band) >= 1.2)
            .or_else(|| {
                [0.12, 0.1, 0.08, 0.06]
                    .map(|share| mix(band, words, share))
                    .into_iter()
                    .find(|&inset| contrast(words, inset) >= 4.5)
            })
            .unwrap_or(band);
        let quiet = [0.25, 0.2, 0.15, 0.1, 0.05]
            .map(|share| mix(words, band, share))
            .into_iter()
            .find(|&quiet| ease(quiet, band) >= QUIET && contrast(quiet, inset) >= 4.5)
            .unwrap_or(words);
        let selections = [(1.15, 1.12), (1.15, 1.), (1.07, 1.)].into_iter();
        let selection = selections
            .flat_map(|least| [0.3, 0.25, 0.2, 0.15, 0.1].map(|share| (least, share)))
            .flat_map(|(least, share)| [words, GREY, away].map(|over| (least, over, share)))
            .find(|&((on_band, on_code_block), over, share)| {
                let [behind, inside] = [band, code].map(|under| mix(under, over, share));
                [words, quiet].iter().all(|&on| contrast(on, behind) >= 4.5)
                    && on_code.iter().all(|&on| contrast(on, inside) >= 3.5)
                    && contrast(behind, band) >= on_band
                    && contrast(inside, code) >= on_code_block
            })
            .map_or((words, 0.1), |(_, over, share)| (over, share));
        Self {
            band,
            words,
            quiet,
            inset,
            line: mix(band, words, 0.3),
            edge: match away {
                WHITE => mix(band, words, 0.16),
                _ => band,
            },
            selection,
        }
    }
}
