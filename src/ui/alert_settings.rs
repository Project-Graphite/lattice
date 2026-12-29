use super::controls::ticks;
use super::parts::{HubExt, Pressed, button, chevron, tip};
use super::preferences::{SettingsExt, wanted};
use super::windows::screen_name;
use super::{Hub, Setting, setting, settings_section};
#[cfg(windows)]
use super::{parts::picks, segments};
use crate::autostart::Start;
use crate::beacon::Source;
use crate::settings::{
    AlertsFrom, PillLook, PillOpens, PillPlace, PillSignal, PillSize, Settings, ShowPill,
};
use crate::shortcut;
use crate::theme::{corner, ink};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Selectable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
#[cfg(windows)]
use graphite_notifications::{Place, Screen, Settings as CardSettings};

#[cfg(windows)]
const CARD_PLACES: [Place; 6] = [
    Place::TopStart,
    Place::Top,
    Place::TopEnd,
    Place::BottomStart,
    Place::Bottom,
    Place::BottomEnd,
];

#[cfg(windows)]
fn screen_choices(screens: Vec<Screen>) -> Vec<(String, String)> {
    let names = screens.iter().map(|screen| screen.name.clone());
    let names = names.collect::<Vec<_>>();
    let is_shared = |name: &str| names.iter().filter(|other| *other == name).count() > 1;
    let named = screens.into_iter().enumerate().map(|(at, screen)| {
        let label = match screen.name {
            name if name.is_empty() => format!("Screen {}", at + 1),
            name if is_shared(&name) => format!("{name} ({})", at + 1),
            name => name,
        };
        (label, screen.id)
    });
    std::iter::once(("Screen in use".to_owned(), String::new()))
        .chain(named)
        .collect()
}

pub struct AlertSettings {
    hub: Entity<Hub>,
    recording: bool,
    shows_more: bool,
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
            shows_more: false,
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
        let state = &self.hub.read(cx).state;
        let dragged = state.pill.is_some() || !state.pill_spots.is_empty();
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

    fn more(&self, settings: &Settings, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ink = ink(cx);
        let is_open = self.shows_more || wanted::searching(cx);
        let fold = h_flex()
            .id("more-pill")
            .pressable("More", ink)
            .aria_expanded(is_open)
            .min_h(px(40.))
            .gap_2()
            .cursor_pointer()
            .text_color(ink.muted)
            .hover(|style| style.text_color(ink.text))
            .child(chevron("more", is_open, 14.))
            .child("More")
            .on_click(cx.listener(|this, _, _, cx| {
                this.shows_more = !this.shows_more;
                cx.notify();
            }));
        if !is_open {
            return vec![fold.into_any_element()];
        }
        let hub = &self.hub;
        let calls = settings.pill_signal != PillSignal::Colour;
        let names = cx
            .displays()
            .into_iter()
            .filter_map(|display| screen_name(&*display));
        let names = names.collect::<Vec<_>>();
        let mut rows = vec![
            fold.into_any_element(),
            setting("Pill look")
                .child(hub.choice(
                    &[
                        ("Solid", PillLook::Solid),
                        ("No background", PillLook::Clear),
                        ("Edge tab", PillLook::Edge),
                    ],
                    |now| &mut now.pill_look,
                    cx,
                ))
                .into_any_element(),
            setting("Opacity while idle")
                .child(hub.choice(
                    &[("40%", 40), ("60%", 60), ("80%", 80), ("100%", 100)],
                    |now| &mut now.pill_opacity,
                    cx,
                ))
                .into_any_element(),
            setting("When an agent needs me")
                .child(hub.choice(
                    &[
                        ("Colour", PillSignal::Colour),
                        ("Pulse", PillSignal::Pulse),
                        ("Pulse and name", PillSignal::Label),
                    ],
                    |now| &mut now.pill_signal,
                    cx,
                ))
                .into_any_element(),
        ];
        if calls {
            rows.push(
                setting("Repeat the pulse")
                    .child(hub.choice(
                        &[("Never", 0), ("30 s", 30), ("1 min", 60), ("5 min", 300)],
                        |now| &mut now.pill_repeat_seconds,
                        cx,
                    ))
                    .into_any_element(),
            );
        }
        if settings.pill_signal == PillSignal::Label {
            rows.push(
                setting("Show the name for")
                    .child(hub.choice(
                        &[("2 s", 2), ("4 s", 4), ("8 s", 8)],
                        |now| &mut now.pill_label_seconds,
                        cx,
                    ))
                    .into_any_element(),
            );
        }
        rows.extend([
            hub.switch(
                "Keep open while agents work",
                |now| &mut now.pill_stays_open,
                cx,
            )
            .into_any_element(),
            hub.switch(
                "Show at the screen edge on hover",
                |now| &mut now.pill_reveals,
                cx,
            )
            .into_any_element(),
            hub.switch(
                "Pill over full-screen apps",
                |now| &mut now.pill_over_games,
                cx,
            )
            .into_any_element(),
        ]);
        if names.len() > 1 {
            let screens = names.into_iter().enumerate().map(|(at, name)| {
                let is_on = !settings.pill_avoids.contains(&name);
                button(("screen", at), format!("Screen {}", at + 1))
                    .selected(is_on)
                    .tooltip(name.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.hub.change_settings(
                            |settings| {
                                if !settings.pill_avoids.remove(&name) {
                                    settings.pill_avoids.insert(name.clone());
                                }
                            },
                            cx,
                        );
                    }))
            });
            let screens = h_flex().flex_wrap().gap_2().children(screens);
            rows.push(
                setting("Screens for the pill")
                    .child(screens)
                    .into_any_element(),
            );
        }
        rows
    }

    #[cfg(windows)]
    fn share(&self, change: impl FnOnce(&mut CardSettings), cx: &mut Context<Self>) {
        let changed = CardSettings::change(change);
        self.hub.update(cx, |hub, cx| {
            if let Err(error) = changed {
                hub.fail(format!("Couldn't save settings: {error}"), cx);
            }
            cx.notify();
        });
    }

    #[cfg(windows)]
    fn card_screen(&self, now: &str, cx: &mut Context<Self>) -> Option<Setting> {
        let choices = screen_choices(graphite_notifications::screens());
        let is_away = choices.iter().all(|(_, id)| id != now);
        let about = match is_away {
            true => {
                "The chosen screen is not connected. Notifications appear on the main one until it is."
            }
            false => "Screen in use is the one with the window you work in.",
        };
        (is_away || choices.len() > 2).then(|| {
            let choices = choices.into_iter().enumerate().map(|(at, (label, id))| {
                button(("card screen", at), label)
                    .selected(id == now)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.share(|settings| settings.screen.clone_from(&id), cx);
                        graphite_notifications::example();
                    }))
            });
            setting("Notification screen")
                .about(about)
                .child(h_flex().flex_wrap().justify_end().gap_2().children(choices))
        })
    }

    #[cfg(windows)]
    fn cards(&self, cx: &mut Context<Self>) -> Vec<Setting> {
        let settings = CardSettings::load();
        let screen = self.card_screen(&settings.screen, cx);
        let mut home = settings.clone();
        home.move_to(settings.place);
        let here = (home == settings)
            .then(|| {
                CARD_PLACES
                    .iter()
                    .position(|place| *place == settings.place)
            })
            .flatten();
        let shared = [
            setting("Notification position")
                .about("Choose a position or drag a notification on any screen. Shared with Beacon, Duet and Slate.")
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
        ];
        screen.into_iter().chain(shared).collect()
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
                "Connect an agent to use the shortcut".to_owned()
            }
            None if hub.live.app_open => "Beacon handles the shortcut while open".to_owned(),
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
                    .child(self.hub.switch("Compact", |now| &mut now.pill_compact, cx))
                    .child(setting("Open pill").child(self.hub.choice(
                        &[
                            ("On click", PillOpens::OnClick),
                            ("On hover", PillOpens::OnHover),
                        ],
                        |now| &mut now.pill_opens,
                        cx,
                    )))
            })
            .child(self.shortcut(&settings, cx))
            .when(settings.pill != ShowPill::Never, |section| {
                section.children(self.more(&settings, cx))
            });
        [notifications, pill]
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn every_screen_has_a_name_of_its_own() {
        let screens = ["Dell", "", "Asus", "Dell"].into_iter().enumerate();
        let screens = screens.map(|(at, name)| Screen {
            id: format!("path {at}"),
            name: name.to_owned(),
        });
        let choices = screen_choices(screens.collect());
        let choices = choices
            .iter()
            .map(|(label, id)| (label.as_str(), id.as_str()));
        assert_eq!(
            choices.collect::<Vec<_>>(),
            [
                ("Screen in use", ""),
                ("Dell (1)", "path 0"),
                ("Screen 2", "path 1"),
                ("Asus", "path 2"),
                ("Dell (4)", "path 3"),
            ]
        );
    }
}
