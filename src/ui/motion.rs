use super::icon;
use crate::settings::{Motion, WorkingMark};
use crate::theme::ink;
use gpui_kit::assets::IconName;
use gpui_kit::base::animation::cubic_bezier;
use gpui_kit::base::motion::{Presence, Spring, Transition, spring};
use gpui_kit::base::{ReduceMotionPreference, set_reduce_motion_preference};
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::Cell;
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::time::{Duration, Instant};

const FILL: Duration = Duration::from_millis(700);
const CALL: Duration = Duration::from_millis(3_000);
const GLOWS: Duration = Duration::from_millis(2_400);
const ROUND: Duration = Duration::from_millis(1_120);
pub const TURN: Duration = Duration::from_millis(600);
const PASSES: Duration = Duration::from_millis(1_400);
const PASSER: f32 = 0.3;
const RISES: f32 = 10.;
const LIFTS: f32 = 28.;
const RING: [(u8, u8); 8] = [
    (0, 0),
    (1, 0),
    (2, 0),
    (2, 1),
    (2, 2),
    (1, 2),
    (0, 2),
    (0, 1),
];
const DIM: f32 = 0.2;
pub const BREATHES: Duration = Duration::from_millis(64);
const CALM: Duration = Duration::from_micros(16_667);
const EARLIEST: Duration = Duration::from_millis(4);
const TOGETHER: Duration = Duration::from_millis(1);

#[derive(Clone, Copy)]
struct Pace {
    fast: Duration,
    slow: Duration,
    stagger: Duration,
    travel: f32,
    idles: Duration,
    spring: Spring,
}

impl Pace {
    const CALM: Self = Self {
        fast: Duration::from_millis(90),
        slow: Duration::from_millis(160),
        stagger: Duration::from_millis(20),
        travel: 0.4,
        idles: Duration::from_secs(14),
        spring: Spring::new(Duration::from_millis(200)).with_epsilon(0.2),
    };
    const USUAL: Self = Self {
        fast: Duration::from_millis(120),
        slow: Duration::from_millis(240),
        stagger: Duration::from_millis(35),
        travel: 1.,
        idles: Duration::from_secs(8),
        spring: Spring::new(Duration::from_millis(280))
            .with_damping(0.86)
            .with_epsilon(0.2),
    };
    const LIVELY: Self = Self {
        fast: Duration::from_millis(150),
        slow: Duration::from_millis(360),
        stagger: Duration::from_millis(55),
        travel: 2.,
        idles: Duration::from_secs(4),
        spring: Spring::new(Duration::from_millis(420))
            .with_damping(0.6)
            .with_epsilon(0.2),
    };

    fn of(motion: Motion) -> Self {
        match motion {
            Motion::Calm => Self::CALM,
            Motion::Off | Motion::Usual => Self::USUAL,
            Motion::Lively => Self::LIVELY,
        }
    }
}

thread_local! {
    static PACE: Cell<Pace> = const { Cell::new(Pace::USUAL) };
    static CALMLY: Cell<Option<Instant>> = const { Cell::new(None) };
    static MARK: Cell<WorkingMark> = const { Cell::new(WorkingMark::Lap) };
}

pub fn set(motion: Motion, mark: WorkingMark, cx: &mut App) {
    PACE.set(Pace::of(motion));
    MARK.set(mark);
    set_reduce_motion_preference(
        if motion == Motion::Off {
            ReduceMotionPreference::Reduce
        } else {
            ReduceMotionPreference::System
        },
        cx,
    );
}

pub fn idles() -> Duration {
    PACE.get().idles
}

pub fn refresh(window: &Window, cx: &App) -> Duration {
    window.refresh_interval(cx).unwrap_or_default()
}

fn calm(window: &Window, cx: &App) -> Duration {
    window.refresh_interval(cx).map_or(CALM, calmed)
}

fn calmed(refresh: Duration) -> Duration {
    refresh * (CALM.div_duration_f32(refresh).round() as u32).max(1)
}

#[derive(Default)]
pub struct Beat(Option<Instant>);

impl Beat {
    pub fn falls(&mut self, every: Duration, now: Instant) -> bool {
        let (next, early) = (self.0.unwrap_or(now), now + EARLIEST.min(every / 2));
        let falls = early >= next;
        if falls {
            self.0 = Some(next.max(now) + every);
        }
        falls
    }

    pub fn falls_calmly(&mut self, window: &Window, cx: &App, now: Instant) -> bool {
        self.joins(calm(window, cx), now)
    }

    fn joins(&mut self, every: Duration, now: Instant) -> bool {
        let since = |then: Instant| now.saturating_duration_since(then);
        if CALMLY.get().is_some_and(|then| since(then) < TOGETHER) {
            self.0 = None;
        }
        let falls = self.falls(every, now);
        if falls {
            CALMLY.set(Some(now));
        }
        falls
    }
}

pub fn vigour() -> f32 {
    PACE.get().travel.sqrt()
}

pub fn settle(progress: f32) -> f32 {
    cubic_bezier(0.2, 0.8, 0.2, 1.)(progress)
}

pub fn glide(
    id: impl Into<ElementId>,
    to: f32,
    moves: bool,
    window: &mut Window,
    cx: &mut App,
) -> Pixels {
    let policy = PACE.get().spring.with_travel(moves);
    px(spring(id.into(), to, policy, window, cx))
}

pub fn glide_as(
    motion: Motion,
    id: impl Into<ElementId>,
    to: f32,
    window: &mut Window,
    cx: &mut App,
) -> Pixels {
    let policy = Pace::of(motion).spring.with_travel(motion != Motion::Off);
    px(spring(id.into(), to, policy, window, cx))
}

fn lowered<E: Styled>(element: E, shown: f32) -> E {
    element
        .top(px(RISES * PACE.get().travel * (1. - shown)))
        .opacity(shown)
}

fn risen<E: Styled>(element: E, shown: f32) -> E {
    lowered(element.relative(), shown)
}

fn sent<E: Styled>(element: E, shown: f32) -> E {
    moved(element, LIFTS, shown)
}

pub fn rise<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    order: usize,
    element: E,
) -> AnimationElement<E> {
    let Pace { slow, stagger, .. } = PACE.get();
    let wait = stagger * order as u32;
    let share = slow.as_secs_f32() / (wait + slow).as_secs_f32();
    element.with_animation(
        id,
        Animation::new(wait + slow)
            .with_easing(move |passed| settle(((passed - 1.) / share + 1.).max(0.))),
        risen,
    )
}

pub fn leave_over<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    element: E,
) -> AnimationElement<E> {
    element.with_animation(id, Animation::new(leaving()), |element, gone| {
        lowered(element, 1. - gone)
    })
}

fn moved<E: Styled>(element: E, from: f32, shown: f32) -> E {
    element
        .relative()
        .top(px(from * PACE.get().travel * (1. - shown)))
        .opacity(shown)
}

pub fn comes<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    from: f32,
    element: E,
) -> AnimationElement<E> {
    let comes = Animation::new(PACE.get().fast).with_easing(settle);
    element.with_animation(id, comes, move |element, shown| moved(element, from, shown))
}

pub fn goes<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    to: f32,
    element: E,
) -> AnimationElement<E> {
    element.with_animation(id, Animation::new(leaving()), move |element, gone| {
        moved(element, to, 1. - gone)
    })
}

pub fn leaving() -> Duration {
    PACE.get().fast.mul_f32(0.75)
}

pub fn slide_in<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    from: f32,
    element: E,
) -> AnimationElement<E> {
    let Pace { slow, travel, .. } = PACE.get();
    element.with_animation(
        id,
        Animation::new(slow).with_easing(settle),
        move |element, shown| {
            element
                .relative()
                .left(px(from * travel * (1. - shown)))
                .opacity(shown)
        },
    )
}

pub fn fade<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    element: E,
) -> AnimationElement<E> {
    element.with_animation(id, Animation::new(PACE.get().fast), |element, shown| {
        element.opacity(shown)
    })
}

pub fn while_here<E: IntoElement + Styled>(
    id: impl Into<ElementId>,
    here: bool,
    element: impl FnOnce() -> E,
    window: &mut Window,
    cx: &mut App,
) -> Option<E> {
    let takes = if here { PACE.get().fast } else { leaving() };
    let change = Transition::new(takes).ease(settle);
    let sample = Presence::new(id.into(), here)
        .transition(change)
        .sample(window, cx);
    sample
        .should_render()
        .then(|| risen(element(), sample.progress))
}

fn shown_since(since: Instant, takes: Duration, window: &Window, cx: &App) -> f32 {
    let passed = cx.background_executor().now() - since;
    let share = passed.as_secs_f32() / takes.as_secs_f32();
    if share >= 1. || cx.reduce_motion() {
        return 1.;
    }
    window.request_animation_frame();
    settle(share)
}

pub fn arriving<E: Styled>(element: E, since: Instant, window: &Window, cx: &App) -> E {
    match shown_since(since, PACE.get().slow, window, cx) {
        1. => element,
        shown => risen(element, shown),
    }
}

pub fn changed(since: Instant, window: &Window, cx: &App) -> f32 {
    shown_since(since, PACE.get().fast, window, cx)
}

pub fn glow(since: Instant, window: &Window, cx: &App) -> Option<Div> {
    let shown = shown_since(since, GLOWS, window, cx);
    let light = ink(cx).text.opacity(0.12 * (1. - shown));
    (shown < 1.).then(|| div().absolute().inset_0().bg(light))
}

#[derive(Default)]
pub struct Arrivals(Vec<(usize, Instant)>);

impl Arrivals {
    pub fn add(&mut self, places: impl IntoIterator<Item = usize>, now: Instant) {
        let slow = PACE.get().slow;
        self.0.retain(|(_, since)| now - *since < slow);
        self.0.extend(places.into_iter().map(|place| (place, now)));
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    #[cfg(test)]
    pub fn places(&self) -> Vec<usize> {
        self.0.iter().map(|(place, _)| *place).collect()
    }

    pub fn show<E: Styled>(&self, place: usize, element: E, window: &Window, cx: &App) -> E {
        match self.0.iter().rev().find(|(known, _)| *known == place) {
            Some((_, since)) => arriving(element, *since, window, cx),
            None => element,
        }
    }

    pub fn show_sent<E: Styled>(&self, place: usize, element: E, window: &Window, cx: &App) -> E {
        let since = self.0.iter().rev().find(|(known, _)| *known == place);
        let shown = since.map(|(_, since)| shown_since(*since, PACE.get().slow, window, cx));
        match shown.filter(|shown| *shown < 1.) {
            Some(shown) => sent(element, shown),
            None => element,
        }
    }
}

#[derive(IntoElement)]
pub struct Filling {
    bar: Div,
    share: f32,
}

pub fn filling(bar: Div, share: f32) -> Filling {
    Filling { bar, share }
}

impl RenderOnce for Filling {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let percent = f32::from(glide("share", self.share * 100., true, window, cx));
        self.bar.with_animation(
            "fill",
            Animation::new(FILL).with_easing(settle),
            move |bar, filled| bar.w(relative((percent / 100. * filled).clamp(0., 1.))),
        )
    }
}

pub fn settling(drawn: impl Fn(f32) -> Div + 'static) -> AnimationElement<Div> {
    div().with_animation(
        "pop",
        Animation::new(PACE.get().slow),
        move |frame, passed| {
            let past = passed - 1.;
            frame.child(drawn(1. + 2.7 * past.powi(3) + 1.7 * past.powi(2)))
        },
    )
}

pub fn calling(ring: Div, color: Hsla) -> AnimationElement<Div> {
    ring.with_animation("call", Animation::new(CALL), move |ring, passed| {
        ring.bg(color.opacity(0.25 + 0.5 * (3. * PI * passed).sin().powi(2)))
    })
}

pub fn turned(
    key: impl Into<ElementId>,
    open: bool,
    size: f32,
    window: &mut Window,
    cx: &mut App,
) -> Icon {
    let degrees = f32::from(glide(key, if open { 90. } else { 0. }, true, window, cx));
    match degrees {
        90. => icon(IconName::ChevronDown, size),
        0. => icon(IconName::ChevronRight, size),
        _ => icon(IconName::ChevronRight, size)
            .transform(Transformation::rotate(radians(degrees / 90. * FRAC_PI_2))),
    }
}

#[derive(IntoElement)]
pub struct Lit {
    id: ElementId,
    cell: Stateful<Div>,
}

pub fn lit(id: impl Into<ElementId>, cell: Stateful<Div>) -> Lit {
    Lit {
        id: id.into(),
        cell,
    }
}

impl RenderOnce for Lit {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let own = |part: &'static str| ElementId::NamedChild(self.id.clone().into(), part.into());
        let over = window.use_keyed_state(own("over"), cx, |_, _| false);
        let to = if *over.read(cx) { 100. } else { 0. };
        let light = f32::from(glide(own("light"), to, true, window, cx)) / 200.;
        self.cell
            .relative()
            .on_hover(move |inside, _, cx| {
                over.update(cx, |over, cx| {
                    *over = *inside;
                    cx.notify();
                });
            })
            .when(light > 0., |cell| {
                cell.child(
                    div()
                        .absolute()
                        .inset_0()
                        .border_1()
                        .border_color(ink(cx).mark.opacity(light)),
                )
            })
    }
}

pub struct Veil {
    shown: Hsla,
    from: Option<Hsla>,
    changes: usize,
}

impl Veil {
    pub fn new(cx: &App) -> Self {
        Self {
            shown: ink(cx).background,
            from: None,
            changes: 0,
        }
    }
}

impl Render for Veil {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = ink(cx).background;
        if now != self.shown {
            self.from = Some(std::mem::replace(&mut self.shown, now));
            self.changes += 1;
        }
        div().absolute().inset_0().children(self.from.map(|colour| {
            div().size_full().bg(colour).with_animation(
                ("veil", self.changes),
                Animation::new(PACE.get().slow).with_easing(settle),
                |veil, gone| veil.opacity(0.8 * (1. - gone)),
            )
        }))
    }
}

pub fn working(color: Hsla) -> impl IntoElement {
    working_as(MARK.get(), 11., color)
}

pub fn working_as(mark: WorkingMark, size: f32, color: Hsla) -> impl IntoElement {
    Working { color, mark, size }
}

#[derive(Clone, Copy, IntoElement, PartialEq)]
struct Working {
    color: Hsla,
    mark: WorkingMark,
    size: f32,
}

impl Working {
    fn drawn(self, turn: f32) -> Div {
        let Self { color, mark, size } = self;
        div().size(px(size)).flex_shrink_0().child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    paint_squares(window, bounds.origin, size, mark, turn, color);
                },
            )
            .size_full(),
        )
    }
}

fn paint_squares(
    window: &mut Window,
    origin: Point<Pixels>,
    size: f32,
    mark: WorkingMark,
    turn: f32,
    color: Hsla,
) {
    let dot = size / 11.;
    for x in 0..3 {
        for y in 0..3 {
            let corner = origin + point(px(4. * dot * x as f32), px(4. * dot * y as f32));
            window.paint_quad(
                fill(
                    Bounds::new(corner, gpui_kit::size(px(3. * dot), px(3. * dot))),
                    color.opacity(strength(mark, turn, x, y)),
                )
                .corner_radii(px(dot)),
            );
        }
    }
}

pub fn paint_working(
    window: &mut Window,
    origin: Point<Pixels>,
    size: f32,
    turn: f32,
    color: Hsla,
) {
    paint_squares(window, origin, size, MARK.get(), turn, color);
}

pub fn working_round() -> (Duration, usize) {
    round_of(MARK.get())
}

fn round_of(mark: WorkingMark) -> (Duration, usize) {
    match mark {
        WorkingMark::Lap => (ROUND, RING.len()),
        WorkingMark::Sweep | WorkingMark::Bars => (ROUND, 2 * RING.len()),
        WorkingMark::Breath => (2 * ROUND, 3 * RING.len()),
    }
}

impl RenderOnce for Working {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        window.with_global_id("working".into(), |id, window| {
            window.with_element_state(id, |known: Option<(Self, Entity<Turning>)>, _| {
                let (working, turning) = known
                    .filter(|(working, _)| *working == self)
                    .unwrap_or_else(|| (self, cx.new(|_| Turning(self))));
                (turning.clone(), (working, turning))
            })
        })
    }
}

struct Turning(Working);

impl Render for Turning {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let working = self.0;
        let (round, steps) = round_of(working.mark);
        div().flex_shrink_0().with_animation(
            "turning",
            Animation::new(round).repeat_synced().with_steps(steps),
            move |frame, turn| frame.child(working.drawn(turn)),
        )
    }
}

pub fn turning(until: Instant) -> impl IntoElement {
    Loading::Arrow(until)
}

pub fn passing() -> impl IntoElement {
    Loading::Line
}

#[derive(Clone, Copy, IntoElement, PartialEq)]
enum Loading {
    Arrow(Instant),
    Line,
}

impl RenderOnce for Loading {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        window.with_global_id("loading".into(), |id, window| {
            window.with_element_state(id, |known: Option<(Self, Entity<Shown>)>, _| {
                let (loading, shown) = known
                    .filter(|(loading, _)| *loading == self)
                    .unwrap_or_else(|| (self, cx.new(|_| Shown(self))));
                (shown.clone(), (loading, shown))
            })
        })
    }
}

struct Shown(Loading);

impl Render for Shown {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let until = match self.0 {
            Loading::Arrow(until) => until,
            Loading::Line => return line(cx).into_any_element(),
        };
        let left = until.saturating_duration_since(cx.background_executor().now());
        let arrow = icon(IconName::RotateCw, 12.);
        if left.is_zero() || cx.reduce_motion() {
            return arrow.into_any_element();
        }
        window.request_animation_frame();
        let turn = 1. - (left.as_secs_f32() / TURN.as_secs_f32()).fract();
        arrow
            .transform(Transformation::rotate(radians(TAU * ease_in_out(turn))))
            .into_any_element()
    }
}

fn line(cx: &App) -> Div {
    let light = div().h_full().bg(ink(cx).mark);
    let line = div().relative().size_full().overflow_hidden();
    if cx.reduce_motion() {
        return line.child(light);
    }
    line.child(light.absolute().w(relative(PASSER)).with_animation(
        "passing",
        Animation::new(PASSES).repeat().with_easing(ease_in_out),
        |light, passed| light.left(relative(passed * (1. + PASSER) - PASSER)),
    ))
}

fn strength(mark: WorkingMark, turn: f32, x: u8, y: u8) -> f32 {
    let wave = |phase: f32| 0.5 - 0.5 * (TAU * phase).cos();
    let lit = match mark {
        WorkingMark::Lap => {
            let head = (turn * RING.len() as f32).round() as usize;
            return RING
                .iter()
                .position(|place| *place == (x, y))
                .and_then(|at| {
                    [1., 0.75, 0.5, 0.32]
                        .get((head + RING.len() - at) % RING.len())
                        .copied()
                })
                .unwrap_or(DIM);
        }
        WorkingMark::Sweep => {
            let front = turn * 8. - 2.;
            (1. - (front - f32::from(x + y)).abs() / 1.6).max(0.)
        }
        WorkingMark::Breath => {
            let far = f32::from(x.abs_diff(1) + y.abs_diff(1));
            wave(turn - 0.09 * far)
        }
        WorkingMark::Bars => {
            let height = 3. * wave(turn + f32::from(x) / 3.);
            (height + 0.5 - f32::from(2 - y)).clamp(0., 1.)
        }
    };
    DIM + (1. - DIM) * lit
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::TestAppContext;
    use std::prelude::v1::test;

    struct Around(usize);

    impl Render for Around {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.0 += 1;
            div().id("around").child(working(black()))
        }
    }

    #[gpui_kit::test]
    fn a_working_mark_turns_without_drawing_what_is_around_it_again(cx: &mut TestAppContext) {
        let (around, cx) = cx.add_window_view(|_, _| Around(0));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let drawn = around.read_with(cx, |around, _| around.0);
        cx.update(|window, _| window.reset_layout_stats());
        for _ in 0..RING.len() {
            cx.executor().advance_clock(ROUND / RING.len() as u32);
            cx.run_until_parked();
        }
        assert_eq!(around.read_with(cx, |around, _| around.0), drawn);
        let built = cx.update(|window, _| window.layout_stats().views_built);
        assert!(built >= RING.len() as u64, "{built}");
    }

    #[gpui_kit::test]
    fn a_working_mark_still_turns_behind_another_window(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| Around(0));
        cx.update(|window, _| window.activate_window());
        cx.deactivate_window();
        cx.update(|window, _| {
            assert!(!window.is_window_active());
            window.reset_layout_stats();
        });
        for _ in 0..RING.len() {
            cx.executor().advance_clock(ROUND / RING.len() as u32);
            cx.run_until_parked();
        }
        let built = cx.update(|window, _| window.layout_stats().views_built);
        assert!(built >= RING.len() as u64, "{built}");
    }

    #[test]
    fn a_beat_follows_the_screen_on_a_clock_that_is_faster_or_uneven() {
        let start = Instant::now();
        let falls = |screen: u32, clock: u32, uneven: u64| {
            let mut beat = Beat::default();
            let ticks = (0..clock * 4).map(|at| {
                let late = Duration::from_micros(u64::from(at % 2) * uneven);
                start + Duration::from_secs(1) * at / clock + late
            });
            let every = Duration::from_secs(1) / screen;
            ticks.filter(|now| beat.falls(every, *now)).count() as u32 / 4
        };
        assert_eq!(falls(240, 240, 0), 240);
        assert_eq!(falls(240, 240, 1_200), 240);
        assert_eq!(falls(60, 60, 1_200), 60);
        assert!(
            (58..=61).contains(&falls(60, 240, 0)),
            "{}",
            falls(60, 240, 0)
        );
        assert!(
            (170..=181).contains(&falls(180, 240, 0)),
            "{}",
            falls(180, 240, 0)
        );
    }

    #[test]
    fn calm_motion_takes_an_even_share_of_every_screen() {
        for (screen, calm) in [
            (60, 60),
            (75, 75),
            (120, 60),
            (144, 72),
            (180, 60),
            (240, 60),
        ] {
            let refresh = Duration::from_secs(1) / screen;
            assert_eq!(calmed(refresh), refresh * (screen / calm), "{screen}");
            let (mut beat, mut breath) = (Beat::default(), Beat::default());
            let (start, mut fallen, mut breaths) = (Instant::now(), 0, 0);
            for now in (0..screen * 4).map(|at| start + refresh * at) {
                if beat.falls(calmed(refresh), now) {
                    fallen += 1;
                    breaths += u32::from(breath.falls(BREATHES, now));
                }
            }
            assert_eq!(fallen, calm * 4, "{screen}");
            assert!((45..=64).contains(&breaths), "{screen}: {breaths}");
        }
    }

    #[test]
    fn calm_motions_end_up_in_the_same_frames() {
        let (mut first, mut second) = (Beat::default(), Beat::default());
        let (start, refresh) = (Instant::now(), Duration::from_secs(1) / 240);
        let mut frames = Vec::new();
        for at in 0..480 {
            let now = start + refresh * at;
            let falls = at >= 2 && first.joins(calmed(refresh), now);
            let joins = second.joins(calmed(refresh), now + Duration::from_micros(20));
            frames.push((falls, joins));
        }
        let drawn = |frames: &[(bool, bool)]| frames.iter().filter(|(a, b)| *a || *b).count();
        assert!(frames[60..].iter().all(|(falls, joins)| falls == joins));
        assert_eq!(drawn(&frames[240..]), 60);
    }

    struct Loads(usize, Instant);

    impl Render for Loads {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.0 += 1;
            div()
                .child(div().id("arrow").child(turning(self.1)))
                .child(div().id("line").child(passing()))
        }
    }

    #[gpui_kit::test]
    fn a_page_that_loads_moves_without_drawing_what_is_around_it_again(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(Default::default(), cx);
        });
        let until = cx.executor().now() + TURN;
        let (loads, cx) = cx.add_window_view(|_, _| Loads(0, until));
        cx.run_until_parked();
        let drawn = loads.read_with(cx, |loads, _| loads.0);
        for _ in 0..4 {
            cx.executor().advance_clock(TURN / 5);
            assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 2);
            cx.run_until_parked();
        }
        assert_eq!(loads.read_with(cx, |loads, _| loads.0), drawn);
    }

    struct Rows(Arrivals);

    impl Render for Rows {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let rows = [0, 1].map(|at| self.0.show(at, div().size_full(), window, cx));
            div().size_full().children(rows)
        }
    }

    #[gpui_kit::test]
    fn what_arrives_moves_for_a_moment_and_then_asks_for_no_more_frames(cx: &mut TestAppContext) {
        let (rows, cx) = cx.add_window_view(|_, _| Rows(Arrivals::default()));
        let frames = |cx: &mut gpui_kit::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| window.simulate_next_frame(cx))
        };
        assert_eq!(frames(cx), 0);
        let arrives = |rows: &mut Rows, cx: &mut Context<Rows>| {
            rows.0.add([1], cx.background_executor().now());
            cx.notify();
        };
        rows.update(cx, arrives);
        assert_eq!(frames(cx), 1);
        cx.executor().advance_clock(Pace::USUAL.slow);
        frames(cx);
        assert_eq!(frames(cx), 0);
        cx.update(|_, cx| set(Motion::Off, WorkingMark::Lap, cx));
        rows.update(cx, arrives);
        assert_eq!(frames(cx), 0);
    }

    #[test]
    fn every_mark_of_work_moves_and_never_goes_out() {
        for (name, mark) in WorkingMark::CHOICES {
            let frames = (0..24).map(|at| {
                let turn = at as f32 / 24.;
                [0, 1, 2].map(|x| [0, 1, 2].map(|y| strength(mark, turn, x, y)))
            });
            let frames = frames.collect::<Vec<_>>();
            let lights = frames.iter().flatten().flatten();
            assert!(
                lights.copied().all(|light| (DIM..=1.).contains(&light)),
                "{name}"
            );
            assert!(frames.iter().any(|frame| *frame != frames[0]), "{name}");
        }
    }
}
