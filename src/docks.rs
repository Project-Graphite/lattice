use serde::{Deserialize, Serialize};

pub const RAIL: f32 = 44.;
const BOTH_SIDES_FIT: f32 = 1_024.;
const CONTENT_NARROWEST: f32 = 360.;
const CONTENT_SHORTEST: f32 = 150.;
const BAND_SHORTEST: f32 = 160.;
pub const AROUND_THE_BOTTOM: f32 = 62.;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    Left,
    Right,
    Bottom,
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    Top,
    Bottom,
}

impl Area {
    pub const SHOWN: [Self; 3] = [Self::Left, Self::Right, Self::Bottom];

    pub fn standard(panel: &str) -> Self {
        if panel == "notes" {
            Self::Right
        } else {
            Self::Left
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Right => "Right",
            Self::Bottom => "Bottom",
            Self::Hidden => "Hidden",
        }
    }

    fn limits(self) -> (f32, f32, f32) {
        match self {
            Self::Left => (220., 300., 560.),
            Self::Right => (240., 320., 640.),
            Self::Bottom | Self::Hidden => (120., 260., f32::MAX),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dock {
    pub open: bool,
    pub shows: Option<String>,
    pub size: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stacked {
    pub band: Option<f32>,
    pub left_share: Option<f32>,
    pub bottom: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Docks {
    pub left: Dock,
    pub right: Dock,
    pub bottom: Dock,
    pub stacked: Stacked,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub sizes: [Option<f32>; 3],
    pub band: f32,
}

pub fn both_fit(width: f32, tall: bool) -> bool {
    if tall {
        width - RAIL > Area::Left.limits().0 + Area::Right.limits().0
    } else {
        width >= BOTH_SIDES_FIT
    }
}

impl Docks {
    pub fn standard() -> Self {
        Self {
            left: Dock {
                open: true,
                shows: Some("sessions".to_owned()),
                size: None,
            },
            ..Self::default()
        }
    }

    pub fn at(&self, area: Area) -> &Dock {
        match area {
            Area::Left => &self.left,
            Area::Right => &self.right,
            Area::Bottom | Area::Hidden => &self.bottom,
        }
    }

    pub fn at_mut(&mut self, area: Area) -> &mut Dock {
        match area {
            Area::Left => &mut self.left,
            Area::Right => &mut self.right,
            Area::Bottom | Area::Hidden => &mut self.bottom,
        }
    }

    pub fn dragged_to(&mut self, area: Area, size: f32) {
        let (smallest, _, largest) = area.limits();
        let dock = self.at_mut(area);
        dock.open = size >= smallest / 2.;
        if dock.open {
            dock.size = Some(size.clamp(smallest, largest));
        }
    }

    pub fn sizes(&self, open: [bool; 3], width: f32, height: f32) -> [Option<f32>; 3] {
        let wanted = |area: Area| {
            let (smallest, standard, largest) = area.limits();
            self.at(area)
                .size
                .unwrap_or(standard)
                .clamp(smallest, largest)
        };
        let [left, right, bottom] = open;
        let right = right && (!left || both_fit(width, false));
        let mut left = left.then(|| wanted(Area::Left));
        let mut right = right.then(|| wanted(Area::Right));
        let mut over = left.unwrap_or_default() + right.unwrap_or_default()
            - (width - RAIL - CONTENT_NARROWEST);
        for (size, area) in [(&mut right, Area::Right), (&mut left, Area::Left)] {
            if let Some(size) = size {
                let given = over.clamp(0., *size - area.limits().0);
                *size -= given;
                over -= given;
            }
        }
        let tallest = (height - AROUND_THE_BOTTOM - CONTENT_SHORTEST).max(Area::Bottom.limits().0);
        let bottom = bottom.then(|| wanted(Area::Bottom).min(tallest));
        [left, right, bottom]
    }

    pub fn placed(&self, open: [bool; 3], width: f32, height: f32, tall: bool) -> Placed {
        if !tall {
            return Placed {
                sizes: self.sizes(open, width, height),
                band: 0.,
            };
        }
        let [left, right, bottom] = open;
        let right = right && (!left || both_fit(width, true));
        let lowest = Area::Bottom.limits().0;
        let mut below = bottom.then(|| {
            let standard = (height * 0.2).clamp(200., 380.);
            self.stacked.bottom.unwrap_or(standard).max(lowest)
        });
        let mut band = if left || right {
            let standard = (height * 0.26).clamp(240., 480.);
            self.stacked.band.unwrap_or(standard).max(BAND_SHORTEST)
        } else {
            0.
        };
        let mut over =
            below.unwrap_or_default() + band - (height - AROUND_THE_BOTTOM - CONTENT_SHORTEST);
        if let Some(size) = &mut below {
            let given = over.clamp(0., *size - lowest);
            *size -= given;
            over -= given;
        }
        if band > 0. {
            band -= over.clamp(0., band - BAND_SHORTEST);
        }
        let room = width - RAIL;
        let beside = match (left, right) {
            (true, true) => self.left_in_band(room),
            (true, false) => room,
            _ => 0.,
        };
        Placed {
            sizes: [
                left.then_some(beside),
                right.then_some(if left { room - beside - 1. } else { room }),
                below,
            ],
            band,
        }
    }

    fn left_in_band(&self, room: f32) -> f32 {
        let [left, right] = [Area::Left, Area::Right].map(|area| area.limits().0);
        let share = self.stacked.left_share.unwrap_or(0.5);
        (room * share).clamp(left, (room - right - 1.).max(left))
    }

    pub fn band_dragged_to(&mut self, sides: [bool; 2], size: f32) {
        let open = size >= BAND_SHORTEST / 2.;
        for (dock, is_in) in [&mut self.left, &mut self.right].into_iter().zip(sides) {
            if is_in {
                dock.open = open;
            }
        }
        if open {
            self.stacked.band = Some(size.max(BAND_SHORTEST));
        }
    }

    pub fn bottom_dragged_to(&mut self, size: f32) {
        let smallest = Area::Bottom.limits().0;
        self.bottom.open = size >= smallest / 2.;
        if self.bottom.open {
            self.stacked.bottom = Some(size.max(smallest));
        }
    }

    pub fn band_shared_at(&mut self, width: f32, room: f32) {
        self.stacked.left_share = Some(width / room);
        self.stacked.left_share = Some(self.left_in_band(room) / room);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_window_keeps_room_for_the_tabs() {
        let docks = Docks::default();
        assert_eq!(
            docks.sizes([true, true, true], 900., 600.),
            [Some(300.), None, Some(260.)]
        );
        assert_eq!(
            docks.sizes([false, true, false], 900., 600.),
            [None, Some(320.), None]
        );
        let mut wide = Docks::default();
        wide.left.size = Some(560.);
        wide.right.size = Some(640.);
        let [left, right, _] = wide.sizes([true, true, false], 1_100., 600.);
        assert_eq!(left.unwrap() + right.unwrap(), 1_100. - RAIL - 360.);
        assert_eq!(right, Some(240.));
        assert_eq!(docks.sizes([false, false, true], 900., 400.)[2], Some(188.));
    }

    #[test]
    fn a_tall_window_puts_both_sides_in_one_band_and_gives_the_content_its_width() {
        let docks = Docks::default();
        let placed = |docks: &Docks, open, width, height| docks.placed(open, width, height, true);
        let both = placed(&docks, [true, true, true], 1_080., 1_870.);
        assert_eq!(both.sizes, [Some(518.), Some(517.), Some(374.)]);
        assert_eq!(both.band, 480.);
        let one = placed(&docks, [false, true, false], 1_080., 1_870.);
        assert_eq!(one.sizes, [None, Some(1_036.), None]);
        let none = placed(&docks, [false, false, true], 760., 1_400.);
        assert_eq!((none.band, none.sizes[2]), (0., Some(280.)));
        let zoomed = placed(&docks, [true, true, false], 480., 900.);
        assert_eq!(zoomed.sizes, [Some(436.), None, None]);
        let low = placed(&docks, [true, true, true], 760., 480.);
        assert_eq!((low.band, low.sizes[2]), (160., Some(120.)));
    }

    #[test]
    fn what_is_dragged_in_a_tall_window_leaves_the_wide_sizes_alone() {
        let mut docks = Docks::standard();
        docks.dragged_to(Area::Left, 400.);
        docks.right.open = true;
        let wide = docks.clone();
        docks.band_dragged_to([true, true], 700.);
        docks.bottom_dragged_to(500.);
        docks.band_shared_at(300., 1_036.);
        let placed = |docks: &Docks| {
            let placed = docks.placed([true; 3], 1_080., 1_870., true);
            (placed.band, placed.sizes.map(|size| size.unwrap().round()))
        };
        assert_eq!(placed(&docks), (700., [300., 735., 500.]));
        docks.band_shared_at(10., 1_036.);
        assert_eq!(placed(&docks).1[0], 220.);
        docks.band_dragged_to([true, true], 60.);
        assert!(!docks.left.open && !docks.right.open);
        docks.band_dragged_to([true, true], 300.);
        docks.bottom_dragged_to(20.);
        assert_eq!(docks.stacked.band, Some(300.));
        docks.stacked = Stacked::default();
        assert_eq!(docks, wide);
    }

    #[test]
    fn docks_saved_before_there_was_a_tall_window_still_load() {
        let saved = r#"{"left": {"open": true, "shows": "git", "size": 410.0}}"#;
        let docks = serde_json::from_str::<Docks>(saved).unwrap();
        assert_eq!(docks.left.size, Some(410.));
        assert_eq!(docks.stacked, Stacked::default());
        let kept = serde_json::to_value(&docks).unwrap();
        assert_eq!(kept["left"]["size"], 410.);
    }

    #[test]
    fn a_divider_dragged_far_enough_closes_its_area_and_brings_it_back() {
        let mut docks = Docks::standard();
        docks.dragged_to(Area::Left, 400.);
        assert_eq!((docks.left.open, docks.left.size), (true, Some(400.)));
        docks.dragged_to(Area::Left, 150.);
        assert_eq!((docks.left.open, docks.left.size), (true, Some(220.)));
        docks.dragged_to(Area::Left, 90.);
        assert_eq!((docks.left.open, docks.left.size), (false, Some(220.)));
        docks.dragged_to(Area::Left, 250.);
        assert_eq!((docks.left.open, docks.left.size), (true, Some(250.)));
    }
}
