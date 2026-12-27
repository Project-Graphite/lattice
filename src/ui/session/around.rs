use super::SessionTab;
use crate::agents::Agent;
use crate::agents::transcript::Entry;
use crate::direct::{Command, Sandbox};
use crate::theme::ink;
use crate::ui::parts::{HubExt, small_button};
use crate::ui::saying::Message;
use crate::ui::{Open, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::*;

const REMOTE: &str = "remote-control";

impl SessionTab {
    fn knows(&self, command: &str) -> Option<bool> {
        let known = self.direct.offers.commands.as_ref()?;
        Some(known.iter().any(|known| known.key == command))
    }

    fn order(&mut self, command: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        cx.notify();
        let takes_over = self.reading && self.can_take_over(cx);
        if self.reading && !self.look_before(takes_over, window, cx) {
            return false;
        }
        let message = Message {
            takes_over,
            ..Message::new(format!("/{command}"), Vec::new())
        };
        let told = self.id.as_ref().map(|id| {
            self.hub
                .update(cx, |hub, cx| hub.send_to(id, message, cx).map(drop))
        });
        match told {
            Some(Err(problem)) => {
                self.hub.fail(problem, cx);
                false
            }
            told => told.is_some(),
        }
    }

    pub(super) fn compact(&self, cx: &mut Context<Self>) -> Option<Button> {
        let is_known = match self.agent {
            Some(Agent::Claude) => self.id.is_some(),
            _ => self.knows("compact") == Some(true),
        };
        (is_known && self.takes_messages(cx)).then(|| {
            small_button("compact", "Compact")
                .tooltip("Summarises what was said so far to make room for more")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.direct.glance = None;
                    this.order("compact", window, cx);
                }))
        })
    }

    pub fn can_go_remote(&self, cx: &App) -> bool {
        self.agent == Some(Agent::Claude)
            && self.terminal.is_some()
            && self.is_running(cx)
            && self.knows(REMOTE) != Some(false)
    }

    pub fn go_remote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.id.clone() {
            self.hub.open(Open::Session(id), cx);
        }
        if self.order(REMOTE, window, cx) && self.reading {
            self.turn(window, cx);
        }
    }

    fn was_cut_short(&self, cx: &App) -> bool {
        let last = self.conversation.entries.last();
        let id = self.id.as_ref();
        last.is_some_and(|last| !matches!(last, Entry::Reply(_)))
            && id.is_some_and(|id| self.hub.read(cx).was_cut_short(id))
            && self.can_go_on(cx)
    }

    fn forget_cut(&self, cx: &mut Context<Self>) {
        if let Some(id) = &self.id {
            self.hub.update(cx, |hub, cx| hub.forget_cut(id, cx));
        }
    }

    fn pick_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_cut(cx);
        let written = self.composer.read(cx).message(cx);
        let message = Message {
            takes_over: self.can_take_over(cx),
            ..Message::new("Go on where you stopped".to_owned(), Vec::new())
        };
        self.go_on(message, window, cx);
        if self.composer.read(cx).is_empty(cx) {
            self.put_in_box(vec![written], window, cx);
        }
    }

    fn hide(&self, id: impl Into<ElementId>, words: &str, cx: &mut Context<Self>) -> Button {
        let words = words.to_owned();
        tool(id, IconName::Close, "Hide this").on_click(cx.listener(move |this, _, _, cx| {
            this.hub.update(cx, |hub, cx| {
                hub.state.hidden_notices.insert(words.clone());
                hub.save_state(cx);
                cx.notify();
            });
        }))
    }

    pub(super) fn around(&self, cx: &mut Context<Self>) -> Vec<Div> {
        let ink = ink(cx);
        let mut rows = Vec::new();
        if self.was_cut_short(cx) {
            let agent = self.agent.map_or("the agent", Agent::name);
            let words = format!("Lattice closed while {agent} was at work here");
            rows.push(
                self.bar("cut", IconName::CirclePause, ink.muted, words)
                    .child(
                        Button::new("pick-up")
                            .label("Go on")
                            .on_click(cx.listener(|this, _, window, cx| this.pick_up(window, cx))),
                    )
                    .child(
                        tool("leave-it", IconName::Close, "Leave it")
                            .on_click(cx.listener(|this, _, _, cx| this.forget_cut(cx))),
                    ),
            );
        }
        let hub = self.hub.read(cx);
        let is_shown = |words: &String| !hub.state.hidden_notices.contains(words);
        let notices = self.direct.notices.iter().map(|(words, _)| words);
        let notices = notices.filter(|words| is_shown(words));
        let notices = notices.cloned().collect::<Vec<_>>();
        let sandbox = self
            .direct
            .sandbox
            .filter(|_| self.has_taken_over() && self.direct.now().mode.as_deref() != Some("skip"));
        let sandbox = sandbox.map(|sandbox| {
            let words = match sandbox {
                Sandbox::Missing => {
                    "The sandbox that keeps Codex inside your folder is not set up on this PC"
                }
                Sandbox::Outdated => {
                    "The sandbox that keeps Codex inside your folder needs an update"
                }
                Sandbox::SettingUp => "Codex sets up its sandbox. This can take a few minutes",
            };
            (sandbox, words.to_owned())
        });
        let sandbox = sandbox.filter(|(_, words)| is_shown(words));
        rows.extend(notices.into_iter().enumerate().map(|(at, words)| {
            let hide = self.hide(("hide-notice", at), &words, cx);
            self.bar(("notice", at), IconName::Info, ink.muted, words)
                .child(hide)
        }));
        rows.extend(sandbox.map(|(sandbox, words)| {
            let set_up = |id, label, as_admin| {
                Button::new(id)
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, _| {
                        this.tell_agent(Command::SetUpSandbox { as_admin });
                    }))
            };
            let ways = (sandbox != Sandbox::SettingUp).then(|| {
                [
                    set_up("as-admin", "Set up as administrator", true),
                    set_up("as-you", "Without administrator rights", false).ghost(),
                ]
            });
            let hide = self.hide("hide-sandbox", &words, cx);
            self.bar("sandbox", IconName::ShieldAlert, ink.muted, words)
                .children(ways.into_iter().flatten())
                .child(hide)
        }));
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::steps::Ending;
    use crate::direct::{Event, Offer, Offers, Status, Until};
    use crate::live::Activity;
    use crate::terminal::Terminal;
    use crate::ui::HubEvent;
    use crate::ui::saying::tests::{echoing, live};
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use serde_json::json;
    use std::cell::RefCell;
    use std::fs;
    use std::prelude::v1::test;
    use std::rc::Rc;

    fn rows(wire: &Wire, told: &mut Told) -> usize {
        wire.tab.update(told.cx, |tab, cx| tab.around(cx).len())
    }

    #[gpui_kit::test]
    fn a_notice_is_told_once_and_stays_away_once_hidden(cx: &mut TestAppContext) {
        let mut told = Told::new("notices", cx);
        let wire = Wire::new(&mut told, None);
        let notice = || Event::Notice("A key is unknown".to_owned());
        wire.say(&mut told, [Event::Ready, notice(), notice()]);
        assert_eq!(rows(&wire, &mut told), 1);
        wire.say(&mut told, [Event::Sandbox(Some(Sandbox::Missing))]);
        assert_eq!(rows(&wire, &mut told), 2);
        let mode = |mode: &str| {
            Event::Status(Status {
                mode: Some(mode.to_owned()),
                ..Status::default()
            })
        };
        wire.say(&mut told, [mode("skip")]);
        assert_eq!(rows(&wire, &mut told), 1);
        told.hub.clone().update(told.cx, |hub, _| {
            hub.state
                .hidden_notices
                .insert("A key is unknown".to_owned());
        });
        assert_eq!(rows(&wire, &mut told), 0);
        wire.say(&mut told, [mode("read-only"), notice()]);
        assert_eq!(rows(&wire, &mut told), 1);
        wire.say(&mut told, [Event::Sandbox(None)]);
        assert_eq!(rows(&wire, &mut told), 0);
        let other = Event::Notice("Another model answers".to_owned());
        wire.say(&mut told, [Event::Began, other]);
        assert_eq!(rows(&wire, &mut told), 1);
        wire.say(&mut told, [Event::Over(Ending::Done), Event::Began]);
        assert_eq!(rows(&wire, &mut told), 0);
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn compacting_leaves_what_you_write_alone(cx: &mut TestAppContext) {
        let mut told = Told::new("compacting", cx);
        let wire = Wire::new(&mut told, None);
        let commands = Some(vec![Offer {
            key: "compact".to_owned(),
            ..Offer::default()
        }]);
        let offers = Event::Offers(Offers {
            commands,
            ..Offers::default()
        });
        wire.say(&mut told, [Event::Ready, offers]);
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| {
                assert_eq!(tab.knows("compact"), Some(true));
                assert_eq!(tab.knows(REMOTE), Some(false));
                tab.composer
                    .update(cx, |composer, cx| composer.write("Half a", window, cx));
                assert!(tab.order("compact", window, cx));
            });
        });
        told.cx.run_until_parked();
        assert_eq!(wire.sent(), ["/compact"]);
        wire.tab.read_with(told.cx, |tab, cx| {
            assert_eq!(tab.composer.read(cx).text(cx), "Half a");
        });
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn open_files_are_saved_where_claude_looks(cx: &mut TestAppContext) {
        let mut told = Told::new("saves", cx);
        let wire = Wire::new(&mut told, None);
        let asked = Rc::<RefCell<Vec<_>>>::default();
        let heard = asked.clone();
        let hub = told.hub.clone();
        let _listening = told.cx.update(|_, cx| {
            cx.subscribe(&hub, move |_, event, _| {
                if let HubEvent::Save(path, _) = event {
                    heard.borrow_mut().push(path.clone());
                }
            })
        });
        let folder = wire
            .tab
            .read_with(told.cx, |tab, _| tab.cwd.clone().unwrap());
        let saves = |path: Option<&str>| Event::Saves {
            path: path.map(str::to_owned),
            until: Until::new().0,
        };
        wire.say(&mut told, [saves(Some("gate.rs")), saves(None)]);
        assert_eq!(*asked.borrow(), [folder.join("gate.rs"), folder]);
        drop((wire, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn the_pc_sleeps_again_once_the_agent_is_gone(cx: &mut TestAppContext) {
        let mut told = Told::new("awake", cx);
        let hub = told.hub.clone();
        let sessions = hub.read_with(told.cx, |hub, _| {
            hub.watcher.set_active(false);
            hub.paths.home.join(".claude").join("sessions")
        });
        fs::create_dir_all(&sessions).unwrap();
        let running = json!({"pid": std::process::id(), "sessionId": "gate", "status": "busy"});
        fs::write(sessions.join("gate.json"), running.to_string()).unwrap();
        hub.update(told.cx, |hub, cx| {
            hub.change_settings(|settings| settings.keep_awake = true, cx);
        });
        told.until(|cx| hub.read_with(cx, |hub, _| hub.is_awake));
        fs::remove_file(sessions.join("gate.json")).unwrap();
        told.until(|cx| hub.read_with(cx, |hub, _| !hub.is_awake));
        drop(hub);
        told.end();
    }

    #[gpui_kit::test]
    fn a_session_at_work_is_remembered_until_it_goes_on(cx: &mut TestAppContext) {
        let mut told = Told::new("at-work", cx);
        let hub = told.hub.clone();
        let terminal = told.cx.update(|_, cx| {
            let settings = hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        let at_work = |activity, told: &mut Told| {
            hub.update(told.cx, |hub, cx| {
                hub.live.sessions = vec![live("gate", activity, 1), live("elsewhere", activity, 1)];
                hub.note_work(cx);
                hub.state.at_work.iter().cloned().collect::<Vec<_>>()
            })
        };
        hub.update(told.cx, |hub, _| {
            hub.installed = vec![Agent::Claude];
            hub.cut_short.insert("gate".to_owned());
        });
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        let ends_with = |entry, told: &mut Told| {
            tab.update(told.cx, |tab, cx| {
                tab.conversation.entries = vec![entry];
                tab.was_cut_short(cx)
            })
        };
        assert!(!ends_with(Entry::Reply("Mended".to_owned()), &mut told));
        assert!(ends_with(Entry::User("Mend it".to_owned()), &mut told));
        assert_eq!(at_work(Activity::Idle, &mut told), ["gate"]);

        hub.update(told.cx, |hub, _| {
            hub.terminals
                .insert("gate".to_owned(), terminal.downgrade());
        });
        assert!(at_work(Activity::Idle, &mut told).is_empty());
        assert!(!tab.read_with(told.cx, |tab, cx| tab.was_cut_short(cx)));
        assert_eq!(at_work(Activity::Working, &mut told), ["gate"]);
        for (wanted, activity) in [(true, Activity::Working), (false, Activity::NeedsYou)] {
            hub.update(told.cx, |hub, _| hub.settings.keep_awake = true);
            assert_eq!(at_work(activity, &mut told), ["gate"]);
            assert_eq!(hub.read_with(told.cx, |hub, _| hub.is_awake), wanted);
        }
        hub.update(told.cx, |hub, cx| {
            hub.live.hidden = vec![live("gate", Activity::Working, 1)];
            hub.live.sessions.clear();
            hub.note_work(cx);
            assert!(hub.is_awake);
            assert!(hub.state.at_work.contains("gate"));
        });
        hub.update(told.cx, |hub, _| hub.screens.leaving = true);
        assert_eq!(at_work(Activity::Idle, &mut told), ["gate"]);
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((tab, terminal, hub));
        told.end();
    }
}
