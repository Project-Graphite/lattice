use super::icon;
use crate::theme::ink;
use gpui_kit::assets::IconName;
use gpui_kit::*;
use std::time::{Duration, Instant};

const STILL: f32 = 12.;
const MARK: Pixels = px(28.);

pub struct Autoscroll {
    pub from: Point<Pixels>,
    to: Point<Pixels>,
    moved: Instant,
    is_held: bool,
    was_in_front: bool,
}

pub trait Autoscrolls: Sized + 'static {
    fn autoscroll(&mut self) -> &mut Option<Autoscroll>;
}

impl Autoscroll {
    pub fn new(from: Point<Pixels>, window: &Window, cx: &App) -> Self {
        Self {
            from,
            to: from,
            moved: cx.background_executor().now(),
            is_held: true,
            was_in_front: window.is_window_active(),
        }
    }

    fn speed(&self) -> f32 {
        let away = f32::from(self.to.y - self.from.y);
        let beyond = (away.abs() - STILL).max(0.);
        away.signum() * beyond * (4. + beyond / 40.)
    }

    fn mark<V: Autoscrolls>(&self, cx: &mut Context<V>) -> AnyElement {
        let ink = ink(cx);
        let this = cx.entity();
        let listening = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                window.set_window_cursor_style(CursorStyle::ResizeUpDown);
                let view = this.clone();
                window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                    if phase.capture() {
                        cx.stop_propagation();
                        view.update(cx, stop);
                    }
                });
                let view = this.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() && event.button == MouseButton::Middle {
                        cx.stop_propagation();
                        view.update(cx, |view, cx| {
                            if let Some(autoscroll) = view.autoscroll() {
                                autoscroll.is_held = false;
                                if autoscroll.speed() != 0. {
                                    stop(view, cx);
                                }
                            }
                        });
                    }
                });
                let view = this.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.capture() {
                        cx.stop_propagation();
                        view.update(cx, |view, cx| {
                            if let Some(autoscroll) = view.autoscroll() {
                                autoscroll.to = event.position;
                                cx.notify();
                            }
                        });
                    }
                });
                window.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| {
                    if phase.capture() {
                        this.update(cx, stop);
                    }
                });
            },
        );
        let mark = div()
            .size(MARK)
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(ink.outline_strong)
            .bg(ink.overlay)
            .shadow_md()
            .child(icon(IconName::MoveVertical, 16.).text_color(ink.text))
            .child(listening.absolute().size_0());
        deferred(
            anchored()
                .position(self.from - point(MARK / 2., MARK / 2.))
                .snap_to_window()
                .child(mark),
        )
        .with_priority(1)
        .into_any_element()
    }
}

pub fn stop<V: Autoscrolls>(view: &mut V, cx: &mut Context<V>) {
    *view.autoscroll() = None;
    cx.notify();
}

pub fn autoscrolled<V: Autoscrolls>(
    view: &mut V,
    window: &Window,
    cx: &mut Context<V>,
) -> Option<(Pixels, AnyElement)> {
    let autoscroll = view.autoscroll().as_mut()?;
    if autoscroll.was_in_front && !window.is_window_active() {
        *view.autoscroll() = None;
        return None;
    }
    let now = cx.background_executor().now();
    let passed = (now - autoscroll.moved).min(Duration::from_millis(50));
    autoscroll.moved = now;
    let speed = autoscroll.speed();
    if speed != 0. {
        window.request_animation_frame();
    }
    let mark = view.autoscroll().as_ref()?.mark(cx);
    Some((px(speed * passed.as_secs_f32()), mark))
}

pub fn key_pressed<V: Autoscrolls>(
    view: &mut V,
    event: &KeyDownEvent,
    _: &mut Window,
    cx: &mut Context<V>,
) {
    if view.autoscroll().is_some() {
        stop(view, cx);
        if event.keystroke.key == "escape" {
            cx.stop_propagation();
        }
    }
}
