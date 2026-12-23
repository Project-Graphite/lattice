use super::looks::{Looks, color};
use super::{Cell, Kind, area};
use crate::office::color::{Color, Theme};
use crate::office::package::{Links, Package};
use crate::office::xml::{Node, attr, inner_text, is_on, kid, kids, link, name, numeric, parse};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

type Rows = BTreeMap<usize, BTreeMap<usize, Cell>>;

#[derive(Default)]
pub struct Marks(HashMap<(usize, usize), String>);

fn within(
    rows: &Rows,
    [top, left, bottom, right]: [usize; 4],
) -> impl Iterator<Item = ((usize, usize), &Cell)> {
    rows.range(top..=bottom).flat_map(move |(row, cells)| {
        cells
            .range(left..=right)
            .map(move |(column, cell)| ((*row, *column), cell))
    })
}

fn number(cell: &Cell) -> Option<f64> {
    match cell.kind {
        Kind::Number(number) => Some(number),
        _ => None,
    }
}

fn mixed(from: Color, to: Color, part: f64) -> Color {
    let part = part.clamp(0., 1.) as f32;
    let blend = |a: f32, b: f32| a + (b - a) * part;
    Color {
        r: blend(from.r, to.r),
        g: blend(from.g, to.g),
        b: blend(from.b, to.b),
        alpha: 1.,
    }
}

fn limit(node: Node, values: &[f64]) -> f64 {
    let (low, high) = (
        values.first().copied().unwrap_or_default(),
        values.last().copied().unwrap_or_default(),
    );
    let asked = numeric::<f64>(node, "val").unwrap_or_default();
    match attr(node, "type") {
        Some("max") => high,
        Some("num" | "formula") => asked,
        Some("percent") => low + (high - low) * asked / 100.,
        Some("percentile") => {
            let at = (values.len().saturating_sub(1) as f64 * asked / 100.).round();
            values.get(at as usize).copied().unwrap_or(low)
        }
        _ => low,
    }
}

impl Marks {
    pub fn css(&self, row: usize, column: usize) -> Option<&str> {
        self.0.get(&(row, column)).map(String::as_str)
    }

    fn add(&mut self, at: (usize, usize), css: &str) {
        self.0.entry(at).or_default().push_str(css);
    }

    pub fn read(
        root: Node,
        rows: &Rows,
        package: &Package,
        links: &Links,
        looks: &Looks,
        theme: &Theme,
    ) -> Self {
        let mut marks = Self::default();
        for part in kid(root, "tableParts").map(kids).unwrap_or_default() {
            if let Some(text) = link(part, "id")
                .and_then(|id| links.get(id))
                .and_then(|link| package.text(&link.target))
            {
                marks.table(&text, theme);
            }
        }
        for holder in kids(root)
            .into_iter()
            .filter(|node| name(*node) == "conditionalFormatting")
        {
            let areas = attr(holder, "sqref")
                .unwrap_or_default()
                .split_whitespace()
                .filter_map(area)
                .collect::<Vec<_>>();
            for rule in kids(holder) {
                marks.rule(rule, &areas, rows, looks, theme);
            }
        }
        marks
    }

    fn table(&mut self, text: &str, theme: &Theme) {
        let Some(document) = parse(text) else {
            return;
        };
        let root = document.root_element();
        let (Some([top, left, bottom, right]), Some(style)) = (
            attr(root, "ref").and_then(area),
            kid(root, "tableStyleInfo"),
        ) else {
            return;
        };
        let named = attr(style, "name").unwrap_or_default();
        let Some(split) = named.find(|c: char| c.is_ascii_digit()) else {
            return;
        };
        let which = named[split..].parse::<usize>().unwrap_or(2).max(1);
        let strong = !named.contains("Light") || which > 7;
        let base = match (which - 1) % 7 {
            0 => Color::from_number(0x404040),
            accent => theme.accent(accent - 1),
        };
        let banded = attr(style, "showRowStripes").is_some_and(|on| is_on(Some(on)));
        let headed = numeric::<usize>(root, "headerRowCount").unwrap_or(1) > 0;
        let light = base.tinted(0.8).css();
        for row in top..=bottom.min(top + 100_000) {
            let mut css = String::new();
            if headed && row == top {
                if strong {
                    write!(
                        css,
                        "background-color:{};color:#fff;font-weight:700;",
                        base.css()
                    )
                    .ok();
                } else {
                    write!(
                        css,
                        "font-weight:700;border-bottom:1px solid {0};border-top:1px solid {0};",
                        base.css()
                    )
                    .ok();
                }
            } else if banded && (row - top - usize::from(headed)).is_multiple_of(2) {
                write!(css, "background-color:{light};").ok();
            }
            if css.is_empty() {
                continue;
            }
            for column in left..=right {
                self.add((row, column), &css);
            }
        }
    }

    fn rule(
        &mut self,
        rule: Node,
        areas: &[[usize; 4]],
        rows: &Rows,
        looks: &Looks,
        theme: &Theme,
    ) {
        let mut values = areas
            .iter()
            .flat_map(|area| within(rows, *area))
            .filter_map(|(_, cell)| number(cell))
            .collect::<Vec<_>>();
        values.sort_by(f64::total_cmp);
        let change = numeric::<usize>(rule, "dxfId")
            .and_then(|at| looks.changes.get(at))
            .map(String::as_str)
            .unwrap_or_default();
        let asked = kids(rule)
            .into_iter()
            .filter(|node| name(*node) == "formula")
            .map(inner_text)
            .collect::<Vec<_>>();
        let limits = asked
            .iter()
            .map(|limit| limit.trim().parse::<f64>().ok())
            .collect::<Vec<_>>();
        let quoted = asked
            .first()
            .and_then(|text| text.strip_prefix('"')?.strip_suffix('"'));
        let wanted = attr(rule, "text").unwrap_or_default().to_lowercase();
        let kind = attr(rule, "type").unwrap_or_default();
        let inner = kids(rule).into_iter().find(|node| name(*node) == kind);
        let parts = inner.map(kids).unwrap_or_default();
        let stops = parts
            .iter()
            .filter(|node| name(**node) == "cfvo")
            .map(|node| limit(*node, &values))
            .collect::<Vec<_>>();
        let colors = parts
            .iter()
            .filter(|node| name(**node) == "color")
            .filter_map(|node| color(*node, theme))
            .collect::<Vec<_>>();
        for (at, cell) in areas.iter().flat_map(|area| within(rows, *area)) {
            let value = number(cell);
            let text = cell.text.to_lowercase();
            let on = match kind {
                "colorScale" => {
                    let Some(value) =
                        value.filter(|_| stops.len() > 1 && colors.len() == stops.len())
                    else {
                        continue;
                    };
                    let next = stops
                        .iter()
                        .position(|stop| value <= *stop)
                        .unwrap_or(stops.len() - 1)
                        .max(1);
                    let (from, to) = (stops[next - 1], stops[next]);
                    let part = if to > from {
                        (value - from) / (to - from)
                    } else {
                        1.
                    };
                    let color = mixed(colors[next - 1], colors[next], part);
                    self.add(at, &format!("background-color:{};", color.css()));
                    continue;
                }
                "dataBar" => {
                    let (Some(value), Some(color), [low, high, ..]) =
                        (value, colors.first(), stops.as_slice())
                    else {
                        continue;
                    };
                    let low = low.min(0.);
                    let part = ((value - low) / (high - low).max(f64::MIN_POSITIVE)).clamp(0., 1.);
                    let [strong, faint] = [0.7, 0.25].map(|alpha| Color { alpha, ..*color }.css());
                    self.add(
                        at,
                        &format!(
                            "background-image:linear-gradient(90deg,{strong},{faint} {0:.0}%,transparent {0:.0}%);",
                            part * 100.
                        ),
                    );
                    continue;
                }
                "iconSet" => {
                    let (Some(value), true) = (value, stops.len() > 1) else {
                        continue;
                    };
                    let said = |which| inner.and_then(|inner| attr(inner, which));
                    let passed = stops.iter().skip(1).filter(|stop| value >= **stop).count();
                    let part = passed as f32 / (stops.len() - 1) as f32;
                    let part = if said("reverse").is_some_and(|on| is_on(Some(on))) {
                        1. - part
                    } else {
                        part
                    };
                    let set = said("iconSet").unwrap_or("3TrafficLights1");
                    let color = match part {
                        _ if set.contains("Gray") => "7f7f7f",
                        part if part < 0.2 => "d65532",
                        part if part < 0.4 => "e08a3c",
                        part if part < 0.7 => "e3b04b",
                        part if part < 0.9 => "9bbf6b",
                        _ => "4f9d7e",
                    };
                    let sign = if set.contains("Arrows") {
                        format!(
                            "%3Cpath transform='rotate({:.0} 7 7)' d='M1 5.5h6V2l6 5-6 5V8.5H1z' fill='%23{color}'/%3E",
                            90. - part * 180.
                        )
                    } else {
                        format!("%3Ccircle cx='7' cy='7' r='5.5' fill='%23{color}'/%3E")
                    };
                    self.add(
                        at,
                        &format!(
                            "background:url(&quot;data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='14' height='14'%3E{sign}%3C/svg%3E&quot;) no-repeat 3px 50%;{}",
                            if said("showValue").is_some_and(|on| !is_on(Some(on))) {
                                "color:transparent;"
                            } else {
                                ""
                            }
                        ),
                    );
                    continue;
                }
                "cellIs" => {
                    let first = limits.first().copied().flatten();
                    match (attr(rule, "operator"), value, first, quoted) {
                        (Some("equal"), _, _, Some(quoted)) => text == quoted.to_lowercase(),
                        (Some("notEqual"), _, _, Some(quoted)) => text != quoted.to_lowercase(),
                        (Some(how), Some(value), Some(first), _) => {
                            let second = limits.get(1).copied().flatten().unwrap_or(first);
                            let between = value >= first.min(second) && value <= first.max(second);
                            match how {
                                "equal" => value == first,
                                "notEqual" => value != first,
                                "greaterThan" => value > first,
                                "greaterThanOrEqual" => value >= first,
                                "lessThan" => value < first,
                                "lessThanOrEqual" => value <= first,
                                "between" => between,
                                "notBetween" => !between,
                                _ => false,
                            }
                        }
                        _ => false,
                    }
                }
                "containsText" => text.contains(&wanted),
                "notContainsText" => !text.contains(&wanted),
                "beginsWith" => text.starts_with(&wanted),
                "endsWith" => text.ends_with(&wanted),
                "containsBlanks" => text.trim().is_empty(),
                "notContainsBlanks" => !text.trim().is_empty(),
                "top10" => {
                    let rank = numeric::<usize>(rule, "rank").unwrap_or(10).max(1);
                    let is = |which| attr(rule, which).is_some_and(|on| is_on(Some(on)));
                    let rank = if is("percent") {
                        (values.len() * rank / 100).max(1)
                    } else {
                        rank
                    };
                    value.is_some_and(|value| {
                        if is("bottom") {
                            values.get(rank - 1).is_none_or(|edge| value <= *edge)
                        } else {
                            values
                                .len()
                                .checked_sub(rank)
                                .is_none_or(|from| value >= values[from])
                        }
                    })
                }
                "aboveAverage" => {
                    let average = values.iter().sum::<f64>() / values.len().max(1) as f64;
                    let above = attr(rule, "aboveAverage").is_none_or(|on| is_on(Some(on)));
                    value.is_some_and(|value| {
                        if above {
                            value > average
                        } else {
                            value < average
                        }
                    })
                }
                _ => return,
            };
            if on && !change.is_empty() {
                self.add(at, change);
            }
        }
    }
}
