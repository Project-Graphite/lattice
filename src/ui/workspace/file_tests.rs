use super::*;
use crate::lsp::text::uri as text_uri;
use crate::settings::{Autosave, Settings, State};
use crate::ui::Paths;
use gpui_kit::component::Root;
use gpui_kit::component::dialog::Confirm;
use gpui_kit::{TestAppContext, VisualTestContext};
use std::fs;
use std::prelude::v1::test;
use std::rc::Rc;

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
                    ..Settings::saved_by_hand()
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

fn listed(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |this, cx| this.explorer.read(cx).listing())
}

fn visits(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    listed(workspace, cx)[0].starts_with('*')
}

fn follow(workspace: &Entity<Workspace>, link: &str, cx: &mut VisualTestContext) {
    workspace.update(cx, |this, cx| {
        let folder = this.desk.read(cx).folder.clone();
        this.hub
            .update(cx, |hub, cx| hub.follow_link(link, folder.as_deref(), cx));
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_folder_outside_the_workspace_is_visited_in_the_files_panel(cx: &mut TestAppContext) {
    let root = project("visits");
    let far = project("visited");
    let other = project("visited-next");
    let (workspace, cx) = open(&root, cx);
    let [root_name, far_name, other_name] = [&root, &far, &other].map(|path| files::name(path));
    let before = workspace.read_with(cx, |this, cx| {
        let desk = this.desk.read(cx);
        (desk.folder.clone(), desk.folders.clone(), desk.here())
    });

    follow(&workspace, &far.display().to_string(), cx);
    let shown = [&format!("*{far_name}"), " src", " beta.txt"].join("\n");
    until(cx, |cx| {
        listed(&workspace, cx).join("\n").starts_with(&shown)
    });
    let selected = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |this, cx| this.explorer.read(cx).here())
    };
    assert_eq!(selected(cx), Some(far.clone()));
    assert!(listed(&workspace, cx).contains(&root_name));

    follow(&workspace, &text_uri(&far.join("src")), cx);
    until(cx, |cx| selected(cx) == Some(far.join("src")));
    assert_eq!(listed(&workspace, cx)[0], format!("*{far_name}"));

    follow(&workspace, "src", cx);
    until(cx, |cx| selected(cx) == Some(root.join("src")));
    assert_eq!(listed(&workspace, cx)[0], format!("*{far_name}"));

    follow(&workspace, &other.display().to_string(), cx);
    until(cx, |cx| {
        listed(&workspace, cx)[0] == format!("*{other_name}")
    });
    assert!(!listed(&workspace, cx).contains(&format!("*{far_name}")));

    fs::write(other.join("late.txt"), "").unwrap();
    until(cx, |cx| {
        listed(&workspace, cx).contains(&" late.txt".to_owned())
    });

    workspace.read_with(cx, |this, cx| {
        let desk = this.desk.read(cx);
        let now = (desk.folder.clone(), desk.folders.clone(), desk.here());
        assert_eq!(now, before);
        let kept = &this.hub.read(cx).state.unfolded;
        assert!(kept.iter().all(|folder| folder.starts_with(&root)));
    });

    let explorer = workspace.read_with(cx, |this, _| this.explorer.clone());
    explorer.update(cx, |explorer, cx| explorer.go_up(cx));
    let above = files::name(other.parent().unwrap());
    until(cx, |cx| {
        let lines = listed(&workspace, cx);
        lines[0] == format!("*{above}") && lines.contains(&format!(" {far_name}"))
    });
    assert!(!listed(&workspace, cx).contains(&format!(" {root_name}")));

    explorer.update(cx, |explorer, cx| explorer.leave(cx));
    assert!(!visits(&workspace, cx));
    assert_eq!(selected(cx), Some(root.clone()));

    follow(&workspace, &far.display().to_string(), cx);
    until(cx, |cx| listed(&workspace, cx)[0] == format!("*{far_name}"));
    explorer.update(cx, |_, cx| cx.emit(ExplorerEvent::Keep(far.clone())));
    cx.run_until_parked();
    workspace.read_with(cx, |this, cx| {
        assert_eq!(this.desk.read(cx).here(), [root.clone(), far.clone()]);
        assert_eq!(this.desk.read(cx).folder, Some(root.clone()));
    });
    let lines = listed(&workspace, cx);
    assert!(lines.contains(&far_name) && lines.contains(&root_name));
    drop(explorer);
    fs::remove_dir_all(&other).unwrap();
    close(root, workspace, cx);
    fs::remove_dir_all(far).unwrap();
}

#[gpui_kit::test]
fn a_link_to_a_folder_that_is_gone_says_so_and_a_file_shows_beside_its_neighbours(
    cx: &mut TestAppContext,
) {
    let root = project("gone-link");
    let far = project("gone-far");
    let (workspace, cx) = open(&root, cx);
    let said = Rc::new(std::cell::RefCell::new(Vec::new()));
    let hears = said.clone();
    let hub = workspace.read_with(cx, |this, _| this.hub.clone());
    let hearing = cx.update(|_, cx| {
        cx.subscribe(&hub, move |_, event: &HubEvent, _| {
            if let HubEvent::Said(words, true) = event {
                hears.borrow_mut().push(words.to_string());
            }
        })
    });
    let gone = far.join("My folder");
    follow(&workspace, &text_uri(&gone), cx);
    until(cx, |_| !said.borrow().is_empty());
    assert_eq!(said.take(), [format!("{} does not exist", gone.display())]);
    assert!(!visits(&workspace, cx));

    follow(&workspace, &far.join("beta.txt").display().to_string(), cx);
    until(cx, |cx| shown(&workspace, cx) == Some(far.join("beta.txt")));
    assert!(!visits(&workspace, cx));
    workspace.update_in(cx, |this, window, cx| {
        this.open(Open::Place(far.join("beta.txt")), window, cx);
    });
    let visit = format!("*{}", files::name(&far));
    until(cx, |cx| listed(&workspace, cx)[0] == visit);
    let selected = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |this, cx| this.explorer.read(cx).here())
    };
    assert_eq!(selected(cx), Some(far.clone()));

    fs::remove_dir_all(&far).unwrap();
    until(cx, |cx| !visits(&workspace, cx));
    assert_eq!(said.take().len(), 1);
    drop((hearing, hub));
    close(root, workspace, cx);
}

#[gpui_kit::test]
fn without_the_files_panel_a_folder_opens_in_the_system(cx: &mut TestAppContext) {
    let root = project("no-panel");
    let far = project("no-panel-far");
    let (workspace, cx) = open(&root, cx);
    let hub = workspace.read_with(cx, |this, _| this.hub.clone());
    hub.update(cx, |hub, cx| {
        hub.change_settings(
            |settings| {
                settings.custom.off.insert("files".to_owned());
            },
            cx,
        );
    });
    cx.run_until_parked();
    follow(&workspace, &far.display().to_string(), cx);
    until(cx, |cx| cx.opened_path().is_some());
    let opened = cx.opened_path().unwrap();
    assert_eq!(opened, far);
    assert!(
        opened
            .display()
            .to_string()
            .ends_with(std::path::MAIN_SEPARATOR)
    );
    drop(hub);
    close(root, workspace, cx);
    fs::remove_dir_all(far).unwrap();
}

#[gpui_kit::test]
fn the_session_list_keeps_the_keyboard_as_you_look_into_sessions(cx: &mut TestAppContext) {
    let root = project("session-keys");
    let saved = root.join(".claude").join("projects").join("orchard");
    let bin = root.join(".local").join("bin");
    fs::create_dir_all(&saved).unwrap();
    fs::create_dir_all(&bin).unwrap();
    #[cfg(windows)]
    fs::copy(std::env::var_os("ComSpec").unwrap(), bin.join("claude.exe")).unwrap();
    #[cfg(unix)]
    crate::files::install_program(&bin.join("claude"), "#!/bin/sh\n");
    for id in ["gate", "hinge"] {
        let said = serde_json::json!({
            "type": "user",
            "cwd": root,
            "message": { "content": format!("Mend the {id}") },
        });
        fs::write(saved.join(format!("{id}.jsonl")), format!("{said}\n")).unwrap();
    }
    let (workspace, cx) = open(&root, cx);
    let hub = workspace.read_with(cx, |this, _| this.hub.clone());
    until(cx, |cx| {
        hub.read_with(cx, |hub, _| hub.index.sessions.len() == 2)
    });
    workspace.update_in(cx, |this, window, cx| {
        this.show_panel(Panel::Sessions, window, cx);
        window.focus(&this.sessions.focus_handle(cx), cx);
    });
    cx.run_until_parked();
    let mut seen = Vec::new();
    cx.simulate_keystrokes("home");
    for keys in ["space", "down", "space", "up"] {
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        workspace.update_in(cx, |this, window, cx| {
            assert!(this.sessions.focus_handle(cx).is_focused(window), "{keys}");
            let Some(View::Session(view)) = this.active().and_then(|id| this.view(id)) else {
                panic!("a session is shown");
            };
            let view = view.read(cx);
            assert!(view.is_read() && !view.is_running(cx) && view.message(cx).is_empty());
            seen.extend(view.id.clone());
        });
    }
    assert_eq!((&seen[0], &seen[2]), (&seen[1], &seen[3]));
    assert_ne!(seen[0], seen[2]);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("Oil");
    workspace.read_with(cx, |this, cx| {
        let Some(View::Session(view)) = this.active().and_then(|id| this.view(id)) else {
            panic!("a session is shown");
        };
        assert_eq!(view.read(cx).message(cx).text, "Oil");
        assert!(!view.read(cx).is_running(cx));
    });
    drop(hub);
    close(root, workspace, cx);
}

#[gpui_kit::test]
fn closing_a_tab_in_the_background_leaves_the_keyboard_where_it_is(cx: &mut TestAppContext) {
    let root = project("background");
    let (workspace, cx) = open(&root, cx);
    let focus_files = |cx: &mut VisualTestContext| {
        workspace.update_in(cx, |this, window, cx| {
            this.show_panel(Panel::Files, window, cx);
            window.focus(&this.explorer.focus_handle(cx), cx);
        });
        cx.run_until_parked();
    };
    let is_there = |cx: &mut VisualTestContext| {
        workspace.update_in(cx, |this, window, cx| {
            this.explorer.focus_handle(cx).is_focused(window)
        })
    };
    let ids = ["src/alpha.rs", "beta.txt"].map(|name| {
        workspace.update_in(cx, |this, window, cx| {
            let file = Open::File(root.join(name));
            this.open(Open::Kept(Box::new(file)), window, cx);
            this.active().unwrap()
        })
    });
    let launch = crate::terminal::tests::waiting(&root);
    let title = "Program".to_owned();
    let program = workspace.update_in(cx, |this, window, cx| {
        this.open(Open::Run { title, launch }, window, cx);
        let program = this.active().unwrap();
        this.activate(Some(ids[1]), window, cx);
        program
    });
    until(cx, |_| root.join("started").is_file());
    for closed in [ids[0], program] {
        focus_files(cx);
        assert!(is_there(cx));
        workspace.update_in(cx, |this, window, cx| this.drop_tab(closed, window, cx));
        cx.run_until_parked();
        assert!(is_there(cx));
        assert_eq!(shown(&workspace, cx), Some(root.join("beta.txt")));
    }
    workspace.update_in(cx, |this, window, cx| this.drop_tab(ids[1], window, cx));
    cx.run_until_parked();
    assert!(!is_there(cx));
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
fn a_file_that_can_be_kept_nowhere_keeps_its_tab_and_its_workspace(cx: &mut TestAppContext) {
    let root = project("kept-nowhere");
    let beta = root.join("beta.txt");
    let (workspace, cx) = open(&root, cx);
    workspace.update_in(cx, |this, window, cx| {
        this.open(Open::Workspace(root.join("src")), window, cx);
        this.open(Open::File(root.join("src").join("alpha.rs")), window, cx);
        this.open(Open::Kept(Box::new(Open::File(beta.clone()))), window, cx);
        this.hub.update(cx, |hub, cx| {
            hub.change_settings(
                |settings| settings.editor.autosave = Autosave::AfterPause,
                cx,
            );
        });
    });
    until(cx, |cx| shown(&workspace, cx) == Some(beta.clone()));
    let drafts = root.join(".data").join("drafts");
    fs::write(&drafts, "in the way").unwrap();
    cx.simulate_input("mine ");
    fs::write(&beta, "someone else").unwrap();
    workspace.update_in(cx, |this, window, cx| {
        let id = this.active().unwrap();
        this.drop_tab(id, window, cx);
        assert_eq!(this.active(), Some(id));
        let (tabs, space) = (this.tabs.len(), this.spaces[this.shown].id);
        this.drop_space(space, window, cx);
        assert_eq!((this.tabs.len(), this.spaces.len()), (tabs, 2));
        assert_eq!(this.spaces[this.shown].id, space);
        fs::remove_file(&drafts).unwrap();
        this.drop_space(space, window, cx);
        assert_eq!(this.spaces.len(), 1);
    });
    assert_eq!(fs::read_dir(&drafts).unwrap().count(), 1);
    assert_eq!(fs::read_to_string(&beta).unwrap(), "someone else");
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

#[gpui_kit::test]
fn closing_an_unsaved_file_saves_it_or_leaves_it_open(cx: &mut TestAppContext) {
    let root = project("save-to-close");
    let (workspace, cx) = open(&root, cx);
    let alpha = root.join("src").join("alpha.rs");
    let begin = |text: &str, cx: &mut VisualTestContext| {
        workspace.update_in(cx, |this, window, cx| {
            this.open(Open::File(alpha.clone()), window, cx);
        });
        until(cx, |cx| {
            shown(&workspace, cx) == Some(alpha.clone())
                && cx.update(|window, cx| window.focused_input(cx).is_some())
        });
        cx.simulate_input(text);
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-w");
        cx.run_until_parked();
        cx.update(|window, cx| assert!(window.has_active_dialog(cx)));
    };
    let enter = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("enter");
        let keystroke = Keystroke::parse("enter").unwrap();
        cx.simulate_event(KeyUpEvent { keystroke });
    };
    begin("new ", cx);
    enter(cx);
    cx.run_until_parked();
    assert_eq!(shown(&workspace, cx), None);
    assert_eq!(fs::read_to_string(&alpha).unwrap(), "new one\ntwo needle\n");

    begin("mine ", cx);
    fs::write(&alpha, "someone else\n").unwrap();
    enter(cx);
    cx.run_until_parked();
    assert_eq!(shown(&workspace, cx), Some(alpha.clone()));
    assert_eq!(fs::read_to_string(&alpha).unwrap(), "someone else\n");
    workspace.read_with(cx, |this, cx| {
        let Some(View::File(file)) = this.active().and_then(|id| this.view(id)) else {
            panic!("the file stays open");
        };
        assert!(file.read(cx).loses_text(cx));
    });
    cx.executor().advance_clock(Duration::from_secs(10));
    cx.run_until_parked();
    close(root, workspace, cx);
}
