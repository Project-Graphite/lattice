use super::SetupPage;
use crate::agents::Agent;
use crate::connecting::{self, Who};
use crate::theme::{corner, ink};
use crate::ui::connect::plan_box;
use crate::ui::missing::Stage;
use crate::ui::parts::{HubExt, after, ask_for_folders, button, quiet};
use crate::ui::workspace::SetUp;
use crate::ui::{agent_icon, icon, motion, setting, settings_row, wanted};
use beacon_cli::doctor::HooksState;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::*;
use std::path::Path;

fn standing(known: &connecting::Agent) -> (&'static str, &'static str, bool) {
    match known.status.state {
        HooksState::Installed if !known.is_trusted => (
            "Connected. Codex doesn't trust the hooks yet",
            "Trust",
            true,
        ),
        HooksState::Installed => ("Connected", "Disconnect", false),
        HooksState::NotInstalled => ("Not connected", "Connect", true),
        HooksState::NeedsRepair if known.turns_hooks_off() => {
            ("All hooks are disabled by disableAllHooks", "Repair", true)
        }
        HooksState::NeedsRepair => ("Connected, but incomplete or out of date", "Repair", true),
    }
}

impl SetupPage {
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

    fn known(&self, agent: Option<Agent>, name: &str, cx: &App) -> Vec<(usize, SharedString)> {
        if !wanted::setting(name, cx) || !self.hub.read(cx).on("beacon") {
            return Vec::new();
        }
        let known = self.connect.read(cx).agents.iter().enumerate();
        known
            .filter(|(_, known)| known.who.agent() == agent)
            .map(|(at, known)| (at, known.name.clone().into()))
            .collect()
    }

    fn connector(&self, at: usize, cx: &mut Context<Self>) -> Button {
        let connect = self.connect.read(cx);
        let (_, label, connects) = standing(&connect.agents[at]);
        let (who, is_changing) = (connect.agents[at].who.clone(), connect.changing);
        button(("connect", at), label)
            .disabled(is_changing)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.ask(who.clone(), connects, cx);
            }))
    }

    fn plan(&self, at: usize, cx: &mut Context<Self>) -> Option<Div> {
        let who = self.connect.read(cx).agents[at].who.clone();
        let (_, connect, text) = self.plan.as_ref().filter(|(whose, ..)| *whose == who)?;
        let connect = *connect;
        Some(
            v_flex()
                .mb_3()
                .gap_3()
                .p_3()
                .rounded(corner(8.))
                .border_1()
                .border_color(ink(cx).outline_strong)
                .child(quiet(
                    12.5,
                    "Review the changes below. Lattice backs up the file first.",
                    cx,
                ))
                .child(plan_box("plan", text.clone(), cx))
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
                ),
        )
    }

    pub(super) fn connections(&self, agent: Agent, cx: &mut Context<Self>) -> Div {
        let known = self.known(Some(agent), "Connection", cx);
        let is_alone = known.len() == 1;
        let rows = known.into_iter().map(|(at, name)| {
            let known = &self.connect.read(cx).agents[at];
            let (about, ..) = standing(known);
            let added = known.added.clone();
            let name = if is_alone { "Connection".into() } else { name };
            v_flex()
                .child(
                    settings_row(cx)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w(px(200.))
                                .gap_0p5()
                                .child(name)
                                .child(quiet(12., about, cx)),
                        )
                        .children(added.map(|folder| {
                            button(("forget", at), "Remove")
                                .ghost()
                                .tooltip("Remove folder from list. Contents stay unchanged")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.change_folders(
                                        |home| beacon_core::accounts::remove_custom(home, &folder),
                                        cx,
                                    );
                                }))
                        }))
                        .child(self.connector(at, cx)),
                )
                .children(self.plan(at, cx))
        });
        let rows = rows.collect::<Vec<_>>();
        let has_folders = agent == Agent::Claude && self.hub.read(cx).on("beacon");
        v_flex().children(rows).children(has_folders.then(|| {
            setting("Another Claude folder").child(
                button("add-claude", "Add folder")
                    .tooltip("Folder specified by CLAUDE_CONFIG_DIR")
                    .on_click(cx.listener(|this, _, _, cx| this.add_folder(cx))),
            )
        }))
    }

    pub(super) fn copilot(&self, cx: &mut Context<Self>) -> Vec<Div> {
        let known = self.known(None, "GitHub Copilot", cx).into_iter();
        known
            .map(|(at, name)| {
                let (about, ..) = standing(&self.connect.read(cx).agents[at]);
                v_flex()
                    .child(
                        settings_row(cx)
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_3()
                                    .child(div().w(px(14.)))
                                    .child(agent_icon(None, 16.))
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_0p5()
                                            .child(name)
                                            .child(quiet(12., about, cx)),
                                    ),
                            )
                            .child(self.connector(at, cx)),
                    )
                    .children(self.plan(at, cx))
            })
            .collect()
    }

    pub(super) fn state(
        &self,
        agent: Agent,
        is_open: bool,
        cx: &mut Context<Self>,
    ) -> (&'static str, Div) {
        let stage = self.hub.read(cx).stage(agent, cx);
        let mut known = self.connect.read(cx).agents.iter();
        let connectable =
            known.position(|known| known.who.agent() == Some(agent) && known.can_connect());
        let about = match (stage, connectable) {
            (Stage::Missing, _) => "Not installed",
            (Stage::Unread, _) => "Checking",
            (Stage::Silent, _) => "Didn't answer",
            (Stage::SignedOut, _) => "Signed out",
            (Stage::Unconnected, Some(at)) => standing(&self.connect.read(cx).agents[at]).0,
            (Stage::Unconnected | Stage::Ready, _) => "Ready",
        };
        let label = match (stage, connectable) {
            (Stage::Unconnected, _) if is_open => None,
            (Stage::Unconnected, Some(at)) => Some(standing(&self.connect.read(cx).agents[at]).1),
            _ => stage.act(),
        };
        let id = SharedString::from(format!("set-up-{}", agent.key()));
        let act = label.map(|label| {
            button(id, label).on_click(cx.listener(move |this, _, window, cx| match stage {
                Stage::Silent => this.hub.update(cx, |hub, cx| hub.ask_sign_in(agent, cx)),
                Stage::Unconnected => {
                    this.open(agent, cx);
                    if let Some(at) = connectable {
                        let who = this.connect.read(cx).agents[at].who.clone();
                        this.ask(who, true, cx);
                    }
                }
                _ => window.dispatch_action(Box::new(SetUp(agent)), cx),
            }))
        });
        let mark = match stage {
            Stage::Unread => Some(motion::working(ink(cx).muted).into_any_element()),
            Stage::Ready => Some(
                icon(IconName::Check, 14.)
                    .text_color(ink(cx).positive)
                    .into_any_element(),
            ),
            _ => None,
        };
        (about, h_flex().flex_shrink_0().children(mark).children(act))
    }
}
