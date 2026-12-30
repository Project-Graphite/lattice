use super::format::Encoding;
use super::saving::Saving;
use super::{By, Drafts, FileEvent, FileTab, HtmlEvent, Shown, commands, text};
use crate::direct::Until;
use crate::features::FEATURES;
use crate::git::{self, tests::repository_with};
use crate::live::Activity;
use crate::mailbox::locked;
use crate::settings::{self, Autosave, Settings};
use crate::ui::desk::Desk;
use crate::ui::remarks::{Remark, write};
use crate::ui::saying::tests::live;
use crate::ui::web_state::Shared;
use crate::ui::{Hub, HubEvent, Open, Paths};
use gpui_kit::component::WindowExt;
use gpui_kit::component::input::{Position, Undo};
use gpui_kit::{
    App, AppContext as _, Bounds, ClipboardItem, Context, Entity, Focusable as _, KeyBinding,
    Modifiers, MouseButton, Pixels, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext,
    WindowVisibility, point, px, size,
};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

struct Opened<'a> {
    folder: PathBuf,
    file: Entity<FileTab>,
    cx: &'a mut VisualTestContext,
}

fn open<'a>(cx: &'a mut TestAppContext, name: &str, text: &str) -> Opened<'a> {
    open_with(cx, name, text, Settings::saved_by_hand())
}

fn open_with<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
    text: &str,
    settings: Settings,
) -> Opened<'a> {
    let folder = std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
    open_in(cx, folder, name, text, settings)
}

fn open_in<'a>(
    cx: &'a mut TestAppContext,
    folder: PathBuf,
    name: &str,
    text: &str,
    settings: Settings,
) -> Opened<'a> {
    cx.executor().allow_parking();
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    fs::write(&path, text).unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(Default::default(), cx);
        cx.bind_keys([KeyBinding::new(
            "ctrl-d",
            commands::SelectNextMatch,
            Some("FileTab"),
        )]);
    });
    let paths = Paths {
        home: folder.clone(),
        beacon: folder.join("beacon"),
        data: folder.clone(),
        settings: folder.join("settings.json"),
        state: folder.join("state.json"),
    };
    let mut file = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let hub = cx.new(|cx| Hub::new(paths, settings, Default::default(), false, false, cx));
        let desk = cx.new(|_| Desk::new(hub));
        let view = cx.new(|cx| FileTab::new(desk, path, true, window, cx));
        file = Some(view.clone());
        gpui_kit::component::Root::new(view, window, cx)
    });
    let file = file.unwrap();
    cx.run_until_parked();
    cx.update(|window, cx| file.update(cx, |file, cx| file.focus(window, cx)));
    cx.run_until_parked();
    Opened { folder, file, cx }
}

impl Opened<'_> {
    fn text(&mut self) -> String {
        self.file.read_with(self.cx, |file, cx| {
            file.code().unwrap().editor.read(cx).value().to_string()
        })
    }

    fn again(&mut self, drafted: bool) -> Entity<FileTab> {
        let (desk, path) = self
            .file
            .read_with(self.cx, |file, _| (file.desk.clone(), file.path.clone()));
        let again = self
            .cx
            .update(|window, cx| cx.new(|cx| FileTab::new(desk, path, drafted, window, cx)));
        self.cx.run_until_parked();
        again
    }

    fn done(self) {
        self.cx.update(|window, _| window.remove_window());
        self.cx.run_until_parked();
        fs::remove_dir_all(self.folder).ok();
    }
}

#[gpui_kit::test]
fn what_an_agent_changed_is_kept_and_undone_in_the_file(cx: &mut TestAppContext) {
    let folder = std::env::current_dir()
        .unwrap()
        .join("target")
        .join(format!("lattice-in-file-{}", std::process::id()));
    fs::remove_dir_all(&folder).ok();
    let talks = folder.join(".claude").join("projects").join("orchard");
    fs::create_dir_all(&talks).unwrap();
    let path = folder.join("gate.txt");
    let edit = json!({"type":"user","timestamp":"2026-12-22T10:00:01Z","cwd":folder,
        "message":{"content":[{"type":"tool_result","content":"ok"}]},
        "toolUseResult":{"filePath":path,"structuredPatch":[
            {"oldStart":2,"newStart":2,"lines":["-hinge","+oiled hinge","+and more oil"]},
            {"oldStart":5,"newStart":6,"lines":["-grey"," last"]}]}});
    let asks = json!({"type":"user","timestamp":"2026-12-22T10:00:00Z","cwd":folder,
        "message":{"content":"Oil the hinge"}});
    fs::write(talks.join("gate.jsonl"), format!("{asks}\n{edit}\n")).unwrap();
    let written = "gate\noiled hinge\nand more oil\npost\nmine\nlast\n";
    let mut opened = open_in(cx, folder, "gate.txt", written, Settings::saved_by_hand());
    let file = opened.file.clone();
    let hub = file.read_with(opened.cx, |file, _| file.hub.clone());
    let until = |opened: &mut Opened, done: &dyn Fn(&FileTab, &Hub) -> bool| {
        let started = Instant::now();
        while !opened.cx.read(|cx| done(file.read(cx), hub.read(cx))) {
            assert!(started.elapsed() < Duration::from_secs(20), "timed out");
            std::thread::sleep(Duration::from_millis(20));
            opened
                .cx
                .executor()
                .advance_clock(Duration::from_millis(200));
            opened.cx.run_until_parked();
        }
    };
    until(&mut opened, &|_, hub| hub.session("gate").is_some());
    hub.update(opened.cx, |hub, cx| {
        hub.live.sessions = vec![live("gate", Activity::Idle, 1)];
        cx.notify();
    });
    let parts = |file: &FileTab| file.code().unwrap().review.places();
    until(&mut opened, &|file, _| parts(file) == [(1, 3), (5, 5)]);
    let changed_by = |lines| opened.cx.read(|cx| file.read(cx).changed_by(lines));
    assert_eq!(changed_by((3, 5)).as_deref(), Some("gate"));
    assert_eq!(changed_by((4, 4)), None);

    let press = |opened: &mut Opened, keeps: bool| {
        opened.cx.update(|window, cx| {
            file.update(cx, |file, cx| file.decide_here(keeps, window, cx));
        });
        opened.cx.run_until_parked();
    };
    let go = |opened: &mut Opened, line| {
        opened.cx.update(|window, cx| {
            file.update(cx, |file, cx| file.go_to(line, 1, window, cx));
        });
        opened.cx.run_until_parked();
    };
    let sent = Rc::<RefCell<Option<Entity<Remark>>>>::default();
    let heard = sent.clone();
    let _hearing = opened.cx.update(|_, cx| {
        cx.subscribe(&hub, move |_, event, _| {
            if let HubEvent::Open(Open::Remark { remark, .. }) = event {
                *heard.borrow_mut() = Some(remark.clone());
            }
        })
    });
    opened.cx.update(|window, cx| {
        file.update(cx, |file, cx| file.go_to(5, 1, window, cx));
    });
    opened.cx.run_until_parked();
    opened.cx.update(|window, cx| {
        file.update(cx, |file, cx| file.remark_here(window, cx));
    });
    opened.cx.run_until_parked();
    opened.cx.simulate_input("This is mine");
    opened.cx.simulate_keystrokes("enter");
    let noted = |opened: &Opened| {
        let sent = sent.borrow();
        sent.as_ref()
            .unwrap()
            .read_with(opened.cx, |it, _| it.label())
    };
    assert_eq!(noted(&opened), "gate.txt:5");
    opened.cx.update(|window, cx| {
        file.update(cx, |file, cx| file.go_to(1, 1, window, cx));
    });
    opened.cx.run_until_parked();

    press(&mut opened, false);
    assert_eq!(opened.text(), written);
    press(&mut opened, false);
    assert_eq!(noted(&opened), "gate.txt:4");
    let undone = "gate\nhinge\npost\nmine\nlast\n";
    assert_eq!(opened.text(), undone);
    assert_eq!(opened.cx.read(|cx| parts(file.read(cx))), [(4, 4)]);
    until(&mut opened, &|file, _| {
        !file.unsaved && fs::read_to_string(&path).unwrap() == undone
    });
    opened.cx.dispatch_action(Undo);
    assert_eq!(opened.text(), written);
    until(&mut opened, &|file, _| {
        parts(file).len() == 2 && fs::read_to_string(&path).unwrap() == written
    });

    opened.cx.update(|_, cx| {
        file.update(cx, |file, cx| {
            let editor = &file.code().unwrap().editor;
            editor.update(cx, |editor, cx| editor.set_selected_range(5..17, cx));
        });
    });
    opened.cx.simulate_keystrokes("backspace");
    assert_eq!(opened.text(), "gate\nand more oil\npost\nmine\nlast\n");
    opened.cx.dispatch_action(Undo);
    assert_eq!(opened.cx.read(|cx| parts(file.read(cx))), [(1, 3), (5, 5)]);

    opened.cx.simulate_input("so ");
    let typed = opened.text();
    press(&mut opened, false);
    assert_eq!((opened.text(), typed.contains("so ")), (typed, true));
    while opened.text() != written {
        opened.cx.dispatch_action(Undo);
    }
    until(&mut opened, &|file, _| parts(file).len() == 2);
    go(&mut opened, 2);
    press(&mut opened, false);
    until(&mut opened, &|file, _| !file.unsaved);
    opened.cx.simulate_input("q");
    opened.cx.simulate_keystrokes("backspace");
    assert_eq!(opened.text(), undone);
    opened.cx.dispatch_action(Undo);
    opened.cx.executor().advance_clock(Duration::from_secs(1));
    opened.cx.run_until_parked();
    assert_eq!(fs::read_to_string(&path).unwrap(), undone);
    while opened.text() != written {
        opened.cx.dispatch_action(Undo);
    }
    until(&mut opened, &|file, _| {
        parts(file).len() == 2 && fs::read_to_string(&path).unwrap() == written
    });

    opened.cx.update(|window, cx| {
        file.update(cx, |file, cx| file.step_to_change(false, window, cx));
    });
    opened.cx.run_until_parked();
    let shown = |cx: &VisualTestContext| cx.read(|cx| file.read(cx).code().unwrap().review.shown());
    assert_eq!(shown(opened.cx), (Some(1), Some(1)));
    let row = |cx: &VisualTestContext, row| {
        cx.read(|cx| {
            let editor = file.read(cx).code().unwrap().editor.read(cx);
            editor.row_bounds(row).unwrap()
        })
    };
    opened.cx.update(|window, cx| {
        file.update(cx, |file, cx| file.go_to(1, 1, window, cx));
    });
    opened.cx.run_until_parked();
    assert_eq!(shown(opened.cx), (None, None));
    go(&mut opened, 4);
    opened.cx.update(|window, cx| {
        file.update(cx, |file, cx| file.step_to_change(false, window, cx));
    });
    opened.cx.run_until_parked();
    assert_eq!(shown(opened.cx), (Some(0), Some(0)));
    go(&mut opened, 1);
    let points = |opened: &mut Opened, at| {
        opened
            .cx
            .simulate_mouse_move(at, None, Modifiers::default());
        opened.cx.run_until_parked();
    };
    let changed = row(opened.cx, 1);
    points(&mut opened, changed.center());
    assert_eq!(shown(opened.cx), (Some(0), None));
    let last = row(opened.cx, 5);
    points(&mut opened, last.center());
    assert_eq!(shown(opened.cx), (Some(1), None));
    let keep = last.top_right() - point(px(34.), px(12.));
    points(&mut opened, keep);
    assert_eq!(shown(opened.cx), (Some(1), None));
    opened.cx.simulate_click(keep, Modifiers::default());
    until(&mut opened, &|file, hub| {
        parts(file) == [(1, 3)] && hub.state.kept.contains_key("gate")
    });
    assert_eq!(opened.text(), written);
    opened.cx.update(|window, cx| {
        file.update(cx, |file, cx| file.remark_here(window, cx));
    });
    opened.cx.run_until_parked();
    opened.cx.simulate_input("Oil");
    opened.cx.dispatch_action(Undo);
    assert_eq!(opened.cx.read(|cx| parts(file.read(cx))), [(1, 3)]);
    opened.cx.simulate_keystrokes("escape");
    opened.cx.run_until_parked();
    opened.cx.dispatch_action(Undo);
    until(&mut opened, &|file, _| parts(file).len() == 2);
    opened.done();
}

fn with_an_oiled_hinge<'a>(
    name: &str,
    rules: &str,
    written: &str,
    cx: &'a mut TestAppContext,
) -> Opened<'a> {
    let folder = std::env::current_dir()
        .unwrap()
        .join("target")
        .join(format!("lattice-{name}-{}", std::process::id()));
    let talks = folder.join(".claude").join("projects").join("orchard");
    fs::create_dir_all(&talks).unwrap();
    fs::write(folder.join(".editorconfig"), rules).unwrap();
    let edit = json!({"type":"user","timestamp":"2026-12-22T10:00:01Z","cwd":folder,
        "message":{"content":[{"type":"tool_result","content":"ok"}]},
        "toolUseResult":{"filePath":folder.join("gate.txt"),"structuredPatch":[
            {"oldStart":2,"newStart":2,"lines":["-hinge","+oiled hinge"]}]}});
    let asks = json!({"type":"user","timestamp":"2026-12-22T10:00:00Z","cwd":folder,
        "message":{"content":"Oil the hinge"}});
    fs::write(talks.join("gate.jsonl"), format!("{asks}\n{edit}\n")).unwrap();
    let opened = open_in(cx, folder, "gate.txt", written, Settings::saved_by_hand());
    let started = Instant::now();
    let mut is_live = false;
    while opened.file.read_with(opened.cx, |file, _| {
        file.code().unwrap().review.places().is_empty()
    }) {
        assert!(started.elapsed() < Duration::from_secs(20), "timed out");
        std::thread::sleep(Duration::from_millis(20));
        opened
            .cx
            .executor()
            .advance_clock(Duration::from_millis(200));
        opened.cx.run_until_parked();
        opened.file.update(opened.cx, |file, cx| {
            file.hub.update(cx, |hub, cx| {
                if !is_live && hub.session("gate").is_some() {
                    hub.live.sessions = vec![live("gate", Activity::Idle, 1)];
                    is_live = true;
                    cx.notify();
                }
            });
        });
    }
    opened.cx.update(|window, cx| {
        opened
            .file
            .update(cx, |file, cx| file.go_to(2, 1, window, cx));
    });
    opened.cx.run_until_parked();
    opened
}

#[gpui_kit::test]
fn undoing_a_change_leaves_the_rest_of_the_file_as_it_is(cx: &mut TestAppContext) {
    let rules = "root = true\n[*]\ntrim_trailing_whitespace = true\n\
                 insert_final_newline = true\nend_of_line = crlf\ncharset = utf-8-bom\n";
    let written = "gate  \noiled hinge\npost";
    let opened = with_an_oiled_hinge("undone-alone", rules, written, cx);
    let on_disk = || fs::read_to_string(opened.folder.join("gate.txt")).unwrap();
    opened.cx.update(|window, cx| {
        opened
            .file
            .update(cx, |file, cx| file.decide_here(false, window, cx));
    });
    opened.cx.run_until_parked();
    assert_eq!(on_disk(), "gate  \nhinge\npost");
    opened.cx.dispatch_action(Undo);
    opened.cx.run_until_parked();
    assert_eq!(on_disk(), written);
    opened.done();
}

#[gpui_kit::test]
fn an_undo_taken_back_while_it_is_saved_is_saved_too(cx: &mut TestAppContext) {
    let written = "gate\noiled hinge\npost\n";
    let mut opened = with_an_oiled_hinge("back-in-time", "", written, cx);
    let said = Rc::<Cell<usize>>::default();
    let heard = said.clone();
    let hub = opened.file.read_with(opened.cx, |file, _| file.hub.clone());
    let _hearing = opened.cx.update(|_, cx| {
        cx.subscribe(&hub, move |_, event, _| {
            if let HubEvent::Said(..) = event {
                heard.set(heard.get() + 1);
            }
        })
    });
    opened.cx.update(|window, cx| {
        opened
            .file
            .update(cx, |file, cx| file.decide_here(false, window, cx));
    });
    assert_eq!(opened.text(), "gate\nhinge\npost\n");
    opened
        .cx
        .update(|window, cx| window.dispatch_action(Box::new(Undo), cx));
    assert_eq!(opened.text(), written);
    let is_saving = opened
        .file
        .read_with(opened.cx, |file, _| file.code().unwrap().writing);
    assert!(is_saving);
    opened.cx.run_until_parked();
    let on_disk = fs::read_to_string(opened.folder.join("gate.txt")).unwrap();
    assert_eq!((on_disk.as_str(), said.get()), (written, 0));
    assert!(!opened.file.read_with(opened.cx, |file, _| file.unsaved));
    opened.done();
}

#[gpui_kit::test]
fn a_new_file_is_undone_only_as_it_was_seen(cx: &mut TestAppContext) {
    let folder = std::env::current_dir()
        .unwrap()
        .join("target")
        .join(format!("lattice-new-file-{}", std::process::id()));
    fs::remove_dir_all(&folder).ok();
    let talks = folder.join(".claude").join("projects").join("orchard");
    fs::create_dir_all(&talks).unwrap();
    let path = folder.join("gate.txt");
    let written = "gate\nhinge\n";
    let made = json!({"type":"user","timestamp":"2026-12-22T10:00:01Z","cwd":folder,
        "message":{"content":[{"type":"tool_result","content":"ok"}]},
        "toolUseResult":{"type":"create","filePath":path,"content":written,"structuredPatch":[]}});
    let asks = json!({"type":"user","timestamp":"2026-12-22T10:00:00Z","cwd":folder,
        "message":{"content":"Make the gate"}});
    fs::write(talks.join("gate.jsonl"), format!("{asks}\n{made}\n")).unwrap();
    let mut opened = open_in(cx, folder, "gate.txt", written, Settings::saved_by_hand());
    let file = opened.file.clone();
    let hub = file.read_with(opened.cx, |file, _| file.hub.clone());
    let told = Rc::<RefCell<Vec<String>>>::default();
    let heard = told.clone();
    let _hearing = opened.cx.update(|_, cx| {
        cx.subscribe(&hub, move |_, event, _| {
            if let HubEvent::Said(text, true) = event {
                heard.borrow_mut().push(text.to_string());
            }
        })
    });
    let until = |opened: &mut Opened, done: &dyn Fn(&FileTab, &App) -> bool| {
        let started = Instant::now();
        while !opened.cx.read(|cx| done(file.read(cx), cx)) {
            assert!(started.elapsed() < Duration::from_secs(20), "timed out");
            std::thread::sleep(Duration::from_millis(20));
            opened
                .cx
                .executor()
                .advance_clock(Duration::from_millis(200));
            opened.cx.run_until_parked();
        }
    };
    until(&mut opened, &|_, cx| hub.read(cx).session("gate").is_some());
    hub.update(opened.cx, |hub, cx| {
        hub.live.sessions = vec![live("gate", Activity::Idle, 1)];
        cx.notify();
    });
    let parts = |file: &FileTab| file.code().unwrap().review.places();
    until(&mut opened, &|file, _| parts(file) == [(0, 2)]);
    let undo = |opened: &mut Opened| {
        opened.cx.update(|window, cx| {
            file.update(cx, |file, cx| file.decide_here(false, window, cx));
        });
        opened.cx.run_until_parked();
        opened.cx.update(|window, cx| window.has_active_dialog(cx))
    };

    assert!(undo(&mut opened));
    opened.cx.update(|window, cx| {
        window.close_all_dialogs(cx);
        file.update(cx, |file, cx| file.focus(window, cx));
    });
    let refusals = || told.borrow().len();
    let theirs = "gate\nhinge\nmine\n";
    fs::write(&path, theirs).unwrap();
    file.update(opened.cx, |file, cx| {
        let seen = file.text_looked_at(cx).unwrap();
        file.remove_new_file(&seen, cx);
    });
    until(&mut opened, &|_, _| refusals() == 1);
    assert_eq!(fs::read_to_string(&path).unwrap(), theirs);

    fs::write(&path, written).unwrap();
    until(&mut opened, &|file, cx| {
        file.text_looked_at(cx).is_some() && parts(file) == [(0, 2)]
    });
    let seen = file.read_with(opened.cx, |file, cx| file.text_looked_at(cx));
    opened.cx.simulate_input("my ");
    file.update(opened.cx, |file, cx| {
        file.remove_new_file(&seen.unwrap(), cx);
    });
    assert_eq!(refusals(), 2);
    until(&mut opened, &|file, cx| {
        file.text_looked_at(cx).is_some() && parts(file) == [(0, 2)]
    });
    undo(&mut opened);
    assert_eq!(refusals(), 3);
    assert_eq!(opened.text(), "my gate\nhinge\n");
    assert!(path.is_file());
    opened.done();
}

#[gpui_kit::test]
fn a_note_stays_with_its_lines_until_it_is_dropped(cx: &mut TestAppContext) {
    let mut opened = open(cx, "noted.txt", "gate\nhinge\npost\n");
    let file = opened.file.clone();
    let sent = Rc::<RefCell<Vec<Entity<Remark>>>>::default();
    let heard = sent.clone();
    let hub = file.read_with(opened.cx, |file, _| file.hub.clone());
    let _hearing = opened.cx.update(|_, cx| {
        cx.subscribe(&hub, move |_, event, _| {
            if let HubEvent::Open(Open::Remark { remark, .. }) = event {
                heard.borrow_mut().push(remark.clone());
            }
        })
    });
    opened.cx.update(|window, cx| {
        file.update(cx, |file, cx| {
            file.go_to(2, 1, window, cx);
        });
    });
    opened.cx.run_until_parked();
    opened.cx.update(|window, cx| {
        file.update(cx, |file, cx| file.remark_here(window, cx));
    });
    opened.cx.run_until_parked();
    opened.cx.simulate_input("Oil it");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked();
    let remark = sent.borrow()[0].clone();
    let told = |cx: &mut VisualTestContext| remark.read_with(cx, |remark, _| remark.label());
    assert_eq!(told(opened.cx), "noted.txt:2");
    remark.read_with(opened.cx, |remark, _| {
        assert!(
            remark
                .told(None)
                .ends_with("noted.txt:2:\n> hinge\n\nOil it")
        );
    });
    opened.cx.update(|window, cx| {
        file.update(cx, |file, cx| file.go_to(1, 1, window, cx));
    });
    opened.cx.run_until_parked();
    opened.cx.simulate_input("fence\n");
    opened.cx.run_until_parked();
    assert_eq!(told(opened.cx), "noted.txt:3");
    let ends = |cx: &mut VisualTestContext| {
        file.update(cx, |file, cx| {
            let ends = file.remark_ends(cx).into_iter();
            ends.map(|(line, _)| line).collect::<Vec<_>>()
        })
    };
    assert_eq!(ends(opened.cx), [2]);
    let note = |opened: &mut Opened| {
        opened.cx.update(|window, cx| {
            file.update(cx, |file, cx| file.remark_here(window, cx));
        });
        opened.cx.run_until_parked();
    };
    note(&mut opened);
    opened.cx.simulate_input("Paint it");
    note(&mut opened);
    let words = |cx: &VisualTestContext, at: usize| {
        sent.borrow()[at].read_with(cx, |it, _| it.words.clone())
    };
    assert_eq!(words(opened.cx, 1), "Paint it");
    opened.cx.simulate_keystrokes("escape");
    opened.cx.run_until_parked();
    assert_eq!(sent.borrow().len(), 2);
    opened.cx.update(|window, cx| {
        file.update(cx, |file, cx| write(file, remark.clone(), window, cx));
    });
    opened.cx.run_until_parked();
    remark.update(opened.cx, Remark::drop_it);
    opened.cx.simulate_input("Oil it well");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked();
    assert_eq!(sent.borrow().len(), 3);
    assert!(words(opened.cx, 2).contains("Oil it well"));
    assert_eq!(ends(opened.cx).len(), 2);
    sent.borrow_mut().clear();
    drop(remark);
    opened.cx.run_until_parked();
    assert!(ends(opened.cx).is_empty());
    opened.done();
}

#[gpui_kit::test]
fn a_note_that_is_not_finished_waits_at_its_lines(cx: &mut TestAppContext) {
    let mut opened = open(cx, "unsaid.txt", "gate\nhinge\npost\n");
    let path = opened.folder.join("unsaid.txt");
    let file = opened.file.clone();
    let hub = file.read_with(opened.cx, |file, _| file.hub.clone());
    let sent = Rc::<RefCell<Vec<Entity<Remark>>>>::default();
    let heard = sent.clone();
    let _hearing = opened.cx.update(|_, cx| {
        cx.subscribe(&hub, move |_, event, _| {
            if let HubEvent::Open(Open::Remark { remark, .. }) = event {
                heard.borrow_mut().push(remark.clone());
            }
        })
    });
    let ends = |file: &Entity<FileTab>, cx: &mut VisualTestContext| {
        file.update(cx, |file, cx| {
            let ends = file.remark_ends(cx).into_iter();
            ends.map(|(line, _)| line).collect::<Vec<_>>()
        })
    };
    let kept = |cx: &mut VisualTestContext| {
        hub.read_with(cx, |hub, _| {
            let notes = hub.state.notes.iter();
            notes.map(|note| note.words.clone()).collect::<Vec<_>>()
        })
    };
    let note = |words: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| file.update(cx, |file, cx| file.go_to(2, 1, window, cx)));
        cx.run_until_parked();
        cx.update(|window, cx| file.update(cx, |file, cx| file.remark_here(window, cx)));
        cx.run_until_parked();
        cx.simulate_input(words);
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    };
    note("", opened.cx);
    assert!(kept(opened.cx).is_empty() && ends(&file, opened.cx).is_empty());
    note("Oil it", opened.cx);
    assert!(sent.borrow().is_empty());
    assert_eq!(
        (kept(opened.cx), ends(&file, opened.cx)),
        (vec!["Oil it".to_owned()], vec![1])
    );
    let again = opened.again(false);
    assert_eq!(ends(&again, opened.cx), [1]);

    let remark = hub.read_with(opened.cx, |hub, _| hub.notes().next().unwrap().clone());
    opened.cx.update(|window, cx| {
        file.update(cx, |file, cx| write(file, remark.clone(), window, cx));
    });
    opened.cx.run_until_parked();
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked();
    assert_eq!(*sent.borrow(), std::slice::from_ref(&remark));
    assert_eq!(ends(&file, opened.cx), [1]);
    hub.read_with(opened.cx, |hub, _| assert_eq!(hub.notes().count(), 0));
    remark.update(opened.cx, Remark::drop_it);
    opened.cx.run_until_parked();
    assert!(kept(opened.cx).is_empty());
    drop(remark);
    sent.borrow_mut().clear();

    note("Paint it", opened.cx);
    fs::write(&path, "fence\nwall\ngate\nhinge\npost\nhinge\n").unwrap();
    hub.update(opened.cx, |hub, cx| {
        hub.notes.clear();
        hub.bring_notes(cx);
    });
    let again = opened.again(false);
    assert_eq!(ends(&again, opened.cx), [3]);
    let moved = opened.folder.join("moved.txt");
    again.update_in(opened.cx, |file, window, cx| {
        file.moved_to(moved.clone(), window, cx);
        assert_eq!(file.unfinished_notes(cx), 1);
    });
    let remark = hub.read_with(opened.cx, |hub, _| hub.notes().next().unwrap().clone());
    remark.update(opened.cx, Remark::drop_it);
    opened.cx.run_until_parked();
    assert!(kept(opened.cx).is_empty() && ends(&again, opened.cx).is_empty());
    drop(remark);
    opened.done();
}

#[gpui_kit::test]
fn a_file_opens_at_a_line_and_column(cx: &mut TestAppContext) {
    let opened = open(cx, "position.txt", &"one\ntwo\nthree\n".repeat(200));
    let file = opened.file.clone();
    opened
        .cx
        .update(|window, cx| file.update(cx, |file, cx| file.go_to(302, 3, window, cx)));
    opened.cx.run_until_parked();
    opened.file.read_with(opened.cx, |file, cx| {
        let editor = file.code().unwrap().editor.read(cx);
        assert_eq!(editor.cursor_position(), Position::new(301, 2));
    });
    opened.done();
}

#[gpui_kit::test]
fn an_open_change_goes_away_when_a_commit_replaces_what_it_was(cx: &mut TestAppContext) {
    let long = "a line\n".repeat(40);
    let root = repository_with("committed.rs", &[("committed.rs", &long)]);
    let opened = open(cx, "committed.rs", "a line\n");
    let shown = |cx: &mut VisualTestContext| {
        cx.executor().advance_clock(Duration::from_millis(200));
        cx.run_until_parked();
        opened.file.read_with(cx, |file, _| {
            let code = file.code().unwrap();
            code.open_change("a line\n").is_some()
        })
    };
    assert!(!shown(opened.cx));
    opened
        .file
        .update(opened.cx, |file, cx| file.jump_to_change(true, cx));
    assert!(shown(opened.cx));
    git::stage_content(&root.join("committed.rs"), b"a line\n").unwrap();
    git::commit(&root, "second").unwrap();
    opened
        .file
        .update(opened.cx, |file, cx| file.load_history(cx));
    assert!(!shown(opened.cx));
    opened.done();
}

#[gpui_kit::test]
fn a_file_opens_with_every_feature_switched_off(cx: &mut TestAppContext) {
    let mut settings = Settings::default();
    for feature in FEATURES {
        settings.custom.switch(feature.id, false);
    }
    let mut opened = open_with(cx, "bare.rs", "fn main() {}\n", settings);
    assert_eq!(opened.text(), "fn main() {}\n");
    opened.done();
}

#[gpui_kit::test]
fn the_minimap_scrolls_the_text_once_it_is_turned_on(cx: &mut TestAppContext) {
    let opened = open(cx, "minimap.txt", &"one\ntwo\nthree\n".repeat(400));
    let (file, cx) = (opened.file.clone(), &mut *opened.cx);
    let scrolled = |cx: &mut VisualTestContext| {
        file.read_with(cx, |file, cx| {
            -file.code().unwrap().editor.read(cx).scroll_y_f64()
        })
    };
    let (left, none) = (MouseButton::Left, Modifiers::default());
    let view = cx.update(|window, _| window.viewport_size());
    let at = point(view.width - px(50.), view.height / 2.);
    cx.simulate_click(at, none);
    assert_eq!(scrolled(cx), 0.);
    file.update(cx, |file, cx| {
        file.hub.clone().update(cx, |hub, cx| {
            hub.change_settings(|settings| settings.editor.minimap = true, cx);
        });
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    cx.simulate_mouse_down(at, left, none);
    let pressed = scrolled(cx);
    assert!(pressed > 0.);
    let below = at + point(px(0.), px(60.));
    cx.simulate_mouse_move(below, left, none);
    let dragged = scrolled(cx);
    assert!(dragged > pressed);
    cx.simulate_mouse_up(below, left, none);
    cx.simulate_mouse_move(at, None, none);
    assert_eq!(scrolled(cx), dragged);
    opened.done();
}

#[gpui_kit::test]
fn a_dragged_selection_is_told_once_it_is_let_go(cx: &mut TestAppContext) {
    let opened = open(cx, "dragged.txt", &"one two three\n".repeat(40));
    let (file, cx) = (opened.file.clone(), &mut *opened.cx);
    let moves = Rc::new(Cell::new(0));
    let count = moves.clone();
    let hearing = cx.update(|window, cx| {
        window.activate_window();
        cx.subscribe(&file, move |_, event, _| {
            count.set(count.get() + i32::from(matches!(event, FileEvent::Moved)));
        })
    });
    let (left, none) = (MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let view = cx.update(|window, _| window.viewport_size());
    let at = |part: f32| point(view.width / 2., view.height * part);
    cx.simulate_mouse_down(at(0.3), left, none);
    for part in [0.4, 0.5, 0.6] {
        cx.simulate_mouse_move(at(part), left, none);
    }
    assert!(file.read_with(cx, |file, cx| file.lines(cx).is_some()));
    assert_eq!(moves.get(), 0);
    cx.simulate_mouse_up(at(0.6), left, none);
    assert_eq!(moves.get(), 1);
    cx.simulate_mouse_down(at(0.3), left, none);
    assert_eq!(moves.get(), 1);
    cx.update(|window, cx| window.blur(cx));
    cx.run_until_parked();
    assert_eq!(moves.get(), 2);
    drop(hearing);
    opened.done();
}

#[gpui_kit::test]
fn a_long_unsaved_selection_is_told_in_part(cx: &mut TestAppContext) {
    let opened = open(cx, "long-choice.txt", "");
    let told = |text: &str, cx: &mut VisualTestContext| {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
        cx.simulate_keystrokes("ctrl-a ctrl-v ctrl-a");
        cx.run_until_parked();
        opened.file.read_with(cx, |file, cx| {
            assert!(file.unsaved);
            file.beside(cx).about.text
        })
    };
    assert!(told("é", opened.cx).ends_with("The lines read:\n\né"));
    let long = told(&"é".repeat(9_000), opened.cx);
    assert!(long.contains(&"é".repeat(4_000)) && !long.contains(&"é".repeat(4_001)));
    assert!(long.ends_with("\n\n[The rest is left out]"));
    opened.done();
}

#[gpui_kit::test]
fn keys_edit_the_text_and_unsaved_text_is_kept(cx: &mut TestAppContext) {
    let mut opened = open(cx, "keys.rs", "let a = a;\n");
    let file = opened.file.clone();
    opened
        .cx
        .update(|window, cx| file.update(cx, |file, cx| file.go_to(1, 5, window, cx)));
    opened.cx.run_until_parked();
    opened.cx.simulate_keystrokes("ctrl-d ctrl-d");
    opened.cx.simulate_input("(");
    opened.cx.run_until_parked();
    assert_eq!(opened.text(), "let (a) = (a);\n");
    opened.cx.simulate_input("b");
    opened.cx.run_until_parked();
    assert_eq!(opened.text(), "let (b) = (b);\n");
    opened.cx.executor().advance_clock(Duration::from_secs(2));
    opened.cx.run_until_parked();
    assert!(opened.file.read_with(opened.cx, |file, _| file.unsaved));
    let drafts = opened.folder.join("drafts");
    assert_eq!(fs::read_dir(&drafts).unwrap().count(), 1);
    file.update(opened.cx, |file, cx| file.save(cx));
    opened.cx.run_until_parked();
    assert_eq!(
        fs::read_to_string(opened.folder.join("keys.rs")).unwrap(),
        "let (b) = (b);\n"
    );
    assert!(!opened.file.read_with(opened.cx, |file, _| file.unsaved));
    assert_eq!(fs::read_dir(&drafts).unwrap().count(), 0);
    opened.done();
}

#[gpui_kit::test]
fn a_change_on_disk_reloads_or_asks(cx: &mut TestAppContext) {
    let mut opened = open(cx, "agent.txt", "one\ntwo\n");
    let path = opened.folder.join("agent.txt");
    let file = opened.file.clone();
    fs::write(&path, "one\ntwo\nthree\n").unwrap();
    opened.cx.executor().advance_clock(Duration::from_secs(2));
    opened.cx.run_until_parked();
    assert_eq!(opened.text(), "one\ntwo\nthree\n");
    assert!(!file.read_with(opened.cx, |file, _| file.unsaved));
    opened.cx.simulate_input("mine ");
    opened.cx.run_until_parked();
    fs::write(&path, "theirs\n").unwrap();
    opened.cx.executor().advance_clock(Duration::from_secs(2));
    opened.cx.run_until_parked();
    assert!(file.read_with(opened.cx, |file, _| file.conflict.is_some()));
    assert_eq!(opened.text(), "mine one\ntwo\nthree\n");
    let about = file.read_with(opened.cx, |file, cx| file.about(cx));
    assert!(about.text.contains("-theirs\n+mine one\n+two\n+three\n"));
    opened
        .cx
        .update(|window, cx| file.update(cx, |file, cx| file.take_theirs(window, cx)));
    opened.cx.run_until_parked();
    assert_eq!(opened.text(), "theirs\n");
    opened.done();
}

#[gpui_kit::test]
fn typing_goes_on_when_the_disk_ends_up_as_it_was(cx: &mut TestAppContext) {
    let mut opened = open(cx, "touched.txt", "one\n");
    let path = opened.folder.join("touched.txt");
    let file = opened.file.clone();
    opened.cx.simulate_input("mine ");
    opened.cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&path, "one\n").unwrap();
    opened.cx.executor().advance_clock(Duration::from_secs(2));
    opened.cx.run_until_parked();
    assert!(file.read_with(opened.cx, |file, _| file.unsaved && file.conflict.is_none()));
    assert_eq!(opened.text(), "mine one\n");
    file.update(opened.cx, |file, cx| file.save(cx));
    opened.cx.run_until_parked();
    assert_eq!(fs::read_to_string(&path).unwrap(), "mine one\n");
    opened.done();
}

#[gpui_kit::test]
fn a_deleted_file_is_only_written_again_when_asked(cx: &mut TestAppContext) {
    let opened = open(cx, "deleted.txt", "one\n");
    let path = opened.folder.join("deleted.txt");
    let file = opened.file.clone();
    file.update(opened.cx, |file, cx| {
        file.hub.clone().update(cx, |hub, cx| {
            hub.change_settings(
                |settings| settings.editor.autosave = Autosave::AfterPause,
                cx,
            );
        });
    });
    fs::remove_file(&path).unwrap();
    for _ in 0..3 {
        opened.cx.executor().advance_clock(Duration::from_secs(2));
        opened.cx.run_until_parked();
    }
    assert!(file.read_with(opened.cx, |file, cx| file.gone && !file.loses_text(cx)));
    opened.cx.simulate_input("new ");
    opened.cx.run_until_parked();
    opened.cx.executor().advance_clock(Duration::from_secs(3));
    opened.cx.run_until_parked();
    assert!(!path.exists());
    assert!(file.read_with(opened.cx, |file, cx| file.loses_text(cx)));
    file.update(opened.cx, |file, cx| file.save(cx));
    opened.cx.run_until_parked();
    assert_eq!(fs::read_to_string(&path).unwrap(), "new one\n");
    assert!(!file.read_with(opened.cx, |file, _| file.gone || file.unsaved));
    opened.done();
}

#[gpui_kit::test]
fn autosave_does_not_bring_back_a_file_that_was_just_deleted(cx: &mut TestAppContext) {
    let opened = open(cx, "just-deleted.txt", "one\n");
    let path = opened.folder.join("just-deleted.txt");
    let file = opened.file.clone();
    opened.cx.simulate_input("new ");
    opened.cx.run_until_parked();
    fs::remove_file(&path).unwrap();
    for (by, written) in [
        (super::By::Pause, false),
        (super::By::Leaving, false),
        (super::By::Hand, true),
    ] {
        file.update(opened.cx, |file, cx| file.write(by, cx));
        opened.cx.run_until_parked();
        assert_eq!(path.exists(), written);
        assert!(file.read_with(opened.cx, |file, _| file.unsaved != written));
    }
    opened.done();
}

#[gpui_kit::test]
fn autosave_leaves_the_line_being_typed_alone(cx: &mut TestAppContext) {
    let mut opened = open(cx, "typing.txt", "one\ntwo  \n");
    let path = opened.folder.join("typing.txt");
    let file = opened.file.clone();
    fs::write(
        opened.folder.join(".editorconfig"),
        "root = true\n[*]\ntrim_trailing_whitespace = true\n",
    )
    .unwrap();
    file.update(opened.cx, |file, cx| {
        file.hub.clone().update(cx, |hub, cx| {
            hub.change_settings(
                |settings| settings.editor.autosave = Autosave::AfterPause,
                cx,
            );
        });
        file.code_mut().unwrap().rules = super::Rules::of(&path);
    });
    opened.cx.simulate_input("half a ");
    opened.cx.run_until_parked();
    opened
        .cx
        .update(|window, cx| file.update(cx, |file, cx| file.go_to(1, 8, window, cx)));
    opened.cx.run_until_parked();
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked();
    opened
        .cx
        .update(|window, cx| file.update(cx, |file, cx| file.go_to(1, 8, window, cx)));
    opened.cx.executor().advance_clock(Duration::from_secs(3));
    opened.cx.run_until_parked();
    assert_eq!(fs::read_to_string(&path).unwrap(), "half a \none\ntwo\n");
    file.update(opened.cx, |file, cx| {
        file.unsaved = true;
        file.save(cx);
    });
    opened.cx.run_until_parked();
    assert_eq!(fs::read_to_string(&path).unwrap(), "half a\none\ntwo\n");
    assert_eq!(opened.text(), "half a\none\ntwo\n");
    opened.done();
}

#[gpui_kit::test]
fn a_save_asked_for_during_a_save_is_not_lost(cx: &mut TestAppContext) {
    let opened = open(cx, "twice.txt", "one\n");
    let path = opened.folder.join("twice.txt");
    let file = opened.file.clone();
    opened.cx.simulate_input("a ");
    opened.cx.update(|window, cx| {
        file.update(cx, |file, cx| {
            file.save(cx);
            let editor = file.code().unwrap().editor.clone();
            editor.update(cx, |editor, cx| editor.replace("b ", window, cx));
            file.settle(cx);
            file.save(cx);
        });
    });
    opened.cx.run_until_parked();
    assert_eq!(fs::read_to_string(&path).unwrap(), "a b one\n");
    assert!(!file.read_with(opened.cx, |file, _| file.unsaved));
    opened.done();
}

#[gpui_kit::test]
fn what_changes_during_a_save_is_saved_on_a_pause_and_on_closing(cx: &mut TestAppContext) {
    let opened = open(cx, "meanwhile.txt", "one\n");
    let path = opened.folder.join("meanwhile.txt");
    let file = opened.file.clone();
    file.update(opened.cx, |file, cx| {
        file.hub.clone().update(cx, |hub, cx| {
            hub.change_settings(
                |settings| settings.editor.autosave = Autosave::AfterPause,
                cx,
            );
        });
    });
    let mut types = |typed: &str, closes: bool| {
        opened.cx.update(|window, cx| {
            file.update(cx, |file, cx| {
                let editor = file.code().unwrap().editor.clone();
                text::replace_text(&editor, "a one\n", window, cx);
                file.settle(cx);
                file.write(By::Pause, cx);
                assert!(file.code().unwrap().writing);
                text::replace_text(&editor, typed, window, cx);
                file.settle(cx);
                assert!(file.unsaved);
                if closes {
                    assert!(file.close(cx));
                } else {
                    file.write(By::Pause, cx);
                }
            });
        });
        opened.cx.run_until_parked();
        assert_eq!(fs::read_to_string(&path).unwrap(), typed);
    };
    types("a b one\n", false);
    types("a b one\n", true);
    opened.done();
}

#[gpui_kit::test]
fn a_file_saved_on_closing_that_stays_open_knows_what_it_saved(cx: &mut TestAppContext) {
    let opened = open(cx, "stays.txt", "one\n");
    let path = opened.folder.join("stays.txt");
    let file = opened.file.clone();
    let on_disk = || fs::read_to_string(&path).unwrap();
    let change = |typed: &str, by: Option<By>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            file.update(cx, |file, cx| {
                let editor = file.code().unwrap().editor.clone();
                text::replace_text(&editor, typed, window, cx);
                file.settle(cx);
                if let Some(by) = by {
                    file.write(by, cx);
                }
            });
        });
    };
    file.update(opened.cx, |file, cx| {
        file.hub.clone().update(cx, |hub, cx| {
            hub.change_settings(
                |settings| settings.editor.autosave = Autosave::AfterPause,
                cx,
            );
        });
    });
    for typed in ["mine\n", "one\n"] {
        change(typed, None, opened.cx);
        assert!(file.read_with(opened.cx, |file, _| file.unsaved));
        assert!(file.update(opened.cx, |file, cx| file.close(cx)));
        assert_eq!(on_disk(), typed);
    }
    change("first\n", Some(By::Pause), opened.cx);
    while on_disk() != "first\n" {
        assert!(opened.cx.executor().tick());
    }
    change("second\n", None, opened.cx);
    file.update(opened.cx, |file, cx| {
        assert!(file.code().unwrap().writing);
        assert!(file.close(cx));
    });
    opened.cx.run_until_parked();
    assert_eq!(on_disk(), "second\n");
    assert!(file.read_with(opened.cx, |file, _| file.is_saved()));
    opened.done();
}

#[gpui_kit::test]
fn claude_waits_for_the_save_that_has_the_newest_text(cx: &mut TestAppContext) {
    let opened = open(cx, "newest.txt", "one\n");
    let path = opened.folder.join("newest.txt");
    let file = opened.file.clone();
    let hub = file.read_with(opened.cx, |file, _| file.hub.clone());
    opened.cx.simulate_input("a ");
    file.update(opened.cx, |file, cx| {
        file.write(By::Pause, cx);
        assert!(file.code().unwrap().writing);
    });
    opened.cx.update(|window, cx| {
        file.update(cx, |file, cx| {
            let editor = file.code().unwrap().editor.clone();
            text::replace_text(&editor, "newest\n", window, cx);
            file.settle(cx);
        });
    });
    let (until, saved) = Until::new();
    hub.update(opened.cx, |_, cx| {
        cx.emit(HubEvent::Save(path.clone(), until));
    });
    while saved.try_recv() == Err(TryRecvError::Empty) {
        assert!(opened.cx.executor().tick());
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), "newest\n");
    opened.done();
}

#[gpui_kit::test]
fn a_moved_file_follows_the_rules_of_its_new_folder(cx: &mut TestAppContext) {
    let opened = open(cx, "moves.txt", "one  \n");
    let (file, folder) = (opened.file.clone(), opened.folder.join("strict"));
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        folder.join(".editorconfig"),
        "root = true\n[*]\ntrim_trailing_whitespace = true\n",
    )
    .unwrap();
    let path = folder.join("moves.txt");
    fs::rename(opened.folder.join("moves.txt"), &path).unwrap();
    opened.cx.update(|window, cx| {
        file.update(cx, |file, cx| file.moved_to(path.clone(), window, cx));
    });
    opened.cx.run_until_parked();
    opened.cx.simulate_input("a ");
    file.update(opened.cx, |file, cx| file.save(cx));
    opened.cx.run_until_parked();
    assert_eq!(fs::read_to_string(&path).unwrap(), "a one\n");
    opened.done();
}

#[gpui_kit::test]
fn a_file_stays_open_when_its_text_can_be_kept_nowhere(cx: &mut TestAppContext) {
    let mut opened = open(cx, "nowhere.txt", "one\n");
    let file = opened.file.clone();
    fs::write(opened.folder.join("drafts"), "in the way").unwrap();
    file.update(opened.cx, |file, cx| {
        file.hub.clone().update(cx, |hub, cx| {
            hub.change_settings(
                |settings| settings.editor.autosave = Autosave::AfterPause,
                cx,
            );
        });
    });
    opened.cx.simulate_input("mine ");
    fs::write(opened.folder.join("nowhere.txt"), "someone else\n").unwrap();
    assert!(!file.update(opened.cx, |file, cx| file.close(cx)));
    assert!(file.read_with(opened.cx, |file, _| file.unsaved));
    assert_eq!(opened.text(), "mine one\n");
    fs::remove_file(opened.folder.join("drafts")).unwrap();
    assert!(file.update(opened.cx, |file, cx| file.close(cx)));
    opened.done();
}

fn claude_reads(hub: &Entity<Hub>, path: PathBuf, cx: &mut VisualTestContext) {
    let (until, saved) = Until::new();
    hub.update(cx, |_, cx| cx.emit(HubEvent::Save(path, until)));
    cx.run_until_parked();
    assert_eq!(saved.try_recv(), Err(TryRecvError::Disconnected));
}

#[gpui_kit::test]
fn a_save_claude_no_longer_waits_for_is_left_out(cx: &mut TestAppContext) {
    let opened = open(cx, "late.txt", "one\n");
    let path = opened.folder.join("late.txt");
    let file = opened.file.clone();
    let hub = file.read_with(opened.cx, |file, _| file.hub.clone());
    opened.cx.simulate_input("a ");
    let (until, _saved) = Until::new();
    for starts in [true, false] {
        hub.update(opened.cx, |_, cx| {
            cx.emit(HubEvent::Save(path.clone(), until.clone()));
        });
        file.update(opened.cx, |file, _| {
            assert_eq!(file.code_mut().unwrap().writing, starts);
        });
        *locked(&until.is_over) = true;
        opened.cx.run_until_parked();
        assert_eq!(fs::read_to_string(&path).unwrap(), "one\n");
        assert!(file.read_with(opened.cx, |file, _| file.can_save()));
    }
    claude_reads(&hub, path.clone(), opened.cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "a one\n");
    opened.done();
}

#[gpui_kit::test]
fn what_cannot_be_saved_is_left_alone_when_claude_reads(cx: &mut TestAppContext) {
    let opened = open(cx, "alone.txt", "one\n");
    let path = opened.folder.join("alone.txt");
    let file = opened.file.clone();
    let hub = file.read_with(opened.cx, |file, _| file.hub.clone());
    let is_told = |cx: &mut VisualTestContext| hub.read_with(cx, |hub, _| hub.has_unsaved_files());
    file.update(opened.cx, |file, _| {
        let code = file.code_mut().unwrap();
        code.shape.encoding = Encoding::Windows1252;
        code.chosen = true;
    });
    opened.cx.simulate_input("\u{6728} ");
    assert!(is_told(opened.cx));
    claude_reads(&hub, path.clone(), opened.cx);
    assert!(file.read_with(opened.cx, |file, _| file.unsaved && !file.can_save()));
    assert!(!is_told(opened.cx));
    assert_eq!(fs::read_to_string(&path).unwrap(), "one\n");
    opened.cx.simulate_input("mine ");
    assert!(is_told(opened.cx));
    fs::write(&path, "theirs\n").unwrap();
    opened.cx.executor().advance_clock(Duration::from_secs(2));
    opened.cx.run_until_parked();
    assert!(file.read_with(opened.cx, |file, _| file.conflict.is_some()));
    assert!(!is_told(opened.cx));
    claude_reads(&hub, path.clone(), opened.cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "theirs\n");
    opened.done();
}

#[gpui_kit::test]
fn unsaved_text_is_on_the_disk_before_claude_reads_it(cx: &mut TestAppContext) {
    let opened = open(cx, "claude.txt", "one\n");
    let (file, folder) = (opened.file.clone(), opened.folder.clone());
    let path = folder.join("claude.txt");
    let hub = file.read_with(opened.cx, |file, _| file.hub.clone());
    let reads = |path: PathBuf, cx: &mut VisualTestContext| claude_reads(&hub, path, cx);
    opened.cx.simulate_input("a ");
    let is_told = |cx: &mut VisualTestContext| hub.read_with(cx, |hub, _| hub.has_unsaved_files());
    assert!(is_told(opened.cx));
    reads(folder.join("other.txt"), opened.cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "one\n");
    reads(path.clone(), opened.cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "a one\n");
    opened.cx.simulate_input("b ");
    reads(folder.clone(), opened.cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "a b one\n");
    assert!(!file.read_with(opened.cx, |file, _| file.unsaved));
    assert!(!is_told(opened.cx));
    opened.cx.simulate_input("c ");
    assert!(is_told(opened.cx));
    hub.update(opened.cx, |hub, cx| {
        hub.change_settings(|settings| settings.editor.save_before_claude = false, cx);
    });
    assert!(!is_told(opened.cx));
    opened.done();
}

#[gpui_kit::test]
fn every_cursor_follows_its_line_when_the_text_is_replaced(cx: &mut TestAppContext) {
    let opened = open(cx, "cursors.txt", "one\ntwo\nthree\nfour\nfive\n");
    let file = opened.file.clone();
    let editor = file.read_with(opened.cx, |file, _| file.editor().unwrap());
    opened.cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.set_selections(vec![(9..11, false), (5..5, false)], cx);
        });
        super::text::replace_text(
            &editor,
            "new\none\ntwo\nthree\nfour\nmore\nFIVE\n",
            window,
            cx,
        );
    });
    opened.cx.run_until_parked();
    editor.read_with(opened.cx, |editor, _| {
        let text = editor.value();
        let selections = editor.selections();
        assert_eq!(selections.len(), 2);
        assert_eq!(&text[selections[0].0.clone()], "hr");
        assert_eq!(&text[selections[1].0.start - 1..][..3], "two");
    });
    opened.done();
}

#[gpui_kit::test]
fn a_changed_line_ending_survives_further_typing(cx: &mut TestAppContext) {
    let opened = open(cx, "endings.txt", "one\n");
    let file = opened.file.clone();
    file.update(opened.cx, |file, cx| {
        let mut shape = file.code().unwrap().shape;
        shape.windows_lines = true;
        file.convert(shape, cx);
    });
    opened.cx.simulate_input("x");
    opened.cx.run_until_parked();
    opened.cx.simulate_keystrokes("backspace");
    opened.cx.run_until_parked();
    assert!(file.read_with(opened.cx, |file, _| file.unsaved));
    file.update(opened.cx, |file, cx| file.save(cx));
    opened.cx.run_until_parked();
    assert_eq!(
        fs::read(opened.folder.join("endings.txt")).unwrap(),
        b"one\r\n"
    );
    opened.done();
}

#[gpui_kit::test]
fn closing_saves_when_autosave_is_on_and_keeps_text_it_cannot_write(cx: &mut TestAppContext) {
    let opened = open(cx, "closing.txt", "one\n");
    let path = opened.folder.join("closing.txt");
    let drafts = opened.folder.join("drafts");
    let file = opened.file.clone();
    let autosave = |file: &FileTab, cx: &mut Context<FileTab>, autosave| {
        file.hub.clone().update(cx, |hub, cx| {
            hub.change_settings(|settings| settings.editor.autosave = autosave, cx);
        });
    };
    opened.cx.simulate_input("new ");
    opened.cx.run_until_parked();
    assert!(file.read_with(opened.cx, |file, cx| file.loses_text(cx)));
    file.update(opened.cx, |file, cx| {
        autosave(file, cx, Autosave::AfterPause);
    });
    assert!(!file.read_with(opened.cx, |file, cx| file.loses_text(cx)));
    file.update(opened.cx, |file, cx| file.close(cx));
    assert_eq!(fs::read_to_string(&path).unwrap(), "new one\n");
    opened.cx.executor().advance_clock(Duration::from_secs(2));
    opened.cx.run_until_parked();
    opened.cx.simulate_input("mine ");
    opened.cx.run_until_parked();
    fs::write(&path, "someone else\n").unwrap();
    file.update(opened.cx, |file, cx| file.close(cx));
    assert_eq!(fs::read_to_string(&path).unwrap(), "someone else\n");
    assert_eq!(fs::read_dir(&drafts).unwrap().count(), 1);
    opened.done();
}

#[gpui_kit::test]
fn unsaved_text_is_only_forgotten_by_an_editor_that_has_it(cx: &mut TestAppContext) {
    let opened = open(cx, "shared.txt", "one\n");
    opened.cx.simulate_input("new ");
    opened.cx.run_until_parked();
    assert!(
        opened
            .file
            .update(opened.cx, |file, cx| file.keep_draft_now(cx))
    );
    let another = Drafts::new(&opened.folder, &opened.folder.join("shared.txt"));
    another.put_now(None).unwrap();
    assert_eq!(another.read().unwrap().text, "new one\n");
    another.put_now(None).unwrap();
    assert!(another.read().is_none());
    opened.done();
}

#[gpui_kit::test]
fn unsaved_text_comes_back_when_the_file_is_opened_again(cx: &mut TestAppContext) {
    let mut opened = open(cx, "restore.txt", "one\n");
    opened.cx.simulate_input("new ");
    opened.cx.run_until_parked();
    opened.cx.executor().advance_clock(Duration::from_secs(2));
    opened.cx.run_until_parked();
    let again = opened.again(true);
    again.read_with(opened.cx, |file, cx| {
        assert!(file.unsaved && file.conflict.is_none());
        let editor = file.code().unwrap().editor.read(cx);
        assert_eq!(editor.value(), "new one\n");
    });
    opened.done();
}

#[gpui_kit::test]
fn unsaved_text_that_comes_back_is_autosaved_unless_the_file_changed(cx: &mut TestAppContext) {
    let mut opened = open(cx, "comes-back.txt", "one\n");
    let path = opened.folder.join("comes-back.txt");
    let hub = opened.file.read_with(opened.cx, |file, _| file.hub.clone());
    for (theirs, left) in [
        (None, "new one\n"),
        (Some("theirs\n"), "theirs\n"),
        (Some(""), ""),
    ] {
        hub.update(opened.cx, |hub, cx| {
            hub.change_settings(|settings| settings.editor.autosave = Autosave::Off, cx);
        });
        fs::write(&path, "one\n").unwrap();
        let before = opened.again(false);
        opened.cx.update(|window, cx| {
            let editor = before.read(cx).code().unwrap().editor.clone();
            text::replace_text(&editor, "new one\n", window, cx);
            before.update(cx, |file, cx| {
                file.settle(cx);
                assert!(file.keep_draft_now(cx));
                file.hand_over();
            });
        });
        if let Some(theirs) = theirs {
            fs::write(&path, theirs).unwrap();
        }
        hub.update(opened.cx, |hub, cx| {
            let choose = |settings: &mut Settings| settings.editor.autosave = Autosave::AfterPause;
            hub.change_settings(choose, cx);
        });
        let again = opened.again(true);
        for _ in 0..3 {
            opened.cx.executor().advance_clock(Duration::from_secs(1));
            opened.cx.run_until_parked();
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), left);
        again.read_with(opened.cx, |file, cx| {
            let text = file.code().unwrap().editor.read(cx).value();
            assert_eq!(text, "new one\n");
            assert_eq!(file.conflict.is_some(), theirs.is_some());
        });
        again.update(opened.cx, |file, _| file.hand_over());
    }
    opened.done();
}

#[gpui_kit::test]
fn a_save_by_hand_still_tidies_what_autosave_left_as_it_was(cx: &mut TestAppContext) {
    let mut opened = open_with(cx, "tidied.txt", "one\n", Settings::default());
    let path = opened.folder.join("tidied.txt");
    let file = opened.file.clone();
    let rules = "root = true\n[*]\ntrim_trailing_whitespace = true\n";
    fs::write(opened.folder.join(".editorconfig"), rules).unwrap();
    file.update(opened.cx, |file, _| {
        file.code_mut().unwrap().rules = super::Rules::of(&path);
    });
    opened.cx.simulate_input("half a \n");
    opened
        .cx
        .update(|window, cx| file.update(cx, |file, cx| file.go_to(1, 8, window, cx)));
    opened.cx.executor().advance_clock(Duration::from_secs(2));
    opened.cx.run_until_parked();
    assert_eq!(fs::read_to_string(&path).unwrap(), "half a \none\n");
    file.update(opened.cx, |file, cx| {
        assert_eq!(file.saving(), Saving::Saved);
        file.save(cx);
    });
    opened.cx.run_until_parked();
    assert_eq!(fs::read_to_string(&path).unwrap(), "half a\none\n");
    assert_eq!(opened.text(), "half a\none\n");
    let saves = file.read_with(opened.cx, |file, _| file.saves);
    file.update(opened.cx, |file, cx| file.save(cx));
    opened.cx.run_until_parked();
    assert_eq!(file.read_with(opened.cx, |file, _| file.saves), saves);
    opened.done();
}

#[gpui_kit::test]
fn the_settings_and_mods_are_saved_by_hand_only(cx: &mut TestAppContext) {
    for (name, is_by_hand) in [
        ("settings.json", true),
        ("mods/plums/mod.json", true),
        ("mods/plums/page/plums.js", true),
        ("linked/plums/mod.json", true),
        ("package.json", false),
        ("other/settings.json", false),
    ] {
        let folder = std::env::temp_dir().join(format!("lattice-half-{}", std::process::id()));
        let path = folder.join(name);
        if name.starts_with("linked") {
            let (mods, link) = (folder.join("mods"), folder.join("linked"));
            fs::create_dir_all(mods.join("plums")).unwrap();
            #[cfg(unix)]
            std::os::unix::fs::symlink(&mods, &link).unwrap();
            #[cfg(windows)]
            std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .args([&link, &mods])
                .output()
                .unwrap();
        }
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let opened = open_in(cx, folder, name, "{}", Settings::default());
        opened.cx.simulate_input("x");
        opened.cx.executor().advance_clock(Duration::from_secs(3));
        opened.cx.run_until_parked();
        opened.file.read_with(opened.cx, |file, cx| {
            assert_eq!(file.unsaved, is_by_hand, "{name}");
            assert_eq!(file.offers_save(cx), is_by_hand, "{name}");
            assert_eq!(file.loses_text(cx), is_by_hand, "{name}");
        });
        assert_eq!(fs::read_to_string(&path).unwrap() == "{}", is_by_hand);
        opened.done();
    }
}

#[gpui_kit::test]
fn autosave_leaves_a_read_only_file_alone_and_says_so_once(cx: &mut TestAppContext) {
    let opened = open_with(cx, "locked.txt", "one\n", Settings::default());
    let path = opened.folder.join("locked.txt");
    let usual = fs::metadata(&path).unwrap().permissions();
    let mut read_only = usual.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&path, read_only).unwrap();
    let hub = opened.file.read_with(opened.cx, |file, _| file.hub.clone());
    let told = Rc::new(Cell::new(0));
    opened.cx.update(|_, cx| {
        let told = told.clone();
        cx.subscribe(&hub, move |_, event, _| {
            if let HubEvent::Said(_, true) = event {
                told.set(told.get() + 1);
            }
        })
        .detach();
    });
    for _ in 0..3 {
        opened.cx.simulate_input("new ");
        opened.cx.executor().advance_clock(Duration::from_secs(2));
        opened.cx.run_until_parked();
        opened.file.read_with(opened.cx, |file, cx| {
            assert!(matches!(file.saving(), Saving::Failed(_)) && file.offers_save(cx));
        });
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), "one\n");
    assert_eq!(told.get(), 1);
    fs::set_permissions(&path, usual).unwrap();
    opened.cx.simulate_input("new ");
    opened.cx.executor().advance_clock(Duration::from_secs(2));
    opened.cx.run_until_parked();
    assert_eq!(fs::read_to_string(&path).unwrap(), "new new new new one\n");
    opened.done();
}

#[gpui_kit::test]
fn settings_that_arrive_while_lattice_runs_keep_the_autosave_they_bring(cx: &mut TestAppContext) {
    let opened = open(cx, "arrives.txt", "one\n");
    let path = opened.folder.join("settings.json");
    let hub = opened.file.read_with(opened.cx, |file, _| file.hub.clone());
    for (autosave, choice) in [
        ("off", Autosave::Off),
        ("after_pause", Autosave::AfterPause),
        ("on_leave", Autosave::OnLeave),
        ("off", Autosave::Off),
    ] {
        let written = json!({"zoom": 110, "editor": {"autosave": autosave}, "plum": 1});
        fs::write(&path, written.to_string()).unwrap();
        hub.update(opened.cx, |hub, cx| {
            hub.reread_settings(cx);
            assert_eq!(hub.settings.editor.autosave, choice);
        });
        let kept = fs::read_to_string(&path).unwrap();
        assert!(kept.contains("plum"));
        let begun = settings::begin(&path, &opened.folder.join("state.json"), false).unwrap();
        assert_eq!(begun.editor.autosave, choice);
    }
    opened.done();
}

#[gpui_kit::test]
fn a_chosen_line_ending_comes_back_with_the_unsaved_text(cx: &mut TestAppContext) {
    let mut opened = open(cx, "chosen.txt", "one\n");
    let path = opened.folder.join("chosen.txt");
    fs::write(
        opened.folder.join(".editorconfig"),
        "root = true\n[*]\nend_of_line = lf\n",
    )
    .unwrap();
    let types = |file: &Entity<FileTab>, typed: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let editor = file.read(cx).code().unwrap().editor.clone();
            text::replace_text(&editor, typed, window, cx);
            file.update(cx, |file, cx| {
                file.settle(cx);
                assert!(file.unsaved && file.keep_draft_now(cx));
            });
        });
    };
    let mut file = opened.again(false);
    file.update(opened.cx, |file, cx| {
        let mut shape = file.code().unwrap().shape;
        shape.windows_lines = true;
        file.convert(shape, cx);
    });
    for typed in ["one\n", "more one\n"] {
        types(&file, typed, opened.cx);
        let again = opened.again(true);
        again.update(opened.cx, |again, cx| {
            assert!(!again.clashes_with(file.read(cx), cx));
            again.save(cx);
        });
        opened.cx.run_until_parked();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            typed.replace('\n', "\r\n")
        );
        file = again;
    }
    file.update(opened.cx, |file, cx| {
        let shape = file.code().unwrap().shape;
        let mut other = shape;
        other.windows_lines = false;
        file.convert(other, cx);
        file.convert(shape, cx);
        assert!(file.keep_draft_now(cx));
    });
    file = opened.again(true);
    types(&file, "last\n", opened.cx);
    file.update(opened.cx, |file, cx| file.save(cx));
    opened.cx.run_until_parked();
    assert_eq!(fs::read_to_string(&path).unwrap(), "last\r\n");
    let twin = opened.again(false);
    types(&twin, "two\n", opened.cx);
    types(&file, "two\n", opened.cx);
    file.read_with(opened.cx, |file, cx| {
        assert!(file.clashes_with(twin.read(cx), cx));
    });
    opened.done();
}

#[gpui_kit::test]
fn the_settings_file_counts_when_it_is_saved_and_is_never_overwritten(cx: &mut TestAppContext) {
    let opened = open(cx, "settings.json", "{}");
    let (file, path) = (opened.file.clone(), opened.folder.join("settings.json"));
    let hub = file.read_with(opened.cx, |file, _| file.hub.clone());
    let mut save = |typed: &str| {
        opened.cx.update(|window, cx| {
            let editor = file.read(cx).code().unwrap().editor.clone();
            text::replace_text(&editor, typed, window, cx);
            file.update(cx, |file, cx| {
                file.settle(cx);
                file.save(cx);
            });
        });
        opened.cx.run_until_parked();
        assert_eq!(fs::read_to_string(&path).unwrap(), typed);
        hub.read_with(opened.cx, |hub, _| hub.settings.terminal_history)
    };
    assert_eq!(save(r#"{"terminal_history": 5}"#), 5);
    let mistaken = r#"{"terminal_history": 15"#;
    assert_eq!(save(mistaken), 5);
    let mut sounds = |on| {
        hub.update(opened.cx, |hub, cx| {
            hub.change_settings(|settings| settings.sounds = on, cx);
        });
        let kept = settings::load::<Settings>(&path).unwrap();
        assert_eq!(kept.sounds, on);
        kept.terminal_history
    };
    assert_eq!(sounds(true), 5);
    let aside = fs::read_to_string(path.with_extension("json.bad"));
    assert_eq!(aside.unwrap(), mistaken);
    fs::write(&path, r#"{"terminal_history": 2, "sounds": true}"#).unwrap();
    assert_eq!(sounds(false), 2);
    let aside = path.with_extension("json.bad");
    fs::remove_file(&aside).unwrap();
    fs::create_dir(&aside).unwrap();
    fs::write(&path, mistaken).unwrap();
    for _ in 0..2 {
        hub.update(opened.cx, |hub, cx| {
            hub.change_settings(|settings| settings.sounds = true, cx);
            assert!(!hub.settings.sounds);
        });
        assert_eq!(fs::read_to_string(&path).unwrap(), mistaken);
    }
    opened.done();
}

#[gpui_kit::test]
fn a_file_that_changes_behind_another_window_is_read_again(cx: &mut TestAppContext) {
    let mut opened = open(cx, "behind.txt", "one plum");
    opened.cx.update(|window, _| window.activate_window());
    opened.cx.deactivate_window();
    let path = opened.folder.join("behind.txt");
    let looks = |opened: &mut Opened| {
        for _ in 0..20 {
            opened.cx.executor().advance_clock(Duration::from_secs(1));
            opened.cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(10));
        }
        opened.text()
    };
    fs::write(&path, "two ripe plums").unwrap();
    assert_eq!(looks(&mut opened), "two ripe plums");
    opened
        .cx
        .simulate_visibility_change(WindowVisibility::Hidden);
    fs::write(&path, "three very ripe plums").unwrap();
    assert_eq!(looks(&mut opened), "two ripe plums");
    opened
        .cx
        .simulate_visibility_change(WindowVisibility::Visible);
    assert_eq!(looks(&mut opened), "three very ripe plums");
}

fn look_for(opened: &mut Opened, query: &str) {
    let file = opened.file.clone();
    opened
        .cx
        .update(|window, cx| file.update(cx, |file, cx| file.open_find(false, window, cx)));
    opened.cx.run_until_parked();
    opened.cx.simulate_input(query);
    opened.cx.run_until_parked();
}

fn found(opened: &mut Opened) -> (Bounds<Pixels>, Bounds<Pixels>) {
    opened.file.read_with(opened.cx, |file, cx| {
        let editor = file.code().unwrap().editor.read(cx);
        let found = editor.range_to_bounds(&editor.selected_range()).unwrap();
        (found, file.find_box_bounds())
    })
}

#[gpui_kit::test]
fn a_match_behind_the_find_box_comes_out_from_under_it(cx: &mut TestAppContext) {
    let far = " ".repeat(90);
    let line = format!("{far}plum plum plum plum plum plum plum plum\n");
    let mut opened = open(cx, "far-right.txt", &line.repeat(300));
    let size = opened.cx.update(|window, _| window.viewport_size());
    look_for(&mut opened, "plum");
    for _ in 0..8 {
        let (found, over) = found(&mut opened);
        assert!(over.size.width > px(100.) && over.right() <= size.width);
        assert!(!found.intersects(&over), "{found:?} is behind {over:?}");
        opened.cx.simulate_keystrokes("enter");
        opened.cx.run_until_parked();
    }
    opened.done();
}

#[gpui_kit::test]
fn finding_moves_nothing_and_the_first_lines_can_be_scrolled_below_the_box(
    cx: &mut TestAppContext,
) {
    let mut opened = open(cx, "room.txt", &"one\ntwo\nthree\n".repeat(100));
    let top = |opened: &mut Opened| {
        opened.file.read_with(opened.cx, |file, cx| {
            let editor = file.code().unwrap().editor.read(cx);
            editor.range_to_bounds(&(0..3)).unwrap().top()
        })
    };
    let before = top(&mut opened);
    look_for(&mut opened, "");
    assert_eq!(top(&mut opened), before);
    let at = opened.cx.update(|window, _| {
        let size = window.viewport_size();
        point(size.width / 3., size.height / 2.)
    });
    let turn = |opened: &mut Opened, by: f32| {
        opened.cx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(by))),
            ..Default::default()
        });
        opened.cx.run_until_parked();
    };
    turn(&mut opened, 200.);
    let below = opened
        .file
        .read_with(opened.cx, |file, _| file.find_box_bounds().bottom());
    assert!(top(&mut opened) > below);
    turn(&mut opened, -20.);
    assert!(top(&mut opened) > before);
    turn(&mut opened, 200.);
    opened.cx.simulate_keystrokes("escape");
    opened.cx.run_until_parked();
    assert_eq!(top(&mut opened), before);
    let file = opened.file.clone();
    opened.cx.update(|window, cx| {
        let editor = file.read(cx).code().unwrap().editor.clone();
        assert!(!file.read(cx).finding());
        assert!(editor.focus_handle(cx).contains_focused(window, cx));
    });
    opened.done();
}

#[gpui_kit::test]
fn the_selected_words_are_looked_for_and_replaced(cx: &mut TestAppContext) {
    let mut opened = open(cx, "replace.txt", "plum pear plum\npear plum\n");
    let file = opened.file.clone();
    opened.cx.update(|window, cx| {
        file.update(cx, |file, cx| {
            let editor = file.editor().unwrap();
            editor.update(cx, |editor, cx| editor.set_selected_range(5..9, cx));
            file.open_find(true, window, cx);
        });
    });
    opened.cx.run_until_parked();
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked();
    let selected = opened.file.read_with(opened.cx, |file, cx| {
        file.code().unwrap().editor.read(cx).selected_range()
    });
    assert_eq!(selected, 15..19);
    opened.cx.update(|window, cx| {
        file.update(cx, |file, cx| file.replace_every("fig", window, cx));
    });
    opened.cx.run_until_parked();
    assert_eq!(opened.text(), "plum fig plum\nfig plum\n");
    opened.done();
}

#[gpui_kit::test]
fn the_find_box_stays_inside_a_narrow_pane(cx: &mut TestAppContext) {
    let mut opened = open(cx, "narrow.txt", &"plum\n".repeat(50));
    look_for(&mut opened, "plum");
    for width in [900., 420., 300., 220.] {
        opened.cx.simulate_resize(size(px(width), px(500.)));
        opened.cx.run_until_parked();
        let over = opened
            .file
            .read_with(opened.cx, |file, _| file.find_box_bounds());
        assert!(
            over.left() >= px(0.) && over.right() <= px(width),
            "{over:?} in {width}"
        );
    }
    opened.done();
}

#[gpui_kit::test]
fn the_bar_says_whether_a_file_is_saved(cx: &mut TestAppContext) {
    let opened = open(cx, "said.txt", "one\n");
    let path = opened.folder.join("said.txt");
    let file = opened.file.clone();
    let is = |cx: &mut VisualTestContext, saving: Saving, offers_save: bool| {
        file.read_with(cx, |file, cx| {
            assert_eq!((file.saving(), file.offers_save(cx)), (saving, offers_save));
        });
    };
    let waits = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.executor().advance_clock(Duration::from_secs(2));
            cx.run_until_parked();
        }
    };
    is(opened.cx, Saving::Saved, false);
    opened.cx.simulate_input("two ");
    is(opened.cx, Saving::Unsaved, true);
    file.update(opened.cx, |file, cx| {
        file.save(cx);
        assert_eq!(file.saving(), Saving::Busy);
        assert!(!file.offers_save(cx));
    });
    opened.cx.run_until_parked();
    is(opened.cx, Saving::Saved, false);
    assert_eq!(fs::read_to_string(&path).unwrap(), "two one\n");

    fs::remove_file(&path).unwrap();
    waits(opened.cx);
    is(opened.cx, Saving::Gone, true);
    file.update(opened.cx, |file, cx| file.save(cx));
    opened.cx.run_until_parked();
    is(opened.cx, Saving::Saved, false);

    opened.cx.simulate_input("mine ");
    fs::write(&path, "theirs\n").unwrap();
    waits(opened.cx);
    is(opened.cx, Saving::Changed, false);
    opened.cx.update(|window, cx| {
        file.update(cx, |file, cx| {
            assert!(file.focus.is_focused(window));
            file.take_theirs(window, cx);
            assert!(!file.focus.is_focused(window));
        });
    });
    opened.cx.run_until_parked();
    is(opened.cx, Saving::Saved, false);

    file.update(opened.cx, |file, _| {
        let code = file.code_mut().unwrap();
        code.shape.encoding = Encoding::Windows1252;
        code.chosen = true;
    });
    opened.cx.simulate_input("\u{6728} ");
    file.update(opened.cx, |file, cx| file.save(cx));
    opened.cx.run_until_parked();
    file.read_with(opened.cx, |file, cx| {
        assert!(matches!(file.saving(), Saving::Failed(_)));
        assert!(file.offers_save(cx));
    });
    opened.cx.simulate_input("more ");
    is(opened.cx, Saving::Unsaved, true);
    opened.done();
}

#[gpui_kit::test]
fn autosave_is_chosen_from_the_bar_and_takes_the_place_of_the_button(cx: &mut TestAppContext) {
    let opened = open(cx, "autosave-choice.txt", "one\n");
    let path = opened.folder.join("autosave-choice.txt");
    let file = opened.file.clone();
    let offers_save =
        |cx: &mut VisualTestContext| file.read_with(cx, |file, cx| file.offers_save(cx));
    opened.cx.simulate_input("two ");
    assert!(offers_save(opened.cx));
    for (steps, autosave) in [
        ("down down enter", Autosave::AfterPause),
        ("down down down enter", Autosave::OnLeave),
        ("down enter", Autosave::Off),
        ("down down enter", Autosave::AfterPause),
    ] {
        let place = opened.cx.debug_bounds("saving").unwrap().center();
        opened.cx.simulate_click(place, Modifiers::none());
        opened.cx.run_until_parked();
        opened.cx.simulate_keystrokes(steps);
        opened.cx.run_until_parked();
        file.read_with(opened.cx, |file, cx| {
            assert_eq!(file.hub.read(cx).settings.editor.autosave, autosave);
        });
        let kept = fs::read_to_string(opened.folder.join("settings.json")).unwrap();
        let kept: Settings = serde_json::from_str(&kept).unwrap();
        assert_eq!(kept.editor.autosave, autosave);
    }
    opened.cx.simulate_input("three ");
    assert!(!offers_save(opened.cx));
    opened.cx.executor().advance_clock(Duration::from_secs(2));
    opened.cx.run_until_parked();
    assert!(fs::read_to_string(&path).unwrap().contains("three"));
    file.read_with(opened.cx, |file, _| {
        assert_eq!(file.saving(), Saving::Saved)
    });
    opened.done();
}

#[gpui_kit::test]
fn an_html_file_opens_as_its_page_and_the_source_works_without_one(cx: &mut TestAppContext) {
    let mut opened = open(cx, "page.html", "<h1>Gate</h1>\n");
    let file = opened.file.clone();
    let shows = |opened: &mut Opened| {
        opened.cx.run_until_parked();
        let page = file.read_with(opened.cx, |file, _| file.html().unwrap().clone());
        let is_shown = page.read_with(opened.cx, |page, _| page.is_shown());
        let (shown, is_page) = file.read_with(opened.cx, |file, _| (file.shown, file.is_page()));
        assert_eq!(is_shown, is_page);
        (shown, is_page)
    };
    assert!(shows(&mut opened) == (Shown::Preview, true));
    let press = |opened: &mut Opened| {
        opened.cx.update(|window, cx| {
            let page = file.read(cx).html().unwrap().clone();
            page.update(cx, |_, cx| {
                cx.emit(HtmlEvent::Key("preview".to_owned()));
            });
            window.refresh();
        });
    };
    press(&mut opened);
    assert!(shows(&mut opened) == (Shown::Source, false));
    let editor = file.read_with(opened.cx, |file, _| file.editor().unwrap());
    opened.cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.set_selected_range(4..8, cx);
            editor.replace("Fence", window, cx);
        });
    });
    assert_eq!(opened.text(), "<h1>Fence</h1>\n");
    press(&mut opened);
    assert!(shows(&mut opened) == (Shown::Preview, true));
    opened.cx.update(|window, cx| {
        file.update(cx, |file, cx| file.show(false, window, cx));
        let page = file.read(cx).html().unwrap().clone();
        assert!(!page.read(cx).is_shown() && file.read(cx).is_page());
        file.update(cx, |file, cx| file.show(true, window, cx));
        file.update(cx, |file, cx| file.open_find(true, window, cx));
    });
    assert!(shows(&mut opened) == (Shown::Source, false));
    let page = file.read_with(opened.cx, |file, _| file.html().unwrap().clone());
    page.update(opened.cx, |_, cx| {
        cx.emit(HtmlEvent::Key("save".to_owned()));
    });
    let started = Instant::now();
    while fs::read_to_string(opened.folder.join("page.html")).unwrap() != "<h1>Fence</h1>\n" {
        assert!(started.elapsed() < Duration::from_secs(10));
        opened.cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
    let address = page.read_with(opened.cx, |page, _| page.address());
    let moved = opened.folder.join("inner").join("page.html");
    fs::create_dir_all(moved.parent().unwrap()).unwrap();
    fs::rename(opened.folder.join("page.html"), &moved).unwrap();
    opened.cx.update(|window, cx| {
        file.update(cx, |file, cx| file.moved_to(moved, window, cx));
    });
    let is_there = page.read_with(opened.cx, |page, _| page.address());
    assert_eq!(
        is_there.matches("/_").count(),
        address.matches("/_").count() + 1
    );
    opened.cx.update(|_, cx| cx.remove_global::<Shared>());
    opened.done();
}
