use super::{Hub, Setting, segments, setting, settings_section};
use crate::autostart::{self, Start};
use crate::beacon::Source;
use crate::settings::{PillOpens, PillPlace, PillSize, Settings, ShowPill};
use crate::shortcut;
use crate::system;
use crate::theme::ink;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

pub struct AlertSettings {
    hub: Entity<Hub>,
    start: Start,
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
            start: autostart::now(&hub.read(cx).paths.beacon),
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

    fn choose_start(&mut self, start: Start, cx: &mut Context<Self>) {
        let home = self.hub.read(cx).paths.beacon.clone();
        if let Err(problem) = autostart::set(&home, start) {
            self.hub.update(cx, |hub, cx| hub.fail(problem, cx));
        }
        self.start = autostart::now(&home);
        cx.notify();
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

    fn switch(
        &self,
        id: &'static str,
        label: &'static str,
        on: bool,
        set: fn(&mut Settings, bool),
        cx: &mut Context<Self>,
    ) -> Switch {
        Switch::new(id)
            .small()
            .label(label)
            .checked(on)
            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                let on = *on;
                this.keep(|settings| set(settings, on), cx);
            }))
    }

    fn place(&self, settings: &Settings, cx: &mut Context<Self>) -> Setting {
        let ink = ink(cx);
        let dragged = self.hub.read(cx).state.pill.is_some();
        let now = match settings.pill_place {
            PillPlace::WhereDragged if !dragged => PillPlace::BottomRight,
            place => place,
        };
        let name = PillPlace::ON_SCREEN
            .iter()
            .find(|(_, place)| *place == now)
            .map_or("Where you dragged it", |(name, _)| *name);
        let row = |places: &[(&'static str, PillPlace)]| {
            h_flex()
                .justify_between()
                .children(places.iter().map(|&(name, place)| {
                    div()
                        .id(name)
                        .p_1()
                        .cursor_pointer()
                        .role(Role::RadioButton)
                        .aria_label(name)
                        .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
                        .child(
                            div()
                                .w(px(26.))
                                .h(px(9.))
                                .rounded_full()
                                .border_1()
                                .border_color(ink.outline_strong)
                                .when(place == now, |this| {
                                    this.bg(ink.text).border_color(ink.text)
                                }),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.keep(|settings| settings.pill_place = place, cx);
                        }))
                }))
        };
        let (top, bottom) = PillPlace::ON_SCREEN.split_at(3);
        let (top, bottom) = (row(top), row(bottom));
        setting("Its place")
            .items_start()
            .child(
                v_flex()
                    .w(px(136.))
                    .h(px(76.))
                    .p_1()
                    .justify_between()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(ink.outline_strong)
                    .bg(ink.raised)
                    .child(top)
                    .child(bottom),
            )
            .child(
                v_flex().flex_1().min_w_0().gap_1().child(name).child(
                    div()
                        .text_size(px(12.5))
                        .text_color(ink.muted)
                        .child("Click a place, or drag the pill anywhere on any screen."),
                ),
            )
    }

    fn shortcut(&self, settings: &Settings, cx: &mut Context<Self>) -> Setting {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let about = match &hub.shortcut_problem {
            Some(problem) => problem.clone(),
            None if hub.live.source == Source::Files => {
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
        let settings = self.hub.read(cx).settings.clone();
        let this = cx.weak_entity();
        settings_section("Alerts and the pill", cx)
            .child(
                setting("Notify me").child(
                    h_flex()
                        .gap_5()
                        .child(self.switch(
                            "needs",
                            "When one needs me",
                            settings.notify_needs_you,
                            |settings, on| settings.notify_needs_you = on,
                            cx,
                        ))
                        .child(self.switch(
                            "finished",
                            "When one finishes",
                            settings.notify_finished,
                            |settings, on| settings.notify_finished = on,
                            cx,
                        ))
                        .child(self.switch(
                            "sounds",
                            "With a sound",
                            settings.sounds,
                            |settings, on| settings.sounds = on,
                            cx,
                        )),
                ),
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
                    .child(setting("It opens").child(self.choice(
                        &[
                            ("When I click it", PillOpens::OnClick),
                            ("When I point at it", PillOpens::OnHover),
                            ("While agents work", PillOpens::WhileWorking),
                        ],
                        settings.pill_opens,
                        |settings, opens| settings.pill_opens = opens,
                        cx,
                    )))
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
                    .child(self.place(&settings, cx))
            })
            .child(self.shortcut(&settings, cx))
            .child(setting("Start Lattice").child(segments(
                &[
                    ("When I open it", Start::ByHand),
                    (system::AT_SIGN_IN, Start::AtSignIn),
                    ("With an agent's session", Start::WithSession),
                ],
                self.start,
                cx,
                move |start, cx| {
                    this.update(cx, |this, cx| this.choose_start(start, cx))
                        .ok();
                },
            )))
            .child(
                setting("When I close Lattice").child(v_flex().child(self.switch(
                    "keep",
                    "Keep it running in the tray",
                    settings.keep_running,
                    |settings, on| settings.keep_running = on,
                    cx,
                ))),
            )
    }
}
