use super::beside::tests::{enter, screens};
use super::layout::Aim;
use super::spaces::tests::{Rig, pane, run, shut};
use super::*;
use crate::direct::call::Called;
use crate::settings::{Accent, Motion, State, WorkingMark};
use crate::tall::WindowLayout;
use crate::ui::motion;
use gpui_kit::{TestAppContext, VisualTestContext};
use std::prelude::v1::test;

const FILES: [&str; 6] = ["a", "b", "c", "d", "e", "f"];

fn rig(name: &str, count: usize, cx: &mut TestAppContext) -> (Rig, State) {
    let rig = Rig::new(name, cx);
    let files = FILES.map(|file| format!("one/{file}.md"));
    for file in &files {
        std::fs::write(rig.at(file), "# Title").unwrap();
    }
    let tabs = files[..count].iter().map(|file| rig.file(file)).collect();
    let state = State {
        panes: pane(tabs, 1),
        folder: Some(rig.at("one")),
        ..State::default()
    };
    (rig, state)
}

fn strip_of(this: &Workspace, pane: &Pane, cx: &App) -> String {
    let mut told = Vec::new();
    let mut at = 0;
    while let Some(&tab) = pane.tabs.get(at) {
        let named = |tab: &u64| {
            let title = this.entry(*tab).view.title(cx);
            let mark = if pane.active == Some(*tab) { "*" } else { "" };
            format!("{}{mark}", title.trim_end_matches(".md"))
        };
        match pane.group_of(tab) {
            Some(group) => {
                let tabs = pane.tabs[at..at + group.tabs.len()].to_vec();
                assert_eq!(tabs, group.tabs);
                let names = tabs.iter().map(named).collect::<Vec<_>>().join(" ");
                told.push(if group.folded {
                    format!("({names})")
                } else {
                    format!("[{names}]")
                });
                at += tabs.len();
            }
            None => {
                told.push(named(&tab));
                at += 1;
            }
        }
    }
    told.join(" ")
}

fn strip(this: &Workspace, cx: &App) -> String {
    strip_of(this, this.pane(this.focused), cx)
}

fn tab(this: &Workspace, name: &str, cx: &App) -> u64 {
    let title = format!("{name}.md");
    let tab = this.tabs.iter().find(|tab| tab.view.title(cx) == title);
    tab.unwrap().id
}

fn tabs(this: &Workspace, names: &str, cx: &App) -> Vec<u64> {
    names.split(' ').map(|name| tab(this, name, cx)).collect()
}

fn group(
    this: &mut Workspace,
    names: &str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> u64 {
    let tabs = tabs(this, names, cx);
    this.group_tabs(tabs, "Web".to_owned(), window, cx).unwrap()
}

fn kept(this: &mut Workspace, cx: &mut Context<Workspace>) -> State {
    this.remember(cx);
    this.hub.read(cx).state.clone()
}

fn facing(this: &Workspace, cx: &App) -> String {
    let shown = this.shown_tabs(cx).into_iter();
    let names = shown.map(|tab| this.entry(tab).view.title(cx).replace(".md", ""));
    names.collect::<Vec<_>>().join(" ")
}

fn done(rig: Rig, workspace: Entity<Workspace>, mut window: VisualTestContext) {
    drop(workspace);
    shut(&mut window);
    rig.remove();
}

#[gpui_kit::test]
fn a_tab_group_folds_is_passed_by_and_comes_back_after_a_restart(cx: &mut TestAppContext) {
    let (rig, state) = rig("tab-group-folds", 5, cx);
    let (workspace, mut window) = rig.open(state, cx);
    let saved = workspace.update_in(&mut window, |this, window, cx| {
        this.pick(tab(this, "b", cx), false, cx);
        this.pick(tab(this, "d", cx), false, cx);
        this.pick(tab(this, "a", cx), false, cx);
        let picked = this.picked_with(tab(this, "b", cx));
        assert_eq!(picked, tabs(this, "b d", cx));
        let web = this.group_tabs(picked, "Web".to_owned(), window, cx);
        let web = web.unwrap();
        assert!(this.picked.is_empty());
        assert_eq!(strip(this, cx), "a* [b d] c e");
        let docs = group(this, "e", window, cx);
        let colour = |id| this.tab_group(id).unwrap().colour;
        assert_ne!(colour(web), colour(docs));
        this.add_to_group(tabs(this, "c", cx), docs, window, cx);
        assert_eq!(strip(this, cx), "a* [b d] [e c]");

        this.activate(Some(tab(this, "d", cx)), window, cx);
        this.fold(web, window, cx);
        assert_eq!(strip(this, cx), "a (b d) [e* c]");
        this.step(-1, window, cx);
        assert_eq!(strip(this, cx), "a* (b d) [e c]");
        this.step(1, window, cx);
        assert_eq!(strip(this, cx), "a (b d) [e* c]");
        this.go_to(3, window, cx);
        assert_eq!(strip(this, cx), "a (b d) [e c*]");
        for _ in 0..4 {
            this.step_recent(1, window, cx);
            assert!(strip(this, cx).contains("(b d)"));
        }
        this.end_switching(cx);
        this.activate(Some(tab(this, "a", cx)), window, cx);
        kept(this, cx)
    });
    drop(workspace);
    shut(&mut window);

    let (workspace, mut window) = rig.open(saved.clone(), cx);
    workspace.update_in(&mut window, |this, window, cx| {
        assert_eq!(strip(this, cx), "a* (b d) [e c]");
        let groups = &this.pane(this.focused).groups;
        assert_eq!(groups[0].name, "Web");
        assert_eq!(groups[0].colour, Accent::Frost);
        let is_offered = |choice: &Choice| choice.text == "d.md";
        assert!(this.choices(cx).iter().any(is_offered));
        this.activate(Some(tab(this, "d", cx)), window, cx);
        assert_eq!(strip(this, cx), "a [b d*] [e c]");
        let ids = this.pane(this.focused).groups.iter().map(|group| group.id);
        let ids = ids.collect::<Vec<_>>();
        this.close_others(tab(this, "d", cx), window, cx);
        this.fold(ids[0], window, cx);
        assert_eq!(strip(this, cx), "(d)");
        assert!(this.active().is_none());
        this.fold(ids[0], window, cx);
        assert_eq!(strip(this, cx), "[d]");
        this.ungroup(ids[0], window, cx);
        assert_eq!(strip(this, cx), "d");
    });
    drop(workspace);
    shut(&mut window);

    let mut older = serde_json::to_value(&saved).unwrap();
    let panes = older["panes"]["pane"].as_object_mut().unwrap();
    assert_eq!(panes["groups"].as_array().unwrap().len(), 2);
    panes.remove("groups");
    let older = serde_json::from_value::<State>(older).unwrap();
    let (workspace, mut window) = rig.open(older, cx);
    workspace.update_in(&mut window, |this, _, cx| {
        assert_eq!(strip(this, cx), "a* b d e c");
    });
    done(rig, workspace, window);
}

#[gpui_kit::test]
fn tabs_of_a_group_show_side_by_side_and_focus_goes_to_one_of_them(cx: &mut TestAppContext) {
    let (rig, state) = rig("tab-group-side", 6, cx);
    let (workspace, mut window) = rig.open(state, cx);
    let saved = workspace.update_in(&mut window, |this, window, cx| {
        let all = group(this, "a b c d e", window, cx);
        assert!(!this.can_be_beside(this.tab_group(all).unwrap()));
        this.put_side_by_side(all, window, cx);
        assert_eq!(facing(this, cx), "a");
        this.leave_group(tab(this, "e", cx), window, cx);
        this.leave_group(tab(this, "d", cx), window, cx);
        assert_eq!(strip(this, cx), "[a* b c] d e f");
        this.put_side_by_side(all, window, cx);
        assert_eq!(facing(this, cx), "a b c");
        this.focus_side(Side::Right, window, cx);
        assert_eq!(strip(this, cx), "[a b* c] d e f");
        this.focus_side(Side::Right, window, cx);
        this.focus_side(Side::Right, window, cx);
        assert_eq!(strip(this, cx), "[a b c*] d e f");
        assert_eq!(this.active_file(cx), Some(rig.at("one/c.md")));
        this.come_to(tab(this, "a", cx), cx);
        assert_eq!(facing(this, cx), "a c b");

        this.close_active(window, cx);
        assert_eq!(strip(this, cx), "[b c*] d e f");
        assert_eq!(facing(this, cx), "c b");
        this.reopen_tab(window, cx);
        assert_eq!(strip(this, cx), "[b c a*] d e f");
        assert_eq!(facing(this, cx), "a c b");

        this.activate(Some(tab(this, "d", cx)), window, cx);
        assert_eq!(facing(this, cx), "d");
        this.add_to_group(tabs(this, "d", cx), all, window, cx);
        assert_eq!(facing(this, cx), "d a c b");
        let side = this.tab_group(all).unwrap().side.clone();
        assert!(matches!(side, Some(Tree::Split { across: false, .. })));
        this.close_active(window, cx);
        kept(this, cx)
    });
    drop(workspace);
    shut(&mut window);

    let (workspace, mut window) = rig.open(saved, cx);
    workspace.update_in(&mut window, |this, window, cx| {
        assert_eq!(facing(this, cx).split(' ').count(), 3);
        let id = this.pane(this.focused).groups[0].id;
        this.put_side_by_side(id, window, cx);
        this.put_side_by_side(id, window, cx);
        let known = this.pane(this.focused);
        for (w, h, layout, across) in [
            (1_000., 600., WindowLayout::Automatic, true),
            (1_036., 1_800., WindowLayout::Automatic, false),
            (1_036., 1_800., WindowLayout::Wide, true),
            (600., 500., WindowLayout::Automatic, false),
        ] {
            let area = Rect {
                w,
                h,
                ..Rect::default()
            };
            let (_, tree) = known.drawn_side(area, layout).unwrap();
            assert!(matches!(tree, Tree::Split { across: drawn, .. } if drawn == across));
        }
        this.put_side_by_side(id, window, cx);
        assert_eq!(facing(this, cx).split(' ').count(), 1);
        assert_eq!(this.tab_group(id).unwrap().tabs.len(), 3);
    });
    done(rig, workspace, window);
}

#[gpui_kit::test]
fn what_is_opened_from_a_group_joins_it_and_takes_the_part_of_its_kind(cx: &mut TestAppContext) {
    let (rig, state) = rig("tab-group-opens", 3, cx);
    let (workspace, mut window) = rig.open(state, cx);
    let (terminal, _) = run(&workspace, &rig.at("one"), &mut window);
    workspace.update_in(&mut window, |this, window, cx| {
        let open = |name: &str| Open::Kept(Box::new(Open::File(rig.at(&format!("one/{name}.md")))));
        let mut both = tabs(this, "a", cx);
        both.push(terminal);
        let id = this.group_tabs(both, String::new(), window, cx).unwrap();
        this.put_side_by_side(id, window, cx);
        this.activate(Some(terminal), window, cx);
        assert_eq!(facing(this, cx), "Program a");
        this.open(open("d"), window, cx);
        assert_eq!(strip(this, cx), "[a d* Program] b c");
        assert_eq!(facing(this, cx), "d Program");
        this.activate(Some(terminal), window, cx);
        this.open(open("a"), window, cx);
        assert_eq!(facing(this, cx), "a Program");
        this.open(open("b"), window, cx);
        assert_eq!(facing(this, cx), "b");
        this.open(open("e"), window, cx);
        assert_eq!(strip(this, cx).matches('[').count(), 1);
        assert!(strip(this, cx).ends_with("b e* c"));

        this.activate(Some(tab(this, "a", cx)), window, cx);
        this.open(Open::Shell(None), window, cx);
        assert!(this.group_with(this.active().unwrap()).is_none());
        this.into_group = Some(id);
        this.open(Open::Shell(Some(rig.at("two"))), window, cx);
        let made = this.group_with(this.active().unwrap());
        assert_eq!(made.map(|group| group.id), Some(id));
        assert!(this.into_group.is_none());
        this.drop_tab(terminal, window, cx);
    });
    done(rig, workspace, window);
}

#[gpui_kit::test]
fn what_an_agent_opens_only_joins_the_group_of_its_conversation(cx: &mut TestAppContext) {
    let (rig, state) = rig("tab-group-agents", 3, cx);
    let (workspace, mut window) = rig.open(state, cx);
    let (own, _) = run(&workspace, &rig.at("one"), &mut window);
    workspace.update_in(&mut window, |this, window, cx| {
        let file = |name: &str| Open::Kept(Box::new(Open::File(rig.at(&format!("one/{name}.md")))));
        let id = group(this, "a b", window, cx);
        this.put_side_by_side(id, window, cx);
        this.leave_group(tab(this, "b", cx), window, cx);
        this.add_to_group(tabs(this, "c", cx), id, window, cx);
        this.put_side_by_side(id, window, cx);
        this.activate(Some(tab(this, "a", cx)), window, cx);
        let shown = facing(this, cx);
        let made = this.place_for(own, file("d"), window, cx).unwrap();
        assert!(this.group_with(made).is_none());
        assert_eq!(facing(this, cx), shown);

        let id = this
            .group_tabs(vec![own, made], String::new(), window, cx)
            .unwrap();
        this.put_side_by_side(id, window, cx);
        this.activate(Some(own), window, cx);
        let shown = this.place_for(own, file("e"), window, cx).unwrap();
        assert_eq!(this.group_with(shown).map(|group| group.id), Some(id));
        assert_eq!(facing(this, cx), "Program e");
        this.drop_tab(shown, window, cx);
        assert_eq!(this.tab_group(id).unwrap().tabs, [made, own]);
        assert_eq!(facing(this, cx), "Program");
        this.drop_tab(own, window, cx);
    });
    done(rig, workspace, window);
}

#[gpui_kit::test]
fn a_call_keeps_its_tab_when_the_whole_group_closes(cx: &mut TestAppContext) {
    let (rig, state) = rig("tab-group-call", 3, cx);
    let (workspace, mut window) = rig.open(state, cx);
    let (own, view) = run(&workspace, &rig.at("one"), &mut window);
    view.update(&mut window, |view, cx| view.called(&Called::Calling, cx));
    window.run_until_parked();
    workspace.update_in(&mut window, |this, window, cx| {
        let mut both = tabs(this, "a b", cx);
        both.push(own);
        let id = this.group_tabs(both, "Web".to_owned(), window, cx).unwrap();
        this.activate(Some(tab(this, "c", cx)), window, cx);
        this.fold(id, window, cx);
        assert!(this.entry(own).face.on_call);
        assert!(!this.can_duplicate(own, cx) && !this.can_duplicate(id, cx));
        this.close_group(id, window, cx);
        assert_eq!(this.tab_group(id).unwrap().tabs, [own]);
        this.drop_tab(own, window, cx);
        assert!(this.tab_group(id).is_none());
    });
    drop(view);
    done(rig, workspace, window);
}

#[gpui_kit::test]
fn a_session_opened_from_the_pill_unfolds_its_group_and_is_shown(cx: &mut TestAppContext) {
    let (rig, state) = rig("tab-group-pill", 2, cx);
    let session = SavedTab::Session {
        id: "kept".to_owned(),
    };
    let state = State {
        panes: pane(vec![rig.file("one/a.md"), rig.file("one/b.md"), session], 1),
        ..state
    };
    let (workspace, mut window) = rig.open(state, cx);
    let (own, id) = workspace.update_in(&mut window, |this, window, cx| {
        let own = *this.pane(this.focused).tabs.last().unwrap();
        let both = vec![tab(this, "b", cx), own];
        let id = this.group_tabs(both, "Web".to_owned(), window, cx).unwrap();
        this.activate(Some(tab(this, "a", cx)), window, cx);
        this.fold(id, window, cx);
        assert!(this.tab_group(id).unwrap().folded && this.active() != Some(own));
        this.notifier.update(cx, |_, cx| {
            cx.emit(NotifierEvent::Open(Some("kept".to_owned())));
        });
        (own, id)
    });
    window.run_until_parked();
    workspace.read_with(&window, |this, _| {
        assert_eq!(this.active(), Some(own));
        assert!(!this.tab_group(id).unwrap().folded);
        assert_eq!(this.tab_group(id).unwrap().tabs.len(), 2);
    });
    done(rig, workspace, window);
}

#[gpui_kit::test]
fn a_group_closes_and_reopens_whole_and_one_tab_goes_back_into_it(cx: &mut TestAppContext) {
    let (rig, state) = rig("tab-group-closes", 5, cx);
    let (workspace, mut window) = rig.open(state, cx);
    workspace.update_in(&mut window, |this, window, cx| {
        let id = group(this, "b c d", window, cx);
        this.put_side_by_side(id, window, cx);
        this.close_group(id, window, cx);
        assert_eq!(strip(this, cx).replace('*', ""), "a e");
        this.reopen_tab(window, cx);
        assert!(strip(this, cx).contains("[b c d*]"));
        assert_eq!(facing(this, cx).split(' ').count(), 3);
        this.close(tab(this, "c", cx), window, cx);
        assert_eq!(facing(this, cx).split(' ').count(), 2);
        this.reopen_tab(window, cx);
        assert!(strip(this, cx).contains("[b d c*]"));
        assert_eq!(facing(this, cx).split(' ').count(), 3);
        this.close(tab(this, "a", cx), window, cx);
        this.activate(Some(tab(this, "b", cx)), window, cx);
        this.reopen_tab(window, cx);
        assert!(this.group_with(tab(this, "a", cx)).is_none());
        assert_eq!(this.tab_group(id).unwrap().side.iter().count(), 1);
        this.reopen_tab(window, cx);
        assert_eq!(this.tabs.len(), 5);

        let pair = group(this, "a e", window, cx);
        this.put_side_by_side(pair, window, cx);
        this.close(tab(this, "e", cx), window, cx);
        assert_eq!(facing(this, cx), "a");
        this.reopen_tab(window, cx);
        assert_eq!(facing(this, cx), "e a");
    });
    done(rig, workspace, window);
}

#[gpui_kit::test]
fn a_tab_closed_after_a_group_was_only_half_closed_comes_back_alone(cx: &mut TestAppContext) {
    let (rig, state) = rig("tab-group-half-closed", 4, cx);
    let (workspace, mut window) = rig.open(state, cx);
    let (own, view) = run(&workspace, &rig.at("one"), &mut window);
    window.run_until_parked();
    workspace.update_in(&mut window, |this, window, cx| {
        let mut both = tabs(this, "b c", cx);
        both.push(own);
        let id = this.group_tabs(both, "Web".to_owned(), window, cx).unwrap();
        this.close_group(id, window, cx);
        assert!(window.has_active_dialog(cx));
        window.close_dialog(cx);
        assert_eq!(this.tab_group(id).unwrap().tabs, [own]);
        let late = tab(this, "a", cx);
        this.add_to_group(vec![late], id, window, cx);
        this.close(late, window, cx);
        this.reopen_tab(window, cx);
        assert_eq!(this.tab_group(id).unwrap().tabs.len(), 2);
        this.reopen_tab(window, cx);
        assert_eq!(this.tab_group(id).unwrap().tabs.len(), 4);
    });
    drop(view);
    done(rig, workspace, window);
}

#[gpui_kit::test]
fn a_group_moves_whole_to_a_pane_a_workspace_and_a_window(cx: &mut TestAppContext) {
    let (rig, state) = rig("tab-group-moves", 5, cx);
    let (workspace, mut window) = rig.open(state, cx);
    let id = workspace.update_in(&mut window, |this, window, cx| {
        let id = group(this, "b c", window, cx);
        this.put_side_by_side(id, window, cx);
        let pane = this.focused;
        let side = Some(Side::Right);
        this.land(Load::Tab(id), Aim::Body { pane, side }, window, cx);
        assert_eq!(this.order().len(), 2);
        assert_eq!(strip(this, cx).replace('*', ""), "[b c]");
        let to = Aim::Group {
            pane: this.focused,
            group: id,
            at: 1,
        };
        this.land(Load::Tab(tab(this, "d", cx)), to, window, cx);
        assert_eq!(strip(this, cx), "[b d* c]");
        this.join_panes();
        assert_eq!(strip(this, cx), "a e [b d* c]");
        assert_eq!(facing(this, cx).split(' ').count(), 3);

        this.open(Open::Workspace(rig.at("two")), window, cx);
        let two = this.spaces[1].id;
        this.show_space(0, window, cx);
        this.move_to_space(id, two, window, cx);
        assert_eq!(strip(this, cx).replace('*', ""), "a e");
        this.show_space(1, window, cx);
        assert_eq!(strip(this, cx), "[b d* c]");
        this.tear_off(Load::Tab(id), None, window, cx);
        id
    });
    window.run_until_parked();
    let open = screens(&workspace, cx);
    assert_eq!(open.len(), 2);
    let (other, mut beside) = enter(&open[1], cx);
    other.update_in(&mut beside, |this, window, cx| {
        assert!(this.tab_group(id).is_none());
        assert_eq!(strip(this, cx), "[b d* c]");
        assert_eq!(facing(this, cx).split(' ').count(), 3);
        let id = this.pane(this.focused).groups[0].id;
        assert!(this.has_only(id) && !this.has_only(this.active().unwrap()));
        this.hand_tab(id, open[0].clone(), None, window, cx);
    });
    drop(other);
    window.run_until_parked();
    assert_eq!(screens(&workspace, cx).len(), 1);
    workspace.read_with(cx, |this, cx| {
        assert!(strip(this, cx).contains("[b d* c]"));
        assert_eq!(this.tabs.len(), 5);
    });
    done(rig, workspace, window);
}

#[gpui_kit::test]
fn tabs_are_dragged_into_a_group_out_of_it_and_past_it(cx: &mut TestAppContext) {
    let (rig, state) = rig("tab-group-drags", 4, cx);
    let (workspace, mut window) = rig.open(state, cx);
    let id = workspace.update_in(&mut window, |this, window, cx| {
        motion::set(Motion::Off, WorkingMark::Lap, cx);
        group(this, "b c", window, cx)
    });
    window.run_until_parked();
    let middle = |name: &'static str, window: &mut VisualTestContext| {
        workspace.update_in(window, |this, window, cx| {
            let what = if name == "Web" {
                id
            } else {
                tab(this, name, cx)
            };
            this.spot_on_strip(what, window)
        })
    };
    let drag = |from: &'static str, to: Point<Pixels>, window: &mut VisualTestContext| {
        let from = middle(from, window);
        window.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        for part in [0.1, 0.5, 1.] {
            let at = from + (to - from) * part;
            window.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
            window.run_until_parked();
        }
        workspace.read_with(window, |this, cx| strip(this, cx).replace('*', ""))
    };
    let drop_at = |to: Point<Pixels>, window: &mut VisualTestContext| {
        window.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        window.run_until_parked();
    };
    let c = middle("c", &mut window);
    let d = middle("d", &mut window);
    assert_eq!(drag("a", c, &mut window), "[b c a] d");
    drop_at(c, &mut window);
    let far = point(px(1_100.), d.y);
    assert_eq!(drag("a", far, &mut window), "[b c] d a");
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    workspace.read_with(&window, |this, cx| {
        assert_eq!(strip(this, cx).replace('*', ""), "[b c a] d");
    });
    drop_at(far, &mut window);
    let d = middle("d", &mut window);
    assert_eq!(drag("Web", d, &mut window), "d [b c a]");
    drop_at(d, &mut window);
    workspace.update_in(&mut window, |this, window, cx| {
        this.activate(Some(tab(this, "d", cx)), window, cx);
        this.fold(id, window, cx);
    });
    window.run_until_parked();
    let folded = middle("Web", &mut window);
    assert_eq!(drag("d", folded, &mut window), "d (b c a)");
    drop_at(folded, &mut window);
    workspace.read_with(&window, |this, cx| {
        assert_eq!(strip(this, cx), "[b c a d*]");
    });
    done(rig, workspace, window);
}

#[gpui_kit::test]
fn switched_off_the_tabs_are_ordinary_ones_and_none_is_lost(cx: &mut TestAppContext) {
    let (rig, state) = rig("tab-group-off", 4, cx);
    let (workspace, mut window) = rig.open(state, cx);
    workspace.update_in(&mut window, |this, window, cx| {
        let id = group(this, "b c", window, cx);
        this.fold(id, window, cx);
        this.pin(tab(this, "d", cx), cx);
        this.hub.update(cx, |hub, cx| {
            hub.change_custom(|custom| custom.switch("tab-groups", false), cx)
        });
    });
    window.run_until_parked();
    workspace.update_in(&mut window, |this, _, cx| {
        assert_eq!(strip(this, cx), "d a* b c");
        assert!(this.joinable(tabs(this, "a", cx), cx).is_none());
        let offers = |text: &str| this.choices(cx).iter().any(|choice| choice.text == text);
        assert!(!offers("New tab group") && offers("Close the tab"));
    });
    done(rig, workspace, window);
}

#[gpui_kit::test]
fn every_link_gets_a_tab_of_its_own_and_an_open_page_is_shown_again(cx: &mut TestAppContext) {
    let (rig, state) = rig("tab-group-links", 1, cx);
    let (workspace, mut window) = rig.open(state, cx);
    workspace.update_in(&mut window, |this, window, cx| {
        assert!(this.hub.read(cx).settings.reuse_preview_tabs);
        let before = this.tabs.len();
        let mut follow = |page: &str| {
            let url = format!("https://example.com/{page}");
            let private = false;
            let tab = this.place(Open::Tab { url, private }, None, window, cx);
            (tab.unwrap(), this.tabs.len())
        };
        let (first, second, again) = (follow("one"), follow("two"), follow("one"));
        assert_ne!(first.0, second.0);
        assert_eq!((first.1, second.1), (before + 1, before + 2));
        assert_eq!(again, (first.0, before + 2));
        assert!(!this.entry(first.0).preview && !this.entry(second.0).preview);
    });
    done(rig, workspace, window);
}
#[gpui_kit::test]
fn what_can_be_opened_twice_is_duplicated_beside_the_first(cx: &mut TestAppContext) {
    let (rig, state) = rig("tab-group-twice", 2, cx);
    let (workspace, mut window) = rig.open(state, cx);
    let (program, _) = run(&workspace, &rig.at("one"), &mut window);
    workspace.update_in(&mut window, |this, window, cx| {
        assert!(!this.can_duplicate(tab(this, "a", cx), cx));
        assert!(!this.can_duplicate(program, cx));
        this.duplicate(program, window, cx);
        assert_eq!(this.tabs.len(), 3);

        let url = "https://example.com/page".to_owned();
        let page = Open::Tab { url, private: true };
        let shell = Open::Shell(Some(rig.at("two")));
        let left = Some(rig.at("one/a.md"));
        let right = rig.at("one/b.md");
        let compare = Open::Compare { left, right };
        let strata = Open::StrataPage("/notes/1".to_owned());
        let mut made = Vec::new();
        for open in [page, shell, compare, strata] {
            this.open(open, window, cx);
            let first = this.active().unwrap();
            this.duplicate(first, window, cx);
            let twin = this.active().unwrap();
            assert_ne!(first, twin);
            let tabs = &this.pane(this.focused).tabs;
            let at = tabs.iter().position(|&tab| tab == first).unwrap();
            assert_eq!(tabs[at + 1], twin);
            let [one, two] = [first, twin].map(|tab| this.twin(tab, cx).unwrap());
            match (one, two) {
                (
                    Open::Tab { url, private },
                    Open::Tab {
                        url: same,
                        private: is,
                    },
                ) => {
                    assert_eq!((url, private), (same, is));
                }
                (Open::Shell(folder), Open::Shell(same)) => assert_eq!(folder, same),
                (Open::Compare { right, .. }, Open::Compare { right: same, .. }) => {
                    assert_eq!(right, same);
                }
                (Open::StrataPage(page), Open::StrataPage(same)) => {
                    assert_eq!((page.as_str(), same.as_str()), ("/notes/1", "/notes/1"));
                }
                _ => panic!("a twin is of the same kind"),
            }
            made.push(first);
        }
        this.open(Open::Preferences, window, cx);
        assert!(!this.can_duplicate(this.active().unwrap(), cx));

        let pair = vec![made[0], made[1]];
        let id = this.group_tabs(pair, "Web".to_owned(), window, cx).unwrap();
        this.put_side_by_side(id, window, cx);
        assert!(this.can_duplicate(id, cx));
        this.duplicate(id, window, cx);
        let known = this.pane(this.focused);
        assert_eq!(known.groups.len(), 2);
        assert_eq!(known.groups[1].tabs.len(), 2);
        assert!(known.groups[1].side.is_some());
        assert_ne!(known.groups[0].id, known.groups[1].id);
        let own = known.groups[1].id;
        this.duplicate(this.active().unwrap(), window, cx);
        assert_eq!(this.tab_group(own).unwrap().tabs.len(), 3);
        this.add_to_group(tabs(this, "a", cx), id, window, cx);
        assert!(!this.can_duplicate(id, cx));
        this.drop_tab(program, window, cx);
    });
    done(rig, workspace, window);
}
