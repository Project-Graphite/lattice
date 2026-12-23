mod activity;
mod confirm;
mod infra;
mod services;
mod tools;

use super::services::ServicesPanel;
use super::{Hub, Open, empty, icon, segments, tool};
use crate::devsuite::{self, Action};
use crate::frame::Frame;
use crate::log_text::{Level, LogText};
use crate::terminal::{Launch, Terminal, TerminalEvent};
use crate::theme::{DISPLAY_FONT, Ink, ink};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{Disableable, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::time::Duration;

const TICK: Duration = Duration::from_secs(1);
const WIDE: f32 = 1040.;

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Services,
    Infrastructure,
    Logs,
    Activity,
    Settings,
    Tools,
}

struct Runner {
    title: String,
    terminal: Entity<Terminal>,
    _events: Subscription,
}

pub struct SuitePage {
    hub: Entity<Hub>,
    panel: Entity<ServicesPanel>,
    suite_folder: Option<PathBuf>,
    section: Section,
    open: Option<String>,
    chosen: Option<BTreeSet<String>>,
    worktrees: Option<(String, Vec<devsuite::Worktree>)>,
    metrics: HashMap<String, devsuite::Usage>,
    fields: HashMap<String, (Entity<InputState>, Subscription)>,
    built: HashMap<String, (bool, Option<String>)>,
    logs: LogText,
    read_to: HashMap<String, u64>,
    started: HashMap<String, Option<String>>,
    hidden: BTreeSet<String>,
    level: Level,
    log_scroll: UniformListScrollHandle,
    followed: Option<activity::Followed>,
    files: Vec<PathBuf>,
    tests: bool,
    runner: Option<Runner>,
    _ticking: Option<Task<()>>,
    _observation: Subscription,
}

pub fn chip(text: impl Into<SharedString>, color: Hsla, ink: &Ink) -> Div {
    div()
        .flex_shrink_0()
        .px(px(7.))
        .py(px(1.))
        .rounded_full()
        .bg(ink.raised)
        .text_size(px(11.))
        .text_color(color)
        .child(text.into())
}

pub fn action(id: impl Into<ElementId>, label: &'static str, glyph: IconName) -> Button {
    Button::new(id)
        .outline()
        .small()
        .icon(icon(glyph, 13.))
        .label(label)
}

impl SuitePage {
    pub fn new(hub: Entity<Hub>, panel: Entity<ServicesPanel>, cx: &mut Context<Self>) -> Self {
        Self {
            _observation: cx.observe(&panel, |this: &mut Self, _, cx| {
                this.follow_folder(cx);
                cx.notify();
            }),
            suite_folder: panel.read(cx).folder.clone(),
            hub,
            panel,
            section: Section::Services,
            open: None,
            chosen: None,
            worktrees: None,
            metrics: HashMap::new(),
            fields: HashMap::new(),
            built: HashMap::new(),
            logs: LogText::default(),
            read_to: HashMap::new(),
            started: HashMap::new(),
            hidden: BTreeSet::new(),
            level: Level::Plain,
            log_scroll: UniformListScrollHandle::new(),
            followed: None,
            files: Vec::new(),
            tests: false,
            runner: None,
            _ticking: None,
        }
    }

    pub fn is_busy(&self, cx: &App) -> bool {
        self.runner
            .as_ref()
            .is_some_and(|runner| runner.terminal.read(cx).exit_code().is_none())
    }

    pub fn show(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !shown {
            self._ticking = None;
            return;
        }
        if self._ticking.is_some() {
            return;
        }
        self.list_files(cx);
        self._ticking = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                let Ok(tick) = this.update_in(cx, |this, window, cx| {
                    if Frame::of(window).is_some_and(Frame::is_out_of_sight) {
                        Task::ready(())
                    } else {
                        this.tick(window.is_window_active(), cx)
                    }
                }) else {
                    break;
                };
                tick.await;
                cx.background_executor().timer(TICK).await;
            }
        }));
    }

    fn tick(&mut self, active: bool, cx: &mut Context<Self>) -> Task<()> {
        match self.section {
            Section::Services if active => self.measure(cx),
            Section::Logs => self.follow_logs(cx),
            Section::Activity => self.follow_output(cx),
            _ => Task::ready(()),
        }
    }

    fn folder(&self, cx: &App) -> Option<PathBuf> {
        self.panel.read(cx).folder.clone()
    }

    fn follow_folder(&mut self, cx: &mut Context<Self>) {
        let folder = self.folder(cx);
        if self.suite_folder == folder {
            return;
        }
        self.suite_folder = folder;
        self.open = None;
        self.chosen = None;
        self.worktrees = None;
        self.metrics.clear();
        self.fields.clear();
        self.built.clear();
        self.logs = LogText::default();
        self.read_to.clear();
        self.started.clear();
        self.hidden.clear();
        self.followed = None;
        self.files.clear();
        self.tests = false;
        self._ticking = None;
    }

    fn list_files(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.folder(cx) else {
            return;
        };
        let listing = cx.background_spawn(async move {
            (
                devsuite::env_files(&folder),
                folder.join("tests").join("run.ps1").is_file(),
            )
        });
        cx.spawn(async move |this, cx| {
            let (files, tests) = listing.await;
            this.update(cx, |this, cx| {
                this.files = files;
                this.tests = tests;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn go(&mut self, section: Section, cx: &mut Context<Self>) {
        self.section = section;
        self._ticking = None;
        cx.notify();
    }

    fn change(
        &mut self,
        work: impl FnOnce(&std::path::Path) -> Result<(), String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.panel.update(cx, |panel, cx| panel.change(work, cx));
    }

    fn act(&mut self, verb: Action, names: Vec<String>, cx: &mut Context<Self>) {
        self.panel
            .update(cx, |panel, cx| panel.act(verb, names, cx));
    }

    fn everything(&mut self, verb: Action, cx: &mut Context<Self>) {
        self.panel
            .update(cx, |panel, cx| panel.everything(verb, cx));
    }

    fn open(&mut self, open: Open, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| hub.open(open, cx));
    }

    fn run(&mut self, script: &'static str, args: Vec<String>, cx: &mut Context<Self>) {
        if self.is_busy(cx) {
            self.hub.update(cx, |hub, cx| {
                hub.fail("A command is still running here. Close it first", cx);
            });
            return;
        }
        let Some(folder) = self.folder(cx) else {
            return;
        };
        let title = args.join(" ");
        let (program, args) = devsuite::command_line(
            &folder,
            script,
            &args.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        let launch = Launch {
            program,
            args,
            cwd: Some(folder),
            env: HashMap::from([("DEV_ENV_ACTIVITY_SOURCE".to_owned(), "lattice".to_owned())]),
            image_paste: b"",
        };
        let size = self.hub.read(cx).settings.terminal_font_size;
        match Terminal::open(launch, size, cx) {
            Ok(terminal) => {
                let events = cx.subscribe(&terminal, |this, _, event, cx| {
                    if let TerminalEvent::OpenUrl(url) = event {
                        this.open(Open::Web(url.clone()), cx);
                    }
                    cx.notify();
                });
                self.runner = Some(Runner {
                    title: if title.is_empty() {
                        "Tests".to_owned()
                    } else {
                        title
                    },
                    terminal,
                    _events: events,
                });
            }
            Err(error) => self.hub.update(cx, |hub, cx| {
                hub.fail(format!("The command could not start: {error}"), cx);
            }),
        }
        cx.notify();
    }

    fn close_runner(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_busy(cx) {
            self.runner = None;
            cx.notify();
            return;
        }
        let this = cx.entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let this = this.clone();
            dialog
                .title("Stop this command?")
                .description("It is still running. Closing stops it.")
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    this.update(cx, |this, cx| {
                        this.runner = None;
                        cx.notify();
                    });
                    true
                })
        });
        cx.notify();
    }

    fn field(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        make: impl FnOnce(&mut Window, &mut Context<InputState>) -> InputState,
    ) -> Entity<InputState> {
        if let Some((field, _)) = self.fields.get(key) {
            return field.clone();
        }
        let field = cx.new(|cx| make(window, cx));
        let id = key.to_owned();
        let events = cx.subscribe_in(
            &field,
            window,
            move |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.entered(&id, window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            },
        );
        self.fields.insert(key.to_owned(), (field.clone(), events));
        field
    }

    fn entered(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(name) = key.strip_prefix("command:") {
            self.run_command(name.to_owned(), window, cx);
        } else if let Some(name) = key.strip_prefix("env:") {
            self.save_key(name.to_owned(), window, cx);
        }
    }

    fn typed(&self, key: &str, cx: &App) -> String {
        self.fields
            .get(key)
            .map(|(field, _)| field.read(cx).value().trim().to_owned())
            .unwrap_or_default()
    }

    fn banner(&self, text: impl Into<SharedString>, color: Hsla, ink: &Ink) -> Div {
        h_flex()
            .w_full()
            .px_3()
            .py_2()
            .gap_3()
            .rounded(px(10.))
            .border_1()
            .border_color(ink.outline)
            .bg(ink.surface)
            .text_size(px(12.5))
            .child(div().size(px(7.)).flex_shrink_0().rounded_full().bg(color))
            .child(div().flex_1().min_w_0().child(text.into()))
    }

    fn banners(&mut self, ink: &Ink, cx: &mut Context<Self>) -> Vec<Div> {
        let panel = self.panel.read(cx);
        let suite = &panel.suite;
        let starting = panel.starting_console();
        let mut banners = Vec::new();
        if suite.console.is_none() {
            banners.push(
                self.banner(
                    suite.problem.clone().unwrap_or_else(|| {
                        "Its console is not running. Start it for settings, worktrees, fixes and activity."
                            .to_owned()
                    }),
                    ink.warning,
                    ink,
                )
                .child(
                    action("start-console", "Start its console", IconName::Play)
                        .loading(starting)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.panel.update(cx, |panel, cx| panel.start_console(cx));
                        })),
                ),
            );
        }
        for activity in suite
            .activities
            .iter()
            .filter(|activity| activity.pending())
        {
            let id = activity.id.clone();
            let cancel = activity.id.clone();
            banners.push(
                self.banner(
                    format!(
                        "{} {}",
                        activity.title,
                        if activity.state == "queued" {
                            "is queued"
                        } else {
                            "is running"
                        }
                    ),
                    ink.text,
                    ink,
                )
                .child(
                    tool(
                        SharedString::from(format!("output-{id}")),
                        IconName::ScrollText,
                        "Show its output",
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show_output(id.clone(), cx);
                    })),
                )
                .when(activity.cancellable, |this| {
                    this.child(
                        tool(
                            SharedString::from(format!("cancel-{cancel}")),
                            IconName::CircleX,
                            "Cancel it",
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let id = cancel.clone();
                            this.change(move |folder| devsuite::cancel(folder, &id), cx);
                        })),
                    )
                }),
            );
        }
        let restart = suite
            .services
            .iter()
            .filter(|service| service.needs_restart)
            .map(|service| service.name.clone())
            .collect::<Vec<_>>();
        if !restart.is_empty() {
            banners.push(
                self.banner(
                    format!(
                        "Started before the last settings change: {}",
                        restart.join(", ")
                    ),
                    ink.warning,
                    ink,
                )
                .child(
                    action("restart-needed", "Restart", IconName::RotateCcw).on_click(cx.listener(
                        move |this, _, _, cx| this.act(Action::Restart, restart.clone(), cx),
                    )),
                ),
            );
        }
        if self.section == Section::Services && !suite.problems.is_empty() {
            let mut fixes = Vec::new();
            for fix in suite
                .problems
                .iter()
                .filter_map(|problem| problem.fix.clone())
            {
                if !fixes.contains(&fix) {
                    fixes.push(fix);
                }
            }
            let count = suite.problems.len();
            banners.push(
                v_flex()
                    .w_full()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(ink.warning.opacity(0.4))
                    .bg(ink.surface)
                    .text_size(px(12.5))
                    .child(
                        h_flex()
                            .gap_3()
                            .child(icon(IconName::TriangleAlert, 14.).text_color(ink.warning))
                            .child(
                                div()
                                    .flex_1()
                                    .font_semibold()
                                    .child(format!("{count} to fix before everything can start")),
                            )
                            .when(!fixes.is_empty(), |this| {
                                this.child(action("fix-all", "Fix all", IconName::Wrench).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        let fixes = fixes.clone();
                                        this.change(
                                            move |folder| {
                                                fixes.iter().try_for_each(|fix| {
                                                    devsuite::apply_fix(folder, fix)
                                                })
                                            },
                                            cx,
                                        );
                                    }),
                                ))
                            }),
                    )
                    .children(suite.problems.iter().enumerate().map(|(at, problem)| {
                        let fix = problem.fix.clone();
                        h_flex()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_color(ink.muted)
                                    .child(problem.text.clone()),
                            )
                            .when(problem.key.is_some(), |this| {
                                this.child(
                                    tool(("set-key", at), IconName::KeyRound, "Set the key")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.go(Section::Settings, cx);
                                        })),
                                )
                            })
                            .when_some(fix, |this, fix| {
                                this.child(tool(("fix", at), IconName::Wrench, "Fix it").on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        let fix = fix.clone();
                                        this.change(
                                            move |folder| devsuite::apply_fix(folder, &fix),
                                            cx,
                                        );
                                    }),
                                ))
                            })
                    })),
            );
        }
        banners
    }

    fn header(&mut self, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let suite = &self.panel.read(cx).suite;
        let up = suite
            .services
            .iter()
            .filter(|service| service.state.is_up())
            .count();
        let ready = suite.infra.iter().filter(|piece| piece.up).count();
        let wanted = suite
            .infra
            .iter()
            .filter(|piece| piece.mode != "off")
            .count();
        let summary = match wanted {
            0 => format!("{up} of {} running", suite.services.len()),
            _ => format!(
                "{up} of {} running · {ready} of {wanted} dependencies up",
                suite.services.len()
            ),
        };
        let this = cx.entity();
        v_flex()
            .flex_shrink_0()
            .px_5()
            .pt_4()
            .pb_3()
            .gap_3()
            .border_b_1()
            .border_color(ink.outline)
            .child(
                h_flex()
                    .gap_3()
                    .flex_wrap()
                    .child(
                        div()
                            .font_family(DISPLAY_FONT)
                            .text_size(px(20.))
                            .font_semibold()
                            .child("Dev suite"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.5))
                            .text_color(ink.muted)
                            .child(summary),
                    )
                    .child(
                        Button::new("start-all")
                            .primary()
                            .small()
                            .icon(icon(IconName::Play, 13.))
                            .label("Start everything")
                            .on_click(
                                cx.listener(|this, _, _, cx| this.everything(Action::Start, cx)),
                            ),
                    )
                    .child(
                        action("stop-all", "Stop everything", IconName::CircleStop)
                            .disabled(up == 0 && ready == 0)
                            .on_click(
                                cx.listener(|this, _, _, cx| this.everything(Action::Stop, cx)),
                            ),
                    ),
            )
            .child(h_flex().child(segments(
                &[
                    ("Services", Section::Services),
                    ("Infrastructure", Section::Infrastructure),
                    ("All logs", Section::Logs),
                    ("Activity", Section::Activity),
                    ("Settings", Section::Settings),
                    ("Tools", Section::Tools),
                ],
                self.section,
                cx,
                move |section, cx| {
                    this.update(cx, |this, cx| this.go(section, cx));
                },
            )))
    }

    fn runner(&self, ink: &Ink, cx: &mut Context<Self>) -> Option<Div> {
        let runner = self.runner.as_ref()?;
        let done = runner.terminal.read(cx).exit_code();
        Some(
            v_flex()
                .h(px(300.))
                .flex_shrink_0()
                .border_t_1()
                .border_color(ink.outline_strong)
                .child(
                    h_flex()
                        .h(px(30.))
                        .flex_shrink_0()
                        .px_3()
                        .gap_2()
                        .text_size(px(12.))
                        .child(icon(IconName::SquareTerminal, 13.).text_color(ink.muted))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(runner.title.clone()),
                        )
                        .child(div().text_color(ink.muted).child(match done {
                            None => "Running".to_owned(),
                            Some(0) => "Finished".to_owned(),
                            Some(code) => format!("Ended with code {code}"),
                        }))
                        .child(tool("close-runner", IconName::X, "Close").on_click(
                            cx.listener(|this, _, window, cx| this.close_runner(window, cx)),
                        )),
                )
                .child(div().flex_1().min_h_0().child(runner.terminal.clone())),
        )
    }
}

impl Render for SuitePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.show(true, window, cx);
        let ink = ink(cx);
        if self.folder(cx).is_none() {
            return empty(
                IconName::ServerCog,
                "No dev suite found",
                "Lattice looks for a folder with dev.ps1 and a console beside your projects.",
                Some(
                    Button::new("locate")
                        .small()
                        .label("Choose its folder")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.panel.update(cx, |panel, cx| panel.choose(cx));
                        }))
                        .into_any_element(),
                ),
                cx,
            )
            .into_any_element();
        }
        let header = self.header(ink, cx);
        let content = match self.section {
            Section::Logs => self.log_section(window, cx).into_any_element(),
            section => {
                let banners = self.banners(ink, cx);
                let body = match section {
                    Section::Services => self.services_section(window, cx),
                    Section::Infrastructure => self.infra_section(cx),
                    Section::Activity => self.activity_section(cx),
                    Section::Settings => self.settings_section(window, cx),
                    Section::Tools | Section::Logs => self.tools_section(cx),
                };
                div()
                    .id(("suite-body", section as usize))
                    .size_full()
                    .overflow_y_scroll()
                    .child(
                        h_flex().w_full().justify_center().items_start().child(
                            v_flex()
                                .w_full()
                                .max_w(px(WIDE))
                                .px_5()
                                .py_4()
                                .gap_3()
                                .children(banners)
                                .child(body),
                        ),
                    )
                    .into_any_element()
            }
        };
        let runner = self.runner(ink, cx);
        v_flex()
            .size_full()
            .child(header)
            .child(div().flex_1().min_h_0().child(content))
            .children(runner)
            .into_any_element()
    }
}
