use super::commenting::Shown;
use super::{BoardView, SessionTab, copying};
use crate::board::{Choice, Comment, Holds, Kept, OnBoard, Question, Section, Spot, Went};
use crate::theme::{corner, ink};
use crate::ui::buttons::{Button, ButtonVariants};
use crate::ui::parts::{Pressed, chip, plural, quiet, small_button};
use crate::ui::{icon, now_ms, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::{StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

#[derive(Default)]
pub(super) struct Answers {
    pub(super) chosen: Vec<Comment>,
    open: usize,
}

impl Answers {
    fn are_together(&self) -> bool {
        self.chosen.len() + self.open > 1
    }
}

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
                is_at_table: false,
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
            if self.is_on_its_way(known.at_ms, cx) {
                self.keep_comments(std::slice::from_ref(&answer), cx);
                if let Some(id) = &self.id {
                    self.hub.update(cx, |hub, cx| {
                        hub.know_comments(id, &[answer]);
                        cx.notify();
                    });
                }
                return;
            }
        }
        let together = self.answers_in(&board.read(cx).kept, cx).are_together();
        let is_left_over = |known: &&Comment| {
            known.went == Went::Unsent
                && known.at_ms != answer.at_ms
                && known.on.answer.is_some()
                && known.on.spot == answer.on.spot
                && !self.is_on_its_way(known.at_ms, cx)
        };
        let comments = board.read(cx).kept.comments.iter();
        let left_over = comments.filter(is_left_over).map(|known| known.at_ms);
        let left_over = left_over.collect::<Vec<_>>();
        if !left_over.is_empty() {
            let is_kept = |known: &Comment| !left_over.contains(&known.at_ms);
            self.change_board(|kept| kept.comments.retain(is_kept), cx);
        }
        match together {
            true => self.keep_comments(&[answer], cx),
            false => self.say_comment(answer, window, cx),
        }
    }

    pub(super) fn answers_in(&self, kept: &Kept, cx: &App) -> Answers {
        let mut answers = Answers::default();
        for section in kept.board.sections() {
            if !matches!(section.holds, Holds::Question(_)) {
                continue;
            }
            match kept.answer_to(&section.spot) {
                None => answers.open += 1,
                Some(given) if given.went != Went::Unsent => {}
                Some(given) if self.is_on_its_way(given.at_ms, cx) => {}
                Some(given) => answers.chosen.push(given.clone()),
            }
        }
        answers
    }

    pub(super) fn send_answers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let board = self.board.as_ref();
        let answers = board.map(|board| self.answers_in(&board.read(cx).kept, cx));
        self.say_comments(answers.unwrap_or_default().chosen, window, cx);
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
        let kept = given.filter(|given| given.fails() && self.answers.are_together());
        let (label, color, line) = match given {
            Some(_) if kept.is_some() => ("Not sent yet", ink.muted, ink.outline),
            Some(_) => ("Your answer", ink.muted, ink.outline),
            None if self.is_earlier => ("No answer yet", ink.muted, ink.outline),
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
                    .min_h(px(20.))
                    .gap_1p5()
                    .child(icon(IconName::MessageCircleQuestionMark, 13.).text_color(color))
                    .child(quiet(11.5, label, cx))
                    .children(kept.map(|kept| self.take_back(kept))),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .font_medium()
                    .child(question.text.clone()),
            )
            .child(v_flex().gap_1p5().children(choices))
            .children(
                given
                    .filter(|_| kept.is_none())
                    .map(|given| self.standing_of(given, cx)),
            );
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
        let is_over = self.is_earlier || given.is_some_and(|given| !given.can_change());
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
            .hover(|style| style.bg(ink.raised))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.answer_with(spot.clone(), window, cx);
            }))
    }

    pub(super) fn send_answers(&self, window: &Window, cx: &mut App) {
        let tab = self.tab.clone();
        window.defer(cx, move |window, cx| {
            tab.update(cx, |tab, cx| tab.send_answers(window, cx)).ok();
        });
    }

    pub(super) fn answers_bar(&self, cx: &Context<Self>) -> Option<Div> {
        let chosen = self.answers.chosen.len();
        if chosen == 0 || !self.answers.are_together() {
            return None;
        }
        let told = format!("{chosen} of {} answered", chosen + self.answers.open);
        let send = || {
            let label = format!("Send {}", plural(chosen, "answer"));
            small_button("send-answers", label)
                .primary()
                .tooltip("Ctrl+Enter")
                .on_click(cx.listener(|this, _, window, cx| this.send_answers(window, cx)))
        };
        let row = h_flex()
            .flex_shrink_0()
            .min_h(px(40.))
            .px_3()
            .py_1p5()
            .gap_2()
            .border_t_1()
            .border_color(ink(cx).outline)
            .child(quiet(11.5, told, cx).flex_1().min_w_0());
        Some(match self.commented.no_agent {
            Some(why) => row.child(quiet(11.5, why, cx)),
            None => row.child(send()),
        })
    }

    fn standing_of(&self, given: &Shown, cx: &Context<Self>) -> Div {
        let told = [Some(given.state), given.why].into_iter().flatten();
        h_flex()
            .min_h(px(20.))
            .gap_1p5()
            .text_size(px(11.5))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(ink(cx).muted)
                    .child(told.collect::<Vec<_>>().join(". ")),
            )
            .children(self.try_again(given, cx))
            .children(self.send_now(given))
            .children(given.can_change().then(|| self.take_back(given)))
    }

    fn take_back(&self, given: &Shown) -> Button {
        let (tab, at_ms) = (self.tab.clone(), given.comment.at_ms);
        tool(("take-back", at_ms), IconName::Close, "Take back").on_click(move |_, _, cx| {
            tab.update(cx, |tab, cx| tab.remove_comment(at_ms, cx)).ok();
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::steps::Ending;
    use crate::board;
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
                        is_at_table: false,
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

    fn several(questions: &[&str]) -> Value {
        let questions = questions.iter().map(|text| {
            let choices = ["yes", "no"].map(|choice| json!({"text": format!("{text}, {choice}")}));
            json!({"question": {"text": text, "choices": choices}})
        });
        json!({"action": "show", "title": "Harvest", "parts": questions.collect::<Vec<_>>()})
    }

    fn chosen(tab: &Entity<SessionTab>, told: &mut Told) -> (Vec<String>, usize) {
        let board = board_of(tab, told);
        board.read_with(told.cx, |board, _| {
            let words = board.answers.chosen.iter().map(|one| one.words.clone());
            (words.collect(), board.answers.open)
        })
    }

    #[gpui_kit::test]
    fn several_answers_are_collected_changed_and_sent_as_one_message(cx: &mut TestAppContext) {
        let mut told = Told::new("board-together", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        asks(
            &wire,
            &mut told,
            several(&["Pick", "Sort", "Sell", "Store"]),
        );
        let board = board_of(&wire.tab, &mut told);
        let last = place_of(&board, "Store, yes", &mut told);
        for choice in ["Sort, no", "Pick, yes", "Sell, yes", "Pick, no"] {
            press(&wire.tab, choice, &mut told);
            assert_eq!(place_of(&board, "Store, yes", &mut told), last);
        }
        drop(board);
        let all = ["Pick, no", "Sort, no", "Sell, yes"].map(str::to_owned);
        assert_eq!(chosen(&wire.tab, &mut told), (all.to_vec(), 1));
        assert!(wire.sent().is_empty());
        let now = given(&wire.tab, &mut told);
        assert_eq!(now, answered("Pick, no", Went::Unsent, "Not sent"));
        let read = asks(&wire, &mut told, json!({"action": "read"}));
        let read = serde_json::from_str::<Value>(&read).unwrap();
        assert_eq!(read["waiting"], json!(["Pick", "Sort", "Sell", "Store"]));

        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| tab.go_to_board(window, cx));
        });
        told.cx.simulate_keystrokes("ctrl-enter");
        told.until(|_| wire.sent().len() == 1);
        let sent = wire.sent().remove(0);
        let parts = sent.split("<board_comment on=").skip(1).collect::<Vec<_>>();
        assert_eq!(parts.len(), 3, "{sent}");
        for (part, words) in parts.iter().zip(&all) {
            let name = words.split(',').next().unwrap();
            assert!(part.starts_with(&format!("\"{name}\"")), "{part}");
            assert!(part.trim_end().ends_with(words.as_str()), "{part}");
        }
        let id = locked(&wire.commands)
            .iter()
            .find_map(|command| match command {
                Command::Send { id, .. } => Some(id.clone()),
                _ => None,
            });
        let over = || Event::Over(Ending::Done);
        wire.say(&mut told, [Event::Taken(id.unwrap()), Event::Began, over()]);
        assert_eq!(given(&wire.tab, &mut told).unwrap().2, "Sent");
        let read = asks(&wire, &mut told, json!({"action": "read"}));
        let read = serde_json::from_str::<Value>(&read).unwrap();
        assert_eq!(read["waiting"], json!(["Store"]));
        press(&wire.tab, "Store, yes", &mut told);
        told.until(|_| wire.sent().len() == 1);
        assert!(wire.sent()[0].ends_with("Store, yes"));
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn an_answer_that_was_replaced_never_comes_back(cx: &mut TestAppContext) {
        let mut told = Told::new("board-replaced", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        let with = |choices: [&str; 2]| {
            let choices = choices.map(|text| json!({"text": text}));
            let mut said = several(&["Pick", "Sort"]);
            said["parts"][0]["question"]["choices"] = json!(choices);
            said
        };
        asks(&wire, &mut told, with(["Plums", "Figs"]));
        press(&wire.tab, "Plums", &mut told);
        asks(&wire, &mut told, with(["Figs", "Pears"]));
        press(&wire.tab, "Figs", &mut told);
        asks(&wire, &mut told, with(["Plums", "Figs"]));
        assert_eq!(chosen(&wire.tab, &mut told), (vec!["Figs".to_owned()], 1));
        let at_ms = wire.tab.read_with(told.cx, |tab, cx| {
            let kept = &tab.board.as_ref().unwrap().read(cx).kept;
            kept.comments.last().unwrap().at_ms
        });
        wire.tab
            .update(told.cx, |tab, cx| tab.remove_comment(at_ms, cx));
        told.cx.run_until_parked();
        assert_eq!(chosen(&wire.tab, &mut told), (Vec::new(), 2));
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn one_of_the_answers_that_wait_together_is_changed_or_taken_back(cx: &mut TestAppContext) {
        let mut told = Told::new("board-together-waits", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        asks(&wire, &mut told, several(&["Pick", "Sort", "Sell"]));
        wire.say(&mut told, [Event::Began]);
        for choice in ["Pick, yes", "Sort, yes", "Sell, yes"] {
            press(&wire.tab, choice, &mut told);
        }
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| tab.send_answers(window, cx));
        });
        told.cx.run_until_parked();
        let held = |told: &mut Told| {
            told.hub.read_with(told.cx, |hub, _| {
                let held = hub.held_for("gate");
                held.map(|message| (message.number, message.shown()))
                    .collect::<Vec<_>>()
            })
        };
        let before = held(&mut told);
        assert_eq!(before.len(), 1);
        assert_eq!(before[0].1, "Pick, yes\n\nSort, yes\n\nSell, yes");
        press(&wire.tab, "Pick, no", &mut told);
        let at_ms = wire.tab.read_with(told.cx, |tab, cx| {
            let kept = &tab.board.as_ref().unwrap().read(cx).kept;
            let sort = kept.comments.iter().find(|one| one.words == "Sort, yes");
            sort.unwrap().at_ms
        });
        wire.tab
            .update(told.cx, |tab, cx| tab.remove_comment(at_ms, cx));
        told.cx.run_until_parked();
        let left = "Pick, no\n\nSell, yes".to_owned();
        assert_eq!(held(&mut told), [(before[0].0, left)]);
        assert_eq!(chosen(&wire.tab, &mut told), (Vec::new(), 1));
        wire.say(&mut told, [Event::Over(Ending::Done)]);
        told.until(|_| wire.sent().len() == 1);
        let sent = wire.sent().remove(0);
        assert!(!sent.contains("Sort, yes") && sent.ends_with("Sell, yes"));
        drop(wire);
        told.end();
    }
}
