use super::{RequestCard, unread};
use crate::theme::{ink, mono};
use crate::ui::parts::{one_line, small_button, tip};
use beacon_core::{PermissionKind, redact};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::{Disableable, StyledExt, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

impl RequestCard {
    pub fn asker(&self) -> &str {
        &self.request.session_id
    }

    pub fn is_tool(&self) -> bool {
        self.request.kind == PermissionKind::Tool
    }

    pub fn answer(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.press(key, window, cx);
    }

    pub fn write(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.request.kind != PermissionKind::Question {
            window.focus(&self.feedback.focus_handle(cx), cx);
        }
    }

    fn told(&self) -> String {
        let text = match self.request.kind {
            PermissionKind::Tool => redact(&self.request.preview),
            PermissionKind::Question => self
                .questions
                .first()
                .map(|question| redact(&question.text))
                .unwrap_or_default(),
            PermissionKind::Plan if unread(&self.request) => "Plan still loading".to_owned(),
            PermissionKind::Plan => {
                let plan = self.request.plan.as_deref().unwrap_or_default();
                crate::live::first_line(&redact(plan)).unwrap_or_default()
            }
        };
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            self.request.tool_name.clone()
        } else {
            text
        }
    }

    pub fn line(
        &self,
        is_marked: bool,
        open: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        let colours = ink(cx);
        let told = self.told();
        let hint = |key: &str| self.hint(key.to_owned(), cx);
        let [allow, deny] = [0, 1].map(|at| {
            let keys = self.keys.map(|(allow, deny)| [allow, deny][at]);
            keys.map(hint)
        });
        h_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .children(self.danger.clone().map(|reason| {
                div()
                    .id("danger")
                    .size(px(8.))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(colours.danger)
                    .tooltip(tip(format!("Risk of data loss or damage: {reason}")))
            }))
            .child(
                div()
                    .id("told")
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .text_size(px(12.))
                    .when(self.is_tool(), |this| this.font_family(mono(cx)))
                    .when(is_marked, |this| this.font_medium())
                    .tooltip(tip(told.clone()))
                    .child(one_line(told)),
            )
            .map(|this| {
                if !self.is_tool() {
                    let label = match self.request.kind {
                        PermissionKind::Question => "Answer",
                        _ => "Review",
                    };
                    return this.child(small_button("look", label).children(allow).on_click(open));
                }
                this.child(
                    small_button(
                        "allow-line",
                        if self.is_armed() {
                            "Press again"
                        } else {
                            "Allow"
                        },
                    )
                    .map(|button| {
                        if self.is_armed() {
                            button.danger()
                        } else {
                            button.primary()
                        }
                    })
                    .children(allow)
                    .loading(self.sending)
                    .disabled(!self.can_allow(cx))
                    .on_click(cx.listener(|this, _, _, cx| this.allow(cx))),
                )
                .child(
                    small_button("deny-line", "Deny")
                        .children(deny)
                        .disabled(self.sending)
                        .on_click(cx.listener(|this, _, _, cx| this.deny(false, cx))),
                )
            })
    }
}
