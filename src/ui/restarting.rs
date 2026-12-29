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

#[derive(Clone, PartialEq)]
pub struct Asking {
    pub tab: EntityId,
    pub session: Option<String>,
    pub title: String,
}

#[derive(Default)]
pub struct Restarting {
    pub waits: bool,
    pub closes: bool,
    pub asks: Option<Vec<Asking>>,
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

fn held_by(tab: &SessionTab, closes: bool, cx: &App) -> Option<Holds> {
    if !closes && tab.lives_on(cx) {
        return tab.is_on_call().then_some(Holds::Call);
    }
    let holds = tab.holds(cx).filter(|holds| match holds {
        Holds::Asks { since_ms } => closes || now_ms() < since_ms + WAITS_FOR_AN_ANSWER,
        Holds::Call | Holds::You => !closes,
        _ => true,
    });
    holds.or_else(|| tab.may_still_run(cx).filter(|_| closes))
}

impl Restarting {
    pub fn closing(tabs: &[Entity<SessionTab>], cx: &App) -> Self {
        let held = tabs.iter().filter_map(|tab| {
            let tab = tab.read(cx);
            Some((held_by(tab, true, cx)?, tab.title(cx)))
        });
        Self {
            closes: true,
            held: held.collect(),
            ..Self::default()
        }
    }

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

    fn downloads(&self) -> usize {
        self.count(|holds| match holds {
            Holds::Downloads(count) => count,
            _ => 0,
        })
    }

    fn is_on_call(&self) -> bool {
        self.held.iter().any(|(holds, _)| *holds == Holds::Call)
    }

    pub fn is_at_work(&self) -> bool {
        self.held.iter().any(|(holds, _)| *holds != Holds::You)
    }

    pub fn is_counting(&self) -> bool {
        self.left.is_some()
    }

    pub fn says(&self) -> Option<String> {
        let (now, later) = match self.closes {
            true => ("Closing", "Closes when idle"),
            false => ("Restarting", "Restarts when idle"),
        };
        if let Some(left) = self.left {
            return Some(format!("{now} in {left}s"));
        }
        let (working, asking, tasks) = (self.working(), self.asking(), self.tasks());
        let (commands, waking) = (self.commands(), self.waking());
        let downloads = self.downloads();
        let is_unsaved = self.held.iter().any(|(holds, _)| *holds == Holds::Unsaved);
        let sums = [
            (working > 0).then(|| format!("{} working", plural(working, "agent"))),
            (asking > 0).then(|| format!("{asking} {} you", verb(asking, "needs", "need"))),
            (tasks > 0).then(|| format!("{} running", plural(tasks, "task"))),
            (commands > 0).then(|| format!("{} running", plural(commands, "command"))),
            (waking > 0).then(|| format!("{} scheduled", plural(waking, "agent"))),
            (downloads > 0).then(|| format!("{} running", plural(downloads, "download"))),
            is_unsaved.then(|| "unsaved changes".to_owned()),
            self.is_on_call().then(|| "you are on a call".to_owned()),
        ];
        let sums = sums.into_iter().flatten().collect::<Vec<_>>();
        self.waits.then(|| match &sums[..] {
            [] => later.to_owned(),
            sums => format!("{later} · {}", sums.join(", ")),
        })
    }

    pub fn names(&self) -> Option<String> {
        let names = self.held.iter().map(|(_, name)| name.as_str());
        let names = names.collect::<Vec<_>>().join("\n");
        (!names.is_empty()).then_some(names)
    }

    fn still_working(&self) -> Option<String> {
        let working = self.working();
        (working > 0).then(|| {
            format!(
                "{} {} still working.",
                plural(working, "agent"),
                verb(working, "is", "are")
            )
        })
    }

    fn still_running(&self) -> Option<String> {
        let (tasks, commands) = (self.tasks(), self.commands());
        let running = [(tasks, "task"), (commands, "command")];
        let running = running.into_iter().filter(|(count, _)| *count > 0);
        let running = running.map(|(count, one)| plural(count, one));
        (tasks + commands > 0).then(|| {
            format!(
                "{} {} still running.",
                running.collect::<Vec<_>>().join(" and "),
                verb(tasks + commands, "is", "are")
            )
        })
    }

    fn still_scheduled(&self) -> Option<String> {
        let waking = self.waking();
        (waking > 0).then(|| {
            format!(
                "{} {} scheduled to continue.",
                plural(waking, "agent"),
                verb(waking, "is", "are")
            )
        })
    }

    fn still_asking(&self) -> Option<String> {
        let asking = self.asking();
        (asking > 0).then(|| {
            format!(
                "{} {} waiting for your answer.",
                plural(asking, "agent"),
                verb(asking, "is", "are")
            )
        })
    }

    pub fn still(&self) -> Option<String> {
        let said = [
            self.still_working(),
            self.still_running(),
            self.still_scheduled(),
            self.still_asking(),
        ];
        let said = said.into_iter().flatten().collect::<Vec<_>>();
        (!said.is_empty()).then(|| said.join(" "))
    }

    pub fn stops(&self) -> Option<String> {
        if self.waits {
            return None;
        }
        let it = |count| verb(count, "it", "them");
        let first = if let Some(working) = self.still_working() {
            Some(format!(
                "{working} Running commands and helper agents will stop. Interrupted sessions resume after the restart."
            ))
        } else if let Some(running) = self.still_running() {
            let stopped = it(self.tasks() + self.commands());
            Some(format!("{running} Restarting stops {stopped}."))
        } else {
            let scheduled = self.still_scheduled();
            scheduled.map(|told| format!("{told} Restarting cancels {}.", it(self.waking())))
        };
        let on_call = "You are on a call. Restarting ends it.".to_owned();
        let on_call = self.is_on_call().then_some(on_call);
        let said = first.into_iter().chain(self.still_asking()).chain(on_call);
        let said = said.collect::<Vec<_>>();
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
    let Restarting { waits, closes, .. } = hub.read(cx).restarting;
    let mut held = Vec::new();
    let mut asks = Vec::new();
    let mut is_unsent = false;
    let mut watched = Vec::new();
    let mut again = None;
    for tab in every_session(hub, cx) {
        let seen = tab.read(cx);
        is_unsent |= seen.loses_notes(cx);
        let Some(holds) = held_by(seen, closes, cx) else {
            continue;
        };
        if let Holds::Asks { since_ms } = holds {
            if closes {
                asks.push(Asking {
                    tab: tab.entity_id(),
                    session: seen.id.clone(),
                    title: seen.title(cx),
                });
            } else {
                let until = since_ms + WAITS_FOR_AN_ANSWER;
                let left = Duration::from_millis(until.saturating_sub(now_ms()));
                again = again.min(Some(left)).or(Some(left));
            }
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
        let is_installing = this.update.is_installing();
        let mut is_unsaved = !this.unsaved.is_empty() || is_unsent;
        let (mut downloads, mut has_dialog) = (0, false);
        let mut is_here = typed.is_some_and(|typed| typed.elapsed() < RESTS);
        for screen in this.screens.all().to_vec() {
            let seen = screen.window.update(cx, |_, window, cx| {
                screen.workspace.update(cx, |workspace, cx| {
                    workspace.waits_for_you(RESTS, window, cx)
                })
            });
            if let Ok(Ok(seen)) = seen {
                is_unsaved |= seen.has_unsaved || closes && seen.has_unsaved_files;
                has_dialog |= seen.has_dialog;
                downloads += seen.downloads;
                is_here |= seen.is_in_a_page;
                watched.extend(seen.watched);
            }
        }
        if is_here {
            again = again.min(Some(RESTS)).or(Some(RESTS));
        }
        if closes {
            let left = [
                (downloads > 0).then_some((Holds::Downloads(downloads), "Download")),
                is_unsaved.then_some((Holds::Unsaved, "Unsaved changes")),
                is_installing.then_some((Holds::You, "An update is being put in place")),
                is_here.then_some((Holds::You, "You're using Lattice")),
            ];
            let left = left.into_iter().flatten();
            held.extend(left.map(|(holds, name)| (holds, name.to_owned())));
        } else if is_unsaved || downloads > 0 || has_dialog || is_here {
            held.push((Holds::You, "You're using Lattice".to_owned()));
        }
    }
    hub.update(cx, |hub, cx| {
        let asks = closes.then_some(asks);
        if hub.restarting.asks != asks {
            hub.restarting.asks = asks;
            cx.notify();
        }
        hub.found_held(held, watched, again, cx);
    });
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
            self.update.shown |= !this.closes;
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
                    return cx.update(move |cx| {
                        hub.update(cx, |hub, cx| {
                            if hub.restarting.closes {
                                return cx.emit(HubEvent::Close);
                            }
                            hub.stop_waiting(cx);
                            cx.emit(HubEvent::Restart);
                        });
                    });
                }
            }
        })
    }

    pub(super) fn restart_when_idle(&mut self, cx: &mut Context<Self>) {
        self.wait_for_rest(false, cx);
    }

    pub(super) fn close_when_idle(&mut self, cx: &mut Context<Self>) {
        self.wait_for_rest(true, cx);
    }

    fn wait_for_rest(&mut self, closes: bool, cx: &mut Context<Self>) {
        self.stop_waiting(cx);
        self.restarting.closes = closes;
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

type Does = Rc<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

pub fn ask(
    title: &'static str,
    reason: String,
    (now, at_once): (&'static str, Does),
    (idle, when_idle): (&'static str, Does),
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let (this, first) = (cx.entity(), cx.focus_handle());
    let focus = first.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let choice = |label: &'static str, does: &Does| {
            let (this, does) = (this.clone(), does.clone());
            Button::new(label)
                .small()
                .label(label)
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    this.update(cx, |this, cx| does(this, window, cx));
                })
        };
        dialog.title(title).child(reason.clone()).footer(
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
                .child(choice(now, &at_once))
                .child(choice(idle, &when_idle).primary().track_focus(&focus)),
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
        assert_eq!(
            held(false, &[Holds::Call]).stops().unwrap(),
            "You are on a call. Restarting ends it."
        );
        assert_eq!(held(false, &[]).stops(), None);
        assert_eq!(held(true, &many).stops(), None);
        assert!(!held(false, &[Holds::You]).is_at_work());
    }
}
