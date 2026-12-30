use super::pool::{Pool, Status};
use super::*;
use crate::lsp::Own;
use crate::lsp::client::tests::{Server, connected};
use crate::settings::{Settings, State};
use crate::theme;
use crate::ui::viewer::FileTab;
use crate::ui::{Paths, bind_keys};
use gpui_kit::component::Root;
use std::cell::Cell;
use std::fs;
use std::prelude::v1::test;
use std::rc::Rc;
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
            let used = json!([
                { "uri": uri, "range": at(1, 8, 11) },
                { "uri": text::uri(&other), "range": at(0, 0, 3) },
            ]);
            match message["method"].as_str() {
                Some("initialize") => server.answer(
                    &message,
                    json!({ "capabilities": {
                        "textDocumentSync": 2,
                        "renameProvider": true,
                        "documentFormattingProvider": true,
                    "documentHighlightProvider": true,
                    "implementationProvider": true,
                    "definitionProvider": true,
                    "referencesProvider": true,
                    "codeLensProvider": { "resolveProvider": true },
                    "codeActionProvider": { "codeActionKinds": ["source.organizeImports"] },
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
                Some("textDocument/documentHighlight") => server.answer(
                    &message,
                    json!([{ "range": at(0, 3, 4) }, { "range": at(1, 8, 11) }]),
                ),
                Some("textDocument/implementation") => {
                    server.answer(&message, json!([{ "uri": uri, "range": at(1, 8, 11) }]))
                }
                Some("textDocument/definition") => server.answer(&message, used[1].clone()),
                Some("textDocument/references") => server.answer(&message, used),
                Some("textDocument/codeLens") => server.answer(
                    &message,
                    json!([
                        { "range": at(0, 3, 4), "data": 1 },
                        { "range": at(0, 3, 4), "command": { "title": "Run", "command": "made.up" } },
                    ]),
                ),
                Some("codeLens/resolve") => server.answer(
                    &message,
                    json!({ "range": at(0, 3, 4), "command": {
                        "title": "2 references",
                        "command": "made.showReferences",
                        "arguments": [uri, { "line": 0, "character": 3 }, used],
                    } }),
                ),
                Some("textDocument/codeAction") => server.answer(
                    &message,
                    json!([{ "title": "Organise", "edit": { "changes": {
                        (uri): [{ "range": at(0, 0, 0), "newText": "use tidy;\n" }],
                    } } }]),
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
        ..Settings::saved_by_hand()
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
        let view = cx.new(|cx| FileTab::new(desk, main.clone(), true, window, cx));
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

struct Desktop<'a> {
    folder: PathBuf,
    main: PathBuf,
    other: PathBuf,
    heard: Arc<Mutex<Vec<Value>>>,
    pool: Entity<Pool>,
    desk: Entity<Desk>,
    cx: &'a mut VisualTestContext,
}

fn desktop<'a>(cx: &'a mut TestAppContext, name: &str, other: &[u8]) -> Desktop<'a> {
    desktop_with(cx, name, "main.rs", other)
}

fn desktop_with<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
    main: &str,
    other: &[u8],
) -> Desktop<'a> {
    cx.executor().allow_parking();
    let folder = std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let (main, beside) = (folder.join(main), folder.join("other.rs"));
    fs::write(&main, "fn a() {}\n/* 😀 */old();\n").unwrap();
    fs::write(&beside, other).unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::init(Default::default(), cx);
        bind_keys(cx);
    });
    let paths = Paths {
        home: folder.clone(),
        beacon: folder.join("beacon"),
        data: folder.join("data"),
        settings: folder.join("settings.json"),
        state: folder.join("state.json"),
    };
    let mut settings = Settings {
        strata_url: "none".to_owned(),
        ..Settings::saved_by_hand()
    };
    settings.language.trusted.insert(folder.clone(), true);
    let state = State {
        folder: Some(folder.clone()),
        ..State::default()
    };
    let heard = Arc::new(Mutex::new(Vec::new()));
    let (connection, server, events) = connected();
    answer_as_a_server(server, main.clone(), beside.clone(), heard.clone());
    let hub = cx.update(|cx| cx.new(|cx| Hub::new(paths, settings, state, false, false, cx)));
    let pool = cx.update(|cx| Pool::of(&hub, cx));
    let wanted = servers::wanted(&main, &folder, &Default::default()).remove(0);
    pool.update(cx, |pool, cx| {
        pool.adopt(wanted, folder.clone(), connection, events, cx);
    });
    let mut desk = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|_| Desk::new(hub.clone()));
        view.update(cx, |desk, cx| desk.set_folder(folder.clone(), cx));
        desk = Some(view.clone());
        Root::new(cx.new(|_| Empty), window, cx)
    });
    Desktop {
        folder,
        main,
        other: beside,
        heard,
        pool,
        desk: desk.unwrap(),
        cx,
    }
}

impl Desktop<'_> {
    fn open(&mut self) -> (Entity<FileTab>, Entity<EditorState>) {
        let (desk, main) = (self.desk.clone(), self.main.clone());
        let file = self
            .cx
            .update(|window, cx| cx.new(|cx| FileTab::new(desk, main, true, window, cx)));
        let known = file.clone();
        until(self.cx, move |cx| {
            cx.read(|cx| {
                known
                    .read(cx)
                    .help()
                    .is_some_and(|help| !help.read(cx).provide.document.borrow().links.is_empty())
            })
        });
        let editor = self.cx.read(|cx| file.read(cx).editor().unwrap());
        (file, editor)
    }

    fn write(&mut self, editor: &Entity<EditorState>, at: usize, text: &str) {
        let (editor, text) = (editor.clone(), text.to_owned());
        self.cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.set_selected_range(at..at, cx);
                editor.replace(text, window, cx);
            });
        });
        self.cx.run_until_parked();
    }

    fn told(&mut self) -> (String, usize, usize) {
        let arrived = |heard: &Mutex<Vec<Value>>| {
            let heard = heard.lock().unwrap();
            let markers = heard.iter().filter(|heard| heard["method"] == "made/up");
            markers.count()
        };
        let before = arrived(&self.heard);
        let link = self
            .cx
            .read(|cx| self.pool.read(cx).links_in(&self.folder).remove(0).1);
        link.connection.notify("made/up", Value::Null);
        let heard = self.heard.clone();
        until(self.cx, move |_| arrived(&heard) > before);
        let (mut text, mut version, mut opened, mut closed) = (String::new(), 0, 0, 0);
        for message in self.heard.lock().unwrap().iter() {
            let params = &message["params"];
            match message["method"].as_str() {
                Some("textDocument/didOpen") => {
                    opened += 1;
                    version = params["textDocument"]["version"].as_i64().unwrap();
                    text = params["textDocument"]["text"].as_str().unwrap().to_owned();
                }
                Some("textDocument/didChange") => {
                    version += 1;
                    assert_eq!(params["textDocument"]["version"], version);
                    let change = &params["contentChanges"][0];
                    let edit = TextEdit::new(
                        answers::range(&change["range"]),
                        change["text"].as_str().unwrap().to_owned(),
                    );
                    text = text::apply(&text, &[edit]);
                }
                Some("textDocument/didClose") => closed += 1,
                _ => {}
            }
        }
        (text, opened, closed)
    }

    fn show(&mut self, file: &Entity<FileTab>) -> Entity<Language> {
        let shown = file.clone();
        self.cx.update(|window, cx| {
            window.replace_root(cx, |window, cx| Root::new(shown, window, cx));
            file.update(cx, |file, cx| file.focus(window, cx));
        });
        self.cx.run_until_parked();
        self.cx.read(|cx| file.read(cx).help().unwrap())
    }

    fn preview(&mut self, file: &Entity<FileTab>) -> Entity<Language> {
        let language = self.cx.read(|cx| file.read(cx).help().unwrap());
        self.cx.update(|window, cx| {
            language.update(cx, |language, cx| {
                language.preview_rename("new".to_owned(), window, cx);
            });
        });
        let previewed = language.clone();
        until(self.cx, move |cx| {
            cx.read(|cx| previewed.read(cx).list.is_some())
        });
        language
    }

    fn apply(&mut self, language: &Entity<Language>) -> Result<(), String> {
        let applying = self.cx.update(|_, cx| {
            let (files, texts) =
                language.update(cx, |language, _| std::mem::take(&mut language.renamed));
            self.pool
                .update(cx, |pool, cx| pool.apply(files, texts, cx))
        });
        let done = Rc::new(RefCell::new(None));
        let answered = done.clone();
        self.cx
            .foreground_executor()
            .spawn(async move { *answered.borrow_mut() = Some(applying.await) })
            .detach();
        let finished = done.clone();
        until(self.cx, move |_| finished.borrow().is_some());
        done.take().unwrap()
    }

    fn done(self) {
        self.cx.update(|window, _| window.remove_window());
        self.cx.run_until_parked();
        fs::remove_dir_all(&self.folder).ok();
    }
}

#[gpui_kit::test]
fn a_file_open_twice_has_one_copy_at_the_server(cx: &mut TestAppContext) {
    let mut desktop = desktop(cx, "twice", b"old();\n");
    let (first, one) = desktop.open();
    let (second, two) = desktop.open();
    desktop.write(&one, 0, "first ");
    assert_eq!(desktop.told().0, "first fn a() {}\n/* 😀 */old();\n");
    desktop.write(&two, 3, "second ");
    assert_eq!(desktop.told().0, "fn second a() {}\n/* 😀 */old();\n");
    desktop.write(&one, 6, "again ");
    assert_eq!(
        desktop.told(),
        ("first again fn a() {}\n/* 😀 */old();\n".to_owned(), 1, 0)
    );
    drop((first, one));
    desktop.cx.update(|_, _| {});
    desktop.cx.run_until_parked();
    assert_eq!(
        desktop.told(),
        ("fn second a() {}\n/* 😀 */old();\n".to_owned(), 1, 0)
    );
    drop((second, two));
    desktop.cx.update(|_, _| {});
    desktop.cx.run_until_parked();
    assert_eq!(desktop.told().2, 1);
    desktop.done();
}

#[gpui_kit::test]
fn a_rename_never_lands_on_text_that_changed_after_its_preview(cx: &mut TestAppContext) {
    let mut desktop = desktop(cx, "stale", b"old();\n");
    let (file, editor) = desktop.open();
    let language = desktop.preview(&file);
    fs::write(&desktop.other, "// an agent was here\nold();\n").unwrap();
    assert_eq!(
        desktop.apply(&language),
        Err("other.rs changed in the meantime, so nothing was edited".to_owned())
    );
    language.update(desktop.cx, |language, _| language.list = None);
    let language = desktop.preview(&file);
    desktop.write(&editor, 0, "// typed\n");
    assert_eq!(
        desktop.apply(&language),
        Err("main.rs changed in the meantime, so nothing was edited".to_owned())
    );
    assert_eq!(
        fs::read_to_string(&desktop.other).unwrap(),
        "// an agent was here\nold();\n"
    );
    desktop.cx.read(|cx| {
        assert_eq!(
            editor.read(cx).value(),
            "// typed\nfn a() {}\n/* 😀 */old();\n"
        );
    });
    desktop.done();
}

#[gpui_kit::test]
fn a_rename_keeps_a_closed_file_in_its_own_encoding_and_history(cx: &mut TestAppContext) {
    let before = b"old(); // caf\xE9\r\nkept();\r\n";
    let mut desktop = desktop(cx, "encoding", before);
    let (file, _) = desktop.open();
    let language = desktop.preview(&file);
    assert_eq!(desktop.apply(&language), Ok(()));
    assert_eq!(
        fs::read(&desktop.other).unwrap(),
        b"new(); // caf\xE9\r\nkept();\r\n"
    );
    let kept = crate::local_history::versions(&desktop.folder.join("data"), &desktop.other);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].why, crate::local_history::Why::Replaced);
    assert_eq!(
        crate::local_history::contents(&kept[0].file).unwrap(),
        before
    );
    desktop.done();
}

#[gpui_kit::test]
fn formatting_uses_the_files_indentation_and_leaves_the_cursor_on_its_line(
    cx: &mut TestAppContext,
) {
    let mut desktop = desktop(cx, "format", b"old();\n");
    let (file, editor) = desktop.open();
    desktop.cx.update(|_, cx| {
        editor.update(cx, |editor, cx| editor.set_selected_range(3..4, cx));
        let language = file.read(cx).help().unwrap();
        language.update(cx, |language, cx| {
            language.format_now(
                Indent {
                    tabs: true,
                    width: 3,
                },
                cx,
            );
        });
    });
    let formatted = editor.clone();
    until(desktop.cx, move |cx| {
        cx.read(|cx| formatted.read(cx).value().starts_with("// tidy\nfn a()"))
    });
    desktop.cx.read(|cx| {
        let editor = editor.read(cx);
        assert_eq!(&editor.value()[editor.selected_range()], "a");
        assert_eq!(editor.selected_range(), 11..12);
    });
    let options = desktop
        .heard
        .lock()
        .unwrap()
        .iter()
        .find(|message| message["method"] == "textDocument/formatting")
        .map(|message| message["params"]["options"].clone())
        .unwrap();
    assert_eq!(options["tabSize"], 3);
    assert_eq!(options["insertSpaces"], false);
    desktop.done();
}

#[gpui_kit::test]
fn the_projects_prettier_formats_instead_of_the_language_server(cx: &mut TestAppContext) {
    if std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }
    let mut desktop = desktop_with(cx, "prettier", "main.ts", b"");
    let package = desktop.folder.join("node_modules").join("prettier");
    fs::create_dir_all(&package).unwrap();
    fs::write(
        package.join("index.js"),
        r#"
            exports.clearConfigCache = () => {};
            exports.resolveConfigFile = () => null;
            exports.resolveConfig = () => ({ parser: "made-up" });
            exports.getFileInfo = () => ({ ignored: false });
            exports.format = (text, { parser }) => {
                if (text.includes("broken")) throw new Error("Unexpected token (1:4)\nframe");
                return `// ${parser}\n${text}`;
            };
        "#,
    )
    .unwrap();
    fs::write(desktop.folder.join(".prettierrc"), "").unwrap();
    let (file, editor) = desktop.open();
    let language = desktop.cx.read(|cx| file.read(cx).help().unwrap());
    until(desktop.cx, |cx| {
        cx.read(|cx| language.read(cx).provide.document.borrow().links.len() == 2)
    });
    let format = |cx: &mut VisualTestContext| {
        let indent = Indent {
            tabs: true,
            width: 3,
        };
        language.update(cx, |language, cx| language.format_now(indent, cx));
    };
    let shows = |text: &'static str, cx: &mut VisualTestContext| {
        until(cx, |cx| {
            cx.read(|cx| editor.read(cx).value().starts_with(text))
        });
    };
    format(desktop.cx);
    shows("// made-up\nfn a() {}", desktop.cx);
    desktop.cx.update(|window, cx| {
        window.replace_root(cx, |window, cx| Root::new(file.clone(), window, cx));
        editor.update(cx, |editor, cx| editor.focus(window, cx));
    });
    desktop.cx.dispatch_action(input::Undo);
    shows("fn a() {}", desktop.cx);

    let hub = desktop.cx.read(|cx| desktop.desk.read(cx).hub.clone());
    hub.update(desktop.cx, |hub, cx| {
        hub.change_settings(|settings| settings.language.format_on_save = true, cx);
    });
    desktop.write(&editor, 3, "broken_");
    file.update(desktop.cx, |file, cx| file.save(cx));
    let main = desktop.main.clone();
    until(desktop.cx, |_| {
        fs::read_to_string(&main)
            .unwrap()
            .starts_with("fn broken_a() {}")
    });
    let problem =
        |cx: &mut VisualTestContext| language.read_with(cx, |this, _| this.unformatted.clone());
    assert_eq!(
        problem(desktop.cx).as_deref(),
        Some("Not formatted: Unexpected token (1:4)")
    );
    desktop.write(&editor, 0, " ");
    assert_eq!(problem(desktop.cx), None);
    desktop.done();
}

#[gpui_kit::test]
fn the_same_name_is_marked_and_its_only_implementation_opens(cx: &mut TestAppContext) {
    let mut desktop = desktop(cx, "marks", b"old();\n");
    let (file, editor) = desktop.open();
    let language = desktop.cx.read(|cx| file.read(cx).help().unwrap());
    let marked = |cx: &mut VisualTestContext| {
        cx.read(|cx| {
            let text = editor.read(cx).value();
            language
                .read(cx)
                .same
                .get_ranges(cx)
                .into_iter()
                .map(|range| text[range].to_owned())
                .collect::<Vec<_>>()
        })
    };
    let select = |range: std::ops::Range<usize>, cx: &mut VisualTestContext| {
        cx.update(|_, cx| editor.update(cx, |editor, cx| editor.set_selected_range(range, cx)));
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(300));
    };
    select(3..3, desktop.cx);
    until(desktop.cx, |cx| marked(cx) == ["a", "old"]);
    select(1..2, desktop.cx);
    until(desktop.cx, |cx| marked(cx).is_empty());
    let opened = Rc::new(RefCell::new(Vec::new()));
    let hub = desktop.cx.read(|cx| desktop.desk.read(cx).hub.clone());
    let _listening = desktop.cx.update(|_, cx| {
        let opened = opened.clone();
        cx.subscribe(&hub, move |_, event, _| {
            if let HubEvent::Open(open) = event
                && let Open::FileAt { line, column, .. } = open
            {
                opened.borrow_mut().push((*line, *column));
            }
        })
    });
    desktop.cx.update(|window, cx| {
        language.update(cx, |language, cx| {
            language.places(Kind::Implementations, "implementation", window, cx)
        });
    });
    until(desktop.cx, |_| *opened.borrow() == [(2, 8)]);
    desktop.done();
}

fn peeked(
    language: &Entity<Language>,
    cx: &mut VisualTestContext,
) -> Option<(usize, usize, SharedString, usize)> {
    cx.read(|cx| {
        let (peek, _) = language.read(cx).peek.as_ref()?;
        Some(peek.read(cx).shown(cx))
    })
}

#[gpui_kit::test]
fn peeking_shows_every_place_and_opens_the_chosen_one(cx: &mut TestAppContext) {
    let mut desktop = desktop(cx, "peek", b"old();\n");
    let (file, editor) = desktop.open();
    let language = desktop.show(&file);
    editor.update(desktop.cx, |editor, cx| {
        editor.set_selected_range(20..20, cx)
    });
    desktop.cx.dispatch_action(PeekReferences);
    let main = SharedString::from("fn a() {}\n/* 😀 */old();\n");
    until(desktop.cx, |cx| {
        peeked(&language, cx) == Some((0, 2, main.clone(), 20))
    });
    desktop.cx.simulate_keystrokes("down");
    assert_eq!(
        peeked(&language, desktop.cx),
        Some((1, 2, "old();\n".into(), 0))
    );
    let opened = Rc::new(RefCell::new(Vec::new()));
    let hub = desktop.cx.read(|cx| desktop.desk.read(cx).hub.clone());
    let _listening = desktop.cx.update(|_, cx| {
        let opened = opened.clone();
        cx.subscribe(&hub, move |_, event, _| {
            if let HubEvent::Open(open) = event
                && let Open::FileAt { path, line, .. } = open
            {
                opened.borrow_mut().push((path.clone(), *line));
            }
        })
    });
    desktop.cx.simulate_keystrokes("enter");
    assert_eq!(*opened.borrow(), [(desktop.other.clone(), 1)]);
    assert_eq!(peeked(&language, desktop.cx), None);
    desktop.cx.simulate_keystrokes("alt-f12");
    until(desktop.cx, |cx| {
        peeked(&language, cx) == Some((0, 1, "old();\n".into(), 0))
    });
    desktop.cx.simulate_keystrokes("escape x");
    assert_eq!(peeked(&language, desktop.cx), None);
    desktop.cx.read(|cx| {
        assert_eq!(editor.read(cx).value(), "fn a() {}\n/* 😀 */xold();\n");
    });
    desktop.done();
}

#[gpui_kit::test]
fn a_code_lens_stays_with_its_line_and_peeks_at_the_references(cx: &mut TestAppContext) {
    let mut desktop = desktop(cx, "lens", b"old();\n");
    let (file, editor) = desktop.open();
    let language = desktop.show(&file);
    let titles = |cx: &mut VisualTestContext| {
        cx.read(|cx| {
            let lenses = language.read(cx).lenses();
            lenses
                .map(|(_, line, title)| (line, title.to_owned()))
                .collect::<Vec<_>>()
        })
    };
    desktop.cx.executor().advance_clock(Duration::from_secs(2));
    desktop.told();
    let asked = |heard: &Value| heard["method"] == "textDocument/codeLens";
    assert!(!desktop.heard.lock().unwrap().iter().any(asked));
    desktop.cx.dispatch_action(ToggleCodeLens);
    until(desktop.cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        titles(cx) == [(0, "2 references".to_owned())]
    });
    desktop.write(&editor, 0, "// typed\n");
    assert_eq!(titles(desktop.cx), [(1, "2 references".to_owned())]);
    desktop.cx.update(|window, cx| {
        language.update(cx, |language, cx| language.follow_lens(0, window, cx));
    });
    until(desktop.cx, |cx| {
        peeked(&language, cx).is_some_and(|(at, places, ..)| (at, places) == (0, 2))
    });
    desktop.done();
}

#[gpui_kit::test]
fn imports_are_organised_before_formatting_and_saving(cx: &mut TestAppContext) {
    let mut desktop = desktop(cx, "imports", b"old();\n");
    let (file, editor) = desktop.open();
    let hub = desktop.cx.read(|cx| desktop.desk.read(cx).hub.clone());
    hub.update(desktop.cx, |hub, cx| {
        hub.change_settings(
            |settings| {
                settings.language.organise_on_save = true;
                settings.language.format_on_save = true;
            },
            cx,
        );
    });
    desktop.write(&editor, 3, "b");
    file.update(desktop.cx, |file, cx| file.save(cx));
    let main = desktop.main.clone();
    until(desktop.cx, |_| {
        fs::read_to_string(&main).unwrap() == "// tidy\nuse tidy;\nfn ba() {}\n/* 😀 */old();\n"
    });
    desktop.done();
}

#[gpui_kit::test]
fn a_file_closed_while_it_is_formatted_is_not_saved(cx: &mut TestAppContext) {
    let mut desktop = desktop(cx, "closed", b"old();\n");
    let (file, editor) = desktop.open();
    let hub = desktop.cx.read(|cx| desktop.desk.read(cx).hub.clone());
    hub.update(desktop.cx, |hub, cx| {
        hub.change_settings(|settings| settings.language.format_on_save = true, cx);
    });
    desktop.write(&editor, 3, "b");
    let main = desktop.main.clone();
    let before = fs::read_to_string(&main).unwrap();
    file.update(desktop.cx, |file, cx| {
        file.save_quietly(cx);
        assert!(file.is_saving());
        assert!(file.close(cx));
        assert!(!file.is_saving());
    });
    let heard = desktop.heard.clone();
    until(desktop.cx, |_| {
        let heard = heard.lock().unwrap();
        heard
            .iter()
            .any(|message| message["method"] == "textDocument/formatting")
    });
    thread::sleep(Duration::from_millis(100));
    desktop.cx.run_until_parked();
    assert_eq!(fs::read_to_string(&main).unwrap(), before);
    file.read_with(desktop.cx, |file, _| {
        assert_eq!((file.saves, file.unsaved), (0, false));
    });
    desktop.done();
}

#[gpui_kit::test]
fn an_answer_to_stopped_formatting_changes_nothing(cx: &mut TestAppContext) {
    let mut desktop = desktop(cx, "stopped", b"old();\n");
    let (file, editor) = desktop.open();
    let help = desktop.cx.read(|cx| file.read(cx).help().unwrap());
    for stops in [true, false] {
        let formatted = Rc::new(Cell::new(false));
        let done = formatted.clone();
        help.update(desktop.cx, |help, cx| {
            let formatting = help.format(Indent::detect(""), cx).unwrap();
            if stops {
                help.stop_formatting();
            }
            cx.spawn(async move |_, _| {
                formatting.await;
                done.set(true);
            })
            .detach();
        });
        until(desktop.cx, |_| formatted.get());
        let text = desktop.cx.read(|cx| editor.read(cx).value().to_string());
        assert_eq!(text.starts_with("// tidy"), !stops);
    }
    desktop.done();
}

#[gpui_kit::test]
fn a_server_needs_trust_and_one_that_keeps_stopping_stays_off(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let folder = std::env::temp_dir().join(format!("lattice-needs-trust-{}", std::process::id()));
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
        ..Settings::saved_by_hand()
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
        let view = cx.new(|cx| FileTab::new(desk, file.clone(), true, window, cx));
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
