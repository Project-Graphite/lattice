use super::pool::{Pool, Status};
use super::*;
use crate::lsp::Own;
use crate::lsp::client::tests::{Server, connected};
use crate::settings::{Settings, State};
use crate::theme;
use crate::ui::viewer::FileTab;
use crate::ui::{Paths, bind_keys};
use gpui_kit::component::Root;
use std::fs;
use std::prelude::v1::test;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

fn at(line: u32, from: u32, to: u32) -> Value {
    json!({ "start": { "line": line, "character": from }, "end": { "line": line, "character": to } })
}

fn answer_as_a_server(
    mut server: Server,
    main: PathBuf,
    other: PathBuf,
    heard: Arc<Mutex<Vec<Value>>>,
) {
    thread::spawn(move || {
        loop {
            let Some(message) = server.try_hear() else {
                return;
            };
            heard.lock().unwrap().push(message.clone());
            let uri = text::uri(&main);
            let publish = |found: Value| {
                json!({ "jsonrpc": "2.0", "method": "textDocument/publishDiagnostics",
                    "params": { "uri": uri, "diagnostics": found } })
            };
            match message["method"].as_str() {
                Some("initialize") => server.answer(
                    &message,
                    json!({ "capabilities": {
                        "textDocumentSync": 2,
                        "renameProvider": true,
                        "documentFormattingProvider": true,
                    } }),
                ),
                Some("textDocument/didOpen") => server.say(publish(json!([
                    { "range": at(1, 8, 11), "severity": 1, "message": "made up problem" },
                ]))),
                Some("textDocument/didChange") => server.say(publish(json!([]))),
                Some("textDocument/rename") => {
                    let edit =
                        |line, from, to| json!([{ "range": at(line, from, to), "newText": "new" }]);
                    server.answer(
                        &message,
                        json!({ "changes": {
                            (text::uri(&main)): edit(1, 8, 11),
                            (text::uri(&other)): edit(0, 0, 3),
                        } }),
                    );
                }
                Some("textDocument/formatting") => server.answer(
                    &message,
                    json!([{ "range": at(0, 0, 0), "newText": "// tidy\n" }]),
                ),
                _ => {}
            }
        }
    });
}

fn until(cx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    let started = Instant::now();
    loop {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(started.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(10));
    }
}

#[gpui_kit::test]
fn problems_renames_and_formatting_reach_the_editor_and_the_disk(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let folder = std::env::temp_dir().join(format!("lattice-language-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let (main, other) = (folder.join("main.rs"), folder.join("other.rs"));
    fs::write(&main, "fn a() {}\n/* 😀 */old();\n").unwrap();
    fs::write(&other, "\u{feff}old();\r\nkept();\r\n").unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::init(Default::default(), cx);
        bind_keys(cx);
    });
    let paths = Paths {
        home: folder.clone(),
        beacon: folder.join("beacon"),
        data: folder.clone(),
        settings: folder.join("settings.json"),
        state: folder.join("state.json"),
    };
    let mut settings = Settings {
        strata_url: "none".to_owned(),
        ..Settings::default()
    };
    settings.language.trusted.insert(folder.clone(), true);
    let state = State {
        folder: Some(folder.clone()),
        ..State::default()
    };
    let heard = Arc::new(Mutex::new(Vec::new()));
    let (connection, server, events) = connected();
    answer_as_a_server(server, main.clone(), other.clone(), heard.clone());
    let hub = cx.update(|cx| cx.new(|cx| Hub::new(paths, settings, state, false, false, cx)));
    cx.update(|cx| {
        let pool = Pool::of(&hub, cx);
        let wanted = servers::wanted(&main, &folder, &Default::default()).remove(0);
        pool.update(cx, |pool, cx| {
            pool.adopt(wanted, folder.clone(), connection, events, cx);
        });
    });
    let mut file = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let desk = cx.new(|_| Desk::new(hub.clone()));
        desk.update(cx, |desk, cx| desk.set_folder(folder.clone(), cx));
        let view = cx.new(|cx| FileTab::new(desk, main.clone(), window, cx));
        file = Some(view.clone());
        Root::new(view, window, cx)
    });
    let file = file.unwrap();
    let problems = |cx: &mut VisualTestContext| {
        cx.read(|cx| {
            file.read(cx)
                .editor()
                .and_then(|editor| editor.read(cx).diagnostics().map(|set| set.len()))
        })
    };
    until(cx, |cx| problems(cx) == Some(1));
    let editor = cx.read(|cx| file.read(cx).editor().unwrap());
    let language = cx.read(|cx| file.read(cx).help().unwrap());
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| editor.focus(window, cx));
    });
    cx.dispatch_action(NextProblem);
    cx.read(|cx| {
        let editor = editor.read(cx);
        assert_eq!(&editor.value()[editor.cursor()..][..3], "old");
    });
    cx.update(|window, cx| {
        language.update(cx, |language, cx| {
            language.preview_rename("new".to_owned(), window, cx);
        });
    });
    until(cx, |cx| cx.read(|cx| language.read(cx).list.is_some()));
    cx.read(|cx| {
        let (list, _) = language.read(cx).list.as_ref().unwrap();
        assert_eq!(list.read(cx).labels().len(), 2);
    });
    cx.update(|_, cx| language.update(cx, |language, cx| language.apply_rename(cx)));
    until(cx, |_| {
        fs::read_to_string(&other).unwrap() == "\u{feff}new();\r\nkept();\r\n"
    });
    until(cx, |cx| {
        cx.read(|cx| editor.read(cx).value() == "fn a() {}\n/* 😀 */new();\n")
    });
    until(cx, |cx| problems(cx) == Some(0));
    let change = heard
        .lock()
        .unwrap()
        .iter()
        .find(|message| message["method"] == "textDocument/didChange")
        .map(|message| message["params"]["contentChanges"][0].clone())
        .unwrap();
    assert_eq!(change, json!({ "range": at(1, 8, 11), "text": "new" }));
    cx.update(|_, cx| {
        hub.update(cx, |hub, cx| {
            hub.change_settings(|settings| settings.language.format_on_save = true, cx);
        });
        assert!(file.read(cx).unsaved);
        file.update(cx, |file, cx| file.save(cx));
    });
    until(cx, |_| {
        fs::read_to_string(&main).unwrap() == "// tidy\nfn a() {}\n/* 😀 */new();\n"
    });
    until(cx, |_| {
        heard
            .lock()
            .unwrap()
            .iter()
            .any(|message| message["method"] == "textDocument/didSave")
    });
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    fs::remove_dir_all(&folder).ok();
}

#[gpui_kit::test]
fn a_server_needs_trust_and_one_that_keeps_stopping_stays_off(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let folder = std::env::temp_dir().join(format!("lattice-trust-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("a.made");
    fs::write(&file, "made\n").unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::init(Default::default(), cx);
        bind_keys(cx);
    });
    let paths = Paths {
        home: folder.clone(),
        beacon: folder.join("beacon"),
        data: folder.clone(),
        settings: folder.join("settings.json"),
        state: folder.join("state.json"),
    };
    let mut settings = Settings {
        strata_url: "none".to_owned(),
        ..Settings::default()
    };
    settings.language.servers.insert(
        "made".to_owned(),
        Own {
            command: if cfg!(windows) {
                vec!["cmd".to_owned(), "/c".to_owned(), "exit".to_owned()]
            } else {
                ["sh", "-c", "read -r line"].map(str::to_owned).to_vec()
            },
            extensions: vec!["made".to_owned()],
        },
    );
    let state = State {
        folder: Some(folder.clone()),
        ..State::default()
    };
    let hub = cx.update(|cx| cx.new(|cx| Hub::new(paths, settings, state, false, false, cx)));
    let pool = cx.update(|cx| Pool::of(&hub, cx));
    let mut tab = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let desk = cx.new(|_| Desk::new(hub.clone()));
        desk.update(cx, |desk, cx| desk.set_folder(folder.clone(), cx));
        let view = cx.new(|cx| FileTab::new(desk, file.clone(), window, cx));
        tab = Some(view.clone());
        Root::new(view, window, cx)
    });
    let tab = tab.unwrap();
    until(cx, |cx| cx.read(|cx| tab.read(cx).help().is_some()));
    cx.read(|cx| assert!(pool.read(cx).states().is_empty()));
    cx.update(|_, cx| {
        hub.update(cx, |hub, cx| {
            hub.change_settings(
                |settings| {
                    settings.language.trusted.insert(folder.clone(), true);
                },
                cx,
            );
        });
    });
    until(cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.read(|cx| {
            matches!(
                pool.read(cx).states().as_slice(),
                [Status::Off(problem)] if problem == "made keeps stopping"
            )
        })
    });
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    fs::remove_dir_all(&folder).ok();
}
