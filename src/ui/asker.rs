use super::desk::Desk;
use super::list::counted_problems;
use super::palette::{Act, PaletteEvent};
use super::{Hub, Open, icon};
use crate::agents::Agent;
use crate::agents::background::Start;
use crate::ask;
use crate::files;
use crate::live::InBeacon;
use crate::theme::{DISPLAY_FONT, ink};
use crate::wsl;
use beacon_core::prompts::PromptPath;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{
    IndentInline, Input, InputEvent, InputState, OutdentInline, Textarea, TextareaState,
};
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::ops::Range;
use std::path::{Path, PathBuf};

const WIDTH: f32 = 620.;
const ROW: f32 = 32.;
const MOST_ROWS: usize = 7;
pub const LINES_SENT: usize = 120;
const PROBLEMS_SENT: usize = 40;
const READY: [(&str, &str); 4] = [
    ("Explain", "Explain this."),
    ("Fix", "Fix this."),
    ("Improve", "Improve this without changing what it does."),
    ("Test", "Write a test for this."),
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    pub label: String,
    pub text: String,
    pub folder: Option<PathBuf>,
}

impl About {
    pub fn text(from: &str, text: &str) -> Self {
        Self {
            label: format!("Text from {from}"),
            text: format!("This is about this text from {from}:\n\n{}", text.trim()),
            folder: None,
        }
    }

    pub fn file(path: &Path, lines: Option<(usize, usize)>) -> Self {
        let place = match lines {
            Some((first, last)) if first == last => format!(", line {first}"),
            Some((first, last)) => format!(", lines {first} to {last}"),
            None => String::new(),
        };
        Self {
            label: format!("{}{place}", files::name(path)),
            text: format!("This is about {}{place}.", wsl::shown(path)),
            folder: None,
        }
    }

    pub fn files(paths: &[PathBuf]) -> Self {
        if let [path] = paths {
            return Self::file(path, None);
        }
        Self::list(
            format!("{} files and folders", paths.len()),
            "This is about these files and folders:",
            paths.iter().map(|path| wsl::shown(path)),
        )
    }

    pub fn list(label: String, about: &str, items: impl Iterator<Item = String>) -> Self {
        let items = items.map(|item| format!("- {item}")).collect::<Vec<_>>();
        Self {
            label,
            text: format!("{about}\n\n{}", items.join("\n")),
            folder: None,
        }
    }

    pub fn problems(mut items: Vec<String>, folder: Option<PathBuf>) -> Self {
        items.truncate(PROBLEMS_SENT);
        Self {
            folder,
            ..Self::list(
                counted_problems(items.len()),
                "These problems were found:",
                items.into_iter(),
            )
        }
    }

    pub fn failure(
        title: &str,
        command: &str,
        code: i32,
        printed: &str,
        folder: Option<PathBuf>,
    ) -> Self {
        Self {
            label: format!("{title} failed"),
            text: format!(
                "This is about a command that failed with code {code}: {command}\n\nThe end of what it printed:\n\n{printed}"
            ),
            folder,
        }
    }

    pub fn selected(path: &Path, text: &str, range: Range<usize>, unsaved: bool) -> Self {
        let Some(chosen) = text
            .get(range.clone())
            .filter(|text| !text.trim().is_empty())
        else {
            return Self::file(path, None);
        };
        let first = text[..range.start].matches('\n').count() + 1;
        let last = first + chosen.trim_end_matches('\n').matches('\n').count();
        let mut about = Self::file(path, Some((first, last)));
        if unsaved {
            about.text += &format!(" The file on disk is older. The lines read:\n\n{chosen}");
        }
        about
    }
}

#[derive(Clone)]
pub enum To {
    New(Agent),
    Listening(Box<InBeacon>, PromptPath),
    Tab(u64),
}

#[derive(Clone)]
pub struct Target {
    pub to: To,
    pub agent: Agent,
    pub name: String,
    pub detail: String,
}

pub struct Asker {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    about: About,
    input: Entity<TextareaState>,
    targets: Vec<Target>,
    chosen: usize,
    background: bool,
    worktree: bool,
    account: Option<PathBuf>,
    name: Entity<InputState>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<PaletteEvent> for Asker {}

impl Asker {
    pub fn new(
        desk: Entity<Desk>,
        about: About,
        running: Vec<Target>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .submit_on_enter(true)
                .placeholder("What should the agent do?")
        });
        input.update(cx, |state, cx| state.focus(window, cx));
        let subscription =
            cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => this.send(cx),
                InputEvent::Blur => this.left(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            });
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Name it (optional)"));
        let naming = cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.send(cx),
            InputEvent::Blur => this.left(window, cx),
            _ => {}
        });
        let hub = desk.read(cx).hub.clone();
        let known = hub.read(cx);
        let targets = Agent::ALL
            .into_iter()
            .filter(|agent| known.on(agent.key()))
            .map(|agent| Target {
                to: To::New(agent),
                agent,
                name: format!("New {} session", agent.name()),
                detail: String::new(),
            })
            .chain(running)
            .take(MOST_ROWS)
            .collect::<Vec<_>>();
        let last = known.state.last_started.as_deref();
        Self {
            chosen: targets
                .iter()
                .position(|target| Some(target.agent.key()) == last)
                .unwrap_or(0),
            hub,
            desk,
            about,
            input,
            targets,
            background: false,
            worktree: false,
            account: None,
            name,
            _subscriptions: [subscription, naming],
        }
    }

    pub fn in_background(
        &mut self,
        name: Option<String>,
        account: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(name) = name {
            self.name
                .update(cx, |input, cx| input.set_value(name, window, cx));
        }
        self.account = account;
        self.background = true;
        self.chosen = self
            .targets
            .iter()
            .position(|target| matches!(target.to, To::New(Agent::Claude)))
            .unwrap_or(self.chosen);
        cx.notify();
    }

    fn left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let inside = self.input.read(cx).focus_handle(cx).is_focused(window)
            || self.name.read(cx).focus_handle(cx).is_focused(window);
        if !inside {
            cx.emit(PaletteEvent::Closed);
        }
    }

    fn starts_claude(&self) -> bool {
        self.targets
            .get(self.chosen)
            .is_some_and(|target| matches!(target.to, To::New(Agent::Claude)))
    }

    fn turn(&mut self, by: isize, cx: &mut Context<Self>) {
        if !self.targets.is_empty() {
            self.chosen =
                (self.chosen as isize + by).rem_euclid(self.targets.len() as isize) as usize;
            cx.notify();
        }
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let request = self.input.read(cx).value().trim().to_owned();
        let Some(target) = self.targets.get(self.chosen).cloned() else {
            return;
        };
        if request.is_empty() {
            return;
        }
        let text = [request, self.about.text.clone()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        match target.to {
            To::New(agent) => self.start(agent, &text, cx),
            To::Tab(id) => cx.emit(PaletteEvent::Chosen(Act::Type(id, text))),
            To::Listening(session, path) => {
                let sending = self.hub.read(cx).message(&session, path, text, cx);
                self.hub.update(cx, |_, cx| {
                    cx.spawn(async move |hub, cx| {
                        let sent = sending.await;
                        hub.update(cx, |hub, cx| match sent {
                            Ok(_) => hub.say(format!("Sent to {}", target.name), cx),
                            Err(problem) => hub.fail(problem, cx),
                        })
                        .ok();
                    })
                    .detach();
                });
                cx.emit(PaletteEvent::Closed);
            }
        }
    }

    fn start(&mut self, agent: Agent, text: &str, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let cwd = self
            .about
            .folder
            .clone()
            .or_else(|| self.desk.read(cx).folder.clone())
            .unwrap_or_else(|| hub.paths.home.clone());
        let name = Some(self.name.read(cx).value().trim().to_owned())
            .filter(|name| !name.is_empty() && agent == Agent::Claude);
        let background = self.background && agent == Agent::Claude;
        let prompt = match wsl::split(&cwd) {
            Some(_) => Ok(text.to_owned()),
            None => ask::for_agent(agent, &hub.paths.home, &hub.paths.data, text),
        };
        match prompt {
            Ok(prompt) => {
                self.hub.update(cx, |hub, cx| {
                    hub.state.last_started = Some(agent.key().to_owned());
                    hub.save_state(cx);
                });
                if background {
                    let start = Start {
                        prompt,
                        cwd,
                        name,
                        worktree: self.worktree,
                        account: self.account.clone(),
                        ..Start::default()
                    };
                    let desk = self.desk.clone();
                    self.hub
                        .update(cx, |hub, cx| hub.start_in_background(start, desk, cx));
                    return cx.emit(PaletteEvent::Closed);
                }
                self.hub.update(cx, |hub, _| hub.naming = name);
                cx.emit(PaletteEvent::Chosen(Act::Open(Open::Ask {
                    agent,
                    cwd,
                    prompt,
                })));
            }
            Err(problem) => self.hub.update(cx, |hub, cx| hub.fail(problem, cx)),
        }
    }

    fn ready(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        h_flex()
            .gap_1p5()
            .children(READY.into_iter().map(|(label, text)| {
                div()
                    .id(label)
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .border_color(ink.outline)
                    .cursor_pointer()
                    .text_size(px(12.))
                    .text_color(ink.muted)
                    .hover(|style| style.bg(ink.raised).text_color(ink.text))
                    .child(label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.input
                            .update(cx, |input, cx| input.set_value(text, window, cx));
                        this.send(cx);
                    }))
            }))
    }

    fn claude(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let toggle = |id: &'static str, label: &'static str, on: bool| {
            h_flex()
                .id(id)
                .h(px(28.))
                .px_2p5()
                .gap_1p5()
                .rounded(px(7.))
                .border_1()
                .border_color(ink.outline)
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(if on { ink.text } else { ink.muted })
                .when(on, |this| this.bg(ink.overlay))
                .hover(|style| style.text_color(ink.text))
                .child(icon(if on { IconName::Check } else { IconName::Plus }, 12.))
                .child(label)
        };
        h_flex()
            .gap_1p5()
            .child(
                toggle("background", "Run in the background", self.background).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.background = !this.background;
                        cx.notify();
                    }),
                ),
            )
            .when(self.background, |this| {
                this.child(
                    toggle("worktree", "In its own worktree", self.worktree).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.worktree = !this.worktree;
                            cx.notify();
                        },
                    )),
                )
            })
            .child(div().flex_1().child(Input::new(&self.name).small()))
    }

    fn row(&self, at: usize, target: &Target, cx: &mut Context<Self>) -> Stateful<Div> {
        let ink = ink(cx);
        let picked = at == self.chosen;
        h_flex()
            .id(("target", at))
            .h(px(ROW))
            .px_3()
            .gap_2p5()
            .rounded(px(7.))
            .cursor_pointer()
            .text_size(px(13.))
            .text_color(if picked { ink.text } else { ink.muted })
            .when(picked, |this| this.bg(ink.overlay))
            .hover(|style| style.text_color(ink.text))
            .child(icon(target.agent.icon(), 14.))
            .child(div().min_w_0().truncate().child(target.name.clone()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(ink.faint)
                    .child(target.detail.clone()),
            )
            .when(picked, |this| this.child(icon(IconName::Check, 14.)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.chosen = at;
                cx.notify();
            }))
    }
}

impl Render for Asker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let targets = self.targets.clone();
        v_flex()
            .w(px(WIDTH))
            .p_4()
            .gap_3()
            .bg(cx.theme().popover)
            .border_1()
            .border_color(ink.outline_strong)
            .rounded(px(14.))
            .shadow_lg()
            .capture_action(cx.listener(|this, _: &IndentInline, _, cx| {
                this.turn(1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &OutdentInline, _, cx| {
                this.turn(-1, cx);
                cx.stop_propagation();
            }))
            .capture_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.emit(PaletteEvent::Closed);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .font_family(DISPLAY_FONT)
                            .font_semibold()
                            .text_size(px(15.))
                            .child("Ask an agent"),
                    )
                    .when(!self.about.label.is_empty(), |this| {
                        this.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .px_2()
                                .py_0p5()
                                .rounded(px(6.))
                                .bg(ink.raised)
                                .text_size(px(12.))
                                .text_color(ink.muted)
                                .child(self.about.label.clone()),
                        )
                    }),
            )
            .child(Textarea::new(&self.input))
            .when(!self.about.text.is_empty(), |this| {
                this.child(self.ready(cx))
            })
            .child(
                v_flex().children(
                    targets
                        .iter()
                        .enumerate()
                        .map(|(at, target)| self.row(at, target, cx)),
                ),
            )
            .when(self.starts_claude(), |this| this.child(self.claude(cx)))
            .child(
                div()
                    .pt_3()
                    .border_t_1()
                    .border_color(ink.outline)
                    .text_size(px(11.5))
                    .text_color(ink.muted)
                    .child("Tab changes who    Enter sends    Shift+Enter adds a line"),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn what_a_question_is_about_reads_as_a_sentence() {
        let path = Path::new("C:/work/orchard/src/forecast.rs");
        assert_eq!(
            About::file(path, Some((4, 9))).text,
            "This is about C:/work/orchard/src/forecast.rs, lines 4 to 9."
        );
        assert_eq!(About::file(path, Some((4, 4))).label, "forecast.rs, line 4");
        assert_eq!(About::file(path, None).label, "forecast.rs");
        assert_eq!(
            About::files(&[PathBuf::from("a.rs"), PathBuf::from("b")]).text,
            "This is about these files and folders:\n\n- a.rs\n- b"
        );
    }

    #[test]
    fn selected_text_is_named_by_its_lines_and_quoted_only_when_unsaved() {
        let (path, text) = (Path::new("a.rs"), "one\ntwo\nthree\nfour\n");
        let about = |range, unsaved| About::selected(path, text, range, unsaved);
        assert_eq!(about(4..14, false).label, "a.rs, lines 2 to 3");
        assert_eq!(about(5..6, false).text, "This is about a.rs, line 2.");
        assert_eq!(about(3..4, false).label, "a.rs");
        assert!(about(4..7, true).text.ends_with("read:\n\ntwo"));
    }
}
