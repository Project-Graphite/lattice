mod bar;
mod marks;
mod menu;
mod opened;
mod order;
mod panel;
mod spots;

use super::requests::{LETTERS, RequestCard, settle, sync};
use super::{Hub, Open, now_ms};
use crate::alerts::{FINISHED, alerting};
use crate::beacon;
use crate::frame::{Frame, monitor_at};
use crate::live::{Activity, Live, LiveSession, live_session};
use crate::settings::{
    Edge, PillLook, PillOpens, PillPlace, PillSignal, PillSize, PillSpot, Settings,
};
use crate::theme::ink;
use crate::ui::parts::spawn_then;
use beacon_core::Request;
use gpui_kit::component::StyledExt;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use opened::Opened;
use order::{Act, Entries, Group, Key, Looking};
use spots::{Laid, Wanted, lay, most, screens};
use std::collections::HashSet;
use std::time::Duration;

const REST: Duration = Duration::from_millis(300);
const LEAVE: Duration = Duration::from_millis(600);
const LINGER: Duration = Duration::from_secs(5);
const CALLS: u32 = 3;
const SECOND: Duration = Duration::from_secs(1);
const OPEN_WIDTH: Pixels = px(376.);
const OPEN_HEIGHT: Pixels = px(760.);
const FIRST_HEIGHT: Pixels = px(240.);
const GAP: Pixels = px(8.);
const MARGIN: Pixels = px(16.);
const SLOP: f32 = 4.;
const STRIP: Pixels = px(4.);
const SCALES: [f32; 9] = [1., 1.25, 1.5, 1.75, 2., 2.25, 2.5, 3., 3.5];

actions!(pill, [Shut, NextRequest, PreviousRequest]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", Shut, Some("Pill")),
        KeyBinding::new("tab", NextRequest, Some("Pill")),
        KeyBinding::new("shift-tab", PreviousRequest, Some("Pill")),
    ]);
}

pub enum PillEvent {
    OpenLattice(Option<String>),
    Shut,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Presence {
    Shown,
    Away,
}

#[derive(Clone, Debug, PartialEq)]
enum Showing {
    Nothing,
    Label(SharedString),
    Panel,
    Menu,
}

enum View {
    List,
    Alerts,
    Session(Opened),
}

struct Drag {
    pointer: Point<f32>,
    corner: Point<f32>,
    moved: bool,
}

pub struct Pill {
    hub: Entity<Hub>,
    focus: FocusHandle,
    room: Bounds<Pixels>,
    place: Bounds<Pixels>,
    edge: Option<Edge>,
    layout: String,
    asked: Option<(Settings, Size<Pixels>)>,
    laid: Laid,
    scale: f32,
    beside: Size<Pixels>,
    showing: Showing,
    by_itself: bool,
    pub presence: Presence,
    revealed: bool,
    put_away: bool,
    hovered: bool,
    drag: Option<Drag>,
    calls: bool,
    cards: Vec<Entity<RequestCard>>,
    rows: Vec<String>,
    places: Vec<Option<String>>,
    entries: Entries,
    view: View,
    selected: Option<String>,
    unfolded: HashSet<Group>,
    ended: Vec<LiveSession>,
    filter: Entity<InputState>,
    is_filtering: bool,
    mutes: bool,
    hid: Option<(String, String)>,
    scroll: ScrollHandle,
    _waiting: Option<Task<()>>,
    _closing: Option<Task<()>>,
    _signal: Option<Task<()>>,
    _ticking: Option<Task<()>>,
    _asking: Option<Task<()>>,
    _subscriptions: [Subscription; 5],
}

impl EventEmitter<PillEvent> for Pill {}

pub fn shown(live: &Live) -> Vec<&LiveSession> {
    live.sessions
        .iter()
        .filter(|session| {
            alerting(session).is_some() || session.activity.goes_on() && !session.headless
        })
        .collect()
}

pub fn needs_you(live: &Live) -> bool {
    live.sessions
        .iter()
        .filter_map(alerting)
        .any(|(_, needs)| needs != FINISHED)
}

fn label(live: &Live) -> String {
    let sessions = live.sessions.iter();
    let at = |activity| {
        let sessions = live.sessions.iter();
        let here = sessions.filter(|session| session.shown() == activity);
        here.collect::<Vec<_>>()
    };
    let (working, resting) = (at(Activity::Working), at(Activity::Waiting));
    let (finished, waiting) = sessions
        .filter_map(|session| {
            let (_, needs) = alerting(session)?;
            Some((needs, format!("{} {needs}", session.title)))
        })
        .partition::<Vec<_>, _>(|(needs, _)| *needs == FINISHED);
    match (&waiting[..], &working[..], &finished[..]) {
        ([(_, only)], ..) | ([], [], [(_, only)]) => only.clone(),
        ([_, ..], ..) => format!("{} need you", waiting.len()),
        (_, [only], _) => only.title.clone(),
        (_, [_, ..], _) => format!("{} working", working.len()),
        _ if !resting.is_empty() => format!("{} waiting", resting.len()),
        (_, _, [_, ..]) => format!("{} finished", finished.len()),
        _ => "Nothing running".to_owned(),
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

pub fn placed(
    hub: &Hub,
    pill: Size<Pixels>,
    cx: &App,
) -> Option<(Bounds<Pixels>, Bounds<Pixels>, Option<Edge>)> {
    let settings = &hub.settings;
    let screens = screens(cx);
    let avoids = |name: &str| settings.pill_avoids.contains(name);
    let wanted = Wanted {
        saved: hub.state.pill_spots.get(&spots::layout(&screens)).copied(),
        older: hub
            .state
            .pill
            .map(|(x, y)| Bounds::new(point(px(x), px(y)), measure(settings.pill_size))),
        place: settings.pill_place,
        avoids: &avoids,
    };
    let is_tab = settings.pill_look == PillLook::Edge;
    let screen = wanted.screen(&screens, is_tab)?;
    if !is_tab {
        let at = wanted.pill(screen, pill);
        return Some((screen.room, Bounds::new(at, pill), None));
    }
    let tab = wanted.tab(screen, &screens);
    let strip = spots::tab_bounds(
        screen.room,
        tab,
        spots::tab_length(settings.pill_size),
        px(8.) * spots::tab_factor(settings.pill_size),
    );
    Some((screen.room, strip, Some(tab.edge)))
}

fn scale_on(room: Bounds<Pixels>, window: &Window, cx: &App) -> f32 {
    let own = window.scale_factor();
    let fits = |scale: &f32| {
        let middle = room.center().map(|at| f32::from(at) * scale);
        monitor_at(middle, window, cx)
            .is_some_and(|(_, found, known)| known == *scale && found == room)
    };
    [own].into_iter().chain(SCALES).find(fits).unwrap_or(own)
}

impl Pill {
    pub fn new(
        hub: Entity<Hub>,
        presence: Presence,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter sessions"));
        let mut this = Self {
            _subscriptions: [
                cx.observe_in(&hub, window, |this, _, window, cx| this.follow(window, cx)),
                cx.observe_window_activation(window, |this, window, cx| {
                    let stays = this.stays(cx) && this.showing == Showing::Panel;
                    if !window.is_window_active() && this.is_open() && !this.by_itself && !stays {
                        this.turn(false, window, cx);
                    }
                }),
                cx.on_focus_lost(window, |this, window, cx| {
                    if this.is_open() && window.is_window_active() {
                        window.focus(&this.focus, cx);
                    }
                }),
                cx.observe_window_bounds(window, |this, window, cx| {
                    if this.drag.is_none() && window.scale_factor() != this.scale {
                        this.scale = window.scale_factor();
                        this.arrange(true, window, cx);
                    }
                }),
                cx.subscribe_in(&filter, window, |this, _, event, window, cx| match event {
                    InputEvent::Change => {
                        this.selected = None;
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        let first = this.selected.clone().or_else(|| this.rows.first().cloned());
                        if let Some(id) = first {
                            this.open_session(&id, window, cx);
                        }
                    }
                    _ => {}
                }),
            ],
            hub,
            focus: cx.focus_handle(),
            room: Bounds::default(),
            place: Bounds::default(),
            edge: None,
            layout: String::new(),
            asked: None,
            laid: Laid {
                window: Bounds::default(),
                pill: Bounds::default(),
                beside: None,
            },
            scale: window.scale_factor(),
            beside: size(OPEN_WIDTH, FIRST_HEIGHT),
            showing: Showing::Nothing,
            by_itself: false,
            presence,
            revealed: false,
            put_away: false,
            hovered: false,
            drag: None,
            calls: false,
            cards: Vec::new(),
            rows: Vec::new(),
            places: Vec::new(),
            entries: Entries::default(),
            view: View::List,
            selected: None,
            unfolded: HashSet::new(),
            ended: Vec::new(),
            filter,
            is_filtering: false,
            mutes: false,
            hid: None,
            scroll: ScrollHandle::new(),
            _waiting: None,
            _closing: None,
            _signal: None,
            _ticking: None,
            _asking: None,
        };
        if let Some(frame) = Frame::of(window) {
            cx.spawn(async move |_, _| frame.strip_title()).detach();
        }
        this.follow(window, cx);
        let waiting = this.waiting(cx);
        this.signal(waiting, window, cx);
        this
    }

    pub fn is_open(&self) -> bool {
        matches!(self.showing, Showing::Panel | Showing::Menu)
    }

    pub fn holds(&self) -> bool {
        self.is_open() && !self.by_itself || self.drag.is_some()
    }

    fn is_strip(&self) -> bool {
        self.presence == Presence::Away && !self.revealed && !self.is_open()
    }

    fn opens(&self, cx: &App) -> PillOpens {
        self.hub.read(cx).settings.pill_opens
    }

    fn stays(&self, cx: &App) -> bool {
        self.hub.read(cx).settings.pill_stays_open
    }

    fn live(&self, cx: &App) -> Live {
        self.hub.read(cx).in_use()
    }

    fn waiting(&self, cx: &App) -> HashSet<String> {
        let live = self.live(cx);
        let sessions = live.sessions.iter();
        sessions
            .filter(|session| alerting(session).is_some())
            .map(|session| session.id.clone())
            .collect()
    }

    pub fn appear(&mut self, presence: Presence, window: &mut Window, cx: &mut Context<Self>) {
        if self.presence != presence {
            self.presence = presence;
            self.revealed = false;
            self.follow(window, cx);
        }
    }

    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let live = self.live(cx);
        self.entries.follow(&live, now_ms());
        self.find_place(&live, window, cx);
        if self.is_open() {
            let before = self.cards.len();
            let keys = self.is_aimed(&live, cx).then_some(LETTERS);
            sync(
                &mut self.cards,
                &self.hub.clone(),
                |_, _| true,
                keys,
                window,
                cx,
            );
            if before == 0 {
                self.aim(cx);
            }
            if let View::Session(opened) = &self.view
                && self.known(&opened.id, cx).is_none()
            {
                self.view = View::List;
                settle(&self.cards, cx);
            }
        }
        let is_busy = !shown(&live).is_empty();
        if !is_busy {
            self.put_away = false;
            if self.by_itself && self.stays(cx) && self._closing.is_none() {
                self._closing = Some(self.after(LINGER, window, cx, |this, window, cx| {
                    this._closing = None;
                    this.turn(false, window, cx);
                }));
            }
        } else {
            self._closing = None;
            let is_free = matches!(self.showing, Showing::Nothing | Showing::Label(_));
            if self.stays(cx)
                && is_free
                && !self.put_away
                && !self.is_strip()
                && self.drag.is_none()
            {
                self.show_by_itself(window, cx);
            }
        }
        self.tick(&live, window, cx);
        self.arrange(false, window, cx);
        cx.notify();
    }

    fn find_place(&mut self, live: &Live, window: &mut Window, cx: &mut Context<Self>) {
        if self.drag.is_some() {
            return;
        }
        let layout = cx
            .displays()
            .iter()
            .map(|display| format!("{:?}", display.visible_bounds()))
            .collect::<String>();
        let settings = self.hub.read(cx).settings.clone();
        let pill = bar::measured(
            &order::bar(live, settings.pill_compact),
            &settings,
            window,
            cx,
        );
        let asked = Some((settings, pill));
        if layout == self.layout && asked == self.asked {
            return;
        }
        (self.layout, self.asked) = (layout, asked);
        if let Some((room, place, edge)) = placed(self.hub.read(cx), pill, cx) {
            (self.room, self.place, self.edge) = (room, place, edge);
        }
    }

    fn strip(&self) -> Bounds<Pixels> {
        let tab = spots::nearest_edge(self.room, self.place.center());
        let length = self.place.size.width.max(self.place.size.height);
        spots::tab_bounds(self.room, tab, length, STRIP)
    }

    fn arrange(&mut self, again: bool, window: &Window, cx: &mut Context<Self>) {
        let most = most(self.room, self.place, self.edge);
        let beside = match &self.showing {
            _ if self.is_strip() => None,
            Showing::Nothing => None,
            Showing::Label(text) => Some(bar::label_size(text, window, cx)),
            Showing::Panel => Some(size(OPEN_WIDTH, self.beside.height.min(most.height))),
            Showing::Menu => Some(size(menu::WIDTH, self.beside.height.min(most.height))),
        };
        let place = if self.is_strip() {
            self.strip()
        } else {
            self.place
        };
        let laid = lay(self.room, place, self.edge, beside);
        if laid == self.laid && !again {
            return;
        }
        self.laid = laid;
        let scale = scale_on(self.room, window, cx);
        if let Some(frame) = Frame::of(window) {
            cx.spawn(async move |_, _| frame.place(laid.window, scale))
                .detach();
        }
    }

    fn after(
        &self,
        wait: Duration,
        window: &Window,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update_in(cx, act).ok();
        })
    }

    fn tick(&mut self, live: &Live, window: &Window, cx: &mut Context<Self>) {
        let is_running = |session: &LiveSession| order::State::of(session) <= order::State::Working;
        if self.showing != Showing::Panel || !live.sessions.iter().any(is_running) {
            self._ticking = None;
        } else if self._ticking.is_none() {
            self._ticking = Some(cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor().timer(SECOND).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }));
        }
    }

    pub fn signal(&mut self, news: HashSet<String>, window: &mut Window, cx: &mut Context<Self>) {
        if news.is_empty() {
            return;
        }
        self.put_away = false;
        self._signal = Some(cx.spawn_in(window, async move |this, cx| {
            let mut news = Some(news);
            loop {
                let called =
                    this.update_in(cx, |this, window, cx| this.call(news.take(), window, cx));
                let Ok(Some((label, repeat))) = called else {
                    break;
                };
                let calls = marks::CALL * CALLS;
                let (first, second) = (calls.min(label), calls.max(label));
                let outlasts = calls > label;
                cx.background_executor().timer(first).await;
                let quieten = this.update_in(cx, |this, window, cx| {
                    this.quieten(!outlasts, outlasts, window, cx);
                });
                if quieten.is_err() {
                    break;
                }
                cx.background_executor().timer(second - first).await;
                let quieten =
                    this.update_in(cx, |this, window, cx| this.quieten(true, true, window, cx));
                if quieten.is_err() || repeat.is_zero() {
                    break;
                }
                cx.background_executor()
                    .timer(repeat.saturating_sub(second))
                    .await;
            }
        }));
    }

    fn quieten(&mut self, calls: bool, label: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.calls &= !calls;
        if label && matches!(self.showing, Showing::Label(_)) {
            self.showing = Showing::Nothing;
        }
        self.arrange(false, window, cx);
        cx.notify();
    }

    fn call(
        &mut self,
        news: Option<HashSet<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(Duration, Duration)> {
        let live = self.live(cx);
        let settings = &self.hub.read(cx).settings;
        let news = news.unwrap_or_else(|| {
            live.sessions
                .iter()
                .filter(|session| alerting(session).is_some_and(|(_, needs)| needs != FINISHED))
                .map(|session| session.id.clone())
                .collect()
        });
        let text = order::peek(&live, &news)?;
        if settings.pill_signal == PillSignal::Colour {
            return None;
        }
        let times = [settings.pill_label_seconds, settings.pill_repeat_seconds];
        if settings.pill_signal == PillSignal::Label
            && !self.is_open()
            && !self.is_strip()
            && self.drag.is_none()
        {
            self.showing = Showing::Label(text.into());
        }
        self.calls = true;
        self.arrange(false, window, cx);
        cx.notify();
        let [label, repeat] = times.map(Duration::from_secs);
        Some((label, repeat))
    }

    fn show_by_itself(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.showing = Showing::Panel;
        self.by_itself = true;
        self.follow(window, cx);
    }

    fn pointed_at(&mut self, inside: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.hovered = inside;
        cx.notify();
        if self.is_strip() {
            self._waiting = inside.then(|| {
                self.after(REST, window, cx, |this, window, cx| {
                    this.revealed = true;
                    this.follow(window, cx);
                })
            });
            return;
        }
        let hover = self.opens(cx) == PillOpens::OnHover && self.drag.is_none();
        let leaves = self.by_itself && !window.is_window_active() && !self.stays(cx);
        self._waiting = if inside && hover && !self.is_open() {
            Some(self.after(REST, window, cx, Self::show_by_itself))
        } else if !inside && (leaves || self.revealed && !self.is_open()) {
            Some(self.after(LEAVE, window, cx, |this, window, cx| {
                this.revealed = false;
                if this.is_open() {
                    this.turn(false, window, cx);
                } else {
                    this.follow(window, cx);
                }
            }))
        } else {
            None
        };
    }

    pub fn turn(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        let was_open = self.is_open();
        self.showing = if open {
            Showing::Panel
        } else {
            Showing::Nothing
        };
        self.by_itself = false;
        self.mutes = false;
        self._waiting = None;
        self._closing = None;
        if open {
            self._signal = None;
            self.calls = false;
            window.activate_window();
            window.focus(&self.focus, cx);
        } else {
            self.view = View::List;
            self.selected = None;
            self.hid = None;
            self.stop_filtering(window, cx);
            self.put_away |= was_open && self.stays(cx);
            self.revealed &= self.hovered;
            cx.emit(PillEvent::Shut);
        }
        self.follow(window, cx);
    }

    fn show_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.showing = Showing::Menu;
        self.by_itself = false;
        self._waiting = None;
        window.activate_window();
        window.focus(&self.focus, cx);
        self.follow(window, cx);
    }

    fn known(&self, id: &str, cx: &App) -> Option<LiveSession> {
        let live = &self.hub.read(cx).live;
        let sessions = live.sessions.iter().chain(&live.hidden).chain(&self.ended);
        sessions
            .into_iter()
            .find(|session| session.id == id)
            .cloned()
    }

    fn chosen(&self, cx: &App) -> Option<LiveSession> {
        let id = match &self.view {
            View::Session(opened) => &opened.id,
            _ => self.selected.as_ref()?,
        };
        self.known(id, cx)
    }

    fn asker(&self, card: &Entity<RequestCard>, live: &Live, cx: &App) -> String {
        let key = card.read(cx).asker();
        live.asking(key)
            .map_or_else(|| key.to_owned(), |session| session.id.clone())
    }

    fn is_aimed(&self, live: &Live, cx: &App) -> bool {
        let chosen = self.chosen(cx);
        let first = self.cards.first();
        first.is_none_or(|card| {
            let asker = self.asker(card, live, cx);
            chosen.is_none_or(|session| session.id == asker)
        })
    }

    fn aim(&mut self, cx: &mut Context<Self>) {
        let live = self.hub.read(cx).live.clone();
        if let Some(chosen) = self.chosen(cx)
            && let Some(at) = self
                .cards
                .iter()
                .position(|card| self.asker(card, &live, cx) == chosen.id)
        {
            self.cards.rotate_left(at);
        }
        let keys = self.is_aimed(&live, cx).then_some(LETTERS);
        super::requests::show_keys(&self.cards, keys, cx);
        cx.notify();
    }

    fn queue_place(&self, cx: &App) -> Option<(usize, usize)> {
        let first = self.cards.first()?.read(cx).id();
        let earlier = self.cards.iter().filter(|card| card.read(cx).id() < first);
        Some((earlier.count() + 1, self.cards.len()))
    }

    fn step_request(&mut self, back: bool, cx: &mut Context<Self>) {
        let live = self.hub.read(cx).live.clone();
        let within = match &self.view {
            View::Session(opened) => Some(opened.id.clone()),
            _ => None,
        };
        let mut ids = self
            .cards
            .iter()
            .filter(|card| {
                within
                    .as_ref()
                    .is_none_or(|id| self.asker(card, &live, cx) == *id)
            })
            .map(|card| card.read(cx).id())
            .collect::<Vec<_>>();
        let Some(now) = ids.first().copied().filter(|_| ids.len() > 1) else {
            return;
        };
        ids.sort_unstable();
        let at = ids.iter().position(|id| *id == now).unwrap_or(0);
        let next = ids[(at + if back { ids.len() - 1 } else { 1 }) % ids.len()];
        if let Some(at) = self
            .cards
            .iter()
            .position(|card| card.read(cx).id() == next)
        {
            self.cards.rotate_left(at);
        }
        if within.is_none()
            && let Some(card) = self.cards.first()
        {
            let asker = self.asker(card, &live, cx);
            self.reveal(&asker);
            self.selected = Some(asker);
        }
        self.aim_at_first(cx);
    }

    fn aim_at_first(&mut self, cx: &mut Context<Self>) {
        super::requests::show_keys(&self.cards, Some(LETTERS), cx);
        cx.notify();
    }

    fn is_in_sight(&self, id: &str) -> bool {
        let at = self
            .places
            .iter()
            .position(|place| place.as_deref() == Some(id));
        let row = at.and_then(|at| self.scroll.bounds_for_item(at));
        let seen = self.scroll.bounds();
        row.is_some_and(|row| {
            let row = row + self.scroll.offset();
            row.top() >= seen.top() - px(1.) && row.bottom() <= seen.bottom() + px(1.)
        })
    }

    fn reveal(&self, id: &str) {
        let at = self
            .places
            .iter()
            .position(|place| place.as_deref() == Some(id));
        if let Some(at) = at {
            self.scroll.scroll_to_item(at);
        }
    }

    fn select(&mut self, down: bool, cx: &mut Context<Self>) {
        let now = self.selected.as_ref();
        let at = now.and_then(|now| self.rows.iter().position(|id| id == now));
        let next = match (at, down) {
            (None, true) => Some(0),
            (None, false) => self.rows.len().checked_sub(1),
            (Some(at), true) => Some(at + 1),
            (Some(at), false) => at.checked_sub(1),
        };
        if let Some(id) = next.and_then(|at| self.rows.get(at)).cloned() {
            self.reveal(&id);
            self.selected = Some(id);
            self.aim(cx);
        }
    }

    fn open_session(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.view = View::Session(Opened::new(self.hub.clone(), id.to_owned(), window, cx));
        self.scroll.set_offset(Point::default());
        self.mutes = false;
        window.focus(&self.focus, cx);
        self.aim(cx);
    }

    fn step_beside(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        let View::Session(opened) = &self.view else {
            return;
        };
        let ids = self.beside_ids(&opened.id, cx);
        let Some(at) = ids.iter().position(|id| *id == opened.id) else {
            return;
        };
        let to = (at + if next { 1 } else { ids.len() - 1 }) % ids.len();
        if to != at {
            self.open_session(&ids[to], window, cx);
        }
    }

    fn beside_ids(&self, opened: &str, cx: &App) -> Vec<String> {
        let live = self.live(cx);
        let mut ids = self
            .entries
            .groups(&live, &[], "")
            .into_iter()
            .filter(|(group, _)| *group < Group::Background)
            .flat_map(|(_, sessions)| sessions)
            .map(|session| session.id.clone())
            .collect::<Vec<_>>();
        if !ids.iter().any(|id| id == opened) {
            ids.push(opened.to_owned());
        }
        ids
    }

    fn start_filtering(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.is_filtering = true;
        self.view = View::List;
        self.filter.update(cx, |filter, cx| {
            filter.set_value(text, window, cx);
            filter.focus(window, cx);
        });
        self.ask_for_ended(cx);
        cx.notify();
    }

    fn stop_filtering(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.is_filtering) {
            self.filter
                .update(cx, |filter, cx| filter.set_value("", window, cx));
            window.focus(&self.focus, cx);
        }
    }

    fn query(&self, cx: &App) -> String {
        if self.is_filtering {
            self.filter.read(cx).value().trim().to_owned()
        } else {
            String::new()
        }
    }

    fn fold(&mut self, group: Group, cx: &mut Context<Self>) {
        if !self.unfolded.remove(&group) {
            self.unfolded.insert(group);
            if group == Group::Ended {
                self.ask_for_ended(cx);
            }
        }
        cx.notify();
    }

    fn ask_for_ended(&mut self, cx: &mut Context<Self>) {
        let home = self.hub.read(cx).paths.beacon.clone();
        let asking = async move { beacon::ask(&home, &Request::Ended) };
        self._asking = Some(spawn_then(cx, asking, |this, answer, cx| {
            let ended = answer
                .ok()
                .and_then(|reply| reply.ended)
                .unwrap_or_default();
            this.ended = ended
                .iter()
                .map(|session| live_session(session, None))
                .collect();
            cx.notify();
        }));
    }

    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.showing == Showing::Menu {
            return self.turn(false, window, cx);
        }
        if !self.focus.is_focused(window) && self.focus.contains_focused(window, cx) {
            window.focus(&self.focus, cx);
            return cx.notify();
        }
        match &self.view {
            View::Session(opened) => {
                self.selected = Some(opened.id.clone());
                self.view = View::List;
                self.aim(cx);
            }
            View::Alerts => {
                self.view = View::List;
                cx.notify();
            }
            View::List if self.is_filtering => {
                self.stop_filtering(window, cx);
                cx.notify();
            }
            View::List => self.turn(false, window, cx),
        }
    }

    fn pressed(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.showing != Showing::Panel || !self.focus.is_focused(window) {
            return;
        }
        let Keystroke {
            modifiers,
            key,
            key_char,
        } = &event.keystroke;
        let chosen = self.chosen(cx);
        let live = self.hub.read(cx).live.clone();
        let decided = order::decide(
            &Key {
                name: key,
                typed: key_char.as_deref(),
                shift: modifiers.shift,
                ctrl: modifiers.control,
                other: modifiers.alt || modifiers.platform || modifiers.function,
                held: event.is_held,
            },
            Looking {
                opened: matches!(self.view, View::Session(_)),
                selected: chosen.as_ref(),
                asks: !self.cards.is_empty() && self.is_aimed(&live, cx),
                requests: self.cards.len(),
            },
        );
        if let Some(act) = decided {
            cx.stop_propagation();
            self.act(act, chosen, window, cx);
        }
    }

    fn act(
        &mut self,
        act: Act,
        chosen: Option<LiveSession>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (act, chosen) {
            (Act::Answer(key), _) => self.answer(key, window, cx),
            (Act::NextRequest { back }, _) => self.step_request(back, cx),
            (Act::Select { down }, _) => self.select(down, cx),
            (Act::Beside { next }, _) => self.step_beside(next, window, cx),
            (Act::Filter(text), _) => self.start_filtering(text, window, cx),
            (Act::Leave, _) => self.leave(window, cx),
            (Act::Open, Some(session)) => self.open_session(&session.id, window, cx),
            (Act::Acknowledge, Some(session)) => self.acknowledge(&session, cx),
            (Act::Snooze(minutes), Some(session)) => self.snooze(&session, minutes, cx),
            (Act::Resume, Some(session)) => self.resume(&session, cx),
            (Act::Jump, Some(session)) => self.jump(&session, window, cx),
            (Act::Hide, Some(session)) => self.hide(&session, cx),
            (Act::Prompt, Some(session)) => {
                if !matches!(self.view, View::Session(_)) {
                    self.open_session(&session.id, window, cx);
                }
                if let View::Session(opened) = &self.view {
                    opened.write(window, cx);
                }
            }
            _ => {}
        }
    }

    fn answer(&mut self, key: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.cards.first().cloned() else {
            return;
        };
        let live = self.hub.read(cx).live.clone();
        let asker = self.asker(&card, &live, cx);
        if !matches!(self.view, View::Session(_)) {
            let has_row = self.places.iter().any(|id| id.as_deref() == Some(&asker));
            if !has_row || key == "m" || !card.read(cx).is_tool() {
                self.open_session(&asker, window, cx);
                if key == "m" {
                    card.update(cx, |card, cx| card.write(window, cx));
                }
                return;
            }
            if !self.is_in_sight(&asker) {
                return self.reveal(&asker);
            }
        }
        card.update(cx, |card, cx| card.answer(key, window, cx));
    }

    fn acknowledge(&mut self, session: &LiveSession, cx: &mut Context<Self>) {
        let key = session.beacon.as_ref().map(|beacon| beacon.key.clone());
        self.hub.update(cx, |hub, cx| {
            if session.activity == Activity::Finished {
                hub.saw(&session.id, cx);
            } else if let Some(session_id) = key {
                hub.tell_beacon(Request::Acknowledge { session_id }, cx);
            }
        });
    }

    fn snooze(&mut self, session: &LiveSession, minutes: u64, cx: &mut Context<Self>) {
        if let Some(beacon) = &session.beacon {
            let session_id = Some(beacon.key.clone());
            self.tell(
                Request::Snooze {
                    session_id,
                    minutes,
                },
                cx,
            );
        }
    }

    fn resume(&mut self, session: &LiveSession, cx: &mut Context<Self>) {
        let beacon = session.beacon.as_ref();
        let own = beacon.filter(|beacon| beacon.snoozed_until_ms.is_some());
        let session_id = own.map(|beacon| beacon.key.clone());
        self.tell(Request::Unsnooze { session_id }, cx);
    }

    fn hide(&mut self, session: &LiveSession, cx: &mut Context<Self>) {
        let live = &self.hub.read(cx).live;
        let Some(beacon) = session
            .beacon
            .as_ref()
            .filter(|_| order::can_hide(session, live))
        else {
            return;
        };
        let session_id = beacon.key.clone();
        self.hid = Some((session_id.clone(), session.title.clone()));
        self.view = View::List;
        self.tell(Request::Dismiss { session_id }, cx);
        cx.notify();
    }

    fn show_again(&mut self, session_id: String, cx: &mut Context<Self>) {
        self.hid = None;
        self.tell(Request::Undismiss { session_id }, cx);
        cx.notify();
    }

    fn tell(&self, request: Request, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| hub.tell_beacon(request, cx));
    }

    fn jump(&mut self, session: &LiveSession, window: &mut Window, cx: &mut Context<Self>) {
        let is_here = self.hub.read(cx).runs_here(&session.id, cx);
        match &session.beacon {
            Some(beacon) if !is_here => {
                let key = beacon.key.clone();
                self.hub.update(cx, |hub, cx| hub.show_window(key, cx));
                self.turn(false, window, cx);
            }
            _ => self.open_in_lattice(Some(session.id.clone()), window, cx),
        }
    }

    fn open_in_lattice(
        &mut self,
        session: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.turn(false, window, cx);
        cx.emit(PillEvent::OpenLattice(session));
    }

    fn go(&mut self, open: Open, window: &mut Window, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| hub.open(open, cx));
        self.open_in_lattice(None, window, cx);
    }

    fn take_hold(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let scale = window.scale_factor();
        let corner = Frame::corner_of(window);
        let pill = self.laid.pill.origin.map(|at| f32::from(at) * scale);
        self.drag = Some(Drag {
            pointer: corner + event.position.map(|at| f32::from(at) * scale),
            corner: corner + pill,
            moved: false,
        });
        cx.notify();
    }

    fn drag_to(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let scale = window.scale_factor();
        let pointer = Frame::corner_of(window) + at.map(|at| f32::from(at) * scale);
        let Some(drag) = &mut self.drag else {
            return;
        };
        let by = pointer - drag.pointer;
        if !drag.moved && by.x.abs().max(by.y.abs()) < SLOP * scale {
            return;
        }
        drag.moved = true;
        let corner = drag.corner + by;
        self.showing = Showing::Nothing;
        self.by_itself = false;
        let size = self.place.size;
        self.laid = Laid {
            window: Bounds::new(corner.map(|at| px(at / scale)), size),
            pill: Bounds::new(Point::default(), size),
            beside: None,
        };
        let window_bounds = self.laid.window;
        if let Some(frame) = Frame::of(window) {
            cx.spawn(async move |_, _| frame.place(window_bounds, scale))
                .detach();
        }
        cx.notify();
    }

    fn let_go(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        if !drag.moved {
            return self.turn(!self.is_open(), window, cx);
        }
        let own = window.scale_factor();
        let pointer = Frame::corner_of(window) + at.map(|at| f32::from(at) * own);
        let Some((_, room, scale)) = monitor_at(pointer, window, cx) else {
            return self.follow(window, cx);
        };
        let corner = drag.corner + (pointer - drag.pointer);
        let dropped = Bounds::new(corner.map(|at| px(at / scale)), self.place.size);
        let mut spot = PillSpot::default();
        if self.edge.is_some() {
            let pointer = pointer.map(|at| px(at / scale));
            spot.tab = Some(spots::nearest_edge(room, pointer));
        } else {
            let at = place_in(room, Some(spots::snapped(room, dropped)), dropped.size);
            spot.anchor = Some(spots::anchored(room, Bounds::new(at, dropped.size)));
        }
        let layout = spots::layout(&screens(cx));
        self.layout.clear();
        self.hub.update(cx, |hub, cx| {
            let known = hub.state.pill_spots.entry(layout).or_default();
            known.anchor = spot.anchor.or(known.anchor);
            known.tab = spot.tab.or(known.tab);
            hub.save_state(cx);
            hub.change_settings(|settings| settings.pill_place = PillPlace::WhereDragged, cx);
        });
        self.follow(window, cx);
        self.arrange(true, window, cx);
    }
}

impl Render for Pill {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let around = div()
            .id("around")
            .key_context("Pill")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .font_normal()
            .text_color(ink(cx).text)
            .on_hover(cx.listener(|this, inside, window, cx| this.pointed_at(*inside, window, cx)));
        if self.is_strip() {
            return around;
        }
        let Laid { pill, beside, .. } = self.laid;
        let is_above = beside.is_some_and(|beside| beside.top() < pill.top());
        let shown = beside.map(|area| {
            let shown = match self.showing.clone() {
                Showing::Label(text) => bar::label(text, cx),
                Showing::Menu => self.menu(cx),
                _ => self.panel(cx),
            };
            div()
                .absolute()
                .left(area.left())
                .top(area.top())
                .w(area.size.width)
                .h(area.size.height)
                .flex()
                .flex_col()
                .map(|this| match self.edge {
                    Some(Edge::Left | Edge::Right) => this.justify_center(),
                    _ if is_above => this.justify_end(),
                    _ => this,
                })
                .child(shown)
        });
        let bar = self.bar(window, cx);
        around
            .on_action(cx.listener(|this, _: &Shut, window, cx| this.leave(window, cx)))
            .on_action(cx.listener(|this, _: &NextRequest, window, cx| {
                this.tab_pressed(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousRequest, window, cx| {
                this.tab_pressed(true, window, cx);
            }))
            .on_key_down(cx.listener(Self::pressed))
            .when(self.is_open(), |this| {
                this.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.turn(false, window, cx)),
                )
            })
            .children(shown)
            .child(
                div()
                    .absolute()
                    .left(pill.left())
                    .top(pill.top())
                    .w(pill.size.width)
                    .h(pill.size.height)
                    .child(bar),
            )
    }
}

impl Pill {
    fn tab_pressed(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus.is_focused(window) && self.showing == Showing::Panel && self.cards.len() > 1 {
            self.step_request(back, cx);
        } else {
            cx.propagate();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::tests::{live, session};
    use crate::direct::call::Called;
    use crate::theme;
    use crate::ui::requests::tests::request;
    use crate::ui::session::SessionTab;
    use crate::ui::session::tests::Told;
    use beacon_core::PendingDecision;
    use serde_json::json;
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

    #[gpui_kit::test]
    fn the_keys_step_through_requests_open_a_session_and_lead_back(cx: &mut TestAppContext) {
        let mut told = Told::new("pill", cx);
        let hub = told.hub.clone();
        let needs = |key| {
            let mut asking = session(key, Some("needs permission"));
            asking.activity = Activity::NeedsYou;
            asking
        };
        let mut now = live(vec![needs("a"), needs("b"), session("c", None)]);
        now.requests = [(1, "a"), (2, "b")]
            .map(|(id, session)| PendingDecision {
                id,
                session_id: session.to_owned(),
                ..request("Bash", json!({ "command": "rm -rf plums" }))
            })
            .to_vec();
        let pill = told.cx.update(|window, cx| {
            bind_keys(cx);
            hub.update(cx, |hub, _| hub.live = now.clone());
            cx.new(|cx| Pill::new(hub.clone(), Presence::Shown, window, cx))
        });
        told.show(&pill);
        let label = pill.read_with(told.cx, |pill, _| pill.showing.clone());
        assert_eq!(label, Showing::Label("2 sessions need you".into()));
        let press = |keys: &str, told: &mut Told| {
            hub.update(told.cx, |hub, _| hub.live = now.clone());
            told.cx.simulate_keystrokes(keys);
        };
        let first = |told: &mut Told| {
            pill.read_with(told.cx, |pill, cx| {
                let card = pill.cards[0].read(cx);
                (card.id(), card.is_armed())
            })
        };
        let opened = |told: &mut Told| {
            pill.read_with(told.cx, |pill, _| match &pill.view {
                View::Session(opened) => Some(opened.id.clone()),
                _ => None,
            })
        };
        told.cx
            .update(|window, cx| pill.update(cx, |pill, cx| pill.turn(true, window, cx)));
        told.cx.run_until_parked();
        press("a", &mut told);
        assert_eq!(first(&mut told), (1, false), "it only just appeared");
        std::thread::sleep(Duration::from_millis(420));
        press("a", &mut told);
        assert_eq!(first(&mut told), (1, true));
        press("tab", &mut told);
        press("a", &mut told);
        assert_eq!(first(&mut told), (2, false), "another request came up");
        press("shift-tab", &mut told);
        assert_eq!(first(&mut told).0, 1);
        press("enter", &mut told);
        assert_eq!(opened(&mut told).as_deref(), Some("a"));
        press("]", &mut told);
        assert_eq!(opened(&mut told).as_deref(), Some("b"));
        assert_eq!(first(&mut told).0, 2);
        press("escape", &mut told);
        assert_eq!(opened(&mut told), None);
        press("w", &mut told);
        let query = pill.read_with(told.cx, |pill, cx| pill.query(cx));
        assert_eq!(query, "w");
        press("escape escape", &mut told);
        let (filters, open) =
            pill.read_with(told.cx, |pill, _| (pill.is_filtering, pill.is_open()));
        assert!(!filters && open);
        press("m", &mut told);
        assert!(opened(&mut told).is_some());
        told.cx.run_until_parked();
        hub.update(told.cx, |hub, cx| {
            hub.live.requests.clear();
            cx.notify();
        });
        told.cx.run_until_parked();
        told.cx.simulate_keystrokes("escape");
        assert_eq!(opened(&mut told), None, "the answered card had the focus");
        press("escape", &mut told);
        assert!(!pill.read_with(told.cx, |pill, _| pill.is_open()));
        drop((pill, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn a_session_on_a_call_has_a_phone_until_it_is_over(cx: &mut TestAppContext) {
        let mut told = Told::new("pill-call", cx);
        let hub = told.hub.clone();
        let (pill, tab) = told.cx.update(|window, cx| {
            hub.update(cx, |hub, _| {
                hub.live = live(vec![session("a", None), session("b", None)]);
            });
            let tab = cx.new(|cx| SessionTab::past(hub.clone(), "a".to_owned(), window, cx));
            let pill = cx.new(|cx| Pill::new(hub.clone(), Presence::Shown, window, cx));
            (pill, tab)
        });
        told.show(&pill);
        let phones = |called: Called, told: &mut Told| {
            tab.update(told.cx, |tab, cx| tab.called(&called, cx));
            pill.read_with(told.cx, |pill, cx| {
                ["a", "b"].map(|id| pill.phone(id, cx).is_some())
            })
        };
        assert_eq!(phones(Called::Calling, &mut told), [true, false]);
        assert_eq!(phones(Called::Over(None), &mut told), [false, false]);
        drop((pill, tab, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn a_compact_pill_is_smaller_and_grows_with_what_it_says(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(Default::default(), cx);
        });
        let cx = cx.add_empty_window();
        let busy = |count: usize| {
            let sessions = (0..count).map(|at| session(&at.to_string(), None));
            live(sessions.collect())
        };
        cx.update(|window, cx| {
            for size in [PillSize::Small, PillSize::Medium, PillSize::Large] {
                let wide = |count, pill_compact| {
                    let settings = Settings {
                        pill_size: size,
                        pill_compact,
                        ..Settings::default()
                    };
                    bar::measured(
                        &order::bar(&busy(count), pill_compact),
                        &settings,
                        window,
                        cx,
                    )
                };
                for count in [0, 1, 6, 14] {
                    let (usual, compact) = (wide(count, false), wide(count, true));
                    assert!(compact.width < usual.width && compact.height < usual.height);
                }
                assert!(wide(6, false).width < wide(14, false).width);
                assert_eq!(wide(6, true).height, wide(14, true).height);
            }
        });
    }
}
