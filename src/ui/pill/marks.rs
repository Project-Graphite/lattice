use super::order::{Mark, State};
use crate::theme::ink;
use crate::ui::cast::Pen;
use gpui_kit::*;
use std::f32::consts::{FRAC_PI_2, TAU};
use std::time::Duration;

const TURN: Duration = Duration::from_millis(1_200);
pub const CALL: Duration = Duration::from_millis(1_600);
const BLINK: Duration = Duration::from_millis(4_200);
const FADED: f32 = 0.45;
const HUES: [u32; 6] = [0x7c9aef, 0xf08cc0, 0x5bbfe8, 0xbaa0f3, 0x56c2ba, 0xd88ada];
const FEATURES: u32 = 0x141418;

fn hash(id: &str) -> u32 {
    id.encode_utf16().fold(0x811c_9dc5, |hash, unit| {
        (hash ^ u32::from(unit)).wrapping_mul(0x0100_0193)
    })
}

pub fn colour(state: State, cx: &App) -> Hsla {
    let ink = ink(cx);
    match state {
        State::Asks | State::Stalled => ink.warning,
        State::Failed => ink.danger,
        State::Done => ink.positive,
        State::Working => ink.text,
        State::Idle => ink.muted,
        State::Starting | State::Ended => ink.faint,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Mark { state: State, calls: bool },
    Face { state: State, hash: u32 },
}

#[derive(Clone, Copy, IntoElement, PartialEq)]
pub struct Drawing {
    shape: Shape,
    size: f32,
    colour: Hsla,
    behind: Option<Hsla>,
}

pub fn mark(mark: Mark, size: f32, calls: bool, behind: Option<Hsla>, cx: &App) -> Drawing {
    let colour = colour(mark.state, cx);
    Drawing {
        shape: Shape::Mark {
            state: mark.state,
            calls: calls && mark.state == State::Asks && !mark.is_snoozed,
        },
        size,
        colour: colour.opacity(if mark.is_snoozed { FADED } else { 1. }),
        behind,
    }
}

pub fn face(id: &str, state: State, size: f32, cx: &App) -> Drawing {
    let hash = hash(id);
    Drawing {
        shape: Shape::Face { state, hash },
        size,
        colour: if state == State::Ended {
            ink(cx).muted.opacity(FADED)
        } else {
            rgb(HUES[hash as usize % HUES.len()]).into()
        },
        behind: None,
    }
}

pub fn marked_face(id: &str, badge: Mark, size: f32, cx: &App) -> Div {
    div()
        .relative()
        .flex_shrink_0()
        .child(face(id, badge.state, size, cx))
        .child(
            div()
                .absolute()
                .right(px(-4.))
                .bottom(px(-4.))
                .p(px(2.))
                .rounded_full()
                .bg(ink(cx).surface)
                .child(mark(badge, 10., false, None, cx)),
        )
}

impl Drawing {
    fn moves(self) -> Option<(Duration, usize)> {
        match self.shape {
            Shape::Mark { calls: true, .. } => Some((CALL, 32)),
            Shape::Mark { state, .. } => (state == State::Working).then_some((TURN, 24)),
            Shape::Face { state, .. } => (state == State::Working).then_some((BLINK, 28)),
        }
    }

    fn drawn(self, passed: f32) -> Div {
        div().size(px(self.size)).flex_shrink_0().child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let units = match self.shape {
                        Shape::Mark { .. } => 10.,
                        Shape::Face { .. } => 20.,
                    };
                    let mut pen = Pen {
                        window,
                        origin: bounds.origin,
                        scale: self.size / units,
                        pose: Default::default(),
                    };
                    match self.shape {
                        Shape::Mark { state, calls } => {
                            if let Some(behind) = self.behind {
                                paint_mark(&mut pen, state, passed, 1.5, behind);
                            }
                            if calls {
                                let ring = 4.5 + 2.5 * passed;
                                let light = self.colour.opacity(0.7 * (1. - passed));
                                pen.arc((5., 5.), (ring, ring), 0., (0., TAU), 1., light);
                            }
                            paint_mark(&mut pen, state, passed, 0., self.colour);
                        }
                        Shape::Face { state, hash } => {
                            pen.block((0., 0.), (20., 20.), 5., self.colour);
                            let own = (hash >> 8) % 28;
                            let blinks = (passed * 28.).round() as u32 % 28 == own;
                            paint_face(&mut pen, state, blinks, rgb(FEATURES).into());
                        }
                    }
                },
            )
            .size_full(),
        )
    }
}

fn paint_mark(pen: &mut Pen, state: State, passed: f32, grown: f32, colour: Hsla) {
    let middle = (5., 5.);
    match state {
        State::Starting => pen.dot(middle, 2. + grown / 2., colour),
        State::Working => {
            let from = TAU * passed - FRAC_PI_2;
            let round = (from, from + TAU * 0.75);
            pen.arc(middle, (4., 4.), 0., round, 1.5 + grown, colour);
        }
        State::Asks => pen.dot(middle, 4.5 + grown / 2., colour),
        State::Stalled => {
            for x in [1.5, 6.] {
                let at = (x - grown / 2., 1. - grown / 2.);
                pen.block(at, (2.5 + grown, 8. + grown), 1., colour);
            }
        }
        State::Done => pen.line(&[(1.5, 5.2), (4., 7.6), (8.5, 2.6)], 1.75 + grown, colour),
        State::Failed => {
            let corners = [(0.5, 9.), (5., 1.), (9.5, 9.)];
            pen.polygon(&corners, colour);
            if grown > 0. {
                pen.line(&[(0.5, 9.), (5., 1.), (9.5, 9.), (0.5, 9.)], grown, colour);
            }
        }
        State::Idle | State::Ended => {
            pen.arc(middle, (3.5, 3.5), 0., (0., TAU), 1.25 + grown, colour);
        }
    }
}

fn paint_face(pen: &mut Pen, state: State, blinks: bool, ink: Hsla) {
    let eyes = [7., 13.];
    let closed = |pen: &mut Pen, y: f32| {
        for x in eyes {
            pen.line(&[(x - 1.6, y), (x + 1.6, y)], 1.5, ink);
        }
    };
    match state {
        State::Working if blinks => closed(pen, 9.),
        State::Working | State::Starting => {
            for x in eyes {
                pen.dot((x, 9.), 1.6, ink);
            }
        }
        State::Asks => {
            for x in eyes {
                pen.oval((x, 8.5), (1.7, 2.4), 0., ink);
            }
            pen.dot((10., 14.25), 1.25, ink);
        }
        State::Done => {
            for x in eyes {
                pen.bend((x - 1.6, 9.75), (x, 7.45), (x + 1.6, 9.75), 1.5, ink);
            }
            pen.bend((7.5, 12.5), (10., 15.4), (12.5, 12.5), 1.5, ink);
        }
        State::Failed => {
            for x in eyes {
                pen.line(&[(x - 1.4, 7.6), (x + 1.4, 10.4)], 1.5, ink);
                pen.line(&[(x - 1.4, 10.4), (x + 1.4, 7.6)], 1.5, ink);
            }
        }
        State::Stalled => {
            for x in eyes {
                pen.dot((x + 1.4, 9.), 1.6, ink);
            }
        }
        State::Idle => {
            for x in eyes {
                let (left, right) = (x - 1.8, x + 1.8);
                pen.shape(
                    (left, 9.),
                    &[[(left, 11.4), (right, 11.4), (right, 9.)]],
                    ink,
                );
            }
        }
        State::Ended => closed(pen, 9.5),
    }
    let mouth = match state {
        State::Working | State::Failed | State::Idle => (8.5, 11.5),
        State::Stalled => (9.75, 12.75),
        _ => return,
    };
    pen.line(&[(mouth.0, 13.75), (mouth.1, 13.75)], 1.5, ink);
}

impl RenderOnce for Drawing {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.moves().is_none() {
            return self.drawn(0.).into_any_element();
        }
        window
            .with_global_id("drawing".into(), |id, window| {
                window.with_element_state(id, |known: Option<(Self, Entity<Moving>)>, _| {
                    let (drawing, moving) = known
                        .filter(|(drawing, _)| *drawing == self)
                        .unwrap_or_else(|| (self, cx.new(|_| Moving(self))));
                    (moving.clone(), (drawing, moving))
                })
            })
            .into_any_element()
    }
}

struct Moving(Drawing);

impl Render for Moving {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let drawing = self.0;
        let (takes, steps) = drawing.moves().unwrap_or((TURN, 1));
        div().flex_shrink_0().with_animation(
            "moving",
            Animation::new(takes).repeat_synced().with_steps(steps),
            move |frame, passed| frame.child(drawing.drawn(passed)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn a_session_keeps_the_colour_it_has_in_beacon() {
        assert_eq!(hash(""), 0x811c_9dc5);
        assert_eq!(hash("a"), 0xe40c_292c);
        assert_eq!(hash("foobar"), 0xbf9c_f968);
    }
}
