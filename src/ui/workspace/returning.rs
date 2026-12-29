use super::saved::SavedSpace;
use super::{BOTTOM, Workspace, number_above};
use crate::direct::bridge;
use crate::settings::SavedTab;
use crate::terminal::{Back, left_behind};
use crate::ui::session::SessionTab;
use crate::ui::{Hub, Open};
use gpui_kit::*;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

const ANSWERS_WITHIN: Duration = Duration::from_secs(1);

impl SavedTab {
    pub(super) fn number(&self) -> Option<u64> {
        match self {
            Self::Shell { number, .. } | Self::Script { number, .. } => *number,
            _ => None,
        }
    }

    fn kept(&self) -> Option<&str> {
        match self {
            Self::Shell { kept, .. } => kept.as_deref(),
            Self::Script { kept, .. } | Self::Agent { kept } => Some(kept),
            _ => None,
        }
    }
}

fn awaits(hub: &Hub, id: &str) -> bool {
    let windows = hub.screens.waiting.iter().flat_map(|window| &window.open);
    windows
        .flat_map(SavedSpace::tabs)
        .any(|tab| tab.kept() == Some(id))
}

impl Hub {
    pub fn know_behind(&mut self, told: Option<Receiver<Vec<Back>>>) {
        let (asked, mut backs) = (Instant::now(), Vec::new());
        self.awaits_keeper = told.is_some_and(|told| {
            loop {
                match told.recv_timeout(ANSWERS_WITHIN.saturating_sub(asked.elapsed())) {
                    Ok(more) => backs.extend(more),
                    Err(problem) => break problem == RecvTimeoutError::Timeout,
                }
            }
        });
        if !self.awaits_keeper {
            let tabs = backs.iter().map(|back| &back.tab);
            let reached = tabs.flat_map(|tab| [&tab.bridge, &tab.tools]).flatten();
            let noted = reached.map(|reached| reached.address.as_str());
            bridge::sweep(&self.paths.data, &noted.collect::<Vec<_>>());
        }
        self.behind = backs
            .into_iter()
            .map(|back| (back.id.clone(), back))
            .collect();
    }
}

impl Workspace {
    pub(super) fn comes_back(&self, tab: SavedTab, cx: &App) -> Option<SavedTab> {
        let hub = self.hub.read(cx);
        let returns = |id: &str| hub.keeper.is_some() && !hub.kept.contains(id);
        match tab {
            SavedTab::Unknown => None,
            SavedTab::Script { kept, .. } if !returns(&kept) => None,
            SavedTab::Agent { kept } if !hub.behind.contains_key(&kept) => None,
            SavedTab::Shell {
                kept: Some(id),
                cwd,
                ..
            } if !returns(&id) => Some(SavedTab::Shell {
                cwd,
                kept: None,
                number: None,
                opener: None,
            }),
            tab => Some(tab),
        }
    }

    pub(super) fn meet_behind(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<Back> {
        let hub = self.hub.read(cx);
        let backs = hub.behind.values().cloned().collect::<Vec<_>>();
        let numbers = backs.iter().filter_map(|back| back.tab.number);
        number_above(numbers.max().unwrap_or_default());
        for back in backs.iter().filter(|back| back.tab.session.is_some()) {
            self.return_session(back.clone(), window, cx);
        }
        backs
    }

    fn return_session(&self, back: Back, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = back.tab.session.clone() else {
            return;
        };
        let hub = self.hub.clone();
        hub.update(cx, |hub, _| hub.behind.remove(&back.id));
        let mut open = self.sessions().collect::<Vec<_>>();
        for screen in self.other_screens(cx) {
            let other = screen.workspace.upgrade();
            open.extend(other.iter().flat_map(|other| other.read(cx).sessions()));
        }
        open.extend(hub.read(cx).without_tab.values().cloned());
        let mut open = open.into_iter();
        if let Some(tab) = open.find(|tab| tab.read(cx).id.as_ref() == Some(&session)) {
            return tab.update(cx, |tab, cx| tab.attach(back, window, cx));
        }
        let view = cx.new(|cx| SessionTab::back(hub.clone(), back, window, cx));
        view.update(cx, |view, cx| view.begin(None, window, cx));
        hub.update(cx, |hub, _| hub.without_tab.insert(session, view));
    }

    pub(super) fn look_behind(&self, window: &Window, cx: &Context<Self>) {
        let Some(keeper) = self.hub.read(cx).keeper.clone() else {
            return;
        };
        let met = left_behind(&keeper).into_iter().map(|look| {
            let looked = cx.background_spawn(async move { look() });
            cx.spawn_in(window, async move |this, cx| {
                let backs = looked.await;
                this.update_in(cx, |this, window, cx| this.bring_back(backs, window, cx))
                    .ok();
            })
        });
        let met = met.collect::<Vec<_>>();
        cx.spawn(async move |this, cx| {
            for met in met {
                met.await;
            }
            this.update(cx, |this, cx| {
                this.hub.update(cx, |hub, _| hub.awaits_keeper = false);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn bring_back(
        &mut self,
        backs: Vec<Back>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for back in backs {
            let hub = self.hub.read(cx);
            if hub.kept.contains(&back.id) || awaits(hub, &back.id) {
                continue;
            }
            if back.tab.session.is_some() {
                self.return_session(back, window, cx);
                continue;
            }
            let pane = if back.script.is_some() {
                BOTTOM
            } else {
                self.editor_pane()
            };
            let last = self.pane(pane).tabs.len();
            let (view, subscription) = self.make(Open::Back(Box::new(back)), window, cx);
            self.insert(pane, view, subscription, Some(last), cx);
            self.normalize();
            self.remember(cx);
            cx.notify();
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::spaces::tests::{Rig, pane, shut};
    use super::*;
    use crate::agents::Agent;
    use crate::keeper::tests::{Home, typing};
    use crate::scripts::Script;
    use crate::settings::{Settings, State};
    use crate::terminal::{Launch, TabNote, Terminal, look_behind};
    use crate::ui::resuming::Cannot;
    use crate::ui::workspace::View;
    use gpui_kit::TestAppContext;
    use std::prelude::v1::test;
    use std::sync::mpsc::channel;

    const WATCH: &str = r#"{"name":"watch","line":"npm run watch","does":"","folder":"C:/a","how":"Command","env":[]}"#;

    fn script() -> SavedTab {
        SavedTab::Script {
            script: Box::new(serde_json::from_str::<Script>(WATCH).unwrap()),
            kept: "b".to_owned(),
            number: None,
        }
    }

    fn shell(kept: Option<&str>) -> SavedTab {
        SavedTab::Shell {
            cwd: None,
            kept: kept.map(str::to_owned),
            number: None,
            opener: None,
        }
    }

    #[test]
    fn a_kept_terminal_is_saved_and_an_older_file_is_still_read() {
        for tab in [shell(Some("a")), shell(None), script()] {
            let written = serde_json::to_string(&tab).unwrap();
            assert_eq!(serde_json::from_str::<SavedTab>(&written).unwrap(), tab);
        }
        let older = serde_json::from_str::<SavedTab>(r#"{"kind":"shell","cwd":null}"#);
        assert_eq!(older.unwrap(), shell(None));
    }

    #[gpui_kit::test]
    fn a_session_that_lives_on_comes_back_to_its_tab_or_without_one(cx: &mut TestAppContext) {
        let rig = Rig::new("lives-on", cx);
        let home = Home::new("lives-on-keeper");
        let start = typing("shell");
        let known = ["gate", "hedge"].map(|session| {
            let launch = Launch {
                program: start.program.clone(),
                args: start.args.clone(),
                cwd: Some(rig.at("one")),
                ..Launch::default()
            };
            let tab = TabNote {
                agent: Some(Agent::Claude),
                session: Some(session.to_owned()),
                folder: Some(rig.at("one")),
                reading: true,
                number: Some(4_000_000 + session.len() as u64),
                since_ms: 7,
                ..TabNote::default()
            };
            let settings = Settings::default();
            cx.update(|cx| {
                Terminal::open_kept(&home.keeper, launch, None, tab, None, &settings, cx).unwrap()
            })
        });
        home.until("both", |home| {
            home.keeper.list().is_ok_and(|listed| listed.len() == 2)
        });
        home.until("their programs", |_| {
            cx.run_until_parked();
            known
                .iter()
                .all(|one| one.read_with(cx, |one, _| one.pid().is_some()))
        });
        let pids = known
            .each_ref()
            .map(|one| one.read_with(cx, |one, _| one.pid()));
        for one in known {
            one.update(cx, |one, _| one.leave_behind());
        }
        let state = State {
            panes: pane(
                vec![SavedTab::Session {
                    id: "gate".to_owned(),
                }],
                1,
            ),
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let keeper = home.keeper.clone();
        let prepare = |hub: &mut Hub| {
            hub.know_behind(Some(look_behind(keeper.clone())));
            hub.keeper = Some(keeper);
        };
        let (workspace, mut window) = rig.open_after(prepare, state, cx);
        let tabs = workspace.read_with(&window, |this, cx| {
            let id = this.active().unwrap();
            let Some(View::Session(gate)) = this.view(id) else {
                panic!("the session has its tab");
            };
            assert_eq!(id, 4_000_004);
            assert!(super::super::fresh() > 4_000_005);
            let hub = this.hub.read(cx);
            assert_eq!(hub.without_tab.keys().collect::<Vec<_>>(), ["hedge"]);
            [gate, hub.without_tab["hedge"].clone()]
        });
        let hub = workspace.read_with(&window, |this, _| this.hub.clone());
        home.until("the same programs", |_| {
            window.run_until_parked();
            let now = ["gate", "hedge"].map(|session| {
                hub.read_with(&window, |hub, cx| {
                    hub.terminals.get(session)?.upgrade()?.read(cx).pid()
                })
            });
            now == pids
        });
        for tab in &tabs {
            tab.read_with(&window, |tab, cx| {
                assert_eq!(tab.agent, Some(Agent::Claude));
                assert!(tab.is_running(cx) && !tab.is_held_back());
            });
        }
        for (session, why) in [
            ("gate", Some(Cannot::Elsewhere)),
            ("hedge", Some(Cannot::Elsewhere)),
            ("ditch", None),
        ] {
            let asked = hub.read_with(&window, |hub, cx| hub.may_still_run(session, cx));
            assert_eq!(window.foreground_executor().block_on(asked), why);
        }
        hub.update(&mut window, |hub, _| hub.without_tab.clear());
        drop((tabs, hub, workspace));
        shut(&mut window);
        home.leave();
        rig.remove();
    }

    #[gpui_kit::test]
    fn a_keeper_that_hangs_hides_no_session_of_another(cx: &mut TestAppContext) {
        let rig = Rig::new("half-known", cx);
        let (workspace, mut window) = rig.open(State::default(), cx);
        let hub = workspace.read_with(&window, |this, _| this.hub.clone());
        let (told, behind) = channel();
        let left = rig.at("left.sock");
        std::fs::write(&left, "").unwrap();
        let back = Back {
            id: "a".to_owned(),
            ..Back::default()
        };
        told.send(vec![back]).unwrap();
        hub.update(&mut window, |hub, _| {
            hub.paths.data = rig.at("");
            hub.know_behind(Some(behind));
            assert!(hub.awaits_keeper && hub.behind.contains_key("a") && left.exists());
            hub.know_behind(None);
            assert!(hub.behind.is_empty() && !left.exists());
        });
        drop((hub, workspace));
        shut(&mut window);
        rig.remove();
    }

    #[gpui_kit::test]
    fn an_agents_terminal_stays_its_own_while_the_keeper_hangs(cx: &mut TestAppContext) {
        let rig = Rig::new("late-note", cx);
        let home = Home::new("late-note-keeper");
        let held = home.hang();
        let opened = SavedTab::Shell {
            cwd: None,
            kept: Some("a".to_owned()),
            number: Some(5_000_007),
            opener: Some("gate".to_owned()),
        };
        let state = State {
            panes: pane(vec![shell(None), opened.clone()], 0),
            ..State::default()
        };
        let keeper = home.keeper.clone();
        let prepare = |hub: &mut Hub| hub.keeper = Some(keeper);
        let (workspace, mut window) = rig.open_after(prepare, state, cx);
        let gate = workspace.update_in(&mut window, |this, window, cx| {
            let gate = this.hub.clone();
            let gate = cx.new(|cx| SessionTab::past(gate, "gate".to_owned(), window, cx));
            let Some(View::Session(view)) = this.view(5_000_007) else {
                panic!("the terminal has its number");
            };
            assert!(view.read(cx).was_opened_by(&gate, cx));
            let saved = view.read(cx).saved_terminal(cx).unwrap();
            assert_eq!((saved.number(), saved.kept()), (Some(5_000_007), Some("a")));
            assert!(super::super::fresh() > 5_000_007);
            let late = Back {
                id: "b".to_owned(),
                tab: TabNote {
                    number: Some(5_000_007),
                    ..TabNote::default()
                },
                ..Back::default()
            };
            this.bring_back(vec![late], window, cx);
            let ids = this.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>();
            let own = ids.iter().filter(|id| **id == 5_000_007);
            assert_eq!((own.count(), ids.len()), (1, 3));
            gate
        });
        drop((gate, held));
        let hub = workspace.read_with(&window, |this, _| this.hub.clone());
        hub.update(&mut window, |hub, _| hub.keeper = None);
        drop((hub, workspace));
        shut(&mut window);
        rig.remove();
        home.leave();
    }

    #[gpui_kit::test]
    fn a_kept_terminal_comes_back_to_one_tab_only(cx: &mut TestAppContext) {
        let rig = Rig::new("one-tab-only", cx);
        let (workspace, mut window) = rig.open(State::default(), cx);
        let home = Home::new("returning-keeper");
        let back = |tab, window: &gpui_kit::VisualTestContext| {
            workspace.read_with(window, |this, cx| this.comes_back(tab, cx))
        };
        assert_eq!(back(shell(Some("a")), &window), Some(shell(None)));
        assert_eq!(back(script(), &window), None);
        let hub = workspace.read_with(&window, |this, _| this.hub.clone());
        hub.update(&mut window, |hub, _| hub.keeper = Some(home.keeper.clone()));
        assert_eq!(back(shell(Some("a")), &window), Some(shell(Some("a"))));
        assert_eq!(back(script(), &window), Some(script()));
        hub.update(&mut window, |hub, _| {
            hub.kept.extend(["a", "b"].map(str::to_owned));
        });
        assert_eq!(back(shell(Some("a")), &window), Some(shell(None)));
        assert_eq!(back(script(), &window), None);
        hub.update(&mut window, |hub, _| hub.keeper = None);
        drop((hub, workspace));
        shut(&mut window);
        rig.remove();
        home.leave();
    }
}
