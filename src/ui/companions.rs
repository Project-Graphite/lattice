use super::cast::{self, At, Pen, Persona, Tones};
use super::desk::Desk;
use super::{Hub, Open};
use crate::council::Mood;
use crate::live::{Activity, LiveSession};
use crate::settings::Companions;
use crate::theme::ink;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::*;
use std::collections::BTreeMap;
use std::f32::consts::PI;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Duration;

const MOST: usize = 24;
const STRIP: f32 = 46.;
const FIGURE: f32 = 40.;
const SPEED: f32 = 24.;
const STRIDE: f32 = 0.42;
const FRAME: Duration = Duration::from_millis(70);
const QUIET_FRAME: Duration = Duration::from_millis(400);
const SCARVES: [u32; 6] = [0xE5484D, 0xF5A524, 0x30A46C, 0x3E8FD8, 0x8E6FD8, 0xD8598F];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pet {
    Bear,
    Pup,
    Cat,
}

impl Pet {
    fn of(company: Companions, look: u64) -> Option<Self> {
        match company {
            Companions::Bears => Some(Self::Bear),
            Companions::Pups => Some(Self::Pup),
            Companions::Cats => Some(Self::Cat),
            Companions::Mixed => Some([Self::Bear, Self::Pup, Self::Cat][look as usize % 3]),
            Companions::Characters | Companions::Nobody => None,
        }
    }

    fn furs(self) -> [u32; 4] {
        match self {
            Self::Bear => [0x9A6A44, 0x6F4E37, 0xC79A6B, 0xE2D2B8],
            Self::Pup => [0xD29A55, 0xE6C897, 0x7A5A44, 0xBFB7AD],
            Self::Cat => [0xE08E45, 0x7C7C88, 0x5A5A66, 0xE9DCC6],
        }
    }
}

struct Walker {
    look: u64,
    luck: u64,
    x: f32,
    goal: f32,
    rest: f32,
    walked: f32,
    left: bool,
}

impl Walker {
    fn new(id: &str) -> Self {
        let mut hasher = DefaultHasher::new();
        id.hash(&mut hasher);
        let look = hasher.finish();
        let mut this = Self {
            look,
            luck: look,
            x: 0.,
            goal: 0.,
            rest: 0.,
            walked: 0.,
            left: false,
        };
        this.x = this.roll();
        this.goal = this.roll();
        this
    }

    fn roll(&mut self) -> f32 {
        self.luck = self
            .luck
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.luck >> 40) as f32 / (1 << 24) as f32
    }

    fn walk(&mut self, seconds: f32, width: f32) {
        self.rest -= seconds;
        if self.rests() {
            return;
        }
        let (ahead, step) = ((self.goal - self.x) * width, SPEED * seconds);
        if ahead.abs() <= step {
            self.x = self.goal;
            self.goal = self.roll();
            self.rest = 3. + self.roll() * 11.;
        } else {
            self.left = ahead < 0.;
            self.x += step.copysign(ahead) / width;
            self.walked += step;
        }
    }

    fn rests(&self) -> bool {
        self.rest > 0.
    }
}

pub struct Company {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    walkers: BTreeMap<String, Walker>,
    time: f32,
    width: f32,
    ticking: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl Company {
    pub fn new(desk: Entity<Desk>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = desk.read(cx).hub.clone();
        Self {
            _subscriptions: [
                cx.observe_in(&hub, window, |this, _, window, cx| {
                    if this.ticking.is_none() {
                        this.pace(window, cx);
                    }
                    cx.notify();
                }),
                cx.observe_window_activation(window, |this, window, cx| this.pace(window, cx)),
            ],
            hub,
            desk,
            walkers: BTreeMap::new(),
            time: 0.,
            width: 1.,
            ticking: None,
        }
    }

    fn present(&self, cx: &App) -> BTreeMap<String, LiveSession> {
        let hub = self.hub.read(cx);
        if hub.settings.companions == Companions::Nobody {
            return BTreeMap::new();
        }
        let sight = self.desk.read(cx).sight(hub);
        let live = hub.live.sessions.iter();
        live.filter(|session| !session.headless && sight.has(&session.id, session.cwd.as_deref()))
            .take(MOST)
            .map(|session| (session.id.clone(), session.clone()))
            .collect()
    }

    pub fn is_out(&self, cx: &App) -> bool {
        !self.present(cx).is_empty()
    }

    fn pace(&mut self, window: &Window, cx: &mut Context<Self>) {
        let goes = window.is_window_active() && self.is_out(cx);
        self.ticking = goes.then(|| {
            cx.spawn(async move |this, cx| {
                let mut waited = Duration::ZERO;
                while let Ok(Some(wait)) = this.update(cx, |this, cx| this.step(waited, cx)) {
                    cx.background_executor().timer(wait).await;
                    waited = wait;
                }
            })
        });
    }

    fn step(&mut self, waited: Duration, cx: &mut Context<Self>) -> Option<Duration> {
        let present = self.present(cx);
        if present.is_empty() || cx.reduce_motion() {
            self.ticking = None;
            cx.notify();
            return None;
        }
        let seconds = waited.as_secs_f32();
        self.time += seconds;
        self.walkers.retain(|id, _| present.contains_key(id));
        let mut lively = false;
        for (id, session) in &present {
            let walker = self
                .walkers
                .entry(id.clone())
                .or_insert_with(|| Walker::new(id));
            match session.activity {
                Activity::Working => {
                    walker.walk(seconds, self.width);
                    lively |= !walker.rests();
                }
                Activity::NeedsYou => lively = true,
                _ => {}
            }
        }
        cx.notify();
        Some(if lively { FRAME } else { QUIET_FRAME })
    }

    fn figure(
        &self,
        place: (usize, usize),
        session: LiveSession,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let still = cx.reduce_motion();
        let fresh = Walker::new(&session.id);
        let walker = self.walkers.get(&session.id).unwrap_or(&fresh);
        let (at, of) = place;
        let x = if still {
            (at as f32 + 0.5) / of as f32
        } else {
            walker.x
        };
        let time = if still { 0. } else { self.time };
        let walks = !still && session.activity == Activity::Working && !walker.rests();
        let gait = walks.then_some(walker.walked * STRIDE);
        let (look, left) = (walker.look, walker.left);
        let pet = Pet::of(self.hub.read(cx).settings.companions, look);
        let tones = Tones::of(ink(cx), cx.theme().is_dark());
        let persona = Persona::of(session.agent, session.model.as_deref());
        let mood = Mood::of(session.activity, session.doing.as_deref());
        let says = format!(
            "{}: {}",
            session.title,
            session.activity.label().to_lowercase()
        );
        let id = session.id;
        div()
            .id(SharedString::from(format!("companion-{id}")))
            .absolute()
            .bottom_0()
            .left(px(x * (self.width - FIGURE)))
            .size(px(FIGURE))
            .cursor_pointer()
            .tooltip(move |window, cx| Tooltip::new(says.clone()).build(window, cx))
            .on_click(cx.listener(move |this, _, _, cx| {
                let open = Open::Session(id.clone());
                this.hub.update(cx, |hub, cx| hub.open(open, cx));
            }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| match pet {
                        Some(pet) => {
                            let mut pen = Pen {
                                window,
                                origin: bounds.origin,
                                scale: FIGURE / 100.,
                            };
                            draw(&mut pen, (pet, look), mood, gait, left, time);
                            if left {
                                pen.origin.x -= px(FIGURE * 0.72);
                            }
                            cast::signs(&mut pen, mood, time, tones);
                        }
                        None => {
                            let hop = gait.map_or(0., |gait| gait.sin().abs() * 3.);
                            let origin = bounds.origin - point(px(0.), px(hop));
                            cast::draw(window, origin, FIGURE, persona, mood, time, tones);
                        }
                    },
                )
                .size_full(),
            )
    }
}

fn shaded(color: Hsla, by: f32) -> Hsla {
    Hsla {
        l: (color.l + by).clamp(0., 1.),
        ..color
    }
}

fn draw(
    pen: &mut Pen,
    (pet, look): (Pet, u64),
    mood: Mood,
    gait: Option<f32>,
    left: bool,
    time: f32,
) {
    let at = |x: f32, y: f32| -> At { (if left { 100. - x } else { x }, y) };
    let turned = |turn: f32| if left { -turn } else { turn };
    let fur: Hsla = rgb(pet.furs()[(look >> 8) as usize % 4]).into();
    let scarf: Hsla = rgb(SCARVES[(look >> 16) as usize % SCARVES.len()]).into();
    let (far, pale) = (shaded(fur, -0.1), shaded(fur, 0.16));
    let night: Hsla = rgb(0x1B1B20).into();
    let asleep = matches!(mood, Mood::Dozing | Mood::LeaningBack | Mood::Sipping);
    let calls = mood == Mood::Calling;
    let low = if asleep { 17. } else { 0. };
    let breath = match gait {
        Some(gait) => gait.sin().abs() * -2.,
        None => (time * 1.6).sin() * 0.7,
    };
    let body = 63. + low * 0.9 + breath;
    let (hx, hy) = (75., 41. + low * 1.7 + breath);

    match pet {
        Pet::Bear => pen.dot(at(23., body - 6.), 5.5, far),
        Pet::Pup => {
            let wag = (time * if asleep { 0. } else { 9. }).sin() * 5.;
            pen.bend(
                at(27., body - 4.),
                at(12., body - 8.),
                at(13. + wag, body - 27.),
                6.5,
                far,
            );
        }
        Pet::Cat => {
            let sway = (time * 1.8).sin() * 5.;
            let tip = if asleep {
                at(40., 96.)
            } else {
                at(13. + sway, body - 41.)
            };
            let over = if asleep {
                at(6., 98.)
            } else {
                at(2., body - 6.)
            };
            pen.bend(at(27., body), over, tip, 5.5, far);
        }
    }
    let leg = |pen: &mut Pen, x: f32, phase: f32, color: Hsla| {
        let (swing, lift) = gait.map_or((0., 0.), |gait| {
            let (sin, cos) = (gait + phase).sin_cos();
            (sin * 7., cos.max(0.) * 4.)
        });
        pen.line(&[at(x, body + 6.), at(x + swing, 94. - lift)], 9., color);
    };
    if !asleep {
        leg(pen, 41., PI, far);
        leg(pen, 67., 0., far);
    }
    pen.oval(at(49., body), (28., 17.5), 0., fur);
    if asleep {
        pen.oval(at(70., 94.), (12., 5.), 0., far);
    } else {
        leg(pen, 33., 0., fur);
        if calls {
            let wave = (time * 7.).sin() * 5.;
            pen.bend(
                at(62., body + 2.),
                at(92., body),
                at(97., 38. + wave),
                9.,
                fur,
            );
        } else {
            leg(pen, 59., PI, fur);
        }
    }
    pen.line(&[at(61., hy + 14.), at(82., hy + 17.)], 7., scarf);
    if !asleep {
        pen.line(&[at(63., hy + 16.), at(58., hy + 30.)], 6., scarf);
    }

    match pet {
        Pet::Bear => {
            for x in [hx - 12., hx + 9.] {
                pen.dot(at(x, hy - 14.), 6.5, fur);
                pen.dot(at(x, hy - 14.), 3.2, pale);
            }
        }
        Pet::Cat => {
            for (x, lean) in [(hx - 9., -4.), (hx + 8., 4.)] {
                let ear = [
                    at(x - 7., hy - 9.),
                    at(x + lean, hy - 26.),
                    at(x + 7., hy - 11.),
                ];
                pen.polygon(&ear, fur);
            }
        }
        Pet::Pup => {}
    }
    pen.dot(at(hx, hy), 17., fur);
    let (reach, nose) = match pet {
        Pet::Bear => (9., 3.2),
        Pet::Pup => (12., 3.4),
        Pet::Cat => (7., 2.),
    };
    pen.oval(at(hx + 10., hy + 6.), (reach, 7.), 0., pale);
    pen.dot(at(hx + 9. + reach, hy + 3.), nose, night);
    if pet == Pet::Pup {
        pen.oval(at(hx - 11., hy + 1.), (6.5, 13.), turned(0.22), far);
    }
    if pet == Pet::Cat {
        for y in [4., 8.] {
            pen.line(
                &[at(hx + 12., hy + y), at(hx + 25., hy + y * 1.6 - 3.)],
                1.1,
                night,
            );
        }
    } else if look % 5 < 2 {
        pen.oval(at(hx - 1., hy - 14.), (12.5, 5.5), 0., scarf);
        pen.dot(at(hx - 1., hy - 21.), 4., pale);
    }
    let (ex, ey) = (hx + 4., hy - 3.);
    if asleep {
        pen.bend(
            at(ex - 4., ey),
            at(ex, ey + 4.),
            at(ex + 4., ey),
            2.2,
            night,
        );
    } else if mood == Mood::Broken {
        pen.line(&[at(ex - 3., ey - 3.), at(ex + 3., ey + 3.)], 2.2, night);
        pen.line(&[at(ex - 3., ey + 3.), at(ex + 3., ey - 3.)], 2.2, night);
    } else if cast::blinking(time + (look % 7) as f32) {
        pen.line(&[at(ex - 3., ey), at(ex + 3., ey)], 2.2, night);
    } else {
        pen.dot(at(ex, ey), 2.8, night);
    }
}

impl Render for Company {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        self.width = f32::from(window.viewport_size().width).max(FIGURE * 2.);
        let present = self.present(cx);
        let count = present.len();
        let figures = present
            .into_values()
            .enumerate()
            .map(|(at, session)| self.figure((at, count), session, cx).into_any_element())
            .collect::<Vec<_>>();
        div()
            .relative()
            .w_full()
            .h(px(STRIP))
            .overflow_hidden()
            .bg(ink.surface)
            .border_t_1()
            .border_color(ink.outline)
            .children(figures)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn a_companion_walks_rests_and_stays_on_the_strip() {
        let mut walker = Walker::new("a");
        let (mut walked, mut rested) = (0, 0);
        for _ in 0..20_000 {
            walker.walk(0.07, 900.);
            assert!((0. ..=1.).contains(&walker.x));
            if walker.rests() {
                rested += 1;
            } else {
                walked += 1;
            }
        }
        assert!(walked > 2_000 && rested > 2_000);
    }

    #[test]
    fn a_session_keeps_its_companion() {
        let look = |id: &str| Walker::new(id).look;
        assert_eq!(look("a"), look("a"));
        assert_ne!(look("a"), look("b"));
        assert_eq!(Pet::of(Companions::Cats, look("a")), Some(Pet::Cat));
        assert!(Pet::of(Companions::Mixed, look("a")).is_some());
        assert_eq!(Pet::of(Companions::Characters, look("a")), None);
    }
}
