use crate::mods::Look;
use crate::settings::{Accent, Appearance, Colour, Corners, OwnSide, ThemeName};
use crate::shades::{
    Band, brightness, contrast, far_from, mix, number_of, readable, suits_words, words_on,
};
use gpui_kit::base::text::TextViewStyle;
use gpui_kit::component::scroll::ScrollbarMode;
use gpui_kit::component::{ActiveTheme, Theme, ThemeConfig, ThemeMode};
use gpui_kit::{
    App, Global, HighlightStyle, Hsla, Pixels, Refineable, Rgba, SharedString, StyleRefinement,
    Styled, WindowAppearance, px, rgb,
};
use serde::Deserialize;
use serde_json::Value;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

pub use crate::system::{DISPLAY_FONT, FONT, MONO_FONT};

const USUAL_RADIUS: f32 = 6.;
const ON_ACCENT: u32 = 0x16_161A;

thread_local! {
    static RADIUS: Cell<f32> = const { Cell::new(USUAL_RADIUS) };
}

fn rounded(usual: f32, radius: f32) -> f32 {
    if radius < USUAL_RADIUS {
        usual * radius / USUAL_RADIUS
    } else {
        usual + radius - USUAL_RADIUS
    }
}

pub fn corner(usual: f32) -> Pixels {
    px(rounded(usual, RADIUS.get()))
}

pub fn radius_of(corners: Corners) -> Option<u32> {
    match corners {
        Corners::Sharp => Some(1),
        Corners::Usual => None,
        Corners::Round => Some(12),
    }
}

pub fn corner_of(corners: Corners, usual: f32) -> Pixels {
    px(rounded(
        usual,
        radius_of(corners).map_or(USUAL_RADIUS, |radius| radius as f32),
    ))
}

pub fn accent_and_yours(theme: ThemeName, accent: Accent, cx: &App) -> [Hsla; 2] {
    let mut look = Look {
        own: cx.global::<Shown>().look.own,
        ..Look::default()
    };
    tint(&mut look, accent);
    let Source { dark, light, .. } = Source::of(theme, &look);
    let side = if cx.theme().is_dark() { dark } else { light };
    ["$accent", "$yours"].map(|name| side.colour(name))
}

pub fn marked(accent: Accent, cx: &App) -> Option<Hsla> {
    let (dark, light) = accent.shades()?;
    let [colour, ..] = if cx.theme().is_dark() { dark } else { light };
    Some(rgb(colour).into())
}

pub fn words_over(colour: Hsla) -> Hsla {
    rgb(words_on(number_of(colour))).into()
}

pub fn moved(chosen: Colour, shown: Hsla) -> Option<&'static str> {
    let shown = number_of(shown);
    (shown != chosen.0).then(|| {
        if brightness(shown) > brightness(chosen.0) {
            "lightened to be readable"
        } else {
            "darkened to be readable"
        }
    })
}

pub fn easy_on_yours(colours: &[u32], cx: &App) -> Vec<Hsla> {
    let band = number_of(ink(cx).yours);
    colours
        .iter()
        .map(|&words| rgb(Band::new(band, words, true, band, &[]).words).into())
        .collect()
}

pub fn mono(cx: &App) -> SharedString {
    cx.theme().mono_font_family.clone()
}

pub fn tint(look: &mut Look, accent: Accent) {
    let Some((dark, light)) = accent.shades() else {
        return;
    };
    for (colours, [accent, hover, pressed, yours]) in
        [(&mut look.dark, dark), (&mut look.light, light)]
    {
        colours.extend(
            [
                ("accent", accent),
                ("link", accent),
                ("mark", accent),
                ("accent_hover", hover),
                ("accent_pressed", pressed),
                ("yours", yours),
            ]
            .map(|(name, colour)| (name.to_owned(), colour)),
        );
    }
    look.dark.insert("on_accent".to_owned(), ON_ACCENT);
}

pub fn colour_yours(look: &mut Look, band: Option<Colour>, words: Option<Colour>) {
    for colours in [&mut look.dark, &mut look.light] {
        let chosen = [("yours", band), ("yours_text", words)];
        colours.extend(
            chosen
                .into_iter()
                .filter_map(|(name, colour)| Some((name.to_owned(), colour?.0))),
        );
    }
}

pub struct Ink {
    pub background: Hsla,
    pub surface: Hsla,
    pub raised: Hsla,
    pub overlay: Hsla,
    pub outline: Hsla,
    pub outline_strong: Hsla,
    pub line_number: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub faint: Hsla,
    pub soft: Hsla,
    pub mark: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub yours: Hsla,
    pub yours_text: Hsla,
    pub yours_quiet: Hsla,
    pub yours_inset: Hsla,
    pub yours_line: Hsla,
    pub yours_edge: Hsla,
    pub yours_selection: Hsla,
    pub positive: Hsla,
    pub warning: Hsla,
    pub danger: Hsla,
    pub selection: Hsla,
    pub found: Hsla,
    pub chart: [Hsla; 3],
    pub code_text: Hsla,
    pub keyword: Hsla,
    pub function: Hsla,
    pub constant: Hsla,
    pub ansi: [Hsla; 16],
}

impl Ink {
    pub fn on_yours(&self, code_block: &StyleRefinement) -> TextViewStyle {
        let rounded = StyleRefinement::default().rounded(corner(USUAL_RADIUS));
        let mut code = rounded
            .clone()
            .bg(self.raised)
            .border_color(self.outline)
            .text_color(self.code_text);
        code.refine(code_block);
        TextViewStyle::default()
            .with_foreground(self.yours_text)
            .with_muted_foreground(self.yours_quiet)
            .with_link(self.yours_text)
            .with_selection(self.yours_selection)
            .with_border(self.yours_line)
            .with_code_background(self.raised)
            .with_code_block(code)
            .with_inline_code(HighlightStyle {
                background_color: Some(self.yours_inset),
                ..HighlightStyle::default()
            })
            .with_table(rounded.bg(self.yours_inset).text_color(self.yours_text))
            .with_table_head(
                StyleRefinement::default()
                    .bg(self.yours_inset)
                    .text_color(self.yours_quiet),
            )
            .with_dark(self.yours_text.l > self.yours.l)
    }
}

const CHART: [&str; 3] = ["$text", "$muted", "$text@6B"];
const CODE: [&str; 13] = [
    "code_text",
    "comment",
    "punctuation",
    "operator",
    "keyword",
    "string",
    "escape",
    "constant",
    "type",
    "function",
    "property",
    "attribute",
    "tag",
];

fn number(hex: &str) -> Option<u32> {
    Colour::read(hex).map(|colour| colour.0)
}

#[derive(Clone, Deserialize)]
struct Colours {
    about: String,
    terminal: [String; 16],
    #[serde(flatten)]
    named: BTreeMap<String, String>,
}

impl Colours {
    fn under(mut self, look: &BTreeMap<String, u32>) -> Self {
        for (name, colour) in look {
            let colour = format!("#{colour:06X}");
            if name == "muted" {
                self.named.insert("faint".to_owned(), colour.clone());
            }
            self.named.insert(name.clone(), colour);
        }
        let behind = ["background", "surface"].map(|name| self.number(name));
        for (name, least) in [("accent", 3.), ("mark", 3.), ("link", 4.5)] {
            if look.contains_key(name) {
                self.set(name, readable(self.number(name), &behind, least));
            }
        }
        let [accent, words] = ["accent", "on_accent"].map(|name| self.number(name));
        if look.contains_key("accent") && contrast(accent, words) < 4.5 {
            self.set("on_accent", words_on(accent));
        }
        let [band, words, code] = ["yours", "yours_text", "raised"].map(|name| self.number(name));
        let is_chosen = look.contains_key("yours_text");
        let on_code = CODE.map(|name| self.number(name));
        let yours = Band::new(band, words, is_chosen, code, &on_code);
        for (name, colour) in [
            ("yours", yours.band),
            ("yours_text", yours.words),
            ("yours_quiet", yours.quiet),
            ("yours_inset", yours.inset),
            ("yours_line", yours.line),
            ("yours_edge", yours.edge),
        ] {
            self.set(name, colour);
        }
        let (over, share) = yours.selection;
        self.named.insert(
            "yours_selection".to_owned(),
            format!("#{over:06X}{:02X}", (share * 255.).round() as u8),
        );
        self
    }

    fn set(&mut self, name: &str, colour: u32) {
        self.named.insert(name.to_owned(), format!("#{colour:06X}"));
    }

    fn number(&self, name: &str) -> u32 {
        number(&self.hex(&format!("${name}"))).expect("the colours of a theme are valid")
    }

    fn own(dark: Self, light: Self, OwnSide { background, accent }: OwnSide) -> Self {
        let far = far_from(background.0);
        let is_dark = far > 0;
        let background = readable(background.0, &[far], 12.);
        let toward = |share| mix(background, far, share);
        let surface = if is_dark {
            toward(0.03)
        } else {
            mix(background, 0xFF_FFFF, 0.6)
        };
        let [raised, overlay, strong] = [0.05, 0.09, 0.15].map(toward);
        let behind = [background, surface, raised];
        let mut own = if is_dark { dark } else { light };
        let base = own.named.clone();
        for (name, colour) in &base {
            if let Some(colour) = number(colour) {
                own.set(name, readable(colour, &behind, 4.5));
            }
        }
        for colour in &mut own.terminal[1..] {
            let kept = number(colour).expect("the colours of a terminal are valid");
            *colour = format!("#{:06X}", readable(kept, &[background], 3.));
        }
        let least = readable(accent.0, &behind, 3.);
        let accent = (0..=40)
            .map(|step| mix(least, far, step as f32 / 40.))
            .find(|&accent| suits_words(accent))
            .unwrap_or(far);
        let on_accent = words_on(accent);
        let yours = (0..=40)
            .flat_map(|step| {
                [background, far]
                    .map(|to| mix(mix(accent, background, 0.45), to, step as f32 / 40.))
            })
            .find(|&yours| suits_words(yours) && contrast(yours, background) >= 2.)
            .unwrap_or(far);
        for (name, colour) in [
            ("background", background),
            ("surface", surface),
            ("raised", raised),
            ("overlay", overlay),
            ("outline", overlay),
            ("outline_strong", strong),
            ("text", mix(far, background, 0.08)),
            ("muted", readable(mix(far, background, 0.42), &behind, 4.5)),
            ("faint", readable(mix(far, background, 0.48), &behind, 4.5)),
            ("line_number", readable(strong, &[background, surface], 3.)),
            ("accent", accent),
            ("accent_hover", mix(accent, far_from(on_accent), 0.15)),
            ("accent_pressed", mix(accent, far_from(on_accent), 0.3)),
            ("on_accent", on_accent),
            ("link", readable(accent, &behind, 4.5)),
            ("mark", accent),
            ("yours", yours),
            ("yours_text", words_on(yours)),
            ("on_fill", background),
        ] {
            own.set(name, colour);
        }
        own.about = "Choose a background and accent colour".to_owned();
        own
    }

    fn hex(&self, value: &str) -> String {
        let Some(name) = value.strip_prefix('$') else {
            return value.to_owned();
        };
        let (name, opacity) = name.split_once('@').unwrap_or((name, ""));
        self.hex(&self.named[name]) + opacity
    }

    fn colour(&self, value: &str) -> Hsla {
        Rgba::try_from(self.hex(value).as_str())
            .expect("the colours of a theme are valid")
            .into()
    }

    fn painted(self, soft: &str, selection: &str) -> Side {
        let ink = Ink {
            background: self.colour("$background"),
            surface: self.colour("$surface"),
            raised: self.colour("$raised"),
            overlay: self.colour("$overlay"),
            outline: self.colour("$outline"),
            outline_strong: self.colour("$outline_strong"),
            line_number: self.colour("$line_number"),
            text: self.colour("$text"),
            muted: self.colour("$muted"),
            faint: self.colour("$faint"),
            soft: self.colour(soft),
            mark: self.colour("$mark"),
            accent: self.colour("$accent"),
            on_accent: self.colour("$on_accent"),
            yours: self.colour("$yours"),
            yours_text: self.colour("$yours_text"),
            yours_quiet: self.colour("$yours_quiet"),
            yours_inset: self.colour("$yours_inset"),
            yours_line: self.colour("$yours_line"),
            yours_edge: self.colour("$yours_edge"),
            yours_selection: self.colour("$yours_selection"),
            positive: self.colour("$positive"),
            warning: self.colour("$warning"),
            danger: self.colour("$danger"),
            selection: self.colour(selection),
            found: self.colour("$warning@4D"),
            chart: CHART.map(|colour| self.colour(colour)),
            code_text: self.colour("$code_text"),
            keyword: self.colour("$keyword"),
            function: self.colour("$function"),
            constant: self.colour("$constant"),
            ansi: self.terminal.each_ref().map(|colour| self.colour(colour)),
        };
        Side {
            about: self.about,
            ink,
        }
    }

    fn fill(&self, value: &mut Value) {
        match value {
            Value::String(text) => *text = self.hex(text),
            Value::Object(fields) => fields.values_mut().for_each(|field| self.fill(field)),
            _ => {}
        }
    }

    fn filled(&self, name: &str, mode: &str) -> Value {
        let mut theme = serde_json::from_str(include_str!("../assets/theme.json"))
            .expect("the bundled theme is valid");
        self.fill(&mut theme);
        theme["name"] = format!("{name} {mode}").into();
        theme["mode"] = mode.into();
        theme
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Calm,
    Colourful,
    WellKnown,
    EasyToSee,
    #[serde(skip)]
    Own,
}

impl Group {
    pub const ALL: [(&str, Self); 5] = [
        ("Calm", Self::Calm),
        ("Colourful", Self::Colourful),
        ("Well known", Self::WellKnown),
        ("Easier to see", Self::EasyToSee),
        ("Custom", Self::Own),
    ];
}

#[derive(Deserialize)]
struct Source {
    name: String,
    group: Group,
    dark: Colours,
    light: Colours,
}

impl Source {
    fn of(theme: ThemeName, look: &Look) -> Self {
        let source =
            serde_json::from_str::<Self>(theme.file()).expect("the bundled themes are valid");
        let source = if theme == ThemeName::Own {
            let own = |side| Colours::own(source.dark.clone(), source.light.clone(), side);
            Self {
                name: "Your own".to_owned(),
                group: Group::Own,
                dark: own(look.own.dark),
                light: own(look.own.light),
            }
        } else {
            source
        };
        let over = |side: OwnSide, usual| match far_from(side.background.0) {
            _ if theme != ThemeName::Own => usual,
            0 => &look.light,
            _ => &look.dark,
        };
        Self {
            dark: source.dark.under(over(look.own.dark, &look.dark)),
            light: source.light.under(over(look.own.light, &look.light)),
            ..source
        }
    }

    fn painted(self) -> Painted {
        Painted {
            dark: self.dark.painted("$text@14", "$text@33"),
            light: self.light.painted("$text@0F", "$text@26"),
            name: self.name,
            group: self.group,
        }
    }
}

pub struct Side {
    pub about: String,
    pub ink: Ink,
}

pub struct Painted {
    pub name: String,
    pub group: Group,
    pub dark: Side,
    pub light: Side,
}

pub type Chosen = (ThemeName, Appearance);

struct Shown {
    chosen: Chosen,
    look: Look,
    themes: &'static [Painted],
}

impl Global for Shown {}

pub fn ink(cx: &App) -> &'static Ink {
    &side(&themes(cx)[cx.global::<Shown>().chosen.0 as usize], cx).ink
}

pub fn side(theme: &'static Painted, cx: &App) -> &'static Side {
    if cx.theme().is_dark() {
        &theme.dark
    } else {
        &theme.light
    }
}

pub fn themes(cx: &App) -> &'static [Painted] {
    cx.global::<Shown>().themes
}

pub fn described() -> impl Iterator<Item = String> {
    ThemeName::ALL.into_iter().map(|theme| {
        let Source {
            name, dark, light, ..
        } = Source::of(theme, &Look::default());
        format!("{name} {} {}", dark.about, light.about)
    })
}

fn painted(look: &Look) -> &'static [Painted] {
    Box::leak(Box::new(
        ThemeName::ALL.map(|theme| Source::of(theme, look).painted()),
    ))
}

pub fn init(chosen: Chosen, cx: &mut App) {
    let look = Look::default();
    cx.set_global(Shown {
        chosen,
        themes: painted(&look),
        look,
    });
    show(cx);
}

pub fn set(chosen: Chosen, cx: &mut App) {
    cx.global_mut::<Shown>().chosen = chosen;
    show(cx);
}

pub fn paint(look: &Look, cx: &mut App) {
    if cx.global::<Shown>().look == *look {
        return;
    }
    let shown = cx.global_mut::<Shown>();
    shown.themes = painted(look);
    shown.look = look.clone();
    show(cx);
}

fn show(cx: &mut App) {
    let Shown { chosen, look, .. } = cx.global::<Shown>();
    let source = Source::of(chosen.0, look);
    let radius = look.radius.map_or(USUAL_RADIUS, |radius| radius as f32);
    RADIUS.set(radius);
    let code_font = look
        .code_font
        .as_ref()
        .filter(|font| cx.text_system().all_font_names().contains(font))
        .map_or_else(|| MONO_FONT.into(), |font| font.clone().into());
    let [dark, light] = [(&source.dark, "dark"), (&source.light, "light")].map(|(side, mode)| {
        let mut theme = side.filled(&source.name, mode);
        for (name, usual) in [("radius", USUAL_RADIUS), ("radius.lg", 10.)] {
            theme[name] = (rounded(usual, radius).round() as u32).into();
        }
        let mut theme =
            serde_json::from_value::<ThemeConfig>(theme).expect("the bundled theme is valid");
        theme.font_family = Some(FONT.into());
        theme.mono_font_family = Some(SharedString::clone(&code_font));
        Rc::new(theme)
    });
    Theme::update(cx, |theme| {
        theme.dark_theme = dark;
        theme.light_theme = light;
        theme.focus_ring = false;
    });
    apply(cx.window_appearance(), cx);
}

pub fn system_changed(system: WindowAppearance, cx: &mut App) {
    if cx.global::<Shown>().chosen.1 == Appearance::System {
        apply(system, cx);
    }
}

fn apply(system: WindowAppearance, cx: &mut App) {
    let mode = match cx.global::<Shown>().chosen.1 {
        Appearance::System => ThemeMode::from(system),
        Appearance::Dark => ThemeMode::Dark,
        Appearance::Light => ThemeMode::Light,
    };
    Theme::change(mode, None, cx);
    let bars = &mut cx.global_mut::<gpui_kit::base::Theme>().scrollbar;
    let styles = bars.styles().clone();
    *bars = bars.clone().with_mode(ScrollbarMode::Always).with_styles(
        styles
            .track(|track| track.width(px(12.)))
            .thumb(|thumb| thumb.width(px(6.)).inset(px(3.)))
            .thumb_hover(|thumb| thumb.width(px(8.)).inset(px(2.)))
            .thumb_active(|thumb| thumb.width(px(8.)).inset(px(2.))),
    );
    cx.refresh_windows();
}

#[cfg(test)]
pub fn dark() -> Ink {
    Source::of(ThemeName::default(), &Look::default())
        .painted()
        .dark
        .ink
}

#[cfg(test)]
mod tests {
    use super::Source;
    use super::{CODE, Colours, Ink, Side, colour_yours, moved, rounded, tint};
    use crate::mods::Look;
    use crate::settings::{Accent, Colour, OwnSide, OwnTheme, ThemeName};
    use crate::shades::{Band, brightness as light_of, contrast as between, mix, number_of};
    use gpui_kit::{Hsla, StyleRefinement};
    use serde_json::Value;
    use std::collections::BTreeSet;

    fn themes(accent: Accent) -> Vec<Value> {
        let mut look = Look::default();
        tint(&mut look, accent);
        ThemeName::ALL
            .into_iter()
            .flat_map(|theme| {
                let source = Source::of(theme, &look);
                [(&source.dark, "dark"), (&source.light, "light")].map(|(side, mode)| {
                    let mut theme = side.filled(&source.name, mode);
                    for name in ["yours", "yours_text", "mark", "surface", "overlay"] {
                        theme[name] = side.hex(&format!("${name}")).into();
                    }
                    theme
                })
            })
            .collect()
    }

    fn brightness(colour: &str) -> f64 {
        let part = |at: usize| {
            let part = f64::from(u8::from_str_radix(&colour[at..at + 2], 16).unwrap()) / 255.;
            if part <= 0.039_28 {
                part / 12.92
            } else {
                ((part + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(1) + 0.7152 * part(3) + 0.0722 * part(5)
    }

    fn contrast(a: &str, b: &str) -> f64 {
        let (a, b) = (brightness(a), brightness(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn words_are_readable_and_what_you_said_stands_out() {
        for theme in Accent::CHOICES
            .into_iter()
            .flat_map(|(_, accent)| themes(accent))
        {
            let name = &theme["name"];
            let own = |name: &str| theme[name].as_str().unwrap();
            let colour = |name: &str| theme["colors"][name].as_str().unwrap();
            assert!(contrast(own("yours"), own("yours_text")) >= 4.5, "{name}");
            assert!(
                contrast(own("yours"), colour("background")) >= 1.5,
                "{name}"
            );
            assert!(contrast(own("mark"), own("surface")) >= 3., "{name}");
            assert!(
                contrast(colour("foreground"), own("overlay")) >= 4.5,
                "{name}"
            );
            for behind in ["background", "sidebar.background", "popover.background"] {
                for words in ["foreground", "muted.foreground", "link"] {
                    let contrast = contrast(colour(words), colour(behind));
                    assert!(contrast >= 4.5, "{name} {words} on {behind}: {contrast:.1}");
                }
            }
            for button in [
                "button.primary",
                "button.primary.hover",
                "danger",
                "warning",
            ] {
                let words = colour(&format!("{}.foreground", button.trim_end_matches(".hover")));
                let contrast = contrast(words, colour(&format!("{button}.background")));
                assert!(contrast >= 4.5, "{name} {button}: {contrast:.1}");
            }
        }
    }

    #[test]
    fn line_numbers_can_be_read() {
        for theme in themes(Accent::OfTheTheme) {
            let highlight = &theme["highlight"];
            let [number, behind] = ["editor.line_number", "editor.background"]
                .map(|name| highlight[name].as_str().unwrap());
            assert!(contrast(number, behind) >= 3., "{}", theme["name"]);
        }
    }

    #[test]
    fn your_messages_are_readable_in_any_colour() {
        let steps = [0, 0x55, 0x80, 0xB0, 0xFF];
        let colours = steps
            .into_iter()
            .flat_map(|red| steps.map(|green| [red, green]))
            .flat_map(|[red, green]| steps.map(|blue| Colour(red << 16 | green << 8 | blue)));
        for colour in colours {
            for (band, words) in [(Some(colour), None), (None, Some(colour))] {
                let mut look = Look::default();
                colour_yours(&mut look, band, words);
                let source = Source::of(ThemeName::Graphite, &look);
                for side in [&source.dark, &source.light] {
                    let [band, words] = ["$yours", "$yours_text"].map(|name| side.hex(name));
                    assert!(contrast(&band, &words) >= 4.5, "{words} on {band}");
                }
            }
        }
        let mut look = Look::default();
        colour_yours(&mut look, Some(Colour(0xFF_D000)), Some(Colour(0x10_2030)));
        let source = Source::of(ThemeName::Moss, &look);
        assert_eq!(source.dark.hex("$yours"), "#FFD000");
        assert_eq!(source.dark.hex("$yours_text"), "#102030");
    }

    #[test]
    fn an_accent_can_be_read_on_a_theme_of_your_own() {
        for ((_, accent), background) in Accent::CHOICES
            .into_iter()
            .flat_map(|accent| [0, 0x80_8080, 0xFF_FFFF].map(|behind| (accent, Colour(behind))))
        {
            let picked = OwnSide {
                background,
                accent: Colour(0xFF_FFFF),
            };
            let mut look = Look {
                own: OwnTheme {
                    dark: picked,
                    light: picked,
                },
                ..Look::default()
            };
            tint(&mut look, accent);
            let source = Source::of(ThemeName::Own, &look);
            for side in [&source.dark, &source.light] {
                let of = |name: &str| side.hex(&format!("${name}"));
                for (words, behind, least) in [
                    ("on_accent", "accent", 4.5),
                    ("mark", "surface", 3.),
                    ("link", "background", 4.5),
                ] {
                    let contrast = contrast(&of(words), &of(behind));
                    assert!(
                        contrast >= least,
                        "{words} on {behind} with {background:?} and {accent:?}: {contrast:.1}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_theme_of_your_own_is_readable_whatever_you_pick() {
        let steps = [0, 0x80, 0xFF];
        let colours = steps
            .into_iter()
            .flat_map(|red| steps.map(|green| [red, green]))
            .flat_map(|[red, green]| steps.map(|blue| Colour(red << 16 | green << 8 | blue)))
            .collect::<Vec<_>>();
        for &background in &colours {
            for &accent in &colours {
                let picked = OwnSide { background, accent };
                let look = Look {
                    own: OwnTheme {
                        dark: picked,
                        light: picked,
                    },
                    ..Look::default()
                };
                let made = Source::of(ThemeName::Own, &look).dark;
                let of = |name: &str| made.hex(&format!("${name}"));
                for (words, behind, least) in [
                    ("text", "raised", 7.),
                    ("text", "overlay", 4.5),
                    ("muted", "raised", 4.5),
                    ("faint", "surface", 4.5),
                    ("link", "raised", 4.5),
                    ("danger", "background", 4.5),
                    ("string", "surface", 4.5),
                    ("yours_text", "yours", 4.5),
                    ("yours", "background", 2.),
                    ("on_accent", "accent", 4.5),
                    ("on_accent", "accent_hover", 4.5),
                    ("mark", "surface", 3.),
                    ("line_number", "background", 3.),
                    ("line_number", "surface", 3.),
                ] {
                    let contrast = contrast(&of(words), &of(behind));
                    assert!(
                        contrast >= least,
                        "{words} on {behind} with {background:?} and {accent:?}: {contrast:.1}"
                    );
                }
            }
        }
        let black = OwnSide {
            background: Colour(0),
            accent: Colour(0x7F_B4D8),
        };
        let look = Look {
            own: OwnTheme {
                dark: black,
                light: black,
            },
            ..Look::default()
        };
        assert_eq!(
            Source::of(ThemeName::Own, &look).dark.hex("$background"),
            "#000000"
        );
    }

    #[test]
    fn the_colours_of_a_mod_go_over_every_theme() {
        let look = Look {
            dark: [
                ("background".to_owned(), 0x10_1418),
                ("muted".to_owned(), 0xAA_BBCC),
            ]
            .into(),
            ..Look::default()
        };
        for theme in ThemeName::ALL {
            let (usual, source) = (
                Source::of(theme, &Look::default()),
                Source::of(theme, &look),
            );
            let filled = source.dark.filled(&source.name, "dark");
            assert_eq!(filled["colors"]["background"], "#101418");
            assert_eq!(filled["highlight"]["editor.background"], "#101418");
            assert_eq!(filled["colors"]["muted.foreground"], "#AABBCC");
            assert_eq!(source.dark.hex("$faint"), "#AABBCC");
            assert_eq!(source.dark.hex("$mark"), usual.dark.hex("$mark"));
            assert_eq!(
                source.light.hex("$background"),
                usual.light.hex("$background")
            );
        }
    }

    #[test]
    fn corners_keep_their_order_however_round_they_are() {
        for radius in [0., 1., 6., 12., 16.] {
            let shown = [4., 6., 8., 10.].map(|usual| rounded(usual, radius));
            assert!(shown.is_sorted() && shown[0] >= 0., "{radius}: {shown:?}");
        }
        assert_eq!(rounded(8., 6.), 8.);
        assert_eq!(rounded(8., 0.), 0.);
    }

    #[test]
    fn code_is_coloured_and_readable_on_everything_it_sits_on() {
        for theme in themes(Accent::OfTheTheme) {
            let highlight = &theme["highlight"];
            let behind = [
                &highlight["editor.background"],
                &highlight["editor.active_line.background"],
                &theme["colors"]["muted.background"],
            ]
            .map(|colour| colour.as_str().unwrap());
            let mut colours = BTreeSet::new();
            for (name, style) in highlight["syntax"].as_object().unwrap() {
                let Some(colour) = style["color"].as_str() else {
                    continue;
                };
                colours.insert(colour);
                for behind in behind {
                    let contrast = contrast(colour, behind);
                    assert!(contrast >= 4.5, "{} {name}: {contrast:.1}", theme["name"]);
                }
            }
            assert!(colours.len() >= 10);
        }
    }

    fn over(behind: u32, colour: Hsla) -> u32 {
        mix(behind, number_of(colour), colour.a)
    }

    fn every_word_on_the_band(ink: &Ink, name: &str) {
        let style = ink.on_yours(&StyleRefinement::default());
        let band = number_of(ink.yours);
        let inset = over(band, style.inline_code().background_color.unwrap());
        let [words, quiet] = [style.foreground(), style.muted_foreground()].map(number_of);
        let least = if light_of(words) > light_of(band) {
            5.5
        } else {
            8.
        };
        let code = number_of(style.code_block().text.color.unwrap());
        for (what, colour, behind, least) in [
            ("words", words, band, least),
            ("a link", number_of(style.link()), band, least),
            (
                "a link under the mouse",
                over(band, style.link_hover()),
                band,
                4.5,
            ),
            ("quiet words", quiet, band, least * 0.85),
            ("inline code", words, inset, 4.5),
            ("the head of a table", quiet, inset, 4.5),
            ("selected words", words, over(band, style.selection()), 4.5),
            (
                "selected quiet words",
                quiet,
                over(band, style.selection()),
                4.5,
            ),
            (
                "a code block",
                code,
                number_of(style.code_background()),
                4.5,
            ),
            (
                "selected code",
                code,
                over(number_of(style.code_background()), style.selection()),
                3.5,
            ),
        ] {
            let contrast = between(colour, behind);
            assert!(
                contrast >= least - 0.01,
                "{name}: {what} #{colour:06X} on #{behind:06X}: {contrast:.2}"
            );
        }
        for (what, one, other, least) in [
            ("inline code", inset, band, 1.07),
            ("a line", number_of(style.border()), band, 1.3),
            ("a selection", over(band, style.selection()), band, 1.07),
        ] {
            let contrast = between(one, other);
            assert!(
                contrast >= least,
                "{name}: {what} #{one:06X} beside #{other:06X}: {contrast:.2}"
            );
        }
    }

    fn sides(theme: ThemeName, look: &Look) -> [(String, Side); 2] {
        let painted = Source::of(theme, look).painted();
        [
            (format!("{} dark", painted.name), painted.dark),
            (format!("{} light", painted.name), painted.light),
        ]
    }

    fn grid() -> impl Iterator<Item = Colour> + Clone {
        let steps = [0, 0x55, 0x80, 0xB0, 0xFF];
        steps
            .into_iter()
            .flat_map(move |red| steps.map(|green| [red, green]))
            .flat_map(move |[red, green]| steps.map(|blue| Colour(red << 16 | green << 8 | blue)))
    }

    #[test]
    fn everything_in_your_messages_is_readable_in_every_theme() {
        for theme in ThemeName::ALL {
            for (called, accent) in Accent::CHOICES {
                let mut look = Look::default();
                tint(&mut look, accent);
                for (name, side) in sides(theme, &look) {
                    every_word_on_the_band(&side.ink, &format!("{name}, {called}"));
                }
            }
            for band in grid() {
                let mut look = Look::default();
                colour_yours(&mut look, Some(band), None);
                for (name, side) in sides(theme, &look) {
                    every_word_on_the_band(&side.ink, &format!("{name}, {band:?}"));
                }
            }
        }
    }

    #[test]
    fn everything_in_your_messages_is_readable_in_any_text_colour() {
        for band in [0x2B_2B31, 0x80_8080, 0xD9_A441] {
            for words in grid() {
                let mut look = Look::default();
                colour_yours(&mut look, Some(Colour(band)), Some(words));
                for (name, side) in sides(ThemeName::Black, &look) {
                    every_word_on_the_band(&side.ink, &format!("{name}, {words:?}"));
                }
            }
        }
    }

    #[test]
    fn a_text_colour_that_is_hard_to_read_keeps_its_hue_and_says_so() {
        let shown = |words| {
            let mut look = Look::default();
            colour_yours(&mut look, Some(Colour(0x2B_2B31)), Some(Colour(words)));
            sides(ThemeName::Black, &look)[0].1.ink.yours_text
        };
        assert_eq!(moved(Colour(0xFF_D000), shown(0xFF_D000)), None);
        let blue = shown(0x24_62EA);
        assert_eq!(
            moved(Colour(0x24_62EA), blue),
            Some("lightened to be readable")
        );
        let wanted = Hsla::from(gpui_kit::rgb(0x24_62EA));
        assert!((blue.h - wanted.h).abs() < 0.02 && blue.s > 0.7, "{blue:?}");
        assert_eq!(
            moved(Colour(0xFF_FFFF), gpui_kit::rgb(0x10_1010).into()),
            Some("darkened to be readable")
        );
    }

    fn lab(colour: u32) -> [f32; 3] {
        let [_, red, green, blue] = colour.to_be_bytes().map(|part| {
            let part = f32::from(part) / 255.;
            if part <= 0.040_45 {
                part / 12.92
            } else {
                ((part + 0.055) / 1.055).powf(2.4)
            }
        });
        let long = (0.412_221_46 * red + 0.536_332_55 * green + 0.051_445_995 * blue).cbrt();
        let middle = (0.211_903_5 * red + 0.680_699_5 * green + 0.107_396_96 * blue).cbrt();
        let short = (0.088_302_46 * red + 0.281_718_85 * green + 0.629_978_7 * blue).cbrt();
        [
            0.210_454_26 * long + 0.793_617_8 * middle - 0.004_072_047 * short,
            1.977_998_5 * long - 2.428_592_2 * middle + 0.450_593_7 * short,
            0.025_904_037 * long + 0.782_771_77 * middle - 0.808_675_77 * short,
        ]
    }

    fn apart(one: u32, other: u32) -> f32 {
        let (one, other) = (lab(one), lab(other));
        let far = std::array::from_fn::<_, 3, _>(|at| (one[at] - other[at]).powi(2));
        far.iter().sum::<f32>().sqrt() * 100.
    }

    fn faults(name: &str, side: &Colours) -> Vec<String> {
        const GROUNDS: [&str; 4] = ["background", "surface", "raised", "overlay"];
        let of = |colour: &str| side.number(colour);
        let mut faults = Vec::new();
        let mut expect = |what: String, is: f32, least: f32| {
            if is < least {
                faults.push(format!("{name}: {what} is {is:.2}, not {least}"));
            }
        };
        for words in ["muted", "faint", "link", "positive", "warning", "danger"]
            .into_iter()
            .chain(CODE)
        {
            for behind in GROUNDS {
                expect(
                    format!("{words} on {behind}"),
                    between(of(words), of(behind)),
                    4.5,
                );
            }
        }
        for (one, other, least) in [
            ("text", "background", 8.5),
            ("text", "overlay", 5.5),
            ("line_number", "background", 3.),
            ("line_number", "surface", 3.),
            ("accent", "background", 3.),
            ("mark", "background", 3.),
            ("mark", "surface", 3.),
            ("on_accent", "accent", 4.5),
            ("on_accent", "accent_hover", 4.5),
            ("on_accent", "accent_pressed", 4.5),
            ("on_fill", "positive", 4.5),
            ("on_fill", "warning", 4.5),
            ("on_fill", "danger", 4.5),
            ("yours", "background", 1.5),
            ("yours_text", "yours", 7.),
            ("raised", "background", 1.05),
            ("raised", "surface", 1.06),
            ("overlay", "surface", 1.17),
            ("outline", "background", 1.14),
            ("outline", "raised", 1.08),
            ("outline_strong", "overlay", 1.2),
        ] {
            expect(
                format!("{one} on {other}"),
                between(of(one), of(other)),
                least,
            );
        }
        for (one, other) in [
            ("positive", "warning"),
            ("warning", "danger"),
            ("danger", "positive"),
        ] {
            expect(
                format!("{one} from {other}"),
                apart(of(one), of(other)),
                10.,
            );
        }
        expect(
            "yours from background".to_owned(),
            apart(of("yours"), of("background")),
            12.,
        );
        let code = CODE.map(|name| (name, of(name)));
        let code = [0, 4, 5, 6, 7, 8, 9, 10, 11, 12].map(|at| code[at]);
        for (at, (one, colour)) in code.into_iter().enumerate() {
            for (other, beside) in &code[at + 1..] {
                expect(format!("{one} from {other}"), apart(colour, *beside), 3.5);
            }
        }
        let terminal = side
            .terminal
            .each_ref()
            .map(|colour| super::number(colour).unwrap());
        for (at, &colour) in terminal.iter().enumerate().skip(1) {
            expect(
                format!("terminal {at} on background"),
                between(colour, of("background")),
                4.5,
            );
        }
        for at in 1..8 {
            expect(
                format!("terminal {at} from its bright one"),
                apart(terminal[at], terminal[at + 8]),
                3.,
            );
        }
        for bright in [0, 8] {
            for one in 1..7 {
                for other in one + 1..7 {
                    let [one, other] = [one, other].map(|at| at + bright);
                    expect(
                        format!("terminal {one} from {other}"),
                        apart(terminal[one], terminal[other]),
                        5.9,
                    );
                }
            }
            for (at, called, from, to) in [
                (1, "red", -10., 45.),
                (2, "green", 110., 170.),
                (3, "yellow", 65., 110.),
                (4, "blue", 225., 285.),
                (5, "magenta", 295., 360.),
                (6, "cyan", 170., 230.),
            ] {
                let [_, a, b] = lab(terminal[at + bright]);
                let hue = b.atan2(a).to_degrees();
                let is_hue = a.hypot(b) >= 0.03
                    && [hue, hue + 360.]
                        .iter()
                        .any(|hue| (from..=to).contains(hue));
                expect(
                    format!("terminal {} looking {called}", at + bright),
                    f32::from(u8::from(is_hue)),
                    1.,
                );
            }
        }
        faults
    }

    #[test]
    fn your_messages_are_pale_with_dark_words_in_every_light_theme() {
        for theme in ThemeName::ALL
            .into_iter()
            .filter(|theme| *theme != ThemeName::Own)
        {
            for (_, accent) in Accent::CHOICES {
                let mut look = Look::default();
                tint(&mut look, accent);
                let [_, (name, side)] = sides(theme, &look);
                let [band, words, edge] =
                    [side.ink.yours, side.ink.yours_text, side.ink.yours_edge].map(number_of);
                assert!(light_of(band) > light_of(words), "{name} {accent:?}");
                assert!(light_of(band) > light_of(edge), "{name} {accent:?}");
            }
        }
    }

    #[test]
    fn a_theme_keeps_the_rules_for_its_colours() {
        let mut found = Vec::new();
        for theme in ThemeName::ALL
            .into_iter()
            .filter(|theme| *theme != ThemeName::Own)
        {
            let source = serde_json::from_str::<Source>(theme.file()).unwrap();
            for (side, mode) in [(&source.dark, "dark"), (&source.light, "light")] {
                let name = format!("{} {mode}", source.name);
                found.extend(faults(&name, side));
                let [band, words, code] =
                    ["yours", "yours_text", "raised"].map(|name| side.number(name));
                let shown = Band::new(band, words, false, code, &[]);
                if (shown.band, shown.words) != (band, words) {
                    found.push(format!("{name}: yours_text on yours is hard to read"));
                }
            }
            for (name, side) in sides(theme, &Look::default()) {
                let ink = &side.ink;
                let page = number_of(ink.background);
                for (what, behind, least) in [
                    ("a match", ink.found, 3.),
                    ("a selection", ink.selection, 3.3),
                ] {
                    for words in [
                        ink.text,
                        ink.code_text,
                        ink.keyword,
                        ink.function,
                        ink.constant,
                    ] {
                        let is = between(number_of(words), over(page, behind));
                        if is < least {
                            found.push(format!("{name}: code on {what} is {is:.2}, not {least}"));
                        }
                    }
                }
                let behind = number_of(side.ink.raised);
                let [first, second, third] = side.ink.chart.map(|colour| over(behind, colour));
                for (one, other, least) in [
                    (first, second, 1.25),
                    (second, third, 1.25),
                    (third, behind, 1.8),
                ] {
                    if between(one, other) < least {
                        found.push(format!(
                            "{name}: a chart's #{one:06X} beside #{other:06X} is {:.2}, not {least}",
                            between(one, other)
                        ));
                    }
                }
            }
        }
        assert!(found.is_empty(), "\n{}", found.join("\n"));
    }

    #[test]
    fn the_documents_name_every_theme() {
        let text = include_str!("../docs/settings.md");
        for theme in ThemeName::ALL {
            let name = serde_json::to_string(&theme).unwrap();
            assert!(text.contains(&name), "docs/settings.md leaves out {name}");
        }
    }
}
