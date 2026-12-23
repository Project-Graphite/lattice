use super::preferences::wanted;
use super::{Hub, icon, segments, setting, settings_section};
use crate::away::{self, Service};
use crate::beacon::{self, Source};
use crate::live::Live;
use crate::settings::Settings;
use crate::theme::{MONO_FONT, ink};
use beacon_cli::doctor::{self, HooksState, HooksStatus};
use beacon_cli::integrations::Integration;
use beacon_cli::{accounts, installer};
use beacon_core::{LiveConfig, Provider, Request};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::{Path, PathBuf};

const STALLED: [(&str, u64); 5] = [
    ("5 min", 5),
    ("10 min", 10),
    ("20 min", 20),
    ("30 min", 30),
    ("1 hour", 60),
];
const CLEARED: [(&str, u64); 5] = [
    ("5 min", 5),
    ("10 min", 10),
    ("30 min", 30),
    ("1 hour", 60),
    ("Never", 0),
];

#[derive(Clone, Debug, PartialEq)]
enum Who {
    Claude(String),
    Other(Provider),
}

impl Who {
    fn change(&self, connect: bool, apply: bool) -> Result<String, String> {
        match self {
            Self::Claude(account) => {
                let paths = accounts::claude_paths(None, Some(account))?;
                if connect {
                    installer::install(&paths, apply)
                } else {
                    installer::uninstall(&paths, apply)
                }
            }
            Self::Other(provider) => Integration::resolve(*provider)?.change(connect, apply),
        }
    }
}

struct Agent {
    who: Who,
    name: String,
    status: HooksStatus,
    added: Option<PathBuf>,
}

fn agents(home: &Path) -> Vec<Agent> {
    let claude = accounts::views(beacon_core::accounts::list(home))
        .into_iter()
        .filter(|view| view.shared_with.is_none())
        .filter_map(|view| {
            let name = view.account.name;
            let folder = view.account.custom.then_some(view.account.config_dir);
            let paths = accounts::claude_paths(None, Some(&name)).ok()?;
            Some(Agent {
                name: if name.eq_ignore_ascii_case("default") {
                    "Claude Code".to_owned()
                } else {
                    format!("Claude Code, {name}")
                },
                status: doctor::hooks_status(&paths),
                added: folder,
                who: Who::Claude(name),
            })
        });
    let others = [
        (Provider::Codex, "Codex"),
        (Provider::Antigravity, "Antigravity"),
        (Provider::Copilot, "GitHub Copilot"),
    ]
    .into_iter()
    .filter_map(|(provider, name)| {
        Some(Agent {
            who: Who::Other(provider),
            name: name.to_owned(),
            status: Integration::resolve(provider).ok()?.status(),
            added: None,
        })
    });
    claude.chain(others).collect()
}

fn plan_text(report: &str) -> String {
    report
        .lines()
        .filter(|line| !line.starts_with("Nothing was changed."))
        .collect::<Vec<_>>()
        .join("\n")
}

pub struct BeaconSettings {
    hub: Entity<Hub>,
    agents: Vec<Agent>,
    plan: Option<(Who, bool, String)>,
    changing: bool,
    away: Result<away::Settings, String>,
    url: Entity<InputState>,
    token: Entity<InputState>,
    testing: bool,
    _reading: Option<Task<()>>,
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
                    "Only if the address needs one"
                })
        });
        let mut this = Self {
            _subscriptions: vec![
                cx.observe(&hub, |_, _, cx| cx.notify()),
                cx.subscribe(&url, |this, url, event, cx| {
                    if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        let typed = url.read(cx).value().trim().to_owned();
                        this.change_away(|away| away.url = typed, cx);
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
            agents: Vec::new(),
            plan: None,
            changing: false,
            away,
            url,
            token,
            testing: false,
            _reading: None,
        };
        this.read_agents(cx);
        this
    }

    fn read_agents(&mut self, cx: &mut Context<Self>) {
        let home = self.hub.read(cx).paths.beacon.clone();
        let reading = cx.background_spawn(async move { agents(&home) });
        self._reading = Some(cx.spawn(async move |this, cx| {
            let agents = reading.await;
            this.update(cx, |this, cx| {
                this.agents = agents;
                cx.notify();
            })
            .ok();
        }));
    }

    fn change_folders(
        &mut self,
        change: impl FnOnce(&Path) -> Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        match change(&self.hub.read(cx).paths.beacon.clone()) {
            Ok(()) => self.read_agents(cx),
            Err(problem) => self.hub.update(cx, |hub, cx| hub.fail(problem, cx)),
        }
    }

    fn add_folder(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Add".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(folders))) = chosen.await {
                this.update(cx, |this, cx| {
                    for folder in folders {
                        this.change_folders(
                            |home| {
                                let known = beacon_core::accounts::list(home);
                                beacon_core::accounts::add_custom(home, &known, &folder)
                            },
                            cx,
                        );
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    fn change(&mut self, who: Who, connect: bool, apply: bool, cx: &mut Context<Self>) {
        self.changing = true;
        cx.notify();
        let changing = cx.background_spawn({
            let who = who.clone();
            async move { who.change(connect, apply) }
        });
        cx.spawn(async move |this, cx| {
            let changed = changing.await;
            this.update(cx, |this, cx| {
                this.changing = false;
                this.plan = None;
                match changed {
                    Ok(report) if !apply => {
                        this.plan = Some((who, connect, plan_text(&report)));
                    }
                    Ok(_) => {
                        this.hub.read(cx).watcher.wake();
                        this.read_agents(cx);
                    }
                    Err(problem) => this.hub.update(cx, |hub, cx| hub.fail(problem, cx)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn keep(&mut self, change: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        self.hub
            .update(cx, |hub, cx| hub.change_settings(change, cx));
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
            self.hub.update(cx, |hub, cx| hub.fail(problem, cx));
        }
        cx.notify();
    }

    fn test_away(&mut self, cx: &mut Context<Self>) {
        let Ok(away) = self.away.clone() else {
            return;
        };
        self.testing = true;
        let sending = cx.background_spawn(async move { away.send(&[]) });
        cx.spawn(async move |this, cx| {
            let sent = sending.await;
            this.update(cx, |this, cx| {
                this.testing = false;
                this.hub.update(cx, |hub, cx| match sent {
                    Ok(()) => hub.say("The test alert was sent", cx),
                    Err(problem) => hub.fail(problem, cx),
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn agent(&self, at: usize, agent: &Agent, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let (label, connect) = match agent.status.state {
            HooksState::Installed => ("Disconnect", false),
            HooksState::NotInstalled => ("Connect", true),
            HooksState::NeedsRepair => ("Repair", true),
        };
        let about = match agent.status.state {
            HooksState::Installed if agent.who == Who::Other(Provider::Codex) => {
                "Connected. Trust it once in Codex with /hooks".to_owned()
            }
            HooksState::Installed => "Connected".to_owned(),
            HooksState::NotInstalled => "Not connected".to_owned(),
            HooksState::NeedsRepair
                if agent
                    .status
                    .problems
                    .iter()
                    .any(|problem| problem.starts_with("disableAllHooks")) =>
            {
                "Its settings turn every hook off with disableAllHooks".to_owned()
            }
            HooksState::NeedsRepair => "Connected, but incomplete or out of date".to_owned(),
        };
        let who = agent.who.clone();
        h_flex()
            .min_h(px(32.))
            .gap_4()
            .text_size(px(13.))
            .child(
                div()
                    .w(px(190.))
                    .flex_shrink_0()
                    .truncate()
                    .child(agent.name.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(12.5))
                    .text_color(ink.muted)
                    .child(about),
            )
            .children(agent.added.clone().map(|folder| {
                Button::new(("forget", at))
                    .ghost()
                    .small()
                    .label("Remove")
                    .tooltip("Lattice forgets this folder. Nothing in it changes")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_folders(
                            |home| beacon_core::accounts::remove_custom(home, &folder),
                            cx,
                        );
                    }))
            }))
            .child(
                Button::new(("connect", at))
                    .small()
                    .label(label)
                    .disabled(self.changing)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change(who.clone(), connect, false, cx);
                    })),
            )
    }

    fn plan(&self, who: &Who, connect: bool, text: &str, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let who = who.clone();
        v_flex()
            .gap_3()
            .p_3()
            .rounded(px(8.))
            .border_1()
            .border_color(ink.outline_strong)
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(ink.muted)
                    .child("This is what changes. The file is backed up first."),
            )
            .child(
                div()
                    .id("plan")
                    .max_h(px(220.))
                    .overflow_y_scroll()
                    .font_family(MONO_FONT)
                    .text_size(px(11.5))
                    .child(text.to_owned()),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("apply")
                            .primary()
                            .small()
                            .label(if connect { "Connect" } else { "Disconnect" })
                            .loading(self.changing)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.change(who.clone(), connect, true, cx);
                            })),
                    )
                    .child(
                        Button::new("cancel")
                            .ghost()
                            .small()
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plan = None;
                                cx.notify();
                            })),
                    ),
            )
    }

    fn engine(&self, config: LiveConfig, cx: &mut Context<Self>) -> Div {
        let set = |change: fn(u64) -> Request| {
            let hub = self.hub.clone();
            move |minutes: u64, cx: &mut App| {
                hub.update(cx, |hub, cx| hub.tell_beacon(change(minutes), cx));
            }
        };
        v_flex()
            .gap_3()
            .child(setting("Call it stalled after").child(segments(
                &STALLED,
                config.stall_minutes,
                cx,
                set(|minutes| Request::SetConfig {
                    stall_minutes: Some(minutes),
                    answer_unattended: None,
                    clear_finished_minutes: None,
                }),
            )))
            .child(setting("Clear finished after").child(segments(
                &CLEARED,
                config.clear_finished_minutes,
                cx,
                set(|minutes| Request::SetConfig {
                    stall_minutes: None,
                    answer_unattended: None,
                    clear_finished_minutes: Some(minutes),
                }),
            )))
            .child(
                setting("Headless sessions").child(
                    Switch::new("headless")
                        .small()
                        .label("Hold their requests for you to answer")
                        .checked(config.answer_unattended)
                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                            let on = *on;
                            this.hub.update(cx, |hub, cx| {
                                hub.tell_beacon(
                                    Request::SetConfig {
                                        stall_minutes: None,
                                        answer_unattended: Some(on),
                                        clear_finished_minutes: None,
                                    },
                                    cx,
                                );
                            });
                        })),
                ),
            )
    }

    fn away(&self, away: &away::Settings, cx: &mut Context<Self>) -> Div {
        let this = cx.weak_entity();
        let entity = this.clone();
        v_flex()
            .gap_3()
            .child(
                setting("When I am away").child(
                    Switch::new("away")
                        .small()
                        .label("Send what needs me to my phone")
                        .checked(away.enabled)
                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                            let on = *on;
                            this.change_away(|away| away.enabled = on, cx);
                        })),
                ),
            )
            .child(
                setting("Send it through")
                    .child(segments(
                        &[("ntfy", Service::Ntfy), ("Webhook", Service::Webhook)],
                        away.service,
                        cx,
                        move |service, cx| {
                            this.update(cx, |this, cx| {
                                this.change_away(|away| away.service = service, cx);
                            })
                            .ok();
                        },
                    ))
                    .child(div().flex_1().child(Input::new(&self.url).small())),
            )
            .child(
                setting("Access token")
                    .child(div().flex_1().child(Input::new(&self.token).small())),
            )
            .child(
                setting("Away means idle for")
                    .child(segments(
                        &away::IDLE_MINUTES,
                        away.idle_minutes,
                        cx,
                        move |minutes, cx| {
                            entity
                                .update(cx, |this, cx| {
                                    this.change_away(|away| away.idle_minutes = minutes, cx);
                                })
                                .ok();
                        },
                    ))
                    .child(
                        Button::new("test-away")
                            .small()
                            .label("Send a test")
                            .loading(self.testing)
                            .disabled(away.problem().is_some())
                            .on_click(cx.listener(|this, _, _, cx| this.test_away(cx))),
                    ),
            )
    }
}

fn whereabouts(live: &Live, settings: &Settings, home: &Path) -> String {
    match live.source {
        Source::Here if live.app_open => {
            "Inside Lattice. The Beacon app is open too and raises the alerts".to_owned()
        }
        Source::Here => "Inside Lattice".to_owned(),
        Source::Elsewhere if live.app_open => {
            "In the Beacon app, which also raises the alerts".to_owned()
        }
        Source::Elsewhere => "In another program on this PC".to_owned(),
        Source::Files => live.problem.clone().unwrap_or_else(|| {
            if !settings.beacon_inside {
                "Off, so only Claude Code sessions show live".to_owned()
            } else if beacon::is_connected(home) {
                "Starting".to_owned()
            } else {
                "Waiting for an agent. Connect one below".to_owned()
            }
        }),
    }
}

impl Render for BeaconSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let settings = hub.settings.clone();
        let config = hub.live.config;
        let running = hub.live.source != Source::Files;
        let whereabouts = whereabouts(&hub.live, &settings, &hub.paths.beacon);
        let agents = if wanted::setting("Connected agents", cx) {
            self.agents.as_slice()
        } else {
            &[]
        };
        settings_section("Beacon", cx)
            .child(
                setting("Beacon runs").child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .child(icon(
                            if running {
                                IconName::RadioTower
                            } else {
                                IconName::Unplug
                            },
                            13.,
                        ))
                        .child(whereabouts),
                ),
            )
            .child(
                setting("Without the app").child(
                    Switch::new("inside")
                        .small()
                        .label("Run Beacon inside Lattice when its app is closed")
                        .checked(settings.beacon_inside)
                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                            let on = *on;
                            this.keep(|settings| settings.beacon_inside = on, cx);
                            let host = this.hub.read(cx).host.clone();
                            this.hub.update(cx, |hub, cx| {
                                hub.in_background(
                                    move || {
                                        host.want(on);
                                        Ok(())
                                    },
                                    cx,
                                );
                                hub.watcher.wake();
                            });
                        })),
                ),
            )
            .children(agents.iter().enumerate().flat_map(|(at, agent)| {
                let plan = self
                    .plan
                    .as_ref()
                    .filter(|(who, ..)| *who == agent.who)
                    .map(|(who, connect, text)| self.plan(who, *connect, text, cx));
                [Some(self.agent(at, agent, cx)), plan]
                    .into_iter()
                    .flatten()
            }))
            .child(
                setting("Another Claude folder").child(
                    Button::new("add-claude")
                        .small()
                        .label("Add folder")
                        .tooltip("One that CLAUDE_CONFIG_DIR points to")
                        .on_click(cx.listener(|this, _, _, cx| this.add_folder(cx))),
                ),
            )
            .children(config.map(|config| self.engine(config, cx)))
            .map(|this| match &self.away {
                Ok(away) => this.child(self.away(away, cx)),
                Err(problem) => this.child(
                    setting("When I am away")
                        .child(div().flex_1().text_color(ink.danger).child(problem.clone())),
                ),
            })
    }
}
