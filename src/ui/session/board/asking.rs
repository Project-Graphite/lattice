use super::commenting::Shown;
use super::{BoardView, SessionTab, copying};
use crate::board::{Choice, Comment, OnBoard, Question, Section, Spot, Went};
use crate::theme::{corner, ink};
use crate::ui::parts::{Pressed, chip, quiet};
use crate::ui::{icon, now_ms, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::{StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

impl SessionTab {
    pub(super) fn choose(&mut self, choice: &Spot, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(board), Some(named)) = (&self.board, &choice.card) else {
            return;
        };
        let kept = &board.read(cx).kept;
        let question = choice.section();
        let sections = kept.board.sections();
        let Some(section) = sections.iter().find(|section| section.spot == question) else {
            return;
        };
        let known = kept.answer_to(&question).cloned();
        let answer = Comment {
            at_ms: known.as_ref().map_or_else(now_ms, |known| known.at_ms),
            on: OnBoard {
                title: kept.board.title.clone(),
                spot: question,
                is_gone: false,
                answer: Some(named.text.clone()),
            },
            quote: copying::section(section, None),
            words: named.text.clone(),
            went: Went::Unsent,
        };
        if let Some(known) = known {
            let is_away = self.on_their_way().any(|sent| sent.is_about(known.at_ms));
            if known.went != Went::Unsent || is_away {
                return;
            }
            let is_same = known.words == answer.words;
            if is_same && self.is_on_its_way(known.at_ms, cx) {
                return;
            }
            self.remove_comment(known.at_ms, cx);
        }
        self.say_comment(answer, window, cx);
    }
}

impl BoardView {
    pub(super) fn answer_with(&self, choice: Spot, window: &Window, cx: &mut App) {
        let tab = self.tab.clone();
        window.defer(cx, move |window, cx| {
            tab.update(cx, |tab, cx| tab.choose(&choice, window, cx))
                .ok();
        });
    }

    pub(super) fn question(
        &self,
        section: &Section,
        question: &Question,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let ink = ink(cx);
        let given = self.commented.answer_to(&section.spot);
        let (label, color, line) = match given {
            Some(_) => ("Your answer", ink.muted, ink.outline),
            None => ("Waiting for your answer", ink.mark, ink.mark.opacity(0.6)),
        };
        let choices = section.choices().into_iter().zip(&question.choices);
        let choices = choices.map(|(spot, choice)| self.choice(spot, choice, given, window, cx));
        let body = v_flex()
            .gap_2()
            .p_2p5()
            .rounded(corner(8.))
            .border_1()
            .border_color(line)
            .child(
                h_flex()
                    .gap_1p5()
                    .child(icon(IconName::MessageCircleQuestionMark, 13.).text_color(color))
                    .child(quiet(11.5, label, cx)),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .font_medium()
                    .child(question.text.clone()),
            )
            .child(v_flex().gap_1p5().children(choices))
            .children(given.map(|given| self.standing_of(given, cx)));
        self.reached(&section.spot, body, window, cx)
    }

    fn choice(
        &self,
        spot: Spot,
        choice: &Choice,
        given: Option<&Shown>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let ink = ink(cx);
        let is_chosen = given.is_some_and(|given| given.comment.words == choice.text);
        let is_over = given.is_some_and(|given| !given.can_change());
        let recommended = choice.recommended.then_some("Recommended");
        let told = [
            Some(choice.text.as_str()),
            recommended,
            choice.why.as_deref(),
        ];
        let told = told.into_iter().flatten().collect::<Vec<_>>().join(". ");
        let ring = div()
            .mt(px(3.))
            .size(px(13.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(if is_chosen { ink.mark } else { ink.muted })
            .when(is_chosen, |ring| {
                ring.child(div().size(px(7.)).rounded_full().bg(ink.mark))
            });
        let words = h_flex()
            .flex_wrap()
            .gap_x_1p5()
            .child(div().min_w_0().child(choice.text.clone()))
            .children(recommended.map(|word| chip(word, cx)));
        let row = h_flex()
            .items_start()
            .gap_2()
            .px_2()
            .py_1p5()
            .rounded(corner(6.))
            .border_1()
            .border_color(if is_chosen {
                ink.mark
            } else {
                ink.outline_strong
            })
            .when(is_chosen, |row| row.bg(ink.raised))
            .when(is_over && !is_chosen, |row| {
                row.border_color(ink.outline).text_color(ink.muted)
            })
            .child(ring)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(words)
                    .children(choice.why.clone().map(|why| quiet(11.5, why, cx))),
            );
        let row = self.placed(&spot, row, window, cx);
        if is_over {
            return row;
        }
        row.pressable(told, ink)
            .role(Role::RadioButton)
            .aria_selected(is_chosen)
            .cursor_pointer()
            .hover(|style| style.bg(ink.raised))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.answer_with(spot.clone(), window, cx);
            }))
    }

    fn standing_of(&self, given: &Shown, cx: &Context<Self>) -> Div {
        let at_ms = given.comment.at_ms;
        let told = [Some(given.state), given.why];
        let told = told.into_iter().flatten().collect::<Vec<_>>().join(". ");
        let tab = self.tab.clone();
        let taken_back = given.can_change().then(|| {
            tool(("take-back", at_ms), IconName::Close, "Take back").on_click(move |_, _, cx| {
                tab.update(cx, |tab, cx| tab.remove_comment(at_ms, cx)).ok();
            })
        });
        h_flex()
            .min_h(px(20.))
            .gap_1p5()
            .text_size(px(11.5))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(ink(cx).muted)
                    .child(told),
            )
            .children(self.try_again(given, cx))
            .children(self.send_now(given))
            .children(taken_back)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::steps::Ending;
    use crate::board::{self, Kept};
    use crate::direct::{Command, Event};
    use crate::keeper::Program;
    use crate::live::Activity;
    use crate::mailbox::locked;
    use crate::terminal::Terminal;
    use crate::ui::saying::Message;
    use crate::ui::saying::tests::{echoing, live};
    use crate::ui::session::board::tests::{asks, board_of, place_of};
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::sleep::tests::{install_an_agent, show_a_prompt};
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use serde_json::{Value, json};
    use std::prelude::v1::test;

    fn asked(choices: [&str; 2]) -> Value {
        let choices = choices.map(|text| json!({"text": text, "why": "It is ripe"}));
        json!({"action": "show", "title": "Harvest", "parts": [
            {"question": {"text": "Which first?", "choices": choices}},
            {"text": "Two trees are left"},
        ]})
    }

    fn press(tab: &Entity<SessionTab>, choice: &str, told: &mut Told) {
        let board = board_of(tab, told);
        let at = place_of(&board, choice, told).center();
        told.cx.simulate_click(at, Modifiers::none());
        told.cx.run_until_parked();
    }

    fn given(tab: &Entity<SessionTab>, told: &mut Told) -> Option<(String, Went, String)> {
        let board = board_of(tab, told);
        told.cx.run_until_parked();
        board.read_with(told.cx, |board, _| {
            let sections = board.kept.board.sections();
            let shown = board.commented.answer_to(&sections[0].spot)?;
            let why = shown.why.map(|why| format!(". {why}")).unwrap_or_default();
            let state = format!("{}{why}", shown.state);
            Some((shown.comment.words.clone(), shown.comment.went, state))
        })
    }

    fn answered(choice: &str, went: Went, state: &str) -> Option<(String, Went, String)> {
        Some((choice.to_owned(), went, state.to_owned()))
    }

    #[gpui_kit::test]
    fn an_answer_waits_for_the_turn_and_can_change_until_it_is_sent(cx: &mut TestAppContext) {
        let mut told = Told::new("board-answers", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        asks(&wire, &mut told, asked(["Plums", "Figs"]));
        wire.say(&mut told, [Event::Began]);
        assert_eq!(given(&wire.tab, &mut told), None);
        let queued = "Queued. Sent when the current turn ends";
        for choice in ["Plums", "Figs", "Figs"] {
            press(&wire.tab, choice, &mut told);
            let now = given(&wire.tab, &mut told);
            assert_eq!(now, answered(choice, Went::Unsent, queued));
        }
        assert!(wire.sent().is_empty());
        let reply = Event::Text {
            at: "a".to_owned(),
            piece: "Done".to_owned(),
        };
        let over = || Event::Over(Ending::Done);
        wire.say(&mut told, [reply, over()]);
        told.until(|_| wire.sent().len() == 1);
        let sent = wire.sent().remove(0);
        assert!(sent.starts_with("<board_comment on=\"Which first?\" at=\""));
        let words = "The answer to the question \"Which first?\" of your board \"Harvest\":";
        assert!(
            sent.ends_with(&format!("\n{words}\n</board_comment>\n\nFigs")),
            "{sent}"
        );

        press(&wire.tab, "Plums", &mut told);
        assert_eq!(given(&wire.tab, &mut told).unwrap().0, "Figs");
        let id = locked(&wire.commands)
            .iter()
            .find_map(|command| match command {
                Command::Send { id, .. } => Some(id.clone()),
                _ => None,
            });
        wire.say(&mut told, [Event::Taken(id.unwrap()), Event::Began]);
        let reply = Event::Text {
            at: "b".to_owned(),
            piece: "Figs it is".to_owned(),
        };
        wire.say(&mut told, [reply, over(), Event::Began, over()]);
        let now = given(&wire.tab, &mut told).unwrap();
        assert_eq!((now.0.as_str(), now.2.as_str()), ("Figs", "Sent"));
        press(&wire.tab, "Plums", &mut told);
        assert_eq!(given(&wire.tab, &mut told).unwrap().0, "Figs");
        assert_eq!(wire.sent().len(), 1);
        let read = asks(&wire, &mut told, json!({"action": "read"}));
        let read = serde_json::from_str::<Value>(&read).unwrap();
        let answer = &read["parts"][0]["question"]["answer"];
        assert_eq!(*answer, json!({"choice": "Figs", "sent": true}));

        let hub = told.hub.clone();
        let again = told
            .cx
            .update(|window, cx| cx.new(|cx| SessionTab::past(hub, "gate".to_owned(), window, cx)));
        let kept = board_of(&again, &mut told).read_with(told.cx, |board, _| board.kept.clone());
        let question = kept.board.sections()[0].spot.clone();
        assert_eq!(kept.answer_to(&question).unwrap().words, "Figs");
        drop((again, wire));
        told.end();
    }

    #[gpui_kit::test]
    fn an_answer_is_given_with_the_keyboard_and_taken_back(cx: &mut TestAppContext) {
        let mut told = Told::new("board-answer-keys", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        asks(&wire, &mut told, asked(["Plums", "Figs"]));
        wire.say(&mut told, [Event::Began]);
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| tab.go_to_board(window, cx));
        });
        told.cx.run_until_parked();
        told.cx.simulate_keystrokes("home down down enter");
        assert_eq!(given(&wire.tab, &mut told).unwrap().0, "Figs");
        wire.tab.update(told.cx, |tab, cx| {
            let at_ms = tab.board.as_ref().unwrap().read(cx).kept.comments[0].at_ms;
            tab.remove_comment(at_ms, cx);
        });
        assert_eq!(given(&wire.tab, &mut told), None);
        wire.say(&mut told, [Event::Over(Ending::Done)]);
        assert!(wire.sent().is_empty());
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn an_answer_in_an_ended_session_starts_it_again(cx: &mut TestAppContext) {
        let mut told = Told::new("board-answer-ended", cx);
        install_an_agent(&mut told);
        let data = told.hub.read_with(told.cx, |hub, _| hub.paths.data.clone());
        board::answer(&asked(["Plums", "Figs"]), &data, "gate", 1).unwrap();
        let hub = told.hub.clone();
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.show(true, window, cx)));
        told.cx.run_until_parked();
        press(&tab, "Plums", &mut told);
        let waits = answered(
            "Plums",
            Went::Unsent,
            "Queued. Sent when the agent is ready",
        );
        assert_eq!(given(&tab, &mut told), waits);
        assert!(!Kept::of(&data, "gate").unwrap().awaits());
        tab.update(told.cx, |tab, cx| {
            let terminal = tab.terminal.clone().unwrap();
            let args = terminal.read(cx).args().join(" ");
            assert!(args.starts_with("--resume gate"), "{args}");
            terminal.update(cx, Terminal::stop);
        });
        drop((tab, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn an_ended_session_sends_only_what_still_stands_once_it_is_free(cx: &mut TestAppContext) {
        let mut told = Told::new("board-answer-stands", cx);
        install_an_agent(&mut told);
        let data = told.hub.read_with(told.cx, |hub, _| hub.paths.data.clone());
        board::answer(&asked(["Plums", "Figs"]), &data, "gate", 1).unwrap();
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, _| {
            let ended = Program {
                pid: u32::MAX,
                created: 1,
            };
            hub.state.running.insert("gate".to_owned(), ended);
        });
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.show(true, window, cx)));
        told.cx.run_until_parked();
        let all = |tab: &SessionTab, cx: &App| {
            let kept = &tab.board.as_ref().unwrap().read(cx).kept;
            let choices = kept.board.sections()[0].choices();
            (choices, kept.comments.clone())
        };
        let take_back = |tab: &mut SessionTab, cx: &mut Context<SessionTab>| {
            for comment in all(tab, cx).1 {
                tab.remove_comment(comment.at_ms, cx);
            }
        };
        let choices = tab.read_with(told.cx, |tab, cx| all(tab, cx).0);
        let [plums, figs] = choices.try_into().unwrap();

        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| {
                tab.choose(&plums, window, cx);
                assert!(tab.is_proving);
                take_back(tab, cx);
            });
        });
        told.cx.run_until_parked();
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| {
                assert!(!tab.is_proving && tab.terminal.is_none());
                assert!(all(tab, cx).1.is_empty());
                let note = Comment {
                    at_ms: 7,
                    on: OnBoard {
                        title: "Harvest".to_owned(),
                        spot: plums.section(),
                        is_gone: false,
                        answer: None,
                    },
                    quote: String::new(),
                    words: "ripe".to_owned(),
                    went: Went::Unsent,
                };
                tab.say_comment(note, window, cx);
                assert!(tab.is_proving);
                take_back(tab, cx);
            });
        });
        told.cx.run_until_parked();
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| {
                assert!(!tab.is_proving && tab.terminal.is_none());
                assert!(all(tab, cx).1.is_empty());
                tab.choose(&plums, window, cx);
                tab.choose(&figs, window, cx);
                assert!(tab.is_proving);
            });
        });
        told.cx.run_until_parked();
        tab.update(told.cx, |tab, cx| {
            let going = tab.on_their_way().map(Message::shown).collect::<Vec<_>>();
            assert_eq!(going, ["Figs"]);
            let kept = all(tab, cx).1;
            assert_eq!((kept.len(), kept[0].words.as_str()), (1, "Figs"));
            let terminal = tab.terminal.clone().unwrap();
            terminal.update(cx, Terminal::stop);
        });
        drop((tab, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn a_choice_that_looks_like_a_command_runs_nothing(cx: &mut TestAppContext) {
        let mut told = Told::new("board-answer-command", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        told.hub.clone().update(told.cx, |hub, _| {
            hub.live.sessions = vec![live("gate", Activity::Idle, 1)];
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        told.until(|cx| terminal.read_with(cx, |terminal, _| terminal.takes_a_paste()));
        wire.say(&mut told, [Event::Session("gate".to_owned()), Event::Ready]);
        for choice in ["!del plums", "/clear"] {
            asks(&wire, &mut told, asked([choice, "Figs"]));
            show_a_prompt(told.cx, &terminal, "");
            press(&wire.tab, choice, &mut told);
            let handed = || {
                let commands = locked(&wire.commands);
                commands.iter().find_map(|command| match command {
                    Command::Comment { id, text, about } => {
                        Some((id.clone(), text.clone(), about.clone()))
                    }
                    _ => None,
                })
            };
            told.until(|_| handed().is_some());
            let (id, text, about) = handed().unwrap();
            assert!(
                text.starts_with("<board_comment") && about.is_none(),
                "{text}"
            );
            assert!(text.ends_with(choice));
            let over = Event::Over(Ending::Done);
            wire.say(&mut told, [Event::Taken(id), Event::Began, over]);
        }
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal));
        told.end();
    }
}
