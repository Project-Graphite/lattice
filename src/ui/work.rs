use super::usage::date;
use super::{Hub, heading, tokens};
use crate::agents::Agent;
use crate::theme::{DISPLAY_FONT, ink};
use crate::worktime::{Spent, dollars, length, sum};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const CHART: f32 = 96.;
const PROJECTS: usize = 8;

fn facts(spent: &Spent) -> String {
    let sessions = match spent.sessions {
        1 => "1 session".to_owned(),
        several => format!("{several} sessions"),
    };
    let mut facts = vec![
        sessions,
        format!("{} working", length(spent.working_ms)),
        format!("{} waiting for you", length(spent.waiting_ms)),
    ];
    if spent.tokens > 0 {
        facts.push(format!("{} new and written", tokens(spent.tokens)));
    }
    if spent.cost > 0. {
        facts.push(dollars(spent.cost));
    }
    facts.join(", ")
}

fn split(spent: &Spent, longest: u64, upright: bool, cx: &App) -> [Option<Div>; 2] {
    let ink = ink(cx);
    [
        (spent.waiting_ms, ink.warning),
        (spent.working_ms, ink.text),
    ]
    .map(|(ms, color)| {
        let share = relative(ms as f32 / longest.max(1) as f32);
        (ms > 0).then(|| {
            div().flex_shrink_0().bg(color).map(|bar| {
                if upright {
                    bar.w_full().min_h(px(1.)).h(share)
                } else {
                    bar.h_full().min_w(px(1.)).w(share)
                }
            })
        })
    })
}

pub fn work(hub: &Hub, days: i64, only: Option<Agent>, cx: &App) -> Option<Div> {
    let shown = sum(&hub.history, hub.index.today, days, only);
    if shown.total.sessions == 0 {
        return None;
    }
    let ink = ink(cx);
    let most = |spent: &mut dyn Iterator<Item = &Spent>| {
        spent.map(Spent::total_ms).max().unwrap_or_default()
    };
    let busiest = most(&mut shown.days.iter().map(|(_, spent)| spent));
    let longest = most(&mut shown.projects.iter().map(|(_, spent)| spent));
    let mut tiles = vec![
        ("Working", length(shown.total.working_ms), Some(ink.text)),
        (
            "Waiting for you",
            length(shown.total.waiting_ms),
            Some(ink.warning),
        ),
        (
            "Sessions that ended",
            shown.total.sessions.to_string(),
            None,
        ),
    ];
    if shown.total.cost > 0. {
        tiles.push(("Reported cost", dollars(shown.total.cost), None));
    }
    let more = shown.projects.len().saturating_sub(PROJECTS);
    Some(
        v_flex()
            .gap_4()
            .child(heading("Time", cx))
            .child(
                h_flex()
                    .gap_10()
                    .children(tiles.into_iter().map(|(name, value, color)| {
                        v_flex()
                            .child(
                                div()
                                    .font_family(DISPLAY_FONT)
                                    .font_semibold()
                                    .text_size(px(20.))
                                    .child(value),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .text_size(px(12.))
                                    .text_color(ink.muted)
                                    .children(
                                        color.map(|color| {
                                            div().size(px(8.)).rounded(px(2.)).bg(color)
                                        }),
                                    )
                                    .child(name),
                            )
                    })),
            )
            .child(
                h_flex()
                    .h(px(CHART))
                    .items_end()
                    .gap(px(if days > 90 { 0. } else { 2. }))
                    .border_b_1()
                    .border_color(ink.outline_strong)
                    .children(shown.days.iter().map(|(day, spent)| {
                        let text = format!("{}: {}", date(*day), facts(spent));
                        v_flex()
                            .id(("work-day", *day as usize))
                            .flex_1()
                            .h_full()
                            .justify_end()
                            .hover(|style| style.bg(ink.soft))
                            .children(split(spent, busiest, true, cx).into_iter().flatten())
                            .tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
                    })),
            )
            .child(
                v_flex().children(
                    shown
                        .projects
                        .iter()
                        .take(PROJECTS)
                        .map(|(project, spent)| {
                            h_flex()
                                .h(px(32.))
                                .gap_4()
                                .border_b_1()
                                .border_color(ink.outline)
                                .text_size(px(13.))
                                .child(
                                    div()
                                        .w(px(180.))
                                        .flex_shrink_0()
                                        .truncate()
                                        .child(project.clone()),
                                )
                                .child(h_flex().w(px(200.)).h(px(4.)).flex_shrink_0().children(
                                    split(spent, longest, false, cx).into_iter().rev().flatten(),
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_right()
                                        .text_size(px(12.))
                                        .text_color(ink.muted)
                                        .child(facts(spent)),
                                )
                        }),
                ),
            )
            .when(more > 0, |this| {
                this.child(
                    div()
                        .text_size(px(12.))
                        .text_color(ink.muted)
                        .child(format!("and {more} more folders")),
                )
            }),
    )
}
