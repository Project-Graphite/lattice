use super::{Hub, tokens};
use crate::theme::ink;
use gpui_kit::component::h_flex;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const WARNS: u64 = 80;
const NEARLY: u64 = 95;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fill {
    pub tokens: u64,
    pub window: Option<u64>,
}

impl Fill {
    pub fn percent(self) -> Option<u64> {
        let window = self.window.filter(|&window| window > 0)?;
        Some((self.tokens * 100 / window).min(100))
    }

    pub fn words(self) -> String {
        let held = match self.window {
            Some(window) => format!("{} of {} in context", tokens(self.tokens), tokens(window)),
            None => format!("{} in context", tokens(self.tokens)),
        };
        if self.percent().is_some_and(|percent| percent >= WARNS) {
            format!("{held}. The agent will summarise older conversation soon")
        } else {
            held
        }
    }

    pub fn color(self, otherwise: Hsla, cx: &App) -> Hsla {
        match self.percent() {
            Some(NEARLY..) => ink(cx).danger,
            Some(WARNS..) => ink(cx).warning,
            _ => otherwise,
        }
    }
}

impl Hub {
    pub fn fill(&self, id: &str) -> Option<Fill> {
        let record = self.session(id);
        let tokens = self
            .live_session(id)
            .and_then(|live| live.context_tokens)
            .filter(|&tokens| tokens > 0)
            .or_else(|| record?.tally.tokens)?;
        Some(Fill {
            tokens,
            window: record.and_then(|record| record.tally.window),
        })
    }
}

pub fn bar(fill: Fill, percent: u64, cx: &App) -> Div {
    let ink = ink(cx);
    div()
        .h(px(4.))
        .rounded_full()
        .overflow_hidden()
        .bg(ink.outline_strong)
        .child(
            div()
                .h_full()
                .rounded_full()
                .bg(fill.color(ink.muted, cx))
                .w(relative(percent as f32 / 100.)),
        )
}

pub fn mark(fill: Fill, id: impl Into<ElementId>, cx: &App) -> Stateful<Div> {
    let words = fill.words();
    h_flex()
        .id(id)
        .flex_shrink_0()
        .gap_1p5()
        .text_color(fill.color(ink(cx).muted, cx))
        .map(|this| match fill.percent() {
            Some(percent) => this
                .child(bar(fill, percent, cx).w(px(24.)))
                .child(format!("{percent}%")),
            None => this.child(tokens(fill.tokens)),
        })
        .tooltip(move |window, cx| Tooltip::new(words.clone()).build(window, cx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn the_share_of_the_window_never_passes_a_hundred() {
        let fill = |tokens, window| Fill { tokens, window };
        assert_eq!(fill(67_000, Some(200_000)).percent(), Some(33));
        assert_eq!(fill(300_000, Some(200_000)).percent(), Some(100));
        assert_eq!(fill(67_000, None).percent(), None);
        assert_eq!(fill(67_000, None).words(), "67.0K in context");
        assert!(fill(170_000, Some(200_000)).words().contains("summarise"));
    }
}
