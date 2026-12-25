use super::Open;
use super::workspace::crossing::{follow_from_the_start, is_outside};
use crate::groups::Member;
use crate::theme::ink;
use gpui_kit::prelude::FluentBuilder;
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
    pub member: Option<Member>,
    pub from: Option<(u64, usize)>,
}

impl Dragged {
    pub fn tab(id: u64, title: impl Into<SharedString>) -> Self {
        Self {
            load: Load::Tab(id),
            title: title.into(),
            member: None,
            from: None,
        }
    }

    pub fn opening(open: Open, title: impl Into<SharedString>) -> Self {
        Self {
            load: Load::Open(open),
            title: title.into(),
            member: None,
            from: None,
        }
    }

    pub fn holding(self, member: Option<Member>) -> Self {
        Self { member, ..self }
    }

    pub fn preview(&self, _: Point<Pixels>, window: &mut Window, cx: &mut App) -> Entity<Self> {
        follow_from_the_start(window, cx);
        cx.new(|_| self.clone())
    }
}

pub fn chip(title: SharedString, cx: &App) -> Div {
    let ink = ink(cx);
    div().when(!is_outside(cx), |place| {
        place.child(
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
                .child(title),
        )
    })
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        chip(self.title.clone(), cx)
    }
}
