use super::debugger::{Debugger, DebuggerEvent, Phase, Wanted};
use super::desk::{Desk, DeskEvent};
use super::kinds::file_icon;
use super::workspace::{
    DebugPause, DebugRestart, DebugStart, DebugStop, StepInto, StepOut, StepOver,
};
use super::{Hub, Open, heading, icon, log_lines, panel_header, row, tool};
use crate::debug::adapters::{for_file, kind, prepared};
use crate::debug::configs::{self, Choice, Place};
use crate::files;
use crate::log_text::Level;
use crate::theme::{MONO_FONT, ink};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, ElementExt, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::ops::Range;
use std::path::PathBuf;

const ROW: Pixels = px(24.);
const WIDE: Pixels = px(600.);

#[derive(Clone)]
pub enum Start {
    Usual,
    File,
    Chosen(Choice),
}

enum Row {
    Heading(&'static str),
    Note(&'static str),
    File(PathBuf),
    Choice(usize),
    Thread(i64, String),
    Frame(usize),
    Variable(super::debugger::Node),
    Breakpoint(PathBuf, usize),
}

pub struct DebugPanel {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    debugger: Entity<Debugger>,
    choices: Vec<Choice>,
    unread: Option<String>,
    file: Option<PathBuf>,
    rows: Vec<Row>,
    console: Entity<InputState>,
    said: UniformListScrollHandle,
    wide: bool,
    _reading: Option<Task<()>>,
    _subscriptions: [Subscription; 4],
}

impl EventEmitter<Start> for DebugPanel {}

impl DebugPanel {
    pub fn new(desk: Entity<Desk>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = desk.read(cx).hub.clone();
        let debugger = Debugger::of(&hub, cx);
        let console =
            cx.new(|cx| InputState::new(window, cx).placeholder("Evaluate an expression"));
        Self {
            _subscriptions: [
                cx.subscribe(&desk, |this, _, event, cx| {
                    if matches!(event, DeskEvent::FolderChanged) {
                        this.refresh(cx);
                    }
                }),
                cx.observe(&debugger, |_, _, cx| cx.notify()),
                cx.subscribe(&debugger, |this, _, event, _| {
                    if matches!(event, DebuggerEvent::Said) {
                        this.said.scroll_to_item(usize::MAX, ScrollStrategy::Bottom);
                    }
                }),
                cx.subscribe_in(&console, window, |this, console, event, window, cx| {
                    let expression = console.read(cx).value();
                    if matches!(event, InputEvent::PressEnter { .. })
                        && !expression.trim().is_empty()
                    {
                        this.debugger
                            .update(cx, |debugger, cx| debugger.run(&expression, cx));
                        console.update(cx, |console, cx| console.set_value("", window, cx));
                    }
                }),
            ],
            hub,
            desk,
            debugger,
            choices: Vec::new(),
            unread: None,
            file: None,
            rows: Vec::new(),
            console,
            said: UniformListScrollHandle::new(),
            wide: false,
            _reading: None,
        }
    }

    pub fn look_at(&mut self, file: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.file != file {
            self.file = file;
            cx.notify();
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.read(|_, _| {}, cx);
    }

    fn read(
        &mut self,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let folders = self.desk.read(cx).here();
        let reading = cx.background_spawn(async move {
            folders
                .iter()
                .map(|folder| configs::read(folder))
                .collect::<Result<Vec<_>, _>>()
        });
        self._reading = Some(cx.spawn(async move |this, cx| {
            let read = reading.await;
            this.update(cx, |this, cx| {
                (this.choices, this.unread) = match read {
                    Ok(choices) => (choices.concat(), None),
                    Err(problem) => (Vec::new(), Some(problem)),
                };
                then(this, cx);
                cx.notify();
            })
            .ok();
        }));
    }

    pub fn begin(&mut self, start: Start, place: Option<Place>, cx: &mut Context<Self>) {
        self.read(
            move |this, cx| {
                if let Err(problem) = this.pick(start, place, cx) {
                    this.debugger
                        .update(cx, |debugger, cx| debugger.fail(problem, None, cx));
                }
            },
            cx,
        );
    }

    fn pick(
        &mut self,
        start: Start,
        place: Option<Place>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let desk = self.desk.read(cx);
        let folder = place
            .as_ref()
            .and_then(|place| {
                desk.here()
                    .into_iter()
                    .filter(|folder| place.path.starts_with(folder))
                    .max_by_key(|folder| folder.components().count())
                    .or_else(|| place.path.parent().map(PathBuf::from))
            })
            .or_else(|| desk.folder.clone());
        let file = place.as_ref().and_then(|place| for_file(&place.path));
        let hub = self.hub.read(cx);
        let last = folder
            .as_ref()
            .and_then(|folder| hub.state.debugged.get(folder));
        let known = last.and_then(|name| {
            self.choices.iter().find(|choice| {
                Some(&choice.name) == name.as_ref() && Some(&choice.folder) == folder.as_ref()
            })
        });
        let start = match (start, known, self.choices.as_slice()) {
            (Start::Usual, Some(known), _) => Start::Chosen(known.clone()),
            (Start::Usual, None, choices)
                if file.is_some() && (choices.is_empty() || last == Some(&None)) =>
            {
                Start::File
            }
            (Start::Usual, None, [only]) if file.is_none() => Start::Chosen(only.clone()),
            (Start::Usual, None, []) => Start::File,
            (Start::Usual, None, _) => {
                return Err("Choose what to debug. F5 starts the same one next time.".to_owned());
            }
            (start, ..) => start,
        };
        let (name, folder, configuration) = match &start {
            Start::Chosen(choice) => {
                let resolved =
                    configs::resolve(&choice.raw, &choice.folder, &hub.paths.home, place.as_ref())
                        .map_err(|problem| format!("{} was not started. {problem}", choice.name))?;
                (choice.name.clone(), choice.folder.clone(), resolved)
            }
            Start::Usual | Start::File => {
                let (Some(folder), Some(file), Some(place)) = (folder, file, &place) else {
                    return Err(
                        "Open a Python, JavaScript or Go file, or add a configuration to .vscode/launch.json."
                            .to_owned(),
                    );
                };
                (files::name(&place.path), folder, file)
            }
        };
        let chosen = match start {
            Start::Chosen(choice) => Some(choice.name),
            Start::Usual | Start::File => None,
        };
        self.hub.update(cx, |hub, cx| {
            hub.state.debugged.insert(folder.clone(), chosen);
            hub.save_state(cx);
        });
        self.debugger.update(cx, |debugger, cx| {
            debugger.start(
                Wanted {
                    name,
                    configuration: prepared(configuration, &folder),
                    folder,
                },
                cx,
            );
        });
        Ok(())
    }

    fn arrange(&self, cx: &App) -> Vec<Row> {
        let debugger = self.debugger.read(cx);
        let mut rows = Vec::new();
        if let Some(session) = &debugger.session {
            rows.push(Row::Heading("Call stack"));
            let frames = (0..session.frames.len()).map(Row::Frame);
            if session.frames.is_empty() {
                rows.push(Row::Note(
                    "Pause the program or reach a breakpoint to look inside.",
                ));
            } else if session.threads.len() < 2 {
                rows.extend(frames);
            } else {
                let mut frames = Some(frames);
                for (id, name) in &session.threads {
                    rows.push(Row::Thread(*id, name.clone()));
                    if *id == session.thread {
                        rows.extend(frames.take().into_iter().flatten());
                    }
                }
            }
            let tree = debugger.tree();
            if !tree.is_empty() {
                rows.push(Row::Heading("Variables"));
                rows.extend(tree.into_iter().map(Row::Variable));
            }
        } else {
            rows.push(Row::Heading("Start"));
            let file = self.file.clone().filter(|file| for_file(file).is_some());
            if file.is_none() && self.choices.is_empty() {
                rows.push(Row::Note("Open a Python, JavaScript or Go file."));
                rows.push(Row::Note("Or add a configuration to .vscode/launch.json."));
            }
            rows.extend(file.map(Row::File));
            rows.extend((0..self.choices.len()).map(Row::Choice));
        }
        rows.push(Row::Heading("Breakpoints"));
        let folders = self.desk.read(cx).here();
        let before = rows.len();
        for (path, lines) in &self.hub.read(cx).state.breakpoints {
            if Some(path) == self.file.as_ref()
                || folders.iter().any(|folder| path.starts_with(folder))
            {
                rows.extend((0..lines.len()).map(|at| Row::Breakpoint(path.clone(), at)));
            }
        }
        if rows.len() == before {
            rows.push(Row::Note(
                "Click left of a line number, or press F9 on a line.",
            ));
        }
        rows
    }

    fn line(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let debugger = self.debugger.read(cx);
        let code = |text: SharedString| {
            div()
                .truncate()
                .font_family(MONO_FONT)
                .text_size(px(12.))
                .child(text)
        };
        let aside = |text: String| {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(11.))
                .text_color(ink.muted)
                .child(text)
        };
        let entry = |selected: bool| {
            row(("debug", index), selected, cx)
                .h(ROW)
                .cursor_pointer()
                .text_size(px(12.5))
        };
        match &self.rows[index] {
            Row::Heading(text) => h_flex()
                .h(ROW)
                .px_3()
                .child(heading(*text, cx))
                .into_any_element(),
            Row::Note(text) => {
                let text = *text;
                h_flex()
                    .h(ROW)
                    .w_full()
                    .px_3()
                    .child(aside(text.to_owned()))
                    .id(("debug", index))
                    .tooltip(move |window, cx| Tooltip::new(text).build(window, cx))
                    .into_any_element()
            }
            Row::File(path) => entry(false)
                .child(icon(file_icon(&files::name(path)), 13.))
                .child(div().truncate().child(files::name(path)))
                .child(aside("This file".to_owned()))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(Start::File)))
                .into_any_element(),
            Row::Choice(at) => {
                let choice = self.choices[*at].clone();
                entry(false)
                    .child(icon(IconName::Play, 13.).text_color(ink.muted))
                    .child(div().truncate().child(choice.name.clone()))
                    .child(aside(kind(&choice.raw).to_owned()))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(Start::Chosen(choice.clone()));
                    }))
                    .into_any_element()
            }
            Row::Thread(id, name) => {
                let id = *id;
                entry(false)
                    .child(icon(IconName::Layers, 13.).text_color(ink.muted))
                    .child(div().truncate().child(name.clone()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.debugger
                            .update(cx, |debugger, cx| debugger.look(Some(id), cx));
                    }))
                    .into_any_element()
            }
            Row::Frame(at) => {
                let Some(session) = &debugger.session else {
                    return div().into_any_element();
                };
                let (at, frame) = (*at, &session.frames[*at]);
                let place = frame.path.as_ref().map_or_else(String::new, |path| {
                    format!("{}:{}", files::name(path), frame.line)
                });
                entry(at == session.frame)
                    .pl_6()
                    .child(code(frame.name.clone().into()).max_w(relative(0.6)))
                    .child(aside(place))
                    .when(frame.path.is_none(), |this| this.text_color(ink.muted))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.debugger
                            .update(cx, |debugger, cx| debugger.show_frame(at, cx));
                    }))
                    .into_any_element()
            }
            Row::Variable(node) => {
                let (key, variable) = (node.key.clone(), &node.variable);
                let about = SharedString::from(if variable.kind.is_empty() {
                    variable.value.clone()
                } else {
                    format!("{}: {}", variable.kind, variable.value)
                });
                entry(false)
                    .pl(px(12. + 12. * node.depth as f32))
                    .gap_1()
                    .child(
                        div()
                            .w(px(14.))
                            .flex_shrink_0()
                            .when(variable.reference > 0, |this| {
                                this.child(
                                    icon(
                                        if node.open {
                                            IconName::ChevronDown
                                        } else {
                                            IconName::ChevronRight
                                        },
                                        12.,
                                    )
                                    .text_color(ink.muted),
                                )
                            }),
                    )
                    .child(
                        code(variable.name.clone().into())
                            .flex_shrink_0()
                            .max_w(relative(0.5)),
                    )
                    .child(
                        code(variable.value.clone().into())
                            .flex_1()
                            .min_w_0()
                            .text_color(ink.muted),
                    )
                    .when(!about.is_empty(), |this| {
                        this.tooltip(move |window, cx| {
                            Tooltip::new(about.clone()).build(window, cx)
                        })
                    })
                    .when(variable.reference > 0, |this| {
                        this.on_click(cx.listener(move |this, _, _, cx| {
                            this.debugger
                                .update(cx, |debugger, cx| debugger.fold(&key, cx));
                        }))
                    })
                    .into_any_element()
            }
            Row::Breakpoint(path, at) => {
                let Some(breakpoint) = debugger.breakpoints(path, cx).get(*at) else {
                    return div().into_any_element();
                };
                let (verified, message) = debugger.verdict(path, *at);
                let message = message.map(|message| SharedString::from(message.to_owned()));
                let (line, opened, removed) = (breakpoint.line, path.clone(), path.clone());
                let mark = if verified {
                    div().size(px(8.)).bg(ink.danger)
                } else {
                    div().size(px(8.)).border_1().border_color(ink.muted)
                };
                entry(false)
                    .child(
                        div()
                            .size(px(14.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(mark.rounded_full()),
                    )
                    .child(
                        div()
                            .truncate()
                            .child(format!("{}:{}", files::name(path), line + 1)),
                    )
                    .child(
                        code(breakpoint.condition.clone().unwrap_or_default().into())
                            .flex_1()
                            .min_w_0()
                            .text_color(ink.muted),
                    )
                    .child(
                        tool(("remove", index), IconName::X, "Remove it").on_click(cx.listener(
                            move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.debugger.update(cx, |debugger, cx| {
                                    debugger.toggle(&removed, line, cx);
                                });
                            },
                        )),
                    )
                    .when_some(message, |this, message| {
                        this.tooltip(move |window, cx| {
                            Tooltip::new(message.clone()).build(window, cx)
                        })
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let open = Open::FileAt {
                            path: opened.clone(),
                            line: line as u32 + 1,
                            column: 1,
                        };
                        this.hub.update(cx, |hub, cx| hub.open(open, cx));
                    }))
                    .into_any_element()
            }
        }
    }

    fn tools(&self, cx: &App) -> Div {
        let send = |button: Button, action: Box<dyn Action>| {
            button.on_click(move |_, window, cx| {
                window.dispatch_action(action.boxed_clone(), cx);
            })
        };
        let Some(session) = &self.debugger.read(cx).session else {
            return h_flex().child(send(
                tool("start", IconName::Play, "Start debugging"),
                Box::new(DebugStart),
            ));
        };
        let paused = session.phase == Phase::Paused;
        h_flex()
            .child(if paused {
                send(
                    tool("continue", IconName::Play, "Continue"),
                    Box::new(DebugStart),
                )
            } else {
                send(
                    tool("pause", IconName::CirclePause, "Pause")
                        .disabled(session.phase == Phase::Starting),
                    Box::new(DebugPause),
                )
            })
            .child(send(
                tool("over", IconName::RedoDot, "Step over").disabled(!paused),
                Box::new(StepOver),
            ))
            .child(send(
                tool("into", IconName::ArrowDownToDot, "Step into").disabled(!paused),
                Box::new(StepInto),
            ))
            .child(send(
                tool("out", IconName::ArrowUpFromDot, "Step out").disabled(!paused),
                Box::new(StepOut),
            ))
            .child(send(
                tool("restart", IconName::RotateCcw, "Restart"),
                Box::new(DebugRestart),
            ))
            .child(send(
                tool("stop", IconName::Square, "Stop"),
                Box::new(DebugStop),
            ))
    }

    fn strip(&self, cx: &App) -> Div {
        h_flex()
            .px_3()
            .py_2()
            .gap_2()
            .flex_shrink_0()
            .bg(ink(cx).raised)
            .text_size(px(12.))
    }

    fn state(&self, cx: &mut Context<Self>) -> Vec<Div> {
        let ink = ink(cx);
        let debugger = self.debugger.read(cx);
        let mut strips = Vec::new();
        if let Some(wanted) = &debugger.asking {
            let answer = |label: &'static str, trusted: bool| {
                Button::new(label)
                    .xsmall()
                    .label(label)
                    .when(trusted, ButtonVariants::primary)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.debugger
                            .update(cx, |debugger, cx| debugger.trust(trusted, cx));
                    }))
            };
            strips.push(
                self.strip(cx)
                    .flex_wrap()
                    .child(icon(IconName::TriangleAlert, 13.).text_color(ink.warning))
                    .child(div().flex_1().min_w(px(180.)).child(format!(
                        "Debugging {} runs programs from the folder {}. Do you trust it?",
                        wanted.name,
                        files::name(&wanted.folder)
                    )))
                    .child(answer("Trust this folder", true))
                    .child(answer("Not now", false)),
            );
        }
        let problem = debugger
            .problem
            .clone()
            .or_else(|| Some((self.unread.clone()?, None)));
        if let Some((problem, install)) = problem {
            strips.push(
                self.strip(cx)
                    .flex_wrap()
                    .child(icon(IconName::TriangleAlert, 13.).text_color(ink.warning))
                    .child(div().flex_1().min_w(px(180.)).child(problem))
                    .when_some(install, |this, install| {
                        this.child(
                            Button::new("copy-install")
                                .xsmall()
                                .label("Copy how to get it")
                                .tooltip(install)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        install.to_owned(),
                                    ));
                                    this.hub.update(cx, |hub, cx| {
                                        hub.say(format!("Copied: {install}"), cx);
                                    });
                                })),
                        )
                    }),
            );
        }
        if let Some(session) = &debugger.session {
            let name = &session.wanted.name;
            let (mark, color, said) = match session.phase {
                Phase::Starting => (
                    IconName::LoaderCircle,
                    ink.muted,
                    format!("Starting {name}"),
                ),
                Phase::Running => (IconName::Bug, ink.positive, format!("{name} is running")),
                Phase::Paused => (
                    IconName::CirclePause,
                    ink.warning,
                    format!("Paused: {}", session.why),
                ),
            };
            strips.push(
                self.strip(cx)
                    .child(icon(mark, 13.).text_color(color))
                    .child(div().flex_1().min_w_0().truncate().child(said)),
            );
        }
        strips
    }
}

impl Render for DebugPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.rows = self.arrange(cx);
        let ink = ink(cx);
        let debugger = self.debugger.read(cx);
        let going = debugger.session.is_some();
        let lines = debugger.output.matching("", Level::Plain, |_| false);
        let rows = uniform_list(
            "debug-rows",
            self.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                range.map(|index| this.line(index, cx)).collect()
            }),
        )
        .flex_1()
        .min_h_0()
        .min_w_0();
        let output = (going || !lines.is_empty()).then(|| {
            v_flex()
                .min_h_0()
                .min_w_0()
                .border_color(ink.outline)
                .map(|this| {
                    if self.wide {
                        this.flex_1().h_full().border_l_1()
                    } else {
                        this.h(relative(0.42)).border_t_1()
                    }
                })
                .child(div().flex_1().min_h_0().when(!lines.is_empty(), |this| {
                    this.child(log_lines::list("debug-said", lines, false, &self.said, cx))
                }))
                .when(going, |this| {
                    this.child(
                        div().p_2().font_family(MONO_FONT).child(
                            Input::new(&self.console)
                                .small()
                                .prefix(icon(IconName::ChevronRight, 13.).text_color(ink.muted)),
                        ),
                    )
                })
        });
        let this = cx.entity();
        let tools = self.tools(cx);
        v_flex()
            .size_full()
            .key_context("Debug")
            .on_prepaint(move |bounds, _, cx| {
                let wide = bounds.size.width >= WIDE;
                if this.read(cx).wide != wide {
                    let this = this.clone();
                    cx.defer(move |cx| {
                        this.update(cx, |this, cx| {
                            this.wide = wide;
                            cx.notify();
                        });
                    });
                }
            })
            .child(panel_header("Debug", tools, cx))
            .children(self.state(cx))
            .child(
                if self.wide {
                    h_flex().items_stretch()
                } else {
                    v_flex()
                }
                .flex_1()
                .min_h_0()
                .child(rows)
                .children(output),
            )
    }
}
