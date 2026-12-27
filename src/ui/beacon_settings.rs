use super::connect::{Connect, plan_box};
use super::parts::{HubExt, after, ask_for_folders, button, picks, quiet, spawn_then};
use super::preferences::wanted;
use super::{Hub, agent_icon, icon, segments, setting, settings_row, settings_section};
use crate::away::{self, Service};
use crate::beacon::{self, Source};
use crate::connecting::{Agent, Who};
use crate::live::Live;
use crate::settings::Settings;
use crate::theme::{corner, ink};
use beacon_cli::doctor::HooksState;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Sizable, h_flex, v_flex};
use gpui_kit::*;
use std::path::Path;

const NO_TOKEN: &str = "Only if the service requires one";

pub struct BeaconSettings {
    hub: Entity<Hub>,
    connect: Entity<Connect>,
    plan: Option<(Who, bool, String)>,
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
        let connect = hub.read(cx).connect.clone();
        connect.update(cx, |connect, cx| connect.read(cx));
        Self {
            _subscriptions: vec![
                cx.observe(&connect, |_, _, cx| cx.notify()),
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
            connect,
            plan: None,
            away,
            url,
            token,
            testing: false,
            setting_up: false,
        }
    }

    fn change_folders(
        &mut self,
        change: impl FnOnce(&Path) -> Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        match change(&self.hub.read(cx).paths.beacon.clone()) {
            Ok(()) => {
                self.connect.update(cx, |connect, cx| connect.read(cx));
                self.hub.read(cx).indexer.refresh();
            }
            Err(problem) => self.hub.fail(problem, cx),
        }
    }

    fn add_folder(&mut self, cx: &mut Context<Self>) {
        ask_for_folders(cx, "Add", false, |this, folders, cx| {
            for folder in folders {
                this.change_folders(
                    |home| {
                        let known = beacon_core::accounts::list(home);
                        beacon_core::accounts::add_custom(home, &known, &folder)
                    },
                    cx,
                );
            }
        });
    }

    fn ask(&mut self, who: Who, connect: bool, cx: &mut Context<Self>) {
        let asking = self
            .connect
            .update(cx, |this, cx| this.ask(who.clone(), connect, cx));
        after(asking, cx, move |this, plan, cx| {
            match plan {
                Ok(plan) => this.plan = Some((who, connect, plan)),
                Err(problem) => this.hub.fail(problem, cx),
            }
            cx.notify();
        })
        .detach();
    }

    fn change(&mut self, who: Who, connect: bool, cx: &mut Context<Self>) {
        self.plan = None;
        self.connect
            .update(cx, |this, cx| this.change(vec![who], connect, cx));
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
                .map(|error| format!("Could not save the away alerts: {error}"))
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
                Ok(()) => hub.say("The test alert was sent", cx),
                Err(problem) => hub.fail(problem, cx),
            });
            cx.notify();
        })
        .detach();
        cx.notify();
    }

    fn agent(&self, at: usize, agent: &Agent, cx: &mut Context<Self>) -> Div {
        let (label, connect) = match agent.status.state {
            HooksState::Installed if !agent.is_trusted => ("Trust", true),
            HooksState::Installed => ("Disconnect", false),
            HooksState::NotInstalled => ("Connect", true),
            HooksState::NeedsRepair => ("Repair", true),
        };
        let about = match agent.status.state {
            HooksState::Installed if !agent.is_trusted => {
                "Connected. Codex doesn't trust these hooks yet".to_owned()
            }
            HooksState::Installed => "Connected".to_owned(),
            HooksState::NotInstalled => "Not connected".to_owned(),
            HooksState::NeedsRepair if agent.turns_hooks_off() => {
                "All hooks are disabled by disableAllHooks".to_owned()
            }
            HooksState::NeedsRepair => "Connected, but incomplete or out of date".to_owned(),
        };
        let who = agent.who.clone();
        settings_row(cx)
            .child(
                h_flex()
                    .flex_1()
                    .min_w(px(200.))
                    .gap_3()
                    .child(agent_icon(agent.who.agent(), 16.))
                    .child(
                        v_flex()
                            .min_w_0()
                            .gap_0p5()
                            .child(div().truncate().child(agent.name.clone()))
                            .child(quiet(12., about, cx)),
                    ),
            )
            .children(agent.added.clone().map(|folder| {
                button(("forget", at), "Remove")
                    .ghost()
                    .tooltip("Remove this folder from the list. Its contents stay unchanged")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_folders(
                            |home| beacon_core::accounts::remove_custom(home, &folder),
                            cx,
                        );
                    }))
            }))
            .child(
                button(("connect", at), label)
                    .disabled(self.connect.read(cx).changing)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.ask(who.clone(), connect, cx);
                    })),
            )
    }

    fn plan(&self, who: &Who, connect: bool, text: &str, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let who = who.clone();
        v_flex()
            .mb_3()
            .gap_3()
            .p_3()
            .rounded(corner(8.))
            .border_1()
            .border_color(ink.outline_strong)
            .child(quiet(
                12.5,
                "Review the changes below. Lattice backs up the file first.",
                cx,
            ))
            .child(plan_box("plan", text.to_owned(), cx))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        button("apply", if connect { "Connect" } else { "Disconnect" })
                            .primary()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.change(who.clone(), connect, cx);
                            })),
                    )
                    .child(button("cancel", "Cancel").ghost().on_click(cx.listener(
                        |this, _, _, cx| {
                            this.plan = None;
                            cx.notify();
                        },
                    ))),
            )
    }

    pub fn away_section(&self, cx: &mut Context<Self>) -> Div {
        let section = settings_section("Away alerts", cx);
        let switch =
            setting("When I am away").about("Send requests that need my attention to my phone");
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

    pub fn section(&self, cx: &mut Context<Self>) -> Div {
        let hub = self.hub.read(cx);
        let running = hub.live.source != Source::Files;
        let whereabouts = whereabouts(&hub.live, &hub.settings, &hub.paths.beacon);
        let agents = self.connect.read(cx).agents.clone();
        let shown = if wanted::setting("Connected agents", cx) {
            agents.len()
        } else {
            0
        };
        settings_section("Beacon", cx)
            .child(setting("Beacon status").about(whereabouts).child(icon(
                if running {
                    IconName::RadioTower
                } else {
                    IconName::Unplug
                },
                14.,
            )))
            .children(
                agents
                    .iter()
                    .take(shown)
                    .enumerate()
                    .flat_map(|(at, agent)| {
                        let plan = self
                            .plan
                            .as_ref()
                            .filter(|(who, ..)| *who == agent.who)
                            .map(|(who, connect, text)| self.plan(who, *connect, text, cx));
                        [Some(self.agent(at, agent, cx)), plan]
                            .into_iter()
                            .flatten()
                    }),
            )
            .child(
                setting("Another Claude folder").child(
                    button("add-claude", "Add folder")
                        .tooltip("Folder specified by CLAUDE_CONFIG_DIR")
                        .on_click(cx.listener(|this, _, _, cx| this.add_folder(cx))),
                ),
            )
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
                "Connect an agent below to get started".to_owned()
            }
        }),
    }
}
