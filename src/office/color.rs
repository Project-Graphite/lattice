use super::package::Package;
use super::xml::{Node, attr, kid, kids, name, numeric, parse};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub alpha: f32,
}

#[derive(Default)]
pub struct Theme {
    colors: HashMap<String, Color>,
    pub map: HashMap<String, String>,
    pub major: String,
    pub minor: String,
    pub text: String,
    pub part: String,
}

const NAMED: [(&str, u32); 24] = [
    ("black", 0x000000),
    ("white", 0xFFFFFF),
    ("red", 0xFF0000),
    ("green", 0x008000),
    ("blue", 0x0000FF),
    ("yellow", 0xFFFF00),
    ("cyan", 0x00FFFF),
    ("magenta", 0xFF00FF),
    ("gray", 0x808080),
    ("grey", 0x808080),
    ("orange", 0xFFA500),
    ("purple", 0x800080),
    ("darkBlue", 0x000080),
    ("darkCyan", 0x008080),
    ("darkGreen", 0x006400),
    ("darkMagenta", 0x800080),
    ("darkRed", 0x8B0000),
    ("darkYellow", 0x808000),
    ("darkGray", 0xA9A9A9),
    ("lightGray", 0xD3D3D3),
    ("navy", 0x000080),
    ("brown", 0xA52A2A),
    ("pink", 0xFFC0CB),
    ("silver", 0xC0C0C0),
];

impl Color {
    pub fn from_number(number: u32) -> Self {
        let part = |shift: u32| (number >> shift & 0xFF) as f32 / 255.;
        Self {
            r: part(16),
            g: part(8),
            b: part(0),
            alpha: 1.,
        }
    }

    pub fn from_hex(hex: &str) -> Option<Self> {
        let hex = hex.trim_start_matches('#');
        let hex = if hex.len() == 8 { hex.get(2..)? } else { hex };
        (hex.len() == 6)
            .then(|| u32::from_str_radix(hex, 16).ok().map(Self::from_number))
            .flatten()
    }

    pub fn named(name: &str) -> Option<Self> {
        NAMED
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, number)| Self::from_number(*number))
    }

    pub fn css(self) -> String {
        let byte = |part: f32| (part.clamp(0., 1.) * 255.).round() as u8;
        let (r, g, b) = (byte(self.r), byte(self.g), byte(self.b));
        if self.alpha >= 1. {
            format!("#{r:02x}{g:02x}{b:02x}")
        } else {
            format!("rgba({r},{g},{b},{:.3})", self.alpha.max(0.))
        }
    }

    pub fn is_dark(self) -> bool {
        self.r * 0.3 + self.g * 0.59 + self.b * 0.11 < 0.5
    }

    fn each(self, change: impl Fn(f32) -> f32) -> Self {
        Self {
            r: change(self.r),
            g: change(self.g),
            b: change(self.b),
            alpha: self.alpha,
        }
    }

    fn hsl(self) -> (f32, f32, f32) {
        let (high, low) = (
            self.r.max(self.g).max(self.b),
            self.r.min(self.g).min(self.b),
        );
        let (lightness, spread) = ((high + low) / 2., high - low);
        if spread <= f32::EPSILON {
            return (0., 0., lightness);
        }
        let saturation = spread / (1. - (2. * lightness - 1.).abs()).max(f32::EPSILON);
        let hue = if high == self.r {
            (self.g - self.b) / spread + 6.
        } else if high == self.g {
            (self.b - self.r) / spread + 2.
        } else {
            (self.r - self.g) / spread + 4.
        };
        (hue / 6. % 1., saturation, lightness)
    }

    fn from_hsl(hue: f32, saturation: f32, lightness: f32, alpha: f32) -> Self {
        let (saturation, lightness) = (saturation.clamp(0., 1.), lightness.clamp(0., 1.));
        let chroma = (1. - (2. * lightness - 1.).abs()) * saturation;
        let hue = hue.rem_euclid(1.) * 6.;
        let middle = chroma * (1. - (hue % 2. - 1.).abs());
        let (r, g, b) = match hue as u8 {
            0 => (chroma, middle, 0.),
            1 => (middle, chroma, 0.),
            2 => (0., chroma, middle),
            3 => (0., middle, chroma),
            4 => (middle, 0., chroma),
            _ => (chroma, 0., middle),
        };
        let base = lightness - chroma / 2.;
        Self {
            r: r + base,
            g: g + base,
            b: b + base,
            alpha,
        }
    }

    pub fn tinted(self, tint: f32) -> Self {
        let (hue, saturation, lightness) = self.hsl();
        let lightness = if tint < 0. {
            lightness * (1. + tint)
        } else {
            lightness * (1. - tint) + tint
        };
        Self::from_hsl(hue, saturation, lightness, self.alpha)
    }

    fn changed(self, how: Node) -> Self {
        let part = numeric::<f32>(how, "val").unwrap_or(100_000.) / 100_000.;
        let linear = |c: f32| c.max(0.).powf(2.2);
        let shown = |c: f32| c.clamp(0., 1.).powf(1. / 2.2);
        let (hue, saturation, lightness) = self.hsl();
        let hsl =
            |hue, saturation, lightness| Self::from_hsl(hue, saturation, lightness, self.alpha);
        match name(how) {
            "alpha" => Self {
                alpha: part,
                ..self
            },
            "alphaMod" => Self {
                alpha: self.alpha * part,
                ..self
            },
            "lumMod" => hsl(hue, saturation, lightness * part),
            "lumOff" => hsl(hue, saturation, lightness + part),
            "lum" => hsl(hue, saturation, part),
            "satMod" => hsl(hue, saturation * part, lightness),
            "satOff" => hsl(hue, saturation + part, lightness),
            "sat" => hsl(hue, part, lightness),
            "hueMod" => hsl(hue * part, saturation, lightness),
            "hueOff" => hsl(hue + part * 100_000. / 21_600_000., saturation, lightness),
            "shade" => self.each(|c| shown(linear(c) * part)),
            "tint" => self.each(|c| shown(linear(c) * part + 1. - part)),
            "inv" => self.each(|c| 1. - c),
            "gray" => {
                let gray = self.r * 0.3 + self.g * 0.59 + self.b * 0.11;
                self.each(|_| gray)
            }
            _ => self,
        }
    }
}

impl Theme {
    pub fn read(package: &Package, part: Option<&str>) -> Self {
        let mut theme = Self::default();
        let Some((part, text)) = part.and_then(|part| Some((part, package.text(part)?))) else {
            return theme;
        };
        if let Some(document) = parse(&text) {
            let elements = kid(document.root_element(), "themeElements");
            for color in elements
                .and_then(|elements| kid(elements, "clrScheme"))
                .map(kids)
                .unwrap_or_default()
            {
                if let Some(found) = theme.color_in(color, None) {
                    theme.colors.insert(name(color).to_owned(), found);
                }
            }
            let face = |which: &str| {
                elements
                    .and_then(|elements| kid(elements, "fontScheme"))
                    .and_then(|fonts| kid(fonts, which))
                    .and_then(|font| attr(kid(font, "latin")?, "typeface"))
                    .unwrap_or_default()
                    .to_owned()
            };
            (theme.major, theme.minor) = (face("majorFont"), face("minorFont"));
        }
        theme.part = part.to_owned();
        theme.text = text;
        theme
    }

    pub fn scheme(&self, name: &str) -> Option<Color> {
        let name = self.map.get(name).map_or(name, String::as_str);
        let name = match name {
            "bg1" => "lt1",
            "bg2" => "lt2",
            "tx1" => "dk1",
            "tx2" => "dk2",
            name => name,
        };
        self.colors.get(name).copied()
    }

    pub fn numbered(&self, index: usize) -> Option<Color> {
        const ORDER: [&str; 12] = [
            "lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4", "accent5",
            "accent6", "hlink", "folHlink",
        ];
        self.colors.get(*ORDER.get(index)?).copied()
    }

    pub fn accent(&self, index: usize) -> Color {
        let accent =
            self.scheme(&format!("accent{}", index % 6 + 1))
                .unwrap_or(Color::from_number(
                    [0x4472C4, 0xED7D31, 0xA5A5A5, 0xFFC000, 0x5B9BD5, 0x70AD47][index % 6],
                ));
        match index / 6 % 3 {
            0 => accent,
            1 => accent.tinted(-0.4),
            _ => accent.tinted(0.4),
        }
    }

    pub fn color(&self, node: Node, held: Option<Color>) -> Option<Color> {
        let base = match name(node) {
            "srgbClr" => Color::from_hex(attr(node, "val")?),
            "schemeClr" => match attr(node, "val")? {
                "phClr" => held,
                name => self.scheme(name),
            },
            "sysClr" => attr(node, "lastClr").and_then(Color::from_hex).or_else(|| {
                Some(Color::from_number(match attr(node, "val")? {
                    "window" => 0xFFFFFF,
                    _ => 0,
                }))
            }),
            "prstClr" => {
                let known = attr(node, "val")?;
                Color::named(known).or_else(|| Color::named(&known.replace("dk", "dark")))
            }
            "scrgbClr" => {
                let part = |which| Some(numeric::<f32>(node, which)? / 100_000.);
                Some(
                    Color {
                        r: part("r")?,
                        g: part("g")?,
                        b: part("b")?,
                        alpha: 1.,
                    }
                    .each(|c| c.max(0.).powf(1. / 2.2)),
                )
            }
            "hslClr" => Some(Color::from_hsl(
                numeric::<f32>(node, "hue")? / 21_600_000.,
                numeric::<f32>(node, "sat")? / 100_000.,
                numeric::<f32>(node, "lum")? / 100_000.,
                1.,
            )),
            _ => None,
        }?;
        Some(kids(node).into_iter().fold(base, Color::changed))
    }

    pub fn color_in(&self, node: Node, held: Option<Color>) -> Option<Color> {
        kids(node).into_iter().find_map(|kid| self.color(kid, held))
    }

    pub fn face(&self, name: &str) -> String {
        match name {
            _ if name.starts_with("+mj") || name.starts_with("major") => self.major.clone(),
            _ if name.starts_with("+mn") || name.starts_with("minor") => self.minor.clone(),
            name => name.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_colours_are_looked_up_and_changed() {
        let mut theme = Theme::default();
        theme
            .colors
            .insert("accent1".to_owned(), Color::from_number(0x4472C4));
        let shown = |xml: &str| {
            let document = parse(xml).unwrap();
            theme.color(document.root_element(), None).unwrap().css()
        };
        assert_eq!(shown(r#"<srgbClr val="FF0000"/>"#), "#ff0000");
        assert_eq!(
            shown(r#"<schemeClr val="accent1"><lumMod val="75000"/></schemeClr>"#),
            "#2f5597"
        );
        assert_eq!(
            shown(
                r#"<schemeClr val="accent1"><lumMod val="40000"/><lumOff val="60000"/></schemeClr>"#
            ),
            "#b4c7e7"
        );
        assert_eq!(
            shown(r#"<srgbClr val="000000"><alpha val="50000"/></srgbClr>"#),
            "rgba(0,0,0,0.500)"
        );
    }
}
