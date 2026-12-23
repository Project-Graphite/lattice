use super::work::work;
use super::{Hub, agent_icon, ago, heading, meter, tokens, tool, until};
use crate::agents::limits::Limits;
use crate::agents::{Agent, Usage, UsageRow};
use crate::beacon;
use crate::theme::{DISPLAY_FONT, Ink, MONO_FONT, ink};
use beacon_core::Request;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::BTreeMap;

const RANGES: [(i64, &str); 4] = [
    (7, "7 days"),
    (30, "30 days"),
    (90, "90 days"),
    (365, "Year"),
];
const CHART: f32 = 180.;
const FRESH_MS: u64 = 2 * 60_000;
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

pub struct UsageTab {
    hub: Entity<Hub>,
    days: i64,
    agent: Option<Agent>,
    running: usize,
    refreshing: bool,
    _observation: Subscription,
}

pub(super) struct Shown {
    pub(super) bars: Vec<(i64, [u64; 3])>,
    agents: [Usage; 3],
    pub(super) models: Vec<(Agent, String, Usage)>,
}

pub fn date(day: i64) -> String {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{} {} {year}",
        doy - (153 * mp + 2) / 5 + 1,
        MONTHS[month as usize - 1]
    )
}

fn place(agent: Agent) -> usize {
    Agent::ALL
        .iter()
        .position(|known| *known == agent)
        .unwrap_or_default()
}

pub(super) fn summarise(rows: &[UsageRow], today: i64, days: i64, only: Option<Agent>) -> Shown {
    let first = today - days + 1;
    let mut bars = (first..=today).map(|day| (day, [0; 3])).collect::<Vec<_>>();
    let mut agents = [Usage::default(); 3];
    let mut models = BTreeMap::<(usize, &str), Usage>::new();
    for row in rows.iter().filter(|row| (first..=today).contains(&row.day)) {
        let at = place(row.agent);
        agents[at] += row.usage;
        if only.is_none_or(|only| only == row.agent) {
            bars[(row.day - first) as usize].1[at] += row.usage.total();
            *models.entry((at, &row.model)).or_default() += row.usage;
        }
    }
    let mut models = models
        .into_iter()
        .map(|((at, model), usage)| (Agent::ALL[at], model.to_owned(), usage))
        .filter(|(_, _, usage)| usage.total() > 0)
        .collect::<Vec<_>>();
    models.sort_by_key(|(_, _, usage)| std::cmp::Reverse(usage.total()));
    Shown {
        bars,
        agents,
        models,
    }
}

fn shade(at: usize, ink: &Ink) -> Hsla {
    match at {
        0 => ink.text,
        1 => ink.muted,
        _ => ink.text.opacity(0.24),
    }
}

impl UsageTab {
    pub fn new(hub: Entity<Hub>, cx: &mut Context<Self>) -> Self {
        hub.update(cx, |hub, cx| {
            hub.read_history(cx);
            hub.ask_for_limits(FRESH_MS, cx);
        });
        Self {
            _observation: cx.observe(&hub, |this, hub, cx| {
                let running = hub.read(cx).live.sessions.len();
                if std::mem::replace(&mut this.running, running) > running {
                    hub.update(cx, |hub, cx| hub.read_history(cx));
                }
                cx.notify();
            }),
            running: hub.read(cx).live.sessions.len(),
            hub,
            days: 30,
            agent: None,
            refreshing: false,
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refreshing = true;
        cx.notify();
        let home = self.hub.read(cx).paths.beacon.clone();
        let asking = cx.background_spawn(async move { beacon::ask(&home, &Request::RefreshUsage) });
        cx.spawn(async move |this, cx| {
            let asked = asking.await;
            this.update(cx, |this, cx| {
                this.refreshing = false;
                if let Err(problem) = asked {
                    this.hub.update(cx, |hub, cx| hub.fail(problem, cx));
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn refresher(&self, cx: &mut Context<Self>) -> Option<Button> {
        self.hub.read(cx).live.config.map(|_| {
            tool(
                "refresh-limits",
                IconName::RotateCcw,
                "Ask Claude for the limits now. It costs one very small message",
            )
            .loading(self.refreshing)
            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx)))
        })
    }

    fn chart(&self, shown: &Shown, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let highest = shown
            .bars
            .iter()
            .map(|(_, counts)| counts.iter().sum::<u64>())
            .max()
            .unwrap_or_default();
        let label = |day: i64| {
            let date = date(day);
            date.rsplit_once(' ')
                .map_or(date.clone(), |(short, _)| short.to_owned())
        };
        let ends = (shown.bars.first(), shown.bars.last());
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .relative()
                    .h(px(CHART))
                    .items_end()
                    .gap(px(if self.days > 90 { 0. } else { 2. }))
                    .border_b_1()
                    .border_color(ink.outline_strong)
                    .children([0., 0.5].map(|at| {
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(relative(at))
                            .border_t_1()
                            .border_color(ink.outline)
                    }))
                    .children(shown.bars.iter().map(|(day, counts)| {
                        let (day, counts) = (*day, *counts);
                        v_flex()
                            .id(day as usize)
                            .flex_1()
                            .h_full()
                            .justify_end()
                            .hover(|style| style.bg(ink.soft))
                            .children(
                                counts
                                    .iter()
                                    .enumerate()
                                    .rev()
                                    .filter(|(_, count)| **count > 0)
                                    .map(|(at, &count)| {
                                        div()
                                            .w_full()
                                            .flex_shrink_0()
                                            .min_h(px(1.))
                                            .h(px(CHART * count as f32 / highest as f32))
                                            .bg(shade(at, ink))
                                    }),
                            )
                            .tooltip(move |window, cx| {
                                let parts = Agent::ALL
                                    .iter()
                                    .zip(counts)
                                    .filter(|(_, count)| *count > 0)
                                    .map(|(agent, count)| {
                                        format!("{} {}", agent.name(), tokens(count))
                                    })
                                    .collect::<Vec<_>>();
                                let text = if parts.is_empty() {
                                    "nothing".to_owned()
                                } else {
                                    parts.join(", ")
                                };
                                Tooltip::new(format!("{}: {text}", date(day))).build(window, cx)
                            })
                    })),
            )
            .child(
                h_flex()
                    .justify_between()
                    .text_size(px(11.5))
                    .text_color(ink.muted)
                    .children(ends.0.map(|(day, _)| label(*day)))
                    .child(if highest == 0 {
                        "Nothing recorded in these days".to_owned()
                    } else {
                        format!("Highest day: {}", tokens(highest))
                    })
                    .children(ends.1.map(|_| "Today")),
            )
    }

    fn models(&self, shown: &Shown, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let total = shown
            .models
            .iter()
            .map(|(_, _, usage)| usage.total())
            .sum::<u64>()
            .max(1);
        let number = |text: String| {
            div()
                .w(px(84.))
                .flex_shrink_0()
                .text_right()
                .font_family(MONO_FONT)
                .text_size(px(12.))
                .child(text)
        };
        let line = || {
            h_flex()
                .h(px(32.))
                .gap_3()
                .border_b_1()
                .border_color(ink.outline)
        };
        v_flex()
            .child(
                line()
                    .text_color(ink.muted)
                    .child(div().flex_1().child(heading("Model", cx)))
                    .children(["New input", "Cached", "Output", "Total"].map(|name| {
                        div()
                            .w(px(84.))
                            .flex_shrink_0()
                            .text_right()
                            .child(heading(name, cx))
                    }))
                    .child(div().w(px(120.)).flex_shrink_0()),
            )
            .children(shown.models.iter().map(|(agent, model, usage)| {
                line()
                    .text_size(px(13.))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .child(agent_icon(Some(*agent), 13.).text_color(ink.muted))
                            .child(div().truncate().child(model.clone())),
                    )
                    .child(number(tokens(usage.input + usage.cache_write)))
                    .child(number(tokens(usage.cache_read)))
                    .child(number(tokens(usage.output)))
                    .child(number(tokens(usage.total())))
                    .child(
                        div()
                            .w(px(120.))
                            .flex_shrink_0()
                            .h(px(4.))
                            .rounded_full()
                            .bg(ink.outline)
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .bg(ink.text)
                                    .w(relative(usage.total() as f32 / total as f32)),
                            ),
                    )
            }))
    }
}

pub fn limits(limits: Vec<Limits>, cx: &App) -> Vec<Stateful<Div>> {
    let ink = ink(cx);
    let now = super::now_ms();
    limits
        .into_iter()
        .map(|limits| {
            let scoped = limits.windows.iter().any(|window| window.scope.is_some());
            v_flex()
                .id(SharedString::from(format!(
                    "{} {}",
                    limits.agent.key(),
                    limits.account.as_deref().unwrap_or_default()
                )))
                .gap_2()
                .child(
                    h_flex()
                        .gap_2()
                        .text_size(px(13.))
                        .child(agent_icon(Some(limits.agent), 13.).text_color(ink.muted))
                        .child(limits.agent.name())
                        .when_some(limits.account.clone(), |this, account| {
                            this.child(div().text_color(ink.muted).child(account))
                        })
                        .child(div().flex_1())
                        .child(div().text_size(px(11.5)).text_color(ink.muted).child(
                            match ago(limits.at_ms).as_str() {
                                "now" => "Just now".to_owned(),
                                ago => format!("{ago} ago"),
                            },
                        )),
                )
                .children(limits.windows.iter().map(|window| {
                    let used = window.used_at(now);
                    h_flex()
                        .id(SharedString::from(window.label()))
                        .gap_3()
                        .text_size(px(12.))
                        .child(
                            div()
                                .w(px(if scoped { 142. } else { 62. }))
                                .flex_shrink_0()
                                .text_color(ink.muted)
                                .child(window.label()),
                        )
                        .child(meter(used, cx).flex_1())
                        .child(
                            div()
                                .w(px(36.))
                                .text_right()
                                .font_family(MONO_FONT)
                                .child(format!("{used:.0}%")),
                        )
                        .child(
                            div()
                                .w(px(104.))
                                .flex_shrink_0()
                                .text_right()
                                .text_color(ink.muted)
                                .children(
                                    window
                                        .resets_ms
                                        .filter(|resets| *resets > now)
                                        .map(|resets| format!("resets in {}", until(resets))),
                                ),
                        )
                }))
        })
        .collect()
}

impl Render for UsageTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let shown = summarise(&hub.index.usage, hub.index.today, self.days, self.agent);
        let limits = limits(hub.limits(), cx);
        let total = shown.agents.iter().map(Usage::total).sum::<u64>();
        let cached = shown
            .agents
            .iter()
            .map(|usage| usage.cache_read)
            .sum::<u64>();
        div().id("usage").size_full().overflow_y_scroll().child(
            v_flex()
                .max_w(px(980.))
                .mx_auto()
                .p_8()
                .gap_8()
                .child(
                    h_flex()
                        .justify_between()
                        .child(
                            v_flex()
                                .child(
                                    div()
                                        .font_family(DISPLAY_FONT)
                                        .font_semibold()
                                        .text_size(px(22.))
                                        .child(format!("{} tokens", tokens(total))),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(ink.muted)
                                        .child(format!(
                                            "{} of them read from cache",
                                            tokens(cached)
                                        )),
                                ),
                        )
                        .child(h_flex().gap_1().children(RANGES.map(|(days, label)| {
                            let on = self.days == days;
                            div()
                                .id(label)
                                .h(px(26.))
                                .px_2p5()
                                .flex()
                                .items_center()
                                .rounded(px(6.))
                                .cursor_pointer()
                                .text_size(px(12.5))
                                .text_color(if on { ink.text } else { ink.muted })
                                .when(on, |this| this.bg(ink.overlay))
                                .hover(|style| style.text_color(ink.text))
                                .child(label)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.days = days;
                                    cx.notify();
                                }))
                        }))),
                )
                .child(
                    h_flex()
                        .border_1()
                        .border_color(ink.outline_strong)
                        .rounded(px(10.))
                        .overflow_hidden()
                        .children(
                            Agent::ALL
                                .iter()
                                .enumerate()
                                .filter(|(_, agent)| self.hub.read(cx).on(agent.key()))
                                .collect::<Vec<_>>()
                                .into_iter()
                                .map(|(at, &agent)| {
                                    let usage = shown.agents[at];
                                    let on = self.agent == Some(agent);
                                    v_flex()
                                        .id(agent.key())
                                        .flex_1()
                                        .p_4()
                                        .gap_1()
                                        .cursor_pointer()
                                        .when(at > 0, |this| {
                                            this.border_l_1().border_color(ink.outline_strong)
                                        })
                                        .when(on, |this| this.bg(ink.soft))
                                        .hover(|style| style.bg(ink.raised))
                                        .child(
                                            h_flex()
                                                .gap_2()
                                                .text_size(px(12.5))
                                                .text_color(ink.muted)
                                                .child(
                                                    div()
                                                        .size(px(9.))
                                                        .rounded(px(2.))
                                                        .bg(shade(at, ink)),
                                                )
                                                .child(agent.name()),
                                        )
                                        .child(
                                            div()
                                                .font_family(DISPLAY_FONT)
                                                .font_semibold()
                                                .text_size(px(20.))
                                                .child(tokens(usage.total())),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .text_color(ink.muted)
                                                .child(format!("{} written", tokens(usage.output))),
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.agent =
                                                (this.agent != Some(agent)).then_some(agent);
                                            cx.notify();
                                        }))
                                }),
                        ),
                )
                .child(self.chart(&shown, cx))
                .when(!limits.is_empty(), |this| {
                    this.child(
                        v_flex()
                            .gap_3()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(heading("Plan limits", cx))
                                    .children(self.refresher(cx)),
                            )
                            .child(
                                div()
                                    .grid()
                                    .grid_cols(2)
                                    .gap_x_10()
                                    .gap_y_6()
                                    .children(limits),
                            ),
                    )
                })
                .children(work(self.hub.read(cx), self.days, self.agent, cx))
                .child(self.models(&shown, cx)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    fn row(day: i64, agent: Agent, model: &str, output: u64) -> UsageRow {
        UsageRow {
            day,
            agent,
            model: model.to_owned(),
            usage: Usage {
                output,
                ..Usage::default()
            },
        }
    }

    #[test]
    fn days_become_dates() {
        assert_eq!(date(0), "1 Jan 1970");
        assert_eq!(date(11_016), "29 Feb 2000");
        assert_eq!(date(20_809), "22 Dec 2026");
    }

    #[test]
    fn only_the_chosen_days_and_agent_are_counted() {
        let rows = [
            row(90, Agent::Claude, "old", 1_000),
            row(94, Agent::Claude, "opus", 5),
            row(100, Agent::Claude, "opus", 7),
            row(100, Agent::Codex, "gpt", 20),
        ];
        let all = summarise(&rows, 100, 7, None);
        assert_eq!(all.bars.len(), 7);
        assert_eq!(all.bars[0], (94, [5, 0, 0]));
        assert_eq!(all.bars[6], (100, [7, 20, 0]));
        assert_eq!(all.models[0].1, "gpt");
        let claude = summarise(&rows, 100, 7, Some(Agent::Claude));
        assert_eq!(claude.bars[6].1, [7, 0, 0]);
        assert_eq!(claude.models.len(), 1);
        assert_eq!(claude.agents[1].output, 20);
    }
}
