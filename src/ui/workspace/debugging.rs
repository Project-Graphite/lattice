use super::{Panel, View, Workspace};
use crate::debug::configs::Place;
use crate::files;
use crate::ui::Open;
use crate::ui::debug_panel::Start;
use crate::ui::debugger::Debugger;
use gpui_kit::*;
use std::time::Duration;

const SAVED_WITHIN: Duration = Duration::from_secs(3);
const LOOK_EVERY: Duration = Duration::from_millis(30);

impl Workspace {
    pub(super) fn debug(
        &mut self,
        change: impl FnOnce(&mut Debugger, &mut Context<Debugger>),
        cx: &mut Context<Self>,
    ) {
        Debugger::of(&self.hub, cx).update(cx, change);
    }

    pub(super) fn debug_step(&mut self, step: &'static str, cx: &mut Context<Self>) {
        self.debug(|debugger, cx| debugger.go(step, cx), cx);
    }

    fn place_open(&self, cx: &App) -> Option<Place> {
        let Some(View::File(view)) = self.active_view() else {
            return None;
        };
        let view = view.read(cx);
        Some(Place {
            path: view.path.clone(),
            line: match view.place(cx) {
                Open::FileAt { line, .. } => line,
                _ => 1,
            },
            selected: view.selection(cx).unwrap_or_default(),
        })
    }

    pub(super) fn start_debugging(
        &mut self,
        start: Start,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.shows(Panel::Debug.key(), window, cx) {
            self.show_panel(Panel::Debug, window, cx);
        }
        let place = self.place_open(cx);
        let folders = self.desk.read(cx).here();
        let unsaved = self
            .tabs
            .iter()
            .filter_map(|tab| match &tab.view {
                View::File(view) => Some(view.clone()),
                _ => None,
            })
            .filter(|view| {
                let view = view.read(cx);
                view.unsaved
                    && (folders.iter().any(|folder| view.path.starts_with(folder))
                        || place.as_ref().is_some_and(|place| place.path == view.path))
            })
            .collect::<Vec<_>>();
        for view in &unsaved {
            view.update(cx, |view, cx| view.save(cx));
        }
        cx.spawn(async move |this, cx| {
            let mut left = SAVED_WITHIN;
            loop {
                let waiting = this.update(cx, |this, cx| {
                    let waiting = unsaved
                        .iter()
                        .map(|view| view.read(cx))
                        .find(|view| view.unsaved)
                        .map(|view| files::name(&view.path));
                    match &waiting {
                        None => this.debugging.update(cx, |panel, cx| {
                            panel.begin(start.clone(), place.clone(), cx)
                        }),
                        Some(name) if left.is_zero() => this.debug(
                            |debugger, cx| {
                                let problem =
                                    format!("{name} is not saved, so nothing was started.");
                                debugger.fail(problem, None, cx);
                            },
                            cx,
                        ),
                        Some(_) => {}
                    }
                    waiting.is_some()
                });
                if !waiting.unwrap_or(false) || left.is_zero() {
                    break;
                }
                cx.background_executor().timer(LOOK_EVERY).await;
                left = left.saturating_sub(LOOK_EVERY);
            }
        })
        .detach();
    }

    pub(super) fn start_or_continue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let going = Debugger::of(&self.hub, cx).read(cx).session.is_some();
        if going {
            self.debug_step("continue", cx);
        } else {
            self.start_debugging(Start::Usual, window, cx);
        }
    }
}
