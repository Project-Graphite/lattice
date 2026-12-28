use super::connect::plan_box;
use super::parts::{button, dispatches, quiet, spawn_then};
use super::workspace::{SetUp, SetUpAgents};
use super::{Hub, agent_icon, heading, icon, tool};
use crate::agents::Agent;
use crate::connecting::{Who, files_changed};
use crate::installing::{self, SignIn};
use crate::theme::{corner, ink};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Missing,
    Unread,
    Silent,
    SignedOut,
    Unconnected,
    Ready,
}

impl Stage {
    fn of(is_installed: bool, signed: Option<SignIn>, can_connect: Option<bool>) -> Self {
        match (signed, can_connect) {
            _ if !is_installed => Self::Missing,
            (Some(SignIn::Silent), _) => Self::Silent,
            (Some(SignIn::Out), _) => Self::SignedOut,
            (None, _) | (_, None) => Self::Unread,
            (_, Some(true)) => Self::Unconnected,
            (_, Some(false)) => Self::Ready,
        }
    }

    pub fn act(self) -> Option<&'static str> {
        match self {
            Self::Missing => Some("Install"),
            Self::Silent => Some("Try again"),
            Self::SignedOut => Some("Sign in"),
            Self::Unconnected => Some("Connect"),
            Self::Unread | Self::Ready => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Missing {
    AnyAgent,
    SignIn(Agent),
    Connection(Agent),
}

impl Missing {
    fn key(self) -> String {
        match self {
            Self::AnyAgent => "no-agent".to_owned(),
            Self::SignIn(agent) => format!("signed-out/{}", agent.key()),
            Self::Connection(agent) => format!("not-connected/{}", agent.key()),
        }
    }
}

impl Hub {
    pub fn ask_sign_in(&mut self, agent: Agent, cx: &mut Context<Self>) {
        let at = agent as usize;
        let program = self.programs[at].clone().filter(|_| self.on(agent.key()));
        let Some(program) = program else {
            self.signed[at] = None;
            return;
        };
        if self.signed[at] == Some(SignIn::Silent) {
            self.signed[at] = None;
        }
        let home = self.paths.home.clone();
        let looking = async move { installing::look(agent, &program, &home) };
        self.asking[at] = Some(spawn_then(cx, looking, move |this, signed, cx| {
            this.asking[at] = None;
            this.signed[at] = Some(signed);
            cx.notify();
        }));
        cx.notify();
    }

    pub fn reached(&self, agent: Agent, can_connect: Option<bool>) -> Stage {
        let at = agent as usize;
        Stage::of(self.programs[at].is_some(), self.signed[at], can_connect)
    }

    pub fn stage(&self, agent: Agent, cx: &App) -> Stage {
        let connect = self.connect.read(cx);
        let is_read = connect.is_read || !self.connects();
        let mut connectable = connect.connectable(self);
        let can_connect = connectable.any(|known| known.who.agent() == Some(agent));
        self.reached(agent, is_read.then_some(can_connect))
    }

    pub fn missing(&self, cx: &App) -> Vec<Missing> {
        let mut missing = Vec::new();
        if self.has_no_agent() {
            missing.push(Missing::AnyAgent);
        }
        let connect = self.connect.read(cx);
        missing.extend(
            self.agents()
                .filter_map(|agent| match self.stage(agent, cx) {
                    Stage::SignedOut => Some(Missing::SignIn(agent)),
                    Stage::Unconnected if !connect.offered(self, agent).is_empty() => {
                        Some(Missing::Connection(agent))
                    }
                    _ => None,
                }),
        );
        missing.retain(|one| !self.state.hidden_notices.contains(&one.key()));
        missing
    }

    fn dismiss(&mut self, missing: Missing, cx: &mut Context<Self>) {
        if let Missing::Connection(agent) = missing {
            let whom = self.connect.read(cx).offered(self, agent);
            let keys = whom.iter().map(|known| known.who.key()).collect::<Vec<_>>();
            self.state.left_unconnected.extend(keys);
        } else {
            self.state.hidden_notices.insert(missing.key());
        }
        self.save_state(cx);
        cx.notify();
    }
}

fn entry(hub: &Entity<Hub>, missing: Missing, cx: &App) -> Div {
    let ink = ink(cx);
    let this = hub.read(cx);
    let id = |part: &str| SharedString::from(format!("{part}/{}", missing.key()));
    let connect = this.connect.read(cx);
    let mut plans = None;
    let (glyph, name, about, acts) = match missing {
        Missing::AnyAgent => (
            icon(IconName::Bot, 16.),
            "No agent is installed yet".to_owned(),
            None,
            vec![button(id("act"), "Set up").on_click(dispatches(SetUpAgents))],
        ),
        Missing::SignIn(agent) => (
            agent_icon(Some(agent), 16.),
            agent.name().to_owned(),
            Some("Signed out".to_owned()),
            vec![button(id("act"), "Sign in").on_click(dispatches(SetUp(agent)))],
        ),
        Missing::Connection(agent) => {
            let offered = connect.offered(this, agent);
            let whom = || offered.iter().map(|known| known.who.clone());
            let mut files = offered.iter().map(|known| files_changed(known));
            let (shown, all): (Vec<Who>, Vec<Who>) = (whom().collect(), whom().collect());
            let (show, change) = (this.connect.clone(), this.connect.clone());
            plans = connect.plans_of(agent);
            (
                agent_icon(Some(agent), 16.),
                agent.name().to_owned(),
                Some(format!(
                    "{}, so you can't answer it here. Adds hooks to {}, backed up first",
                    match offered.len() {
                        1 => "Not connected".to_owned(),
                        count => format!("{count} accounts not connected"),
                    },
                    files.next().unwrap_or_default()
                )),
                vec![
                    button(
                        id("plans"),
                        if plans.is_some() {
                            "Hide changes"
                        } else {
                            "Preview changes"
                        },
                    )
                    .ghost()
                    .disabled(connect.changing)
                    .on_click(move |_, _, cx| {
                        show.update(cx, |this, cx| this.show_plans(agent, shown.clone(), cx));
                    }),
                    button(id("act"), "Connect")
                        .loading(connect.changing)
                        .on_click(move |_, _, cx| {
                            change.update(cx, |this, cx| this.change(all.clone(), true, cx));
                        }),
                ],
            )
        }
    };
    let dismissed = hub.clone();
    v_flex()
        .bg(ink.background)
        .child(
            h_flex()
                .min_h(px(48.))
                .flex_wrap()
                .px_4()
                .py_2()
                .gap_3()
                .child(glyph)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w(px(120.))
                        .child(name)
                        .children(about.map(|about| quiet(12., about, cx))),
                )
                .child(h_flex().ml_auto().gap_3().children(acts).child(
                    tool(id("dismiss"), IconName::Close, "Don't show again").on_click(
                        move |_, _, cx| dismissed.update(cx, |hub, cx| hub.dismiss(missing, cx)),
                    ),
                )),
        )
        .children(plans.map(|plans| {
            div()
                .px_4()
                .pb_4()
                .child(plan_box("connect-plans", plans.to_owned(), cx))
        }))
}

pub fn list(hub: &Entity<Hub>, cx: &App) -> Option<Div> {
    let missing = hub.read(cx).missing(cx);
    let ink = ink(cx);
    (!missing.is_empty()).then(|| {
        v_flex()
            .gap_3()
            .child(heading("Finish setting up", cx))
            .child(
                v_flex()
                    .border_1()
                    .border_color(ink.outline_strong)
                    .bg(ink.outline_strong)
                    .gap(px(1.))
                    .rounded(corner(10.))
                    .overflow_hidden()
                    .text_size(px(13.5))
                    .children(missing.into_iter().map(|one| entry(hub, one, cx))),
            )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connecting;
    use crate::ui::session::tests::Told;
    use beacon_cli::doctor::{HooksState, HooksStatus};
    use beacon_core::Provider;
    use gpui_kit::TestAppContext;
    use std::prelude::v1::test;

    #[test]
    fn each_agent_is_asked_only_for_its_next_step() {
        let of = |signed, can_connect| Stage::of(true, signed, can_connect);
        assert_eq!(Stage::of(false, None, Some(true)), Stage::Missing);
        assert_eq!(
            Stage::of(false, Some(SignIn::In), Some(true)),
            Stage::Missing
        );
        assert_eq!(of(None, Some(true)), Stage::Unread);
        assert_eq!(of(Some(SignIn::In), None), Stage::Unread);
        assert_eq!(of(Some(SignIn::Silent), None), Stage::Silent);
        assert_eq!(of(Some(SignIn::Out), Some(true)), Stage::SignedOut);
        assert_eq!(of(Some(SignIn::In), Some(true)), Stage::Unconnected);
        assert_eq!(of(Some(SignIn::In), Some(false)), Stage::Ready);
    }

    #[gpui_kit::test]
    fn each_missing_thing_is_named_until_it_is_dismissed(cx: &mut TestAppContext) {
        let told = Told::new("missing", cx);
        told.hub.update(told.cx, |hub, cx| {
            let named = |hub: &Hub, cx: &App| hub.missing(cx);
            hub.programs = [const { None }; 3];
            hub.installed.clear();
            assert_eq!(named(hub, cx), [Missing::AnyAgent]);
            hub.dismiss(Missing::AnyAgent, cx);
            assert!(named(hub, cx).is_empty() && hub.lacks_an_agent());

            hub.programs[1] = Some("made-up".into());
            hub.programs[2] = Some("made-up".into());
            hub.installed = vec![Agent::Codex, Agent::Antigravity];
            assert!(named(hub, cx).is_empty(), "nothing is known yet");
            hub.signed = [None, Some(SignIn::Out), Some(SignIn::Silent)];
            assert_eq!(named(hub, cx), [Missing::SignIn(Agent::Codex)]);
            hub.signed[2] = Some(SignIn::Out);
            hub.dismiss(Missing::SignIn(Agent::Codex), cx);
            assert_eq!(named(hub, cx), [Missing::SignIn(Agent::Antigravity)]);
            hub.switch_feature("antigravity", false, cx);
            assert!(named(hub, cx).is_empty());
            hub.switch_feature("antigravity", true, cx);
            hub.signed[2] = Some(SignIn::In);
            assert!(named(hub, cx).is_empty());
        });
        told.end();
    }

    #[gpui_kit::test]
    fn an_unconnected_agent_is_named_until_not_now(cx: &mut TestAppContext) {
        let told = Told::new("missing-connection", cx);
        told.hub.update(told.cx, |hub, cx| {
            hub.programs[1] = Some("made-up".into());
            hub.installed = vec![Agent::Codex];
            hub.signed = [None, Some(SignIn::In), None];
            hub.connect.update(cx, |connect, _| {
                connect.agents = [unconnected(Provider::Codex), unconnected(Provider::Copilot)]
                    .into_iter()
                    .collect();
            });
            assert_eq!(hub.stage(Agent::Codex, cx), Stage::Unconnected);
            assert_eq!(hub.missing(cx), [Missing::Connection(Agent::Codex)]);
            hub.dismiss(Missing::Connection(Agent::Codex), cx);
            assert!(hub.missing(cx).is_empty());
            assert!(hub.state.left_unconnected.contains("codex"));
            hub.state.left_unconnected.clear();
            hub.switch_feature("beacon", false, cx);
            assert!(hub.missing(cx).is_empty());
            assert_eq!(hub.stage(Agent::Codex, cx), Stage::Ready);
        });
        told.end();
    }

    fn unconnected(provider: Provider) -> connecting::Agent {
        connecting::Agent {
            who: Who::Other(provider),
            name: provider.key().to_owned(),
            status: HooksStatus {
                state: HooksState::NotInstalled,
                settings_path: "hooks.json".into(),
                problems: Vec::new(),
                warnings: Vec::new(),
            },
            is_trusted: true,
            added: None,
        }
    }
}
