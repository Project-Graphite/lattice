use super::beside::tests::{enter, screens, started};
use super::layout::Aim;
use super::spaces::tests::{Rig, files, names, run, shut};
use super::*;
use crate::agents::{Agent, Origin, SessionRecord};
use crate::settings::TopStrip;
use gpui_kit::{TestAppContext, VisualTestContext};
use std::prelude::v1::test;
use std::time::{Duration, Instant};

const FIRST_TAB: (f32, f32) = (100., 18.);
const SECOND_TAB: (f32, f32) = (310., 18.);
const SECOND_SPACE: (f32, f32) = (270., 18.);
const FIRST_ROW: (f32, f32) = (150., 152.);
const FAR: (f32, f32) = (4_000., 3_000.);

fn at((x, y): (f32, f32)) -> Point<Pixels> {
    point(px(x), px(y))
}

fn moves(window: &mut VisualTestContext, to: Point<Pixels>) {
    window.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    window.run_until_parked();
}

fn takes(window: &mut VisualTestContext, from: (f32, f32)) {
    window.simulate_mouse_down(at(from), MouseButton::Left, Modifiers::none());
    moves(window, at((from.0 + 12., from.1)));
}

fn lets_go(window: &mut VisualTestContext, to: Point<Pixels>) {
    moves(window, to);
    window.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    window.run_until_parked();
}

fn seen_from(
    window: &mut VisualTestContext,
    other: &mut VisualTestContext,
    spot: (f32, f32),
) -> Point<Pixels> {
    let corner = other.update(|window, _| window.bounds().origin);
    at(spot) + corner - window.update(|window, _| window.bounds().origin)
}

fn two_windows(
    rig: &Rig,
    cx: &mut TestAppContext,
) -> (
    (Entity<Workspace>, VisualTestContext),
    (Entity<Workspace>, VisualTestContext),
) {
    let (workspace, mut window) = rig.open(started(rig), cx);
    workspace.update_in(&mut window, |this, window, cx| {
        this.open(
            Open::Kept(Box::new(Open::File(rig.at("one/b.md")))),
            window,
            cx,
        );
        this.open(Open::Workspace(rig.at("two")), window, cx);
        this.open(Open::File(rig.at("two/c.md")), window, cx);
        this.move_out(this.spaces[1].id, window, cx);
    });
    window.run_until_parked();
    let (other, beside) = enter(&screens(&workspace, cx)[1], cx);
    beside.simulate_resize(size(px(3_000.), px(2_000.)));
    beside.run_until_parked();
    ((workspace, window), (other, beside))
}

fn close(rig: Rig, windows: Vec<(Entity<Workspace>, VisualTestContext)>) {
    let (workspaces, windows) = windows.into_iter().unzip::<_, _, Vec<_>, Vec<_>>();
    drop(workspaces);
    for mut window in windows {
        shut(&mut window);
    }
    rig.remove();
}

fn says(screen: &Entity<Workspace>, window: &mut VisualTestContext) -> Option<String> {
    screen.update_in(window, |this, _, cx| this.outcome(cx))
}

#[gpui_kit::test]
fn a_tab_let_go_outside_opens_in_its_own_window_and_comes_back_while_its_terminal_runs(
    cx: &mut TestAppContext,
) {
    let rig = Rig::new("crossing-out", cx);
    let (workspace, mut window) = rig.open(started(&rig), cx);
    let (_, terminal) = run(&workspace, &rig.at("one"), &mut window);
    window.run_until_parked();
    takes(&mut window, SECOND_TAB);
    assert_eq!(says(&workspace, &mut window), None);
    moves(&mut window, at(FAR));
    assert_eq!(says(&workspace, &mut window).as_deref(), Some("New window"));
    lets_go(&mut window, at(FAR));
    assert!(!window.update(|_, cx| cx.has_active_drag() || crossing::is_outside(cx)));
    let open = screens(&workspace, cx);
    assert_eq!(open.len(), 2);
    let home = workspace.read_with(cx, |this, cx| {
        assert_eq!(names(this), ["one"]);
        assert_eq!(files(this, 0, cx), ["a.md"]);
        this.spaces[0].id
    });
    let (other, mut beside) = enter(&open[1], cx);
    other.read_with(cx, |this, cx| {
        assert_eq!(names(this), ["one 2"]);
        assert_eq!(files(this, 0, cx), ["Program"]);
        assert_eq!(this.spaces[0].parent, Some(home));
        assert_eq!(this.desk.read(cx).folder, Some(rig.at("one")));
        let active = this.active().and_then(|id| this.view(id));
        assert!(matches!(active, Some(View::Session(view)) if view == terminal));
        assert!(terminal.read(cx).is_running(cx));
    });

    takes(&mut beside, FIRST_TAB);
    moves(&mut beside, at(FAR));
    assert_eq!(
        says(&other, &mut beside).as_deref(),
        Some("Already in its own window")
    );
    lets_go(&mut beside, at(FAR));
    assert_eq!(screens(&workspace, cx).len(), 2);

    window.simulate_resize(size(px(3_000.), px(2_000.)));
    window.run_until_parked();
    beside.simulate_resize(size(px(700.), px(500.)));
    beside.run_until_parked();
    takes(&mut beside, FIRST_TAB);
    let inside = seen_from(&mut beside, &mut window, (2_600., 1_000.));
    moves(&mut beside, inside);
    assert_eq!(says(&other, &mut beside).as_deref(), Some("Move to one"));
    lets_go(&mut beside, inside);
    drop(other);
    window.run_until_parked();
    assert_eq!(screens(&workspace, cx).len(), 1);
    workspace.read_with(cx, |this, cx| {
        assert_eq!(files(this, 0, cx).len(), 2);
        assert!(terminal.read(cx).is_running(cx));
    });
    drop(terminal);
    close(rig, vec![(workspace, window)]);
}

#[gpui_kit::test]
fn a_tab_lands_in_another_window_where_it_is_let_go(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-lands", cx);
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    takes(&mut window, SECOND_TAB);
    let edge = seen_from(&mut window, &mut beside, (2_900., 1_000.));
    moves(&mut window, edge);
    assert_eq!(
        says(&workspace, &mut window).as_deref(),
        Some("Move to two")
    );
    other.read_with(cx, |this, _| {
        assert!(matches!(this.aim, Some(Aim::Body { side: Some(_), .. })));
    });
    moves(&mut window, at((800., 400.)));
    assert_eq!(says(&workspace, &mut window), None);
    other.read_with(cx, |this, _| assert!(this.aim.is_none()));
    lets_go(&mut window, edge);
    workspace.read_with(cx, |this, cx| assert_eq!(files(this, 0, cx), ["a.md"]));
    other.read_with(cx, |this, cx| {
        assert_eq!(files(this, 0, cx), ["c.md", "b.md"]);
        assert_eq!(this.order().len(), 2);
        assert_eq!(names(this), ["two"]);
    });

    takes(&mut window, FIRST_TAB);
    let strip = seen_from(&mut window, &mut beside, (1_700., 18.));
    lets_go(&mut window, strip);
    workspace.read_with(cx, |this, _| {
        assert!(this.tabs.is_empty());
        assert_eq!(names(this), ["one"]);
    });
    other.read_with(cx, |this, cx| {
        assert_eq!(files(this, 0, cx), ["c.md", "a.md", "b.md"]);
        assert_eq!(this.order().len(), 2);
    });
    assert_eq!(screens(&workspace, cx).len(), 2);
    close(rig, vec![(workspace, window), (other, beside)]);
}

#[gpui_kit::test]
fn escape_and_letting_go_at_home_leave_everything_where_it_was(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-escape", cx);
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    let inside = seen_from(&mut window, &mut beside, (2_000., 1_000.));
    takes(&mut window, FIRST_TAB);
    moves(&mut window, inside);
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    assert!(!window.update(|_, cx| cx.has_active_drag() || crossing::is_outside(cx)));
    lets_go(&mut window, inside);
    takes(&mut window, FIRST_TAB);
    moves(&mut window, inside);
    lets_go(&mut window, at(FIRST_TAB));
    workspace.read_with(cx, |this, cx| {
        assert_eq!(files(this, 0, cx), ["a.md", "b.md"]);
    });
    other.read_with(cx, |this, cx| assert_eq!(files(this, 0, cx), ["c.md"]));
    assert_eq!(screens(&workspace, cx).len(), 2);
    close(rig, vec![(workspace, window), (other, beside)]);
}

#[gpui_kit::test]
fn a_workspace_leaves_with_its_layouts_and_joins_the_window_it_is_let_go_on(
    cx: &mut TestAppContext,
) {
    let rig = Rig::new("crossing-space", cx);
    std::fs::create_dir(rig.at("one/deep")).unwrap();
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    workspace.update_in(&mut window, |this, window, cx| {
        this.hub.update(cx, |hub, cx| {
            hub.change_settings(
                |settings| settings.workspaces.strip = TopStrip::Workspaces,
                cx,
            );
        });
        this.open(Open::Workspace(rig.at("three")), window, cx);
        this.open(Open::File(rig.at("three/a.md")), window, cx);
        assert_eq!(names(this), ["one", "three"]);
    });
    window.run_until_parked();
    takes(&mut window, SECOND_SPACE);
    moves(&mut window, at(FAR));
    assert_eq!(says(&workspace, &mut window).as_deref(), Some("New window"));
    lets_go(&mut window, at(FAR));
    let open = screens(&workspace, cx);
    assert_eq!(open.len(), 3);
    workspace.read_with(cx, |this, _| assert_eq!(names(this), ["one"]));
    let (third, third_window) = enter(&open[2], cx);
    third.read_with(cx, |this, cx| {
        assert_eq!(names(this), ["three"]);
        assert_eq!(files(this, 0, cx), ["a.md"]);
    });

    workspace.update_in(&mut window, |this, window, cx| {
        this.open(Open::Workspace(rig.at("one/deep")), window, cx);
        assert_eq!(names(this), ["one", "deep"]);
    });
    window.run_until_parked();
    takes(&mut window, SECOND_SPACE);
    let inside = seen_from(&mut window, &mut beside, (2_900., 1_000.));
    moves(&mut window, inside);
    assert_eq!(
        says(&workspace, &mut window).as_deref(),
        Some("Move to two's window")
    );
    lets_go(&mut window, inside);
    workspace.read_with(cx, |this, _| assert_eq!(names(this), ["one"]));
    other.read_with(cx, |this, _| assert_eq!(names(this), ["two", "deep"]));
    close(
        rig,
        vec![(workspace, window), (other, beside), (third, third_window)],
    );
}

#[gpui_kit::test]
fn a_session_dragged_from_a_list_moves_from_the_window_that_has_it(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-session", cx);
    let ((workspace, mut window), (other, beside)) = two_windows(&rig, cx);
    let (id, terminal) = run(&workspace, &rig.at("one"), &mut window);
    let session = || Load::Open(Open::Session("run".to_owned()));
    terminal.update(&mut window, |view, _| view.id = Some("run".to_owned()));
    other.update_in(&mut beside.clone(), |this, window, cx| {
        assert_eq!(this.tab_of(&Open::Session("run".to_owned()), cx), Some(id));
        let pane = this.focused;
        this.land(session(), Aim::Strip { pane, at: 0 }, window, cx);
    });
    window.run_until_parked();
    workspace.read_with(cx, |this, cx| {
        assert_eq!(files(this, 0, cx), ["a.md", "b.md"]);
    });
    other.read_with(cx, |this, cx| {
        assert_eq!(this.tabs_of(0).len(), 2);
        let first = this.view(this.tabs_of(0)[0]);
        assert!(matches!(first, Some(View::Session(view)) if view == terminal));
        assert!(terminal.read(cx).is_running(cx));
    });
    workspace.update_in(&mut window, |this, window, cx| {
        this.tear_off(session(), None, window, cx);
    });
    window.run_until_parked();
    let open = screens(&workspace, cx);
    assert_eq!(open.len(), 3);
    let (third, third_window) = enter(&open[2], cx);
    third.read_with(cx, |this, cx| {
        assert!(matches!(this.active().and_then(|id| this.view(id)),
            Some(View::Session(view)) if view == terminal));
        assert!(terminal.read(cx).is_running(cx));
    });
    other.read_with(cx, |this, cx| assert_eq!(files(this, 0, cx), ["c.md"]));
    drop(terminal);
    close(
        rig,
        vec![(workspace, window), (other, beside), (third, third_window)],
    );
}

#[gpui_kit::test]
fn a_session_parked_in_another_layout_lands_where_it_is_let_go(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-parked", cx);
    let (workspace, mut window) = rig.open(started(&rig), cx);
    let (id, terminal) = run(&workspace, &rig.at("one"), &mut window);
    terminal.update(&mut window, |view, _| view.id = Some("run".to_owned()));
    workspace.update_in(&mut window, |this, window, cx| {
        this.open(Open::Workspace(rig.at("two")), window, cx);
        this.open(Open::File(rig.at("two/c.md")), window, cx);
        let pane = this.focused;
        let load = Load::Open(Open::Session("run".to_owned()));
        this.land(load, Aim::Strip { pane, at: 0 }, window, cx);
        assert_eq!((this.shown, this.active()), (1, Some(id)));
        assert_eq!(this.tabs_of(1)[0], id);
        assert_eq!(files(this, 0, cx), ["a.md"]);
        assert!(terminal.read(cx).is_running(cx));
    });
    drop(terminal);
    close(rig, vec![(workspace, window)]);
}

#[gpui_kit::test]
fn a_tab_in_its_own_window_comes_back_after_a_restart(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-back", cx);
    let (workspace, mut window) = rig.open(started(&rig), cx);
    workspace.update_in(&mut window, |this, window, cx| {
        this.open(
            Open::Kept(Box::new(Open::File(rig.at("one/b.md")))),
            window,
            cx,
        );
    });
    window.simulate_keystrokes("ctrl-alt-shift-m");
    window.run_until_parked();
    assert_eq!(screens(&workspace, cx).len(), 2);
    let state = workspace.update_in(&mut window, |this, window, cx| {
        assert_eq!(files(this, 0, cx), ["a.md"]);
        this.remember(cx);
        let state = this.hub.read(cx).state.clone();
        this.quit(window, cx);
        state
    });
    drop(workspace);
    window.run_until_parked();
    assert!(cx.windows().is_empty());

    let (workspace, window) = rig.open(state, cx);
    let open = screens(&workspace, cx);
    assert_eq!(open.len(), 2);
    let home = workspace.read_with(cx, |this, cx| {
        assert_eq!(files(this, 0, cx), ["a.md"]);
        this.spaces[0].id
    });
    let (other, beside) = enter(&open[1], cx);
    other.read_with(cx, |this, cx| {
        assert_eq!(names(this), ["one 2"]);
        assert_eq!(files(this, 0, cx), ["b.md"]);
        assert_eq!(this.spaces[0].parent, Some(home));
    });
    close(rig, vec![(workspace, window), (other, beside)]);
}

#[gpui_kit::test]
fn a_tab_goes_to_a_window_named_in_the_search_and_a_lone_one_stays(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-named", cx);
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    let act = workspace.read_with(cx, |this, cx| {
        let mut known = this.choices(cx).into_iter();
        let found = known.find(|choice| choice.text == "Move the tab to two's window");
        found.unwrap().act
    });
    let Act::Dispatch(action) = act else {
        panic!("moving a tab is an action");
    };
    window.update(|window, cx| window.dispatch_action(action, cx));
    window.run_until_parked();
    workspace.read_with(cx, |this, cx| assert_eq!(files(this, 0, cx), ["a.md"]));
    other.update_in(&mut beside, |this, window, cx| {
        assert_eq!(files(this, 0, cx), ["c.md", "b.md"]);
        this.tear_off(Load::Tab(this.active().unwrap()), None, window, cx);
        assert_eq!(files(this, 0, cx), ["c.md"]);
    });
    beside.run_until_parked();
    let open = screens(&workspace, cx);
    assert_eq!(open.len(), 3);
    let (third, mut third_window) = enter(&open[2], cx);
    third_window.simulate_keystrokes("ctrl-alt-shift-m");
    third_window.run_until_parked();
    assert_eq!(screens(&workspace, cx).len(), 3);
    third.update_in(&mut third_window, |this, window, cx| {
        let id = this.active().unwrap();
        this.hand_tab(id, open[0].clone(), None, window, cx);
    });
    drop(third);
    window.run_until_parked();
    assert_eq!(screens(&workspace, cx).len(), 2);
    workspace.read_with(cx, |this, cx| {
        assert_eq!(files(this, 0, cx), ["a.md", "b.md"]);
        assert_eq!(names(this), ["one"]);
    });
    close(rig, vec![(workspace, window), (other, beside)]);
}

#[gpui_kit::test]
fn a_row_of_the_sessions_panel_opens_in_other_windows_but_never_twice(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-row", cx);
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    let began = Instant::now();
    while workspace.read_with(&window, |this, cx| this.hub.read(cx).index.today == 0) {
        assert!(began.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(10));
        window.run_until_parked();
    }
    workspace.update_in(&mut window, |this, window, cx| {
        this.hub.update(cx, |hub, cx| {
            hub.index.sessions = vec![SessionRecord {
                id: "said".to_owned(),
                agent: Agent::Codex,
                title: "Said".to_owned(),
                cwd: Some(rig.at("one")),
                branch: None,
                model: None,
                updated_ms: 0,
                origin: Origin::Terminal,
                archived: false,
                transcript: PathBuf::new(),
                tally: Default::default(),
            }];
            cx.notify();
        });
        this.show_panel(Some(Panel::Sessions), window, cx);
    });
    window.run_until_parked();
    let sessions = |this: &Workspace, cx: &App| {
        let views = this.tabs.iter();
        let known = views.filter_map(|tab| this.session_in(tab.id, cx));
        known.collect::<Vec<_>>()
    };
    takes(&mut window, FIRST_ROW);
    let inside = seen_from(&mut window, &mut beside, (2_000., 1_000.));
    moves(&mut window, inside);
    assert_eq!(
        says(&workspace, &mut window).as_deref(),
        Some("Open in two")
    );
    lets_go(&mut window, inside);
    other.read_with(cx, |this, cx| assert_eq!(sessions(this, cx), ["said"]));

    takes(&mut window, FIRST_ROW);
    moves(&mut window, inside);
    assert_eq!(
        says(&workspace, &mut window).as_deref(),
        Some("Move to two")
    );
    lets_go(&mut window, at(FAR));
    let open = screens(&workspace, cx);
    assert_eq!(open.len(), 3);
    other.read_with(cx, |this, cx| assert!(sessions(this, cx).is_empty()));
    let (third, third_window) = enter(&open[2], cx);
    let home = workspace.read_with(cx, |this, cx| {
        assert!(sessions(this, cx).is_empty());
        this.spaces[0].id
    });
    third.read_with(cx, |this, cx| {
        assert_eq!(sessions(this, cx), ["said"]);
        assert_eq!(this.spaces[0].parent, Some(home));
        assert_eq!(this.desk.read(cx).folder, Some(rig.at("one")));
    });
    close(
        rig,
        vec![(workspace, window), (other, beside), (third, third_window)],
    );
}
