use super::{BoardView, SessionTab};
use crate::board::{Earlier, Kept};
use crate::theme::ink;
use crate::ui::parts::{quiet, small_button};
use crate::ui::tool;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::*;

fn place_among(versions: &[Kept], shown: &Kept) -> Option<usize> {
    let mut versions = versions.iter();
    versions.position(|known| known.changed_ms == shown.changed_ms && known.board == shown.board)
}

impl SessionTab {
    pub(super) fn read_earlier(&mut self, cx: &App) {
        let data = &self.hub.read(cx).paths.data;
        let versions = self.id.as_ref().map(|id| Earlier::versions(data, id));
        self.earlier = versions.unwrap_or_default();
    }

    pub(super) fn show_earlier(&mut self, kept: Kept, cx: &mut Context<Self>) {
        self.finish_comment(cx);
        match &self.past {
            Some(past) => past.update(cx, |past, cx| past.turn_to(kept, cx)),
            None => {
                let tab = cx.weak_entity();
                self.past = Some(cx.new(|cx| {
                    let mut past = BoardView::new(tab, kept, cx);
                    past.is_earlier = true;
                    past
                }));
            }
        }
        cx.notify();
    }

    pub(super) fn show_now(&mut self, cx: &mut Context<Self>) {
        let Some(board) = &self.board else {
            return;
        };
        let is_closed = board.read(cx).kept.is_closed;
        self.past = None;
        if is_closed {
            self.turn_board(cx);
        }
    }

    pub(super) fn press_board(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let past = self.past.as_ref().map(|past| past.read(cx).focus.clone());
        let had_focus = past.is_some_and(|focus| focus.contains_focused(window, cx));
        self.turn_board(cx);
        if had_focus {
            self.focus(window, cx);
        }
    }

    pub(super) fn step_board(
        &mut self,
        is_newer: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let last = self.earlier.len().checked_sub(1);
        let to = match &self.past {
            None => last.filter(|_| !is_newer),
            Some(past) => match (place_among(&self.earlier, &past.read(cx).kept), is_newer) {
                (Some(at), false) => at.checked_sub(1),
                (at, true) if at == last => return self.back_to_now(window, cx),
                (at, true) => Some(at.map_or(0, |at| at + 1)),
                (None, false) => None,
            },
        };
        let Some(kept) = to.and_then(|to| self.earlier.get(to)).cloned() else {
            return;
        };
        let board = self
            .board
            .as_ref()
            .map(|board| board.read(cx).focus.clone());
        let had_focus = board.is_some_and(|focus| focus.contains_focused(window, cx));
        self.show_earlier(kept, cx);
        if let Some(past) = self.past.as_ref().filter(|_| had_focus) {
            window.focus(&past.read(cx).focus.clone(), cx);
        }
    }

    fn back_to_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(board) = self.board.clone() else {
            return;
        };
        let past = self.past.take();
        let past = past.map(|past| past.read(cx).focus.clone());
        if past.is_some_and(|focus| focus.contains_focused(window, cx)) {
            window.focus(&board.read(cx).focus.clone(), cx);
        }
        cx.notify();
    }
}

impl BoardView {
    fn turn_to(&mut self, mut kept: Kept, cx: &mut Context<Self>) {
        (kept.folds, kept.opened, _) = self.kept.carried(&kept.board);
        self.change(kept, cx);
    }

    pub(super) fn step(&self, is_newer: bool, window: &Window, cx: &mut App) {
        let tab = self.tab.clone();
        window.defer(cx, move |window, cx| {
            tab.update(cx, |tab, cx| tab.step_board(is_newer, window, cx))
                .ok();
        });
    }

    pub(super) fn leave_past(&self, window: &Window, cx: &mut App) {
        let tab = self.tab.clone();
        window.defer(cx, move |window, cx| {
            tab.update(cx, |tab, cx| match tab.board.is_some() {
                true => tab.back_to_now(window, cx),
                false => tab.focus(window, cx),
            })
            .ok();
        });
    }

    fn stepper(
        &self,
        id: &'static str,
        glyph: IconName,
        tip: &'static str,
        is_newer: bool,
    ) -> Button {
        let tab = self.tab.clone();
        tool(id, glyph, tip).on_click(move |_, window, cx| {
            tab.update(cx, |tab, cx| tab.step_board(is_newer, window, cx))
                .ok();
        })
    }

    pub(super) fn looks_back(&self, cx: &App) -> Option<Button> {
        let tab = self.tab.upgrade().filter(|_| !self.is_earlier)?;
        let has_earlier = !tab.read(cx).earlier.is_empty();
        let glyph = IconName::RotateCcwClock;
        has_earlier.then(|| self.stepper("look-back", glyph, "Earlier versions", false))
    }

    pub(super) fn earlier_bar(&self, cx: &App) -> Option<Div> {
        let tab = self.tab.upgrade().filter(|_| self.is_earlier)?;
        let tab = tab.read(cx);
        let (at, count) = (place_among(&tab.earlier, &self.kept), tab.earlier.len());
        let stands = tab.board.is_some();
        let told = match at {
            Some(at) => format!("Earlier, {} of {count}", at + 1),
            None => "Earlier".to_owned(),
        };
        let news = match (stands, self.has_newer) {
            (false, _) => Some("The agent removed the board"),
            (true, true) => Some("There is a newer board"),
            (true, false) => None,
        };
        let older = self
            .stepper("older", IconName::ChevronLeft, "Older", false)
            .disabled(at.unwrap_or_default() == 0);
        let newer = self
            .stepper("newer", IconName::ChevronRight, "Newer", true)
            .disabled(!stands && at.is_some_and(|at| at + 1 == count));
        let tab = self.tab.clone();
        let now = stands.then(|| {
            small_button("now", "Back to now").on_click(move |_, window, cx| {
                tab.update(cx, |tab, cx| tab.back_to_now(window, cx)).ok();
            })
        });
        let ink = ink(cx);
        Some(
            h_flex()
                .flex_shrink_0()
                .flex_wrap()
                .px_2()
                .py_1p5()
                .mb_2()
                .gap_1()
                .bg(ink.raised)
                .border_y_1()
                .border_color(ink.outline)
                .child(older)
                .child(newer)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w(px(76.))
                        .text_size(px(11.5))
                        .child(told)
                        .children(news.map(|news| quiet(11.5, news, cx))),
                )
                .children(now),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board;
    use crate::direct::Event;
    use crate::ui::session::board::tests::{asks, board_of, place_of};
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use serde_json::{Value, json};
    use std::prelude::v1::test;

    fn titled(title: &str) -> Value {
        let choices = [format!("{title}, yes"), format!("{title}, no")];
        let choices = choices.map(|text| json!({"text": text}));
        json!({"action": "show", "title": title, "parts": [
            {"question": {"text": format!("{title}?"), "choices": choices}},
            {"columns": [{"name": format!("{title} column"), "cards": [
                {"text": format!("{title} card"), "state": "doing", "follows": {"task": "b7"}},
            ]}]},
        ]})
    }

    fn seen(tab: &Entity<SessionTab>, told: &mut Told) -> (Option<String>, String) {
        told.cx.run_until_parked();
        let title = |board: &Entity<BoardView>, cx: &App| board.read(cx).kept.board.title.clone();
        tab.read_with(told.cx, |tab, cx| {
            let now = tab.board.as_ref().map(|now| title(now, cx));
            let past = tab.past.as_ref().map(|past| title(past, cx));
            (past, now.unwrap_or_default())
        })
    }

    fn at(past: &str, now: &str) -> (Option<String>, String) {
        let past = Some(past).filter(|past| !past.is_empty());
        (past.map(str::to_owned), now.to_owned())
    }

    #[gpui_kit::test]
    fn the_keys_step_through_the_versions_and_a_new_board_waits(cx: &mut TestAppContext) {
        let mut told = Told::new("board-back", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        for title in ["One", "Two", "Three"] {
            asks(&wire, &mut told, titled(title));
        }
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| tab.go_to_board(window, cx));
        });
        for (key, past) in [
            ("]", ""),
            ("[", "Two"),
            ("[", "One"),
            ("[", "One"),
            ("]", "Two"),
            ("]", ""),
            ("[", "Two"),
            ("escape", ""),
            ("[", "Two"),
            ("[", "One"),
        ] {
            told.cx.simulate_keystrokes(key);
            assert_eq!(seen(&wire.tab, &mut told), at(past, "Three"), "{key}");
        }
        let has_newer = |told: &mut Told| {
            let past = wire.tab.read_with(told.cx, |tab, _| tab.past.clone());
            past.unwrap().read_with(told.cx, |past, _| past.has_newer)
        };
        asks(&wire, &mut told, titled("Three"));
        assert!(!has_newer(&mut told));
        asks(&wire, &mut told, titled("Four"));
        assert_eq!(seen(&wire.tab, &mut told), at("One", "Four"));
        assert!(has_newer(&mut told));
        told.cx.simulate_keystrokes("] ]");
        assert_eq!(seen(&wire.tab, &mut told), at("Three", "Four"));
        told.cx.simulate_keystrokes("]");
        assert_eq!(seen(&wire.tab, &mut told), at("", "Four"));
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn an_earlier_version_takes_no_answer_and_no_comment(cx: &mut TestAppContext) {
        let mut told = Told::new("board-back-reads", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        asks(&wire, &mut told, titled("One"));
        asks(&wire, &mut told, titled("Two"));
        let stood = board_of(&wire.tab, &mut told).read_with(told.cx, |now, _| now.kept.clone());
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| tab.go_to_board(window, cx));
        });
        told.cx.simulate_keystrokes("[");
        told.cx.run_until_parked();
        let past = wire.tab.read_with(told.cx, |tab, _| tab.past.clone());
        let past = past.unwrap();
        let choice = place_of(&past, "One, yes", &mut told).center();
        told.cx.simulate_click(choice, Modifiers::none());
        told.cx.update(|window, cx| {
            past.update(cx, |past, cx| {
                let spots = past.spots();
                past.comment_on(&spots[0], window, cx);
                window.focus(&past.focus.clone(), cx);
            });
        });
        told.cx
            .simulate_keystrokes("home down enter ctrl-enter end up left");
        told.cx.run_until_parked();
        past.read_with(told.cx, |past, _| {
            assert_eq!(past.kept.folds.len(), 1);
            assert!(past.kept.comments.is_empty() && past.follows.is_none());
        });
        wire.tab.read_with(told.cx, |tab, _| {
            assert!(tab.remarks.writing().is_none());
        });
        assert!(wire.sent().is_empty());
        let now = board_of(&wire.tab, &mut told).read_with(told.cx, |now, _| now.kept.clone());
        assert_eq!(now, stood);
        let data = told.hub.read_with(told.cx, |hub, _| hub.paths.data.clone());
        assert_eq!(Kept::of(&data, "gate"), Some(stood));
        drop((past, wire));
        told.end();
    }

    #[gpui_kit::test]
    fn a_removed_board_can_be_looked_at_also_after_a_restart(cx: &mut TestAppContext) {
        let mut told = Told::new("board-back-removed", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        asks(&wire, &mut told, titled("One"));
        asks(&wire, &mut told, titled("Two"));
        asks(&wire, &mut told, json!({"action": "remove"}));
        assert_eq!(seen(&wire.tab, &mut told), at("", ""));
        let hub = told.hub.clone();
        let again = told
            .cx
            .update(|window, cx| cx.new(|cx| SessionTab::past(hub, "gate".to_owned(), window, cx)));
        for tab in [&wire.tab, &again] {
            let turn = |told: &mut Told| {
                told.cx
                    .update(|window, cx| tab.update(cx, |tab, cx| tab.press_board(window, cx)));
                seen(tab, told)
            };
            assert!(tab.read_with(told.cx, |tab, _| tab.has_board()));
            assert_eq!(turn(&mut told), at("Two", ""));
            for (is_newer, past) in [(true, "Two"), (false, "One"), (false, "One")] {
                told.cx.update(|window, cx| {
                    tab.update(cx, |tab, cx| tab.step_board(is_newer, window, cx));
                });
                assert_eq!(seen(tab, &mut told), at(past, ""));
            }
            assert_eq!(turn(&mut told), at("", ""));
        }
        let data = told.hub.read_with(told.cx, |hub, _| hub.paths.data.clone());
        board::forget(&data, "gate").unwrap();
        assert!(Earlier::versions(&data, "gate").is_empty());
        drop((again, wire));
        told.end();
    }
}
