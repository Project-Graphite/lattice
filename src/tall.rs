use serde::{Deserialize, Serialize};

const TALL_FROM: f32 = 1.25;
const WIDE_BELOW: f32 = 1.1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowLayout {
    #[default]
    Automatic,
    Wide,
    Tall,
}

impl WindowLayout {
    pub const CHOICES: [(&str, Self); 3] = [
        ("Automatic", Self::Automatic),
        ("Always wide", Self::Wide),
        ("Always tall", Self::Tall),
    ];

    pub fn is_tall(self, was_tall: bool, width: f32, height: f32) -> bool {
        match self {
            Self::Automatic if was_tall => height >= width * WIDE_BELOW,
            Self::Automatic => height >= width * TALL_FROM,
            Self::Wide => false,
            Self::Tall => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_turns_only_when_it_is_clearly_taller_and_not_back_at_the_same_edge() {
        let automatic = WindowLayout::Automatic;
        for (width, height, tall) in [
            (1_080., 1_870., true),
            (760., 1_400., true),
            (1_360., 860., false),
            (1_280., 1_400., false),
            (760., 480., false),
        ] {
            assert_eq!(automatic.is_tall(false, width, height), tall);
        }
        let mut was = false;
        let mut turns = 0;
        for height in [
            1_200., 1_249., 1_251., 1_240., 1_251., 1_200., 1_120., 1_090.,
        ] {
            let now = automatic.is_tall(was, 1_000., height);
            turns += usize::from(now != was);
            was = now;
        }
        assert_eq!((was, turns), (false, 2));
        assert!(!WindowLayout::Wide.is_tall(true, 760., 1_400.));
        assert!(WindowLayout::Tall.is_tall(false, 1_920., 1_080.));
    }
}
