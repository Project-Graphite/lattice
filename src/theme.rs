use crate::settings::Appearance;
use gpui_kit::component::{ActiveTheme, Theme, ThemeMode, ThemeSet};
use gpui_kit::{App, Global, Hsla, WindowAppearance, rgb, rgba};
use std::rc::Rc;
use std::sync::LazyLock;

pub const FONT: &str = "Segoe UI Variable Text";
pub const DISPLAY_FONT: &str = "Segoe UI Variable Display";
pub const MONO_FONT: &str = "Cascadia Mono";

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
    background: rgb(0x0C0C0E).into(),
    surface: rgb(0x131316).into(),
    raised: rgb(0x18181C).into(),
    overlay: rgb(0x1F1F24).into(),
    outline: rgb(0x1F1F24).into(),
    outline_strong: rgb(0x2C2C33).into(),
    text: rgb(0xE8E8EA).into(),
    muted: rgb(0x8B8B95).into(),
    faint: rgb(0x81818B).into(),
    soft: rgba(0xE8E8EA14).into(),
    positive: rgb(0x46B97A).into(),
    warning: rgb(0xD7A54A).into(),
    danger: rgb(0xF2A09A).into(),
    selection: rgba(0xE8E8EA33).into(),
    ansi: [
        0x26262C, 0xE58A83, 0x6FBF93, 0xD7A54A, 0x93ABCF, 0xBFA3CC, 0x86BDBF, 0xC9C9CF, 0x6E6E78,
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
    if cx.theme().is_dark() { &DARK } else { &LIGHT }
}

struct Choice(Appearance);

impl Global for Choice {}

pub fn init(appearance: Appearance, cx: &mut App) {
    let bundle: ThemeSet = serde_json::from_str(include_str!("../assets/graphite.json"))
        .expect("the bundled theme is valid");
    let mut themes = bundle.themes.into_iter().map(Rc::new);
    let (dark, light) = (themes.next(), themes.next());
    Theme::update(cx, |theme| {
        theme.dark_theme = dark.expect("the bundled theme has a dark mode");
        theme.light_theme = light.expect("the bundled theme has a light mode");
    });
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
