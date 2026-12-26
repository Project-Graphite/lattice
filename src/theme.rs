use crate::mods::Look;
use crate::settings::{Accent, Appearance, Corners, ThemeName};
use gpui_kit::component::{ActiveTheme, Theme, ThemeConfig, ThemeMode};
use gpui_kit::{App, Global, Hsla, Pixels, Rgba, SharedString, WindowAppearance, px};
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
    let mut look = Look::default();
    tint(&mut look, accent);
    let Source { dark, light, .. } = Source::of(theme, &look);
    let side = if cx.theme().is_dark() { dark } else { light };
    ["$accent", "$yours"].map(|name| side.colour(name))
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

pub struct Ink {
    pub background: Hsla,
    pub surface: Hsla,
    pub raised: Hsla,
    pub overlay: Hsla,
    pub outline: Hsla,
    pub outline_strong: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub faint: Hsla,
    pub soft: Hsla,
    pub mark: Hsla,
    pub yours: Hsla,
    pub yours_text: Hsla,
    pub positive: Hsla,
    pub warning: Hsla,
    pub danger: Hsla,
    pub selection: Hsla,
    pub ansi: [Hsla; 16],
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
        self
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
            text: self.colour("$text"),
            muted: self.colour("$muted"),
            faint: self.colour("$faint"),
            soft: self.colour(soft),
            mark: self.colour("$mark"),
            yours: self.colour("$yours"),
            yours_text: self.colour("$yours_text"),
            positive: self.colour("$positive"),
            warning: self.colour("$warning"),
            danger: self.colour("$danger"),
            selection: self.colour(selection),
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

#[derive(Deserialize)]
struct Source {
    name: String,
    dark: Colours,
    light: Colours,
}

impl Source {
    fn of(theme: ThemeName, look: &Look) -> Self {
        let source = serde_json::from_str::<Self>(match theme {
            ThemeName::Graphite => include_str!("../assets/themes/graphite.json"),
            ThemeName::SoftGraphite => include_str!("../assets/themes/soft_graphite.json"),
            ThemeName::Fog => include_str!("../assets/themes/fog.json"),
            ThemeName::Lamplight => include_str!("../assets/themes/lamplight.json"),
            ThemeName::Moss => include_str!("../assets/themes/moss.json"),
            ThemeName::Dusk => include_str!("../assets/themes/dusk.json"),
            ThemeName::Workbench => include_str!("../assets/themes/workbench.json"),
            ThemeName::Patrol => include_str!("../assets/themes/patrol.json"),
        })
        .expect("the bundled themes are valid");
        Self {
            dark: source.dark.under(&look.dark),
            light: source.light.under(&look.light),
            ..source
        }
    }

    fn painted(self) -> Painted {
        Painted {
            dark: self.dark.painted("$text@14", "$text@33"),
            light: self.light.painted("$text@0F", "$text@26"),
            name: self.name,
        }
    }
}

pub struct Side {
    pub about: String,
    pub ink: Ink,
}

pub struct Painted {
    pub name: String,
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
    use super::{rounded, tint};
    use crate::mods::Look;
    use crate::settings::{Accent, ThemeName};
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
                    for name in ["yours", "yours_text", "mark", "surface"] {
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
            assert!(contrast(own("yours"), colour("background")) >= 2., "{name}");
            assert!(contrast(own("mark"), own("surface")) >= 3., "{name}");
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
}
