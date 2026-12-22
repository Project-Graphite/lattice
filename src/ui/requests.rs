use super::{Hub, icon};
use crate::beacon::ask;
use crate::live::{Question, answers, questions};
use crate::theme::{MONO_FONT, ink};
use beacon_core::{Decision, PendingDecision, PermissionKind, Request};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Disableable, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Map, Value, json};

const SCOPES: [(&str, &str); 4] = [
    ("session", "This session"),
    ("localSettings", "This project, only me"),
    ("projectSettings", "This project, shared"),
    ("userSettings", "All my projects"),
];

fn suggested(request: &PendingDecision) -> (String, usize) {
    let rule = request
        .permission_suggestions
        .as_array()
        .into_iter()
        .flatten()
        .find(|entry| entry["type"] == "addRules" && entry["rules"][0]["toolName"].is_string());
    let Some(suggestion) = rule else {
        return (request.tool_name.clone(), 0);
    };
    let name = suggestion["rules"][0]["toolName"]
        .as_str()
        .unwrap_or_default();
    (
        match suggestion["rules"][0]["ruleContent"].as_str() {
            Some(content) => format!("{name}({content})"),
            None => name.to_owned(),
        },
        SCOPES
            .iter()
            .position(|(scope, _)| suggestion["destination"] == *scope)
            .unwrap_or(0),
    )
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

pub struct RequestCard {
    hub: Entity<Hub>,
    request: PendingDecision,
    questions: Vec<Question>,
    picked: Vec<Vec<String>>,
    other: Vec<Entity<InputState>>,
    feedback: Entity<InputState>,
    rule: Entity<InputState>,
    scope: usize,
    choosing: bool,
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
        let (rule, scope) = suggested(&request);
        Self {
            hub,
            rule: cx.new(|cx| InputState::new(window, cx).default_value(rule)),
            scope,
            choosing: false,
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
        let home = self.hub.read(cx).paths.beacon.clone();
        let answer = cx.background_spawn(async move { ask(&home, &request) });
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

    fn deny(&mut self, stop: bool, cx: &mut Context<Self>) {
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

    fn always(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let rule = rule(&self.rule.read(cx).value(), self.scope);
        v_flex()
            .gap_2()
            .p_3()
            .rounded(px(8.))
            .border_1()
            .border_color(ink.outline_strong)
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(ink.muted)
                    .child("Always allow what matches"),
            )
            .child(Input::new(&self.rule).small().font_family(MONO_FONT))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .children(SCOPES.iter().enumerate().map(|(at, (_, label))| {
                        let on = self.scope == at;
                        div()
                            .id(*label)
                            .h(px(24.))
                            .px_2()
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(if on { ink.text } else { ink.outline_strong })
                            .text_size(px(12.))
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
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("always-allow")
                            .primary()
                            .small()
                            .label("Always allow")
                            .loading(self.sending)
                            .disabled(rule.is_none())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(rule) = rule.clone() {
                                    this.decide(
                                        Decision::AllowAlways {
                                            permissions: vec![rule],
                                        },
                                        cx,
                                    );
                                }
                            })),
                    )
                    .child(
                        Button::new("not-always")
                            .ghost()
                            .small()
                            .label("Back")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.choosing = false;
                                cx.notify();
                            })),
                    ),
            )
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
            .map(|this| {
                if self.choosing {
                    return this.child(self.always(cx));
                }
                this.when(kind != PermissionKind::Question, |this| {
                    this.child(Input::new(&self.feedback).small())
                })
                .child(self.buttons(kind, reply, cx))
            })
    }
}

impl RequestCard {
    fn buttons(
        &self,
        kind: PermissionKind,
        reply: Option<Map<String, Value>>,
        cx: &mut Context<Self>,
    ) -> Div {
        h_flex()
            .flex_wrap()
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
                    .when(kind == PermissionKind::Tool, |this| {
                        this.child(
                            Button::new("always")
                                .small()
                                .label("Always allow…")
                                .disabled(self.sending)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.choosing = true;
                                    cx.notify();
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
                    .on_click(cx.listener(|this, _, _, cx| this.deny(false, cx))),
            )
            .when(kind == PermissionKind::Tool, |this| {
                this.child(
                    Button::new("stop")
                        .ghost()
                        .small()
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    fn request(suggestions: Value) -> PendingDecision {
        serde_json::from_value(json!({
            "id": 1,
            "session_id": "a",
            "agent_id": null,
            "tool_name": "Bash",
            "tool_input": {},
            "permission_suggestions": suggestions,
            "kind": "tool",
            "created_ms": 0,
            "tool_use_id": null,
        }))
        .unwrap()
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
        assert_eq!(
            suggested(&request(suggestions.clone())),
            ("Bash(npm test:*)".to_owned(), 1)
        );
        assert_eq!(suggested(&request(Value::Null)), ("Bash".to_owned(), 0));
        assert_eq!(rule("Bash(npm test:*)", 1).as_ref(), Some(&suggestions[1]));
        assert_eq!(rule("WebFetch", 3).unwrap()["destination"], "userSettings");
        for wrong in ["", "Bash(", "Bash()", "two words", "Bash(x"] {
            assert_eq!(rule(wrong, 0), None, "{wrong}");
        }
    }
}
