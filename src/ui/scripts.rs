use super::desk::{Desk, DeskEvent};
use super::session::SessionTab;
use super::{Hub, HubEvent, Open, empty, heading, icon, panel_header, row, tool};
use crate::files;
use crate::scripts::{self, Script, Source};
use crate::theme::{MONO_FONT, ink};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Selectable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::ops::Range;
use std::time::{Duration, Instant};

const ROW: Pixels = px(28.);

pub struct Run {
    pub tab: WeakEntity<SessionTab>,
    pub since: Instant,
    pub ended: Option<(Duration, Ending)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ending {
    Passed,
    Failed(i32),
    Stopped,
}

pub fn lasted(took: Duration) -> String {
    match took.as_secs() {
        0 => format!("{:.1}s", took.as_secs_f32()),
        seconds @ ..60 => format!("{seconds}s"),
        seconds @ ..3600 => format!("{}m {}s", seconds / 60, seconds % 60),
        seconds => format!("{}h {}m", seconds / 3600, seconds % 3600 / 60),
    }
}

enum Line {
    Place(SharedString),
    Script(usize, usize),
}

pub struct ScriptsPanel {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    pub sources: Vec<Source>,
    lines: Vec<Line>,
    filter: Entity<InputState>,
    tests: bool,
    read: bool,
    watching: bool,
    _reading: Option<Task<()>>,
    _ticking: Option<Task<()>>,
    _subscriptions: [Subscription; 4],
}

impl ScriptsPanel {
    pub fn new(desk: Entity<Desk>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = desk.read(cx).hub.clone();
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Find a script"));
        let mut this = Self {
            _subscriptions: [
                cx.subscribe(&desk, |this, _, event, cx| {
                    if matches!(event, DeskEvent::FolderChanged) {
                        this.refresh(cx);
                    }
                }),
                cx.subscribe(&hub, |this, _, event, cx| {
                    if matches!(event, HubEvent::Customised) {
                        this.refresh(cx);
                    }
                }),
                cx.observe(&hub, |this, _, cx| {
                    this.tick(cx);
                    cx.notify();
                }),
                cx.subscribe(&filter, |this, _, event, cx| match event {
                    InputEvent::Change => this.arrange(cx),
                    InputEvent::PressEnter { .. } => {
                        if let Some(script) = this.first() {
                            this.start(script, cx);
                        }
                    }
                    _ => {}
                }),
            ],
            hub,
            desk,
            sources: Vec::new(),
            lines: Vec::new(),
            filter,
            tests: false,
            read: false,
            watching: false,
            _reading: None,
            _ticking: None,
        };
        this.refresh(cx);
        this
    }

    pub fn set_watching(&mut self, watching: bool, cx: &mut Context<Self>) {
        if watching && !self.watching {
            self.refresh(cx);
        }
        self.watching = watching;
        self.tick(cx);
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let going = self.watching
            && self
                .hub
                .read(cx)
                .runs
                .values()
                .any(|run| run.ended.is_none());
        if going == self._ticking.is_some() {
            return;
        }
        self._ticking = going.then(|| {
            cx.spawn(async move |this, cx| {
                while this.update(cx, |_, cx| cx.notify()).is_ok() {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                }
            })
        });
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let roots = if self.hub.read(cx).on("scripts") {
            self.desk.read(cx).here()
        } else {
            Vec::new()
        };
        let reading = cx.background_spawn(async move {
            let several = roots.len() > 1;
            roots
                .iter()
                .flat_map(|root| {
                    let mut sources = scripts::find(root);
                    if several {
                        for source in &mut sources {
                            source.place = format!("{} · {}", files::name(root), source.place);
                        }
                    }
                    sources
                })
                .collect::<Vec<_>>()
        });
        self._reading = Some(cx.spawn(async move |this, cx| {
            let sources = reading.await;
            this.update(cx, |this, cx| {
                this.read = true;
                this.sources = sources;
                this.arrange(cx);
            })
            .ok();
        }));
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let wanted = self.filter.read(cx).value().trim().to_lowercase();
        self.lines.clear();
        for (at, source) in self.sources.iter().enumerate() {
            let shown = source
                .scripts
                .iter()
                .enumerate()
                .filter(|(_, script)| {
                    (!self.tests || script.is_test())
                        && [&script.name, &script.does, &source.place]
                            .iter()
                            .any(|text| text.to_lowercase().contains(&wanted))
                })
                .map(|(index, _)| Line::Script(at, index))
                .collect::<Vec<_>>();
            if !shown.is_empty() {
                self.lines.push(Line::Place(source.place.clone().into()));
                self.lines.extend(shown);
            }
        }
        cx.notify();
    }

    fn first(&self) -> Option<Script> {
        self.lines.iter().find_map(|line| match line {
            Line::Script(source, index) => Some(self.sources[*source].scripts[*index].clone()),
            Line::Place(_) => None,
        })
    }

    fn start(&self, script: Script, cx: &mut Context<Self>) {
        self.hub
            .update(cx, |hub, cx| hub.open(Open::Script(Box::new(script)), cx));
    }

    fn line(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let (source, at) = match &self.lines[index] {
            Line::Place(place) => {
                return h_flex()
                    .h(ROW)
                    .px_3()
                    .pt_1()
                    .child(heading(place.clone(), cx).truncate())
                    .into_any_element();
            }
            Line::Script(source, at) => (*source, *at),
        };
        let script = &self.sources[source].scripts[at];
        let hub = self.hub.read(cx);
        let run = hub.runs.get(&script.key());
        let going = run.is_some_and(|run| run.ended.is_none());
        let ended = run.and_then(|run| run.ended);
        let tab = run.and_then(|run| run.tab.upgrade());
        let mark = match ended {
            _ if going => icon(IconName::LoaderCircle, 13.).text_color(ink.text),
            Some((_, Ending::Passed)) => icon(IconName::CircleCheck, 13.).text_color(ink.positive),
            Some((_, Ending::Failed(_))) => icon(IconName::CircleX, 13.).text_color(ink.danger),
            _ if script.is_test() => icon(IconName::FlaskConical, 13.).text_color(ink.muted),
            _ => icon(IconName::Play, 13.).text_color(ink.muted),
        };
        let time = run.map(|run| {
            lasted(
                run.ended
                    .map_or_else(|| run.since.elapsed(), |(took, _)| took),
            )
        });
        let (chosen, group) = (
            script.clone(),
            SharedString::from(format!("script-{index}")),
        );
        let failed = matches!(ended, Some((_, Ending::Failed(_))));
        row(("script", index), false, cx)
            .group(group.clone())
            .h(ROW)
            .cursor_pointer()
            .child(mark)
            .child(
                div()
                    .flex_shrink_0()
                    .max_w(relative(0.6))
                    .truncate()
                    .text_size(px(13.))
                    .child(script.name.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(MONO_FONT)
                    .text_size(px(11.))
                    .text_color(ink.muted)
                    .child(script.does.clone()),
            )
            .when_some(time, |this, time| {
                this.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.))
                        .text_color(ink.muted)
                        .child(time),
                )
            })
            .when_some(tab.clone().filter(|_| going), |this, tab| {
                this.child(tool(("stop", index), IconName::Square, "Stop it").on_click(
                    move |_, _, cx| {
                        cx.stop_propagation();
                        tab.update(cx, |tab, cx| tab.stop(cx));
                    },
                ))
            })
            .when_some(tab.filter(|_| failed), |this, tab| {
                this.child(
                    tool(
                        ("ask", index),
                        IconName::BotMessageSquare,
                        "Ask an agent why it failed",
                    )
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        tab.update(cx, |tab, cx| tab.ask_why(cx));
                    }),
                )
            })
            .tooltip({
                let line =
                    SharedString::from(format!("{} in {}", script.line, hub.short(&script.folder)));
                move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(line.clone()).build(window, cx)
                }
            })
            .on_click(cx.listener(move |this, _, _, cx| this.start(chosen.clone(), cx)))
            .into_any_element()
    }
}

impl Render for ScriptsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = ink(cx).muted;
        let any = self
            .sources
            .iter()
            .any(|source| source.scripts.iter().any(Script::is_test));
        v_flex()
            .size_full()
            .child(panel_header(
                "Scripts",
                h_flex()
                    .gap_1()
                    .when(any, |this| {
                        this.child(
                            tool("tests", IconName::FlaskConical, "Show only the tests")
                                .ghost()
                                .selected(self.tests)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tests = !this.tests;
                                    this.arrange(cx);
                                })),
                        )
                    })
                    .child(
                        tool("refresh", IconName::RotateCw, "Look for scripts again")
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
                cx,
            ))
            .when(self.read && self.sources.is_empty(), |this| {
                this.child(empty(
                    IconName::Play,
                    "No scripts here",
                    "Lattice lists what package.json, Cargo, Make, just, VS Code tasks and similar files of the current folder can run.",
                    None,
                    cx,
                ))
            })
            .when(!self.sources.is_empty(), |this| {
                this.child(
                    div().px_3().pb_2().child(
                        Input::new(&self.filter)
                            .small()
                            .cleanable(true)
                            .prefix(icon(IconName::Search, 13.).text_color(muted)),
                    ),
                )
                .child(
                    uniform_list(
                        "scripts",
                        self.lines.len(),
                        cx.processor(|this, range: Range<usize>, _, cx| {
                            range.map(|index| this.line(index, cx)).collect()
                        }),
                    )
                    .flex_1()
                    .pb_1(),
                )
            })
    }
}
