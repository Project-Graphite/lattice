use super::WebTab;
use crate::engine;
use crate::ui::motion::{self, TURN};
use crate::ui::{icon, tool};
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::time::{Duration, Instant};

const STAYS: Duration = Duration::from_millis(400);
const TIRES: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Turns,
    Appears,
    Waits,
    Rests,
}

pub(super) struct Load {
    turns_until: Instant,
    phase: Phase,
    is_over: bool,
    _steps: Task<()>,
}

impl WebTab {
    pub(super) fn is_loading(&self) -> bool {
        self.load.as_ref().is_some_and(|load| !load.is_over)
    }

    pub(super) fn begin_load(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let mut turns_until = now + TURN;
        if let Some(load) = &mut self.load {
            if load.phase != Phase::Rests && !(load.is_over && load.phase == Phase::Turns) {
                load.is_over = false;
                return;
            }
            if load.turns_until > turns_until {
                turns_until = load.turns_until;
            } else if load.turns_until > now {
                turns_until = load.turns_until + TURN;
            }
        }
        self.load = Some(Load {
            turns_until,
            phase: Phase::Turns,
            is_over: false,
            _steps: cx.spawn(async move |this, cx| {
                for (wait, next) in [
                    (turns_until - now, Phase::Appears),
                    (STAYS, Phase::Waits),
                    (TIRES, Phase::Rests),
                ] {
                    cx.background_executor().timer(wait).await;
                    let goes_on = this.update(cx, |this, cx| {
                        cx.notify();
                        this.load.take_if(|load| load.is_over);
                        this.load.as_mut().map(|load| load.phase = next).is_some()
                    });
                    if !goes_on.unwrap_or_default() {
                        break;
                    }
                }
            }),
        });
        cx.notify();
    }

    pub(super) fn end_load(&mut self, cx: &mut Context<Self>) {
        if let Some(load) = &mut self.load {
            load.is_over = true;
            if matches!(load.phase, Phase::Waits | Phase::Rests) {
                self.load = None;
            }
            cx.notify();
        }
    }

    fn can_stop(&self) -> bool {
        let phase = self.load.as_ref().map(|load| load.phase);
        phase.is_some_and(|phase| phase != Phase::Turns)
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.with_view(cx, |view| view.raw().reload());
    }

    pub(super) fn reload_or_stop(&mut self, cx: &mut Context<Self>) {
        if self.can_stop() {
            self.load = None;
            self.with_view(cx, |view| engine::stop(view.raw()));
            cx.notify();
        } else {
            self.reload(cx);
        }
    }

    pub fn reload_by_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Keystroke { key, modifiers, .. } = &event.keystroke;
        if key == "f5" && !modifiers.modified() || key == "r" && *modifiers == Modifiers::control()
        {
            self.reload(cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn reload_button(&self, cx: &mut Context<Self>) -> Div {
        let turns = self.load.as_ref().filter(|_| !self.can_stop());
        let button = if self.can_stop() {
            tool("web-reload", IconName::X, "Stop")
        } else {
            tool("web-reload", IconName::RotateCw, "Reload")
        };
        div()
            .relative()
            .child(
                button
                    .when(turns.is_some(), |button| {
                        button.icon(icon(IconName::RotateCw, 14.).text_color(transparent_black()))
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.reload_or_stop(cx))),
            )
            .children(turns.map(|load| {
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(motion::turning(load.turns_until))
            }))
    }

    pub(super) fn loading_line(&self, cx: &App) -> Option<Div> {
        let is_shown = match self.load.as_ref()?.phase {
            Phase::Turns => cx.reduce_motion(),
            Phase::Appears | Phase::Waits => true,
            Phase::Rests => false,
        };
        is_shown.then(|| {
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(px(2.))
                .child(motion::passing())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Motion, Settings, State, WorkingMark};
    use crate::theme;
    use crate::ui::web::{START, Said};
    use crate::ui::web_state::Shared;
    use crate::ui::{Hub, Paths};
    use gpui_kit::component::Root;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::path::PathBuf;
    use std::prelude::v1::test;

    struct Shown<'a> {
        tab: Entity<WebTab>,
        cx: &'a mut VisualTestContext,
        folder: PathBuf,
    }

    impl<'a> Shown<'a> {
        fn new(name: &str, cx: &'a mut TestAppContext) -> Self {
            cx.executor().allow_parking();
            let folder = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            cx.update(|cx| {
                gpui_kit::init(cx);
                theme::init(Default::default(), cx);
            });
            let paths = Paths {
                home: folder.clone(),
                beacon: folder.join("beacon"),
                data: folder.clone(),
                settings: folder.join("settings.json"),
                state: folder.join("state.json"),
            };
            let mut tab = None;
            let (_, cx) = cx.add_window_view(|window, cx| {
                let settings = Settings {
                    strata_url: "none".to_owned(),
                    ..Settings::default()
                };
                let hub =
                    cx.new(|cx| Hub::new(paths, settings, State::default(), false, false, cx));
                let view = cx.new(|cx| WebTab::new(hub, START.to_owned(), false, window, cx));
                tab = Some(view.clone());
                Root::new(view, window, cx)
            });
            cx.run_until_parked();
            Self {
                tab: tab.unwrap(),
                cx,
                folder,
            }
        }

        fn hear(&mut self, loading: bool) {
            self.tab.update_in(self.cx, |tab, window, cx| {
                tab.hear(Said::Loading(loading), window, cx);
            });
            self.cx.run_until_parked();
        }

        fn wait(&mut self, time: Duration) {
            self.cx.executor().advance_clock(time);
            self.cx.run_until_parked();
        }

        fn sees(&mut self) -> (bool, bool, bool) {
            let moves = (0..3).map(|_| {
                self.cx.run_until_parked();
                self.cx
                    .update(|window, cx| window.simulate_next_frame(cx) > 0)
            });
            let moves = moves.last().unwrap();
            self.tab.read_with(self.cx, |tab, cx| {
                (tab.can_stop(), tab.loading_line(cx).is_some(), moves)
            })
        }

        fn is_at_rest(&mut self) -> bool {
            self.sees() == (false, false, false)
                && self.tab.read_with(self.cx, |tab, _| tab.load.is_none())
        }

        fn close(self) {
            let Self { tab, cx, folder } = self;
            drop(tab);
            cx.update(|window, cx| {
                window.remove_window();
                cx.remove_global::<Shared>();
            });
            cx.run_until_parked();
            let started = Instant::now();
            while std::fs::remove_dir_all(&folder).is_err() {
                assert!(started.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    const ARROW_TURNS: (bool, bool, bool) = (false, false, true);
    const LINE_MOVES: (bool, bool, bool) = (true, true, true);

    #[gpui_kit::test]
    fn a_fast_page_turns_the_arrow_once_and_never_shows_the_cross(cx: &mut TestAppContext) {
        let mut shown = Shown::new("lattice-load-fast", cx);
        assert!(shown.is_at_rest());
        shown.hear(true);
        shown.hear(false);
        for _ in 0..5 {
            assert_eq!(shown.sees(), ARROW_TURNS);
            shown.wait(TURN / 6);
        }
        assert_eq!(shown.sees(), ARROW_TURNS);
        shown.wait(TURN / 6 + Duration::from_millis(1));
        assert!(shown.is_at_rest());
        shown.close();
    }

    #[gpui_kit::test]
    fn a_page_refreshed_during_its_turn_gets_one_more(cx: &mut TestAppContext) {
        let mut shown = Shown::new("lattice-load-again", cx);
        for _ in 0..3 {
            shown.hear(true);
            shown.hear(false);
            shown.wait(TURN / 10);
        }
        shown.wait(TURN + TURN / 2);
        assert_eq!(shown.sees(), ARROW_TURNS);
        shown.wait(TURN / 2);
        assert!(shown.is_at_rest());
        shown.close();
    }

    #[gpui_kit::test]
    fn a_slow_page_can_be_stopped_after_the_turn_until_it_is_there_or_failed(
        cx: &mut TestAppContext,
    ) {
        let mut shown = Shown::new("lattice-load-slow", cx);
        shown.hear(true);
        assert_eq!(shown.sees(), ARROW_TURNS);
        shown.wait(TURN);
        assert_eq!(shown.sees(), LINE_MOVES);
        shown.hear(false);
        assert_eq!(shown.sees(), LINE_MOVES);
        shown.wait(STAYS);
        assert!(shown.is_at_rest());
        shown.hear(true);
        shown.wait(TURN);
        shown.wait(STAYS);
        assert_eq!(shown.sees(), LINE_MOVES);
        shown.hear(false);
        assert!(shown.is_at_rest());
        shown.close();
    }

    #[gpui_kit::test]
    fn stopping_a_page_ends_it_at_once(cx: &mut TestAppContext) {
        let mut shown = Shown::new("lattice-load-stop", cx);
        shown.hear(true);
        let press =
            |shown: &mut Shown| shown.tab.update(shown.cx, |tab, cx| tab.reload_or_stop(cx));
        press(&mut shown);
        assert_eq!(shown.sees(), ARROW_TURNS);
        shown.wait(TURN);
        press(&mut shown);
        assert!(shown.is_at_rest());
        shown.hear(false);
        assert!(shown.is_at_rest());
        shown.close();
    }

    #[gpui_kit::test]
    fn a_page_that_never_finishes_comes_to_rest_and_can_still_be_stopped(cx: &mut TestAppContext) {
        let mut shown = Shown::new("lattice-load-stuck", cx);
        shown.hear(true);
        for time in [TURN, STAYS, TIRES] {
            shown.wait(time);
        }
        assert_eq!(shown.sees(), (true, false, false));
        assert!(shown.tab.read_with(shown.cx, |tab, _| tab.is_loading()));
        shown.hear(true);
        assert_eq!(shown.sees(), ARROW_TURNS);
        shown.hear(false);
        shown.wait(TURN);
        assert!(shown.is_at_rest());
        shown.close();
    }

    #[gpui_kit::test]
    fn without_motion_a_still_line_shows_the_refresh(cx: &mut TestAppContext) {
        let mut shown = Shown::new("lattice-load-still", cx);
        shown
            .cx
            .update(|_, cx| motion::set(Motion::Off, WorkingMark::Lap, cx));
        shown.hear(true);
        shown.hear(false);
        assert_eq!(shown.sees(), (false, true, false));
        shown.wait(TURN);
        assert!(shown.is_at_rest());
        shown.hear(true);
        shown.wait(TURN);
        assert_eq!(shown.sees(), (true, true, false));
        shown.close();
    }
}
