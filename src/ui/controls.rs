use super::icon;
use super::motion::fade;
use super::preferences::wanted;
use crate::theme::{Ink, ink};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants, Toggle, ToggleVariants};
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

pub fn toggle(
    id: impl Into<ElementId>,
    on: bool,
    cx: &App,
    set: impl Fn(bool, &mut App) + 'static,
) -> Toggle {
    let ink = ink(cx);
    Toggle::new(id)
        .outline()
        .checked(on)
        .h(px(28.))
        .px_2p5()
        .gap_1p5()
        .rounded(px(7.))
        .text_size(px(12.5))
        .text_color(if on { ink.text } else { ink.muted })
        .bg(if on { ink.overlay } else { ink.background })
        .border_color(ink.outline_strong)
        .icon(icon(if on { IconName::Check } else { IconName::Plus }, 12.))
        .on_click(move |on, _, cx| set(*on, cx))
}

pub fn tick(
    name: &'static str,
    on: bool,
    cx: &App,
    set: impl Fn(bool, &mut App) + 'static,
) -> Toggle {
    toggle(name, on, cx, set)
        .label(name)
        .when(!wanted::setting(name, cx), |this| this.hidden())
}

pub fn ticks(ticks: impl IntoIterator<Item = Toggle>) -> Div {
    h_flex().flex_1().flex_wrap().gap_2().children(ticks)
}

pub fn pictured<T: Copy + PartialEq + 'static>(
    options: [(&'static str, T, Div); 3],
    now: T,
    cx: &App,
    pick: impl Fn(T, &mut App) + Clone + 'static,
) -> Div {
    let ink = ink(cx);
    h_flex()
        .flex_1()
        .flex_wrap()
        .gap_2()
        .ml(px(-6.))
        .children(options.map(|(name, option, picture)| {
            let (on, pick) = (option == now, pick.clone());
            v_flex()
                .id(name)
                .role(Role::RadioButton)
                .aria_label(name)
                .aria_selected(on)
                .tab_index(0)
                .p(px(5.))
                .gap_2()
                .items_center()
                .rounded(px(10.))
                .border_1()
                .border_color(transparent_black())
                .focus_visible(|style| style.border_color(ink.muted))
                .cursor_pointer()
                .text_size(px(12.5))
                .text_color(if on { ink.text } else { ink.muted })
                .hover(|style| style.text_color(ink.text))
                .child(
                    div()
                        .w(px(136.))
                        .h(px(84.))
                        .p(px(2.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(if on { ink.text } else { ink.outline_strong })
                        .child(picture.size_full().rounded(px(5.)).overflow_hidden()),
                )
                .child(name)
                .on_click(move |_, _, cx| pick(option, cx))
        }))
}

pub fn small_window(ink: &Ink, strip: &[&'static str], place: Option<&'static str>) -> Div {
    let line = |width: f32, color: Hsla| div().w(px(width)).h(px(4.)).rounded_full().bg(color);
    v_flex()
        .bg(ink.background)
        .text_size(px(8.5))
        .text_color(ink.muted)
        .child(
            h_flex()
                .h(px(16.))
                .px_1()
                .gap(px(2.))
                .bg(ink.surface)
                .children(strip.iter().enumerate().map(|(at, &name)| {
                    div()
                        .px_1()
                        .rounded(px(3.))
                        .when(at == 0, |this| {
                            this.bg(ink.outline_strong).text_color(ink.text)
                        })
                        .child(name)
                })),
        )
        .child(
            v_flex()
                .flex_1()
                .p_2()
                .gap(px(6.))
                .child(line(46., ink.text))
                .child(line(74., ink.outline_strong))
                .child(line(60., ink.outline_strong)),
        )
        .children(place.map(|place| {
            div()
                .px_1p5()
                .bg(ink.surface)
                .text_color(ink.text)
                .child(place)
        }))
}

#[derive(IntoElement)]
pub struct Fold {
    title: &'static str,
    holds: &'static str,
    inside: Div,
}

pub fn fold(title: &'static str, holds: &'static str, inside: Div) -> Fold {
    Fold {
        title,
        holds,
        inside,
    }
}

impl RenderOnce for Fold {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let searching = wanted::searching(cx);
        let open = window.use_keyed_state(self.title, cx, |_, _| false);
        let shown = searching || *open.read(cx);
        v_flex()
            .gap_3()
            .when(!searching, |this| {
                this.child(
                    h_flex()
                        .gap_2()
                        .ml(px(-8.))
                        .child(
                            Button::new(self.title)
                                .ghost()
                                .small()
                                .icon(icon(
                                    if shown {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronRight
                                    },
                                    13.,
                                ))
                                .label(self.title)
                                .aria_expanded(shown)
                                .on_click(move |_, _, cx| {
                                    open.update(cx, |open, cx| {
                                        *open = !*open;
                                        cx.notify();
                                    });
                                }),
                        )
                        .when(!shown, |this| {
                            this.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(ink(cx).muted)
                                    .child(self.holds),
                            )
                        }),
                )
            })
            .when(shown, |this| this.child(fade("inside", self.inside)))
    }
}
