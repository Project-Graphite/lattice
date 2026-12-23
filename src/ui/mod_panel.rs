use super::customised::{ModPart, mod_icon};
use super::desk::{Desk, DeskEvent};
use super::{Hub, HubEvent, Open, empty, icon, panel_header, tool};
use crate::mods::{self, Panel, Row, RowAct, RowState};
use crate::theme::ink;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::PathBuf;
use std::time::Duration;

pub struct ModPanel {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    pub key: Option<SharedString>,
    shown: Option<(PathBuf, Panel)>,
    rows: Vec<Row>,
    problem: Option<String>,
    running: bool,
    watching: bool,
    _running: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl ModPanel {
    pub fn new(desk: Entity<Desk>, cx: &mut Context<Self>) -> Self {
        let hub = desk.read(cx).hub.clone();
        Self {
            _subscriptions: [
                cx.subscribe(&hub, |this, _, event, cx| {
                    if matches!(event, HubEvent::Customised) {
                        this.look(cx);
                    }
                }),
                cx.subscribe(&desk, |this, _, event, cx| {
                    if matches!(event, DeskEvent::FolderChanged) {
                        this.look(cx);
                    }
                }),
            ],
            hub,
            desk,
            key: None,
            shown: None,
            rows: Vec::new(),
            problem: None,
            running: false,
            watching: false,
            _running: None,
        }
    }

    fn found(&self, cx: &App) -> Option<(PathBuf, Panel)> {
        let (id, part, at) = ModPart::read(self.key.as_ref()?)?;
        if part != ModPart::Panel {
            return None;
        }
        let hub = self.hub.read(cx);
        hub.active_mods()
            .find(|(found, _)| found.id == id)
            .and_then(|(found, manifest)| {
                Some((found.folder.clone(), manifest.panels.get(at)?.clone()))
            })
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let found = self.found(cx);
        if found != self.shown {
            self.shown = found;
            self.rows.clear();
            self.problem = None;
            self.refresh(cx);
        }
    }

    pub fn show(&mut self, key: SharedString, cx: &mut Context<Self>) {
        self.key = Some(key);
        self.look(cx);
        cx.notify();
    }

    pub fn set_watching(&mut self, watching: bool, cx: &mut Context<Self>) {
        if watching != self.watching {
            self.watching = watching;
            if watching {
                self.refresh(cx);
            } else {
                self._running = None;
                self.running = false;
            }
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self._running = None;
        self.running = false;
        let Some((own, panel)) = self.shown.clone().filter(|_| self.watching) else {
            cx.notify();
            return;
        };
        self.running = true;
        cx.notify();
        self._running = Some(cx.spawn(async move |this, cx| {
            loop {
                let Ok(folder) = this.update(cx, |this, cx| {
                    let hub = this.hub.read(cx);
                    mods::working_folder(
                        &panel.run,
                        &own,
                        this.desk.read(cx).folder.as_deref(),
                        &hub.paths.home,
                    )
                }) else {
                    break;
                };
                let asked = panel.clone();
                let found = cx
                    .background_spawn(async move {
                        mods::run_quietly(&asked.run, &folder)
                            .and_then(|output| mods::rows(&output, &asked))
                    })
                    .await;
                let kept = this.update(cx, |this, cx| {
                    this.running = false;
                    match found {
                        Ok(rows) => {
                            this.rows = rows;
                            this.problem = None;
                        }
                        Err(problem) => this.problem = Some(problem),
                    }
                    cx.notify();
                });
                let Some(every) = panel.every.filter(|_| kept.is_ok()) else {
                    break;
                };
                cx.background_executor()
                    .timer(Duration::from_secs(every))
                    .await;
            }
        }));
    }

    fn act(&mut self, label: &str, act: RowAct, cx: &mut Context<Self>) {
        let Some((own, _)) = self.shown.clone() else {
            return;
        };
        self.hub.update(cx, |hub, cx| match act {
            RowAct::Run(run) => hub.run_mod(&run, label, true, own, cx),
            RowAct::Url(url) => hub.open(Open::Web(url), cx),
            RowAct::Path(path) => {
                let path = mods::resolve(&path, &own, &hub.paths.home);
                hub.open_path(path, cx);
            }
            RowAct::Session(id) => hub.open(Open::Session(id), cx),
        });
    }

    fn row(&self, at: usize, row: &Row, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let mark = match row.state {
            RowState::None => None,
            RowState::Good => Some(ink.positive),
            RowState::Busy => Some(ink.muted),
            RowState::Warning => Some(ink.warning),
            RowState::Bad => Some(ink.danger),
        };
        v_flex()
            .px_3()
            .py_2()
            .gap_1()
            .border_b_1()
            .border_color(ink.outline)
            .child(
                h_flex()
                    .gap_2()
                    .items_start()
                    .text_size(px(13.))
                    .children(mark.map(|color| {
                        div()
                            .mt(px(5.))
                            .size(px(7.))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(color)
                    }))
                    .children(row.icon.as_deref().map(|name| {
                        icon(mod_icon(Some(name)), 13.)
                            .mt(px(2.))
                            .text_color(ink.muted)
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .line_clamp(2)
                            .child(row.title.clone()),
                    ),
            )
            .when(!row.detail.is_empty(), |this| {
                this.child(
                    div()
                        .text_size(px(12.))
                        .text_color(ink.muted)
                        .line_clamp(2)
                        .child(row.detail.clone()),
                )
            })
            .when(!row.actions.is_empty(), |this| {
                this.child(h_flex().flex_wrap().gap_1().pt_0p5().children(
                    row.actions.iter().enumerate().map(|(n, (label, act))| {
                        let (label, act) = (label.clone(), act.clone());
                        Button::new(("row-action", at * 100 + n))
                            .xsmall()
                            .label(label.clone())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.act(&label, act.clone(), cx);
                            }))
                    }),
                ))
            })
    }
}

impl Render for ModPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let title = self
            .shown
            .as_ref()
            .map_or_else(|| "Panel".to_owned(), |(_, panel)| panel.title.clone());
        let rows = self.rows.clone();
        let rows = rows
            .iter()
            .enumerate()
            .map(|(at, row)| self.row(at, row, cx))
            .collect::<Vec<_>>();
        v_flex()
            .size_full()
            .child(panel_header(
                title,
                h_flex()
                    .gap_1()
                    .when(self.running, |this| {
                        this.child(super::motion::working(ink.muted, cx))
                    })
                    .child(
                        tool("mod-refresh", IconName::RefreshCw, "Run it again")
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
                cx,
            ))
            .children(self.problem.clone().map(|problem| {
                div()
                    .px_3()
                    .py_2()
                    .text_size(px(12.))
                    .text_color(ink.danger)
                    .child(problem)
            }))
            .child(
                v_flex()
                    .id("mod-rows")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when(rows.is_empty() && self.problem.is_none(), |this| {
                        this.child(empty(
                            IconName::Puzzle,
                            if self.running {
                                "Running"
                            } else {
                                "Nothing here"
                            },
                            "What the command finds shows up here.",
                            None,
                            cx,
                        ))
                    })
                    .children(rows),
            )
    }
}
