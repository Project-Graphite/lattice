use super::{Hub, icon};
use crate::live::{Question, answers, ask, questions};
use crate::theme::{MONO_FONT, ink};
use beacon_core::{Decision, PendingDecision, PermissionKind, Request};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Disableable, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

pub struct RequestCard {
    hub: Entity<Hub>,
    request: PendingDecision,
    questions: Vec<Question>,
    picked: Vec<Vec<String>>,
    other: Vec<Entity<InputState>>,
    feedback: Entity<InputState>,
    sending: bool,
}

impl RequestCard {
    pub fn new(
        hub: Entity<Hub>,
        request: PendingDecision,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let questions = questions(&request);
        Self {
            hub,
            picked: vec![Vec::new(); questions.len()],
            other: questions
                .iter()
                .map(|_| cx.new(|cx| InputState::new(window, cx).placeholder("Another answer")))
                .collect(),
            feedback: cx.new(|cx| {
                InputState::new(window, cx).placeholder("Say what to do instead (optional)")
            }),
            questions,
            request,
            sending: false,
        }
    }

    pub fn id(&self) -> u64 {
        self.request.id
    }

    fn decide(&mut self, decision: Decision, cx: &mut Context<Self>) {
        self.sending = true;
        cx.notify();
        let request = Request::Decide {
            id: self.request.id,
            decision,
        };
        let answer = cx.background_spawn(async move { ask(&request) });
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| {
                this.sending = false;
                if let Err(error) = answer {
                    this.hub.update(cx, |hub, cx| hub.fail(error, cx));
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn deny(&mut self, cx: &mut Context<Self>) {
        let message = self.feedback.read(cx).value().trim().to_owned();
        self.decide(
            Decision::Deny {
                message: (!message.is_empty()).then_some(message),
            },
            cx,
        );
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
            PermissionKind::Plan => div()
                .id("plan")
                .max_h(px(320.))
                .overflow_y_scroll()
                .child(TextView::markdown(
                    "plan-text",
                    self.request.plan.clone().unwrap_or_default(),
                ))
                .into_any_element(),
            PermissionKind::Question => v_flex()
                .gap_3()
                .children(self.questions.iter().enumerate().map(|(at, question)| {
                    v_flex()
                        .gap_1p5()
                        .child(div().text_size(px(13.)).child(question.text.clone()))
                        .children(question.options.iter().enumerate().map(
                            |(index, (label, about))| {
                                let chosen = self.picked[at].contains(label);
                                let (label, several) = (label.clone(), question.several);
                                h_flex()
                                    .id(at * 100 + index)
                                    .items_start()
                                    .gap_2()
                                    .p_2()
                                    .rounded(px(6.))
                                    .border_1()
                                    .border_color(if chosen {
                                        ink.text
                                    } else {
                                        ink.outline_strong
                                    })
                                    .cursor_pointer()
                                    .hover(|style| style.bg(ink.raised))
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .child(div().text_size(px(12.5)).child(label.clone()))
                                            .when(!about.is_empty(), |this| {
                                                this.child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .text_color(ink.muted)
                                                        .child(about.clone()),
                                                )
                                            }),
                                    )
                                    .when(chosen, |this| this.child(icon(IconName::Check, 13.)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let picked = &mut this.picked[at];
                                        if picked.contains(&label) {
                                            picked.retain(|other| *other != label);
                                        } else {
                                            if !several {
                                                picked.clear();
                                            }
                                            picked.push(label.clone());
                                        }
                                        cx.notify();
                                    }))
                            },
                        ))
                        .child(Input::new(&self.other[at]).small())
                }))
                .into_any_element(),
            PermissionKind::Tool => div()
                .id("preview")
                .max_h(px(180.))
                .overflow_y_scroll()
                .p_2()
                .rounded(px(6.))
                .bg(ink.raised)
                .font_family(MONO_FONT)
                .text_size(px(12.))
                .child(self.request.preview.clone())
                .into_any_element(),
        }
    }
}

impl Render for RequestCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let session = hub
            .live_session(&self.request.session_id)
            .map(|session| session.title.clone())
            .unwrap_or_default();
        let kind = self.request.kind;
        let title = match kind {
            PermissionKind::Tool => format!("Allow {}?", self.request.tool_name),
            PermissionKind::Question => "Claude has a question".to_owned(),
            PermissionKind::Plan => "Claude has a plan ready".to_owned(),
        };
        let always = self
            .request
            .permission_suggestions
            .as_array()
            .filter(|rules| kind == PermissionKind::Tool && !rules.is_empty())
            .cloned();
        let reply = answers(&self.questions, &self.all_picked(cx));
        v_flex()
            .gap_3()
            .p_4()
            .child(
                h_flex()
                    .items_start()
                    .gap_2()
                    .child(
                        div()
                            .pt(px(4.))
                            .child(super::state_mark(crate::live::Activity::NeedsYou, cx)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().font_semibold().text_size(px(13.)).child(title))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(11.5))
                                    .text_color(ink.muted)
                                    .child(session),
                            ),
                    ),
            )
            .child(self.body(cx))
            .when(kind != PermissionKind::Question, |this| {
                this.child(Input::new(&self.feedback).small())
            })
            .child(
                h_flex()
                    .gap_2()
                    .map(|this| match kind {
                        PermissionKind::Question => this.child(
                            Button::new("answer")
                                .primary()
                                .small()
                                .label("Send answer")
                                .loading(self.sending)
                                .disabled(reply.is_none())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(answers) = reply.clone() {
                                        this.decide(Decision::Answer { answers }, cx);
                                    }
                                })),
                        ),
                        _ => this
                            .child(
                                Button::new("allow")
                                    .primary()
                                    .small()
                                    .label(if kind == PermissionKind::Plan {
                                        "Approve plan"
                                    } else {
                                        "Allow"
                                    })
                                    .loading(self.sending)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.decide(Decision::Allow, cx);
                                    })),
                            )
                            .when_some(always, |this, permissions| {
                                this.child(
                                    Button::new("always")
                                        .small()
                                        .label("Always allow")
                                        .disabled(self.sending)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.decide(
                                                Decision::AllowAlways {
                                                    permissions: permissions.clone(),
                                                },
                                                cx,
                                            );
                                        })),
                                )
                            }),
                    })
                    .child(
                        Button::new("deny")
                            .ghost()
                            .small()
                            .label(if kind == PermissionKind::Plan {
                                "Keep planning"
                            } else {
                                "Deny"
                            })
                            .disabled(self.sending)
                            .on_click(cx.listener(|this, _, _, cx| this.deny(cx))),
                    ),
            )
    }
}

pub fn sync<V: 'static>(
    cards: &mut Vec<Entity<RequestCard>>,
    hub: &Entity<Hub>,
    session: Option<&str>,
    window: &mut Window,
    cx: &mut Context<V>,
) {
    let wanted = hub
        .read(cx)
        .live
        .requests
        .iter()
        .filter(|request| session.is_none_or(|session| request.session_id == session))
        .cloned()
        .collect::<Vec<_>>();
    cards.retain(|card| {
        let id = card.read(cx).id();
        wanted.iter().any(|request| request.id == id)
    });
    for request in wanted {
        if !cards.iter().any(|card| card.read(cx).id() == request.id) {
            cards.push(cx.new(|cx| RequestCard::new(hub.clone(), request, window, cx)));
        }
    }
}
