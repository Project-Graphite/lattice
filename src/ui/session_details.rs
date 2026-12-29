use super::context::{self, Fill};
use super::kinds::file_icon;
use super::parts::{HubExt, Pressed, one_line, spawn_then};
use super::session::SessionTab;
use super::{Hub, Open, ago, empty, heading, icon, tokens};
use crate::agents::documents::{self, Document};
use crate::agents::work::{Progress, Todo};
use crate::agents::{Agent, Tally};
use crate::beacon;
use crate::theme::ink;
use crate::ui::scroll::Scrolls;
use crate::worktime::{Spent, dollars, length, of_session};
use beacon_core::progress::{Step, StepKind, StepStatus};
use beacon_core::{Request, SessionDetail};
use gpui_kit::assets::IconName;
use gpui_kit::component::{StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const STEPS: usize = 40;

pub struct SessionDetails {
    hub: Entity<Hub>,
    id: String,
    tab: WeakEntity<SessionTab>,
    detail: Option<SessionDetail>,
    seen: Option<(u64, Option<String>)>,
    documents: Vec<Document>,
    looked: Option<u64>,
    _looking: Option<Task<()>>,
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
    pub fn new(
        hub: Entity<Hub>,
        id: String,
        tab: WeakEntity<SessionTab>,
        cx: &mut Context<Self>,
    ) -> Self {
        hub.update(cx, |hub, cx| hub.read_history(cx));
        let mut this = Self {
            _hub: cx.observe(&hub, |this, _, cx| this.ask(cx)),
            hub,
            id,
            tab,
            detail: None,
            seen: None,
            documents: Vec::new(),
            looked: None,
            _looking: None,
            _asking: None,
        };
        this.ask(cx);
        this
    }

    fn look_for_documents(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.hub.read(cx).session(&self.id) else {
            return;
        };
        if self.looked.replace(session.updated_ms) == Some(session.updated_ms) {
            return;
        }
        let session = session.clone();
        let looking = async move { documents::of(&session) };
        self._looking = Some(spawn_then(cx, looking, |this, documents, cx| {
            this.documents = documents;
            cx.notify();
        }));
    }

    fn documents(&self, cx: &App) -> Option<Div> {
        let ink = ink(cx);
        (!self.documents.is_empty()).then(|| {
            let rows = self.documents.iter().enumerate().map(|(at, document)| {
                let (hub, path) = (self.hub.clone(), document.path.clone());
                let about = document.about.clone();
                h_flex()
                    .id(("document", at))
                    .pressable(document.name(), ink)
                    .items_start()
                    .gap_2()
                    .cursor_pointer()
                    .hover(|style| style.text_color(ink.text))
                    .child(
                        div()
                            .flex_shrink_0()
                            .mt(px(3.))
                            .child(file_icon(&document.path).mark(12., Some(ink.muted))),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(one_line(document.name()))
                            .children(about.map(|about| {
                                div()
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .text_color(ink.muted)
                                    .child(about)
                            })),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(ink.muted)
                            .child(ago(document.updated_ms)),
                    )
                    .on_click(move |_, _, cx| hub.open(Open::File(path.clone()), cx))
            });
            v_flex()
                .gap_2()
                .child(heading("Documents", cx))
                .children(rows)
        })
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
        let asking = async move { beacon::ask(&home, &request) };
        self._asking = Some(spawn_then(cx, asking, |this, answer, cx| {
            if let Ok(reply) = answer {
                this.detail = reply.detail;
            }
            cx.notify();
        }));
    }

    fn plan(&self, todos: &[Todo], cx: &App) -> Option<Div> {
        let ink = ink(cx);
        let is_over = |todo: &Todo| matches!(todo.progress, Progress::Done | Progress::Dropped);
        (!todos.is_empty()).then(|| {
            v_flex()
                .gap_1p5()
                .child(heading(
                    format!(
                        "Plan, {} of {}",
                        todos
                            .iter()
                            .filter(|todo| todo.progress == Progress::Done)
                            .count(),
                        todos.len()
                    ),
                    cx,
                ))
                .children(todos.iter().map(|todo| {
                    let (mark, color) = match todo.progress {
                        Progress::Done => (IconName::Check, ink.positive),
                        Progress::Doing => (IconName::ChevronRight, ink.text),
                        Progress::Waiting => (IconName::Minus, ink.muted),
                        Progress::Dropped => (IconName::Close, ink.muted),
                    };
                    h_flex()
                        .items_start()
                        .gap_2()
                        .child(icon(mark, 12.).mt(px(3.)).text_color(color))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .when(is_over(todo), |this| this.text_color(ink.muted))
                                .when(todo.progress == Progress::Doing, |this| this.font_medium())
                                .child(todo.text.clone()),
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
                            .child("The agent will summarise earlier messages soon."),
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
                                .pressable(format!("Pull request {number}"), ink)
                                .cursor_pointer()
                                .underline()
                                .child(format!("#{number}"))
                                .on_click(move |_, _, cx| {
                                    hub.open(Open::Web(url.clone()), cx);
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

impl SessionDetails {
    pub fn steps(&self) -> usize {
        self.detail.as_ref().map_or(0, |detail| detail.steps.len())
    }

    pub fn parts(&mut self, steps: usize, cx: &mut Context<Self>) -> Vec<Div> {
        self.look_for_documents(cx);
        let told = self.tab.update(cx, |tab, cx| {
            (tab.at_work(cx), tab.todos().to_vec(), tab.is_ruled())
        });
        let (mut parts, mut todos, is_ruled) = told.unwrap_or_default();
        let hub = self.hub.read(cx);
        let usage = hub
            .live_session(&self.id)
            .and_then(|live| live.beacon.as_ref()?.usage.as_ref());
        parts.extend(self.documents(cx));
        parts.extend(hub.fill(&self.id).map(|fill| self.context(fill, cx)));
        parts.extend(
            hub.session(&self.id)
                .and_then(|record| self.changes(&record.tally, cx)),
        );
        if let Some(detail) = self.detail.as_ref().filter(|_| todos.is_empty()) {
            let known = detail.tasks.iter().map(|task| Todo {
                text: task.subject.clone(),
                progress: if task.done {
                    Progress::Done
                } else {
                    Progress::Waiting
                },
            });
            todos.extend(known);
        }
        parts.extend(self.plan(&todos, cx));
        if let Some(detail) = &self.detail
            && !detail.steps.is_empty()
        {
            parts.push(
                v_flex().gap_1p5().child(heading("Steps", cx)).children(
                    detail
                        .steps
                        .iter()
                        .rev()
                        .take(steps)
                        .map(|step| self.step(step, cx)),
                ),
            );
        }
        if let Some(usage) = usage {
            let mut rows = vec![
                ("New input", tokens(usage.input_tokens)),
                ("Output", tokens(usage.output_tokens)),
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
        if is_ruled {
            parts.push(div().text_color(ink(cx).muted).child("Your organisation's rule turns off Lattice's own permission cards and “Allow one more try”. Claude Code asks in the terminal instead."));
        }
        parts
    }
}

impl Render for SessionDetails {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let parts = self.parts(STEPS, cx);
        let hub = self.hub.read(cx);
        let agent = hub.session(&self.id).map(|record| record.agent);
        div()
            .id("details")
            .size_full()
            .scrolls()
            .text_size(px(12.))
            .map(|this| {
                if parts.is_empty() {
                    this.child(empty(
                        IconName::Info,
                        "Nothing recorded yet",
                        format!(
                            "Once Beacon tracks the {} session, steps, tokens and time appear here.",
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
