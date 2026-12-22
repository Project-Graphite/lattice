use gpui_kit::base::animation::cubic_bezier;
use gpui_kit::base::motion::{Spring, spring};
use gpui_kit::component::Icon;
use gpui_kit::*;
use std::f32::consts::PI;
use std::time::Duration;

const FAST: Duration = Duration::from_millis(120);
const SLOW: Duration = Duration::from_millis(240);
const STAGGER: Duration = Duration::from_millis(35);
const FILL: Duration = Duration::from_millis(700);
const CALL: Duration = Duration::from_millis(3_000);
const ROUND: Duration = Duration::from_millis(1_120);
const GLIDE: Spring = Spring::new(Duration::from_millis(280))
    .with_damping(0.86)
    .with_epsilon(0.2);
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
    px(spring(id.into(), to, GLIDE.with_travel(moves), window, cx))
}

pub fn rise<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    order: usize,
    element: E,
) -> AnimationElement<E> {
    let wait = STAGGER * order as u32;
    let share = SLOW.as_secs_f32() / (wait + SLOW).as_secs_f32();
    element.with_animation(
        id,
        Animation::new(wait + SLOW)
            .with_easing(move |passed| settle(((passed - 1.) / share + 1.).max(0.))),
        |element, shown| {
            element
                .relative()
                .top(px(10. * (1. - shown)))
                .opacity(shown)
        },
    )
}

pub fn slide_in<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    from: f32,
    element: E,
) -> AnimationElement<E> {
    element.with_animation(
        id,
        Animation::new(SLOW).with_easing(settle),
        move |element, shown| {
            element
                .relative()
                .left(px(from * (1. - shown)))
                .opacity(shown)
        },
    )
}

pub fn fade<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    element: E,
) -> AnimationElement<E> {
    element.with_animation(id, Animation::new(FAST), |element, shown| {
        element.opacity(shown)
    })
}

pub fn filling(bar: Div, share: f32) -> AnimationElement<Div> {
    bar.with_animation(
        "fill",
        Animation::new(FILL).with_easing(settle),
        move |bar, filled| bar.w(relative(share * filled)),
    )
}

pub fn popping(icon: Icon) -> AnimationElement<Icon> {
    icon.with_animation("pop", Animation::new(SLOW), |icon, passed| {
        let past = passed - 1.;
        let scale = 1. + 2.7 * past.powi(3) + 1.7 * past.powi(2);
        icon.transform(Transformation::scale(size(scale, scale)))
    })
}

pub fn calling(ring: Div, color: Hsla) -> AnimationElement<Div> {
    ring.with_animation("call", Animation::new(CALL), move |ring, passed| {
        ring.bg(color.opacity(0.25 + 0.5 * (3. * PI * passed).sin().powi(2)))
    })
}

pub fn working(color: Hsla, cx: &App) -> AnyElement {
    let frame = div().size(px(11.)).flex_shrink_0();
    if cx.active_window().is_none() {
        return frame.child(ring(0., color)).into_any_element();
    }
    frame
        .with_animation(
            "working",
            Animation::new(ROUND).repeat_synced().with_steps(RING.len()),
            move |frame, turn| frame.child(ring(turn, color)),
        )
        .into_any_element()
}

fn ring(turn: f32, color: Hsla) -> impl IntoElement {
    let head = (turn * RING.len() as f32).round() as usize;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let mut dot = |(x, y): (u8, u8), strength: f32| {
                let corner = bounds.origin + point(px(4. * x as f32), px(4. * y as f32));
                window.paint_quad(
                    fill(
                        Bounds::new(corner, size(px(3.), px(3.))),
                        color.opacity(strength),
                    )
                    .corner_radii(px(1.)),
                );
            };
            dot((1, 1), 0.2);
            for (at, place) in RING.into_iter().enumerate() {
                let behind = (head + RING.len() - at) % RING.len();
                dot(
                    place,
                    [1., 0.75, 0.5, 0.32].get(behind).copied().unwrap_or(0.2),
                );
            }
        },
    )
    .size_full()
}
