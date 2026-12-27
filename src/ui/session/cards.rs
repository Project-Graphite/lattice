use super::SessionTab;
use crate::agents::steps::Finding;
use crate::theme::{corner, ink, mono};
use crate::ui::parts::{HubExt, Pressed, chevron, one_line, plural};
use crate::ui::{Open, icon};
use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

impl SessionTab {
    pub(super) fn findings(
        &self,
        key: &str,
        at: usize,
        findings: &[Finding],
        cx: &Context<Self>,
    ) -> Div {
        let ink = ink(cx);
        let title = match findings.len() {
            0 => "The review found nothing".to_owned(),
            count => plural(count, "finding"),
        };
        v_flex()
            .py_1()
            .rounded(corner(10.))
            .border_1()
            .border_color(ink.outline_strong)
            .text_size(self.small())
            .child(
                h_flex()
                    .min_h(px(32.))
                    .px_3()
                    .gap_2()
                    .text_color(ink.muted)
                    .child(icon(IconName::ListTodo, 14.))
                    .child(title),
            )
            .children(findings.iter().enumerate().map(|(nth, finding)| {
                let key = format!("{key}/{nth}");
                let is_open = self.unfolded.turned.get(&key) == Some(&true);
                v_flex()
                    .child(self.finding(key, at, finding, is_open, cx))
                    .when(is_open, |this| {
                        this.child(
                            div()
                                .pl(px(34.))
                                .pr_3()
                                .pb_2()
                                .text_color(ink.muted)
                                .child(finding.scenario.clone()),
                        )
                    })
            }))
    }

    fn finding(
        &self,
        key: String,
        at: usize,
        finding: &Finding,
        is_open: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let ink = ink(cx);
        let summary = finding.summary.clone();
        let path = self.place_of(&finding.file);
        let place = self.beside(&finding.file);
        let (place, open) = match finding.line {
            Some(line) => (
                format!("{place}:{line}"),
                Open::FileAt {
                    path,
                    line: line as u32,
                    column: 1,
                },
            ),
            None => (place, Open::File(path)),
        };
        h_flex()
            .id(SharedString::from(format!("finding-{key}")))
            .pressable(summary.clone(), ink)
            .aria_expanded(is_open)
            .min_h(px(32.))
            .px_3()
            .gap_2()
            .cursor_pointer()
            .hover(|style| style.bg(ink.raised))
            .child(chevron("finding", is_open, 13.))
            .child(match is_open {
                true => div().flex_1().min_w_0().py_1().child(summary),
                false => one_line(summary),
            })
            .children(
                finding
                    .outcome
                    .map(|outcome| div().flex_shrink_0().text_color(ink.muted).child(outcome)),
            )
            .child(
                div()
                    .id(SharedString::from(format!("place-{key}")))
                    .pressable(format!("Open {place}"), ink)
                    .max_w(relative(0.45))
                    .truncate()
                    .font_family(mono(cx))
                    .text_color(ink.muted)
                    .hover(|style| style.text_color(ink.text).underline())
                    .child(place)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.hub.open(open.clone(), cx);
                    })),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.unfolded.turned.insert(key.clone(), !is_open);
                this.list.pause_following_tail();
                this.list.remeasure_items(at..at + 1);
                cx.notify();
            }))
    }
}
