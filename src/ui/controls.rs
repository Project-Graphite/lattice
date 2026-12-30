use super::icon;
use super::motion::glide;
use super::parts::{Pressed, follow_size, headline, tip};
use super::preferences::wanted;
use crate::theme::{Ink, corner, ink};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Toggle, ToggleVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;

pub fn toggle(
    id: impl Into<ElementId>,
    on: bool,
    cx: &App,
    set: impl Fn(bool, &mut App) + 'static,
) -> Toggle {
    let ink = ink(cx);
    Toggle::new(id)
        .outline()
        .cursor_pointer()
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

pub fn switch(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    on: bool,
    cx: &App,
) -> Switch {
    Switch::new(id)
        .small()
        .accessibility_label(name)
        .checked(on)
        .flex_shrink_0()
        .cursor_pointer()
        .border_1()
        .border_color(if on {
            transparent_black()
        } else {
            ink(cx).line_number
        })
        .rounded(corner(9.))
}

pub fn stilled(is_still: bool, control: impl IntoElement) -> Div {
    div()
        .relative()
        .flex_shrink_0()
        .child(control)
        .when(is_still, |this| {
            this.child(div().absolute().inset_0().cursor_default())
        })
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
    h_flex().flex_wrap().gap_2().children(ticks)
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

const PAGE: f32 = 34.;
const PAGES_FIT: f32 = 640.;
const GUTTER: f32 = 48.;
const NARROWEST: f32 = 490.;
const COLUMN: f32 = 680.;
const BLEED: f32 = 12.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub is_wide: bool,
    pub columns: usize,
}

impl Room {
    pub fn of(width: Pixels) -> Self {
        let is_wide = width >= px(PAGES_FIT);
        let known = Self {
            is_wide,
            columns: 1,
        };
        let free = f32::from(width - known.list() - 2. * known.around());
        let columns = (free + GUTTER) / (NARROWEST + GUTTER);
        Self {
            is_wide,
            columns: (columns as usize).clamp(1, 3),
        }
    }

    pub fn follow<V: 'static>(held: &Rc<Cell<Self>>, cx: &Context<V>) -> Div {
        follow_size(h_flex(), |size| Self::of(size.width), held, cx)
            .size_full()
            .items_start()
    }

    fn list(self) -> Pixels {
        px(if self.is_wide { 196. } else { 52. })
    }

    pub fn around(self) -> Pixels {
        px(if self.is_wide { 32. } else { 16. })
    }
}

pub fn page(parts: impl IntoIterator<Item = AnyElement>) -> Div {
    v_flex()
        .max_w(px(3. * COLUMN + 2. * GUTTER))
        .gap(px(36.))
        .children(parts)
}

pub fn tracks(columns: usize, parts: impl IntoIterator<Item = Div>) -> Div {
    let mut parts = parts.into_iter().collect::<Vec<_>>();
    parts.resize_with(columns.max(parts.len()), div);
    h_flex()
        .items_start()
        .gap(px(GUTTER))
        .children(parts.into_iter().map(|part| part.flex_1().min_w_0()))
}

pub fn stacked<E: IntoElement>(
    columns: usize,
    gap: Pixels,
    parts: impl IntoIterator<Item = ([usize; 2], E)>,
) -> Div {
    let mut stacks = [const { Vec::new() }; 3];
    for ([in_two, in_three], part) in parts {
        let at = match columns {
            1 => 0,
            2 => in_two,
            _ => in_three,
        };
        stacks[at].push(part);
    }
    let stacks = stacks.into_iter().filter(|stack| !stack.is_empty());
    tracks(
        columns,
        stacks.map(|stack| v_flex().gap(gap).children(stack)),
    )
}

pub fn sections(columns: usize, parts: impl IntoIterator<Item = ([usize; 2], Div)>) -> Div {
    let is_shown = |part: &mut Div| part.style().display != Some(Display::None);
    let parts = parts
        .into_iter()
        .filter_map(|(at, mut part)| is_shown(&mut part).then_some((at, part)))
        .collect::<Vec<_>>();
    let is_empty = parts.is_empty();
    stacked(columns, px(36.), parts).when(is_empty, |this| this.hidden())
}

pub struct Card {
    pub name: SharedString,
    pub row: Div,
    pub opened: Option<Div>,
}

pub fn cards(columns: usize, cards: impl IntoIterator<Item = Card>, cx: &App) -> Div {
    let behind = ink(cx).surface;
    let mut cards = cards.into_iter().peekable();
    let mut rows = Vec::new();
    while cards.peek().is_some() {
        let mut opened = Vec::new();
        let row = cards.by_ref().take(columns).enumerate().map(|(at, card)| {
            let is_open = card.opened.is_some();
            opened.extend(card.opened.map(|inside| (at, card.name, inside)));
            v_flex()
                .relative()
                .when(is_open, |this| {
                    this.child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(-BLEED))
                            .right(px(-BLEED))
                            .rounded_t(corner(10.))
                            .bg(behind),
                    )
                })
                .child(card.row.flex_auto())
        });
        rows.push(tracks(columns, row).items_stretch());
        let is_shared = opened.len() > 1;
        rows.extend(opened.into_iter().map(|(at, name, inside)| {
            v_flex()
                .mx(px(-BLEED))
                .mb_3()
                .px(px(BLEED))
                .pb_4()
                .rounded_b(corner(10.))
                .bg(behind)
                .when(is_shared || at > 0, |this| {
                    this.child(div().py_2().font_medium().text_size(px(13.)).child(name))
                })
                .child(inside)
        }));
    }
    v_flex().children(rows)
}

pub fn page_link(
    name: &'static str,
    glyph: IconName,
    is_on: bool,
    is_wide: bool,
    cx: &App,
) -> Stateful<Div> {
    let ink = ink(cx);
    h_flex()
        .id(name)
        .pressable(name, ink)
        .aria_selected(is_on)
        .h(px(PAGE - 2.))
        .px_2p5()
        .gap_2p5()
        .rounded(corner(7.))
        .text_size(px(13.))
        .text_color(if is_on { ink.text } else { ink.muted })
        .hover(|style| style.text_color(ink.text))
        .child(icon(glyph, 14.))
        .map(|this| match is_wide {
            true => this.child(name),
            false => this.tooltip(tip(name)),
        })
}

pub fn page_list<T: Copy + PartialEq + 'static>(
    title: &'static str,
    pages: &[(T, (&'static str, IconName))],
    now: Option<T>,
    room: Room,
    window: &mut Window,
    cx: &mut App,
    pick: impl Fn(T, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let at = pages.iter().position(|(page, _)| Some(*page) == now);
    let top = glide(title, at.unwrap_or(0) as f32 * PAGE, true, window, cx);
    let (ink, is_wide) = (ink(cx), room.is_wide);
    v_flex()
        .h_full()
        .flex_shrink_0()
        .w(room.list())
        .border_r_1()
        .border_color(ink.outline)
        .p_2()
        .when(is_wide, |this| {
            this.child(headline(18., title).px_2().pt_2().pb_3())
        })
        .child(
            div()
                .relative()
                .flex_shrink_0()
                .h(px(PAGE * pages.len() as f32))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .h(px(PAGE - 2.))
                        .top(top)
                        .rounded(corner(7.))
                        .when(at.is_some(), |this| this.bg(ink.overlay)),
                )
                .children(
                    pages
                        .iter()
                        .enumerate()
                        .map(|(row, &(page, (name, glyph)))| {
                            let pick = pick.clone();
                            page_link(name, glyph, at == Some(row), is_wide, cx)
                                .absolute()
                                .top(px(row as f32 * PAGE))
                                .left_0()
                                .right_0()
                                .on_click(move |_, window, cx| pick(page, window, cx))
                        }),
                ),
        )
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
    size: Size<Length>,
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
            choice(name, option == now, picture.map(Length::from), inside, cx)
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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::TestAppContext;
    use std::prelude::v1::test;

    #[test]
    fn the_free_width_decides_the_number_of_columns() {
        for (width, is_wide, columns) in [
            (639., false, 1),
            (760., true, 1),
            (1036., true, 1),
            (1287., true, 1),
            (1288., true, 2),
            (1575., true, 2),
            (1825., true, 2),
            (1826., true, 3),
            (3440., true, 3),
        ] {
            assert_eq!(Room::of(px(width)), Room { is_wide, columns }, "{width}");
        }
    }

    struct Placed {
        columns: usize,
        parts: Vec<([usize; 2], FocusHandle)>,
    }

    impl Render for Placed {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let parts = self.parts.iter().map(|(at, focus)| {
                let part = div().h(px(20.)).track_focus(focus);
                (*at, div().child(part))
            });
            sections(self.columns, parts)
        }
    }

    #[gpui_kit::test]
    fn the_keyboard_goes_down_one_column_and_then_the_next(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| Placed {
            columns: 1,
            parts: [[0, 0], [1, 1], [1, 2], [0, 1]]
                .map(|at| (at, cx.focus_handle().tab_stop(true)))
                .into(),
        });
        for (columns, order) in [(1, [0, 1, 2, 3]), (2, [0, 3, 1, 2]), (3, [0, 1, 3, 2])] {
            view.update(cx, |view, cx| {
                view.columns = columns;
                cx.notify();
            });
            cx.run_until_parked();
            let focuses = view.read_with(cx, |view, _| {
                let focuses = view.parts.iter().map(|(_, focus)| focus.clone());
                focuses.collect::<Vec<_>>()
            });
            cx.update(|window, cx| window.blur(cx));
            for at in order {
                cx.update(|window, cx| window.focus_next(cx));
                cx.run_until_parked();
                assert!(cx.update(|window, _| focuses[at].is_focused(window)));
            }
        }
    }
}
