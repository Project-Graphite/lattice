use super::SettingsExt;
use crate::settings::{
    Accent, Appearance, Colour, Companions, Corners, FileIcons, Icons, Motion, OwnSide, Settings,
    ThemeName, WorkingMark,
};
use crate::system;
use crate::tall::WindowLayout;
use crate::theme::{self, Ink, corner, corner_of, ink};
use crate::ui::companions::posing;
use crate::ui::controls::{PICTURE, choice, page, pictured, sections, small_window};
use crate::ui::kinds::{file_icon, folder_icon};
use crate::ui::motion::{glide_as, working_as};
use crate::ui::parts::{HubExt, quiet, tip};
use crate::ui::{Hub, Setting, setting, settings_row, settings_section};
use gpui_kit::assets::IconName;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::Path;
use std::time::Duration;

const SMALL_PICTURE: Size<Pixels> = size(px(94.), px(56.));
const PUCK: f32 = 20.;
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
const OF_THE_THEME: &str = "Theme default";
const FITTING: &str = "Automatic";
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

fn sample(ink: &Ink) -> Div {
    let code = [(22., 5), (38., 4), (30., 2), (16., 3)];
    h_flex()
        .items_start()
        .bg(ink.background)
        .text_size(px(10.))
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
                        .whitespace_nowrap()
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

fn file_marks(icons: FileIcons, ink: &Ink) -> Div {
    let files = ["gate.rs", "package.json", "README.md"].map(|name| file_icon(Path::new(name)));
    h_flex()
        .justify_center()
        .gap_1p5()
        .bg(ink.background)
        .child(
            folder_icon(Path::new("src"), false)
                .mark(14., Some(ink.muted))
                .of(icons),
        )
        .children(files.map(|file| file.mark(14., Some(ink.muted)).of(icons)))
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
    pub columns: usize,
    hub: Entity<Hub>,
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
            columns: 1,
            hub,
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

    fn themes(&self, chosen: ThemeName, cx: &mut Context<Self>) -> Div {
        let fills = self.columns > 1;
        let wide = if fills { relative(1.) } else { px(204.).into() };
        settings_section("Themes", cx).child(
            settings_row(cx).child(
                div()
                    .flex_1()
                    .map(|this| match fills {
                        true => this.grid().grid_cols(5),
                        false => this.flex().flex_wrap().items_start(),
                    })
                    .gap_2()
                    .mx(px(-6.))
                    .children(ThemeName::ALL.into_iter().zip(theme::themes(cx)).map(
                        |(name, theme)| {
                            let side = theme::side(theme, cx);
                            choice(
                                &theme.name,
                                name == chosen,
                                size(wide.into(), px(116.).into()),
                                sample(&side.ink),
                                cx,
                            )
                            .child(
                                v_flex()
                                    .w(wide)
                                    .px_1()
                                    .child(div().font_medium().child(theme.name.as_str()))
                                    .child(quiet(12., side.about.as_str(), cx)),
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.hub.change_settings(|now| now.theme = name, cx);
                                },
                            ))
                        },
                    )),
            ),
        )
    }

    fn colours(&self, settings: &Settings, cx: &mut Context<Self>) -> Div {
        let chosen = settings.theme;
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
        settings_section("Colours", cx)
            .child(setting("Appearance").below().child(pictured(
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
                settings.appearance,
                cx,
                self.hub.set(|now| &mut now.appearance),
            )))
            .when(chosen == ThemeName::Own, |this| {
                let part = |name, part| {
                    h_flex()
                        .gap_2()
                        .child(quiet(12.5, name, cx))
                        .child(self.picker(part, name))
                };
                this.child(
                    setting("Custom theme")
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
            "Custom colour"
        } else {
            OF_THE_THEME
        });
        setting("Your messages").about(shown).child(
            h_flex()
                .flex_wrap()
                .gap_1()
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
    }

    fn your_words(&self, settings: &Settings, cx: &mut Context<Self>) -> Setting {
        let ink = ink(cx);
        let now = settings.your_words;
        setting("Message text")
            .about(if now.is_none() {
                FITTING
            } else {
                "Custom colour"
            })
            .child(
                h_flex()
                    .gap_1()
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
    }

    fn accents(&self, settings: &Settings, cx: &mut Context<Self>) -> Setting {
        let chosen = Accent::CHOICES
            .into_iter()
            .find_map(|(name, accent)| (accent == settings.accent).then_some(name));
        setting("Accent")
            .map(|this| match chosen {
                Some(name) => this.about(name),
                None => this,
            })
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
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
    }

    fn window(&self, settings: &Settings, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        settings_section("Window", cx)
            .child(
                setting("Corners").below().child(pictured(
                    [
                        ("Sharp", Corners::Sharp),
                        ("Default", Corners::Usual),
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
            .child(
                setting("File icons").below().child(pictured(
                    [
                        ("Default", FileIcons::Usual),
                        ("Material", FileIcons::Material),
                    ]
                    .map(|(name, icons)| (name, icons, file_marks(icons, ink))),
                    SMALL_PICTURE,
                    settings.file_icons,
                    cx,
                    self.hub.set(|now| &mut now.file_icons),
                )),
            )
            .child(setting("Spacing").child(self.hub.choice(
                &[("Default", false), ("Compact", true)],
                |now| &mut now.compact,
                cx,
            )))
            .child(
                setting("Window layout").child(self.hub.choice(
                    &WindowLayout::CHOICES,
                    |now| &mut now.layout,
                    cx,
                )),
            )
            .child(
                self.hub
                    .sizes("Zoom", format!("{}%", settings.zoom), Settings::zoom_by, cx),
            )
            .child(setting("Companions").below().child(pictured(
                Companions::CHOICES.map(|(name, company)| (name, company, posing(company, cx))),
                SMALL_PICTURE,
                settings.companions,
                cx,
                self.hub.set(|now| &mut now.companions),
            )))
    }

    fn movement(&self, settings: &Settings, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        settings_section("Motion", cx)
            .child(
                setting("Animations").below().child(pictured(
                    [
                        ("Off", Motion::Off),
                        ("Calm", Motion::Calm),
                        ("Default", Motion::Usual),
                        ("Lively", Motion::Lively),
                    ]
                    .map(|(name, motion)| (name, motion, div().child(Puck(motion)))),
                    SMALL_PICTURE,
                    settings.motion,
                    cx,
                    self.hub.set(|now| &mut now.motion),
                )),
            )
            .child(setting("Activity indicator").below().child(pictured(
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
            )))
    }
}

impl Render for LookSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.hub.read(cx).settings.clone();
        self.fill_pickers(&settings, window, cx);
        let themes = self.themes(settings.theme, cx).into_any_element();
        let parts = [
            ([0, 0], self.colours(&settings, cx)),
            ([1, 1], self.window(&settings, cx)),
            ([0, 2], self.movement(&settings, cx)),
        ];
        page([themes, sections(self.columns, parts).into_any_element()])
    }
}
