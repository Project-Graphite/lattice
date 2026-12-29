use super::cast::Pen;
use super::parts::{after, tip};
use super::{Hub, ago, icon, motion, now_ms};
use crate::live::{Activity, LiveSession};
use crate::standing::{Doing, Line, Mark, Shown, Standing, shortened};
use crate::theme::ink;
use gpui_kit::assets::IconName;
use gpui_kit::component::h_flex;
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::time::Duration;

pub const MARK: f32 = 14.;
const PULSE: Duration = Duration::from_millis(1_200);
const LONGEST_THING: usize = 60;

#[derive(Default)]
pub struct Standings {
    shown: HashMap<String, Shown>,
}

impl Standings {
    fn follow(&mut self, told: &[(String, Standing)], now: u64) -> (bool, Option<u64>) {
        let known = |id: &String| told.iter().any(|(told, _)| told == id);
        self.shown.retain(|id, _| known(id));
        let (mut is_new, mut wait) = (false, None::<u64>);
        for (id, standing) in told {
            let Some(shown) = self.shown.get_mut(id) else {
                let shown = Shown::new(standing.clone());
                self.shown.insert(id.clone(), shown);
                is_new = true;
                continue;
            };
            let before = shown.standing.clone();
            let settles = shown.follow(standing, now);
            wait = [wait, settles].into_iter().flatten().min();
            is_new |= before != shown.standing;
        }
        (is_new, wait)
    }
}

impl Hub {
    pub(super) fn follow_standings(&mut self, cx: &mut Context<Self>) -> bool {
        let live = self.live.sessions.iter().chain(&self.live.hidden);
        let told = live
            .map(|session| (session.id.clone(), session.standing()))
            .collect::<Vec<_>>();
        let (is_new, wait) = self.standings.update(cx, |standings, cx| {
            let followed = standings.follow(&told, now_ms());
            if followed.0 {
                cx.notify();
            }
            followed
        });
        self._settles = wait.map(|wait| {
            let settles = cx.background_executor().timer(Duration::from_millis(wait));
            after(settles, cx, |this, (), cx| this.words_changed(cx))
        });
        is_new
    }

    pub(super) fn words_changed(&mut self, cx: &mut Context<Self>) {
        if self.follow_standings(cx) {
            self.publish(cx);
        }
    }

    pub fn standing_of(&self, session: &LiveSession, cx: &App) -> Standing {
        let shown = self.standings.read(cx).shown.get(&session.id);
        let shown = shown.map(|shown| &shown.standing);
        let shown = shown.filter(|shown| shown.doing.is_of(session.activity));
        shown.cloned().unwrap_or_else(|| session.standing())
    }

    pub fn words_of(&self, session: &LiveSession, cx: &App) -> Words {
        Words {
            id: session.id.clone(),
            is_new: session.activity == Activity::Finished,
            ..self.words(self.standing_of(session, cx))
        }
    }

    pub fn words(&self, standing: Standing) -> Words {
        Words {
            standings: self.standings.clone(),
            id: String::new(),
            standing,
            is_short: false,
            is_spoken: false,
            is_new: false,
        }
    }
}

pub type Look = (Mark, bool);

pub fn look(session: &LiveSession) -> Look {
    let is_new = session.activity == Activity::Finished;
    (session.standing().doing.mark(), is_new)
}

pub fn untold(session: &LiveSession) -> (Option<String>, String) {
    let standing = session.standing();
    match standing.doing.activity() {
        Activity::Working | Activity::Waiting => (None, String::new()),
        Activity::NeedsYou if matches!(standing.doing, Doing::Permission(_)) => {
            (None, String::new())
        }
        Activity::NeedsYou => (session.doing.clone(), String::new()),
        _ => (session.doing.clone(), ago(session.since_ms)),
    }
}

#[derive(Clone, IntoElement, PartialEq)]
pub struct Words {
    standings: Entity<Standings>,
    id: String,
    standing: Standing,
    is_short: bool,
    is_spoken: bool,
    is_new: bool,
}

impl Words {
    pub fn mark(&self, cx: &App) -> AnyElement {
        drawn_mark(self.standing.doing.mark(), self.is_new, cx)
    }

    pub fn tells(&self, standing: &Standing) -> bool {
        self.standing == *standing
    }

    pub fn unseen(self, is_new: bool) -> Self {
        Self { is_new, ..self }
    }

    pub fn spoken(self) -> Self {
        Self {
            is_spoken: true,
            ..self
        }
    }

    pub fn short(self) -> Self {
        Self {
            is_short: true,
            ..self
        }
    }
}

struct Told {
    words: Words,
    _ticks: Option<Task<()>>,
    _follows: Subscription,
}

impl Told {
    fn new(words: Words, cx: &mut Context<Self>) -> Self {
        let follows = cx.observe(&words.standings, |this, standings, cx| {
            let shown = standings.read(cx).shown.get(&this.words.id);
            if let Some(shown) = shown.filter(|shown| shown.standing != this.words.standing) {
                this.words.standing = shown.standing.clone();
                cx.notify();
            }
        });
        Self {
            words,
            _ticks: None,
            _follows: follows,
        }
    }
}

pub fn drawn(line: Line) -> Div {
    let after = line.after.trim_start_matches('?');
    let asks = line.after.len() - after.len();
    let thing = format!(
        "{}{}",
        shortened(&line.thing, LONGEST_THING),
        &line.after[..asks]
    );
    h_flex()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .child(div().flex_shrink_0().child(line.before))
        .when(!thing.is_empty(), |this| {
            this.child(div().ml_1().min_w_0().truncate().child(thing))
        })
        .when(!after.is_empty(), |this| {
            let after = after.trim_start().to_owned();
            this.child(div().ml_1().flex_shrink_0().child(after))
        })
}

impl Render for Told {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Words {
            standing,
            is_short,
            is_spoken,
            ..
        } = &self.words;
        let now = now_ms();
        self._ticks = standing
            .next_word_ms(now)
            .filter(|_| !is_short)
            .map(|wait| {
                let ticks = cx.background_executor().timer(Duration::from_millis(wait));
                after(ticks, cx, |_, (), cx| cx.notify())
            });
        let sentence = standing.sentence(now);
        div()
            .id("standing")
            .min_w_0()
            .map(|this| match is_short {
                true => this.flex_shrink_0().child(standing.doing.short()),
                false => this.child(drawn(standing.line(now))),
            })
            .when(*is_spoken, |this| {
                let told = match standing.doing.activity() {
                    Activity::Working => Doing::Working.short(),
                    _ => standing.doing.words().text(),
                };
                this.child(
                    LiveRegion::new("told", told)
                        .absolute()
                        .size_0()
                        .overflow_hidden(),
                )
            })
            .tooltip(tip(sentence))
    }
}

impl RenderOnce for Words {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        window.with_global_id("words".into(), |id, window| {
            window.with_element_state(id, |known: Option<Entity<Told>>, _| {
                let told = match known {
                    Some(told) => {
                        let words = &told.read(cx).words;
                        if *words != self {
                            told.update(cx, |told, _| told.words = self);
                        }
                        told
                    }
                    None => cx.new(|cx| Told::new(self, cx)),
                };
                (told.clone(), told)
            })
        })
    }
}

pub fn paint(pen: &mut Pen, mark: Mark, grown: f32, colour: Hsla) {
    let middle = (7., 7.);
    let widened = |(x, y): (f32, f32), (w, h): (f32, f32)| {
        let half = grown / 2.;
        ((x - half, y - half), (w + grown, h + grown))
    };
    match mark {
        Mark::Waits => {
            pen.arc(middle, (5.5, 5.5), 0., (0., TAU), 1.5 + grown, colour);
            pen.line(&[(7., 3.9), middle, (9.4, 7.)], 1.5, colour);
        }
        Mark::NeedsYou => {
            let reach = 6. + grown / 2.;
            let corners = [
                (7., 7. - reach),
                (7. + reach, 7.),
                (7., 7. + reach),
                (7. - reach, 7.),
            ];
            match grown > 0. {
                true => pen.polygon(&corners, colour),
                false => pen.pierced(&corners, middle, 1.5, colour),
            }
        }
        Mark::Done => {
            pen.line(&[(2.4, 7.4), (5.6, 10.6), (11.6, 3.8)], 2. + grown, colour);
        }
        Mark::Trouble => {
            let corners = [(7., 2.), (12.6, 11.8), (1.4, 11.8), (7., 2.)];
            pen.line(&corners, 1.6 + grown, colour);
            pen.line(&[(7., 5.8), (7., 8.)], 1.5, colour);
            pen.dot((7., 10.), 0.85, colour);
        }
        Mark::Stopped => {
            let (at, size) = widened((3.5, 3.5), (7., 7.));
            pen.block(at, size, 1.75, colour);
        }
        Mark::Off => {
            let (at, size) = widened((2.5, 6.), (9., 2.));
            pen.block(at, size, 1. + grown / 2., colour);
        }
        Mark::Busy | Mark::Asleep | Mark::None => {}
    }
}

pub fn colour(mark: Mark, is_new: bool, cx: &App) -> Hsla {
    let ink = ink(cx);
    match mark {
        Mark::Busy => ink.text,
        Mark::NeedsYou => ink.warning,
        Mark::Trouble => ink.danger,
        Mark::Done if is_new => ink.positive,
        _ => ink.muted,
    }
}

fn still(mark: Mark, scale: f32, colour: Hsla) -> Div {
    div().size(px(MARK)).flex_shrink_0().child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let inset = px(MARK * (1. - scale) / 2.);
                let origin = bounds.origin + point(inset, inset);
                paint(&mut Pen::new(window, origin, scale), mark, 0., colour);
            },
        )
        .size_full(),
    )
}

pub fn drawn_mark(mark: Mark, is_new: bool, cx: &App) -> AnyElement {
    let colour = colour(mark, is_new, cx);
    match mark {
        Mark::None => div().into_any_element(),
        Mark::Busy => div()
            .size(px(MARK))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(motion::working(colour))
            .into_any_element(),
        Mark::Asleep => icon(IconName::Moon, 12.)
            .text_color(colour)
            .into_any_element(),
        Mark::NeedsYou => still(mark, 1., colour)
            .with_animation("call", Animation::new(PULSE), |mark, passed| {
                mark.opacity(1. - 0.5 * (PI * passed).sin())
            })
            .into_any_element(),
        Mark::Done if is_new => {
            motion::settling(move |scale| still(mark, scale, colour)).into_any_element()
        }
        mark => still(mark, 1., colour).into_any_element(),
    }
}

pub fn state_mark(activity: Activity, cx: &App) -> AnyElement {
    drawn_mark(activity.mark(), activity == Activity::Finished, cx)
}

pub fn mark_of(session: &LiveSession, cx: &App) -> AnyElement {
    let (mark, is_new) = look(session);
    drawn_mark(mark, is_new, cx)
}

pub fn rig_gallery(cx: &App) -> Div {
    let now = now_ms();
    let name = |name: &str| name.to_owned();
    let some = |names: &[&str]| {
        names
            .iter()
            .map(|&name| name.to_owned())
            .collect::<Vec<_>>()
    };
    let groups: [(&str, Vec<(Doing, u64)>); 6] = [
        (
            "Busy",
            vec![
                (Doing::Starting, 0),
                (Doing::Waking, 0),
                (Doing::Thinking, 12),
                (Doing::Writing, 6),
                (Doing::Running(name("cargo test")), 24),
                (Doing::Reading(name("forecast.rs")), 0),
                (Doing::Editing(name("forecast.rs")), 0),
                (Doing::SearchingFiles, 0),
                (Doing::Using(name("Playwright")), 6),
                (Doing::Summarising, 8),
                (Doing::Retrying(Some((2, 3))), 0),
                (Doing::Working, 14),
            ],
        ),
        (
            "Waits by itself",
            vec![
                (Doing::ForAgents(some(&["Explore"])), 180),
                (Doing::ForAgents(some(&["Explore", "Plan", "Review"])), 240),
                (Doing::ForCommands(some(&["npm test"])), 120),
                (Doing::ForCommands(some(&["a", "b"])), 120),
                (Doing::Until(now + 230_000), 0),
                (Doing::Waiting, 14),
            ],
        ),
        (
            "Waits for you",
            vec![
                (Doing::Permission(name("git push origin late-frost")), 12),
                (Doing::Question, 60),
                (Doing::Plan, 24),
                (Doing::SignIn, 0),
                (Doing::Trust(name("orchard")), 0),
                (Doing::InTerminal, 0),
                (Doing::NeedsYou, 15),
            ],
        ),
        (
            "Done",
            vec![
                (Doing::Finished, 141),
                (Doing::Finished, 141),
                (Doing::Stopped, 34),
                (Doing::Ready, 0),
            ],
        ),
        (
            "Trouble",
            vec![
                (Doing::Failed(None), 42),
                (Doing::NoResponse, 360),
                (Doing::LimitReached(Some(now + 3_600_000)), 0),
                (Doing::Full, 0),
                (Doing::Disconnected, 0),
                (Doing::Unavailable("Codex"), 0),
            ],
        ),
        (
            "Not running",
            vec![
                (Doing::Asleep, 0),
                (Doing::Ended, 0),
                (Doing::NotSignedIn, 0),
            ],
        ),
    ];
    let ink = ink(cx);
    div()
        .size_full()
        .p_6()
        .flex()
        .flex_wrap()
        .gap_6()
        .bg(ink.background)
        .text_size(px(12.5))
        .children(groups.into_iter().map(|(title, rows)| {
            div()
                .w(px(400.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(div().text_color(ink.muted).child(title))
                .children(rows.into_iter().enumerate().map(|(at, (doing, passed))| {
                    let standing = Standing {
                        since_ms: now - passed * 1_000,
                        took_ms: Some(passed * 1_000),
                        doing,
                    };
                    let is_new = title == "Done" && at == 0;
                    h_flex()
                        .gap_2()
                        .h(px(18.))
                        .child(div().w(px(16.)).child(drawn_mark(
                            standing.doing.mark(),
                            is_new,
                            cx,
                        )))
                        .child(div().w(px(240.)).child(drawn(standing.line(now))))
                        .child(div().text_color(ink.muted).child(standing.doing.short()))
                }))
        }))
}
