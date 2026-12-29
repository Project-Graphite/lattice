use super::spaces::tests::{Rig, run, shut};
use super::*;
use crate::settings::State;
use crate::ui::session::tests::rests_with;
use gpui_kit::TestAppContext;
use std::prelude::v1::test;

#[gpui_kit::test]
fn restarting_now_asks_first_and_enter_waits_instead(cx: &mut TestAppContext) {
    let rig = Rig::new("asks-to-restart", cx);
    let state = State {
        folder: Some(rig.at("one")),
        ..State::default()
    };
    let (workspace, mut window) = rig.open(state, cx);
    let hub = workspace.read_with(&window, |this, _| this.hub.clone());
    let (tab, agent) = run(&workspace, &rig.at("one"), &mut window);
    agent.update(&mut window, |agent, _| rests_with(agent, 1));
    for (key, waits) in [("escape", false), ("enter", true)] {
        hub.update(&mut window, |hub, cx| hub.restart_now(cx));
        window.run_until_parked();
        window.update(|window, cx| assert!(window.has_active_dialog(cx)));
        window.simulate_keystrokes(key);
        let keystroke = Keystroke::parse(key).unwrap();
        window.simulate_event(KeyUpEvent { keystroke });
        window.run_until_parked();
        window.update(|window, cx| assert!(!window.has_active_dialog(cx), "{key}"));
        assert_eq!(hub.read_with(&window, |hub, _| hub.restarting.waits), waits);
    }
    let said = hub.read_with(&window, |hub, _| hub.restarting.says());
    assert_eq!(said.unwrap(), "Restarts when idle · 1 task running");
    hub.update(&mut window, |hub, cx| hub.stop_waiting(cx));
    workspace.update_in(&mut window, |this, window, cx| {
        this.drop_tab(tab, window, cx);
    });
    drop((agent, workspace, hub));
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn a_terminal_comes_back_with_its_folder_and_never_its_command(cx: &mut TestAppContext) {
    let rig = Rig::new("comes-back-bare", cx);
    let state = State {
        folder: Some(rig.at("one")),
        ..State::default()
    };
    let (workspace, mut window) = rig.open(state, cx);
    let (tab, _) = run(&workspace, &rig.at("one"), &mut window);
    workspace.update_in(&mut window, |this, window, cx| {
        assert!(this.view(tab).unwrap().saved(cx).is_none());
        this.drop_tab(tab, window, cx);
        this.open(Open::Shell(Some(rig.at("two"))), window, cx);
        let shell = this.active().unwrap();
        let saved = this.view(shell).unwrap().saved(cx);
        assert!(matches!(saved, Some(SavedTab::Shell { cwd, .. }) if cwd == Some(rig.at("two"))));
        this.drop_tab(shell, window, cx);
    });
    drop(workspace);
    shut(&mut window);
    rig.remove();
}
