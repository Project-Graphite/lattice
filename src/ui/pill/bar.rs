use super::marks::{colour, mark};
use super::order::{Bar, Mark, State};
use super::{OPEN_WIDTH, Pill, Showing, label as named, order};
use crate::frame::GRABBING;
use crate::settings::{Edge, PillLook, PillSize, Settings};
use crate::theme::{corner, ink};
use crate::ui::motion::{calling, rise, turned};
use crate::ui::parts::Pressed;
use gpui_kit::component::{ActiveTheme, StyledExt, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const NOTHING: Mark = Mark {
    state: State::Ended,
    is_snoozed: false,
};

struct Look {
    height: f32,
    padding: f32,
    mark: f32,
    between: f32,
    apart: f32,
    text: f32,
    arrow: f32,
}

impl Look {
    fn of(settings: &Settings) -> Self {
        let factor = match settings.pill_size {
            PillSize::Small => 0.85,
            PillSize::Medium => 1.,
            PillSize::Large => 1.2,
        };
        let [height, padding, mark, between, apart, text, arrow] = if settings.pill_compact {
            [22., 7., 9., 6., 3., 10.5, 0.]
        } else {
            [28., 10., 10., 6., 8., 11., 10.]
        }
        .map(|length| length * factor);
        Self {
            height,
            padding,
            mark,
            between,
            apart,
            text,
            arrow,
        }
    }
}

fn counts(bar: &Bar) -> [Option<String>; 2] {
    [
        (bar.more > 0).then(|| format!("+{}", bar.more)),
        (bar.alerting > 0).then(|| bar.alerting.to_string()),
    ]
}

fn width(text: &str, size: f32, window: &Window, cx: &App) -> Pixels {
    let run = TextRun {
        len: text.len(),
        font: Font {
            weight: FontWeight::SEMIBOLD,
            ..font(cx.theme().font_family.clone())
        },
        color: ink(cx).text,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(text.to_owned().into(), px(size), &[run], None);
    line.width.ceil()
}

pub fn measured(bar: &Bar, settings: &Settings, window: &Window, cx: &App) -> Size<Pixels> {
    let look = Look::of(settings);
    let words = |text: &str| px(look.apart) + width(text, look.text, window, cx);
    let marks = bar.marks.len().max(1) as f32;
    let mut long = px(2. + look.padding * 2. + marks * look.mark + (marks - 1.) * look.between);
    if settings.pill_compact {
        let counted = bar.marks.iter().filter(|(_, count)| *count > 1);
        long += counted.fold(px(0.), |long, (_, count)| long + words(&count.to_string()));
    } else {
        long += px(look.apart + look.arrow);
        for text in counts(bar).iter().flatten() {
            long += words(text);
        }
    }
    size(long.ceil(), px(look.height.round()))
}

pub fn label_size(text: &str, window: &Window, cx: &App) -> Size<Pixels> {
    let long = px(34.) + width(text, 12., window, cx);
    size(long.min(OPEN_WIDTH), px(26.))
}

pub fn label(text: SharedString, cx: &mut Context<Pill>) -> AnyElement {
    let ink = ink(cx);
    let dot = if text.ends_with(crate::alerts::FINISHED) {
        ink.positive
    } else {
        ink.warning
    };
    rise(
        "label-in",
        0,
        h_flex()
            .id("label")
            .named(text.clone())
            .h(px(26.))
            .px(px(10.))
            .gap(px(6.))
            .rounded(corner(8.))
            .bg(ink.surface)
            .border_1()
            .border_color(ink.outline_strong)
            .text_size(px(12.))
            .cursor_pointer()
            .child(div().size(px(6.)).flex_shrink_0().rounded_full().bg(dot))
            .child(div().min_w_0().truncate().child(text))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, window, cx| this.turn(true, window, cx))),
    )
    .into_any_element()
}

impl Pill {
    pub(super) fn bar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let live = self.live(cx);
        let settings = self.hub.read(cx).settings.clone();
        let bar = order::bar(&live, settings.pill_compact);
        let is_quiet = bar.alerting == 0
            && !self.hovered
            && self.showing == Showing::Nothing
            && self.drag.is_none();
        let seen = if is_quiet {
            settings.pill_opacity.clamp(10, 100) as f32 / 100.
        } else {
            1.
        };
        let drawn = match self.edge {
            Some(edge) => self.tab(edge, &bar, cx),
            None => self.marks(&bar, &settings, window, cx),
        };
        let this = cx.entity();
        div()
            .id("pill")
            .named(named(&live))
            .aria_expanded(self.is_open())
            .size_full()
            .opacity(seen)
            .when(settings.pill_look == PillLook::Solid, |this| {
                this.rounded_full()
                    .border_1()
                    .border_color(ink.outline_strong)
                    .bg(ink.surface.opacity(0.96))
                    .hover(|style| style.bg(ink.raised))
            })
            .cursor(match &self.drag {
                Some(drag) if drag.moved => GRABBING,
                _ => CursorStyle::PointingHand,
            })
            .on_mouse_down(MouseButton::Left, cx.listener(Self::take_hold))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, window, cx| this.show_menu(window, cx)),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, _, _, cx| this.acknowledge_finished(cx)),
            )
            .child(drawn)
            .child(
                canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        let moving = this.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture {
                                let at = event.position;
                                moving.update(cx, |this, cx| this.drag_to(at, window, cx));
                            }
                        });
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture && event.button == MouseButton::Left
                            {
                                let at = event.position;
                                this.update(cx, |this, cx| this.let_go(at, window, cx));
                            }
                        });
                    },
                )
                .absolute()
                .size_0(),
            )
            .into_any_element()
    }

    fn marks(
        &self,
        bar: &Bar,
        settings: &Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = ink(cx);
        let look = Look::of(settings);
        let behind = (settings.pill_look == PillLook::Clear).then(|| ink.background.opacity(0.55));
        let words = |text: String, colour: Hsla| {
            div()
                .relative()
                .flex_shrink_0()
                .text_size(px(look.text))
                .font_semibold()
                .text_color(colour)
                .children(behind.map(|behind| {
                    div()
                        .absolute()
                        .top(px(1.))
                        .left(px(1.))
                        .text_color(behind)
                        .child(text.clone())
                }))
                .child(div().relative().child(text))
        };
        let drawn = |known: Mark| mark(known, look.mark, self.calls, behind, cx);
        let empty = bar.marks.is_empty().then(|| drawn(NOTHING));
        let marks = bar.marks.iter().enumerate().map(|(at, (known, count))| {
            h_flex()
                .id(("mark", at))
                .gap(px(look.apart))
                .child(drawn(*known))
                .when(settings.pill_compact && *count > 1, |this| {
                    this.child(words(count.to_string(), colour(known.state, cx)))
                })
        });
        let marks = h_flex()
            .gap(px(look.between))
            .children(empty)
            .children(marks);
        let row = h_flex()
            .size_full()
            .px(px(look.padding))
            .gap(px(look.apart))
            .child(marks);
        if settings.pill_compact {
            return row.into_any_element();
        }
        let [more, alerting] = counts(bar);
        row.children(more.map(|more| words(more, ink.muted)))
            .children(alerting.map(|count| words(count, ink.warning)))
            .child(turned("arrow", self.is_open(), look.arrow, window, cx).text_color(ink.muted))
            .into_any_element()
    }

    fn tab(&self, edge: Edge, bar: &Bar, cx: &App) -> AnyElement {
        let ink = ink(cx);
        let state = bar
            .marks
            .first()
            .map_or(State::Ended, |(known, _)| known.state);
        let thick = px(match (self.calls, self.hovered || self.is_open()) {
            (true, _) => 8.,
            (_, true) => 6.,
            _ => 4.,
        });
        let strip = div()
            .absolute()
            .rounded_full()
            .bg(colour(state, cx))
            .border_1()
            .border_color(ink.background.opacity(0.4))
            .map(|this| match edge {
                Edge::Left => this.left_0().top_0().bottom_0().w(thick),
                Edge::Right => this.right_0().top_0().bottom_0().w(thick),
                Edge::Top => this.top_0().left_0().right_0().h(thick),
                Edge::Bottom => this.bottom_0().left_0().right_0().h(thick),
            });
        if self.calls && bar.alerting > 0 {
            calling(strip, colour(state, cx)).into_any_element()
        } else {
            strip.into_any_element()
        }
    }
}
