use super::controls::{tick, ticks};
use super::preferences::wanted;
use super::{Hub, Setting, segments, setting, settings_section};
use crate::autostart::Start;
use crate::beacon::Source;
use crate::settings::{AlertsFrom, PillOpens, PillPlace, PillSize, Settings, ShowPill};
use crate::shortcut;
use crate::theme::ink;
use gpui_kit::component::button::{Button, ButtonVariants, Toggle};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
#[cfg(windows)]
use graphite_notifications::{Place, Settings as CardSettings};

#[cfg(windows)]
const CARD_PLACES: [Place; 6] = [
    Place::TopStart,
    Place::Top,
    Place::TopEnd,
    Place::BottomStart,
    Place::Bottom,
    Place::BottomEnd,
];

pub struct AlertSettings {
    hub: Entity<Hub>,
    recording: bool,
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl AlertSettings {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        Self {
            _subscriptions: [
                cx.observe(&hub, |_, _, cx| cx.notify()),
                cx.on_blur(&focus, window, |this, _, cx| this.record(false, cx)),
            ],
            hub,
            recording: false,
            focus,
        }
    }

    fn keep(&mut self, change: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        self.hub
            .update(cx, |hub, cx| hub.change_settings(change, cx));
    }

    fn record(&mut self, recording: bool, cx: &mut Context<Self>) {
        if self.recording != recording {
            self.recording = recording;
            self.hub.update(cx, |hub, cx| {
                hub.shortcut_paused = recording;
                cx.notify();
            });
        }
    }

    fn typed(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.recording {
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
        let keys = event.keystroke.unparse(OperatingSystem::Windows);
        if keys == "escape" {
            self.record(false, cx);
        } else if shortcut::parse(&keys).is_some() {
            self.keep(|settings| settings.shortcut = Some(keys), cx);
            self.record(false, cx);
        }
    }

    fn choice<T: Copy + PartialEq + 'static>(
        &self,
        options: &[(&'static str, T)],
        now: T,
        set: fn(&mut Settings, T),
        cx: &mut Context<Self>,
    ) -> Div {
        let hub = self.hub.clone();
        segments(options, now, cx, move |picked, cx| {
            hub.update(cx, |hub, cx| {
                hub.change_settings(|settings| set(settings, picked), cx);
            });
        })
    }

    fn tick(&self, name: &'static str, on: bool, set: fn(&mut Settings, bool), cx: &App) -> Toggle {
        let hub = self.hub.clone();
        tick(name, on, cx, move |on, cx| {
            hub.update(cx, |hub, cx| {
                hub.change_settings(|settings| set(settings, on), cx);
            });
        })
    }

    fn spots(
        &self,
        id: &'static str,
        here: Option<usize>,
        (long, high, round): (f32, f32, f32),
        cx: &mut Context<Self>,
        pick: fn(&mut Self, usize, &mut Context<Self>),
    ) -> Stateful<Div> {
        let ink = ink(cx);
        let row = |places: std::ops::Range<usize>| {
            h_flex().justify_between().children(places.map(|index| {
                let (name, here) = (PillPlace::ON_SCREEN[index].0, here == Some(index));
                h_flex()
                    .id(name)
                    .group("place")
                    .w(px(74.))
                    .h(px(26.))
                    .justify_center()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(transparent_black())
                    .cursor_pointer()
                    .role(Role::RadioButton)
                    .aria_label(name)
                    .aria_selected(here)
                    .tab_index(0)
                    .focus_visible(|style| style.border_color(ink.muted))
                    .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
                    .child(
                        h_flex()
                            .w(px(long))
                            .h(px(high))
                            .rounded(px(round))
                            .border_1()
                            .map(|this| {
                                if here {
                                    this.px_1p5()
                                        .gap_1()
                                        .bg(ink.overlay)
                                        .border_color(ink.muted)
                                        .child(
                                            div()
                                                .size(px(high / 3.))
                                                .rounded_full()
                                                .bg(ink.warning),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .h(px(high / 5.))
                                                .rounded_full()
                                                .bg(ink.text),
                                        )
                                } else {
                                    this.border_dashed()
                                        .border_color(ink.muted.opacity(0.6))
                                        .group_hover("place", |style| style.border_color(ink.text))
                                }
                            }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| pick(this, index, cx)))
            }))
        };
        let (top, bottom) = (row(0..3), row(3..6));
        v_flex()
            .id(id)
            .w(px(256.))
            .h(px(148.))
            .p_1()
            .justify_between()
            .rounded(px(8.))
            .border_1()
            .border_color(ink.outline_strong)
            .bg(ink.surface)
            .child(top)
            .child(bottom)
    }

    fn place(&self, settings: &Settings, cx: &mut Context<Self>) -> Setting {
        let ink = ink(cx);
        let dragged = self.hub.read(cx).state.pill.is_some();
        let now = match settings.pill_place {
            PillPlace::WhereDragged if !dragged => PillPlace::BottomRight,
            place => place,
        };
        let here = PillPlace::ON_SCREEN
            .iter()
            .position(|(_, place)| *place == now);
        let name = here.map_or("Where you dragged it", |index| {
            PillPlace::ON_SCREEN[index].0
        });
        let look = match settings.pill_size {
            PillSize::Small => (46., 12., 6.),
            PillSize::Medium => (56., 15., 7.5),
            PillSize::Large => (66., 18., 9.),
        };
        setting("Its place")
            .items_start()
            .child(
                self.spots("pill places", here, look, cx, |this, index, cx| {
                    this.keep(
                        |settings| settings.pill_place = PillPlace::ON_SCREEN[index].1,
                        cx,
                    );
                }),
            )
            .child(
                v_flex().flex_1().min_w_0().gap_1().child(name).child(
                    div()
                        .text_size(px(12.5))
                        .text_color(ink.muted)
                        .child("Click a place, or drag the pill itself anywhere on any screen."),
                ),
            )
    }

    #[cfg(windows)]
    fn share(&self, change: impl FnOnce(&mut CardSettings), cx: &mut Context<Self>) {
        let changed = CardSettings::change(change);
        self.hub.update(cx, |hub, cx| {
            if let Err(error) = changed {
                hub.fail(format!("Could not save the settings: {error}"), cx);
            }
            cx.notify();
        });
    }

    #[cfg(windows)]
    fn cards(&self, cx: &mut Context<Self>) -> [Setting; 2] {
        let ink = ink(cx);
        let settings = CardSettings::load();
        let mut home = settings.clone();
        home.move_to(settings.place);
        let here = (home == settings)
            .then(|| {
                CARD_PLACES
                    .iter()
                    .position(|place| *place == settings.place)
            })
            .flatten();
        let weak = cx.weak_entity();
        let games = weak.clone();
        [
            setting("They show")
                .items_start()
                .child(self.spots(
                    "card places",
                    here,
                    (52., 18., 4.),
                    cx,
                    |this, index, cx| {
                        this.share(|settings| settings.move_to(CARD_PLACES[index]), cx);
                        graphite_notifications::example();
                    },
                ))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(here.map_or("Where you dragged them", |index| {
                            PillPlace::ON_SCREEN[index].0
                        }))
                        .child(div().text_size(px(12.5)).text_color(ink.muted).child(
                            "Click a place, or drag a notification anywhere on any screen. Beacon, Duet and Slate show theirs in the same place.",
                        ))
                        .child(tick(
                            "Over full-screen games and videos",
                            settings.games,
                            cx,
                            move |on, cx| {
                                games
                                    .update(cx, |this, cx| {
                                        this.share(|settings| settings.games = on, cx);
                                    })
                                    .ok();
                            },
                        )),
                ),
            setting("They stay at least")
                .child(segments(
                    &[("2 s", 2), ("4 s", 4), ("8 s", 8), ("15 s", 15)],
                    settings.seconds,
                    cx,
                    move |seconds, cx| {
                        weak.update(cx, |this, cx| {
                            this.share(|settings| settings.seconds = seconds, cx);
                        })
                        .ok();
                    },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.5))
                        .text_color(ink.muted)
                        .child("Longer when there is more to read, and a permission request until you answer it"),
                ),
        ]
    }

    #[cfg(target_os = "linux")]
    fn cards(&self, _: &mut Context<Self>) -> [Setting; 0] {
        []
    }

    fn shortcut(&self, settings: &Settings, cx: &mut Context<Self>) -> Setting {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let about = match &hub.shortcut_problem {
            Some(problem) => problem.clone(),
            None if hub.live.source == Source::Files && !hub.live.alerts() => {
                "Works once an agent is connected".to_owned()
            }
            None if hub.live.app_open => "The Beacon app has it while it is open".to_owned(),
            None => "Shows what waits for you, from any program".to_owned(),
        };
        let keys = settings
            .shortcut
            .as_deref()
            .and_then(|keys| Keystroke::parse_with_os(keys, OperatingSystem::Windows).ok());
        setting("Shortcut everywhere")
            .child(
                h_flex()
                    .id("shortcut")
                    .track_focus(&self.focus)
                    .h(px(30.))
                    .px_3()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if self.recording {
                        ink.text
                    } else {
                        ink.outline_strong
                    })
                    .cursor_pointer()
                    .map(|this| match keys.filter(|_| !self.recording) {
                        Some(keys) => this.child(Kbd::new(keys)),
                        None if self.recording => this.child("Press the keys"),
                        None => this.text_color(ink.muted).child("None"),
                    })
                    .on_key_down(cx.listener(Self::typed))
                    .on_click(cx.listener(|this, _, window, cx| {
                        window.focus(&this.focus, cx);
                        this.record(true, cx);
                    })),
            )
            .when(settings.shortcut.is_some(), |this| {
                this.child(
                    Button::new("no-shortcut")
                        .ghost()
                        .small()
                        .label("Turn it off")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.keep(|settings| settings.shortcut = None, cx);
                        })),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(12.5))
                    .text_color(ink.muted)
                    .child(about),
            )
    }
}

impl Render for AlertSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hub = self.hub.read(cx);
        let settings = hub.settings.clone();
        let when_closed = settings.keep_running && hub.starts != Start::ByHand;
        settings_section("Alerts and the pill", cx)
            .child(setting("Notify me").child(ticks([
                self.tick(
                    "When one needs me",
                    settings.notify_needs_you,
                    |settings, on| settings.notify_needs_you = on,
                    cx,
                ),
                self.tick(
                    "When one finishes",
                    settings.notify_finished,
                    |settings, on| settings.notify_finished = on,
                    cx,
                ),
                self.tick(
                    "With a sound",
                    settings.sounds,
                    |settings, on| settings.sounds = on,
                    cx,
                ),
            ])))
            .children(self.cards(cx))
            .child(
                setting("With Lattice closed").child(
                    Switch::new("when-closed")
                        .small()
                        .label("Keep telling me, from the tray and after signing in")
                        .checked(when_closed)
                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                            let on = *on;
                            this.hub.update(cx, |hub, cx| {
                                hub.change_settings(|now| now.keep_running = on, cx);
                                match (on, hub.starts) {
                                    (true, Start::ByHand) => hub.choose_start(Start::AtSignIn, cx),
                                    (false, _) => hub.choose_start(Start::ByHand, cx),
                                    _ => {}
                                }
                            });
                        })),
                ),
            )
            .when(
                settings.workspaces.keep_apart || wanted::searching(cx),
                |section| {
                    section.child(setting("From other workspaces").child(self.choice(
                        &[
                            ("When one needs me", AlertsFrom::NeedsYou),
                            ("All", AlertsFrom::Everywhere),
                            ("None", AlertsFrom::OnScreen),
                        ],
                        settings.workspaces.alerts,
                        |settings, alerts| settings.workspaces.alerts = alerts,
                        cx,
                    )))
                },
            )
            .child(setting("Show the pill").child(self.choice(
                &[
                    ("While agents work", ShowPill::WhileWorking),
                    ("When one needs me", ShowPill::WhenNeeded),
                    ("Always", ShowPill::Always),
                    ("Never", ShowPill::Never),
                ],
                settings.pill,
                |settings, pill| settings.pill = pill,
                cx,
            )))
            .when(settings.pill != ShowPill::Never, |section| {
                section
                    .child(self.place(&settings, cx))
                    .child(setting("Its size").child(self.choice(
                        &[
                            ("Small", PillSize::Small),
                            ("Medium", PillSize::Medium),
                            ("Large", PillSize::Large),
                        ],
                        settings.pill_size,
                        |settings, size| settings.pill_size = size,
                        cx,
                    )))
                    .child(setting("It opens").child(self.choice(
                        &[
                            ("When I click it", PillOpens::OnClick),
                            ("When I point at it", PillOpens::OnHover),
                        ],
                        settings.pill_opens,
                        |settings, opens| settings.pill_opens = opens,
                        cx,
                    )))
            })
            .child(self.shortcut(&settings, cx))
    }
}
