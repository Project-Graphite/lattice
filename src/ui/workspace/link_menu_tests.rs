use super::beside::tests::{enter, screens};
use super::linking::{Destination, Linking};
use super::spaces::tests::{Rig, pane, shut};
use super::*;
use crate::menus::Listed;
use crate::settings::State;
use crate::system::REVEAL;
use crate::terminal::TerminalEvent;
use crate::ui::links::on_link;
use crate::ui::web_state::browsing;
use gpui_kit::base::test_support::snapshots;
use gpui_kit::{Role, TestAppContext, VisualTestContext};
use std::prelude::v1::test;
use std::time::{Duration, Instant};

const PAGE: &str = "https://example.com/page";

fn rig(name: &str, cx: &mut TestAppContext) -> (Rig, State) {
    let rig = Rig::new(name, cx);
    let state = State {
        panes: pane(vec![rig.file("one/a.md")], 1),
        folder: Some(rig.at("one")),
        ..State::default()
    };
    (rig, state)
}

fn done(rig: Rig, workspace: Entity<Workspace>, mut window: VisualTestContext) {
    drop(workspace);
    shut(&mut window);
    rig.remove();
}

fn rows(window: &mut VisualTestContext) -> Vec<(String, Point<Pixels>)> {
    window.run_until_parked();
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        let rows = snapshots(window).into_iter();
        rows.filter(|row| row.role() == Some(Role::MenuItem))
            .filter_map(|row| Some((row.label()?.to_owned(), row.bounds().center())))
            .collect()
    })
}

fn labels(window: &mut VisualTestContext) -> Vec<String> {
    rows(window).into_iter().map(|(label, _)| label).collect()
}

#[track_caller]
fn choose(label: &str, window: &mut VisualTestContext) {
    let rows = rows(window);
    let Some((_, at)) = rows.iter().find(|(name, _)| name == label) else {
        panic!("{label} is not in {rows:?}");
    };
    window.simulate_click(*at, Modifiers::none());
    window.run_until_parked();
}

fn offers(workspace: &Entity<Workspace>, open: Open, window: &mut VisualTestContext) {
    workspace.update_in(window, |this, window, cx| {
        browsing(&this.hub, cx).update(cx, |browsing, _| browsing.is_ready = true);
        this.offer_link(open, point(px(500.), px(200.)), window, cx);
        assert!(this.menu.is_some());
    });
}

fn page() -> Open {
    Open::Web(PAGE.to_owned())
}

fn is_page(this: &Workspace, id: u64, private: bool, cx: &App) -> bool {
    matches!(this.view(id), Some(View::Web(view))
        if view.read(cx).url == PAGE && view.read(cx).private == private)
}

fn pages(this: &Workspace, private: bool, cx: &App) -> Vec<u64> {
    let ids = this.tabs.iter().map(|tab| tab.id);
    ids.filter(|&id| is_page(this, id, private, cx)).collect()
}

#[gpui_kit::test]
fn a_link_to_a_page_opens_where_its_menu_says(cx: &mut TestAppContext) {
    let (rig, state) = rig("link-menu-page", cx);
    let (workspace, mut window) = rig.open(state, cx);
    let first = workspace.read_with(&window, |this, _| this.active().unwrap());
    offers(&workspace, page(), &mut window);
    assert_eq!(
        labels(&mut window),
        [
            "Open in a new tab",
            "Open in the background",
            "Open in a new window",
            "Open to the left",
            "Open to the right",
            "Open below",
            "New tab group…",
            "Open in a private tab",
            "Open in another browser",
            "Copy link",
        ]
    );

    choose("Open in the background", &mut window);
    let behind = workspace.read_with(&window, |this, cx| {
        assert_eq!(this.active(), Some(first));
        let made = pages(this, false, cx);
        assert_eq!(made.len(), 1);
        assert_eq!(this.holder(made[0]), this.holder(first));
        made[0]
    });

    offers(&workspace, page(), &mut window);
    choose("Open in a new tab", &mut window);
    workspace.update_in(&mut window, |this, window, cx| {
        let made = pages(this, false, cx);
        assert_eq!(made.len(), 2);
        assert_ne!(this.active(), Some(behind));
        assert!(is_page(this, this.active().unwrap(), false, cx));
        assert!(this.tabs.iter().any(|tab| tab.id == first));
        this.activate(Some(first), window, cx);
    });

    offers(&workspace, page(), &mut window);
    choose("Open in a private tab", &mut window);
    workspace.update_in(&mut window, |this, window, cx| {
        assert_eq!(pages(this, true, cx), [this.active().unwrap()]);
        assert_eq!(pages(this, false, cx).len(), 2);
        this.activate(Some(first), window, cx);
    });

    offers(&workspace, page(), &mut window);
    choose("Copy link", &mut window);
    let copied = window.update(|_, cx| cx.read_from_clipboard().and_then(|held| held.text()));
    assert_eq!(copied.as_deref(), Some(PAGE));
    done(rig, workspace, window);
}

#[gpui_kit::test]
fn a_link_opens_in_the_area_on_the_side_that_was_chosen(cx: &mut TestAppContext) {
    let (rig, state) = rig("link-menu-sides", cx);
    let (workspace, mut window) = rig.open(state, cx);
    let home = workspace.read_with(&window, |this, _| this.focused);
    for (label, side, areas) in [
        ("Open to the right", Side::Right, 2),
        ("Open to the left", Side::Left, 3),
        ("Open below", Side::Bottom, 4),
        ("Open to the right", Side::Right, 4),
    ] {
        offers(&workspace, page(), &mut window);
        choose(label, &mut window);
        workspace.update_in(&mut window, |this, window, cx| {
            assert_eq!(this.order().len(), areas, "{label}");
            let made = this.active().unwrap();
            assert!(is_page(this, made, false, cx), "{label}");
            assert_eq!(
                this.holder(made),
                this.neighbour(home, side, window),
                "{label}"
            );
            let kept = this.pane(home).active.unwrap();
            assert!(matches!(this.view(kept), Some(View::File(_))), "{label}");
            this.activate(Some(kept), window, cx);
        });
    }
    let right = workspace.update_in(&mut window, |this, window, _| {
        let right = this.neighbour(home, Side::Right, window).unwrap();
        this.pane(right).tabs.len()
    });
    assert_eq!(right, 2);
    done(rig, workspace, window);
}

#[gpui_kit::test]
fn a_link_joins_a_tab_group_or_starts_one(cx: &mut TestAppContext) {
    let (rig, state) = rig("link-menu-groups", cx);
    let (workspace, mut window) = rig.open(state, cx);
    let private = Open::Tab {
        url: PAGE.to_owned(),
        private: true,
    };
    let group = workspace.update_in(&mut window, |this, window, cx| {
        let first = this.active().unwrap();
        this.send_to_new_group(page(), "Reading".to_owned(), window, cx);
        let made = this.active().unwrap();
        let group = this.group_with(made).unwrap();
        assert_eq!(
            (group.name.as_str(), &group.tabs[..]),
            ("Reading", &[made][..])
        );
        let group = group.id;
        assert!(this.group_with(first).is_none());
        this.activate(Some(first), window, cx);
        this.send_to(private, Destination::Group(group), window, cx);
        assert_eq!(pages(this, true, cx).len(), 1);
        this.activate(Some(first), window, cx);
        assert_eq!(this.tab_group(group).unwrap().tabs.len(), 2);
        assert!(
            this.page_places(this.focused, window, cx)
                .contains(&Listed::Under(
                    "Add to tab group".to_owned(),
                    vec![
                        Listed::Item("Reading".to_owned(), Linking::To(Destination::Group(group)),),
                        Listed::Line,
                        Destination::NewGroup.listed(),
                    ],
                ))
        );
        group
    });
    offers(&workspace, page(), &mut window);
    assert!(labels(&mut window).contains(&"Add to tab group".to_owned()));
    let at = rows(&mut window)
        .into_iter()
        .find_map(|(label, at)| (label == "Add to tab group").then_some(at));
    window.simulate_mouse_move(at.unwrap(), None, Modifiers::none());
    choose("Reading", &mut window);
    workspace.read_with(&window, |this, _| {
        assert_eq!(this.tab_group(group).unwrap().tabs.len(), 3);
    });
    done(rig, workspace, window);
}

#[gpui_kit::test]
fn a_link_opens_in_a_window_of_its_own_and_a_private_one_stays_private(cx: &mut TestAppContext) {
    let (rig, state) = rig("link-menu-window", cx);
    let (workspace, mut window) = rig.open(state, cx);
    let first = workspace.read_with(&window, |this, _| this.active().unwrap());
    offers(&workspace, page(), &mut window);
    choose("Open in a new window", &mut window);
    workspace.update_in(&mut window, |this, window, cx| {
        let private = Open::Tab {
            url: PAGE.to_owned(),
            private: true,
        };
        this.send_to(private, Destination::Window, window, cx);
    });
    window.run_until_parked();
    let open = screens(&workspace, cx);
    assert_eq!(open.len(), 3);
    for (screen, private) in open[1..].iter().zip([false, true]) {
        let (other, mut beside) = enter(screen, cx);
        other.read_with(&beside, |this, cx| {
            assert_eq!(pages(this, private, cx).len(), 1);
            assert!(pages(this, !private, cx).is_empty());
        });
        drop(other);
        beside.update(|window, _| window.remove_window());
        beside.run_until_parked();
    }
    workspace.read_with(&window, |this, _| {
        assert_eq!(this.active(), Some(first));
        assert_eq!(this.tabs.len(), 1);
    });
    done(rig, workspace, window);
}

#[gpui_kit::test]
fn a_link_to_a_file_or_a_folder_offers_what_fits_it(cx: &mut TestAppContext) {
    let (rig, state) = rig("link-menu-files", cx);
    std::fs::write(rig.at("one/run.cmd"), "").unwrap();
    let (workspace, mut window) = rig.open(state, cx);
    let places = [
        "Open in a new tab",
        "Open in the background",
        "Open in a new window",
        "Open to the left",
        "Open to the right",
        "Open below",
        "New tab group…",
        "Show in the file list",
    ];
    let named = TerminalEvent::OpenFile(rig.at("one/b.md"), Some((1, 1)));
    let at_line = Open::from_terminal(&named).unwrap();
    offers(&workspace, at_line, &mut window);
    assert_eq!(
        labels(&mut window),
        [&places[..], &["Open in default app", REVEAL, "Copy path"]].concat()
    );
    choose("Open to the right", &mut window);
    workspace.read_with(&window, |this, cx| {
        assert_eq!(this.order().len(), 2);
        assert_eq!(this.entry(this.active().unwrap()).view.title(cx), "b.md");
    });
    offers(&workspace, Open::File(rig.at("one/a.md")), &mut window);
    assert!(!labels(&mut window).contains(&"Open in the background".to_owned()));
    offers(&workspace, Open::File(rig.at("one/run.cmd")), &mut window);
    assert!(!labels(&mut window).contains(&"Open in default app".to_owned()));
    offers(&workspace, Open::Place(rig.at("two")), &mut window);
    assert_eq!(
        labels(&mut window),
        [
            "Show in the file list",
            "Terminal here",
            "Open as a workspace",
            REVEAL,
            "Copy path"
        ]
    );
    offers(
        &workspace,
        Open::Web("mailto:a@b.test".to_owned()),
        &mut window,
    );
    assert_eq!(labels(&mut window), ["Open in default app", "Copy link"]);
    offers(&workspace, Open::Web("#a-heading".to_owned()), &mut window);
    assert_eq!(labels(&mut window), ["Copy link"]);
    done(rig, workspace, window);
}

#[gpui_kit::test]
fn an_open_tab_moves_to_the_areas_beside_it(cx: &mut TestAppContext) {
    let (rig, state) = rig("link-menu-moves", cx);
    let (workspace, mut window) = rig.open(state, cx);
    let menu = |id: u64, window: &mut VisualTestContext| {
        workspace.update_in(window, |this, window, cx| {
            let menu = this.tab_menu(id, window, cx);
            this.show_menu(point(px(500.), px(100.)), menu, window, cx);
        });
        let moves = labels(window).into_iter();
        let moves = moves.filter(|label| label.starts_with("Move to the") || label == "Split left");
        moves.collect::<Vec<_>>()
    };
    let first = workspace.read_with(&window, |this, _| this.active().unwrap());
    assert_eq!(menu(first, &mut window), ["Split left"]);
    let second = workspace.update_in(&mut window, |this, window, cx| {
        this.menu = None;
        this.send_to(
            Open::File(rig.at("one/b.md")),
            Destination::Beside(Side::Right),
            window,
            cx,
        );
        this.active().unwrap()
    });
    assert_eq!(
        menu(second, &mut window),
        ["Split left", "Move to the left"]
    );
    choose("Move to the left", &mut window);
    workspace.read_with(&window, |this, _| {
        assert_eq!(this.holder(second), this.holder(first));
    });
    done(rig, workspace, window);
}

#[gpui_kit::test]
fn a_right_click_on_a_link_asks_and_a_left_click_follows_it(cx: &mut TestAppContext) {
    let (rig, state) = rig("link-menu-clicks", cx);
    let (workspace, mut window) = rig.open(state, cx);
    for (button, tabs) in [(MouseButton::Right, 1), (MouseButton::Left, 2)] {
        window.update(|window, cx| {
            let hub = workspace.read(cx).hub.clone();
            let event = ClickEvent::Mouse(MouseClickEvent {
                down: MouseDownEvent {
                    button,
                    ..MouseDownEvent::default()
                },
                up: MouseUpEvent {
                    button,
                    ..MouseUpEvent::default()
                },
            });
            on_link(hub, Some(rig.at("one")))(&"b.md".into(), &event, window, cx);
        });
        let started = Instant::now();
        let is_done = |this: &Workspace| match button {
            MouseButton::Right => this.menu.is_some(),
            _ => this.tabs.len() == tabs,
        };
        while !workspace.read_with(&window, |this, _| is_done(this)) {
            assert!(started.elapsed() < Duration::from_secs(20), "{button:?}");
            std::thread::sleep(Duration::from_millis(20));
            window.run_until_parked();
        }
        workspace.update_in(&mut window, |this, _, _| {
            assert_eq!(this.tabs.len(), tabs, "{button:?}");
            this.menu = None;
        });
    }
    done(rig, workspace, window);
}
