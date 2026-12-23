use crate::git::graph::Row;
use crate::theme::ink;
use gpui_kit::*;

const LANE: f32 = 10.;
const LANES: usize = 6;

pub fn graph(row: Row, width: usize, head: bool, cx: &App) -> impl IntoElement + use<> {
    let ink = ink(cx);
    let (line, node, background) = (ink.faint, ink.text, ink.surface);
    let width = width.min(LANES);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let x =
                |lane: usize| bounds.origin.x + px(LANE * lane.min(LANES - 1) as f32 + LANE / 2.);
            let (top, middle, bottom) = (bounds.top(), bounds.center().y, bounds.bottom());
            let halves = row
                .above
                .iter()
                .map(|&edge| (edge, top, middle))
                .chain(row.below.iter().map(|&edge| (edge, middle, bottom)));
            for ((from, to), start, end) in halves {
                let mut path = PathBuilder::stroke(px(1.2));
                path.move_to(point(x(from), start));
                if from == to {
                    path.line_to(point(x(to), end));
                } else {
                    let half = (start + end) / 2.;
                    path.cubic_bezier_to(
                        point(x(to), end),
                        point(x(from), half),
                        point(x(to), half),
                    );
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, line);
                }
            }
            let dot = Bounds::centered_at(point(x(row.column), middle), size(px(7.), px(7.)));
            window.paint_quad(
                fill(dot, if head { background } else { node })
                    .corner_radii(px(3.5))
                    .border_widths(px(1.5))
                    .border_color(node),
            );
        },
    )
    .w(px(LANE * width as f32))
    .h_full()
    .flex_shrink_0()
}
