use super::Listener;
use alacritty_terminal::Term;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::sync::FairMutex;
use gpui_kit::component::scroll::ScrollbarHandle;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone)]
pub struct History {
    term: Arc<FairMutex<Term<Listener>>>,
    shown: Rc<Cell<(Bounds<Pixels>, Pixels)>>,
}

impl History {
    pub fn new(term: Arc<FairMutex<Term<Listener>>>) -> Self {
        Self {
            term,
            shown: Rc::default(),
        }
    }

    pub fn show(&self, bounds: Bounds<Pixels>, row: Pixels) {
        self.shown.set((bounds, row));
    }

    pub fn is_empty(&self) -> bool {
        self.term.lock().history_size() == 0
    }
}

impl ScrollbarHandle for History {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.shown.get().0
    }

    fn offset(&self) -> Point<Pixels> {
        let term = self.term.lock();
        let above = term.history_size() - term.grid().display_offset();
        point(px(0.), -self.shown.get().1 * above as f32)
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        let mut term = self.term.lock();
        let above = (-offset.y / self.shown.get().1).round() as i32;
        let below = term.history_size() as i32 - above;
        let moved = below - term.grid().display_offset() as i32;
        term.scroll_display(Scroll::Delta(moved));
    }

    fn content_size(&self) -> Size<Pixels> {
        let (bounds, row) = self.shown.get();
        bounds.size + size(px(0.), row * self.term.lock().history_size() as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use crate::terminal::Terminal;
    use crate::theme;
    use gpui_kit::component::Root;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::prelude::v1::test;
    use std::time::Duration;

    fn printed(
        lines: usize,
        cx: &mut TestAppContext,
    ) -> (Entity<Terminal>, &mut VisualTestContext) {
        let terminal = cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(Default::default(), cx);
            Terminal::replay((80, 20), &Settings::default(), cx)
        });
        let shown = terminal.clone();
        let (_, cx) = cx.add_window_view(|window, cx| Root::new(shown, window, cx));
        cx.run_until_parked();
        terminal.update(cx, |terminal, cx| {
            terminal.feed("plum\r\n".repeat(lines).as_bytes(), cx);
        });
        cx.run_until_parked();
        (terminal, cx)
    }

    fn back(terminal: &Entity<Terminal>, cx: &VisualTestContext) -> (usize, usize) {
        terminal.read_with(cx, |terminal, _| {
            let term = terminal.term.lock();
            (term.grid().display_offset(), term.history_size())
        })
    }

    fn passes(cx: &mut VisualTestContext) {
        for _ in 0..10 {
            cx.executor().advance_clock(Duration::from_millis(16));
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        }
    }

    #[gpui_kit::test]
    fn dragging_the_bar_goes_through_everything_printed(cx: &mut TestAppContext) {
        let (terminal, cx) = printed(300, cx);
        let bounds = terminal.read_with(cx, |terminal, _| terminal.history.viewport_bounds());
        let (left, none) = (MouseButton::Left, Modifiers::none());
        let [low, high] = [bounds.bottom() - px(12.), bounds.top() - px(20.)]
            .map(|y| point(bounds.right() - px(5.), y));
        let history = back(&terminal, cx).1;
        assert!(history > 200);
        cx.simulate_mouse_down(low, left, none);
        cx.simulate_mouse_move(high, left, none);
        assert_eq!(back(&terminal, cx), (history, history));
        cx.simulate_mouse_move(low, left, none);
        cx.simulate_mouse_up(low, left, none);
        assert_eq!(back(&terminal, cx), (0, history));
    }

    #[gpui_kit::test]
    fn a_middle_click_scrolls_until_the_next_click_or_key(cx: &mut TestAppContext) {
        let (terminal, cx) = printed(300, cx);
        let middle = MouseButton::Middle;
        let none = Modifiers::none();
        let bounds = terminal.read_with(cx, |terminal, _| terminal.bounds);
        let above = bounds.center() - point(px(0.), px(100.));
        let ends: [fn(&mut VisualTestContext, Point<Pixels>); 3] = [
            |cx, at| cx.simulate_click(at, Modifiers::none()),
            |cx, _| cx.simulate_keystrokes("escape"),
            |cx, at| {
                cx.simulate_event(ScrollEvent {
                    position: at,
                    ..Default::default()
                });
            },
        ];
        for end in ends {
            cx.update(|window, cx| window.focus(&terminal.focus_handle(cx), cx));
            cx.simulate_mouse_down(bounds.center(), middle, none);
            cx.simulate_mouse_up(bounds.center(), middle, none);
            let start = back(&terminal, cx).0;
            passes(cx);
            assert_eq!(back(&terminal, cx).0, start);
            cx.simulate_mouse_move(above, None, none);
            passes(cx);
            assert!(back(&terminal, cx).0 > start);
            end(cx, above);
            let stopped = back(&terminal, cx).0;
            passes(cx);
            assert_eq!(back(&terminal, cx).0, stopped);
        }

        cx.simulate_mouse_down(bounds.center(), middle, none);
        cx.simulate_mouse_move(above, middle, none);
        passes(cx);
        cx.simulate_mouse_up(above, middle, none);
        let stopped = back(&terminal, cx).0;
        passes(cx);
        assert_eq!(back(&terminal, cx).0, stopped);
    }

    #[gpui_kit::test]
    fn a_middle_click_does_nothing_when_there_is_nothing_to_scroll(cx: &mut TestAppContext) {
        let (terminal, cx) = printed(3, cx);
        let at = terminal.read_with(cx, |terminal, _| terminal.bounds.center());
        cx.simulate_mouse_down(at, MouseButton::Middle, Modifiers::none());
        terminal.read_with(cx, |terminal, _| assert!(terminal.autoscroll.is_none()));
    }
}
