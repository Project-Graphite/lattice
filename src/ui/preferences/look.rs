use super::{SettingsExt, wanted};
use crate::settings::{
    Accent, Appearance, Colour, Companions, Corners, FileIcons, Icons, Motion, OwnSide, Settings,
    ThemeName, WorkingMark,
};
use crate::shades::number_of;
use crate::system;
use crate::tall::WindowLayout;
use crate::theme::{self, Group, Ink, corner, corner_of, ink, mono};
use crate::ui::companions::posing;
use crate::ui::controls::{PICTURE, choice, page, pictured, sections, small_window};
use crate::ui::kinds::{file_icon, folder_icon};
use crate::ui::motion::{glide_as, working_as};
use crate::ui::parts::{HubExt, follow_size, quiet, tip};
use crate::ui::{Hub, Setting, heading, setting, settings_section};
use gpui_kit::assets::IconName;
use gpui_kit::base::text::TextView;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::InputEvent;
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use regex::Regex;
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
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
const CUSTOM: &str = "Custom colour";
const WORDS: [u32; 12] = [
    0xFF_FFFF, 0xD6_D6DC, 0xF7_E6C4, 0xFF_D866, 0xFF_B07A, 0xFF_9AA2, 0xF5_A8D0, 0xC9_B2FF,
    0x9C_C4FF, 0x7F_DDE0, 0x9A_E0A8, 0x16_161A,
];
const NARROWEST: f32 = 144.;
const BETWEEN: f32 = 8.;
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

    fn start(self, ink: &Ink) -> Hsla {
        let shown = match self {
            Self::Words => ink.yours_text,
            _ => ink.yours,
        };
        Hsla {
            s: shown.s.max(0.7),
            l: shown.l.clamp(0.3, 0.75),
            ..shown
        }
    }
}

fn chosen(colour: Hsla) -> Colour {
    Colour(number_of(colour))
}

fn custom(chosen: Colour, shown: Hsla) -> SharedString {
    match theme::moved(chosen, shown) {
        Some(how) => format!("{CUSTOM}, {how}").into(),
        None => CUSTOM.into(),
    }
}

fn sample(ink: &Ink, cx: &App) -> Div {
    let inset = |words: &'static str| {
        div()
            .px(px(3.))
            .rounded(corner(3.))
            .bg(ink.yours_inset)
            .child(words)
    };
    let row = |on: bool| {
        div()
            .mx(px(3.))
            .h(px(9.))
            .rounded(corner(3.))
            .when(on, |this| this.bg(ink.overlay))
            .child(
                div()
                    .mt(px(3.))
                    .ml(px(3.))
                    .w(px(if on { 14. } else { 11. }))
                    .h(px(3.))
                    .rounded_full()
                    .bg(if on { ink.text } else { ink.faint }),
            )
    };
    h_flex()
        .items_start()
        .bg(ink.background)
        .text_size(px(10.))
        .line_height(px(14.))
        .child(
            v_flex()
                .w(px(26.))
                .h_full()
                .flex_shrink_0()
                .pt(px(7.))
                .gap(px(2.))
                .bg(ink.surface)
                .border_r_1()
                .border_color(ink.outline)
                .children([false, true, false, false].map(row)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .p(px(7.))
                .gap(px(5.))
                .whitespace_nowrap()
                .child(
                    h_flex()
                        .px(px(6.))
                        .py(px(3.))
                        .gap(px(3.))
                        .rounded(corner(5.))
                        .overflow_hidden()
                        .border_1()
                        .border_color(ink.yours_edge)
                        .bg(ink.yours)
                        .text_color(ink.yours_text)
                        .child("Mend the")
                        .child(inset("gate")),
                )
                .child(div().text_color(ink.text).child("The hinge was bent."))
                .child(
                    h_flex()
                        .font_family(mono(cx))
                        .text_size(px(9.))
                        .text_color(ink.code_text)
                        .child(div().text_color(ink.keyword).child("let\u{a0}"))
                        .child("n\u{a0}=\u{a0}")
                        .child(div().text_color(ink.function).child("mend"))
                        .child("(")
                        .child(div().text_color(ink.constant).child("24"))
                        .child(")"),
                )
                .child(
                    h_flex()
                        .gap(px(5.))
                        .child(
                            div()
                                .px(px(6.))
                                .rounded(corner(4.))
                                .bg(ink.accent)
                                .text_color(ink.on_accent)
                                .child("Send"),
                        )
                        .child(div().text_color(ink.muted).child("2 steps")),
                ),
        )
}

fn said(cx: &App) -> Div {
    let ink = ink(cx);
    div()
        .debug_selector(|| "message-sample".to_owned())
        .mt_1()
        .px_4()
        .py_3()
        .rounded(corner(10.))
        .border_1()
        .border_color(ink.yours_edge)
        .bg(ink.yours)
        .text_size(px(14.))
        .child(
            TextView::markdown(
                "message-sample",
                "Mend the **garden gate** in `gate.rs`, as in the [plan](https://example.com).\n\n> The hinge was bent.",
            )
            .style(ink.on_yours(&StyleRefinement::default()))
            .on_link_click(|_, _, _, _| {}),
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
    across: Rc<Cell<usize>>,
    pickers: [Entity<ColorPickerState>; 4],
    picked: [Option<Task<()>>; 4],
    _subscriptions: Vec<Subscription>,
}

impl LookSettings {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let pickers = Part::ALL.map(|_| cx.new(|cx| ColorPickerState::new(window, cx)));
        let mut subscriptions = Vec::new();
        for (part, picker) in Part::ALL.into_iter().zip(&pickers) {
            subscriptions.push(cx.subscribe(picker, move |this, picker, event, cx| {
                let ColorPickerEvent::Change(Some(colour)) = event else {
                    return;
                };
                if picker.read(cx).is_open() {
                    this.pick(part, chosen(*colour), cx);
                } else {
                    this.picked[part as usize] = None;
                    this.paint(part, Some(chosen(*colour)), cx);
                }
            }));
            let typed = picker.read(cx).hex_input().clone();
            typed.update(cx, |typed, cx| {
                let digits = Regex::new("^#?[0-9a-fA-F]{0,8}$").expect("the pattern is valid");
                typed.set_pattern(digits, window, cx);
            });
            subscriptions.push(cx.subscribe(&typed, move |this, typed, event, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let digits = typed.read(cx).value();
                if let Some(colour) = Colour::read(&format!("#{}", digits.trim_start_matches('#')))
                {
                    this.pick(part, colour, cx);
                }
            }));
        }
        subscriptions.push(cx.observe(&hub, |_, _, cx| cx.notify()));
        Self {
            columns: 1,
            hub,
            across: Rc::new(Cell::new(2)),
            pickers,
            picked: Default::default(),
            _subscriptions: subscriptions,
        }
    }

    fn pick(&mut self, part: Part, colour: Colour, cx: &mut Context<Self>) {
        self.picked[part as usize] = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLED).await;
            this.update(cx, |this, cx| {
                this.picked[part as usize] = None;
                this.paint(part, Some(colour), cx);
            })
            .ok();
        }));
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
                    (Part::Accent, Some(colour)) => {
                        side.accent = colour;
                        now.accent = Accent::OfTheTheme;
                    }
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
        let ink = ink(cx);
        for (part, picker) in Part::ALL.into_iter().zip(&self.pickers) {
            if self.picked[part as usize].is_some() {
                continue;
            }
            let now = part.now(settings, &side);
            picker.update(cx, |picker, cx| {
                if picker.is_open() {
                    if picker.value().is_none() {
                        picker.set_value(part.start(ink), window, cx);
                    }
                    return;
                }
                let is_shown = match (picker.value(), now) {
                    (Some(shown), Some(now)) => shown.a == 1. && chosen(shown) == now,
                    (shown, now) => shown.is_none() && now.is_none(),
                };
                match now {
                    _ if is_shown => {}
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
        let across = self.across.get();
        let known = ThemeName::ALL.into_iter().zip(theme::themes(cx));
        let groups = Group::ALL.map(|(title, group)| {
            let cards = known
                .clone()
                .filter(|(_, theme)| theme.group == group)
                .map(|(name, theme)| {
                    let side = theme::side(theme, cx);
                    choice(
                        &theme.name,
                        name == chosen,
                        size(relative(1.).into(), px(98.).into()),
                        sample(&side.ink, cx),
                        cx,
                    )
                    .tooltip(tip(side.about.as_str()))
                    .child(div().px_1().child(theme.name.as_str()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.hub.change_settings(|now| now.theme = name, cx);
                    }))
                })
                .map(|card| div().px(px(BETWEEN / 2.)).child(card))
                .collect::<Vec<_>>();
            let wide = cards.len().min(across);
            v_flex()
                .w(relative(wide as f32 / across as f32 * 0.999))
                .gap_1()
                .child(div().px(px(BETWEEN / 2. + 6.)).child(heading(title, cx)))
                .child(
                    div()
                        .grid()
                        .grid_cols(wide as u16)
                        .gap_y_2()
                        .children(cards),
                )
        });
        let groups = h_flex()
            .flex_wrap()
            .items_start()
            .gap_y_4()
            .mx(px(-BETWEEN / 2. - 6.))
            .children(groups);
        let fits = |size: Size<Pixels>| {
            let samples = (f32::from(size.width) + BETWEEN) / (NARROWEST + BETWEEN);
            (samples as usize).max(2)
        };
        let groups = follow_size(v_flex(), fits, &self.across, cx)
            .pt_3()
            .border_t_1()
            .border_color(ink(cx).outline)
            .child(groups);
        settings_section("Themes", cx).child(groups)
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
                let side = match cx.theme().is_dark() {
                    true => settings.own_theme.dark,
                    false => settings.own_theme.light,
                };
                let ink = ink(cx);
                let moved = [
                    ("Background", theme::moved(side.background, ink.background)),
                    (
                        "Accent",
                        theme::moved(side.accent, ink.accent)
                            .filter(|_| settings.accent == Accent::OfTheTheme),
                    ),
                ]
                .into_iter()
                .filter_map(|(what, how)| Some(format!("{what} {}", how?)))
                .collect::<Vec<_>>();
                this.child(
                    setting("Custom theme")
                        .when(!moved.is_empty(), |this| this.about(moved.join(". ")))
                        .child(part("Background", Part::Background))
                        .child(part("Accent colour", Part::Accent)),
                )
            })
            .child(self.accents(settings, cx))
            .child(self.your_messages(settings, cx))
            .child(self.your_words(settings, cx))
            .when(!wanted::searching(cx), |this| this.child(said(cx)))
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
        let shown = match (known, now) {
            (Some(name), _) => name.into(),
            (None, Some(now)) => custom(now, ink(cx).yours),
            (None, None) => OF_THE_THEME.into(),
        };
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
            .about(now.map_or(FITTING.into(), |now| custom(now, ink.yours_text)))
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
                            .featured_colors(theme::easy_on_yours(&WORDS, cx))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shades::{Band, words_on};
    use crate::ui::Paths;
    use gpui_kit::TestAppContext;
    use gpui_kit::component::Root;
    use std::fs;
    use std::prelude::v1::test;

    #[test]
    fn a_colour_for_your_messages_is_shown_as_it_is_offered() {
        for (name, band) in BANDS {
            assert_eq!(
                Band::new(band, words_on(band), false, band, &[]).band,
                band,
                "{name}"
            );
        }
    }

    #[gpui_kit::test]
    fn a_colour_counts_as_soon_as_it_is_typed_slid_or_picked(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let folder = std::env::temp_dir().join(format!("lattice-look-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init((ThemeName::Own, Appearance::Dark), cx);
        });
        let paths = Paths {
            home: folder.clone(),
            beacon: folder.join("beacon"),
            data: folder.clone(),
            settings: folder.join("settings.json"),
            state: folder.join("state.json"),
        };
        let mut made = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let settings = Settings {
                strata_url: "none".to_owned(),
                accent: Accent::Iris,
                appearance: Appearance::Dark,
                theme: ThemeName::Own,
                ..Settings::default()
            };
            let hub = cx.new(|cx| Hub::new(paths, settings, Default::default(), false, false, cx));
            let view = cx.new(|cx| LookSettings::new(hub, window, cx));
            made = Some(view.clone());
            Root::new(view, window, cx)
        });
        let view = made.unwrap();
        let picker = |part: Part, cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| view.pickers[part as usize].clone())
        };
        let now = |cx: &mut VisualTestContext| {
            view.read_with(cx, |view, cx| view.hub.read(cx).settings.clone())
        };

        let words = picker(Part::Words, cx);
        words.update(cx, |words, cx| words.set_open(true, cx));
        cx.run_until_parked();
        let typed = words.update_in(cx, |words, window, cx| {
            let start = words.value().expect("sliders begin at a colour");
            assert!(start.a == 1. && start.s > 0.5);
            let typed = words.hex_input().clone();
            typed.update(cx, |typed, cx| {
                typed.set_value("", window, cx);
                typed.focus(window, cx);
            });
            typed
        });
        assert_eq!(now(cx).your_words, None);
        cx.simulate_input("ffd000");
        assert_eq!(typed.read_with(cx, |typed, _| typed.value()), "ffd000");
        picker(Part::Band, cx).update_in(cx, |band, window, cx| {
            band.set_open(true, cx);
            band.update_color(rgb(0x2F_5FA8).into(), window, cx);
        });
        cx.executor().advance_clock(SETTLED * 2);
        cx.run_until_parked();
        assert_eq!(now(cx).your_words, Some(Colour(0xFF_D000)));
        assert_eq!(now(cx).your_messages, Some(Colour(0x2F_5FA8)));
        let saved = fs::read_to_string(folder.join("settings.json")).unwrap();
        assert!(saved.contains("#FFD000") && saved.contains("#2F5FA8"));

        for part in Part::ALL {
            picker(part, cx).update(cx, |picker, cx| picker.set_open(false, cx));
        }
        picker(Part::Accent, cx).update_in(cx, |accent, window, cx| {
            accent.select_color(rgb(0xE0_7A5F).into(), window, cx);
        });
        cx.run_until_parked();
        let settings = now(cx);
        assert_eq!(settings.accent, Accent::OfTheTheme);
        assert_eq!(settings.own_theme.dark.accent, Colour(0xE0_7A5F));
        assert_eq!(settings.your_words, Some(Colour(0xFF_D000)));

        drop(view);
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
        fs::remove_dir_all(folder).ok();
    }
}
