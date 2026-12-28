use super::parts::{HubExt, button, picks, spawn_then};
use super::preferences::wanted;
use super::{Hub, Setting, icon, segments, setting, settings_section};
use crate::away::{self, Service};
use crate::beacon::{self, Source};
use crate::live::Live;
use crate::settings::Settings;
use crate::theme::ink;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Sizable};
use gpui_kit::*;
use std::path::Path;

const NO_TOKEN: &str = "Only if the service requires one";

pub struct BeaconSettings {
    hub: Entity<Hub>,
    away: Result<away::Settings, String>,
    url: Entity<InputState>,
    token: Entity<InputState>,
    testing: bool,
    setting_up: bool,
    _subscriptions: Vec<Subscription>,
}

impl BeaconSettings {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let away =
            away::Settings::load(&hub.read(cx).paths.beacon).map_err(|error| error.to_string());
        let (address, saved) = away
            .as_ref()
            .map(|away| (away.url.clone(), !away.token.is_empty()))
            .unwrap_or_default();
        let url = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://ntfy.sh/my-topic")
                .default_value(address)
        });
        let token = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(if saved {
                    "Saved. Type to replace it"
                } else {
                    NO_TOKEN
                })
        });
        Self {
            _subscriptions: vec![
                cx.subscribe_in(&url, window, |this, url, event, window, cx| {
                    if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        let typed = url.read(cx).value().trim().to_owned();
                        let turn_on = this.setting_up && !typed.is_empty();
                        this.change_away(
                            |away| {
                                away.point_at(typed);
                                away.enabled |= turn_on;
                            },
                            cx,
                        );
                        if !this.has_token() {
                            this.empty_token(window, cx);
                        }
                    }
                }),
                cx.subscribe(&token, |this, token, event, cx| {
                    let typed = token.read(cx).value().trim().to_owned();
                    if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. })
                        && !typed.is_empty()
                    {
                        this.change_away(|away| away.token = typed, cx);
                    }
                }),
            ],
            hub,
            away,
            url,
            token,
            testing: false,
            setting_up: false,
        }
    }

    fn change_away(&mut self, change: impl FnOnce(&mut away::Settings), cx: &mut Context<Self>) {
        let Ok(now) = &self.away else {
            return;
        };
        let mut next = now.clone();
        change(&mut next);
        let problem = next.problem().filter(|_| next.enabled);
        next.enabled &= problem.is_none();
        let home = self.hub.read(cx).paths.beacon.clone();
        let failed = if next == *now {
            None
        } else {
            next.save(&home)
                .err()
                .map(|error| format!("Couldn't save away alerts: {error}"))
        };
        self.away = Ok(next);
        if let Some(problem) = failed.or_else(|| problem.map(str::to_owned)) {
            self.hub.fail(problem, cx);
        }
        cx.notify();
    }

    fn has_token(&self) -> bool {
        self.away.as_ref().is_ok_and(|away| !away.token.is_empty())
    }

    fn empty_token(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.token.update(cx, |token, cx| {
            token.set_value("", window, cx);
            token.set_placeholder(NO_TOKEN, window, cx);
        });
    }

    fn test_away(&mut self, cx: &mut Context<Self>) {
        let Ok(away) = self.away.clone() else {
            return;
        };
        self.testing = true;
        spawn_then(cx, async move { away.send(&[]) }, |this, sent, cx| {
            this.testing = false;
            this.hub.update(cx, |hub, cx| match sent {
                Ok(()) => hub.say("Test alert sent", cx),
                Err(problem) => hub.fail(problem, cx),
            });
            cx.notify();
        })
        .detach();
        cx.notify();
    }

    pub fn away_section(&self, cx: &mut Context<Self>) -> Div {
        let section = settings_section("Away alerts", cx);
        let switch =
            setting("When I am away").about("Send requests needing my attention to my phone");
        let away = match &self.away {
            Ok(away) => away,
            Err(problem) => {
                return section
                    .child(switch.child(div().text_color(ink(cx).danger).child(problem.clone())));
            }
        };
        let section =
            section.child(
                switch.child(Switch::new("away").small().checked(away.enabled).on_click(
                    cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
                        this.setting_up = on;
                        this.change_away(|away| away.enabled = on, cx);
                    }),
                )),
            );
        if !(away.enabled || self.setting_up || wanted::searching(cx)) {
            return section;
        }
        section
            .child(
                setting("Service")
                    .child(segments(
                        &[("ntfy", Service::Ntfy), ("Webhook", Service::Webhook)],
                        away.service,
                        cx,
                        picks(cx, |this: &mut Self, service, cx| {
                            this.change_away(|away| away.service = service, cx);
                        }),
                    ))
                    .child(div().w(px(240.)).child(Input::new(&self.url).small())),
            )
            .child(
                setting("Access token")
                    .children(self.has_token().then(|| {
                        button("forget-token", "Remove")
                            .ghost()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.change_away(|away| away.token.clear(), cx);
                                this.empty_token(window, cx);
                            }))
                    }))
                    .child(div().w(px(240.)).child(Input::new(&self.token).small())),
            )
            .child(
                setting("Mark as away after")
                    .child(
                        button("test-away", "Send test")
                            .loading(self.testing)
                            .disabled(away.problem().is_some())
                            .on_click(cx.listener(|this, _, _, cx| this.test_away(cx))),
                    )
                    .child(segments(
                        &away::IDLE_MINUTES,
                        away.idle_minutes,
                        cx,
                        picks(cx, |this: &mut Self, minutes, cx| {
                            this.change_away(|away| away.idle_minutes = minutes, cx);
                        }),
                    )),
            )
    }

    pub fn section(&self, headless: Option<Setting>, cx: &App) -> Div {
        let hub = self.hub.read(cx);
        settings_section("Beacon", cx)
            .child(
                setting("Beacon status")
                    .about(whereabouts(&hub.live, &hub.settings, &hub.paths.beacon))
                    .child(icon(
                        if hub.live.source == Source::Files {
                            IconName::Unplug
                        } else {
                            IconName::RadioTower
                        },
                        14.,
                    )),
            )
            .children(headless)
    }
}

fn whereabouts(live: &Live, settings: &Settings, home: &Path) -> String {
    match live.source {
        Source::Here if live.app_open => {
            "In Lattice. The Beacon app handles alerts while open".to_owned()
        }
        Source::Here => "Inside Lattice".to_owned(),
        Source::Elsewhere if live.app_open => {
            "In the Beacon app, which also sends alerts".to_owned()
        }
        Source::Elsewhere => "In another program on this PC".to_owned(),
        Source::Files => live.problem.clone().unwrap_or_else(|| {
            if !settings.beacon_inside {
                "Off, so only Claude Code sessions show live".to_owned()
            } else if beacon::is_connected(home) {
                "Starting".to_owned()
            } else {
                "Connect an agent above to get started".to_owned()
            }
        }),
    }
}
