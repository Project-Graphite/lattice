use super::super::cast::{self, Persona, Tones};
use super::super::motion::glide;
use super::super::parts::{button, headline, one_line, quiet};
use super::*;
use crate::seats::Mood;
use crate::settings::ShowPill;
use crate::theme::corner;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::{ActiveTheme, ElementExt};
use std::cell::Cell;
use std::rc::Rc;

const WIDTH: f32 = 350.;
const HALF: f32 = 100.;
const GAP: f32 = 14.;
const EDGE: f32 = 8.;
const GUIDE: f32 = 50.;
const TALLEST_BUTTON: f32 = 60.;

type Keys = &'static [(&'static dyn Action, &'static str)];

pub(super) struct Stop {
    spot: &'static str,
    title: &'static str,
    about: &'static str,
    keys: Keys,
    mood: Mood,
}

const STOPS: [Stop; 5] = [
    Stop {
        spot: "sessions",
        title: "All your agents in one list",
        about: "See every running and finished session, wherever you started it. An amber mark means it needs you.",
        keys: &[(&ShowSessions, "Sessions")],
        mood: Mood::Calling,
    },
    Stop {
        spot: "new-tab",
        title: "Start something new",
        about: "Pick an agent, terminal or web page. Agents open in a terminal, with an easier-to-read conversation view.",
        keys: &[
            (&NewSession, "New tab"),
            (&TurnSession, "Terminal or conversation"),
        ],
        mood: Mood::Typing,
    },
    Stop {
        spot: "git",
        title: "Review changes",
        about: "Look through the changes, commit them and open pull requests without leaving Lattice.",
        keys: &[(&ShowGit, "Git")],
        mood: Mood::Scribbling,
    },
    Stop {
        spot: "overview",
        title: "See who needs you",
        about: "The overview shows everything waiting for you. While you use another program, a small pill tells you when an agent needs you.",
        keys: &[],
        mood: Mood::Sipping,
    },
    Stop {
        spot: "",
        title: "Find anything",
        about: "Tabs, sessions, files and actions are one search away. Type \u{201c}tour\u{201d} to view again.",
        keys: &[(&Search, "Search")],
        mood: Mood::LeaningBack,
    },
];

pub(super) struct Tour {
    stops: Vec<Stop>,
    at: usize,
    target: Rc<Cell<Option<Bounds<Pixels>>>>,
    docks: Docks,
    focus: FocusHandle,
}

impl Tour {
    fn stop(&self) -> &Stop {
        &self.stops[self.at]
    }
}

fn beside(target: Option<Bounds<Pixels>>, room: f32) -> (f32, f32) {
    let Some(target) = target else {
        return ((room - WIDTH) / 2., 90.);
    };
    let [left, right, top, bottom] =
        [target.left(), target.right(), target.top(), target.bottom()].map(f32::from);
    let (left, top) = if bottom - top <= TALLEST_BUTTON {
        (left, bottom + GAP)
    } else if right + GAP + WIDTH <= room {
        (right + GAP, (top + bottom) / 2. - HALF)
    } else if left >= EDGE + WIDTH + GAP {
        (left - GAP - WIDTH, (top + bottom) / 2. - HALF)
    } else if top >= EDGE + 2. * HALF + GAP {
        ((left + right - WIDTH) / 2., top - GAP - 2. * HALF)
    } else {
        (room - EDGE - WIDTH, (top + bottom) / 2. - HALF)
    };
    (left.max(EDGE), top)
}

impl Workspace {
    pub(super) fn first_tour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.hub.read(cx).state.toured == Some(false) && self.active().is_none() {
            self.take_tour(window, cx);
        } else {
            self.offers_tour = true;
            cx.notify();
        }
    }

    pub(super) fn see_tour(&self, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            hub.state.toured = Some(true);
            hub.save_state(cx);
            cx.notify();
        });
    }

    pub(super) fn tour_offer(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let hub = self.hub.read(cx);
        let is_quiet = self.offers_tour && self.tour.is_none() && !hub.update.shown;
        if !is_quiet || hub.state.toured == Some(true) || window.has_active_dialog(cx) {
            return None;
        }
        let ink = ink(cx);
        Some(
            h_flex()
                .h(px(38.))
                .flex_shrink_0()
                .px_3()
                .gap_3()
                .bg(ink.raised)
                .border_t_1()
                .border_color(ink.outline_strong)
                .text_size(px(12.5))
                .child(icon(IconName::Sparkles, 14.))
                .child(one_line("Take a short tour of Lattice"))
                .child(
                    button("no-tour", "No thanks")
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| this.see_tour(cx))),
                )
                .child(
                    button("show-tour", "Show me")
                        .on_click(cx.listener(|this, _, window, cx| this.take_tour(window, cx))),
                ),
        )
    }

    pub(super) fn take_tour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        self.end_tour(window, cx);
        self.see_tour(cx);
        let hub = self.hub.read(cx);
        let panels = self.offered(hub.panels(), cx);
        let has_pill = hub.on("beacon") && hub.settings.pill != ShowPill::Never;
        let stops = STOPS.into_iter().filter(|stop| match stop.spot {
            "sessions" | "git" => panels.iter().any(|panel| panel.key == stop.spot),
            "overview" => has_pill,
            _ => true,
        });
        let focus = cx.focus_handle();
        if self.active().is_none() {
            window.focus(&focus, cx);
        }
        self.tour = Some(Tour {
            stops: stops.collect(),
            at: 0,
            target: Rc::default(),
            docks: self.docks.clone(),
            focus,
        });
        self.reach_stop(window, cx);
    }

    fn reach_stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tour) = &self.tour else {
            return;
        };
        let spot = tour.stop().spot;
        if spot.is_empty() {
            tour.target.set(None);
        }
        if Panel::from_key(spot).is_some() {
            self.show_key(&spot.into(), window, cx);
        }
        self.settle(window, cx);
        cx.notify();
    }

    fn next_stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &mut self.tour {
            Some(tour) if tour.at + 1 < tour.stops.len() => tour.at += 1,
            _ => return self.end_tour(window, cx),
        }
        self.reach_stop(window, cx);
    }

    pub(super) fn end_tour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tour) = self.tour.take() else {
            return;
        };
        for area in Area::SHOWN {
            let (before, now) = (tour.docks.at(area), self.docks.at_mut(area));
            (now.open, now.shows) = (before.open, before.shows.clone());
        }
        if tour.focus.contains_focused(window, cx) {
            self.focus_active(window, cx);
        }
        self.rearranged(window, cx);
    }

    pub(super) fn pointed_at<E: ParentElement>(
        &self,
        spot: &str,
        element: E,
        cx: &Context<Self>,
    ) -> E {
        let Some(tour) = self.tour.as_ref().filter(|tour| tour.stop().spot == spot) else {
            return element;
        };
        let (target, this) = (tour.target.clone(), cx.entity_id());
        element.on_prepaint(move |bounds, _, cx| {
            if target.replace(Some(bounds)) != Some(bounds) {
                cx.defer(move |cx| cx.notify(this));
            }
        })
    }

    pub(super) fn tour_ring(&self, window: &Window, cx: &Context<Self>) -> Option<Deferred> {
        let tour = self.tour.as_ref()?;
        let spot = tour.stop().spot;
        let target = tour.target.get()?;
        if Panel::from_key(spot).is_some() && !self.shows(spot, window, cx) {
            return None;
        }
        let ring = div()
            .w(target.size.width)
            .h(target.size.height)
            .rounded(corner(8.))
            .border_2()
            .border_color(ink(cx).mark);
        let ring = fade(("tour-ring", tour.at), ring);
        Some(deferred(anchored().position(target.origin).child(ring)))
    }

    pub(super) fn tour_card(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Deferred> {
        let tour = self.tour.as_ref()?;
        let (ink, stop) = (ink(cx), tour.stop());
        let (left, top) = beside(tour.target.get(), window.viewport_size().width.into());
        let place = point(
            glide("tour-left", left, true, window, cx),
            glide("tour-top", top, true, window, cx),
        );
        let away = place - tour.target.get().map_or(place, |target| target.center());
        let glance = (
            (-f32::from(away.x) / 60.).clamp(-3.2, 3.2),
            (-f32::from(away.y) / 60.).clamp(-3.2, 3.2),
        );
        let act = cast::Act {
            glance,
            ..cast::Act::of(
                Persona::of(self.hub.read(cx).agents().next(), None),
                stop.mood,
                0.,
            )
        };
        let tones = Tones::of(ink, cx.theme().is_dark());
        let guide = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| cast::perform(window, bounds.origin, GUIDE, act, tones),
        );
        let bound = stop.keys.iter().filter_map(|(action, what)| {
            let keys = Kbd::binding_for_action(*action, Some("Workspace"), window)?;
            Some((keys, *what))
        });
        let hub = self.hub.read(cx);
        let everywhere = hub.settings.shortcut.as_deref();
        let everywhere = everywhere
            .filter(|_| stop.spot == "overview" && hub.shortcut_problem.is_none())
            .and_then(|keys| Keystroke::parse_with_os(keys, OperatingSystem::Windows).ok())
            .map(|keys| (Kbd::new(keys), "Open the pill"));
        let keys = bound.chain(everywhere).map(|(keys, what)| {
            h_flex()
                .gap_2()
                .child(keys)
                .child(quiet(12., what, cx))
                .into_any_element()
        });
        let keys = keys.collect::<Vec<_>>();
        let is_last = tour.at + 1 == tour.stops.len();
        let count = format!("{} of {}", tour.at + 1, tour.stops.len());
        let card =
            v_flex()
                .id("tour")
                .role(Role::Dialog)
                .aria_label(stop.title)
                .track_focus(&tour.focus)
                .occlude()
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    let is_own = this
                        .tour
                        .as_ref()
                        .is_some_and(|tour| tour.focus.is_focused(window));
                    match event.keystroke.key.as_str() {
                        "escape" => this.end_tour(window, cx),
                        "enter" | "right" if is_own => this.next_stop(window, cx),
                        _ => return,
                    }
                    cx.stop_propagation();
                }))
                .w(px(WIDTH))
                .p_4()
                .gap_3()
                .bg(cx.theme().popover)
                .border_1()
                .border_color(ink.outline_strong)
                .rounded(corner(12.))
                .shadow_lg()
                .child(
                    h_flex()
                        .items_start()
                        .gap_3()
                        .child(guide.size(px(GUIDE)).flex_shrink_0())
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(headline(15., stop.title))
                                .child(quiet(13., stop.about, cx)),
                        ),
                )
                .when(!keys.is_empty(), |card| {
                    card.child(h_flex().flex_wrap().gap_x_4().gap_y_1().children(keys))
                })
                .child(
                    h_flex()
                        .gap_2()
                        .child(quiet(12., count, cx))
                        .child(div().flex_1())
                        .when(!is_last, |foot| {
                            foot.child(button("skip-tour", "Skip").ghost().on_click(
                                cx.listener(|this, _, window, cx| this.end_tour(window, cx)),
                            ))
                        })
                        .child(
                            button("next-stop", if is_last { "Done" } else { "Next" })
                                .primary()
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.next_stop(window, cx)),
                                ),
                        ),
                );
        Some(deferred(
            anchored()
                .position(place)
                .snap_to_window_with_margin(px(EDGE))
                .child(fade("tour-card", card)),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::super::beside::tests::started;
    use super::super::spaces::tests::{Rig, shut};
    use super::*;
    use crate::settings::State;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::prelude::v1::test;

    fn spot(workspace: &Entity<Workspace>, cx: &VisualTestContext) -> Option<&'static str> {
        workspace.read_with(cx, |this, _| Some(this.tour.as_ref()?.stop().spot))
    }

    #[gpui_kit::test]
    fn the_tour_follows_the_first_setup_once(cx: &mut TestAppContext) {
        let rig = Rig::new("tour-first", cx);
        let (workspace, mut window) = rig.open(State::default(), cx);
        workspace.update_in(&mut window, |this, window, cx| {
            this.hub.update(cx, |hub, _| {
                hub.programs = [const { None }; 3];
                hub.installed.clear();
            });
            this.greet(window, cx);
        });
        window.run_until_parked();
        assert_eq!(spot(&workspace, &window), None);
        window.simulate_keystrokes("escape");
        window.run_until_parked();
        assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
        assert_eq!(spot(&workspace, &window), Some("sessions"));
        window.simulate_keystrokes("escape");
        assert_eq!(spot(&workspace, &window), None);
        window.dispatch_action(SetUpAgents);
        window.run_until_parked();
        window.simulate_keystrokes("escape");
        window.run_until_parked();
        assert_eq!(spot(&workspace, &window), None);
        drop(workspace);
        shut(&mut window);
        rig.remove();
    }

    #[gpui_kit::test]
    fn the_tour_points_at_each_part_and_puts_the_panels_back(cx: &mut TestAppContext) {
        let rig = Rig::new("tour-stops", cx);
        let (workspace, mut window) = rig.open(started(&rig), cx);
        workspace.update_in(&mut window, |this, window, cx| {
            assert_eq!(this.hub.read(cx).state.toured, None);
            this.first_tour(window, cx);
            assert!(this.tour.is_none());
            this.show_panel(Panel::Files, window, cx);
        });
        window.dispatch_action(TakeTour);
        for stop in STOPS {
            window.run_until_parked();
            assert_eq!(spot(&workspace, &window), Some(stop.spot));
            workspace.update_in(&mut window, |this, window, cx| {
                let target = this.tour.as_ref().unwrap().target.get();
                assert_eq!(target.is_some(), !stop.spot.is_empty(), "{}", stop.title);
                if Panel::from_key(stop.spot).is_some() {
                    assert!(this.shows(stop.spot, window, cx));
                }
                this.next_stop(window, cx);
            });
        }
        workspace.update_in(&mut window, |this, window, cx| {
            assert!(this.tour.is_none());
            assert!(this.shows(Panel::Files.key(), window, cx));
        });
        drop(workspace);
        shut(&mut window);
        rig.remove();
    }

    #[test]
    fn the_card_stands_next_to_what_it_points_at() {
        let target = |x, y, w, h| Some(Bounds::new(point(px(x), px(y)), size(px(w), px(h))));
        assert_eq!(beside(None, 1_350.), (500., 90.));
        assert_eq!(beside(target(60., 0., 28., 40.), 1_350.), (60., 54.));
        assert_eq!(beside(target(0., 0., 44., 36.), 1_350.), (8., 50.));
        assert_eq!(beside(target(44., 40., 300., 700.), 1_350.), (358., 290.));
        assert_eq!(
            beside(target(1_050., 40., 300., 700.), 1_350.),
            (686., 290.)
        );
        assert_eq!(
            beside(target(44., 1_350., 1_036., 456.), 1_080.),
            (387., 1_136.)
        );
    }
}
