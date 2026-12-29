use super::Hub;
use super::parts::spawn_then;
use crate::agents::{self, accounts};
use crate::connecting::{self, Agent, Who, plan_text};
use crate::theme::mono;
use crate::ui::scroll::{Scrolled, Scrolls};
use gpui_kit::*;
use std::path::PathBuf;
use std::rc::Rc;

pub struct Connect {
    hub: WeakEntity<Hub>,
    home: PathBuf,
    beacon: PathBuf,
    pub agents: Rc<[Agent]>,
    pub changing: bool,
    plans: Option<(agents::Agent, String)>,
    pub is_read: bool,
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
            beacon,
            agents: Rc::default(),
            changing: false,
            plans: None,
            is_read: !accounts::is_own(&home),
            home,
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
            this.is_read = true;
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
                        hub.say("Connected. Restart any agents already running", cx);
                    }
                })
                .ok();
            cx.notify();
        })
        .detach();
    }

    pub fn plans_of(&self, agent: agents::Agent) -> Option<&str> {
        let (whose, plans) = self.plans.as_ref()?;
        (*whose == agent).then_some(plans)
    }

    pub fn show_plans(&mut self, agent: agents::Agent, whom: Vec<Who>, cx: &mut Context<Self>) {
        if self.plans.take().is_some_and(|(whose, _)| whose == agent) {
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
        spawn_then(cx, reading, move |this, plans, cx| {
            this.plans = Some((agent, plans));
            cx.notify();
        })
        .detach();
    }

    pub fn connectable<'a>(&'a self, hub: &'a Hub) -> impl Iterator<Item = &'a Agent> {
        self.agents.iter().filter(|agent| {
            let known = agent.who.agent();
            hub.connects()
                && known.is_some_and(|known| hub.agents().any(|agent| agent == known))
                && agent.can_connect()
        })
    }

    pub fn offered<'a>(&'a self, hub: &'a Hub, of: agents::Agent) -> Vec<&'a Agent> {
        self.connectable(hub)
            .filter(|agent| agent.who.agent() == Some(of))
            .filter(|agent| !hub.state.left_unconnected.contains(&agent.who.key()))
            .collect()
    }
}

pub fn plan_box(id: &'static str, text: String, cx: &App) -> Scrolled<Stateful<Div>> {
    div()
        .id(id)
        .max_h(px(220.))
        .pr_3()
        .scrolls()
        .font_family(mono(cx))
        .text_size(px(11.5))
        .child(text)
}
