use serde::{Deserialize, Serialize};

pub const RAIL: f32 = 44.;
pub const BOTH_SIDES_FIT: f32 = 1_024.;
const CONTENT_NARROWEST: f32 = 360.;
const CONTENT_SHORTEST: f32 = 150.;
pub const AROUND_THE_BOTTOM: f32 = 62.;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    Left,
    Right,
    Bottom,
    Hidden,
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
pub struct Docks {
    pub left: Dock,
    pub right: Dock,
    pub bottom: Dock,
}

impl Docks {
    pub fn before(panel: Option<&str>, mod_panel: Option<&str>, notes_open: bool) -> Self {
        Self {
            left: Dock {
                open: panel.is_some(),
                shows: panel
                    .and_then(|panel| match panel {
                        "mods" => mod_panel,
                        panel => Some(panel),
                    })
                    .map(str::to_owned),
                size: None,
            },
            right: Dock {
                open: notes_open,
                ..Dock::default()
            },
            bottom: Dock::default(),
        }
    }

    pub fn standard() -> Self {
        Self::before(Some("sessions"), None, false)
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
        let right = right && (!left || width >= BOTH_SIDES_FIT);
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_from_before_opens_with_the_same_look() {
        let docks = Docks::before(Some("git"), None, true);
        assert!(docks.left.open && docks.right.open && !docks.bottom.open);
        assert_eq!(docks.left.shows.as_deref(), Some("git"));
        assert_eq!(
            docks.sizes([true, true, false], 1_360., 860.),
            [Some(300.), Some(320.), None]
        );
        assert_eq!(
            Docks::before(Some("mods"), Some("a/panel/0"), false)
                .left
                .shows
                .as_deref(),
            Some("a/panel/0")
        );
        assert!(!Docks::before(None, None, false).left.open);
    }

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
