use super::controls::ticks;
use super::parts::{HubExt, Pressed, button, tip};
use super::preferences::{SettingsExt, wanted};
use super::{Hub, Setting, setting, settings_section};
#[cfg(windows)]
use super::{parts::picks, segments};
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
    _unfocused: Subscription,
}

impl AlertSettings {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle().tab_stop(true);
        Self {
            _unfocused: cx.on_blur(&focus, window, |this, _, cx| this.record(false, cx)),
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
        let look = match settings.pill_size {
            PillSize::Small => (46., 12., 6.),
            PillSize::Medium => (56., 15., 7.5),
            PillSize::Large => (66., 18., 9.),
        };
        setting("Pill position")
            .about("Choose a position or drag the pill anywhere on any screen.")
            .child(
                self.spots("pill places", here, look, cx, |this, index, cx| {
                    this.hub.change_settings(
                        |settings| settings.pill_place = PillPlace::ON_SCREEN[index].1,
                        cx,
                    );
                }),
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
    fn cards(&self, cx: &mut Context<Self>) -> [Setting; 3] {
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
            setting("Notification position")
                .about("Choose a position or drag a notification on any screen. Beacon, Duet and Slate share this position.")
                .child(self.spots(
                    "card places",
                    here,
                    (52., 18., 4.),
                    cx,
                    |this, index, cx| {
                        this.share(|settings| settings.move_to(CARD_PLACES[index]), cx);
                        graphite_notifications::example();
                    },
                )),
            setting("Minimum display time")
                .about("Longer messages stay longer. Permission requests stay until you respond.")
                .child(segments(
                    &[("2 s", 2), ("4 s", 4), ("8 s", 8), ("15 s", 15)],
                    settings.seconds,
                    cx,
                    picks(cx, |this: &mut Self, seconds, cx| {
                        this.share(|settings| settings.seconds = seconds, cx);
                    }),
                )),
            setting("Over full-screen games and videos").child(
                Switch::new("over-games")
                    .small()
                    .checked(settings.games)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        this.share(|settings| settings.games = *on, cx);
                    })),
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
                "Connect an agent to use this shortcut".to_owned()
            }
            None if hub.live.app_open => {
                "The Beacon app handles this shortcut while open".to_owned()
            }
            None => "Show pending requests from any app".to_owned(),
        };
        let keys = settings
            .shortcut
            .as_deref()
            .and_then(|keys| Keystroke::parse_with_os(keys, OperatingSystem::Windows).ok());
        setting("Global shortcut")
            .about(about)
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
            .child(
                h_flex()
                    .id("shortcut")
                    .named("Global shortcut")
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
    }

    pub fn sections(&self, cx: &mut Context<Self>) -> [Div; 2] {
        let hub = self.hub.read(cx);
        let settings = hub.settings.clone();
        let when_closed = settings.keep_running && hub.starts != Start::ByHand;
        let notifications = settings_section("Notifications", cx)
            .child(
                setting("Notify me").child(ticks([
                    self.hub
                        .tick("An agent needs me", |now| &mut now.notify_needs_you, cx),
                    self.hub
                        .tick("An agent finishes", |now| &mut now.notify_finished, cx),
                    self.hub.tick("Play a sound", |now| &mut now.sounds, cx),
                ])),
            )
            .when(
                settings.workspaces.keep_apart || wanted::searching(cx),
                |section| {
                    section.child(setting("From other workspaces").child(self.hub.choice(
                        &[
                            ("An agent needs me", AlertsFrom::NeedsYou),
                            ("All", AlertsFrom::Everywhere),
                            ("None", AlertsFrom::OnScreen),
                        ],
                        |now| &mut now.workspaces.alerts,
                        cx,
                    )))
                },
            )
            .child(
                setting("When Lattice is closed")
                    .about(
                        "Keep Lattice in the tray and start it automatically at sign-in for alerts",
                    )
                    .child(
                        Switch::new("when-closed")
                            .small()
                            .checked(when_closed)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                let on = *on;
                                this.hub.update(cx, |hub, cx| {
                                    hub.change_settings(|now| now.keep_running = on, cx);
                                    match (on, hub.starts) {
                                        (true, Start::ByHand) => {
                                            hub.choose_start(Start::AtSignIn, cx)
                                        }
                                        (false, _) => hub.choose_start(Start::ByHand, cx),
                                        _ => {}
                                    }
                                });
                            })),
                    ),
            )
            .children(self.cards(cx));
        let pill = settings_section("Floating pill", cx)
            .child(setting("Show floating pill").child(self.hub.choice(
                &[
                    ("While agents work", ShowPill::WhileWorking),
                    ("An agent needs me", ShowPill::WhenNeeded),
                    ("Always", ShowPill::Always),
                    ("Never", ShowPill::Never),
                ],
                |now| &mut now.pill,
                cx,
            )))
            .when(settings.pill != ShowPill::Never, |section| {
                section
                    .child(self.place(&settings, cx))
                    .child(setting("Pill size").child(self.hub.choice(
                        &[
                            ("Small", PillSize::Small),
                            ("Medium", PillSize::Medium),
                            ("Large", PillSize::Large),
                        ],
                        |now| &mut now.pill_size,
                        cx,
                    )))
                    .child(setting("Open pill").child(self.hub.choice(
                        &[
                            ("On click", PillOpens::OnClick),
                            ("On hover", PillOpens::OnHover),
                        ],
                        |now| &mut now.pill_opens,
                        cx,
                    )))
            })
            .child(self.shortcut(&settings, cx));
        [notifications, pill]
    }
}
