use super::color::Color;
use super::shapes::{Art, Fill, pixels};
use super::word::numbering::{counted, symbol};
use super::xml::{
    self, Node, attr, escape, escaped, flag, inner_text, is_on, kid, kids, link, name, numeric,
};
use std::fmt::Write as _;

#[derive(Clone, Default, PartialEq)]
enum Bullet {
    #[default]
    None,
    Mark(String),
    Counted(String, u32),
}

#[derive(Clone, Default)]
struct Look {
    size: f32,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    capitals: Option<&'static str>,
    color: Option<Color>,
    back: Option<Color>,
    font: String,
    raised: f32,
    spacing: f32,
}

#[derive(Clone, Default)]
struct Para {
    align: &'static str,
    margin: f32,
    indent: f32,
    before: (f32, bool),
    after: (f32, bool),
    line: (f32, bool),
    bullet: Bullet,
    bullet_color: Option<Color>,
    bullet_size: Option<f32>,
    backwards: bool,
    look: Look,
}

pub struct Around<'a> {
    pub lists: Vec<Node<'a>>,
    pub bodies: Vec<Node<'a>>,
    pub color: Option<Color>,
    pub slide: Option<usize>,
    pub size: f32,
}

fn spaced(node: Node) -> Option<(f32, bool)> {
    let space = kids(node).into_iter().next()?;
    let value = attr(space, "val")?;
    if name(space) == "spcPct" {
        let part = value
            .strip_suffix('%')
            .and_then(|part| Some(part.parse::<f32>().ok()? / 100.))
            .or_else(|| Some(value.parse::<f32>().ok()? / 100_000.))?;
        Some((part, true))
    } else {
        Some((value.parse::<f32>().ok()? / 100., false))
    }
}

impl Look {
    fn take(&mut self, node: Node, art: &Art) {
        if let Some(size) = numeric::<f32>(node, "sz") {
            self.size = size / 100.;
        }
        for (which, part) in [("b", &mut self.bold), ("i", &mut self.italic)] {
            if let Some(value) = attr(node, which) {
                *part = is_on(Some(value));
            }
        }
        if let Some(kind) = attr(node, "u") {
            self.underline = kind != "none";
        }
        if let Some(kind) = attr(node, "strike") {
            self.strike = kind != "noStrike";
        }
        match attr(node, "cap") {
            Some("all") => self.capitals = Some("text-transform:uppercase;"),
            Some("small") => self.capitals = Some("font-variant-caps:small-caps;"),
            Some(_) => self.capitals = None,
            None => {}
        }
        if let Some(raised) = numeric::<f32>(node, "baseline") {
            self.raised = raised / 100_000.;
        }
        if let Some(space) = numeric::<f32>(node, "spc") {
            self.spacing = space / 100.;
        }
        match art.fill(node, None) {
            Some(Fill::Color(color)) => self.color = Some(color),
            Some(Fill::Gradient(stops, _)) => {
                self.color = stops.first().map(|(_, color)| *color).or(self.color);
            }
            _ => {}
        }
        if let Some(back) = kid(node, "highlight") {
            self.back = art.theme.color_in(back, None);
        }
        if let Some(face) = kid(node, "latin").and_then(|font| attr(font, "typeface")) {
            self.font = art.theme.face(face);
        }
    }

    fn css(&self, scale: f32) -> String {
        let mut css = format!("font-size:{:.2}pt;", self.size * scale);
        if self.bold {
            css.push_str("font-weight:700;");
        }
        if self.italic {
            css.push_str("font-style:italic;");
        }
        match (self.underline, self.strike) {
            (true, true) => css.push_str("text-decoration:underline line-through;"),
            (true, false) => css.push_str("text-decoration:underline;"),
            (false, true) => css.push_str("text-decoration:line-through;"),
            _ => {}
        }
        css.push_str(self.capitals.unwrap_or_default());
        if let Some(color) = self.color {
            write!(css, "color:{};", color.css()).ok();
        }
        if let Some(back) = self.back {
            write!(css, "background:{};", back.css()).ok();
        }
        if !self.font.is_empty() {
            css.push_str(&xml::font(&self.font));
        }
        if self.raised != 0. {
            write!(
                css,
                "position:relative;top:{:.2}em;font-size:{:.2}pt;line-height:0;",
                -self.raised,
                self.size * scale * 0.66
            )
            .ok();
        }
        if self.spacing != 0. {
            write!(css, "letter-spacing:{}pt;", self.spacing).ok();
        }
        css
    }
}

impl Para {
    fn take(&mut self, node: Node, art: &Art) {
        if let Some(side) = attr(node, "algn") {
            self.align = match side {
                "ctr" => "center",
                "r" => "right",
                "just" | "dist" => "justify",
                _ => "left",
            };
        }
        if let Some(margin) = numeric::<f32>(node, "marL") {
            self.margin = pixels(margin);
        }
        if let Some(indent) = numeric::<f32>(node, "indent") {
            self.indent = pixels(indent);
        }
        if let Some(value) = attr(node, "rtl") {
            self.backwards = is_on(Some(value));
        }
        for part in kids(node) {
            match name(part) {
                "lnSpc" => self.line = spaced(part).unwrap_or(self.line),
                "spcBef" => self.before = spaced(part).unwrap_or(self.before),
                "spcAft" => self.after = spaced(part).unwrap_or(self.after),
                "buNone" => self.bullet = Bullet::None,
                "buChar" => {
                    self.bullet = Bullet::Mark(
                        attr(part, "char")
                            .unwrap_or("•")
                            .chars()
                            .map(symbol)
                            .collect(),
                    );
                }
                "buAutoNum" => {
                    self.bullet = Bullet::Counted(
                        attr(part, "type").unwrap_or("arabicPeriod").to_owned(),
                        numeric(part, "startAt").unwrap_or(1),
                    );
                }
                "buBlip" => self.bullet = Bullet::Mark("•".to_owned()),
                "buFont" => {
                    if let (Bullet::Mark(mark), Some("Wingdings")) =
                        (&mut self.bullet, attr(part, "typeface"))
                    {
                        *mark = "▪".to_owned();
                    }
                }
                "buClr" => self.bullet_color = art.theme.color_in(part, None),
                "buSzPct" => {
                    self.bullet_size = attr(part, "val").and_then(|size| {
                        size.trim_end_matches('%').parse::<f32>().ok().map(|part| {
                            if part > 1_000. {
                                part / 100_000.
                            } else {
                                part / 100.
                            }
                        })
                    });
                }
                "defRPr" => self.look.take(part, art),
                _ => {}
            }
        }
    }
}

fn wingding(node: Node) -> bool {
    kid(node, "buFont")
        .and_then(|font| attr(font, "typeface"))
        .is_some_and(|face| face.starts_with("Wingdings"))
}

fn numbered(kind: &str, number: u32) -> String {
    let style = if kind.starts_with("alphaLc") {
        "lowerLetter"
    } else if kind.starts_with("alphaUc") {
        "upperLetter"
    } else if kind.starts_with("romanLc") {
        "lowerRoman"
    } else if kind.starts_with("romanUc") {
        "upperRoman"
    } else {
        "decimal"
    };
    let number = counted(number, style);
    if kind.ends_with("ParenBoth") {
        format!("({number})")
    } else if kind.ends_with("ParenR") {
        format!("{number})")
    } else if kind.ends_with("Plain") {
        number
    } else {
        format!("{number}.")
    }
}

impl<'a> Around<'a> {
    fn body<T>(&self, own: Option<Node<'a>>, find: impl Fn(Node<'a>) -> Option<T>) -> Option<T> {
        own.into_iter()
            .chain(self.bodies.iter().rev().copied())
            .find_map(find)
    }

    pub fn draw(&self, text: Node<'a>, art: &Art) -> String {
        let own = kid(text, "bodyPr");
        let inset = |which: &str, usual: f32| {
            self.body(own, |node| numeric::<f32>(node, which))
                .map_or(usual, pixels)
        };
        let fitted = own.and_then(|own| kid(own, "normAutofit"));
        let part = |which: &str| {
            fitted
                .and_then(|fitted| numeric::<f32>(fitted, which))
                .map(|part| part / 100_000.)
        };
        let (scale, tighter) = (
            part("fontScale").unwrap_or(1.),
            part("lnSpcReduction").unwrap_or_default(),
        );
        let anchor = self.body(own, |node| attr(node, "anchor"));
        let middle = self
            .body(own, |node| attr(node, "anchorCtr"))
            .is_some_and(|on| on == "1");
        let mut css = format!(
            "padding:{:.1}px {:.1}px {:.1}px {:.1}px;justify-content:{};",
            inset("tIns", 4.8),
            inset("rIns", 9.6),
            inset("bIns", 4.8),
            inset("lIns", 9.6),
            match anchor {
                Some("ctr") => "center",
                Some("b") => "flex-end",
                _ => "flex-start",
            }
        );
        if self.body(own, |node| attr(node, "wrap")) == Some("none") {
            css.push_str("white-space:pre;");
        }
        if middle {
            css.push_str("align-items:center;");
        }
        match self.body(own, |node| attr(node, "vert")) {
            Some("vert" | "eaVert") => css.push_str("writing-mode:vertical-rl;"),
            Some("vert270") => css.push_str("writing-mode:sideways-lr;"),
            _ => {}
        }
        let columns = self
            .body(own, |node| numeric::<u32>(node, "numCol"))
            .filter(|count| (2..=16).contains(count));
        let paragraphs = self.paragraphs(text, art, scale, tighter);
        if let Some(count) = columns {
            return format!(
                r#"<div class="b" style="{css}"><div style="columns:{count};height:100%;column-fill:auto">{paragraphs}</div></div>"#
            );
        }
        format!(r#"<div class="b" style="{css}">{paragraphs}</div>"#)
    }

    pub fn paragraphs(&self, text: Node<'a>, art: &Art, scale: f32, tighter: f32) -> String {
        let mut out = String::new();
        let mut counts: Vec<(usize, String, u32)> = Vec::new();
        let own = kid(text, "lstStyle");
        for node in kids(text).into_iter().filter(|node| name(*node) == "p") {
            let set = kid(node, "pPr");
            let level = set
                .and_then(|set| numeric::<usize>(set, "lvl"))
                .unwrap_or_default()
                .min(8);
            let mut para = Para {
                align: "left",
                line: (1., true),
                look: Look {
                    size: self.size,
                    ..Look::default()
                },
                ..Para::default()
            };
            let named = format!("lvl{}pPr", level + 1);
            let mut winged = false;
            for (at, list) in self
                .lists
                .iter()
                .copied()
                .map(Some)
                .chain([own])
                .enumerate()
            {
                if at == self.lists.len() && self.color.is_some() {
                    para.look.color = self.color;
                }
                for part in ["defPPr", named.as_str()]
                    .iter()
                    .filter_map(|part| list.and_then(|list| kid(list, part)))
                {
                    winged = wingding(part) || (winged && kid(part, "buFont").is_none());
                    para.take(part, art);
                }
            }
            if let Some(set) = set {
                winged = wingding(set) || (winged && kid(set, "buFont").is_none());
                para.take(set, art);
            }
            if winged && let Bullet::Mark(mark) = &mut para.bullet {
                *mark = match mark.as_str() {
                    "§" | "n" => "▪",
                    "Ø" => "➢",
                    "ü" => "✓",
                    "q" | "o" => "☐",
                    "à" | "è" => "➔",
                    "v" => "❖",
                    "l" => "●",
                    _ => mark,
                }
                .to_owned();
            }
            let mut runs = String::new();
            let mut first = None;
            for part in kids(node) {
                let mut look = para.look.clone();
                if let Some(set) = kid(part, "rPr") {
                    look.take(set, art);
                }
                match name(part) {
                    "r" | "fld" => {
                        let words = match (attr(part, "type"), self.slide) {
                            (Some("slidenum"), Some(number)) => number.to_string(),
                            _ => kid(part, "t").map(inner_text).unwrap_or_default(),
                        };
                        let address = kid(part, "rPr")
                            .and_then(|set| kid(set, "hlinkClick"))
                            .and_then(|node| art.links.get(link(node, "id")?))
                            .filter(|link| link.outside)
                            .and_then(|link| xml::safe_link(&link.target));
                        if address.is_some() {
                            look.underline = true;
                            look.color = art.theme.scheme("hlink").or(look.color);
                        }
                        let css = look.css(scale);
                        match address {
                            Some(address) => {
                                write!(runs, r#"<a href="{}" style="{css}">"#, escaped(address))
                            }
                            None => write!(runs, r#"<span style="{css}">"#),
                        }
                        .ok();
                        escape(&words.replace(['\u{b}', '\r'], "\n"), &mut runs);
                        runs.push_str(if address.is_some() { "</a>" } else { "</span>" });
                        first.get_or_insert(look);
                    }
                    "br" => runs.push_str("<br>"),
                    "m" | "oMath" | "oMathPara" => {
                        write!(
                            runs,
                            r#"<span style="{}">{}</span>"#,
                            look.css(scale),
                            super::math::shown(part)
                        )
                        .ok();
                        first.get_or_insert(look);
                    }
                    _ => {}
                }
            }
            let empty = runs.is_empty();
            let look = first.unwrap_or_else(|| {
                let mut look = para.look.clone();
                if let Some(end) = kid(node, "endParaRPr") {
                    look.take(end, art);
                }
                look
            });
            let size = look.size * scale;
            let space = |(value, part): (f32, bool)| {
                if part {
                    value * size * 1.2
                } else {
                    value * scale
                }
            };
            let mut css = format!(
                "margin:{:.1}pt 0 {:.1}pt {:.1}px;text-indent:{:.1}px;font-size:{size:.2}pt;",
                space(para.before),
                space(para.after),
                para.margin,
                para.indent
            );
            if para.align != "left" {
                write!(css, "text-align:{};", para.align).ok();
            }
            let (line, part) = para.line;
            if part {
                write!(css, "line-height:{:.3};", (line - tighter).max(0.5) * 1.2).ok();
            } else {
                write!(css, "line-height:{:.1}pt;", line * scale).ok();
            }
            if para.backwards {
                css.push_str("direction:rtl;");
            }
            counts.retain(|(deep, ..)| *deep <= level);
            let mark = match &para.bullet {
                Bullet::None => {
                    if !empty {
                        counts.retain(|(deep, ..)| *deep < level);
                    }
                    None
                }
                _ if empty => None,
                Bullet::Mark(mark) => Some(mark.clone()),
                Bullet::Counted(kind, start) => {
                    let known = counts
                        .iter_mut()
                        .find(|(deep, same, _)| *deep == level && same == kind);
                    let number = match known {
                        Some((.., number)) => {
                            *number += 1;
                            *number
                        }
                        None => {
                            counts.retain(|(deep, ..)| *deep < level);
                            counts.push((level, kind.clone(), *start));
                            *start
                        }
                    };
                    Some(numbered(kind, number))
                }
            };
            write!(out, r#"<p style="{css}">"#).ok();
            if let Some(mark) = mark {
                let look = Look {
                    color: para.bullet_color.or(look.color),
                    underline: false,
                    strike: false,
                    raised: 0.,
                    size: look.size * para.bullet_size.unwrap_or(1.),
                    ..look
                };
                write!(
                    out,
                    r#"<span class="n" style="{}min-width:{:.1}px">{}</span>"#,
                    look.css(scale),
                    (-para.indent).max(0.),
                    escaped(&mark)
                )
                .ok();
            }
            out.push_str(if empty { "<br>" } else { &runs });
            out.push_str("</p>");
        }
        out
    }
}

pub fn has_words(text: Node) -> bool {
    text.descendants()
        .any(|node| name(node) == "t" && !inner_text(node).trim().is_empty())
        || flag(text, "fld").is_some()
}
