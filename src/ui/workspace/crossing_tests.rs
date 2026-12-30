use super::beside::tests::{enter, screens, started};
use super::layout::Aim;
use super::layouts::Shape;
use super::spaces::tests::{Rig, files, names, pane, run, shut};
use super::*;
use crate::agents::{Agent, Origin, SessionRecord};
use crate::groups::Member;
use crate::settings::{self, Autosave, State, TopStrip};
use gpui_kit::{TestAppContext, VisualTestContext};
use saved::Spaces;
use std::prelude::v1::test;
use std::sync::Arc;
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
        window.executor().advance_clock(Duration::from_secs(2));
        shut(&mut window);
    }
    rig.remove();
}

fn says(screen: &Entity<Workspace>, window: &mut VisualTestContext) -> Option<String> {
    screen.update_in(window, |this, _, cx| this.outcome(cx))
}

fn is_unsaved(this: &Workspace, tab: u64, cx: &App) -> bool {
    matches!(this.view(tab), Some(View::File(view)) if view.read(cx).unsaved)
}

fn file(this: &Workspace, tab: u64) -> Entity<FileTab> {
    match this.view(tab) {
        Some(View::File(view)) => view.clone(),
        _ => panic!("the file is open"),
    }
}

fn told(this: &Workspace) -> &str {
    this.message.as_ref().map_or("", |(text, _)| text)
}

fn types_into(
    workspace: &Entity<Workspace>,
    path: PathBuf,
    text: &str,
    window: &mut VisualTestContext,
) -> u64 {
    std::fs::write(&path, "").unwrap();
    let tab = workspace.update_in(window, |this, window, cx| {
        this.open(Open::Kept(Box::new(Open::File(path))), window, cx);
        this.active().unwrap()
    });
    window.run_until_parked();
    window.simulate_input(text);
    workspace.read_with(window, |this, cx| assert!(is_unsaved(this, tab, cx)));
    tab
}

fn knows_a_session(workspace: &Entity<Workspace>, folder: PathBuf, window: &mut VisualTestContext) {
    let began = Instant::now();
    while workspace.read_with(window, |this, cx| this.hub.read(cx).index.today == 0) {
        assert!(began.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(10));
        window.run_until_parked();
    }
    workspace.update(window, |this, cx| {
        this.hub.update(cx, |hub, cx| {
            hub.index.sessions = vec![SessionRecord {
                id: "said".to_owned(),
                agent: Agent::Codex,
                title: "Said".to_owned(),
                cwd: Some(folder),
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
    });
}

fn sessions(this: &Workspace, cx: &App) -> Vec<String> {
    let views = this.tabs.iter();
    views
        .filter_map(|tab| this.session_in(tab.id, cx))
        .collect()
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
    moves(&mut window, at(SECOND_TAB));
    workspace.read_with(cx, |this, cx| {
        assert_eq!(files(this, 0, cx), ["b.md", "a.md"]);
    });
    moves(&mut window, inside);
    other.read_with(cx, |this, _| assert!(this.aim.is_some()));
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    assert!(!window.update(|_, cx| cx.has_active_drag() || crossing::is_outside(cx)));
    other.read_with(cx, |this, _| assert!(this.aim.is_none()));
    workspace.read_with(cx, |this, cx| {
        assert_eq!(files(this, 0, cx), ["a.md", "b.md"]);
    });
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
    knows_a_session(&workspace, rig.at("one"), &mut window);
    workspace.update_in(&mut window, |this, window, cx| {
        this.show_panel(Panel::Sessions, window, cx);
    });
    window.run_until_parked();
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

#[gpui_kit::test]
fn a_fast_drag_goes_where_it_is_let_go(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-fast", cx);
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    let inside = seen_from(&mut window, &mut beside, (2_000., 1_000.));
    for (tab, spot) in [(SECOND_TAB, inside), (FIRST_TAB, at(FAR))] {
        window.simulate_mouse_down(at(tab), MouseButton::Left, Modifiers::none());
        window.simulate_mouse_move(spot, MouseButton::Left, Modifiers::none());
        window.simulate_mouse_up(spot, MouseButton::Left, Modifiers::none());
        window.run_until_parked();
    }
    workspace.read_with(cx, |this, _| assert!(this.tabs.is_empty()));
    other.read_with(cx, |this, cx| {
        assert_eq!(files(this, 0, cx), ["c.md", "b.md"]);
    });
    let open = screens(&workspace, cx);
    assert_eq!(open.len(), 3);
    let (third, third_window) = enter(&open[2], cx);
    third.read_with(cx, |this, cx| assert_eq!(files(this, 0, cx), ["a.md"]));
    close(
        rig,
        vec![(workspace, window), (other, beside), (third, third_window)],
    );
}

#[gpui_kit::test]
fn nothing_moves_to_a_window_that_closed_meanwhile(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-closed", cx);
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    let (id, terminal) = run(&workspace, &rig.at("one"), &mut window);
    let closed = screens(&workspace, cx)[1].clone();
    drop(other);
    shut(&mut beside);
    workspace.update_in(&mut window, |this, window, cx| {
        let space = this.spaces[0].id;
        this.hand_tab(id, closed.clone(), None, window, cx);
        this.move_into(space, closed, window, cx);
    });
    window.run_until_parked();
    workspace.read_with(cx, |this, cx| {
        assert_eq!(files(this, 0, cx), ["a.md", "b.md", "Program"]);
        assert!(terminal.read(cx).is_running(cx));
    });
    assert_eq!(screens(&workspace, cx).len(), 1);
    drop(terminal);
    close(rig, vec![(workspace, window)]);
}

#[gpui_kit::test]
fn an_agent_without_a_tab_is_still_heard_when_its_window_closes(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-alone", cx);
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    knows_a_session(&workspace, rig.at("two"), &mut window);
    let (tab, agent) = run(&other, &rig.at("two"), &mut beside);
    other.update_in(&mut beside, |this, window, cx| {
        agent.update(cx, |agent, _| agent.id = Some("said".to_owned()));
        this.close_and_keep(tab, "said".to_owned(), window, cx);
    });
    drop(other);
    shut(&mut beside);
    window.run_until_parked();
    agent.update(&mut window, |agent, _| agent.agent = None);
    knows_a_session(&workspace, rig.at("two"), &mut window);
    window.run_until_parked();
    agent.read_with(&window, |agent, cx| {
        assert!(agent.is_running(cx));
        assert_eq!(agent.agent, Some(Agent::Codex));
    });
    workspace.update(&mut window, |this, cx| {
        this.hub.update(cx, |hub, _| hub.without_tab.clear());
    });
    drop(agent);
    close(rig, vec![(workspace, window)]);
}

#[gpui_kit::test]
fn what_is_not_open_yet_leaves_the_window_it_is_dragged_from_alone(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-empty", cx);
    let (workspace, mut window) = rig.open(started(&rig), cx);
    workspace.update_in(&mut window, |this, window, cx| {
        this.tear_off(Load::Tab(this.active().unwrap()), None, window, cx);
    });
    window.run_until_parked();
    let (other, mut beside) = enter(&screens(&workspace, cx)[1], cx);
    drop(workspace);
    shut(&mut window);
    let file = |path| Load::Open(Open::File(rig.at(path)));
    other.update_in(&mut beside, |this, window, cx| {
        this.tear_off(file("one/a.md"), None, window, cx);
    });
    beside.run_until_parked();
    assert_eq!(screens(&other, cx).len(), 1);
    other.update_in(&mut beside, |this, window, cx| {
        this.close(this.active().unwrap(), window, cx);
        assert!(this.tabs.is_empty());
        this.tear_off(file("one/b.md"), None, window, cx);
    });
    beside.run_until_parked();
    other.update_in(&mut beside, |this, window, cx| {
        assert!(this.tabs.is_empty());
        let pane = this.focused;
        let side = Some(Side::Right);
        this.focused = this.spot_for(Aim::Body { pane, side }).0;
        let member = Member::File {
            path: rig.at("one/c.md"),
        };
        this.tear_off(Load::Open(Open::Member(member)), None, window, cx);
    });
    beside.run_until_parked();
    other.read_with(cx, |this, _| {
        assert!(this.tabs.is_empty());
        assert_eq!(this.order().len(), 2);
    });
    let open = screens(&other, cx);
    assert_eq!(open.len(), 3);
    let mut windows = vec![(other, beside)];
    for (screen, name) in open[1..].iter().zip(["b.md", "c.md"]) {
        let (another, its_window) = enter(screen, cx);
        another.read_with(cx, |this, cx| assert_eq!(files(this, 0, cx), [name]));
        windows.push((another, its_window));
    }
    close(rig, windows);
}

#[gpui_kit::test]
fn a_file_stays_when_no_copy_of_its_unsaved_text_can_be_kept(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-draft", cx);
    let ((workspace, mut window), (other, beside)) = two_windows(&rig, cx);
    std::fs::write(rig.at("drafts"), "").unwrap();
    let tab = types_into(&workspace, rig.at("one/d.txt"), "mine", &mut window);
    let target = screens(&workspace, cx)[1].clone();
    workspace.update_in(&mut window, |this, window, cx| {
        this.hand_tab(tab, target.clone(), None, window, cx);
        this.move_into(this.spaces[0].id, target.clone(), window, cx);
        this.tear_off(Load::Tab(tab), None, window, cx);
        assert_eq!(files(this, 0, cx), ["a.md", "b.md", "d.txt"]);
        assert!(is_unsaved(this, tab, cx));
    });
    window.run_until_parked();
    assert_eq!(screens(&workspace, cx).len(), 2);
    std::fs::remove_file(rig.at("drafts")).unwrap();
    workspace.update_in(&mut window, |this, window, cx| {
        this.hand_tab(tab, target, None, window, cx);
        assert_eq!(files(this, 0, cx), ["a.md", "b.md"]);
    });
    beside.run_until_parked();
    other.read_with(cx, |this, cx| {
        assert_eq!(files(this, 0, cx), ["c.md", "d.txt"]);
        assert!(is_unsaved(this, this.active().unwrap(), cx));
    });
    assert_eq!(std::fs::read_to_string(rig.at("one/d.txt")).unwrap(), "");
    close(rig, vec![(workspace, window), (other, beside)]);
}

#[gpui_kit::test]
fn a_move_given_up_leaves_its_files_as_they_were(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-given-up", cx);
    let ((workspace, mut window), (other, beside)) = two_windows(&rig, cx);
    let target = screens(&workspace, cx)[1].clone();
    workspace.update(&mut window, |this, cx| {
        this.hub.update(cx, |hub, cx| {
            hub.change_settings(
                |settings| settings.editor.autosave = Autosave::AfterPause,
                cx,
            );
        });
    });
    let first = types_into(&workspace, rig.at("one/d.txt"), "mine", &mut window);
    let second = types_into(&workspace, rig.at("one/e.txt"), "too", &mut window);
    std::fs::write(rig.at("one/e.txt"), "theirs").unwrap();
    std::fs::write(rig.at("drafts"), "").unwrap();
    workspace.update_in(&mut window, |this, window, cx| {
        this.move_into(this.spaces[0].id, target, window, cx);
        assert_eq!(files(this, 0, cx), ["a.md", "b.md", "d.txt", "e.txt"]);
        assert!(is_unsaved(this, first, cx) && is_unsaved(this, second, cx));
        file(this, first).update(cx, |view, cx| view.save(cx));
    });
    window.run_until_parked();
    workspace.read_with(cx, |this, cx| assert!(!is_unsaved(this, first, cx)));
    let saved =
        ["one/d.txt", "one/e.txt"].map(|path| std::fs::read_to_string(rig.at(path)).unwrap());
    assert_eq!(saved, ["mine", "theirs"]);
    close(rig, vec![(workspace, window), (other, beside)]);
}

#[gpui_kit::test]
fn a_file_open_in_two_layouts_moves_with_its_unsaved_text(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-layouts", cx);
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    let path = rig.at("one/d.txt");
    let first = types_into(&workspace, path.clone(), "mine", &mut window);
    let second = workspace.update_in(&mut window, |this, window, cx| {
        this.new_layout(Shape::One, window, cx);
        this.open(Open::Kept(Box::new(Open::File(path.clone()))), window, cx);
        this.active().unwrap()
    });
    window.run_until_parked();
    window.simulate_input("x");
    window.executor().advance_clock(Duration::from_millis(500));
    window.run_until_parked();
    let target = screens(&workspace, cx)[1].clone();
    workspace.update_in(&mut window, |this, window, cx| {
        assert!(is_unsaved(this, first, cx) && is_unsaved(this, second, cx));
        this.move_into(this.spaces[0].id, target.clone(), window, cx);
        assert_eq!(names(this), ["one", "one 2"]);
        assert!(told(this).starts_with("d.txt is open twice"));
        this.message = None;
        this.tear_off(Load::Tab(first), None, window, cx);
        assert_eq!(files(this, 0, cx), ["a.md", "b.md", "d.txt"]);
        assert!(told(this).starts_with("d.txt is open twice"));
    });
    window.simulate_keystrokes("backspace");
    workspace.update_in(&mut window, |this, window, cx| {
        assert!(!is_unsaved(this, second, cx));
        this.move_into(this.spaces[0].id, target, window, cx);
    });
    drop(workspace);
    beside.run_until_parked();
    other.update_in(&mut beside, |this, _, cx| {
        assert_eq!(names(this), ["two", "one", "one 2"]);
        assert_eq!(files(this, 2, cx), ["d.txt"]);
        let (moved, twin) = (this.tabs_of(1)[2], this.tabs_of(2)[0]);
        assert!(is_unsaved(this, moved, cx) && file(this, twin).read(cx).is_saved());
        file(this, moved).update(cx, |view, cx| view.save(cx));
    });
    beside.run_until_parked();
    assert_eq!(std::fs::read_to_string(path).unwrap(), "mine");
    close(rig, vec![(other, beside)]);
}

#[gpui_kit::test]
fn a_file_with_different_unsaved_text_in_two_windows_is_asked_about(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-twice", cx);
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    let path = rig.at("one/d.txt");
    types_into(&workspace, path.clone(), "mine", &mut window);
    types_into(&other, path, "yours", &mut beside);
    let twice = BTreeSet::from(["d.txt".to_owned()]);
    for screen in [&workspace, &other] {
        screen.read_with(cx, |this, cx| {
            assert_eq!(this.open_twice(true, cx), twice);
            assert_eq!(this.open_twice(false, cx), twice);
        });
    }
    workspace.update_in(&mut window, |this, window, cx| {
        assert!(!this.nothing_is_lost(false, window, cx));
    });
    for _ in 0..5 {
        beside.simulate_keystrokes("backspace");
    }
    workspace.read_with(cx, |this, cx| assert!(this.open_twice(true, cx).is_empty()));
    close(rig, vec![(workspace, window), (other, beside)]);
}

#[gpui_kit::test]
fn replacing_leaves_out_a_file_with_unsaved_text_in_another_window(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-replaced", cx);
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    let (theirs, free) = (rig.at("one/d.txt"), rig.at("one/e.txt"));
    types_into(&other, theirs.clone(), "yours", &mut beside);
    for path in [&theirs, &free] {
        std::fs::write(path, "needle").unwrap();
    }
    workspace.update_in(&mut window, |this, window, cx| {
        this.search.update(cx, |search, cx| {
            search.start(Some("needle".to_owned()), window, cx);
        });
    });
    super::file_tests::until(&mut window, |cx| {
        workspace.read_with(cx, |this, cx| this.search.read(cx).count() == Some(2))
    });
    workspace.update_in(&mut window, |this, window, cx| {
        this.search.update(cx, |search, cx| {
            search.replace_with("thread", window, cx);
            cx.emit(SearchEvent::Replace(crate::ui::search_panel::Target::All));
        });
    });
    super::file_tests::until(&mut window, |_| {
        std::fs::read_to_string(&free).unwrap() == "thread"
    });
    assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "needle");
    close(rig, vec![(workspace, window), (other, beside)]);
}

#[gpui_kit::test]
fn an_unsaved_file_stays_when_it_can_no_longer_be_opened_as_text(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-grown", cx);
    let ((workspace, mut window), (other, beside)) = two_windows(&rig, cx);
    let path = rig.at("one/d.txt");
    let tab = types_into(&workspace, path.clone(), "mine", &mut window);
    let target = screens(&workspace, cx)[1].clone();
    for length in [1, 17 * 1024 * 1024] {
        std::fs::File::create(&path)
            .unwrap()
            .set_len(length)
            .unwrap();
        workspace.update_in(&mut window, |this, window, cx| {
            this.hand_tab(tab, target.clone(), None, window, cx);
            this.move_into(this.spaces[0].id, target.clone(), window, cx);
            assert!(told(this).starts_with("d.txt can no longer be opened"));
            assert!(is_unsaved(this, tab, cx));
        });
    }
    std::fs::write(&path, "").unwrap();
    workspace.update_in(&mut window, |this, window, cx| {
        this.hand_tab(tab, target, None, window, cx);
        assert_eq!(files(this, 0, cx), ["a.md", "b.md"]);
    });
    beside.run_until_parked();
    other.read_with(cx, |this, cx| {
        assert_eq!(files(this, 0, cx), ["c.md", "d.txt"]);
        assert!(is_unsaved(this, this.active().unwrap(), cx));
    });
    close(rig, vec![(workspace, window), (other, beside)]);
}

#[gpui_kit::test]
fn the_last_copy_of_a_deleted_file_stays(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-deleted", cx);
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    let paths = [rig.at("one/d.txt"), rig.at("one/e.txt")];
    let opens = |screen: &Entity<Workspace>, path: &PathBuf, window: &mut VisualTestContext| {
        std::fs::write(path, "mine").unwrap();
        let open = Open::Kept(Box::new(Open::File(path.clone())));
        let tab = screen.update_in(window, |this, window, cx| {
            this.open(open, window, cx);
            this.active().unwrap()
        });
        window.run_until_parked();
        tab
    };
    let tabs = paths
        .each_ref()
        .map(|path| opens(&workspace, path, &mut window));
    opens(&other, &paths[1], &mut beside);
    for path in &paths {
        std::fs::remove_file(path).unwrap();
    }
    let target = screens(&workspace, cx)[1].clone();
    let refusals = [
        "d.txt can no longer be opened",
        "The file is also open in the other window",
    ];
    for (tab, refusal) in tabs.into_iter().zip(refusals) {
        workspace.update_in(&mut window, |this, window, cx| {
            this.hand_tab(tab, target.clone(), None, window, cx);
            assert!(told(this).starts_with(refusal));
            assert_eq!(files(this, 0, cx), ["a.md", "b.md", "d.txt", "e.txt"]);
        });
    }
    close(rig, vec![(workspace, window), (other, beside)]);
}

#[gpui_kit::test]
fn a_file_that_saves_itself_moves_unsaved_and_is_saved_when_it_is_left(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-saves", cx);
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    std::fs::write(
        rig.at(".editorconfig"),
        "root = true\n[*]\ntrim_trailing_whitespace = true\n",
    )
    .unwrap();
    let target = screens(&workspace, cx)[1].clone();
    workspace.update_in(&mut window, |this, window, cx| {
        this.hub.update(cx, |hub, cx| {
            hub.change_settings(|settings| settings.editor.autosave = Autosave::OnLeave, cx);
        });
        this.open(Open::Workspace(rig.at("three")), window, cx);
    });
    for (path, whole) in [("three/d.txt", true), ("one/d.txt", false)] {
        let tab = types_into(&workspace, rig.at(path), "mine  ", &mut window);
        workspace.update_in(&mut window, |this, window, cx| {
            if whole {
                this.move_into(this.spaces[1].id, target.clone(), window, cx);
            } else {
                this.hand_tab(tab, target.clone(), None, window, cx);
            }
        });
        beside.run_until_parked();
        assert_eq!(std::fs::read_to_string(rig.at(path)).unwrap(), "");
        other.update_in(&mut beside, |this, window, cx| {
            let tab = this.active().unwrap();
            assert_eq!(this.entry(tab).view.title(cx), "d.txt");
            assert!(is_unsaved(this, tab, cx) && !file(this, tab).read(cx).loses_text(cx));
            this.open(Open::File(rig.at("two/c.md")), window, cx);
        });
        beside.run_until_parked();
        assert_eq!(std::fs::read_to_string(rig.at(path)).unwrap(), "mine");
    }
    close(rig, vec![(workspace, window), (other, beside)]);
}

#[gpui_kit::test]
fn a_window_with_an_unsaved_note_stays_when_its_last_tab_leaves(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-note", cx);
    let (workspace, mut window) = rig.open(started(&rig), cx);
    workspace.update_in(&mut window, |this, window, cx| {
        this.tear_off(Load::Tab(this.active().unwrap()), None, window, cx);
    });
    window.run_until_parked();
    let open = screens(&workspace, cx);
    let (other, mut beside) = enter(&open[1], cx);
    other.update_in(&mut beside, |this, window, cx| {
        this.notes
            .update(cx, |notes, cx| notes.write("Milk", window, cx));
        this.move_into(this.spaces[0].id, open[0].clone(), window, cx);
        assert_eq!(files(this, 0, cx), ["a.md"]);
        this.hand_tab(this.active().unwrap(), open[0].clone(), None, window, cx);
    });
    beside.run_until_parked();
    assert_eq!(screens(&workspace, cx).len(), 2);
    workspace.read_with(cx, |this, cx| assert_eq!(files(this, 0, cx), ["a.md"]));
    other.read_with(cx, |this, cx| {
        assert!(this.tabs.is_empty());
        assert!(this.notes.read(cx).unsaved(cx));
    });
    close(rig, vec![(workspace, window), (other, beside)]);
}

#[gpui_kit::test]
fn a_window_with_an_unsaved_note_stays_when_its_close_dialog_moves_it(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-dialog", cx);
    let ((workspace, window), (other, mut beside)) = two_windows(&rig, cx);
    other.update_in(&mut beside, |this, window, cx| {
        this.notes
            .update(cx, |notes, cx| notes.write("Milk", window, cx));
        assert!(!this.may_leave(window, cx));
    });
    beside.run_until_parked();
    beside.simulate_keystrokes("tab tab enter");
    beside.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("enter").unwrap(),
    });
    beside.run_until_parked();
    other.read_with(cx, |this, cx| {
        assert!(told(this).starts_with("Save your note first"));
        assert_eq!(files(this, 0, cx), ["c.md"]);
        assert!(this.notes.read(cx).unsaved(cx));
    });
    assert_eq!(screens(&workspace, cx).len(), 2);
    close(rig, vec![(workspace, window), (other, beside)]);
}

#[gpui_kit::test]
fn a_file_never_gets_a_second_editor_in_the_window_it_moves_to(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-twin", cx);
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    let tab = types_into(&workspace, rig.at("one/d.txt"), "mine", &mut window);
    let twin = other.update_in(&mut beside, |this, window, cx| {
        this.open(
            Open::Kept(Box::new(Open::File(rig.at("one/d.txt")))),
            window,
            cx,
        );
        this.active().unwrap()
    });
    beside.run_until_parked();
    let target = screens(&workspace, cx)[1].clone();
    let aim = other.read_with(cx, |this, _| Aim::Strip {
        pane: this.focused,
        at: 0,
    });
    workspace.update_in(&mut window, |this, window, cx| {
        this.hand_tab(tab, target.clone(), Some(aim), window, cx);
        assert!(is_unsaved(this, tab, cx));
        file(this, tab).update(cx, |view, cx| view.save(cx));
    });
    window.run_until_parked();
    workspace.update_in(&mut window, |this, window, cx| {
        assert!(!is_unsaved(this, tab, cx));
        this.hand_tab(tab, target, Some(aim), window, cx);
        assert_eq!(files(this, 0, cx), ["a.md", "b.md"]);
    });
    beside.run_until_parked();
    other.read_with(cx, |this, cx| {
        assert_eq!(files(this, 0, cx), ["d.txt", "c.md"]);
        assert_eq!(this.active(), Some(twin));
    });
    assert_eq!(
        std::fs::read_to_string(rig.at("one/d.txt")).unwrap(),
        "mine"
    );
    close(rig, vec![(workspace, window), (other, beside)]);
}

#[gpui_kit::test]
fn a_session_let_go_on_a_workspace_of_another_window_opens_there(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-pill", cx);
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    knows_a_session(&workspace, rig.at("one"), &mut window);
    other.update_in(&mut beside, |this, window, cx| {
        let load = Load::Open(Open::Session("said".to_owned()));
        this.land(load, Aim::Space(this.spaces[0].id), window, cx);
    });
    beside.run_until_parked();
    other.read_with(cx, |this, cx| assert_eq!(sessions(this, cx), ["said"]));
    workspace.read_with(cx, |this, cx| assert!(sessions(this, cx).is_empty()));
    close(rig, vec![(workspace, window), (other, beside)]);
}

#[gpui_kit::test]
fn a_window_with_something_open_over_it_takes_nothing(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-covered", cx);
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    let inside = seen_from(&mut window, &mut beside, (2_000., 1_000.));
    other.update_in(&mut beside, |this, window, cx| {
        this.show_palette(Mode::Everything, window, cx);
    });
    beside.run_until_parked();
    takes(&mut window, FIRST_TAB);
    moves(&mut window, inside);
    assert_eq!(says(&workspace, &mut window).as_deref(), Some("New window"));
    other.update_in(&mut beside, |this, window, cx| {
        assert!(this.aim.is_none());
        this.hide_palette(window, cx);
    });
    moves(&mut window, inside);
    assert_eq!(
        says(&workspace, &mut window).as_deref(),
        Some("Move to two")
    );
    drop(workspace);
    shut(&mut window);
    assert!(!beside.update(|_, cx| crossing::is_outside(cx)));
    close(rig, vec![(other, beside)]);
}

#[gpui_kit::test]
fn a_drag_stops_when_the_window_it_came_from_closes_and_no_other(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-shut", cx);
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    let inside = seen_from(&mut window, &mut beside, (2_000., 1_000.));
    other.update_in(&mut beside, |this, window, cx| {
        this.tear_off(Load::Open(Open::File(rig.at("two/a.md"))), None, window, cx);
    });
    beside.run_until_parked();
    let (third, mut third_window) = enter(&screens(&workspace, cx)[2], cx);
    takes(&mut window, FIRST_TAB);
    moves(&mut window, inside);
    drop(third);
    shut(&mut third_window);
    assert_eq!(
        says(&workspace, &mut window).as_deref(),
        Some("Move to two")
    );
    drop(workspace);
    shut(&mut window);
    assert!(!beside.update(|_, cx| cx.has_active_drag() || crossing::is_outside(cx)));
    other.read_with(cx, |this, _| assert!(this.aim.is_none()));

    other.update_in(&mut beside, |this, window, cx| {
        this.tear_off(Load::Open(Open::File(rig.at("two/a.md"))), None, window, cx);
    });
    beside.run_until_parked();
    let (third, mut third_window) = enter(&screens(&other, cx)[1], cx);
    takes(&mut third_window, FIRST_TAB);
    assert!(beside.update(|_, cx| cx.has_active_drag()));
    drop(third);
    shut(&mut third_window);
    assert!(!beside.update(|_, cx| cx.has_active_drag()));
    close(rig, vec![(other, beside)]);
}

#[gpui_kit::test]
fn a_drag_stops_when_the_window_it_came_from_loses_focus_and_no_other(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-focus", cx);
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    let inside = seen_from(&mut window, &mut beside, (2_000., 1_000.));
    for spot in [at(SECOND_TAB), inside] {
        beside.update(|window, _| window.activate_window());
        beside.run_until_parked();
        takes(&mut window, FIRST_TAB);
        moves(&mut window, at(SECOND_TAB));
        moves(&mut window, spot);
        beside.deactivate_window();
        window.update(|window, _| window.activate_window());
        window.run_until_parked();
        workspace.read_with(cx, |this, cx| {
            assert!(cx.has_active_drag());
            assert_eq!(files(this, 0, cx), ["b.md", "a.md"]);
        });
        window.deactivate_window();
        workspace.read_with(cx, |this, cx| {
            assert!(!cx.has_active_drag() && !crossing::is_outside(cx));
            assert_eq!(files(this, 0, cx), ["a.md", "b.md"]);
        });
        other.read_with(cx, |this, _| assert!(this.aim.is_none()));
        window.simulate_mouse_up(spot, MouseButton::Left, Modifiers::none());
        window.executor().advance_clock(Duration::from_secs(1));
        window.run_until_parked();
    }
    close(rig, vec![(workspace, window), (other, beside)]);
}

#[gpui_kit::test]
fn every_window_keeps_its_own_place_when_lattice_quits(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-places", cx);
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    let place = |this: &Entity<Workspace>, window: &mut VisualTestContext| {
        this.update_in(window, |this, window, cx| this.place_of(window, cx))
    };
    let [first, second] = [place(&workspace, &mut window), place(&other, &mut beside)];
    assert_ne!(first, second);
    let hub = workspace.update_in(&mut window, |this, window, cx| {
        this.quit(window, cx);
        this.hub.clone()
    });
    drop((workspace, other));
    window.run_until_parked();
    assert!(cx.windows().is_empty());
    hub.read_with(cx, |hub, _| {
        assert_eq!(hub.state.window, Some(first));
        let file = settings::load::<Spaces>(&hub.spaces_file()).unwrap();
        assert_eq!(file.beside[0].place, Some(second));
    });
    drop(hub);
    cx.update(|_| {});
    rig.remove();
}

#[gpui_kit::test]
fn a_page_stays_in_sight_while_it_is_resized_and_hides_under_a_dragged_tab(
    cx: &mut TestAppContext,
) {
    let rig = Rig::new("resized", cx);
    let state = State {
        panes: pane(vec![rig.file("one/a.md"), rig.file("one/b.md")], 2),
        ..started(&rig)
    };
    let (workspace, mut window) = rig.open(state, cx);
    window.simulate_keystrokes("ctrl-\\");
    workspace.update_in(&mut window, |this, window, cx| {
        this.show_panel(Panel::Groups, window, cx);
    });
    window.run_until_parked();
    let rects = |window: &mut VisualTestContext| {
        workspace.update_in(window, |this, window, _| {
            [0, 1].map(|at| this.rect_of(this.order()[at], window))
        })
    };
    let is_covered = |window: &mut VisualTestContext| {
        workspace.read_with(window, |this, cx| {
            assert!(cx.has_active_drag());
            this.covered
        })
    };
    let [first, second] = rects(&mut window);
    let divider = (first.x + first.w + second.x) / 2.;
    for x in [first.x - 0.5, divider] {
        let before = rects(&mut window).map(|rect| rect.w);
        takes(&mut window, (x, 450.));
        moves(&mut window, at((x + 60., 450.)));
        assert!(!is_covered(&mut window));
        assert_ne!(rects(&mut window).map(|rect| rect.w), before);
        lets_go(&mut window, at((x, 450.)));
    }
    let [first, _] = rects(&mut window);
    takes(&mut window, (first.x + 60., 18.));
    assert!(is_covered(&mut window));
    lets_go(&mut window, at((first.x + 60., 18.)));
    close(rig, vec![(workspace, window)]);
}

#[gpui_kit::test]
fn a_large_picture_covers_the_whole_window_and_keeps_what_is_behind_it_still(
    cx: &mut TestAppContext,
) {
    let rig = Rig::new("picture", cx);
    let state = State {
        panes: pane(vec![rig.file("one/a.md"), rig.file("one/b.md")], 2),
        ..started(&rig)
    };
    let (workspace, mut window) = rig.open(state, cx);
    window.simulate_keystrokes("ctrl-\\");
    knows_a_session(&workspace, rig.at("one"), &mut window);
    workspace.update_in(&mut window, |this, window, cx| {
        this.show_panel(Panel::Groups, window, cx);
        this.open(Open::Session("said".to_owned()), window, cx);
    });
    window.run_until_parked();
    let widths = |window: &mut VisualTestContext| {
        workspace.update_in(window, |this, window, _| {
            [0, 1].map(|at| this.rect_of(this.order()[at], window).w)
        })
    };
    let edges = workspace.update_in(&mut window, |this, window, _| {
        let [first, second] = [0, 1].map(|at| this.rect_of(this.order()[at], window));
        [first.x - 0.5, (first.x + first.w + second.x) / 2.]
    });
    let pulls = |window: &mut VisualTestContext| {
        edges.map(|x| {
            let before = widths(window);
            takes(window, (x, 450.));
            moves(window, at((x + 60., 450.)));
            let has_moved = widths(window) != before;
            lets_go(window, at((x, 450.)));
            has_moved
        })
    };
    assert_eq!(pulls(&mut window), [true, true]);
    workspace.update_in(&mut window, |this, window, cx| {
        let Some(View::Session(view)) = this.active_view() else {
            panic!("the session is in front");
        };
        let bytes = vec![0x89, b'P', b'N', b'G'];
        let image = Arc::new(Image::from_bytes(ImageFormat::Png, bytes.clone()));
        view.update(cx, |view, cx| {
            view.open_large(vec![Arc::new(bytes)], 0, image, window, cx);
        });
    });
    window.run_until_parked();
    assert!(workspace.read_with(&window, |this, _| this.covered));
    assert_eq!(pulls(&mut window), [false, false]);
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    assert!(!workspace.read_with(&window, |this, _| this.covered));
    assert_eq!(pulls(&mut window), [true, true]);
    close(rig, vec![(workspace, window)]);
}

#[gpui_kit::test]
fn saving_all_reaches_every_window_and_names_a_file_that_changed_on_disk(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-saved", cx);
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    let rules = "root = true\n[*]\ninsert_final_newline = true\n";
    std::fs::write(rig.at("one/.editorconfig"), rules).unwrap();
    let [mine, theirs, changed] = ["one/d.txt", "one/e.txt", "two/f.txt"].map(|name| rig.at(name));
    let hidden = types_into(&workspace, mine.clone(), "mine", &mut window);
    let beneath = types_into(&other, theirs.clone(), "yours", &mut beside);
    let left = types_into(&other, changed.clone(), "late", &mut beside);
    workspace.update_in(&mut window, |this, window, cx| {
        this.open(Open::File(rig.at("one/a.md")), window, cx);
    });
    window.run_until_parked();
    std::fs::write(&changed, "changed").unwrap();
    let saves = |window: &mut VisualTestContext, told_after: &str| {
        workspace.update_in(window, |_, window, cx| {
            window.dispatch_action(Box::new(SaveAll), cx);
        });
        for _ in 0..3 {
            window.executor().advance_clock(SAVING_LOOKS);
            window.run_until_parked();
        }
        workspace.read_with(window, |this, _| assert_eq!(told(this), told_after));
    };
    saves(
        &mut window,
        "Saved 2 files. Not saved: f.txt (changed on disk)",
    );
    for (path, text) in [
        (&mine, "mine\n"),
        (&theirs, "yours\n"),
        (&changed, "changed"),
    ] {
        assert_eq!(&std::fs::read_to_string(path).unwrap(), text);
    }
    workspace.read_with(cx, |this, cx| assert!(!is_unsaved(this, hidden, cx)));
    other.read_with(cx, |this, cx| {
        assert!(!is_unsaved(this, beneath, cx));
        assert!(is_unsaved(this, left, cx));
    });
    saves(&mut window, "Not saved: f.txt (changed on disk)");
    beside.executor().advance_clock(Duration::from_secs(3));
    beside.run_until_parked();
    let late = other.read_with(cx, |this, _| file(this, left));
    late.read_with(cx, |file, _| {
        assert_eq!(file.why_unsaved().as_deref(), Some("changed on disk"));
    });
    late.update(cx, |file, cx| file.close(cx));
    saves(&mut window, "Nothing to save");
    drop(late);
    close(rig, vec![(workspace, window), (other, beside)]);
}

#[gpui_kit::test]
fn saving_all_counts_only_what_was_written(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-counted", cx);
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    let [twice, once, dropped] = ["one/d.txt", "one/e.txt", "one/f.txt"].map(|name| rig.at(name));
    let mine = types_into(&workspace, twice.clone(), "mine", &mut window);
    let yours = types_into(&other, twice.clone(), "yours", &mut beside);
    types_into(&workspace, once.clone(), "once", &mut window);
    let closed = types_into(&workspace, dropped.clone(), "dropped", &mut window);
    workspace.update_in(&mut window, |this, window, cx| {
        this.save_all(cx);
        this.drop_tab(closed, window, cx);
    });
    for _ in 0..3 {
        window.executor().advance_clock(SAVING_LOOKS);
        window.run_until_parked();
    }
    workspace.read_with(cx, |this, _| {
        assert_eq!(
            told(this),
            "Saved 2 files. Not saved: d.txt (changed on disk)"
        );
    });
    let mine = workspace.read_with(cx, |this, cx| is_unsaved(this, mine, cx));
    let yours = other.read_with(cx, |this, cx| is_unsaved(this, yours, cx));
    assert_ne!(mine, yours);
    let kept = if mine { "yours" } else { "mine" };
    for (path, text) in [(&twice, kept), (&once, "once"), (&dropped, "")] {
        assert_eq!(&std::fs::read_to_string(path).unwrap(), text);
    }
    close(rig, vec![(workspace, window), (other, beside)]);
}

#[gpui_kit::test]
fn choosing_autosave_saves_what_is_already_unsaved_in_every_window(cx: &mut TestAppContext) {
    let rig = Rig::new("crossing-chosen", cx);
    let ((workspace, mut window), (other, mut beside)) = two_windows(&rig, cx);
    let hub = workspace.read_with(cx, |this, _| this.hub.clone());
    for (autosave, waits) in [
        (Autosave::AfterPause, Duration::from_secs(2)),
        (Autosave::OnLeave, Duration::ZERO),
    ] {
        let name = |at: &str| rig.at(&format!("one/{at}-{}.txt", waits.as_secs()));
        let paths = [name("d"), name("e")];
        types_into(&workspace, paths[0].clone(), "mine", &mut window);
        types_into(&other, paths[1].clone(), "yours", &mut beside);
        for (screen, window, back) in [
            (&workspace, &mut window, "one/a.md"),
            (&other, &mut beside, "two/c.md"),
        ] {
            screen.update_in(window, |this, window, cx| {
                this.open(Open::File(rig.at(back)), window, cx);
            });
            window.run_until_parked();
        }
        for path in &paths {
            assert_eq!(std::fs::read_to_string(path).unwrap(), "");
        }
        hub.update(cx, |hub, cx| {
            hub.change_settings(|settings| settings.editor.autosave = autosave, cx);
        });
        window.run_until_parked();
        window.executor().advance_clock(waits);
        window.run_until_parked();
        for (path, text) in paths.iter().zip(["mine", "yours"]) {
            assert_eq!(std::fs::read_to_string(path).unwrap(), text, "{autosave:?}");
        }
        hub.update(cx, |hub, cx| {
            hub.change_settings(|settings| settings.editor.autosave = Autosave::Off, cx);
        });
        window.run_until_parked();
    }
    drop(hub);
    close(rig, vec![(workspace, window), (other, beside)]);
}
