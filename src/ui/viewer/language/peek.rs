use super::answers::{Place, Texts};
use super::list::Picked;
use super::{Language, inside};
use crate::files;
use crate::theme::{corner, ink};
use crate::ui::parts::Pressed;
use crate::ui::scroll::Scrolls;
use crate::ui::viewer::format::language;
use crate::ui::{Hub, row, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{
    self, Editor, EditorState, Position, RangeDecoration, RangeDecorationCollection,
    RangeDecorationStyle, RopeExt,
};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::ops::Range;
use std::path::{Path, PathBuf};

const HEIGHT: f32 = 300.;
const LIST: f32 = 260.;
const ROW: f32 = 28.;
const LINES_ABOVE: usize = 4;

pub struct Peek {
    line: usize,
    places: Vec<Place>,
    texts: Texts,
    folder: PathBuf,
    hub: Entity<Hub>,
    line_height: Pixels,
    selected: usize,
    editor: Entity<EditorState>,
    mark: RangeDecorationCollection,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<Picked> for Peek {}

fn opened(
    path: &Path,
    texts: &Texts,
    window: &mut Window,
    cx: &mut App,
) -> (Entity<EditorState>, RangeDecorationCollection) {
    let text = texts.0[path].to_string();
    let editor = cx.new(|cx| {
        EditorState::new(window, cx)
            .language(language(path, &text))
            .searchable(false)
            .default_value(text)
    });
    let mark = editor.update(cx, |editor, cx| {
        editor.set_readonly(true, cx);
        editor.create_range_decorations_collection(Vec::new(), cx)
    });
    (editor, mark)
}

impl Peek {
    fn show(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Place { spot, end, .. } = self.places[index].clone();
        if spot.path != self.places[self.selected].spot.path {
            (self.editor, self.mark) = opened(&spot.path, &self.texts, window, cx);
        }
        self.selected = index;
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        let height = f64::from(f32::from(self.line_height));
        let named = self.editor.update(cx, |editor, cx| {
            let start = Position::new(spot.line - 1, spot.column - 1);
            let text = editor.text();
            let named = text.position_to_offset(&start)..text.position_to_offset(&end);
            editor.set_selected_range(named.start..named.start, cx);
            let hidden = (start.line as usize).saturating_sub(LINES_ABOVE);
            editor.set_scroll_y_f64(-(hidden as f64) * height, cx);
            editor.focus(window, cx);
            named
        });
        let mark = RangeDecoration::new(named)
            .with_style(RangeDecorationStyle::Fill)
            .with_color(ink(cx).selection);
        self.mark.set(vec![mark], cx);
        cx.notify();
    }

    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let next = (self.selected as isize + by).rem_euclid(self.places.len() as isize);
        self.show(next as usize, window, cx);
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        cx.stop_propagation();
        cx.emit(Picked::Row(self.places[self.selected].spot.clone()));
    }

    #[cfg(test)]
    pub fn shown(&self, cx: &App) -> (usize, usize, SharedString, usize) {
        let editor = self.editor.read(cx);
        (
            self.selected,
            self.places.len(),
            editor.value(),
            editor.cursor(),
        )
    }

    fn list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        uniform_list(
            "peeked",
            self.places.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                let muted = ink(cx).muted;
                range
                    .map(|index| {
                        let Place { spot, preview, .. } = &this.places[index];
                        row(("peeked", index), index == this.selected, cx)
                            .named(format!("{}:{}", files::name(&spot.path), spot.line))
                            .h(px(ROW))
                            .cursor_pointer()
                            .child(div().flex_shrink_0().child(format!(
                                "{}:{}",
                                files::name(&spot.path),
                                spot.line
                            )))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(muted)
                                    .child(preview.clone()),
                            )
                            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                                this.show(index, window, cx);
                                if event.click_count() == 2 {
                                    this.choose(cx);
                                }
                            }))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .flex_shrink_0()
        .w(px(LIST))
        .h_full()
        .border_l_1()
        .border_color(ink(cx).outline)
        .scrolls_by(&self.scroll)
    }
}

impl Render for Peek {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let spot = &self.places[self.selected].spot;
        let several = self.places.len() > 1;
        v_flex()
            .size_full()
            .overflow_hidden()
            .rounded(corner(8.))
            .border_1()
            .border_color(ink.outline_strong)
            .bg(ink.surface)
            .shadow_lg()
            .occlude()
            .text_size(px(12.))
            .capture_action(cx.listener(|this, _: &input::Enter, _, cx| this.choose(cx)))
            .when(several, |this| {
                this.capture_action(cx.listener(|this, _: &input::MoveUp, window, cx| {
                    this.step(-1, window, cx);
                }))
                .capture_action(cx.listener(
                    |this, _: &input::MoveDown, window, cx| {
                        this.step(1, window, cx);
                    },
                ))
            })
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(Picked::Closed)))
            .child(
                h_flex()
                    .flex_shrink_0()
                    .px_3()
                    .py_1()
                    .gap_2()
                    .border_b_1()
                    .border_color(ink.outline)
                    .child(div().min_w_0().truncate().child(format!(
                        "{}:{}",
                        inside(&spot.path, &self.folder),
                        spot.line
                    )))
                    .child(div().flex_1().text_color(ink.muted).when(several, |this| {
                        this.child(format!("{} of {}", self.selected + 1, self.places.len()))
                    }))
                    .child(
                        tool("close-peek", IconName::Close, "Close")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(Picked::Closed))),
                    ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .capture_any_mouse_down(cx.listener(
                                |this, event: &MouseDownEvent, _, cx| {
                                    if event.click_count == 2 && event.button == MouseButton::Left {
                                        this.choose(cx);
                                    }
                                },
                            ))
                            .child(
                                Editor::new(&self.editor)
                                    .h_full()
                                    .appearance(false)
                                    .text_size(px(self.hub.read(cx).settings.editor.text_size)),
                            ),
                    )
                    .when(several, |this| this.child(self.list(cx))),
            )
    }
}

fn hung(line: Range<Pixels>, view: Range<Pixels>, height: Pixels) -> Pixels {
    if line.end + height <= view.end {
        line.end.max(view.start)
    } else if line.start - height >= view.start {
        (line.start - height).min(view.end - height)
    } else {
        view.end - height
    }
}

impl Language {
    pub(super) fn peek(
        &mut self,
        line: usize,
        places: Vec<Place>,
        texts: Texts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(line_height) = self.editor.read(cx).line_height() else {
            return;
        };
        let Some(first) = places.first() else {
            return self.say("No results", cx);
        };
        let (editor, mark) = opened(&first.spot.path, &texts, window, cx);
        let (hub, folder) = (self.hub.clone(), self.folder.clone().unwrap_or_default());
        let peek = cx.new(|cx| {
            let mut peek = Peek {
                line,
                places,
                texts,
                folder,
                hub,
                line_height,
                selected: 0,
                editor,
                mark,
                scroll: UniformListScrollHandle::new(),
            };
            peek.show(0, window, cx);
            peek
        });
        let subscription = cx.subscribe_in(&peek, window, |this, _, picked, window, cx| {
            this.peek = None;
            if let Picked::Row(spot) = picked {
                this.go(spot.clone(), cx);
            }
            this.focus(window, cx);
            cx.notify();
        });
        (self.list, self.renaming) = (None, None);
        self.peek = Some((peek, subscription));
        cx.notify();
    }

    pub(super) fn peeked(&self, cx: &App) -> Option<impl IntoElement> {
        let (peek, _) = self.peek.as_ref()?;
        let editor = self.editor.read(cx);
        let height = editor.line_height()?;
        let view = editor.input_bounds();
        let text = editor.text();
        let line = peek.read(cx).line.min(text.lines_len() - 1);
        let row = editor
            .display_map()
            .offset_to_display_row(text.line_end_offset(line), true);
        let top = view.top() + editor.scroll_offset().y + height * row as f32;
        let tall = px(HEIGHT).min(view.size.height);
        Some(deferred(
            anchored()
                .position(point(
                    view.left() + px(8.),
                    hung(top..top + height, view.top()..view.bottom(), tall),
                ))
                .child(
                    div()
                        .w(view.size.width - px(24.))
                        .h(tall)
                        .child(peek.clone()),
                ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn the_panel_hangs_from_its_line_and_stays_in_view() {
        let hung = |top: f32| hung(px(top)..px(top + 20.), px(100.)..px(900.), px(300.));
        assert_eq!(hung(200.), px(220.));
        assert_eq!(hung(700.), px(400.));
        assert_eq!(hung(-50.), px(100.));
        assert_eq!(hung(2_000.), px(600.));
        let small = super::hung(px(200.)..px(220.), px(100.)..px(450.), px(300.));
        assert_eq!(small, px(150.));
    }
}
