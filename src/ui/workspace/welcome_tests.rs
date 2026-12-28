use super::beside::tests::started;
use super::spaces::tests::{Rig, shut};
use super::*;
use crate::installing::SignIn;
use crate::settings::State;
use crate::setup::{Kind, Place};
use crate::ui::missing::Stage;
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

fn made_up() -> [Option<PathBuf>; 3] {
    [const { None::<PathBuf> }; 3].map(|_| Some("made-up".into()))
}

fn greet_with(
    signed: Option<SignIn>,
    workspace: &Entity<Workspace>,
    window: &mut VisualTestContext,
) {
    workspace.update_in(window, |this, window, cx| {
        this.hub.update(cx, |hub, _| {
            hub.programs = made_up();
            hub.installed = Agent::ALL.to_vec();
        });
        this.greet(window, cx);
        this.hub.update(cx, |hub, cx| {
            hub.asking = [const { None }; 3];
            hub.signed = [signed; 3];
            cx.notify();
        });
    });
    window.run_until_parked();
}

fn has_setup(window: &mut VisualTestContext) -> bool {
    window.update(|window, cx| window.has_active_dialog(cx))
}

fn touring(workspace: &Entity<Workspace>, window: &mut VisualTestContext) -> (bool, bool) {
    workspace.update_in(window, |this, window, cx| {
        (this.tour.is_some(), this.tour_offer(window, cx).is_some())
    })
}

#[gpui_kit::test]
fn a_silent_agent_never_keeps_the_setup_away(cx: &mut TestAppContext) {
    let rig = Rig::new("welcome-silent", cx);
    let (workspace, mut window) = rig.open(State::default(), cx);
    greet_with(None, &workspace, &mut window);
    assert!(!has_setup(&mut window));
    window.executor().advance_clock(SETUP_WAITS);
    window.run_until_parked();
    assert!(has_setup(&mut window));
    workspace.read_with(&window, |this, cx| {
        let hub = this.hub.read(cx);
        assert_eq!(hub.stage(Agent::Codex, cx), Stage::Unread);
    });
    workspace.update(&mut window, |this, cx| {
        this.hub.update(cx, |hub, cx| {
            hub.signed = [Some(SignIn::Silent); 3];
            cx.notify();
        });
    });
    window.run_until_parked();
    assert!(has_setup(&mut window));
    assert_eq!(touring(&workspace, &mut window), (false, false));
    workspace.read_with(&window, |this, cx| {
        let stage = this.hub.read(cx).stage(Agent::Codex, cx);
        assert_eq!(stage.act(), Some("Try again"));
    });
    drop(workspace);
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn with_everything_ready_the_tour_starts_without_a_setup(cx: &mut TestAppContext) {
    let rig = Rig::new("welcome-ready", cx);
    let (workspace, mut window) = rig.open(State::default(), cx);
    greet_with(Some(SignIn::In), &workspace, &mut window);
    assert!(!has_setup(&mut window));
    assert_eq!(touring(&workspace, &mut window), (true, false));
    window.executor().advance_clock(SETUP_WAITS);
    window.run_until_parked();
    assert!(!has_setup(&mut window));
    workspace.update_in(&mut window, |this, window, cx| this.show_setup(window, cx));
    window.run_until_parked();
    assert!(has_setup(&mut window));
    assert_eq!(touring(&workspace, &mut window), (false, false));
    window.dispatch_action(TakeTour);
    window.run_until_parked();
    assert_eq!(touring(&workspace, &mut window), (false, false));
    drop(workspace);
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn after_an_update_the_tour_is_offered_until_it_is_seen_or_refused(cx: &mut TestAppContext) {
    let rig = Rig::new("welcome-update", cx);
    let (workspace, mut window) = rig.open(started(&rig), cx);
    greet_with(Some(SignIn::Out), &workspace, &mut window);
    assert!(!has_setup(&mut window));
    assert_eq!(touring(&workspace, &mut window), (false, true));
    workspace.update(&mut window, |this, cx| {
        this.hub.update(cx, |hub, _| hub.update.shown = true);
    });
    assert_eq!(touring(&workspace, &mut window), (false, false));
    workspace.update(&mut window, |this, cx| {
        this.hub.update(cx, |hub, _| hub.update.shown = false);
        this.see_tour(cx);
    });
    assert_eq!(touring(&workspace, &mut window), (false, false));
    let kept = workspace.read_with(&window, |this, cx| this.hub.read(cx).state.clone());
    assert_eq!(kept.toured, Some(true));
    drop(workspace);
    shut(&mut window);

    let (workspace, mut window) = rig.open(kept, cx);
    greet_with(Some(SignIn::Out), &workspace, &mut window);
    assert!(!has_setup(&mut window));
    assert_eq!(touring(&workspace, &mut window), (false, false));
    drop(workspace);
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn the_tour_never_covers_a_session_that_was_just_started(cx: &mut TestAppContext) {
    let rig = Rig::new("welcome-work", cx);
    let (workspace, mut window) = rig.open(State::default(), cx);
    greet_with(Some(SignIn::Out), &workspace, &mut window);
    assert!(has_setup(&mut window));
    workspace.update_in(&mut window, |this, window, cx| {
        let welcome = this.welcome.clone().unwrap();
        welcome.update(cx, |welcome, cx| welcome.close(window, cx));
        this.hub.update(cx, |hub, cx| {
            hub.open(Open::File(rig.at("one/a.md")), cx);
        });
    });
    window.run_until_parked();
    assert!(!has_setup(&mut window));
    assert_eq!(touring(&workspace, &mut window), (false, true));
    drop(workspace);
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn every_way_in_lands_on_the_right_agent(cx: &mut TestAppContext) {
    let rig = Rig::new("welcome-ways", cx);
    let (workspace, mut window) = rig.open(started(&rig), cx);
    let place = Place {
        agent: Agent::Codex,
        folder: rig.at("one"),
        account: None,
        home: rig.at("."),
    };
    for kind in [Kind::Servers, Kind::Rules] {
        workspace.update_in(&mut window, |this, _, cx| {
            this.hub.update(cx, |hub, cx| {
                let place = place.clone();
                let session = None;
                hub.open(
                    Open::Setup {
                        place,
                        kind,
                        session,
                    },
                    cx,
                );
            });
        });
        window.run_until_parked();
        workspace.read_with(&window, |this, cx| {
            let Some(View::Preferences(view)) = this.active_view() else {
                panic!("the settings are not open");
            };
            assert_eq!(
                view.read(cx).set_up_at(cx),
                Some((Agent::Codex, Some(kind)))
            );
        });
    }
    workspace.update_in(&mut window, |this, window, cx| {
        this.hub.update(cx, |hub, _| {
            hub.programs = [const { None }; 3];
            hub.installed.clear();
        });
        this.show_setup(window, cx);
        this.welcome(window, cx)
            .update(cx, |welcome, cx| welcome.set_up(Agent::Codex, window, cx));
    });
    window.run_until_parked();
    assert!(has_setup(&mut window));
    workspace.read_with(&window, |this, cx| {
        let welcome = this.welcome.as_ref().unwrap().read(cx);
        assert_eq!(welcome.shows_command(), Some(Agent::Codex));
    });
    drop(workspace);
    shut(&mut window);
    rig.remove();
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
            hub.programs = made_up();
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
