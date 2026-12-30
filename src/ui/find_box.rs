use super::motion::fade;
use super::tool;
use crate::theme::{corner, ink};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Escape, Input, InputState};
use gpui_kit::component::{Disableable, ElementExt, Selectable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;

pub const TOP: Pixels = px(8.);
pub const CLEAR: Pixels = px(8.);
const LEFT: Pixels = px(8.);
const RIGHT: Pixels = px(18.);
const BUTTON: f32 = 20.;
const SWITCH: f32 = 22.;
const GAP: f32 = 2.;
const EDGE: f32 = 12.;
const COUNT: f32 = 84.;
const LEAST: f32 = 110.;
const MOST: f32 = 210.;

pub type Placed = Rc<Cell<Bounds<Pixels>>>;

type Act = Box<dyn Fn(&mut Window, &mut App)>;
type Close = Rc<dyn Fn(&mut Window, &mut App)>;
type Place = Box<dyn Fn(Bounds<Pixels>, &mut App)>;

pub fn does<T: 'static>(
    cx: &Context<T>,
    act: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let this = cx.weak_entity();
    move |window, cx| {
        this.update(cx, |this, cx| act(this, window, cx)).ok();
    }
}

pub fn tally(at: usize, count: usize, most: usize) -> String {
    match count {
        0 => "No matches".to_owned(),
        _ if count == most => format!("{} of {count}+", at + 1),
        _ => format!("{} of {count}", at + 1),
    }
}

struct Switch {
    glyph: IconName,
    tip: &'static str,
    on: bool,
    act: Act,
}

struct Replacing {
    input: Option<Entity<InputState>>,
    fold: Act,
    one: Act,
    all: Act,
}

struct Steps {
    tips: [&'static str; 2],
    can: bool,
    back: Act,
    on: Act,
}

#[derive(IntoElement)]
pub struct FindBox {
    query: Entity<InputState>,
    close: Close,
    switches: Vec<Switch>,
    told: Option<(String, bool)>,
    steps: Option<Steps>,
    within: Option<Switch>,
    replacing: Option<Replacing>,
    below: Pixels,
    beside: Pixels,
    placed: Option<Place>,
}

struct Parts {
    switches: Vec<bool>,
    is_told: bool,
    steps: bool,
    within: Option<bool>,
    replacing: Option<bool>,
}

#[derive(Debug, PartialEq)]
struct Fit {
    switches: bool,
    within: bool,
    told: bool,
    steps: bool,
    query: f32,
}

fn fit(room: f32, parts: &Parts) -> Fit {
    let mut fit = Fit {
        switches: true,
        within: true,
        told: true,
        steps: true,
        query: 0.,
    };
    let mut drops: [fn(&mut Fit); 4] = [
        |fit| fit.within = false,
        |fit| fit.switches = false,
        |fit| fit.told = false,
        |fit| fit.steps = false,
    ];
    let mut drops = drops.iter_mut();
    loop {
        let switches = parts.switches.iter();
        let switches = switches.filter(|on| fit.switches || **on).count() as f32 * SWITCH;
        let after = 1
            + 2 * usize::from(parts.steps && fit.steps)
            + usize::from(parts.within.is_some_and(|on| on || fit.within));
        let after = after.max(if parts.replacing == Some(true) { 2 } else { 1 });
        let buttons = (after + usize::from(parts.replacing.is_some())) as f32 * (BUTTON + GAP);
        let told = if parts.is_told && fit.told {
            COUNT + GAP
        } else {
            0.
        };
        let rest = room - EDGE - buttons - told;
        let drop = drops.next().filter(|_| rest < LEAST + switches);
        match drop {
            Some(drop) => drop(&mut fit),
            None => {
                fit.query = rest.clamp(0., MOST + switches);
                return fit;
            }
        }
    }
}

impl FindBox {
    pub fn new(
        query: &Entity<InputState>,
        close: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            query: query.clone(),
            close: Rc::new(close),
            switches: Vec::new(),
            told: None,
            steps: None,
            within: None,
            replacing: None,
            below: TOP,
            beside: px(0.),
            placed: None,
        }
    }

    pub fn switch(
        mut self,
        glyph: IconName,
        tip: &'static str,
        on: bool,
        act: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.switches.push(Switch {
            glyph,
            tip,
            on,
            act: Box::new(act),
        });
        self
    }

    pub fn told(mut self, told: impl Into<String>, is_problem: bool) -> Self {
        self.told = Some((told.into(), is_problem));
        self
    }

    pub fn steps(
        mut self,
        tips: [&'static str; 2],
        can: bool,
        back: impl Fn(&mut Window, &mut App) + 'static,
        on: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.steps = Some(Steps {
            tips,
            can,
            back: Box::new(back),
            on: Box::new(on),
        });
        self
    }

    pub fn within(
        mut self,
        glyph: IconName,
        tip: &'static str,
        on: bool,
        act: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.within = Some(Switch {
            glyph,
            tip,
            on,
            act: Box::new(act),
        });
        self
    }

    pub fn replacing(
        mut self,
        input: Option<&Entity<InputState>>,
        fold: impl Fn(&mut Window, &mut App) + 'static,
        one: impl Fn(&mut Window, &mut App) + 'static,
        all: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.replacing = Some(Replacing {
            input: input.cloned(),
            fold: Box::new(fold),
            one: Box::new(one),
            all: Box::new(all),
        });
        self
    }

    pub fn below(mut self, below: Pixels) -> Self {
        self.below = TOP + below;
        self
    }

    pub fn beside(mut self, beside: Pixels) -> Self {
        self.beside = beside;
        self
    }

    pub fn placed(mut self, placed: impl Fn(Bounds<Pixels>, &mut App) + 'static) -> Self {
        self.placed = Some(Box::new(placed));
        self
    }
}

impl RenderOnce for FindBox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ink = ink(cx);
        let measured = window.use_keyed_state("find-box", cx, |_, _| None::<f32>);
        let room = *measured.read(cx);
        let is_measured = room.is_some();
        let input_of = |replacing: &Replacing| replacing.input.clone();
        let fit = fit(
            room.unwrap_or(f32::MAX),
            &Parts {
                switches: self.switches.iter().map(|switch| switch.on).collect(),
                is_told: self.told.is_some(),
                steps: self.steps.is_some(),
                within: self.within.as_ref().map(|switch| switch.on),
                replacing: self
                    .replacing
                    .as_ref()
                    .map(|replacing| replacing.input.is_some()),
            },
        );
        let query = px(fit.query);
        let replacement = self.replacing.as_ref().and_then(input_of);
        let button = |id: &'static str, glyph, tip, act: Act| {
            tool(id, glyph, tip).on_click(move |_, window, cx| act(window, cx))
        };
        let mut fold = None;
        let mut replace = None;
        if let Some(replacing) = self.replacing {
            let (glyph, tip) = match replacement {
                Some(_) => (IconName::ChevronDown, "Hide replace"),
                None => (IconName::ChevronRight, "Replace"),
            };
            fold = Some(button("find-fold", glyph, tip, replacing.fold));
            replace = replacement.map(|input| {
                h_flex()
                    .gap(px(GAP))
                    .pl(px(BUTTON + GAP))
                    .child(
                        div()
                            .flex_shrink_0()
                            .w(query)
                            .child(Input::new(&input).small().text_size(px(12.))),
                    )
                    .child(button(
                        "replace-one",
                        IconName::Replace,
                        "Replace",
                        replacing.one,
                    ))
                    .child(button(
                        "replace-every",
                        IconName::ReplaceAll,
                        "Replace all",
                        replacing.all,
                    ))
            });
        }
        let lit = |on, button: Button| {
            let ring = if on { ink.mark } else { transparent_black() };
            div()
                .border_1()
                .border_color(ring)
                .rounded(corner(5.))
                .child(button.selected(on))
        };
        let switches = self
            .switches
            .into_iter()
            .filter(|switch| fit.switches || switch.on)
            .map(|switch| {
                lit(
                    switch.on,
                    button(switch.tip, switch.glyph, switch.tip, switch.act),
                )
            })
            .collect::<Vec<_>>();
        let input = Input::new(&self.query)
            .small()
            .text_size(px(12.))
            .when(!switches.is_empty(), |this| {
                this.pr(px(2.)).suffix(h_flex().children(switches))
            });
        let escape = self.close.clone();
        let close = self.close;
        let placed = self.placed.filter(|_| is_measured);
        let find = h_flex()
            .gap(px(GAP))
            .children(fold)
            .child(div().flex_shrink_0().w(query).child(input))
            .children(self.told.filter(|_| fit.told).map(|(told, is_problem)| {
                div()
                    .min_w(px(COUNT))
                    .px_1()
                    .truncate()
                    .text_color(if is_problem { ink.warning } else { ink.muted })
                    .child(told)
            }))
            .children(self.steps.filter(|_| fit.steps).map(|steps| {
                let [back, on] = steps.tips;
                h_flex()
                    .gap(px(GAP))
                    .child(
                        button("previous-match", IconName::ArrowUp, back, steps.back)
                            .disabled(!steps.can),
                    )
                    .child(
                        button("next-match", IconName::ArrowDown, on, steps.on)
                            .disabled(!steps.can),
                    )
            }))
            .children(
                self.within
                    .filter(|switch| switch.on || fit.within)
                    .map(|switch| {
                        lit(
                            switch.on,
                            button("find-within", switch.glyph, switch.tip, switch.act),
                        )
                    }),
            )
            .child(
                tool("find-close", IconName::Close, "Close. Esc")
                    .on_click(move |_, window, cx| close(window, cx)),
            );
        h_flex()
            .absolute()
            .top(self.below)
            .left(LEFT)
            .right(RIGHT + self.beside)
            .justify_end()
            .on_prepaint(move |bounds, window, cx| {
                let now = Some(f32::from(bounds.size.width));
                if now != room {
                    window.defer(cx, move |_, cx| {
                        measured.update(cx, |width, cx| {
                            *width = now;
                            cx.notify();
                        });
                    });
                }
            })
            .child(fade(
                "find-in",
                v_flex()
                    .when(!is_measured, Styled::invisible)
                    .occlude()
                    .cursor_default()
                    .max_w_full()
                    .p_1()
                    .gap_1()
                    .rounded(corner(8.))
                    .border_1()
                    .border_color(ink.outline_strong)
                    .bg(ink.overlay)
                    .shadow_md()
                    .text_size(px(12.))
                    .text_color(ink.text)
                    .on_action(move |_: &Escape, window, cx| escape(window, cx))
                    .when_some(placed, |this, placed| {
                        this.on_prepaint(move |bounds, _, cx| placed(bounds.dilate(px(1.)), cx))
                    })
                    .child(find)
                    .children(replace),
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    fn parts() -> Parts {
        Parts {
            switches: vec![false; 3],
            is_told: true,
            steps: true,
            within: Some(false),
            replacing: Some(false),
        }
    }

    #[test]
    fn a_narrow_pane_drops_the_less_important_parts_first() {
        let shown = |room| {
            let fit = fit(room, &parts());
            [fit.within, fit.switches, fit.told, fit.steps]
        };
        assert_eq!(shown(700.), [true; 4]);
        assert_eq!(shown(370.), [false, true, true, true]);
        assert_eq!(shown(300.), [false, false, true, true]);
        assert_eq!(shown(220.), [false, false, false, true]);
        assert_eq!(shown(170.), [false; 4]);
    }

    #[test]
    fn the_box_never_grows_past_its_pane_and_a_switch_that_is_on_stays() {
        for room in 80..900 {
            let room = room as f32;
            let fit = fit(room, &parts());
            let buttons =
                2. + f32::from(u8::from(fit.within)) + 2. * f32::from(u8::from(fit.steps));
            let told = f32::from(u8::from(fit.told)) * (COUNT + GAP);
            assert!(
                EDGE + fit.query + told + buttons * (BUTTON + GAP) <= room,
                "{room}"
            );
        }
        let on = Parts {
            switches: vec![false, true, false],
            ..parts()
        };
        assert_eq!(
            fit(240., &on).query,
            240. - EDGE - 4. * (BUTTON + GAP),
            "the input keeps room for the switch that is on"
        );
    }

    #[test]
    fn the_count_says_when_there_are_more() {
        assert_eq!(tally(0, 0, 9), "No matches");
        assert_eq!(tally(2, 5, 9), "3 of 5");
        assert_eq!(tally(0, 9, 9), "1 of 9+");
    }
}
