use super::saved::SavedSpace;
use super::spaces::tests::{Rig, files, names, pane, run, shut};
use super::*;
use crate::agents::{Origin, SessionRecord};
use crate::alerts::tests::{live, session};
use crate::alerts::{Entry, FINISHED};
use crate::groups::Member;
use crate::mods::{self, MANIFEST};
use crate::settings::{AlertsFrom, Corners, State, TopStrip, WorkspaceSettings};
use crate::ui::windows::Screens;
use gpui_kit::{TestAppContext, VisualTestContext};
use std::prelude::v1::test;
use std::time::Instant;

fn two_open(rig: &Rig, cx: &mut TestAppContext) -> (Entity<Workspace>, VisualTestContext) {
    two_open_with(vec![rig.file("one/a.md")], rig, cx)
}

fn two_open_with(
    tabs: Vec<SavedTab>,
    rig: &Rig,
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, VisualTestContext) {
    let state = State {
        panes: pane(tabs, 1),
        folder: Some(rig.at("one")),
        ..State::default()
    };
    let (workspace, mut window) = rig.open(state, cx);
    let began = Instant::now();
    while workspace.read_with(&window, |this, cx| this.hub.read(cx).index.today == 0) {
        assert!(began.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(10));
        window.run_until_parked();
    }
    workspace.update_in(&mut window, |this, window, cx| {
        this.hub.update(cx, |hub, _| {
            hub.index.sessions = ["one", "two", "three"]
                .map(|name| SessionRecord {
                    id: name.to_owned(),
                    agent: Agent::Antigravity,
                    title: name.to_owned(),
                    cwd: Some(rig.at(name)),
                    branch: None,
                    model: None,
                    updated_ms: 0,
                    origin: Origin::Terminal,
                    archived: false,
                    transcript: PathBuf::new(),
                    tally: Default::default(),
                })
                .to_vec();
        });
        this.open(Open::Workspace(rig.at("two")), window, cx);
        this.open(Open::File(rig.at("two/b.md")), window, cx);
        assert_eq!(names(this), ["one", "two"]);
    });
    window.run_until_parked();
    (workspace, window)
}

fn seen(this: &Workspace, cx: &App) -> Vec<String> {
    let hub = this.hub.read(cx);
    let sight = this.desk.read(cx).sight(hub);
    let sessions = hub.index.sessions.iter();
    sessions
        .filter(|session| sight.has(&session.id, session.cwd.as_deref()))
        .map(|session| session.id.clone())
        .collect()
}

#[gpui_kit::test]
fn a_closed_workspace_keeps_its_sessions_and_opening_one_brings_it_back(cx: &mut TestAppContext) {
    let rig = Rig::new("apart-closed", cx);
    let (workspace, mut window) = two_open(&rig, cx);
    workspace.update_in(&mut window, |this, window, cx| {
        assert_eq!(seen(this, cx), ["two"]);
        let second = this.spaces[1].id;
        this.close_space(second, window, cx);
        assert_eq!(names(this), ["one"]);
        assert_eq!(seen(this, cx), ["one"]);
        this.open(Open::Session("two".to_owned()), window, cx);
        assert_eq!(names(this), ["one", "two"]);
        assert_eq!((this.shown, this.spaces[1].id), (1, second));
        assert_eq!(files(this, 1, cx).len(), 2);
        assert_eq!(seen(this, cx), ["two"]);
    });
    drop(workspace);
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn a_session_left_open_in_another_workspace_moves_home_when_opened_there(cx: &mut TestAppContext) {
    let rig = Rig::new("apart-stray", cx);
    let stray = SavedTab::Session {
        id: "two".to_owned(),
    };
    let (workspace, mut window) = two_open_with(vec![rig.file("one/a.md"), stray], &rig, cx);
    workspace.update_in(&mut window, |this, window, cx| {
        let tab = this.tabs_of(0)[1];
        assert_eq!(this.shown, 1);
        this.open(Open::Session("two".to_owned()), window, cx);
        assert_eq!((this.shown, this.active()), (1, Some(tab)));
        assert_eq!(files(this, 0, cx), ["a.md"]);
        assert_eq!(files(this, 1, cx).len(), 2);
    });
    drop(workspace);
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn a_session_started_with_a_message_goes_to_its_own_workspace(cx: &mut TestAppContext) {
    let rig = Rig::new("apart-asked", cx);
    let (workspace, mut window) = two_open(&rig, cx);
    workspace.update_in(&mut window, |this, window, cx| {
        for (project, shown) in [("one", 0), ("two", 1), ("three", 1)] {
            let ask = Open::Ask {
                agent: Agent::Antigravity,
                cwd: rig.at(project),
                prompt: "Begin".to_owned(),
                picks: Default::default(),
            };
            assert!(this.elsewhere(&ask, cx).is_none());
            this.route(&ask, window, cx);
            assert_eq!(this.shown, shown, "{project}");
        }
    });
    drop(workspace);
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn a_workspace_takes_its_layouts_along_and_shortcuts_return_to_the_last_one(
    cx: &mut TestAppContext,
) {
    let rig = Rig::new("apart-layouts", cx);
    let (workspace, mut window) = two_open(&rig, cx);
    workspace.read_with(&window, |this, cx| assert!(!this.has_switcher(cx)));
    window.simulate_keystrokes("ctrl-alt-l");
    window.simulate_keystrokes("down down enter");
    window.run_until_parked();
    workspace.read_with(&window, |this, cx| {
        assert_eq!(names(this), ["one", "two", "two 2"]);
        assert_eq!(this.shown, 2);
        assert!(this.has_switcher(cx));
    });
    for (keys, shown) in [
        ("ctrl-alt-1", 0),
        ("ctrl-alt-2", 2),
        ("ctrl-alt-pagedown", 0),
        ("ctrl-alt-pageup", 2),
        ("ctrl-alt-3", 2),
    ] {
        window.simulate_keystrokes(keys);
        workspace.read_with(&window, |this, cx| {
            assert_eq!(this.shown, shown, "{keys}");
            assert_eq!(this.has_switcher(cx), shown == 2, "{keys}");
        });
    }
    workspace.update_in(&mut window, |this, window, cx| {
        this.open(Open::File(rig.at("two/c.md")), window, cx);
        let second = this.spaces[1].id;
        this.close_space(second, window, cx);
        assert_eq!(names(this), ["one"]);
        assert_eq!(files(this, 0, cx), ["a.md"]);
        this.close_space(this.spaces[0].id, window, cx);
        assert_eq!(names(this), ["one"]);
        this.open(Open::Workspace(rig.at("two")), window, cx);
        assert_eq!(names(this), ["one", "two", "two 2"]);
        assert_eq!(files(this, 1, cx), ["b.md"]);
        assert_eq!(files(this, 2, cx), ["c.md"]);
        assert!(this.hub.read(cx).screens.recent.is_empty());
    });
    drop(workspace);
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn the_current_folder_stays_inside_the_workspace(cx: &mut TestAppContext) {
    let rig = Rig::new("apart-folder", cx);
    let (workspace, mut window) = two_open(&rig, cx);
    let deep = rig.at("one/deep");
    std::fs::create_dir_all(&deep).unwrap();
    window.simulate_keystrokes("ctrl-alt-1");
    workspace.update_in(&mut window, |this, window, cx| {
        this.work_in(deep.clone(), window, cx);
        assert_eq!(this.spaces[0].folders, [rig.at("one")]);
        assert_eq!(this.desk.read(cx).folder, Some(deep.clone()));
        let known = this.desk.read(cx).known_folders(cx);
        assert!(known.contains(&deep) && !known.contains(&rig.at("two")));
        assert_eq!(this.desk.read(cx).start_folder(), Some(&deep));
        this.desk
            .update(cx, |desk, cx| desk.set_folder(deep.clone(), cx));
        assert_eq!(this.desk.read(cx).folder, Some(deep.clone()));
        assert_eq!(this.desk.read(cx).start_folder(), Some(&rig.at("one")));
        let known = this.desk.read(cx).known_folders(cx);
        assert_eq!(known[..2], [rig.at("one"), deep.clone()]);
    });
    let (_, program) = run(&workspace, &rig.at("two"), &mut window);
    workspace.update(&mut window, |this, cx| {
        assert_eq!(this.shown, 0);
        assert_eq!(program.read(cx).cwd, Some(rig.at("two")));
        assert_eq!(this.desk.read(cx).folder, Some(deep.clone()));
        this.hub
            .update(cx, |hub, cx| hub.set_folder(rig.at("two"), cx));
    });
    window.run_until_parked();
    let mut saved = workspace.update_in(&mut window, |this, window, cx| {
        assert_eq!(this.shown, 1);
        this.show_space(0, window, cx);
        this.hub.read(cx).state.clone()
    });
    drop((workspace, program));
    shut(&mut window);
    saved.folder = Some(rig.at("two"));
    let (workspace, mut window) = rig.open(saved, cx);
    workspace.read_with(&window, |this, cx| {
        assert_eq!(this.shown, 0);
        assert_eq!(this.desk.read(cx).folder, Some(rig.at("one")));
    });
    drop(workspace);
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn search_groups_and_going_back_stay_in_the_workspace(cx: &mut TestAppContext) {
    let rig = Rig::new("apart-search", cx);
    let (workspace, mut window) = two_open(&rig, cx);
    window.simulate_keystrokes("ctrl-alt-1");
    workspace.update_in(&mut window, |this, window, cx| {
        this.activate(None, window, cx);
        let found = |kind: Kind| {
            let choices = this.choices(cx);
            let texts = choices.into_iter().filter(|choice| choice.kind == kind);
            texts.map(|choice| choice.text).collect::<Vec<_>>()
        };
        assert_eq!(found(Kind::Tab), ["a.md"]);
        assert_eq!(found(Kind::Beside), ["two"]);
        assert!(found(Kind::Workspace).is_empty());
        this.hub.update(cx, |hub, _| {
            for id in ["one", "two", "three"] {
                let session = Member::Session {
                    id: id.to_owned(),
                    name: id.to_owned(),
                    agent: None,
                };
                hub.state.groups.create(id, vec![session]);
            }
        });
        let groups = this.desk.read(cx).groups(this.hub.read(cx));
        let held = groups.map(|group| group.members[0].name());
        assert_eq!(held.collect::<Vec<_>>(), ["one", "three"]);
    });
    for _ in 0..4 {
        window.simulate_keystrokes("alt-left");
        window.run_until_parked();
        workspace.read_with(&window, |this, _| assert_eq!(this.shown, 0));
    }
    drop(workspace);
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn alerts_of_another_workspace_stay_there_until_an_agent_waits(cx: &mut TestAppContext) {
    let rig = Rig::new("apart-alerts", cx);
    let (workspace, mut window) = two_open(&rig, cx);
    window.simulate_keystrokes("ctrl-alt-1");
    workspace.update(&mut window, |this, cx| {
        let desk = this.desk.clone();
        this.hub.update(cx, |hub, cx| {
            let at = |project: &str, key: &str, needs| {
                let mut session = session(key, needs);
                session.cwd = Some(rig.at(project));
                session
            };
            hub.live = live(vec![
                at("one", "one", None),
                at("two", "two", None),
                at("two", "done", Some(FINISHED)),
                at("two", "asks", Some("has a question")),
                at("three", "three", Some(FINISHED)),
            ]);
            let shown = hub.in_use().sessions;
            let ids = shown.iter().map(|session| session.id.as_str());
            assert_eq!(ids.collect::<Vec<_>>(), ["one", "asks", "three"]);
            let entry = |session: Option<&str>| Entry {
                at_ms: 0,
                session: session.map(str::to_owned),
                title: String::new(),
                what: String::new(),
                detail: String::new(),
            };
            let entries = [Some("two"), Some("one"), None].map(entry);
            hub.keep_alerts(entries.to_vec(), cx);
            let sight = desk.read(cx).sight(hub);
            let listed = hub.alerts(sight);
            assert_eq!(listed, [entry(None), entry(Some("one"))]);
            hub.clear_alerts(&listed, cx);
            assert_eq!(hub.log.entries, [entry(Some("two"))]);
        });
    });
    drop(workspace);
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn the_workspace_menu_goes_to_open_and_closed_workspaces(cx: &mut TestAppContext) {
    let rig = Rig::new("apart-menu", cx);
    let (workspace, mut window) = two_open(&rig, cx);
    let choose = |keys: &str, window: &mut VisualTestContext| {
        workspace.update_in(window, |this, window, cx| {
            let menu = this.workspaces_menu(window, cx);
            this.show_menu(point(px(20.), px(880.)), menu, window, cx);
        });
        window.run_until_parked();
        window.simulate_keystrokes(keys);
        window.run_until_parked();
        workspace.read_with(window, |this, _| assert!(this.menu.is_none()));
    };
    choose("down enter", &mut window);
    workspace.update_in(&mut window, |this, window, cx| {
        assert_eq!(this.shown, 0);
        this.close_space(this.spaces[1].id, window, cx);
        assert_eq!(names(this), ["one"]);
    });
    choose("down down enter", &mut window);
    workspace.read_with(&window, |this, cx| {
        assert_eq!(names(this), ["one", "two"]);
        assert_eq!(files(this, this.shown, cx), ["b.md"]);
    });
    drop(workspace);
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn the_settings_decide_how_far_workspaces_are_apart(cx: &mut TestAppContext) {
    let rig = Rig::new("apart-rules", cx);
    let (workspace, mut window) = two_open(&rig, cx);
    let rule = |change: fn(&mut WorkspaceSettings), window: &mut VisualTestContext| {
        workspace.update(window, |this, cx| {
            this.hub.update(cx, |hub, cx| {
                hub.change_settings(
                    |settings| {
                        settings.workspaces = WorkspaceSettings::default();
                        change(&mut settings.workspaces);
                    },
                    cx,
                );
            });
        });
        window.run_until_parked();
    };
    let told = |window: &VisualTestContext| {
        workspace.read_with(window, |this, cx| {
            let sessions = this.hub.read(cx).in_use().sessions;
            sessions
                .into_iter()
                .map(|session| session.id)
                .collect::<Vec<_>>()
        })
    };
    workspace.update(&mut window, |this, cx| {
        this.hub.update(cx, |hub, _| {
            let at = |project: &str, needs| {
                let mut session = session(project, needs);
                session.cwd = Some(rig.at(project));
                session
            };
            hub.live = live(vec![at("one", None), at("two", None)]);
            hub.live.sessions[0].activity = Activity::NeedsYou;
        });
        assert_eq!(seen(this, cx), ["two"]);
        assert!(!this.has_switcher(cx));
    });
    rule(|rules| rules.alerts = AlertsFrom::OnScreen, &mut window);
    assert_eq!(told(&window), ["two"]);
    rule(|rules| rules.alerts = AlertsFrom::Everywhere, &mut window);
    assert_eq!(told(&window), ["one", "two"]);
    rule(|rules| rules.strip = TopStrip::Workspaces, &mut window);
    workspace.read_with(&window, |this, cx| assert!(this.has_switcher(cx)));
    rule(|rules| rules.keep_apart = false, &mut window);
    workspace.read_with(&window, |this, cx| {
        assert_eq!(seen(this, cx), ["one", "two", "three"]);
        assert!(!this.has_switcher(cx));
    });
    rule(|_| {}, &mut window);
    workspace.update_in(&mut window, |this, window, cx| {
        assert_eq!(seen(this, cx), ["two"]);
        this.close_space(this.spaces[0].id, window, cx);
        assert_eq!(names(this), ["two"]);
        assert_eq!(seen(this, cx), ["two"]);
        assert_eq!(this.hub.read(cx).screens.recent.len(), 1);
    });
    drop(workspace);
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn a_mod_shows_only_in_the_workspaces_it_names(cx: &mut TestAppContext) {
    let rig = Rig::new("apart-mods", cx);
    let (workspace, mut window) = two_open(&rig, cx);
    let folder = rig.at("mods").join("tools");
    std::fs::create_dir_all(&folder).unwrap();
    let manifest = serde_json::json!({
        "name": "Tools",
        "only_in": [rig.at("one").join("server")],
        "panels": [{ "title": "Checks", "run": ["git", "--version"] }],
        "look": { "hide": ["workspace-strip"] },
    });
    std::fs::write(folder.join(MANIFEST), manifest.to_string()).unwrap();
    let found = mods::read(&folder);
    let key = ModPart::Panel.key("tools", 0);
    workspace.update(&mut window, |this, cx| {
        this.hub.update(cx, |hub, cx| {
            let consent = (found.id.clone(), found.fingerprint.clone());
            hub.mods = vec![found];
            hub.change_custom(|custom| custom.mods.extend([consent]), cx);
            hub.change_settings(
                |settings| settings.workspaces.strip = TopStrip::Workspaces,
                cx,
            );
        });
    });
    window.run_until_parked();
    workspace.update_in(&mut window, |this, window, cx| {
        assert!(!this.has_switcher(cx));
        for (at, shows) in [(1, false), (0, true)] {
            this.show_space(at, window, cx);
            let panels = this.offered(this.hub.read(cx).panels(), cx);
            assert_eq!(panels.iter().any(|panel| panel.key == key), shows);
            let choices = this.choices(cx);
            assert_eq!(choices.iter().any(|choice| choice.text == "Checks"), shows);
            this.run_mod(&key, window, cx);
            assert_eq!(this.shows(&key, window, cx), shows);
        }
        this.show_space(1, window, cx);
        assert!(!this.shows(&key, window, cx));
    });
    drop(workspace);
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn a_look_chosen_in_settings_wins_over_a_mods(cx: &mut TestAppContext) {
    let rig = Rig::new("apart-look", cx);
    let (workspace, mut window) = two_open(&rig, cx);
    let folder = rig.at("mods").join("plain");
    std::fs::create_dir_all(&folder).unwrap();
    let manifest = serde_json::json!({
        "name": "Plain",
        "look": { "radius": 4, "density": "comfortable" },
    });
    std::fs::write(folder.join(MANIFEST), manifest.to_string()).unwrap();
    let found = mods::read(&folder);
    let hub = workspace.read_with(&window, |this, _| this.hub.clone());
    hub.update(&mut window, |hub, cx| {
        let consent = (found.id.clone(), found.fingerprint.clone());
        hub.mods = vec![found];
        hub.change_custom(|custom| custom.mods.extend([consent]), cx);
        let shape = |hub: &Hub| (hub.look().radius, hub.look().compact);
        assert_eq!(shape(hub), (Some(4), Some(false)));
        hub.change_settings(
            |settings| {
                settings.corners = Corners::Round;
                settings.compact = true;
            },
            cx,
        );
        assert_eq!(shape(hub), (Some(12), Some(true)));
    });
    drop((workspace, hub));
    shut(&mut window);
    rig.remove();
}

#[test]
fn a_closed_workspace_counts_once_whatever_its_layouts() {
    let space = |id: u64, folder: &str, layouts: &[u64]| SavedSpace {
        id,
        folders: vec![PathBuf::from(folder)],
        layouts: layouts.to_vec(),
        ..SavedSpace::default()
    };
    let layout = |id: u64, folder: &str| SavedSpace {
        arranged: true,
        ..space(id, folder, &[])
    };
    let mut screens = Screens::default();
    let ids = |screens: &Screens| {
        let recent = screens.recent.iter();
        recent.map(|space| space.id).collect::<Vec<_>>()
    };
    screens.keep_closed(space(1, "a", &[]), Vec::new(), 2);
    let layouts = vec![layout(3, "b"), layout(4, "b")];
    screens.keep_closed(space(2, "b", &[3, 4]), layouts, 2);
    assert_eq!(ids(&screens), [2, 3, 4, 1]);
    screens.keep_closed(space(5, "c", &[]), Vec::new(), 2);
    assert_eq!(ids(&screens), [5, 2, 3, 4]);
    screens.keep_closed(space(6, "b", &[]), Vec::new(), 2);
    assert_eq!(ids(&screens), [6, 5]);
}
