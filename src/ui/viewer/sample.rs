use super::brackets::{coloured, nested};
use super::minimap::Sketch;
use super::text::{apply, line_end, new_editor};
use crate::settings::Settings;
use crate::theme::{corner, ink};
use crate::ui::Hub;
use gpui_kit::component::Theme;
use gpui_kit::component::input::{
    Editor, EditorState, InlayHintProvider, Position, Rope, TextDecorationCollection,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use lsp_types::{InlayHint, InlayHintLabel};
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

const LANGUAGE: &str = "typescript";
const TEXT: &str = "\
export function total(basket: Basket, voucher?: Voucher) {
  const prices = basket.items.map((item) => item.price * item.count);
  const sum = prices.reduce((all, price) => all + price, 0);
  // A line that is longer than the window runs out of view, unless Word wrap is on and brings the rest of it below.
  if (voucher && voucher.until > new Date()) {
    return Math.max(0, sum - voucher.worth);
  }
  return sum;
}";

struct Hints(Rc<Cell<bool>>);

impl InlayHintProvider for Hints {
    fn inlay_hints(
        &self,
        _: &Rope,
        _: Range<usize>,
        _: &mut Window,
        _: &mut App,
    ) -> Task<Result<Vec<InlayHint>>> {
        let hint = |line, character, label: &str| InlayHint {
            position: Position::new(line, character),
            label: InlayHintLabel::String(label.to_owned()),
            kind: None,
            text_edits: None,
            tooltip: None,
            padding_left: None,
            padding_right: None,
            data: None,
        };
        let hints = [hint(1, 14, ": number[]"), hint(2, 11, ": number")];
        Task::ready(Ok(hints.into_iter().filter(|_| self.0.get()).collect()))
    }
}

pub struct Sample {
    editor: Entity<EditorState>,
    follows: Settings,
    hints: Rc<Cell<bool>>,
    brackets: TextDecorationCollection,
    sketch: Sketch,
    area: Rc<Cell<Bounds<Pixels>>>,
    _subscriptions: [Subscription; 3],
}

impl Sample {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let follows = hub.read(cx).settings.clone();
        let hints = Rc::new(Cell::new(follows.language.inlay_hints));
        let editor = new_editor(TEXT.to_owned(), LANGUAGE, window, cx);
        let brackets = editor.update(cx, |editor, cx| {
            editor.lsp_mut().inlay_hint_provider = Some(Rc::new(Hints(hints.clone())));
            editor.set_cursor_position(Position::new(4, 0), window, cx);
            editor.create_decorations_collection(Vec::new(), cx)
        });
        apply(&editor, &follows.editor, window, cx);
        let mut this = Self {
            _subscriptions: [
                cx.observe_in(&hub, window, Self::follow),
                cx.observe(&editor, |_, _, cx| cx.notify()),
                cx.observe_global::<Theme>(|this, cx| {
                    this.sketch = Sketch::new(LANGUAGE, TEXT, cx);
                    this.colour_brackets(cx);
                }),
            ],
            editor,
            follows,
            hints,
            brackets,
            sketch: Sketch::new(LANGUAGE, TEXT, cx),
            area: Rc::default(),
        };
        this.colour_brackets(cx);
        this
    }

    fn follow(&mut self, hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) {
        let next = hub.read(cx).settings.clone();
        if next == self.follows {
            return;
        }
        self.follows = next;
        apply(&self.editor, &self.follows.editor, window, cx);
        self.hints.set(self.follows.language.inlay_hints);
        self.editor.update(cx, |editor, cx| editor.refresh(cx));
        self.colour_brackets(cx);
        cx.notify();
    }

    fn colour_brackets(&mut self, cx: &mut Context<Self>) {
        let marks = if self.follows.editor.brackets {
            coloured(nested(LANGUAGE, TEXT), ink(cx))
        } else {
            Vec::new()
        };
        self.brackets.set(marks, cx);
    }
}

impl Render for Sample {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let area = self.area.clone();
        let Settings {
            editor, language, ..
        } = &self.follows;
        let code = self.editor.read(cx);
        let note = |line, note: &'static str| {
            Some(line_end(code, self.area.get(), line, px(0.), ink)?.child(note))
        };
        div()
            .flex()
            .h(px(236.))
            .rounded(corner(8.))
            .border_1()
            .border_color(ink.outline_strong)
            .overflow_hidden()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(
                        canvas(move |bounds, _, _| area.set(bounds), |_, (), _, _| {})
                            .absolute()
                            .size_full(),
                    )
                    .child(
                        Editor::new(&self.editor)
                            .h_full()
                            .appearance(false)
                            .readonly(true)
                            .aria_label("Sample code")
                            .text_size(px(editor.text_size)),
                    )
                    .children(
                        language
                            .code_lens
                            .then(|| note(0, "3 references"))
                            .flatten(),
                    )
                    .children(
                        editor
                            .blame
                            .then(|| note(4, "Ada Park, 3d ago: Let a voucher run out"))
                            .flatten(),
                    ),
            )
            .when(editor.minimap, |this| this.child(self.sketch.shown()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;
    use crate::ui::Paths;
    use gpui_kit::TestAppContext;
    use gpui_kit::component::Root;
    use std::fs;
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn the_sample_changes_with_the_settings(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let folder = std::env::temp_dir().join(format!("lattice-sample-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(Default::default(), cx);
        });
        let paths = Paths {
            home: folder.clone(),
            beacon: folder.join("beacon"),
            data: folder.clone(),
            settings: folder.join("settings.json"),
            state: folder.join("state.json"),
        };
        let hub = cx.new(|cx| {
            Hub::new(
                paths,
                Settings::default(),
                Default::default(),
                false,
                false,
                cx,
            )
        });
        let mut made = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| Sample::new(hub.clone(), window, cx));
            made = Some(view.clone());
            Root::new(view, window, cx)
        });
        let view = made.unwrap();
        cx.simulate_resize(size(px(640.), px(400.)));
        cx.run_until_parked();
        let rows = |cx: &mut VisualTestContext| {
            view.read_with(cx, |view, cx| {
                let map = view.editor.read(cx).display_map();
                (map.buffer_line_count(), map.wrap_row_count())
            })
        };
        assert_eq!(rows(cx), (9, 9));
        hub.update(cx, |hub, cx| {
            hub.change_settings(
                |now| {
                    now.editor.word_wrap = true;
                    now.language.inlay_hints = true;
                },
                cx,
            );
        });
        cx.run_until_parked();
        let (lines, wrapped) = rows(cx);
        assert!(lines == 9 && wrapped > 9);
        assert!(view.read_with(cx, |view, _| view.hints.get()));
        drop(view);
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
        fs::remove_dir_all(folder).ok();
    }
}
