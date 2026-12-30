mod line;

use super::changes::{Proposal, Rewritten, open_proposal};
use super::links::on_link;
use super::motion::arriving;
use super::parts::{HubExt, Pressed, follow_size, spawn_then};
use super::plan::Plan;
use super::request_body::{Body, facts, has_secrets, small};
use super::viewer::media::linked;
use super::{Hub, Open, icon, now_ms, tool};
use crate::agents::Agent;
use crate::beacon::ask;
use crate::direct::{Answer, Asked};
use crate::live::{Question, answers, questions};
use crate::risk;
use crate::theme::{corner, ink, mono};
use crate::tools;
use crate::ui::scroll::Scrolls;
use crate::wsl;
use beacon_core::{Decision, PendingDecision, PermissionKind, Request, redact};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollbarAxis;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Disableable, ElementExt, Sizable, Size, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

const SETTLE: Duration = Duration::from_millis(400);
const ARMED: Duration = Duration::from_secs(4);
const LOW: Pixels = px(240.);
const LOW_CHOOSING: Pixels = px(330.);

const SCOPES: [(&str, &str, &str); 4] = [
    ("session", "This session", "Until the session ends"),
    (
        "localSettings",
        "This project, only me",
        "Saved in .claude/settings.local.json in the project",
    ),
    (
        "projectSettings",
        "This project, shared",
        "Saved in .claude/settings.json in the project",
    ),
    (
        "userSettings",
        "All my projects",
        "Saved in Claude Code's settings.json",
    ),
];

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn offered<'a>(request: &'a PendingDecision, kind: &str) -> impl Iterator<Item = &'a Value> {
    list(&request.permission_suggestions).filter(move |entry| entry["type"] == *kind)
}

fn written(rule: &Value) -> String {
    let name = rule["toolName"].as_str().unwrap_or_default();
    match rule["ruleContent"].as_str() {
        Some(content) => format!("{name}({content})"),
        None => name.to_owned(),
    }
}

fn suggested(request: &PendingDecision) -> (String, usize) {
    let Some(suggestion) = offered(request, "addRules").next() else {
        return (request.tool_name.clone(), 0);
    };
    (
        written(&suggestion["rules"][0]),
        SCOPES
            .iter()
            .position(|(scope, ..)| suggestion["destination"] == *scope)
            .unwrap_or(0),
    )
}

fn further(request: &PendingDecision) -> Vec<(String, Value)> {
    let rules = offered(request, "addRules").flat_map(|entry| list(&entry["rules"]));
    let rules = rules.skip(1).map(|rule| {
        let update = json!({"type": "addRules", "rules": [rule], "behavior": "allow"});
        (written(rule), update)
    });
    let folders = offered(request, "addDirectories").flat_map(|entry| list(&entry["directories"]));
    let folders = folders.filter_map(Value::as_str).map(|folder| {
        let update = json!({"type": "addDirectories", "directories": [folder]});
        (format!("Access to {folder}"), update)
    });
    rules.chain(folders).collect()
}

fn rule(text: &str, scope: usize) -> Option<Value> {
    let rule = match text.trim().split_once('(') {
        Some((name, rest)) => {
            let content = rest
                .strip_suffix(')')
                .filter(|content| !content.is_empty())?;
            json!({ "toolName": name, "ruleContent": content })
        }
        None => json!({ "toolName": text.trim() }),
    };
    let name = rule["toolName"].as_str()?;
    (!name.is_empty() && !name.contains(|c: char| c.is_whitespace() || c == ')')).then(|| {
        json!({
            "type": "addRules",
            "rules": [rule],
            "behavior": "allow",
            "destination": SCOPES[scope].0,
        })
    })
}

type Answering = Rc<dyn Fn(Answer, &mut App)>;

pub type Keys = (&'static str, &'static str);
pub const LETTERS: Keys = ("A", "D");
pub const WITH_ALT: Keys = ("Alt+Y", "Alt+N");

struct Here {
    agent: Agent,
    why: Option<String>,
    lasting: Vec<(String, String)>,
    kept: Option<&'static str>,
    answer: Answering,
}

pub struct RequestCard {
    hub: Entity<Hub>,
    here: Option<Here>,
    text: f32,
    request: PendingDecision,
    questions: Vec<Question>,
    picked: Vec<Vec<String>>,
    other: Vec<Entity<InputState>>,
    pointed: Option<(usize, usize)>,
    feedback: Entity<InputState>,
    rule: Entity<InputState>,
    scope: usize,
    has_rule: bool,
    further: Vec<(String, Value)>,
    choosing: bool,
    is_only_shown: bool,
    sending: bool,
    body: Option<Body>,
    proposal: Option<Entity<Proposal>>,
    plan: Option<Entity<Plan>>,
    secrets: bool,
    masked: bool,
    danger: Option<String>,
    armed: Option<Instant>,
    came: Instant,
    keys: Option<Keys>,
    is_low: Rc<Cell<bool>>,
    scroll: ScrollHandle,
    seen: Rc<Cell<(Pixels, bool, bool)>>,
    _feedback: Subscription,
    _altered: Option<[Subscription; 2]>,
}

impl RequestCard {
    pub fn new(
        hub: Entity<Hub>,
        request: PendingDecision,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (proposal, plan) = hub.update(cx, |hub, cx| {
            (
                hub.proposal_of(&request, cx),
                hub.proposed_plan(&request, cx),
            )
        });
        Self::of(hub, request, (proposal, plan), window, cx)
    }

    fn of(
        hub: Entity<Hub>,
        request: PendingDecision,
        (proposal, plan): (Option<Entity<Proposal>>, Option<Entity<Plan>>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let card = cx.weak_entity();
        if let Some(proposal) = &proposal {
            proposal.update(cx, |proposal, _| proposal.cards.push(card.clone()));
        }
        if let Some(plan) = &plan {
            plan.update(cx, |plan, _| plan.join(card));
        }
        let questions = questions(&request);
        let (rule, scope) = suggested(&request);
        let feedback = cx
            .new(|cx| InputState::new(window, cx).placeholder("Say what to do instead (optional)"));
        let (mut picked, mut other) = (Vec::new(), Vec::new());
        for question in &questions {
            let (chosen, written) =
                question
                    .default
                    .iter()
                    .cloned()
                    .partition::<Vec<_>, _>(|label| {
                        question.options.iter().any(|[known, ..]| known == label)
                    });
            let words = match (question.options.is_empty(), question.is_optional) {
                (false, _) => "Another answer",
                (true, false) => "Your answer",
                (true, true) => "Your answer (optional)",
            };
            picked.push(chosen);
            other.push(cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(words)
                    .default_value(written.join(", "))
            }));
        }
        let mut this = Self {
            _feedback: cx.subscribe(&feedback, |this, _, event, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.deny(false, cx);
                }
            }),
            _altered: proposal.as_ref().map(|proposal| {
                [
                    cx.observe(proposal, |_, _, cx| cx.notify()),
                    cx.subscribe(proposal, |this, _, _: &Rewritten, cx| this.read_body(cx)),
                ]
            }),
            proposal,
            plan,
            body: None,
            secrets: has_secrets(&request),
            masked: true,
            danger: (request.kind == PermissionKind::Tool)
                .then(|| {
                    risk::reason(
                        &request.tool_name,
                        &request.tool_input,
                        request.cwd.as_deref(),
                    )
                })
                .flatten(),
            armed: None,
            came: Instant::now(),
            is_low: Rc::default(),
            scroll: ScrollHandle::new(),
            seen: Rc::default(),
            keys: None,
            here: None,
            text: 13.,
            hub,
            rule: cx.new(|cx| InputState::new(window, cx).default_value(rule)),
            scope,
            has_rule: true,
            further: further(&request),
            choosing: false,
            is_only_shown: false,
            picked,
            other,
            pointed: None,
            feedback,
            questions,
            request,
            sending: false,
        };
        this.read_body(cx);
        this
    }

    pub fn here(
        hub: Entity<Hub>,
        asked: Asked,
        (agent, session_id, cwd): (Agent, String, Option<PathBuf>),
        answer: Answering,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let proposal = (!asked.changes.is_empty()).then(|| {
            let call = (asked.tool.as_str(), &asked.input);
            cx.new(|_| Proposal::new(agent, call, asked.changes, cwd.clone()))
        });
        let plan = (asked.kind == PermissionKind::Plan).then(|| {
            let text = redact(asked.plan.as_deref().unwrap_or_default());
            cx.new(|_| Plan::asked(text, agent, cwd.clone()))
        });
        let request = PendingDecision {
            id: 0,
            session_id,
            agent_id: None,
            tool_input: tools::filled(&asked.tool, asked.input, agent, cwd.as_deref()),
            tool_name: asked.tool,
            permission_suggestions: asked.offers,
            kind: asked.kind,
            created_ms: now_ms(),
            tool_use_id: None,
            preview: String::new(),
            cwd: cwd.as_deref().map(wsl::shown),
            permission_mode: None,
            agent_type: None,
            expires_ms: 0,
            plan: asked.plan,
        };
        let has_rule = offered(&request, "addRules").next().is_some();
        Self {
            has_rule,
            here: Some(Here {
                agent,
                why: asked.why.filter(|why| !why.trim().is_empty()),
                lasting: asked.lasting,
                kept: asked.kept,
                answer,
            }),
            ..Self::of(hub, request, (proposal, plan), window, cx)
        }
    }

    pub fn only_shown(self) -> Self {
        Self {
            is_only_shown: true,
            proposal: None,
            ..self
        }
    }

    pub fn id(&self) -> u64 {
        self.request.id
    }

    fn size(&self) -> Size {
        match self.here {
            Some(_) => Size::Medium,
            None => Size::Small,
        }
    }

    fn words(&self) -> Pixels {
        px(self.text)
    }

    fn small(&self) -> Pixels {
        small(self.text)
    }

    fn quiet(&self, text: impl IntoElement, cx: &App) -> Div {
        div()
            .text_size(self.small())
            .text_color(ink(cx).muted)
            .child(text)
    }

    fn settled(&self) -> bool {
        self.came.elapsed() >= SETTLE
    }

    fn take_plan(&mut self, plan: Option<String>, cx: &mut Context<Self>) {
        self.request.plan = plan;
        self.secrets = has_secrets(&self.request);
        self.follow_plan(cx);
        cx.notify();
    }

    fn plan_text(&self) -> String {
        self.readable(self.request.plan.as_deref().unwrap_or_default())
    }

    fn follow_plan(&self, cx: &mut Context<Self>) {
        if let Some(plan) = &self.plan {
            let text = self.plan_text();
            plan.update(cx, |plan, cx| plan.say(text, cx));
        }
    }

    pub fn keep_planning(&mut self, notes: String, cx: &mut Context<Self>) -> bool {
        let is_ready = !self.sending && self.settled();
        let message = Some(notes);
        self.decide(Decision::Deny { message }, cx);
        is_ready
    }

    pub fn has_open_proposal(&self, cx: &App) -> bool {
        let proposal = self.proposal.as_ref();
        proposal.is_some_and(|proposal| proposal.read(cx).is_open)
    }

    fn decide(&mut self, decision: Decision, cx: &mut Context<Self>) {
        if self.sending || !self.settled() {
            return;
        }
        self.sending = true;
        cx.notify();
        if let Some(here) = &self.here {
            let answering = here.answer.clone();
            return answering(
                match decision {
                    Decision::Deny { message } => Answer::Deny {
                        message,
                        stop: false,
                    },
                    Decision::DenyAndStop { message } => Answer::Deny {
                        message,
                        stop: true,
                    },
                    Decision::Answer { answers } => Answer::Answers(answers),
                    Decision::AllowAlways { permissions } => Answer::Rules(permissions),
                    Decision::AllowWithInput { input } => Answer::Changed(input),
                    _ => Answer::Allow,
                },
                cx,
            );
        }
        let request = Request::Decide {
            id: self.request.id,
            decision,
        };
        let home = self.hub.read(cx).paths.beacon.clone();
        let deciding = async move { ask(&home, &request) };
        spawn_then(cx, deciding, |this, answer, cx| {
            this.sending = false;
            if let Err(error) = answer {
                this.hub.fail(error, cx);
            }
            cx.notify();
        })
        .detach();
    }

    fn can_allow(&self, cx: &App) -> bool {
        let proposal = self.proposal.as_ref();
        !unread(&self.request) && proposal.is_none_or(|proposal| proposal.read(cx).can_allow())
    }

    fn allowed(&self, cx: &mut Context<Self>) -> Option<Decision> {
        let Some(proposal) = &self.proposal else {
            return Some(Decision::Allow);
        };
        let allowed = proposal.update(cx, Proposal::allowed);
        allowed.map_err(|told| self.hub.fail(told, cx)).ok()
    }

    fn allows_as_asked(&self, cx: &mut Context<Self>) -> bool {
        matches!(self.allowed(cx), Some(Decision::Allow))
    }

    fn altered<'a>(&self, cx: &'a App) -> Option<&'a Value> {
        self.proposal.as_ref()?.read(cx).altered()
    }

    pub fn is_armed(&self) -> bool {
        self.armed.is_some()
    }

    pub fn allow(&mut self, cx: &mut Context<Self>) {
        if !self.settled() || !self.can_allow(cx) {
            return;
        }
        match self.armed {
            None if self.danger.is_some() => {
                self.armed = Some(Instant::now());
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(ARMED).await;
                    this.update(cx, |this, cx| {
                        this.armed = None;
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
                cx.notify();
            }
            Some(since) if since.elapsed() < SETTLE => {}
            _ => {
                if let Some(decision) = self.allowed(cx) {
                    self.decide(decision, cx);
                }
            }
        }
    }

    fn allow_from_now_on(&mut self, key: String, cx: &mut Context<Self>) {
        let is_open = !self.sending && self.settled() && self.allows_as_asked(cx);
        if let Some(here) = self.here.as_ref().filter(|_| is_open) {
            let answering = here.answer.clone();
            self.sending = true;
            cx.notify();
            answering(Answer::Lasting(key), cx);
        }
    }

    fn turn_mask(&mut self, cx: &mut Context<Self>) {
        self.masked = !self.masked;
        self.follow_plan(cx);
        self.read_body(cx);
    }

    fn read_body(&mut self, cx: &mut Context<Self>) {
        if self.request.kind == PermissionKind::Tool {
            let mut request = self.request.clone();
            if let Some(input) = self.altered(cx) {
                request.tool_input = input.clone();
            }
            self.body = Some(Body::of(&request, self.masked, cx));
        }
        cx.notify();
    }

    fn whole_change(&self, cx: &mut Context<Self>) -> Option<Button> {
        let proposal = self.proposal.clone()?;
        Some(
            Button::new("whole-change")
                .with_size(self.size())
                .label("Open the whole change")
                .on_click(cx.listener(move |this, _, _, cx| {
                    let open = open_proposal(&proposal, cx);
                    this.hub.open(open, cx);
                })),
        )
    }

    fn whole_plan(&self, cx: &mut Context<Self>) -> Option<Button> {
        let plan = self.plan.as_ref()?.downgrade();
        (!unread(&self.request)).then(|| {
            Button::new("open-plan")
                .with_size(self.size())
                .label("Read the plan")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.hub.open(Open::Plan(plan.clone()), cx);
                }))
        })
    }

    fn told_of_change(&self, cx: &App) -> Option<&'static str> {
        let proposal = self.proposal.as_ref()?.read(cx);
        match proposal.is_nothing() {
            true => Some("All parts rejected"),
            false => proposal.altered().map(|_| "Changed by you"),
        }
    }

    fn readable(&self, text: &str) -> String {
        if self.masked {
            redact(text)
        } else {
            text.to_owned()
        }
    }

    fn is_choosing(&self, cx: &App) -> bool {
        self.choosing && self.altered(cx).is_none()
    }

    fn stops_choosing(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.is_choosing(cx) {
            return false;
        }
        self.choosing = false;
        if self.rule.focus_handle(cx).contains_focused(window, cx) {
            window.focus(&self.feedback.focus_handle(cx), cx);
        }
        cx.notify();
        true
    }

    fn press(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.sending || self.is_choosing(cx) || !self.settled() {
            return;
        }
        match key {
            "a" if self.request.kind == PermissionKind::Question => self.send_answers(cx),
            "a" => self.allow(cx),
            "d" => self.deny(false, cx),
            _ if self.request.kind == PermissionKind::Question => {
                let at = self.asks_now();
                let option = key.parse::<usize>().ok().and_then(|number| {
                    let options = &self.questions.get(at)?.options;
                    let [label, ..] = options.get(number.checked_sub(1)?)?;
                    Some(label.clone())
                });
                if let Some(label) = option {
                    self.pointed = None;
                    self.pick(at, label, cx);
                }
            }
            _ => window.focus(&self.feedback.focus_handle(cx), cx),
        }
    }

    fn asks_now(&self) -> usize {
        let mut asked = self.picked.iter().zip(&self.questions);
        let open =
            asked.position(|(picked, question)| picked.is_empty() && !question.options.is_empty());
        open.unwrap_or(self.picked.len().saturating_sub(1))
    }

    fn pick(&mut self, at: usize, label: String, cx: &mut Context<Self>) {
        let picked = &mut self.picked[at];
        if picked.contains(&label) {
            picked.retain(|other| *other != label);
        } else {
            if !self.questions[at].several {
                picked.clear();
            }
            picked.push(label);
        }
        cx.notify();
    }

    fn markdown(&self, id: impl Into<ElementId>, text: &str) -> TextView {
        let hub = self.hub.clone();
        let folder = self.request.cwd.as_deref().map(PathBuf::from);
        TextView::markdown(id, self.readable(text))
            .image_source(|link| linked(link, None))
            .on_link_click(on_link(hub, folder))
    }

    fn previewed(&self, at: usize) -> Option<usize> {
        let options = &self.questions[at].options;
        let pointed = self.pointed.filter(|(asked, _)| *asked == at);
        let picked = self.picked[at].last();
        pointed
            .map(|(_, index)| index)
            .into_iter()
            .chain(options.iter().position(|[label, ..]| Some(label) == picked))
            .chain(0..options.len())
            .find(|&index| !options[index][2].trim().is_empty())
    }

    fn preview(&self, at: usize, shown: usize, cx: &App) -> Div {
        let options = &self.questions[at].options;
        let [label, _, preview] = &options[shown];
        let id = at * 100 + shown;
        let line = self.small() * 1.5;
        let lines = options.iter().map(|[.., preview]| preview.lines().count());
        v_flex()
            .flex_grow(1.)
            .flex_basis(px(340.))
            .min_w_0()
            .gap_1p5()
            .child(self.quiet(label.clone(), cx).truncate())
            .child(
                div()
                    .id(("preview", id))
                    .h((line * lines.max().unwrap_or_default() as f32 + px(22.)).min(px(320.)))
                    .p_2()
                    .pr_3()
                    .pb_3()
                    .rounded(corner(6.))
                    .border_1()
                    .border_color(ink(cx).outline)
                    .scrolls()
                    .along(ScrollbarAxis::Both)
                    .text_size(self.small())
                    .line_height(line)
                    .map(|this| {
                        if preview.lines().any(|line| line.starts_with("```")) {
                            return this.child(self.markdown(("preview-text", id), preview));
                        }
                        this.flex().items_start().child(
                            div()
                                .flex_none()
                                .font_family(mono(cx))
                                .whitespace_nowrap()
                                .child(self.readable(preview)),
                        )
                    }),
            )
    }

    fn send_answers(&mut self, cx: &mut Context<Self>) {
        if let Some(answers) = answers(&self.questions, &self.all_picked(cx)) {
            self.decide(Decision::Answer { answers }, cx);
        }
    }

    pub fn deny(&mut self, stop: bool, cx: &mut Context<Self>) {
        let message = Some(self.feedback.read(cx).value().trim().to_owned())
            .filter(|message| !message.is_empty());
        self.decide(
            if stop {
                Decision::DenyAndStop { message }
            } else {
                Decision::Deny { message }
            },
            cx,
        );
    }

    fn permissions(&self, cx: &App) -> Option<Vec<Value>> {
        let rule = match self.has_rule {
            true => Some(rule(&self.rule.read(cx).value(), self.scope)?),
            false => None,
        };
        let further = self.further.iter().map(|(_, update)| {
            let mut update = update.clone();
            update["destination"] = SCOPES[self.scope].0.into();
            update
        });
        Some(rule.into_iter().chain(further).collect())
    }

    fn always(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        v_flex()
            .flex_shrink_0()
            .gap_2()
            .p_3()
            .rounded(corner(8.))
            .border_1()
            .border_color(ink.outline_strong)
            .child(self.quiet(
                match self.has_rule {
                    true => "Always allow what matches",
                    false => "Always allow",
                },
                cx,
            ))
            .when(self.has_rule, |this| {
                this.child(Input::new(&self.rule).small().font_family(mono(cx)))
            })
            .children(self.further.iter().map(|(words, _)| {
                div()
                    .text_size(self.small())
                    .font_family(mono(cx))
                    .child(words.clone())
            }))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .children(SCOPES.iter().enumerate().map(|(at, (_, label, _))| {
                        let on = self.scope == at;
                        div()
                            .id(*label)
                            .pressable(*label, ink)
                            .aria_selected(on)
                            .h(px(24.))
                            .px_2()
                            .flex()
                            .items_center()
                            .rounded(corner(6.))
                            .border_1()
                            .border_color(if on { ink.text } else { ink.outline_strong })
                            .text_size(self.small())
                            .text_color(if on { ink.text } else { ink.muted })
                            .cursor_pointer()
                            .hover(|style| style.bg(ink.raised))
                            .child(*label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.scope = at;
                                cx.notify();
                            }))
                    })),
            )
            .child(self.quiet(SCOPES[self.scope].2, cx))
    }

    fn always_buttons(&self, cx: &mut Context<Self>) -> Div {
        let permissions = self.permissions(cx);
        h_flex()
            .gap_2()
            .child(
                Button::new("always-allow")
                    .label("Always allow")
                    .with_size(self.size())
                    .primary()
                    .loading(self.sending)
                    .disabled(permissions.is_none())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(permissions) = permissions.clone()
                            && this.allows_as_asked(cx)
                        {
                            this.decide(Decision::AllowAlways { permissions }, cx);
                        }
                    })),
            )
            .child(
                Button::new("not-always")
                    .label("Back")
                    .with_size(self.size())
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.choosing = false;
                        cx.notify();
                    })),
            )
    }

    fn asked_at(&self, cx: &App) -> usize {
        let why = self.here.as_ref().and_then(|here| here.why.as_ref());
        let before = [why.is_some(), self.is_choosing(cx)];
        let is_low = self.is_low.get();
        1 + before
            .into_iter()
            .filter(|is_there| *is_there && is_low)
            .count()
    }

    fn hint(&self, key: String, cx: &App) -> Div {
        div()
            .font_family(mono(cx))
            .text_size(px(if self.here.is_some() { 13. } else { 12. }))
            .opacity(0.9)
            .child(key)
    }

    fn all_picked(&self, cx: &App) -> Vec<Vec<String>> {
        self.picked
            .iter()
            .zip(&self.other)
            .map(|(picked, other)| {
                let other = other.read(cx).value().trim().to_owned();
                picked
                    .iter()
                    .cloned()
                    .chain((!other.is_empty()).then_some(other))
                    .collect()
            })
            .collect()
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        match self.request.kind {
            PermissionKind::Plan => v_flex()
                .gap_2()
                .child(if unread(&self.request) {
                    self.quiet("Plan still loading. Read it in the session", cx)
                        .into_any_element()
                } else {
                    div()
                        .id("plan")
                        .max_h(px(320.))
                        .pr_3()
                        .scrolls()
                        .child(self.markdown(
                            "plan-text",
                            self.request.plan.as_deref().unwrap_or_default(),
                        ))
                        .into_any_element()
                })
                .children(
                    self.request.tool_input["allowedPrompts"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|allowed| {
                            div().text_size(self.small()).child(self.readable(&format!(
                                "Also asks to allow {}: {}",
                                allowed["tool"].as_str().unwrap_or_default(),
                                allowed["prompt"].as_str().unwrap_or_default()
                            )))
                        }),
                )
                .into_any_element(),
            PermissionKind::Question => v_flex()
                .gap_3()
                .children(self.questions.iter().enumerate().map(|(at, question)| {
                    let options = question
                        .options
                        .iter()
                        .enumerate()
                        .map(|(index, [label, about, _])| {
                            let chosen = self.picked[at].contains(label);
                            let label = label.clone();
                            let has_key = self.here.is_some() && at == self.asks_now();
                            h_flex()
                                .id(at * 100 + index)
                                .pressable(label.clone(), ink)
                                .aria_selected(chosen)
                                .items_start()
                                .gap_2()
                                .p_2()
                                .rounded(corner(6.))
                                .border_1()
                                .border_color(if chosen { ink.text } else { ink.outline_strong })
                                .cursor_pointer()
                                .hover(|style| style.bg(ink.raised))
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .child(div().text_size(self.words()).child(label.clone()))
                                        .when(!about.is_empty(), |this| {
                                            this.child(self.quiet(about.clone(), cx))
                                        }),
                                )
                                .when(chosen, |this| this.child(icon(IconName::Check, 13.)))
                                .when(has_key && index < 9, |this| {
                                    this.child(self.hint(format!("Alt+{}", index + 1), cx))
                                })
                                .on_hover(cx.listener(move |this, inside, _, cx| {
                                    if *inside {
                                        this.pointed = Some((at, index));
                                        cx.notify();
                                    }
                                }))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.pick(at, label.clone(), cx);
                                }))
                        })
                        .collect::<Vec<_>>();
                    v_flex()
                        .gap_1p5()
                        .child(
                            div()
                                .text_size(self.words())
                                .child(self.readable(&question.text)),
                        )
                        .map(|this| match self.previewed(at) {
                            None => this.children(options),
                            Some(shown) => this.child(
                                h_flex()
                                    .id(("previewed", at))
                                    .flex_wrap()
                                    .items_start()
                                    .gap_3()
                                    .on_hover(cx.listener(|this, inside, _, cx| {
                                        if !inside {
                                            this.pointed = None;
                                            cx.notify();
                                        }
                                    }))
                                    .child(
                                        v_flex()
                                            .flex_grow(1.)
                                            .flex_basis(px(240.))
                                            .min_w_0()
                                            .gap_1p5()
                                            .children(options),
                                    )
                                    .child(self.preview(at, shown, cx)),
                            ),
                        })
                        .when(!question.is_fixed, |this| {
                            this.child(Input::new(&self.other[at]).with_size(self.size()))
                        })
                }))
                .into_any_element(),
            PermissionKind::Tool => self
                .body
                .as_ref()
                .map_or_else(div, |body| body.show(self.small(), cx))
                .into_any_element(),
        }
    }
}

impl Render for RequestCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        if self.here.is_some() {
            self.text = hub.settings.conversation_text_size;
        }
        let about = self.here.is_none().then(|| {
            hub.live
                .asking(&self.request.session_id)
                .map(|session| session.title.clone())
                .into_iter()
                .chain(facts(&self.request, &hub.paths.home, now_ms()))
                .collect::<Vec<_>>()
                .join(" · ")
        });
        let kind = self.request.kind;
        let agent = self.here.as_ref().map_or(Agent::Claude, |here| here.agent);
        let agent = agent.name();
        let asks = self.request.tool_input["from"].as_str().unwrap_or(agent);
        let title = match kind {
            PermissionKind::Tool => format!("Allow {}?", self.request.tool_name),
            PermissionKind::Question => format!("{asks} has a question"),
            PermissionKind::Plan => format!("{agent} has a plan ready"),
        };
        let why = self.here.as_ref().and_then(|here| here.why.clone());
        let kept = self.here.as_ref().and_then(|here| here.kept);
        let kept = kept.filter(|_| self.danger.is_none());
        let is_answered = answers(&self.questions, &self.all_picked(cx)).is_some();
        let is_choosing = !self.is_only_shown && self.is_choosing(cx);
        let has_feedback = !self.is_only_shown && !is_choosing && kind != PermissionKind::Question;
        let is_low = self.is_low.get();
        let lowest = if is_choosing { LOW_CHOOSING } else { LOW };
        let card = follow_size(v_flex(), move |size| size.height < lowest, &self.is_low, cx);
        let (scroll, seen, own) = (self.scroll.clone(), self.seen.clone(), cx.entity_id());
        let asked_at = self.asked_at(cx);
        let [form, form_below] =
            [is_low, !is_low].map(|is_here| (is_choosing && is_here).then(|| self.always(cx)));
        let why = why.map(|why| self.quiet(self.readable(&why), cx).flex_shrink_0());
        let body = div().flex_shrink_0().child(self.body(cx));
        arriving(card, self.came, window, cx)
            .when(is_choosing, |this| {
                this.capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" && this.stops_choosing(window, cx) {
                        cx.stop_propagation();
                    }
                }))
            })
            .min_h_0()
            .gap_3()
            .p_4()
            .border_l_2()
            .border_color(ink.warning)
            .child(
                v_flex()
                    .min_h_0()
                    .mr(px(-12.))
                    .child(
                        v_flex()
                            .id("read")
                            .min_h_0()
                            .scrolls_by(&self.scroll)
                            .pr(px(12.))
                            .gap_3()
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .items_start()
                                    .gap_2()
                                    .child(div().pt(px(4.)).child(super::state_mark(
                                        crate::live::Activity::NeedsYou,
                                        cx,
                                    )))
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .font_semibold()
                                                    .text_size(self.words())
                                                    .child(title),
                                            )
                                            .children(
                                                about.map(|about| self.quiet(about, cx).truncate()),
                                            )
                                            .children(
                                                self.told_of_change(cx)
                                                    .map(|told| self.quiet(told, cx).truncate()),
                                            ),
                                    )
                                    .children(self.whole_change(cx))
                                    .children(self.whole_plan(cx))
                                    .when(self.secrets, |this| {
                                        this.child(
                                            tool(
                                                "secrets",
                                                if self.masked {
                                                    IconName::Eye
                                                } else {
                                                    IconName::EyeOff
                                                },
                                                if self.masked {
                                                    "Show secrets"
                                                } else {
                                                    "Hide secrets"
                                                },
                                            )
                                            .on_click(
                                                cx.listener(|this, _, _, cx| this.turn_mask(cx)),
                                            ),
                                        )
                                    }),
                            )
                            .map(|this| match is_low {
                                true => this.children(why).child(body),
                                false => this.child(
                                    v_flex()
                                        .id("asked")
                                        .min_h(px(40.))
                                        .mr(px(-12.))
                                        .pr(px(12.))
                                        .scrolls()
                                        .gap_3()
                                        .children(why)
                                        .child(body),
                                ),
                            })
                            .children(form)
                            .when(has_feedback, |this| {
                                this.child(
                                    div()
                                        .flex_shrink_0()
                                        .child(Input::new(&self.feedback).with_size(self.size())),
                                )
                            }),
                    )
                    .on_prepaint(move |bounds, _, cx| {
                        let now = (bounds.size.height, is_low, is_choosing);
                        if seen.replace(now) != now {
                            scroll.scroll_to_item(asked_at);
                            cx.defer(move |cx| cx.notify(own));
                        }
                    }),
            )
            .children(form_below)
            .children(self.danger.clone().map(|reason| {
                h_flex()
                    .flex_shrink_0()
                    .gap_1p5()
                    .text_size(self.small())
                    .text_color(ink.danger)
                    .child(icon(IconName::TriangleAlert, 12.))
                    .child(
                        div()
                            .min_w_0()
                            .child(format!("Risk of data loss or damage: {reason}")),
                    )
            }))
            .map(|this| {
                if self.is_only_shown {
                    return this;
                }
                if is_choosing {
                    return this.child(self.always_buttons(cx).flex_shrink_0());
                }
                this.child(self.buttons(kind, is_answered, cx).flex_shrink_0())
                    .children(kept.map(|kept| self.quiet(kept, cx).flex_shrink_0()))
            })
    }
}

impl RequestCard {
    fn buttons(&self, kind: PermissionKind, is_answered: bool, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let hint = |key: &str| self.hint(key.to_owned(), cx);
        let allow = self.keys.map(|(allow, _)| hint(allow));
        let deny = self.keys.map(|(_, deny)| hint(deny));
        let is_altered = self.altered(cx).is_some();
        h_flex()
            .flex_wrap()
            .gap_2()
            .text_color(ink.text)
            .map(|this| match kind {
                PermissionKind::Question => this.child(
                    Button::new("answer")
                        .primary()
                        .with_size(self.size())
                        .label("Send answer")
                        .children(allow.filter(|_| self.here.is_some()))
                        .loading(self.sending)
                        .disabled(!is_answered)
                        .on_click(cx.listener(|this, _, _, cx| this.send_answers(cx))),
                ),
                _ => this
                    .child(
                        Button::new("allow")
                            .map(|button| {
                                if self.armed.is_some() {
                                    button.danger()
                                } else {
                                    button.primary()
                                }
                            })
                            .with_size(self.size())
                            .label(match kind {
                                PermissionKind::Plan => "Approve plan",
                                _ if self.armed.is_some() => "Press again to allow",
                                _ => "Allow",
                            })
                            .children(allow)
                            .loading(self.sending)
                            .disabled(!self.can_allow(cx))
                            .on_click(cx.listener(|this, _, _, cx| this.allow(cx))),
                    )
                    .children(
                        self.here
                            .iter()
                            .filter(|_| self.danger.is_none() && !is_altered)
                            .flat_map(|here| &here.lasting)
                            .map(|(key, label)| {
                                let lasting = key.clone();
                                Button::new(SharedString::from(format!("lasting-{key}")))
                                    .max_w_full()
                                    .with_size(self.size())
                                    .label(label.clone())
                                    .tooltip(label.clone())
                                    .disabled(self.sending)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.allow_from_now_on(lasting.clone(), cx);
                                    }))
                            }),
                    )
                    .when(
                        kind == PermissionKind::Tool
                            && self.danger.is_none()
                            && !is_altered
                            && (self.has_rule || !self.further.is_empty()),
                        |this| {
                            this.child(
                                Button::new("always")
                                    .with_size(self.size())
                                    .label("Always allow…")
                                    .disabled(self.sending)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.choosing = true;
                                        if this.has_rule {
                                            window.focus(&this.rule.focus_handle(cx), cx);
                                        }
                                        cx.notify();
                                    })),
                            )
                        },
                    ),
            })
            .child(
                Button::new("deny")
                    .with_size(self.size())
                    .label(if kind == PermissionKind::Plan {
                        "Keep planning"
                    } else {
                        "Deny"
                    })
                    .children(deny)
                    .disabled(self.sending)
                    .on_click(cx.listener(|this, _, _, cx| this.deny(false, cx))),
            )
            .when(kind == PermissionKind::Tool, |this| {
                this.child(
                    Button::new("stop")
                        .with_size(self.size())
                        .label("Deny and stop")
                        .disabled(self.sending)
                        .on_click(cx.listener(|this, _, _, cx| this.deny(true, cx))),
                )
            })
    }
}

pub fn sync<V: 'static>(
    cards: &mut Vec<Entity<RequestCard>>,
    hub: &Entity<Hub>,
    concerns: impl Fn(&Hub, &str) -> bool,
    keys: Option<Keys>,
    window: &mut Window,
    cx: &mut Context<V>,
) {
    let known = hub.read(cx);
    let live = &known.live;
    let wanted = live
        .requests
        .iter()
        .filter(|request| {
            let asking = live.asking(&request.session_id);
            concerns(
                known,
                asking.map_or(&request.session_id, |asking| &asking.id),
            )
        })
        .cloned()
        .collect::<Vec<_>>();
    let count = cards.len();
    cards.retain(|card| {
        let id = card.read(cx).id();
        wanted.iter().any(|request| request.id == id)
    });
    let mut moved = cards.len() != count;
    for request in wanted {
        match cards
            .iter()
            .find(|card| card.read(cx).id() == request.id)
            .cloned()
        {
            None => cards.push(cx.new(|cx| RequestCard::new(hub.clone(), request, window, cx))),
            Some(card) if card.read(cx).request.plan != request.plan => {
                card.update(cx, |card, cx| card.take_plan(request.plan, cx));
            }
            Some(_) => continue,
        }
        moved = true;
    }
    if moved {
        settle(cards, cx);
    }
    show_keys(cards, keys, cx);
}

pub fn show_keys(cards: &[Entity<RequestCard>], keys: Option<Keys>, cx: &mut App) {
    for (at, card) in cards.iter().enumerate() {
        let keys = keys.filter(|_| at == 0);
        if card.read(cx).keys != keys {
            card.update(cx, |card, cx| {
                card.keys = keys;
                card.came = Instant::now();
                cx.notify();
            });
        }
    }
}

pub fn settle(cards: &[Entity<RequestCard>], cx: &mut App) {
    for card in cards {
        card.update(cx, |card, _| card.came = Instant::now());
    }
}

fn unread(request: &PendingDecision) -> bool {
    request.kind == PermissionKind::Plan
        && request
            .plan
            .as_deref()
            .is_none_or(|plan| plan.trim().is_empty())
}

pub fn stop_choosing(cards: &[Entity<RequestCard>], window: &mut Window, cx: &mut App) -> bool {
    let mut cards = cards.iter();
    cards.any(|card| card.update(cx, |card, cx| card.stops_choosing(window, cx)))
}

pub fn press(
    cards: &[Entity<RequestCard>],
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut App,
) {
    let key = event.keystroke.key.as_str();
    if key == "escape" && stop_choosing(cards, window, cx) {
        return cx.stop_propagation();
    }
    let first = cards.first().filter(|card| {
        let card = card.read(cx);
        let is_known = match card.request.kind {
            PermissionKind::Question => {
                card.here.is_some() && (matches!(key, "a" | "d") || key.parse::<u8>().is_ok())
            }
            _ => matches!(key, "a" | "d" | "m"),
        };
        is_known && !event.is_held && !event.keystroke.modifiers.modified()
    });
    if let Some(card) = first {
        cx.stop_propagation();
        card.update(cx, |card, cx| card.press(key, window, cx));
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::ui::session::tests::Told;
    use gpui_kit::component::diff::DiffState;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::cell::RefCell;
    use std::prelude::v1::test;

    pub fn request(tool: &str, input: Value) -> PendingDecision {
        serde_json::from_value(json!({
            "id": 1,
            "session_id": "a",
            "agent_id": null,
            "tool_name": tool,
            "tool_input": input,
            "permission_suggestions": null,
            "kind": "tool",
            "created_ms": 0,
            "tool_use_id": null,
        }))
        .unwrap()
    }

    pub fn shows_what_it_asks(card: &Entity<RequestCard>, cx: &App) -> bool {
        let card = card.read(cx);
        let at = card.asked_at(cx);
        let (room, asked) = (
            card.scroll.bounds(),
            card.scroll.bounds_for_item(at).unwrap(),
        );
        let top = asked.top() + card.scroll.offset().y;
        top >= room.top() - px(1.) && top + px(20.) <= room.bottom()
    }

    pub fn choose_always(card: &Entity<RequestCard>, chooses: bool, cx: &mut App) {
        card.update(cx, |card, cx| {
            card.choosing = chooses;
            cx.notify();
        });
    }

    pub fn chooses(card: &Entity<RequestCard>, cx: &App) -> bool {
        card.read(cx).choosing
    }

    pub fn always_allow(card: &Entity<RequestCard>, cx: &mut App) {
        card.update(cx, |card, cx| {
            card.allow_from_now_on("acceptEdits".to_owned(), cx);
        });
    }

    pub fn proposal_on(card: &Entity<RequestCard>, cx: &App) -> Option<Entity<Proposal>> {
        card.read(cx).proposal.clone()
    }

    pub fn diff_on(card: &Entity<RequestCard>, cx: &App) -> Option<Entity<DiffState>> {
        match &card.read(cx).body {
            Some(Body::Change { diff, .. }) => Some(diff.clone()),
            _ => None,
        }
    }

    pub fn plan_on(card: &Entity<RequestCard>, cx: &App) -> Option<Entity<Plan>> {
        card.read(cx).plan.clone()
    }

    #[gpui_kit::test]
    fn the_keys_allow_only_what_was_there_long_enough_to_read(cx: &mut TestAppContext) {
        let told = Told::new("allowing", cx);
        let answers = Rc::<RefCell<Vec<Answer>>>::default();
        let [plain, risky, plan] = [
            (PermissionKind::Tool, "echo plum"),
            (PermissionKind::Tool, "rm -rf plums"),
            (PermissionKind::Plan, ""),
        ]
        .map(|(kind, command)| {
            let asked = Asked {
                key: "1".to_owned(),
                kind,
                tool: "Bash".to_owned(),
                input: json!({ "command": command }),
                changes: Vec::new(),
                why: None,
                plan: None,
                lasting: Vec::new(),
                offers: Value::Null,
                kept: None,
                helper: None,
            };
            let (hub, heard) = (told.hub.clone(), answers.clone());
            let answer: Answering = Rc::new(move |answer, _| heard.borrow_mut().push(answer));
            told.cx.update(|window, cx| {
                let about = (Agent::Claude, "gate".to_owned(), None);
                [cx.new(|cx| RequestCard::here(hub, asked, about, answer, window, cx))]
            })
        });
        let event = KeyDownEvent {
            keystroke: Keystroke::parse("a").unwrap(),
            is_held: false,
            prefer_character_input: false,
        };
        let mut allows = |card: &[Entity<RequestCard>], plan: Option<&str>| {
            told.cx.update(|window, cx| {
                if let Some(plan) = plan {
                    card[0].update(cx, |card, cx| card.take_plan(Some(plan.to_owned()), cx));
                    settle(card, cx);
                }
                press(card, &event, window, cx);
            });
            answers.borrow_mut().pop() == Some(Answer::Allow)
        };
        let wait = || std::thread::sleep(SETTLE + Duration::from_millis(50));
        assert!(!allows(&plain, None) && !allows(&risky, None));
        wait();
        assert!(allows(&plain, None) && !allows(&plain, None));
        assert!(!allows(&risky, None) && !allows(&risky, None));
        wait();
        assert!(allows(&risky, None));
        assert!(!allows(&plan, None) && !allows(&plan, Some("# Paint the gate")));
        wait();
        assert!(allows(&plan, None));
        drop((plain, risky, plan));
        told.end();
    }

    #[gpui_kit::test]
    fn a_preview_stands_beside_the_choices_or_below_them(cx: &mut TestAppContext) {
        let mut told = Told::new("previews", cx);
        let hub = told.hub.clone();
        let card = told.cx.update(|window, cx| {
            let choices = json!([
                { "label": "Wide", "description": "For carts" },
                { "label": "Narrow", "preview": "|  |\n|  |\n|  |" },
                { "label": "Round", "preview": "```\n( )\n```" },
            ]);
            let mut asked = request(
                "AskUserQuestion",
                json!({ "questions": [
                    { "question": "Which gate?", "options": choices },
                    { "question": "Which colour?", "options": [{ "label": "Plum" }] },
                ] }),
            );
            asked.kind = PermissionKind::Question;
            cx.new(|cx| RequestCard::new(hub, asked, window, cx))
        });
        told.show(&card);
        let shown = |cx: &VisualTestContext| card.read_with(cx, |card, _| card.previewed(0));
        for (width, is_beside) in [(1000., true), (400., false)] {
            told.cx.simulate_resize(size(px(width), px(900.)));
            let mut point_at = |x: f32, y: f32| {
                let place = point(px(x), px(y));
                told.cx
                    .simulate_mouse_move(place, None, Modifiers::default());
                shown(told.cx)
            };
            assert_eq!(point_at(1., 1.), Some(1));
            let mut rows = (0..90).map(|row| row as f32 * 10.);
            let round = rows.find(|&y| point_at(60., y) == Some(2)).unwrap() + 5.;
            assert_eq!(point_at(60., round), Some(2));
            assert_eq!(point_at(width - 60., round), Some(2));
            assert_eq!(point_at(1., 1.), Some(1));
            let beside = if is_beside { 1 } else { 2 };
            assert_eq!(point_at(width - 60., round), Some(beside));
            point_at(1., 1.);
        }
        for (label, preview) in [("Round", 2), ("Wide", 1), ("Narrow", 1)] {
            card.update(told.cx, |card, cx| card.pick(0, label.to_owned(), cx));
            assert_eq!(shown(told.cx), Some(preview));
        }
        card.read_with(told.cx, |card, _| assert_eq!(card.previewed(1), None));
        drop(card);
        told.end();
    }

    #[test]
    fn a_plan_can_only_be_approved_once_it_is_there() {
        let mut asked = request("ExitPlanMode", json!({}));
        assert!(!unread(&asked));
        asked.kind = PermissionKind::Plan;
        assert!(unread(&asked));
        asked.plan = Some(" ".to_owned());
        assert!(unread(&asked));
        asked.plan = Some("# Steps".to_owned());
        assert!(!unread(&asked));
    }

    #[test]
    fn a_rule_starts_from_the_suggestion_and_is_read_back_as_typed() {
        let suggestions = json!([
            { "type": "setMode", "mode": "acceptEdits", "destination": "session" },
            {
                "type": "addRules",
                "rules": [{ "toolName": "Bash", "ruleContent": "npm test:*" }],
                "behavior": "allow",
                "destination": "localSettings",
            },
        ]);
        let mut asked = request("Bash", json!({}));
        assert_eq!(suggested(&asked), ("Bash".to_owned(), 0));
        asked.permission_suggestions = suggestions.clone();
        assert_eq!(suggested(&asked), ("Bash(npm test:*)".to_owned(), 1));
        assert_eq!(rule("Bash(npm test:*)", 1).as_ref(), Some(&suggestions[1]));
        assert_eq!(rule("WebFetch", 3).unwrap()["destination"], "userSettings");
        for wrong in ["", "Bash(", "Bash()", "two words", "Bash(x"] {
            assert_eq!(rule(wrong, 0), None, "{wrong}");
        }
    }

    #[test]
    fn everything_else_an_offer_would_allow_is_written_out() {
        let mut asked = request("Bash", json!({}));
        assert!(further(&asked).is_empty());
        asked.permission_suggestions = json!([
            {
                "type": "addRules",
                "rules": [
                    { "toolName": "Bash", "ruleContent": "npm test:*" },
                    { "toolName": "Bash", "ruleContent": "git add:*" },
                ],
                "behavior": "allow",
                "destination": "localSettings",
            },
            { "type": "addDirectories", "directories": ["C:/shed"], "destination": "session" },
            { "type": "setMode", "mode": "acceptEdits", "destination": "session" },
        ]);
        let words = further(&asked).into_iter().map(|(words, _)| words);
        assert_eq!(
            words.collect::<Vec<_>>(),
            ["Bash(git add:*)", "Access to C:/shed"]
        );
    }

    #[gpui_kit::test]
    fn what_waits_in_the_terminal_has_no_whole_change_to_allow(cx: &mut TestAppContext) {
        let told = Told::new("terminal-change", cx);
        let oil = json!({ "file_path": "gate.rs", "old_string": "rust", "new_string": "oil" });
        let asked = crate::direct::claude::asked(&json!({ "tool": "Edit", "input": oil }));
        let opens = [false, true].map(|is_only_shown| {
            told.cx.update(|window, cx| {
                let (hub, asked) = (told.hub.clone(), asked.clone());
                let about = (Agent::Claude, "gate".to_owned(), None);
                let card = cx.new(|cx| {
                    let answer = Rc::new(|_, _: &mut App| {});
                    let card = RequestCard::here(hub, asked, about, answer, window, cx);
                    if is_only_shown {
                        card.only_shown()
                    } else {
                        card
                    }
                });
                card.update(cx, |card, cx| card.whole_change(cx).is_some())
            })
        });
        assert_eq!(opens, [true, false]);
        told.end();
    }

    #[gpui_kit::test]
    fn what_is_always_allowed_goes_back_with_its_place(cx: &mut TestAppContext) {
        let told = Told::new("always", cx);
        let answers = Rc::<RefCell<Vec<Answer>>>::default();
        let rule = json!({ "toolName": "Bash", "ruleContent": "npm test:*" });
        let asked = Asked {
            key: "1".to_owned(),
            kind: PermissionKind::Tool,
            tool: "Bash".to_owned(),
            input: json!({ "command": "npm test > ../shed/log" }),
            changes: Vec::new(),
            why: None,
            plan: None,
            lasting: Vec::new(),
            offers: json!([
                { "type": "addRules", "rules": [rule], "behavior": "allow", "destination": "localSettings" },
                { "type": "addDirectories", "directories": ["C:/shed"], "destination": "session" },
            ]),
            kept: None,
            helper: None,
        };
        let (hub, heard) = (told.hub.clone(), answers.clone());
        let answer: Answering = Rc::new(move |answer, _| heard.borrow_mut().push(answer));
        let card = told.cx.update(|window, cx| {
            let about = (Agent::Claude, "gate".to_owned(), None);
            cx.new(|cx| RequestCard::here(hub, asked, about, answer, window, cx))
        });
        let permissions = card.update(told.cx, |card, cx| {
            assert_eq!((card.scope, card.has_rule), (1, true));
            card.scope = 2;
            card.permissions(cx)
        });
        let place = "projectSettings";
        let expected = vec![
            json!({ "type": "addRules", "rules": [rule], "behavior": "allow", "destination": place }),
            json!({ "type": "addDirectories", "directories": ["C:/shed"], "destination": place }),
        ];
        assert_eq!(permissions.as_ref(), Some(&expected));
        std::thread::sleep(SETTLE + Duration::from_millis(50));
        card.update(told.cx, |card, cx| {
            let permissions = permissions.unwrap();
            card.decide(Decision::AllowAlways { permissions }, cx);
        });
        assert_eq!(answers.borrow_mut().pop(), Some(Answer::Rules(expected)));
        drop(card);
        told.end();
    }
}
