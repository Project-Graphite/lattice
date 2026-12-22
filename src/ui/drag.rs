use super::Open;
use crate::theme::ink;
use gpui_kit::*;

#[derive(Clone)]
pub enum Load {
    Tab(u64),
    Open(Open),
}

#[derive(Clone)]
pub struct Dragged {
    pub load: Load,
    pub title: SharedString,
}

impl Dragged {
    pub fn tab(id: u64, title: impl Into<SharedString>) -> Self {
        Self {
            load: Load::Tab(id),
            title: title.into(),
        }
    }

    pub fn opening(open: Open, title: impl Into<SharedString>) -> Self {
        Self {
            load: Load::Open(open),
            title: title.into(),
        }
    }

    pub fn preview(&self, _: Point<Pixels>, _: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|_| self.clone())
    }
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        div()
            .px_3()
            .py_1()
            .max_w(px(208.))
            .truncate()
            .rounded(px(7.))
            .bg(ink.overlay)
            .border_1()
            .border_color(ink.outline_strong)
            .shadow_lg()
            .text_size(px(12.5))
            .text_color(ink.text)
            .child(self.title.clone())
    }
}
