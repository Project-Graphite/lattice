use crate::mods::Look;
use crate::settings::Appearance;
use gpui_kit::component::{ActiveTheme, Theme, ThemeMode, ThemeSet};
use gpui_kit::{App, Global, Hsla, WindowAppearance, rgb, rgba};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::LazyLock;

pub use crate::system::{DISPLAY_FONT, FONT, MONO_FONT};

pub const YOURS: u32 = 0x48605A;

#[derive(Clone)]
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
    pub positive: Hsla,
    pub warning: Hsla,
    pub danger: Hsla,
    pub selection: Hsla,
    pub ansi: [Hsla; 16],
}

static DARK: LazyLock<Ink> = LazyLock::new(|| Ink {
    background: rgb(0x1E1E22).into(),
    surface: rgb(0x24242A).into(),
    raised: rgb(0x2A2A30).into(),
    overlay: rgb(0x33333A).into(),
    outline: rgb(0x33333A).into(),
    outline_strong: rgb(0x45454E).into(),
    text: rgb(0xD0D0D6).into(),
    muted: rgb(0xA6A6B0).into(),
    faint: rgb(0x9C9CA7).into(),
    soft: rgba(0xD0D0D614).into(),
    positive: rgb(0x46B97A).into(),
    warning: rgb(0xD7A54A).into(),
    danger: rgb(0xF2A09A).into(),
    selection: rgba(0xD0D0D633).into(),
    ansi: [
        0x3A3A42, 0xE58A83, 0x6FBF93, 0xD7A54A, 0x93ABCF, 0xBFA3CC, 0x86BDBF, 0xC4C4CC, 0x8E8E99,
        0xF2A09A, 0x8ED6AE, 0xE9C06F, 0xB0C5E4, 0xD5BCE0, 0xA5D6D8, 0xF4F4F6,
    ]
    .map(|hex| rgb(hex).into()),
});

static LIGHT: LazyLock<Ink> = LazyLock::new(|| Ink {
    background: rgb(0xF4F4F6).into(),
    surface: rgb(0xFFFFFF).into(),
    raised: rgb(0xEDEDF0).into(),
    overlay: rgb(0xE4E4E8).into(),
    outline: rgb(0xE4E4E8).into(),
    outline_strong: rgb(0xD0D0D6).into(),
    text: rgb(0x131316).into(),
    muted: rgb(0x5C5C66).into(),
    faint: rgb(0x64646E).into(),
    soft: rgba(0x1313160F).into(),
    positive: rgb(0x1F7A4C).into(),
    warning: rgb(0x8A5A00).into(),
    danger: rgb(0xB3261E).into(),
    selection: rgba(0x13131626).into(),
    ansi: [
        0x131316, 0xB3261E, 0x1F7A4C, 0x8A5A00, 0x2F5C9E, 0x7E3F93, 0x1C6F78, 0x5C5C66, 0x64646E,
        0xC43A31, 0x2A8F5B, 0x9C6A0A, 0x3F6FB5, 0x9152A6, 0x26828C, 0x2C2C33,
    ]
    .map(|hex| rgb(hex).into()),
});

pub fn ink(cx: &App) -> &'static Ink {
    let [dark, light] = dark_and_light(cx);
    if cx.theme().is_dark() { dark } else { light }
}

pub fn dark_and_light(cx: &App) -> [&'static Ink; 2] {
    match cx.try_global::<Painted>() {
        Some(Painted(_, inks)) => [&inks.0, &inks.1],
        None => [&DARK, &LIGHT],
    }
}

struct Painted(Look, &'static (Ink, Ink));

impl Global for Painted {}

fn inked(standard: &Ink, colours: &BTreeMap<String, u32>) -> Ink {
    let mut ink = standard.clone();
    for (name, &colour) in colours {
        let colour: Hsla = rgb(colour).into();
        match name.as_str() {
            "background" => ink.background = colour,
            "surface" => ink.surface = colour,
            "raised" => ink.raised = colour,
            "overlay" => ink.overlay = colour,
            "outline" => ink.outline = colour,
            "outline_strong" => ink.outline_strong = colour,
            "text" => {
                ink.text = colour;
                ink.soft = colour.opacity(0.08);
                ink.selection = colour.opacity(0.2);
            }
            "muted" => {
                ink.muted = colour;
                ink.faint = colour;
            }
            "positive" => ink.positive = colour,
            "warning" => ink.warning = colour,
            "danger" => ink.danger = colour,
            _ => {}
        }
    }
    ink
}

fn recoloured(key: &str, value: &str, standard: &Ink, painted: &Ink) -> Option<String> {
    let number = u32::from_str_radix(value.get(1..7)?, 16).ok()?;
    let colour: Hsla = rgb(number).into();
    let outline = |ink: &Ink| [ink.outline, ink.outline_strong];
    let others = |ink: &Ink| {
        [
            ink.background,
            ink.surface,
            ink.raised,
            ink.overlay,
            ink.text,
            ink.muted,
            ink.positive,
            ink.warning,
            ink.danger,
        ]
    };
    let ordered = |ink: &Ink| {
        if key.contains("border") {
            outline(ink)
                .into_iter()
                .chain(others(ink))
                .collect::<Vec<_>>()
        } else {
            others(ink).into_iter().chain(outline(ink)).collect()
        }
    };
    let next = ordered(standard)
        .into_iter()
        .zip(ordered(painted))
        .find(|(before, _)| *before == colour)?
        .1
        .to_rgb();
    let byte = |part: f32| (part * 255.).round() as u8;
    Some(format!(
        "#{:02X}{:02X}{:02X}{}",
        byte(next.r),
        byte(next.g),
        byte(next.b),
        &value[7..]
    ))
}

fn bundle(look: &Look, inks: &(Ink, Ink)) -> ThemeSet {
    let mut bundle: serde_json::Value =
        serde_json::from_str(include_str!("../assets/graphite.json"))
            .expect("the bundled theme is valid");
    let themes = bundle["themes"].as_array_mut().into_iter().flatten();
    for (theme, (standard, painted)) in themes.zip([(&*DARK, &inks.0), (&*LIGHT, &inks.1)]) {
        for (key, value) in theme["colors"].as_object_mut().into_iter().flatten() {
            if let Some(next) = value
                .as_str()
                .and_then(|value| recoloured(key, value, standard, painted))
            {
                *value = next.into();
            }
        }
        if let Some(radius) = look.radius {
            theme["radius"] = radius.into();
            theme["radius.lg"] = (radius + 4).into();
        }
    }
    serde_json::from_value(bundle).expect("recolouring keeps the theme valid")
}

pub fn paint(look: &Look, cx: &mut App) {
    if cx.try_global::<Painted>().map(|painted| &painted.0) == Some(look) {
        return;
    }
    let inks = Box::leak(Box::new((
        inked(&DARK, &look.dark),
        inked(&LIGHT, &look.light),
    )));
    load(&bundle(look, inks), cx);
    cx.set_global(Painted(look.clone(), inks));
    apply(cx.window_appearance(), cx);
}

fn load(bundle: &ThemeSet, cx: &mut App) {
    let mut themes = bundle.themes.iter().cloned().map(|mut theme| {
        theme.font_family = Some(FONT.into());
        theme.mono_font_family = Some(MONO_FONT.into());
        Rc::new(theme)
    });
    let (dark, light) = (themes.next(), themes.next());
    Theme::update(cx, |theme| {
        theme.dark_theme = dark.expect("the bundled theme has a dark mode");
        theme.light_theme = light.expect("the bundled theme has a light mode");
    });
}

struct Choice(Appearance);

impl Global for Choice {}

pub fn init(appearance: Appearance, cx: &mut App) {
    load(
        &serde_json::from_str(include_str!("../assets/graphite.json"))
            .expect("the bundled theme is valid"),
        cx,
    );
    set(appearance, cx);
}

pub fn set(appearance: Appearance, cx: &mut App) {
    cx.set_global(Choice(appearance));
    apply(cx.window_appearance(), cx);
}

pub fn system_changed(system: WindowAppearance, cx: &mut App) {
    if cx.global::<Choice>().0 == Appearance::System {
        apply(system, cx);
    }
}

fn apply(system: WindowAppearance, cx: &mut App) {
    let mode = match cx.global::<Choice>().0 {
        Appearance::System => ThemeMode::from(system),
        Appearance::Dark => ThemeMode::Dark,
        Appearance::Light => ThemeMode::Light,
    };
    Theme::change(mode, None, cx);
    cx.refresh_windows();
}

#[cfg(test)]
pub fn dark() -> &'static Ink {
    &DARK
}

#[cfg(test)]
mod tests {
    use serde_json::Value;
    use std::collections::BTreeSet;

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

    #[test]
    fn words_are_readable_and_what_you_said_stands_out() {
        let file = serde_json::from_str::<Value>(include_str!("../assets/graphite.json")).unwrap();
        let yours = format!("#{:06X}", super::YOURS);
        let contrast = |a: &str, b: &str| {
            let (a, b) = (brightness(a), brightness(b));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        assert!(contrast(&yours, "#FFFFFF") >= 4.5);
        for theme in file["themes"].as_array().unwrap() {
            let colour = |name: &str| theme["colors"][name].as_str().unwrap();
            assert!(contrast(&yours, colour("background")) >= 2.);
            for behind in ["background", "sidebar.background", "popover.background"] {
                for words in ["foreground", "muted.foreground"] {
                    let contrast = contrast(colour(words), colour(behind));
                    assert!(contrast >= 4.5, "{words} on {behind}: {contrast:.1}");
                }
            }
        }
    }

    #[test]
    fn code_is_coloured_and_readable_on_everything_it_sits_on() {
        let file = serde_json::from_str::<Value>(include_str!("../assets/graphite.json")).unwrap();
        for theme in file["themes"].as_array().unwrap() {
            let highlight = &theme["highlight"];
            let behind = [
                &highlight["editor.background"],
                &highlight["editor.active_line.background"],
                &theme["colors"]["muted.background"],
            ]
            .map(|colour| brightness(colour.as_str().unwrap()));
            let mut colours = BTreeSet::new();
            for (name, style) in highlight["syntax"].as_object().unwrap() {
                let Some(colour) = style["color"].as_str() else {
                    continue;
                };
                colours.insert(colour);
                for behind in behind {
                    let (a, b) = (brightness(colour), behind);
                    let contrast = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    assert!(contrast >= 4.5, "{} {name}: {contrast:.1}", theme["name"]);
                }
            }
            assert!(colours.len() >= 10);
        }
    }
}
