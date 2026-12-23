use super::color::{Color, Theme};
use super::package::{Links, Package};
use super::xml::{Node, attr, escaped, kid, kids, link, name, numeric};
use std::cell::Cell;
use std::collections::HashMap;
use std::f32::consts::PI;
use std::fmt::Write as _;

pub struct Art<'a> {
    pub package: &'a Package,
    pub theme: &'a Theme,
    pub links: &'a Links,
    pub ids: &'a Cell<usize>,
}

pub enum Fill {
    None,
    Color(Color),
    Gradient(Vec<(f32, Color)>, Option<f32>),
    Picture(String),
}

#[derive(Clone, Copy, Default)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub turned: f32,
    pub across: bool,
    pub down: bool,
}

pub fn pixels(emu: f32) -> f32 {
    emu / 9_525.
}

pub fn address(part: &str) -> String {
    let mut address = "/media/".to_owned();
    for byte in part.bytes() {
        if byte.is_ascii_alphanumeric() || b"/._-".contains(&byte) {
            address.push(byte as char);
        } else {
            write!(address, "%{byte:02X}").ok();
        }
    }
    address
}

impl Place {
    pub fn read(xfrm: Node) -> Option<Self> {
        let (off, ext) = (kid(xfrm, "off"), kid(xfrm, "ext")?);
        let on = |which| attr(xfrm, which).is_some_and(|on| on == "1" || on == "true");
        Some(Self {
            x: off.and_then(|off| numeric(off, "x")).map_or(0., pixels),
            y: off.and_then(|off| numeric(off, "y")).map_or(0., pixels),
            width: pixels(numeric(ext, "cx")?),
            height: pixels(numeric(ext, "cy")?),
            turned: numeric::<f32>(xfrm, "rot").unwrap_or_default() / 60_000.,
            across: on("flipH"),
            down: on("flipV"),
        })
    }

    pub fn css(&self) -> String {
        let mut css = format!(
            "left:{:.2}px;top:{:.2}px;width:{:.2}px;height:{:.2}px;",
            self.x, self.y, self.width, self.height
        );
        if self.turned != 0. {
            write!(css, "transform:rotate({}deg);", self.turned).ok();
        }
        css
    }

    pub fn flip(&self) -> String {
        if self.across || self.down {
            format!(
                "transform:scale({},{});",
                if self.across { -1 } else { 1 },
                if self.down { -1 } else { 1 }
            )
        } else {
            String::new()
        }
    }
}

impl Art<'_> {
    pub fn id(&self) -> String {
        self.ids.set(self.ids.get() + 1);
        format!("d{}", self.ids.get())
    }

    pub fn picture(&self, blip: Node) -> Option<String> {
        let better = blip
            .descendants()
            .find(|node| name(*node) == "svgBlip")
            .and_then(|node| link(node, "embed"));
        let link = self.links.get(better.or_else(|| link(blip, "embed"))?)?;
        (!link.outside).then(|| address(&link.target))
    }

    pub fn fill(&self, holder: Node, held: Option<Color>) -> Option<Fill> {
        kids(holder)
            .into_iter()
            .find_map(|node| self.painted(node, held))
    }

    pub fn painted(&self, node: Node, held: Option<Color>) -> Option<Fill> {
        match name(node) {
            "noFill" => Some(Fill::None),
            "solidFill" => self.theme.color_in(node, held).map(Fill::Color),
            "gradFill" => {
                let mut stops = kids(kid(node, "gsLst")?)
                    .into_iter()
                    .filter_map(|stop| {
                        Some((
                            numeric::<f32>(stop, "pos")? / 100_000.,
                            self.theme.color_in(stop, held)?,
                        ))
                    })
                    .collect::<Vec<_>>();
                stops.sort_by(|a, b| a.0.total_cmp(&b.0));
                let angle = kid(node, "path").is_none().then(|| {
                    kid(node, "lin")
                        .and_then(|line| numeric::<f32>(line, "ang"))
                        .unwrap_or_default()
                        / 60_000.
                });
                Some(Fill::Gradient(stops, angle))
            }
            "blipFill" => self.picture(kid(node, "blip")?).map(Fill::Picture),
            "pattFill" => {
                let part = |which| self.theme.color_in(kid(node, which)?, held);
                match (part("fgClr"), part("bgClr")) {
                    (Some(front), Some(back)) => Some(Fill::Color(Color {
                        r: front.r * 0.4 + back.r * 0.6,
                        g: front.g * 0.4 + back.g * 0.6,
                        b: front.b * 0.4 + back.b * 0.6,
                        alpha: back.alpha,
                    })),
                    (front, back) => front.or(back).map(Fill::Color),
                }
            }
            _ => None,
        }
    }

    fn styled(&self, style: Option<Node>, which: &str) -> Option<Color> {
        let reference = kid(style?, which)?;
        (attr(reference, "idx") != Some("0"))
            .then(|| self.theme.color_in(reference, None))
            .flatten()
    }

    pub fn outline(
        &self,
        looks: Node,
        style: Option<Node>,
        group: Option<&Fill>,
        size: (f32, f32),
        flip: &str,
    ) -> String {
        let (width, height) = size;
        let fill = if kid(looks, "grpFill").is_some() {
            None
        } else {
            self.fill(looks, None)
                .or_else(|| self.styled(style, "fillRef").map(Fill::Color))
        };
        let line = kid(looks, "ln");
        let stroke = line
            .and_then(|line| self.fill(line, None))
            .or_else(|| self.styled(style, "lnRef").map(Fill::Color));
        let shape = shape(looks, width, height);
        let mut defs = String::new();
        let mut before = String::new();
        let paint = |fill: &Fill, defs: &mut String| match fill {
            Fill::None | Fill::Picture(_) => "none".to_owned(),
            Fill::Color(color) => color.css(),
            Fill::Gradient(stops, angle) => {
                let id = self.id();
                let listed = stops.iter().fold(String::new(), |mut listed, (at, color)| {
                    write!(
                        listed,
                        r#"<stop offset="{at:.3}" stop-color="{}" stop-opacity="{:.3}"/>"#,
                        Color {
                            alpha: 1.,
                            ..*color
                        }
                        .css(),
                        color.alpha
                    )
                    .ok();
                    listed
                });
                match angle {
                    Some(angle) => {
                        let (across, down) = (
                            (angle * PI / 180.).cos() / 2.,
                            (angle * PI / 180.).sin() / 2.,
                        );
                        write!(
                            defs,
                            r#"<linearGradient id="{id}" x1="{:.3}" y1="{:.3}" x2="{:.3}" y2="{:.3}">{listed}</linearGradient>"#,
                            0.5 - across,
                            0.5 - down,
                            0.5 + across,
                            0.5 + down
                        )
                    }
                    None => write!(
                        defs,
                        r#"<radialGradient id="{id}" r=".7">{listed}</radialGradient>"#
                    ),
                }
                .ok();
                format!("url(#{id})")
            }
        };
        let shown = fill.as_ref().or(group);
        if let Some(Fill::Picture(address)) = shown {
            let id = self.id();
            write!(
                defs,
                r#"<clipPath id="{id}"><path d="{}"/></clipPath>"#,
                shape.path
            )
            .ok();
            write!(
                before,
                r#"<image href="{address}" width="{width:.2}" height="{height:.2}" preserveAspectRatio="none" clip-path="url(#{id})"/>"#
            )
            .ok();
        }
        let filled = if shape.open {
            "none".to_owned()
        } else {
            shown.map_or("none".to_owned(), |fill| paint(fill, &mut defs))
        };
        let stroked = stroke
            .as_ref()
            .map_or("none".to_owned(), |stroke| paint(stroke, &mut defs));
        if filled == "none" && stroked == "none" && before.is_empty() {
            return String::new();
        }
        let thick = line
            .and_then(|line| numeric(line, "w"))
            .map_or(1., pixels)
            .max(0.5);
        let mut looks = String::new();
        if stroked != "none" {
            write!(looks, r#" stroke="{stroked}" stroke-width="{thick:.2}""#).ok();
            let dash = line
                .and_then(|line| attr(kid(line, "prstDash")?, "val"))
                .and_then(|kind| {
                    Some(match kind {
                        "dot" | "sysDot" => [1., 2.],
                        "dash" | "dashDot" => [4., 3.],
                        "sysDash" | "sysDashDot" | "sysDashDotDot" => [3., 1.],
                        "lgDash" | "lgDashDot" | "lgDashDotDot" => [8., 3.],
                        _ => return None,
                    })
                });
            if let Some([on, off]) = dash {
                write!(
                    looks,
                    r#" stroke-dasharray="{:.1} {:.1}""#,
                    on * thick,
                    off * thick
                )
                .ok();
            }
            for (end, place) in [("headEnd", "start"), ("tailEnd", "end")] {
                let pointed = line
                    .and_then(|line| attr(kid(line, end)?, "type"))
                    .is_some_and(|kind| kind != "none");
                if pointed {
                    let id = self.id();
                    write!(
                        defs,
                        r#"<marker id="{id}" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="4" markerHeight="4" orient="auto-start-reverse"><path d="M0 0L10 5L0 10z" fill="{stroked}"/></marker>"#
                    )
                    .ok();
                    write!(looks, r#" marker-{place}="url(#{id})""#).ok();
                }
            }
        }
        format!(
            r#"<svg class="g" width="{:.2}" height="{:.2}" style="{flip}"><defs>{defs}</defs>{before}<path d="{}" fill="{filled}" fill-rule="evenodd"{looks}/></svg>"#,
            width.max(1.),
            height.max(1.),
            shape.path
        )
    }

    pub fn image(&self, holder: Node, looks: Option<Node>, place: &Place, about: &str) -> String {
        let fill = kid(holder, "blipFill");
        let Some(source) = fill
            .and_then(|fill| kid(fill, "blip"))
            .and_then(|blip| self.picture(blip))
        else {
            return String::new();
        };
        let cut = fill
            .and_then(|fill| kid(fill, "srcRect"))
            .map_or([0.; 4], |cut| {
                ["l", "t", "r", "b"]
                    .map(|side| numeric::<f32>(cut, side).unwrap_or_default() / 100_000.)
            });
        let (across, down) = (
            (1. - cut[0] - cut[2]).max(0.01),
            (1. - cut[1] - cut[3]).max(0.01),
        );
        let round = match looks
            .and_then(|looks| kid(looks, "prstGeom"))
            .and_then(|shape| attr(shape, "prst"))
        {
            Some("ellipse") => "border-radius:50%;".to_owned(),
            Some("roundRect") => format!(
                "border-radius:{:.1}px;",
                place.width.min(place.height) * 0.1667
            ),
            _ => String::new(),
        };
        let frame = looks
            .and_then(|looks| kid(looks, "ln"))
            .and_then(|line| match self.fill(line, None)? {
                Fill::Color(color) => Some(format!(
                    "outline:{:.1}px solid {};",
                    numeric(line, "w").map_or(1., pixels).max(0.5),
                    color.css()
                )),
                _ => None,
            })
            .unwrap_or_default();
        format!(
            r#"<span class="i" style="{round}{frame}{}"><img src="{source}" alt="{}" style="width:{:.2}%;height:{:.2}%;left:{:.2}%;top:{:.2}%"></span>"#,
            place.flip(),
            escaped(about),
            100. / across,
            100. / down,
            -cut[0] / across * 100.,
            -cut[1] / down * 100.
        )
    }
}

struct Shape {
    path: String,
    open: bool,
}

fn shape(looks: Node, width: f32, height: f32) -> Shape {
    if let Some(custom) = kid(looks, "custGeom") {
        return Shape {
            path: drawn(custom, width, height),
            open: kid(custom, "pathLst")
                .map(kids)
                .is_some_and(|paths| paths.iter().all(|path| attr(*path, "fill") == Some("none"))),
        };
    }
    let Some(preset) = kid(looks, "prstGeom") else {
        return Shape {
            path: format!("M0 0H{width:.2}V{height:.2}H0z"),
            open: false,
        };
    };
    let set = kid(preset, "avLst")
        .map(kids)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|guide| {
            Some((
                attr(guide, "name")?,
                attr(guide, "fmla")?.strip_prefix("val ")?.parse().ok()?,
            ))
        })
        .collect::<HashMap<&str, f32>>();
    known(attr(preset, "prst").unwrap_or("rect"), width, height, &set)
}

fn polygon(points: &[(f32, f32)]) -> String {
    let mut path = String::new();
    for (at, (x, y)) in points.iter().enumerate() {
        write!(path, "{}{x:.2} {y:.2}", if at == 0 { 'M' } else { 'L' }).ok();
    }
    path + "z"
}

fn ellipse(x: f32, y: f32, across: f32, down: f32) -> String {
    format!(
        "M{:.2} {y:.2}a{across:.2} {down:.2} 0 1 0 {:.2} 0a{across:.2} {down:.2} 0 1 0 {:.2} 0z",
        x - across,
        across * 2.,
        -across * 2.
    )
}

fn regular(corners: usize, w: f32, h: f32, start: f32, deep: Option<f32>) -> String {
    let count = corners * if deep.is_some() { 2 } else { 1 };
    let points = (0..count)
        .map(|at| {
            let angle = start + at as f32 * 2. * PI / count as f32;
            let far = match deep {
                Some(deep) if at % 2 == 1 => deep,
                _ => 1.,
            };
            (
                w / 2. * (1. + angle.cos() * far),
                h / 2. * (1. + angle.sin() * far),
            )
        })
        .collect::<Vec<_>>();
    polygon(&points)
}

fn known(preset: &str, w: f32, h: f32, set: &HashMap<&str, f32>) -> Shape {
    let least = w.min(h);
    let part = |which: &str, usual: f32| {
        set.get(which)
            .or_else(|| set.get("adj").filter(|_| which == "adj1"))
            .copied()
            .unwrap_or(usual)
            / 100_000.
    };
    let rounded = |r: f32| {
        format!(
            "M{r:.2} 0H{:.2}a{r:.2} {r:.2} 0 0 1 {r:.2} {r:.2}V{:.2}a{r:.2} {r:.2} 0 0 1 -{r:.2} {r:.2}H{r:.2}a{r:.2} {r:.2} 0 0 1 -{r:.2} -{r:.2}V{r:.2}a{r:.2} {r:.2} 0 0 1 {r:.2} -{r:.2}z",
            w - r,
            h - r
        )
    };
    let mut open = false;
    let path = match preset {
        "line" | "straightConnector1" => {
            open = true;
            format!("M0 0L{w:.2} {h:.2}")
        }
        "bentConnector2" => {
            open = true;
            format!("M0 0H{w:.2}V{h:.2}")
        }
        "bentConnector3" | "bentConnector4" | "bentConnector5" => {
            open = true;
            format!("M0 0H{:.2}V{h:.2}H{w:.2}", w * part("adj1", 50_000.))
        }
        "curvedConnector2" | "curvedConnector3" | "curvedConnector4" | "curvedConnector5" => {
            open = true;
            format!("M0 0C{:.2} 0 {:.2} {h:.2} {w:.2} {h:.2}", w / 2., w / 2.)
        }
        "roundRect" | "flowChartAlternateProcess" | "wedgeRoundRectCallout" => {
            let round = if preset == "roundRect" {
                part("adj1", 16_667.)
            } else {
                0.16667
            };
            rounded(least * round.clamp(0., 0.5))
        }
        "round2SameRect" | "round1Rect" | "round2DiagRect" | "snipRoundRect" => {
            let r = least * part("adj1", 16_667.).clamp(0., 0.5);
            let left = if preset == "round2SameRect" || preset == "round2DiagRect" {
                r
            } else {
                0.
            };
            let right = if preset == "round2DiagRect" { 0. } else { r };
            let low = if preset == "round2DiagRect" { r } else { 0. };
            format!(
                "M{left:.2} 0H{:.2}a{right:.2} {right:.2} 0 0 1 {right:.2} {right:.2}V{:.2}a{low:.2} {low:.2} 0 0 1 -{low:.2} {low:.2}H0V{left:.2}a{left:.2} {left:.2} 0 0 1 {left:.2} -{left:.2}z",
                w - right,
                h - low
            )
        }
        "flowChartTerminator" => rounded(least / 2.),
        "ellipse" | "flowChartConnector" | "wedgeEllipseCallout" | "cloud" | "cloudCallout" => {
            ellipse(w / 2., h / 2., w / 2., h / 2.)
        }
        "donut" => {
            let ring = least * part("adj1", 25_000.);
            ellipse(w / 2., h / 2., w / 2., h / 2.)
                + &ellipse(
                    w / 2.,
                    h / 2.,
                    (w / 2. - ring).max(0.),
                    (h / 2. - ring).max(0.),
                )
        }
        "triangle" | "flowChartExtract" => {
            polygon(&[(w * part("adj1", 50_000.), 0.), (w, h), (0., h)])
        }
        "flowChartMerge" => polygon(&[(0., 0.), (w, 0.), (w / 2., h)]),
        "rtTriangle" => polygon(&[(0., 0.), (w, h), (0., h)]),
        "diamond" | "flowChartDecision" => {
            polygon(&[(w / 2., 0.), (w, h / 2.), (w / 2., h), (0., h / 2.)])
        }
        "parallelogram" | "flowChartInputOutput" => {
            let lean = least * part("adj1", 25_000.);
            polygon(&[(lean, 0.), (w, 0.), (w - lean, h), (0., h)])
        }
        "trapezoid" => {
            let lean = least * part("adj1", 25_000.);
            polygon(&[(lean, 0.), (w - lean, 0.), (w, h), (0., h)])
        }
        "pentagon" => regular(5, w, h, -PI / 2., None),
        "hexagon" | "flowChartPreparation" => {
            let lean = least * part("adj1", 25_000.);
            polygon(&[
                (lean, 0.),
                (w - lean, 0.),
                (w, h / 2.),
                (w - lean, h),
                (lean, h),
                (0., h / 2.),
            ])
        }
        "octagon" => {
            let cut = least * part("adj1", 29_289.);
            polygon(&[
                (cut, 0.),
                (w - cut, 0.),
                (w, cut),
                (w, h - cut),
                (w - cut, h),
                (cut, h),
                (0., h - cut),
                (0., cut),
            ])
        }
        "star4" => regular(4, w, h, -PI / 2., Some(0.38)),
        "star5" => regular(5, w, h, -PI / 2., Some(0.4)),
        "star6" => regular(6, w, h, -PI / 2., Some(0.58)),
        "star8" | "star10" | "star12" => regular(10, w, h, -PI / 2., Some(0.8)),
        "homePlate" => {
            let point = least * part("adj1", 50_000.);
            polygon(&[
                (0., 0.),
                (w - point, 0.),
                (w, h / 2.),
                (w - point, h),
                (0., h),
            ])
        }
        "chevron" => {
            let point = least * part("adj1", 50_000.);
            polygon(&[
                (0., 0.),
                (w - point, 0.),
                (w, h / 2.),
                (w - point, h),
                (0., h),
                (point, h / 2.),
            ])
        }
        "rightArrow" | "leftArrow" | "notchedRightArrow" => {
            let (shaft, head) = (
                h * (1. - part("adj1", 50_000.)) / 2.,
                least * part("adj2", 50_000.),
            );
            let points = [
                (0., shaft),
                (w - head, shaft),
                (w - head, 0.),
                (w, h / 2.),
                (w - head, h),
                (w - head, h - shaft),
                (0., h - shaft),
            ];
            polygon(&points.map(|(x, y)| (if preset == "leftArrow" { w - x } else { x }, y)))
        }
        "downArrow" | "upArrow" => {
            let (shaft, head) = (
                w * (1. - part("adj1", 50_000.)) / 2.,
                least * part("adj2", 50_000.),
            );
            let points = [
                (shaft, 0.),
                (shaft, h - head),
                (0., h - head),
                (w / 2., h),
                (w, h - head),
                (w - shaft, h - head),
                (w - shaft, 0.),
            ];
            polygon(&points.map(|(x, y)| (x, if preset == "upArrow" { h - y } else { y })))
        }
        "leftRightArrow" => {
            let (shaft, head) = (
                h * (1. - part("adj1", 50_000.)) / 2.,
                least * part("adj2", 50_000.),
            );
            polygon(&[
                (0., h / 2.),
                (head, 0.),
                (head, shaft),
                (w - head, shaft),
                (w - head, 0.),
                (w, h / 2.),
                (w - head, h),
                (w - head, h - shaft),
                (head, h - shaft),
                (head, h),
            ])
        }
        "plus" | "mathPlus" => {
            let arm = least * part("adj1", 25_000.);
            polygon(&[
                (arm, 0.),
                (w - arm, 0.),
                (w - arm, arm),
                (w, arm),
                (w, h - arm),
                (w - arm, h - arm),
                (w - arm, h),
                (arm, h),
                (arm, h - arm),
                (0., h - arm),
                (0., arm),
                (arm, arm),
            ])
        }
        "can" | "flowChartMagneticDisk" => {
            let cap = (least * part("adj1", 25_000.) / 2.).min(h / 2.);
            format!(
                "M0 {cap:.2}a{:.2} {cap:.2} 0 0 1 {w:.2} 0V{:.2}a{:.2} {cap:.2} 0 0 1 -{w:.2} 0zM0 {cap:.2}a{:.2} {cap:.2} 0 0 0 {w:.2} 0a{:.2} {cap:.2} 0 0 1 -{w:.2} 0",
                w / 2.,
                h - cap,
                w / 2.,
                w / 2.,
                w / 2.
            )
        }
        "heart" => format!(
            "M{0:.2} {1:.2}C{2:.2} {3:.2} {4:.2} {1:.2} {0:.2} {h:.2}C{5:.2} {1:.2} {6:.2} {3:.2} {0:.2} {1:.2}z",
            w / 2.,
            h / 4.,
            w * 0.708,
            -h / 3.,
            w * 1.53,
            -w * 0.53,
            w * 0.292
        ),
        "smileyFace" => {
            let eye = |x: f32| ellipse(w * x, h * 0.36, least * 0.05, least * 0.05);
            format!(
                "{}{}{}M{3:.2} {4:.2}Q{5:.2} {6:.2} {7:.2} {4:.2}Q{5:.2} {8:.2} {3:.2} {4:.2}z",
                ellipse(w / 2., h / 2., w / 2., h / 2.),
                eye(0.35),
                eye(0.65),
                w * 0.24,
                h * 0.72,
                w / 2.,
                h * 0.94,
                w * 0.76,
                h * 0.92
            )
        }
        "cube" => {
            let deep = least * part("adj", 25_000.);
            format!(
                "M0 {deep:.2}L{deep:.2} 0H{w:.2}V{0:.2}L{1:.2} {h:.2}H0zM0 {deep:.2}H{1:.2}V{h:.2}V{deep:.2}zM{1:.2} {deep:.2}L{w:.2} 0z",
                h - deep,
                w - deep
            )
        }
        "upDownArrow" => {
            let (head, side) = (w * 0.5, w * 0.25);
            polygon(&[
                (w / 2., 0.),
                (w, head),
                (w - side, head),
                (w - side, h - head),
                (w, h - head),
                (w / 2., h),
                (0., h - head),
                (side, h - head),
                (side, head),
                (0., head),
            ])
        }
        "mathMinus" => format!(
            "M{:.2} {:.2}H{:.2}V{:.2}H{0:.2}z",
            w * 0.13,
            h * 0.38,
            w * 0.87,
            h * 0.62
        ),
        "mathEqual" => format!(
            "M{0:.2} {1:.2}H{2:.2}V{3:.2}H{0:.2}zM{0:.2} {4:.2}H{2:.2}V{5:.2}H{0:.2}z",
            w * 0.13,
            h * 0.2,
            w * 0.87,
            h * 0.44,
            h * 0.56,
            h * 0.8
        ),
        "lightningBolt" => polygon(&[
            (w * 0.39, 0.),
            (w * 0.6, h * 0.28),
            (w * 0.51, h * 0.32),
            (w * 0.77, h * 0.56),
            (w * 0.67, h * 0.6),
            (w, h),
            (w * 0.46, h * 0.69),
            (w * 0.57, h * 0.62),
            (w * 0.23, h * 0.46),
            (w * 0.35, h * 0.38),
            (0., h * 0.18),
        ]),
        "frame" => {
            let edge = least * part("adj1", 12_500.);
            format!(
                "M0 0H{w:.2}V{h:.2}H0zM{edge:.2} {edge:.2}V{:.2}H{:.2}V{edge:.2}z",
                h - edge,
                w - edge
            )
        }
        "snip1Rect" | "foldedCorner" | "flowChartDocument" | "snip2DiagRect" => {
            let cut = least * 0.16667;
            polygon(&[(0., 0.), (w - cut, 0.), (w, cut), (w, h), (0., h)])
        }
        "leftBrace" | "leftBracket" => {
            open = true;
            let r = (w / 2.).min(h / 4.);
            if preset == "leftBracket" {
                format!("M{w:.2} 0Q0 0 0 {r:.2}V{:.2}Q0 {h:.2} {w:.2} {h:.2}", h - r)
            } else {
                format!(
                    "M{w:.2} 0Q{0:.2} 0 {0:.2} {r:.2}V{1:.2}Q{0:.2} {2:.2} 0 {2:.2}Q{0:.2} {2:.2} {0:.2} {3:.2}V{4:.2}Q{0:.2} {h:.2} {w:.2} {h:.2}",
                    w / 2.,
                    h / 2. - r,
                    h / 2.,
                    h / 2. + r,
                    h - r
                )
            }
        }
        "rightBrace" | "rightBracket" => {
            open = true;
            let r = (w / 2.).min(h / 4.);
            if preset == "rightBracket" {
                format!(
                    "M0 0Q{w:.2} 0 {w:.2} {r:.2}V{:.2}Q{w:.2} {h:.2} 0 {h:.2}",
                    h - r
                )
            } else {
                format!(
                    "M0 0Q{0:.2} 0 {0:.2} {r:.2}V{1:.2}Q{0:.2} {2:.2} {w:.2} {2:.2}Q{0:.2} {2:.2} {0:.2} {3:.2}V{4:.2}Q{0:.2} {h:.2} 0 {h:.2}",
                    w / 2.,
                    h / 2. - r,
                    h / 2.,
                    h / 2. + r,
                    h - r
                )
            }
        }
        "arc" | "blockArc" | "pie" | "chord" => {
            let angle = |which: &str, usual: f32| {
                set.get(which).copied().unwrap_or(usual) / 60_000. * PI / 180.
            };
            let (from, to) = match preset {
                "arc" => (angle("adj1", 16_200_000.), angle("adj2", 0.)),
                "blockArc" => (angle("adj1", 10_800_000.), angle("adj2", 0.)),
                "pie" => (angle("adj1", 0.), angle("adj2", 16_200_000.)),
                _ => (angle("adj1", 2_700_000.), angle("adj2", 16_200_000.)),
            };
            let at = |angle: f32, far: f32| {
                (
                    w / 2. * (1. + angle.cos() * far),
                    h / 2. * (1. + angle.sin() * far),
                )
            };
            let large = i32::from((to - from).rem_euclid(2. * PI) > PI);
            let (start, end) = (at(from, 1.), at(to, 1.));
            let curve = format!(
                "M{:.2} {:.2}A{:.2} {:.2} 0 {large} 1 {:.2} {:.2}",
                start.0,
                start.1,
                w / 2.,
                h / 2.,
                end.0,
                end.1
            );
            match preset {
                "arc" => {
                    open = true;
                    curve
                }
                "pie" => format!("{curve}L{:.2} {:.2}z", w / 2., h / 2.),
                "chord" => curve + "z",
                _ => {
                    let far = 1. - 2. * set.get("adj3").copied().unwrap_or(25_000.) / 100_000.;
                    let (back, home) = (at(to, far), at(from, far));
                    format!(
                        "{curve}L{:.2} {:.2}A{:.2} {:.2} 0 {large} 0 {:.2} {:.2}z",
                        back.0,
                        back.1,
                        w / 2. * far,
                        h / 2. * far,
                        home.0,
                        home.1
                    )
                }
            }
        }
        _ => format!("M0 0H{w:.2}V{h:.2}H0z"),
    };
    Shape { path, open }
}

fn drawn(custom: Node, width: f32, height: f32) -> String {
    let mut path = String::new();
    for outline in kid(custom, "pathLst").map(kids).unwrap_or_default() {
        let size = |which, usual: f32| {
            numeric::<f32>(outline, which)
                .filter(|size| *size > 0.)
                .unwrap_or(usual)
        };
        let (w, h) = (size("w", width * 9_525.), size("h", height * 9_525.));
        let guides = Guides::read(custom, w, h);
        let (across, down) = (width / w, height / h);
        let mut at = (0., 0.);
        for step in kids(outline) {
            let points = kids(step)
                .into_iter()
                .filter(|node| name(*node) == "pt")
                .filter_map(|point| {
                    Some((
                        guides.value(attr(point, "x")?),
                        guides.value(attr(point, "y")?),
                    ))
                })
                .collect::<Vec<_>>();
            let letter = match name(step) {
                "moveTo" => 'M',
                "lnTo" => 'L',
                "cubicBezTo" => 'C',
                "quadBezTo" => 'Q',
                "close" => {
                    path.push('z');
                    continue;
                }
                "arcTo" => {
                    let angle = |which| {
                        attr(step, which).map_or(0., |value| guides.value(value)) / 60_000. * PI
                            / 180.
                    };
                    let far = |which| attr(step, which).map_or(0., |value| guides.value(value));
                    let (rx, ry, from, turn) =
                        (far("wR"), far("hR"), angle("stAng"), angle("swAng"));
                    let middle = (at.0 - rx * from.cos(), at.1 - ry * from.sin());
                    for half in [0.5, 1.] {
                        at = (
                            middle.0 + rx * (from + turn * half).cos(),
                            middle.1 + ry * (from + turn * half).sin(),
                        );
                        write!(
                            path,
                            "A{:.2} {:.2} 0 0 {} {:.2} {:.2}",
                            rx * across,
                            ry * down,
                            i32::from(turn > 0.),
                            at.0 * across,
                            at.1 * down
                        )
                        .ok();
                    }
                    continue;
                }
                _ => continue,
            };
            path.push(letter);
            for (x, y) in &points {
                write!(path, "{:.2} {:.2} ", x * across, y * down).ok();
            }
            at = points.last().copied().unwrap_or(at);
        }
    }
    path
}

struct Guides<'a>(HashMap<&'a str, f32>);

impl<'a> Guides<'a> {
    fn read(custom: Node<'a>, w: f32, h: f32) -> Self {
        let mut guides = Self(HashMap::from([
            ("w", w),
            ("h", h),
            ("l", 0.),
            ("t", 0.),
            ("r", w),
            ("b", h),
            ("hc", w / 2.),
            ("vc", h / 2.),
            ("wd2", w / 2.),
            ("hd2", h / 2.),
            ("wd4", w / 4.),
            ("hd4", h / 4.),
            ("ss", w.min(h)),
            ("ls", w.max(h)),
            ("cd2", 10_800_000.),
            ("cd4", 5_400_000.),
            ("cd8", 2_700_000.),
            ("3cd4", 16_200_000.),
        ]));
        for guide in ["avLst", "gdLst"]
            .iter()
            .filter_map(|list| kid(custom, list))
            .flat_map(kids)
        {
            if let (Some(name), Some(formula)) = (attr(guide, "name"), attr(guide, "fmla")) {
                let value = guides.worked_out(formula);
                guides.0.insert(name, value);
            }
        }
        guides
    }

    fn value(&self, text: &str) -> f32 {
        text.parse()
            .ok()
            .or_else(|| self.0.get(text).copied())
            .unwrap_or_default()
    }

    fn worked_out(&self, formula: &str) -> f32 {
        let mut words = formula.split_whitespace();
        let how = words.next().unwrap_or_default();
        let mut next = || words.next().map_or(0., |word| self.value(word));
        let (x, y, z) = (next(), next(), next());
        let turned = |angle: f32| angle / 60_000. * PI / 180.;
        let over = |top: f32, bottom: f32| if bottom == 0. { 0. } else { top / bottom };
        match how {
            "*/" => over(x * y, z),
            "+-" => x + y - z,
            "+/" => over(x + y, z),
            "?:" => {
                if x > 0. {
                    y
                } else {
                    z
                }
            }
            "abs" => x.abs(),
            "at2" => y.atan2(x) * 180. / PI * 60_000.,
            "cat2" => x * z.atan2(y).cos(),
            "sat2" => x * z.atan2(y).sin(),
            "cos" => x * turned(y).cos(),
            "sin" => x * turned(y).sin(),
            "tan" => x * turned(y).tan(),
            "max" => x.max(y),
            "min" => x.min(y),
            "mod" => (x * x + y * y + z * z).sqrt(),
            "pin" => y.max(x).min(z.max(x)),
            "sqrt" => x.max(0.).sqrt(),
            _ => x,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::office::xml::parse;

    #[test]
    fn drawn_shapes_follow_their_own_measurements() {
        let text = r#"<custGeom><gdLst><gd name="x1" fmla="*/ w 1 2"/></gdLst>
            <pathLst><path w="100" h="50"><moveTo><pt x="0" y="0"/></moveTo>
            <lnTo><pt x="x1" y="b"/></lnTo><close/></path></pathLst></custGeom>"#;
        let document = parse(text).unwrap();
        assert_eq!(
            drawn(document.root_element(), 200., 100.),
            "M0.00 0.00 L100.00 100.00 z"
        );
    }

    #[test]
    fn addresses_of_pictures_are_plain() {
        assert_eq!(address("ppt/media/a b.png"), "/media/ppt/media/a%20b.png");
    }
}
