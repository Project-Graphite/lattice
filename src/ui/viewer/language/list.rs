pub use super::answers::Spot;
use crate::theme::{corner, ink};
use crate::ui::parts::Pressed;
use crate::ui::row;
use crate::ui::scroll::Scrolls;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{self, Input, InputEvent, InputState};
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const ROW: f32 = 28.;

#[derive(Clone, Default)]
pub struct Row {
    pub label: String,
    pub detail: String,
    pub depth: usize,
    pub spot: Option<Spot>,
}

impl Row {
    pub fn problem(is_error: bool, message: String, place: String, spot: Option<Spot>) -> Self {
        Self {
            label: if is_error {
                format!("Error: {message}")
            } else {
                message
            },
            detail: place,
            depth: 0,
            spot,
        }
    }
}

pub fn counted_problems(count: usize) -> String {
    match count {
        1 => "1 problem".to_owned(),
        _ => format!("{count} problems"),
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Outline,
    References,
    Types,
    Implementations,
    Problems,
    Symbols,
    Rename,
}

impl Kind {
    fn title(self) -> &'static str {
        match self {
            Self::Outline => "Go to symbol in file",
            Self::References => "References",
            Self::Types => "Type definitions",
            Self::Implementations => "Implementations",
            Self::Problems => "Problems",
            Self::Symbols => "Go to symbol in project",
            Self::Rename => "These lines change",
        }
    }
}

pub enum Picked {
    Row(Spot),
    Apply,
    Ask(Vec<String>),
    Typed(String),
    Closed,
}

pub struct List {
    pub kind: Kind,
    rows: Vec<Row>,
    shown: Vec<usize>,
    selected: usize,
    input: Entity<InputState>,
    scroll: UniformListScrollHandle,
    _typing: Subscription,
}

impl EventEmitter<Picked> for List {}

impl List {
    pub fn new(kind: Kind, rows: Vec<Row>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(kind.title()));
        input.update(cx, |input, cx| input.focus(window, cx));
        let typing = cx.subscribe(&input, |this, input, event, cx| match event {
            InputEvent::Change => {
                let typed = input.read(cx).value().to_string();
                if this.kind == Kind::Symbols {
                    cx.emit(Picked::Typed(typed));
                } else {
                    this.narrow(&typed, cx);
                }
            }
            InputEvent::PressEnter { .. } => this.choose(cx),
            InputEvent::Focus | InputEvent::Blur => {}
        });
        let mut this = Self {
            kind,
            rows: Vec::new(),
            shown: Vec::new(),
            selected: 0,
            input,
            scroll: UniformListScrollHandle::new(),
            _typing: typing,
        };
        this.fill(rows, cx);
        this
    }

    pub fn fill(&mut self, rows: Vec<Row>, cx: &mut Context<Self>) {
        self.rows = rows;
        let typed = self.input.read(cx).value().to_string();
        let typed = if self.kind == Kind::Symbols {
            ""
        } else {
            &typed
        };
        self.narrow(typed, cx);
    }

    #[cfg(test)]
    pub fn labels(&self) -> Vec<String> {
        self.shown
            .iter()
            .map(|at| self.rows[*at].label.clone())
            .collect()
    }

    fn narrow(&mut self, typed: &str, cx: &mut Context<Self>) {
        let wanted = typed.to_lowercase();
        self.shown = (0..self.rows.len())
            .filter(|at| {
                let row = &self.rows[*at];
                row.label.to_lowercase().contains(&wanted)
                    || row.detail.to_lowercase().contains(&wanted)
            })
            .collect();
        self.selected = 0;
        cx.notify();
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        if !self.shown.is_empty() {
            self.selected =
                (self.selected as isize + by).rem_euclid(self.shown.len() as isize) as usize;
            self.scroll
                .scroll_to_item(self.selected, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        let items = self
            .shown
            .iter()
            .map(|at| {
                let row = &self.rows[*at];
                let place = row.spot.as_ref().map_or_else(
                    || row.detail.clone(),
                    |spot| format!("{}:{}", spot.path.display(), spot.line),
                );
                format!("{place}: {}", row.label)
            })
            .collect();
        cx.emit(Picked::Ask(items));
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        if self.kind == Kind::Rename {
            cx.emit(Picked::Apply);
        } else if let Some(spot) = self
            .shown
            .get(self.selected)
            .and_then(|at| self.rows[*at].spot.clone())
        {
            cx.emit(Picked::Row(spot));
        }
    }
}

impl Render for List {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colours = ink(cx);
        let most = (window.viewport_size().height * 0.6 / px(ROW)) as usize;
        let count = self.shown.len();
        v_flex()
            .w(px(560.))
            .max_w_full()
            .p_1()
            .gap_1()
            .rounded(corner(10.))
            .border_1()
            .border_color(colours.outline_strong)
            .bg(colours.surface)
            .shadow_lg()
            .occlude()
            .text_size(px(12.5))
            .capture_action(cx.listener(|this, _: &input::MoveUp, _, cx| {
                cx.stop_propagation();
                this.step(-1, cx);
            }))
            .capture_action(cx.listener(|this, _: &input::MoveDown, _, cx| {
                cx.stop_propagation();
                this.step(1, cx);
            }))
            .capture_action(cx.listener(|_, _: &input::Escape, _, cx| {
                cx.stop_propagation();
                cx.emit(Picked::Closed);
            }))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(Picked::Closed)))
            .child(
                h_flex()
                    .gap_2()
                    .child(Input::new(&self.input).small().flex_1())
                    .when(self.kind == Kind::Rename, |this| {
                        this.child(
                            Button::new("apply-rename")
                                .xsmall()
                                .primary()
                                .label("Rename")
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(Picked::Apply))),
                        )
                    })
                    .when(self.kind == Kind::Problems && count > 0, |this| {
                        this.child(
                            Button::new("ask-about-problems")
                                .xsmall()
                                .label("Ask an agent")
                                .tooltip("Ask an agent about these problems")
                                .on_click(cx.listener(|this, _, _, cx| this.ask(cx))),
                        )
                    }),
            )
            .when(count == 0, |this| {
                this.child(div().px_2().py_1().text_color(colours.muted).child(
                    if self.kind == Kind::Problems && self.rows.is_empty() {
                        "No problems found"
                    } else {
                        "No matches"
                    },
                ))
            })
            .child(
                uniform_list(
                    "found",
                    count,
                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        let ink = ink(cx);
                        range
                            .map(|index| {
                                let found = &this.rows[this.shown[index]];
                                row(("found", index), index == this.selected, cx)
                                    .named(found.label.clone())
                                    .h(px(ROW))
                                    .pl(px(12. + 14. * found.depth as f32))
                                    .cursor_pointer()
                                    .child(div().min_w_0().truncate().child(found.label.clone()))
                                    .child(
                                        div()
                                            .map(|detail| match this.kind {
                                                Kind::Problems => detail.flex_shrink_0(),
                                                _ => detail.flex_1().min_w_0().truncate(),
                                            })
                                            .text_color(ink.muted)
                                            .child(found.detail.clone()),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.selected = index;
                                        if this.kind != Kind::Rename {
                                            this.choose(cx);
                                        }
                                    }))
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .h(px(ROW * count.min(most) as f32))
                .scrolls_by(&self.scroll),
            )
    }
}
