use super::saved::SavedSpace;
use super::spaces::tests::{Rig, files, shut};
use super::*;
use crate::agents::{Origin, SessionRecord};
use crate::alerts::Entry;
use crate::alerts::tests::session as live_session;
use crate::groups::Member;
use crate::panes::Tree;
use crate::settings::{SavedPane, State};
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
        tabs: vec![tab("one"), tab("two"), rig.file("one/a.md")],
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
            panes: Some(Tree::Pane(SavedPane {
                tabs: vec![tab("one"), tab("two")],
                ..SavedPane::default()
            })),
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
fn a_new_group_asks_for_its_name_first(cx: &mut TestAppContext) {
    let rig = Rig::new("named", cx);
    let state = State {
        tabs: vec![rig.file("one/a.md"), rig.file("one/b.md")],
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
