use crate::board::{Bar, Chart, ChartKind, ChartPoint};
use crate::theme::{corner, ink};
use crate::ui::parts::quiet;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const THICK: f32 = 6.;
const TALL: f32 = 96.;
const DOT: f32 = 8.;

fn shown(value: f64) -> String {
    let rounded = (value * 100.).round() / 100.;
    let whole = format!("{}", rounded.abs());
    let (digits, rest) = whole.split_once('.').unwrap_or((&whole, ""));
    let mut grouped = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    let sign = if rounded < 0. { "-" } else { "" };
    let point = if rest.is_empty() { "" } else { "." };
    format!("{sign}{grouped}{point}{rest}")
}

pub(super) fn told(value: f64, unit: Option<&String>) -> String {
    match unit {
        Some(unit) if unit == "%" => format!("{}%", shown(value)),
        Some(unit) => format!("{} {unit}", shown(value)),
        None => shown(value),
    }
}

fn row(name: &str, value: String, share: f32, has_track: bool, cx: &App) -> Div {
    let ink = ink(cx);
    v_flex()
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .justify_between()
                .child(div().min_w_0().child(name.to_owned()))
                .child(quiet(11.5, value, cx).flex_shrink_0()),
        )
        .child(
            div()
                .h(px(THICK))
                .w_full()
                .rounded(corner(3.))
                .when(has_track, |this| this.bg(ink.raised))
                .child(
                    div()
                        .h_full()
                        .w(relative(share))
                        .rounded(corner(3.))
                        .bg(ink.mark),
                ),
        )
}

pub(super) fn so_far(bar: &Bar) -> String {
    match bar.of {
        Some(of) => format!("{} of {}", shown(bar.done), shown(of)),
        None => format!("{}%", shown(bar.done)),
    }
}

pub(super) fn progress(bars: &[Bar], cx: &App) -> Div {
    v_flex().gap_2p5().children(
        bars.iter()
            .map(|bar| row(&bar.text, so_far(bar), bar.share(), true, cx)),
    )
}

fn heights(points: &[ChartPoint]) -> Vec<f32> {
    let values = || points.iter().map(|point| point.value);
    let (least, most) = (
        values().fold(f64::INFINITY, f64::min),
        values().fold(f64::NEG_INFINITY, f64::max),
    );
    let span = most - least;
    values()
        .map(|value| match span > 0. {
            true => ((value - least) / span) as f32,
            false => 0.5,
        })
        .collect()
}

fn line(chart: &Chart, cx: &App) -> Div {
    let ink = ink(cx);
    let (color, surface, grid) = (ink.mark, ink.background, ink.outline);
    let unit = chart.unit.as_ref();
    let heights = heights(&chart.points);
    let values = || chart.points.iter().map(|point| point.value);
    let (least, most) = (
        values().fold(f64::INFINITY, f64::min),
        values().fold(f64::NEG_INFINITY, f64::max),
    );
    let paint = move |place: Bounds<Pixels>, (): (), window: &mut Window, _: &mut App| {
        let inner = place.inset(px(DOT / 2. + 1.));
        for share in [0., 1.] {
            let y = inner.origin.y + inner.size.height * share;
            let rule = Bounds::new(point(place.origin.x, y), size(place.size.width, px(1.)));
            window.paint_quad(fill(rule, grid));
        }
        let last = heights.len().saturating_sub(1).max(1) as f32;
        let spots = heights.iter().enumerate().map(|(at, height)| {
            point(
                inner.origin.x + inner.size.width * (at as f32 / last),
                inner.origin.y + inner.size.height * (1. - height),
            )
        });
        let spots = spots.collect::<Vec<_>>();
        let mut path = PathBuilder::stroke(px(2.));
        for (at, spot) in spots.iter().enumerate() {
            match at {
                0 => path.move_to(*spot),
                _ => path.line_to(*spot),
            }
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
        if let Some(end) = spots.last() {
            for (wide, color) in [(DOT + 4., surface), (DOT, color)] {
                let corner = point(end.x - px(wide / 2.), end.y - px(wide / 2.));
                let dot = Bounds::new(corner, size(px(wide), px(wide)));
                window.paint_quad(fill(dot, color).corner_radii(px(wide / 2.)));
            }
        }
    };
    let ends = [chart.points.first(), chart.points.last()];
    let ends = ends.into_iter().flatten().map(|point| {
        quiet(
            11.5,
            format!("{}: {}", point.name, told(point.value, unit)),
            cx,
        )
    });
    v_flex()
        .gap_1()
        .child(quiet(
            11.5,
            format!("{} to {}", told(least, unit), told(most, unit)),
            cx,
        ))
        .child(
            div()
                .w_full()
                .h(px(TALL))
                .child(canvas(|_, _, _| (), paint).size_full()),
        )
        .child(h_flex().gap_2().justify_between().children(ends))
}

pub(super) fn chart(chart: &Chart, cx: &App) -> Div {
    if chart.kind == ChartKind::Line {
        return line(chart, cx);
    }
    let sizes = chart.points.iter().map(|point| point.value.max(0.));
    let most = sizes.clone().fold(0., f64::max);
    v_flex()
        .gap_2p5()
        .children(chart.points.iter().zip(sizes).map(|(point, size)| {
            let share = if most > 0. { size / most } else { 0. };
            let value = told(point.value, chart.unit.as_ref());
            row(&point.name, value, share as f32, false, cx)
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn numbers_are_written_to_be_read() {
        for (value, written) in [
            (0., "0"),
            (12., "12"),
            (1_234.5, "1,234.5"),
            (-1_000_000., "-1,000,000"),
            (0.128, "0.13"),
        ] {
            assert_eq!(shown(value), written);
        }
        assert_eq!(told(80., Some(&"%".to_owned())), "80%");
        assert_eq!(told(80., Some(&"ms".to_owned())), "80 ms");
        let points = |values: &[f64]| {
            let points = values.iter().map(|&value| ChartPoint {
                name: String::new(),
                value,
            });
            heights(&points.collect::<Vec<_>>())
        };
        assert_eq!(points(&[2., 4., 3.]), [0., 1., 0.5]);
        assert_eq!(points(&[2., 2.]), [0.5, 0.5]);
    }
}
