use super::connect::Connect;
use super::desk::Desk;
use super::missing::Stage;
use super::motion::working;
use super::parts::{ask_for_folders, button, dispatches, one_line, picks, quiet};
use super::workspace::SetUpAgents;
use super::{Hub, HubEvent, Open, agent_icon, icon, segments};
use crate::agents::Agent;
use crate::connecting::{Who, files_changed};
use crate::files;
use crate::installing;
use crate::lsp::servers::editor_of;
use crate::terminal::{Launch, Terminal, TerminalEvent};
use crate::theme::{corner, ink, mono};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::{Disableable, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::Path;
use std::time::Duration;

const LOOKS_AGAIN: Duration = Duration::from_secs(2);

pub fn bind_keys(cx: &mut App) {
    let typing = Some("Dialog > Terminal && Running");
    cx.bind_keys([
        KeyBinding::new("enter", NoAction, typing),
        KeyBinding::new("escape", NoAction, typing),
    ]);
}

struct Running {
    agent: Agent,
    from: Stage,
    terminal: Entity<Terminal>,
    has_ended: bool,
    _heard: Subscription,
    _looking: Task<()>,
}

pub struct Closed;

impl EventEmitter<Closed> for Welcome {}

pub struct Welcome {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    connect: Entity<Connect>,
    shows_command: Option<Agent>,
    running: Option<Running>,
    picked: Option<Agent>,
    problem: Option<SharedString>,
    _observations: [Subscription; 4],
}

impl Welcome {
    pub fn new(desk: Entity<Desk>, cx: &mut Context<Self>) -> Self {
        let hub = desk.read(cx).hub.clone();
        let connect = hub.read(cx).connect.clone();
        Self {
            _observations: [
                cx.observe(&hub, |this, _, cx| {
                    this.settle(cx);
                    cx.notify();
                }),
                cx.observe(&connect, |_, _, cx| cx.notify()),
                cx.observe(&desk, |_, _, cx| cx.notify()),
                cx.subscribe(&hub, |this, _, event, cx| {
                    if let HubEvent::Said(problem, true) = event {
                        this.problem = Some(problem.clone());
                        cx.notify();
                    }
                }),
            ],
            shows_command: None,
            running: None,
            picked: None,
            problem: None,
            hub,
            desk,
            connect,
        }
    }

    pub fn look(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        self.hub.update(cx, |hub, cx| {
            for agent in Agent::ALL {
                hub.ask_sign_in(agent, cx);
            }
            hub.look_for_agents(cx);
        });
    }

    fn settle(&mut self, cx: &App) {
        let is_done = |running: &Running| {
            running.has_ended
                && self.hub.read(cx).reached(running.agent, Some(false)) != running.from
        };
        if self.running.as_ref().is_some_and(is_done) {
            self.running = None;
        }
    }

    fn unconnected(&self, agent: Agent, cx: &App) -> Vec<(Who, String)> {
        self.connect
            .read(cx)
            .connectable(self.hub.read(cx))
            .filter(|known| known.who.agent() == Some(agent))
            .map(|known| (known.who.clone(), files_changed(known)))
            .collect()
    }

    fn stages(&self, cx: &App) -> Vec<(Agent, Stage)> {
        let hub = self.hub.read(cx);
        let agents = Agent::ALL.into_iter().filter(|agent| hub.on(agent.key()));
        agents.map(|agent| (agent, hub.stage(agent, cx))).collect()
    }

    pub fn has_everything(&self, cx: &App) -> Option<bool> {
        let stages = self.stages(cx);
        let all = |wanted: &[Stage]| stages.iter().all(|(_, stage)| wanted.contains(stage));
        match all(&[Stage::Ready]) {
            false if all(&[Stage::Ready, Stage::Unread]) => None,
            has_everything => Some(has_everything),
        }
    }

    pub fn is_running(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|running| !running.has_ended)
    }

    fn run(
        &mut self,
        agent: Agent,
        launch: Result<Launch, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.shows_command = None;
        let opened = launch.and_then(|launch| {
            Terminal::open(launch, &self.hub.read(cx).settings.clone(), cx)
                .map_err(|error| format!("Couldn't start terminal: {error}"))
        });
        let terminal = match opened {
            Ok(terminal) => terminal,
            Err(problem) => return self.hub.update(cx, |hub, cx| hub.fail(problem, cx)),
        };
        window.focus(&terminal.focus_handle(cx), cx);
        self.running = Some(Running {
            agent,
            from: self.hub.read(cx).reached(agent, Some(false)),
            has_ended: false,
            _heard: cx.subscribe(&terminal, |this, _, event, cx| match event {
                TerminalEvent::Exited => {
                    if let Some(running) = &mut this.running {
                        running.has_ended = true;
                    }
                    this.look(cx);
                    cx.notify();
                }
                TerminalEvent::OpenUrl(url) if !Path::new(url).is_absolute() => cx.open_url(url),
                _ => {}
            }),
            _looking: cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(LOOKS_AGAIN).await;
                    let looked = this.update(cx, |this, cx| {
                        if this.is_running() {
                            this.hub.update(cx, |hub, cx| hub.look_for_agents(cx));
                        }
                    });
                    if looked.is_err() {
                        break;
                    }
                }
            }),
            terminal,
        });
        window.refresh();
        cx.notify();
    }

    fn act(&mut self, agent: Agent, stage: Stage, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        match stage {
            Stage::Missing => {
                self.running = None;
                self.shows_command = Some(agent);
                cx.notify();
            }
            Stage::SignedOut => {
                let launch = installing::sign_in(agent, &self.hub.read(cx).paths.home);
                self.run(agent, launch, window, cx);
            }
            Stage::Unconnected => {
                let whom = self.unconnected(agent, cx).into_iter();
                let whom = whom.map(|(who, _)| who).collect();
                self.connect
                    .update(cx, |connect, cx| connect.change(whom, true, cx));
            }
            Stage::Silent => self.hub.update(cx, |hub, cx| hub.ask_sign_in(agent, cx)),
            Stage::Unread | Stage::Ready => {}
        }
    }

    pub fn set_up(&mut self, agent: Agent, window: &mut Window, cx: &mut Context<Self>) {
        let stage = self.hub.read(cx).reached(agent, Some(false));
        self.act(agent, stage, window, cx);
    }

    #[cfg(test)]
    pub fn shows_command(&self) -> Option<Agent> {
        self.shows_command
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish(cx);
        window.close_dialog(cx);
    }

    pub fn finish(&mut self, cx: &mut Context<Self>) {
        self.shows_command = None;
        self.hub.update(cx, |hub, cx| {
            hub.state.welcomed = Some(true);
            hub.save_state(cx);
        });
        cx.emit(Closed);
    }

    fn start(&mut self, agent: Agent, window: &mut Window, cx: &mut Context<Self>) {
        self.close(window, cx);
        let folder = self.desk.read(cx).start_folder().cloned();
        self.hub.update(cx, |hub, cx| {
            hub.state.last_started = Some(agent.key().to_owned());
            hub.save_state(cx);
            let cwd = folder.unwrap_or_else(|| hub.paths.home.clone());
            hub.open(
                Open::NewSession {
                    agent,
                    cwd,
                    account: None,
                },
                cx,
            );
        });
    }

    fn row(&self, agent: Agent, stage: Stage, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let home = &hub.paths.home;
        let place = hub.programs[agent as usize]
            .as_ref()
            .and_then(|program| editor_of(program, home))
            .map_or_else(|| "Installed".to_owned(), |name| format!("Found in {name}"));
        let about = match stage {
            Stage::Missing => "Not installed".to_owned(),
            Stage::Unread | Stage::Ready => place,
            Stage::Silent => format!("{place}, but it didn't answer"),
            Stage::SignedOut => format!("{place}, not signed in"),
            Stage::Unconnected => {
                let files = self.unconnected(agent, cx).into_iter();
                let mut files = files.map(|(_, files)| files).collect::<Vec<_>>();
                files.dedup();
                format!(
                    "{place}, not connected. Lattice backs up {} and adds hooks so you can track activity and respond here",
                    files.join(" and ")
                )
            }
        };
        let is_open = self.shows_command == Some(agent)
            || self
                .running
                .as_ref()
                .is_some_and(|running| running.agent == agent);
        let is_changing = self.connect.read(cx).changing;
        h_flex()
            .min_h(px(56.))
            .px_4()
            .py_2()
            .gap_3()
            .child(agent_icon(Some(agent), 16.))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(agent.name())
                    .child(quiet(12., about, cx)),
            )
            .when(stage == Stage::Unread, |row| row.child(working(ink.muted)))
            .when(stage == Stage::Ready, |row| {
                row.child(
                    h_flex()
                        .gap_1p5()
                        .child(icon(IconName::Check, 14.).text_color(ink.positive))
                        .child(quiet(12., "Ready", cx)),
                )
            })
            .children(stage.act().filter(|_| !is_open).map(|label| {
                button(SharedString::from(format!("set-up-{}", agent.key())), label)
                    .disabled(self.is_running() || is_changing)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(agent, stage, window, cx);
                    }))
            }))
    }

    fn command(&self, agent: Agent, cx: &mut Context<Self>) -> Div {
        v_flex()
            .px_4()
            .pb_4()
            .gap_3()
            .child(typed(agent, cx))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        quiet(
                            12.,
                            format!(
                                "Official command from {}. Installs {} for your account only.",
                                installing::maker(agent),
                                agent.name()
                            ),
                            cx,
                        )
                        .flex_1()
                        .min_w_0(),
                    )
                    .child(button("keep-out", "Cancel").ghost().on_click(cx.listener(
                        |this, _, _, cx| {
                            this.shows_command = None;
                            cx.notify();
                        },
                    )))
                    .child(button("run-installer", "Run installer").primary().on_click(
                        cx.listener(move |this, _, window, cx| {
                            let launch =
                                installing::installer(agent, &this.hub.read(cx).paths.home);
                            this.run(agent, Ok(launch), window, cx);
                        }),
                    )),
            )
    }

    fn progress(&self, running: &Running, cx: &mut Context<Self>) -> Div {
        let (told, label) = match (running.has_ended, running.from) {
            (false, Stage::Missing) => ("Installing. Respond to any prompts here", "Stop"),
            (false, _) => ("Sign in on the page that opens in your browser", "Stop"),
            (true, Stage::Missing) => (
                "Installation didn't finish. Check the output above and try again",
                "Close",
            ),
            (true, _) => ("You are not signed in yet", "Close"),
        };
        v_flex()
            .px_4()
            .pb_3()
            .gap_2()
            .when(running.from == Stage::Missing, |this| {
                this.child(typed(running.agent, cx))
            })
            .child(
                div()
                    .h(px(200.))
                    .border_1()
                    .border_color(ink(cx).outline_strong)
                    .rounded(corner(6.))
                    .overflow_hidden()
                    .child(running.terminal.clone()),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(one_line(quiet(12., told, cx)))
                    .child(button("end-it", label).ghost().on_click(cx.listener(
                        |this, _, window, cx| {
                            this.running = None;
                            window.refresh();
                            cx.notify();
                        },
                    ))),
            )
    }

    fn foot(&self, stages: &[(Agent, Stage)], cx: &mut Context<Self>) -> Div {
        let able = stages
            .iter()
            .filter(|(_, stage)| *stage != Stage::Missing)
            .map(|(agent, _)| *agent)
            .collect::<Vec<_>>();
        let is_signed_in =
            |(_, stage): &&(Agent, Stage)| matches!(stage, Stage::Unconnected | Stage::Ready);
        let signed_in = stages.iter().find(is_signed_in).map(|(agent, _)| *agent);
        let agent = self
            .picked
            .filter(|agent| able.contains(agent))
            .or(signed_in)
            .or(able.first().copied());
        let pick = picks(cx, |this: &mut Self, agent, cx| {
            this.picked = Some(agent);
            cx.notify();
        });
        let folder = self.desk.read(cx).start_folder();
        let folder = folder.map_or_else(|| "your home folder".to_owned(), |path| files::name(path));
        h_flex()
            .flex_wrap()
            .gap_2()
            .child(
                button("welcome-folder", format!("In {folder}"))
                    .ghost()
                    .icon(icon(IconName::Folder, 14.))
                    .tooltip("Choose the folder to start in")
                    .on_click(cx.listener(|_, _, _, cx| {
                        ask_for_folders(cx, "Start here", false, |this, folders, cx| {
                            for folder in folders {
                                this.hub.update(cx, |hub, cx| hub.set_folder(folder, cx));
                            }
                        });
                    })),
            )
            .child(div().flex_1())
            .children(agent.filter(|_| able.len() > 1).map(|agent| {
                let options = able.iter().map(|&agent| (agent.name(), agent));
                segments(&options.collect::<Vec<_>>(), agent, cx, pick)
            }))
            .child(
                button("start-first", "Start a session")
                    .primary()
                    .disabled(agent.is_none())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(agent) = agent {
                            this.start(agent, window, cx);
                        }
                    })),
            )
    }
}

impl Render for Welcome {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let stages = self.stages(cx);
        let rows = stages.iter().map(|&(agent, stage)| {
            let running = self.running.as_ref();
            v_flex()
                .bg(ink.background)
                .child(self.row(agent, stage, cx))
                .when(self.shows_command == Some(agent), |row| {
                    row.child(self.command(agent, cx))
                })
                .children(
                    running
                        .filter(|running| running.agent == agent)
                        .map(|running| self.progress(running, cx)),
                )
        });
        let rows = rows.collect::<Vec<_>>();
        v_flex()
            .gap_4()
            .text_size(px(13.5))
            .child(quiet(
                13.,
                "Set up one agent on this PC to get started.",
                cx,
            ))
            .child(
                v_flex()
                    .border_1()
                    .border_color(ink.outline_strong)
                    .bg(ink.outline_strong)
                    .gap(px(1.))
                    .rounded(corner(10.))
                    .overflow_hidden()
                    .children(rows),
            )
            .children(self.problem.clone().map(|problem| {
                h_flex()
                    .gap_2()
                    .child(icon(IconName::TriangleAlert, 13.).text_color(ink.danger))
                    .child(quiet(12.5, problem, cx).flex_1().min_w_0())
            }))
            .child(self.foot(&stages, cx))
    }
}

fn typed(agent: Agent, cx: &App) -> Div {
    div()
        .px_3()
        .py_2()
        .rounded(corner(6.))
        .bg(ink(cx).raised)
        .font_family(mono(cx))
        .text_size(px(12.))
        .child(installing::command(agent))
}

pub fn show(welcome: Entity<Welcome>, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, cx| {
        let closed = welcome.clone();
        dialog
            .title("Set up your agents")
            .w(px(640.))
            .overlay_closable(!welcome.read(cx).is_running())
            .on_ok(|_, _, _| false)
            .on_close(move |_, _, cx| closed.update(cx, |this, cx| this.finish(cx)))
            .child(welcome.clone())
    });
}

pub fn offer(text: &'static str, cx: &App) -> Div {
    h_flex()
        .flex_wrap()
        .gap_3()
        .child(quiet(13., text, cx))
        .child(button("set-up-agents", "Set up your agents").on_click(dispatches(SetUpAgents)))
}
