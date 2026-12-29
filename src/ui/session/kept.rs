use super::{SessionEvent, SessionTab};
#[cfg(windows)]
use crate::agents::launch;
use crate::keeper::Keeper;
use crate::settings::SavedTab;
use crate::terminal::{Back, Launch, Terminal};
use crate::theme::ink;
use crate::ui::parts::{after, after_in};
use crate::ui::restarting::every_session;
use crate::ui::saying::Message;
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

    pub(super) fn needs_proof(&self, cx: &App) -> bool {
        !self.is_proven
            && self.agent.is_some()
            && self.id.is_some()
            && self.job(cx).is_none()
            && self.hub.read(cx).needs_proof()
    }

    pub(super) fn once_proven(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(id) = self.id.clone() else {
            return;
        };
        let asked = self.hub.read(cx).may_still_run(&id, cx);
        self.is_proving = true;
        cx.notify();
        self._proving = Some(after_in(asked, window, cx, move |this, why, window, cx| {
            this.is_proving = false;
            cx.notify();
            let Some(why) = why else {
                return this.proven(window, cx, then);
            };
            let words = this.hub.update(cx, |hub, cx| {
                if hub.was_cut_short(&id) {
                    hub.cannot_resume(&id, why, cx);
                }
                hub.first_words.remove(&id)
            });
            let words = words.map(|words| Message::new(words.trim_start().to_owned(), Vec::new()));
            this.put_in_box(words.into_iter().collect(), window, cx);
            this.direct.failed = Some(why.told().to_owned());
            this.reading = true;
            cx.emit(SessionEvent::Changed);
        }));
    }

    pub(super) fn proven(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>),
    ) {
        self.is_proven = true;
        then(self, window, cx);
        self.is_proven = false;
    }

    pub(super) fn is_coming_back(&self, cx: &App) -> bool {
        let terminal = self.terminal.as_ref();
        self.returns.is_some() || terminal.is_some_and(|terminal| terminal.read(cx).is_returning())
    }

    #[cfg(windows)]
    pub(super) fn know_script(&mut self, terminal: &Entity<Terminal>, cx: &App) {
        if let Some(script) = terminal.read(cx).script() {
            let shell = launch::shell(None, &self.hub.read(cx).settings);
            self.program = Some((script.name.clone(), script.launch(&shell)));
            self.script = Some(script.clone());
        }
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
                script: Box::new(script.without_values()),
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

    pub(super) fn trouble(&self, cx: &mut Context<Self>) -> Option<Div> {
        let terminal = self.terminal.clone()?;
        let known = terminal.read(cx);
        let (told, label, again): (_, _, fn(&Terminal)) = if known.is_silent() {
            ("No response", "Try again", Terminal::ask_again)
        } else if known.is_withheld() {
            (
                "Lattice closed twice while loading this terminal",
                "Load anyway",
                Terminal::load,
            )
        } else {
            return None;
        };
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
                .child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child(told))
                .child(
                    Button::new("try-again")
                        .small()
                        .label(label)
                        .on_click(move |_, _, cx| again(terminal.read(cx))),
                )
                .child(
                    Button::new("stop-session")
                        .small()
                        .label("Stop session")
                        .on_click(cx.listener(|this, _, _, cx| this.stop_troubled(cx))),
                ),
        )
    }

    fn stop_troubled(&mut self, cx: &mut Context<Self>) {
        let Some(terminal) = &self.terminal else {
            return;
        };
        if !terminal.read(cx).is_silent() {
            return cx.emit(SessionEvent::Finished);
        }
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

#[cfg(all(test, windows))]
mod tests {
    use super::super::tests::Told;
    use super::*;
    use crate::keeper::tests::Home;
    use crate::scripts::Script;
    use crate::ui::Open;
    use crate::ui::resuming::Cannot;
    use gpui_kit::TestAppContext;
    use serde_json::json;
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn a_script_is_saved_without_its_values_and_gets_them_back(cx: &mut TestAppContext) {
        let mut told = Told::new("script-values", cx);
        let home = Home::new("script-values-keeper");
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, _| hub.keeper = Some(home.keeper.clone()));
        let script = serde_json::from_value::<Script>(json!({
            "name": "serve", "line": "serve", "does": "", "folder": home.data,
            "how": { "Program": ["cmd", ["/q", "/k", "echo the key is %ORCHARD_KEY%"]] },
            "env": [["ORCHARD_KEY", "quince"]],
        }))
        .unwrap();
        let says = |tab: &Entity<SessionTab>, words: &str, cx: &App| {
            let terminal = tab.read(cx).terminal.as_ref();
            terminal.is_some_and(|terminal| terminal.read(cx).last_lines(99).contains(words))
        };
        let first = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::script(hub.clone(), script.clone(), window, cx))
        });
        told.cx
            .update(|window, cx| first.update(cx, |tab, cx| tab.begin(None, window, cx)));
        told.until(|cx| cx.update(|_, cx| says(&first, "the key is quince", cx)));
        let saved = first.read_with(told.cx, |tab, cx| tab.saved_terminal(cx).unwrap());
        assert!(!serde_json::to_string(&saved).unwrap().contains("quince"));
        first.update(told.cx, |tab, cx| {
            let terminal = tab.terminal.clone().unwrap();
            terminal.update(cx, |terminal, _| terminal.leave_behind());
        });
        drop(first);
        let Open::Back(back) = Open::from(saved) else {
            panic!("no terminal to come back to");
        };
        let tab = told
            .cx
            .update(|window, cx| cx.new(|cx| SessionTab::back(hub.clone(), *back, window, cx)));
        let runs = |cx: &App| tab.read(cx).runs(&script, cx);
        assert!(told.cx.update(|_, cx| runs(cx)));
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.begin(None, window, cx)));
        assert!(told.cx.update(|_, cx| runs(cx)));
        told.until(|cx| tab.read_with(cx, |tab, cx| !tab.is_coming_back(cx)));
        assert!(told.cx.update(|_, cx| runs(cx)));
        tab.update(told.cx, |tab, cx| tab.stop(cx));
        told.until(|cx| tab.read_with(cx, |tab, cx| !tab.is_running(cx)));
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.again(window, cx)));
        told.until(|cx| cx.update(|_, cx| says(&tab, "the key is quince", cx)));
        tab.update(told.cx, |tab, cx| tab.stop(cx));
        told.until(|cx| tab.read_with(cx, |tab, cx| !tab.is_running(cx)));
        hub.update(told.cx, |hub, _| hub.keeper = None);
        drop((tab, hub));
        told.end();
        home.leave();
    }

    #[gpui_kit::test]
    fn a_session_that_may_still_run_is_not_started_again(cx: &mut TestAppContext) {
        let mut told = Told::new("may-still-run", cx);
        let home = Home::new("may-still-run-keeper");
        let held = home.hang();
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, _| {
            hub.keeper = Some(home.keeper.clone());
            hub.first_words.insert("gate".to_owned(), " oil".to_owned());
        });
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.resume(window, cx)));
        assert!(tab.read_with(told.cx, |tab, _| tab.is_proving));
        told.until(|cx| tab.read_with(cx, |tab, _| tab.direct.failed.is_some()));
        tab.read_with(told.cx, |tab, cx| {
            assert!(!tab.is_proving);
            assert_eq!(tab.direct.failed.as_deref(), Some(Cannot::NoAnswer.told()));
            assert!(tab.terminal.is_none() && tab.problem.is_none());
            assert_eq!(tab.composer.read(cx).text(cx), "oil");
        });
        drop(held);
        hub.update(told.cx, |hub, _| hub.index.sessions.clear());
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.resume(window, cx)));
        told.until(|cx| tab.read_with(cx, |tab, _| tab.problem.is_some()));
        hub.update(told.cx, |hub, _| hub.keeper = None);
        drop((tab, hub));
        told.end();
        home.leave();
    }
}
