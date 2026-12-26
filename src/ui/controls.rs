use super::icon;
use super::motion::{fade, turned};
use super::preferences::wanted;
use crate::theme::{Ink, corner, ink};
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
        .rounded(corner(7.))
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

#[derive(IntoElement)]
pub struct Columns {
    id: &'static str,
    least: f32,
    gap: Size<Pixels>,
    parts: Vec<AnyElement>,
}

pub fn columns<E: IntoElement>(
    id: &'static str,
    least: f32,
    gap: Size<Pixels>,
    parts: impl IntoIterator<Item = E>,
) -> Columns {
    Columns {
        id,
        least,
        gap,
        parts: parts
            .into_iter()
            .map(IntoElement::into_any_element)
            .collect(),
    }
}

pub fn sections(sections: impl IntoIterator<Item = AnyElement>) -> Columns {
    columns("sections", 520., size(px(48.), px(32.)), sections)
}

impl RenderOnce for Columns {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let measured = window.use_keyed_state(self.id, cx, |window, _| {
            f32::from(window.viewport_size().width) - 340.
        });
        let width = *measured.read(cx);
        let gap = f32::from(self.gap.width);
        let fit = ((width + gap) / (self.least + gap)) as usize;
        let count = fit.min(self.parts.len()).max(1);
        let mut columns = (0..count).map(|_| Vec::new()).collect::<Vec<_>>();
        for (at, part) in self.parts.into_iter().enumerate() {
            columns[at % count].push(part);
        }
        div()
            .relative()
            .w_full()
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let now = f32::from(bounds.size.width);
                        if now != width {
                            window.defer(cx, move |_, cx| {
                                measured.update(cx, |width, cx| {
                                    *width = now;
                                    cx.notify();
                                });
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(
                h_flex()
                    .items_start()
                    .gap(self.gap.width)
                    .children(columns.into_iter().map(|parts| {
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(self.gap.height)
                            .children(parts)
                    })),
            )
    }
}

pub const PICTURE: Size<Pixels> = size(px(136.), px(84.));

pub fn choice(
    name: &'static str,
    on: bool,
    size: Size<Pixels>,
    picture: Div,
    cx: &App,
) -> Stateful<Div> {
    let ink = ink(cx);
    v_flex()
        .id(name)
        .role(Role::RadioButton)
        .aria_label(name)
        .aria_selected(on)
        .tab_index(0)
        .p(px(5.))
        .gap_2()
        .rounded(corner(10.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|style| style.border_color(ink.muted))
        .cursor_pointer()
        .text_size(px(12.5))
        .text_color(if on { ink.text } else { ink.muted })
        .hover(|style| style.text_color(ink.text))
        .child(
            div()
                .w(size.width)
                .h(size.height)
                .p(px(2.))
                .rounded(corner(8.))
                .border_1()
                .border_color(if on { ink.text } else { ink.outline_strong })
                .child(picture.size_full().rounded(corner(5.)).overflow_hidden()),
        )
}

pub fn pictured<T: Copy + PartialEq + 'static, const N: usize>(
    options: [(&'static str, T, Div); N],
    picture: Size<Pixels>,
    now: T,
    cx: &App,
    pick: impl Fn(T, &mut App) + Clone + 'static,
) -> Div {
    h_flex()
        .flex_1()
        .flex_wrap()
        .gap_2()
        .ml(px(-6.))
        .children(options.map(|(name, option, inside)| {
            let pick = pick.clone();
            choice(name, option == now, picture, inside, cx)
                .items_center()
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
                                .icon(turned(
                                    format!("{} turned", self.title),
                                    shown,
                                    13.,
                                    window,
                                    cx,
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
