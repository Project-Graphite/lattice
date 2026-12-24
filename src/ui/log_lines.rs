use crate::log_text::{Level, Line};
use crate::theme::{MONO_FONT, ink};
use gpui_kit::component::h_flex;
use gpui_kit::*;

pub fn list(
    id: &'static str,
    lines: Vec<Line>,
    scroll: &UniformListScrollHandle,
    cx: &App,
) -> AnyElement {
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
