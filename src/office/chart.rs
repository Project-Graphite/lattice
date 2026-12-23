use super::color::{Color, Theme};
use super::numbers;
use super::package::Package;
use super::xml::{
    self, Node, attr, escaped, find, inner_text, is_on, kid, kids, name, numeric, under, val,
};
use std::f32::consts::PI;
use std::fmt::Write as _;

const TEXT: f32 = 11.5;
const LETTER: f32 = 6.2;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Bar,
    Line,
    Area,
    Pie,
    Points,
}

#[derive(Clone, Copy, PartialEq)]
enum Pile {
    No,
    Up,
    Full,
}

struct Series {
    kind: Kind,
    name: String,
    values: Vec<Option<f64>>,
    across: Vec<Option<f64>>,
    color: Color,
    parts: Vec<(usize, Color)>,
    labelled: bool,
    lined: bool,
    format: String,
}

struct Chart {
    title: Option<String>,
    names: Vec<String>,
    series: Vec<Series>,
    sideways: bool,
    pile: Pile,
    gap: f32,
    overlap: f32,
    hole: f32,
    legend: Option<&'static str>,
    lowest: Option<f64>,
    highest: Option<f64>,
    titles: [Option<String>; 2],
    format: Option<String>,
}

fn cached(holder: Node) -> Vec<Option<String>> {
    let Some(cache) = holder.descendants().find(|node| {
        matches!(
            name(*node),
            "strCache" | "numCache" | "strLit" | "numLit" | "lvl"
        )
    }) else {
        return Vec::new();
    };
    let count = val(cache, "ptCount")
        .or_else(|| val(cache.parent_element()?, "ptCount"))
        .and_then(|count| count.parse::<usize>().ok())
        .unwrap_or_default()
        .min(20_000);
    let mut points = vec![None; count];
    for point in kids(cache).into_iter().filter(|node| name(*node) == "pt") {
        if let Some(at) = numeric::<usize>(point, "idx").filter(|at| *at < 20_000) {
            if at >= points.len() {
                points.resize(at + 1, None);
            }
            points[at] = kid(point, "v").map(inner_text);
        }
    }
    points
}

fn values(holder: Option<Node>) -> Vec<Option<f64>> {
    holder
        .map(cached)
        .unwrap_or_default()
        .into_iter()
        .map(|value| value?.trim().parse().ok())
        .collect()
}

fn words(holder: Node) -> Option<String> {
    let text = holder
        .descendants()
        .filter(|node| matches!(name(*node), "t" | "v"))
        .map(inner_text)
        .collect::<String>();
    (!text.trim().is_empty()).then_some(text)
}

fn painted(node: Node, theme: &Theme) -> Option<Color> {
    let looks = kid(node, "spPr")?;
    let solid = |node: Node| {
        kids(node).into_iter().find_map(|fill| match name(fill) {
            "solidFill" => theme.color_in(fill, None),
            "gradFill" => find(fill, "gs").and_then(|stop| theme.color_in(stop, None)),
            _ => None,
        })
    };
    solid(looks).or_else(|| solid(kid(looks, "ln")?))
}

impl Chart {
    fn read(root: Node, theme: &Theme) -> Option<Self> {
        let chart = kid(root, "chart")?;
        let area = kid(chart, "plotArea")?;
        let mut read = Self {
            title: kid(chart, "title").map(|title| words(title).unwrap_or_default()),
            names: Vec::new(),
            series: Vec::new(),
            sideways: false,
            pile: Pile::No,
            gap: 1.5,
            overlap: 0.,
            hole: 0.,
            legend: kid(chart, "legend").map(|legend| match val(legend, "legendPos") {
                Some("r" | "tr") => "right",
                Some("l") => "right",
                Some("t") => "top",
                _ => "bottom",
            }),
            lowest: None,
            highest: None,
            titles: [None, None],
            format: None,
        };
        for part in kids(area) {
            let kind = match name(part) {
                "barChart" | "bar3DChart" => Kind::Bar,
                "lineChart" | "line3DChart" | "stockChart" | "radarChart" => Kind::Line,
                "areaChart" | "area3DChart" => Kind::Area,
                "pieChart" | "pie3DChart" | "ofPieChart" => Kind::Pie,
                "doughnutChart" => {
                    read.hole = val(part, "holeSize")
                        .and_then(|size| size.parse::<f32>().ok())
                        .unwrap_or(50.)
                        / 100.;
                    Kind::Pie
                }
                "scatterChart" | "bubbleChart" => Kind::Points,
                "valAx" => {
                    let scale = kid(part, "scaling");
                    let edge = |which| val(scale?, which)?.parse().ok();
                    read.lowest = read.lowest.or_else(|| edge("min"));
                    read.highest = read.highest.or_else(|| edge("max"));
                    if read.titles[1].is_none() {
                        read.titles[1] = kid(part, "title").and_then(words);
                    }
                    if read.format.is_none() {
                        read.format = kid(part, "numFmt")
                            .filter(|format| {
                                !attr(*format, "sourceLinked").is_some_and(|on| is_on(Some(on)))
                            })
                            .and_then(|format| attr(format, "formatCode"))
                            .map(str::to_owned);
                    }
                    continue;
                }
                "catAx" | "dateAx" => {
                    read.titles[0] = kid(part, "title").and_then(words);
                    continue;
                }
                _ => continue,
            };
            if kind == Kind::Bar {
                read.sideways = val(part, "barDir") == Some("bar");
                let share = |which| {
                    val(part, which)?
                        .trim_end_matches('%')
                        .parse::<f32>()
                        .ok()
                        .map(|share| share / 100.)
                };
                read.gap = share("gapWidth").unwrap_or(1.5).clamp(0., 5.);
                read.overlap = share("overlap").unwrap_or(0.).clamp(-1., 1.);
            }
            match val(part, "grouping") {
                Some("stacked") => read.pile = Pile::Up,
                Some("percentStacked") => read.pile = Pile::Full,
                _ => {}
            }
            let shows = |holder: Node| {
                kid(holder, "dLbls").map(|labels| {
                    ["showVal", "showPercent", "showCatName"]
                        .iter()
                        .any(|which| val(labels, which).is_some_and(|on| is_on(Some(on))))
                })
            };
            for node in kids(part).into_iter().filter(|node| name(*node) == "ser") {
                let at = read.series.len();
                let place = val(node, "idx")
                    .and_then(|at| at.parse().ok())
                    .unwrap_or(at);
                if let Some(categories) = kid(node, "cat").filter(|_| read.names.is_empty()) {
                    let format = find(categories, "formatCode").map(inner_text);
                    read.names = cached(categories)
                        .into_iter()
                        .map(|name| {
                            let name = name.unwrap_or_default();
                            match (&format, name.parse::<f64>()) {
                                (Some(format), Ok(number)) => {
                                    numbers::shown(number, format, false).text
                                }
                                _ => name,
                            }
                        })
                        .collect();
                }
                let numbers = kid(node, "val").or_else(|| kid(node, "yVal"));
                read.series.push(Series {
                    kind,
                    name: kid(node, "tx")
                        .and_then(words)
                        .unwrap_or_else(|| format!("Series {}", at + 1)),
                    values: values(numbers),
                    across: values(kid(node, "xVal")),
                    color: painted(node, theme).unwrap_or_else(|| theme.accent(place)),
                    parts: kids(node)
                        .into_iter()
                        .filter(|node| name(*node) == "dPt")
                        .filter_map(|point| {
                            Some((val(point, "idx")?.parse().ok()?, painted(point, theme)?))
                        })
                        .collect(),
                    labelled: shows(node).or_else(|| shows(part)).unwrap_or(false),
                    lined: kind != Kind::Points
                        || !matches!(
                            under(node, &["spPr", "ln"]),
                            Some(line) if kid(line, "noFill").is_some()
                        ) && val(part, "scatterStyle") != Some("lineMarker"),
                    format: numbers
                        .and_then(|numbers| find(numbers, "formatCode"))
                        .map(inner_text)
                        .unwrap_or_else(|| "General".to_owned()),
                });
            }
        }
        if read.title.as_ref().is_some_and(String::is_empty) {
            read.title = match &read.series[..] {
                [only] => Some(only.name.clone()),
                _ => Some("Chart Title".to_owned()),
            };
        }
        (!read.series.is_empty()).then_some(read)
    }

    fn count(&self) -> usize {
        self.series
            .iter()
            .map(|series| series.values.len())
            .max()
            .unwrap_or_default()
            .max(self.names.len())
    }

    fn reach(&self) -> (f64, f64) {
        if self.pile == Pile::Full {
            return (0., 1.);
        }
        let mut reach = (0f64, 0f64);
        let mut free = (f64::MAX, f64::MIN);
        if self.pile == Pile::Up {
            for at in 0..self.count() {
                let (mut up, mut down) = (0., 0.);
                for series in &self.series {
                    let value = series.values.get(at).copied().flatten().unwrap_or(0.);
                    if value > 0. {
                        up += value;
                    } else {
                        down += value;
                    }
                }
                reach = (reach.0.min(down), reach.1.max(up));
            }
        } else {
            for value in self
                .series
                .iter()
                .flat_map(|series| &series.values)
                .flatten()
            {
                free = (free.0.min(*value), free.1.max(*value));
            }
            let spread = free.1 - free.0;
            let filled = self
                .series
                .iter()
                .any(|series| matches!(series.kind, Kind::Bar | Kind::Area));
            reach = if free.0 > free.1 {
                (0., 1.)
            } else if !filled && free.0 > 0. && spread < free.0 * 0.2 {
                free
            } else {
                (free.0.min(0.), free.1.max(0.))
            };
        }
        (
            self.lowest.unwrap_or(reach.0),
            self.highest.unwrap_or(reach.1),
        )
    }
}

fn step(spread: f64) -> f64 {
    let rough = (spread / 5.).max(f64::MIN_POSITIVE);
    let power = 10f64.powf(rough.log10().floor());
    let part = rough / power;
    power
        * if part <= 1. {
            1.
        } else if part <= 2. {
            2.
        } else if part <= 5. {
            5.
        } else {
            10.
        }
}

fn short(value: f64, format: Option<&str>) -> String {
    match format {
        Some(format) if format != "General" => numbers::shown(value, format, false).text,
        _ => numbers::general((value * 1e6).round() / 1e6),
    }
}

fn write(out: &mut String, x: f32, y: f32, anchor: &str, text: &str, extra: &str) {
    std::write!(
        out,
        r#"<text x="{x:.1}" y="{y:.1}" text-anchor="{anchor}" {extra}>{}</text>"#,
        escaped(text)
    )
    .ok();
}

fn cut(text: &str, width: f32) -> String {
    let fits = (width / LETTER).max(1.) as usize;
    if text.chars().count() <= fits {
        return text.to_owned();
    }
    text.chars()
        .take(fits.saturating_sub(1).max(1))
        .chain(['…'])
        .collect()
}

pub fn drawn(
    package: &Package,
    part: &str,
    theme: &Theme,
    width: f32,
    height: f32,
) -> Option<String> {
    let text = package.text(part)?;
    let document = xml::parse(&text)?;
    let chart = Chart::read(document.root_element(), theme)?;
    let (width, height) = (width.max(80.), height.max(60.));
    let mut out = format!(
        r#"<svg class="g chart" width="{width:.0}" height="{height:.0}" viewBox="0 0 {width:.0} {height:.0}" font-size="{TEXT}">"#
    );
    let mut top = 10.;
    if let Some(title) = &chart.title {
        write(
            &mut out,
            width / 2.,
            top + 13.,
            "middle",
            &cut(title, width * 0.8),
            r#"font-size="14" font-weight="600""#,
        );
        top += 26.;
    }
    let pie = chart.series[0].kind == Kind::Pie;
    let entries = if pie {
        (0..chart.count())
            .map(|at| {
                (
                    chart
                        .names
                        .get(at)
                        .cloned()
                        .unwrap_or_else(|| (at + 1).to_string()),
                    chart.series[0]
                        .parts
                        .iter()
                        .find(|(point, _)| *point == at)
                        .map_or_else(|| theme.accent(at), |(_, color)| *color),
                )
            })
            .collect::<Vec<_>>()
    } else {
        chart
            .series
            .iter()
            .map(|series| (series.name.clone(), series.color))
            .collect()
    };
    let mut space = [top, width - 12., height - 10., 12.];
    if let Some(place) = chart.legend {
        let longest = entries
            .iter()
            .map(|(name, _)| name.chars().count())
            .max()
            .unwrap_or_default() as f32
            * LETTER;
        let each = (longest + 26.).min(width * 0.35);
        let swatch = |out: &mut String, x: f32, y: f32, name: &str, color: &Color| {
            std::write!(
                out,
                r#"<rect x="{x:.1}" y="{:.1}" width="9" height="9" rx="2" fill="{}"/>"#,
                y - 9.,
                color.css()
            )
            .ok();
            write(out, x + 14., y, "start", &cut(name, each - 18.), "");
        };
        if place == "right" {
            space[1] -= each + 6.;
            let start = (space[0] + space[2] - entries.len() as f32 * 17.) / 2.;
            for (at, (name, color)) in entries.iter().enumerate() {
                let y = start.max(space[0]) + at as f32 * 17. + 12.;
                if y < height {
                    swatch(&mut out, space[1] + 12., y, name, color);
                }
            }
        } else {
            let columns = ((width - 24.) / each).max(1.) as usize;
            let rows = entries.len().div_ceil(columns).min(4);
            let high = rows as f32 * 17.;
            let start = if place == "top" {
                space[0] += high + 4.;
                space[0] - high - 4.
            } else {
                space[2] -= high + 4.;
                space[2] + 4.
            };
            for (at, (name, color)) in entries.iter().take(rows * columns).enumerate() {
                let in_row = columns.min(entries.len() - at / columns * columns);
                let left = (width - in_row as f32 * each) / 2.;
                swatch(
                    &mut out,
                    left + (at % columns) as f32 * each,
                    start + (at / columns) as f32 * 17. + 12.,
                    name,
                    color,
                );
            }
        }
    }
    if pie {
        slices(&mut out, &chart, &entries, space);
    } else {
        plot(&mut out, &chart, space);
    }
    out.push_str("</svg>");
    Some(out)
}

fn slices(out: &mut String, chart: &Chart, entries: &[(String, Color)], space: [f32; 4]) {
    let [top, right, bottom, left] = space;
    let (x, y) = ((left + right) / 2., (top + bottom) / 2.);
    let outer = ((right - left).min(bottom - top) / 2. - 6.).max(4.);
    let rings = chart.series.len().max(1) as f32;
    let inner = outer * chart.hole;
    for (ring, series) in chart.series.iter().enumerate() {
        let thick = (outer - inner) / rings;
        let (near, far) = (
            inner + thick * ring as f32,
            inner + thick * (ring + 1) as f32,
        );
        let total = series
            .values
            .iter()
            .flatten()
            .map(|value| value.abs())
            .sum::<f64>();
        let mut from = -PI / 2.;
        for (at, value) in series.values.iter().enumerate() {
            let part = (value.unwrap_or_default().abs() / total.max(f64::MIN_POSITIVE)) as f32;
            if part <= 0. {
                continue;
            }
            let to = from + part.min(0.9999) * 2. * PI;
            let large = i32::from(part > 0.5);
            let at_angle = |angle: f32, distance: f32| {
                (x + angle.cos() * distance, y + angle.sin() * distance)
            };
            let (a, b, c, d) = (
                at_angle(from, far),
                at_angle(to, far),
                at_angle(to, near),
                at_angle(from, near),
            );
            std::write!(
                out,
                r#"<path d="M{:.1} {:.1}A{far:.1} {far:.1} 0 {large} 1 {:.1} {:.1}L{:.1} {:.1}A{near:.1} {near:.1} 0 {large} 0 {:.1} {:.1}z" fill="{}" stroke="var(--page)" stroke-width="1.5"/>"#,
                a.0,
                a.1,
                b.0,
                b.1,
                c.0,
                c.1,
                d.0,
                d.1,
                entries[at.min(entries.len() - 1)].1.css()
            )
            .ok();
            if series.labelled && part > 0.03 {
                let middle = at_angle((from + to) / 2., (near + far) / 2. + thick * 0.1);
                write(
                    out,
                    middle.0,
                    middle.1 + 4.,
                    "middle",
                    &format!("{:.0}%", part * 100.),
                    if entries[at.min(entries.len() - 1)].1.is_dark() {
                        r##"style="fill:#fff""##
                    } else {
                        r##"style="fill:#000""##
                    },
                );
            }
            from = to;
        }
    }
}

fn plot(out: &mut String, chart: &Chart, space: [f32; 4]) {
    let [mut top, mut right, mut bottom, mut left] = space;
    let (low, high) = chart.reach();
    let high = if high <= low { low + 1. } else { high };
    let step = step(high - low);
    let first = chart.lowest.unwrap_or((low / step).floor() * step);
    let last = chart.highest.unwrap_or_else(|| {
        let top = (high / step).ceil() * step;
        let close = chart.pile != Pile::Full && high > 0. && top - high < (high - low) * 0.05;
        if close { top + step } else { top }
    });
    let format = match (&chart.format, chart.pile) {
        (Some(format), _) => Some(format.as_str()),
        (None, Pile::Full) => Some("0%"),
        _ => chart.series.first().map(|series| series.format.as_str()),
    };
    let ticks = (0..=((last - first) / step).round().clamp(1., 40.) as usize)
        .map(|at| first + at as f64 * step)
        .collect::<Vec<_>>();
    let longest = |texts: &mut dyn Iterator<Item = usize>| texts.max().unwrap_or(0) as f32 * LETTER;
    let scale_wide = longest(
        &mut ticks
            .iter()
            .map(|tick| short(*tick, format).chars().count()),
    );
    let names_wide = longest(&mut chart.names.iter().map(|name| name.chars().count()));
    let turned = |text: &str, x: f32, y: f32, out: &mut String| {
        write(
            out,
            x,
            y,
            "middle",
            &cut(text, bottom - top),
            &format!(r#"transform="rotate(-90 {x:.1} {y:.1})""#),
        );
    };
    let (beside, below) = if chart.sideways {
        (&chart.titles[0], &chart.titles[1])
    } else {
        (&chart.titles[1], &chart.titles[0])
    };
    if let Some(title) = beside {
        turned(title, left + 8., (top + bottom) / 2., out);
        left += 16.;
    }
    if let Some(title) = below {
        write(out, (left + right) / 2., bottom - 2., "middle", title, "");
        bottom -= 17.;
    }
    let points = chart
        .series
        .iter()
        .all(|series| series.kind == Kind::Points);
    left += if chart.sideways {
        names_wide.min((right - left) * 0.35)
    } else {
        scale_wide
    } + 8.;
    bottom -= 18.;
    top += 4.;
    right -= 4.;
    let (wide, tall) = ((right - left).max(1.), (bottom - top).max(1.));
    let part = |value: f64| ((value - first) / (last - first)) as f32;
    let up = |value: f64| bottom - part(value).clamp(-0.02, 1.02) * tall;
    let along = |value: f64| left + part(value).clamp(-0.02, 1.02) * wide;
    for tick in &ticks {
        let text = short(*tick, format);
        if chart.sideways {
            let x = along(*tick);
            std::write!(
                out,
                r#"<line x1="{x:.1}" x2="{x:.1}" y1="{top:.1}" y2="{bottom:.1}" class="l"/>"#
            )
            .ok();
            write(out, x, bottom + 15., "middle", &text, "");
        } else {
            let y = up(*tick);
            std::write!(
                out,
                r#"<line x1="{left:.1}" x2="{right:.1}" y1="{y:.1}" y2="{y:.1}" class="l"/>"#
            )
            .ok();
            write(out, left - 6., y + 4., "end", &text, "");
        }
    }
    if points {
        scattered(out, chart, [top, right, bottom, left], &up);
        return;
    }
    let count = chart.count().max(1);
    let each = if chart.sideways { tall } else { wide } / count as f32;
    let skip = if chart.sideways {
        (16. / each).ceil().max(1.) as usize
    } else {
        (names_wide.min(90.) + 8.).div_euclid(each).max(0.) as usize + 1
    };
    for (at, name) in chart
        .names
        .iter()
        .enumerate()
        .filter(|(at, _)| at % skip == 0)
    {
        let middle = (at as f32 + 0.5) * each;
        if chart.sideways {
            write(
                out,
                left - 6.,
                bottom - middle + 4.,
                "end",
                &cut(name, left - 14.),
                "",
            );
        } else {
            write(
                out,
                left + middle,
                bottom + 15.,
                "middle",
                &cut(name, each * skip as f32),
                "",
            );
        }
    }
    let bars = chart
        .series
        .iter()
        .filter(|series| series.kind == Kind::Bar)
        .count();
    let lanes = if chart.pile == Pile::No {
        bars.max(1)
    } else {
        1
    };
    let overlap = if lanes > 1 { chart.overlap } else { 0. };
    let pitch = 1. - overlap;
    let thick = each / (1. + (lanes - 1) as f32 * pitch + chart.gap);
    let totals = (0..count)
        .map(|at| {
            chart
                .series
                .iter()
                .filter_map(|series| series.values.get(at).copied().flatten())
                .map(f64::abs)
                .sum::<f64>()
                .max(f64::MIN_POSITIVE)
        })
        .collect::<Vec<_>>();
    let (mut ups, mut downs) = (vec![0.; count], vec![0.; count]);
    let mut lane = 0;
    for series in &chart.series {
        let piled = chart.pile != Pile::No && series.kind != Kind::Line;
        let mut line = Vec::new();
        let mut floor = Vec::new();
        for at in 0..count {
            let Some(value) = series.values.get(at).copied().flatten() else {
                continue;
            };
            let shown = if chart.pile == Pile::Full {
                value / totals[at]
            } else {
                value
            };
            let from = if piled {
                let held = if shown >= 0. {
                    &mut ups[at]
                } else {
                    &mut downs[at]
                };
                let from = *held;
                *held += shown;
                from
            } else {
                first.max(0.).min(last)
            };
            let to = if piled { from + shown } else { shown };
            if series.kind != Kind::Bar {
                line.push((left + (at as f32 + 0.5) * each, up(to)));
                floor.push((left + (at as f32 + 0.5) * each, up(from)));
                continue;
            }
            let color = series
                .parts
                .iter()
                .find(|(point, _)| *point == at)
                .map_or(series.color, |(_, color)| *color);
            let side = at as f32 * each + (chart.gap / 2. + lane as f32 * pitch) * thick;
            let (x, y, w, h) = if chart.sideways {
                let (a, b) = (along(from), along(to));
                (a.min(b), bottom - side - thick, (a - b).abs(), thick)
            } else {
                let (a, b) = (up(from), up(to));
                (left + side, a.min(b), thick, (a - b).abs())
            };
            std::write!(
                out,
                r#"<rect x="{x:.1}" y="{y:.1}" width="{w:.1}" height="{h:.1}" fill="{}"><title>{}: {}</title></rect>"#,
                color.css(),
                escaped(&series.name),
                escaped(&short(value, Some(&series.format)))
            )
            .ok();
            if series.labelled {
                let text = short(value, Some(&series.format));
                let (tx, ty, anchor) = match (chart.sideways, piled) {
                    (true, false) => (x + w + 4., y + h / 2. + 4., "start"),
                    (_, true) => (x + w / 2., y + h / 2. + 4., "middle"),
                    _ => (x + w / 2., y - 4., "middle"),
                };
                let extra = if piled && color.is_dark() {
                    r##"style="fill:#fff""##
                } else {
                    ""
                };
                write(out, tx, ty, anchor, &text, extra);
            }
        }
        match series.kind {
            Kind::Bar if chart.pile == Pile::No => lane += 1,
            Kind::Line | Kind::Area if !line.is_empty() => {
                let joined = |points: &[(f32, f32)]| {
                    points.iter().fold(String::new(), |mut path, (x, y)| {
                        std::write!(path, "{x:.1} {y:.1} ").ok();
                        path
                    })
                };
                if series.kind == Kind::Area {
                    floor.reverse();
                    std::write!(
                        out,
                        r#"<polygon points="{}{}" fill="{}" opacity=".75"/>"#,
                        joined(&line),
                        joined(&floor),
                        series.color.css()
                    )
                } else {
                    std::write!(
                        out,
                        r#"<polyline points="{}" fill="none" stroke="{}" stroke-width="2" stroke-linejoin="round"/>"#,
                        joined(&line),
                        series.color.css()
                    )
                }
                .ok();
                if series.labelled {
                    for ((x, y), value) in line.iter().zip(series.values.iter().flatten()) {
                        write(
                            out,
                            *x,
                            y - 6.,
                            "middle",
                            &short(*value, Some(&series.format)),
                            "",
                        );
                    }
                }
            }
            _ => {}
        }
    }
}

fn scattered(out: &mut String, chart: &Chart, space: [f32; 4], up: &dyn Fn(f64) -> f32) {
    let [_, right, bottom, left] = space;
    let all = chart
        .series
        .iter()
        .flat_map(|series| &series.across)
        .flatten();
    let (low, high) = all.fold((f64::MAX, f64::MIN), |(low, high), value| {
        (low.min(*value), high.max(*value))
    });
    let (low, high) = if low >= high {
        (0., chart.count().max(2) as f64)
    } else {
        (low, high)
    };
    let step = step(high - low);
    let first = (low / step).floor() * step;
    let last = (high / step).ceil() * step;
    let along = |value: f64| left + ((value - first) / (last - first)) as f32 * (right - left);
    for at in 0..=((last - first) / step).round() as usize {
        let tick = first + at as f64 * step;
        write(
            out,
            along(tick),
            bottom + 15.,
            "middle",
            &short(tick, None),
            "",
        );
    }
    for series in &chart.series {
        let mut path = String::new();
        for (at, value) in series.values.iter().enumerate() {
            let Some(value) = value else {
                continue;
            };
            let across = series
                .across
                .get(at)
                .copied()
                .flatten()
                .unwrap_or((at + 1) as f64);
            let (x, y) = (along(across), up(*value));
            std::write!(path, "{x:.1} {y:.1} ").ok();
            std::write!(
                out,
                r#"<circle cx="{x:.1}" cy="{y:.1}" r="3.5" fill="{}"/>"#,
                series.color.css()
            )
            .ok();
        }
        if series.lined {
            std::write!(
                out,
                r#"<polyline points="{path}" fill="none" stroke="{}" stroke-width="1.5"/>"#,
                series.color.css()
            )
            .ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::office::package::tests::packed;

    #[test]
    fn a_chart_is_drawn_from_the_values_it_keeps() {
        let package = Package::read(packed(&[(
            "c.xml",
            r#"<chartSpace><chart><title><t>Sales</t></title><plotArea><barChart><barDir val="col"/><ser>
               <tx><strCache><pt idx="0"><v>East</v></pt></strCache></tx>
               <cat><strCache><ptCount val="2"/><pt idx="0"><v>Jan</v></pt><pt idx="1"><v>Feb</v></pt></strCache></cat>
               <val><numCache><ptCount val="2"/><pt idx="0"><v>10</v></pt><pt idx="1"><v>40</v></pt></numCache></val>
               </ser></barChart></plotArea><legend/></chart></chartSpace>"#,
        )]))
        .unwrap();
        let drawn = drawn(&package, "c.xml", &Theme::default(), 400., 300.).unwrap();
        for wanted in ["Sales", "Jan", "Feb", "East: 40", ">40<"] {
            assert!(drawn.contains(wanted), "{wanted}");
        }
        assert_eq!(drawn.matches("<rect").count(), 3);
    }

    #[test]
    fn a_scale_has_round_steps() {
        assert_eq!([step(40.), step(7.), step(0.9)], [10., 2., 0.2]);
    }
}
