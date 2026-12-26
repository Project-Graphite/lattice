use super::parts::{HubExt, ask_for_folders, button, picks, quiet, spawn_then};
use super::preferences::wanted;
use super::{Hub, agent_icon, icon, segments, setting, settings_section};
use crate::away::{self, Service};
use crate::beacon::{self, Source};
use crate::live::Live;
use crate::settings::Settings;
use crate::theme::{corner, ink, mono};
use beacon_cli::doctor::{self, HooksState, HooksStatus};
use beacon_cli::integrations::Integration;
use beacon_cli::{accounts, installer};
use beacon_core::Provider;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
enum Who {
    Claude(String),
    Other(Provider),
}

impl Who {
    fn agent(&self) -> Option<crate::agents::Agent> {
        match self {
            Self::Claude(_) => Some(crate::agents::Agent::Claude),
            Self::Other(Provider::Codex) => Some(crate::agents::Agent::Codex),
            Self::Other(Provider::Antigravity) => Some(crate::agents::Agent::Antigravity),
            Self::Other(_) => None,
        }
    }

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

const NO_TOKEN: &str = "Only if the address needs one";

pub struct BeaconSettings {
    hub: Entity<Hub>,
    agents: Vec<Agent>,
    plan: Option<(Who, bool, String)>,
    changing: bool,
    away: Result<away::Settings, String>,
    url: Entity<InputState>,
    token: Entity<InputState>,
    testing: bool,
    setting_up: bool,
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
                    NO_TOKEN
                })
        });
        let mut this = Self {
            _subscriptions: vec![
                cx.observe(&hub, |_, _, cx| cx.notify()),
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
            agents: Vec::new(),
            plan: None,
            changing: false,
            away,
            url,
            token,
            testing: false,
            setting_up: false,
            _reading: None,
        };
        this.read_agents(cx);
        this
    }

    fn read_agents(&mut self, cx: &mut Context<Self>) {
        let home = self.hub.read(cx).paths.beacon.clone();
        let reading = async move { agents(&home) };
        self._reading = Some(spawn_then(cx, reading, |this, agents, cx| {
            this.agents = agents;
            cx.notify();
        }));
    }

    fn change_folders(
        &mut self,
        change: impl FnOnce(&Path) -> Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        match change(&self.hub.read(cx).paths.beacon.clone()) {
            Ok(()) => self.read_agents(cx),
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

    fn change(&mut self, who: Who, connect: bool, apply: bool, cx: &mut Context<Self>) {
        self.changing = true;
        cx.notify();
        let changing = {
            let who = who.clone();
            async move { who.change(connect, apply) }
        };
        spawn_then(cx, changing, move |this, changed, cx| {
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
                Err(problem) => this.hub.fail(problem, cx),
            }
            cx.notify();
        })
        .detach();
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
                h_flex()
                    .w(px(190.))
                    .flex_shrink_0()
                    .gap_2()
                    .child(agent_icon(agent.who.agent(), 14.))
                    .child(div().min_w_0().truncate().child(agent.name.clone())),
            )
            .child(quiet(12.5, about, cx).flex_1().min_w_0())
            .children(agent.added.clone().map(|folder| {
                button(("forget", at), "Remove")
                    .ghost()
                    .tooltip("Lattice forgets this folder. Nothing in it changes")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_folders(
                            |home| beacon_core::accounts::remove_custom(home, &folder),
                            cx,
                        );
                    }))
            }))
            .child(
                button(("connect", at), label)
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
            .rounded(corner(8.))
            .border_1()
            .border_color(ink.outline_strong)
            .child(quiet(
                12.5,
                "This is what changes. The file is backed up first.",
                cx,
            ))
            .child(
                div()
                    .id("plan")
                    .max_h(px(220.))
                    .overflow_y_scroll()
                    .font_family(mono(cx))
                    .text_size(px(11.5))
                    .child(text.to_owned()),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        button("apply", if connect { "Connect" } else { "Disconnect" })
                            .primary()
                            .loading(self.changing)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.change(who.clone(), connect, true, cx);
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

    fn away(&self, away: &away::Settings, cx: &mut Context<Self>) -> Div {
        let rows = v_flex().gap_3().child(
            setting("When I am away").child(
                Switch::new("away")
                    .small()
                    .label("Send what needs me to my phone")
                    .checked(away.enabled)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
                        this.setting_up = on;
                        this.change_away(|away| away.enabled = on, cx);
                    })),
            ),
        );
        if !(away.enabled || self.setting_up || wanted::searching(cx)) {
            return rows;
        }
        rows.child(
            setting("Send it through")
                .child(segments(
                    &[("ntfy", Service::Ntfy), ("Webhook", Service::Webhook)],
                    away.service,
                    cx,
                    picks(cx, |this: &mut Self, service, cx| {
                        this.change_away(|away| away.service = service, cx);
                    }),
                ))
                .child(div().flex_1().child(Input::new(&self.url).small())),
        )
        .child(
            setting("Access token")
                .child(div().flex_1().child(Input::new(&self.token).small()))
                .children(self.has_token().then(|| {
                    button("forget-token", "Remove")
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.change_away(|away| away.token.clear(), cx);
                            this.empty_token(window, cx);
                        }))
                })),
        )
        .child(
            setting("Away means idle for")
                .child(segments(
                    &away::IDLE_MINUTES,
                    away.idle_minutes,
                    cx,
                    picks(cx, |this: &mut Self, minutes, cx| {
                        this.change_away(|away| away.idle_minutes = minutes, cx);
                    }),
                ))
                .child(
                    button("test-away", "Send a test")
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
                    button("add-claude", "Add folder")
                        .tooltip("One that CLAUDE_CONFIG_DIR points to")
                        .on_click(cx.listener(|this, _, _, cx| this.add_folder(cx))),
                ),
            )
            .map(|this| match &self.away {
                Ok(away) => this.child(self.away(away, cx)),
                Err(problem) => this.child(
                    setting("When I am away")
                        .child(div().flex_1().text_color(ink.danger).child(problem.clone())),
                ),
            })
    }
}
