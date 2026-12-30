use super::talk::beside;
use super::{SessionEvent, SessionTab, foot};
use crate::agents::{Agent, launch};
use crate::live::Activity;
use crate::standing::Mark;
use crate::system::{is_running, local_time};
use crate::terminal::Terminal;
use crate::theme::ink;
use crate::ui::parts::{HubExt, Pressed};
use crate::ui::saying::Message;
use crate::ui::standing::drawn_mark;
use crate::ui::{motion, now_ms};
use gpui_kit::*;
use std::time::{Duration, Instant};

const LOOKS: Duration = Duration::from_secs(60);
const LOOKS_AGAIN: Duration = Duration::from_millis(100);
const COMES_UP_WITHIN: Duration = Duration::from_secs(30);
const NEVER_SUMMED_UP: [&str; 2] = ["CLAUDE_CODE_RESUME_THRESHOLD_MINUTES", "525600"];

impl SessionTab {
    pub fn is_asleep(&self, cx: &App) -> bool {
        let hub = self.hub.read(cx);
        self.id.as_ref().is_some_and(|id| hub.is_asleep(id))
    }

    pub fn can_sleep(&self, cx: &App) -> bool {
        let hub = self.hub.read(cx);
        let (Some(id), Some(terminal), Some(agent)) = (&self.id, &self.terminal, self.agent) else {
            return false;
        };
        let terminal = terminal.read(cx);
        let beacon = self.live(cx).and_then(|live| live.beacon.as_ref());
        let is_told = beacon.is_some_and(|beacon| !beacon.queued.is_empty());
        let is_at_rest = matches!(
            hub.turn_of(id, cx),
            Some((Activity::Idle | Activity::Finished, _))
        );
        let runs_a_command =
            agent == Agent::Codex && terminal.last_lines(12).contains("background terminal");
        self.record(cx).is_some_and(launch::can_resume)
            && self.job(cx).is_none()
            && !hub.without_tab.contains_key(id)
            && !self.has_taken_over()
            && !self.is_on_call()
            && is_at_rest
            && terminal.exit_code().is_none()
            && terminal.held().is_none()
            && terminal.has_prompt()
            && terminal.unsent().is_none()
            && terminal.question(agent, false).is_none()
            && self.composer.read(cx).is_empty(cx)
            && hub.waiting_for(id).next().is_none()
            && !hub.is_typing(id, cx)
            && !is_told
            && !runs_a_command
            && !self.still_runs(cx)
            && self.direct.left.is_none_or(|left| left == 0)
    }

    fn is_due(&self, cx: &App) -> bool {
        let hub = self.hub.read(cx);
        let state = self.id.as_ref().and_then(|id| hub.state_of(id));
        let after = hub.settings.sleep_after.ms();
        let has_rested = state.zip(after).is_some_and(|((_, since), after)| {
            now_ms().saturating_sub(since.max(self.seen_ms)) >= after
        });
        has_rested
            && !self.shown
            && self.is_linked()
            && self.direct.left == Some(0)
            && self.can_sleep(cx)
    }

    pub(super) fn rest(&mut self, cx: &mut Context<Self>) {
        self._resting = (self.agent == Some(Agent::Claude)).then(|| {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(LOOKS).await;
                    let looked = this.update(cx, |this, cx| {
                        if this.is_due(cx) {
                            this.sleep(cx);
                        }
                    });
                    if looked.is_err() {
                        break;
                    }
                }
            })
        });
    }

    pub fn sleep(&mut self, cx: &mut Context<Self>) {
        let terminal = self.terminal.clone().zip(self.agent);
        let Some((id, (terminal, agent))) = self.id.clone().zip(terminal) else {
            return;
        };
        if !self.can_sleep(cx) {
            return;
        }
        self.learn_from_terminal(cx);
        self.keep_settings(cx);
        if let Some(kept) = &mut self.direct.returns_with {
            let started = self.picks.clone();
            kept.model = kept.model.take().or(started.model);
            kept.mode = kept.mode.take().or(started.permissions);
        }
        self.hub.update(cx, |hub, cx| hub.put_to_sleep(&id, cx));
        terminal.update(cx, |terminal, cx| {
            terminal.stop(cx);
            terminal.hold(agent, String::new());
        });
        let pid = terminal.read(cx).pid();
        self.direct.ending = pid;
        cx.spawn(async move |this, cx| {
            while pid.is_some_and(is_running) {
                cx.background_executor().timer(LOOKS_AGAIN).await;
            }
            this.update(cx, |this, _| this.direct.ending = None).ok();
        })
        .detach();
        cx.emit(SessionEvent::Changed);
        cx.notify();
    }

    pub fn wake(&mut self, cx: &mut Context<Self>) {
        if self._waking.is_some() || !self.is_asleep(cx) {
            return;
        }
        self.problem = None;
        self._waking = Some(cx.spawn(async move |this, cx| {
            while let Ok(true) = this.read_with(cx, |this, _| this.direct.ending.is_some()) {
                cx.background_executor().timer(LOOKS_AGAIN).await;
            }
            let asked = this.read_with(cx, |this, cx| {
                let id = this.id.as_ref()?;
                Some(this.hub.read(cx).may_still_run(id, cx))
            });
            if let Ok(Some(asked)) = asked
                && let Some(why) = asked.await
            {
                this.update(cx, |this, cx| {
                    this._waking = None;
                    this.hub.fail(why.told(), cx);
                    cx.notify();
                })
                .ok();
                return;
            }
            if in_its_window(&this, cx, Self::start_again) != Some(true) {
                return;
            }
            let since = Instant::now();
            let terminal = loop {
                cx.background_executor().timer(LOOKS_AGAIN).await;
                match this.read_with(cx, |this, cx| this.comes_up(cx)) {
                    Ok(Some((terminal, true))) => break Some(terminal),
                    Ok(Some(_)) if since.elapsed() < COMES_UP_WITHIN => {}
                    _ => break None,
                }
            };
            if let Some(terminal) = terminal {
                let typing = terminal.update(cx, |terminal, cx| terminal.let_go(cx));
                typing.await;
            }
            in_its_window(&this, cx, |this, window, cx| {
                this.is_up(window, cx);
                this.hub.update(cx, |hub, cx| hub.type_held(cx));
            });
        }));
        cx.notify();
    }

    pub(super) fn wakes_to_words(&self, cx: &App) -> bool {
        let mut waiting = self.id.iter().flat_map(|id| self.hub.read(cx).held_for(id));
        let typed = self.terminal.as_ref();
        let typed = typed.and_then(|terminal| terminal.read(cx).held());
        self.is_asleep(cx)
            && (waiting.next().is_some()
                || typed.is_some_and(|typed| !typed.is_empty())
                || !self.composer.read(cx).is_empty(cx))
    }

    fn start_again(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let before = self.terminal.clone();
        let handle = before.as_ref().map(|before| before.focus_handle(cx));
        let is_focused = handle.is_some_and(|handle| handle.is_focused(window));
        let reading = self.reading;
        self.proven(window, cx, Self::launch);
        if let Some(problem) = self.problem.clone() {
            self._waking = None;
            if !self.shown {
                self.hub.fail(problem, cx);
            }
            return false;
        }
        (self.reading, self.awaits) = (reading, None);
        let held = before.and_then(|before| before.update(cx, |before, _| before.take_held()));
        if let Some((terminal, agent)) = self.terminal.as_ref().zip(self.agent) {
            terminal.update(cx, |terminal, _| {
                terminal.hold(agent, held.unwrap_or_default());
            });
        }
        if let Some(id) = &self.id {
            self.hub.update(cx, |hub, cx| hub.wake_up(id, cx));
        }
        if is_focused {
            self.focus(window, cx);
        }
        true
    }

    pub(super) fn comes_up(&self, cx: &App) -> Option<(Entity<Terminal>, bool)> {
        let (terminal, agent) = self.terminal.clone().zip(self.agent)?;
        let now = terminal.read(cx);
        let is_up = now.has_prompt() && now.question(agent, false).is_none();
        let runs = now.exit_code().is_none();
        runs.then_some((terminal, is_up))
    }

    pub(super) fn is_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self._waking = None;
        if let Some(id) = &self.id {
            self.hub.update(cx, |hub, cx| hub.wake_up(id, cx));
        }
        let terminal = self.terminal.as_ref();
        let held =
            terminal.and_then(|terminal| terminal.update(cx, |terminal, _| terminal.take_held()));
        if let Some(held) = held.filter(|held| !held.trim().is_empty()) {
            let held = Message::new(held.trim().replace('\r', "\n"), Vec::new());
            self.put_in_box(vec![held], window, cx);
            self.hub.say("Draft is in the message box", cx);
        }
        cx.notify();
    }

    pub(super) fn asleep_bar(&self, nap: String, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        foot(cx)
            .id("asleep")
            .pressable("Wake session", ink)
            .cursor_pointer()
            .text_color(ink.muted)
            .child(match self._waking {
                Some(_) => motion::working(ink.muted).into_any_element(),
                None => drawn_mark(Mark::Asleep, false, cx),
            })
            .child(div().min_w_0().truncate().child(nap))
            .on_click(cx.listener(|this, _, _, cx| this.wake(cx)))
            .into_any_element()
    }

    pub(super) fn as_before(&self) -> impl Iterator<Item = (String, String)> {
        let account = self.account.as_ref().map(|folder| {
            let folder = folder.to_string_lossy().into_owned();
            ("CLAUDE_CONFIG_DIR".to_owned(), folder)
        });
        let [name, minutes] = NEVER_SUMMED_UP.map(str::to_owned);
        account.into_iter().chain([(name, minutes)])
    }

    pub(super) fn nap(&self, cx: &App) -> Option<String> {
        if self._waking.is_some() {
            let terminal = self.terminal.as_ref()?.read(cx);
            let held = terminal.held().map(str::trim).unwrap_or_default();
            let held = held.replace(['\r', '\n'], " ");
            return Some(beside("Waking", Some(held).filter(|held| !held.is_empty())));
        }
        let since = *self.hub.read(cx).asleep.get(self.id.as_ref()?)?;
        let since = local_time(since);
        Some(format!("Asleep since {since}. Click or type to wake it."))
    }
}

pub(super) fn in_its_window<R>(
    this: &WeakEntity<SessionTab>,
    cx: &mut AsyncApp,
    act: impl FnOnce(&mut SessionTab, &mut Window, &mut Context<SessionTab>) -> R,
) -> Option<R> {
    let window = this.read_with(cx, |this, _| this.window).ok()?;
    cx.update_window(window, |_, window, cx| {
        this.update(cx, |this, cx| act(this, window, cx))
    })
    .ok()?
    .ok()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::agents::steps::Ending;
    use crate::direct::{Event, Status};
    use crate::ui::Hub;
    use crate::ui::saying::tests::{echoing, live};
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::tests::Told;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::fs;
    use std::prelude::v1::test;

    pub fn install_an_agent(told: &mut Told) {
        install_in(&told.hub, told.cx);
    }

    pub fn install_in(hub: &Entity<Hub>, cx: &mut VisualTestContext) {
        let home = hub.read_with(cx, |hub, _| hub.paths.home.clone());
        let bin = home.join(".local").join("bin");
        fs::create_dir_all(&bin).unwrap();
        #[cfg(windows)]
        fs::copy(std::env::var_os("ComSpec").unwrap(), bin.join("claude.exe")).unwrap();
        #[cfg(unix)]
        crate::files::install_program(&bin.join("claude"), "#!/bin/sh\necho '>'\nexec cat\n");
        hub.update(cx, |hub, _| {
            hub.installed = vec![crate::agents::Agent::Claude];
        });
    }

    pub fn show_a_prompt(cx: &mut VisualTestContext, terminal: &Entity<Terminal>, draft: &str) {
        terminal.update(cx, |terminal, cx| {
            let screen = format!("\x1b[?2004h\x1b[2J\x1b[H\u{203a} {draft}");
            terminal.feed(screen.as_bytes(), cx);
        });
    }

    fn wake_up(told: &mut Told, tab: &Entity<SessionTab>) -> Entity<Terminal> {
        told.until(|cx| {
            tab.read_with(cx, |tab, cx| {
                let terminal = tab.terminal.as_ref().unwrap().read(cx);
                !tab.is_asleep(cx) && terminal.last_lines(5).contains('>')
            })
        });
        tab.read_with(told.cx, |tab, _| tab.terminal.clone().unwrap())
    }

    #[gpui_kit::test]
    fn what_still_runs_keeps_the_session_and_the_pc_awake(cx: &mut TestAppContext) {
        let mut told = Told::new("still-runs", cx);
        let hub = told.hub.clone();
        let terminal = told.cx.update(|_, cx| {
            let settings = hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        told.until(|cx| terminal.read_with(cx, |terminal, _| terminal.takes_a_paste()));
        show_a_prompt(told.cx, &terminal, "");
        hub.update(told.cx, |hub, _| hub.settings.keep_awake = true);
        let mut after = |events: &[Event]| {
            wire.say(&mut told, events.iter().cloned());
            let can_sleep = wire.tab.read_with(told.cx, |tab, cx| tab.can_sleep(cx));
            (can_sleep, hub.read_with(told.cx, |hub, _| hub.is_awake))
        };
        let over = Event::Over(Ending::Done);
        let left = |count| Event::Left(Some(count));
        let still = |count| Event::StillRuns(count);
        assert_eq!(after(&[Event::Ready, Event::Began]), (false, true));
        assert_eq!(after(&[left(2), still(1), over]), (false, true));
        assert_eq!(after(&[Event::Ended("b1".to_owned())]), (false, false));
        assert_eq!(after(&[left(0), still(0)]), (true, false));
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn an_idle_session_sleeps_and_wakes_with_what_you_typed_or_sent(cx: &mut TestAppContext) {
        let mut told = Told::new("asleep", cx);
        install_an_agent(&mut told);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        let tab = wire.tab.clone();
        let shows = |told: &mut Told, shown| {
            told.cx.update(|window, cx| {
                tab.update(cx, |tab, cx| tab.show(shown, window, cx));
            });
        };
        let hub = told.hub.clone();
        let is_due = |cx: &mut VisualTestContext| {
            hub.update(cx, |hub, _| {
                hub.links.get_mut("gate").unwrap().since_ms = 1;
            });
            tab.update(cx, |tab, cx| {
                tab.seen_ms = 1;
                tab.is_due(cx)
            })
        };
        let status = Status {
            model: Some("plum-1".to_owned()),
            effort: Some("high".to_owned()),
            mode: Some("plan".to_owned()),
            ..Status::default()
        };
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| {
                tab._terminal = Some(cx.subscribe_in(&terminal, window, SessionTab::heard));
                tab.reading = false;
            });
        });
        shows(&mut told, false);
        told.until(|cx| terminal.read_with(cx, |terminal, _| terminal.takes_a_paste()));
        terminal.read_with(told.cx, |terminal, _| terminal.write(b"lantern\r"));
        told.until(|cx| {
            let screen = terminal.read_with(cx, |terminal, _| terminal.screen_text());
            screen.matches("lantern").count() == 2
        });
        show_a_prompt(told.cx, &terminal, "");
        wire.say(
            &mut told,
            [
                Event::Session("gate".to_owned()),
                Event::Ready,
                Event::Status(status),
            ],
        );
        assert!(!is_due(told.cx));
        wire.say(&mut told, [Event::Left(Some(1))]);
        assert!(!is_due(told.cx));
        wire.say(&mut told, [Event::Left(Some(0))]);
        told.until(|cx| {
            show_a_prompt(cx, &terminal, "");
            is_due(cx)
        });
        assert!(is_due(told.cx));
        show_a_prompt(told.cx, &terminal, "Oil");
        assert!(!is_due(told.cx));
        shows(&mut told, true);
        show_a_prompt(told.cx, &terminal, "");
        assert!(!is_due(told.cx));

        told.until(|cx| {
            show_a_prompt(cx, &terminal, "");
            tab.read_with(cx, |tab, cx| tab.can_sleep(cx))
        });
        tab.update(told.cx, |tab, cx| {
            assert!(tab.can_sleep(cx));
            tab.sleep(cx);
        });
        told.until(|cx| tab.read_with(cx, |tab, _| tab.direct.ending.is_none()));
        tab.read_with(told.cx, |tab, cx| {
            assert!(tab.is_asleep(cx) && !tab.is_running(cx));
            assert!(tab.nap(cx).unwrap().starts_with("Asleep since "));
        });
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.focus(window, cx)));
        told.cx.simulate_keystrokes("p l u m enter p");
        let woken = wake_up(&mut told, &tab);
        told.cx.simulate_keystrokes("e a r");
        woken.read_with(told.cx, |terminal, _| {
            assert_eq!(terminal.held(), Some("plum\rpear"));
            let args = terminal.args().join(" ");
            assert!(args.starts_with("--resume gate"), "{args}");
            for kept in ["--model plum-1", "--effort high", "--permission-mode plan"] {
                assert!(args.contains(kept), "{args}");
            }
        });
        show_a_prompt(told.cx, &woken, "");
        told.until(|cx| {
            woken.read_with(cx, |terminal, _| {
                let text = terminal.screen_text();
                terminal.held().is_none() && text.find("plum") < text.rfind("pear")
            })
        });

        let is_idle = |cx: &mut VisualTestContext, terminal: &Entity<Terminal>| {
            hub.update(cx, |hub, _| {
                hub.live.sessions = vec![live("gate", Activity::Idle, now_ms())];
            });
            show_a_prompt(cx, terminal, "");
        };
        told.until(|cx| {
            is_idle(cx, &woken);
            tab.update(cx, |tab, cx| {
                tab.sleep(cx);
                tab.is_asleep(cx)
            })
        });
        hub.update(told.cx, |hub, cx| {
            assert_eq!(hub.say_to("gate", "Oil the hinge".to_owned(), cx), Ok(true));
        });
        let woken = wake_up(&mut told, &tab);
        told.until(|cx| {
            let text = woken.read_with(cx, |terminal, _| terminal.screen_text());
            let is_sent = text.contains("Oil the hinge");
            if !is_sent {
                is_idle(cx, &woken);
            }
            is_sent
        });
        hub.read_with(told.cx, |hub, _| {
            assert!(hub.waiting_for("gate").next().is_none());
        });
        woken.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, tab, terminal, woken, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn a_sleeping_conversation_wakes_to_the_first_key_and_not_to_the_focus(
        cx: &mut TestAppContext,
    ) {
        let mut told = Told::new("first-key-asleep", cx);
        install_an_agent(&mut told);
        let hub = told.hub.clone();
        let tab = told.cx.update(|window, cx| {
            hub.update(cx, |hub, cx| hub.put_to_sleep("gate", cx));
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| {
                tab.show(true, window, cx);
                tab.focus(window, cx);
                assert!(tab.composer.read(cx).is_focused(window, cx));
            });
        });
        told.cx.run_until_parked();
        let wakes = |told: &mut Told| {
            tab.read_with(told.cx, |tab, cx| {
                (tab.is_asleep(cx), tab._waking.is_some())
            })
        };
        assert_eq!(wakes(&mut told), (true, false));
        told.cx.update(|window, cx| {
            let focus = tab.read(cx).focus.clone();
            window.focus(&focus, cx);
        });
        told.cx.simulate_keystrokes("p");
        tab.read_with(told.cx, |tab, cx| {
            assert_eq!(tab.composer.read(cx).text(cx), "p");
        });
        assert!(wakes(&mut told).1);
        told.until(|cx| tab.read_with(cx, |tab, _| tab.terminal.is_some()));
        let terminal = tab.read_with(told.cx, |tab, _| tab.terminal.clone().unwrap());
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        told.cx.run_until_parked();
        drop((terminal, tab, hub));
        told.end();
    }
}
