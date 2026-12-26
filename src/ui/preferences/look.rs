use super::SettingsExt;
use crate::settings::{
    Accent, Appearance, Colour, Companions, Corners, Icons, Motion, OwnSide, Settings, ThemeName,
    WorkingMark,
};
use crate::system;
use crate::theme::{self, Ink, corner, corner_of, ink};
use crate::ui::controls::{PICTURE, choice, pictured, sections, small_window};
use crate::ui::motion::{glide_as, working_as};
use crate::ui::parts::{HubExt, quiet, tip};
use crate::ui::{Hub, Setting, setting, settings_section};
use gpui_kit::assets::IconName;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::time::Duration;

const SMALL_PICTURE: Size<Pixels> = size(px(94.), px(56.));
const PUCK: f32 = 20.;
const CODE_FONTS: [&str; 16] = [
    "Cascadia Mono",
    "Cascadia Code",
    "JetBrains Mono",
    "Fira Code",
    "IBM Plex Mono",
    "Source Code Pro",
    "Geist Mono",
    "Commit Mono",
    "Iosevka",
    "Hack",
    "Consolas",
    "Lucida Console",
    "Ubuntu Mono",
    "Noto Sans Mono",
    "DejaVu Sans Mono",
    "Liberation Mono",
];

const BANDS: [(&str, u32); 10] = [
    ("Charcoal", 0x2B_2B31),
    ("Graphite", 0x50_505A),
    ("Slate", 0x47_5566),
    ("Blue", 0x2F_5FA8),
    ("Teal", 0x1F_6A70),
    ("Violet", 0x5F_4AA0),
    ("Rose", 0x8F_4560),
    ("Clay", 0x8A_5239),
    ("Amber", 0xD9_A441),
    ("Paper", 0xE6_E6EA),
];
const OF_THE_THEME: &str = "The theme's own";
const FITTING: &str = "Whatever reads best";
const SETTLED: Duration = Duration::from_millis(120);

#[derive(Clone, Copy)]
enum Part {
    Band,
    Words,
    Background,
    Accent,
}

impl Part {
    const ALL: [Self; 4] = [Self::Band, Self::Words, Self::Background, Self::Accent];

    fn now(self, settings: &Settings, side: &OwnSide) -> Option<Colour> {
        match self {
            Self::Band => settings.your_messages,
            Self::Words => settings.your_words,
            Self::Background => Some(side.background),
            Self::Accent => Some(side.accent),
        }
    }
}

fn code_fonts(cx: &App) -> Vec<SharedString> {
    let installed = cx.text_system().all_font_names();
    let usual = SharedString::from(theme::MONO_FONT);
    let others = CODE_FONTS
        .into_iter()
        .filter(|font| usual != *font && installed.iter().any(|known| known == font));
    std::iter::once(usual.clone())
        .chain(others.map(SharedString::from))
        .collect()
}

fn sample(ink: &Ink) -> Div {
    let code = [(22., 5), (38., 4), (30., 2), (16., 3)];
    h_flex()
        .items_start()
        .bg(ink.background)
        .text_size(px(10.5))
        .child(
            div()
                .w(px(18.))
                .h_full()
                .flex_shrink_0()
                .pt_2()
                .bg(ink.surface)
                .border_r_1()
                .border_color(ink.outline)
                .child(div().w(px(3.)).h(px(14.)).rounded_r(px(2.)).bg(ink.mark)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .p_2()
                .gap(px(5.))
                .child(
                    div()
                        .px_2()
                        .py(px(3.))
                        .rounded(corner(5.))
                        .bg(ink.yours)
                        .text_color(ink.yours_text)
                        .child("Mend the garden gate"),
                )
                .child(
                    div()
                        .text_color(ink.text)
                        .child("The hinge was bent, so I replaced it."),
                )
                .child(div().text_color(ink.muted).child("Read gate.rs"))
                .child(h_flex().gap_1().children(code.map(|(width, colour)| {
                    div()
                        .w(px(width))
                        .h(px(5.))
                        .rounded_full()
                        .bg(ink.ansi[colour])
                }))),
        )
}

fn rounding(corners: Corners, ink: &Ink) -> Div {
    let radius = |usual| corner_of(corners, usual);
    div().relative().bg(ink.background).child(
        v_flex()
            .absolute()
            .top(px(16.))
            .left(px(20.))
            .w(px(150.))
            .h(px(100.))
            .p_3()
            .gap_2()
            .rounded(radius(10.))
            .border_1()
            .border_color(ink.outline_strong)
            .bg(ink.raised)
            .child(
                h_flex()
                    .gap_1p5()
                    .child(div().w(px(38.)).h(px(18.)).rounded(radius(6.)).bg(ink.mark))
                    .child(
                        div()
                            .w(px(30.))
                            .h(px(18.))
                            .rounded(radius(6.))
                            .bg(ink.outline_strong),
                    ),
            )
            .child(
                div()
                    .w(px(90.))
                    .h(px(18.))
                    .rounded(radius(6.))
                    .bg(ink.overlay),
            ),
    )
}

#[derive(IntoElement)]
struct Puck(Motion);

impl RenderOnce for Puck {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ink = ink(cx);
        let over = window.use_keyed_state("over", cx, |_, _| false);
        let gone = if *over.read(cx) { 1. } else { 0. };
        let room = f32::from(SMALL_PICTURE.width) - PUCK - 30.;
        let left = px(12.) + glide_as(self.0, "puck-x", gone * room, window, cx);
        div()
            .id("track")
            .relative()
            .size_full()
            .bg(ink.background)
            .on_hover(move |inside, _, cx| {
                over.update(cx, |over, cx| {
                    *over = *inside;
                    cx.notify();
                });
            })
            .child(
                div()
                    .absolute()
                    .top((SMALL_PICTURE.height - px(PUCK + 6.)) / 2.)
                    .left(left)
                    .size(px(PUCK))
                    .rounded(corner(6.))
                    .bg(ink.mark),
            )
    }
}

fn swatch(name: &'static str, on: bool, cx: &App) -> Stateful<Div> {
    let ink = ink(cx);
    div()
        .id(name)
        .role(Role::RadioButton)
        .aria_label(name)
        .aria_selected(on)
        .tab_index(0)
        .size(px(28.))
        .p(px(3.))
        .rounded(corner(8.))
        .border_1()
        .border_color(if on { ink.text } else { transparent_black() })
        .focus_visible(|style| style.border_color(ink.muted))
        .cursor_pointer()
        .tooltip(tip(name))
}

fn filled(colour: Hsla) -> Div {
    div().size_full().rounded(corner(5.)).bg(colour)
}

pub struct LookSettings {
    hub: Entity<Hub>,
    fonts: Vec<SharedString>,
    pickers: [Entity<ColorPickerState>; 4],
    _picked: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl LookSettings {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let pickers = Part::ALL.map(|_| cx.new(|cx| ColorPickerState::new(window, cx)));
        let mut subscriptions = Part::ALL
            .into_iter()
            .zip(&pickers)
            .map(|(part, picker)| {
                cx.subscribe(picker, move |this, _, event, cx| {
                    let ColorPickerEvent::Change(Some(colour)) = event else {
                        return;
                    };
                    let colour = Colour(u32::from(Rgba::from(*colour)) >> 8);
                    this._picked = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(SETTLED).await;
                        this.update(cx, |this, cx| this.paint(part, Some(colour), cx))
                            .ok();
                    }));
                })
            })
            .collect::<Vec<_>>();
        subscriptions.push(cx.observe(&hub, |_, _, cx| cx.notify()));
        Self {
            hub,
            fonts: code_fonts(cx),
            pickers,
            _picked: None,
            _subscriptions: subscriptions,
        }
    }

    fn paint(&self, part: Part, colour: Option<Colour>, cx: &mut App) {
        let is_dark = cx.theme().is_dark();
        self.hub.change_settings(
            |now| {
                let side = if is_dark {
                    &mut now.own_theme.dark
                } else {
                    &mut now.own_theme.light
                };
                match (part, colour) {
                    (Part::Band, colour) => now.your_messages = colour,
                    (Part::Words, colour) => now.your_words = colour,
                    (Part::Background, Some(colour)) => side.background = colour,
                    (Part::Accent, Some(colour)) => side.accent = colour,
                    (Part::Background | Part::Accent, None) => {}
                }
            },
            cx,
        );
    }

    fn fill_pickers(&self, settings: &Settings, window: &mut Window, cx: &mut Context<Self>) {
        let side = if cx.theme().is_dark() {
            settings.own_theme.dark
        } else {
            settings.own_theme.light
        };
        for (part, picker) in Part::ALL.into_iter().zip(&self.pickers) {
            let now = part.now(settings, &side);
            picker.update(cx, |picker, cx| {
                let shown = picker
                    .value()
                    .map(|colour| Colour(u32::from(Rgba::from(colour)) >> 8));
                if picker.is_open() || shown == now {
                    return;
                }
                match now {
                    Some(colour) => picker.set_value(rgb(colour.0), window, cx),
                    None => picker.clear_value(window, cx),
                }
            });
        }
    }

    fn picker(&self, part: Part, name: &'static str) -> ColorPicker {
        ColorPicker::new(&self.pickers[part as usize])
            .small()
            .accessibility_label(name)
    }

    fn themes(&self, settings: &Settings, cx: &mut Context<Self>) -> Div {
        let (chosen, appearance) = (settings.theme, settings.appearance);
        let themes = theme::themes(cx);
        let [dark, light] = {
            let theme = &themes[chosen as usize];
            [&theme.dark.ink, &theme.light.ink]
        };
        let half = |ink| {
            div()
                .w_1_2()
                .h_full()
                .overflow_hidden()
                .child(small_window(ink, &["Code"], None).w(px(130.)).h_full())
        };
        settings_section("Themes", cx)
            .child(setting("Appearance").items_start().child(pictured(
                [
                    (
                        system::LIKE_IT,
                        Appearance::System,
                        h_flex().child(half(dark)).child(half(light)),
                    ),
                    (
                        "Dark",
                        Appearance::Dark,
                        small_window(dark, &["Code"], None),
                    ),
                    (
                        "Light",
                        Appearance::Light,
                        small_window(light, &["Code"], None),
                    ),
                ],
                PICTURE,
                appearance,
                cx,
                self.hub.set(|now| &mut now.appearance),
            )))
            .child(
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap_2()
                    .ml(px(-6.))
                    .children(ThemeName::ALL.into_iter().zip(themes).map(|(name, theme)| {
                        let side = theme::side(theme, cx);
                        choice(
                            &theme.name,
                            name == chosen,
                            size(px(212.), px(116.)),
                            sample(&side.ink),
                            cx,
                        )
                        .child(
                            v_flex()
                                .w(px(212.))
                                .px_1()
                                .child(div().font_medium().child(theme.name.as_str()))
                                .child(quiet(12., side.about.as_str(), cx)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.hub.change_settings(|now| now.theme = name, cx);
                        }))
                    })),
            )
            .when(chosen == ThemeName::Own, |this| {
                let part = |name, part| {
                    h_flex()
                        .gap_2()
                        .child(self.picker(part, name))
                        .child(quiet(12.5, name, cx))
                };
                this.child(
                    setting("Your own theme")
                        .gap_6()
                        .child(part("Background", Part::Background))
                        .child(part("Accent colour", Part::Accent)),
                )
            })
            .child(self.accents(settings, cx))
            .child(self.your_messages(settings, cx))
            .child(self.your_words(settings, cx))
    }

    fn your_messages(&self, settings: &Settings, cx: &mut Context<Self>) -> Setting {
        let now = settings.your_messages;
        let known = BANDS
            .into_iter()
            .find_map(|(name, band)| (now == Some(Colour(band))).then_some(name));
        let is_new = now.is_some() && known.is_none();
        let [_, usual] = theme::accent_and_yours(settings.theme, settings.accent, cx);
        let bands = std::iter::once((OF_THE_THEME, None))
            .chain(BANDS.map(|(name, band)| (name, Some(Colour(band)))));
        let shown = known.unwrap_or(if is_new {
            "Your own colour"
        } else {
            OF_THE_THEME
        });
        setting("Your messages")
            .child(
                h_flex()
                    .gap_1()
                    .ml(px(-4.))
                    .children(
                        bands
                            .map(|(name, band)| {
                                let colour = band.map_or(usual, |band| rgb(band.0).into());
                                swatch(name, band == now, cx)
                                    .child(filled(colour))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.paint(Part::Band, band, cx);
                                    }))
                            })
                            .collect::<Vec<_>>(),
                    )
                    .child(
                        self.picker(Part::Band, "Any other colour")
                            .featured_colors(BANDS.map(|(_, band)| rgb(band).into()).to_vec())
                            .when(!is_new, |this| this.icon(IconName::Plus)),
                    ),
            )
            .child(quiet(12.5, shown, cx))
    }

    fn your_words(&self, settings: &Settings, cx: &mut Context<Self>) -> Setting {
        let ink = ink(cx);
        let now = settings.your_words;
        setting("Text of your messages")
            .child(
                h_flex()
                    .gap_1()
                    .ml(px(-4.))
                    .child(
                        swatch(FITTING, now.is_none(), cx)
                            .child(
                                filled(ink.yours)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(12.))
                                    .text_color(ink.yours_text)
                                    .child("A"),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.paint(Part::Words, None, cx);
                            })),
                    )
                    .child(
                        self.picker(Part::Words, "A colour for the text")
                            .when(now.is_none(), |this| this.icon(IconName::Plus)),
                    ),
            )
            .child(quiet(
                12.5,
                if now.is_none() {
                    FITTING
                } else {
                    "Your own colour"
                },
                cx,
            ))
    }

    fn accents(&self, settings: &Settings, cx: &mut Context<Self>) -> Setting {
        let chosen = Accent::CHOICES
            .into_iter()
            .find_map(|(name, accent)| (accent == settings.accent).then_some(name));
        setting("Accent")
            .child(
                h_flex()
                    .gap_1()
                    .ml(px(-4.))
                    .children(Accent::CHOICES.map(|(name, accent)| {
                        let on = accent == settings.accent;
                        let [colour, yours] = theme::accent_and_yours(settings.theme, accent, cx);
                        swatch(name, on, cx)
                            .child(
                                h_flex()
                                    .size_full()
                                    .rounded(corner(5.))
                                    .overflow_hidden()
                                    .child(div().h_full().w(relative(0.6)).bg(colour))
                                    .child(div().h_full().flex_1().bg(yours)),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.hub.change_settings(|now| now.accent = accent, cx);
                            }))
                    })),
            )
            .children(chosen.map(|name| quiet(12.5, name, cx)))
    }

    fn window(&self, settings: &Settings, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        settings_section("Window", cx)
            .child(
                setting("Corners").items_start().child(pictured(
                    [
                        ("Sharp", Corners::Sharp),
                        ("Usual", Corners::Usual),
                        ("Round", Corners::Round),
                    ]
                    .map(|(name, corners)| (name, corners, rounding(corners, ink))),
                    PICTURE,
                    settings.corners,
                    cx,
                    self.hub.set(|now| &mut now.corners),
                )),
            )
            .child(setting("Side bar icons").child(self.hub.choice(
                &[("Lucide", Icons::Lucide), ("Material", Icons::Material)],
                |now| &mut now.icons,
                cx,
            )))
            .child(setting("Spacing").child(self.hub.choice(
                &[("Usual", false), ("Compact", true)],
                |now| &mut now.compact,
                cx,
            )))
            .child(
                self.hub
                    .sizes("Zoom", format!("{}%", settings.zoom), Settings::zoom_by, cx),
            )
            .child(
                setting("Company").child(self.hub.choice(
                    &Companions::CHOICES,
                    |now| &mut now.companions,
                    cx,
                )),
            )
    }

    fn movement(&self, settings: &Settings, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        settings_section("Motion", cx)
            .child(
                setting("Animations").items_start().child(pictured(
                    [
                        ("Off", Motion::Off),
                        ("Calm", Motion::Calm),
                        ("Usual", Motion::Usual),
                        ("Lively", Motion::Lively),
                    ]
                    .map(|(name, motion)| (name, motion, div().child(Puck(motion)))),
                    SMALL_PICTURE,
                    settings.motion,
                    cx,
                    self.hub.set(|now| &mut now.motion),
                )),
            )
            .child(
                setting("While an agent works")
                    .items_start()
                    .child(pictured(
                        WorkingMark::CHOICES.map(|(name, mark)| {
                            let picture = h_flex()
                                .justify_center()
                                .bg(ink.background)
                                .child(working_as(mark, 22., ink.text));
                            (name, mark, picture)
                        }),
                        SMALL_PICTURE,
                        settings.working_mark,
                        cx,
                        self.hub.set(|now| &mut now.working_mark),
                    )),
            )
    }

    fn code(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let now = cx.theme().mono_font_family.clone();
        let is_new = !self.fonts.contains(&now);
        let fonts = self.fonts.iter().cloned().enumerate();
        settings_section("Code", cx).child(
            setting("Code font").items_start().child(
                h_flex().flex_1().flex_wrap().gap_2().children(
                    fonts
                        .map(|(at, font)| (font, at == 0))
                        .chain(is_new.then(|| (now.clone(), false)))
                        .map(|(font, is_usual)| {
                            let on = font == now;
                            let picked = (!is_usual).then(|| font.to_string());
                            v_flex()
                                .id(font.clone())
                                .role(Role::RadioButton)
                                .aria_label(font.clone())
                                .aria_selected(on)
                                .tab_index(0)
                                .w(px(164.))
                                .px_3()
                                .py_2()
                                .gap_0p5()
                                .rounded(corner(8.))
                                .border_1()
                                .border_color(if on { ink.text } else { ink.outline_strong })
                                .focus_visible(|style| style.border_color(ink.muted))
                                .hover(|style| style.bg(ink.raised))
                                .cursor_pointer()
                                .child(
                                    div()
                                        .font_family(font.clone())
                                        .text_size(px(13.))
                                        .child("if (l1 != 0O) {}"),
                                )
                                .child(
                                    quiet(11.5, font, cx)
                                        .when(on, |this| this.text_color(ink.text)),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let picked = picked.clone();
                                    this.hub.change_settings(|now| now.code_font = picked, cx);
                                }))
                        }),
                ),
            ),
        )
    }
}

impl Render for LookSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.hub.read(cx).settings.clone();
        self.fill_pickers(&settings, window, cx);
        v_flex()
            .gap_8()
            .child(self.themes(&settings, cx))
            .child(sections(
                [
                    self.window(&settings, cx),
                    self.movement(&settings, cx),
                    self.code(cx),
                ]
                .map(IntoElement::into_any_element),
            ))
    }
}
