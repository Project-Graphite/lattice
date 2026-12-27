use super::parts::{button, quiet, spawn_then};
use super::{Hub, agent_icon, heading};
use crate::agents::accounts;
use crate::connecting::{self, Agent, Who, files_changed, plan_text};
use crate::theme::{corner, ink, mono};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::*;
use std::path::PathBuf;
use std::rc::Rc;

pub struct Connect {
    hub: WeakEntity<Hub>,
    home: PathBuf,
    beacon: PathBuf,
    pub agents: Rc<[Agent]>,
    pub changing: bool,
    plans: Option<String>,
    _reading: Option<Task<()>>,
}

impl Connect {
    pub fn new(
        hub: WeakEntity<Hub>,
        home: PathBuf,
        beacon: PathBuf,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            hub,
            home,
            beacon,
            agents: Rc::default(),
            changing: false,
            plans: None,
            _reading: None,
        };
        this.read(cx);
        this
    }

    pub fn read(&mut self, cx: &mut Context<Self>) {
        if !accounts::is_own(&self.home) {
            return;
        }
        let (beacon, home) = (self.beacon.clone(), self.home.clone());
        let reading = async move { connecting::agents(&beacon, &home) };
        self._reading = Some(spawn_then(cx, reading, |this, agents, cx| {
            this.agents = agents.into();
            cx.notify();
        }));
    }

    pub fn ask(
        &mut self,
        who: Who,
        connect: bool,
        cx: &mut Context<Self>,
    ) -> Task<Result<String, String>> {
        let home = self.home.clone();
        cx.background_spawn(async move {
            who.change(connect, false, &home)
                .map(|report| plan_text(&report))
        })
    }

    pub fn change(&mut self, whom: Vec<Who>, connect: bool, cx: &mut Context<Self>) {
        self.changing = true;
        cx.notify();
        let home = self.home.clone();
        let changing = {
            let whom = whom.clone();
            async move {
                let changes = whom.iter().map(|who| who.change(connect, true, &home));
                changes.filter_map(Result::err).collect::<Vec<_>>()
            }
        };
        spawn_then(cx, changing, move |this, problems, cx| {
            this.changing = false;
            this.plans = None;
            this.read(cx);
            this.hub
                .update(cx, |hub, cx| {
                    for who in &whom {
                        if connect {
                            hub.state.left_unconnected.remove(&who.key());
                        } else {
                            hub.state.left_unconnected.insert(who.key());
                        }
                    }
                    hub.save_state(cx);
                    hub.watcher.wake();
                    if !problems.is_empty() {
                        hub.fail(problems.join("\n"), cx);
                    } else if connect {
                        hub.say("Connected. Restart the agents that are already open", cx);
                    }
                })
                .ok();
            cx.notify();
        })
        .detach();
    }

    fn leave(&mut self, whom: &[Who], cx: &mut Context<Self>) {
        self.hub
            .update(cx, |hub, cx| {
                hub.state.left_unconnected.extend(whom.iter().map(Who::key));
                hub.save_state(cx);
            })
            .ok();
        cx.notify();
    }

    fn show_plans(&mut self, whom: Vec<Who>, cx: &mut Context<Self>) {
        if self.plans.take().is_some() {
            return cx.notify();
        }
        let home = self.home.clone();
        let reading = async move {
            whom.iter()
                .map(|who| match who.change(true, false, &home) {
                    Ok(report) => plan_text(&report),
                    Err(problem) => problem,
                })
                .collect::<Vec<_>>()
                .join("\n\n")
        };
        spawn_then(cx, reading, |this, plans, cx| {
            this.plans = Some(plans);
            cx.notify();
        })
        .detach();
    }

    pub fn is_read(&self, hub: &Hub) -> bool {
        !self.agents.is_empty() || !hub.connects() || !accounts::is_own(&self.home)
    }

    pub fn connectable<'a>(&'a self, hub: &'a Hub) -> impl Iterator<Item = &'a Agent> {
        self.agents.iter().filter(|agent| {
            let known = agent.who.agent();
            hub.connects()
                && known.is_some_and(|known| hub.agents().any(|agent| agent == known))
                && agent.can_connect()
        })
    }

    fn offered<'a>(&'a self, hub: &'a Hub) -> Vec<&'a Agent> {
        self.connectable(hub)
            .filter(|agent| !hub.state.left_unconnected.contains(&agent.who.key()))
            .collect()
    }
}

pub fn plan_box(id: &'static str, text: String, cx: &App) -> Stateful<Div> {
    div()
        .id(id)
        .max_h(px(220.))
        .overflow_y_scroll()
        .font_family(mono(cx))
        .text_size(px(11.5))
        .child(text)
}

pub fn card(connect: &Entity<Connect>, hub: &Hub, cx: &App) -> Option<Div> {
    let ink = ink(cx);
    let this = connect.read(cx);
    let offered = this.offered(hub);
    if offered.is_empty() {
        return None;
    }
    let whom = || offered.iter().map(|agent| agent.who.clone()).collect();
    let (all, shown, left): (Vec<Who>, Vec<Who>, Vec<Who>) = (whom(), whom(), whom());
    let rows = offered.iter().map(|agent| {
        let file = hub.beside(&agent.status.settings_path);
        h_flex()
            .h(px(44.))
            .px_4()
            .gap_3()
            .bg(ink.background)
            .child(agent_icon(agent.who.agent(), 16.))
            .child(div().flex_shrink_0().child(agent.name.clone()))
            .child(div().flex_1())
            .child(
                quiet(12., format!("{} in {file}", files_changed(agent)), cx)
                    .min_w_0()
                    .truncate(),
            )
    });
    let (change, show, leave) = (connect.clone(), connect.clone(), connect.clone());
    Some(
        v_flex()
            .gap_3()
            .child(heading("Connect your agents", cx))
            .child(
                v_flex()
                    .border_1()
                    .border_color(ink.outline_strong)
                    .bg(ink.outline_strong)
                    .gap(px(1.))
                    .rounded(corner(10.))
                    .overflow_hidden()
                    .text_size(px(13.5))
                    .children(rows)
                    .children(this.plans.clone().map(|plans| {
                        div()
                            .p_4()
                            .bg(ink.background)
                            .child(plan_box("connect-plans", plans, cx))
                    }))
                    .child(
                        h_flex()
                            .flex_wrap()
                            .px_4()
                            .py_3()
                            .gap_2()
                            .bg(ink.background)
                            .child(
                                quiet(
                                    12.5,
                                    "See what they do live and answer them here. Lattice adds its hooks to these files and keeps a backup.",
                                    cx,
                                )
                                .flex_1()
                                .min_w(px(260.)),
                            )
                            .child(
                                button("show-plans", if this.plans.is_some() { "Hide the changes" } else { "Show the changes" })
                                    .ghost()
                                    .disabled(this.changing)
                                    .on_click(move |_, _, cx| {
                                        show.update(cx, |this, cx| this.show_plans(shown.clone(), cx));
                                    }),
                            )
                            .child(
                                button("leave-unconnected", "Not now")
                                    .ghost()
                                    .disabled(this.changing)
                                    .on_click(move |_, _, cx| {
                                        leave.update(cx, |this, cx| this.leave(&left, cx));
                                    }),
                            )
                            .child(
                                button("connect-all", "Connect")
                                    .primary()
                                    .loading(this.changing)
                                    .on_click(move |_, _, cx| {
                                        change.update(cx, |this, cx| this.change(all.clone(), true, cx));
                                    }),
                            ),
                    ),
            ),
    )
}
