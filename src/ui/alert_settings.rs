use super::controls::ticks;
use super::parts::{HubExt, Pressed, button, quiet, tip};
use super::preferences::{SettingsExt, wanted};
use super::{Hub, Setting, setting, settings_section};
#[cfg(windows)]
use super::{controls::tick, parts::picks, segments};
use crate::autostart::Start;
use crate::beacon::Source;
use crate::settings::{AlertsFrom, PillOpens, PillPlace, PillSize, Settings, ShowPill};
use crate::shortcut;
use crate::theme::{corner, ink};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::switch::Switch;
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
        let focus = cx.focus_handle().tab_stop(true);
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
            self.hub
                .change_settings(|settings| settings.shortcut = Some(keys), cx);
            self.record(false, cx);
        }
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
                    .rounded(corner(6.))
                    .border_1()
                    .border_color(transparent_black())
                    .cursor_pointer()
                    .role(Role::RadioButton)
                    .aria_label(name)
                    .aria_selected(here)
                    .tab_index(0)
                    .focus_visible(|style| style.border_color(ink.muted))
                    .tooltip(tip(name))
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
            .rounded(corner(8.))
            .border_1()
            .border_color(ink.outline_strong)
            .bg(ink.surface)
            .child(top)
            .child(bottom)
    }

    fn place(&self, settings: &Settings, cx: &mut Context<Self>) -> Setting {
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
                    this.hub.change_settings(
                        |settings| settings.pill_place = PillPlace::ON_SCREEN[index].1,
                        cx,
                    );
                }),
            )
            .child(v_flex().flex_1().min_w_0().gap_1().child(name).child(quiet(
                12.5,
                "Click a place, or drag the pill itself anywhere on any screen.",
                cx,
            )))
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
                        .child(quiet(12.5,
                            "Click a place, or drag a notification anywhere on any screen. Beacon, Duet and Slate show theirs in the same place.", cx))
                        .child(tick(
                            "Over full-screen games and videos",
                            settings.games,
                            cx,
                            picks(cx, |this: &mut Self, on, cx| {
                                this.share(|settings| settings.games = on, cx);
                            }),
                        )),
                ),
            setting("They stay at least")
                .child(segments(
                    &[("2 s", 2), ("4 s", 4), ("8 s", 8), ("15 s", 15)],
                    settings.seconds,
                    cx,
                    picks(cx, |this: &mut Self, seconds, cx| {
                        this.share(|settings| settings.seconds = seconds, cx);
                    }),
                ))
                .child(
                    quiet(12.5, "Longer when there is more to read, and a permission request until you answer it", cx).flex_1().min_w_0(),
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
                    .named("Shortcut everywhere")
                    .track_focus(&self.focus)
                    .focus_visible(|style| style.border_color(ink.text))
                    .h(px(30.))
                    .px_3()
                    .rounded(corner(8.))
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
                    button("no-shortcut", "Turn it off")
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.hub
                                .change_settings(|settings| settings.shortcut = None, cx);
                        })),
                )
            })
            .child(quiet(12.5, about, cx).flex_1().min_w_0())
    }
}

impl Render for AlertSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hub = self.hub.read(cx);
        let settings = hub.settings.clone();
        let when_closed = settings.keep_running && hub.starts != Start::ByHand;
        settings_section("Alerts and the pill", cx)
            .child(
                setting("Notify me").child(ticks([
                    self.hub
                        .tick("When one needs me", |now| &mut now.notify_needs_you, cx),
                    self.hub
                        .tick("When one finishes", |now| &mut now.notify_finished, cx),
                    self.hub.tick("With a sound", |now| &mut now.sounds, cx),
                ])),
            )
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
                    section.child(setting("From other workspaces").child(self.hub.choice(
                        &[
                            ("When one needs me", AlertsFrom::NeedsYou),
                            ("All", AlertsFrom::Everywhere),
                            ("None", AlertsFrom::OnScreen),
                        ],
                        |now| &mut now.workspaces.alerts,
                        cx,
                    )))
                },
            )
            .child(setting("Show the pill").child(self.hub.choice(
                &[
                    ("While agents work", ShowPill::WhileWorking),
                    ("When one needs me", ShowPill::WhenNeeded),
                    ("Always", ShowPill::Always),
                    ("Never", ShowPill::Never),
                ],
                |now| &mut now.pill,
                cx,
            )))
            .when(settings.pill != ShowPill::Never, |section| {
                section
                    .child(self.place(&settings, cx))
                    .child(setting("Its size").child(self.hub.choice(
                        &[
                            ("Small", PillSize::Small),
                            ("Medium", PillSize::Medium),
                            ("Large", PillSize::Large),
                        ],
                        |now| &mut now.pill_size,
                        cx,
                    )))
                    .child(setting("It opens").child(self.hub.choice(
                        &[
                            ("When I click it", PillOpens::OnClick),
                            ("When I point at it", PillOpens::OnHover),
                        ],
                        |now| &mut now.pill_opens,
                        cx,
                    )))
            })
            .child(self.shortcut(&settings, cx))
    }
}
