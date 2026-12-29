use super::parts::{Pressed, tip};
use super::{Hub, now_ms, until};
use crate::agents::Agent;
use crate::agents::limits::{Limits, Window};
use crate::theme::ink;
use gpui_kit::component::h_flex;
use gpui_kit::*;

const WARNS: f64 = 80.;
const NEARLY: f64 = 95.;

fn is_of(plan: &Limits, agent: Agent, account: Option<&str>) -> bool {
    plan.agent == agent
        && match (&plan.account, account) {
            (Some(known), Some(account)) => known.eq_ignore_ascii_case(account),
            (known, account) => known.as_deref() == account,
        }
}

impl Hub {
    pub fn plan_of(&self, agent: Agent, account: Option<&str>) -> Option<Limits> {
        let mut known = self.index.limits.iter().chain(&self.claude_limits);
        let owner = known.find_map(|plan| {
            let owner = plan.owner.clone()?;
            is_of(plan, agent, account).then_some(owner)
        });
        let mut plans = self.limits().into_iter();
        plans.find(|plan| {
            is_of(plan, agent, account)
                || plan.agent == agent && owner.is_some() && plan.owner == owner
        })
    }
}

impl Hub {
    pub(super) fn is_used_up(&self, agent: Agent, account: Option<&str>, model: &str) -> bool {
        let (plan, now) = (self.plan_of(agent, account), now_ms());
        let plan = plan.filter(|plan| plan.spend.is_none());
        plan.and_then(|plan| Some(tightest(&plan, model, now)?.used_at(now) >= 100.))
            .unwrap_or_default()
    }
}

fn counts_for(window: &Window, model: &str) -> bool {
    window.scope.as_ref().is_none_or(|scope| {
        let mut words = scope.split_whitespace();
        words.any(|word| {
            word.starts_with(char::is_uppercase) && model.contains(&word.to_lowercase())
        })
    })
}

fn tightest<'a>(plan: &'a Limits, model: &str, now: u64) -> Option<&'a Window> {
    let windows = plan.windows.iter();
    windows
        .filter(|window| counts_for(window, &model.to_lowercase()))
        .max_by(|a, b| a.used_at(now).total_cmp(&b.used_at(now)))
        .filter(|window| window.used_at(now) >= WARNS)
}

fn told(window: &Window, now: u64) -> String {
    let left = (100. - window.used_at(now)).clamp(0., 100.);
    let left = format!("{}: {left:.0}% left", window.label());
    match window.resets_ms.filter(|resets| *resets > now) {
        Some(resets) => format!("{left}, resets in {}", until(resets)),
        None => left,
    }
}

pub fn mark(plan: &Limits, model: &str, cx: &App) -> Option<Stateful<Div>> {
    let (ink, now) = (ink(cx), now_ms());
    let window = tightest(plan, model, now)?;
    let every = plan.windows.iter().map(|window| told(window, now));
    Some(
        h_flex()
            .id("status-plan")
            .pressable("Remaining plan limits", ink)
            .flex_shrink_0()
            .cursor_pointer()
            .text_color(match window.used_at(now) {
                NEARLY.. => ink.danger,
                _ => ink.warning,
            })
            .hover(|style| style.text_color(ink.text))
            .child(told(window, now))
            .tooltip(tip(every.collect::<Vec<_>>().join("\n"))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    fn window(used_percent: f64, scope: Option<&str>) -> Window {
        Window {
            minutes: 300,
            used_percent,
            resets_ms: None,
            scope: scope.map(str::to_owned),
        }
    }

    #[test]
    fn the_mark_speaks_only_of_a_limit_that_is_near_and_stops_this_model() {
        let plan = Limits {
            agent: Agent::Claude,
            account: None,
            owner: None,
            at_ms: 0,
            windows: vec![
                window(80., None),
                window(84., Some("Opus")),
                window(90., Some("Claude and GPT")),
            ],
            spend: None,
        };
        let says = |plan: &Limits, model: &str| Some(told(tightest(plan, model, 1)?, 1));
        let of = |model: &str| says(&plan, model).unwrap();
        assert_eq!(of("claude-opus-9"), "5 hours, Claude and GPT: 10% left");
        assert_eq!(of("Opus 9"), "5 hours, Opus: 16% left");
        assert_eq!(of("sand-and-gravel"), "5 hours: 20% left");
        let calm = Limits {
            windows: vec![window(79., None), window(90., Some("Opus"))],
            ..plan.clone()
        };
        assert_eq!(says(&calm, "sand-and-gravel"), None);
    }

    #[test]
    fn a_limit_that_has_started_anew_is_whole_again() {
        let window = Window {
            resets_ms: Some(10),
            ..window(97., None)
        };
        assert_eq!(told(&window, 9), "5 hours: 3% left, resets in 0m");
        assert_eq!(told(&window, 11), "5 hours: 100% left");
    }
}
