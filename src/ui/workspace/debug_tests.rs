use super::file_tests::{close, open, project, shown, until};
use super::*;
use crate::debug::Breakpoint;
use crate::debug::client::tests::{Adapter, connected};
use crate::ui::debugger::Wanted;
use gpui_kit::{TestAppContext, VisualTestContext};
use serde_json::{Value, json};
use std::fs;
use std::prelude::v1::test;
use std::sync::{Arc, Mutex};
use std::thread;

type Heard = Arc<Mutex<Vec<Value>>>;

fn answer_as_an_adapter(mut adapter: Adapter, program: PathBuf, heard: Heard) {
    thread::spawn(move || {
        let mut launch = Value::Null;
        let mut line = 3;
        while let Some(request) = adapter.hear() {
            heard.lock().unwrap().push(request.clone());
            let stopped = |reason: &str| json!({ "reason": reason, "threadId": 7 });
            match request["command"].as_str().unwrap() {
                "initialize" => adapter.answer(
                    &request,
                    json!({ "supportsConfigurationDoneRequest": true, "supportsEvaluateForHovers": true }),
                ),
                "launch" => {
                    launch = request;
                    adapter.tell("initialized", Value::Null);
                }
                "setBreakpoints" => {
                    let placed = request["arguments"]["breakpoints"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|asked| json!({ "id": asked["line"], "verified": asked["line"] == 3 }))
                        .collect::<Vec<_>>();
                    adapter.answer(&request, json!({ "breakpoints": placed }));
                }
                "configurationDone" => {
                    adapter.answer(&request, Value::Null);
                    adapter.answer(&launch, Value::Null);
                    adapter.tell("output", json!({ "category": "stdout", "output": "hello\n" }));
                    adapter.tell("stopped", stopped("breakpoint"));
                }
                "next" => {
                    line += 1;
                    adapter.answer(&request, Value::Null);
                    adapter.tell("stopped", stopped("step"));
                }
                "threads" => adapter.answer(
                    &request,
                    json!({ "threads": [{ "id": 7, "name": "main" }] }),
                ),
                "stackTrace" => adapter.answer(
                    &request,
                    json!({ "stackFrames": [
                        { "id": 1, "name": "inside the library", "line": 1 },
                        { "id": 2, "name": "work", "line": line, "source": { "path": program } },
                    ] }),
                ),
                "scopes" => adapter.answer(
                    &request,
                    json!({ "scopes": [
                        { "name": "Locals", "presentationHint": "locals", "variablesReference": 10 },
                        { "name": "Registers", "presentationHint": "registers", "variablesReference": 12 },
                    ] }),
                ),
                "variables" => {
                    let inside = match request["arguments"]["variablesReference"].as_i64() {
                        Some(10) => json!([
                            { "name": "items", "value": "[1]", "type": "list", "variablesReference": 11 },
                            { "name": "count", "value": "1", "type": "int", "variablesReference": 0 },
                        ]),
                        _ => json!([{ "name": "0", "value": "1", "variablesReference": 0 }]),
                    };
                    adapter.answer(&request, json!({ "variables": inside }));
                }
                "evaluate" if request["arguments"]["expression"] == "count" => {
                    adapter.answer(&request, json!({ "result": "1" }));
                }
                "evaluate" => adapter.say(json!({ "type": "response", "success": false,
                    "request_seq": request["seq"], "message": "no such name" })),
                _ => adapter.answer(&request, Value::Null),
            }
        }
    });
}

fn debugger(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<Debugger> {
    workspace.update(cx, |this, cx| Debugger::of(&this.hub, cx))
}

fn show(workspace: &Entity<Workspace>, path: &Path, cx: &mut VisualTestContext) {
    workspace.update(cx, |this, cx| {
        this.hub.update(cx, |hub, cx| {
            hub.open(
                Open::FileAt {
                    path: path.to_owned(),
                    line: 2,
                    column: 1,
                },
                cx,
            );
        });
    });
    until(cx, |cx| shown(workspace, cx).as_deref() == Some(path));
    until(cx, |cx| {
        workspace.read_with(cx, |this, cx| {
            let Some(View::File(view)) = this.active().and_then(|id| this.view(id)) else {
                return false;
            };
            view.read(cx).cursor(cx) == Some((2, 1))
        })
    });
}

#[gpui_kit::test]
fn a_program_pauses_steps_shows_its_variables_and_stops_from_the_keyboard(cx: &mut TestAppContext) {
    let root = project("debugging");
    let program = root.join("work.py");
    fs::write(&program, "one\ntwo\nthree\nfour\ncount\n").unwrap();
    let (workspace, cx) = open(&root, cx);
    let debugger = debugger(&workspace, cx);
    let known = |cx: &mut VisualTestContext| {
        debugger.read_with(cx, |debugger, cx| {
            debugger.breakpoints(&program, cx).to_vec()
        })
    };
    let at = |line: usize, condition: Option<&str>| Breakpoint {
        line,
        condition: condition.map(str::to_owned),
    };
    show(&workspace, &program, cx);
    cx.simulate_keystrokes("f9");
    assert_eq!(known(cx), [at(1, None)]);
    cx.simulate_keystrokes("down down shift-f9");
    cx.run_until_parked();
    cx.simulate_input("count > 0");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(known(cx), [at(1, None), at(3, Some("count > 0"))]);
    cx.simulate_keystrokes("up up home enter ctrl-s");
    until(cx, |_| {
        fs::read_to_string(&program).unwrap() == "one\n\ntwo\nthree\nfour\ncount\n"
    });
    assert_eq!(known(cx), [at(2, None), at(4, Some("count > 0"))]);

    let heard = Heard::default();
    let (connection, adapter, events) = connected();
    answer_as_an_adapter(adapter, program.clone(), heard.clone());
    let wanted = Wanted {
        name: "work.py".to_owned(),
        folder: root.clone(),
        configuration: json!({ "type": "debugpy", "request": "launch", "program": program }),
    };
    debugger.update(cx, |debugger, cx| {
        debugger.adopt(wanted, connection, events, cx);
    });
    let line = |cx: &mut VisualTestContext| {
        debugger.read_with(cx, |debugger, _| {
            debugger.paused_at().map(|frame| frame.line)
        })
    };
    let names = |cx: &mut VisualTestContext| {
        debugger.read_with(cx, |debugger, _| {
            debugger
                .tree()
                .into_iter()
                .map(|node| (node.depth, node.variable.name))
                .collect::<Vec<_>>()
        })
    };
    let named = |names: &[(usize, &str)]| {
        names
            .iter()
            .map(|(depth, name)| (*depth, (*name).to_owned()))
            .collect::<Vec<_>>()
    };
    let closed = named(&[(0, "Locals"), (1, "items"), (1, "count"), (0, "Registers")]);
    until(cx, |cx| line(cx) == Some(3) && names(cx) == closed);
    let asked = |command: &str| {
        heard
            .lock()
            .unwrap()
            .iter()
            .filter(|request| request["command"] == command)
            .map(|request| request["arguments"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        asked("setBreakpoints")[0]["breakpoints"],
        json!([{ "line": 3 }, { "line": 5, "condition": "count > 0" }])
    );
    debugger.read_with(cx, |debugger, _| {
        assert!(debugger.verdict(&program, 0).0 && !debugger.verdict(&program, 1).0);
    });

    debugger.update(cx, |debugger, cx| debugger.fold("Locals\nitems", cx));
    let opened = named(&[
        (0, "Locals"),
        (1, "items"),
        (2, "0"),
        (1, "count"),
        (0, "Registers"),
    ]);
    until(cx, |cx| names(cx) == opened);
    cx.simulate_keystrokes("f10");
    until(cx, |cx| line(cx) == Some(4) && names(cx) == opened);
    assert_eq!(asked("next"), [json!({ "threadId": 7 })]);

    let text = fs::read_to_string(&program).unwrap();
    let hovered = debugger.read_with(cx, |debugger, cx| {
        assert_eq!(
            debugger.paused_line(&program, cx).map(|(line, _)| line),
            Some(3)
        );
        assert!(
            debugger
                .explain(&root.join("beta.txt"), &text, text.len() - 2)
                .is_none()
        );
        debugger.explain(&program, &text, text.len() - 2)
    });
    assert_eq!(hovered.map(|(name, _)| name), Some("count".to_owned()));
    debugger.update(cx, |debugger, cx| {
        debugger.run("count", cx);
        debugger.run("other", cx);
    });
    let said = |cx: &mut VisualTestContext| {
        debugger.read_with(cx, |debugger, _| {
            debugger
                .output
                .lines
                .iter()
                .map(|line| line.text.clone())
                .collect::<Vec<_>>()
        })
    };
    until(cx, |cx| {
        said(cx) == ["hello", "> count", "> other", "1", "no such name"]
    });
    assert_eq!(asked("evaluate")[1]["frameId"], 2);

    cx.simulate_keystrokes("shift-f5");
    until(cx, |_| {
        asked("disconnect") == [json!({ "terminateDebuggee": true })]
    });
    debugger.read_with(cx, |debugger, _| {
        assert!(debugger.session.is_none() && debugger.verdict(&program, 1).0);
    });
    drop(debugger);
    close(root, workspace, cx);
}

#[gpui_kit::test]
fn a_folder_is_asked_about_first_and_what_cannot_start_says_why(cx: &mut TestAppContext) {
    let root = project("debugging-asks");
    let program = root.join("work.py");
    fs::write(&program, "one\ntwo\n").unwrap();
    let (workspace, cx) = open(&root, cx);
    let debugger = debugger(&workspace, cx);
    show(&workspace, &program, cx);
    cx.simulate_keystrokes("f5");
    until(cx, |cx| {
        debugger.read_with(cx, |debugger, _| debugger.asking.is_some())
    });
    debugger.update(cx, |debugger, cx| {
        assert!(debugger.session.is_none());
        debugger.trust(false, cx);
        assert!(debugger.asking.is_none() && debugger.session.is_none());
    });

    fs::create_dir(root.join(".vscode")).unwrap();
    let choose = |configuration: Value, cx: &mut VisualTestContext| {
        fs::write(
            root.join(".vscode").join("launch.json"),
            json!({ "configurations": [configuration] }).to_string(),
        )
        .unwrap();
        workspace.update(cx, |this, cx| {
            this.debugging
                .update(cx, |panel, cx| panel.begin(Start::Usual, None, cx));
        });
    };
    let problem = |cx: &mut VisualTestContext| {
        debugger.read_with(cx, |debugger, _| {
            debugger
                .problem
                .as_ref()
                .map(|(problem, _)| problem.clone())
                .unwrap_or_default()
        })
    };
    choose(
        json!({ "name": "Pick", "type": "made-up", "program": "${command:pick}" }),
        cx,
    );
    until(cx, |cx| {
        problem(cx)
            == "Pick was not started. It uses ${command:pick}, which Lattice does not support."
    });
    choose(json!({ "name": "Own", "type": "made-up" }), cx);
    until(cx, |cx| {
        debugger.read_with(cx, |debugger, _| debugger.asking.is_some())
    });
    debugger.update(cx, |debugger, cx| debugger.trust(true, cx));
    until(cx, |cx| {
        problem(cx).contains("no debugger of the type \"made-up\"")
    });
    workspace.read_with(cx, |this, cx| {
        let settings = &this.hub.read(cx).settings;
        assert_eq!(settings.language.trusts(&root), Some(true));
        let state = &this.hub.read(cx).state;
        assert_eq!(state.debugged[&root], Some("Own".to_owned()));
    });
    debugger.read_with(cx, |debugger, _| {
        assert!(debugger.session.is_none());
    });
    drop(debugger);
    close(root, workspace, cx);
}
