use super::Preferences;
use crate::settings::{Appearance, ThemeName};
use crate::system;
use crate::theme::{self, Ink, ink};
use crate::ui::controls::{choice, pictured, small_window};
use crate::ui::{setting, settings_section};
use gpui_kit::component::{StyledExt, h_flex, v_flex};
use gpui_kit::*;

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
                        .rounded(px(5.))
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

impl Preferences {
    pub(super) fn themes(&self, cx: &mut Context<Self>) -> Div {
        let settings = &self.hub.read(cx).settings;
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
        let hub = self.hub.clone();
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
                appearance,
                cx,
                move |appearance, cx| {
                    hub.update(cx, |hub, cx| {
                        hub.change_settings(|now| now.appearance = appearance, cx);
                    });
                },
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
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(ink(cx).muted)
                                        .child(side.about.as_str()),
                                ),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.hub.update(cx, |hub, cx| {
                                hub.change_settings(|now| now.theme = name, cx);
                            });
                        }))
                    })),
            )
    }
}
