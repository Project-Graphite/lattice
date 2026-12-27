use super::beside::tests::started;
use super::spaces::tests::{Rig, shut};
use super::*;
use crate::settings::State;
use gpui_kit::component::WindowExt;
use gpui_kit::{TestAppContext, VisualTestContext};
use std::prelude::v1::test;

fn greet_without_agents(workspace: &Entity<Workspace>, window: &mut VisualTestContext) -> bool {
    workspace.update_in(window, |this, window, cx| {
        this.hub.update(cx, |hub, _| {
            hub.programs = [const { None }; 3];
            hub.installed.clear();
        });
        this.greet(window, cx);
    });
    window.run_until_parked();
    window.update(|window, cx| window.has_active_dialog(cx))
}

#[gpui_kit::test]
fn the_setup_opens_by_itself_until_it_is_closed_once(cx: &mut TestAppContext) {
    let rig = Rig::new("welcome", cx);
    let (workspace, mut window) = rig.open(State::default(), cx);
    let welcomed = |cx: &VisualTestContext| {
        workspace.read_with(cx, |this, cx| this.hub.read(cx).state.welcomed)
    };
    assert_eq!(welcomed(&window), Some(false));
    assert!(greet_without_agents(&workspace, &mut window));
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(welcomed(&window), Some(true));
    assert!(!greet_without_agents(&workspace, &mut window));
    window.dispatch_action(SetUpAgents);
    window.run_until_parked();
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    drop(workspace);
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn someone_who_used_lattice_before_sees_it_only_without_any_agent(cx: &mut TestAppContext) {
    let rig = Rig::new("welcome-known", cx);
    let (workspace, mut window) = rig.open(started(&rig), cx);
    workspace.update_in(&mut window, |this, window, cx| {
        this.hub.update(cx, |hub, _| {
            assert_eq!(hub.state.welcomed, None);
            hub.installed = vec![Agent::Claude];
        });
        this.greet(window, cx);
    });
    window.run_until_parked();
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    assert!(greet_without_agents(&workspace, &mut window));
    drop(workspace);
    shut(&mut window);
    rig.remove();
}
