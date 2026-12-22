use super::{empty, segments};
use crate::log_text::{Level, Line};
use crate::theme::{MONO_FONT, ink};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Sizable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

pub fn filter_bar(
    search: &Entity<InputState>,
    level: Level,
    cx: &App,
    pick: impl Fn(Level, &mut App) + Clone + 'static,
) -> Div {
    h_flex()
        .min_w_0()
        .gap_2()
        .child(
            div()
                .w(px(220.))
                .min_w(px(90.))
                .child(Input::new(search).small().cleanable(true)),
        )
        .child(segments(
            &[
                ("All", Level::Plain),
                ("Warnings", Level::Warning),
                ("Errors", Level::Error),
            ],
            level,
            cx,
            pick,
        ))
}

pub fn list(
    id: &'static str,
    lines: Vec<Line>,
    named: bool,
    scroll: &UniformListScrollHandle,
    cx: &App,
) -> AnyElement {
    if lines.is_empty() {
        return empty(
            IconName::ScrollText,
            "No matching lines",
            "Only the latest output of each service is searched.",
            None,
            cx,
        )
        .into_any_element();
    }
    let ink = ink(cx);
    uniform_list(id, lines.len(), move |range, _, _| {
        range
            .map(|at| {
                let line = &lines[at];
                let text = line.text.clone();
                h_flex()
                    .id(at)
                    .h(px(19.))
                    .w_full()
                    .px_3()
                    .gap_2()
                    .font_family(MONO_FONT)
                    .text_size(px(12.))
                    .cursor_pointer()
                    .hover(|style| style.bg(ink.raised))
                    .when(named, |this| {
                        this.child(
                            div()
                                .w(px(130.))
                                .flex_shrink_0()
                                .truncate()
                                .text_color(ink.muted)
                                .child(line.source.clone()),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(match line.level {
                                Level::Error => ink.danger,
                                Level::Warning => ink.warning,
                                Level::Plain => ink.text,
                            })
                            .child(line.text.clone()),
                    )
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                    })
                    .into_any_element()
            })
            .collect()
    })
    .track_scroll(scroll)
    .size_full()
    .into_any_element()
}
