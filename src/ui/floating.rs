use super::motion::{comes, goes, leaving};
use gpui_kit::base::{
    Align, POPUP_PRIORITY, Placement, Positioner, layer_priority, popups_beyond_window,
};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ElementExt, Selectable};
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;

pub const GAP: f32 = 6.;
pub const EDGE: f32 = 8.;

fn above_all(layer: Positioner, cx: &App) -> Deferred {
    let layer = deferred(layer).with_priority(layer_priority(POPUP_PRIORITY));
    if popups_beyond_window(cx) {
        layer.beyond_window()
    } else {
        layer
    }
}

pub fn beside(
    place: Bounds<Pixels>,
    side: Placement,
    align: Align,
    panel: impl IntoElement,
    cx: &App,
) -> Deferred {
    above_all(
        Positioner::side(place)
            .placement(side)
            .align(align)
            .offset(px(GAP))
            .margin(px(EDGE))
            .child(panel),
        cx,
    )
}

pub struct Gone<T> {
    pub was: T,
    _until: Task<()>,
}

pub fn gone<V: 'static, T: 'static>(
    was: T,
    place: fn(&mut V) -> &mut Option<Gone<T>>,
    cx: &mut Context<V>,
) -> Option<Gone<T>> {
    if cx.reduce_motion() {
        return None;
    }
    let until = cx.spawn(async move |this, cx| {
        cx.background_executor().timer(leaving()).await;
        this.update(cx, |this, cx| {
            *place(this) = None;
            cx.notify();
        })
        .ok();
    });
    Some(Gone { was, _until: until })
}

pub fn going(menu: &Entity<PopupMenu>, to: f32) -> impl IntoElement + use<> {
    goes(
        ("goes", menu.entity_id()),
        to,
        div()
            .capture_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .child(menu.clone()),
    )
}

pub fn coming(menu: &Entity<PopupMenu>, from: f32) -> impl IntoElement + use<> {
    let rows = Rc::new(Cell::new(None));
    let known = rows.clone();
    let everywhere = |window: &mut Window| {
        window.insert_hitbox(window.content_mask().bounds, HitboxBehavior::Normal)
    };
    let below = canvas(
        move |_, window, _| everywhere(window),
        move |_, outside, window, _| {
            if let Some(rows) = known.take() {
                window.set_cursor_style(CursorStyle::PointingHand, &rows);
            }
            window.set_cursor_style(CursorStyle::Arrow, &outside);
        },
    );
    let above = canvas(
        move |_, window, _| rows.set(Some(everywhere(window))),
        |_, (), _, _| {},
    );
    comes(
        ("comes", menu.entity_id()),
        from,
        div()
            .child(below.absolute())
            .child(menu.clone())
            .child(deferred(above).with_priority(usize::MAX)),
    )
}

#[derive(Default)]
struct Dropping {
    menu: Option<(Entity<PopupMenu>, Subscription)>,
    gone: Option<Gone<Entity<PopupMenu>>>,
    at: Rc<Cell<Point<Pixels>>>,
}

type Fill = dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu;

#[derive(IntoElement)]
pub struct Dropdown<T: Selectable + IntoElement + 'static> {
    id: ElementId,
    anchor: Anchor,
    trigger: T,
    fill: Rc<Fill>,
}

pub trait DropdownMenu: Selectable + InteractiveElement + IntoElement + 'static {
    fn dropdown_menu(
        self,
        fill: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Dropdown<Self> {
        self.dropdown_menu_with_anchor(Anchor::TopLeft, fill)
    }

    fn dropdown_menu_with_anchor(
        mut self,
        anchor: Anchor,
        fill: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Dropdown<Self> {
        let id = self.interactivity().element_id.clone();
        Dropdown {
            id: ElementId::NamedChild(id.unwrap_or(0.into()).into(), "dropdown".into()),
            anchor,
            trigger: self,
            fill: Rc::new(fill),
        }
    }
}

impl DropdownMenu for super::buttons::Button {}

impl Dropping {
    fn open(
        state: &Entity<Self>,
        fill: &Rc<Fill>,
        popover: WeakEntity<gpui_kit::component::popover::PopoverState>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<PopupMenu> {
        let menu = PopupMenu::build(window, cx, |menu, window, cx| fill(menu, window, cx));
        menu.focus_handle(cx).focus(window, cx);
        let closing = state.downgrade();
        let closes = window.subscribe(&menu, cx, move |_, _: &DismissEvent, window, cx| {
            popover
                .update(cx, |popover, cx| popover.dismiss(window, cx))
                .ok();
            closing
                .update(cx, |this, cx| {
                    if let Some((menu, _)) = this.menu.take() {
                        this.gone = gone(menu, |this| &mut this.gone, cx);
                        cx.notify();
                    }
                })
                .ok();
        });
        state.update(cx, |this, _| {
            this.menu = Some((menu.clone(), closes));
            this.gone = None;
        });
        menu
    }
}

impl<T: Selectable + IntoElement + 'static> RenderOnce for Dropdown<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            anchor,
            trigger,
            fill,
        } = self;
        let state = window.use_keyed_state(id.clone(), cx, |_, _| Dropping::default());
        let is_below = matches!(
            anchor,
            Anchor::TopLeft | Anchor::TopCenter | Anchor::TopRight
        );
        let from = if is_below { -GAP } else { GAP };
        let this = state.read(cx);
        let gone = this.gone.as_ref().map(|gone| {
            let place = Positioner::corner(Anchor::TopLeft, this.at.get());
            above_all(place.child(going(&gone.was, from)), cx)
        });
        let popover = Popover::new(ElementId::NamedChild(id.into(), "popover".into()))
            .appearance(false)
            .overlay_closable(false)
            .trigger(trigger)
            .anchor(anchor)
            .content(move |_, window, cx| {
                let known = state.read(cx).menu.as_ref().map(|(menu, _)| menu.clone());
                let menu = known
                    .unwrap_or_else(|| Dropping::open(&state, &fill, cx.weak_entity(), window, cx));
                let at = state.read(cx).at.clone();
                div()
                    .on_prepaint(move |bounds, _, _| at.set(bounds.origin))
                    .child(coming(&menu, from))
            });
        div().child(popover).children(gone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Motion, WorkingMark};
    use crate::theme;
    use crate::ui::buttons::Button;
    use crate::ui::motion;
    use gpui_kit::TestAppContext;
    use gpui_kit::component::Root;
    use gpui_kit::component::menu::PopupMenuItem;
    use std::prelude::v1::test;

    struct Choices {
        picked: usize,
        filled: Rc<Cell<usize>>,
        button: Rc<Cell<Bounds<Pixels>>>,
        menu: Rc<Cell<Bounds<Pixels>>>,
    }

    impl Render for Choices {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let (filled, this) = (self.filled.clone(), cx.weak_entity());
            let (button, menu) = (self.button.clone(), self.menu.clone());
            let choices =
                Button::new("choices")
                    .label("Choices")
                    .dropdown_menu(move |popup, _, _| {
                        filled.set(filled.get() + 1);
                        let (this, menu) = (this.clone(), menu.clone());
                        let row = PopupMenuItem::element(move |_, _| {
                            let menu = menu.clone();
                            div()
                                .relative()
                                .child("Oil")
                                .on_prepaint(move |place, _, _| menu.set(place))
                        });
                        popup.item(row.on_click(move |_, _, cx| {
                            this.update(cx, |this, _| this.picked += 1).ok();
                        }))
                    });
            div().size_full().child(
                div()
                    .relative()
                    .w(px(120.))
                    .on_prepaint(move |place, _, _| button.set(place))
                    .child(choices),
            )
        }
    }

    #[gpui_kit::test]
    fn a_menu_drops_from_its_button_picks_and_closes(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(Default::default(), cx);
            motion::set(Motion::Off, WorkingMark::Lap, cx);
        });
        let filled = Rc::<Cell<usize>>::default();
        let button = Rc::<Cell<Bounds<Pixels>>>::default();
        let menu = Rc::<Cell<Bounds<Pixels>>>::default();
        let choices = cx.new(|_| Choices {
            picked: 0,
            filled: filled.clone(),
            button: button.clone(),
            menu: menu.clone(),
        });
        let shown = choices.clone();
        let (_, cx) = cx.add_window_view(|window, cx| Root::new(shown, window, cx));
        cx.run_until_parked();
        let on_button = button.get().origin + point(px(20.), px(10.));
        let click = |at: Point<Pixels>, cx: &mut gpui_kit::VisualTestContext| {
            cx.simulate_click(at, Modifiers::none());
            cx.run_until_parked();
        };
        click(on_button, cx);
        assert_eq!(filled.get(), 1);
        assert!(menu.get().top() >= button.get().bottom());
        click(menu.get().center(), cx);
        assert_eq!(choices.read_with(cx, |choices, _| choices.picked), 1);
        click(on_button, cx);
        assert_eq!(filled.get(), 2);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        click(on_button, cx);
        assert_eq!(filled.get(), 3);
        click(point(px(500.), px(400.)), cx);
        click(on_button, cx);
        assert_eq!(filled.get(), 4);
        click(on_button, cx);
        click(menu.get().center(), cx);
        assert_eq!(choices.read_with(cx, |choices, _| choices.picked), 1);
    }
}
