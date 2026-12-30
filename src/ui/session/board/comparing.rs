use crate::theme::ink;
use crate::ui::icon;
use crate::ui::parts::chip;
use gpui_kit::assets::IconName;
use gpui_kit::component::h_flex;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

pub(super) const MIDDLE: f32 = 0.5;
const STEP: f32 = 0.05;
const KNOB: Pixels = px(24.);

#[derive(Clone)]
pub(in crate::ui::session) struct Pair {
    pub(super) pictures: [Vec<Arc<RenderImage>>; 2],
    pub(super) sizes: [Size<Pixels>; 2],
}

#[derive(Clone)]
struct Line(ElementId);

impl Render for Line {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

pub(super) fn paint(
    sizes: &[Arc<RenderImage>],
    clip: Bounds<Pixels>,
    place: Bounds<Pixels>,
    window: &mut Window,
) {
    let wanted = f32::from(place.size.width) * window.scale_factor();
    let is_sharp = |image: &&Arc<RenderImage>| i32::from(image.size(0).width) as f32 >= wanted;
    let image = sizes.iter().rev().find(is_sharp).or(sizes.first());
    if let Some(image) = image {
        window
            .paint_image(clip, place, Corners::default(), image.clone(), 0, false)
            .ok();
    }
}

pub(in crate::ui::session) fn nudged(line: f32, is_right: bool) -> f32 {
    (line + if is_right { STEP } else { -STEP }).clamp(0., 1.)
}

impl Pair {
    pub(super) fn is_drawn(&self) -> bool {
        self.pictures.iter().all(|sizes| !sizes.is_empty())
    }

    pub(in crate::ui::session) fn frame(&self) -> Size<Pixels> {
        let [before, after] = self.sizes;
        let width = before.width.max(after.width);
        let height = |size: Size<Pixels>| width * (size.height / size.width);
        size(width, height(before).max(height(after)))
    }

    pub(in crate::ui::session) fn let_go(&mut self, cx: &mut App) {
        for image in std::mem::take(&mut self.pictures).into_iter().flatten() {
            cx.drop_image(image, None);
        }
    }

    pub(in crate::ui::session) fn view(
        self,
        id: impl Into<ElementId>,
        line: f32,
        cx: &App,
        moves: impl Fn(f32, &mut Window, &mut App) + Clone + 'static,
    ) -> Stateful<Div> {
        let (id, ink) = (id.into(), ink(cx));
        let place = Rc::new(Cell::new(Bounds::default()));
        let (seen, pressed) = (place.clone(), moves.clone());
        let share = |at: Point<Pixels>, place: Bounds<Pixels>| {
            ((at.x - place.left()) / place.size.width).clamp(0., 1.)
        };
        let (middle, edges) = (ink.text, ink.background);
        let paint = move |area: Bounds<Pixels>, (): (), window: &mut Window, _: &mut App| {
            let split = area.size.width * line;
            let left = Bounds::new(area.origin, size(split, area.size.height));
            let right = Bounds::from_corners(left.top_right(), area.bottom_right());
            for (at, clip) in [left, right].into_iter().enumerate() {
                let own = self.sizes[at];
                let whole = size(area.size.width, area.size.width * (own.height / own.width));
                paint(
                    &self.pictures[at],
                    clip,
                    Bounds::new(area.origin, whole),
                    window,
                );
            }
            for (width, color) in [(px(4.), edges), (px(2.), middle)] {
                let from = point(area.left() + split - width / 2., area.top());
                let line = Bounds::new(from, size(width, area.size.height));
                window.paint_quad(fill(line, color));
            }
        };
        let name = |text: &'static str| chip(text, cx).bg(ink.surface).m_1p5();
        let side = || div().absolute().top_0().overflow_hidden().flex();
        div()
            .id(id.clone())
            .relative()
            .size_full()
            .overflow_hidden()
            .role(Role::Slider)
            .aria_label("Before and after")
            .aria_numeric_value(f64::from((line * 100.).round()))
            .cursor_col_resize()
            .child(canvas(move |area, _, _| seen.set(area), paint).size_full())
            .child(side().left_0().w(relative(line)).child(name("Before")))
            .child(
                side()
                    .right_0()
                    .w(relative(1. - line))
                    .justify_end()
                    .child(name("After")),
            )
            .child(
                h_flex()
                    .absolute()
                    .left(relative(line))
                    .top(relative(0.5))
                    .ml(-KNOB / 2.)
                    .mt(-KNOB / 2.)
                    .size(KNOB)
                    .justify_center()
                    .rounded_full()
                    .border_1()
                    .border_color(ink.outline_strong)
                    .bg(ink.surface)
                    .text_color(ink.text)
                    .child(icon(IconName::ChevronLeft, 10.))
                    .child(icon(IconName::ChevronRight, 10.)),
            )
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                window.prevent_default();
                pressed(share(event.position, place.get()), window, cx);
            })
            .on_drag(Line(id.clone()), |line, _, _, cx| cx.new(|_| line.clone()))
            .on_drag_move(move |event: &DragMoveEvent<Line>, window, cx| {
                if event.drag(cx).0 == id {
                    moves(share(event.event.position, event.bounds), window, cx);
                }
            })
    }
}
