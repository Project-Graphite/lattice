use crate::office::color::{Color, Theme};
use crate::office::xml::{self, Node, attr, flag, kid, kids, name, numeric, val};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::rc::Rc;

pub fn pixels(twips: f32) -> f32 {
    twips / 15.
}

fn twips(node: Node, wanted: &str) -> Option<f32> {
    let value = attr(node, wanted)?;
    if let Some(points) = value.strip_suffix("pt") {
        return Some(points.parse::<f32>().ok()? * 20.);
    }
    value.parse().ok()
}

macro_rules! layered {
    ($name:ident { $($field:ident: $kind:ty),* $(,)? }) => {
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct $name { $(pub $field: Option<$kind>),* }

        impl $name {
            pub fn over(&self, below: &Self) -> Self {
                Self { $($field: self.$field.clone().or_else(|| below.$field.clone())),* }
            }
        }
    };
}

layered!(Run {
    bold: bool,
    italic: bool,
    strike: bool,
    capitals: bool,
    small_capitals: bool,
    hidden: bool,
    underline: &'static str,
    color: String,
    back: String,
    font: String,
    size: f32,
    raised: &'static str,
    spacing: f32,
});

layered!(Para {
    align: &'static str,
    left: f32,
    right: f32,
    first: f32,
    before: f32,
    after: f32,
    line: String,
    back: String,
    borders: Rc<[Option<String>; 4]>,
    list: String,
    level: usize,
    outline: usize,
    breaks: bool,
    stops: Rc<Vec<(f32, &'static str, &'static str)>>,
    close: bool,
    backwards: bool,
});

pub fn border(node: Node) -> Option<String> {
    let kind = match attr(node, "val")? {
        "nil" | "none" => return Some("none".to_owned()),
        "double" | "triple" => "double",
        "dotted" => "dotted",
        "dashed" | "dashSmallGap" | "dotDash" | "dotDotDash" => "dashed",
        _ => "solid",
    };
    let width = (numeric::<f32>(node, "sz").unwrap_or(4.) / 6.).clamp(1., 12.);
    let width = if kind == "double" {
        width.max(3.)
    } else {
        width
    };
    let color = attr(node, "color")
        .and_then(Color::from_hex)
        .map_or("currentColor".to_owned(), Color::css);
    Some(format!("{width:.1}px {kind} {color}"))
}

pub fn borders(node: Node) -> [Option<String>; 4] {
    [
        ["top", "top"],
        ["right", "end"],
        ["bottom", "bottom"],
        ["left", "start"],
    ]
    .map(|names| {
        names
            .iter()
            .find_map(|side| kid(node, side))
            .and_then(border)
    })
}

pub fn shade(node: Node) -> Option<String> {
    let shade = kid(node, "shd")?;
    let fill = attr(shade, "fill").and_then(Color::from_hex);
    match attr(shade, "val") {
        Some("solid") => attr(shade, "color").and_then(Color::from_hex).or(fill),
        _ => fill,
    }
    .map(Color::css)
}

impl Run {
    pub fn read(node: Node, theme: &Theme) -> Self {
        let fonts = kid(node, "rFonts");
        Self {
            bold: flag(node, "b"),
            italic: flag(node, "i"),
            strike: flag(node, "strike").or_else(|| flag(node, "dstrike")),
            capitals: flag(node, "caps"),
            small_capitals: flag(node, "smallCaps"),
            hidden: flag(node, "vanish"),
            underline: val(node, "u").map(|kind| match kind {
                "none" => "none",
                "double" => "underline double",
                "dotted" | "dottedHeavy" => "underline dotted",
                "dash" | "dashLong" | "dashedHeavy" => "underline dashed",
                "wave" | "wavyHeavy" | "wavyDouble" => "underline wavy",
                _ => "underline",
            }),
            color: val(node, "color")
                .map(|hex| Color::from_hex(hex).map_or("inherit".to_owned(), Color::css)),
            back: val(node, "highlight")
                .map(|name| Color::named(name).map_or("transparent".to_owned(), Color::css))
                .or_else(|| shade(node)),
            font: fonts.and_then(|fonts| {
                attr(fonts, "asciiTheme")
                    .map(|name| theme.face(name))
                    .filter(|name| !name.is_empty())
                    .or_else(|| attr(fonts, "ascii").map(str::to_owned))
                    .or_else(|| attr(fonts, "hAnsi").map(str::to_owned))
            }),
            size: val(node, "sz").and_then(|size| Some(size.parse::<f32>().ok()? / 2.)),
            raised: val(node, "vertAlign").map(|place| match place {
                "superscript" => "super",
                "subscript" => "sub",
                _ => "baseline",
            }),
            spacing: val(node, "spacing").and_then(|space| Some(space.parse::<f32>().ok()? / 20.)),
        }
    }

    pub fn css(&self, below: &Self) -> String {
        let mut css = String::new();
        macro_rules! differs {
            ($field:ident, |$value:ident| $rule:expr) => {
                if self.$field != below.$field
                    && let Some($value) = &self.$field
                {
                    css.push_str(&$rule);
                }
            };
        }
        differs!(bold, |on| format!(
            "font-weight:{};",
            if *on { 700 } else { 400 }
        ));
        differs!(italic, |on| format!(
            "font-style:{};",
            if *on { "italic" } else { "normal" }
        ));
        if self.strike != below.strike || self.underline != below.underline {
            let line = match (self.underline.unwrap_or("none"), self.strike == Some(true)) {
                ("none", true) => "line-through".to_owned(),
                ("none", false) => "none".to_owned(),
                (line, true) => format!("{line} line-through"),
                (line, false) => line.to_owned(),
            };
            write!(css, "text-decoration:{line};").ok();
        }
        differs!(capitals, |on| format!(
            "text-transform:{};",
            if *on { "uppercase" } else { "none" }
        ));
        differs!(small_capitals, |on| format!(
            "font-variant-caps:{};",
            if *on { "small-caps" } else { "normal" }
        ));
        differs!(hidden, |on| if *on { "display:none;" } else { "" });
        differs!(color, |color| format!("color:{color};"));
        differs!(back, |color| format!("background:{color};"));
        differs!(font, |name| xml::font(name));
        differs!(size, |size| format!("font-size:{size}pt;"));
        differs!(spacing, |space| format!("letter-spacing:{space}pt;"));
        if let Some(place @ ("super" | "sub")) = self.raised
            && below.raised != self.raised
        {
            write!(css, "vertical-align:{place};font-size:.68em;line-height:0;").ok();
        }
        css
    }
}

impl Para {
    pub fn read(node: Node) -> Self {
        let (indent, spacing) = (kid(node, "ind"), kid(node, "spacing"));
        let indented = |names: [&str; 2]| {
            indent.and_then(|indent| names.iter().find_map(|name| twips(indent, name)))
        };
        let spaced = |name: &str, automatic: &str| {
            let spacing = spacing?;
            if attr(spacing, automatic).is_some_and(|on| xml::is_on(Some(on))) {
                return Some(280.);
            }
            twips(spacing, name)
        };
        let list = kid(node, "numPr");
        Self {
            align: val(node, "jc").map(|side| match side {
                "center" => "center",
                "right" | "end" => "right",
                "both" | "distribute" => "justify",
                _ => "left",
            }),
            left: indented(["left", "start"]),
            right: indented(["right", "end"]),
            first: indent.and_then(|indent| {
                twips(indent, "hanging")
                    .map(|hanging| -hanging)
                    .or_else(|| twips(indent, "firstLine"))
            }),
            before: spaced("before", "beforeAutospacing"),
            after: spaced("after", "afterAutospacing"),
            line: spacing.and_then(|spacing| {
                let line = twips(spacing, "line")?;
                Some(match attr(spacing, "lineRule") {
                    Some("exact") => format!("{}pt", line / 20.),
                    Some("atLeast") => format!("max(1.2em,{}pt)", line / 20.),
                    _ if (line - 240.).abs() < 1. => "normal".to_owned(),
                    _ => format!("{:.3}", line / 240. * 1.2),
                })
            }),
            back: shade(node),
            borders: kid(node, "pBdr").map(|lines| Rc::new(borders(lines))),
            list: list.and_then(|list| val(list, "numId")).map(str::to_owned),
            level: list
                .and_then(|list| val(list, "ilvl"))
                .and_then(|level| level.parse().ok()),
            outline: val(node, "outlineLvl").and_then(|level| level.parse().ok()),
            breaks: flag(node, "pageBreakBefore"),
            stops: kid(node, "tabs").map(|stops| {
                Rc::new(
                    kids(stops)
                        .into_iter()
                        .filter_map(|stop| {
                            let kind = match attr(stop, "val")? {
                                "clear" | "bar" => return None,
                                "right" | "end" => "right",
                                "center" => "center",
                                "decimal" => "right",
                                _ => "left",
                            };
                            let leader = match attr(stop, "leader") {
                                Some("dot" | "middleDot") => "dot",
                                Some("underscore" | "heavy") => "line",
                                Some("hyphen") => "dash",
                                _ => "",
                            };
                            Some((pixels(twips(stop, "pos")?), kind, leader))
                        })
                        .collect(),
                )
            }),
            close: flag(node, "contextualSpacing"),
            backwards: flag(node, "bidi"),
        }
    }

    pub fn css(&self, close_above: bool, close_below: bool) -> String {
        let mut css = String::new();
        let left = self.left.unwrap_or_default();
        let first = self.first.unwrap_or_default();
        let mut put = |name: &str, twips: f32| {
            if twips != 0. {
                write!(css, "{name}:{:.1}px;", pixels(twips)).ok();
            }
        };
        put("margin-left", left);
        put("margin-right", self.right.unwrap_or_default());
        put("text-indent", first);
        if !close_above {
            put("margin-top", self.before.unwrap_or_default());
        }
        if !close_below {
            put("margin-bottom", self.after.unwrap_or_default());
        }
        if let Some(align) = self.align.filter(|align| *align != "left") {
            write!(css, "text-align:{align};").ok();
        }
        if let Some(line) = self.line.as_ref().filter(|line| *line != "normal") {
            write!(css, "line-height:{line};").ok();
        }
        if let Some(back) = &self.back {
            write!(css, "background:{back};").ok();
        }
        if let Some(borders) = &self.borders {
            for (side, line) in ["top", "right", "bottom", "left"].iter().zip(&**borders) {
                if let Some(line) = line {
                    write!(css, "border-{side}:{line};padding-{side}:2px;").ok();
                }
            }
        }
        if self.backwards == Some(true) {
            css.push_str("direction:rtl;");
        }
        css
    }
}

#[derive(Clone, Default)]
pub struct Style<'a> {
    pub para: Para,
    pub run: Run,
    pub chain: Vec<Node<'a>>,
}

pub struct Styles<'a> {
    nodes: HashMap<&'a str, Node<'a>>,
    known: RefCell<HashMap<String, Rc<Style<'a>>>>,
    pub usual: HashMap<&'a str, &'a str>,
    pub base: Style<'a>,
}

impl<'a> Styles<'a> {
    pub fn read(root: Option<Node<'a>>, theme: &Theme) -> Self {
        let mut styles = Self {
            nodes: HashMap::new(),
            known: RefCell::default(),
            usual: HashMap::new(),
            base: Style {
                run: Run {
                    size: Some(10.),
                    font: Some("Times New Roman".to_owned()),
                    ..Run::default()
                },
                ..Style::default()
            },
        };
        for node in root.map(kids).unwrap_or_default() {
            match name(node) {
                "docDefaults" => {
                    if let Some(run) = xml::under(node, &["rPrDefault", "rPr"]) {
                        styles.base.run = Run::read(run, theme).over(&styles.base.run);
                    }
                    if let Some(para) = xml::under(node, &["pPrDefault", "pPr"]) {
                        styles.base.para = Para::read(para);
                    }
                }
                "style" => {
                    if let Some(id) = attr(node, "styleId") {
                        styles.nodes.insert(id, node);
                        if attr(node, "default").is_some_and(|on| xml::is_on(Some(on)))
                            && let Some(kind) = attr(node, "type")
                        {
                            styles.usual.insert(kind, id);
                        }
                    }
                }
                _ => {}
            }
        }
        styles
    }

    pub fn style(&self, id: &str, theme: &Theme) -> Rc<Style<'a>> {
        if let Some(known) = self.known.borrow().get(id) {
            return known.clone();
        }
        let mut style = Style::default();
        let mut next = Some(id);
        while let Some(node) = next.and_then(|id| self.nodes.get(id)) {
            if style.chain.len() > 20 {
                break;
            }
            if let Some(para) = kid(*node, "pPr") {
                style.para = style.para.over(&Para::read(para));
            }
            if let Some(run) = kid(*node, "rPr") {
                style.run = style.run.over(&Run::read(run, theme));
            }
            style.chain.push(*node);
            next = val(*node, "basedOn");
        }
        let style = Rc::new(style);
        self.known.borrow_mut().insert(id.to_owned(), style.clone());
        style
    }

    pub fn heading(&self, id: &str) -> Option<usize> {
        let name = val(*self.nodes.get(id)?, "name")?.to_lowercase();
        if name == "title" {
            return Some(0);
        }
        name.strip_prefix("heading ")?
            .parse::<usize>()
            .ok()
            .map(|level| level - 1)
            .filter(|level| *level < 6)
    }
}
