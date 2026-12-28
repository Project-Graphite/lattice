use super::file_tests::until;
use super::saved::SavedSpace;
use super::spaces::tests::{Rig, files, pane, run, shut};
use super::*;
use crate::agents::background::{self, Job};
use crate::agents::{Origin, SessionRecord};
use crate::alerts::Entry;
use crate::alerts::tests::session as live_session;
use crate::direct::call::Called;
use crate::groups::Member;
use crate::live::LiveSession;
use crate::settings::State;
use crate::ui::asker::About;
use crate::ui::composer::Adding;
use crate::ui::parts::entry;
use crate::ui::remarks::{At, Remark};
use crate::ui::session::tests::rests_with;
use gpui_kit::{TestAppContext, VisualTestContext};
use std::prelude::v1::test;

fn record(id: &str) -> SessionRecord {
    SessionRecord {
        id: id.to_owned(),
        agent: Agent::Antigravity,
        title: format!("Work on {id}"),
        cwd: None,
        branch: None,
        model: None,
        updated_ms: 0,
        origin: Origin::App,
        archived: false,
        transcript: PathBuf::new(),
        tally: Default::default(),
    }
}

fn member(id: &str) -> Member {
    Member::Session {
        id: id.to_owned(),
        name: id.to_owned(),
        agent: None,
    }
}

fn delete(workspace: &Entity<Workspace>, id: &str, window: &mut VisualTestContext) {
    workspace.update(window, |this, cx| {
        this.hub
            .update(cx, |hub, cx| hub.delete_session(record(id), cx));
    });
    window.run_until_parked();
}

#[gpui_kit::test]
fn a_deleted_session_leaves_every_list_tab_and_group(cx: &mut TestAppContext) {
    let rig = Rig::new("deleted", cx);
    let tab = |id: &str| SavedTab::Session { id: id.to_owned() };
    let mut state = State {
        panes: pane(vec![tab("one"), tab("two"), rig.file("one/a.md")], 0),
        folder: Some(rig.at("one")),
        pinned: ["one", "two"].map(str::to_owned).into(),
        archived: ["one".to_owned()].into(),
        pinned_order: ["two", "one"].map(str::to_owned).into(),
        ..State::default()
    };
    let group = state
        .groups
        .create("Release", vec![member("one"), member("two")]);
    let (workspace, mut window) = rig.open(state, cx);
    let hub = workspace.read_with(&window, |this, _| this.hub.clone());
    hub.update(&mut window, |hub, _| {
        hub.index.sessions = vec![record("one"), record("two")];
        hub.live.sessions = vec![live_session("one", None)];
        hub.log.entries = ["one", "two"]
            .map(|id| Entry {
                at_ms: 1,
                session: Some(id.to_owned()),
                title: String::new(),
                what: String::new(),
                detail: String::new(),
            })
            .into();
        hub.screens.recent.push(SavedSpace {
            id: 70,
            panes: pane(vec![tab("one"), tab("two")], 0),
            members: vec![member("one"), member("two")],
            ..SavedSpace::default()
        });
    });

    delete(&workspace, "one", &mut window);
    workspace.read_with(&window, |this, cx| {
        assert_eq!(files(this, 0, cx).len(), 3);
        assert!(this.hub.read(cx).state.deleted.is_empty());
    });

    hub.update(&mut window, |hub, _| hub.live.sessions.clear());
    workspace.update_in(&mut window, |this, _, _| {
        this.closed = vec![
            Open::Session("one".to_owned()),
            Open::Session("two".to_owned()),
        ];
    });
    delete(&workspace, "one", &mut window);
    workspace.update(&mut window, |this, cx| {
        let sessions = this.tabs.iter().filter_map(|tab| match &tab.view {
            View::Session(view) => view.read(cx).id.clone(),
            _ => None,
        });
        assert_eq!(sessions.collect::<Vec<_>>(), ["two"]);
        assert!(matches!(this.closed.as_slice(), [Open::Session(id)] if id == "two"));
        this.hub.update(cx, |hub, _| {
            let state = &hub.state;
            assert_eq!(state.pinned, ["two".to_owned()].into());
            assert!(state.archived.is_empty());
            assert_eq!(state.pinned_order, ["two"]);
            assert_eq!(state.groups.get(group).unwrap().members, [member("two")]);
            assert_eq!(hub.log.entries.len(), 1);
            let closed = &hub.screens.recent[0];
            assert_eq!(closed.members, [member("two")]);
            let panes = closed.panes.as_ref().unwrap().leaves();
            assert_eq!(panes[0].tabs, [SavedTab::Unknown, tab("two")]);
            hub.index.sessions = vec![record("one"), record("two")];
            hub.leave_out_deleted();
            assert_eq!(hub.index.sessions, [record("two")]);
            let mut live = crate::alerts::tests::live(vec![live_session("one", None)]);
            hub.keep_what_is_on(&mut live);
            assert!(live.sessions.is_empty());
        });
    });
    drop((workspace, hub));
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn a_session_started_elsewhere_opens_behind_only_when_asked_for(cx: &mut TestAppContext) {
    let rig = Rig::new("started", cx);
    let state = State {
        panes: pane(vec![rig.file("one/a.md")], 1),
        folder: Some(rig.at("one")),
        ..State::default()
    };
    let (workspace, mut window) = rig.open(state, cx);
    let hub = workspace.read_with(&window, |this, _| this.hub.clone());
    let meet = |id: &str, started_ms: u64, window: &mut VisualTestContext| {
        hub.update(window, |hub, cx| {
            let mut started = record(id);
            started.cwd = Some(rig.at("one"));
            started.tally.started_ms = Some(started_ms);
            hub.index.sessions.push(started);
            hub.live.sessions.push(live_session(id, None));
            hub.meet_started(cx);
        });
        window.run_until_parked();
    };
    let shown = |window: &VisualTestContext| {
        workspace.read_with(window, |this, cx| {
            let front = this.active().and_then(|id| this.view(id));
            (files(this, 0, cx), front.map(|view| view.title(cx)))
        })
    };
    let later = crate::ui::now_ms() + 60_000;
    let front = Some("a.md".to_owned());
    meet("quiet", later, &mut window);
    assert_eq!(shown(&window), (vec!["a.md".to_owned()], front.clone()));

    hub.update(&mut window, |hub, _| hub.settings.open_started = true);
    meet("old", 1, &mut window);
    meet("new", later, &mut window);
    let (tabs, still) = shown(&window);
    assert_eq!((tabs.len(), still), (2, front));
    assert!(tabs.contains(&"Work on new".to_owned()));
    drop((workspace, hub));
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn a_session_that_only_draws_itself_again_leaves_the_window_alone(cx: &mut TestAppContext) {
    let rig = Rig::new("face", cx);
    let state = State {
        panes: pane(
            vec![SavedTab::Session {
                id: "one".to_owned(),
            }],
            1,
        ),
        folder: Some(rig.at("one")),
        ..State::default()
    };
    let (workspace, mut window) = rig.open(state, cx);
    let (hub, view) = workspace.read_with(&window, |this, _| {
        let Some(View::Session(view)) = this.active_view() else {
            panic!("no session is open");
        };
        (this.hub.clone(), view.clone())
    });
    until(&mut window, |cx| {
        hub.read_with(cx, |hub, _| {
            hub.index.today > 0 && hub.index.reading.is_none()
        })
    });
    hub.update(&mut window, |hub, cx| {
        hub.index.sessions = vec![record("one")];
        cx.notify();
    });
    window.run_until_parked();
    let shown = workspace.read_with(&window, |this, _| this.tabs[0].face.title.clone());
    assert_eq!(shown, "Work on one");
    window.update(|window, _| window.reset_layout_stats());
    view.update(&mut window, |_, cx| cx.notify());
    window.run_until_parked();
    let built = window.update(|window, _| window.layout_stats().views_built);
    assert_eq!(built, 1);
    drop((workspace, hub, view));
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn the_file_beside_a_conversation_goes_along_and_can_be_added(cx: &mut TestAppContext) {
    let rig = Rig::new("beside", cx);
    let gate = "fn one() {}\nfn two() {}\nfn three() {}\n";
    std::fs::write(rig.at("one/gate.rs"), gate).unwrap();
    std::fs::write(rig.at("one/said.jsonl"), "").unwrap();
    let session = SavedTab::Session {
        id: "one".to_owned(),
    };
    let state = State {
        panes: pane(vec![session, rig.file("one/gate.rs")], 2),
        folder: Some(rig.at("one")),
        ..State::default()
    };
    let (workspace, mut window) = rig.open(state, cx);
    let hub = workspace.read_with(&window, |this, _| this.hub.clone());
    until(&mut window, |cx| {
        hub.read_with(cx, |hub, _| {
            hub.index.today > 0 && hub.index.reading.is_none()
        })
    });
    hub.update(&mut window, |hub, cx| {
        hub.installed = vec![Agent::Claude];
        hub.index.sessions = vec![SessionRecord {
            agent: Agent::Claude,
            cwd: Some(rig.at("one")),
            transcript: rig.at("one/said.jsonl"),
            ..record("one")
        }];
        cx.notify();
    });
    window.run_until_parked();
    let message = |window: &VisualTestContext| {
        workspace.read_with(window, |this, cx| {
            let sessions = this.tabs.iter().find_map(|tab| match &tab.view {
                View::Session(view) => Some(view.read(cx).message(cx)),
                _ => None,
            });
            sessions.unwrap()
        })
    };
    assert_eq!(message(&window).beside, None);
    workspace.update_in(&mut window, |this, window, cx| {
        let file = this.active().unwrap();
        this.split_tab(file, Side::Right, window, cx);
    });
    window.run_until_parked();
    let beside = message(&window).beside.unwrap();
    assert!(beside.contains("gate.rs."), "{beside}");
    window.simulate_keystrokes("shift-down shift-down");
    window.run_until_parked();
    let beside = message(&window).beside.unwrap();
    assert!(beside.contains("gate.rs, lines 1 to 2."), "{beside}");
    window.simulate_keystrokes("ctrl-end ctrl-a");
    window.run_until_parked();
    let beside = message(&window).beside.unwrap();
    assert!(beside.contains("gate.rs, lines 1 to 3."), "{beside}");
    window.simulate_keystrokes("ctrl-home shift-down shift-down");
    window.run_until_parked();
    window.dispatch_action(AddToMessage);
    window.run_until_parked();
    assert_eq!(message(&window).text, "@gate.rs#1-2");
    hub.update(&mut window, |hub, cx| {
        hub.settings.tell_open_file = false;
        cx.emit(HubEvent::SettingsChanged);
    });
    window.run_until_parked();
    assert_eq!(message(&window).beside, None);
    drop((workspace, hub));
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn a_message_can_name_the_terminals_and_sessions_that_are_here(cx: &mut TestAppContext) {
    let rig = Rig::new("around-here", cx);
    let state = State {
        panes: pane(
            vec![SavedTab::Session {
                id: "one".to_owned(),
            }],
            0,
        ),
        folder: Some(rig.at("one")),
        ..State::default()
    };
    let (workspace, mut window) = rig.open(state, cx);
    let hub = workspace.read_with(&window, |this, _| this.hub.clone());
    until(&mut window, |cx| {
        hub.read_with(cx, |hub, _| {
            hub.index.today > 0 && hub.index.reading.is_none()
        })
    });
    let own = workspace.read_with(&window, |this, _| {
        let sessions = this.tabs.iter().find_map(|tab| match &tab.view {
            View::Session(view) => Some(view.clone()),
            _ => None,
        });
        sessions.unwrap()
    });
    hub.update(&mut window, |hub, cx| {
        let session = |id: &str, folder: &str, updated_ms: u64| SessionRecord {
            cwd: Some(rig.at(folder)),
            updated_ms,
            ..record(id)
        };
        hub.index.sessions = vec![
            session("one", "one", 4),
            session("older", "one", 2),
            session("newer", "one", 3),
            SessionRecord {
                archived: true,
                ..session("away", "one", 6)
            },
        ];
        cx.notify();
    });
    let (tab, program) = run(&workspace, &rig.at("one"), &mut window);
    let named = workspace.read_with(&window, |this, cx| {
        let around = this.around(&own, cx).into_iter();
        around.map(|near| near.title).collect::<Vec<_>>()
    });
    assert_eq!(named, ["Program", "Work on newer", "Work on older"]);
    workspace.update_in(&mut window, |this, window, cx| {
        this.drop_tab(tab, window, cx);
    });
    drop((own, program, workspace, hub));
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn a_message_names_a_session_as_you_do_and_none_you_archived(cx: &mut TestAppContext) {
    let rig = Rig::new("around-named", cx);
    let state = State {
        panes: pane(
            vec![SavedTab::Session {
                id: "one".to_owned(),
            }],
            0,
        ),
        folder: Some(rig.at("one")),
        ..State::default()
    };
    let (workspace, mut window) = rig.open(state, cx);
    let hub = workspace.read_with(&window, |this, _| this.hub.clone());
    until(&mut window, |cx| {
        hub.read_with(cx, |hub, _| {
            hub.index.today > 0 && hub.index.reading.is_none()
        })
    });
    hub.update(&mut window, |hub, cx| {
        hub.index.sessions = ["one", "gate", "fence"]
            .map(|id| SessionRecord {
                cwd: Some(rig.at("one")),
                ..record(id)
            })
            .into();
        hub.rename("gate", "The garden gate", cx);
        hub.set_archived(&["fence".to_owned()].into(), true, cx);
    });
    let named = workspace.read_with(&window, |this, cx| {
        let own = this.tabs.iter().find_map(|tab| match &tab.view {
            View::Session(view) => Some(view),
            _ => None,
        });
        let around = this.around(own.unwrap(), cx).into_iter();
        around.map(|near| near.title).collect::<Vec<_>>()
    });
    assert_eq!(named, ["The garden gate"]);
    drop((workspace, hub));
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn code_is_not_put_in_a_new_terminal_that_you_already_use(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let rig = Rig::new("already-used", cx);
    let state = State {
        folder: Some(rig.at("one")),
        ..State::default()
    };
    let (workspace, mut window) = rig.open(state, cx);
    let (tab, terminal) = workspace.update_in(&mut window, |this, window, cx| {
        this.hub.update(cx, |hub, _| {
            hub.settings.shell = Some(crate::system::SHELL_RUN[0].to_owned());
        });
        this.insert_code("cd one\ncd two\n", None, window, cx);
        let tab = this.active().unwrap();
        let Some(View::Session(view)) = this.view(tab) else {
            panic!("code goes into a terminal");
        };
        (tab, view.read(cx).terminal.clone().unwrap())
    });
    window.run_until_parked();
    let takes_pastes = match cfg!(windows) {
        true => "prompt $e[?2004hready$g\n",
        false => "printf '\\033[?2004h'\n",
    };
    terminal.update(&mut window, |terminal, cx| {
        assert!(!terminal.typed);
        terminal.paste_text(takes_pastes, cx);
    });
    until(&mut window, |cx| {
        terminal.read_with(cx, |terminal, _| terminal.takes_a_paste())
    });
    window
        .executor()
        .advance_clock(std::time::Duration::from_secs(1));
    window.run_until_parked();
    terminal.update(&mut window, |terminal, cx| terminal.paste_text("mine", cx));
    let shows = |words: &'static str| {
        move |terminal: &crate::terminal::Terminal, _: &App| terminal.last_lines(20).contains(words)
    };
    until(&mut window, |cx| terminal.read_with(cx, shows("mine")));
    assert!(!terminal.read_with(&window, shows("cd two")));
    workspace.update_in(&mut window, |this, window, cx| {
        this.drop_tab(tab, window, cx);
    });
    drop((terminal, workspace));
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn a_window_opened_from_a_menu_takes_the_keys(cx: &mut TestAppContext) {
    let rig = Rig::new("menu", cx);
    let (workspace, mut window) = rig.open(State::default(), cx);
    workspace.update_in(&mut window, |this, window, cx| {
        let hub = this.hub.clone();
        let menu = PopupMenu::build(window, cx, |menu, _, _| {
            menu.item(entry(&hub, "Ask", IconName::Plus, |hub, _, cx| {
                hub.open(Open::About(About::default()), cx);
            }))
        });
        this.show_menu(Point::default(), menu, window, cx);
    });
    window.run_until_parked();
    window.simulate_keystrokes("down enter");
    let is_open = |window: &VisualTestContext| {
        workspace.read_with(window, |this, _| {
            (this.menu.is_some(), this.palette.is_some())
        })
    };
    assert_eq!(is_open(&window), (false, true));
    window.simulate_keystrokes("escape");
    assert_eq!(is_open(&window), (false, false));
    drop(workspace);
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn sessions_glide_to_a_new_place_and_one_open_twice_comes_to_rest(cx: &mut TestAppContext) {
    let rig = Rig::new("glide", cx);
    let state = State {
        folder: Some(rig.at("one")),
        ..State::default()
    };
    let (workspace, mut window) = rig.open(state, cx);
    let hub = workspace.read_with(&window, |this, _| this.hub.clone());
    let frames = |window: &mut VisualTestContext| {
        window.run_until_parked();
        window.update(|window, cx| window.simulate_next_frame(cx))
    };
    let list = |ids: &[&str], window: &mut VisualTestContext| {
        hub.update(window, |hub, cx| {
            hub.live.sessions = ids
                .iter()
                .map(|id| LiveSession {
                    activity: Activity::Idle,
                    cwd: Some(rig.at("one")),
                    ..live_session(id, None)
                })
                .collect();
            cx.notify();
        });
        let moved = frames(window) > 0;
        for _ in 0..40 {
            window.executor().advance_clock(Duration::from_millis(50));
            frames(window);
        }
        (moved, frames(window))
    };
    window.simulate_keystrokes("ctrl-shift-s");
    list(&["two", "three"], &mut window);
    assert_eq!(list(&["three", "two"], &mut window), (true, 0));
    assert_eq!(list(&["two", "two"], &mut window).1, 0);
    drop((workspace, hub));
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn the_title_counts_the_sessions_that_need_you(cx: &mut TestAppContext) {
    let rig = Rig::new("title", cx);
    let state = State {
        panes: pane(
            vec![SavedTab::Session {
                id: "two".to_owned(),
            }],
            1,
        ),
        folder: Some(rig.at("one")),
        ..State::default()
    };
    let (workspace, mut window) = rig.open(state, cx);
    let title = |window: &VisualTestContext| {
        workspace.read_with(window, |this, cx| {
            let space = this.spaces[0].name();
            this.window_title(cx).replace(&space, "SPACE")
        })
    };
    assert!(!title(&window).starts_with('('));
    workspace.update(&mut window, |this, cx| {
        this.hub.update(cx, |hub, _| {
            let mut two = record("two");
            two.cwd = Some(rig.at("one"));
            hub.index.sessions = vec![two];
            hub.live.sessions = vec![LiveSession {
                activity: Activity::NeedsYou,
                cwd: Some(rig.at("one")),
                ..live_session("two", None)
            }];
        });
    });
    assert_eq!(title(&window), "(1) Work on two - SPACE - Lattice");
    drop(workspace);
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn an_agent_at_work_goes_on_without_its_tab_and_comes_back(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let rig = Rig::new("without-tab", cx);
    let state = State {
        folder: Some(rig.at("one")),
        ..State::default()
    };
    let (workspace, mut window) = rig.open(state, cx);
    let hub = workspace.read_with(&window, |this, _| this.hub.clone());
    hub.update(&mut window, |hub, _| {
        hub.settings.keep_closed = true;
        hub.index.sessions = vec![record("one")];
    });
    let agent = workspace.update_in(&mut window, |this, window, cx| {
        let run = Open::Run {
            title: "Agent".to_owned(),
            launch: crate::terminal::tests::waiting(&rig.at("one")),
        };
        this.open(run, window, cx);
        let tab = this.active().unwrap();
        let Some(View::Session(view)) = this.view(tab) else {
            panic!("a program opens in a terminal");
        };
        view.update(cx, |view, _| view.id = Some("one".to_owned()));
        this.close(tab, window, cx);
        assert!(this.tabs.is_empty());
        assert!(view.read(cx).is_running(cx));
        assert!(!this.nothing_is_lost(false, window, cx));
        view
    });
    window.run_until_parked();
    workspace.update_in(&mut window, |this, window, cx| {
        this.open(Open::Session("one".to_owned()), window, cx);
        let back = this.active().and_then(|tab| this.view(tab));
        assert!(matches!(back, Some(View::Session(view)) if view == agent));
        assert!(this.hub.read(cx).without_tab.is_empty());
        this.drop_tab(this.active().unwrap(), window, cx);
    });
    drop((agent, workspace, hub));
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn a_call_never_goes_on_without_its_tab(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let rig = Rig::new("call-tab", cx);
    let state = State {
        folder: Some(rig.at("one")),
        ..State::default()
    };
    let (workspace, mut window) = rig.open(state, cx);
    let hub = workspace.read_with(&window, |this, _| this.hub.clone());
    hub.update(&mut window, |hub, _| {
        hub.settings.keep_closed = true;
        hub.index.sessions = vec![record("one")];
    });
    let view = workspace.update_in(&mut window, |this, window, cx| {
        let run = Open::Run {
            title: "Agent".to_owned(),
            launch: crate::terminal::tests::waiting(&rig.at("one")),
        };
        this.open(run, window, cx);
        let Some(View::Session(view)) = this.active_view() else {
            panic!("a program opens in a terminal");
        };
        view.update(cx, |view, cx| {
            view.id = Some("one".to_owned());
            view.called(&Called::Calling, cx);
        });
        view.downgrade()
    });
    window.run_until_parked();
    workspace.update_in(&mut window, |this, window, cx| {
        let tab = this.active().unwrap();
        assert!(this.entry(tab).face.on_call);
        this.close(tab, window, cx);
        assert!(this.tabs.iter().any(|known| known.id == tab));
        assert!(this.hub.read(cx).without_tab.is_empty());
        this.drop_tab(tab, window, cx);
    });
    window.run_until_parked();
    assert!(view.upgrade().is_none());
    assert!(hub.read_with(&window, |hub, cx| hub.on_call(None, cx).is_none()));
    drop((workspace, hub));
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn notes_at_a_message_box_are_not_lost_without_a_word(cx: &mut TestAppContext) {
    let rig = Rig::new("notes-at-the-box", cx);
    let state = State {
        folder: Some(rig.at("one")),
        ..State::default()
    };
    let (workspace, mut window) = rig.open(state, cx);
    let hub = workspace.read_with(&window, |this, _| this.hub.clone());
    hub.update(&mut window, |hub, _| {
        hub.index.sessions = vec![record("one")];
    });
    let noted = |id: Option<&str>, window: &mut VisualTestContext| {
        let tab = workspace.update_in(window, |this, window, cx| {
            this.open(Open::Session("one".to_owned()), window, cx);
            let tab = this.active().unwrap();
            let Some(View::Session(view)) = this.view(tab) else {
                panic!("a session opens in its tab");
            };
            view.update(cx, |view, cx| {
                view.id = id.map(str::to_owned);
                let remark = cx.new(|_| Remark::new(At::Plan, "hinge"));
                view.add(Adding::Remark(remark), window, cx).unwrap();
            });
            tab
        });
        window.run_until_parked();
        workspace.update_in(window, |this, window, cx| {
            let risks = (this.at_risk(tab, cx).is_some(), this.risks(cx).reason());
            this.close(tab, window, cx);
            risks
        })
    };
    assert_eq!(noted(Some("one"), &mut window), (false, None));
    workspace.read_with(&window, |this, cx| {
        assert!(this.tabs.is_empty());
        let told = this.message.as_ref().map(|(told, _)| told.as_ref());
        let kept = "Your notes are kept in the message box of this session";
        assert_eq!(told, Some(kept));
        assert!(this.hub.read(cx).state.drafts["one"].contains("> hinge"));
    });
    let lost = "Notes in a message box are not sent, and they are lost.";
    assert_eq!(noted(None, &mut window), (true, Some(lost.to_owned())));
    workspace.update_in(&mut window, |this, window, cx| {
        assert!(window.has_active_dialog(cx) && this.tabs.len() == 1);
        window.close_dialog(cx);
        this.drop_tab(this.active().unwrap(), window, cx);
    });
    drop(hub);
    drop(workspace);
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn a_session_whose_command_still_runs_is_closed_like_one_at_work(cx: &mut TestAppContext) {
    let rig = Rig::new("command-runs-on", cx);
    let state = State {
        folder: Some(rig.at("one")),
        ..State::default()
    };
    let (workspace, mut window) = rig.open(state, cx);
    let hub = workspace.read_with(&window, |this, _| this.hub.clone());
    hub.update(&mut window, |hub, _| {
        hub.index.sessions = vec![record("one")];
    });
    let (tab, agent) = run(&workspace, &rig.at("one"), &mut window);
    let runs = |count, window: &mut VisualTestContext| {
        agent.update(window, |agent, _| rests_with(agent, count));
    };
    agent.update(&mut window, |agent, _| agent.id = Some("one".to_owned()));
    runs(0, &mut window);
    workspace.update_in(&mut window, |this, window, cx| {
        assert_eq!((this.at_risk(tab, cx), this.risks(cx).busy), (None, 0));
        assert!(this.nothing_is_lost(false, window, cx));
    });
    runs(1, &mut window);
    workspace.update_in(&mut window, |this, window, cx| {
        assert!(
            this.at_risk(tab, cx)
                .unwrap()
                .starts_with("Something the agent started")
        );
        assert_eq!(this.risks(cx).busy, 1);
        this.close(tab, window, cx);
        assert!(window.has_active_dialog(cx) && this.session_in(tab, cx).is_some());
        window.close_dialog(cx);
        this.hub
            .update(cx, |hub, _| hub.settings.keep_closed = true);
        this.close(tab, window, cx);
        assert!(this.tabs.is_empty() && !this.nothing_is_lost(false, window, cx));
    });
    for count in [1, 0] {
        runs(count, &mut window);
        hub.update(&mut window, |hub, cx| hub.hear(hub.live.clone(), cx));
        window.run_until_parked();
        hub.read_with(&window, |hub, cx| {
            assert_eq!(
                hub.kept_running("one").as_deref(),
                Some("Runs without a tab")
            );
            assert!(agent.read(cx).is_running(cx));
        });
    }
    workspace.update_in(&mut window, |this, window, cx| {
        this.open(Open::Session("one".to_owned()), window, cx);
        assert_eq!(this.hub.read(cx).kept_running("one"), None);
        this.drop_tab(this.active().unwrap(), window, cx);
    });
    drop((agent, workspace, hub));
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn tab_goes_to_the_program_in_a_terminal(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let rig = Rig::new("tab-key", cx);
    let state = State {
        folder: Some(rig.at("one")),
        ..State::default()
    };
    let (workspace, mut window) = rig.open(state, cx);
    let terminal = workspace.update_in(&mut window, |this, window, cx| {
        let run = Open::Run {
            title: "Agent".to_owned(),
            launch: crate::terminal::tests::waiting(&rig.at("one")),
        };
        this.open(run, window, cx);
        let Some(View::Session(view)) = this.active().and_then(|tab| this.view(tab)) else {
            panic!("a program opens in a terminal");
        };
        view.read(cx).terminal.clone().unwrap()
    });
    window.run_until_parked();
    for keys in ["tab", "shift-tab"] {
        window.simulate_keystrokes(keys);
        window.update(|window, cx| assert!(terminal.focus_handle(cx).is_focused(window)));
    }
    assert!(terminal.read_with(&window, |terminal, _| terminal.typed));
    workspace.update_in(&mut window, |this, window, cx| {
        this.drop_tab(this.active().unwrap(), window, cx);
    });
    drop((terminal, workspace));
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn groups_from_vs_code_come_in_once(cx: &mut TestAppContext) {
    let rig = Rig::new("vscode-groups", cx);
    let store = crate::system::editor(&rig.paths.home).join("globalStorage");
    std::fs::create_dir_all(&store).unwrap();
    let database = rusqlite::Connection::open(store.join("state.vscdb")).unwrap();
    database
        .execute_batch(
            r#"CREATE TABLE ItemTable (key TEXT, value BLOB);
            INSERT INTO ItemTable VALUES ('Anthropic.claude-code',
            '{"sessionGroups:/one":[{"name":"Login","sessionIds":["one","two","gone"]},{"name":"Empty","sessionIds":["gone"]}]}');"#,
        )
        .unwrap();
    drop(database);
    let mut state = State {
        folder: Some(rig.at("one")),
        ..State::default()
    };
    state.groups.create("Login", vec![member("two")]);
    let (workspace, mut window) = rig.open(state, cx);
    let hub = workspace.read_with(&window, |this, _| this.hub.clone());
    hub.update(&mut window, |hub, _| {
        hub.index.sessions = vec![record("one"), record("two")];
    });
    for _ in 0..2 {
        hub.update(&mut window, |hub, cx| hub.import_groups(cx));
        window.run_until_parked();
        hub.read_with(&window, |hub, _| {
            let groups = hub.state.groups.all();
            assert_eq!((groups.len(), groups[0].members.len()), (1, 2));
        });
    }
    drop((workspace, hub));
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn a_finished_session_counts_as_seen_once_its_tab_is_in_front(cx: &mut TestAppContext) {
    let rig = Rig::new("seen", cx);
    let tab = |id: &str| SavedTab::Session { id: id.to_owned() };
    let state = State {
        panes: pane(vec![rig.file("one/a.md"), tab("one"), tab("two")], 1),
        folder: Some(rig.at("one")),
        ..State::default()
    };
    let (workspace, mut window) = rig.open(state, cx);
    let hub = workspace.read_with(&window, |this, _| this.hub.clone());
    let finish = |window: &mut VisualTestContext| {
        hub.update(window, |hub, cx| {
            hub.live.sessions = ["one", "two"]
                .map(|id| LiveSession {
                    activity: Activity::Finished,
                    ..live_session(id, Some("finished"))
                })
                .into();
            cx.notify();
        });
    };
    let states = |window: &VisualTestContext| {
        hub.read_with(window, |hub, _| {
            let sessions = hub.live.sessions.iter();
            sessions.map(|session| session.activity).collect::<Vec<_>>()
        })
    };
    let open = |at: usize, window: &mut VisualTestContext| {
        workspace.update_in(window, |this, window, cx| {
            let id = this.tabs_of(0)[at];
            this.activate(Some(id), window, cx);
        });
        window.run_until_parked();
    };
    window.update(|window, _| window.activate_window());
    window.run_until_parked();
    finish(&mut window);
    window.run_until_parked();
    assert_eq!(states(&window), [Activity::Finished; 2]);
    open(1, &mut window);
    assert_eq!(states(&window), [Activity::Idle, Activity::Finished]);
    open(2, &mut window);
    assert_eq!(states(&window), [Activity::Idle; 2]);

    open(0, &mut window);
    window.deactivate_window();
    finish(&mut window);
    open(1, &mut window);
    assert_eq!(states(&window), [Activity::Finished; 2]);
    window.update(|window, _| window.activate_window());
    window.run_until_parked();
    assert_eq!(states(&window), [Activity::Idle, Activity::Finished]);
    drop((workspace, hub));
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn a_background_session_that_is_done_stays_seen_until_it_does_more(cx: &mut TestAppContext) {
    let rig = Rig::new("seen-job", cx);
    let job = |updated_ms| Job {
        id: "job".to_owned(),
        session_id: "one".to_owned(),
        name: "one".to_owned(),
        cwd: rig.at("one"),
        state: background::State::Done,
        detail: None,
        running: false,
        updated_ms,
        written_ms: 0,
        transcript: None,
        account: None,
    };
    let state = State {
        panes: pane(
            vec![SavedTab::Session {
                id: "one".to_owned(),
            }],
            1,
        ),
        folder: Some(rig.at("one")),
        ..State::default()
    };
    let (workspace, mut window) = rig.open(state, cx);
    let hub = workspace.read_with(&window, |this, _| this.hub.clone());
    let finish = |updated_ms, window: &mut VisualTestContext| {
        hub.update(window, |hub, cx| {
            hub.jobs = vec![job(updated_ms)];
            cx.notify();
        });
        window.run_until_parked();
        hub.read_with(window, |hub, _| hub.job_activity(&hub.jobs[0]))
    };
    window.deactivate_window();
    assert_eq!(finish(1, &mut window), Activity::Finished);
    window.update(|window, _| window.activate_window());
    window.run_until_parked();
    window.deactivate_window();
    assert_eq!(finish(1, &mut window), Activity::Idle);
    assert_eq!(finish(2, &mut window), Activity::Finished);
    drop((workspace, hub));
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn a_new_group_asks_for_its_name_first(cx: &mut TestAppContext) {
    let rig = Rig::new("named", cx);
    let state = State {
        panes: pane(vec![rig.file("one/a.md"), rig.file("one/b.md")], 0),
        folder: Some(rig.at("one")),
        ..State::default()
    };
    let (workspace, mut window) = rig.open(state, cx);
    let names = |window: &VisualTestContext| {
        workspace.read_with(window, |this, cx| {
            let groups = this.hub.read(cx).state.groups.all().iter();
            groups.map(|group| group.name.clone()).collect::<Vec<_>>()
        })
    };
    let asks = |window: &mut VisualTestContext| {
        window.run_until_parked();
        window.update(|window, cx| window.has_active_dialog(cx))
    };
    window.dispatch_action(NewGroup);
    assert!(asks(&mut window) && names(&window).is_empty());
    window.simulate_keystrokes("enter");
    assert!(asks(&mut window) && names(&window).is_empty());
    window.simulate_keystrokes("escape");
    window.dispatch_action(GroupOpenTabs);
    assert!(asks(&mut window) && names(&window).is_empty());
    window.simulate_input("Release");
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    assert_eq!(names(&window), ["Release"]);
    workspace.read_with(&window, |this, cx| {
        let group = &this.hub.read(cx).state.groups.all()[0];
        assert_eq!(group.members.len(), 2);
        assert_eq!(this.spaces[0].group, Some(group.id));
        assert_eq!(this.spaces[0].members, group.members);
    });
    drop(workspace);
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn an_unread_mark_stays_until_you_go_to_the_session(cx: &mut TestAppContext) {
    let rig = Rig::new("unread", cx);
    let tab = |id: &str| SavedTab::Session { id: id.to_owned() };
    let state = State {
        panes: pane(vec![tab("one"), tab("two")], 2),
        folder: Some(rig.at("one")),
        ..State::default()
    };
    let (workspace, mut window) = rig.open(state, cx);
    let hub = workspace.read_with(&window, |this, _| this.hub.clone());
    let both = ["one", "two"].map(str::to_owned);
    hub.update(&mut window, |hub, cx| {
        hub.index.sessions = vec![record("one"), record("two")];
        hub.set_unread(&both.clone().into(), true, cx);
    });
    window.simulate_keystrokes("ctrl-shift-s");
    window.run_until_parked();
    let unread = |window: &VisualTestContext| {
        hub.read_with(window, |hub, _| hub.state.unread.clone().into_iter())
            .collect::<Vec<_>>()
    };
    assert_eq!(unread(&window), both);
    workspace.update_in(&mut window, |this, window, cx| {
        assert!(this.sessions.focus_handle(cx).is_focused(window));
        assert_eq!(this.sessions.read(cx).selected.as_deref(), Some("two"));
    });
    let go_to = |window: &mut VisualTestContext, id: &str| {
        workspace.update_in(window, |this, window, cx| {
            this.open(Open::Session(id.to_owned()), window, cx);
        });
        window.run_until_parked();
    };
    go_to(&mut window, "one");
    assert_eq!(unread(&window), both);
    window.update(|window, _| window.activate_window());
    window.run_until_parked();
    assert_eq!(unread(&window), both);
    go_to(&mut window, "one");
    assert_eq!(unread(&window), ["two"]);
    go_to(&mut window, "two");
    assert!(unread(&window).is_empty());
    workspace.update(&mut window, |this, cx| {
        let Some(View::Session(view)) = this.active_view() else {
            panic!("a session is in front");
        };
        view.update(cx, |view, cx| {
            view.id = Some("one".to_owned());
            cx.emit(SessionEvent::Changed);
        });
    });
    window.run_until_parked();
    let selected = workspace.read_with(&window, |this, cx| this.sessions.read(cx).selected.clone());
    assert_eq!(selected.as_deref(), Some("one"));
    drop((workspace, hub));
    shut(&mut window);
    rig.remove();
}
