use super::{SessionEvent, SessionTab};
use crate::agents::Agent;
#[cfg(windows)]
use crate::agents::launch;
use crate::direct::{Until, bridge};
use crate::keeper::Keeper;
use crate::settings::SavedTab;
use crate::terminal::{Back, Launch, Reached, TabNote, Terminal, has_arrived};
use crate::theme::ink;
use crate::ui::parts::{after, after_in};
use crate::ui::restarting::every_session;
use crate::ui::resuming::Cannot;
use crate::ui::saying::Message;
use crate::ui::{Hub, dialogs};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Sizable, h_flex};
use gpui_kit::*;
use std::io;
use std::time::Duration;

const STOPS_WITHIN: Duration = Duration::from_secs(2);
const LOOKS_AGAIN: Duration = Duration::from_secs(1);

impl SessionTab {
    pub fn back(hub: Entity<Hub>, back: Back, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = match (&back.script, back.tab.agent) {
            (Some(script), _) => Self::script(hub, script.clone(), window, cx),
            (None, Some(agent)) => Self::with_agent(hub, agent, &back.tab, window, cx),
            (None, None) => Self::shell(hub, back.cwd.clone(), window, cx),
        };
        this.returns_to(back, cx);
        this
    }

    fn with_agent(
        hub: Entity<Hub>,
        agent: Agent,
        tab: &TabNote,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = match &tab.session {
            Some(id) => Self::past(hub, id.clone(), window, cx),
            None => {
                let mut this = Self::new(hub, None, None, window, cx);
                this.started = true;
                this.composer
                    .update(cx, |composer, cx| composer.write(&tab.draft, window, cx));
                this
            }
        };
        this.agent = Some(agent);
        this.cwd.clone_from(&tab.folder);
        this
    }

    fn returns_to(&mut self, back: Back, cx: &mut Context<Self>) {
        self.claim(&back.id, cx);
        if back.tab.agent.is_some() {
            self.account.clone_from(&back.tab.account);
            self.name.clone_from(&back.tab.name);
            self.reading = back.tab.reading;
        }
        self.noted = back.tab.clone();
        self.returns = Some(back);
    }

    pub fn attach(&mut self, back: Back, window: &mut Window, cx: &mut Context<Self>) {
        self._held_back = None;
        self.problem = None;
        self.returns_to(back, cx);
        self.launch(window, cx);
        cx.emit(SessionEvent::Changed);
    }

    fn claim(&self, id: &str, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, _| hub.kept.insert(id.to_owned()));
    }

    pub(super) fn is_kept(&self, cx: &App) -> bool {
        (self.program.is_none() || self.script.is_some()) && self.job(cx).is_none()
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
        let back = self.returns.take()?;
        let hub = self.hub.read(cx);
        let (keeper, settings) = (hub.keeper.clone()?, hub.settings.clone());
        Some(Terminal::come_back(&keeper, back, &settings, cx))
    }

    pub(super) fn reach_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.work.since_ms = self.noted.since_ms;
        self.direct.is_alone = self.noted.is_alone;
        if let Some((terminal, file)) = self.terminal.as_ref().zip(self.noted.tells.clone()) {
            terminal.update(cx, |terminal, _| terminal.tells_in(file));
        }
        let reopened = |known: &Option<Reached>| {
            let known = known.as_ref()?;
            bridge::reopen(&known.address, &known.key).ok()
        };
        let (link, desk) = (reopened(&self.noted.bridge), reopened(&self.noted.tools));
        if let Some(connection) = link {
            self.connect(connection, false, window, cx);
        }
        if let Some(connection) = desk {
            self.hear_tools(connection, cx);
        }
        if let Some(address) = self.noted.playwright.clone() {
            let tab = cx.weak_entity();
            self.hub.update(cx, |hub, cx| {
                hub.let_playwright_back_in(tab, &address, cx);
            });
        }
    }

    pub(super) fn note_tab(&mut self, cx: &mut Context<Self>) {
        let Some(terminal) = self.terminal.clone() else {
            return;
        };
        if terminal.read(cx).kept_id().is_some() {
            self.fill_note(cx);
            let noted = self.noted.clone();
            terminal.update(cx, |terminal, _| terminal.know(noted));
        }
    }

    fn fill_note(&mut self, cx: &App) {
        if self.agent.is_some() {
            let draft = self.id.is_none().then(|| self.composer.read(cx).draft(cx));
            self.noted = TabNote {
                agent: self.agent,
                session: self.id.clone(),
                folder: self.cwd.clone(),
                account: self.account.clone(),
                name: self.name.clone(),
                reading: self.reading,
                draft: draft.unwrap_or_default(),
                is_alone: self.direct.is_alone,
                ..std::mem::take(&mut self.noted)
            };
        }
    }

    pub(super) fn note_key(
        &mut self,
        of: fn(&mut TabNote) -> &mut Option<Reached>,
        key: &str,
        until: &Until,
        cx: &mut Context<Self>,
    ) {
        if let Some(known) = of(&mut self.noted) {
            key.clone_into(&mut known.key);
        }
        self.note_tab(cx);
        let terminal = self.terminal.as_ref();
        let kept = terminal.and_then(|terminal| terminal.read(cx).kept_id().map(str::to_owned));
        let Some((keeper, id)) = self.hub.read(cx).keeper.clone().zip(kept) else {
            return until.is_done();
        };
        let (key, until) = (key.to_owned(), until.clone());
        cx.background_spawn(async move {
            if has_arrived(&keeper, &id, &key) {
                until.is_done();
            }
        })
        .detach();
    }

    pub fn was_opened_by(&self, session: &Entity<Self>, cx: &App) -> bool {
        let by_note = || {
            let opener = self.noted.opener.as_ref();
            opener.is_some() && opener == session.read(cx).id.as_ref()
        };
        self.opened_by
            .map_or_else(by_note, |opener| opener == session.entity_id())
    }

    pub fn open_for(&mut self, session: &Entity<Self>, cx: &mut Context<Self>) {
        self.opened_by = Some(session.entity_id());
        self.noted.opener.clone_from(&session.read(cx).id);
    }

    pub fn take_number(
        &mut self,
        is_taken: impl Fn(u64) -> bool,
        fresh: impl FnOnce() -> u64,
    ) -> u64 {
        let is_first = !std::mem::replace(&mut self.has_number, true);
        let number = self.noted.number;
        let number = number.filter(|number| is_first && !is_taken(*number));
        let number = number.unwrap_or_else(fresh);
        self.noted.number = Some(number);
        number
    }

    pub(super) fn needs_proof(&self, cx: &App) -> bool {
        let hub = self.hub.read(cx);
        !self.is_proven
            && self.returns.is_none()
            && self.agent.is_some()
            && self.job(cx).is_none()
            && self.id.as_ref().is_some_and(|id| hub.needs_proof(id, cx))
    }

    pub(super) fn once_proven(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.once_asked(window, cx, |this, is_free, window, cx| {
            if is_free {
                then(this, window, cx);
            }
        });
    }

    pub(super) fn once_asked(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, bool, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(id) = self.id.clone().filter(|_| self.needs_proof(cx)) else {
            return then(self, true, window, cx);
        };
        if self.is_proving {
            return then(self, false, window, cx);
        }
        self.stay_away();
        let asked = self.hub.read(cx).may_still_run(&id, cx);
        self.is_proving = true;
        cx.notify();
        self._proving = Some(after_in(asked, window, cx, move |this, why, window, cx| {
            this.is_proving = false;
            let Some(why) = why else {
                this.proven(window, cx, |this, window, cx| then(this, true, window, cx));
                return cx.notify();
            };
            this.direct.failed = Some(why.told().to_owned());
            if why == Cannot::NoAnswer {
                this.hold_back(cx);
            }
            let words = this.hub.update(cx, |hub, cx| {
                if hub.was_cut_short(&id) {
                    hub.cannot_resume(&id, why, cx);
                }
                hub.first_words.remove(&id)
            });
            let words = words.map(|words| Message::new(words.trim_start().to_owned(), Vec::new()));
            this.put_in_box(words.into_iter().collect(), window, cx);
            this.reading = true;
            then(this, false, window, cx);
            cx.emit(SessionEvent::Changed);
            cx.notify();
        }));
    }

    pub(super) fn get_ahead_once_proven(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.id.clone().filter(|_| self._proving_ahead.is_none()) else {
            return;
        };
        let asked = self.hub.read(cx).may_still_run(&id, cx);
        self._proving_ahead = Some(after(asked, cx, |this, why, cx| {
            this._proving_ahead = None;
            if why.is_none() {
                this.is_proven = true;
                this.get_ahead(cx);
                this.is_proven = false;
            }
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

    pub fn hold_back(&mut self, cx: &mut Context<Self>) {
        if self._held_back.is_some() || self.terminal.is_some() {
            return;
        }
        self._held_back = Some(cx.spawn(async move |this, cx| {
            loop {
                let asked = this.read_with(cx, |this, cx| {
                    let id = this.id.as_ref()?;
                    Some(this.hub.read(cx).may_still_run(id, cx))
                });
                let Ok(Some(asked)) = asked else {
                    break;
                };
                if asked.await != Some(Cannot::NoAnswer) {
                    break;
                }
                cx.background_executor().timer(LOOKS_AGAIN).await;
            }
            this.update(cx, |this, cx| {
                this.release();
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn release(&mut self) {
        self._held_back = None;
        let failed = &mut self.direct.failed;
        failed.take_if(|told| told == Cannot::NoAnswer.told());
    }

    pub fn is_held_back(&self) -> bool {
        self._held_back.is_some() && self.terminal.is_none()
    }

    pub(super) fn open_terminal(
        &mut self,
        launch: Launch,
        cx: &mut Context<Self>,
    ) -> io::Result<Entity<Terminal>> {
        self.fill_note(cx);
        let hub = self.hub.read(cx);
        let folder = self.cwd.as_ref().unwrap_or(&hub.paths.home);
        let agent = self.agent.filter(|_| self.job(cx).is_none());
        let answers = agent.and_then(|agent| hub.answers(agent, folder, &launch));
        let settings = hub.settings.clone();
        let Some(keeper) = hub.keeper.clone().filter(|_| self.is_kept(cx)) else {
            return Terminal::open_after(answers, launch, &settings, cx);
        };
        let (script, noted) = (self.script.clone(), self.noted.clone());
        let terminal = Terminal::open_kept(&keeper, launch, script, noted, answers, &settings, cx)?;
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
            .or_else(|| self.returns.as_ref().map(|back| back.id.clone()));
        match &self.script {
            Some(script) => Some(SavedTab::Script {
                script: Box::new(script.without_values()),
                kept: kept?,
                number: self.noted.number,
            }),
            None if self.program.is_some() => None,
            None if self.agent.is_some() => Some(SavedTab::Agent { kept: kept? }),
            None => Some(SavedTab::Shell {
                cwd: self.folder(cx),
                number: self.noted.number.filter(|_| kept.is_some()),
                opener: self.noted.opener.clone().filter(|_| kept.is_some()),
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
        if self.agent.is_some() {
            self.disconnect(cx);
            if self.id.is_none() {
                return cx.emit(SessionEvent::Finished);
            }
            self.reading = true;
            return cx.emit(SessionEvent::Changed);
        }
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
        let terminal = self.terminal.clone();
        let known = terminal.as_ref().map(|terminal| terminal.read(cx));
        let is_silent = known.map_or(self.is_held_back(), Terminal::is_silent);
        let (told, label, again): (_, _, fn(&Terminal)) = if is_silent {
            ("No response", "Try again", Terminal::ask_again)
        } else if known.is_some_and(Terminal::is_withheld) {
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
                        .on_click(cx.listener(move |this, _, window, cx| match &terminal {
                            Some(terminal) => again(terminal.read(cx)),
                            None => this.once_proven(window, cx, |this, _, _| this.release()),
                        })),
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
            let this = cx.weak_entity();
            return cx.defer(move |cx| Self::in_its_window(&this, cx, Self::stop_held_back));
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

    fn stop_held_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        if hub.awaits_keeper {
            return self.offer_to_stop_all(window, cx);
        }
        let known = self.id.as_ref().and_then(|id| hub.state.running.get(id));
        if let Some(program) = known.filter(|program| program.lives()) {
            crate::system::end_if_it_stays(program.pid);
        }
    }

    fn offer_to_stop_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let own = cx.entity_id();
        let others = every_session(&self.hub, cx)
            .into_iter()
            .filter(|tab| tab.entity_id() != own)
            .filter_map(|tab| {
                let tab = tab.read(cx);
                let runs = tab.lives_on(cx) && tab.is_running(cx);
                (runs || tab.is_held_back()).then(|| tab.title(cx))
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
    use crate::agents::{SessionRecord, Tally, antigravity};
    use crate::keeper::tests::Home;
    use crate::scripts::Script;
    use crate::settings::State;
    use crate::ui::Open;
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

    #[gpui_kit::test]
    fn a_session_comes_back_with_its_unsent_message(cx: &mut TestAppContext) {
        let told = Told::new("back-with-words", cx);
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, _| {
            let draft = "Half a".to_owned();
            hub.state.drafts.insert("gate".to_owned(), draft);
        });
        for (session, draft, words) in [
            (Some("gate"), "", "Half a"),
            (None, "Paint the", "Paint the"),
        ] {
            let back = Back {
                tab: TabNote {
                    agent: Some(Agent::Claude),
                    session: session.map(str::to_owned),
                    draft: draft.to_owned(),
                    reading: true,
                    ..TabNote::default()
                },
                ..Back::default()
            };
            let tab = told
                .cx
                .update(|window, cx| cx.new(|cx| SessionTab::back(hub.clone(), back, window, cx)));
            told.cx.run_until_parked();
            tab.read_with(told.cx, |tab, cx| {
                assert_eq!(tab.id.as_deref(), session);
                assert_eq!(tab.composer.read(cx).text(cx), words);
                assert!(tab.reading);
            });
        }
        drop(hub);
        told.end();
    }

    #[gpui_kit::test]
    fn what_was_typed_last_is_on_disk_once_lattice_leaves(cx: &mut TestAppContext) {
        let told = Told::new("typed-last", cx);
        let state = told
            .hub
            .read_with(told.cx, |hub, _| hub.paths.state.clone());
        told.hub.clone().update(told.cx, |hub, cx| {
            hub.keep_draft("gate", "Half a".to_owned(), cx);
            hub.leave(cx);
        });
        let written = std::fs::read_to_string(&state).unwrap();
        let written = serde_json::from_str::<State>(&written).unwrap();
        assert_eq!(written.drafts["gate"], "Half a");
        told.end();
    }

    #[gpui_kit::test]
    fn an_antigravity_session_that_returned_unnamed_finds_its_conversation(
        cx: &mut TestAppContext,
    ) {
        let told = Told::new("unnamed-antigravity", cx);
        let gemini = told
            .hub
            .read_with(told.cx, |hub, _| hub.paths.home.join(".gemini"));
        let conversations = gemini.join("antigravity-cli").join("conversations");
        std::fs::create_dir_all(&conversations).unwrap();
        let begins = |id: &str| {
            let place = conversations.join(id).with_extension("db");
            std::thread::sleep(Duration::from_millis(30));
            std::fs::write(place, "").unwrap();
            std::thread::sleep(Duration::from_millis(30));
        };
        begins("older");
        let since_ms = crate::ui::now_ms();
        begins("own");
        let folder = gemini.join("one");
        told.hub.clone().update(told.cx, |hub, _| {
            let known = hub.index.sessions[0].clone();
            hub.index.sessions = ["older", "own"]
                .map(|id| SessionRecord {
                    id: id.to_owned(),
                    agent: Agent::Antigravity,
                    cwd: Some(folder.clone()),
                    transcript: antigravity::transcript(&gemini, "antigravity-cli", id),
                    tally: Tally::default(),
                    ..known.clone()
                })
                .into();
        });
        let back = Back {
            tab: TabNote {
                agent: Some(Agent::Antigravity),
                folder: Some(folder),
                since_ms,
                ..TabNote::default()
            },
            ..Back::default()
        };
        let hub = told.hub.clone();
        let tab = told
            .cx
            .update(|window, cx| cx.new(|cx| SessionTab::back(hub, back, window, cx)));
        tab.update(told.cx, |tab, cx| {
            tab.adopt(cx);
            assert_eq!(tab.id.as_deref(), Some("own"));
        });
        drop(tab);
        told.end();
    }
}
