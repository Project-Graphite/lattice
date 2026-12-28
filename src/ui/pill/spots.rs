use super::{GAP, MARGIN, bounds, place_in, spot, towards};
use crate::settings::{Edge, PillAnchor, PillPlace, PillSize, PillSpot, PillTab};
use crate::ui::windows::screen_name;
use gpui_kit::*;

const EDGES: [Edge; 4] = [Edge::Right, Edge::Left, Edge::Top, Edge::Bottom];
const TOUCHES: Pixels = px(2.);

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub name: String,
    pub whole: Bounds<Pixels>,
    pub room: Bounds<Pixels>,
}

pub fn screens(cx: &App) -> Vec<Screen> {
    let mut displays = cx.displays();
    let first = cx.primary_display().map(|display| display.id());
    displays.sort_by_key(|display| Some(display.id()) != first);
    displays
        .iter()
        .map(|display| Screen {
            name: screen_name(&**display).unwrap_or_default(),
            whole: display.bounds(),
            room: display.visible_bounds(),
        })
        .collect()
}

pub fn layout(screens: &[Screen]) -> String {
    let mut parts = screens
        .iter()
        .map(|Screen { whole, .. }| {
            [whole.left(), whole.top(), whole.right(), whole.bottom()]
                .map(|side| f32::from(side).round().to_string())
                .join(",")
        })
        .collect::<Vec<_>>();
    parts.sort();
    parts.join(";")
}

pub fn anchored(room: Bounds<Pixels>, pill: Bounds<Pixels>) -> PillAnchor {
    let (right, bottom) = towards(room, pill);
    let side = |far, near: Pixels, end: Pixels| f32::from(if far { end } else { near });
    PillAnchor {
        x: side(right, pill.left(), pill.right()),
        y: side(bottom, pill.top(), pill.bottom()),
        right,
        bottom,
    }
}

pub fn origin(anchor: PillAnchor, pill: Size<Pixels>) -> Point<Pixels> {
    let back = |far, length| if far { length } else { px(0.) };
    point(
        px(anchor.x) - back(anchor.right, pill.width),
        px(anchor.y) - back(anchor.bottom, pill.height),
    )
}

pub fn snapped(room: Bounds<Pixels>, pill: Bounds<Pixels>) -> Point<Pixels> {
    let along = |at: Pixels, length: Pixels, from: Pixels, to: Pixels| {
        if at - from < MARGIN * 2. {
            from + MARGIN
        } else if to - at - length < MARGIN * 2. {
            to - length - MARGIN
        } else {
            at
        }
    };
    point(
        along(pill.left(), pill.size.width, room.left(), room.right()),
        along(pill.top(), pill.size.height, room.top(), room.bottom()),
    )
}

pub struct Wanted<'a> {
    pub saved: Option<PillSpot>,
    pub older: Option<Bounds<Pixels>>,
    pub place: PillPlace,
    pub avoids: &'a dyn Fn(&str) -> bool,
}

impl Wanted<'_> {
    pub fn screen<'a>(&self, screens: &'a [Screen], is_tab: bool) -> Option<&'a Screen> {
        let tab = self.saved.and_then(|saved| saved.tab).filter(|_| is_tab);
        let anchor = self.saved.and_then(|saved| saved.anchor);
        let at = tab
            .map(|tab| point(px(tab.x), px(tab.y)))
            .or_else(|| anchor.map(|anchor| point(px(anchor.x), px(anchor.y))))
            .or_else(|| self.older.map(|older| older.center()));
        let allowed = || screens.iter().filter(|screen| !(self.avoids)(&screen.name));
        let holds =
            |screen: &&Screen| at.is_some_and(|at| screen.whole.dilate(TOUCHES).contains(&at));
        allowed()
            .find(holds)
            .or_else(|| allowed().next())
            .or_else(|| screens.iter().find(holds))
            .or_else(|| screens.first())
    }

    pub fn pill(&self, screen: &Screen, size: Size<Pixels>) -> Point<Pixels> {
        let room = screen.room;
        let inside = |at: Point<Pixels>| {
            screen
                .whole
                .contains(&(at + point(size.width / 2., size.height / 2.)))
        };
        let dragged = || {
            let anchor = match self.saved.and_then(|saved| saved.anchor) {
                Some(anchor) => anchor,
                None => anchored(room, self.older?),
            };
            Some(origin(anchor, size)).filter(|at| inside(*at))
        };
        place_in(room, spot(room, self.place, size).or_else(dragged), size)
    }

    pub fn tab(&self, screen: &Screen, screens: &[Screen]) -> PillTab {
        let room = screen.room;
        let on = |edge, share| on_edge(room, edge, share);
        let dragged = self.saved.and_then(|saved| saved.tab).filter(|tab| {
            screen
                .whole
                .dilate(TOUCHES)
                .contains(&point(px(tab.x), px(tab.y)))
        });
        match self.place {
            PillPlace::WhereDragged => {
                dragged.unwrap_or_else(|| on(free_edge(screen, screens), 0.5))
            }
            PillPlace::TopLeft => on(Edge::Left, 0.15),
            PillPlace::Top => on(Edge::Top, 0.5),
            PillPlace::TopRight => on(Edge::Right, 0.15),
            PillPlace::BottomLeft => on(Edge::Left, 0.85),
            PillPlace::Bottom => on(Edge::Bottom, 0.5),
            PillPlace::BottomRight => on(Edge::Right, 0.85),
        }
    }
}

fn free_edge(screen: &Screen, screens: &[Screen]) -> Edge {
    let whole = screen.whole;
    let has_neighbour = |edge: &Edge| {
        let across =
            |a: Bounds<Pixels>, b: Bounds<Pixels>| a.top() < b.bottom() && b.top() < a.bottom();
        let below =
            |a: Bounds<Pixels>, b: Bounds<Pixels>| a.left() < b.right() && b.left() < a.right();
        screens.iter().map(|other| other.whole).any(|other| {
            let near = |a: Pixels, b: Pixels| (a - b).abs() <= TOUCHES;
            match edge {
                Edge::Right => near(other.left(), whole.right()) && across(other, whole),
                Edge::Left => near(other.right(), whole.left()) && across(other, whole),
                Edge::Top => near(other.bottom(), whole.top()) && below(other, whole),
                Edge::Bottom => near(other.top(), whole.bottom()) && below(other, whole),
            }
        })
    };
    let mut edges = EDGES.into_iter();
    edges
        .find(|edge| !has_neighbour(edge))
        .unwrap_or(Edge::Right)
}

fn on_edge(room: Bounds<Pixels>, edge: Edge, share: f32) -> PillTab {
    let (x, y) = (
        room.left() + room.size.width * share,
        room.top() + room.size.height * share,
    );
    let (x, y) = match edge {
        Edge::Left => (room.left(), y),
        Edge::Right => (room.right(), y),
        Edge::Top => (x, room.top()),
        Edge::Bottom => (x, room.bottom()),
    };
    PillTab {
        edge,
        x: x.into(),
        y: y.into(),
    }
}

pub fn nearest_edge(room: Bounds<Pixels>, at: Point<Pixels>) -> PillTab {
    let share = |at: Pixels, from: Pixels, length: Pixels| ((at - from) / length).clamp(0., 1.);
    let far = |edge: &Edge| match edge {
        Edge::Left => (at.x - room.left()).abs(),
        Edge::Right => (room.right() - at.x).abs(),
        Edge::Top => (at.y - room.top()).abs(),
        Edge::Bottom => (room.bottom() - at.y).abs(),
    };
    let edge = EDGES.into_iter().min_by_key(far).unwrap_or(Edge::Right);
    let share = match edge {
        Edge::Left | Edge::Right => share(at.y, room.top(), room.size.height),
        Edge::Top | Edge::Bottom => share(at.x, room.left(), room.size.width),
    };
    on_edge(room, edge, share)
}

pub fn tab_length(size: PillSize) -> Pixels {
    px(match size {
        PillSize::Small => 56.,
        PillSize::Medium => 72.,
        PillSize::Large => 96.,
    })
}

pub fn tab_factor(size: PillSize) -> f32 {
    match size {
        PillSize::Small => 0.75,
        PillSize::Medium => 1.,
        PillSize::Large => 1.5,
    }
}

pub fn tab_bounds(
    room: Bounds<Pixels>,
    tab: PillTab,
    length: Pixels,
    depth: Pixels,
) -> Bounds<Pixels> {
    let centre =
        |at: f32, from: Pixels, to: Pixels| (px(at) - length / 2.).min(to - length).max(from);
    let x = centre(tab.x, room.left(), room.right());
    let y = centre(tab.y, room.top(), room.bottom());
    match tab.edge {
        Edge::Left => Bounds::new(point(room.left(), y), size(depth, length)),
        Edge::Right => Bounds::new(point(room.right() - depth, y), size(depth, length)),
        Edge::Top => Bounds::new(point(x, room.top()), size(length, depth)),
        Edge::Bottom => Bounds::new(point(x, room.bottom() - depth), size(length, depth)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Laid {
    pub window: Bounds<Pixels>,
    pub pill: Bounds<Pixels>,
    pub beside: Option<Bounds<Pixels>>,
}

pub fn most(room: Bounds<Pixels>, pill: Bounds<Pixels>, edge: Option<Edge>) -> Size<Pixels> {
    match edge {
        None => {
            let open = bounds(room, pill, true).size;
            size(open.width, open.height - pill.size.height - GAP)
        }
        Some(_) => size(
            super::OPEN_WIDTH,
            (room.size.height - MARGIN * 2.).min(super::OPEN_HEIGHT),
        ),
    }
}

pub fn lay(
    room: Bounds<Pixels>,
    pill: Bounds<Pixels>,
    edge: Option<Edge>,
    beside: Option<Size<Pixels>>,
) -> Laid {
    let Some(size) = beside else {
        return Laid {
            window: pill,
            pill: Bounds::new(Point::default(), pill.size),
            beside: None,
        };
    };
    let inside =
        |at: Pixels, length: Pixels, from: Pixels, to: Pixels| at.min(to - length).max(from);
    let (right, up) = towards(room, pill);
    let x = match edge {
        Some(Edge::Left) => pill.right() + GAP,
        Some(Edge::Right) => pill.left() - GAP - size.width,
        Some(_) => pill.center().x - size.width / 2.,
        None if right => pill.right() - size.width,
        None => pill.left(),
    };
    let y = match edge {
        Some(Edge::Left | Edge::Right) => pill.center().y - size.height / 2.,
        Some(Edge::Top) => pill.bottom() + GAP,
        Some(Edge::Bottom) => pill.top() - GAP - size.height,
        None if up => pill.top() - GAP - size.height,
        None => pill.bottom() + GAP,
    };
    let beside = Bounds::new(
        point(
            inside(x, size.width, room.left(), room.right()),
            inside(y, size.height, room.top(), room.bottom()),
        ),
        size,
    );
    let window = pill.union(&beside);
    let within = |part: Bounds<Pixels>| Bounds::new(part.origin - window.origin, part.size);
    Laid {
        window,
        pill: within(pill),
        beside: Some(within(beside)),
    }
}

#[cfg(test)]
mod tests {
    use super::super::measure;
    use super::*;
    use std::prelude::v1::test;

    fn area(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    fn screen(name: &str, whole: Bounds<Pixels>) -> Screen {
        let mut room = whole;
        room.size.height -= px(48.);
        Screen {
            name: name.to_owned(),
            whole,
            room,
        }
    }

    fn two() -> Vec<Screen> {
        vec![
            screen("wide", area(0., 0., 1_920., 1_080.)),
            screen("tall", area(1_920., -400., 1_080., 1_920.)),
        ]
    }

    fn nowhere(_: &str) -> bool {
        false
    }

    fn wanted(saved: Option<PillSpot>) -> Wanted<'static> {
        Wanted {
            saved,
            older: None,
            place: PillPlace::WhereDragged,
            avoids: &nowhere,
        }
    }

    #[test]
    fn a_place_is_kept_for_each_arrangement_of_the_screens() {
        let mut turned = two();
        turned.reverse();
        assert_eq!(layout(&two()), layout(&turned));
        assert_ne!(layout(&two()), layout(&two()[..1]));

        let screens = two();
        let on_tall = PillSpot {
            anchor: Some(PillAnchor {
                x: 2_984.,
                y: -384.,
                right: true,
                bottom: false,
            }),
            tab: None,
        };
        let wants = wanted(Some(on_tall));
        let found = wants.screen(&screens, false).unwrap();
        assert_eq!(found.name, "tall");
        for width in [60., 120.] {
            let at = wants.pill(found, size(px(width), px(28.)));
            assert_eq!(at, point(px(2_984. - width), px(-384.)));
        }
    }

    #[test]
    fn a_place_on_a_screen_that_is_gone_or_avoided_moves_to_one_that_is_there() {
        let gone = PillSpot {
            anchor: Some(PillAnchor {
                x: 2_984.,
                y: 100.,
                right: true,
                bottom: false,
            }),
            tab: None,
        };
        let screens = two();
        let pill = size(px(100.), px(28.));
        let wants = wanted(Some(gone));
        let left = wants.screen(&screens[..1], false).unwrap();
        assert_eq!(left.name, "wide");
        assert_eq!(wants.pill(left, pill), point(px(1_804.), px(988.)));
        let avoids = |name: &str| name == "tall";
        let avoiding = Wanted {
            avoids: &avoids,
            ..wanted(Some(gone))
        };
        assert_eq!(avoiding.screen(&screens, false).unwrap().name, "wide");
        let all = |_: &str| true;
        let nothing_left = Wanted {
            avoids: &all,
            ..wanted(Some(gone))
        };
        assert_eq!(nothing_left.screen(&screens, false).unwrap().name, "tall");
    }

    #[test]
    fn a_place_from_an_older_version_keeps_its_corner() {
        let screens = two();
        let older = Bounds::new(point(px(1_654.), px(980.)), measure(PillSize::Medium));
        let wants = Wanted {
            older: Some(older),
            ..wanted(None)
        };
        let found = wants.screen(&screens, false).unwrap();
        let pill = size(px(80.), px(28.));
        assert_eq!(wants.pill(found, pill), point(px(1_824.), px(988.)));
    }

    #[test]
    fn a_pill_let_go_near_an_edge_stands_off_it() {
        let room = area(0., 0., 1_920., 1_032.);
        let pill = size(px(100.), px(28.));
        let at = |x, y| snapped(room, Bounds::new(point(px(x), px(y)), pill));
        assert_eq!(at(1_800., 2.), point(px(1_804.), px(16.)));
        assert_eq!(at(700., 500.), point(px(700.), px(500.)));
    }

    #[test]
    fn a_tab_sits_on_an_edge_without_a_neighbour_and_opens_away_from_it() {
        let screens = two();
        let tab = wanted(None).tab(&screens[0], &screens);
        assert_eq!((tab.edge, tab.x, tab.y), (Edge::Left, 0., 516.));
        let only = wanted(None).tab(&screens[0], &screens[..1]);
        assert_eq!(only.edge, Edge::Right);

        let room = screens[0].room;
        let strip = tab_bounds(room, only, tab_length(PillSize::Medium), px(8.));
        assert_eq!(strip, area(1_912., 480., 8., 72.));
        let laid = lay(room, strip, Some(only.edge), Some(size(px(376.), px(400.))));
        assert_eq!(laid.beside.unwrap(), area(0., 0., 376., 400.));
        assert_eq!(laid.window, area(1_528., 316., 392., 400.));
        let dropped = nearest_edge(room, point(px(960.), px(20.)));
        assert_eq!((dropped.edge, dropped.x), (Edge::Top, 960.));
    }

    #[test]
    fn what_opens_beside_the_pill_keeps_the_pill_in_its_place() {
        let room = area(0., 0., 1_920., 1_032.);
        let panel = size(px(376.), px(300.));
        for (x, y) in [(20., 20.), (1_800., 20.), (20., 980.), (1_800., 980.)] {
            let pill = area(x, y, 100., 28.);
            let laid = lay(room, pill, None, Some(panel));
            assert_eq!(laid.window.origin + laid.pill.origin, pill.origin);
            assert!(room.contains(&laid.window.origin));
            let beside = laid.beside.unwrap();
            assert_eq!(beside.size, panel);
            assert!(!beside.intersects(&laid.pill));
            assert!(beside.size.height <= most(room, pill, None).height);
        }
        let alone = lay(room, area(20., 20., 100., 28.), None, None);
        assert_eq!(alone.window, area(20., 20., 100., 28.));
    }
}
