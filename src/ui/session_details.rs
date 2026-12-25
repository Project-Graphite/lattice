use super::context::{self, Fill};
use super::{Hub, Open, ago, empty, heading, icon, tokens};
use crate::agents::{Agent, Tally};
use crate::beacon;
use crate::theme::ink;
use crate::worktime::{Spent, dollars, length, of_session};
use beacon_core::progress::{Step, StepKind, StepStatus};
use beacon_core::{Request, SessionDetail};
use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const STEPS: usize = 40;

pub struct SessionDetails {
    hub: Entity<Hub>,
    id: String,
    detail: Option<SessionDetail>,
    seen: Option<(u64, Option<String>)>,
    _asking: Option<Task<()>>,
    _hub: Subscription,
}

fn mark(kind: StepKind) -> IconName {
    match kind {
        StepKind::Prompt => IconName::MessageSquareText,
        StepKind::Read => IconName::ScrollText,
        StepKind::Edit => IconName::SquarePen,
        StepKind::Run => IconName::SquareTerminal,
        StepKind::Search => IconName::Search,
        StepKind::Web => IconName::Globe,
        StepKind::Agent => IconName::Bot,
        StepKind::Mcp => IconName::Unplug,
        StepKind::Permission | StepKind::Question => IconName::Lock,
        StepKind::Notice => IconName::Bell,
        StepKind::Task | StepKind::Plan | StepKind::Finish => IconName::Check,
        StepKind::Error => IconName::TriangleAlert,
    }
}

impl SessionDetails {
    pub fn new(hub: Entity<Hub>, id: String, cx: &mut Context<Self>) -> Self {
        hub.update(cx, |hub, cx| hub.read_history(cx));
        let mut this = Self {
            _hub: cx.observe(&hub, |this, _, cx| this.ask(cx)),
            hub,
            id,
            detail: None,
            seen: None,
            _asking: None,
        };
        this.ask(cx);
        this
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let hub = self.hub.read(cx);
        let Some((live, known)) = hub
            .live_session(&self.id)
            .and_then(|live| Some((live, live.beacon.as_ref()?)))
        else {
            return;
        };
        let now = Some((live.since_ms, live.doing.clone()));
        if self.seen == now {
            return;
        }
        self.seen = now;
        let request = Request::Detail {
            session_id: known.key.clone(),
        };
        let home = hub.paths.beacon.clone();
        let asking = cx.background_spawn(async move { beacon::ask(&home, &request) });
        self._asking = Some(cx.spawn(async move |this, cx| {
            let answer = asking.await;
            this.update(cx, |this, cx| {
                if let Ok(reply) = answer {
                    this.detail = reply.detail;
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn plan(&self, detail: &SessionDetail, cx: &App) -> Option<Div> {
        let ink = ink(cx);
        let done = detail.tasks.iter().filter(|task| task.done).count();
        (!detail.tasks.is_empty()).then(|| {
            v_flex()
                .gap_1p5()
                .child(heading(
                    format!("Plan, {done} of {}", detail.tasks.len()),
                    cx,
                ))
                .children(detail.tasks.iter().map(|task| {
                    h_flex()
                        .items_start()
                        .gap_2()
                        .child(
                            icon(
                                if task.done {
                                    IconName::Check
                                } else {
                                    IconName::Minus
                                },
                                12.,
                            )
                            .mt(px(3.))
                            .text_color(if task.done {
                                ink.positive
                            } else {
                                ink.muted
                            }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .when(task.done, |this| this.text_color(ink.muted))
                                .child(task.subject.clone()),
                        )
                }))
        })
    }

    fn step(&self, step: &Step, cx: &App) -> Div {
        let ink = ink(cx);
        let color = match step.status {
            StepStatus::Failed => ink.danger,
            StepStatus::Running => ink.text,
            StepStatus::Done | StepStatus::Stopped => ink.muted,
        };
        h_flex()
            .items_start()
            .gap_2()
            .child(icon(mark(step.kind), 12.).mt(px(3.)).text_color(color))
            .child(div().flex_1().min_w_0().child(step.label.clone()))
            .child(div().flex_shrink_0().text_color(ink.muted).child(
                match (step.status, step.duration_ms) {
                    (StepStatus::Running, _) => "running".to_owned(),
                    (_, Some(took)) if took >= 1_000 => length(took),
                    _ => ago(step.t_ms),
                },
            ))
    }

    fn context(&self, fill: Fill, cx: &App) -> Div {
        let mut rows = vec![("In context", tokens(fill.tokens))];
        rows.extend(fill.window.map(|window| ("Window", tokens(window))));
        rows.extend(
            fill.percent()
                .map(|percent| ("Full", format!("{percent}%"))),
        );
        self.numbers("Context", rows, cx)
            .children(
                fill.percent()
                    .map(|percent| context::bar(fill, percent, cx)),
            )
            .when(
                fill.percent().is_some_and(|percent| percent >= 80),
                |this| {
                    this.child(
                        div()
                            .text_color(fill.color(ink(cx).muted, cx))
                            .child("The agent will summarise older conversation soon."),
                    )
                },
            )
    }

    fn changes(&self, tally: &Tally, cx: &App) -> Option<Div> {
        let ink = ink(cx);
        let mut rows = Vec::new();
        if let Some((added, removed)) = tally.lines {
            rows.push(("Lines added", added.to_string()));
            rows.push(("Lines removed", removed.to_string()));
        }
        rows.extend(tally.cost.map(|cost| ("Cost at list price", dollars(cost))));
        if rows.is_empty() && tally.pull_request.is_none() {
            return None;
        }
        Some(self.numbers("Changes", rows, cx).when_some(
            tally.pull_request.clone(),
            |this, (number, url)| {
                let hub = self.hub.clone();
                this.child(
                    h_flex()
                        .justify_between()
                        .child(div().text_color(ink.muted).child("Pull request"))
                        .child(
                            div()
                                .id("pull-request")
                                .cursor_pointer()
                                .underline()
                                .child(format!("#{number}"))
                                .on_click(move |_, _, cx| {
                                    hub.update(cx, |hub, cx| {
                                        hub.open(Open::Web(url.clone()), cx);
                                    });
                                }),
                        ),
                )
            },
        ))
    }

    fn numbers(&self, title: &'static str, rows: Vec<(&'static str, String)>, cx: &App) -> Div {
        v_flex()
            .gap_1p5()
            .child(heading(title, cx))
            .children(rows.into_iter().map(|(name, value)| {
                h_flex()
                    .justify_between()
                    .child(div().text_color(ink(cx).muted).child(name))
                    .child(value)
            }))
    }
}

fn spent_rows(spent: Spent) -> Vec<(&'static str, String)> {
    let mut rows = vec![
        ("Working", length(spent.working_ms)),
        ("Waiting for you", length(spent.waiting_ms)),
    ];
    if spent.tokens > 0 {
        rows.push(("New and written", tokens(spent.tokens)));
    }
    if spent.cost > 0. {
        rows.push(("Reported cost", dollars(spent.cost)));
    }
    rows
}

impl Render for SessionDetails {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hub = self.hub.read(cx);
        let usage = hub
            .live_session(&self.id)
            .and_then(|live| live.beacon.as_ref()?.usage.as_ref());
        let mut parts = Vec::new();
        parts.extend(hub.fill(&self.id).map(|fill| self.context(fill, cx)));
        parts.extend(
            hub.session(&self.id)
                .and_then(|record| self.changes(&record.tally, cx)),
        );
        if let Some(detail) = &self.detail {
            parts.extend(self.plan(detail, cx));
            if !detail.steps.is_empty() {
                parts.push(
                    v_flex().gap_1p5().child(heading("Steps", cx)).children(
                        detail
                            .steps
                            .iter()
                            .rev()
                            .take(STEPS)
                            .map(|step| self.step(step, cx)),
                    ),
                );
            }
        }
        if let Some(usage) = usage {
            let mut rows = vec![
                ("New input", tokens(usage.input_tokens)),
                ("Written", tokens(usage.output_tokens)),
                ("Saved to cache", tokens(usage.cache_creation_tokens)),
                ("Read from cache", tokens(usage.cache_read_tokens)),
                ("By subagents", tokens(usage.subagent_tokens)),
            ];
            rows.extend(
                usage
                    .reported_cost_usd
                    .map(|cost| ("Reported cost", dollars(cost))),
            );
            parts.push(self.numbers("Tokens", rows, cx));
        }
        if let Some(spent) = of_session(&hub.history, &self.id) {
            parts.push(self.numbers("Time in earlier runs", spent_rows(spent), cx));
        }
        let agent = hub.session(&self.id).map(|record| record.agent);
        div()
            .id("details")
            .size_full()
            .overflow_y_scroll()
            .text_size(px(12.))
            .map(|this| {
                if parts.is_empty() {
                    this.child(empty(
                        IconName::Info,
                        "Nothing recorded yet",
                        format!(
                            "Steps, tokens and time show here once Beacon has followed this {} session.",
                            agent.map_or("agent", Agent::name)
                        ),
                        None,
                        cx,
                    ))
                } else {
                    this.child(v_flex().p_4().gap_5().children(parts))
                }
            })
    }
}
