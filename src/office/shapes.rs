use super::color::{Color, Theme};
use super::package::{Links, Package};
use super::xml::{Node, attr, escaped, find, kid, kids, link, name, named, numeric, val};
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

pub fn pair(holder: Node, which: &str, names: [&str; 2]) -> Option<(f32, f32)> {
    let held = kid(holder, which);
    let [first, second] = names.map(|name| numeric(held, name).map(pixels));
    Some((first?, second?))
}

pub fn padding(names: [&str; 4], find: impl Fn(&str) -> Option<f32>) -> String {
    let [top, right, bottom, left] = names.map(|name| find(name).map(pixels));
    format!(
        "padding:{:.1}px {:.1}px {:.1}px {:.1}px;",
        top.unwrap_or(4.8),
        right.unwrap_or(9.6),
        bottom.unwrap_or(4.8),
        left.unwrap_or(9.6)
    )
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
            x: numeric(off, "x").map_or(0., pixels),
            y: numeric(off, "y").map_or(0., pixels),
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
        let better = link(find(blip, "svgBlip"), "embed");
        let link = self.links.get(better.or_else(|| link(blip, "embed"))?)?;
        (!link.outside).then(|| address(&link.target))
    }

    pub fn fill<'a>(
        &self,
        holder: impl Into<Option<Node<'a>>>,
        held: Option<Color>,
    ) -> Option<Fill> {
        kids(holder).find_map(|node| self.painted(node, held))
    }

    pub fn painted(&self, node: Node, held: Option<Color>) -> Option<Fill> {
        match name(node) {
            "noFill" => Some(Fill::None),
            "solidFill" => self.theme.color_in(node, held).map(Fill::Color),
            "gradFill" => {
                let mut stops = kids(kid(node, "gsLst")?)
                    .filter_map(|stop| {
                        Some((
                            numeric::<f32>(stop, "pos")? / 100_000.,
                            self.theme.color_in(stop, held)?,
                        ))
                    })
                    .collect::<Vec<_>>();
                stops.sort_by(|a, b| a.0.total_cmp(&b.0));
                let angle = kid(node, "path")
                    .is_none()
                    .then(|| numeric::<f32>(kid(node, "lin"), "ang").unwrap_or_default() / 60_000.);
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
        let reference = kid(style, which).filter(|node| attr(*node, "idx") != Some("0"));
        self.theme.color_in(reference, None)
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
        let stroke = self
            .fill(line, None)
            .or_else(|| self.styled(style, "lnRef").map(Fill::Color));
        let shape = shape(looks, width, height);
        let mut defs = String::new();
        let mut before = String::new();
        let paint = |fill: &Fill, defs: &mut String| match fill {
            Fill::None | Fill::Picture(_) => "none".to_owned(),
            Fill::Color(color) => color.css(),
            Fill::Gradient(stops, angle) => {
                let id = self.id();
                let mut listed = String::new();
                for (at, color) in stops {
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
                }
                match angle {
                    Some(angle) => {
                        let (down, across) = (angle * PI / 180.).sin_cos();
                        let (down, across) = (down / 2., across / 2.);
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
        let thick = numeric(line, "w").map_or(1., pixels).max(0.5);
        let mut looks = String::new();
        if stroked != "none" {
            write!(looks, r#" stroke="{stroked}" stroke-width="{thick:.2}""#).ok();
            let dash = match val(line, "prstDash").unwrap_or_default() {
                "dot" | "sysDot" => Some([1., 2.]),
                "dash" | "dashDot" => Some([4., 3.]),
                "sysDash" | "sysDashDot" | "sysDashDotDot" => Some([3., 1.]),
                "lgDash" | "lgDashDot" | "lgDashDotDot" => Some([8., 3.]),
                _ => None,
            };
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
                if attr(kid(line, end), "type").is_some_and(|kind| kind != "none") {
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
        let Some(source) = kid(fill, "blip").and_then(|blip| self.picture(blip)) else {
            return String::new();
        };
        let cut = kid(fill, "srcRect").map_or([0.; 4], |cut| {
            ["l", "t", "r", "b"]
                .map(|side| numeric::<f32>(cut, side).unwrap_or_default() / 100_000.)
        });
        let (across, down) = (
            (1. - cut[0] - cut[2]).max(0.01),
            (1. - cut[1] - cut[3]).max(0.01),
        );
        let round = match attr(kid(looks, "prstGeom"), "prst") {
            Some("ellipse") => "border-radius:50%;".to_owned(),
            Some("roundRect") => format!(
                "border-radius:{:.1}px;",
                place.width.min(place.height) * 0.1667
            ),
            _ => String::new(),
        };
        let frame = kid(looks, "ln")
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
            open: kids(kid(custom, "pathLst")).all(|path| attr(path, "fill") == Some("none")),
        };
    }
    let preset = kid(looks, "prstGeom");
    let set = kids(kid(preset, "avLst"))
        .filter_map(|guide| {
            Some((
                attr(guide, "name")?,
                attr(guide, "fmla")?.strip_prefix("val ")?.parse().ok()?,
            ))
        })
        .collect::<HashMap<&str, f32>>();
    known(
        attr(preset, "prst").unwrap_or_default(),
        width,
        height,
        &set,
    )
}

fn polygon(points: impl IntoIterator<Item = (f32, f32)>) -> String {
    let mut path = String::new();
    for (x, y) in points {
        let letter = if path.is_empty() { 'M' } else { 'L' };
        write!(path, "{letter}{x:.2} {y:.2}").ok();
    }
    path + "z"
}

fn regular(corners: usize, w: f32, h: f32, deep: f32) -> String {
    polygon((0..corners).map(|at| {
        let angle = -PI / 2. + at as f32 * 2. * PI / corners as f32;
        let far = if at % 2 == 1 { deep } else { 1. };
        (
            w / 2. * (1. + angle.cos() * far),
            h / 2. * (1. + angle.sin() * far),
        )
    }))
}

fn worked(sum: &str, named: &impl Fn(&str) -> f32) -> f32 {
    let split = sum.rfind(['+', '-']).or_else(|| sum.rfind(['*', '/']));
    let Some(at) = split else {
        return sum.parse().unwrap_or_else(|_| named(sum));
    };
    let (left, right) = (worked(&sum[..at], named), worked(&sum[at + 1..], named));
    match sum.as_bytes()[at] {
        b'+' => left + right,
        b'-' => left - right,
        b'*' => left * right,
        _ => left / right,
    }
}

fn known(preset: &str, w: f32, h: f32, set: &HashMap<&str, f32>) -> Shape {
    let least = w.min(h);
    let usual = match preset {
        "frame" => 12_500.,
        "roundRect" | "round2SameRect" | "round1Rect" | "round2DiagRect" | "snipRoundRect" => {
            16_667.
        }
        "donut"
        | "parallelogram"
        | "flowChartInputOutput"
        | "trapezoid"
        | "hexagon"
        | "flowChartPreparation"
        | "plus"
        | "mathPlus"
        | "can"
        | "flowChartMagneticDisk"
        | "cube" => 25_000.,
        "octagon" => 29_289.,
        _ => 50_000.,
    };
    let first = set.get("adj1").or(set.get("adj")).unwrap_or(&usual) / 100_000.;
    let second = set.get("adj2").unwrap_or(&50_000.) / 100_000.;
    let round = match preset {
        "flowChartTerminator" => least / 2.,
        "flowChartAlternateProcess" | "wedgeRoundRectCallout" => least * 0.16667,
        _ => least * first.clamp(0., 0.5),
    };
    let twice = preset == "round2DiagRect";
    let named = |name: &str| match name {
        "w" => w,
        "h" => h,
        "s" => least,
        "a" => first,
        "head" => least * second,
        "beside" => w * (1. - first) / 2.,
        "above" => h * (1. - first) / 2.,
        "r" => round,
        "left" if twice || preset == "round2SameRect" => round,
        "right" if !twice => round,
        "low" if twice => round,
        "across" => (w / 2. - least * first).max(0.),
        "down" => (h / 2. - least * first).max(0.),
        "cap" => (least * first / 2.).min(h / 2.),
        "bend" => (w / 2.).min(h / 4.),
        _ => 0.,
    };
    let plan = match preset {
        "line" | "straightConnector1" => "M0 0L{w} {h}",
        "bentConnector2" => "M0 0H{w}V{h}",
        "bentConnector3" | "bentConnector4" | "bentConnector5" => "M0 0H{w*a}V{h}H{w}",
        "curvedConnector2" | "curvedConnector3" | "curvedConnector4" | "curvedConnector5" => {
            "M0 0C{w/2} 0 {w/2} {h} {w} {h}"
        }
        "roundRect"
        | "flowChartAlternateProcess"
        | "wedgeRoundRectCallout"
        | "flowChartTerminator" => {
            "M{r} 0H{w-r}a{r} {r} 0 0 1 {r} {r}V{h-r}a{r} {r} 0 0 1 -{r} {r}H{r}a{r} {r} 0 0 1 -{r} -{r}V{r}a{r} {r} 0 0 1 {r} -{r}z"
        }
        "round2SameRect" | "round1Rect" | "round2DiagRect" | "snipRoundRect" => {
            "M{left} 0H{w-right}a{right} {right} 0 0 1 {right} {right}V{h-low}a{low} {low} 0 0 1 -{low} {low}H0V{left}a{left} {left} 0 0 1 {left} -{left}z"
        }
        "ellipse" | "flowChartConnector" | "wedgeEllipseCallout" | "cloud" | "cloudCallout" => {
            "M{0} {h/2}a{w/2} {h/2} 0 1 0 {w} 0a{w/2} {h/2} 0 1 0 {-w} 0z"
        }
        "donut" => {
            "M{0} {h/2}a{w/2} {h/2} 0 1 0 {w} 0a{w/2} {h/2} 0 1 0 {-w} 0zM{w/2-across} {h/2}a{across} {down} 0 1 0 {across*2} 0a{across} {down} 0 1 0 {-across*2} 0z"
        }
        "smileyFace" => {
            "M{0} {h/2}a{w/2} {h/2} 0 1 0 {w} 0a{w/2} {h/2} 0 1 0 {-w} 0zM{w*0.35-s*0.05} {h*0.36}a{s*0.05} {s*0.05} 0 1 0 {s*0.05*2} 0a{s*0.05} {s*0.05} 0 1 0 {-s*0.05*2} 0zM{w*0.65-s*0.05} {h*0.36}a{s*0.05} {s*0.05} 0 1 0 {s*0.05*2} 0a{s*0.05} {s*0.05} 0 1 0 {-s*0.05*2} 0zM{w*0.24} {h*0.72}Q{w/2} {h*0.94} {w*0.76} {h*0.72}Q{w/2} {h*0.92} {w*0.24} {h*0.72}z"
        }
        "triangle" | "flowChartExtract" => "w*a,0 w,h 0,h",
        "flowChartMerge" => "0,0 w,0 w/2,h",
        "rtTriangle" => "0,0 w,h 0,h",
        "diamond" | "flowChartDecision" => "w/2,0 w,h/2 w/2,h 0,h/2",
        "parallelogram" | "flowChartInputOutput" => "s*a,0 w,0 w-s*a,h 0,h",
        "trapezoid" => "s*a,0 w-s*a,0 w,h 0,h",
        "hexagon" | "flowChartPreparation" => "s*a,0 w-s*a,0 w,h/2 w-s*a,h s*a,h 0,h/2",
        "octagon" => "s*a,0 w-s*a,0 w,s*a w,h-s*a w-s*a,h s*a,h 0,h-s*a 0,s*a",
        "homePlate" => "0,0 w-s*a,0 w,h/2 w-s*a,h 0,h",
        "chevron" => "0,0 w-s*a,0 w,h/2 w-s*a,h 0,h s*a,h/2",
        "rightArrow" | "leftArrow" | "notchedRightArrow" => {
            "0,above w-head,above w-head,0 w,h/2 w-head,h w-head,h-above 0,h-above"
        }
        "downArrow" | "upArrow" => {
            "beside,0 beside,h-head 0,h-head w/2,h w,h-head w-beside,h-head w-beside,0"
        }
        "leftRightArrow" => {
            "0,h/2 head,0 head,above w-head,above w-head,0 w,h/2 w-head,h w-head,h-above head,h-above head,h"
        }
        "upDownArrow" => {
            "w/2,0 w,w*0.5 w-w*0.25,w*0.5 w-w*0.25,h-w*0.5 w,h-w*0.5 w/2,h 0,h-w*0.5 w*0.25,h-w*0.5 w*0.25,w*0.5 0,w*0.5"
        }
        "plus" | "mathPlus" => {
            "s*a,0 w-s*a,0 w-s*a,s*a w,s*a w,h-s*a w-s*a,h-s*a w-s*a,h s*a,h s*a,h-s*a 0,h-s*a 0,s*a s*a,s*a"
        }
        "mathMinus" => "M{w*0.13} {h*0.38}H{w*0.87}V{h*0.62}H{w*0.13}z",
        "mathEqual" => {
            "M{w*0.13} {h*0.2}H{w*0.87}V{h*0.44}H{w*0.13}zM{w*0.13} {h*0.56}H{w*0.87}V{h*0.8}H{w*0.13}z"
        }
        "can" | "flowChartMagneticDisk" => {
            "M0 {cap}a{w/2} {cap} 0 0 1 {w} 0V{h-cap}a{w/2} {cap} 0 0 1 -{w} 0zM0 {cap}a{w/2} {cap} 0 0 0 {w} 0a{w/2} {cap} 0 0 1 -{w} 0"
        }
        "heart" => {
            "M{w/2} {h/4}C{w*0.708} {-h/3} {w*1.53} {h/4} {w/2} {h}C{-w*0.53} {h/4} {w*0.292} {-h/3} {w/2} {h/4}z"
        }
        "cube" => {
            "M0 {s*a}L{s*a} 0H{w}V{h-s*a}L{w-s*a} {h}H0zM0 {s*a}H{w-s*a}V{h}V{s*a}zM{w-s*a} {s*a}L{w} 0z"
        }
        "lightningBolt" => {
            "w*0.39,0 w*0.6,h*0.28 w*0.51,h*0.32 w*0.77,h*0.56 w*0.67,h*0.6 w,h w*0.46,h*0.69 w*0.57,h*0.62 w*0.23,h*0.46 w*0.35,h*0.38 0,h*0.18"
        }
        "frame" => "M0 0H{w}V{h}H0zM{s*a} {s*a}V{h-s*a}H{w-s*a}V{s*a}z",
        "snip1Rect" | "foldedCorner" | "flowChartDocument" | "snip2DiagRect" => {
            "0,0 w-s*0.16667,0 w,s*0.16667 w,h 0,h"
        }
        "leftBracket" => "M{w} 0Q0 0 0 {bend}V{h-bend}Q0 {h} {w} {h}",
        "leftBrace" => {
            "M{w} 0Q{w/2} 0 {w/2} {bend}V{h/2-bend}Q{w/2} {h/2} 0 {h/2}Q{w/2} {h/2} {w/2} {h/2+bend}V{h-bend}Q{w/2} {h} {w} {h}"
        }
        "rightBracket" => "M0 0Q{w} 0 {w} {bend}V{h-bend}Q{w} {h} 0 {h}",
        "rightBrace" => {
            "M0 0Q{w/2} 0 {w/2} {bend}V{h/2-bend}Q{w/2} {h/2} {w} {h/2}Q{w/2} {h/2} {w/2} {h/2+bend}V{h-bend}Q{w/2} {h} 0 {h}"
        }
        _ => "M0 0H{w}V{h}H0z",
    };
    let path = match preset {
        "arc" | "blockArc" | "pie" | "chord" => arc(preset, w, h, set),
        "pentagon" => regular(5, w, h, 1.),
        "star4" => regular(8, w, h, 0.38),
        "star5" => regular(10, w, h, 0.4),
        "star6" => regular(12, w, h, 0.58),
        "star8" | "star10" | "star12" => regular(20, w, h, 0.8),
        _ if plan.starts_with('M') => {
            let mut path = String::new();
            for (at, piece) in plan.split(['{', '}']).enumerate() {
                if at % 2 == 0 {
                    path.push_str(piece);
                } else {
                    write!(path, "{:.2}", worked(piece, &named)).ok();
                }
            }
            path
        }
        _ => polygon(plan.split(' ').filter_map(|point| {
            let (x, y) = point.split_once(',')?;
            let (x, y) = (worked(x, &named), worked(y, &named));
            Some((
                if preset == "leftArrow" { w - x } else { x },
                if preset == "upArrow" { h - y } else { y },
            ))
        })),
    };
    let open = !path.ends_with('z') && !matches!(preset, "can" | "flowChartMagneticDisk");
    Shape { path, open }
}

fn radians(angle: f32) -> f32 {
    angle / 60_000. * PI / 180.
}

fn arc(preset: &str, w: f32, h: f32, set: &HashMap<&str, f32>) -> String {
    let (from, to) = match preset {
        "arc" => (16_200_000., 0.),
        "blockArc" => (10_800_000., 0.),
        "pie" => (0., 16_200_000.),
        _ => (2_700_000., 16_200_000.),
    };
    let from = radians(set.get("adj1").copied().unwrap_or(from));
    let to = radians(set.get("adj2").copied().unwrap_or(to));
    let at = |angle: f32, far: f32| {
        format!(
            "{:.2} {:.2}",
            w / 2. * (1. + angle.cos() * far),
            h / 2. * (1. + angle.sin() * far)
        )
    };
    let large = i32::from((to - from).rem_euclid(2. * PI) > PI);
    let (across, down) = (w / 2., h / 2.);
    let curve = format!(
        "M{}A{across:.2} {down:.2} 0 {large} 1 {}",
        at(from, 1.),
        at(to, 1.)
    );
    match preset {
        "arc" => curve,
        "pie" => format!("{curve}L{across:.2} {down:.2}z"),
        "chord" => curve + "z",
        _ => {
            let far = 1. - 2. * set.get("adj3").unwrap_or(&25_000.) / 100_000.;
            format!(
                "{curve}L{}A{:.2} {:.2} 0 {large} 0 {}z",
                at(to, far),
                across * far,
                down * far,
                at(from, far)
            )
        }
    }
}

fn drawn(custom: Node, width: f32, height: f32) -> String {
    let mut path = String::new();
    for outline in kids(kid(custom, "pathLst")) {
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
            let points = named(step, "pt")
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
                    let set = |which| attr(step, which).map_or(0., |value| guides.value(value));
                    let (rx, ry) = (set("wR"), set("hR"));
                    let (from, turn) = (radians(set("stAng")), radians(set("swAng")));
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
            .into_iter()
            .flat_map(|list| kids(kid(custom, list)))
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
            "cos" => x * radians(y).cos(),
            "sin" => x * radians(y).sin(),
            "tan" => x * radians(y).tan(),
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
