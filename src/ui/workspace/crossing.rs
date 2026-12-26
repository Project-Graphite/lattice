use super::layout::Aim;
use super::switcher::DraggedSpace;
use super::{Dragged, Load, Workspace};
use crate::frame::{Frame, monitor_at};
use crate::settings::WindowPlace;
use crate::theme::{corner, ink};
use crate::ui::Hub;
use crate::ui::windows::{self, Screen};
use gpui_kit::component::v_flex;
use gpui_kit::*;

const OUTSIDE: Point<Pixels> = point(px(-1.), px(-1.));

#[derive(Clone)]
pub(super) enum Carried {
    Tab(Box<Dragged>),
    Space(DraggedSpace),
}

struct Crossing {
    from: AnyWindowHandle,
    at: Point<Pixels>,
    carried: Carried,
    over: Option<(Screen, Point<Pixels>)>,
    passing_on: bool,
}

impl Global for Crossing {}

struct Start {
    window: WindowId,
    carried: AnyWeakEntity,
}

impl Global for Start {}

pub fn is_outside(cx: &App) -> bool {
    cx.has_global::<Crossing>()
}

pub fn began_in(window: WindowId, cx: &App) -> bool {
    cx.try_global::<Start>()
        .is_some_and(|start| start.window == window && start.carried.is_upgradable())
}

pub(super) fn follows<T: Clone + 'static>(
    hub: Entity<Hub>,
    carried: fn(T) -> Carried,
) -> impl Fn(&DragMoveEvent<T>, &mut Window, &mut App) {
    move |event, window, cx| {
        let carried = carried(event.drag(cx).clone());
        follow(carried, event.event.position, &hub, window, cx);
    }
}

pub(super) fn lets_go(
    hub: Entity<Hub>,
    workspace: Entity<Workspace>,
) -> impl Fn(&MouseUpEvent, &mut Window, &mut App) {
    move |event, window, cx| let_go(event.position, &hub, &workspace, window, cx)
}

pub fn stop(window: &mut Window, cx: &mut App) {
    if is_outside(cx) {
        cx.remove_global::<Crossing>();
    }
    cx.stop_active_drag(window);
    cx.refresh_windows();
}

fn area(window: &Window) -> Bounds<Pixels> {
    Bounds::new(Point::default(), window.viewport_size())
}

fn spot(at: Point<Pixels>, window: &Window) -> Point<f32> {
    let scale = window.scale_factor();
    Frame::corner_of(window) + at.map(|length| f32::from(length) * scale)
}

fn under(
    spot: Point<f32>,
    hub: &Entity<Hub>,
    window: &Window,
    cx: &mut App,
) -> Option<(Screen, Point<Pixels>)> {
    let screens = &hub.read(cx).screens;
    let others = screens
        .beside(window.window_handle())
        .cloned()
        .collect::<Vec<_>>();
    others.into_iter().find_map(|screen| {
        let inside = screen.window.update(cx, |_, window, cx| {
            let scale = window.scale_factor();
            let at = (spot - Frame::corner_of(window)).map(|length| px(length / scale));
            (area(window).contains(&at)
                && !screen
                    .workspace
                    .update(cx, |other, cx| other.is_covered(window, cx))
                    .unwrap_or(true)
                && Frame::of(window).is_none_or(|frame| frame.is_on_top_at(spot)))
            .then_some(at)
        });
        Some((screen, inside.ok()??))
    })
}

fn pass_on(screen: &Screen, event: PlatformInput, cx: &mut App) {
    screen
        .window
        .update(cx, |_, window, cx| window.dispatch_event(event, cx))
        .ok();
    cx.propagate();
}

pub fn follow_from_the_start<T: 'static>(carried: T, window: &Window, cx: &mut App) -> Entity<T> {
    let carried = cx.new(|_| carried);
    cx.set_global(Start {
        window: window.window_handle().window_id(),
        carried: carried.downgrade().into(),
    });
    window.defer(cx, |window, cx| {
        window.dispatch_event(moved(window.mouse_position()), cx);
    });
    carried
}

fn moved(position: Point<Pixels>) -> PlatformInput {
    PlatformInput::MouseMove(MouseMoveEvent {
        position,
        pressed_button: Some(MouseButton::Left),
        ..MouseMoveEvent::default()
    })
}

fn follow(
    carried: Carried,
    at: Point<Pixels>,
    hub: &Entity<Hub>,
    window: &mut Window,
    cx: &mut App,
) {
    let last = cx.try_global::<Crossing>();
    if last.is_some_and(|last| last.passing_on) {
        return;
    }
    let outside = !area(window).contains(&at);
    if !outside && last.is_none() {
        return;
    }
    let left = last.and_then(|last| last.over.clone());
    let over = outside
        .then(|| under(spot(at, window), hub, window, cx))
        .flatten();
    let [was, is] = [&left, &over].map(|over| over.as_ref().map(|(screen, _)| screen.window));
    let is_tab = matches!(carried, Carried::Tab(_));
    cx.set_global(Crossing {
        from: window.window_handle(),
        at,
        carried,
        over: over.clone(),
        passing_on: true,
    });
    if let Some((screen, _)) = left.filter(|_| was != is) {
        pass_on(&screen, moved(OUTSIDE), cx);
    }
    if let Some((screen, at)) = over.filter(|_| is_tab) {
        pass_on(&screen, moved(at), cx);
    }
    if outside {
        cx.global_mut::<Crossing>().passing_on = false;
    } else {
        cx.remove_global::<Crossing>();
    }
    if was != is {
        cx.refresh_windows();
    }
}

fn let_go(
    at: Point<Pixels>,
    hub: &Entity<Hub>,
    workspace: &Entity<Workspace>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(last) = cx.try_global::<Crossing>() else {
        return;
    };
    follow(last.carried.clone(), at, hub, window, cx);
    if !is_outside(cx) {
        return;
    }
    let Crossing { carried, over, .. } = cx.remove_global::<Crossing>();
    match (carried, over) {
        (Carried::Tab(_), Some((screen, position))) => pass_on(
            &screen,
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                ..MouseUpEvent::default()
            }),
            cx,
        ),
        (Carried::Tab(dragged), None) => workspace.update(cx, |this, cx| {
            let place = this.place_at(at, window, cx);
            this.tear_off(dragged.load, place, window, cx);
        }),
        (Carried::Space(space), Some((screen, _))) => workspace.update(cx, |this, cx| {
            this.move_into(space.id, screen, window, cx);
        }),
        (Carried::Space(space), None) => workspace.update(cx, |this, cx| {
            let place = this.place_at(at, window, cx);
            this.move_out_to(space.id, place, window, cx);
        }),
    }
    cx.refresh_windows();
}

impl Workspace {
    fn place_at(&self, at: Point<Pixels>, window: &Window, cx: &App) -> Option<WindowPlace> {
        let spot = spot(at, window);
        let (display, room, scale) = monitor_at(spot, window, cx)?;
        Some(WindowPlace {
            screen: windows::screen_name(&*display),
            ..windows::under(
                spot.map(|length| px(length / scale)),
                room,
                &self.place_of(window, cx),
            )
        })
    }

    fn aimed_at(&self) -> Option<String> {
        match self.aim? {
            Aim::Space(id) => Some(self.spaces[self.space_at(id)?].name()),
            _ => Some(self.shown_name()),
        }
    }

    fn stays(&self, carried: &Carried, cx: &App) -> bool {
        let tab = match carried {
            Carried::Space(space) => return !self.can_move_out(space.id),
            Carried::Tab(dragged) => self.carried_tab(&dragged.load, cx),
        };
        tab.is_some_and(|tab| {
            self.has_only(tab) || self.window_where(|other| other.has_only(tab), cx).is_some()
        })
    }

    pub(super) fn outcome(&self, cx: &App) -> Option<String> {
        let Crossing { carried, over, .. } = cx.try_global::<Crossing>()?;
        let Some((screen, _)) = over else {
            return Some(if self.stays(carried, cx) {
                "Already in its own window".to_owned()
            } else {
                "New window".to_owned()
            });
        };
        let other = screen.workspace.upgrade()?;
        let other = other.read(cx);
        Some(match carried {
            Carried::Tab(dragged) => {
                let verb = match &dragged.load {
                    Load::Open(open) if self.tab_of(open, cx).is_none() => "Open in",
                    _ => "Move to",
                };
                format!("{verb} {}", other.aimed_at()?)
            }
            Carried::Space(_) => format!("Move to {}'s window", other.shown_name()),
        })
    }

    pub(super) fn crossing(&self, cx: &App) -> Option<AnyElement> {
        let crossing = cx.try_global::<Crossing>()?;
        let ink = ink(cx);
        if crossing.from != self.window {
            let over = crossing.over.as_ref();
            let joins = matches!(crossing.carried, Carried::Space(_))
                && over.is_some_and(|(screen, _)| screen.window == self.window);
            return joins.then(|| {
                deferred(
                    div()
                        .absolute()
                        .inset(px(5.))
                        .rounded(corner(9.))
                        .bg(ink.text.opacity(0.09))
                        .border_2()
                        .border_color(ink.text.opacity(0.45)),
                )
                .with_priority(3)
                .into_any_element()
            });
        }
        let title = match &crossing.carried {
            Carried::Tab(dragged) => &dragged.title,
            Carried::Space(space) => &space.name,
        };
        Some(
            deferred(
                anchored()
                    .position(crossing.at)
                    .offset(point(px(14.), px(20.)))
                    .snap_to_window_with_margin(px(8.))
                    .child(
                        v_flex()
                            .px_3()
                            .py_2()
                            .gap_0p5()
                            .max_w(px(320.))
                            .rounded(corner(9.))
                            .bg(ink.overlay)
                            .border_1()
                            .border_color(ink.outline_strong)
                            .text_size(px(13.))
                            .text_color(ink.text)
                            .child(div().truncate().child(title.clone()))
                            .children(self.outcome(cx).map(|does| {
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(does)
                            })),
                    ),
            )
            .with_priority(3)
            .beyond_window()
            .into_any_element(),
        )
    }
}
