use super::SessionTab;
use super::sleep::in_its_window;
use crate::ui::parts::HubExt;
use crate::ui::saying::{COMMAND_ENDS, Message, landing, type_into};
use gpui_kit::*;
use std::time::{Duration, Instant};

const LOOKS_AGAIN: Duration = Duration::from_millis(200);
const COMES_UP_WITHIN: Duration = Duration::from_secs(10);

impl SessionTab {
    pub(super) fn is_coming_up(&self) -> bool {
        self._coming_up.is_some()
    }

    pub(super) fn is_slow_to_start(&self) -> bool {
        let starting = self._coming_up.as_ref();
        starting.is_some_and(|(since, _)| since.elapsed() >= COMES_UP_WITHIN)
    }

    pub(super) fn come_up(&mut self, cx: &mut Context<Self>) {
        if self._waking.is_some() {
            return;
        }
        let prompt = self.prompt.clone().filter(|_| self.id.is_none());
        if let Some(prompt) = prompt.filter(|prompt| !prompt.starts_with('/')) {
            self.show_sent(prompt);
        }
        self.is_turned = false;
        let looking = cx.spawn(async move |this, cx| {
            let mut wait = Some(LOOKS_AGAIN);
            while let Some(time) = wait {
                cx.background_executor().timer(time).await;
                wait = in_its_window(&this, cx, Self::look_whether_it_is_up).flatten();
            }
        });
        self._coming_up = Some((Instant::now(), looking));
    }

    fn look_whether_it_is_up(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Duration> {
        let Some((terminal, is_up)) = self.comes_up(cx) else {
            self._coming_up = None;
            return None;
        };
        self.look_at_terminal(cx);
        if !is_up {
            let asks = self.asks_in_terminal(cx);
            if let Some((since, _)) = self._coming_up.as_mut().filter(|_| asks) {
                *since = Instant::now();
            }
            if self.is_slow_to_start() {
                cx.notify();
            }
            return Some(LOOKS_AGAIN);
        }
        let next = self.next_unsent();
        if next.is_some() && self.awaits.take().is_some() {
            self.show_by_itself(true, window, cx);
        }
        let is_over = next
            .as_ref()
            .is_none_or(|(message, is_last)| *is_last && message.pictures.is_empty());
        let lands = next.as_ref().map(|(message, _)| landing(message));
        if is_over {
            self._coming_up = None;
        }
        if let Some((message, _)) = next {
            if message.is_comment() {
                self.queue_comment(message, cx);
            } else {
                match type_into(&terminal, &message, cx) {
                    Ok(()) => {
                        self.show_said(&message);
                        self.show_what_opens(&message.text, window, cx);
                    }
                    Err(problem) => {
                        self.put_in_box(vec![message], window, cx);
                        self.hub.fail(problem, cx);
                    }
                }
            }
        }
        cx.notify();
        lands.filter(|_| !is_over).map(|lands| lands + COMMAND_ENDS)
    }

    pub(super) fn say_once_up(
        &mut self,
        message: Message,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.keep_unsent(message);
        self.clear_box(window, cx);
        self.list.set_follow_mode(FollowMode::Tail);
        cx.notify();
    }

    pub(super) fn show_why_it_ended(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was_coming_up = self._coming_up.take().is_some();
        if was_coming_up && !self.is_turned && self.reading {
            self.show_by_itself(false, window, cx);
        }
    }

    pub(super) fn show_by_itself(
        &mut self,
        reading: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let terminal = self.terminal.as_ref();
        let is_focused = self.composer.read(cx).is_focused(window, cx)
            || terminal.is_some_and(|terminal| terminal.focus_handle(cx).is_focused(window));
        self.reading = reading;
        self.be_in_front(cx);
        if is_focused {
            self.focus(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::Agent;
    use crate::agents::background::{Job, State};
    use crate::direct::{Event, Offer, Offers};
    use crate::live::{Activity, Live, live_session};
    use crate::terminal::Terminal;
    use crate::ui::linked::tests::ended;
    use crate::ui::saying::tests::{echoing, live};
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::sleep::tests::{install_an_agent, show_a_prompt};
    use crate::ui::session::tests::Told;
    use beacon_core::session::Session;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::fs;
    use std::prelude::v1::test;

    fn opened(told: &mut Told, conversation_first: bool) -> Entity<SessionTab> {
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, _| {
            hub.settings.conversation_first = conversation_first;
        });
        let folder = hub.read_with(told.cx, |hub, _| hub.paths.home.clone());
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::start(hub, Agent::Claude, folder, None, window, cx))
        });
        told.show(&tab);
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| {
                tab.show(true, window, cx);
                assert_eq!(tab.problem, None);
                tab.focus(window, cx);
            });
        });
        tab
    }

    fn terminal_of(told: &mut Told, tab: &Entity<SessionTab>) -> Entity<Terminal> {
        let terminal = tab.read_with(told.cx, |tab, _| tab.terminal.clone().unwrap());
        told.until(|cx| terminal.read_with(cx, |terminal, _| terminal.last_lines(5).contains('>')));
        terminal
    }

    fn send(told: &mut Told, tab: &Entity<SessionTab>, text: &str) {
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| {
                tab.composer
                    .update(cx, |composer, cx| composer.write(text, window, cx));
                tab.send(false, window, cx);
            });
        });
        told.cx.run_until_parked();
    }

    fn end(told: Told, tab: Entity<SessionTab>, terminal: Entity<Terminal>) {
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        told.cx.run_until_parked();
        drop((tab, terminal));
        told.end();
    }

    #[gpui_kit::test]
    fn a_new_session_opens_in_the_view_you_chose(cx: &mut TestAppContext) {
        let mut told = Told::new("opens-in", cx);
        install_an_agent(&mut told);
        for conversation_first in [false, true] {
            let tab = opened(&mut told, conversation_first);
            let state = |told: &mut Told| {
                told.cx.update(|window, cx| {
                    let tab = tab.read(cx);
                    let in_box = tab.composer.read(cx).is_focused(window, cx);
                    (tab.reading, tab.takes_messages(cx), in_box)
                })
            };
            let chosen = (conversation_first, conversation_first, conversation_first);
            assert_eq!(state(&mut told), chosen);
            told.cx.update(|window, cx| {
                tab.update(cx, |tab, cx| {
                    tab.turn(window, cx);
                    tab.show(false, window, cx);
                    tab.show(true, window, cx);
                });
            });
            let other = !conversation_first;
            assert_eq!(state(&mut told), (other, other, other));
            let terminal = terminal_of(&mut told, &tab);
            terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
            told.cx.run_until_parked();
            assert_eq!(tab.read_with(told.cx, |tab, _| tab.reading), other);
        }
        told.end();
    }

    fn listed(told: &mut Told) -> Vec<String> {
        told.cx.run_until_parked();
        told.hub.read_with(told.cx, |hub, _| {
            let sessions = hub.live.sessions.iter();
            sessions.map(|session| session.id.clone()).collect()
        })
    }

    fn hears(told: &mut Told, sessions: &[&str]) -> Vec<String> {
        let sessions = sessions.iter().map(|id| live(id, Activity::Idle, 1));
        let next = Live {
            sessions: sessions.collect(),
            ..Live::default()
        };
        told.hub
            .update(told.cx, |hub, cx| hub.hear(next.clone(), cx));
        listed(told)
    }

    #[gpui_kit::test]
    fn a_session_without_a_message_is_the_one_in_its_tab(cx: &mut TestAppContext) {
        let mut told = Told::new("unnamed", cx);
        install_an_agent(&mut told);
        let tab = opened(&mut told, false);
        let terminal = terminal_of(&mut told, &tab);
        let sessions = told.hub.read_with(told.cx, |hub, _| {
            hub.paths.home.join(".claude").join("sessions")
        });
        let pid = terminal
            .read_with(told.cx, |terminal, _| terminal.pid())
            .unwrap();
        fs::create_dir_all(&sessions).unwrap();
        fs::write(
            sessions.join(format!("{pid}.json")),
            format!(r#"{{"pid":{pid},"sessionId":"fresh"}}"#),
        )
        .unwrap();
        assert_eq!(hears(&mut told, &["beside", "fresh"]), ["beside"]);
        assert_eq!(hears(&mut told, &["beside", "fresh"]), ["beside"]);
        assert_eq!(tab.read_with(told.cx, |tab, _| tab.id.clone()), None);

        terminal.update(told.cx, |terminal, _| terminal.sent = true);
        hears(&mut told, &["beside", "fresh"]);
        let named = tab.read_with(told.cx, |tab, _| tab.id.clone());
        assert_eq!(named.as_deref(), Some("fresh"));
        assert_eq!(hears(&mut told, &["beside", "fresh"]), ["beside", "fresh"]);
        end(told, tab, terminal);
    }

    #[gpui_kit::test]
    fn a_tab_whose_agent_has_not_started_takes_no_other_session(cx: &mut TestAppContext) {
        let mut told = Told::new("not-started", cx);
        install_an_agent(&mut told);
        let hub = told.hub.clone();
        let folder = hub.update(told.cx, |hub, _| {
            hub.settings.trust_folders = true;
            let home = &hub.paths.home;
            fs::write(home.join(".claude.json"), r#"{"projects":{}}"#).unwrap();
            home.join("orchard")
        });
        fs::create_dir_all(&folder).unwrap();
        let tab = told.cx.update(|window, cx| {
            let folder = folder.clone();
            cx.new(|cx| SessionTab::start(hub.clone(), Agent::Claude, folder, None, window, cx))
        });
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.show(true, window, cx)));
        let terminal = tab.read_with(told.cx, |tab, _| tab.terminal.clone().unwrap());
        terminal.update(told.cx, |terminal, _| {
            assert_eq!(terminal.pid(), None);
            terminal.sent = true;
        });
        hub.update(told.cx, |hub, cx| {
            let mut other = live("other", Activity::Working, 1);
            other.cwd = Some(folder);
            let next = Live {
                sessions: vec![other],
                ..Live::default()
            };
            hub.hear(next, cx);
        });
        assert_eq!(tab.read_with(told.cx, |tab, _| tab.id.clone()), None);
        drop(hub);
        end(told, tab, terminal);
    }

    #[gpui_kit::test]
    fn a_tab_that_went_on_in_another_session_is_one_agent(cx: &mut TestAppContext) {
        let mut told = Told::new("went-on", cx);
        install_an_agent(&mut told);
        let hub = told.hub.clone();
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.resume(window, cx)));
        let terminal = terminal_of(&mut told, &tab);
        let pid = terminal.read_with(told.cx, |terminal, _| terminal.pid());
        let mut listed_beside = |now: &str| {
            hub.update(told.cx, |hub, cx| {
                let sessions = hub.paths.home.join(".claude").join("sessions");
                fs::create_dir_all(&sessions).unwrap();
                fs::write(
                    sessions.join(format!("{}.json", pid.unwrap())),
                    format!(r#"{{"pid":{},"sessionId":"{now}"}}"#, pid.unwrap()),
                )
                .unwrap();
                let known = [("before", pid), ("beside", pid.map(|pid| pid + 1))];
                let known = known.map(|(id, pid)| {
                    let mut session = Session::new(id, 1);
                    (session.limited, session.claude_pid) = (true, pid);
                    live_session(&session, None)
                });
                hub.links.insert("gate".to_owned(), ended());
                let next = Live {
                    sessions: known.into(),
                    ..Live::default()
                };
                hub.hear(next, cx);
                let sessions = hub.live.sessions.iter();
                let mut listed = sessions
                    .map(|session| session.id.clone())
                    .collect::<Vec<_>>();
                listed.sort();
                listed
            })
        };
        assert_eq!(listed_beside("gate"), ["beside", "gate"]);
        assert_eq!(listed_beside("before"), ["before", "beside", "gate"]);
        drop(hub);
        end(told, tab, terminal);
    }

    #[gpui_kit::test]
    fn a_session_heard_of_twice_is_one_agent(cx: &mut TestAppContext) {
        let mut told = Told::new("heard-twice", cx);
        assert_eq!(hears(&mut told, &["one", "one", "two"]), ["one", "two"]);
        told.end();
    }

    #[gpui_kit::test]
    fn a_background_session_that_is_cleared_keeps_its_tab(cx: &mut TestAppContext) {
        let mut told = Told::new("cleared-job", cx);
        install_an_agent(&mut told);
        let hub = told.hub.clone();
        let now = |session: &str, told: &mut Told| {
            hub.update(told.cx, |hub, cx| {
                hub.jobs = vec![Job {
                    id: "0a1b2c3d".to_owned(),
                    session_id: session.to_owned(),
                    name: "Oil the gate".to_owned(),
                    cwd: hub.paths.home.clone(),
                    state: State::Working,
                    detail: None,
                    running: true,
                    updated_ms: 1,
                    written_ms: 0,
                    transcript: None,
                    account: None,
                }];
                cx.notify();
            });
            told.cx.run_until_parked();
        };
        now("before", &mut told);
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "before".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.resume(window, cx)));
        let terminal = terminal_of(&mut told, &tab);
        now("after", &mut told);
        tab.read_with(told.cx, |tab, cx| {
            assert_eq!(tab.id.as_deref(), Some("after"));
            assert_eq!(tab.title(cx), "Oil the gate");
        });
        assert!(hub.read_with(told.cx, |hub, cx| hub.runs_here("after", cx)));
        drop(hub);
        end(told, tab, terminal);
    }

    #[gpui_kit::test]
    fn a_past_conversation_takes_the_first_key_in_its_box(cx: &mut TestAppContext) {
        let mut told = Told::new("first-key", cx);
        install_an_agent(&mut told);
        let hub = told.hub.clone();
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| {
                tab.show(true, window, cx);
                assert!(!tab.takes_messages(cx) && tab.can_go_on(cx));
                tab.focus(window, cx);
                assert!(tab.composer.read(cx).is_focused(window, cx));
            });
        });
        told.cx.simulate_input("Oil the gates");
        let press = |told: &mut Told, keys: &str| {
            told.cx.update(|window, cx| {
                let focus = tab.read(cx).focus.clone();
                window.focus(&focus, cx);
            });
            told.cx.run_until_parked();
            told.cx.simulate_keystrokes(keys);
            told.cx.run_until_parked();
            tab.read_with(told.cx, |tab, cx| {
                let composer = tab.composer.read(cx);
                (composer.text(cx), composer.is_choosing())
            })
        };
        assert_eq!(press(&mut told, "backspace").0, "Oil the gate");
        told.cx.update(|window, cx| {
            let composer = tab.read(cx).composer.clone();
            composer.update(cx, |composer, cx| {
                composer.clear(window, cx);
                let clear = Offer {
                    key: "clear".to_owned(),
                    name: "clear".to_owned(),
                    about: String::new(),
                    opens_terminal: false,
                };
                composer.know(
                    Offers {
                        commands: Some(vec![clear]),
                        ..Offers::default()
                    },
                    cx,
                );
            });
        });
        assert_eq!(press(&mut told, "/"), ("/".to_owned(), true));
        assert_eq!(press(&mut told, "backspace"), (String::new(), false));
        assert_eq!(press(&mut told, "@"), ("@".to_owned(), true));
        assert_eq!(press(&mut told, "backspace"), (String::new(), false));
        assert!(tab.read_with(told.cx, |tab, _| tab.terminal.is_none()));
        press(&mut told, "o");
        press(&mut told, "enter");
        tab.read_with(told.cx, |tab, _| {
            assert!(tab.terminal.is_some() && tab.reading);
            assert_eq!(tab.said().said().last().map(String::as_str), Some("o"));
        });
        let terminal = tab.read_with(told.cx, |tab, _| tab.terminal.clone().unwrap());
        drop(hub);
        end(told, tab, terminal);
    }

    #[gpui_kit::test]
    fn a_session_you_continue_or_start_with_a_prompt_opens_in_the_view_you_chose(
        cx: &mut TestAppContext,
    ) {
        let mut told = Told::new("goes-on-in", cx);
        install_an_agent(&mut told);
        let hub = told.hub.clone();
        let folder = hub.read_with(told.cx, |hub, _| hub.paths.home.clone());
        for (conversation_first, continued) in
            [(false, false), (false, true), (true, false), (true, true)]
        {
            hub.update(told.cx, |hub, _| {
                hub.settings.conversation_first = conversation_first;
            });
            let (own, folder) = (hub.clone(), folder.clone());
            let tab = told.cx.update(|window, cx| {
                cx.new(|cx| {
                    if continued {
                        return SessionTab::past(own, "gate".to_owned(), window, cx);
                    }
                    let mut tab = SessionTab::start(own, Agent::Claude, folder, None, window, cx);
                    tab.prompt = Some("Oil the hinge".to_owned());
                    tab
                })
            });
            told.show(&tab);
            told.cx.update(|window, cx| {
                tab.update(cx, |tab, cx| {
                    tab.show(true, window, cx);
                    if continued {
                        tab.resume(window, cx);
                    }
                    assert_eq!(tab.problem, None);
                    assert_eq!(
                        (tab.reading, tab.takes_messages(cx)),
                        (conversation_first, conversation_first)
                    );
                    if !continued {
                        assert_eq!(tab.said().said(), ["Oil the hinge"]);
                    }
                });
            });
            let terminal = tab.read_with(told.cx, |tab, _| tab.terminal.clone().unwrap());
            terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
            told.cx.run_until_parked();
            tab.read_with(told.cx, |tab, cx| {
                assert!(tab.composer.read(cx).is_empty(cx));
            });
        }
        drop(hub);
        told.end();
    }

    #[gpui_kit::test]
    fn what_you_send_before_the_agent_is_up_arrives_once(cx: &mut TestAppContext) {
        let mut told = Told::new("sent-early", cx);
        install_an_agent(&mut told);
        let tab = opened(&mut told, true);
        send(&mut told, &tab, "Oil the hinge");
        tab.read_with(told.cx, |tab, cx| {
            assert!(tab.composer.read(cx).is_empty(cx));
            assert_eq!(tab.said().said(), ["Oil the hinge"]);
        });
        let terminal = terminal_of(&mut told, &tab);
        let times = |terminal: &Terminal| terminal.last_lines(30).matches("Oil the hinge").count();
        let once = if cfg!(windows) { 1 } else { 2 };
        let asks = "\x1b[?2004h\x1b[2J\x1b[H\u{2500}\u{2500}\u{2500}\r\n Trust this folder?\r\n\r\n \u{276f} No, exit\r\n   Yes, I trust it\r\n\r\n enter to confirm \u{b7} esc to cancel";
        told.until(|cx| {
            terminal.update(cx, |terminal, cx| terminal.feed(asks.as_bytes(), cx));
            tab.read_with(cx, |tab, cx| {
                tab.asks_in_terminal(cx) && tab.direct.question.is_some()
            })
        });
        assert_eq!(
            terminal.read_with(told.cx, |terminal, _| times(terminal)),
            0
        );
        tab.read_with(told.cx, |tab, _| assert!(tab.reading && tab.is_coming_up()));
        show_a_prompt(told.cx, &terminal, "");
        told.until(|cx| terminal.read_with(cx, |terminal, _| times(terminal) == once));
        tab.read_with(told.cx, |tab, _| {
            assert!(!tab.is_coming_up());
            assert_eq!(tab.said().said(), ["Oil the hinge"]);
        });
        for _ in 0..10 {
            told.cx.executor().advance_clock(COMMAND_ENDS);
            told.cx.run_until_parked();
        }
        assert_eq!(
            terminal.read_with(told.cx, |terminal, _| times(terminal)),
            once
        );
        end(told, tab, terminal);
    }

    #[gpui_kit::test]
    fn a_message_waits_until_the_pictures_before_it_have_landed(cx: &mut TestAppContext) {
        let mut told = Told::new("sent-with-pictures", cx);
        install_an_agent(&mut told);
        let tab = opened(&mut told, true);
        let pictures = ["a.pdf", "b.pdf", "c.pdf"].map(std::path::PathBuf::from);
        tab.update(told.cx, |tab, cx| {
            tab.composer
                .update(cx, |composer, cx| composer.attach(&pictures, cx));
        });
        send(&mut told, &tab, "Oil the hinge");
        send(&mut told, &tab, "Paint the gate");
        let terminal = terminal_of(&mut told, &tab);
        show_a_prompt(told.cx, &terminal, "");
        let said = |cx: &mut VisualTestContext| {
            terminal.read_with(cx, |terminal, _| terminal.last_lines(30))
        };
        let has_oil = std::cell::Cell::new(false);
        told.until(|cx| {
            let said = said(cx);
            let (oil, paint) = (said.find("Oil the hinge"), said.find("Paint the gate"));
            assert!(paint.is_none() || has_oil.get() || oil.is_some_and(|oil| Some(oil) < paint));
            has_oil.set(has_oil.get() || oil.is_some());
            show_a_prompt(cx, &terminal, "");
            paint.is_some()
        });
        end(told, tab, terminal);
    }

    #[gpui_kit::test]
    fn a_command_with_pictures_is_waited_for_and_its_terminal_stays(cx: &mut TestAppContext) {
        let mut told = Told::new("command-with-pictures", cx);
        install_an_agent(&mut told);
        let tab = opened(&mut told, true);
        let pictures = ["a.pdf", "b.pdf", "c.pdf"].map(std::path::PathBuf::from);
        tab.update(told.cx, |tab, cx| {
            tab.composer
                .update(cx, |composer, cx| composer.attach(&pictures, cx));
        });
        send(&mut told, &tab, "/model");
        let terminal = terminal_of(&mut told, &tab);
        told.until(|cx| {
            show_a_prompt(cx, &terminal, "");
            tab.read_with(cx, |tab, _| !tab.reading)
        });
        assert!(tab.read_with(told.cx, |tab, _| tab.is_coming_up()));
        told.until(|cx| {
            show_a_prompt(cx, &terminal, "");
            tab.read_with(cx, |tab, _| !tab.is_coming_up())
        });
        assert!(tab.read_with(told.cx, |tab, _| !tab.reading && tab.awaits.is_some()));
        end(told, tab, terminal);
    }

    #[gpui_kit::test]
    fn pictures_go_along_with_a_message_to_a_past_session(cx: &mut TestAppContext) {
        let mut told = Told::new("past-pictures", cx);
        install_an_agent(&mut told);
        let hub = told.hub.clone();
        let picture = std::path::PathBuf::from("plum.pdf");
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| {
                tab.show(true, window, cx);
                assert!(tab.can_go_on(cx));
                tab.composer
                    .update(cx, |composer, cx| composer.attach(&[picture], cx));
            });
        });
        send(&mut told, &tab, "Oil the hinge");
        tab.read_with(told.cx, |tab, cx| {
            assert!(tab.reading && tab.composer.read(cx).is_empty(cx));
            assert_eq!(
                tab.said().said().last().map(String::as_str),
                Some("Oil the hinge")
            );
        });
        let terminal = tab.read_with(told.cx, |tab, _| tab.terminal.clone().unwrap());
        let (has_picture, has_words) = (std::cell::Cell::new(false), std::cell::Cell::new(false));
        told.until(|cx| {
            let said = terminal.read_with(cx, |terminal, _| terminal.last_lines(30));
            has_picture.set(has_picture.get() || said.contains("plum.pdf"));
            has_words.set(has_words.get() || said.contains("Oil the hinge"));
            show_a_prompt(cx, &terminal, "");
            has_picture.get() && has_words.get()
        });
        drop(hub);
        end(told, tab, terminal);
    }

    #[gpui_kit::test]
    fn a_slow_start_offers_the_terminal_and_leaves_you_typing(cx: &mut TestAppContext) {
        let mut told = Told::new("slow-start", cx);
        install_an_agent(&mut told);
        let tab = opened(&mut told, true);
        let terminal = terminal_of(&mut told, &tab);
        let is_typing = |told: &mut Told, text: &str| {
            told.cx.update(|window, cx| {
                let tab = tab.read(cx);
                let composer = tab.composer.read(cx);
                assert!(tab.reading && composer.is_focused(window, cx));
                assert_eq!(composer.text(cx), text);
            });
        };
        send(&mut told, &tab, "Open the gate");
        told.cx.simulate_input("Oil the");
        assert!(!tab.read_with(told.cx, |tab, _| tab.is_slow_to_start()));
        tab.update(told.cx, |tab, _| {
            let since = &mut tab._coming_up.as_mut().unwrap().0;
            *since = Instant::now().checked_sub(COMES_UP_WITHIN).unwrap();
        });
        for _ in 0..5 {
            told.cx.executor().advance_clock(LOOKS_AGAIN);
            told.cx.run_until_parked();
        }
        assert!(tab.read_with(told.cx, |tab, _| tab.is_slow_to_start()));
        is_typing(&mut told, "Oil the");
        told.cx.simulate_input(" hinge");
        is_typing(&mut told, "Oil the hinge");
        let screen = terminal.read_with(told.cx, |terminal, _| terminal.screen_text());
        assert!(!screen.contains("Oil") && !screen.contains("hinge"));
        told.until(|cx| {
            show_a_prompt(cx, &terminal, "");
            tab.read_with(cx, |tab, _| !tab.is_coming_up())
        });
        assert!(!tab.read_with(told.cx, |tab, _| tab.is_slow_to_start()));
        is_typing(&mut told, "Oil the hinge");
        told.until(|cx| {
            let screen = terminal.read_with(cx, |terminal, _| terminal.screen_text());
            screen.contains("Open the gate") && !screen.contains("Oil")
        });
        end(told, tab, terminal);
    }

    #[gpui_kit::test]
    fn an_agent_that_ends_as_it_starts_shows_why_and_gives_your_words_back(
        cx: &mut TestAppContext,
    ) {
        let mut told = Told::new("ends-early", cx);
        install_an_agent(&mut told);
        let tab = opened(&mut told, true);
        let terminal = terminal_of(&mut told, &tab);
        send(&mut told, &tab, "Oil the hinge");
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        told.cx.run_until_parked();
        tab.read_with(told.cx, |tab, cx| {
            assert!(!tab.reading && !tab.is_coming_up());
            assert_eq!(tab.composer.read(cx).text(cx), "Oil the hinge");
            assert!(tab.said().entries.is_empty());
        });
        told.cx.simulate_input("lost");
        tab.read_with(told.cx, |tab, cx| {
            assert_eq!(tab.composer.read(cx).text(cx), "Oil the hinge");
            assert!(!terminal.read(cx).screen_text().contains("lost"));
        });
        end(told, tab, terminal);
    }

    #[gpui_kit::test]
    fn a_command_with_a_menu_shows_the_terminal_without_a_second_box(cx: &mut TestAppContext) {
        let mut told = Told::new("one-box", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        told.until(|cx| terminal.read_with(cx, |terminal, _| terminal.takes_a_paste()));
        wire.say(&mut told, [Event::Ready]);
        wire.send(&mut told, "/config");
        wire.tab.read_with(told.cx, |tab, cx| {
            assert!(!tab.reading && !tab.takes_messages(cx) && tab.situation(cx).is_none());
        });
        wire.say(&mut told, [Event::Began]);
        wire.tab.read_with(told.cx, |tab, cx| {
            assert!(tab.reading && tab.takes_messages(cx));
        });
        let tab = wire.tab.clone();
        drop(wire);
        end(told, tab, terminal);
    }
}
