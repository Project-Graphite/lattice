use super::parts::{after, plural};
use super::session::{Holds, SessionTab};
use super::workspace::Workspace;
use super::{Hub, HubEvent, now_ms};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Sizable, WindowExt, h_flex};
use gpui_kit::*;
use std::rc::Rc;
use std::time::{Duration, Instant};

const TOGETHER: Duration = Duration::from_secs(1);
const RESTS: Duration = Duration::from_secs(10);
const WAITS_FOR_AN_ANSWER: u64 = 5 * 60 * 1000;
const COUNTS_FROM: u8 = 5;

#[derive(Default)]
pub struct Restarting {
    pub waits: bool,
    left: Option<u8>,
    held: Vec<(Holds, String)>,
    typed: Option<Instant>,
    watched: Vec<Subscription>,
    _typing: Option<Subscription>,
    _noticing: Option<Subscription>,
    _looking: Option<Task<()>>,
    _again: Option<Task<()>>,
    _counting: Option<Task<()>>,
}

fn verb(count: usize, one: &'static str, more: &'static str) -> &'static str {
    if count == 1 { one } else { more }
}

impl Restarting {
    fn count(&self, of: fn(Holds) -> usize) -> usize {
        self.held.iter().map(|(holds, _)| of(*holds)).sum()
    }

    fn working(&self) -> usize {
        self.count(|holds| usize::from(holds == Holds::Working))
    }

    fn asking(&self) -> usize {
        self.count(|holds| usize::from(matches!(holds, Holds::Asks { .. })))
    }

    fn tasks(&self) -> usize {
        self.count(|holds| match holds {
            Holds::Tasks(count) => count,
            _ => 0,
        })
    }

    fn commands(&self) -> usize {
        self.count(|holds| usize::from(holds == Holds::Command))
    }

    fn waking(&self) -> usize {
        self.count(|holds| usize::from(holds == Holds::Wakes))
    }

    pub fn is_at_work(&self) -> bool {
        self.held.iter().any(|(holds, _)| *holds != Holds::You)
    }

    pub fn is_counting(&self) -> bool {
        self.left.is_some()
    }

    pub fn says(&self) -> Option<String> {
        if let Some(left) = self.left {
            return Some(format!("Restarting in {left}s"));
        }
        let (working, asking, tasks) = (self.working(), self.asking(), self.tasks());
        let (commands, waking) = (self.commands(), self.waking());
        let sums = [
            (working > 0).then(|| format!("{} working", plural(working, "agent"))),
            (asking > 0).then(|| format!("{asking} {} you", verb(asking, "needs", "need"))),
            (tasks > 0).then(|| format!("{} running", plural(tasks, "task"))),
            (commands > 0).then(|| format!("{} running", plural(commands, "command"))),
            (waking > 0).then(|| format!("{} scheduled", plural(waking, "agent"))),
        ];
        let sums = sums.into_iter().flatten().collect::<Vec<_>>();
        self.waits.then(|| match &sums[..] {
            [] => "Restarts when idle".to_owned(),
            sums => format!("Restarts when idle · {}", sums.join(", ")),
        })
    }

    pub fn names(&self) -> Option<String> {
        let names = self.held.iter().map(|(_, name)| name.as_str());
        let names = names.collect::<Vec<_>>().join("\n");
        (!names.is_empty()).then_some(names)
    }

    pub fn stops(&self) -> Option<String> {
        if self.waits {
            return None;
        }
        let (working, asking) = (self.working(), self.asking());
        let (tasks, commands, waking) = (self.tasks(), self.commands(), self.waking());
        let first = if working > 0 {
            Some(format!(
                "{} {} still working. Running commands and helper agents will stop. Interrupted sessions resume after the restart.",
                plural(working, "agent"),
                verb(working, "is", "are")
            ))
        } else if tasks + commands > 0 {
            let running = [(tasks, "task"), (commands, "command")];
            let running = running.into_iter().filter(|(count, _)| *count > 0);
            let running = running.map(|(count, one)| plural(count, one));
            Some(format!(
                "{} {} still running. Restarting stops {}.",
                running.collect::<Vec<_>>().join(" and "),
                verb(tasks + commands, "is", "are"),
                verb(tasks + commands, "it", "them")
            ))
        } else {
            (waking > 0).then(|| {
                format!(
                    "{} {} scheduled to continue. Restarting cancels {}.",
                    plural(waking, "agent"),
                    verb(waking, "is", "are"),
                    verb(waking, "it", "them")
                )
            })
        };
        let asked = (asking > 0).then(|| {
            format!(
                "{} {} waiting for your answer.",
                plural(asking, "agent"),
                verb(asking, "is", "are")
            )
        });
        let said = first.into_iter().chain(asked).collect::<Vec<_>>();
        (!said.is_empty()).then(|| said.join(" "))
    }
}

pub fn every_session(hub: &Entity<Hub>, cx: &App) -> Vec<Entity<SessionTab>> {
    let hub = hub.read(cx);
    let screens = hub.screens.all().iter();
    let workspaces = screens.filter_map(|screen| screen.workspace.upgrade());
    workspaces
        .flat_map(|workspace| workspace.read(cx).sessions().collect::<Vec<_>>())
        .chain(hub.without_tab.values().cloned())
        .collect()
}

pub fn looks_again<T: 'static>(
    entity: &Entity<T>,
    hub: &Entity<Hub>,
    cx: &mut App,
) -> Subscription {
    let hub = hub.downgrade();
    cx.observe(entity, move |_, cx| {
        hub.update(cx, |hub, cx| hub.look_soon(cx)).ok();
    })
}

fn look(hub: &Entity<Hub>, cx: &mut App) {
    let waits = hub.read(cx).restarting.waits;
    let now = now_ms();
    let mut held = Vec::new();
    let mut watched = Vec::new();
    let mut again = None;
    for tab in every_session(hub, cx) {
        let seen = tab.read(cx);
        let holds = seen.holds(cx).filter(|holds| match holds {
            Holds::Asks { since_ms } => now < since_ms + WAITS_FOR_AN_ANSWER,
            _ => true,
        });
        let Some(holds) = holds else {
            continue;
        };
        if let Holds::Asks { since_ms } = holds {
            let left = Duration::from_millis(since_ms + WAITS_FOR_AN_ANSWER - now);
            again = again.min(Some(left)).or(Some(left));
        }
        held.push((holds, seen.title(cx)));
        if waits && holds != Holds::Working {
            let terminal = seen.terminal_that_runs().cloned();
            watched.push(looks_again(&tab, hub, cx));
            watched.extend(terminal.map(|terminal| looks_again(&terminal, hub, cx)));
        }
    }
    if waits {
        let this = hub.read(cx);
        let typed = this.restarting.typed;
        let mut is_yours = !this.unsaved.is_empty();
        let mut is_here = typed.is_some_and(|typed| typed.elapsed() < RESTS);
        for screen in this.screens.all().to_vec() {
            let seen = screen.window.update(cx, |_, window, cx| {
                screen.workspace.update(cx, |workspace, cx| {
                    workspace.waits_for_you(RESTS, window, cx)
                })
            });
            if let Ok(Ok(seen)) = seen {
                is_yours |= seen.has_unsaved;
                is_here |= seen.is_in_a_page;
                watched.extend(seen.watched);
            }
        }
        if is_here {
            again = again.min(Some(RESTS)).or(Some(RESTS));
        }
        if is_yours || is_here {
            held.push((Holds::You, "You're using Lattice".to_owned()));
        }
    }
    hub.update(cx, |hub, cx| hub.found_held(held, watched, again, cx));
}

impl Hub {
    pub(super) fn watch_for_rest(&mut self, cx: &mut Context<Self>) {
        self.restarting._noticing = Some(cx.observe_self(|this, cx| this.look_soon(cx)));
    }

    pub(super) fn look_soon(&mut self, cx: &mut Context<Self>) {
        let is_needed = self.restarting.waits || self.update.is_installed();
        if !is_needed || self.restarting._looking.is_some() {
            return;
        }
        let waited = cx.background_executor().timer(TOGETHER);
        self.restarting._looking = Some(after(waited, cx, |this, (), cx| {
            this.restarting._looking = None;
            this.look_now(cx);
        }));
    }

    fn look_now(&self, cx: &mut Context<Self>) {
        let hub = cx.entity();
        cx.defer(move |cx| look(&hub, cx));
    }

    fn found_held(
        &mut self,
        held: Vec<(Holds, String)>,
        watched: Vec<Subscription>,
        again: Option<Duration>,
        cx: &mut Context<Self>,
    ) {
        let is_quiet = held.is_empty();
        let this = &mut self.restarting;
        this.watched = watched;
        this._again = again.filter(|_| this.waits).map(|again| {
            let waited = cx.background_executor().timer(again);
            after(waited, cx, |this, (), cx| this.look_now(cx))
        });
        let mut is_new = std::mem::replace(&mut this.held, held) != this.held;
        if this.waits && is_quiet && this.left.is_none() {
            this.left = Some(COUNTS_FROM);
            this._counting = Some(Self::count_down(cx));
            self.update.shown = true;
            is_new = true;
        } else if !is_quiet && this.left.take().is_some() {
            this._counting = None;
            is_new = true;
        }
        if is_new {
            cx.notify();
        }
    }

    fn count_down(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let Some(hub) = this.upgrade() else {
                    return;
                };
                let is_due = cx.update(|cx| {
                    look(&hub, cx);
                    hub.update(cx, |hub, cx| {
                        let left = hub.restarting.left.map(|left| left.saturating_sub(1));
                        hub.restarting.left = left;
                        cx.notify();
                        left == Some(0)
                    })
                });
                if is_due {
                    hub.update(cx, |hub, cx| {
                        hub.stop_waiting(cx);
                        cx.emit(HubEvent::Restart);
                    });
                    return;
                }
            }
        })
    }

    pub(super) fn restart_when_idle(&mut self, cx: &mut Context<Self>) {
        self.restarting.waits = true;
        let hub = cx.weak_entity();
        self.restarting._typing = Some(cx.intercept_keystrokes(move |_, _, cx| {
            hub.update(cx, |hub, _| hub.restarting.typed = Some(Instant::now()))
                .ok();
        }));
        self.look_now(cx);
        cx.notify();
    }

    pub(super) fn stop_waiting(&mut self, cx: &mut Context<Self>) {
        self.restarting = Restarting {
            held: std::mem::take(&mut self.restarting.held),
            _noticing: self.restarting._noticing.take(),
            ..Restarting::default()
        };
        cx.notify();
    }

    pub(super) fn restart_now(&mut self, cx: &mut Context<Self>) {
        let hub = cx.entity();
        cx.defer(move |cx| {
            look(&hub, cx);
            hub.update(cx, |_, cx| cx.emit(HubEvent::Restart));
        });
    }
}

pub fn ask(
    hub: Entity<Hub>,
    reason: String,
    then: impl Fn(&mut Workspace, &mut Context<Workspace>) + 'static,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let (this, first) = (cx.entity(), cx.focus_handle());
    let (then, focus) = (Rc::new(then), first.clone());
    let when_idle = Rc::new(move |window: &mut Window, cx: &mut App| {
        window.close_dialog(cx);
        hub.update(cx, |hub, cx| hub.restart_when_idle(cx));
    });
    window.open_dialog(cx, move |dialog, _, _| {
        let (this, then) = (this.clone(), then.clone());
        let when_idle = when_idle.clone();
        dialog.title("Restart now?").child(reason.clone()).footer(
            h_flex()
                .w_full()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("stay")
                        .small()
                        .label("Cancel")
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .child(
                    Button::new("restart-now")
                        .small()
                        .label("Restart now")
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            this.update(cx, |this, cx| then(this, cx));
                        }),
                )
                .child(
                    Button::new("restart-when-idle")
                        .small()
                        .primary()
                        .label("Restart when idle")
                        .track_focus(&focus)
                        .on_click(move |_, window, cx| when_idle(window, cx)),
                ),
        )
    });
    first.focus(window, cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    fn held(waits: bool, holds: &[Holds]) -> Restarting {
        let held = holds
            .iter()
            .map(|holds| (*holds, "Mend the gate".to_owned()));
        Restarting {
            waits,
            held: held.collect(),
            ..Restarting::default()
        }
    }

    #[test]
    fn the_wait_says_for_whom_and_the_question_says_what_stops() {
        let asks = Holds::Asks { since_ms: 1 };
        let many = [Holds::Working, Holds::Working, Holds::Command, asks];
        assert_eq!(
            held(true, &many).says().unwrap(),
            "Restarts when idle · 2 agents working, 1 needs you, 1 command running"
        );
        assert_eq!(
            held(true, &[Holds::You]).says().unwrap(),
            "Restarts when idle"
        );
        assert_eq!(held(false, &many).says(), None);
        assert_eq!(
            held(false, &many[..2]).stops().unwrap(),
            "2 agents are still working. Running commands and helper agents will stop. Interrupted sessions resume after the restart."
        );
        assert_eq!(
            held(false, &[Holds::Command, Holds::Command])
                .stops()
                .unwrap(),
            "2 commands are still running. Restarting stops them."
        );
        assert_eq!(
            held(false, &[Holds::Tasks(1), asks]).stops().unwrap(),
            "1 task is still running. Restarting stops it. 1 agent is waiting for your answer."
        );
        assert_eq!(held(false, &[]).stops(), None);
        assert_eq!(held(true, &many).stops(), None);
        assert!(!held(false, &[Holds::You]).is_at_work());
    }
}
