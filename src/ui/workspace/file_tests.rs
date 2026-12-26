use super::*;
use crate::settings::{Settings, State};
use crate::ui::Paths;
use gpui_kit::component::Root;
use gpui_kit::component::dialog::Confirm;
use gpui_kit::{TestAppContext, VisualTestContext};
use std::fs;
use std::prelude::v1::test;

pub(super) fn project(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src").join("alpha.rs"), "one\ntwo needle\n").unwrap();
    fs::write(root.join("beta.txt"), "needle\r\nother\r\n").unwrap();
    root
}

pub(super) fn open<'a>(
    folder: &Path,
    cx: &'a mut TestAppContext,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::init(Default::default(), cx);
        bind_keys(cx);
    });
    let paths = Paths {
        home: folder.to_owned(),
        beacon: folder.join(".data"),
        data: folder.join(".data"),
        settings: folder.join(".data").join("settings.json"),
        state: folder.join(".data").join("state.json"),
    };
    fs::create_dir_all(&paths.data).unwrap();
    let state = State {
        folder: Some(folder.to_owned()),
        ..State::default()
    };
    let mut workspace = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let hub = cx.new(|cx| {
            Hub::new(
                paths,
                Settings {
                    strata_url: "none".to_owned(),
                    ..Settings::default()
                },
                state,
                false,
                false,
                cx,
            )
        });
        let view = cx.new(|cx| Workspace::new(hub, window, cx));
        workspace = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.simulate_resize(size(px(1_400.), px(900.)));
    cx.run_until_parked();
    (workspace.unwrap(), cx)
}

#[track_caller]
pub(super) fn until(cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) {
    let started = std::time::Instant::now();
    loop {
        cx.executor().advance_clock(Duration::from_millis(200));
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(started.elapsed() < Duration::from_secs(20), "timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub(super) fn close(folder: PathBuf, workspace: Entity<Workspace>, cx: &mut VisualTestContext) {
    drop(workspace);
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    let started = std::time::Instant::now();
    while fs::remove_dir_all(&folder).is_err() {
        assert!(started.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub(super) fn shown(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<PathBuf> {
    workspace.read_with(cx, |this, cx| {
        match this.active().and_then(|id| this.view(id)) {
            Some(View::File(view)) => Some(view.read(cx).path.clone()),
            _ => None,
        }
    })
}

#[gpui_kit::test]
fn files_are_made_renamed_copied_deleted_and_brought_back_from_the_keyboard(
    cx: &mut TestAppContext,
) {
    let root = project("explorer");
    let (workspace, cx) = open(&root, cx);
    cx.simulate_keystrokes("ctrl-shift-e");
    cx.run_until_parked();
    workspace.update_in(cx, |this, window, cx| {
        assert!(this.explorer.focus_handle(cx).contains_focused(window, cx));
        this.explorer
            .update(cx, |explorer, cx| explorer.show(&root.join("beta.txt"), cx));
    });
    cx.run_until_parked();

    workspace.update_in(cx, |this, window, cx| {
        this.explorer
            .update(cx, |explorer, cx| explorer.name(None, false, window, cx));
        assert_eq!(this.explorer.read(cx).here(), Some(root.clone()));
    });
    cx.run_until_parked();
    cx.simulate_input("deep/er/new.rs");
    cx.simulate_keystrokes("enter");
    let made = root.join("deep").join("er").join("new.rs");
    until(cx, |cx| shown(&workspace, cx) == Some(made.clone()));

    cx.simulate_keystrokes("ctrl-shift-e");
    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    cx.simulate_input("renamed");
    cx.simulate_keystrokes("enter");
    let renamed = root.join("deep").join("er").join("renamed.rs");
    until(cx, |cx| shown(&workspace, cx) == Some(renamed.clone()));
    assert!(renamed.is_file() && !made.exists());

    cx.simulate_keystrokes("ctrl-shift-e ctrl-c ctrl-v");
    let copy = root.join("deep").join("er").join("renamed copy.rs");
    until(cx, |_| copy.is_file());
    cx.simulate_keystrokes("ctrl-z");
    until(cx, |_| !copy.exists());

    fs::write(&renamed, "kept").unwrap();
    cx.run_until_parked();
    workspace.update_in(cx, |this, window, cx| {
        this.explorer.update(cx, |explorer, cx| {
            explorer.show(&renamed, cx);
            window.focus(&explorer.focus_handle(cx), cx);
        });
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("delete");
    cx.run_until_parked();
    assert!(renamed.is_file());
    cx.update(|window, cx| assert!(window.has_active_dialog(cx)));
    cx.dispatch_action(Confirm { secondary: false });
    until(cx, |_| !renamed.exists());
    workspace.read_with(cx, |this, _| assert!(this.tabs.is_empty()));
    cx.simulate_keystrokes("ctrl-z");
    until(cx, |_| renamed.is_file());
    assert_eq!(fs::read_to_string(&renamed).unwrap(), "kept");
    close(root, workspace, cx);
}

#[gpui_kit::test]
fn every_kind_of_closed_tab_comes_back_and_several_close_at_once(cx: &mut TestAppContext) {
    let root = project("reopened");
    let (workspace, cx) = open(&root, cx);
    let beta = root.join("beta.txt");
    let titles = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |this, cx| {
            let pane = this.pane(this.focused);
            pane.tabs
                .iter()
                .map(|&id| this.entry(id).view.title(cx))
                .collect::<Vec<_>>()
        })
    };
    workspace.update_in(cx, |this, window, cx| {
        for open in [
            Open::File(beta.clone()),
            Open::History {
                path: beta.clone(),
                lines: None,
            },
            Open::Compare {
                left: Some(beta.clone()),
                right: root.join("src").join("alpha.rs"),
            },
            Open::Customise,
        ] {
            this.open(Open::Kept(Box::new(open)), window, cx);
        }
    });
    cx.run_until_parked();
    let all = titles(cx);
    assert_eq!(all.len(), 4);
    let saved = workspace.update(cx, |this, cx| {
        this.remember(cx);
        this.hub.read(cx).state.panes.clone().unwrap()
    });
    assert_eq!(saved.leaves()[0].tabs.len(), 4);
    for _ in 0..3 {
        cx.simulate_keystrokes("ctrl-shift-w");
    }
    assert_eq!(titles(cx), all[..1]);
    for _ in 0..3 {
        cx.simulate_keystrokes("ctrl-shift-t");
    }
    cx.run_until_parked();
    assert_eq!(titles(cx), all);
    cx.simulate_keystrokes("ctrl-2");
    cx.dispatch_action(CloseRight);
    assert_eq!(titles(cx), all[..2]);
    cx.dispatch_action(CloseAll);
    assert!(titles(cx).is_empty());
    cx.executor().advance_clock(Duration::from_secs(2));
    close(root, workspace, cx);
}

#[gpui_kit::test]
fn the_tree_stays_open_and_undoing_an_edited_file_asks_first(cx: &mut TestAppContext) {
    let root = project("explorer-kept");
    let other = root.join("other");
    fs::create_dir(&other).unwrap();
    let (workspace, cx) = open(&root, cx);
    let select = |path: PathBuf, cx: &mut VisualTestContext| {
        workspace.update_in(cx, |this, window, cx| {
            this.explorer.update(cx, |explorer, cx| {
                explorer.show(&path, cx);
                window.focus(&explorer.focus_handle(cx), cx);
            });
        });
        cx.run_until_parked();
    };
    let go = |folder: &Path, cx: &mut VisualTestContext| {
        workspace.update(cx, |this, cx| {
            this.desk
                .update(cx, |desk, cx| desk.set_folder(folder.to_owned(), cx));
        });
        cx.run_until_parked();
    };
    let asks = |cx: &mut VisualTestContext| cx.update(|window, cx| window.has_active_dialog(cx));
    let alpha = root.join("src").join("alpha.rs");
    cx.simulate_keystrokes("ctrl-shift-e");
    select(alpha.clone(), cx);
    select(root.join("beta.txt"), cx);
    cx.simulate_keystrokes("ctrl-c ctrl-v");
    let copy = root.join("beta copy.txt");
    until(cx, |_| copy.is_file());
    std::thread::sleep(Duration::from_millis(50));
    fs::write(&copy, "mine").unwrap();
    go(&other, cx);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    assert!(copy.is_file() && !asks(cx));
    go(&root, cx);
    cx.simulate_keystrokes("ctrl-z");
    until(cx, asks);
    assert!(copy.is_file());
    cx.dispatch_action(Confirm { secondary: false });
    until(cx, |_| !copy.exists());

    cx.simulate_keystrokes("end up enter");
    until(cx, |cx| shown(&workspace, cx) == Some(alpha.clone()));
    workspace.read_with(cx, |this, cx| {
        assert!(this.hub.read(cx).state.unfolded.contains(&root.join("src")));
    });

    select(alpha.clone(), cx);
    cx.simulate_keystrokes("ctrl-x");
    select(root.join("beta.txt"), cx);
    cx.simulate_keystrokes("ctrl-v");
    until(cx, |_| root.join("alpha.rs").is_file());
    assert_eq!(crate::files::clipboard::read(), None);
    cx.simulate_keystrokes("shift-f10");
    cx.run_until_parked();
    workspace.read_with(cx, |this, _| assert!(this.menu.is_some()));
    close(root, workspace, cx);
}

#[gpui_kit::test]
fn a_file_is_opened_by_name_at_a_line_and_column(cx: &mut TestAppContext) {
    let root = project("quick");
    let (workspace, cx) = open(&root, cx);
    cx.simulate_keystrokes("ctrl-p");
    cx.run_until_parked();
    cx.simulate_input("alp:2:3");
    cx.simulate_keystrokes("enter");
    let alpha = root.join("src").join("alpha.rs");
    until(cx, |cx| shown(&workspace, cx) == Some(alpha.clone()));
    until(cx, |cx| {
        workspace.read_with(cx, |this, cx| {
            let Some(View::File(view)) = this.active().and_then(|id| this.view(id)) else {
                return false;
            };
            view.read(cx).cursor(cx) == Some((2, 3))
        })
    });
    workspace.read_with(cx, |this, cx| {
        assert_eq!(
            this.hub.read(cx).state.recent_files,
            std::slice::from_ref(&alpha)
        );
        assert!(this.palette.is_none());
    });
    cx.simulate_keystrokes("ctrl-p");
    cx.run_until_parked();
    cx.simulate_input(">customise");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    workspace.read_with(cx, |this, _| {
        assert!(
            this.tabs
                .iter()
                .any(|tab| matches!(tab.view, View::Customise(_)))
        );
    });
    close(root, workspace, cx);
}

#[gpui_kit::test]
fn results_are_stepped_through_replaced_and_put_back(cx: &mut TestAppContext) {
    let root = project("results");
    let (workspace, cx) = open(&root, cx);
    cx.simulate_keystrokes("ctrl-shift-f");
    cx.run_until_parked();
    cx.simulate_input("needle");
    let count = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |this, cx| this.search.read(cx).count())
    };
    until(cx, |cx| count(cx) == Some(2));
    cx.simulate_keystrokes("f4");
    until(cx, |cx| {
        shown(&workspace, cx) == Some(root.join("beta.txt"))
    });
    cx.simulate_keystrokes("f4");
    let alpha = root.join(r"src/alpha.rs");
    until(cx, |cx| shown(&workspace, cx) == Some(alpha.clone()));
    cx.simulate_keystrokes("shift-f4");
    until(cx, |cx| {
        shown(&workspace, cx) == Some(root.join("beta.txt"))
    });

    let replace = |cx: &mut VisualTestContext| {
        workspace.update_in(cx, |this, window, cx| {
            this.search.update(cx, |search, cx| {
                search.replace_with("thread", window, cx);
                cx.emit(SearchEvent::Replace(crate::ui::search_panel::Target::All));
            });
        });
    };
    replace(cx);
    until(cx, |cx| count(cx) == Some(0));
    assert_eq!(
        fs::read_to_string(root.join("beta.txt")).unwrap(),
        "thread\r\nother\r\n"
    );
    workspace.update_in(cx, |this, _, cx| {
        this.search.update(cx, |search, cx| search.undo(cx));
    });
    until(cx, |cx| count(cx) == Some(2));
    assert_eq!(
        fs::read_to_string(root.join("beta.txt")).unwrap(),
        "needle\r\nother\r\n"
    );

    workspace.update_in(cx, |this, _, cx| {
        let Some(View::File(view)) = this.active().and_then(|id| this.view(id)) else {
            panic!("a file is in front");
        };
        view.update(cx, |view, _| view.unsaved = true);
    });
    replace(cx);
    until(cx, |_| {
        fs::read_to_string(&alpha).unwrap() == "one\ntwo thread\n"
    });
    assert_eq!(
        fs::read_to_string(root.join("beta.txt")).unwrap(),
        "needle\r\nother\r\n"
    );
    close(root, workspace, cx);
}

#[gpui_kit::test]
fn only_the_results_that_were_asked_about_are_replaced(cx: &mut TestAppContext) {
    let root = project("asked-about");
    let (workspace, cx) = open(&root, cx);
    let count = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |this, cx| this.search.read(cx).count())
    };
    let beta = || fs::read_to_string(root.join("beta.txt")).unwrap();
    let ask = |cx: &mut VisualTestContext| {
        workspace.update_in(cx, |this, window, cx| {
            this.search.update(cx, |search, cx| {
                search.replace_with("thread", window, cx);
                search.replace_all(window, cx);
            });
        });
        cx.run_until_parked();
    };
    cx.simulate_keystrokes("ctrl-shift-f");
    cx.run_until_parked();
    cx.simulate_input("need");
    until(cx, |cx| count(cx) == Some(2));
    cx.simulate_input("le");
    assert_eq!(count(cx), None);
    ask(cx);
    until(cx, |cx| count(cx) == Some(2));
    cx.dispatch_action(Confirm { secondary: false });
    cx.run_until_parked();
    assert_eq!(beta(), "needle\r\nother\r\n");
    ask(cx);
    cx.dispatch_action(Confirm { secondary: false });
    until(cx, |cx| count(cx) == Some(0));
    assert_eq!(beta(), "thread\r\nother\r\n");
    close(root, workspace, cx);
}

#[gpui_kit::test]
fn back_and_forward_go_through_every_file_and_place(cx: &mut TestAppContext) {
    let root = project("trail");
    let (alpha, beta) = (root.join("src").join("alpha.rs"), root.join("beta.txt"));
    let long = root.join("long.txt");
    fs::write(&long, "line\n".repeat(100)).unwrap();
    let (workspace, cx) = open(&root, cx);
    let go = |open: Open, cx: &mut VisualTestContext| {
        workspace.update_in(cx, |this, window, cx| this.open(open, window, cx));
    };
    let line = |line: u32| {
        let path = long.clone();
        Open::Kept(Box::new(Open::FileAt {
            path,
            line,
            column: 1,
        }))
    };
    let arrives = |path: &Path, line: u32, cx: &mut VisualTestContext| {
        until(cx, |cx| {
            workspace.read_with(cx, |this, cx| {
                match this.active().and_then(|id| this.view(id)) {
                    Some(View::File(view)) => {
                        let view = view.read(cx);
                        view.path == path && view.cursor(cx) == Some((line, 1))
                    }
                    _ => false,
                }
            })
        });
    };
    let on_overview =
        |cx: &mut VisualTestContext| workspace.read_with(cx, |this, _| this.active().is_none());
    go(Open::File(beta.clone()), cx);
    arrives(&beta, 1, cx);
    go(Open::File(alpha.clone()), cx);
    arrives(&alpha, 1, cx);
    workspace.read_with(cx, |this, _| assert_eq!(this.tabs.len(), 1));
    go(line(60), cx);
    arrives(&long, 60, cx);
    go(line(63), cx);
    arrives(&long, 63, cx);

    cx.simulate_keystrokes("alt-left");
    arrives(&long, 60, cx);
    cx.simulate_keystrokes("alt-left");
    arrives(&alpha, 1, cx);
    cx.simulate_keystrokes("alt-left");
    arrives(&beta, 1, cx);
    cx.simulate_keystrokes("alt-left");
    assert!(on_overview(cx));
    cx.simulate_keystrokes("alt-left");
    assert!(on_overview(cx));
    for (path, line) in [(&beta, 1), (&alpha, 1), (&long, 60), (&long, 63)] {
        cx.simulate_keystrokes("alt-right");
        arrives(path, line, cx);
    }
    cx.simulate_keystrokes("ctrl-home");
    arrives(&long, 1, cx);
    let press = |direction: NavigationDirection, cx: &mut VisualTestContext| {
        cx.simulate_mouse_down(
            point(px(900.), px(400.)),
            MouseButton::Navigate(direction),
            Modifiers::none(),
        );
    };
    press(NavigationDirection::Back, cx);
    arrives(&long, 63, cx);
    press(NavigationDirection::Forward, cx);
    arrives(&long, 1, cx);

    let launch = crate::terminal::tests::waiting(&root);
    let title = "Program".to_owned();
    go(Open::Run { title, launch }, cx);
    until(cx, |_| root.join("started").is_file());
    cx.simulate_keystrokes("alt-left");
    let program = workspace.read_with(cx, |this, _| {
        assert!(matches!(
            this.active().and_then(|id| this.view(id)),
            Some(View::Session(_))
        ));
        this.active().unwrap()
    });
    press(NavigationDirection::Back, cx);
    arrives(&long, 1, cx);
    workspace.update_in(cx, |this, window, cx| this.drop_tab(program, window, cx));
    cx.simulate_keystrokes("alt-right");
    arrives(&long, 1, cx);
    fs::remove_file(&beta).unwrap();
    cx.simulate_keystrokes("alt-left alt-left alt-left alt-left");
    until(cx, |cx| on_overview(cx));
    close(root, workspace, cx);
}
