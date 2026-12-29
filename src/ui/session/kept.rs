#[cfg(windows)]
use super::SessionEvent;
use super::SessionTab;
use crate::keeper::Keeper;
use crate::settings::SavedTab;
use crate::terminal::{Back, Launch, Terminal};
use crate::theme::ink;
use crate::ui::parts::after;
use crate::ui::restarting::every_session;
use crate::ui::{Hub, dialogs};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Sizable, h_flex};
use gpui_kit::*;
use std::io;
use std::time::Duration;

const STOPS_WITHIN: Duration = Duration::from_secs(2);

impl SessionTab {
    pub fn back(hub: Entity<Hub>, back: Back, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = match back.script {
            Some(script) => Self::script(hub, script, window, cx),
            None => Self::shell(hub, back.cwd, window, cx),
        };
        this.claim(&back.id, cx);
        this.returns = Some(back.id);
        this
    }

    fn claim(&self, id: &str, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, _| hub.kept.insert(id.to_owned()));
    }

    pub(super) fn is_kept(&self) -> bool {
        self.agent.is_none()
            && self.id.is_none()
            && (self.program.is_none() || self.script.is_some())
    }

    pub(super) fn come_back(&mut self, cx: &mut Context<Self>) -> Option<Entity<Terminal>> {
        let id = self.returns.take()?;
        let hub = self.hub.read(cx);
        let (keeper, settings) = (hub.keeper.clone()?, hub.settings.clone());
        Some(Terminal::come_back(&keeper, id, &settings, cx))
    }

    pub(super) fn open_terminal(
        &self,
        launch: Launch,
        cx: &mut Context<Self>,
    ) -> io::Result<Entity<Terminal>> {
        let hub = self.hub.read(cx);
        let settings = hub.settings.clone();
        let Some(keeper) = hub.keeper.clone().filter(|_| self.is_kept()) else {
            return Terminal::open(launch, &settings, cx);
        };
        let terminal = Terminal::open_kept(&keeper, launch, self.script.clone(), &settings, cx)?;
        if let Some(id) = terminal.read(cx).kept_id().map(str::to_owned) {
            self.claim(&id, cx);
        }
        Ok(terminal)
    }

    pub fn saved_terminal(&self, cx: &App) -> Option<SavedTab> {
        let terminal = self.terminal.as_ref();
        let kept = terminal
            .and_then(|terminal| terminal.read(cx).kept_id())
            .map(str::to_owned)
            .or_else(|| self.returns.clone());
        match &self.script {
            Some(script) => Some(SavedTab::Script {
                script: Box::new(script.clone()),
                kept: kept?,
            }),
            None if self.program.is_some() => None,
            None => Some(SavedTab::Shell {
                cwd: self.folder(cx),
                kept,
            }),
        }
    }

    pub fn lives_on(&self, cx: &App) -> bool {
        let terminal = self.terminal.as_ref();
        terminal.is_some_and(|terminal| terminal.read(cx).kept_id().is_some())
            && self
                .hub
                .read(cx)
                .keeper
                .as_ref()
                .is_some_and(|keeper| keeper.outlives())
    }

    #[cfg(windows)]
    pub(super) fn is_missing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.script.is_some() {
            return cx.emit(SessionEvent::Finished);
        }
        let terminal = self.terminal.take();
        if self.shown {
            let was_in_use =
                terminal.is_some_and(|terminal| terminal.focus_handle(cx).is_focused(window));
            self.launch(window, cx);
            if was_in_use {
                self.focus(window, cx);
            }
        }
    }

    pub(super) fn silence(&self, cx: &mut Context<Self>) -> Option<Div> {
        let terminal = self.terminal.clone()?;
        if !terminal.read(cx).is_silent() {
            return None;
        }
        let ink = ink(cx);
        Some(
            h_flex()
                .flex_shrink_0()
                .px_4()
                .py_2()
                .gap_2()
                .bg(ink.raised)
                .text_size(px(12.5))
                .child(crate::ui::icon(IconName::TriangleAlert, 13.).text_color(ink.danger))
                .child(
                    div()
                        .flex_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("No response"),
                )
                .child(
                    Button::new("try-again")
                        .small()
                        .label("Try again")
                        .on_click(move |_, _, cx| terminal.read(cx).ask_again()),
                )
                .child(
                    Button::new("stop-session")
                        .small()
                        .label("Stop session")
                        .on_click(cx.listener(|this, _, _, cx| this.stop_silent(cx))),
                ),
        )
    }

    fn stop_silent(&mut self, cx: &mut Context<Self>) {
        let Some(terminal) = &self.terminal else {
            return;
        };
        terminal.update(cx, |terminal, _| terminal.ask_to_stop());
        let waited = cx.background_executor().timer(STOPS_WITHIN);
        after(waited, cx, |this, (), cx| {
            let terminal = this.terminal.as_ref();
            if terminal.is_some_and(|terminal| terminal.read(cx).is_silent()) {
                let this = cx.weak_entity();
                cx.defer(move |cx| {
                    Self::in_its_window(&this, cx, Self::offer_to_stop_all);
                });
            }
        })
        .detach();
    }

    fn offer_to_stop_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let own = cx.entity_id();
        let others = every_session(&self.hub, cx)
            .into_iter()
            .filter(|tab| tab.entity_id() != own)
            .filter_map(|tab| {
                let tab = tab.read(cx);
                (tab.lives_on(cx) && tab.is_running(cx)).then(|| tab.title(cx))
            })
            .collect::<Vec<_>>();
        let told = if others.is_empty() {
            "It doesn't answer, so Lattice has to force it to stop.".to_owned()
        } else {
            format!(
                "It doesn't answer, so Lattice has to force it to stop. This also stops: {}.",
                others.join(", ")
            )
        };
        let keeper = self.hub.read(cx).keeper.clone();
        let stop = move |_: &mut Window, cx: &mut App| {
            let keeper = keeper.clone();
            cx.background_spawn(async move { keeper.as_ref().map_or(Ok(()), Keeper::end_it) })
                .detach_and_log_err(cx);
        };
        dialogs::confirm("Stop session?", told, "Stop", stop, window, cx);
    }
}
