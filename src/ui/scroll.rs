use gpui_kit::base::{VirtualList, VirtualListScrollHandle};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarAxis, ScrollbarHandle};
use gpui_kit::component::text::TextView;
use gpui_kit::component::{StyledExt, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::RefCell;
use std::cmp::Reverse;
use std::mem::take;
use std::panic::Location;
use std::rc::{Rc, Weak};

const STEP: Pixels = px(48.);
const PAGE: f32 = 0.9;
const CONTEXT: &str = "Scrolled";

thread_local! {
    static PARTS: RefCell<Vec<Weak<Part>>> = const { RefCell::new(Vec::new()) };
    static PRESSED: RefCell<Weak<Part>> = const { RefCell::new(Weak::new()) };
}

struct Part {
    name: SharedString,
    mark: FocusHandle,
    window: AnyWindowHandle,
    shown: RefCell<(Rc<dyn ScrollbarHandle>, ScrollbarAxis)>,
}

impl Part {
    fn room(&self) -> u64 {
        let Size { width, height } = self.shown.borrow().0.viewport_bounds().size;
        f32::from(width * f32::from(height)) as u64
    }

    fn go(&self, key: &str) -> bool {
        let (handle, axis) = &*self.shown.borrow();
        let along = match key {
            "left" | "right" => Axis::Horizontal,
            "up" | "down" => Axis::Vertical,
            _ if axis.has_vertical() => Axis::Vertical,
            _ => Axis::Horizontal,
        };
        if !matches!(axis, ScrollbarAxis::Both) && *axis != along.into() {
            return false;
        }
        let mut offset = handle.offset();
        let now = offset.along(along);
        let seen = handle.viewport_bounds().size.along(along);
        let last = (seen - handle.content_size().along(along)).min(px(0.));
        let to = match key {
            "up" | "left" => now + STEP,
            "down" | "right" => now - STEP,
            "pageup" => now + seen * PAGE,
            "pagedown" => now - seen * PAGE,
            "home" => px(0.),
            "end" => last,
            _ => return false,
        };
        let to = to.clamp(last, px(0.));
        match along {
            Axis::Horizontal => offset.x = to,
            Axis::Vertical => offset.y = to,
        }
        handle.set_offset(offset);
        last < px(0.)
    }
}

#[derive(Clone)]
struct Trimmed {
    shown: Rc<dyn ScrollbarHandle>,
    ends: Size<Pixels>,
}

impl ScrollbarHandle for Trimmed {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        let bounds = self.shown.viewport_bounds();
        Bounds::new(
            bounds.origin + self.ends.into(),
            bounds.size - self.ends - self.ends,
        )
    }

    fn offset(&self) -> Point<Pixels> {
        self.shown.offset()
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.shown.set_offset(offset);
    }

    fn content_size(&self) -> Size<Pixels> {
        self.shown.content_size() - self.ends - self.ends
    }

    fn start_drag(&self) {
        self.shown.start_drag();
    }

    fn end_drag(&self) {
        self.shown.end_drag();
    }
}

pub fn bind_keys(cx: &mut App) {
    cx.observe_keystrokes(|event, window, cx| {
        let Keystroke { key, modifiers, .. } = &event.keystroke;
        let is_page = matches!(key.as_str(), "pageup" | "pagedown");
        if event.action.is_some()
            || modifiers.modified()
            || !is_page && window.has_focused_input(cx)
        {
            return;
        }
        let focused = window.focused(cx);
        let around = |part: &Part| {
            let mut around = event.context_stack.iter();
            around.rposition(|context| context.get(CONTEXT) == Some(&part.name))
        };
        let pressed = PRESSED.with_borrow(Weak::upgrade);
        let is_pressed = |part: &Rc<Part>| {
            let is_here = part.window == window.window_handle();
            is_here && pressed.as_ref().is_some_and(|last| Rc::ptr_eq(last, part))
        };
        let holds = |part: &Part| {
            let focused = focused.as_ref();
            focused.is_some_and(|focused| focused.contains(&part.mark, window))
        };
        let mut parts = PARTS.with_borrow(|parts| {
            let parts = parts.iter().filter_map(Weak::upgrade);
            parts
                .filter(|part| around(part).is_some() || is_pressed(part) || holds(part))
                .collect::<Vec<_>>()
        });
        parts.sort_by_key(|part| Reverse((around(part), is_pressed(part), part.room())));
        if parts.iter().any(|part| part.go(key)) {
            window.refresh();
        }
    })
    .detach();
}

pub trait Scrolls: Styled + IntoElement + Sized + 'static {
    type Handle: ScrollbarHandle + Clone;
    const DRAWS_ITS_BAR: bool = false;

    fn tracks(self, handle: &Self::Handle, axis: ScrollbarAxis) -> Self;

    fn name(&mut self) -> Option<ElementId> {
        None
    }

    #[track_caller]
    fn scrolls(self) -> Scrolled<Self>
    where
        Self::Handle: Default,
    {
        Scrolled::new(self, Err(Self::Handle::default))
    }

    #[track_caller]
    fn scrolls_by(self, handle: &Self::Handle) -> Scrolled<Self> {
        Scrolled::new(self, Ok(handle.clone()))
    }
}

impl Scrolls for Stateful<Div> {
    type Handle = ScrollHandle;

    fn tracks(self, handle: &ScrollHandle, axis: ScrollbarAxis) -> Self {
        let this = self.track_scroll(handle);
        match axis {
            ScrollbarAxis::Vertical => this.overflow_y_scroll(),
            ScrollbarAxis::Horizontal => this.overflow_x_scroll(),
            ScrollbarAxis::Both => this.overflow_scroll(),
        }
    }

    fn name(&mut self) -> Option<ElementId> {
        self.interactivity().element_id.clone()
    }
}

impl Scrolls for UniformList {
    type Handle = UniformListScrollHandle;

    fn tracks(self, handle: &UniformListScrollHandle, _: ScrollbarAxis) -> Self {
        self.track_scroll(handle)
    }
}

impl Scrolls for VirtualList {
    type Handle = VirtualListScrollHandle;

    fn tracks(self, handle: &VirtualListScrollHandle, _: ScrollbarAxis) -> Self {
        self.track_scroll(handle)
    }
}

impl Scrolls for List {
    type Handle = ListState;

    fn tracks(self, _: &ListState, _: ScrollbarAxis) -> Self {
        self
    }
}

impl Scrolls for TextView {
    type Handle = ListState;
    const DRAWS_ITS_BAR: bool = true;

    fn tracks(self, _: &ListState, _: ScrollbarAxis) -> Self {
        self.scrollable(true)
    }
}

#[derive(IntoElement)]
pub struct Scrolled<E: Scrolls> {
    id: ElementId,
    area: E,
    handle: Result<E::Handle, fn() -> E::Handle>,
    axis: ScrollbarAxis,
    is_slim: bool,
    radius: Option<Pixels>,
}

impl<E: Scrolls> Scrolled<E> {
    #[track_caller]
    fn new(mut area: E, handle: Result<E::Handle, fn() -> E::Handle>) -> Self {
        Self {
            id: area
                .name()
                .unwrap_or_else(|| ElementId::CodeLocation(*Location::caller())),
            area,
            handle,
            axis: ScrollbarAxis::Vertical,
            is_slim: false,
            radius: None,
        }
    }

    pub fn along(mut self, axis: impl Into<ScrollbarAxis>) -> Self {
        self.axis = axis.into();
        self
    }

    pub fn slim(mut self) -> Self {
        self.is_slim = true;
        self
    }

    pub fn within(mut self, radius: Pixels) -> Self {
        self.radius = Some(radius);
        self
    }

    pub fn in_the_edge(self) -> Self {
        self.mr(px(-12.)).pr(px(12.))
    }
}

impl<E: Scrolls> Styled for Scrolled<E> {
    fn style(&mut self) -> &mut StyleRefinement {
        self.area.style()
    }
}

impl<E: Scrolls + ParentElement> ParentElement for Scrolled<E> {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.area.extend(elements);
    }
}

impl<E: Scrolls> RenderOnce for Scrolled<E> {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (id, axis) = (self.id, self.axis);
        let handle = self.handle.unwrap_or_else(|make| {
            let kept = window.use_keyed_state((id.clone(), "offset"), cx, |_, _| make());
            kept.read(cx).clone()
        });
        let shown: Rc<dyn ScrollbarHandle> = Rc::new(handle.clone());
        let part = window.use_keyed_state((id.clone(), "part"), cx, |window, cx| {
            let part = Rc::new(Part {
                name: cx.entity_id().to_string().into(),
                mark: cx.focus_handle(),
                window: window.window_handle(),
                shown: RefCell::new((shown.clone(), axis)),
            });
            PARTS.with_borrow_mut(|parts| {
                parts.retain(|part| part.strong_count() > 0);
                parts.push(Rc::downgrade(&part));
            });
            part
        });
        let part = part.read(cx).clone();
        part.shown.replace((shown.clone(), axis));
        let mut context = KeyContext::default();
        context.set(CONTEXT, part.name.clone());
        let (mark, pressed) = (part.mark.clone(), Rc::downgrade(&part));
        let style = self.area.style();
        let layout = StyleRefinement {
            size: take(&mut style.size),
            min_size: take(&mut style.min_size),
            max_size: take(&mut style.max_size),
            margin: take(&mut style.margin),
            flex_basis: style.flex_basis.take(),
            flex_grow: style.flex_grow.take(),
            flex_shrink: style.flex_shrink.take(),
            align_self: style.align_self.take(),
            ..Default::default()
        };
        let end = match (self.radius, style.corner_radii.top_right) {
            (Some(radius), _) | (None, Some(AbsoluteLength::Pixels(radius))) => radius * 0.4,
            _ => px(0.),
        };
        let trimmed = Trimmed {
            shown: shown.clone(),
            ends: match axis {
                ScrollbarAxis::Vertical => size(px(0.), end),
                ScrollbarAxis::Horizontal => size(end, px(0.)),
                ScrollbarAxis::Both => size(end, end),
            },
        };
        let bar = Scrollbar::new(&trimmed)
            .axis(axis)
            .id((id, "bar"))
            .when(self.is_slim, |bar| {
                bar.styles(|styles| {
                    styles
                        .track(|track| track.width(px(8.)))
                        .thumb(|thumb| thumb.width(px(4.)).inset(px(2.)))
                        .thumb_hover(|thumb| thumb.width(px(6.)).inset(px(1.)))
                        .thumb_active(|thumb| thumb.width(px(6.)).inset(px(1.)))
                })
            });
        Scrollbar::bind_scroll_parent(div(), shown, axis)
            .relative()
            .flex()
            .map(|this| match axis {
                ScrollbarAxis::Vertical => this.flex_col().min_h_0(),
                ScrollbarAxis::Horizontal => this.min_w_0(),
                ScrollbarAxis::Both => this.flex_col().min_h_0().min_w_0(),
            })
            .refine_style(&layout)
            .key_context(context)
            .capture_any_mouse_down(move |_, _, _| {
                PRESSED.set(pressed.clone());
            })
            .child(self.area.tracks(&handle, axis).flex_auto().size_full())
            .child(
                canvas(
                    move |_, window, cx| window.set_focus_handle(&mark, cx),
                    |_, (), _, _| {},
                )
                .absolute(),
            )
            .when(!E::DRAWS_ITS_BAR, |this| this.child(bar))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::component::Root;
    use gpui_kit::component::input::{Input, InputState};
    use std::fs;
    use std::path::Path;
    use std::prelude::v1::test;

    struct Page {
        rows: usize,
        scroll: ScrollHandle,
        beside: ScrollHandle,
        focus: FocusHandle,
        field: Entity<InputState>,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let rows = |count| (0..count).map(|_| div().h(px(20.)).flex_shrink_0());
            div()
                .size_full()
                .flex()
                .track_focus(&self.focus)
                .child(
                    div()
                        .id("page")
                        .flex()
                        .flex_col()
                        .w(px(300.))
                        .h(px(400.))
                        .scrolls_by(&self.scroll)
                        .children(rows(self.rows))
                        .child(Input::new(&self.field)),
                )
                .child(
                    div()
                        .id("beside")
                        .w(px(100.))
                        .h(px(200.))
                        .scrolls_by(&self.beside)
                        .children(rows(50)),
                )
        }
    }

    fn page(cx: &mut TestAppContext, rows: usize) -> (Entity<Page>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(Default::default(), cx);
            bind_keys(cx);
        });
        let mut made = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let page = cx.new(|cx| Page {
                rows,
                scroll: ScrollHandle::new(),
                beside: ScrollHandle::new(),
                focus: cx.focus_handle(),
                field: cx.new(|cx| InputState::new(window, cx)),
            });
            made = Some(page.clone());
            Root::new(page, window, cx)
        });
        cx.simulate_resize(size(px(600.), px(500.)));
        cx.run_until_parked();
        (made.unwrap(), cx)
    }

    fn at(page: &Entity<Page>, cx: &VisualTestContext) -> [f32; 2] {
        page.read_with(cx, |page, _| {
            [&page.scroll, &page.beside].map(|scroll| f32::from(scroll.offset().y))
        })
    }

    fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
        let none = Modifiers::none();
        cx.simulate_mouse_move(from, None, none);
        cx.simulate_mouse_down(from, MouseButton::Left, none);
        cx.simulate_mouse_move(to, MouseButton::Left, none);
        cx.simulate_mouse_up(to, MouseButton::Left, none);
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn the_bar_scrolls_only_what_does_not_fit(cx: &mut TestAppContext) {
        let [top, middle] = [10., 200.].map(|y| point(px(294.), px(y)));
        let (short, visual) = page(cx, 5);
        drag(visual, top, middle);
        assert_eq!(at(&short, visual)[0], 0.);
        let (long, visual) = page(cx, 100);
        drag(visual, top, middle);
        let dragged = at(&long, visual)[0];
        assert!(dragged < -500., "{dragged}");
        drag(visual, point(px(294.), px(390.)), point(px(294.), px(390.)));
        let pressed = at(&long, visual)[0];
        assert!(pressed < dragged, "{pressed}");
        assert_eq!(at(&long, visual)[1], 0.);
    }

    #[gpui_kit::test]
    fn the_keys_scroll_the_part_that_was_pressed(cx: &mut TestAppContext) {
        let (page, cx) = page(cx, 100);
        page.update_in(cx, |page, window, cx| window.focus(&page.focus, cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("down");
        assert_eq!(at(&page, cx), [-48., 0.]);
        cx.simulate_keystrokes("pagedown up");
        assert_eq!(at(&page, cx), [-360., 0.]);
        cx.simulate_click(point(px(340.), px(50.)), Modifiers::none());
        cx.simulate_keystrokes("end");
        assert_eq!(at(&page, cx), [-360., -800.]);
        cx.simulate_keystrokes("end");
        cx.simulate_keystrokes("home");
        assert_eq!(at(&page, cx)[1], 0.);
    }

    #[gpui_kit::test]
    fn a_field_keeps_its_own_keys(cx: &mut TestAppContext) {
        let (page, cx) = page(cx, 100);
        page.update_in(cx, |page, window, cx| {
            page.field.update(cx, |field, cx| field.focus(window, cx));
        });
        cx.run_until_parked();
        let before = at(&page, cx);
        cx.simulate_keystrokes("up down home end left right");
        assert_eq!(at(&page, cx), before);
        page.update(cx, |page, _| page.scroll.set_offset(Point::default()));
        cx.simulate_keystrokes("pagedown");
        assert_eq!(at(&page, cx), [-360., 0.]);
    }

    #[test]
    fn everything_that_scrolls_has_its_bar() {
        let raw = [
            "overflow_scroll(",
            "overflow_x_scroll(",
            "overflow_y_scroll(",
            ".track_scroll(",
        ];
        let lists = ["uniform_list(", "virtual_list(", "ListState::new("];
        let mut paths = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(file) = paths.pop() {
            if file.is_dir() {
                paths.extend(
                    fs::read_dir(file)
                        .unwrap()
                        .map(|entry| entry.unwrap().path()),
                );
                continue;
            }
            let text = fs::read_to_string(&file).unwrap();
            if file.ends_with("ui/scroll.rs") {
                continue;
            }
            let count = |parts: &[&str]| {
                parts
                    .iter()
                    .map(|part| text.matches(part).count())
                    .sum::<usize>()
            };
            assert_eq!(
                count(&raw),
                0,
                "{} scrolls without .scrolls()",
                file.display()
            );
            assert!(
                count(&lists) <= count(&[".scrolls()", ".scrolls_by("]),
                "{} has a list without .scrolls()",
                file.display()
            );
        }
    }
}
