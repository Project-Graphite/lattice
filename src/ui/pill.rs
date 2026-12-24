use super::motion::rise;
use super::requests::{RequestCard, press, settle, sync};
use super::{Hub, icon, state_mark};
use crate::alerts::{FINISHED, alerting};
use crate::frame::Frame;
use crate::live::{Activity, Live, LiveSession};
use crate::settings::{PillOpens, PillPlace, PillSize};
use crate::theme::ink;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::time::Duration;

const REST: Duration = Duration::from_millis(300);
const LEAVE: Duration = Duration::from_millis(600);
const LINGER: Duration = Duration::from_secs(5);
const OPEN_WIDTH: Pixels = px(400.);
const OPEN_HEIGHT: Pixels = px(560.);
const GAP: Pixels = px(8.);
const MARGIN: Pixels = px(16.);
const MARKS: usize = 5;

actions!(pill, [Shut]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", Shut, Some("Pill"))]);
}

pub enum PillEvent {
    OpenLattice(Option<String>),
    Moved(Point<Pixels>),
    Shut,
}

pub struct Pill {
    hub: Entity<Hub>,
    focus: FocusHandle,
    place: Point<Pixels>,
    area: Bounds<Pixels>,
    size: Size<Pixels>,
    sits: PillPlace,
    cards: Vec<Entity<RequestCard>>,
    rows: usize,
    pub open: bool,
    by_itself: bool,
    sent_away: bool,
    _waiting: Option<Task<()>>,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<PillEvent> for Pill {}

pub fn shown(live: &Live) -> Vec<&LiveSession> {
    live.sessions
        .iter()
        .filter(|session| alerting(session).is_some() || session.activity == Activity::Working)
        .collect()
}

pub fn needs_you(live: &Live) -> bool {
    live.sessions
        .iter()
        .filter_map(alerting)
        .any(|(_, needs)| needs != FINISHED)
}

fn label(live: &Live) -> String {
    let waiting = live
        .sessions
        .iter()
        .filter_map(|session| Some((session, alerting(session)?.1)))
        .collect::<Vec<_>>();
    let unfinished = waiting
        .iter()
        .filter(|(_, needs)| *needs != FINISHED)
        .count();
    let working = live
        .sessions
        .iter()
        .filter(|session| session.activity == Activity::Working)
        .collect::<Vec<_>>();
    match (unfinished, waiting.first(), working.as_slice()) {
        (2.., ..) => format!("{unfinished} need you"),
        (1, ..) => waiting
            .iter()
            .find(|(_, needs)| *needs != FINISHED)
            .map(|(session, needs)| format!("{} {needs}", session.title))
            .unwrap_or_default(),
        (_, _, [only]) => only.title.clone(),
        (_, _, [_, ..]) => format!("{} working", working.len()),
        (_, Some((session, needs)), []) if waiting.len() == 1 => {
            format!("{} {needs}", session.title)
        }
        (_, Some(_), []) => format!("{} finished", waiting.len()),
        (_, None, []) => "Nothing running".to_owned(),
    }
}

pub fn measure(wanted: PillSize) -> Size<Pixels> {
    match wanted {
        PillSize::Small => size(px(212.), px(30.)),
        PillSize::Medium => size(px(250.), px(36.)),
        PillSize::Large => size(px(310.), px(44.)),
    }
}

pub fn place_in(
    area: Bounds<Pixels>,
    wanted: Option<Point<Pixels>>,
    pill: Size<Pixels>,
) -> Point<Pixels> {
    let last = area.bottom_right() - point(pill.width, pill.height);
    let at = wanted.unwrap_or(last - point(MARGIN, MARGIN));
    point(
        at.x.min(last.x).max(area.left()),
        at.y.min(last.y).max(area.top()),
    )
}

pub fn spot(area: Bounds<Pixels>, place: PillPlace, pill: Size<Pixels>) -> Option<Point<Pixels>> {
    let (left, top) = (area.left() + MARGIN, area.top() + MARGIN);
    let middle = area.center().x - pill.width / 2.;
    let right = area.right() - pill.width - MARGIN;
    let bottom = area.bottom() - pill.height - MARGIN;
    Some(match place {
        PillPlace::WhereDragged => return None,
        PillPlace::TopLeft => point(left, top),
        PillPlace::Top => point(middle, top),
        PillPlace::TopRight => point(right, top),
        PillPlace::BottomLeft => point(left, bottom),
        PillPlace::Bottom => point(middle, bottom),
        PillPlace::BottomRight => point(right, bottom),
    })
}

pub fn bounds(area: Bounds<Pixels>, pill: Bounds<Pixels>, open: bool) -> Bounds<Pixels> {
    if !open {
        return pill;
    }
    let (left, up) = towards(area, pill);
    let height = OPEN_HEIGHT.min(if up {
        pill.bottom() - area.top()
    } else {
        area.bottom() - pill.top()
    });
    Bounds::new(
        point(
            if left {
                pill.right() - OPEN_WIDTH
            } else {
                pill.left()
            },
            if up {
                pill.bottom() - height
            } else {
                pill.top()
            },
        ),
        size(OPEN_WIDTH, height),
    )
}

fn towards(area: Bounds<Pixels>, pill: Bounds<Pixels>) -> (bool, bool) {
    let (middle, centre) = (pill.center(), area.center());
    (middle.x > centre.x, middle.y > centre.y)
}

impl Pill {
    pub fn new(
        hub: Entity<Hub>,
        area: Bounds<Pixels>,
        place: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            _subscriptions: [
                cx.observe_in(&hub, window, |this, _, window, cx| this.follow(window, cx)),
                cx.observe_window_activation(window, |this, window, cx| {
                    if !window.is_window_active()
                        && this.open
                        && this.opens(cx) != PillOpens::WhileWorking
                    {
                        this.turn(false, window, cx);
                    }
                }),
                cx.observe_window_bounds(window, |this, window, cx| {
                    let place = window.bounds().origin;
                    let closed = window.bounds().size.height < this.size.height * 1.5;
                    if !this.open && closed && place != this.place {
                        this.place = place;
                        this.area = area_of(place, this.size, cx).unwrap_or(this.area);
                        cx.emit(PillEvent::Moved(place));
                    }
                }),
            ],
            size: measure(hub.read(cx).settings.pill_size),
            sits: hub.read(cx).settings.pill_place,
            hub,
            focus: cx.focus_handle(),
            place,
            area,
            cards: Vec::new(),
            rows: 0,
            open: false,
            by_itself: false,
            sent_away: false,
            _waiting: None,
        };
        this.follow(window, cx);
        this.arrange(window, cx);
        this
    }

    fn opens(&self, cx: &App) -> PillOpens {
        self.hub.read(cx).settings.pill_opens
    }

    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let rows = shown(&hub.in_use()).len();
        let busy = rows > 0;
        let (size, sits) = (measure(hub.settings.pill_size), hub.settings.pill_place);
        if (size, sits) != (self.size, self.sits) {
            (self.size, self.sits) = (size, sits);
            let wanted = spot(self.area, sits, size).unwrap_or(self.place);
            self.place = place_in(self.area, Some(wanted), size);
            self.arrange(window, cx);
        }
        if self.opens(cx) == PillOpens::WhileWorking {
            self.sent_away &= busy;
            if busy && !self.open && !self.sent_away {
                return self.show_by_itself(window, cx);
            }
            if busy {
                self._waiting = None;
            } else if self.open && self.by_itself && self._waiting.is_none() {
                self.later(
                    LINGER,
                    |this, window, cx| this.turn(false, window, cx),
                    window,
                    cx,
                );
            }
        }
        if self.open {
            sync(
                &mut self.cards,
                &self.hub.clone(),
                |_, _| true,
                true,
                window,
                cx,
            );
        }
        if std::mem::replace(&mut self.rows, rows) != rows {
            settle(&self.cards, cx);
        }
        cx.notify();
    }

    fn arrange(&self, window: &Window, cx: &mut Context<Self>) {
        let bounds = bounds(self.area, Bounds::new(self.place, self.size), self.open);
        let scale = window.scale_factor();
        if let Some(frame) = Frame::of(window) {
            cx.spawn(async move |_, _| frame.place(bounds, scale))
                .detach();
        }
    }

    fn later(
        &mut self,
        wait: Duration,
        act: fn(&mut Self, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self._waiting = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update_in(cx, |this, window, cx| {
                this._waiting = None;
                act(this, window, cx);
            })
            .ok();
        }));
    }

    fn show_by_itself(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        self.by_itself = true;
        self.follow(window, cx);
        self.arrange(window, cx);
    }

    fn pointed_at(&mut self, inside: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.opens(cx) != PillOpens::OnHover || inside == self.open {
            self._waiting = None;
        } else if inside {
            self.later(REST, Self::show_by_itself, window, cx);
        } else if self.by_itself && !window.is_window_active() {
            self.later(
                LEAVE,
                |this, window, cx| this.turn(false, window, cx),
                window,
                cx,
            );
        }
    }

    pub fn turn(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open = open;
        self.by_itself = false;
        self.sent_away = !open;
        self._waiting = None;
        if open {
            window.activate_window();
            window.focus(&self.focus, cx);
        } else {
            cx.emit(PillEvent::Shut);
        }
        self.follow(window, cx);
        self.arrange(window, cx);
    }

    fn pill(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let live = &hub.in_use();
        let sessions = shown(live);
        let waiting = needs_you(live);
        let resting = !waiting && !self.open;
        let idle = f32::from(hub.settings.pill_idle_percent) / 100.;
        let text = match hub.settings.pill_size {
            PillSize::Small => 11.5,
            PillSize::Medium => 12.5,
            PillSize::Large => 14.,
        };
        h_flex()
            .id("pill")
            .w(self.size.width)
            .h(self.size.height)
            .flex_shrink_0()
            .pr_3()
            .rounded_full()
            .bg(ink.surface)
            .border_1()
            .border_color(if waiting {
                ink.warning
            } else {
                ink.outline_strong
            })
            .text_size(px(text))
            .cursor_pointer()
            .when(resting, |this| this.opacity(idle))
            .hover(|style| style.bg(ink.raised).opacity(1.))
            .child(
                div()
                    .h_full()
                    .pl_2()
                    .pr_1()
                    .flex()
                    .items_center()
                    .text_color(ink.muted)
                    .when(!self.open, |this| {
                        this.window_control_area(WindowControlArea::Drag)
                    })
                    .child(icon(IconName::GripVertical, 12.)),
            )
            .child(
                h_flex().gap_1().flex_shrink_0().children(
                    sessions
                        .iter()
                        .take(MARKS)
                        .map(|session| state_mark(session.activity, cx)),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pl_2()
                    .truncate()
                    .child(label(live)),
            )
            .on_click(cx.listener(|this, _, window, cx| this.turn(!this.open, window, cx)))
    }

    fn panel(&self, up: bool, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let live = &self.hub.read(cx).in_use();
        let rows = shown(live)
            .into_iter()
            .map(|session| {
                let id = session.id.clone();
                h_flex()
                    .id(SharedString::from(id.clone()))
                    .px_4()
                    .py_2()
                    .gap_3()
                    .cursor_pointer()
                    .hover(|style| style.bg(ink.raised))
                    .child(state_mark(session.activity, cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(session.title.clone()))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(11.5))
                                    .text_color(ink.muted)
                                    .child(
                                        alerting(session)
                                            .map(|(_, needs)| needs.to_owned())
                                            .or_else(|| session.doing.clone())
                                            .unwrap_or_else(|| session.activity.label().to_owned()),
                                    ),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.turn(false, window, cx);
                        cx.emit(PillEvent::OpenLattice(Some(id.clone())));
                    }))
            })
            .collect::<Vec<_>>();
        let panel = v_flex()
            .id("panel")
            .w_full()
            .min_h_0()
            .overflow_hidden()
            .rounded(px(12.))
            .bg(ink.surface)
            .border_1()
            .border_color(ink.outline_strong)
            .text_size(px(13.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                v_flex()
                    .id("waiting")
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(self.cards.iter().map(|card| {
                        div()
                            .border_b_1()
                            .border_color(ink.outline)
                            .child(card.clone())
                    }))
                    .child(v_flex().py_1().children(rows)),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .p_2()
                    .border_t_1()
                    .border_color(ink.outline)
                    .child(
                        Button::new("open-lattice")
                            .ghost()
                            .small()
                            .label("Open Lattice")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.turn(false, window, cx);
                                cx.emit(PillEvent::OpenLattice(None));
                            })),
                    ),
            );
        rise("panel-in", 0, panel.when(up, |this| this.mb(GAP))).into_any_element()
    }
}

pub fn area_of(place: Point<Pixels>, pill: Size<Pixels>, cx: &App) -> Option<Bounds<Pixels>> {
    let displays = cx.displays();
    displays
        .iter()
        .find(|display| {
            display
                .bounds()
                .contains(&Bounds::new(place, pill).center())
        })
        .map(|display| display.visible_bounds())
}

impl Render for Pill {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (left, up) = towards(self.area, Bounds::new(self.place, self.size));
        let pill = self.pill(cx);
        let panel = self.open.then(|| self.panel(up, cx));
        v_flex()
            .id("around")
            .key_context("Pill")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Shut, window, cx| this.turn(false, window, cx)))
            .on_key_down(cx.listener(|this, event, window, cx| {
                if this.focus.is_focused(window) {
                    press(&this.cards, event, window, cx);
                }
            }))
            .on_hover(cx.listener(|this, inside, window, cx| this.pointed_at(*inside, window, cx)))
            .size_full()
            .font_normal()
            .text_color(ink(cx).text)
            .when(self.open, |this| {
                this.gap(if up { px(0.) } else { GAP })
                    .when(up, |this| this.justify_end())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| this.turn(false, window, cx)),
                    )
            })
            .map(|this| {
                if left {
                    this.items_end()
                } else {
                    this.items_start()
                }
            })
            .map(|this| {
                if up {
                    this.children(panel).child(pill)
                } else {
                    this.child(pill).children(panel)
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::tests::{live, session};
    use std::prelude::v1::test;

    fn area() -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(0.)), size(px(1_920.), px(1_032.)))
    }

    #[test]
    fn the_pill_stays_on_the_screen_and_opens_towards_its_middle() {
        let pill = measure(PillSize::Medium);
        let corner = place_in(area(), None, pill);
        assert_eq!(corner, point(px(1_654.), px(980.)));
        assert_eq!(
            place_in(area(), Some(point(px(5_000.), px(-20.))), pill),
            point(px(1_670.), px(0.))
        );
        let closed = bounds(area(), Bounds::new(corner, pill), false);
        let open = bounds(area(), Bounds::new(corner, pill), true);
        assert_eq!(open.bottom_right(), closed.bottom_right());
        assert_eq!(open.size, size(OPEN_WIDTH, OPEN_HEIGHT));
        assert_eq!(spot(area(), PillPlace::BottomRight, pill), Some(corner));
        assert_eq!(
            spot(area(), PillPlace::Top, pill),
            Some(point(px(835.), px(16.)))
        );
        assert_eq!(spot(area(), PillPlace::WhereDragged, pill), None);
        let top_left = point(px(20.), px(20.));
        assert_eq!(
            bounds(area(), Bounds::new(top_left, pill), true).origin,
            top_left
        );
    }

    #[test]
    fn the_pill_names_whoever_needs_you_first() {
        let working = |key| session(key, None);
        assert_eq!(label(&live(vec![working("a")])), "Work on a");
        assert_eq!(label(&live(vec![working("a"), working("b")])), "2 working");
        let asking = session("c", Some("has a question"));
        assert_eq!(
            label(&live(vec![working("a"), asking.clone()])),
            "Work on c has a question"
        );
        let mut done = session("d", Some(FINISHED));
        done.activity = Activity::Finished;
        assert_eq!(label(&live(vec![done.clone()])), "Work on d finished");
        assert_eq!(label(&live(vec![done.clone(), working("a")])), "Work on a");
        assert_eq!(
            label(&live(vec![done, asking.clone(), asking])),
            "2 need you"
        );
        assert_eq!(label(&live(vec![])), "Nothing running");
    }
}
