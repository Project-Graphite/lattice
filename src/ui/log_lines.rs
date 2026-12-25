use super::debugger::Debugger;
use crate::log_text::Level;
use crate::theme::{MONO_FONT, ink};
use gpui_kit::component::h_flex;
use gpui_kit::*;

pub fn list(debugger: Entity<Debugger>, scroll: &UniformListScrollHandle, cx: &App) -> UniformList {
    let ink = ink(cx);
    let count = debugger.read(cx).output.lines.len();
    uniform_list("debug-said", count, move |range, _, cx| {
        let lines = &debugger.read(cx).output.lines;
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
            })
            .collect()
    })
    .track_scroll(scroll)
    .size_full()
}
