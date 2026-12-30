use super::spaces::tests::{Rig, pane, shut};
use super::*;
use crate::settings::State;
use crate::ui::dialogs;
use crate::ui::parts::tests::cursor_at;
use gpui_kit::base::test_support::snapshots;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{Role, TestAppContext, VisualTestContext};
use std::prelude::v1::test;

const HAND: CursorStyle = CursorStyle::PointingHand;
const ARROW: CursorStyle = CursorStyle::Arrow;

fn rig(name: &str, tab: impl FnOnce(&Rig) -> SavedTab, cx: &mut TestAppContext) -> (Rig, State) {
    let rig = Rig::new(name, cx);
    let state = State {
        panes: pane(vec![tab(&rig)], 0),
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

fn dividers(
    workspace: &Entity<Workspace>,
    window: &mut VisualTestContext,
) -> [(Point<Pixels>, Point<Pixels>, CursorStyle); 3] {
    workspace.update(window, |this, cx| {
        for area in Area::SHOWN {
            this.docks.at_mut(area).open = true;
        }
        this.bare = Some(Area::Right);
        cx.notify();
    });
    window.run_until_parked();
    window.update(|window, cx| window.draw(cx).clear(cx));
    let area = workspace.read_with(window, |this, _| this.area);
    let (middle, half) = (area.x + area.w / 2., area.y + area.h / 2.);
    let (across, down) = (point(px(1.), px(0.)), point(px(0.), px(1.)));
    [
        (
            point(px(area.x - 0.5), px(half)),
            across,
            CursorStyle::ResizeColumn,
        ),
        (
            point(px(area.x + area.w + 0.5), px(half)),
            across,
            CursorStyle::ResizeColumn,
        ),
        (
            point(px(middle), px(area.y + area.h + 0.5)),
            down,
            CursorStyle::ResizeRow,
        ),
    ]
}

#[gpui_kit::test]
fn a_divider_shows_its_direction_on_its_whole_width_and_all_through_a_drag(
    cx: &mut TestAppContext,
) {
    let (rig, state) = rig("cursor-dividers", |rig| rig.file("one/a.md"), cx);
    let (workspace, mut window) = rig.open(state, cx);
    for (middle, along, wanted) in dividers(&workspace, &mut window) {
        for off in -3..=3 {
            let at = middle + along * off as f32;
            assert_eq!(cursor_at(at, None, &mut window), wanted, "{off} at {at:?}");
        }
        window.simulate_mouse_down(middle, MouseButton::Left, Modifiers::none());
        for to in [middle + along * 9., point(px(5.), px(5.)), middle] {
            let seen = cursor_at(to, MouseButton::Left, &mut window);
            assert_eq!(seen, wanted, "dragged to {to:?}");
        }
        window.simulate_mouse_up(middle, MouseButton::Left, Modifiers::none());
    }
    done(rig, workspace, window);
}

#[gpui_kit::test]
fn a_page_leaves_the_dividers_beside_it_their_whole_width(cx: &mut TestAppContext) {
    let (rig, state) = rig("cursor-page", |rig| rig.file("one/a.md"), cx);
    let (workspace, mut window) = rig.open(state, cx);
    workspace.update_in(&mut window, |this, window, cx| {
        this.open(Open::Web("https://example.com/page".to_owned()), window, cx);
    });
    dividers(&workspace, &mut window);
    let edges = workspace.update_in(&mut window, |this, window, cx| {
        let pane = this.focused;
        this.clear_of_dividers(pane, this.rect_of(pane, window), window, cx)
    });
    let clear = Edges {
        left: px(3.),
        right: px(3.),
        bottom: px(3.),
        ..Edges::default()
    };
    assert_eq!(edges, clear);
    done(rig, workspace, window);
}

#[gpui_kit::test]
fn a_dragged_tab_shows_that_it_is_carried(cx: &mut TestAppContext) {
    let (rig, state) = rig("cursor-tab", |rig| rig.file("one/a.md"), cx);
    let (workspace, mut window) = rig.open(state, cx);
    let [(left, ..), ..] = dividers(&workspace, &mut window);
    let tab = point(left.x + px(40.), px(18.));
    assert_eq!(cursor_at(tab, None, &mut window), HAND);
    window.simulate_mouse_down(tab, MouseButton::Left, Modifiers::none());
    for to in [tab + point(px(30.), px(3.)), point(px(700.), px(400.))] {
        let seen = cursor_at(to, MouseButton::Left, &mut window);
        assert_eq!(seen, GRABBING, "dragged to {to:?}");
    }
    window.simulate_mouse_up(tab, MouseButton::Left, Modifiers::none());
    assert_eq!(cursor_at(tab, None, &mut window), HAND);
    done(rig, workspace, window);
}

fn places(window: &mut VisualTestContext) -> Vec<(String, Role, bool, Point<Pixels>)> {
    window.run_until_parked();
    window.update(|window, cx| {
        window.draw(cx).clear(cx);
        let whole = Bounds::new(Point::default(), window.viewport_size());
        let mut seen = snapshots(window);
        seen.retain(|one| one.visible() && whole.contains(&one.bounds().center()));
        seen.iter()
            .filter_map(|one| {
                let is_off = one.disabled() == Some(true);
                let name = one.label().unwrap_or_default().to_owned();
                Some((name, one.role()?, is_off, one.bounds().center()))
            })
            .collect()
    })
}

#[gpui_kit::test]
fn an_open_menu_offers_its_rows_and_quiets_everything_else(cx: &mut TestAppContext) {
    let (rig, state) = rig("cursor-menu", |rig| rig.file("one/a.md"), cx);
    let (workspace, mut window) = rig.open(state, cx);
    let edges = dividers(&workspace, &mut window);
    workspace.update_in(&mut window, |this, window, cx| {
        let menu = PopupMenu::build(window, cx, |menu, window, cx| {
            menu.label("Heading")
                .item(PopupMenuItem::new("First"))
                .item(PopupMenuItem::new("Second"))
                .submenu("More", window, cx, |menu, _, _| {
                    menu.item(PopupMenuItem::new("Inner"))
                })
        });
        this.show_menu(point(px(500.), px(200.)), menu, window, cx);
    });
    let mut pressed = Vec::new();
    for name in ["First", "Second", "More", "Inner", "First"] {
        let rows = places(&mut window);
        let row = rows
            .iter()
            .find(|(label, role, ..)| label == name && *role == Role::MenuItem);
        let (.., at) = row.unwrap_or_else(|| panic!("{name} is not in {rows:?}"));
        pressed.push(cursor_at(*at, None, &mut window));
    }
    assert_eq!(pressed, [HAND; 5]);
    assert_eq!(
        cursor_at(point(px(530.), px(214.)), None, &mut window),
        ARROW
    );
    for (at, ..) in edges {
        assert_eq!(cursor_at(at, None, &mut window), ARROW, "{at:?}");
    }
    done(rig, workspace, window);
}

#[gpui_kit::test]
fn what_lies_under_a_dialog_changes_nothing(cx: &mut TestAppContext) {
    let (rig, state) = rig("cursor-dialog", |rig| rig.file("one/a.md"), cx);
    let (workspace, mut window) = rig.open(state, cx);
    let edges = dividers(&workspace, &mut window);
    window.update(|window, cx| {
        dialogs::confirm("Sure?", String::new(), "Yes", |_, _| {}, window, cx);
    });
    window.run_until_parked();
    for (at, ..) in edges {
        assert_eq!(cursor_at(at, None, &mut window), ARROW, "{at:?}");
    }
    done(rig, workspace, window);
}

#[gpui_kit::test]
fn every_control_on_a_page_shows_whether_it_can_be_pressed(cx: &mut TestAppContext) {
    let pages = [
        SavedTab::Settings,
        SavedTab::Customise,
        SavedTab::Usage,
        SavedTab::Table,
    ];
    let mut wrong = Vec::new();
    for (at, page) in pages.into_iter().enumerate() {
        let title = format!("{page:?}");
        let (rig, state) = rig(&format!("cursor-page-{at}"), |_| page, cx);
        let (workspace, mut window) = rig.open(state, cx);
        let controls = places(&mut window);
        assert!(controls.len() > 3, "{title}: {controls:?}");
        for (name, role, is_off, at) in controls {
            let is_of_the_window = ["Minimize", "Maximize", "Close"].contains(&name.as_str());
            let presses = [Role::Button, Role::Switch, Role::CheckBox].contains(&role);
            if is_of_the_window || !presses {
                continue;
            }
            let seen = cursor_at(at, None, &mut window);
            if seen != if is_off { ARROW } else { HAND } {
                wrong.push(format!(
                    "{title}: {role:?} {name:?} {is_off} {at:?} {seen:?}"
                ));
            }
        }
        done(rig, workspace, window);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
