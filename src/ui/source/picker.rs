use crate::theme::ink;
use crate::ui::parts::Pressed;
use crate::ui::row;
use crate::ui::scroll::Scrolls;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{WindowExt, v_flex};
use gpui_kit::*;
use std::ops::Range;
use std::rc::Rc;

const ROW: Pixels = px(28.);

type Then = Rc<dyn Fn(String, &mut Window, &mut App)>;

struct Picker {
    typed: Entity<InputState>,
    options: Vec<String>,
    shown: Vec<usize>,
    at: usize,
    scroll: UniformListScrollHandle,
    then: Then,
    _typing: Subscription,
}

pub fn pick(
    title: &'static str,
    options: Vec<String>,
    then: impl Fn(String, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let typed = cx.new(|cx| InputState::new(window, cx).placeholder("Find a branch"));
    let picker = cx.new(|cx| Picker {
        _typing: cx.subscribe(&typed, |this: &mut Picker, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.filter(cx);
            }
        }),
        typed: typed.clone(),
        shown: (0..options.len()).collect(),
        options,
        at: 0,
        scroll: UniformListScrollHandle::new(),
        then: Rc::new(then),
    });
    window.open_dialog(cx, move |dialog, _, _| {
        let entered = picker.clone();
        dialog
            .title(title)
            .on_ok(move |_, window, cx| {
                let picker = entered.read(cx);
                let Some(&chosen) = picker.shown.get(picker.at) else {
                    return false;
                };
                let (option, then) = (picker.options[chosen].clone(), picker.then.clone());
                then(option, window, cx);
                true
            })
            .child(picker.clone())
    });
    typed.update(cx, |typed, cx| typed.focus(window, cx));
}

impl Picker {
    fn filter(&mut self, cx: &mut Context<Self>) {
        let typed = self.typed.read(cx).value().to_lowercase();
        self.shown = (0..self.options.len())
            .filter(|&at| {
                let option = self.options[at].to_lowercase();
                typed.split_whitespace().all(|word| option.contains(word))
            })
            .collect();
        self.at = 0;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.at = match event.keystroke.key.as_str() {
            "up" => self.at.saturating_sub(1),
            "down" => (self.at + 1).min(self.shown.len().saturating_sub(1)),
            _ => return,
        };
        self.scroll.scroll_to_item(self.at, ScrollStrategy::Nearest);
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let most = (window.viewport_size().height * 0.5 / ROW) as usize;
        v_flex()
            .gap_2()
            .text_size(px(13.))
            .capture_key_down(cx.listener(Self::key))
            .child(Input::new(&self.typed))
            .child(if self.shown.is_empty() {
                div()
                    .h(ROW)
                    .text_color(ink.muted)
                    .child("Branch not found")
                    .into_any_element()
            } else {
                uniform_list(
                    "branches",
                    self.shown.len(),
                    cx.processor(|this, range: Range<usize>, _, cx| {
                        range
                            .map(|at| {
                                let option = this.options[this.shown[at]].clone();
                                row(("branch", at), at == this.at, cx)
                                    .named(option.clone())
                                    .h(ROW)
                                    .cursor_pointer()
                                    .child(div().min_w_0().truncate().child(option.clone()))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        window.close_dialog(cx);
                                        let then = this.then.clone();
                                        let option = option.clone();
                                        window.defer(cx, move |window, cx| {
                                            then(option, window, cx);
                                        });
                                    }))
                            })
                            .collect()
                    }),
                )
                .h(ROW * self.shown.len().min(most) as f32)
                .scrolls_by(&self.scroll)
                .into_any_element()
            })
    }
}
