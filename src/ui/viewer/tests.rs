use super::format::Encoding;
use super::{Drafts, FileEvent, FileTab, commands, text};
use crate::direct::Until;
use crate::features::FEATURES;
use crate::git::{self, tests::repository_with};
use crate::mailbox::locked;
use crate::settings::{self, Autosave, Settings};
use crate::ui::desk::Desk;
use crate::ui::{Hub, HubEvent, Paths};
use gpui_kit::component::input::Position;
use gpui_kit::{
    AppContext as _, ClipboardItem, Context, Entity, KeyBinding, Modifiers, MouseButton,
    TestAppContext, VisualTestContext, point, px,
};
use std::cell::Cell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

struct Opened<'a> {
    folder: PathBuf,
    file: Entity<FileTab>,
    cx: &'a mut VisualTestContext,
}

fn open<'a>(cx: &'a mut TestAppContext, name: &str, text: &str) -> Opened<'a> {
    open_with(cx, name, text, Settings::default())
}

fn open_with<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
    text: &str,
    settings: Settings,
) -> Opened<'a> {
    cx.executor().allow_parking();
    let folder = std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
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
    opened.done();
}
