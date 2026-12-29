use super::beside::tests::{enter, screens};
use super::file_tests::until;
use super::session_tests::record;
use super::spaces::tests::{Rig, run, shut};
use super::*;
use crate::alerts::tests::session as live_session;
use crate::direct::call::Called;
use crate::live::LiveSession;
use crate::settings::State;
use crate::tray::Tray;
use crate::ui::now_ms;
use crate::ui::session::tests::rests_with;
use crate::ui::updater::Update;
use gpui_kit::{TestAppContext, VisualTestContext, WindowVisibility};
use std::prelude::v1::test;

fn opened(rig: &Rig, cx: &mut TestAppContext) -> (Entity<Workspace>, VisualTestContext) {
    let state = State {
        folder: Some(rig.at("one")),
        ..State::default()
    };
    let (workspace, mut window) = rig.open(state, cx);
    workspace.update(&mut window, |this, cx| {
        this.notifier
            .update(cx, |notifier, _| notifier.make_tray = Tray::made_up);
    });
    (workspace, window)
}

fn works(
    workspace: &Entity<Workspace>,
    at: PathBuf,
    id: &str,
    window: &mut VisualTestContext,
) -> Entity<SessionTab> {
    let (_, agent) = run(workspace, &at, window);
    agent.update(window, |agent, _| {
        rests_with(agent, 0);
        agent.id = Some(id.to_owned());
    });
    workspace.update(window, |this, cx| {
        this.hub
            .update(cx, |hub, _| hub.index.sessions.push(record(id)));
    });
    agent
}

fn state(
    workspace: &Entity<Workspace>,
    states: &[(&str, Activity)],
    window: &mut VisualTestContext,
) {
    workspace.update(window, |this, cx| {
        this.hub.update(cx, |hub, cx| {
            let mut live = hub.live.clone();
            live.sessions = states
                .iter()
                .map(|(id, activity)| LiveSession {
                    activity: *activity,
                    since_ms: now_ms() - 60 * 60_000,
                    ..live_session(id, None)
                })
                .collect();
            hub.hear(live, cx);
        });
    });
    window.run_until_parked();
}

fn reason(workspace: &Entity<Workspace>, window: &mut VisualTestContext) -> (bool, String) {
    workspace.update(window, |this, cx| this.why_not(false, cx))
}

fn asks(workspace: &Entity<Workspace>, window: &mut VisualTestContext) {
    let leaves = workspace.update_in(window, |this, window, cx| this.may_leave(window, cx));
    assert!(!leaves);
    window.run_until_parked();
    window.update(|window, cx| assert!(window.has_active_dialog(cx)));
}

fn keeps_running(workspace: &Entity<Workspace>, window: &mut VisualTestContext) {
    asks(workspace, window);
    window.simulate_keystrokes("enter");
    let keystroke = Keystroke::parse("enter").unwrap();
    window.simulate_event(KeyUpEvent { keystroke });
    window.run_until_parked();
    window.update(|window, cx| assert!(!window.has_active_dialog(cx)));
    window.simulate_visibility_change(WindowVisibility::Hidden);
    seconds(2, window);
}

fn seconds(count: usize, window: &mut VisualTestContext) {
    for _ in 0..count {
        window.executor().advance_clock(Duration::from_secs(1));
        window.run_until_parked();
    }
}

fn says(workspace: &Entity<Workspace>, window: &VisualTestContext) -> Option<String> {
    workspace.read_with(window, |this, cx| this.hub.read(cx).restarting.says())
}

fn drop_all(workspace: &Entity<Workspace>, window: &mut VisualTestContext) {
    workspace.update_in(window, |this, window, cx| {
        this.hub.update(cx, |hub, cx| hub.stop_waiting(cx));
        for tab in this.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>() {
            this.drop_tab(tab, window, cx);
        }
    });
    seconds(3, window);
}

#[gpui_kit::test]
fn closing_with_nothing_at_work_asks_nothing(cx: &mut TestAppContext) {
    let rig = Rig::new("closes-quietly", cx);
    let (workspace, mut window) = opened(&rig, cx);
    let agent = works(&workspace, rig.at("one"), "one", &mut window);
    state(&workspace, &[("one", Activity::Finished)], &mut window);
    assert_eq!(reason(&workspace, &mut window), (false, String::new()));
    workspace.update_in(&mut window, |this, window, cx| {
        assert!(this.may_leave(window, cx) && !window.has_active_dialog(cx));
    });
    drop_all(&workspace, &mut window);
    drop((agent, workspace));
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn closing_names_all_that_works_and_closes_after_the_last(cx: &mut TestAppContext) {
    let rig = Rig::new("closes-after-the-last", cx);
    let (workspace, mut window) = opened(&rig, cx);
    let first = works(&workspace, rig.at("one"), "one", &mut window);
    state(&workspace, &[("one", Activity::Working)], &mut window);
    let still = "1 agent is still working.";
    assert_eq!(reason(&workspace, &mut window), (true, still.to_owned()));
    state(&workspace, &[("one", Activity::Waiting)], &mut window);
    let still = "1 task is still running.";
    assert_eq!(reason(&workspace, &mut window), (true, still.to_owned()));

    let second = works(&workspace, rig.at("two"), "two", &mut window);
    let (_, command) = run(&workspace, &rig.at("three"), &mut window);
    let both = [("one", Activity::Working), ("two", Activity::Working)];
    state(&workspace, &both, &mut window);
    let still = "2 agents are still working. 1 command is still running.";
    assert_eq!(reason(&workspace, &mut window), (true, still.to_owned()));

    asks(&workspace, &mut window);
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    assert_eq!(says(&workspace, &window), None);

    keeps_running(&workspace, &mut window);
    let waits = "Closes when idle · 2 agents working, 1 command running";
    assert_eq!(says(&workspace, &window).as_deref(), Some(waits));
    workspace.read_with(&window, |this, cx| {
        assert_eq!(this.window_title(cx), format!("{waits} - {TITLE}"));
    });

    let one = [("one", Activity::NeedsYou), ("two", Activity::Finished)];
    state(&workspace, &one, &mut window);
    command.update(&mut window, |command, cx| command.stop(cx));
    until(&mut window, |window| {
        says(&workspace, window).as_deref() == Some("Closes when idle · 1 needs you")
    });
    seconds(20 * 60, &mut window);
    let waits = says(&workspace, &window);
    assert_eq!(waits.as_deref(), Some("Closes when idle · 1 needs you"));

    drop((first, second, command));
    state(&workspace, &[("one", Activity::Finished)], &mut window);
    seconds(2, &mut window);
    assert!(
        says(&workspace, &window)
            .unwrap()
            .starts_with("Closing in ")
    );
    drop(workspace);
    seconds(6, &mut window);
    assert!(cx.windows().is_empty());
    assert!(!RESTART.load(Ordering::Relaxed));
    rig.remove();
}

#[gpui_kit::test]
fn opening_lattice_again_ends_the_wait(cx: &mut TestAppContext) {
    let rig = Rig::new("opens-again", cx);
    let (workspace, mut window) = opened(&rig, cx);
    let agent = works(&workspace, rig.at("one"), "one", &mut window);
    state(&workspace, &[("one", Activity::Working)], &mut window);
    keeps_running(&workspace, &mut window);
    assert!(says(&workspace, &window).is_some());
    window.simulate_visibility_change(WindowVisibility::Visible);
    window.run_until_parked();
    assert_eq!(says(&workspace, &window), None);
    state(&workspace, &[("one", Activity::Finished)], &mut window);
    seconds(20, &mut window);
    assert_eq!(cx.windows().len(), 1);
    drop_all(&workspace, &mut window);
    drop((agent, workspace));
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn an_unsaved_file_is_named_and_keeps_lattice_open(cx: &mut TestAppContext) {
    let rig = Rig::new("closes-unsaved", cx);
    let (workspace, mut window) = opened(&rig, cx);
    let path = rig.at("one/d.txt");
    std::fs::write(&path, "").unwrap();
    let file = workspace.update_in(&mut window, |this, window, cx| {
        this.open(Open::File(path), window, cx);
        let Some(View::File(file)) = this.active_view() else {
            panic!("the file is open");
        };
        file.clone()
    });
    until(&mut window, |window| {
        file.read_with(window, |file, _| file.is_saved())
    });
    window.simulate_input("More ");
    window.run_until_parked();
    assert!(file.read_with(&window, |file, _| file.unsaved));
    assert_eq!(reason(&workspace, &mut window), (false, String::new()));

    let agent = works(&workspace, rig.at("one"), "one", &mut window);
    state(&workspace, &[("one", Activity::Working)], &mut window);
    let told = "1 agent is still working. \
        1 file has unsaved edits, so Lattice won't close by itself.";
    assert_eq!(reason(&workspace, &mut window), (true, told.to_owned()));
    keeps_running(&workspace, &mut window);
    let waits = "Closes when idle · 1 agent working, unsaved changes";
    assert_eq!(says(&workspace, &window).as_deref(), Some(waits));
    state(&workspace, &[("one", Activity::Finished)], &mut window);
    seconds(60, &mut window);
    let waits = "Closes when idle · unsaved changes";
    assert_eq!(says(&workspace, &window).as_deref(), Some(waits));

    file.update(&mut window, |file, cx| file.save(cx));
    until(&mut window, |window| {
        file.read_with(window, |file, _| file.is_saved())
    });
    drop((file, agent, workspace));
    seconds(12, &mut window);
    assert!(cx.windows().is_empty());
    rig.remove();
}

#[gpui_kit::test]
fn a_call_and_an_update_are_named_and_an_update_is_waited_for(cx: &mut TestAppContext) {
    let rig = Rig::new("closes-in-a-call", cx);
    let (workspace, mut window) = opened(&rig, cx);
    let hub = workspace.read_with(&window, |this, _| this.hub.clone());
    let agent = works(&workspace, rig.at("one"), "one", &mut window);
    state(&workspace, &[("one", Activity::Idle)], &mut window);
    agent.update(&mut window, |agent, cx| agent.called(&Called::Calling, cx));
    let call = "Your call will end.";
    assert_eq!(reason(&workspace, &mut window), (false, call.to_owned()));
    hub.update(&mut window, |hub, _| hub.update = Update::put_in_place());
    let told = "Your call will end. An update is being put in place.";
    assert_eq!(reason(&workspace, &mut window), (false, told.to_owned()));
    asks(&workspace, &mut window);
    window.update(|window, cx| window.close_dialog(cx));

    state(&workspace, &[("one", Activity::Working)], &mut window);
    let told = format!("1 agent is still working. {told}");
    assert_eq!(reason(&workspace, &mut window), (true, told));
    keeps_running(&workspace, &mut window);
    agent.update(&mut window, |agent, cx| {
        agent.called(&Called::Over(None), cx);
    });
    state(&workspace, &[("one", Activity::Finished)], &mut window);
    seconds(20, &mut window);
    assert_eq!(
        says(&workspace, &window).as_deref(),
        Some("Closes when idle")
    );
    hub.update(&mut window, |hub, cx| {
        hub.update = Update::default();
        cx.notify();
    });
    drop((agent, hub, workspace));
    seconds(8, &mut window);
    assert!(cx.windows().is_empty());
    rig.remove();
}

#[gpui_kit::test]
fn without_beacon_an_agent_that_asks_is_told_and_waited_for(cx: &mut TestAppContext) {
    let rig = Rig::new("closes-without-beacon", cx);
    let (workspace, mut window) = opened(&rig, cx);
    let (hub, notifier) =
        workspace.read_with(&window, |this, _| (this.hub.clone(), this.notifier.clone()));
    hub.update(&mut window, |hub, _| {
        hub.settings.custom.switch("beacon", false);
    });
    let agent = works(&workspace, rig.at("one"), "one", &mut window);
    state(&workspace, &[("one", Activity::Working)], &mut window);
    keeps_running(&workspace, &mut window);
    let told = |window: &VisualTestContext| {
        notifier.read_with(window, |notifier, _| notifier.says().map(str::to_owned))
    };
    assert_eq!(told(&window), None);
    state(&workspace, &[("one", Activity::NeedsYou)], &mut window);
    seconds(3, &mut window);
    let title = agent.read_with(&window, |agent, cx| agent.title(cx));
    assert_eq!(told(&window), Some(format!("{title} needs you")));
    state(&workspace, &[("one", Activity::Working)], &mut window);
    seconds(3, &mut window);
    assert_eq!(told(&window), None);
    drop_all(&workspace, &mut window);
    drop((agent, hub, notifier, workspace));
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn without_a_tray_the_window_is_not_hidden(cx: &mut TestAppContext) {
    let rig = Rig::new("closes-without-tray", cx);
    let (workspace, mut window) = opened(&rig, cx);
    let agent = works(&workspace, rig.at("one"), "one", &mut window);
    state(&workspace, &[("one", Activity::Working)], &mut window);
    let has_tray = |window: &mut VisualTestContext| {
        workspace.update(window, |this, cx| {
            this.hub.update(cx, |hub, cx| hub.close_when_idle(cx));
            this.notifier
                .update(cx, |notifier, cx| notifier.waits_in_tray(cx))
        })
    };
    assert!(has_tray(&mut window));
    workspace.update(&mut window, |this, cx| {
        this.hub.update(cx, |hub, cx| hub.stop_waiting(cx));
    });
    window.run_until_parked();
    workspace.update(&mut window, |this, cx| {
        this.notifier
            .update(cx, |notifier, _| notifier.make_tray = || None);
    });
    assert!(!has_tray(&mut window));
    drop_all(&workspace, &mut window);
    drop((agent, workspace));
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn quitting_counts_every_window_and_the_tray_stops_them_all(cx: &mut TestAppContext) {
    let rig = Rig::new("closes-two-windows", cx);
    let (workspace, mut window) = opened(&rig, cx);
    let (_, here) = run(&workspace, &rig.at("one"), &mut window);
    workspace.update_in(&mut window, |this, window, cx| {
        this.open(Open::Workspace(rig.at("two")), window, cx);
    });
    let (_, there) = run(&workspace, &rig.at("two"), &mut window);
    workspace.update_in(&mut window, |this, window, cx| {
        this.move_out(this.spaces[1].id, window, cx);
    });
    window.run_until_parked();
    let (other, mut beside) = enter(&screens(&workspace, cx)[1], cx);
    let still = "2 commands are still running.";
    for (this, window) in [(&workspace, &mut window), (&other, &mut beside)] {
        assert_eq!(reason(this, window), (true, still.to_owned()));
    }
    workspace.update_in(&mut window, |this, window, cx| this.quit(window, cx));
    window.run_until_parked();
    window.simulate_keystrokes("enter");
    let keystroke = Keystroke::parse("enter").unwrap();
    window.simulate_event(KeyUpEvent { keystroke });
    window.run_until_parked();
    seconds(2, &mut window);
    let waits = "Closes when idle · 2 commands running";
    assert_eq!(says(&workspace, &window).as_deref(), Some(waits));
    let notifier = workspace.read_with(&window, |this, _| this.notifier.clone());
    notifier.update(&mut window, |_, cx| cx.emit(NotifierEvent::StopAndClose));
    drop((here, there, notifier, workspace, other));
    seconds(3, &mut window);
    assert!(cx.windows().is_empty());
    rig.remove();
}
