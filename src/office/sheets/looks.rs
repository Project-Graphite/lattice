use crate::office::color::{Color, Theme};
use crate::office::numbers;
use crate::office::xml::{self, Node, attr, is_on, kid, kids, name, numeric, parse, val};
use std::collections::HashMap;
use std::fmt::Write as _;

#[derive(Default)]
struct Look {
    format: String,
    wraps: bool,
    size: f32,
    spills: bool,
    plain: bool,
}

#[derive(Default)]
pub struct Looks {
    looks: Vec<Look>,
    pub changes: Vec<String>,
    pub css: String,
}

pub fn color(node: Node, theme: &Theme) -> Option<Color> {
    const OLD: [u32; 56] = [
        0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x800000,
        0x008000, 0x000080, 0x808000, 0x800080, 0x008080, 0xC0C0C0, 0x808080, 0x9999FF, 0x993366,
        0xFFFFCC, 0xCCFFFF, 0x660066, 0xFF8080, 0x0066CC, 0xCCCCFF, 0x000080, 0xFF00FF, 0xFFFF00,
        0x00FFFF, 0x800080, 0x800000, 0x008080, 0x0000FF, 0x00CCFF, 0xCCFFFF, 0xCCFFCC, 0xFFFF99,
        0x99CCFF, 0xFF99CC, 0xCC99FF, 0xFFCC99, 0x3366FF, 0x33CCCC, 0x99CC00, 0xFFCC00, 0xFF9900,
        0xFF6600, 0x666699, 0x969696, 0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366,
        0x333399, 0x333333,
    ];
    let found = if let Some(hex) = attr(node, "rgb") {
        Color::from_hex(hex)
    } else if let Some(at) = numeric::<usize>(node, "theme") {
        theme.numbered(at)
    } else {
        numeric::<usize>(node, "indexed")
            .map(|at| if at >= 8 { at - 8 } else { at })
            .and_then(|at| OLD.get(at))
            .map(|number| Color::from_number(*number))
    }?;
    Some(match numeric::<f32>(node, "tint") {
        Some(tint) if tint != 0. => found.tinted(tint),
        _ => found,
    })
}

fn lettering(node: Node, theme: &Theme) -> String {
    let mut css = String::new();
    let on = |which| xml::flag(node, which) == Some(true);
    if on("b") {
        css.push_str("font-weight:700;");
    }
    if on("i") {
        css.push_str("font-style:italic;");
    }
    let under = kid(node, "u").is_some_and(|line| attr(line, "val") != Some("none"));
    match (under, on("strike")) {
        (true, true) => css.push_str("text-decoration:underline line-through;"),
        (true, false) => css.push_str("text-decoration:underline;"),
        (false, true) => css.push_str("text-decoration:line-through;"),
        _ => {}
    }
    if let Some(color) = kid(node, "color")
        .filter(|node| numeric::<usize>(*node, "theme") != Some(1) || attr(*node, "tint").is_some())
        .and_then(|node| color(node, theme))
    {
        write!(css, "color:{};", color.css()).ok();
    }
    if let Some(size) = val(node, "sz").and_then(|size| size.parse::<f32>().ok()) {
        write!(css, "font-size:{size}pt;").ok();
    }
    if let Some(face) = val(node, "name") {
        css.push_str(&xml::font(face));
    }
    css
}

fn filling(node: Node, theme: &Theme) -> String {
    if let Some(pattern) = kid(node, "patternFill") {
        let kind = attr(pattern, "patternType");
        let part = |which| kid(pattern, which).and_then(|node| color(node, theme));
        let color = match kind {
            Some("none") => None,
            Some("solid") | None => part("fgColor").or_else(|| part("bgColor")),
            Some("gray125" | "gray0625") => part("bgColor"),
            Some(_) => part("bgColor").or_else(|| part("fgColor")),
        };
        return color
            .map(|color| format!("background-color:{};", color.css()))
            .unwrap_or_default();
    }
    let Some(gradient) = kid(node, "gradientFill") else {
        return String::new();
    };
    let stops = kids(gradient)
        .into_iter()
        .filter_map(|stop| {
            Some(format!(
                "{} {:.0}%",
                color(kid(stop, "color")?, theme)?.css(),
                numeric::<f32>(stop, "position")? * 100.
            ))
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "background:linear-gradient({:.0}deg,{stops});",
        numeric::<f32>(gradient, "degree").unwrap_or_default() + 90.
    )
}

fn edges(node: Node, theme: &Theme) -> String {
    let mut css = String::new();
    for side in kids(node) {
        let which = match name(side) {
            "left" | "start" => "left",
            "right" | "end" => "right",
            "top" => "top",
            "bottom" => "bottom",
            _ => continue,
        };
        let line = match attr(side, "style") {
            None | Some("none") => continue,
            Some("medium") => "2px solid",
            Some("thick") => "3px solid",
            Some("double") => "3px double",
            Some("dotted" | "hair") => "1px dotted",
            Some("mediumDashed" | "mediumDashDot" | "mediumDashDotDot") => "2px dashed",
            Some("dashed" | "dashDot" | "dashDotDot" | "slantDashDot") => "1px dashed",
            Some(_) => "1px solid",
        };
        let color = kid(side, "color")
            .and_then(|node| color(node, theme))
            .map_or("#000".to_owned(), Color::css);
        write!(css, "border-{which}:{line} {color};").ok();
    }
    css
}

impl Looks {
    pub fn read(text: Option<&str>, theme: &Theme) -> Self {
        let mut looks = Self::default();
        let Some(document) = text.and_then(parse) else {
            return looks;
        };
        let root = document.root_element();
        let list = |which| kid(root, which).map(kids).unwrap_or_default();
        let formats = list("numFmts")
            .into_iter()
            .filter_map(|format| {
                Some((
                    numeric::<u32>(format, "numFmtId")?,
                    attr(format, "formatCode")?,
                ))
            })
            .collect::<HashMap<_, _>>();
        let sizes = list("fonts")
            .into_iter()
            .map(|font| val(font, "sz").and_then(|size| size.parse::<f32>().ok()))
            .collect::<Vec<_>>();
        let fonts = list("fonts")
            .into_iter()
            .map(|font| lettering(font, theme))
            .collect::<Vec<_>>();
        let fills = list("fills")
            .into_iter()
            .map(|fill| filling(fill, theme))
            .collect::<Vec<_>>();
        let borders = list("borders")
            .into_iter()
            .map(|border| edges(border, theme))
            .collect::<Vec<_>>();
        if let Some(usual) = fonts.first() {
            write!(looks.css, ".cells td{{{usual}}}").ok();
        }
        for (at, set) in list("cellXfs").into_iter().enumerate() {
            let part = |which: &str, all: &[String]| {
                numeric::<usize>(set, which)
                    .filter(|at| *at > 0)
                    .and_then(|at| all.get(at).cloned())
                    .unwrap_or_default()
            };
            let mut css = part("fontId", &fonts) + &part("fillId", &fills);
            css += &part("borderId", &borders);
            let size = numeric::<usize>(set, "fontId")
                .and_then(|at| sizes.get(at).copied().flatten())
                .unwrap_or(11.);
            let align = kid(set, "alignment");
            let wraps = align
                .and_then(|align| attr(align, "wrapText"))
                .is_some_and(|on| is_on(Some(on)));
            let side = align.and_then(|align| attr(align, "horizontal"));
            match side {
                Some("center" | "centerContinuous") => css.push_str("text-align:center!important;"),
                Some("right") => css.push_str("text-align:right!important;"),
                Some("left" | "fill") => css.push_str("text-align:left!important;"),
                Some("justify" | "distributed") => css.push_str("text-align:justify;"),
                _ => {}
            }
            match align.and_then(|align| attr(align, "vertical")) {
                Some("center" | "distributed" | "justify") => {
                    css.push_str("vertical-align:middle;");
                }
                Some("top") => css.push_str("vertical-align:top;"),
                _ => {}
            }
            if let Some(indent) = align
                .and_then(|align| numeric::<f32>(align, "indent"))
                .filter(|indent| *indent > 0.)
            {
                write!(
                    css,
                    "padding-{}:{:.0}px;",
                    if side == Some("right") {
                        "right"
                    } else {
                        "left"
                    },
                    indent * 9. + 3.
                )
                .ok();
            }
            match align.and_then(|align| numeric::<u32>(align, "textRotation")) {
                Some(90 | 255) => css.push_str("writing-mode:sideways-lr;"),
                Some(180) => css.push_str("writing-mode:vertical-rl;"),
                _ => {}
            }
            if wraps {
                css.push_str("white-space:pre-wrap;");
            }
            if !css.is_empty() {
                write!(looks.css, ".cells td.x{at}{{{css}}}").ok();
            }
            let format = numeric::<u32>(set, "numFmtId").unwrap_or(0);
            looks.looks.push(Look {
                format: formats
                    .get(&format)
                    .copied()
                    .unwrap_or_else(|| numbers::built_in(format))
                    .to_owned(),
                wraps,
                size,
                spills: matches!(side, None | Some("left" | "general")),
                plain: css.is_empty(),
            });
        }
        looks.changes = list("dxfs")
            .into_iter()
            .map(|change| {
                kid(change, "font")
                    .map(|font| lettering(font, theme))
                    .unwrap_or_default()
                    + &kid(change, "fill")
                        .map(|fill| {
                            let inner = kid(fill, "patternFill")
                                .and_then(|pattern| kid(pattern, "bgColor"))
                                .and_then(|node| color(node, theme));
                            inner.map_or_else(
                                || filling(fill, theme),
                                |color| format!("background-color:{};", color.css()),
                            )
                        })
                        .unwrap_or_default()
                    + &kid(change, "border")
                        .map(|border| edges(border, theme))
                        .unwrap_or_default()
            })
            .collect();
        looks
    }

    pub fn format(&self, at: usize) -> &str {
        self.looks
            .get(at)
            .map_or("General", |look| look.format.as_str())
    }

    pub fn is_plain(&self, at: usize) -> bool {
        self.looks.get(at).is_none_or(|look| look.plain)
    }

    pub fn wraps(&self, at: usize) -> bool {
        self.looks.get(at).is_some_and(|look| look.wraps)
    }

    pub fn high(&self, at: usize, text: &str, width: f32) -> f32 {
        let (size, wraps) = self
            .looks
            .get(at)
            .map_or((11., false), |look| (look.size, look.wraps));
        let lines = if wraps {
            text.split('\n')
                .map(|line| {
                    (line.chars().count() as f32 * size * 0.68 / (width - 6.).max(8.))
                        .ceil()
                        .max(1.)
                })
                .sum()
        } else {
            1.
        };
        (lines * size * 1.82).min(546.)
    }

    pub fn spills(&self, at: usize) -> bool {
        self.looks.get(at).is_none_or(|look| look.spills)
    }
}
