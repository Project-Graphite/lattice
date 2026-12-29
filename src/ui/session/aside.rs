use super::SessionTab;
use super::entries::copies_code;
use crate::direct::{Connection, Event, aside};
use crate::theme::{corner, ink};
use crate::ui::composer::Adding;
use crate::ui::links::on_link;
use crate::ui::parts::HubExt;
use crate::ui::saying::Message;
use crate::ui::scroll::Scrolls;
use crate::ui::{icon, motion, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::VecDeque;

pub const ASIDE: &str = "btw";
const TALLEST: f32 = 260.;

pub struct Aside {
    input: Entity<InputState>,
    question: Option<String>,
    at: String,
    answer: String,
    is_answered: bool,
    problem: Option<String>,
    link: Option<Connection>,
    _typed: Subscription,
    _hearing: Option<Task<()>>,
}

impl Aside {
    fn listen(&mut self, connection: Connection, cx: &mut Context<SessionTab>) {
        let told = connection.told.clone();
        self.link = Some(connection);
        self._hearing = Some(cx.spawn(async move |this, cx| {
            loop {
                let events = told.receive().await;
                let is_over = events.iter().any(|event| matches!(event, Event::Gone(_)));
                let heard = this.update(cx, |this, cx| {
                    if let Some(aside) = &mut this.aside {
                        aside.hear(events);
                    }
                    cx.notify();
                });
                if is_over || heard.is_err() {
                    break;
                }
            }
        }));
    }

    fn said(&self) -> Option<String> {
        let question = self.question.as_ref()?;
        (self.link.is_none() && self.problem.is_none() && self.is_answered)
            .then(|| format!("{question}\n\n{}", self.answer))
    }

    fn hear(&mut self, events: VecDeque<Event>) {
        for event in events {
            match event {
                Event::Text { at, piece } => {
                    if self.at != at {
                        self.answer.clear();
                    }
                    self.answer.push_str(&piece);
                    (self.at, self.is_answered) = (at, false);
                }
                Event::Wrote {
                    text, on_the_way, ..
                } => {
                    self.answer = text.unwrap_or_default();
                    self.is_answered = !on_the_way && !self.answer.trim().is_empty();
                }
                Event::Gone(problem) => {
                    self.link = None;
                    let is_silent = !self.is_answered;
                    self.problem = problem
                        .or_else(|| is_silent.then(|| "No response from the agent".to_owned()));
                }
                _ => {}
            }
        }
    }
}

impl SessionTab {
    pub fn can_ask_aside(&self, cx: &App) -> bool {
        let id = self.id.as_ref();
        id.is_some_and(|id| self.hub.read(cx).can_ask_aside(id)) && (self.reading || self.turns())
    }

    pub fn begin_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_ask_aside(cx) {
            return;
        }
        cx.notify();
        self.leave_helper();
        if !self.reading {
            self.turn(window, cx);
        }
        if self.aside.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Ask a side question"));
            let typed = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let aside = this.aside.as_ref();
                    let typed = aside.map(|aside| aside.input.read(cx).value());
                    this.ask_aside(typed.unwrap_or_default().trim(), window, cx);
                }
            });
            self.aside = Some(Aside {
                input,
                question: None,
                at: String::new(),
                answer: String::new(),
                is_answered: false,
                problem: None,
                link: None,
                _typed: typed,
                _hearing: None,
            });
        }
        if let Some(aside) = &self.aside {
            aside.input.update(cx, |input, cx| input.focus(window, cx));
        }
    }

    fn end_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.aside = None;
        self.focus(window, cx);
        cx.notify();
    }

    pub(super) fn asks_aside(
        &mut self,
        message: &Message,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let command = format!("/{ASIDE}");
        if message.text.split_whitespace().next() != Some(&command)
            || !self.agent.is_some_and(aside::is_possible)
        {
            return false;
        }
        let problem = if !message.pictures.is_empty() {
            Some("Side questions don't support images")
        } else if self.can_ask_aside(cx) {
            None
        } else {
            Some("No saved conversation to ask about yet")
        };
        if let Some(problem) = problem {
            self.hub.fail(problem, cx);
        } else {
            self.clear_box(window, cx);
            self.begin_aside(window, cx);
            let question = message.shown().replacen(&command, "", 1);
            self.ask_aside(question.trim(), window, cx);
        }
        true
    }

    fn ask_aside(&mut self, question: &str, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.known(cx).model;
        let Some(record) = self.record(cx).cloned() else {
            return;
        };
        let hub = self.hub.read(cx);
        let Some(aside) = &mut self.aside else {
            return;
        };
        if question.is_empty() {
            return;
        }
        aside.answer.clear();
        aside.is_answered = false;
        aside.problem = None;
        aside._hearing = None;
        aside.link = None;
        let left = match aside::ask(
            &record,
            question.to_owned(),
            known.as_deref(),
            &hub.settings,
            &hub.paths.home,
        ) {
            Ok(connection) => {
                aside.listen(connection, cx);
                ""
            }
            Err(problem) => {
                aside.problem = Some(problem);
                question
            }
        };
        aside
            .input
            .update(cx, |input, cx| input.set_value(left, window, cx));
        aside.question = Some(question.to_owned());
        cx.notify();
    }

    fn add_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(said) = self.aside.take().and_then(|aside| aside.said()) {
            self.add(Adding::Quote(said), window, cx).ok();
        }
    }

    pub(super) fn aside_card(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let is_shown = self.reading && self.helper_said().is_none();
        let aside = self.aside.as_ref().filter(|_| is_shown)?;
        let ink = ink(cx);
        let is_asking = aside.link.is_some();
        let answer = Some(&aside.answer).filter(|answer| !answer.is_empty());
        let is_added = aside.said().is_some() && self.can_add(cx);
        let shown = aside.question.as_ref().map(|question| {
            v_flex()
                .id("aside-said")
                .max_h(px(TALLEST).min(window.viewport_size().height * 0.3))
                .scrolls()
                .in_the_edge()
                .gap_2()
                .child(div().font_semibold().child(question.clone()))
                .children(answer.map(|answer| {
                    TextView::markdown("aside-answer", answer.clone())
                        .selectable(true)
                        .on_link_click(on_link(self.hub.clone(), self.cwd.clone()))
                        .code_block_actions(|block, _, _| copies_code(block.code().to_string()))
                        .text_color(ink.text)
                }))
                .when(is_asking && answer.is_none(), |this| {
                    this.child(
                        h_flex()
                            .gap_2()
                            .text_color(ink.muted)
                            .child(motion::working(ink.muted))
                            .child("Thinking"),
                    )
                })
                .children(
                    aside
                        .problem
                        .clone()
                        .map(|problem| div().text_color(ink.danger).child(problem)),
                )
        });
        Some(
            v_flex()
                .flex_shrink_0()
                .border_t_1()
                .border_color(ink.outline)
                .bg(ink.surface)
                .px_4()
                .py_3()
                .gap_3()
                .text_size(self.small())
                .on_action(cx.listener(|this, _: &Escape, window, cx| this.end_aside(window, cx)))
                .children(shown)
                .child(
                    h_flex()
                        .gap_2()
                        .child(icon(IconName::MessageCircleQuestionMark, 14.).text_color(ink.muted))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .rounded(corner(8.))
                                .bg(ink.raised)
                                .child(Input::new(&aside.input).appearance(false).small()),
                        )
                        .when(is_added, |this| {
                            this.child(
                                Button::new("add-aside")
                                    .small()
                                    .label("Add to message")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.add_aside(window, cx);
                                    })),
                            )
                        })
                        .child(
                            tool("end-aside", IconName::Close, "Close without saving").on_click(
                                cx.listener(|this, _, window, cx| this.end_aside(window, cx)),
                            ),
                        ),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::Agent;
    use crate::mailbox::Mailbox;
    use crate::terminal::Terminal;
    use crate::ui::saying::Piece;
    use crate::ui::saying::tests::echoing;
    use crate::ui::session::back::tests::{Yard, written};
    use crate::ui::session::link::Notice;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn a_side_question_is_answered_beside_the_session_and_can_be_added(cx: &mut TestAppContext) {
        let mut told = Told::new("aside", cx);
        let yard = Yard::new("aside", &mut told);
        let tab = yard.opens(&mut told);
        let begins = |told: &mut Told| {
            told.cx.update(|window, cx| {
                tab.update(cx, |tab, cx| tab.begin_aside(window, cx));
            });
            told.cx.run_until_parked();
        };
        begins(&mut told);
        told.cx.simulate_input("Which oak?");
        assert_eq!(written(&tab, &mut told), "");
        let entries = tab.read_with(told.cx, |tab, _| tab.said().entries.len());

        told.cx.simulate_keystrokes("enter");
        told.cx.run_until_parked();
        tab.read_with(told.cx, |tab, _| {
            let aside = tab.aside.as_ref().unwrap();
            assert_eq!(aside.question.as_deref(), Some("Which oak?"));
            assert!(aside.link.is_none() && aside.problem.is_some());
        });

        let answers = Mailbox::new();
        let listens = |told: &mut Told| {
            tab.update(told.cx, |tab, cx| {
                let aside = tab.aside.as_mut().unwrap();
                aside.problem = None;
                aside.answer.clear();
                aside.listen(Connection::new(answers.clone(), |_| {}), cx);
            });
        };
        listens(&mut told);
        let says = |event: Event, told: &mut Told| {
            answers.send(event);
            told.cx.run_until_parked();
            tab.read_with(told.cx, |tab, _| {
                let aside = tab.aside.as_ref().unwrap();
                (aside.answer.clone(), aside.link.is_some())
            })
        };
        let piece = |at: &str, piece: &str| Event::Text {
            at: at.to_owned(),
            piece: piece.to_owned(),
        };
        let looks = piece("look", "Looking");
        assert_eq!(says(looks, &mut told), ("Looking".to_owned(), true));
        let looked = Event::Wrote {
            at: "look".to_owned(),
            text: None,
            on_the_way: true,
        };
        assert_eq!(says(looked, &mut told), (String::new(), true));
        for gone in [None, Some("No more today".to_owned())] {
            says(piece("again", "Looking"), &mut told);
            assert_eq!(
                says(Event::Gone(gone), &mut told),
                ("Looking".to_owned(), false)
            );
            tab.read_with(told.cx, |tab, _| {
                let aside = tab.aside.as_ref().unwrap();
                assert!(aside.problem.is_some() && aside.said().is_none());
            });
            listens(&mut told);
        }
        let starts = piece("answer", "White");
        assert_eq!(says(starts, &mut told), ("White".to_owned(), true));
        let whole = Event::Wrote {
            at: "answer".to_owned(),
            text: Some("White oak".to_owned()),
            on_the_way: false,
        };
        assert_eq!(says(whole, &mut told), ("White oak".to_owned(), true));
        let gone = says(Event::Gone(None), &mut told);
        assert_eq!(gone, ("White oak".to_owned(), false));
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| tab.add_aside(window, cx));
        });
        told.cx.run_until_parked();
        assert_eq!(written(&tab, &mut told), "> Which oak?\n>\n> White oak\n\n");
        let is_open = |told: &mut Told| tab.read_with(told.cx, |tab, _| tab.aside.is_some());
        assert!(!is_open(&mut told));
        begins(&mut told);
        begins(&mut told);
        assert!(is_open(&mut told));
        told.cx.simulate_keystrokes("escape");
        told.cx.run_until_parked();
        assert!(!is_open(&mut told));
        tab.read_with(told.cx, |tab, _| {
            assert_eq!(tab.said().entries.len(), entries);
        });
        drop(tab);
        yard.end(told);
    }

    #[gpui_kit::test]
    fn a_side_question_can_be_typed_in_the_message_box(cx: &mut TestAppContext) {
        let mut told = Told::new("aside-typed", cx);
        let yard = Yard::new("aside-typed", &mut told);
        let tab = yard.opens(&mut told);
        let says = |text: &str, told: &mut Told| {
            told.cx.update(|window, cx| {
                tab.update(cx, |tab, cx| {
                    let message = Message::new(text.to_owned(), Vec::new());
                    let is_aside = tab.asks_aside(&message, window, cx);
                    let asked = tab.aside.as_ref().map(|aside| aside.question.clone());
                    (is_aside, asked)
                })
            })
        };
        assert_eq!(says("/btwice", &mut told), (false, None));
        assert_eq!(says("What is /btw", &mut told), (false, None));
        assert_eq!(says("/btw", &mut told), (true, Some(None)));
        let asked = Some(Some("Which oak?".to_owned()));
        assert_eq!(says("/btw  Which oak?", &mut told), (true, asked));
        tab.update(told.cx, |tab, _| {
            tab.aside = None;
            tab.id = Some("nobody".to_owned());
        });
        assert_eq!(says("/btw Which oak?", &mut told), (true, None));
        tab.update(told.cx, |tab, _| tab.agent = Some(Agent::Antigravity));
        assert_eq!(says("/btw Which oak?", &mut told), (false, None));
        drop(tab);
        yard.end(told);
    }
    #[gpui_kit::test]
    fn a_pasted_text_is_no_command_but_goes_along_with_one(cx: &mut TestAppContext) {
        let mut told = Told::new("aside-pasted", cx);
        let yard = Yard::new("aside-pasted", &mut told);
        let tab = yard.opens(&mut told);
        let mut says = |typed: &str, pasted: &str| {
            told.cx.update(|window, cx| {
                tab.update(cx, |tab, cx| {
                    let mut message = Message::new(typed.to_owned(), Vec::new());
                    message.pieces.push(Piece {
                        label: "notes".to_owned(),
                        text: pasted.to_owned(),
                        is_own: false,
                    });
                    tab.asks_aside(&message, window, cx)
                        .then(|| tab.aside.as_ref()?.question.clone())
                })
            })
        };
        assert_eq!(says("", "/btw Which oak?"), None);
        assert_eq!(says("Read this", "/btw Which oak?"), None);
        let asked = Some(Some("Which oak?\n\nWhite\nRed".to_owned()));
        assert_eq!(says("/btw Which oak?", "White\nRed"), asked);
        assert_eq!(says("/btw", "White"), Some(Some("White".to_owned())));
        drop(tab);
        yard.end(told);
    }

    #[gpui_kit::test]
    fn sending_anyway_still_asks_on_the_side(cx: &mut TestAppContext) {
        let mut told = Told::new("aside-anyway", cx);
        let yard = Yard::new("aside-anyway", &mut told);
        let tab = yard.opens(&mut told);
        let hub = told.hub.clone();
        let terminal = told.cx.update(|_, cx| {
            let settings = hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| {
                (tab.agent, tab.terminal) = (Some(Agent::Codex), Some(terminal.clone()));
                let asks = Message::new("/btw Which oak?".to_owned(), Vec::new());
                tab.put_in_box(vec![asks], window, cx);
                tab.direct.notice = Some(Notice::Lost);
                assert!(tab.takes_messages(cx) && tab.can_take_over(cx));
                tab.send_anyway(window, cx);
                let asked = tab.aside.as_ref().unwrap().question.as_deref();
                assert_eq!(asked, Some("Which oak?"));
                assert!(tab.direct.notice.is_none() && tab.direct.failed.is_none());
                assert!(!tab.direct.is_moving() && !tab.has_taken_over());
            });
            assert_eq!(hub.read(cx).held_for("fence").count(), 0);
        });
        assert_eq!(written(&tab, &mut told), "");
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((hub, tab, terminal));
        yard.end(told);
    }
}
