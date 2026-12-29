use super::SessionTab;
use crate::agents::Agent;
use crate::live::Activity;
use gpui_kit::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Holds {
    Working,
    Asks { since_ms: u64 },
    Tasks(usize),
    Wakes,
    Command,
    Downloads(usize),
    Unsaved,
    Call,
    You,
}

impl SessionTab {
    pub fn holds(&self, cx: &App) -> Option<Holds> {
        let is_written = self.id.is_none() && !self.composer.read(cx).is_empty(cx);
        let yours = is_written.then_some(Holds::You);
        if !self.is_running(cx) || self.job(cx).is_some() {
            return yours;
        }
        let terminal = self.terminal.as_ref().map(|terminal| terminal.read(cx));
        let Some(agent) = self.agent else {
            let runs = |terminal: &&crate::terminal::Terminal| {
                self.program.is_some() || !terminal.can_run() && terminal.is_busy()
            };
            return terminal.filter(runs).map(|_| Holds::Command).or(yours);
        };
        let hub = self.hub.read(cx);
        let id = self.id.as_ref();
        let has_more = id.is_some_and(|id| hub.held_for(id).next().is_some());
        let is_starting = self._waking.is_some() || self.is_coming_up() || self.direct.is_moving();
        let turn = self.turn_state(cx).or(self.direct.seems);
        let waits = turn == Some(Activity::Waiting);
        let working = match turn {
            _ if is_starting => Some(Holds::Working),
            Some(Activity::NeedsYou) => {
                let state = id.and_then(|id| hub.state_of(id));
                let since_ms = state.map_or(self.seen_ms, |(_, since)| since);
                Some(Holds::Asks { since_ms })
            }
            Some(Activity::Working | Activity::Stalled) => Some(Holds::Working),
            _ if has_more || self.works(cx) => Some(Holds::Working),
            _ => None,
        };
        let has_draft = terminal
            .and_then(|terminal| terminal.unsent())
            .is_some_and(|unsent| !unsent.is_plain);
        let in_codex = terminal.filter(|_| agent == Agent::Codex);
        let in_codex = in_codex
            .is_some_and(|terminal| terminal.last_lines(12).contains("background terminal"));
        let tasks = self.count_running(cx).max(usize::from(in_codex));
        let wakes = self.direct.left.is_some_and(|left| left > tasks as u64);
        working
            .or((tasks > 0).then_some(Holds::Tasks(tasks)))
            .or(wakes.then_some(Holds::Wakes))
            .or(waits.then_some(Holds::Tasks(1)))
            .or(self.is_on_call().then_some(Holds::Call))
            .or(has_draft.then_some(Holds::You))
            .or(yours)
    }

    pub fn may_still_run(&self, cx: &App) -> Option<Holds> {
        if !self.is_running(cx) || self.is_linked() || self.job(cx).is_some() {
            return None;
        }
        let terminal = self.terminal.as_ref()?.read(cx);
        match self.agent {
            None if terminal.is_in_wsl() => None,
            None => terminal.is_busy().then_some(Holds::Command),
            Some(Agent::Claude) if self.id.is_none() => {
                (terminal.typed || self.prompt.is_some()).then_some(Holds::Working)
            }
            Some(_) => None,
        }
    }

    pub fn terminal_that_runs(&self) -> Option<&Entity<crate::terminal::Terminal>> {
        self.terminal.as_ref().filter(|_| self.agent.is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::steps::Ending;
    use crate::direct::Event;
    use crate::terminal::Terminal;
    use crate::ui::saying::tests::echoing;
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::sleep::tests::show_a_prompt;
    use crate::ui::session::tests::Told;
    use crate::ui::{HubEvent, now_ms};
    use gpui_kit::TestAppContext;
    use std::cell::Cell;
    use std::prelude::v1::test;
    use std::rc::Rc;
    use std::time::Duration;

    #[gpui_kit::test]
    fn lattice_restarts_by_itself_once_no_agent_works_or_waits(cx: &mut TestAppContext) {
        let mut told = Told::new("restarts-when-idle", cx);
        let hub = told.hub.clone();
        let terminal = told.cx.update(|_, cx| {
            let settings = hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        told.until(|cx| terminal.read_with(cx, |terminal, _| terminal.takes_a_paste()));
        show_a_prompt(told.cx, &terminal, "");
        let restarts = Rc::<Cell<usize>>::default();
        let heard = restarts.clone();
        let _listening = told.cx.update(|_, cx| {
            cx.subscribe(&hub, move |_, event, _| {
                if let HubEvent::Restart = event {
                    heard.set(heard.get() + 1);
                }
            })
        });
        hub.update(told.cx, |hub, cx| {
            hub.without_tab.insert("gate".to_owned(), wire.tab.clone());
            hub.restart_when_idle(cx);
        });
        let after = |told: &mut Told, seconds, events: Vec<Event>| {
            wire.say(told, events);
            for _ in 0..seconds {
                told.cx.executor().advance_clock(Duration::from_secs(1));
                told.cx.run_until_parked();
            }
            hub.read_with(told.cx, |hub, _| hub.restarting.says())
        };
        let waits = |sums: &str| Some(format!("Restarts when idle{sums}"));
        let over = || Event::Over(Ending::Done);
        let working = after(&mut told, 2, vec![Event::Ready, Event::Began]);
        assert_eq!(working, waits(" · 1 agent working"));
        let left = vec![Event::Left(Some(3)), Event::StillRuns(2), over()];
        assert_eq!(after(&mut told, 2, left), waits(" · 2 tasks running"));
        let left = vec![Event::StillRuns(0), Event::Left(Some(1))];
        assert_eq!(after(&mut told, 2, left), waits(" · 1 agent scheduled"));

        let quiet = || vec![Event::Left(Some(0)), Event::StillRuns(0)];
        let counting = after(&mut told, 1, quiet()).unwrap();
        assert!(counting.starts_with("Restarting in "), "{counting}");
        let working = after(&mut told, 2, vec![Event::Began]);
        assert_eq!(working, waits(" · 1 agent working"));

        hub.update(told.cx, |hub, cx| hub.stop_waiting(cx));
        let rests = [quiet(), vec![over()]].concat();
        assert_eq!(after(&mut told, 9, rests), None);
        assert_eq!(restarts.get(), 0);
        hub.update(told.cx, |hub, cx| hub.restart_when_idle(cx));
        assert_eq!(after(&mut told, 9, Vec::new()), None);
        assert_eq!(restarts.get(), 1);

        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        hub.update(told.cx, |hub, _| hub.without_tab.clear());
        drop((wire, terminal, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn an_open_question_holds_a_restart_for_five_minutes(cx: &mut TestAppContext) {
        let mut told = Told::new("asks-for-five", cx);
        let hub = told.hub.clone();
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        let mut says = |minutes: u64| {
            hub.update(told.cx, |hub, cx| {
                hub.without_tab.insert("gate".to_owned(), wire.tab.clone());
                let since = now_ms() - minutes * 60_000;
                let link = hub.links.get_mut("gate").unwrap();
                (link.activity, link.since_ms) = (Activity::NeedsYou, since);
                hub.hear(hub.live.clone(), cx);
                hub.stop_waiting(cx);
                hub.restart_when_idle(cx);
            });
            told.cx.run_until_parked();
            hub.read_with(told.cx, |hub, _| hub.restarting.says().unwrap())
        };
        assert_eq!(says(4), "Restarts when idle · 1 needs you");
        assert_eq!(says(6), "Restarting in 5s");
        hub.update(told.cx, |hub, _| hub.without_tab.clear());
        drop((wire, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn a_first_turn_holds_a_restart_before_its_session_is_known(cx: &mut TestAppContext) {
        let mut told = Told::new("unknown-holds", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready, Event::Began]);
        wire.tab.update(told.cx, |tab, cx| {
            let id = tab.id.take();
            assert_eq!(tab.holds(cx), Some(Holds::Working));
            tab.id = id;
        });
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn a_question_counts_before_the_messages_that_wait_for_its_turn(cx: &mut TestAppContext) {
        let mut told = Told::new("asks-first", cx);
        let hub = told.hub.clone();
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready, Event::Began]);
        let holds = |told: &mut Told, activity| {
            hub.update(told.cx, |hub, cx| {
                hub.links.get_mut("gate").unwrap().activity = activity;
                hub.hear(hub.live.clone(), cx);
            });
            hub.update(told.cx, |hub, cx| {
                hub.say_to("gate", "Then the post".to_owned(), cx).unwrap();
            });
            wire.tab.read_with(told.cx, |tab, cx| tab.holds(cx))
        };
        assert_eq!(holds(&mut told, Activity::Working), Some(Holds::Working));
        let asks = holds(&mut told, Activity::NeedsYou);
        assert!(matches!(asks, Some(Holds::Asks { .. })));
        drop((wire, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn closing_knows_of_a_first_turn_that_nothing_tells_of_yet(cx: &mut TestAppContext) {
        let mut told = Told::new("untold", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        wire.tab.update(told.cx, |tab, cx| {
            let (id, link) = (tab.id.take(), tab.direct.link.take());
            terminal.update(cx, |terminal, _| terminal.typed = false);
            assert_eq!(tab.may_still_run(cx), None);
            terminal.update(cx, |terminal, _| terminal.typed = true);
            assert_eq!(tab.may_still_run(cx), Some(Holds::Working));
            tab.id = id;
            assert_eq!(tab.may_still_run(cx), None);
            tab.direct.link = link;
        });
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal));
        told.end();
    }

    #[gpui_kit::test]
    fn unsent_words_without_a_session_hold_a_restart(cx: &mut TestAppContext) {
        let mut told = Told::new("unsent-holds", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| {
                tab.composer
                    .update(cx, |composer, cx| composer.write("Half a", window, cx));
                assert_eq!(tab.holds(cx), None);
                let id = tab.id.take();
                assert_eq!(tab.holds(cx), Some(Holds::You));
                tab.id = id;
            });
        });
        drop(wire);
        told.end();
    }
}
